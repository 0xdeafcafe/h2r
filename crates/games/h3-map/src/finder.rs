//! Halo 3's finder for the Open level picker (`level_sources::Finder`,
//! docs/dev/multi-game.md, "Level sources"). It claims an Xbox 360 disc
//! whose maps are cache version 11 (`head`, big-endian version word) and
//! names its maps by their header's map type (`+0x13c`). Loose cache
//! version 11 maps in a folder (an `h3x/` beside the disc: extra and DLC
//! maps) are a source of their own, [`DLC_SLUG`]; the import reads the
//! shared maps they name from the disc (docs/games/h3/import.md, "Loose
//! maps").

use std::io::Read;
use std::path::{Path, PathBuf};

use level_sources::{Claim, Disc, Finder, Found, GameInfo, Layout, MapFile, Mode, Registry, Thing};

use crate::header::VERSION;
use crate::{H3Map, MapType};

/// The game's key.
pub const GAME: &str = "halo3";

/// The slug of a folder of loose Halo 3 maps (`h3x/`).
pub const DLC_SLUG: &str = "halo3-dlc";

/// Halo 3's finder.
pub struct Halo3;

/// Add Halo 3's finder (called once, from the composition root).
pub fn register(r: &mut Registry) {
    r.register(Box::new(Halo3));
}

fn is_h3(m: &MapFile) -> bool {
    is_h3_head(&m.head)
}

/// Whether `head` starts a Halo 3 map: `head`, cache version 11 big-endian.
fn is_h3_head(head: &[u8]) -> bool {
    head.get(0..4) == Some(b"head")
        && head.get(4..8).is_some_and(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]) == VERSION)
}

/// The loose Halo 3 maps in `folder` and its immediate subfolders (the
/// folders the picker reads, `h3x/` among them), the ones [`Halo3`] claims
/// as [`DLC_SLUG`], sorted by path. Only each `.map`'s first eight bytes
/// are read; disc images are not opened.
pub fn loose_maps(folder: &Path) -> Vec<PathBuf> {
    let sorted = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map_or_else(|_| Vec::new(), |rd| rd.flatten().map(|e| e.path()).collect());
        v.sort();
        v
    };
    let top = sorted(folder);
    let subs: Vec<PathBuf> = top.iter().filter(|p| p.is_dir()).cloned().collect();
    let mut out = Vec::new();
    for path in top.into_iter().chain(subs.iter().flat_map(|d| sorted(d))) {
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")) || !path.is_file() {
            continue;
        }
        let mut head = Vec::with_capacity(8);
        let read = std::fs::File::open(&path).and_then(|f| f.take(8).read_to_end(&mut head));
        if read.is_ok() && is_h3_head(&head) {
            out.push(path);
        }
    }
    out.sort();
    out
}

fn mode_of(m: &MapFile) -> Mode {
    match MapType::of_head(&m.head) {
        Some(MapType::Campaign) => Mode::Campaign,
        Some(MapType::Multiplayer) => Mode::Multiplayer,
        Some(_) => Mode::Shared,
        None => Mode::Multiplayer,
    }
}

/// The groups a level can place. The import keeps each one's code.
const PLACED: [&[u8; 4]; 11] =
    [b"char", b"bipd", b"vehi", b"weap", b"eqip", b"scen", b"bloc", b"mach", b"ctrl", b"ssce", b"crea"];

/// What of `map` a level can place, by its name in the store: the game's
/// prefix and the path in lower case. A tag with no name or no data in this
/// map is left out.
fn things_of<R: Read + std::io::Seek>(map: &H3Map<R>) -> Vec<Thing> {
    let placed = |i: usize| {
        let id = map.tag_id(i)?;
        let tag = map.tag(id).ok().filter(|t| t.vaddr != 0)?;
        let code = map.groups().get(usize::try_from(tag.group).ok()?)?.code.0.to_be_bytes();
        let path = map.tag_name(id).filter(|_| PLACED.contains(&&code))?;
        Some(Thing { group: code, path: format!("{GAME}\\{}", path.to_ascii_lowercase()) })
    };
    let mut out: Vec<Thing> = (0..map.tags().len()).filter_map(placed).collect();
    out.sort();
    out.dedup();
    out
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
            Claim::Source(DLC_SLUG, "Xbox 360 DLC")
        } else {
            Claim::Unclaimed
        }
    }

    fn mode(&self, map: &MapFile) -> Mode {
        mode_of(map)
    }

    /// [`level_picture`] with the checkout's official pictures
    /// ([`crate::level_info::FALLBACK_PICTURES`]).
    fn picture(&self, source: &Found, stem: &str, data: &std::path::Path) -> Option<Vec<u8>> {
        level_picture(source, stem, data, Path::new(crate::level_info::FALLBACK_PICTURES))
    }

    fn things(&self, source: &Found, stem: &str) -> Result<Vec<Thing>, String> {
        let open = |path: &Path| std::fs::File::open(path).map(std::io::BufReader::new).map_err(|e| format!("{}: {e}", path.display()));
        let said = |e: crate::Error| format!("{stem}: {e}");
        if source.slug == DLC_SLUG {
            let file = level_sources::map_file(&source.path, stem).ok_or_else(|| format!("no {stem}.map in {}", source.path.display()))?;
            return H3Map::open(open(&file)?).map(|map| things_of(&map)).map_err(said);
        }
        let path = format!("{}{stem}.map", crate::disc::MAPS_DIR);
        crate::disc::open_map(open(&source.path)?, &path).map(|map| things_of(&map)).map_err(said)
    }
}

/// Level `stem`'s picture, best first: the one the import keeps
/// (`<data>/tags/halo3/levels/<stem>/preview.jpg`), the one the disc
/// carries for the map (`maps/info/<stem>.mapinfo` names
/// `maps/images/<name>.blf`, [`crate::level_info`]), else the official
/// picture in `fallback` ([`crate::level_info::fallback_picture`]): the DLC
/// maps, whose loose files carry none.
pub fn level_picture(source: &Found, stem: &str, data: &Path, fallback: &Path) -> Option<Vec<u8>> {
    let kept = data.join("tags").join("halo3").join("levels").join(stem).join("preview.jpg");
    if let Ok(bytes) = std::fs::read(kept) {
        return Some(bytes);
    }
    let open = || std::fs::File::open(&source.path).map(std::io::BufReader::new);
    let disc = || {
        let info = crate::level_info::read_info(open().ok()?, stem).ok()?;
        crate::level_info::read_picture(open().ok()?, &info).ok()
    };
    disc().or_else(|| crate::level_info::fallback_picture(fallback, stem))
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
    fn the_picture_is_the_imports_jpeg_else_the_discs_else_the_fallback() {
        let t = std::env::temp_dir().join(format!("h3-finder-picture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let fallback = t.join("fallback");
        let src = Found { game: GAME, slug: "halo3", edition: "Xbox 360", path: t.join("not-a-disc.iso"), levels: Vec::new() };
        assert_eq!(level_picture(&src, "guardian", &t, &fallback), None, "no import, no readable disc, no fallback");
        let dir = t.join("tags").join("halo3").join("levels").join("guardian");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("preview.jpg"), [0xff, 0xd8, 0xff, 0xd9]).unwrap();
        assert_eq!(level_picture(&src, "guardian", &t, &fallback), Some(vec![0xff, 0xd8, 0xff, 0xd9]));
        assert_eq!(level_picture(&src, "zanzibar", &t, &fallback), None);
        // A DLC map: a folder of loose maps, no `.blf`; the official picture.
        let dlc = Found { game: GAME, slug: DLC_SLUG, edition: "Xbox 360 DLC", path: t.join("h3x"), levels: Vec::new() };
        std::fs::create_dir_all(&fallback).unwrap();
        std::fs::write(fallback.join("warehouse.jpg"), [0xff, 0xd8, 0x00, 0xff, 0xd9]).unwrap();
        assert_eq!(level_picture(&dlc, "warehouse", &t, &fallback), Some(vec![0xff, 0xd8, 0x00, 0xff, 0xd9]));
        // The import's picture comes before the fallback.
        std::fs::write(fallback.join("guardian.jpg"), [0xff, 0xd8, 0x01, 0xff, 0xd9]).unwrap();
        assert_eq!(level_picture(&src, "guardian", &t, &fallback), Some(vec![0xff, 0xd8, 0xff, 0xd9]));
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_loose_maps_things_are_named_as_the_import_names_them() {
        use crate::testing::tag_map;
        let t = std::env::temp_dir().join(format!("h3-finder-things-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t).unwrap();
        // The invented map's scenario, read as a crate.
        let mut map = tag_map(&[], &[], &[]);
        let at = map.windows(4).rposition(|w| w == b"scnr").unwrap();
        map[at..at + 4].copy_from_slice(b"bloc");
        std::fs::write(t.join("Invented.map"), map).unwrap();
        let source = Found { game: GAME, slug: DLC_SLUG, edition: "", path: t.clone(), levels: Vec::new() };
        let things = Halo3.things(&source, "invented").unwrap();
        assert_eq!(things, [Thing { group: *b"bloc", path: "halo3\\levels\\invented\\invented".into() }]);
        assert!(Halo3.things(&source, "gone").unwrap_err().contains("gone.map"));
        let disc = Found { slug: "halo3", path: t.join("none.iso"), ..source };
        assert!(Halo3.things(&disc, "guardian").is_err());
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

    #[test]
    fn loose_cache_version_11_maps_are_a_halo_3_dlc_source() {
        let loose = |stem: &str, head: Vec<u8>| MapFile {
            path: PathBuf::from(format!("h3x/{stem}.map")),
            stem: stem.into(),
            bytes: head.len() as u64,
            head,
            ..MapFile::default()
        };
        let mut h2 = vec![0u8; 0x800];
        h2[0..4].copy_from_slice(b"daeh");
        h2[4..8].copy_from_slice(&8u32.to_le_bytes());
        let facts = Facts {
            folder: PathBuf::from("."),
            discs: Vec::new(),
            dirs: vec![level_sources::MapDir {
                path: PathBuf::from("h3x"),
                maps: vec![loose("armory", head(1)), loose("halo2map", h2), loose("sandbox", head(1))],
                tocs: Vec::new(),
            }],
        };
        let mut r = Registry::new();
        register(&mut r);
        let d = r.discover(&facts);
        assert_eq!(d.sources.len(), 1);
        let found = &d.sources[0].found;
        assert_eq!((found.game, found.slug, found.edition), (GAME, DLC_SLUG, "Xbox 360 DLC"));
        assert_eq!(found.path, PathBuf::from("h3x"));
        let levels: Vec<_> = found.levels.iter().map(|l| (l.stem.as_str(), l.mode)).collect();
        assert_eq!(levels, [("armory", Mode::Multiplayer), ("sandbox", Mode::Multiplayer)]);
        let files: Vec<_> = d.sources[0].files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(files, [PathBuf::from("h3x/armory.map"), PathBuf::from("h3x/sandbox.map")]);
        // Only Halo 3 is registered here, so the Halo 2 map is unknown.
        assert_eq!(d.unknown.len(), 1);
    }

    #[test]
    fn loose_maps_lists_the_folders_and_subfolders_halo_3_maps_only() {
        let t = std::env::temp_dir().join(format!("h3-finder-loose-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let h3x = t.join("h3x");
        let deep = h3x.join("deeper");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(h3x.join("Armory.MAP"), head(1)).unwrap();
        std::fs::write(t.join("top.map"), head(1)).unwrap();
        std::fs::write(h3x.join("notes.txt"), head(1)).unwrap();
        std::fs::write(h3x.join("h2.map"), b"daeh\x08\0\0\0").unwrap();
        std::fs::write(h3x.join("short.map"), b"head").unwrap();
        // Two levels down is past the picker's reach.
        std::fs::write(deep.join("hidden.map"), head(1)).unwrap();
        assert_eq!(loose_maps(&t), [h3x.join("Armory.MAP"), t.join("top.map")]);
        assert!(loose_maps(&t.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&t);
    }
}
