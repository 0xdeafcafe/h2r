//! Lifetime of a Unix game or simulation started by an editor.

/// How often the game looks for its editor ([`watch_parent`]).
const PARENT_POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// How long a game that has seen its editor go has to close before it is
/// ended without ceremony ([`watch_parent`]).
const PARENT_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// The editor process that owns this game or server
/// (`H2_EDITOR_PID`, [`agent_proto::editor::PARENT_ENV`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parent {
    pid: libc::pid_t,
    /// The editor is this process's parent: it is gone once the parent
    /// changes (reparented to launchd or init), whatever reuses its pid.
    /// Otherwise (the command run by hand) the pid itself is looked for.
    direct: bool,
}

impl Parent {
    /// The editor named by `H2_EDITOR_PID`, when set to a pid.
    pub fn from_env() -> Option<Parent> {
        Self::parse(std::env::var(agent_proto::editor::PARENT_ENV).ok().as_deref())
    }

    fn parse(text: Option<&str>) -> Option<Parent> {
        text?.trim().parse().ok().filter(|&pid: &libc::pid_t| pid > 1).map(Parent::new)
    }

    pub fn new(pid: libc::pid_t) -> Parent {
        // SAFETY: getppid has no preconditions.
        let direct = unsafe { libc::getppid() } == pid;
        Parent { pid, direct }
    }

    /// Whether the editor has gone (quit, crashed or was killed).
    pub fn gone(&self) -> bool {
        if self.direct {
            // SAFETY: getppid has no preconditions.
            return unsafe { libc::getppid() } != self.pid;
        }
        // SAFETY: signal 0 only checks that the process exists.
        let alive = unsafe { libc::kill(self.pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        !alive
    }
}

/// Ends this game when its editor goes: polls [`Parent::gone`] every
/// [`PARENT_POLL`] on a thread of its own, then sends this process SIGTERM,
/// which requests the normal shutdown path (`watch_signals` or
/// `stop_on_signal`). The thread blocks
/// SIGINT and SIGTERM itself, so it never takes the watcher's signals.
pub fn watch_parent(parent: Parent) {
    let spawned = std::thread::Builder::new().name("editor-parent".into()).spawn(move || {
        // SAFETY: plain libc signal-mask calls on a local, initialised set.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGINT);
            libc::sigaddset(&mut set, libc::SIGTERM);
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
        while !parent.gone() {
            std::thread::sleep(PARENT_POLL);
        }
        eprintln!("h2: the editor (pid {}) has gone; ending the game it owned", parent.pid);
        // SAFETY: signals this process; no memory is touched.
        unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
        // A game wedged in a load never reaches the close the signal asks
        // for; an orphan must not outlive its editor, so the end is forced.
        std::thread::sleep(PARENT_GRACE);
        eprintln!("h2: the game did not close in {PARENT_GRACE:?}; ending it");
        // SAFETY: ends this process at once, as the editor's end calls for.
        unsafe { libc::_exit(0) };
    });
    if let Err(e) = spawned {
        eprintln!("h2: cannot watch the editor (pid {}): {e}", parent.pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ownership_requires_an_explicit_process_id() {
        for value in [None, Some(""), Some("0"), Some("1"), Some("-1"), Some("invalid")] {
            assert!(Parent::parse(value).is_none());
        }
        assert_eq!(Parent::parse(Some(" 234 ")).unwrap().pid, 234);
    }

    #[test]
    fn the_editor_is_gone_once_its_process_ends() {
        // SAFETY: getppid has no preconditions.
        let parent = Parent::new(unsafe { libc::getppid() });
        assert!(parent.direct && !parent.gone(), "this test's own parent is alive");
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let editor = Parent::new(child.id() as libc::pid_t);
        assert!(!editor.direct && !editor.gone());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(editor.gone());
    }
}
