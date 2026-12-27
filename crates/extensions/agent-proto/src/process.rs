//! Other processes on Windows, where there is no `getppid` that changes, no
//! signal 0 and no process group: what a tool uses to end with the one that
//! started it, and to end everything a child started.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;

use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// A handle to `pid` that can be waited on; `None` when there is no such
/// process.
fn open(pid: u32) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: no pointers go in; the handle that comes back is owned here.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        let e = io::Error::last_os_error();
        return match e.raw_os_error() {
            Some(code) if code == ERROR_INVALID_PARAMETER as i32 => Ok(None),
            _ => Err(e),
        };
    }
    // SAFETY: `OpenProcess` gave this handle to the caller.
    Ok(Some(unsafe { OwnedHandle::from_raw_handle(handle.cast()) }))
}

/// Returns once process `pid` has ended, at once when it already has. The
/// handle is held meanwhile, so Windows gives its id to no other process.
pub fn ended(pid: u32) -> io::Result<()> {
    let Some(process) = open(pid)? else {
        return Ok(());
    };
    // SAFETY: the handle is open for the whole call.
    match unsafe { WaitForSingleObject(process.as_raw_handle().cast(), INFINITE) } {
        WAIT_OBJECT_0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Whether a process with this id is running. One that may not be asked is.
pub fn alive(pid: u32) -> bool {
    match open(pid) {
        Ok(None) => false,
        // An ended process stays while someone holds a handle to it.
        // SAFETY: the handle is open for the whole call.
        Ok(Some(p)) => unsafe { WaitForSingleObject(p.as_raw_handle().cast(), 0) == WAIT_TIMEOUT },
        Err(_) => true,
    }
}

/// A child and every process it starts from then on, ended together:
/// [`Job::end`], and when the job is dropped or this process ends, however
/// it does.
#[derive(Debug)]
pub struct Job(OwnedHandle);

impl Job {
    /// Takes `child` in. A process it started before this call is not in it.
    pub fn of(child: &Child) -> io::Result<Job> {
        // SAFETY: both arguments may be null: no name and default security.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `CreateJobObjectW` gave this handle to the caller.
        let job = Job(unsafe { OwnedHandle::from_raw_handle(handle.cast()) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limits` is the structure this class names, with its size.
        let set = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        // SAFETY: both handles are open for the whole call.
        if set == 0 || unsafe { AssignProcessToJobObject(handle, child.as_raw_handle().cast()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Ends every process in it at once.
    pub fn end(&self) -> io::Result<()> {
        // SAFETY: the handle is open for the whole call.
        if unsafe { TerminateJobObject(self.0.as_raw_handle().cast(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    /// A program that stays for a while and is on every Windows.
    fn stays() -> Child {
        Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_process_is_alive_until_it_ends() {
        let mut child = stays();
        let pid = child.id();
        assert!(alive(pid) && alive(std::process::id()));
        let seen = std::thread::spawn(move || ended(pid));
        child.kill().unwrap();
        seen.join().unwrap().unwrap();
        // `child` still holds a handle: the process is there and has ended.
        assert!(!alive(pid));
        drop(child);
    }

    #[test]
    fn a_job_ends_its_child_when_told_and_when_dropped() {
        let mut child = stays();
        Job::of(&child).unwrap().end().unwrap();
        child.wait().unwrap();
        let mut child = stays();
        drop(Job::of(&child).unwrap());
        child.wait().unwrap();
    }
}
