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
//! A file of text has the mark as [`WORDS`], in a line its readers skip
//! ([`seal_toml`], [`seal_obj`]).
//!
//! It stops accidents and normal use. It does not stop someone who edits
//! the bytes on purpose.

use std::io::{self, Read};

use crate::package::Manifest;

/// Bytes no other file has: 16 of no meaning, then words for whoever finds
/// them in a file.
pub const MARK: [u8; 48] = *b"\xf7\x1c\x92\xe5\x0b\xd8\x43\xae\x9f\x26\xc1\x74\xfa\x3d\x88\x57H2: BUILT FROM YOUR DISC. KEEP.\n";

/// The mark in text, where [`MARK`] can't be. Its first character is written
/// as a number here, so this file does not hold it.
pub const WORDS: &str = "\x7ef71c92e50bd843ae9f26c174fa3d8857 H2: BUILT FROM YOUR DISC. KEEP.";

/// The chunk that holds the mark in a PNG or a glTF binary. In a PNG, lower
/// case first says a reader may skip it, and the second that it is ours.
const CHUNK: [u8; 4] = *b"hdMk";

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

    fn instead(self) -> &'static str {
        match self {
            Way::CloudSave => "It stays on this machine.",
            _ => "Share the recipe instead: other players build it from their own disc.",
        }
    }
}

/// Something marked was about to leave.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{name} is built from your own disc, so it can't be {}. {}",
    .way.done(),
    .way.instead()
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

/// A TOML document with the mark in a comment before it.
pub fn seal_toml(text: &str) -> String {
    format!("# {WORDS}\n{text}")
}

/// A PNG with the mark in a chunk of its own, which every reader skips: a
/// picture made from the disc still opens as one. `None` when `png` is not a
/// PNG.
pub fn seal_png(png: &[u8]) -> Option<Vec<u8>> {
    // The signature, then the header chunk: length, name, 13 bytes, CRC.
    const AFTER_HEADER: usize = 8 + 4 + 4 + 13 + 4;
    let whole = png.starts_with(b"\x89PNG\r\n\x1a\n") && png.get(12..16) == Some(b"IHDR");
    if !whole || png.len() < AFTER_HEADER {
        return None;
    }
    let chunk = [&CHUNK[..], &MARK].concat();
    let (header, rest) = png.split_at(AFTER_HEADER);
    let length = (MARK.len() as u32).to_be_bytes();
    let crc = crate::patch::crc32(&chunk).to_be_bytes();
    Some([header, &length, &chunk, &crc, rest].concat())
}

/// A glTF binary with the mark in a chunk of its own after the others, which
/// a reader must skip: a mesh taken from the disc still opens as one, here and
/// in other programs. One of those that writes the file again leaves the chunk
/// out. `None` when `glb` is not a whole glTF binary.
pub fn seal_glb(glb: &[u8]) -> Option<Vec<u8>> {
    // The name, the version and the length of the whole file.
    const HEADER: usize = 12;
    let total = u32::from_le_bytes(glb.get(8..HEADER)?.try_into().ok()?);
    let whole = glb.starts_with(b"glTF") && total as usize == glb.len() && glb.len().is_multiple_of(4);
    if !whole {
        return None;
    }
    let length = MARK.len() as u32;
    let total = total.checked_add(8 + length)?.to_le_bytes();
    Some([&glb[..8], &total, &glb[HEADER..], &length.to_le_bytes(), &CHUNK, &MARK].concat())
}

/// A Wavefront `.obj` with the mark as its first line, a comment, which every
/// reader skips. One that writes the file again leaves the line out.
pub fn seal_obj(obj: &[u8]) -> Vec<u8> {
    [&b"# "[..], WORDS.as_bytes(), b"\n", obj].concat()
}

/// Finds the mark in bytes that come a part at a time, and in what a PPF or
/// an IPS patch writes: a patch cuts long changes into records, so the mark
/// may lie across two.
#[derive(Clone, Debug, Default)]
pub struct Scanner {
    whole: Window,
    records: Records,
    written: Window,
}

impl Scanner {
    pub fn update(&mut self, bytes: &[u8]) {
        if self.found() {
            return;
        }
        self.whole.update(bytes);
        let written = &mut self.written;
        self.records.update(bytes, |part| written.update(part));
    }

    pub fn found(&self) -> bool {
        self.whole.found || self.written.found
    }
}

/// One run of bytes, searched as it comes.
#[derive(Clone, Debug, Default)]
struct Window {
    /// The end of what came before, where a mark may have begun.
    tail: Vec<u8>,
    found: bool,
}

impl Window {
    fn update(&mut self, bytes: &[u8]) {
        if self.found || bytes.is_empty() {
            return;
        }
        let keep = MARK.len().max(WORDS.len()) - 1;
        // A mark across the two is within this much of where they meet.
        self.tail.extend_from_slice(&bytes[..bytes.len().min(keep)]);
        self.found = search(&self.tail) || search(bytes);
        if bytes.len() >= keep {
            self.tail.clear();
            self.tail.extend_from_slice(&bytes[bytes.len() - keep..]);
        } else {
            let extra = self.tail.len().saturating_sub(keep);
            self.tail.drain(..extra);
        }
    }
}

/// How a patch's records are laid out.
#[derive(Copy, Clone, Debug)]
struct Layout {
    /// The bytes of a record's offset, before its length.
    offset: usize,
    /// The bytes of its length, the largest first for more than one.
    length: usize,
    /// Whether the bytes it replaces follow the bytes it writes.
    undo: bool,
}

/// Where in a patch the next byte is.
#[derive(Copy, Clone, Debug, Default)]
enum Place {
    #[default]
    Magic,
    /// The first 60 bytes of a PPF3, which say what follows them.
    Ppf3,
    Head,
    /// Bytes written to the map, and how many it replaces follow them.
    Data {
        left: usize,
        undo: usize,
    },
    /// Bytes that aren't written to the map.
    Past(usize),
    /// Not a patch with records.
    Other,
}

/// Reads the records of a PPF or an IPS patch.
#[derive(Clone, Debug, Default)]
struct Records {
    place: Place,
    layout: Option<Layout>,
    /// What has come of the header being read.
    head: Vec<u8>,
}

impl Records {
    /// Gives `each` the bytes the patch writes, in the order they come.
    fn update(&mut self, mut bytes: &[u8], mut each: impl FnMut(&[u8])) {
        while !bytes.is_empty() {
            let wanted = match self.place {
                Place::Magic => 5,
                Place::Ppf3 => 60,
                Place::Head => self.layout.map_or(1, |l| l.offset + l.length),
                Place::Data { left, undo } => {
                    let (now, rest) = bytes.split_at(left.min(bytes.len()));
                    each(now);
                    bytes = rest;
                    self.place = match (left - now.len(), undo) {
                        (0, 0) => Place::Head,
                        (0, undo) => Place::Past(undo),
                        (left, undo) => Place::Data { left, undo },
                    };
                    continue;
                }
                Place::Past(left) => {
                    let now = left.min(bytes.len());
                    bytes = &bytes[now..];
                    self.place = match left - now {
                        0 => Place::Head,
                        left => Place::Past(left),
                    };
                    continue;
                }
                Place::Other => return,
            };
            let now = (wanted - self.head.len()).min(bytes.len());
            self.head.extend_from_slice(&bytes[..now]);
            bytes = &bytes[now..];
            if self.head.len() == wanted {
                self.place = self.after_head();
            }
        }
    }

    /// Reads the header that has come and says what follows it.
    fn after_head(&mut self) -> Place {
        /// The part of the map a PPF is checked against.
        const CHECKED: usize = 1024;
        let layout = |offset, length, undo| {
            Some(Layout {
                offset,
                length,
                undo,
            })
        };
        match (self.place, self.layout) {
            (Place::Magic, _) => {
                let place = match &self.head[..] {
                    b"PPF10" => Place::Past(56 - 5),
                    b"PPF20" => Place::Past(60 + CHECKED - 5),
                    // The rest of its header is read with these five.
                    b"PPF30" => return Place::Ppf3,
                    b"PATCH" => Place::Head,
                    _ => Place::Other,
                };
                self.layout = if matches!(place, Place::Head) {
                    layout(3, 2, false)
                } else {
                    layout(4, 1, false)
                };
                self.head.clear();
                place
            }
            (Place::Ppf3, _) => {
                let checked = self.head[57] == 1;
                self.layout = layout(8, 1, self.head[58] == 1);
                self.head.clear();
                if checked {
                    Place::Past(CHECKED)
                } else {
                    Place::Head
                }
            }
            (_, Some(l)) => {
                let length = self.head[l.offset..]
                    .iter()
                    .fold(0, |all, b| all << 8 | usize::from(*b));
                self.head.clear();
                match length {
                    // An IPS run of one byte: its length and the byte.
                    0 if l.length == 2 => Place::Past(3),
                    0 => Place::Head,
                    left => Place::Data {
                        left,
                        undo: if l.undo { left } else { 0 },
                    },
                }
            }
            _ => Place::Other,
        }
    }
}

/// Whether the mark is anywhere in `bytes`, or in what they write when they
/// are a patch.
pub fn holds(bytes: &[u8]) -> bool {
    let mut scanner = Scanner::default();
    scanner.update(bytes);
    scanner.found()
}

fn search(bytes: &[u8]) -> bool {
    let words = WORDS.as_bytes();
    let mut rest = bytes;
    while let Some(at) = rest.iter().position(|b| *b == MARK[0] || *b == words[0]) {
        rest = &rest[at..];
        if rest.starts_with(&MARK) || rest.starts_with(words) {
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

/// Refuses a package on its way out when it says it was built from a disc, or
/// when any of its files holds the mark.
pub fn check_package<'a>(
    manifest: &Manifest,
    files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    way: Way,
) -> Result<(), Refused> {
    if way.allowed() {
        return Ok(());
    }
    let package = &manifest.package.name;
    if manifest.package.built_from_disc {
        return Err(Refused {
            name: package.clone(),
            way,
        });
    }
    files
        .into_iter()
        .try_for_each(|(file, bytes)| check(&format!("{file} in {package}"), bytes, way))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marked_picture_is_still_a_picture() {
        let mut plain = Vec::new();
        let mut encoder = png::Encoder::new(&mut plain, 2, 1);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[1, 2, 3, 4, 5, 6]).unwrap();
        writer.finish().unwrap();
        let marked = seal_png(&plain).unwrap();
        assert!(!holds(&plain) && holds(&marked));
        let mut read = png::Decoder::new(io::Cursor::new(&marked)).read_info().unwrap();
        let mut pixels = [0; 6];
        read.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, [1, 2, 3, 4, 5, 6]);
        assert_eq!(seal_png(b"walls"), None);
    }

    #[test]
    fn a_marked_mesh_is_a_glb_with_one_more_chunk() {
        let mut plain = b"glTF\x02\0\0\0\x18\0\0\0\x04\0\0\0JSON{}  ".to_vec();
        let marked = seal_glb(&plain).unwrap();
        assert!(!holds(&plain) && holds(&marked));
        assert_eq!(marked[12..24], plain[12..], "what was in it is as it was");
        let word = |at: usize| u32::from_le_bytes(marked[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((word(8), word(24)), (marked.len(), MARK.len()));
        assert_eq!(marked[32..], MARK);
        assert_eq!(seal_glb(b"walls"), None);
        plain.push(0);
        assert_eq!(seal_glb(&plain), None, "its header is wrong about its length");
    }

    #[test]
    fn a_marked_obj_says_so_in_its_first_line() {
        let plain = b"# Studio Extract\nv 0 0 0\n";
        let marked = seal_obj(plain);
        assert!(!holds(plain) && holds(&marked));
        let text = std::str::from_utf8(&marked).unwrap();
        let (first, rest) = text.split_once('\n').unwrap();
        assert!(first.starts_with("# ") && first.contains("H2: BUILT FROM YOUR DISC"), "{first}");
        assert_eq!(rest.as_bytes(), plain, "what was in it is as it was");
        // An editor that ends its lines another way keeps it.
        assert!(holds(text.replace('\n', "\r\n").as_bytes()));
        for at in 0..marked.len() {
            let mut scanner = Scanner::default();
            scanner.update(&marked[..at]);
            scanner.update(&marked[at..]);
            assert!(scanner.found(), "divided at {at}");
        }
    }

    #[test]
    fn a_marked_document_reads_as_it_did() {
        let plain = "name = \"walls\"\n";
        let marked = seal_toml(plain);
        assert!(!holds(plain.as_bytes()) && holds(marked.as_bytes()));
        let read = |text: &str| toml::from_str::<toml::Table>(text).unwrap();
        assert_eq!(read(&marked), read(plain));
        for size in [1, 47, 48, 63, 64, 65] {
            let mut scanner = Scanner::default();
            marked.as_bytes().chunks(size).for_each(|part| scanner.update(part));
            assert!(scanner.found(), "in parts of {size}");
        }
        assert!(!holds(&WORDS.as_bytes()[1..]));
        assert!(!holds(include_bytes!("disc_mark.rs")), "the repo could not be sent to the lab");
    }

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

    /// A map with the mark `at` its middle, and the same map without it.
    fn maps(at: usize) -> (Vec<u8>, Vec<u8>) {
        let base = vec![0; 2000];
        let mut edited = base.clone();
        // Changed from 300 on, so records meet at 555, 810 and so on.
        edited[300..1500].fill(1);
        edited[at..at + MARK.len()].copy_from_slice(&MARK);
        (base, edited)
    }

    #[test]
    fn a_mark_across_two_records_of_a_patch_is_found() {
        for at in 500..570 {
            let (base, edited) = maps(at);
            let patch = crate::patch::diff(&base, &edited, "Ours").bytes;
            assert!(holds(&patch), "at {at}");
            for size in [1, 7, 61, 300] {
                let mut scanner = Scanner::default();
                patch.chunks(size).for_each(|part| scanner.update(part));
                assert!(scanner.found(), "at {at} in parts of {size}");
            }
        }
        let (base, mut edited) = maps(530);
        edited[530] ^= 1;
        assert!(!holds(&crate::patch::diff(&base, &edited, "Ours").bytes));
    }

    #[test]
    fn a_mark_is_found_in_a_patch_that_changes_the_length() {
        let (base, mut edited) = maps(530);
        edited.extend_from_slice(b"more");
        assert!(holds(&crate::patch::diff(&base, &edited, "Ours").bytes));
    }

    #[test]
    fn other_layouts_of_a_patch_are_read_too() {
        let (one, two) = MARK.split_at(20);
        // PPF3 with a block check and undo data.
        let mut ppf = b"PPF30\x02".to_vec();
        ppf.extend([b' '; 50]);
        ppf.extend([0, 1, 1, 0]);
        ppf.extend([0xf7; 1024]);
        for (at, part) in [(0u64, one), (20, two)] {
            ppf.extend(at.to_le_bytes());
            ppf.push(part.len() as u8);
            ppf.extend(part);
            ppf.extend(vec![0; part.len()]);
        }
        assert!(crate::patch::Patch::parse(&ppf).is_ok());
        assert!(!search(&ppf));
        assert!(holds(&ppf));

        // IPS, with a run of one byte before them.
        let mut ips = b"PATCH\0\0\0\0\0\0\x09\x07".to_vec();
        for (at, part) in [(9u8, one), (29, two)] {
            ips.extend([0, 0, at, 0, part.len() as u8]);
            ips.extend(part);
        }
        ips.extend(b"EOF");
        assert!(crate::patch::Patch::parse(&ips).is_ok());
        assert!(holds(&ips));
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

    #[test]
    fn a_file_out_of_a_marked_package_marks_the_one_it_is_in() {
        let text = "[package]\nformat = 1\nid = \"mine\"\nname = \"Mine\"\n";
        let mine = Manifest::from_toml(text).unwrap();
        let pack = Manifest::from_toml(&format!("{text}built_from_disc = true\n")).unwrap();
        let (marked, ours) = (seal(b"walls"), b"our own walls".to_vec());
        let with = |wall: &[u8], manifest, way| {
            let files = [("a.bin", &ours[..]), ("renamed.bin", wall)];
            check_package(manifest, files, way).map_err(|e| e.name)
        };
        assert_eq!(with(&ours, &mine, Way::Export), Ok(()));
        let named = "renamed.bin in Mine".to_string();
        assert_eq!(with(&marked, &mine, Way::Export), Err(named));
        assert_eq!(with(&ours, &pack, Way::Publish), Err("Mine".to_string()));
        assert_eq!(with(&marked, &pack, Way::OwnDevice), Ok(()));
    }
}
