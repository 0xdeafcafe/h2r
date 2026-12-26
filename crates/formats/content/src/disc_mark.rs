//! The mark on what is built from the player's own disc
//! (docs/apps/studio/structure-pack.md, "Built from your disc").
//!
//! A pack of structures holds the disc's geometry, so it never leaves the
//! player's machine. The mark is in the bytes: [`seal`] puts it before a
//! file's content and [`open`] reads nothing without it, so a file keeps it
//! through a copy, a new name or another package. A map built with such a
//! file carries [`MARK`] in its own bytes. [`Scanner`] finds it wherever it
//! is, so a map or a patch that holds a marked file is found too.
//!
//! It stops accidents and normal use. It does not stop someone who edits
//! the bytes on purpose.

use std::io::{self, Read};

/// Bytes no other file has: 16 of no meaning, then words for whoever finds
/// them in a file.
pub const MARK: [u8; 48] = *b"\xf7\x1c\x92\xe5\x0b\xd8\x43\xae\x9f\x26\xc1\x74\xfa\x3d\x88\x57H2: BUILT FROM YOUR DISC. KEEP.\n";

/// A way off the player's machine.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// A package or a map published to Live.
    Publish,
    /// A file sent to Live's store.
    Upload,
    /// A file or an archive Studio writes to hand on.
    Export,
    /// Another Mac, over the lab.
    Lab,
    /// The player's cloud saves.
    CloudSave,
    /// The player's own headset or Xbox.
    OwnDevice,
}

impl Way {
    /// Whether something marked may go this way. It keeps the mark.
    pub fn allowed(self) -> bool {
        self == Way::OwnDevice
    }

    fn done(self) -> &'static str {
        match self {
            Way::Publish => "published",
            Way::Upload => "uploaded",
            Way::Export => "exported",
            Way::Lab => "sent to another machine",
            Way::CloudSave => "kept in your cloud saves",
            Way::OwnDevice => "copied to your own device",
        }
    }
}

/// Something marked was about to leave.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{name} is built from your own disc, so it can't be {}. Share the recipe instead: other players build it from their own disc.",
    .way.done()
)]
pub struct Refused {
    pub name: String,
    pub way: Way,
}

/// A file that should have the mark and does not.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("it does not say it was built from a disc")]
pub struct Unmarked;

/// `content` as a marked file.
pub fn seal(content: &[u8]) -> Vec<u8> {
    [&MARK[..], content].concat()
}

/// A marked file's content.
pub fn open(file: &[u8]) -> Result<&[u8], Unmarked> {
    file.strip_prefix(&MARK).ok_or(Unmarked)
}

/// Finds the mark in bytes that come a part at a time.
#[derive(Clone, Debug, Default)]
pub struct Scanner {
    /// The end of what came before, where a mark may have begun.
    tail: Vec<u8>,
    found: bool,
}

impl Scanner {
    pub fn update(&mut self, bytes: &[u8]) {
        if self.found || bytes.is_empty() {
            return;
        }
        let keep = MARK.len() - 1;
        // A mark across the two is within this much of where they meet.
        let old = self.tail.len();
        self.tail.extend_from_slice(&bytes[..bytes.len().min(keep)]);
        self.found = holds(&self.tail) || holds(bytes);
        if bytes.len() >= keep {
            self.tail.clear();
            self.tail.extend_from_slice(&bytes[bytes.len() - keep..]);
        } else {
            debug_assert_eq!(self.tail.len(), old + bytes.len());
            let extra = self.tail.len().saturating_sub(keep);
            self.tail.drain(..extra);
        }
    }

    pub fn found(&self) -> bool {
        self.found
    }
}

/// Whether the mark is anywhere in `bytes`.
pub fn holds(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while let Some(at) = rest.iter().position(|b| *b == MARK[0]) {
        rest = &rest[at..];
        if rest.starts_with(&MARK) {
            return true;
        }
        rest = &rest[1..];
    }
    false
}

/// Whether the mark is anywhere in what `from` reads.
pub fn read_holds(mut from: impl Read) -> io::Result<bool> {
    let mut scanner = Scanner::default();
    let mut part = vec![0; 1 << 20];
    loop {
        let n = match from.read(&mut part) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if n == 0 || scanner.found() {
            return Ok(scanner.found());
        }
        scanner.update(&part[..n]);
    }
}

/// Refuses `name` on its way out when its bytes hold the mark.
pub fn check(name: &str, bytes: &[u8], way: Way) -> Result<(), Refused> {
    if way.allowed() || !holds(bytes) {
        return Ok(());
    }
    Err(Refused {
        name: name.to_string(),
        way,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_back_only_with_its_mark() {
        let file = seal(b"walls");
        assert_eq!(open(&file), Ok(&b"walls"[..]));
        assert_eq!(open(b"walls"), Err(Unmarked));
        assert_eq!(open(&file[1..]), Err(Unmarked));
        assert_eq!(open(&seal(b"")), Ok(&b""[..]));
    }

    #[test]
    fn a_mark_is_found_inside_another_file() {
        let inside = [&[0xf7; 100][..], &seal(b"walls"), b"more"].concat();
        assert!(holds(&inside));
        assert!(!holds(b"our own walls"));
        assert!(!holds(&MARK[..47]));
        assert!(read_holds(&inside[..]).unwrap());
        assert!(!read_holds(&b"our own walls"[..]).unwrap());
    }

    #[test]
    fn a_mark_is_found_however_the_bytes_are_divided() {
        let file = [&[7; 90][..], &seal(b"walls"), &[9; 90]].concat();
        for size in [1, 2, 5, 46, 47, 48, 49, 100, 500] {
            let mut scanner = Scanner::default();
            file.chunks(size).for_each(|part| scanner.update(part));
            assert!(scanner.found(), "in parts of {size}");
        }
        for at in 0..file.len() {
            let mut scanner = Scanner::default();
            scanner.update(&file[..at]);
            scanner.update(&file[at..]);
            assert!(scanner.found(), "divided at {at}");
        }
        let mut scanner = Scanner::default();
        MARK[..47].iter().for_each(|b| scanner.update(&[*b]));
        assert!(!scanner.found());
    }

    #[test]
    fn a_marked_file_goes_nowhere_but_the_players_own_device() {
        let (marked, ours) = (seal(b"walls"), b"our own walls");
        for way in [
            Way::Publish,
            Way::Upload,
            Way::Export,
            Way::Lab,
            Way::CloudSave,
        ] {
            let refused = check("Watchtower", &marked, way).unwrap_err();
            let says = refused.to_string();
            assert!(
                says.starts_with("Watchtower is built from your own disc, so it can't be "),
                "{says}"
            );
            assert_eq!(check("Watchtower", ours, way), Ok(()));
        }
        assert_eq!(check("Watchtower", &marked, Way::OwnDevice), Ok(()));
    }
}
