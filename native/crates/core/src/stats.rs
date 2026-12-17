use std::collections::HashMap;

use parking_lot::Mutex;
use stepbro_proto::{HostStats, SessionStats};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

static SYSTEM: Mutex<Option<System>> = Mutex::new(None);

/// CPU and memory of every session's process tree, measured since the last call.
pub fn collect(sessions: &[(String, u32)]) -> HostStats {
    let mut guard = SYSTEM.lock();
    let kind = ProcessRefreshKind::new().with_cpu().with_memory();
    let system = guard.get_or_insert_with(|| {
        // A process needs two earlier samples before its CPU use reads as anything but zero.
        let mut system = System::new();
        for _ in 0..2 {
            system.refresh_processes_specifics(ProcessesToUpdate::All, kind);
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        system
    });
    system.refresh_processes_specifics(ProcessesToUpdate::All, kind);
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (pid, process) in system.processes() {
        if let Some(parent) = process.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    let stats = sessions
        .iter()
        .map(|(id, pid)| {
            let (mut cpu, mut memory, mut processes) = (0f32, 0u64, 0u32);
            let mut stack = vec![Pid::from_u32(*pid)];
            while let Some(next) = stack.pop() {
                if let Some(process) = system.process(next) {
                    cpu += process.cpu_usage();
                    memory += process.memory();
                    processes += 1;
                }
                stack.extend(children.get(&next).into_iter().flatten().copied());
            }
            SessionStats { id: id.clone(), pid: *pid, cpu, memory, processes }
        })
        .collect();
    let me = std::process::id();
    let memory = system.process(Pid::from_u32(me)).map(|p| p.memory()).unwrap_or(0);
    let (mut scrollback_bytes, mut sessions_on_disk) = (0, 0);
    if let Ok(entries) = std::fs::read_dir(stepbro_proto::core_dir().join("screens")) {
        for entry in entries.flatten() {
            scrollback_bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
            sessions_on_disk += 1;
        }
    }
    HostStats { pid: me, memory, sessions: stats, scrollback_bytes, sessions_on_disk }
}

/// Memory a process uses, for the app to show its own.
pub fn memory_of(pid: u32) -> u64 {
    let mut system = System::new();
    let pid = Pid::from_u32(pid);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), ProcessRefreshKind::new().with_memory());
    system.process(pid).map(|p| p.memory()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(unix)]
    fn measures_a_busy_process() {
        let mut child = std::process::Command::new("yes").stdout(std::process::Stdio::null()).spawn().unwrap();
        let sessions = vec![("x".to_string(), child.id())];
        std::thread::sleep(std::time::Duration::from_millis(100));
        let stats = super::collect(&sessions);
        let _ = child.kill();
        let s = &stats.sessions[0];
        assert!(s.cpu > 5.0);
    }
}
