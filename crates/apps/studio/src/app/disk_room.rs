//! The room there is on a disk.

use std::path::Path;

/// The bytes free for ick on the disk `path` is on, or on that of the
/// nearest folder over it that is there. None where that can't be told.
#[cfg(unix)]
pub(super) fn free(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let there = path.ancestors().find(|p| p.exists())?;
    let there = std::ffi::CString::new(there.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `there` is NUL-terminated and `st` is a valid out-pointer.
    if unsafe { libc::statvfs(there.as_ptr(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statvfs succeeded, so it filled `st`.
    let st = unsafe { st.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

#[cfg(not(unix))]
pub(super) fn free(_: &Path) -> Option<u64> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_still_to_be_made_is_on_the_disk_it_will_be_on() {
        let dir = std::env::temp_dir();
        assert!(free(&dir).is_some_and(|n| n > 0));
        assert!(free(&dir.join("not/there/yet")).is_some());
    }
}
