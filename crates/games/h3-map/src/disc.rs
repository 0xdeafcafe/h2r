//! The Halo 3 Xbox 360 disc: maps and files by path.
//!
//! The disc is an XGD2 image whose game partition is an XDVDFS volume at a
//! fixed offset; `xiso` finds it. A map is 100 to 540 MB, so it is read
//! through a [`FileSlice`] on the image, never loaded whole.

use std::io::{Read, Seek};

use xiso::{FileSlice, Xiso};

use crate::header::{HEADER_LEN, Header, MapType};
use crate::map::H3Map;
use crate::resource::MapSet;
use crate::{Error, Result};

/// Where the maps are on the disc.
pub const MAPS_DIR: &str = "maps/";

fn disc_err(e: xiso::Error) -> Error {
    match e {
        xiso::Error::Io(e) => Error::Io(e),
        e => Error::Disc(e.to_string()),
    }
}

/// Reads a whole file of the disc by path (`default.xex`, `maps/x.mapinfo`).
pub fn read_file<R: Read + Seek>(image: R, path: &str) -> Result<Vec<u8>> {
    let mut iso = Xiso::open(image).map_err(disc_err)?;
    let entry = iso.find(path).map_err(disc_err)?;
    iso.read(&entry).map_err(disc_err)
}

/// Opens the map at `path` on the disc (`maps/guardian.map`), reading it in
/// place.
pub fn open_map<R: Read + Seek>(image: R, path: &str) -> Result<H3Map<FileSlice<R>>> {
    let mut iso = Xiso::open(image).map_err(disc_err)?;
    let entry = iso.find(path).map_err(disc_err)?;
    if entry.is_dir {
        return Err(Error::Disc(format!("{path} is a directory")));
    }
    H3Map::open(FileSlice::of(iso, &entry))
}

/// Lists the files directly under `maps/`, as `(name, size)` sorted by name.
pub fn list_maps<R: Read + Seek>(image: R) -> Result<Vec<(String, u64)>> {
    let mut iso = Xiso::open(image).map_err(disc_err)?;
    let mut out: Vec<(String, u64)> = iso
        .entries()
        .map_err(disc_err)?
        .into_iter()
        .filter(|e| !e.is_dir)
        .filter_map(|e| {
            let name = e.path.strip_prefix('/')?.strip_prefix(MAPS_DIR)?;
            (!name.contains('/')).then(|| (name.to_owned(), e.size as u64))
        })
        .collect();
    out.sort();
    Ok(out)
}

/// One `maps/*.map` of the disc and what its header says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscMap {
    /// The file's stem, lower case (`guardian`).
    pub stem: String,
    /// The header's map type (`+0x13c`), or why the header did not read.
    pub kind: std::result::Result<MapType, String>,
}

/// Every `maps/*.map` of the disc with its header's map type, sorted by
/// stem. Only each file's [`HEADER_LEN`] bytes are read, in place.
pub fn map_kinds<R: Read + Seek>(image: R) -> Result<Vec<DiscMap>> {
    let mut iso = Xiso::open(image).map_err(disc_err)?;
    let mut files: Vec<(String, u64, u64)> = iso
        .entries()
        .map_err(disc_err)?
        .into_iter()
        .filter(|e| !e.is_dir)
        .filter_map(|e| {
            let name = e.path.strip_prefix('/')?;
            let lower = name.to_ascii_lowercase();
            let lower = lower.strip_prefix(MAPS_DIR)?;
            let stem = lower.strip_suffix(".map").filter(|s| !s.is_empty() && !s.contains('/'))?;
            let (at, len) = iso.file_range(&e);
            Some((stem.to_owned(), at, len))
        })
        .collect();
    files.sort();
    let mut r = iso.into_inner();
    let mut out = Vec::with_capacity(files.len());
    for (stem, at, len) in files {
        let kind = if len < HEADER_LEN as u64 {
            Err(format!("{len} bytes, shorter than the header"))
        } else {
            let mut head = vec![0u8; HEADER_LEN];
            r.seek(std::io::SeekFrom::Start(at))
                .and_then(|_| r.read_exact(&mut head))
                .map_err(|e| e.to_string())
                .and_then(|()| Header::parse(&head).map(|h| h.map_type).map_err(|e| e.to_string()))
        };
        out.push(DiscMap { stem, kind });
    }
    Ok(out)
}

/// The stems of the multiplayer maps among `maps` (header type 1), in order.
pub fn multiplayer(maps: &[DiscMap]) -> Vec<String> {
    maps.iter().filter(|m| m.kind == Ok(MapType::Multiplayer)).map(|m| m.stem.clone()).collect()
}

/// The disc's multiplayer maps by stem, sorted: every `maps/*.map` whose
/// header says multiplayer ([`map_kinds`], [`multiplayer`]).
pub fn multiplayer_maps<R: Read + Seek>(image: R) -> Result<Vec<String>> {
    Ok(multiplayer(&map_kinds(image)?))
}

/// Opens the map `name` (a stem such as `guardian`) and the shared maps its
/// `play` tag names. `open_image` yields a fresh reader on the disc image each
/// call: one per map file.
pub fn open_set<R: Read + Seek>(
    mut open_image: impl FnMut() -> std::io::Result<R>,
    name: &str,
) -> Result<MapSet<FileSlice<R>>> {
    let stem = name.strip_suffix(".map").unwrap_or(name);
    let main = open_map(open_image()?, &format!("{MAPS_DIR}{stem}.map"))?;
    let mut main = main;
    let play = main.play()?;
    let mut set_shared = Vec::new();
    for ext in &play.externals {
        let file = ext.rsplit(['\\', '/']).next().unwrap_or(ext).to_ascii_lowercase();
        if set_shared.iter().any(|(n, _): &(String, _)| *n == file) {
            continue;
        }
        set_shared.push((file.clone(), open_map(open_image()?, &format!("{MAPS_DIR}{file}"))?));
    }
    Ok(MapSet { main, shared: set_shared, cache: Default::default() })
}

/// [`open_set`], and every other map of the disc appended to the set's
/// shared maps, after the ones `play` names: the donors a blank zone row
/// reads its pixels from. A level's zone blanks a bitmap the level does not
/// load; the same tag has pixels in other maps of the disc, and
/// `bitmap::read_levels` takes them from the first one whose picture is the
/// same (docs/games/h3/bitmaps.md, "Empty resource rows"). A map that does
/// not open is not a donor.
pub fn open_set_with_donors<R: Read + Seek>(
    mut open_image: impl FnMut() -> std::io::Result<R>,
    name: &str,
) -> Result<MapSet<FileSlice<R>>> {
    let stem = name.strip_suffix(".map").unwrap_or(name).to_ascii_lowercase();
    let mut set = open_set(&mut open_image, &stem)?;
    for (file, _) in list_maps(open_image()?)? {
        let lower = file.to_ascii_lowercase();
        let Some(donor) = lower.strip_suffix(".map") else { continue };
        if donor == stem || set.shared.iter().any(|(n, _)| *n == lower) {
            continue;
        }
        if let Ok(map) = open_map(open_image()?, &format!("{MAPS_DIR}{file}")) {
            set.shared.push((lower, map));
        }
    }
    Ok(set)
}
