//! Lifetime of a Windows game or server started by an editor.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const PARENT_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// A standalone server needs no per-slice work. An editor-owned server
/// finishes the current slice before shutting down through HostStop.
pub fn serve() -> Option<boot::BetweenSlices> {
    let pid = editor_pid()?;
    let stopping = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&stopping);
    watch(pid, move || signal.store(true, Ordering::Release));
    Some(Box::new(move |_| !stopping.load(Ordering::Acquire)))
}

#[cfg(feature = "desktop")]
pub fn watch_parent(close: impl FnOnce() + Send + 'static) {
    if let Some(pid) = editor_pid() {
        watch(pid, close);
    }
}

fn editor_pid() -> Option<u32> {
    std::env::var(agent_proto::editor::PARENT_ENV)
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|&pid| pid != 0)
}

fn watch(pid: u32, close: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name("editor-parent".into()).spawn(move || {
        if let Err(e) = agent_proto::process::ended(pid) {
            eprintln!("h2: cannot watch the editor (pid {pid}): {e}");
            return;
        }
        eprintln!("h2: the editor (pid {pid}) has gone; ending the game it owned");
        close();
        std::thread::sleep(PARENT_GRACE);
        eprintln!("h2: the game did not close in {PARENT_GRACE:?}; ending it");
        std::process::exit(0);
    });
    if let Err(e) = spawned {
        eprintln!("h2: cannot watch the editor (pid {pid}): {e}");
    }
}
