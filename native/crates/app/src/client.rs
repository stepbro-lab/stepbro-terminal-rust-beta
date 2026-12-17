use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use stepbro_proto::{ClientMsg, CoreMsg, VERSION, read_frame, write_frame};
use stepbro_term::Feeder;

pub type Feeders = Arc<RwLock<HashMap<String, Arc<Feeder>>>>;

type Events = async_channel::Sender<(CoreMsg, Vec<u8>)>;

pub struct Link(mpsc::Sender<(ClientMsg, Vec<u8>)>);

pub struct CoreClient {
    tx: parking_lot::Mutex<mpsc::Sender<(ClientMsg, Vec<u8>)>>,
    events: Events,
    pub feeders: Feeders,
}

impl CoreClient {
    pub fn send(&self, msg: ClientMsg) {
        let _ = self.tx.lock().send((msg, Vec::new()));
    }

    pub fn send_bytes(&self, msg: ClientMsg, bytes: Vec<u8>) {
        let _ = self.tx.lock().send((msg, bytes));
    }

    /// A connection attempt to run off the main thread after the core went away. A new core starts
    /// if none is running, and brings the sessions back; `adopt` switches over to it.
    pub fn reconnector(&self) -> impl FnOnce() -> anyhow::Result<Link> + Send + 'static {
        let (feeders, events) = (self.feeders.clone(), self.events.clone());
        move || Ok(Link(start(open()?, feeders, events)?))
    }

    pub fn adopt(&self, link: Link) {
        *self.tx.lock() = link.0;
    }
}

fn spawn_core() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let dir = stepbro_proto::core_dir();
    std::fs::create_dir_all(&dir)?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("core.log"))?;
    let mut cmd = Command::new(exe);
    cmd.arg("--core").stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    cmd.spawn()?;
    Ok(())
}

fn reach() -> anyhow::Result<interprocess::local_socket::Stream> {
    if let Ok(stream) = stepbro_core::connect() {
        return Ok(stream);
    }
    spawn_core()?;
    let started = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(25));
        match stepbro_core::connect() {
            Ok(stream) => return Ok(stream),
            Err(err) if started.elapsed() > Duration::from_secs(5) => anyhow::bail!("core did not start: {err}"),
            Err(_) => {}
        }
    }
}

/// The version of the core on the other end. A core left running by an older version is asked to
/// stop: it saves its sessions first and the new one brings them back.
fn same_version(stream: &interprocess::local_socket::Stream) -> Option<u32> {
    if write_frame(&mut &*stream, &ClientMsg::Hello { version: VERSION.into() }, &[]).is_err() {
        return None;
    }
    match read_frame::<_, CoreMsg>(&mut &*stream) {
        Ok((CoreMsg::Hello { version, pid }, _)) if version == VERSION => Some(pid),
        Ok((CoreMsg::Hello { .. }, _)) => {
            let _ = write_frame(&mut &*stream, &ClientMsg::Shutdown, &[]);
            let mut sink = [0u8; 4096];
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline && std::io::Read::read(&mut &*stream, &mut sink).is_ok_and(|n| n > 0) {}
            None
        }
        _ => None,
    }
}

/// Hands a link to any window already connected to the core; true when one took it.
pub fn relay(client: &CoreClient, events: &async_channel::Receiver<(CoreMsg, Vec<u8>)>, url: &str) -> bool {
    client.send(ClientMsg::Relay { url: url.to_string() });
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        match events.try_recv() {
            Ok((CoreMsg::Relayed { handled }, _)) => return handled,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    false
}

/// Connects to the core, starting it first if no core is running. Terminal output is parsed
/// on the reader thread; the window only hears that a terminal needs redrawing.
pub fn connect() -> anyhow::Result<(CoreClient, async_channel::Receiver<(CoreMsg, Vec<u8>)>)> {
    let feeders: Feeders = Arc::default();
    let (events_tx, events) = async_channel::unbounded();
    let tx = start(open()?, feeders.clone(), events_tx.clone())?;
    Ok((CoreClient { tx: parking_lot::Mutex::new(tx), events: events_tx, feeders }, events))
}

fn open() -> anyhow::Result<(interprocess::local_socket::Stream, u32)> {
    let mut stream = reach()?;
    let mut pid = same_version(&stream);
    if pid.is_none() {
        drop(stream);
        let deadline = Instant::now() + Duration::from_secs(5);
        while stepbro_core::connect().is_ok() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        stream = reach()?;
        pid = same_version(&stream);
    }
    match pid {
        Some(pid) => Ok((stream, pid)),
        None => anyhow::bail!("the session host on this machine is a different version"),
    }
}

fn start((stream, pid): (interprocess::local_socket::Stream, u32), feeders: Feeders, events_tx: Events) -> anyhow::Result<mpsc::Sender<(ClientMsg, Vec<u8>)>> {
    let _ = events_tx.send_blocking((CoreMsg::Hello { version: VERSION.into(), pid }, Vec::new()));
    let stream = Arc::new(stream);
    let send = stream.clone();
    let (tx, rx) = mpsc::channel::<(ClientMsg, Vec<u8>)>();
    std::thread::Builder::new().name("core-writer".into()).spawn(move || {
        while let Ok((msg, bytes)) = rx.recv() {
            if write_frame(&mut &*send, &msg, &bytes).is_err() {
                break;
            }
        }
    })?;
    let reader_feeders = feeders;
    std::thread::Builder::new().name("core-reader".into()).spawn(move || {
        while let Ok((msg, bytes)) = read_frame::<_, CoreMsg>(&mut &*stream) {
            let forward = match &msg {
                CoreMsg::Output { id } => {
                    let feeder = reader_feeders.read().get(id).cloned();
                    feeder.is_some_and(|f| f.feed(&bytes)).then(|| (msg, Vec::new()))
                }
                CoreMsg::Snapshot { id, cols, rows } => {
                    let feeder = reader_feeders.read().get(id).cloned();
                    if let Some(f) = feeder {
                        f.reset(*cols, *rows, &bytes);
                    }
                    Some((msg, Vec::new()))
                }
                _ => Some((msg, bytes)),
            };
            if let Some(event) = forward
                && events_tx.send_blocking(event).is_err()
            {
                break;
            }
        }
        let _ = events_tx.send_blocking((CoreMsg::Error { message: "disconnected".into(), req: None }, Vec::new()));
    })?;
    Ok(tx)
}
