//! Writing the store's raw files (docs/tools/workspace/asset-store.md, "Runtime
//! assembly"): `raw/<hh>/<sha256>`, each named by the hash of its bytes.
//!
//! A level has thousands of them, and nothing reads one until the image that
//! names it is there. So a raw file is handed to the drive ([`to_drive`]), and
//! only the image is waited for: its skeleton is written with a full flush
//! (`content::store::write_atomic`), which takes everything handed over
//! before it, and its extent table comes last. A power cut leaves either an
//! image whose raw files are whole, or no image. What it can leave under a
//! raw file's name is then a file nothing names, and [`keep`] compares the
//! bytes of a file it finds, so one cut short or zeroed is written again.
use std::borrow::Cow;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TrySendError, sync_channel};
use std::sync::{Mutex, MutexGuard};

use content_hash::Sha256;

/// Where `raw_root` keeps the raw file `hash`.
pub fn path_of(raw_root: &Path, hash: &str) -> PathBuf {
    raw_root.join(&hash[..2]).join(hash)
}

/// Keeps `bytes` in `raw_root` under their hash, which it gives (hex). The
/// file may still be in the drive's own cache: see the module's top.
pub fn keep(raw_root: &Path, bytes: &[u8]) -> Result<String, String> {
    let hash = Sha256::of(bytes).to_string();
    keep_as(raw_root, &hash, bytes)?;
    Ok(hash)
}

fn keep_as(raw_root: &Path, hash: &str, bytes: &[u8]) -> Result<(), String> {
    let path = path_of(raw_root, hash);
    if holds(&path, bytes) {
        return Ok(());
    }
    content::store::write_atomic_with(&path, bytes, to_drive).map_err(|e| format!("storing raw {hash}: {e}"))
}

/// Whether the file at `path` is `bytes`, and is with the drive: another
/// writer may have left it to the system.
fn holds(path: &Path, bytes: &[u8]) -> bool {
    let Ok(mut file) = hostfs::File::open(path) else { return false };
    if file.metadata().map_or(true, |m| m.len() != bytes.len() as u64) {
        return false;
    }
    let mut chunk = vec![0; bytes.len().min(256 << 10)];
    for part in bytes.chunks(chunk.len().max(1)) {
        let read = &mut chunk[..part.len()];
        if file.read_exact(read).is_err() || read != part {
            return false;
        }
    }
    to_drive(&file).is_ok()
}

/// Hands what was written of `file` to the drive. `File::sync_all` also has a
/// Mac's drive empty its cache (`F_FULLFSYNC`), some 5 ms a file.
fn to_drive(file: &hostfs::File) -> io::Result<()> {
    #[cfg(target_vendor = "apple")]
    return rustix::fs::fsync(file).map_err(io::Error::from);
    #[cfg(not(target_vendor = "apple"))]
    return file.sync_all();
}

/// A raw file's hash and its bytes.
type Raw<'a> = (String, Cow<'a, [u8]>);

/// Runs `make`, which hands over raw resources one at a time and gets the hash
/// of each, and has them all kept ([`keep`]) when it returns. The first that
/// is not kept is the error.
///
/// The files are written side by side, on as many threads as a background job
/// may have ([`background::workers`]), the caller's among them. Few resources
/// wait at once: with every thread at work the caller writes the next itself.
pub fn keep_all<'a, R>(
    raw_root: &Path,
    make: impl FnOnce(&mut dyn FnMut(Cow<'a, [u8]>) -> Result<String, String>) -> Result<R, String>,
) -> Result<R, String> {
    keep_all_on(background::workers() - 1, raw_root, make)
}

/// [`keep_all`] with `helpers` threads beside the caller's.
fn keep_all_on<'a, R>(
    helpers: usize,
    raw_root: &Path,
    make: impl FnOnce(&mut dyn FnMut(Cow<'a, [u8]>) -> Result<String, String>) -> Result<R, String>,
) -> Result<R, String> {
    // The browser has one thread, and may not ask for a scope of them.
    if helpers == 0 {
        return make(&mut |bytes| keep(raw_root, &bytes));
    }
    let (jobs, waiting) = sync_channel::<Raw<'a>>(2 * helpers);
    let waiting = Mutex::new(waiting);
    let wrong: Mutex<Option<String>> = Mutex::new(None);
    let write = |(hash, bytes): Raw<'_>| {
        if let Err(why) = keep_as(raw_root, &hash, &bytes) {
            lock(&wrong).get_or_insert(why);
        }
    };
    let write_waiting = || {
        while let Some(raw) = next(&waiting) {
            write(raw);
        }
    };
    let made = std::thread::scope(|scope| {
        // Owned here, so that a panic in `make` lets the helpers go too.
        let jobs = jobs;
        for n in 0..helpers {
            // One that does not start leaves its share to the others.
            let _ = background::spawn_scoped(scope, format!("raw-store-{n}"), write_waiting);
        }
        let made = make(&mut |bytes| {
            if let Some(why) = lock(&wrong).clone() {
                return Err(why);
            }
            let hash = Sha256::of(&bytes).to_string();
            if let Err(TrySendError::Full(raw) | TrySendError::Disconnected(raw)) = jobs.try_send((hash.clone(), bytes)) {
                write(raw);
            }
            Ok(hash)
        });
        drop(jobs);
        write_waiting();
        made
    });
    match wrong.into_inner().unwrap_or_else(|e| e.into_inner()) {
        Some(why) => Err(why),
        None => made,
    }
}

/// The next resource to write, waiting for one; `None` when no more come.
fn next<'a>(waiting: &Mutex<Receiver<Raw<'a>>>) -> Option<Raw<'a>> {
    lock(waiting).recv().ok()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let at = std::env::temp_dir().join(format!("raw-store-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            Self(at)
        }

        fn read(&self, hash: &str) -> Vec<u8> {
            std::fs::read(path_of(&self.0, hash)).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Resources of many lengths, one of them empty and two the same.
    fn resources() -> Vec<Vec<u8>> {
        let mut all: Vec<Vec<u8>> = (0..90u32).map(|n| (0..n * 37).map(|i| (i * 7 + n) as u8).collect()).collect();
        all.push(all[40].clone());
        all.push(vec![5; 700 << 10]);
        all
    }

    #[test]
    fn a_file_keeps_its_bytes_under_their_hash() {
        let dir = Folder::new("hash");
        let hash = keep(&dir.0, b"abc").unwrap();
        assert_eq!(hash, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(path_of(&dir.0, &hash), dir.0.join("ba").join(&hash));
        assert_eq!(dir.read(&hash), b"abc");
        let beside = std::fs::read_dir(dir.0.join("ba")).unwrap().count();
        assert_eq!(beside, 1, "no temporary file stays");
    }

    /// What a power cut can leave under the name: fewer bytes, none, or the
    /// whole length in zeros. A whole file is left alone.
    #[test]
    fn a_file_cut_short_or_zeroed_is_written_again() {
        let dir = Folder::new("cut");
        let whole: Vec<u8> = (0..600_000u32).map(|i| (i % 251) as u8 + 1).collect();
        let hash = keep(&dir.0, &whole).unwrap();
        let path = path_of(&dir.0, &hash);
        let mut tail = whole.clone();
        tail[599_000..].fill(0);
        for left in [whole[..4096].to_vec(), Vec::new(), vec![0; whole.len()], tail] {
            std::fs::write(&path, &left).unwrap();
            assert_eq!(keep(&dir.0, &whole).unwrap(), hash);
            assert!(dir.read(&hash) == whole);
        }
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        std::fs::File::options().append(true).open(&path).unwrap().set_modified(old).unwrap();
        keep(&dir.0, &whole).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), old, "a whole file is not written again");
    }

    #[test]
    fn side_by_side_gives_the_files_and_hashes_of_one_at_a_time() {
        let all = resources();
        let expected: Vec<String> = all.iter().map(|b| Sha256::of(b).to_string()).collect();
        for helpers in [0, 1, 4] {
            let dir = Folder::new(&format!("side-{helpers}"));
            let hashes = keep_all_on(helpers, &dir.0, |put| {
                all.iter().enumerate().map(|(i, b)| {
                    put(if i % 3 == 0 { Cow::Owned(b.clone()) } else { Cow::Borrowed(b.as_slice()) })
                }).collect::<Result<Vec<_>, _>>()
            }).unwrap();
            assert_eq!(hashes, expected, "{helpers} helpers");
            for (hash, bytes) in hashes.iter().zip(&all) {
                assert!(dir.read(hash) == *bytes, "{helpers} helpers");
            }
        }
    }

    #[test]
    fn a_file_that_cannot_be_written_is_an_error() {
        for helpers in [0, 3] {
            let dir = Folder::new(&format!("refused-{helpers}"));
            std::fs::write(&dir.0, b"a file where the folder goes").unwrap();
            let made = keep_all_on(helpers, &dir.0, |put| put(Cow::Borrowed(b"abc")));
            let why = made.unwrap_err();
            assert!(why.starts_with("storing raw ba7816bf"), "{why}");
            std::fs::remove_file(&dir.0).unwrap();
        }
    }
}
