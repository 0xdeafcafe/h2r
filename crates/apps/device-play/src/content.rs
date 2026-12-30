//! What goes to a device beside the app: each file by the hashes of its
//! blocks (`device_link::parts`), read where it is. A file of the disc is
//! read out of the image, so nothing is unpacked here first. A file that
//! did not change is not read again to know its hashes.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, ensure};
use device_link::client::{Client, Full, Stopped};
use device_link::parts::{Id, cut, of_blocks};
pub use device_link::wire::size_words;
use device_link::wire::{Set, Want};
use serde::{Deserialize, Serialize};

use crate::order::{self, Turn};

/// How much of the disc goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Much {
    /// What the game needs to get to its menu ([`order::START`]).
    Start,
    /// That, and these maps with what they need.
    Maps(Vec<String>),
    /// These files and no others, by their paths there.
    These(Vec<String>),
}

impl Much {
    fn wants(&self, path: &str) -> bool {
        let path = path.trim_start_matches('/');
        let is = |want: &String| want.eq_ignore_ascii_case(path);
        match self {
            Self::Start => order::turn(path) == Turn::Start,
            Self::Maps(maps) => {
                order::turn(path) == Turn::Start
                    || maps.iter().flat_map(|m| order::needs(m)).any(|p| is(&p))
            }
            Self::These(paths) => paths.iter().any(is),
        }
    }
}

/// A file that goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub want: Want,
    pub blocks: Vec<Id>,
    file: PathBuf,
    /// Where in `file` it is.
    start: u64,
}

pub trait Reads: Read + Seek + Send {}
impl<T: Read + Seek + Send> Reads for T {}

impl Piece {
    pub fn open(&self) -> io::Result<Box<dyn Reads>> {
        let file = File::open(&self.file)?;
        Ok(Box::new(xiso::FileSlice::new(
            file,
            self.start,
            self.want.size,
        )))
    }
}

/// How far a long read or a copy is: bytes done, bytes in all, and what is
/// under way. False stops it.
pub type Told<'a> = &'a mut dyn FnMut(u64, u64, &str) -> bool;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Known {
    size: u64,
    /// When the file was written, in nanoseconds since 1970.
    at: u64,
    blocks: Vec<Id>,
}

/// The hashes of files that were read before, in a file of its own.
pub struct Hashes {
    path: PathBuf,
    known: Mutex<BTreeMap<String, Known>>,
}

impl Hashes {
    pub fn open(work: &Path) -> Self {
        let path = work.join("hashes.json");
        let known = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path,
            known: Mutex::new(known),
        }
    }

    /// Those that are read are written down, so a stop loses the one file
    /// that was under way.
    fn write(&self) -> io::Result<()> {
        let known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let new = self.path.with_extension("new");
        fs::write(&new, serde_json::to_vec(&*known)?)?;
        fs::rename(new, &self.path)
    }

    /// `size` bytes of `file` from `start` on, as what is called `path` there.
    fn piece(
        &self,
        file: &Path,
        start: u64,
        size: u64,
        path: String,
        mut told: impl FnMut(u64) -> bool,
    ) -> Result<Piece> {
        let meta = fs::metadata(file).with_context(|| file.display().to_string())?;
        let at = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as u64);
        let key = format!("{}#{start}", file.display());
        let found = {
            let known = self.known.lock().unwrap_or_else(|e| e.into_inner());
            known
                .get(&key)
                .filter(|k| k.size == size && k.at == at)
                .map(|k| k.blocks.clone())
        };
        let blocks = match found {
            Some(blocks) => blocks,
            None => {
                let from = xiso::FileSlice::new(File::open(file)?, start, size);
                let (read, blocks) = cut(from, &mut told).map_err(|e| {
                    if e.kind() == io::ErrorKind::Interrupted {
                        anyhow::Error::new(Stopped)
                    } else {
                        anyhow::Error::new(e).context(file.display().to_string())
                    }
                })?;
                ensure!(read == size, "{} is cut short", file.display());
                let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
                known.insert(
                    key,
                    Known {
                        size,
                        at,
                        blocks: blocks.clone(),
                    },
                );
                blocks
            }
        };
        Ok(Piece {
            want: Want {
                id: of_blocks(size, &blocks),
                path,
                size,
            },
            blocks,
            file: file.to_owned(),
            start,
        })
    }

    /// The files of the disc image `iso` that go, in the order they do.
    pub fn disc(&self, iso: &Path, much: &Much, told: Told) -> Result<Vec<Piece>> {
        let mut files: Vec<_> = listed(iso)?
            .into_iter()
            .filter(|f| much.wants(&f.path))
            .collect();
        files.sort_by_cached_key(|f| (order::turn(&f.path), f.path.to_ascii_lowercase()));
        let files = files
            .into_iter()
            .map(|f| (iso.to_owned(), f.start, f.size, f.path));
        self.pieces(files.collect(), told)
    }

    /// The files under `dir`, but those that begin with a dot. Links are not
    /// followed.
    pub fn folder(&self, dir: &Path, told: Told) -> Result<Vec<Piece>> {
        let mut files = Vec::new();
        walk(dir, "", &mut files)?;
        self.pieces(files, told)
    }

    /// The files under `dir`, in the folder `under` there.
    pub fn folder_in(&self, dir: &Path, under: &str, told: Told) -> Result<Vec<Piece>> {
        let mut pieces = self.folder(dir, told)?;
        for piece in &mut pieces {
            piece.want.path = format!("{under}/{}", piece.want.path);
        }
        Ok(pieces)
    }

    /// The files and folders `names` of `dir`, in the folder `under` there.
    pub fn some_in(&self, dir: &Path, names: &[&str], under: &str, told: Told) -> Result<Vec<Piece>> {
        let mut files = Vec::new();
        for name in names {
            let path = dir.join(name);
            if path.is_file() {
                files.push((path.clone(), 0, path.metadata()?.len(), (*name).to_owned()));
            } else {
                walk(&path, &format!("{name}/"), &mut files)?;
            }
        }
        for file in &mut files {
            file.3 = format!("{under}/{}", file.3);
        }
        self.pieces(files, told)
    }

    /// `file` alone, called `name` there.
    pub fn file(&self, file: &Path, name: &str, told: Told) -> Result<Piece> {
        let size = fs::metadata(file)
            .with_context(|| file.display().to_string())?
            .len();
        let mut all = self.pieces(vec![(file.to_owned(), 0, size, name.to_owned())], told)?;
        all.pop().context("nothing was read")
    }

    fn pieces(&self, files: Vec<(PathBuf, u64, u64, String)>, told: Told) -> Result<Vec<Piece>> {
        let all: u64 = files.iter().map(|f| f.2).sum();
        let mut before = 0;
        let mut out = Vec::with_capacity(files.len());
        let mut done = Ok(());
        for (file, start, size, path) in files {
            let name = path.clone();
            match self.piece(&file, start, size, path, |n| told(before + n, all, &name)) {
                Ok(piece) => out.push(piece),
                Err(e) => {
                    done = Err(e);
                    break;
                }
            }
            before += size;
        }
        self.write().context("keeping the files' hashes")?;
        done.map(|()| out)
    }
}

/// A file of a disc image: its path there, and where it is in the image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub path: String,
    pub size: u64,
    start: u64,
}

/// The files of the Halo 2 disc image `iso`. None of them is read.
pub fn listed(iso: &Path) -> Result<Vec<Listed>> {
    let file = File::open(iso).with_context(|| format!("opening {}", iso.display()))?;
    let mut image = xiso::Xiso::open(BufReader::new(file))
        .with_context(|| format!("{} is no Xbox disc image", iso.display()))?;
    let entries = image.entries()?;
    let has = |path: &str| entries.iter().any(|e| e.path.eq_ignore_ascii_case(path));
    ensure!(
        has("/default.xbe") && has("/maps/mainmenu.map"),
        "{} is no Halo 2 disc",
        iso.display()
    );
    let files = entries.iter().filter(|e| !e.is_dir);
    Ok(files
        .map(|e| {
            let (start, size) = image.file_range(e);
            Listed {
                path: e.path.trim_start_matches('/').to_owned(),
                size,
                start,
            }
        })
        .collect())
}

fn walk(dir: &Path, under: &str, out: &mut Vec<(PathBuf, u64, u64, String)>) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| dir.display().to_string()),
    };
    let mut entries: Vec<_> = entries.collect::<io::Result<_>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let kind = entry.file_type()?;
        let path = format!("{under}{name}");
        if kind.is_dir() {
            walk(&entry.path(), &format!("{path}/"), out)?;
        } else if kind.is_file() {
            out.push((entry.path(), 0, entry.metadata()?.len(), path));
        }
    }
    Ok(())
}

/// What went over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Went {
    pub files: usize,
    pub bytes: u64,
}

/// The files of one set that go together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parcel {
    pub set: Set,
    pub pieces: Vec<Piece>,
    /// What else is in the set goes away.
    pub only: bool,
}

impl Parcel {
    pub fn new(set: Set, pieces: Vec<Piece>, only: bool) -> Self {
        Self { set, pieces, only }
    }

    pub fn wants(&self) -> Vec<Want> {
        self.pieces.iter().map(|p| p.want.clone()).collect()
    }
}

/// Whether the device has all of `parcels`.
pub fn has(client: &mut Client, parcels: &[Parcel]) -> Result<bool> {
    for parcel in parcels {
        if !client.plan(parcel.set, &parcel.wants())?.0.is_empty() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Sends the files the device lacks, and of each only the blocks it lacks. A
/// lost connection is a [`device_link::client::Lost`]: another one goes on.
pub fn send(client: &mut Client, parcels: &[Parcel], told: Told) -> Result<Went> {
    send_told(client, parcels, &mut |at| told(at.done, at.all, at.name))
}

/// How many bytes of files are on the device.
fn held(client: &mut Client) -> u64 {
    // One without a folder of its own there has nothing in it.
    let sets = Set::ALL
        .into_iter()
        .filter_map(|set| client.files(set).ok());
    sets.flatten().map(|f| f.size).sum()
}

/// How far [`send_told`] is.
#[derive(Clone, Copy, Debug)]
pub struct At<'a> {
    /// What is there of the files it sends, and what they are in all.
    pub done: u64,
    pub all: u64,
    /// The file under way.
    pub name: &'a str,
    /// What went over: `done` without the blocks that were there before.
    pub went: u64,
}

/// [`send`], with more to tell.
pub fn send_told(
    client: &mut Client,
    parcels: &[Parcel],
    told: &mut dyn FnMut(&At) -> bool,
) -> Result<Went> {
    let mut lacking = Vec::with_capacity(parcels.len());
    let mut room = u64::MAX;
    for parcel in parcels {
        let (lacks, free) = client.plan(parcel.set, &parcel.wants())?;
        room = room.min(free);
        lacking.push(lacks);
    }
    let of = |parcel: &'_ Parcel, lacks: &[String]| -> u64 {
        let going = parcel
            .pieces
            .iter()
            .filter(|p| lacks.contains(&p.want.path));
        going.map(|p| p.want.size).sum()
    };
    let all: u64 = parcels.iter().zip(&lacking).map(|(p, l)| of(p, l)).sum();
    // A new version is whole beside the old one until it takes its place.
    if all > room {
        let held = held(client);
        let words = format!("{} to send, {} free", size_words(all), size_words(room));
        return Err(anyhow::Error::new(Full { held }).context(words));
    }
    let mut went = Went::default();
    let mut before = 0;
    for (parcel, lacks) in parcels.iter().zip(&lacking) {
        for piece in &parcel.pieces {
            if !lacks.contains(&piece.want.path) {
                continue;
            }
            let mut from = piece.open()?;
            let name = piece.want.path.rsplit('/').next().unwrap_or_default();
            let over = went.bytes;
            went.bytes += client.put(&piece.want, &piece.blocks, &mut from, |n, of| {
                told(&At {
                    // The blocks it has count as sent.
                    done: before + piece.want.size - of + n,
                    all,
                    name,
                    went: over + n,
                })
            })?;
            went.files += 1;
            before += piece.want.size;
        }
        if !lacks.is_empty() || parcel.only {
            client.commit(parcel.set, &parcel.wants(), parcel.only)?;
        }
    }
    Ok(went)
}

/// `Coagulation, 41 of 180 MB`.
pub fn way_words(name: &str, done: u64, all: u64) -> String {
    let (done, all) = (size_words(done), size_words(all));
    let unit = |s: &str| s.rsplit(' ').next().map(str::to_owned);
    if unit(&done) == unit(&all) {
        let done = done.split(' ').next().unwrap_or_default();
        format!("{name}, {done} of {all}")
    } else {
        format!("{name}, {done} of {all}")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::temp::Temp;

    /// Bytes that can't be packed smaller, as most of a map's are.
    pub fn noise(n: usize) -> Vec<u8> {
        let mut x = 0x9e37_79b9_u32;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 11) as u8
        };
        (0..n).map(|_| next()).collect()
    }

    /// A disc image of a root folder and `maps`, a sector for each folder and
    /// as many as it needs for each file.
    pub fn disc(files: &[(&str, &[u8])]) -> Vec<u8> {
        const S: usize = xiso::SECTOR as usize;
        let mut iso = vec![0; 35 * S];
        let mut dirs: [Vec<u8>; 2] = Default::default();
        let mut add =
            |iso: &mut Vec<u8>, dir: usize, name: &str, at: u32, size: u32, folder: bool| {
                let here = dirs[dir].len();
                // Each entry is the right child of the one before it.
                if here > 0 {
                    let last = last_of(&dirs[dir]);
                    let word = (here / 4) as u16;
                    dirs[dir][last + 2..last + 4].copy_from_slice(&word.to_le_bytes());
                }
                let e = &mut dirs[dir];
                e.extend([0; 4]);
                e.extend(at.to_le_bytes());
                e.extend(size.to_le_bytes());
                e.push(if folder { 0x10 } else { 0 });
                e.push(name.len() as u8);
                e.extend(name.as_bytes());
                while !e.len().is_multiple_of(4) {
                    e.push(0xff);
                }
                let sector = [33, 34][dir] * S;
                iso[sector..sector + e.len()].copy_from_slice(e);
            };
        add(&mut iso, 0, "maps", 34, S as u32, true);
        for (path, bytes) in files {
            let at = (iso.len() / S) as u32;
            iso.extend_from_slice(bytes);
            iso.resize(iso.len().next_multiple_of(S), 0);
            match path.strip_prefix("maps/") {
                Some(name) => add(&mut iso, 1, name, at, bytes.len() as u32, false),
                None => add(&mut iso, 0, path, at, bytes.len() as u32, false),
            }
        }
        let head = 32 * S;
        iso[head..head + 20].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
        iso[head + 20..head + 24].copy_from_slice(&33u32.to_le_bytes());
        iso[head + 24..head + 28].copy_from_slice(&(S as u32).to_le_bytes());
        iso
    }

    /// Where the last entry of a folder's bytes begins.
    fn last_of(dir: &[u8]) -> usize {
        let mut at = 0;
        loop {
            let next = u16::from_le_bytes([dir[at + 2], dir[at + 3]]) as usize * 4;
            if next == 0 {
                return at;
            }
            at = next;
        }
    }

    #[test]
    fn a_level_goes_with_what_the_game_needs_and_the_rest_later() {
        let temp = Temp::new("content-disc");
        let iso = temp.0.join("halo 2.iso");
        let map: Vec<u8> = (0..5000u32).map(|i| i as u8).collect();
        let files: &[(&str, &[u8])] = &[
            ("default.xbe", b"XBEH"),
            ("maps/mainmenu.map", b"menu"),
            ("maps/coagulation.map", &map),
            ("maps/zanzibar.map", b"other"),
        ];
        fs::write(&iso, disc(files)).unwrap();
        let hashes = Hashes::open(&temp.0);
        let much = Much::Maps(vec!["Coagulation".into()]);
        let mut read = 0;
        let mut told = |done: u64, _: u64, _: &str| {
            read = done;
            true
        };
        let pieces = hashes.disc(&iso, &much, &mut told).unwrap();
        let paths: Vec<&str> = pieces.iter().map(|p| p.want.path.as_str()).collect();
        assert_eq!(
            paths,
            ["default.xbe", "maps/mainmenu.map", "maps/coagulation.map"]
        );
        assert_eq!(read, 5008);
        let mut bytes = Vec::new();
        pieces[2].open().unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, map, "read straight out of the image");
        let start = hashes
            .disc(&iso, &Much::Start, &mut |_, _, _| true)
            .unwrap();
        assert_eq!(start, pieces[..2], "no level is needed for the menu");
        let one = Much::These(vec!["maps/zanzibar.map".into()]);
        let one = hashes.disc(&iso, &one, &mut |_, _, _| true).unwrap();
        assert_eq!(one[0].want.path, "maps/zanzibar.map");
        assert_eq!((one.len(), listed(&iso).unwrap().len()), (1, 4));
        // The hashes are known now, by a later start too.
        let hashes = Hashes::open(&temp.0);
        let again = hashes.disc(&iso, &much, &mut |_, _, _| panic!("read again"));
        assert_eq!(again.unwrap(), pieces);
    }

    #[test]
    fn another_disc_is_refused_in_words() {
        let temp = Temp::new("content-other");
        let iso = temp.0.join("other.iso");
        fs::write(&iso, disc(&[("default.xbe", b"XBEH")])).unwrap();
        let hashes = Hashes::open(&temp.0);
        let no = |iso: &Path| {
            let e = hashes.disc(iso, &Much::Start, &mut |_, _, _| true);
            format!("{:#}", e.unwrap_err())
        };
        assert!(no(&iso).contains("no Halo 2 disc"));
        fs::write(&iso, b"zip").unwrap();
        assert!(no(&iso).contains("no Xbox disc image"));
    }

    #[test]
    fn a_folder_goes_as_it_is_but_what_is_hidden() {
        let temp = Temp::new("content-folder");
        let dir = temp.0.join("seed");
        fs::create_dir_all(dir.join("h2data/maps")).unwrap();
        fs::write(dir.join("h2data/maps/a.map"), b"a").unwrap();
        fs::write(dir.join("analysis.h2a"), b"b").unwrap();
        fs::write(dir.join(".DS_Store"), b"c").unwrap();
        let hashes = Hashes::open(&temp.0);
        let pieces = hashes.folder(&dir, &mut |_, _, _| true).unwrap();
        let paths: Vec<&str> = pieces.iter().map(|p| p.want.path.as_str()).collect();
        assert_eq!(paths, ["analysis.h2a", "h2data/maps/a.map"]);
        let names = ["analysis.h2a", "h2data/maps", "gone"];
        let some = hashes.some_in(&dir, &names, "in", &mut |_, _, _| true).unwrap();
        let paths: Vec<&str> = some.iter().map(|p| p.want.path.as_str()).collect();
        assert_eq!(paths, ["in/analysis.h2a", "in/h2data/maps/a.map"]);
        let none = hashes.folder(&temp.0.join("none"), &mut |_, _, _| true);
        assert!(none.unwrap().is_empty());
        let stopped = hashes
            .file(&dir.join("h2data/maps/a.map"), "b", &mut |_, _, _| false)
            .map(|p| p.want.path);
        assert_eq!(stopped.unwrap(), "b", "its hash was known");
    }

    #[test]
    fn sizes_are_said_as_people_say_them() {
        assert_eq!(size_words(41_300_000), "41 MB");
        assert_eq!(size_words(7_240_000_000), "7.2 GB");
        assert_eq!(
            way_words("Coagulation", 41_000_000, 180_000_000),
            "Coagulation, 41 of 180 MB"
        );
        assert_eq!(
            way_words("disc", 41_000_000, 1_200_000_000),
            "disc, 41 MB of 1.2 GB"
        );
    }
}
