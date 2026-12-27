//! Tag types named one way in both "by type" lists, at 1440x900 and
//! 1100x760, one PNG each in `<temp>/studio-frame-shots/tag-types/`:
//!
//! - `library-by-type`: All tags, by class;
//! - `sidebar-by-type`: This scenario scope, Type arrangement.
//!
//! The invented fixture stores `bipd` and `BIPD` (one Biped type; the unit
//! tests also pass a `bipd ` string with a trailing space), two groups the
//! old list had no word for (`bsdt`, `MGS2`), and a type with no word
//! (`zz  `). Every PNG is written before the test fails; what was not found
//! is listed together.
use super::*;

use crate::app::frame::LibraryScope;
use crate::app::map_tags::Arrange;
use crate::app::App;
use crate::script::{Button, Step};
use map::{
    FourCC,
    build::{Block, TagPayload, TagSet},
};
use tags::registry::Registry;
use tags::repo::store::Manifest;
use tags::repo::{TagKey, TagRepo};

/// The reference windows.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

/// The fixture's tags as `(group, path)`: `bipd` and `BIPD` are one Biped
/// type; `bsdt` and `MGS2` had no word in `group_word`; `zz  ` has none.
fn fixture_tags() -> Vec<(FourCC, &'static str)> {
    [
        (b"bipd", "characters\\elite"),
        (b"BIPD", "characters\\grunt"),
        (b"bipd", "characters\\marine"),
        (b"bsdt", "levels\\glass\\window"),
        (b"MGS2", "levels\\regret\\shaft_volume"),
        (b"zz  ", "misc\\unlabelled"),
        (b"weap", "weapons\\battle_rifle"),
    ]
    .into_iter()
    .map(|(g, p)| (FourCC(*g), p))
    .collect()
}

/// The repository of the fixture for the Everything scope.
fn write_repo(data: &std::path::Path) {
    let mut repo = TagRepo::create(data.join("tags")).unwrap();
    let scenario = TagKey::new(FourCC(*b"scnr"), "scenarios\\multi\\example");
    let tags: Vec<(TagKey, Option<String>)> = fixture_tags()
        .into_iter()
        .map(|(group, path)| {
            let key = TagKey::new(group, path);
            let p = repo.path_of(&key, None);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"placeholder").unwrap();
            (key, None)
        })
        .collect();
    let sp = repo.path_of(&scenario, None);
    std::fs::create_dir_all(sp.parent().unwrap()).unwrap();
    std::fs::write(sp, b"placeholder").unwrap();
    repo.put_manifest(
        &Manifest {
            map: "example".to_owned(),
            name: "example".to_owned(),
            scenario: Some(scenario.clone()),
            tags: std::iter::once((scenario, None)).chain(tags).collect(),
            ..Default::default()
        },
        b"header",
    )
    .unwrap();
}

/// The open map of the fixture for the This scenario scope.
fn open_map(dir: &std::path::Path) -> App {
    let mut set = TagSet::new(map::CacheType::Multiplayer, "example", "scenarios\\multi\\example");
    for group in [b"matg", b"scnr"] {
        set.add_group(FourCC(*group), None, None);
    }
    for (group, _) in fixture_tags() {
        set.add_group(group, None, None);
    }
    set.globals = set.add_tag(FourCC(*b"matg"), "globals", TagPayload::Built(Block::zeroed(0x284))).unwrap();
    set.scenario = set
        .add_tag(FourCC(*b"scnr"), "scenarios\\multi\\example", TagPayload::Built(Block::zeroed(0x3e0)))
        .unwrap();
    for (group, path) in fixture_tags() {
        set.add_tag(group, path, TagPayload::Built(Block::zeroed(16))).unwrap();
    }
    let (mut app, ..) = crate::app::tag_tests::opened_with_registry(
        dir,
        set.build().unwrap().0,
        Registry::builtin(),
    );
    // Opening a loose map loads it on a worker; land it, then read its tags
    // on the UI thread (`adopt_tags` can leave the document to `sync_tags`).
    app.wait_loads();
    app.sync_tags();
    assert!(app.session.is_open(), "the fixture map opens");
    assert!(app.tags.is_open(), "the fixture map's tags load: {:?}", app.tags.error);
    app.session.set_allow_growth(false);
    app.tags.allow_growth = false;
    app
}

fn out() -> std::path::PathBuf {
    let dir = super::frame_shots::out_dir().join("tag-types");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h2studio-tag-types-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Write the shot, then collect what the scene and the layout gate miss.
fn snap(h: &mut Headless, app: &mut App, name: &str, size: [f32; 2], missing: &mut Vec<String>) {
    let path = out().join(format!("{name}-{}x{}.png", size[0], size[1]));
    if let Err(e) = h.screenshot(app, 5, &path) {
        missing.push(format!("{name} {size:?}: not written: {e}"));
    }
    let (items, windows) = (h.scene.items.clone(), h.scene.windows.clone());
    let mut found = crate::ui::controls::check(&items, &h.controls);
    found.extend(crate::ui::controls::check_id_conflicts(&std::mem::take(&mut h.id_conflicts)));
    let widths = super::gate::text_widths(h, items.iter());
    found.extend(
        crate::layout_check::check(&items, &windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &windows))
            .chain(crate::layout_check::check_text(&items, |t| widths.get(t).copied()))
            .map(|f| f.line()),
    );
    missing.extend(found.into_iter().map(|f| format!("{name} {size:?}: {f}")));
}

fn expect(h: &Headless, id: &str, what: &str, size: [f32; 2], missing: &mut Vec<String>) {
    if h.scene.find(id).is_err() {
        missing.push(format!("{what} {size:?}: {id} is not drawn"));
    }
}

#[test]
fn tag_types_read_one_way_in_both_by_type_lists() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut missing = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };

        // The sidebar's This scenario scope in the Type arrangement.
        let dir = temp(&format!("sidebar-{}", size[0]));
        write_repo(&dir.join("data"));
        let mut app = open_map(&dir);
        app.start_index();
        app.wait_index();
        // It lies over Games; the World and the Start Page have the
        // library as a pane.
        h.frames(&mut app, 1).unwrap();
        app.open_page("games").unwrap();
        app.show_library(Some(LibraryScope::Scenario));
        app.frame.map_tags.arrange = Arrange::Type;
        app.frame.map_tags.text.clear();
        app.frame.map_tags.classes.clear();
        app.frame.map_tags.uses_of = None;
        h.frames(&mut app, 5).unwrap();
        // A class header's row is its plural name; the count is its note
        // and the code is in its tooltip.
        let biped_header = "Bipeds###sidebar-tags-bipd";
        expect(&h, biped_header, "the sidebar's one Biped header", size, &mut missing);
        expect(&h, "Breakable surfaces###sidebar-tags-bsdt", "the sidebar's Breakable surfaces", size, &mut missing);
        expect(&h, "Light volumes###sidebar-tags-mgs2", "the sidebar's Light volumes", size, &mut missing);
        if h.scene.find(biped_header).is_ok() {
            let _ = h.step(&mut app, &Step::Click(biped_header.to_owned(), Button::Left));
            h.frames(&mut app, 3).unwrap();
        }
        snap(&mut h, &mut app, "sidebar-by-type", size, &mut missing);
        let _ = std::fs::remove_dir_all(&dir);

        // The library's All tags scope, by class.
        let dir = temp(&format!("library-{}", size[0]));
        write_repo(&dir.join("data"));
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.start_index();
        app.wait_index();
        app.show_library(Some(LibraryScope::Everything));
        app.frame.tags_home.by_type = true;
        h.frames(&mut app, 5).unwrap();
        expect(&h, "##lib-here-dir-Biped  bipd", "the library's one Biped folder", size, &mut missing);
        expect(&h, "##lib-here-dir-Breakable surface  bsdt", "the library's Breakable surface folder", size, &mut missing);
        expect(&h, "##lib-here-dir-Light volume  mgs2", "the library's Light volume folder", size, &mut missing);
        expect(&h, "##lib-here-dir-zz", "the library's unnamed group folder", size, &mut missing);
        if h.scene.find("##lib-here-dir-Biped  bipd").is_ok() {
            let _ = h.step(&mut app, &Step::Click("##lib-here-dir-Biped  bipd".to_owned(), Button::Left));
            h.frames(&mut app, 3).unwrap();
        }
        snap(&mut h, &mut app, "library-by-type", size, &mut missing);
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(missing.is_empty(), "every shot is in {}; findings:\n{}", out().display(), missing.join("\n"));
}

/// The map fixture holds three biped tags, two stored as `bipd` and one as
/// `BIPD`, and two that had no word in `group_word`.
#[test]
fn the_fixture_map_holds_mixed_case_and_unnamed_groups() {
    let dir = temp("check");
    let app = open_map(&dir);
    let tags = app.tags.tags();
    let count = |code: &[u8; 4]| tags.iter().filter(|t| t.group.0 == *code).count();
    assert_eq!(count(b"bipd"), 2);
    assert_eq!(count(b"BIPD"), 1);
    assert_eq!(count(b"bsdt"), 1);
    assert_eq!(count(b"MGS2"), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
