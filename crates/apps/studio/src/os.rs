//! What Studio asks of the system it runs on, where each has its own way:
//! a file opened or shown in its folder, a program looked for by name, a
//! child ended with all it started, and on Windows the calls that stand in
//! for the Mac's Keychain, accessibility settings and memory pressure
//! (docs/apps/app/windows.md, "Studio").

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// The files a program called `name` may be: `NAME.exe` and the `NAME.cmd`
/// npm and VS Code install on Windows, `NAME` elsewhere.
pub fn program_files(name: &str) -> Vec<String> {
    let extensions: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    extensions.iter().map(|e| format!("{name}{e}")).collect()
}

/// The first of `dirs` holding the program `name`.
pub fn find_program(name: &str, dirs: &[PathBuf], is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let files = program_files(name);
    dirs.iter().flat_map(|d| files.iter().map(move |f| d.join(f))).find(|p| is_file(p))
}

/// The program `name` on the `PATH`.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    find_program(name, &dirs, Path::is_file)
}

/// The command that opens `path` in the app its kind has.
fn opener(path: &Path) -> Command {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("explorer.exe");
        cmd.arg(for_explorer(path));
        cmd
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
        cmd.arg(path);
        cmd
    }
}

/// `path` as Explorer takes it: absolute, with backslashes alone and no
/// `\\?\` in front.
#[cfg(windows)]
fn for_explorer(path: &Path) -> PathBuf {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let text = full.to_string_lossy().replace('/', "\\");
    PathBuf::from(match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    })
}

/// Opens `path` in its app and waits for the opener's answer: a path that is
/// gone, an opener that does not run and one that refuses say why.
pub fn open(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("The file is gone".to_owned());
    }
    let out = opener(path).output().map_err(|e| format!("the opener did not run: {e}"))?;
    // Explorer hands the file on and exits with 1 whatever came of it.
    answer(out.status.success() || cfg!(windows), out.status.code(), &String::from_utf8_lossy(&out.stderr))
}

/// What the opener's exit means: nothing when it succeeded, else its own
/// first line, else its status.
fn answer(success: bool, code: Option<i32>, stderr: &str) -> Result<(), String> {
    if success {
        return Ok(());
    }
    match stderr.lines().map(str::trim).find(|l| !l.is_empty()) {
        Some(line) => Err(line.to_owned()),
        None => Err(match code {
            Some(c) => format!("the opener exited with status {c}"),
            None => "the opener was stopped by a signal".to_owned(),
        }),
    }
}

/// Shows `path` picked out in its folder: in the Finder, in Explorer, or the
/// folder alone on Linux.
pub fn reveal(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut cmd = Command::new("open");
        cmd.arg("-R").arg(path);
        cmd
    };
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("explorer.exe");
        // Explorer reads its line itself: the quotes go round the path and
        // not round the whole argument, as `arg` would put them.
        cmd.raw_arg(format!("/select,\"{}\"", for_explorer(path).display()));
        cmd
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut cmd = opener(path.parent().unwrap_or(path));
    cmd.spawn().map(|_| ())
}

/// Everything a child starts, to be ended with it: its process group, or on
/// Windows its job.
#[derive(Debug)]
pub struct Tree {
    /// `None` when Windows gave none: the child alone is ended then.
    #[cfg(windows)]
    job: Option<agent_proto::process::Job>,
}

impl Tree {
    /// Starts `cmd` at the head of a tree of its own.
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, Tree)> {
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(cmd, 0);
        let child = cmd.spawn()?;
        let tree = Tree {
            #[cfg(windows)]
            job: agent_proto::process::Job::of(&child).ok(),
        };
        Ok((child, tree))
    }

    /// Ends all of it at once. `child` is its head, not yet reaped: its id
    /// is no other process's.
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
pub use windows::{Secrets, animations_off, memory_is_short, random};

#[cfg(windows)]
mod windows {
    use std::io;

    use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
    };
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};

    /// Fills `bytes` from the system's random source.
    pub fn random(bytes: &mut [u8]) -> io::Result<()> {
        // SAFETY: the buffer is `bytes`, with its length; no algorithm is
        // named, as the flag asks.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status < 0 {
            return Err(io::Error::other(format!("no random bytes from Windows ({status:#x})")));
        }
        Ok(())
    }

    /// Settings > Accessibility > Visual effects > Animation effects is off.
    pub fn animations_off() -> bool {
        let mut on: i32 = 1;
        // SAFETY: this action writes one BOOL where it is told to.
        let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
        read != 0 && on == 0
    }

    /// Nine tenths of the machine's memory is in use.
    pub fn memory_is_short() -> bool {
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: `m` says its own size, as the call needs.
        unsafe { GlobalMemoryStatusEx(&mut m) != 0 && m.dwMemoryLoad >= 90 }
    }

    /// Windows Credential Manager's generic credentials, by name.
    pub struct Secrets;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Text kept in a credential: `cmdkey` and Credential Manager's own
    /// window write UTF-16, [`Secrets::set`] bytes with no zero among them.
    pub(super) fn text(blob: &[u8]) -> Option<String> {
        if blob.contains(&0) {
            let units: Vec<u16> = blob.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            return String::from_utf16(&units).ok();
        }
        String::from_utf8(blob.to_vec()).ok()
    }

    impl Secrets {
        /// What is kept as `name`; `None` when nothing is.
        pub fn get(name: &str) -> io::Result<Option<String>> {
            let name = wide(name);
            let mut found: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: `name` ends in a zero, and `found` is written only
            // when the call succeeds.
            if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
                let e = io::Error::last_os_error();
                return if e.raw_os_error() == Some(ERROR_NOT_FOUND as i32) { Ok(None) } else { Err(e) };
            }
            // SAFETY: the credential is whole until `CredFree`, after which
            // it is not read; a blob of no bytes may have no pointer.
            let value = unsafe {
                let c = &*found;
                let blob = if c.CredentialBlob.is_null() {
                    &[0u8; 0][..]
                } else {
                    std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
                };
                let value = text(blob);
                CredFree(found.cast());
                value
            };
            Ok(value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()))
        }

        /// Keeps `value` as `name` for this user of this computer.
        pub fn set(name: &str, value: &str) -> io::Result<()> {
            let (mut name, mut user, mut blob) = (wide(name), wide("ick"), value.as_bytes().to_vec());
            let credential = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: name.as_mut_ptr(),
                UserName: user.as_mut_ptr(),
                CredentialBlob: blob.as_mut_ptr(),
                CredentialBlobSize: blob.len() as u32,
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                ..Default::default()
            };
            // SAFETY: every pointer in it is to a buffer that outlives the call.
            if unsafe { CredWriteW(&credential, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// Forgets `name`. Nothing kept is as good as forgotten.
        pub fn clear(name: &str) -> io::Result<()> {
            let name = wide(name);
            // SAFETY: `name` ends in a zero.
            if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(ERROR_NOT_FOUND as i32) {
                    return Err(e);
                }
            }
            Ok(())
        }
    }
}

/// The Windows clipboard's picture, as the `PNG` that browsers, Office and
/// the Snipping Tool give and take.
#[cfg(windows)]
pub mod pasteboard {
    use windows_sys::Win32::Foundation::{GlobalFree, HANDLE};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
        RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

    /// The clipboard, open until this is dropped. Another app may have it.
    struct Open;

    impl Open {
        fn new() -> Option<Open> {
            // SAFETY: no window has to own it.
            (unsafe { OpenClipboard(std::ptr::null_mut()) } != 0).then_some(Open)
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: this thread opened it.
            unsafe { CloseClipboard() };
        }
    }

    fn png() -> Option<u32> {
        // SAFETY: the name ends in a zero.
        let format = unsafe { RegisterClipboardFormatW(windows_sys::core::w!("PNG")) };
        (format != 0).then_some(format)
    }

    /// How often something was copied, in any app.
    pub fn count() -> Option<isize> {
        // SAFETY: a plain getter.
        Some(unsafe { GetClipboardSequenceNumber() } as isize)
    }

    /// Puts a PNG's bytes there, and answers the count after it.
    pub fn put(bytes: &[u8]) -> Option<isize> {
        let format = png()?;
        // SAFETY: the memory is `bytes.len()` long and written only while
        // locked. The clipboard owns it once it took it, and it is freed
        // here when it did not.
        let took = unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            if memory.is_null() {
                return None;
            }
            let to = GlobalLock(memory);
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast::<u8>(), bytes.len());
                GlobalUnlock(memory);
            }
            let open = if to.is_null() { None } else { Open::new() };
            let took = open.is_some() && EmptyClipboard() != 0 && !SetClipboardData(format, memory as HANDLE).is_null();
            if !took {
                GlobalFree(memory);
            }
            took
        };
        took.then(count).flatten()
    }

    /// The PNG that is there.
    pub fn take() -> Option<Vec<u8>> {
        let format = png()?;
        let _open = Open::new()?;
        // SAFETY: the clipboard keeps the memory while it is open, and it is
        // read only while locked, for the length it has.
        unsafe {
            let memory = GetClipboardData(format);
            if memory.is_null() {
                return None;
            }
            let from = GlobalLock(memory);
            if from.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(from.cast::<u8>(), GlobalSize(memory)).to_vec();
            GlobalUnlock(memory);
            Some(bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_looked_for_by_the_names_this_system_gives_it() {
        let dirs = [PathBuf::from("a"), PathBuf::from("b")];
        let file = if cfg!(windows) { "code.cmd" } else { "code" };
        let there = dirs[1].join(file);
        assert_eq!(find_program("code", &dirs, |p| p == there), Some(there.clone()));
        assert_eq!(find_program("code", &dirs, |_| false), None);
    }

    #[test]
    fn a_missing_file_is_not_handed_to_the_opener() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(open(&dir.path().join("gone.txt")), Err("The file is gone".to_owned()));
    }

    #[test]
    fn an_openers_answer_is_its_own_words_or_its_status() {
        assert_eq!(answer(true, Some(0), "noise"), Ok(()));
        assert_eq!(answer(false, Some(1), "\n No application knows how to open it.\n"), Err("No application knows how to open it.".into()));
        assert_eq!(answer(false, Some(2), ""), Err("the opener exited with status 2".into()));
        assert_eq!(answer(false, None, ""), Err("the opener was stopped by a signal".into()));
    }

    #[cfg(windows)]
    #[test]
    fn explorer_gets_plain_paths() {
        assert_eq!(for_explorer(Path::new(r"\\?\C:\a b/c.txt")), PathBuf::from(r"C:\a b\c.txt"));
        assert_eq!(for_explorer(Path::new(r"\\?\UNC\host\share\c.txt")), PathBuf::from(r"\\host\share\c.txt"));
    }

    #[cfg(windows)]
    #[test]
    fn a_secret_is_kept_read_and_forgotten() {
        let name = format!("ick-test-{}", std::process::id());
        assert_eq!(Secrets::get(&name).unwrap(), None);
        Secrets::set(&name, "not-a-key").unwrap();
        assert_eq!(Secrets::get(&name).unwrap().as_deref(), Some("not-a-key"));
        Secrets::clear(&name).unwrap();
        Secrets::clear(&name).unwrap();
        assert_eq!(Secrets::get(&name).unwrap(), None);
        let typed: Vec<u8> = "abc".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(windows::text(&typed).as_deref(), Some("abc"));
    }

    #[cfg(windows)]
    #[test]
    fn random_bytes_differ() {
        let (mut a, mut b) = ([0u8; 16], [0u8; 16]);
        random(&mut a).unwrap();
        random(&mut b).unwrap();
        assert_ne!(a, b);
    }
}
