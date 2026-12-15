use std::path::{Path, PathBuf};

use super::*;
use facts::{Disc, Layout, MapFile};

/// A Halo 2 header: `daeh`, version 8, the build string, the cache type.
pub(crate) fn h2_head(build: &str, cache_type: u32) -> Vec<u8> {
    let mut h = vec![0u8; facts::HEAD_LEN];
    h[0..4].copy_from_slice(b"daeh");
    h[4..8].copy_from_slice(&8u32.to_le_bytes());
    h[0x120..0x120 + build.len()].copy_from_slice(build.as_bytes());
    h[0x140..0x144].copy_from_slice(&cache_type.to_le_bytes());
    h
}

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), bytes).unwrap();
}

#[test]
fn gather_reads_the_folder_and_its_subfolders() {
    let t = tempfile::tempdir().unwrap();
    write(t.path(), "a.map", &h2_head(map::build::BUILD_STRING, 1));
    write(&t.path().join("vista"), "lockout.map", &h2_head("11081.07.04.30.0934.main", 1));
    write(&t.path().join("vista").join("deep"), "no.map", &h2_head("x", 1));
    write(t.path(), "notes.txt", b"hi");
    let f = Facts::gather(t.path());
    let dirs: Vec<_> = f.dirs.iter().map(|d| d.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(dirs.len(), 2, "the folder and one level of subfolders: {dirs:?}");
    assert_eq!(f.dirs[0].maps[0].stem, "a");
    assert_eq!(f.dirs[0].maps[0].head.len(), facts::HEAD_LEN);
    assert!(f.discs.is_empty());
}

#[test]
fn a_missing_folder_has_no_facts() {
    let f = Facts::gather(Path::new("/definitely/not/here"));
    assert!(f.dirs.is_empty() && f.discs.is_empty());
}

#[test]
fn halo2_finds_xbox_dlc_and_pc_by_content() {
    let t = tempfile::tempdir().unwrap();
    write(&t.path().join("dlc"), "ascension.map", &h2_head(map::build::BUILD_STRING, 1));
    write(&t.path().join("dlc"), "shared.map", &h2_head(map::build::BUILD_STRING, 3));
    write(&t.path().join("vista"), "lockout.map", &h2_head("11081.07.04.30.0934.main", 1));
    let found = host_registry().find(&Facts::gather(t.path()));
    let slugs: Vec<_> = found.iter().map(|f| (f.slug, f.edition)).collect();
    assert_eq!(slugs, [("dlc", "Xbox DLC"), ("halo2-vista", "PC")]);
    let dlc = &found[0];
    assert_eq!(dlc.levels.iter().map(|l| (l.stem.as_str(), l.mode)).collect::<Vec<_>>(), [
        ("ascension", Mode::Multiplayer),
        ("shared", Mode::Shared)
    ]);
    assert_eq!(found[1].levels[0].stem, "lockout");
}

#[test]
fn halo2_discs_by_layout_and_a_cache_type_decides_the_mode() {
    let maps = vec![
        MapFile { stem: "01a_tutorial".into(), head: h2_head(map::build::BUILD_STRING, 0), ..MapFile::default() },
        MapFile { stem: "lockout".into(), head: h2_head(map::build::BUILD_STRING, 1), ..MapFile::default() },
        MapFile { stem: "mainmenu".into(), head: h2_head(map::build::BUILD_STRING, 1), ..MapFile::default() },
    ];
    let disc = |layout, name: &str| Disc { path: PathBuf::from(name), bytes: 1, mtime: std::time::Duration::from_secs(1), layout, maps: maps.clone() };
    let facts = Facts {
        folder: PathBuf::from("."),
        discs: vec![
            disc(Layout::Xbox { title_id: host::TITLE_ID, title_name: "Halo 2".into() }, "h2.iso"),
            disc(Layout::MapPack, "pack.iso"),
            disc(Layout::Xbox { title_id: 1, title_name: "Other".into() }, "other.iso"),
            disc(Layout::Xbox360, "h3.iso"),
        ],
        dirs: Vec::new(),
    };
    let found = host_registry().find(&facts);
    assert_eq!(found.iter().map(|f| f.slug).collect::<Vec<_>>(), ["halo2", "mappack"]);
    let modes: Vec<_> = found[0].levels.iter().map(|l| l.mode).collect();
    assert_eq!(modes, [Mode::Campaign, Mode::Multiplayer, Mode::Shared]);
}

#[test]
fn games_sort_by_their_order_and_dedupe() {
    struct Fake(&'static str, u8);
    impl Finder for Fake {
        fn game(&self) -> GameInfo {
            GameInfo { key: self.0, label: self.0, order: self.1 }
        }
        fn disc(&self, d: &Disc) -> Claim {
            if d.path == Path::new(self.0) { Claim::Source("x", "E") } else { Claim::Unclaimed }
        }
        fn map(&self, _: &MapFile) -> Claim { Claim::Unclaimed }
        fn mode(&self, _: &MapFile) -> Mode { Mode::Shared }
    }
    let mut r = Registry::new();
    r.register(Box::new(Fake("c", 3)));
    r.register(Box::new(Fake("a", 1)));
    r.register(Box::new(Fake("b", 2)));
    r.register(Box::new(Fake("a", 1)));
    assert_eq!(r.games().iter().map(|g| g.key).collect::<Vec<_>>(), ["a", "b", "c"]);
    let facts = Facts {
        discs: ["b", "c", "a"].map(|path| Disc {
            path: path.into(), bytes: 1, mtime: std::time::Duration::ZERO, layout: Layout::MapPack, maps: Vec::new(),
        }).to_vec(),
        ..Facts::default()
    };
    let found = r.find(&facts);
    assert_eq!(found.iter().map(|f| f.game).collect::<Vec<_>>(), ["a", "b", "c"]);
}

#[test]
fn a_picture_comes_from_the_finder_of_the_sources_game_only() {
    struct Pics(&'static str, &'static [u8]);
    impl Finder for Pics {
        fn game(&self) -> GameInfo {
            GameInfo { key: self.0, label: self.0, order: 0 }
        }
        fn disc(&self, _: &Disc) -> Claim { Claim::Unclaimed }
        fn map(&self, _: &MapFile) -> Claim { Claim::Unclaimed }
        fn mode(&self, _: &MapFile) -> Mode { Mode::Shared }
        fn picture(&self, _: &Found, stem: &str, _: &Path) -> Option<Vec<u8>> {
            (stem == "yes").then(|| self.1.to_vec())
        }
    }
    let mut r = Registry::new();
    r.register(Box::new(Pics("a", b"A")));
    r.register(Box::new(Pics("b", b"B")));
    let src = |game| Found { game, slug: "x", edition: "E", path: PathBuf::from("p"), levels: Vec::new() };
    assert_eq!(r.picture(&src("b"), "yes", Path::new(".")), Some(b"B".to_vec()));
    assert_eq!(r.picture(&src("a"), "no", Path::new(".")), None);
    assert_eq!(r.picture(&src("c"), "yes", Path::new(".")), None, "a game with no finder has none");
}

#[test]
fn gather_reads_container_indexes_and_discovery_groups_them() {
    struct Tocs;
    impl Finder for Tocs {
        fn game(&self) -> GameInfo {
            GameInfo { key: "guest", label: "Guest", order: 9 }
        }
        fn disc(&self, _: &Disc) -> Claim { Claim::Unclaimed }
        fn map(&self, _: &MapFile) -> Claim { Claim::Unclaimed }
        fn mode(&self, _: &MapFile) -> Mode { Mode::Shared }
        fn container(&self, toc: &TocFile) -> Claim {
            if toc.head.get(0..4) == Some(b"-==-") {
                Claim::Source("guest-tocs", "Edition")
            } else {
                Claim::Unclaimed
            }
        }
        fn container_level(&self, toc: &TocFile) -> Level {
            Level { stem: toc.stem.clone(), mode: Mode::Shared }
        }
    }
    let t = tempfile::tempdir().unwrap();
    let mut head = vec![0u8; facts::TOC_HEAD_LEN];
    head[0..4].copy_from_slice(b"-==-");
    write(t.path(), "a.utoc", &head);
    write(t.path(), "b.utoc", &head);
    write(t.path(), "other.txt", b"no");
    let facts = Facts::gather(t.path());
    assert_eq!(facts.dirs[0].tocs.len(), 2);
    assert_eq!(facts.dirs[0].tocs[0].stem, "a");
    assert_eq!(facts.dirs[0].tocs[0].head.len(), facts::TOC_HEAD_LEN);
    let mut r = Registry::new();
    r.register(Box::new(Tocs));
    let found = r.find(&facts);
    assert_eq!(found.len(), 1, "one source for the folder");
    assert_eq!(found[0].path, t.path());
    assert_eq!(found[0].levels.len(), 2);
}
