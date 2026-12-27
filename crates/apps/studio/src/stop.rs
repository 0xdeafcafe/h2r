//! How a Studio with no window ends (docs/apps/studio/agent-api/agent-api.md,
//! "Headless").
//!
//! `h2studio --serve` runs until a signal: Ctrl-C, `kill`, the terminal that
//! closed, or a tool that had enough of a command and ended all of its
//! processes. [`watch`] makes the first one a request to stop, so that
//! Studio says which it was and lets go of the game it runs, the level view,
//! its socket and its scratch files. A call that is being answered is given
//! [`GRACE`]; a second signal ends Studio at once. A game whose Studio ends
//! that way sees it and closes itself (`agent_proto::editor::PARENT_ENV`).

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
#[cfg(unix)]
use std::time::Duration;

/// How long Studio has to leave its loop and let go of what it runs.
#[cfg(unix)]
const GRACE: Duration = Duration::from_secs(3);
/// How often the watcher looks.
#[cfg(unix)]
const LOOK: Duration = Duration::from_millis(50);

/// The signal that asked, 0 for none.
static ASKED: AtomicI32 = AtomicI32::new(0);
static SAID: AtomicBool = AtomicBool::new(false);

/// The signal that asked Studio to stop, once one has.
pub fn asked() -> Option<i32> {
    Some(ASKED.load(Ordering::SeqCst)).filter(|signal| *signal != 0)
}

/// Stops when stdin ends, for a Studio that another program runs for itself
/// (`h2studio mcp`): its end of the pipe closes however that program ends.
/// What comes in on it is read and dropped.
pub fn with_stdin() {
    let _ = std::thread::Builder::new().name("studio-stdin".into()).spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        // As a signal that says so, unless one asked first.
        let _ = ASKED.compare_exchange(0, STDIN_ENDED, Ordering::SeqCst, Ordering::SeqCst);
    });
}

/// The number [`asked`] has for a stdin that ended: SIGPIPE's.
const STDIN_ENDED: i32 = 13;

/// The words for it, with what a call is doing now.
fn words(signal: i32, busy: Option<&str>) -> String {
    let name = match signal {
        1 => "SIGHUP, its terminal closed",
        2 => "SIGINT, Ctrl-C",
        STDIN_ENDED => "the program that ran it ended",
        15 => "SIGTERM, another process ended it",
        _ => "a signal",
    };
    match busy {
        Some(what) => format!("h2studio: stopping ({name}) while {what}"),
        None => format!("h2studio: stopping ({name})"),
    }
}

/// Says once on stderr why Studio stops.
pub fn say() {
    if let Some(signal) = asked()
        && !SAID.swap(true, Ordering::SeqCst)
    {
        let busy = crate::api::doing::now().map(|(what, _)| what);
        eprintln!("{}", words(signal, busy.as_deref()));
    }
}

#[cfg(unix)]
extern "C" fn on_signal(signal: libc::c_int) {
    if ASKED.swap(signal, Ordering::SeqCst) != 0 {
        // SAFETY: async-signal-safe; ends the process.
        unsafe { libc::_exit(128 + signal) };
    }
}

/// Takes SIGTERM, SIGINT and SIGHUP from here on. One the parent set to be
/// ignored (`nohup`, a shell's `&`) stays ignored.
#[cfg(unix)]
pub fn watch() {
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: `on_signal` only touches an atomic and `_exit`; the actions
        // are local and initialised.
        unsafe {
            let mut now: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, std::ptr::null(), &mut now) != 0 || now.sa_sigaction == libc::SIG_IGN {
                continue;
            }
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as *const () as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                eprintln!("h2studio: signal {signal} is not taken: {}", std::io::Error::last_os_error());
            }
        }
    }
    let spawned = std::thread::Builder::new().name("studio-stop".into()).spawn(|| {
        let signal = loop {
            match asked() {
                Some(signal) => break signal,
                None => std::thread::sleep(LOOK),
            }
        };
        say();
        std::thread::sleep(GRACE);
        eprintln!("h2studio: still busy {GRACE:?} after the signal; ending now");
        // SAFETY: ends the process. The main thread is inside a call, so
        // nothing it holds can be let go of from here.
        unsafe { libc::_exit(128 + signal) };
    });
    if let Err(e) = spawned {
        eprintln!("h2studio: a busy call is not cut short by a signal: {e}");
    }
}

#[cfg(not(unix))]
pub fn watch() {}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn a_stop_says_which_signal_and_what_it_cut_short() {
        assert_eq!(words(15, None), "h2studio: stopping (SIGTERM, another process ended it)");
        let busy = words(2, Some("reading the objects"));
        assert_eq!(busy, "h2studio: stopping (SIGINT, Ctrl-C) while reading the objects");
    }
}
