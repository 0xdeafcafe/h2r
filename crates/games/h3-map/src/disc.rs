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
        let kind = kind_at(&mut r, at, len);
        out.push(DiscMap { stem, kind });
    }
    Ok(out)
}

/// The header's map type of the `len` bytes at `at` of `r`.
fn kind_at<R: Read + Seek>(r: &mut R, at: u64, len: u64) -> std::result::Result<MapType, String> {
    if len < HEADER_LEN as u64 {
        return Err(format!("{len} bytes, shorter than the header"));
    }
    let mut head = vec![0u8; HEADER_LEN];
    r.seek(std::io::SeekFrom::Start(at))
        .and_then(|_| r.read_exact(&mut head))
        .map_err(|e| e.to_string())
        .and_then(|()| Header::parse(&head).map(|h| h.map_type).map_err(|e| e.to_string()))
}

/// What a loose map file's header says it is, by [`map_kinds`]'s rule for
/// one file: only its [`HEADER_LEN`] bytes are read.
pub fn file_kind<R: Read + Seek>(mut file: R) -> std::result::Result<MapType, String> {
    let len = file.seek(std::io::SeekFrom::End(0)).map_err(|e| e.to_string())?;
    kind_at(&mut file, 0, len)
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
    open_set_by(|file| open_map(open_image()?, &format!("{MAPS_DIR}{file}")), name)
}

/// [`open_set`] over any source of map files: `open_file` opens one by its
/// file name (`guardian.map`, `shared.map`), from a disc or a folder.
pub fn open_set_by<R: Read + Seek>(
    mut open_file: impl FnMut(&str) -> Result<H3Map<R>>,
    name: &str,
) -> Result<MapSet<R>> {
    let stem = name.strip_suffix(".map").unwrap_or(name);
    let mut main = open_file(&format!("{stem}.map"))?;
    let play = main.play()?;
    let mut set_shared = Vec::new();
    for ext in &play.externals {
        let file = ext.rsplit(['\\', '/']).next().unwrap_or(ext).to_ascii_lowercase();
        if set_shared.iter().any(|(n, _): &(String, _)| *n == file) {
            continue;
        }
        set_shared.push((file.clone(), open_file(&file)?));
    }
    let mut set = MapSet::new(main);
    set.shared = set_shared;
    Ok(set)
}

/// Scan the source disc once for bitmap, sound, model buffer and animation group definitions with populated
/// rows. Page data stays on disc until the exporter requests a specific
/// asset. An unreadable source is reported without blocking other exports.
pub fn resource_index<R: Read + Seek>(
    mut open_image: impl FnMut() -> std::io::Result<R>,
    report: impl FnMut(String),
) -> Result<crate::resource_index::ResourceIndex<FileSlice<R>>> {
    let files = list_maps(open_image()?)?.into_iter().map(|(file, _)| file);
    Ok(resource_index_by(files, |file| open_map(open_image()?, &format!("{MAPS_DIR}{file}")), report))
}

/// [`resource_index`] over any source of map files: each of `files` (file
/// names, `guardian.map`) opened by `open_file`. A name that is not a
/// `.map` is passed over.
pub fn resource_index_by<R: Read + Seek>(
    files: impl IntoIterator<Item = String>,
    mut open_file: impl FnMut(&str) -> Result<H3Map<R>>,
    mut report: impl FnMut(String),
) -> crate::resource_index::ResourceIndex<R> {
    let mut index = crate::resource_index::ResourceIndex::default();
    for file in files {
        let key = file.to_ascii_lowercase();
        if !key.ends_with(".map") {
            continue;
        }
        let result = open_file(&file).and_then(|map| index.add(key, map));
        if let Err(e) = result {
            report(format!("resource index: {file}: {e}"));
        }
    }
    index.finish_models();
    index
}
