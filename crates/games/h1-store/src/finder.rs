//! Halo 1's finder for the Open level picker (`level_sources::Finder`,
//! docs/dev/multi-game.md, "Level sources"). It claims by content:
//!
//! | Slug | Edition | Claimed by |
//! |---|---|---|
//! | `halo1-xbox` | Xbox | a disc whose XBE title ID is Halo 1's |
//! | `halo1-pc` | PC | `daeh` maps of cache version 7 (retail Halo PC) |
//! | `ce` | Custom Edition | `daeh` maps of cache version `0x261` |
//!
//! A level's mode is its header's cache type (`0x60`); the UI map is shared
//! and Halo PC's resource maps (`bitmaps`, `sounds`, `loc`) carry no header,
//! so nothing claims them.
//!
//! What a level has to place ([`Finder::things`]) is its map's own tag index,
//! under the names the import keeps ([`crate::key::key`]).

use h1_map::{CE_VERSION, CacheType, H1Map, PC_RETAIL_VERSION, disc};
use level_sources::{Claim, Disc, Finder, Found, GameInfo, MapFile, Mode, Registry, Thing};
use level_sources::Layout;

/// The game's key.
pub const GAME: &str = "halo1";

/// Halo 1's finder.
pub struct Halo1;

/// Add Halo 1's finder (called once, from the composition root).
pub fn register(r: &mut Registry) {
    r.register(Box::new(Halo1));
}

fn word(head: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(head.get(at..at + 4)?.try_into().ok()?))
}

/// The mode of a Halo 1 map from its head, else from the disc's level list.
fn mode_of(m: &MapFile) -> Mode {
    if m.stem == "ui" {
        return Mode::Shared;
    }
    if let Some(b) = m.head.get(0x60..0x62) {
        return match CacheType::from_raw(u16::from_le_bytes([b[0], b[1]])) {
            CacheType::Campaign => Mode::Campaign,
            CacheType::Multiplayer => Mode::Multiplayer,
            CacheType::UserInterface => Mode::Shared,
            CacheType::Other(_) => Mode::Multiplayer,
        };
    }
    if disc::CAMPAIGN_LEVELS.contains(&m.stem.as_str()) {
        Mode::Campaign
    } else if disc::CAMPAIGN_EXTRAS.contains(&m.stem.as_str()) {
        Mode::Shared
    } else {
        Mode::Multiplayer
    }
}

fn is_daeh(head: &[u8], version: u32) -> bool {
    head.get(0..4) == Some(b"daeh") && word(head, 4) == Some(version)
}

/// Halo 1's groups a level can place, each with the Halo 2 group the import
/// makes of it. An actor variant becomes a character of its own path.
const PLACED: [(&[u8; 4], &[u8; 4]); 9] = [
    (b"actv", b"char"),
    (b"bipd", b"bipd"),
    (b"vehi", b"vehi"),
    (b"weap", b"weap"),
    (b"eqip", b"eqip"),
    (b"scen", b"scen"),
    (b"mach", b"mach"),
    (b"ctrl", b"ctrl"),
    (b"ssce", b"ssce"),
];

/// What of `map` a level can place, by its name in the store. A name the
/// store does not take is left out, as the import leaves it.
fn things_of(map: &H1Map) -> Vec<Thing> {
    let placed = |tag: &h1_map::Tag| {
        let (_, group) = PLACED.iter().find(|(from, _)| h1_map::Group::new(from) == tag.group)?;
        let key = crate::key::key(map::FourCC(**group), &tag.name).ok()?;
        Some(Thing { group: **group, path: key.path })
    };
    let mut out: Vec<Thing> = map.tags().iter().filter_map(placed).collect();
    out.sort();
    out.dedup();
    out
}

impl Finder for Halo1 {
    fn game(&self) -> GameInfo {
        GameInfo { key: GAME, label: "Halo 1", order: 0 }
    }

    fn disc(&self, d: &Disc) -> Claim {
        match d.layout {
            Layout::Xbox { title_id: disc::HALO1_TITLE_ID, .. } => Claim::Source("halo1-xbox", "Xbox"),
            _ => Claim::Unclaimed,
        }
    }

    fn map(&self, m: &MapFile) -> Claim {
        if is_daeh(&m.head, PC_RETAIL_VERSION) {
            Claim::Source("halo1-pc", "PC")
        } else if is_daeh(&m.head, CE_VERSION) {
            Claim::Source("ce", "Custom Edition")
        } else if ["bitmaps", "sounds", "loc"].contains(&m.stem.as_str()) {
            Claim::Resource
        } else if is_daeh(&m.head, h1_map::VERSION) {
            Claim::Rejected("Halo 1 Xbox map: import it from the Halo 1 disc".into())
        } else {
            Claim::Unclaimed
        }
    }

    fn mode(&self, map: &MapFile) -> Mode {
        mode_of(map)
    }

    /// The level's rendered card, as the store keeps it (`h2 h1 cards`,
    /// [`crate::preview_path`]): `<data>/tags/halo1/levels/<stem>/preview.png`.
    fn picture(&self, _source: &Found, stem: &str, data: &std::path::Path) -> Option<Vec<u8>> {
        let dir = data.join("tags").join(crate::key::Game::Halo1.dir());
        hostfs::read(crate::preview_path(&dir, stem)?).ok()
    }

    fn things(&self, source: &Found, stem: &str) -> Result<Vec<Thing>, String> {
        let map = if source.slug == "halo1-xbox" {
            disc::open_map(&source.path, stem)
        } else {
            let file = level_sources::map_file(&source.path, stem).ok_or_else(|| format!("no {stem}.map in {}", source.path.display()))?;
            H1Map::open(file)
        };
        map.map(|map| things_of(&map)).map_err(|e| format!("{stem}: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use level_sources::{Facts, MapDir};

    use super::*;

    fn head(version: u32, cache_type: u16) -> Vec<u8> {
        let mut h = vec![0u8; 0x800];
        h[0..4].copy_from_slice(b"daeh");
        h[4..8].copy_from_slice(&version.to_le_bytes());
        h[0x60..0x62].copy_from_slice(&cache_type.to_le_bytes());
        h
    }

    fn map(stem: &str, head: Vec<u8>) -> MapFile {
        MapFile { stem: stem.into(), head, ..MapFile::default() }
    }

    fn registry() -> Registry {
        let mut r = Registry::new();
        register(&mut r);
        level_sources::host::register(&mut r);
        r
    }

    #[test]
    fn pc_and_custom_edition_are_told_apart_by_cache_version() {
        let facts = Facts {
            folder: PathBuf::from("."),
            discs: Vec::new(),
            dirs: vec![
                MapDir {
                    path: PathBuf::from("pc"),
                    maps: vec![map("bloodgulch", head(PC_RETAIL_VERSION, 1)), map("a10", head(PC_RETAIL_VERSION, 0))],
                    tocs: Vec::new(),
                },
                MapDir { path: PathBuf::from("ce"), maps: vec![map("mymap", head(CE_VERSION, 1))], tocs: Vec::new() },
                // A Halo 2 folder and a bare resource map: not Halo 1's.
                MapDir { path: PathBuf::from("h2"), maps: vec![map("lockout", head(8, 1))], tocs: Vec::new() },
                MapDir { path: PathBuf::from("res"), maps: vec![map("bitmaps", vec![0u8; 0x800])], tocs: Vec::new() },
            ],
        };
        let mut r = Registry::new();
        register(&mut r);
        let found = r.find(&facts);
        let rows: Vec<_> = found.iter().map(|f| (f.slug, f.edition, f.path.to_str().unwrap())).collect();
        assert_eq!(rows, [("halo1-pc", "PC", "pc"), ("ce", "Custom Edition", "ce")]);
        let modes: Vec<_> = found[0].levels.iter().map(|l| (l.stem.as_str(), l.mode)).collect();
        assert_eq!(modes, [("bloodgulch", Mode::Multiplayer), ("a10", Mode::Campaign)]);
    }

    #[test]
    fn the_picture_is_the_stores_preview_and_none_before_it_exists() {
        let t = tempfile::tempdir().unwrap();
        let src = Found { game: GAME, slug: "ce", edition: "Custom Edition", path: PathBuf::from("ce"), levels: Vec::new() };
        assert_eq!(Halo1.picture(&src, "mymap", t.path()), None);
        let dir = crate::level_dir(&t.path().join("tags").join("halo1"), "mymap");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("preview.png"), b"\x89PNG invented").unwrap();
        assert_eq!(Halo1.picture(&src, "mymap", t.path()).as_deref(), Some(&b"\x89PNG invented"[..]));
        assert_eq!(Halo1.picture(&src, "other", t.path()), None);
    }

    #[test]
    fn a_levels_things_are_named_as_the_import_names_them() {
        use h1_map::testing::{Opts, Spec, build_with_extra_tags, compress, disc_image};
        let spec = |group, name| Spec { group, parent: None, name, data: Some(vec![0; 0x10]) };
        let extra = vec![
            spec(b"vehi", "Vehicles\\Warthog\\Warthog"),
            spec(b"actv", "characters\\grunt\\grunt minor"),
            spec(b"snd!", "sound\\test"),
        ];
        let map = compress(&build_with_extra_tags(&Opts::default(), extra).file);
        let t = tempfile::tempdir().unwrap();
        let image = t.path().join("halo1.iso");
        std::fs::write(&image, disc_image(disc::HALO1_TITLE_ID, &[("a30.map", map.clone())])).unwrap();
        std::fs::write(t.path().join("Own.MAP"), map).unwrap();
        let want = [
            Thing { group: *b"char", path: "halo1\\characters\\grunt\\grunt minor".into() },
            Thing { group: *b"vehi", path: "halo1\\vehicles\\warthog\\warthog".into() },
        ];
        let from = |slug, path| Found { game: GAME, slug, edition: "", path, levels: Vec::new() };
        let on_disc = from("halo1-xbox", image);
        assert_eq!(registry().things(&on_disc, "a30").unwrap(), want);
        assert!(Halo1.things(&on_disc, "b30").unwrap_err().contains("b30"));
        let loose = from("ce", t.path().to_path_buf());
        assert_eq!(Halo1.things(&loose, "own").unwrap(), want);
        assert!(Halo1.things(&loose, "gone").unwrap_err().contains("gone.map"));
    }

    #[test]
    fn the_xbox_disc_is_claimed_by_its_title_id_and_halo_2_leaves_it() {
        let d = |title_id| Disc {
            path: PathBuf::from("h1.iso"),
            bytes: 1,
            mtime: std::time::Duration::from_secs(1),
            layout: Layout::Xbox { title_id, title_name: String::new() },
            // No readable header: the campaign list decides.
            maps: vec![map("a10", Vec::new()), map("ui", Vec::new()), map("bloodgulch", Vec::new())],
        };
        let facts = Facts { folder: PathBuf::from("."), discs: vec![d(disc::HALO1_TITLE_ID)], dirs: Vec::new() };
        let found = registry().find(&facts);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].game, found[0].slug, found[0].edition), ("halo1", "halo1-xbox", "Xbox"));
        let modes: Vec<_> = found[0].levels.iter().map(|l| l.mode).collect();
        assert_eq!(modes, [Mode::Campaign, Mode::Shared, Mode::Multiplayer]);
        let h2 = Facts { discs: vec![d(level_sources::host::TITLE_ID)], ..facts };
        assert_eq!(registry().find(&h2)[0].game, "halo2");
    }
}
