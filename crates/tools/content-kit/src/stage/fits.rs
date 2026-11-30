//! The `fits` table (docs/apps/studio/content-stage.md, "The agent flow", the
//! `fits` check; "Rules and limits"): whether the tag memory a content's
//! build takes would fit each multiplayer map on the user's disc.
//!
//! The stage has far more free tag memory than a retail map, so a pass on
//! the stage says nothing about room in a retail map. The table is that
//! room, one row per map: the map's tag memory in use (header `+0x1c`)
//! against [`max_metadata_size`] for a multiplayer map, the bound
//! `content_kit::inject` checks a kit's [`Costs`](crate::inject::Costs)
//! against.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use map::writer::max_metadata_size;
use map::{CacheType, Header};
use serde::Serialize;

/// The tag memory of one multiplayer map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Room {
    /// The map's file stem (`lockout`).
    pub map: String,
    /// Tag memory in use: header `+0x1c`, page rounded.
    pub used: u32,
    /// The most the map may take.
    pub limit: u32,
}

impl Room {
    pub fn new(map: impl Into<String>, used: u32, limit: u32) -> Self {
        Self {
            map: map.into(),
            used,
            limit,
        }
    }

    /// The room of a map read from its header; `None` for a map that is
    /// not a multiplayer level (the shared caches, the menu, campaign).
    pub fn of_header(map: &str, header: &Header) -> Option<Self> {
        if header.cache_type != CacheType::Multiplayer {
            return None;
        }
        let limit = max_metadata_size(CacheType::Multiplayer).ok()?;
        Some(Self::new(map, header.meta_size, limit))
    }

    /// The tag memory left.
    pub fn free(&self) -> u32 {
        self.limit.saturating_sub(self.used)
    }
}

/// One row of the table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fit {
    pub map: String,
    /// The tag memory the content takes, bytes.
    pub need: u32,
    /// The tag memory the map has left, bytes.
    pub free: u32,
    /// `free - need`: what is left after the content (negative when it
    /// does not fit).
    pub left: i64,
    pub ok: bool,
}

/// The table for content that takes `need` bytes of tag memory: one row
/// per room, the tightest first.
pub fn fits(need: u32, rooms: &[Room]) -> Vec<Fit> {
    let mut rows: Vec<Fit> = rooms
        .iter()
        .map(|r| {
            let free = r.free();
            Fit {
                map: r.map.clone(),
                need,
                free,
                left: i64::from(free) - i64::from(need),
                ok: need <= free,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.left.cmp(&b.left).then_with(|| a.map.cmp(&b.map)));
    rows
}

/// Whether every row fits. An empty table fits nothing: with no map to
/// fit, nothing is shown.
pub fn all_fit(rows: &[Fit]) -> bool {
    !rows.is_empty() && rows.iter().all(|r| r.ok)
}

/// The tag memory content takes: a stage built with it (`with`, the build
/// receipt's `memory_size`) less the stage built without it.
pub fn need_of(with: u32, without: u32) -> u32 {
    with.saturating_sub(without)
}

/// The room of the map in `length` bytes at `base` of `reader`; `None`
/// when it is not a multiplayer level.
pub fn read_room(
    reader: &mut (impl Read + Seek),
    base: u64,
    length: u64,
    stem: &str,
) -> Result<Option<Room>, String> {
    let header = Header::read_region(reader, base, length).map_err(|e| format!("{stem}: {e}"))?;
    Ok(Room::of_header(stem, &header))
}

/// The rooms of the multiplayer maps directly in `dir` (an extracted
/// disc's `maps/`), by stem. A file that does not read as a map is an
/// error that names it.
pub fn rooms_in(dir: &Path) -> Result<Vec<Room>, String> {
    let read = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut rooms = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        let is_map = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("map"));
        if !is_map {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        let file = File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let length = file
            .metadata()
            .map_err(|e| format!("{}: {e}", path.display()))?
            .len();
        if let Some(room) = read_room(&mut BufReader::new(file), 0, length, &stem)? {
            rooms.push(room);
        }
    }
    rooms.sort_by(|a, b| a.map.cmp(&b.map));
    Ok(rooms)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u32 = 1 << 20;

    fn rooms() -> Vec<Room> {
        vec![
            Room::new("lockout", 5 * MB, 7 * MB),
            Room::new("coagulation", 6 * MB + MB / 2, 7 * MB),
            Room::new("full", 7 * MB, 7 * MB),
        ]
    }

    #[test]
    fn content_that_fits_every_map_passes_every_row() {
        let rows = fits(64 * 1024, &rooms()[..2]);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.ok));
        assert!(all_fit(&rows));
        // The tightest map first.
        assert_eq!(rows[0].map, "coagulation");
        assert_eq!(rows[0].free, MB / 2);
        assert_eq!(rows[0].left, i64::from(MB / 2) - 64 * 1024);
    }

    #[test]
    fn content_too_big_for_one_map_fails_that_row_only() {
        let rows = fits(MB, &rooms());
        let failed: Vec<&str> = rows.iter().filter(|r| !r.ok).map(|r| r.map.as_str()).collect();
        assert_eq!(failed, ["full", "coagulation"]);
        assert_eq!(rows[0].left, -i64::from(MB));
        assert!(rows.iter().any(|r| r.map == "lockout" && r.ok));
        assert!(!all_fit(&rows));
    }

    #[test]
    fn no_maps_is_not_a_pass_and_a_shrinking_build_needs_nothing() {
        assert!(!all_fit(&fits(0, &[])));
        assert_eq!(need_of(5 * MB, 4 * MB), MB);
        assert_eq!(need_of(4 * MB, 5 * MB), 0);
        // A map past its bound has no room, not a negative one.
        assert_eq!(Room::new("over", 8 * MB, 7 * MB).free(), 0);
    }

    /// A 0x800-byte retail header of the cache type `kind` declaring
    /// `meta` bytes of tag memory.
    fn header(kind: u32, meta: u32) -> Vec<u8> {
        let mut h = vec![0u8; 0x800];
        let put = |h: &mut Vec<u8>, at: usize, v: u32| h[at..at + 4].copy_from_slice(&v.to_le_bytes());
        h[..4].copy_from_slice(b"daeh");
        put(&mut h, 4, 8);
        put(&mut h, 8, 0x800);
        put(&mut h, 0x1c, meta);
        h[0x120..0x12e].copy_from_slice(b"02.09.27.09809");
        put(&mut h, 0x140, kind);
        h[0x198..0x19d].copy_from_slice(b"maybe");
        h[0x7fc..].copy_from_slice(b"toof");
        h
    }

    #[test]
    fn rooms_are_read_from_the_headers_of_multiplayer_maps_only() {
        let dir = std::env::temp_dir().join(format!("ck-fits-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lockout.map"), header(1, 5 * MB)).unwrap();
        std::fs::write(dir.join("shared.map"), header(3, 4 * MB)).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a map").unwrap();
        let rooms = rooms_in(&dir).unwrap();
        assert_eq!(rooms.len(), 1, "{rooms:?}");
        assert_eq!(rooms[0].map, "lockout");
        assert_eq!(rooms[0].used, 5 * MB);
        assert_eq!(rooms[0].limit, max_metadata_size(CacheType::Multiplayer).unwrap());

        std::fs::write(dir.join("junk.map"), b"junk").unwrap();
        let why = rooms_in(&dir).unwrap_err();
        assert!(why.contains("junk"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
