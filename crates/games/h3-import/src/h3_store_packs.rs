//! Texture pack files that share their pixels (docs/games/h3/import.md,
//! "Texture pack copies").
//!
//! A composed campaign writes one texture pack per collision slot of a
//! zone, and one per source BSP. Packs of one zone, and often a source pack
//! and a slot pack, hold the same maps: their files differ only in the
//! structure checksum, bytes 8 to 12 of the header
//! (`level_packs::texture_pack`). [`PackFiles::write`] remembers each pack
//! it wrote by a digest of every other byte. A later pack with the same
//! digest clones the earlier file to a temporary sibling (APFS
//! `clonefile`, so the two share their blocks; a plain copy on a volume or
//! system without clones), writes its own checksum into the clone and
//! renames it into place. Each slot and source keeps a file of its own,
//! since readers open packs by path.
//!
//! A write that fails names the pack's path and the OS error, and removes
//! only its own temporary file.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use level_packs::texture_pack::Pack;
use sha2::{Digest, Sha256};

/// The header bytes that hold a pack's structure checksum.
const CHECKSUM: std::ops::Range<usize> = 8..12;

/// The texture packs one import wrote, by the digest of their bytes
/// without the checksum. Shared by the level step's slot packs and the
/// deferred source packs ([`crate::h3_store_import`]).
#[derive(Default)]
pub struct PackFiles {
    written: Mutex<BTreeMap<[u8; 32], PathBuf>>,
}

/// How [`PackFiles::write`] wrote a pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    /// Every byte written.
    Full,
    /// Cloned from this earlier pack, its checksum replaced.
    Cloned(PathBuf),
}

impl PackFiles {
    /// Writes `pack` to `path`, making its directory: a clone of an earlier
    /// pack with the same bytes apart from the checksum, else in full.
    /// `Err` names `path` (and the clone's source) and the OS error.
    pub fn write(&self, pack: &Pack, path: &Path) -> Result<Written, String> {
        let bytes = pack.to_bytes().map_err(|e| format!("{}: {e}", path.display()))?;
        let digest = body_digest(&bytes);
        // The browser's file system has no clones: every pack is written.
        let from = if cfg!(target_arch = "wasm32") {
            None
        } else {
            self.lock().get(&digest).filter(|from| from.as_path() != path).cloned()
        };
        let how = match from {
            Some(from) => {
                clone_with_checksum(&from, path, &bytes)?;
                Written::Cloned(from)
            }
            None => {
                write_full(path, &bytes)?;
                Written::Full
            }
        };
        let mut written = self.lock();
        // The file at `path` is this pack now, whatever it was before.
        written.retain(|_, p| p.as_path() != path);
        written.insert(digest, path.to_owned());
        Ok(how)
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<[u8; 32], PathBuf>> {
        self.written.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The digest of every byte of a pack but its checksum.
fn body_digest(bytes: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(&bytes[..CHECKSUM.start.min(bytes.len())]);
    h.update(bytes.get(CHECKSUM.end..).unwrap_or_default());
    h.update((bytes.len() as u64).to_le_bytes());
    h.finalize().into()
}

/// The temporary sibling a pack is written to before it is renamed in.
fn temporary(path: &Path) -> PathBuf {
    path.with_extension("h2tp.tmp")
}

fn write_full(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = temporary(path);
    let written = (|| -> io::Result<()> {
        if let Some(dir) = path.parent() {
            hostfs::create_dir_all(dir)?;
        }
        hostfs::write(&tmp, bytes)?;
        hostfs::rename(&tmp, path)
    })();
    written.map_err(|e| {
        let _ = hostfs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// `from` cloned to a temporary sibling of `path`, `bytes`' checksum
/// written over its own, renamed to `path`.
fn clone_with_checksum(from: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::{Seek, SeekFrom, Write};
    let tmp = temporary(path);
    let written = (|| -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // A clone's target must not exist; a stale one is an earlier
        // failed write's.
        match std::fs::remove_file(&tmp) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        clone_file(from, &tmp)?;
        let mut f = std::fs::OpenOptions::new().write(true).open(&tmp)?;
        let len = f.metadata()?.len();
        if len != bytes.len() as u64 {
            return Err(io::Error::other(format!(
                "{} holds {len} bytes, the pack {}",
                from.display(),
                bytes.len()
            )));
        }
        f.seek(SeekFrom::Start(CHECKSUM.start as u64))?;
        f.write_all(&bytes[CHECKSUM])?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: cloning {}: {e}", path.display(), from.display())
    })
}

/// Clones `from` to the new file `to`: the two share their blocks until
/// one is written. A volume without clones copies.
#[cfg(target_vendor = "apple")]
#[allow(unsafe_code)]
fn clone_file(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let src = CString::new(from.as_os_str().as_bytes())?;
    let dst = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both are NUL-terminated paths that outlive the call.
    if unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) } == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::ENOTSUP | libc::EXDEV) => std::fs::copy(from, to).map(drop),
        _ => Err(e),
    }
}

#[cfg(not(target_vendor = "apple"))]
fn clone_file(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::copy(from, to).map(drop)
}
