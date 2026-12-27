//! Child processes with children of their own, and other processes by id.

use std::io;
use std::process::{Child, Command};

/// The child leads a group of its own, so [`end`] reaches what it starts.
pub fn own_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// How a group is told to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// It may tidy up.
    Ask,
    Kill,
}

/// Ends `child`, started with [`own_group`], and what it started. On Windows
/// the child alone is ended. A group that has gone is no error. Call it before
/// the child is waited for: its id is its own until then.
pub fn end(child: &mut Child, how: End) -> io::Result<()> {
    #[cfg(unix)]
    {
        let signal = match how {
            End::Ask => libc::SIGTERM,
            End::Kill => libc::SIGKILL,
        };
        // SAFETY: a signal to the group this child leads.
        if unsafe { libc::killpg(child.id() as libc::pid_t, signal) } == -1 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::ESRCH) {
                return Err(e);
            }
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = how;
        child.kill()
    }
}

/// Whether a process has the id `pid`. False where that can't be asked.
pub fn alive(pid: u32) -> bool {
    // 0 and negative ids name groups: never signal them.
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    #[cfg(unix)]
    {
        // SAFETY: signal 0 sends nothing: it only looks for the process.
        let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
        alive || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_child_is_ended_with_what_it_started() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 60 & wait"]);
        own_group(&mut command);
        let mut child = command.spawn().unwrap();
        let pid = child.id();
        assert!(alive(pid));
        end(&mut child, End::Kill).unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(!alive(pid));
    }

    #[test]
    fn a_group_is_never_taken_for_a_process() {
        assert!(!alive(0) && !alive(u32::MAX));
        assert!(alive(std::process::id()));
    }
}
