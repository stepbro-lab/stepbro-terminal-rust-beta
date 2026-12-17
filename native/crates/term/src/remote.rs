use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor, StdSyncHandler};
use parking_lot::Mutex;


#[derive(Clone)]
pub struct Listener(async_channel::Sender<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.0.try_send(event);
    }
}

pub enum Request {
    Input(Vec<u8>),
    Resize { cols: u16, rows: u16, cell_width: u16, cell_height: u16 },
}

/// The part of a terminal that any thread can feed: the core's reader thread parses
/// output here, so a flood of text never blocks the window.
pub struct Feeder {
    pub term: Arc<FairMutex<Term<Listener>>>,
    parser: Mutex<Processor<StdSyncHandler>>,
    listener: Listener,
    size: Mutex<WindowSize>,
    config: Mutex<Config>,
    dirty: AtomicBool,
}

impl Feeder {
    /// Parses output. Returns true when the window has to be told to redraw.
    pub fn feed(&self, bytes: &[u8]) -> bool {
        {
            let mut term = self.term.lock();
            self.parser.lock().advance(&mut *term, bytes);
        }
        !self.dirty.swap(true, Ordering::AcqRel)
    }

    /// Starts over from a snapshot the core took at `cols` x `rows`.
    pub fn reset(&self, cols: u16, rows: u16, snapshot: &[u8]) -> bool {
        let mut fresh = new_term(cols, rows, self.config.lock().clone(), self.listener.clone());
        let mut parser = Processor::new();
        parser.advance(&mut fresh, snapshot);
        let size = *self.size.lock();
        if fresh.columns() != size.num_cols as usize || fresh.screen_lines() != size.num_lines as usize {
            fresh.resize(TermSize::new(size.num_cols as usize, size.num_lines as usize));
        }
        *self.term.lock() = fresh;
        *self.parser.lock() = parser;
        !self.dirty.swap(true, Ordering::AcqRel)
    }

    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

fn new_term(cols: u16, rows: u16, config: Config, listener: Listener) -> Term<Listener> {
    Term::new(config, &TermSize::new(cols.max(2) as usize, rows.max(1) as usize), listener)
}

pub fn config(scrollback: usize, cursor: CursorShape, blinking: bool) -> Config {
    Config {
        scrolling_history: scrollback,
        default_cursor_style: CursorStyle { shape: cursor, blinking },
        ..Config::default()
    }
}

/// A terminal whose program runs in stepbro's core: output arrives through the `Feeder`,
/// keys and size changes leave through the sink.
pub struct Remote {
    pub feeder: Arc<Feeder>,
    pub events: async_channel::Receiver<Event>,
    sink: Rc<dyn Fn(Request)>,
}

impl Remote {
    pub fn new(cols: u16, rows: u16, config: Config, sink: Rc<dyn Fn(Request)>) -> Self {
        let (tx, events) = async_channel::unbounded();
        let listener = Listener(tx);
        let term = Arc::new(FairMutex::new(new_term(cols, rows, config.clone(), listener.clone())));
        let size = WindowSize { num_lines: rows.max(1), num_cols: cols.max(2), cell_width: 8, cell_height: 17 };
        let feeder = Arc::new(Feeder {
            term,
            parser: Mutex::new(Processor::new()),
            listener,
            size: Mutex::new(size),
            config: Mutex::new(config),
            dirty: AtomicBool::new(false),
        });
        Self { feeder, events, sink }
    }

    pub fn term(&self) -> &Arc<FairMutex<Term<Listener>>> {
        &self.feeder.term
    }

    pub fn set_config(&self, config: Config) {
        *self.feeder.config.lock() = config.clone();
        self.feeder.term.lock().set_options(config);
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            (self.sink)(Request::Input(bytes));
        }
    }

    pub fn size(&self) -> WindowSize {
        *self.feeder.size.lock()
    }

    pub fn resize(&self, cols: u16, rows: u16, cell_width: u16, cell_height: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        {
            let mut size = self.feeder.size.lock();
            if cols == size.num_cols && rows == size.num_lines {
                return;
            }
            *size = WindowSize { num_lines: rows, num_cols: cols, cell_width, cell_height };
        }
        self.feeder.term.lock().resize(TermSize::new(cols as usize, rows as usize));
        (self.sink)(Request::Resize { cols, rows, cell_width, cell_height });
    }

    pub fn announce_size(&self) {
        let s = self.size();
        (self.sink)(Request::Resize { cols: s.num_cols, rows: s.num_lines, cell_width: s.cell_width, cell_height: s.cell_height });
    }
}
