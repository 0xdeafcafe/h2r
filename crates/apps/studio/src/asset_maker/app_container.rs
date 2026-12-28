//! Windows' sandbox for a generator (docs/apps/studio/asset-makers.md, "The
//! sandbox"): an AppContainer inside a job.
//!
//! The container is what keeps it in: its process may open only what names
//! the container's own SID or every app's, so it reads Windows and the
//! installed programs, none of the user's files, and writes nowhere but the
//! folder made for the run. It is given no capability, and the network is
//! one. The job ends it, holds its memory, and lets it start no program. A
//! job alone would limit neither files nor network, and a low integrity
//! level alone would let it read everything and call out.
//!
//! Every step must work, or the program does not run.
use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
use windows_sys::Win32::Security::{FreeSid, PSID, SECURITY_CAPABILITIES};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};

/// The container's name. One for every run: each run's folder is its own,
/// and goes with it.
const NAME: &str = "h2recomp.make";
/// The most memory a run may hold.
const MEMORY: usize = 2 << 30;
/// How much of what it prints is read.
const PRINTED: u64 = 1 << 20;

/// What a run printed, and whether it exited 0.
pub(super) struct Ended {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `bin` in the sandbox; `None` when it was ended at `limit`.
///
/// It runs in a new folder in `dir`, which an argument that names `dir`, or
/// a file in it, names instead; `made`, the files it may leave, are copied
/// back. The new folder is empty when the container is let in, so nothing an
/// earlier run left in `dir`, a link out of it say, is let in too.
pub(super) fn run(bin: &Path, args: &[String], dir: &Path, made: &[&str], limit: Duration) -> io::Result<Option<Ended>> {
    let container = Container::open()?;
    let home = tempfile::Builder::new().prefix(".run-").tempdir_in(dir)?;
    let home = home.path();
    container.let_into(home)?;
    // Copied, not moved: a new file takes the folder's permissions.
    let program = home.join("gen.exe");
    std::fs::copy(bin, &program)?;
    let mut line = quoted(program.as_os_str())?;
    for arg in args {
        let arg = match Path::new(arg).strip_prefix(dir) {
            Ok(inside) if inside.as_os_str().is_empty() => home.into(),
            Ok(inside) => {
                let there = home.join(inside);
                if dir.join(inside).is_file() {
                    std::fs::copy(dir.join(inside), &there)?;
                }
                there.into_os_string()
            }
            Err(_) => arg.into(),
        };
        line.push(b' '.into());
        line.extend(quoted(&arg)?);
    }
    line.push(0);

    // Outside its folder: it is given the open files, not their names.
    let printed = tempfile::Builder::new().prefix(".said-").tempdir_in(dir)?;
    let (out, err) = (printed.path().join("out"), printed.path().join("err"));
    let ok = {
        let files = [File::create(&out)?, File::create(&err)?];
        start(&container, &program, line, home, &files)?.wait(limit)?
    };
    let Some(ok) = ok else { return Ok(None) };
    for name in made {
        let left = home.join(name);
        // A file of its own, not a link to another.
        if let Ok(file) = std::fs::symlink_metadata(&left)
            && file.is_file()
        {
            if file.len() > super::code::MAX_OUTPUT {
                return Err(io::Error::other(format!("{name} is {} bytes, over the {} cap", file.len(), super::code::MAX_OUTPUT)));
            }
            std::fs::copy(&left, dir.join(name))?;
        }
    }
    let read = |path: &Path| -> io::Result<String> {
        let mut bytes = Vec::new();
        File::open(path)?.take(PRINTED).read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    Ok(Some(Ended { ok, stdout: read(&out)?, stderr: read(&err)? }))
}

struct Container(PSID);

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: the SID was given to this value by the calls in `open`.
        unsafe { FreeSid(self.0) };
    }
}

impl Container {
    fn open() -> io::Result<Container> {
        /// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`.
        const EXISTS: i32 = 0x8007_00b7_u32 as i32;
        let name = wide(NAME);
        let says = wide("ick's generators");
        let mut sid: PSID = null_mut();
        // SAFETY: strings that end in a nul, no capabilities, and a place for the SID.
        let mut made = unsafe { CreateAppContainerProfile(name.as_ptr(), says.as_ptr(), says.as_ptr(), null(), 0, &mut sid) };
        if made == EXISTS {
            // SAFETY: as above.
            made = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
        }
        if made < 0 || sid.is_null() {
            return Err(io::Error::other(format!("Windows made no AppContainer ({made:#010x})")));
        }
        Ok(Container(sid))
    }

    /// Lets the container read, write and run what is made in `dir` from
    /// here on. The disposable folder takes the same integrity level as the
    /// container so its files can be written.
    fn let_into(&self, dir: &Path) -> io::Result<()> {
        let mut text = null_mut();
        // SAFETY: a valid SID and a place for the string.
        if unsafe { ConvertSidToStringSidW(self.0, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call above made a string that ends in a nul; it is
        // read once and freed once.
        let sid = unsafe {
            let len = (0..).take_while(|i| *text.add(*i) != 0).count();
            let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            sid
        };
        let done = Command::new(system_root().join("System32").join("icacls.exe"))
            .arg(dir)
            .arg("/grant")
            .arg(format!("*{sid}:(OI)(CI)M"))
            .args(["/setintegritylevel", "(OI)(CI)L"])
            .arg("/Q")
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if done.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("icacls did not let the sandbox into {}: {}", dir.display(), String::from_utf8_lossy(&done.stderr).trim())))
        }
    }
}

struct Running {
    process: OwnedHandle,
    job: OwnedHandle,
}

impl Running {
    /// Whether it exited 0; `None` when it was ended at `limit`.
    fn wait(self, limit: Duration) -> io::Result<Option<bool>> {
        let process = self.process.as_raw_handle().cast();
        // SAFETY: both handles are open until this returns.
        unsafe {
            match WaitForSingleObject(process, limit.as_millis() as u32) {
                WAIT_OBJECT_0 => {}
                WAIT_TIMEOUT => {
                    check(TerminateJobObject(self.job.as_raw_handle().cast(), 1))?;
                    // Its files are free once it has gone.
                    WaitForSingleObject(process, 5000);
                    return Ok(None);
                }
                _ => return Err(io::Error::last_os_error()),
            }
            let mut code = 0;
            check(GetExitCodeProcess(process, &mut code))?;
            Ok(Some(code == 0))
        }
    }
}

/// Starts `program` in the container and the job. It runs nothing before it
/// is in both.
fn start(container: &Container, program: &Path, mut line: Vec<u16>, home: &Path, printed: &[File; 2]) -> io::Result<Running> {
    let job = job()?;
    let input = File::open(r"\\.\NUL")?;
    let handles: [HANDLE; 3] = [
        input.as_raw_handle().cast(),
        printed[0].as_raw_handle().cast(),
        printed[1].as_raw_handle().cast(),
    ];
    for handle in handles {
        // SAFETY: the file is open for as long as this function runs.
        check(unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
    }
    let capabilities = SECURITY_CAPABILITIES { AppContainerSid: container.0, ..Default::default() };
    let mut attributes = Attributes::of(2)?;
    // SAFETY: both values outlive the process's creation below.
    unsafe {
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
    }
    let mut startup = STARTUPINFOEXW { lpAttributeList: attributes.list(), ..Default::default() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = handles[0];
    startup.StartupInfo.hStdOutput = handles[1];
    startup.StartupInfo.hStdError = handles[2];
    let program = wide(program);
    // CreateProcessW uses LOCALAPPDATA to locate the AppContainer profile
    // before redirecting it for the child.
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is needed to start the AppContainer"))?;
    let environment = environment(home, Path::new(&local_app_data));
    let home = wide(home);
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: every string ends in a nul, the environment in two, the
    // command line may be written to, and the structures are what the flags
    // say they are.
    check(unsafe {
        CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_SUSPENDED | DETACHED_PROCESS | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            environment.as_ptr().cast(),
            home.as_ptr(),
            &startup.StartupInfo,
            &mut made,
        )
    })?;
    // SAFETY: the call above gave both handles to the caller.
    let (process, thread) =
        unsafe { (OwnedHandle::from_raw_handle(made.hProcess.cast()), OwnedHandle::from_raw_handle(made.hThread.cast())) };
    // SAFETY: the three handles are open.
    unsafe {
        let held = check(AssignProcessToJobObject(job.as_raw_handle().cast(), made.hProcess));
        let runs = held.and_then(|()| match ResumeThread(thread.as_raw_handle().cast()) {
            u32::MAX => Err(io::Error::last_os_error()),
            _ => Ok(()),
        });
        if let Err(e) = runs {
            TerminateProcess(made.hProcess, 1);
            return Err(e);
        }
    }
    Ok(Running { process, job })
}

/// A job of one process, held to [`MEMORY`], that ends with its handle.
fn job() -> io::Result<OwnedHandle> {
    // SAFETY: both arguments may be null: no name and default security.
    let handle = unsafe { CreateJobObjectW(null(), null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `CreateJobObjectW` gave this handle to the caller.
    let job = unsafe { OwnedHandle::from_raw_handle(handle.cast()) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_JOB_MEMORY;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.JobMemoryLimit = MEMORY;
    // SAFETY: `limits` is the structure this class names, with its size.
    check(unsafe {
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast::<c_void>(),
            size_of_val(&limits) as u32,
        )
    })?;
    Ok(job)
}

/// The list of what a new process is given beside the usual.
struct Attributes(Vec<usize>);

impl Attributes {
    fn of(count: u32) -> io::Result<Attributes> {
        let mut size = 0;
        // SAFETY: with no list it only says how much room one takes.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: as much room as it asked for.
        check(unsafe { InitializeProcThreadAttributeList(room.as_mut_ptr().cast(), count, 0, &mut size) })?;
        Ok(Attributes(room))
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }

    /// # Safety
    /// The list keeps `value`'s address: it must live as long as the list is
    /// used, and be what `attribute` takes.
    unsafe fn set<T>(&mut self, attribute: u32, value: &T) -> io::Result<()> {
        // SAFETY: the caller's.
        check(unsafe {
            UpdateProcThreadAttribute(
                self.list(),
                0,
                attribute as usize,
                std::ptr::from_ref(value).cast(),
                size_of::<T>(),
                null_mut(),
                null(),
            )
        })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: `of` initialised the list.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

fn check(done: i32) -> io::Result<()> {
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn system_root() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from)
}

/// The variables Windows and the generator need, sorted by name. Each
/// `NAME=value` ends in a nul, followed by one more at the end of the block.
fn environment(home: &Path, local_app_data: &Path) -> Vec<u16> {
    let root = system_root();
    let mut block = Vec::new();
    for (name, value) in [
        ("HOME", home),
        ("LOCALAPPDATA", local_app_data),
        ("SystemRoot", root.as_path()),
        ("TEMP", home),
        ("TMP", home),
        ("USERPROFILE", home),
    ] {
        block.extend(format!("{name}=").encode_utf16());
        block.extend(wide(value));
    }
    block.push(0);
    block
}

/// `text` as one argument of a command line. The few a program would read
/// in another way are refused.
fn quoted(text: &OsStr) -> io::Result<Vec<u16>> {
    const QUOTE: u16 = b'"' as u16;
    let units: Vec<u16> = text.encode_wide().collect();
    if units.contains(&QUOTE) || units.contains(&0) || units.last() == Some(&u16::from(b'\\')) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{text:?} cannot be an argument")));
    }
    Ok([QUOTE].into_iter().chain(units).chain([QUOTE]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_is_quoted_whole_or_refused() {
        let text = String::from_utf16(&quoted(OsStr::new(r"C:\a folder\params.json")).unwrap()).unwrap();
        assert_eq!(text, "\"C:\\a folder\\params.json\"");
        assert!(quoted(OsStr::new("a\" --out")).is_err());
        assert!(quoted(OsStr::new(r"C:\")).is_err());
    }

    #[test]
    fn the_environment_is_its_own() {
        let block = String::from_utf16(&environment(Path::new(r"C:\run"), Path::new(r"C:\profile\AppData\Local"))).unwrap();
        assert!(block.starts_with("HOME=C:\\run\0LOCALAPPDATA=C:\\profile\\AppData\\Local\0SystemRoot="));
        assert!(block.ends_with("USERPROFILE=C:\\run\0\0"));
        assert!(!block.contains("PATH="));
    }
}
