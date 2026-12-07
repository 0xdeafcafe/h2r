//! PK5: compare the package build against applying the retail edits first
//! and then injecting the existing UI plan into the result.

use std::io::Cursor;
use std::path::Path;

use content_hash::Sha256;
use content::package::{Kind, Lock, Package, SetError, SetFile};
use ::game::ui_kit::{inject, retail_edits};
use map::{CacheType, Map};
use tags::ui::check::check_map;
use vfs::Rewrite as _;

use super::*;

fn ui_package() -> Loaded {
    // The package build injects every screen, the leaves' too; `h2` and
    // Studio register them at start, so the tests do the same here.
    game_facade::registration::register_screens();
    // The package's docs are read from the checkout: a tool with no boot
    // installs them itself.
    ::game::ui_kit::data::docs::install_checkout().unwrap();
    Loaded::from_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/ui")).unwrap()
}

fn replace_source(package: &mut Loaded, path: &str, text: String) {
    package.files.insert(path.into(), text.into_bytes());
    let lock = Lock::new(
        package
            .files
            .iter()
            .map(|(p, b)| (p.clone(), Sha256::of(b)))
            .collect(),
    );
    package.package = Package::new(package.package.manifest.clone(), lock).unwrap();
}

#[test]
fn ui_is_an_always_on_client_package() {
    for id in ["core", "ui"] {
        let settings = format!("off = [{id:?}]");
        assert_eq!(
            SetFile::from_toml(&settings),
            Err(SetError::AlwaysOn(id.into()))
        );
    }
    let ui = ui_package();
    assert_eq!(ui.package.name(), "ui");
    assert!(!ui.package.manifest.has_sim_item());
    assert_eq!(check_package(&ui), vec![]);
    let set = GameSet::assemble(vec![ui], vec![], Ok(Default::default()), &|_| false);
    assert!(set.listed[0].on && set.listed[0].always_on);
    let rewrite = PackageRewrite::new(set.loaded());
    for map in inject::MAPS {
        assert!(rewrite.wants(&format!("maps\\{map}.map")));
    }
    // The VR controller prompts are `maps = "all"` items: every map is built.
    assert!(rewrite.wants(r"maps\lockout.map"));
}

#[test]
fn the_package_builds_the_same_tags_on_every_ui_map() {
    for (stem, class, fixture) in [
        ("mainmenu", CacheType::MainMenu, inject::fixture::menu()),
        (
            "shared",
            CacheType::Shared,
            inject::fixture::interface(CacheType::Shared, "shared", &[200, 222, 223, 240]),
        ),
        (
            "single_player_shared",
            CacheType::SinglePlayerShared,
            inject::fixture::interface(
                CacheType::SinglePlayerShared,
                "single_player_shared",
                &[200, 222, 223, 240],
            ),
        ),
    ] {
        let mut ui = ui_package();
        // The retail edit in the fixture grows a block of the list template.
        // Its address must be resolved after the edit, including in every
        // injected screen that shares the template's text block.
        let edit = r"screen: 'ui\screens\retail_39'
edits:
  - op: duplicate
    block: text.0
    rect: [20, -100, 4, 100]
    as: text.1
  - op: set_string
    block: text.1
    name: example_copy
";
        // The fixture map has only the invented screen, so the package's other
        // retail edits (which name real screens) are dropped from it.
        let mut edit_sources = ui
            .package
            .manifest
            .items
            .iter()
            .filter(|item| item.kind == Kind::ScreenEdits)
            .map(|item| item.source.clone().unwrap());
        let path = edit_sources.next().unwrap();
        let others: Vec<_> = edit_sources.collect();
        ui.package
            .manifest
            .items
            .retain(|item| item.source.as_ref().is_none_or(|s| !others.contains(s)));
        for other in &others {
            ui.files.remove(other);
        }
        // This map has no `goof`: the setting pages have their own test.
        let pages: Vec<_> = ui
            .package
            .manifest
            .items
            .iter()
            .filter(|item| item.kind == Kind::Settings)
            .filter_map(|item| item.source.clone())
            .collect();
        ui.package
            .manifest
            .items
            .retain(|item| item.kind != Kind::Settings);
        for page in &pages {
            ui.files.remove(page);
        }
        // Nor the skin of those pages: it restyles a retail list tag the
        // invented map does not hold.
        let skins: Vec<_> = ui
            .package
            .manifest
            .items
            .iter()
            .filter(|item| item.kind == Kind::Skin)
            .filter_map(|item| item.source.clone())
            .collect();
        ui.package.manifest.items.retain(|item| item.kind != Kind::Skin);
        for skin in &skins {
            ui.files.remove(skin);
        }
        // Nor the retail bitmaps the art is appended to, nor the package's
        // own bitmaps (the VR prompts, a tag the plan does not add):
        // bitmap_images_tests covers those items.
        ui.package
            .manifest
            .items
            .retain(|item| !matches!(item.kind, Kind::BitmapImages | Kind::Bitmap));
        replace_source(&mut ui, &path, edit.into());
        let files = [(
            "invented".into(),
            retail_edits::parse("invented", edit).unwrap(),
        )];
        let edited =
            retail_edits::apply_all(&fixture, if stem == "mainmenu" { &files } else { &[] })
                .unwrap();
        assert!(edited.failed.is_empty(), "{:?}", edited.failed);
        let expected = inject::tag::add_screens(&edited.map, &inject::plan().unwrap()).unwrap();

        let target = Target {
            name: stem,
            scope: scope_of(class),
        };
        let (actual, report) = build_map(&fixture, std::slice::from_ref(&ui), &target).unwrap();
        assert_eq!(report.added.len(), expected.injected.len(), "{stem}");
        assert_eq!(report.changed.len(), 2, "{stem}");
        assert!(
            actual == expected.map,
            "{stem}: the package map differs from the direct build"
        );
        let mut map = Map::from_reader(Cursor::new(&actual)).unwrap();
        map.validate_checksum().unwrap();
        assert_eq!(check_map(&mut map).failures, Vec::<String>::new());

        let mut rewrite = PackageRewrite::new(vec![ui]);
        let served = rewrite
            .rewrite(&format!("maps\\{stem}.map"), &fixture)
            .unwrap();
        assert!(served == actual, "{stem}: the VFS served different bytes");
    }
}

#[test]
fn the_cache_key_covers_each_screen_source() {
    let ui = ui_package();
    let target = Target {
        name: "mainmenu",
        scope: content::package::MapScope::Mainmenu,
    };
    let hash = Sha256::of(&inject::fixture::menu());
    let key = |package: &Loaded| cache_key(&hash, std::slice::from_ref(package), &target);
    let original = key(&ui);
    let item = ui
        .package
        .manifest
        .items
        .iter()
        .find(|item| item.kind == Kind::Screens)
        .unwrap();
    for path in item.inputs.iter().chain(item.source.iter()) {
        let mut changed = ui.clone();
        let text = std::str::from_utf8(&ui.files[path]).unwrap();
        replace_source(&mut changed, path, format!("{text}\n# edited\n"));
        assert_ne!(key(&changed), original, "{path}");
    }
}

#[test]
fn the_settings_item_adds_our_pages_to_the_goof() {
    let mut ui = ui_package();
    ui.package
        .manifest
        .items
        .retain(|item| item.kind == Kind::Settings && item.source.as_deref() == Some("settings/more-options.yaml"));
    let item = ui.package.manifest.items[0].clone();
    ui.files
        .retain(|path, _| item.source.as_deref() == Some(path.as_str()));
    let package = Package::new(
        ui.package.manifest.clone(),
        Lock::new(
            ui.files
                .iter()
                .map(|(p, b)| (p.clone(), Sha256::of(b)))
                .collect(),
        ),
    )
    .unwrap();
    ui.package = package;
    let fixture = inject::fixture::menu_with_goof();
    let target = Target {
        name: "mainmenu",
        scope: content::package::MapScope::Mainmenu,
    };
    assert!(check_package(&ui).is_empty(), "{:?}", check_package(&ui));
    let (built, report) = build_map(&fixture, std::slice::from_ref(&ui), &target).unwrap();
    let doc = inject::settings::SettingsDoc::parse(
        "more-options",
        std::str::from_utf8(&ui.files["settings/more-options.yaml"]).unwrap(),
    )
    .unwrap();
    assert_eq!(report.added.len(), doc.rows().len());
    assert_eq!(report.changed.len(), 1, "the goof");
    let mut rebuilt = Map::from_reader(Cursor::new(&built)).unwrap();
    rebuilt.validate_checksum().unwrap();
    let sily: Vec<String> = rebuilt
        .tags()
        .iter()
        .filter(|t| t.group == map::FourCC(*b"sily"))
        .filter_map(|t| t.name.clone())
        .filter(|n| n.starts_with(inject::settings::TAG_DIR))
        .collect();
    assert_eq!(sily.len(), doc.rows().len());
    for s in &doc.rows() {
        assert!(sily.contains(&inject::settings::tag_name("more-options", &s.key)));
    }
    // A map with no goof is a named error, not a quiet skip.
    let err = build_map(
        &inject::fixture::menu(),
        std::slice::from_ref(&ui),
        &target,
    )
    .unwrap_err();
    assert!(err.to_string().contains("goof"), "{err}");
}
