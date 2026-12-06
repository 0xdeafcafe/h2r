//! The Halo 3 Xbox 360 disc: maps and files by path.
//!
//! The disc is an XGD2 image whose game partition is an XDVDFS volume at a
//! fixed offset; `xiso` finds it. A map is 100 to 540 MB, so it is read
//! through a [`FileSlice`] on the image, never loaded whole.

use std::io::{Read, Seek};

use xiso::{FileSlice, Xiso};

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
