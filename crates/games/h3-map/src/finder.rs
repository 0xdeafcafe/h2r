//! Halo 3's finder for the Open level picker (`level_sources::Finder`,
//! docs/dev/multi-game.md, "Level sources"). It claims an Xbox 360 disc
//! whose maps are cache version 11 (`head`, big-endian version word) and
//! names its maps by their header's map type (`+0x13c`).

use level_sources::{Claim, Disc, Finder, Found, GameInfo, Layout, MapFile, Mode, Registry};

use crate::MapType;
use crate::header::VERSION;

/// The game's key.
pub const GAME: &str = "halo3";

/// Halo 3's finder.
pub struct Halo3;

/// Add Halo 3's finder (called once, from the composition root).
pub fn register(r: &mut Registry) {
    r.register(Box::new(Halo3));
}

fn is_h3(m: &MapFile) -> bool {
    m.head.get(0..4) == Some(b"head")
        && m.head.get(4..8).is_some_and(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]) == VERSION)
}

fn mode_of(m: &MapFile) -> Mode {
    match MapType::of_head(&m.head) {
        Some(MapType::Campaign) => Mode::Campaign,
        Some(MapType::Multiplayer) => Mode::Multiplayer,
        Some(_) => Mode::Shared,
        None => Mode::Multiplayer,
    }
}

impl Finder for Halo3 {
    fn game(&self) -> GameInfo {
        GameInfo { key: GAME, label: "Halo 3", order: 2 }
    }

    fn disc(&self, disc: &Disc) -> Claim {
        if disc.layout != Layout::Xbox360 {
            return Claim::Unclaimed;
        }
        match disc.maps.first() {
            None => Claim::Rejected("Xbox 360 disc with no maps/*.map: not Halo 3".into()),
            Some(m) if m.bytes < 8 => Claim::Rejected("Xbox 360 disc: first map too short".into()),
            Some(m) if is_h3(m) => Claim::Source("halo3", "Xbox 360"),
            Some(MapFile { head, error: Some(reason), .. }) if head.len() < 8 => Claim::Rejected(reason.clone()),
            Some(_) => Claim::Rejected("Xbox 360 disc whose maps are not Halo 3 cache version 11".into()),
        }
    }

    fn map(&self, map: &MapFile) -> Claim {
        if is_h3(map) {
            Claim::Rejected("Halo 3 map: import it from the Halo 3 disc".into())
        } else {
            Claim::Unclaimed
        }
    }

    fn mode(&self, map: &MapFile) -> Mode {
        mode_of(map)
    }

    /// The picture the import keeps (`<data>/tags/halo3/levels/<stem>/preview.jpg`),
    /// else the one the disc carries for the map (`maps/info/<stem>.mapinfo`
    /// names `maps/images/<name>.blf`, [`crate::level_info`]).
    fn picture(&self, source: &Found, stem: &str, data: &std::path::Path) -> Option<Vec<u8>> {
        let kept = data.join("tags").join("halo3").join("levels").join(stem).join("preview.jpg");
        if let Ok(bytes) = std::fs::read(kept) {
            return Some(bytes);
        }
        let open = || std::fs::File::open(&source.path).map(std::io::BufReader::new);
        let info = crate::level_info::read_info(open().ok()?, stem).ok()?;
        crate::level_info::read_picture(open().ok()?, &info).ok()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use level_sources::Facts;

    use super::*;

    fn head(map_type: i16) -> Vec<u8> {
        let mut h = vec![0u8; 0x800];
        h[0..4].copy_from_slice(b"head");
        h[4..8].copy_from_slice(&VERSION.to_be_bytes());
        h[0x13c..0x13e].copy_from_slice(&map_type.to_be_bytes());
        h
    }

    fn disc(layout: Layout, maps: Vec<(&str, Vec<u8>)>) -> Disc {
        Disc {
            path: PathBuf::from("h3.iso"),
            bytes: 1,
            mtime: std::time::Duration::from_secs(1),
            layout,
            maps: maps.into_iter().map(|(s, head)| MapFile { stem: s.into(), bytes: head.len() as u64, head, ..MapFile::default() }).collect(),
        }
    }

    #[test]
    fn the_picture_is_the_imports_jpeg_else_the_discs_and_none_when_neither_reads() {
        let t = std::env::temp_dir().join(format!("h3-finder-picture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let src = Found { game: GAME, slug: "halo3", edition: "Xbox 360", path: t.join("not-a-disc.iso"), levels: Vec::new() };
        assert_eq!(Halo3.picture(&src, "guardian", &t), None, "no import and no readable disc");
        let dir = t.join("tags").join("halo3").join("levels").join("guardian");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("preview.jpg"), [0xff, 0xd8, 0xff, 0xd9]).unwrap();
        assert_eq!(Halo3.picture(&src, "guardian", &t), Some(vec![0xff, 0xd8, 0xff, 0xd9]));
        assert_eq!(Halo3.picture(&src, "zanzibar", &t), None);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_360_disc_of_cache_version_11_is_halo_3() {
        let facts = Facts {
            folder: PathBuf::from("."),
            discs: vec![
                disc(Layout::Xbox360, vec![("005_intro", head(0)), ("guardian", head(1)), ("mainmenu", head(2))]),
                // A 360 disc whose maps are something else.
                disc(Layout::Xbox360, vec![("x", vec![0; 0x800])]),
                disc(Layout::MapPack, vec![("guardian", head(1))]),
            ],
            dirs: Vec::new(),
        };
        let mut r = Registry::new();
        register(&mut r);
        let found = r.find(&facts);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].slug, found[0].edition), ("halo3", "Xbox 360"));
        let modes: Vec<_> = found[0].levels.iter().map(|l| l.mode).collect();
        assert_eq!(modes, [Mode::Campaign, Mode::Multiplayer, Mode::Shared]);
    }
}
