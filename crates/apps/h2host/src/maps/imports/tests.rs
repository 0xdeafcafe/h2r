use super::*;
use crate::Layout;

fn temp(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("h2-seed-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

pub(crate) fn fixture(root: &Path, selected: &str) {
    put(
        root,
        MARKER,
        format!("v1 0123456789abcdef0123456789abcdef {selected}\n").as_bytes(),
    );
    put(root, "tags/repo.txt", b"h2 tag repository\nformat 1\n");
    put(root, "tags/extract.toml", b"extractor = 1\n");
    put(
        root,
        "tags/tags/globals/globals.matg",
        b"H2TG shared template",
    );
    put(root, &format!("tags/raw/aa/{}", "a".repeat(64)), b"data");
    put(root, "tags/maps/mainmenu.txt", b"map");
    for game in selected.split(' ') {
        let dir = root.join("tags").join(game);
        let record = format!(
            "stem = 'test'\nkind = 'multiplayer'\nsource = 'disc'\nsandbox = 'halo2'\nscenario = 'scnr:{game}\\test'\n"
        );
        let level = LevelEntry::from_toml("test.toml", &record).unwrap();
        let revision =
            level_store::revision("index", &BTreeMap::from([("test".to_string(), level)]));
        put(&dir, "levels/test.toml", record.as_bytes());
        put(&dir, "levels/test/preview.jpg", b"preview");
        put(&dir, "index", b"index");
        put(&dir, "sources.txt", b"disc");
        put(&dir, "revision", revision.as_bytes());
        put(root, &format!("tags/tags/{game}/test.scnr"), b"H2TG level");
    }
}

#[test]
fn every_device_seeds_selected_levels_and_shared_templates_without_overwriting_saves() {
    let t = temp("bundle");
    put(&t, "apple/disc/default.xbe", b"XBEH");
    for layout in [
        Layout::for_android(&t.join("quest"), &t.join("lib")),
        Layout::new(&t.join("apple"), &t.join("cache"), Some(&t.join("docs"))),
        Layout::for_package(&t.join("package"), &t.join("local")),
    ] {
        let seed = layout.bundled_cache.join(super::super::SEED_DIR);
        fixture(&seed, "halo1 halo3");
        let variant = "game-variants/Halo 1 Rally.h2variant";
        let extra = [
            "h1/weapon-glyphs.h1wg",
            "h3/weapon-glyphs.h3wg",
            "campaigns/halo1/cards/test.png",
            "materials/test-bsp0/textures.h2tp",
            "materials/test-bsp0/water.h2wp",
            "lightmaps/test-bsp0/transport.h2gi",
            "tags/tags/halo1/object.736b7920~deadbeef0123",
        ];
        for path in extra {
            put(&seed, path, b"H2TG payload");
        }
        let foreign = [
            "settings.toml",
            "disk/Partition1/UDATA/save",
            "game-variants/unknown.h2variant",
            "tags/halo3/import.log",
            "tags/halo1/levels/test/run.sh",
            "tags/tags/halo1/extra.sh",
            "tags/maps/extra.exe",
            "tags/raw/aa/fake",
            "packages/set.toml",
            "campaigns/halo1/campaign.toml",
        ];
        for path in foreign {
            put(&seed, path, b"ignore");
        }
        put(&seed, variant, b"default");
        put(&layout.data, variant, b"player");
        assert!(layout.install_content().unwrap() > 0);
        assert_eq!(layout.install_content().unwrap(), 0);
        for path in extra {
            assert!(layout.data.join(path).is_file(), "{path}");
        }
        for path in foreign {
            assert!(!layout.data.join(path).exists(), "{path}");
        }
        assert_eq!(fs::read(layout.data.join(variant)).unwrap(), b"player");
        let keys = boot::finish_stamp::read_levels_index(&layout.data).unwrap();
        assert!(keys.contains("halo1\\test") && keys.contains("halo3\\test"));
        let tags = boot::store_status::root(&layout.data);
        assert!(tags.join("tags/globals/globals.matg").is_file());
        for game in [Game::Halo1, Game::Halo3] {
            assert!(LevelEntry::read_in(game, &tags, "test").unwrap().is_some());
        }
    }
    fs::remove_dir_all(t).unwrap();
}

#[test]
fn unmarked_stale_or_unselected_stores_do_not_install() {
    let t = temp("scope");
    let to = t.join("data");
    let from = t.join("seed");
    fixture(&from, "halo1 halo3");
    fs::remove_file(from.join(MARKER)).unwrap();
    assert_eq!(install(&from, &to).unwrap(), 0);
    put(&from, MARKER, b"v1 bad halo1");
    assert!(install(&from, &to).is_err());
    fixture(&from, "halo3");
    put(&from, "tags/halo3/index", b"truncated");
    assert!(install(&from, &to).is_err());
    assert!(!to.exists());
    fixture(&from, "halo3");
    assert!(install(&from, &to).unwrap() > 0);
    assert!(!to.join("tags/halo1").exists());
    assert!(!to.join("tags/tags/halo1").exists());
    assert!(to.join("tags/halo3/levels/test.toml").is_file());
    fs::remove_dir_all(t).unwrap();
}

#[cfg(unix)]
#[test]
fn source_and_destination_links_do_not_redirect_game_imports() {
    use std::os::unix::fs::symlink;
    let t = temp("links");
    let to = t.join("data");
    let from = t.join("seed");
    fixture(&from, "halo1");
    let outside = t.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&to).unwrap();
    symlink(&outside, to.join("tags")).unwrap();
    assert!(install(&from, &to).is_err());
    assert!(!to.join(MARKER).exists());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    fs::remove_file(to.join("tags")).unwrap();
    symlink(&outside, from.join("tags/tags/halo1/extra")).unwrap();
    put(&outside, "extra.scnr", b"H2TG unexpected");
    assert!(install(&from, &to).unwrap() > 0);
    assert!(!to.join("tags/tags/halo1/extra").exists());
    fs::remove_dir_all(t).unwrap();
}

/// A custom map package as Studio writes it under `<data>/maps`, with its
/// receipt, a source and a baked lightmap beside it.
fn custom(root: &Path, name: &str) {
    let map = format!("a whole map called {name}");
    let sha = content_hash::Sha256::of(map.as_bytes());
    put(root, &format!("maps/{name}/{name}.map"), map.as_bytes());
    let manifest = format!(
        "[package]\nformat = 1\nname = \"{name}\"\ntool = \"studio\"\n\n[base]\nmap = \"{name}\"\nderived = true\n\n[[patch]]\nfile = \"{name}.map\"\nsha256 = \"{sha}\"\n"
    );
    put(root, &format!("maps/{name}/{MANIFEST_FILE}"), manifest.as_bytes());
    put(root, &format!("maps/{name}/report.json"), b"{}");
    put(root, &format!("maps/{name}/sources/blockout.yaml"), b"brushes");
    put(root, &format!("lightmaps/{name}-bsp0/{}.h2lm", "c".repeat(64)), b"bundle");
}

fn mark(root: &Path, selected: &str) {
    put(
        root,
        MARKER,
        format!("v1 0123456789abcdef0123456789abcdef {selected}\n").as_bytes(),
    );
}

#[test]
fn custom_maps_install_their_named_files_alone_or_beside_imported_levels() {
    let t = temp("custom");
    let (from, to) = (t.join("seed"), t.join("data"));
    custom(&from, "courtyard");
    mark(&from, "maps");
    put(&from, "lightmaps/courtyard-bsp0/transport.h2gi", b"Halo 3 only");
    assert!(install(&from, &to).unwrap() > 0);
    let bundle = format!("lightmaps/courtyard-bsp0/{}.h2lm", "c".repeat(64));
    for path in ["maps/courtyard/manifest.toml", "maps/courtyard/courtyard.map", &bundle, MARKER] {
        assert!(to.join(path).is_file(), "{path}");
    }
    for path in [
        "maps/courtyard/report.json",
        "maps/courtyard/sources",
        "lightmaps/courtyard-bsp0/transport.h2gi",
        "tags",
    ] {
        assert!(!to.join(path).exists(), "{path}");
    }
    assert_eq!(install(&from, &to).unwrap(), 0, "a current receipt");

    // Beside Halo 1: one receipt, both installed, the level index built.
    let (mixed, to) = (t.join("mixed"), t.join("data-mixed"));
    fixture(&mixed, "halo1");
    custom(&mixed, "courtyard");
    mark(&mixed, "halo1 maps");
    assert!(install(&mixed, &to).unwrap() > 0);
    assert!(to.join("maps/courtyard/courtyard.map").is_file());
    assert!(to.join("tags/halo1/levels/test.toml").is_file());
    let keys = boot::finish_stamp::read_levels_index(&to).unwrap();
    assert!(keys.contains("halo1\\test"));
    fs::remove_dir_all(t).unwrap();
}

#[test]
fn stale_missing_or_unmarked_custom_maps_do_not_install() {
    let t = temp("custom-refused");
    let (from, to) = (t.join("seed"), t.join("data"));
    custom(&from, "courtyard");
    assert_eq!(install(&from, &to).unwrap(), 0, "no marker, no import");
    for bad in ["", "custom", "maps halo1", "maps maps", "halo3 halo1 maps"] {
        mark(&from, bad);
        assert!(install(&from, &to).is_err(), "{bad:?}");
    }
    mark(&from, "maps");
    put(&from, "maps/courtyard/courtyard.map", b"edited after its manifest");
    assert!(install(&from, &to).is_err(), "stale");
    fs::remove_file(from.join("maps/courtyard/courtyard.map")).unwrap();
    assert!(install(&from, &to).is_err(), "missing a named file");
    fs::remove_dir_all(from.join("maps/courtyard")).unwrap();
    assert!(install(&from, &to).is_err(), "marked with no maps");
    custom(&from, "cache");
    assert!(install(&from, &to).is_err(), "the resolver's cache is no map");
    assert!(!to.join("maps").exists() && !to.join(MARKER).exists());
    fs::remove_dir_all(t).unwrap();
}
