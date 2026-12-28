//! Child processes with children of their own, and other processes by id.

use std::io;
use std::path::Path;
use std::process::{Child, Command};

/// Everything a child starts, to be ended with it: its process group, or on
/// Windows its job.
#[derive(Debug)]
pub struct Tree {
    /// `None` when Windows gave none: the child alone is ended then.
    #[cfg(windows)]
    job: Option<crate::sys::job::Job>,
}

impl Tree {
    /// Starts `command` at the head of a tree of its own. On Windows the job
    /// ends with this value, and so does the child.
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Tree)> {
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(command, 0);
        let child = command.spawn()?;
        let tree = Tree {
            #[cfg(windows)]
            job: crate::sys::job::Job::of(&child).ok(),
        };
        Ok((child, tree))
    }

    /// Ends all of it at once. `child` is its head, not yet waited for: its
    /// id is no other process's until then. A tree that has gone is no error.
    pub fn kill(&self, child: &mut Child) -> io::Result<()> {
        #[cfg(unix)]
        {
            // SAFETY: a signal to the process group `spawn` made.
            if unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) } == -1 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(libc::ESRCH) {
                    return Err(e);
                }
            }
            Ok(())
        }
        #[cfg(windows)]
        {
            match &self.job {
                Some(job) => job.end(),
                None => child.kill(),
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            child.kill()
        }
    }

    /// Asks all of it to end where there is a way to ask, and ends its head.
    pub fn stop(&self, child: &mut Child) {
        // SAFETY: a signal to the process group `spawn` made.
        #[cfg(unix)]
        unsafe {
            libc::killpg(child.id() as libc::pid_t, libc::SIGTERM);
        }
        #[cfg(windows)]
        if let Some(job) = &self.job {
            let _ = job.end();
        }
        let _ = child.kill();
    }
}

#[cfg(windows)]
pub use crate::sys::job::{Job, ended};

/// A command that runs `program`, and what it starts, after everything else on
/// the machine. Its arguments are still to be given.
pub fn idle(program: &Path) -> Command {
    #[cfg(unix)]
    {
        const NICE: &str = "/usr/bin/nice";
        if Path::new(NICE).is_file() {
            let mut nice = Command::new(NICE);
            nice.args(["-n", "19"]).arg(program);
            return nice;
        }
    }
    #[allow(unused_mut)] // Windows alone changes it
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        /// `IDLE_PRIORITY_CLASS`.
        const IDLE: u32 = 0x40;
        std::os::windows::process::CommandExt::creation_flags(&mut command, IDLE);
    }
    command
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
    #[cfg(windows)]
    {
        crate::sys::job::alive(pid)
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_child_is_ended_with_what_it_started() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 60 & wait"]);
        let (mut child, tree) = Tree::spawn(&mut command).unwrap();
        let pid = child.id();
        assert!(alive(pid));
        tree.kill(&mut child).unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(!alive(pid));
    }

    #[test]
    fn a_child_that_is_asked_to_stop_ends() {
        let (mut child, tree) = Tree::spawn(Command::new("/bin/sh").args(["-c", "sleep 60"])).unwrap();
        tree.stop(&mut child);
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn an_idle_command_still_runs_its_program() {
        let out = idle(Path::new("/bin/sh")).args(["-c", "echo here"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "here");
    }

    #[test]
    fn a_group_is_never_taken_for_a_process() {
        assert!(!alive(0) && !alive(u32::MAX));
        assert!(alive(std::process::id()));
    }
}
