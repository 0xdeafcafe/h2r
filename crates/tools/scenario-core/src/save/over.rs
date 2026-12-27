//! A copy written over a clone of a file much like it.
//!
//! ```text
//!  like.map ── clone (no room of its own) ──> out
//!  the map's bytes ── the blocks that differ ──> out
//! ```
//!
//! A play copy is a whole map with a few kilobytes changed. On a file system
//! that shares blocks between files (APFS) only the changed ones then take
//! room. The bytes are those of a plain write whatever the clone held.

use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;

/// What is compared and written at once: a block of APFS.
const BLOCK: usize = 4096;

/// `tmp`, an empty file of the caller's, made a clone of `like`: `None`
/// where a file does not share blocks with its copy, or `like` cannot be
/// read. `tmp` may then be gone or hold part of a copy.
pub(super) fn cloned(like: &Path, tmp: &Path) -> Option<File> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // `std::fs::copy` clones on APFS, within a volume. Elsewhere it copies
    // every byte, which the write itself does better.
    if !cfg!(target_os = "macos") {
        return None;
    }
    let from = std::fs::metadata(like).ok()?;
    if !from.is_file() || from.dev() != std::fs::metadata(tmp).ok()?.dev() {
        return None;
    }
    // A clone takes a name nothing has.
    std::fs::remove_file(tmp).ok()?;
    std::fs::copy(like, tmp).ok()?;
    // It takes the permissions too, a read-only map's included.
    std::fs::set_permissions(tmp, std::fs::Permissions::from_mode(0o644)).ok()?;
    File::options().read(true).write(true).open(tmp).ok()
}

/// Writes only the blocks a file does not hold yet.
pub(super) struct Over {
    file: File,
    at: u64,
    /// The bytes the file held at first.
    held: u64,
    seen: Vec<u8>,
}

impl Over {
    pub(super) fn new(file: File) -> io::Result<Self> {
        let held = file.metadata()?.len();
        Ok(Self {
            file,
            at: 0,
            held,
            seen: vec![0; BLOCK],
        })
    }

    /// The file, cut to the `len` bytes that were written.
    pub(super) fn finish(self, len: u64) -> io::Result<File> {
        self.file.set_len(len)?;
        Ok(self.file)
    }

    fn holds(&mut self, part: &[u8]) -> bool {
        let seen = &mut self.seen[..part.len()];
        self.at + part.len() as u64 <= self.held
            && self.file.read_exact_at(seen, self.at).is_ok()
            && seen == part
    }
}

impl Write for Over {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut rest = bytes;
        while !rest.is_empty() {
            let room = BLOCK - (self.at % BLOCK as u64) as usize;
            let (part, after) = rest.split_at(room.min(rest.len()));
            if !self.holds(part) {
                self.file.write_all_at(part, self.at)?;
            }
            self.at += part.len() as u64;
            rest = after;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Over {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(d) => self.at.checked_add_signed(d),
            SeekFrom::End(d) => self.file.metadata()?.len().checked_add_signed(d),
        };
        self.at = at.ok_or_else(|| io::Error::other("seek before the start"))?;
        Ok(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of its own, removed on drop.
    struct Temp(std::path::PathBuf);
    impl Temp {
        fn new(name: &str, bytes: &[u8]) -> Self {
            let name = format!("scenario-edit-over-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, bytes).unwrap();
            Self(path)
        }
        fn open(&self) -> File {
            File::options()
                .read(true)
                .write(true)
                .open(&self.0)
                .unwrap()
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// The bytes come out as written, over a file that was longer, shorter
    /// or altogether different, in writes that fall across the blocks.
    #[test]
    fn the_bytes_are_those_written_whatever_was_there() {
        let wanted: Vec<u8> = (0..3 * BLOCK + 700).map(|n| (n / 7) as u8).collect();
        let mut changed = wanted.clone();
        changed[BLOCK + 5] ^= 1;
        let longer = [&changed[..], &[9; 5000]].concat();
        let held: [&[u8]; 5] = [&changed, &longer, &wanted[..100], &[], &[3; 20_000]];
        for (n, held) in held.into_iter().enumerate() {
            let temp = Temp::new(&format!("bytes-{n}"), held);
            let mut over = Over::new(temp.open()).unwrap();
            for part in wanted.chunks(1000) {
                over.write_all(part).unwrap();
            }
            // A header patched last, as the map's checksum is.
            over.seek(SeekFrom::Start(4)).unwrap();
            over.write_all(&wanted[4..8]).unwrap();
            over.finish(wanted.len() as u64).unwrap();
            assert_eq!(std::fs::read(&temp.0).unwrap(), wanted, "over file {n}");
        }
    }
}
