//! Files and links outside the app.

use std::path::Path;

/// Opens a web page in the browser, in a tab of its own.
pub fn open_link(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(format!("{url} is not a link to a web page"));
    }
    crate::outside_to(|| format!("open {url}"))?;
    crate::sys::open(url)
}

/// Opens a page of macOS's own System Settings, by its address.
pub fn open_settings(page: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") || !page.starts_with("x-apple.systempreferences:") {
        return Err(format!("{page} is not a page of this computer's settings"));
    }
    crate::outside_to(|| format!("open {page}"))?;
    crate::sys::open(page)
}

/// Opens `path` in the app its kind belongs to, and waits for the answer: a
/// file that is gone, or that no app opens, says so.
pub fn open(path: &Path) -> Result<(), String> {
    crate::can(crate::Offer::OpenFile)?;
    if !path.exists() {
        return Err("The file is gone".into());
    }
    crate::outside_to(|| format!("open {}", path.display()))?;
    crate::sys::open(&path.to_string_lossy())
}

/// Shows `path` in the file manager, picked where it can be.
pub fn reveal(path: &Path) -> Result<(), String> {
    crate::can(crate::Offer::Reveal)?;
    crate::outside_to(|| format!("reveal {}", path.display()))?;
    crate::sys::reveal(path)
}

/// Bytes this user can still write to the disk that holds `path`, or the
/// nearest folder above it that is there. `None` where the system does not say.
pub fn room(path: &Path) -> Option<u64> {
    path.ancestors().find(|at| at.exists()).and_then(room_at)
}

#[cfg(unix)]
fn room_at(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: all zeroes is a `statvfs`, which the call fills in.
    let mut disk: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a path that ends in 0, and a structure of the type it writes.
    if unsafe { libc::statvfs(path.as_ptr(), &mut disk) } != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)] // the two are of other sizes elsewhere
    Some((disk.f_bavail as u64).saturating_mul(disk.f_frsize as u64))
}

#[cfg(windows)]
fn room_at(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: a path that ends in 0, a number to write, and two not asked for.
    let done = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(path.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (done != 0).then_some(free)
}

#[cfg(not(any(unix, windows)))]
fn room_at(_: &Path) -> Option<u64> {
    None
}

/// Runs a program of the system's that opens something, and reads its answer.
#[allow(dead_code)] // Windows and the browser have calls for it
pub(crate) fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let out = std::process::Command::new(program).args(args).output().map_err(|e| format!("{program} did not run: {e}"))?;
    answer(program, out.status.success(), out.status.code(), &String::from_utf8_lossy(&out.stderr))
}

/// What a program's exit means: nothing when it succeeded, else its own first
/// line, else its status.
fn answer(program: &str, success: bool, code: Option<i32>, stderr: &str) -> Result<(), String> {
    if success {
        return Ok(());
    }
    match (stderr.lines().map(str::trim).find(|l| !l.is_empty()), code) {
        (Some(line), _) => Err(line.to_owned()),
        (None, Some(code)) => Err(format!("{program} exited with status {code}")),
        (None, None) => Err(format!("{program} was stopped by a signal")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_a_web_page_and_nothing_else() {
        for not in ["file:///etc/passwd", "/bin/sh", "javascript:alert(1)", ""] {
            assert!(open_link(not).is_err(), "{not}");
        }
    }

    /// Would fail if a page were opened by a test that presses its link, or
    /// if the test were not told that it was asked for.
    #[test]
    fn a_link_that_is_turned_away_is_told_once() {
        crate::keep_apart();
        crate::turned_away();
        assert!(open_link("https://example.com").is_err());
        assert_eq!(crate::turned_away(), ["open https://example.com"]);
        assert!(crate::turned_away().is_empty());
        crate::APART.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    #[test]
    fn the_disk_says_what_is_free_of_a_folder_still_to_be_made() {
        let here = room(&std::env::temp_dir()).expect("a disk");
        assert!(here > 0);
        assert!(room(&std::env::temp_dir().join("not/made/yet")).is_some());
    }

    #[test]
    fn a_file_that_is_gone_says_so() {
        assert_eq!(open(Path::new("/no/such/file")).unwrap_err(), "The file is gone");
    }

    #[test]
    fn the_openers_answer_is_its_own_first_line() {
        assert_eq!(answer("open", true, Some(0), "noise"), Ok(()));
        assert_eq!(answer("open", false, Some(1), "\nNo application knows how to open it.\nmore"), Err("No application knows how to open it.".into()));
        assert_eq!(answer("open", false, Some(3), ""), Err("open exited with status 3".into()));
        assert_eq!(answer("open", false, None, " "), Err("open was stopped by a signal".into()));
    }
}
