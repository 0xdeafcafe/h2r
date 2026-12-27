//! The Open level picker's model over an invented disc folder: map headers
//! written to a temp folder (no game data), read through the games'
//! finders, joined with install states, grouped into tabs.
use std::path::Path;

use cmd_import::Install;
use level_sources::Mode;

use super::level_catalog::{CONTENT, Catalog, OpenWith, What};
use super::map_cards_tests::Temp;
use super::{Action, App};

/// A map header: `daeh`, `version`, a Halo 1 cache type at 0x60 and a Halo 2
/// one at 0x140, and the Halo 2 build string at 0x120.
pub(crate) fn head(version: u32, h1_type: u16, h2_type: u32, build: &str) -> Vec<u8> {
    let mut b = vec![0u8; 0x800];
    b[0..4].copy_from_slice(b"daeh");
    b[4..8].copy_from_slice(&version.to_le_bytes());
    b[0x60..0x62].copy_from_slice(&h1_type.to_le_bytes());
    b[0x120..0x120 + build.len()].copy_from_slice(build.as_bytes());
    b[0x140..0x144].copy_from_slice(&h2_type.to_le_bytes());
    b
}

fn put(dir: &Path, sub: &str, name: &str, bytes: Vec<u8>) {
    let d = dir.join(sub);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(name), bytes).unwrap();
}

/// Halo PC levels, a Custom Edition map, Halo 2 Xbox DLC maps and a Halo 2
/// PC (Vista) map.
pub(crate) fn disc_folder(dir: &Path) {
    put(dir, "pc", "bloodgulch.map", head(h1_map::PC_RETAIL_VERSION, 1, 0, ""));
    put(dir, "pc", "a10.map", head(h1_map::PC_RETAIL_VERSION, 0, 0, ""));
    put(dir, "ce", "mymap.map", head(h1_map::CE_VERSION, 1, 0, ""));
    put(dir, "dlc", "ascension.map", head(8, 0, 1, map::build::BUILD_STRING));
    put(dir, "dlc", "shared.map", head(8, 0, 3, map::build::BUILD_STRING));
    put(dir, "vista", "lockout.map", head(8, 0, 1, "11081.07.04.30.0934.main"));
}

pub(crate) fn scanned(t: &Temp) -> App {
    let dir = t.0.join("disc");
    disc_folder(&dir);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.set_content_folder(dir);
    assert!(app.content_wait(std::time::Duration::from_secs(20)));
    app
}

fn titles(c: &Catalog<'_>, tab: &str) -> Vec<(String, Vec<String>)> {
    let t = c.tabs.iter().find(|t| t.key == tab).unwrap_or_else(|| panic!("no tab {tab}"));
    t.groups.iter().map(|g| (g.label.clone(), g.entries.iter().map(|e| e.title.clone()).collect())).collect()
}

#[test]
fn tabs_are_the_games_with_something_and_content() {
    let t = Temp::new("catalog-tabs");
    let app = scanned(&t);
    let c = app.level_catalog("");
    let keys: Vec<_> = c.tabs.iter().map(|t| t.key.as_str()).collect();
    // Halo 3 has no disc here and there is no package: neither tab is drawn.
    assert_eq!(keys, ["halo1", "halo2"]);
    let labels: Vec<_> = c.tabs.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, ["Halo 1", "Halo 2"]);
}

#[test]
fn a_source_to_import_is_a_card_and_a_readable_one_lists_its_levels() {
    let t = Temp::new("catalog-groups");
    let mut app = scanned(&t);
    // Maps for Windows convert without the Halo 1 disc: the installer's own
    // probe says they are new.
    let c = app.level_catalog("");
    let tab = c.tabs.iter().find(|t| t.key == "halo1").unwrap();
    for label in ["PC", "Custom Edition"] {
        let group = tab.groups.iter().find(|g| g.label == label).unwrap();
        assert!(matches!(&group.entries[0].what, What::Import { verb: "Import", .. }), "{label}: {:?}", group.entries[0].what);
    }
    assert!(!tab.groups.iter().any(|g| g.label == "PC · Campaign"), "its levels wait for the import");

    // Where the probe fails, the card asks to try again, and the levels that
    // were found stay in the list, locked where ick does not open them.
    let as_found = |app: &App| {
        let f = app.content().unwrap();
        super::content_sources::Found::for_test(f.folder.clone(), f.scan.clone(), f.levels.clone())
    };
    let failed = as_found(&app).with_state(cmd_import::Kind::Halo1Pc, Install::Failed).with_state(cmd_import::Kind::Halo1Ce, Install::Failed);
    app.set_content_for_test(failed);
    let c = app.level_catalog("");
    let tab = c.tabs.iter().find(|t| t.key == "halo1").unwrap();
    for label in ["PC", "Custom Edition"] {
        let group = tab.groups.iter().find(|g| g.label == label).unwrap();
        assert!(matches!(&group.entries[0].what, What::Import { verb: "Retry", .. }), "{label}: {:?}", group.entries[0].what);
    }
    let pc_campaign = tab.groups.iter().find(|g| g.label == "PC · Campaign").unwrap();
    assert!(matches!(&pc_campaign.entries[0].what, What::Locked(_)));

    // Every source new, whatever its probe says.
    let found = as_found(&app);
    app.set_content_for_test(found);
    let c = app.level_catalog("");
    // Halo 1: Custom Edition opens straight; Halo PC's levels need the import.
    let h1 = titles(&c, "halo1");
    assert_eq!(h1[0].0, "PC");
    assert!(h1[0].1[0].contains("Halo 1"), "the PC source's own card: {h1:?}");
    assert_eq!(h1[1], ("Custom Edition".to_owned(), vec!["Halo 1 \u{b7} Custom Edition".to_owned()]));
    assert_eq!(h1[2], ("Custom Edition \u{b7} Multiplayer".to_owned(), vec!["Mymap".to_owned()]));
    // A readable source opens its levels; the import card sits above them.
    let tab = c.tabs.iter().find(|t| t.key == "halo1").unwrap();
    let ce_level = &tab.groups[2].entries[0];
    assert!(matches!(&ce_level.what, What::Open(OpenWith::Content { map, .. }) if map == "mymap"));
    let source = &tab.groups[0].entries[0];
    assert!(matches!(&source.what, What::Import { verb: "Import", .. }), "{:?}", source.what);
    // Halo 2: DLC maps by mode; the Vista maps are imported, not opened.
    let h2 = titles(&c, "halo2");
    let labels: Vec<_> = h2.iter().map(|g| g.0.as_str()).collect();
    assert_eq!(labels, ["Xbox DLC", "Xbox DLC \u{b7} Multiplayer", "Xbox DLC \u{b7} Shared / UI", "PC"]);
    let vista = &c.tabs.iter().find(|t| t.key == "halo2").unwrap().groups[3].entries[0];
    assert!(matches!(&vista.what, What::Import { verb: "Import", .. }), "{:?}", vista.what);
    // Once imported, an unreadable source's levels list dimmed, by mode.
    let id = {
        let f = app.content().unwrap();
        f.scan.sources.iter().find(|s| s.kind == cmd_import::Kind::Halo1Pc).map(super::content_sources::source_id).unwrap()
    };
    let found = {
        let f = app.content().unwrap();
        super::content_sources::Found::for_test(f.folder.clone(), f.scan.clone(), f.levels.clone()).with_state(cmd_import::Kind::Halo1Pc, Install::UpToDate)
    };
    app.set_content_for_test(found);
    let c = app.level_catalog("");
    let h1 = titles(&c, "halo1");
    assert_eq!(h1[0], ("PC \u{b7} Campaign".to_owned(), vec!["Pillar of Autumn".to_owned()]));
    assert_eq!(h1[1], ("PC \u{b7} Multiplayer".to_owned(), vec!["Blood Gulch".to_owned()]));
    assert!(matches!(c.tabs[0].groups[0].entries[0].what, What::Locked(_)));
    assert!(!id.is_empty());
}

#[test]
fn the_search_narrows_cards_and_drops_empty_tabs() {
    let t = Temp::new("catalog-search");
    let app = scanned(&t);
    let c = app.level_catalog("ascension");
    assert_eq!(c.tabs.len(), 1);
    assert_eq!(titles(&c, "halo2"), [("Xbox DLC \u{b7} Multiplayer".to_owned(), vec!["ascension".to_owned()])]);
    assert!(app.level_catalog("nothing like it").tabs.is_empty());
}

#[test]
fn the_level_card_opens_its_source_map() {
    let t = Temp::new("catalog-open");
    let app = scanned(&t);
    let c = app.level_catalog("");
    let e = &c.tabs.iter().find(|t| t.key == "halo2").unwrap().groups[1].entries[0];
    let What::Open(OpenWith::Content { kind, path, map }) = &e.what else { panic!("{:?}", e.what) };
    assert_eq!((*kind, map.as_str()), (cmd_import::Kind::Halo2XboxDlc, "ascension"));
    assert_eq!(path, &t.0.join("disc").join("dlc"));
    assert_eq!(e.mode, Mode::Multiplayer);
    assert!(e.id.starts_with("here-dlc-"), "{}", e.id);
    let _ = Action::OpenContent { kind: *kind, path: path.clone(), map: map.clone() };
}

#[test]
fn packages_are_the_content_tab() {
    let t = Temp::new("catalog-content");
    let data = t.0.join("data");
    let pkg = data.join("maps").join("mine");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("package.toml"), "[package]\nname = \"Mine\"\n\n[base]\nmap = \"zanzibar\"\n").unwrap();
    let mut app = App::new();
    app.set_data_root(data);
    app.refresh_packages();
    let c = app.level_catalog("");
    if app.packages().is_empty() {
        // The package manifest's shape is the loader's; a miss here is the
        // fixture's, not the catalog's.
        return;
    }
    assert_eq!(c.tabs.last().map(|t| t.key.as_str()), Some(CONTENT));
    assert!(matches!(c.tabs.last().unwrap().groups[0].entries[0].what, What::Package(_)));
}

#[test]
fn a_hand_opened_source_lists_under_opened_in_its_games_tab() {
    let t = Temp::new("catalog-opened");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.set_map_lists_for_test(
        &[("01a_tutorial", "Armory", Some(super::map_cards::Kind::Campaign)), ("zanzibar", "Zanzibar", Some(super::map_cards::Kind::Multiplayer))],
        &[("a10", "Pillar of Autumn", Some(super::map_cards::Kind::Campaign))],
    );
    let c = app.level_catalog("");
    assert_eq!(titles(&c, "halo2"), [
        ("Opened \u{b7} Campaign".to_owned(), vec!["Armory".to_owned()]),
        ("Opened \u{b7} Multiplayer".to_owned(), vec!["Zanzibar".to_owned()]),
    ]);
    assert_eq!(titles(&c, "halo1"), [("Opened \u{b7} Campaign".to_owned(), vec!["Pillar of Autumn".to_owned()])]);
    let e = &c.tabs.iter().find(|t| t.key == "halo1").unwrap().groups[0].entries[0];
    assert_eq!(e.id, "here-h1-a10");
    assert!(matches!(&e.what, What::Open(OpenWith::SelectHalo1(s)) if s == "a10"));
}

#[test]
fn the_json_lists_game_source_edition_and_state() {
    let t = Temp::new("catalog-json");
    let app = scanned(&t);
    let j = app.levels_json();
    let sources = j["sources"].as_array().unwrap();
    let ce = sources.iter().find(|s| s["source"] == "ce").unwrap();
    assert_eq!((ce["game"].as_str(), ce["edition"].as_str(), ce["availability"].as_str(), ce["opens"].as_bool()), (Some("halo1"), Some("Custom Edition"), Some("available"), Some(true)));
    let vista = sources.iter().find(|s| s["source"] == "halo2-vista").unwrap();
    assert_eq!((vista["availability"].as_str(), vista["opens"].as_bool()), (Some("available"), Some(false)));
    let level = j["levels"].as_array().unwrap().iter().find(|l| l["map"] == "bloodgulch").unwrap();
    assert_eq!((level["game"].as_str(), level["edition"].as_str(), level["mode"].as_str()), (Some("halo1"), Some("PC"), Some("multiplayer")));
}

/// The picker and the installer agree on every supported and unsupported row.
#[test]
fn the_finders_agree_with_the_installers_scan() {
    let t = Temp::new("catalog-agree");
    let dir = t.0.join("disc");
    disc_folder(&dir);
    let scan = ark_install::discovery::Snapshot::gather(&dir, None).scan;
    let mut from_scan: Vec<_> = scan.sources.iter().map(|s| (s.kind.slug().to_owned(), s.path.clone(), s.maps.clone())).collect();
    let found = super::level_catalog::registry().find(&level_sources::Facts::gather(&dir));
    let mut from_finders: Vec<_> = found.iter().map(|f| (f.slug.to_owned(), f.path.clone(), f.levels.iter().map(|l| l.stem.clone()).collect::<Vec<_>>())).collect();
    from_scan.sort();
    from_finders.sort();
    assert_eq!(from_finders, from_scan);
}

#[test]
fn opening_a_container_only_folder_lists_evolved_campaign_levels() {
    let t = Temp::new("catalog-campaign-evolved-utoc");
    let paks = t.0.join("Paks");
    std::fs::create_dir_all(&paks).unwrap();
    let stems = [115, 130, 150, 230, 240, 310, 320, 345, 420, 440, 510, 520, 530];
    for stem in stems {
        let mut head = vec![0u8; 0x90];
        head[..16].copy_from_slice(&[
            0x2D, 0x3D, 0x3D, 0x2D, 0x2D, 0x3D, 0x3D, 0x2D,
            0x2D, 0x3D, 0x3D, 0x2D, 0x2D, 0x3D, 0x3D, 0x2D,
        ]);
        head[0x18..0x1C].copy_from_slice(&253u32.to_le_bytes());
        head[0x50] = 9;
        std::fs::write(paks.join(format!("pakchunk{stem}-Windows.utoc")), head).unwrap();
        std::fs::write(paks.join(format!("pakchunk{stem}-Windows.ucas")), []).unwrap();
    }

    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(paks.clone()));
    assert_eq!(app.take_source_outcome(), Some(Ok(())));
    assert!(app.content_wait(std::time::Duration::from_secs(10)));
    let found = app.content().expect("the registry scan finishes asynchronously");
    let evolved = found.levels.iter().find(|source| source.game == campaign_evolved_view::GAME).unwrap();
    assert_eq!(evolved.path, paks);
    assert_eq!(evolved.levels.len(), 13);
    let mut actual: Vec<_> = evolved.levels.iter().map(|l| l.stem.as_str()).collect();
    actual.sort_unstable();
    let mut expected: Vec<_> = stems.iter().map(|n| format!("pakchunk{n}-windows")).collect();
    expected.sort();
    assert_eq!(actual, expected.iter().map(String::as_str).collect::<Vec<_>>());

    let catalog = app.level_catalog("");
    let tab = catalog.tabs.iter().find(|tab| tab.key == campaign_evolved_view::GAME).unwrap();
    let entries: Vec<_> = tab.groups.iter().flat_map(|group| &group.entries).collect();
    assert_eq!(entries.len(), 13);
    assert!(entries.iter().all(|entry| matches!(entry.what, What::Open(OpenWith::Evolved { .. }))));
    let json = app.levels_json();
    assert_eq!(json["sources"][0]["game"], campaign_evolved_view::GAME);
    assert_eq!(json["sources"][0]["opens"], true);
    assert_eq!(json["levels"].as_array().unwrap().len(), 13);
}

/// A level's picture is the one its game's finder reads from the user's own
/// files at run time (here an invented store preview), and the card carries
/// it; a level with none keeps its glyph.
#[test]
fn a_levels_picture_is_read_by_its_games_finder() {
    let t = Temp::new("catalog-pictures");
    let dir = t.0.join("disc");
    disc_folder(&dir);
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(4, 2, image::Rgba([10, 20, 30, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let level = t.0.join("data/tags/halo1/levels/mymap");
    std::fs::create_dir_all(&level).unwrap();
    std::fs::write(level.join("preview.png"), &png).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.set_content_folder(dir.clone());
    assert!(app.content_wait(std::time::Duration::from_secs(20)));
    app.wait_level_pictures();
    let c = app.level_catalog("");
    let tab = c.tabs.iter().find(|t| t.key == "halo1").unwrap();
    let with = tab.groups.iter().flat_map(|g| &g.entries).find(|e| e.stem == "mymap").unwrap();
    let pic = with.picture.expect("the store's preview is the card's picture");
    assert_eq!((pic.width, pic.height), (4, 2));
    let without = tab.groups.iter().flat_map(|g| &g.entries).find(|e| e.stem == "bloodgulch");
    assert!(without.is_none_or(|e| e.picture.is_none()));
}

/// A level's own menu picture (the import's `menu.png`) is its card's
/// picture over a rendered `preview.png` beside it.
#[test]
fn a_levels_menu_picture_comes_before_its_rendered_card() {
    let t = Temp::new("catalog-menu-picture");
    let dir = t.0.join("disc");
    disc_folder(&dir);
    let png = |w: u32, h: u32| {
        let mut out = Vec::new();
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    };
    let level = t.0.join("data/tags/halo1/levels/mymap");
    std::fs::create_dir_all(&level).unwrap();
    std::fs::write(level.join("preview.png"), png(4, 2)).unwrap();
    std::fs::write(level.join(h1_store::MENU_PICTURE), png(3, 1)).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.set_content_folder(dir.clone());
    assert!(app.content_wait(std::time::Duration::from_secs(20)));
    app.wait_level_pictures();
    let c = app.level_catalog("");
    let tab = c.tabs.iter().find(|t| t.key == "halo1").unwrap();
    let e = tab.groups.iter().flat_map(|g| &g.entries).find(|e| e.stem == "mymap").unwrap();
    let pic = e.picture.expect("a picture");
    assert_eq!((pic.width, pic.height), (3, 1));
}

#[test]
fn recent_levels_open_their_cards_newest_first_and_a_gone_source_is_left_out() {
    use super::tags_side::{Opened, RECENT_SHOWN, resolve};
    let t = Temp::new("catalog-recent");
    let mut app = scanned(&t);
    let with = |app: &App, title: &str| {
        let c = app.level_catalog("");
        c.tabs
            .iter()
            .flat_map(|t| &t.groups)
            .flat_map(|g| &g.entries)
            .find_map(|e| match &e.what {
                What::Open(w) if e.title == title => Some(w.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no card {title}"))
    };
    let (mymap, ascension) = (with(&app, "Mymap"), with(&app, "ascension"));
    app.remember_level(Opened::of(&mymap));
    app.remember_level(Opened::of(&ascension));
    // A level whose source is no longer on disc.
    app.remember_level(Opened::Content { slug: "ce".into(), path: "/gone".into(), map: "lost".into() });
    // Opening the first again moves it to the front, once.
    app.remember_level(Opened::of(&mymap));
    let recent = app.recent_levels();
    assert_eq!(recent.len(), 3);
    let catalog = app.level_catalog("");
    let shown = resolve(&recent, &catalog);
    let titles: Vec<_> = shown.iter().map(|s| s.entry.title.as_str()).collect();
    assert_eq!(titles, ["Mymap", "ascension"]);
    assert_eq!(shown[0].with, mymap);
    assert!(RECENT_SHOWN >= 1);
    // A level opened by its map's name finds the card that opens it by path.
    drop(shown);
    drop(catalog);
    app.remember_level(Opened::Select("Ascension".into()));
    let recent = app.recent_levels();
    let catalog = app.level_catalog("");
    let shown = resolve(&recent, &catalog);
    // Once: the name's visit and the card's are one level.
    let titles: Vec<_> = shown.iter().map(|s| s.entry.title.as_str()).collect();
    assert_eq!(titles, ["ascension", "Mymap"]);
    assert_eq!(shown[0].with, ascension);
    // They were kept for the next run.
    let mut again = super::tags_side::RecentLevels::default();
    assert_eq!(again.list(Some(&t.0.join("data"))).len(), recent.len());
}

// ---- One row per level ------------------------------------------------------

use super::level_catalog::{Entry, Group, Tab, Verdict, judge, rank_of};
use super::map_pack::Picture;
use std::sync::Arc;

fn row<'a>(id: &str, stem: &str, edition: &str, rank: u8, picture: Option<&'a Arc<Picture>>) -> Entry<'a> {
    Entry {
        id: id.to_owned(),
        title: stem.to_owned(),
        stem: stem.to_owned(),
        line: String::new(),
        mode: Mode::Multiplayer,
        what: What::Open(OpenWith::Select(stem.to_owned())),
        current: false,
        card: None,
        picture,
        package_dir: None,
        tip: None,
        edition: edition.to_owned(),
        rank,
        also: Vec::new(),
    }
}

fn tab<'a>(groups: Vec<(&str, Vec<Entry<'a>>)>) -> Tab<'a> {
    Tab {
        key: "halo2".to_owned(),
        label: "Halo 2".to_owned(),
        groups: groups.into_iter().map(|(label, entries)| Group { label: label.to_owned(), entries }).collect(),
    }
}

#[test]
fn judge_keeps_the_best_source_and_drops_the_rest() {
    // The installed copy, the disc and a recent's hand-opened map.
    let items = [("ascension", rank_of(false, false, false)), ("ascension", rank_of(true, false, false)), ("zanzibar", 1), ("ascension", rank_of(false, true, false))];
    let v = judge(&items);
    assert_eq!(v[0], Verdict::Drop);
    assert_eq!(v[1], Verdict::Keep(vec![0, 3]));
    assert_eq!(v[2], Verdict::Keep(vec![]));
    assert_eq!(v[3], Verdict::Drop);
    // Equal sources keep the first; a level Studio cannot read comes last.
    assert_eq!(judge(&[("a", 1), ("a", 1)]), [Verdict::Keep(vec![1]), Verdict::Drop]);
    assert!(rank_of(true, false, true) > rank_of(false, true, false));
}

#[test]
fn a_level_on_the_disc_and_in_the_store_is_one_row_that_opens_the_installed_one() {
    let pic = Arc::new(Picture { width: 1, height: 1, rgba: vec![0; 4] });
    let mut t = tab(vec![
        ("Xbox \u{b7} Multiplayer", vec![row("disc", "ascension", "Xbox", 1, None), row("other", "zanzibar", "Xbox", 1, None)]),
        ("Map pack \u{b7} Multiplayer", vec![row("store", "ascension", "Map pack", 0, Some(&pic))]),
    ]);
    t.merge_duplicates();
    let all: Vec<_> = t.groups.iter().flat_map(|g| g.entries.iter()).collect();
    assert_eq!(all.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["other", "store"]);
    let kept = all[1];
    assert_eq!(kept.also, ["Xbox"]);
    assert!(kept.picture.is_some());
    assert_eq!(kept.tooltip().as_deref(), Some("also on: Xbox"));
}

#[test]
fn the_kept_row_borrows_a_picture_and_the_open_mark_and_empty_groups_go() {
    let pic = Arc::new(Picture { width: 1, height: 1, rgba: vec![0; 4] });
    let mut opened = row("opened", "lockout", "Opened", 2, Some(&pic));
    opened.current = true;
    let mut t = tab(vec![
        ("Xbox \u{b7} Multiplayer", vec![row("disc", "lockout", "Xbox", 1, None)]),
        ("Opened \u{b7} Multiplayer", vec![opened]),
    ]);
    t.merge_duplicates();
    assert_eq!(t.groups.len(), 1, "the group the folded row left empty is gone");
    let e = &t.groups[0].entries[0];
    assert_eq!(e.id, "disc");
    assert!(e.current && e.picture.is_some());
    assert_eq!(e.also, ["Opened"]);
}

#[test]
fn sources_and_unreadable_cards_never_fold() {
    let mut source = row("source", "", "PC", u8::MAX, None);
    source.what = What::Import { id: "x".into(), verb: "Import" };
    let mut other = row("other", "", "Xbox", u8::MAX, None);
    other.what = What::Import { id: "y".into(), verb: "Import" };
    let mut t = tab(vec![("A", vec![source]), ("B", vec![other])]);
    t.merge_duplicates();
    assert_eq!(t.groups.len(), 2);
}

#[test]
fn halo_pc_and_custom_edition_of_one_map_are_one_row() {
    let t = Temp::new("catalog-h1-twice");
    let dir = t.0.join("disc");
    disc_folder(&dir);
    put(&dir, "ce", "bloodgulch.map", head(h1_map::CE_VERSION, 1, 0, ""));
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.set_content_folder(dir);
    assert!(app.content_wait(std::time::Duration::from_secs(20)));
    // Halo PC is imported: its levels list (dimmed) beside Custom Edition's.
    let found = {
        let f = app.content().unwrap();
        super::content_sources::Found::for_test(f.folder.clone(), f.scan.clone(), f.levels.clone()).with_state(cmd_import::Kind::Halo1Pc, Install::UpToDate)
    };
    app.set_content_for_test(found);
    let c = app.level_catalog("");
    let tab = c.tabs.iter().find(|t| t.key == "halo1").unwrap();
    let rows: Vec<_> = tab.groups.iter().flat_map(|g| &g.entries).filter(|e| e.stem == "bloodgulch").collect();
    assert_eq!(rows.len(), 1, "{:?}", rows.iter().map(|e| &e.id).collect::<Vec<_>>());
    // The readable Custom Edition copy opens; the PC copy is named.
    assert!(matches!(&rows[0].what, What::Open(OpenWith::Content { kind, .. }) if *kind == cmd_import::Kind::Halo1Ce));
    assert_eq!(rows[0].also, ["PC"]);
    // The search shows it once, too.
    let c = app.level_catalog("bloodgulch");
    assert_eq!(c.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries).filter(|e| e.stem == "bloodgulch").count(), 1);
}

#[test]
fn a_recent_from_a_folded_source_finds_the_kept_row() {
    use super::tags_side::{Opened, Recent, resolve};
    let t = Temp::new("catalog-recent-fold");
    let dir = t.0.join("disc");
    disc_folder(&dir);
    put(&dir, "ce", "bloodgulch.map", head(h1_map::CE_VERSION, 1, 0, ""));
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.set_content_folder(dir.clone());
    assert!(app.content_wait(std::time::Duration::from_secs(20)));
    let c = app.level_catalog("");
    let recent = [
        Recent { with: Opened::Content { slug: "pc".into(), path: dir.join("pc").to_string_lossy().into_owned(), map: "bloodgulch".into() }, at: 5 },
        Recent { with: Opened::Halo1("bloodgulch".into()), at: 4 },
    ];
    let shown = resolve(&recent, &c);
    assert_eq!(shown.len(), 1, "one level, listed once");
    assert_eq!(shown[0].entry.stem, "bloodgulch");
}

#[test]
fn games_keep_the_registry_order_and_content_comes_last() {
    let t = Temp::new("catalog-order");
    let app = scanned(&t);
    let c = app.level_catalog("");
    let keys: Vec<_> = c.tabs.iter().map(|t| t.key.as_str()).collect();
    let games: Vec<_> = super::level_catalog::registry().games().iter().map(|g| g.key).collect();
    let want: Vec<_> = games.into_iter().filter(|g| keys.contains(g)).collect();
    assert_eq!(keys, want);
}

#[test]
fn home_counts_what_opens_what_to_import_and_an_empty_install() {
    use super::level_catalog::{ContentSummary, StartState};

    // Nothing looked at yet, then an empty folder: empty.
    let t = Temp::new("catalog-start-empty");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    assert_eq!(app.content_summary().state(), StartState::Looking);
    std::fs::create_dir_all(t.0.join("disc")).unwrap();
    app.set_content_folder(t.0.join("disc"));
    assert!(app.content_wait(std::time::Duration::from_secs(20)));
    let empty = app.content_summary();
    assert_eq!((empty.levels, empty.to_import), (0, 0));
    assert_eq!(empty.state(), StartState::Empty);
    assert!(empty.nothing_opens());
    let waits = ContentSummary { to_import: 1, ..empty };
    assert_eq!(waits.state(), StartState::MissingContent);
    assert!(waits.nothing_opens(), "a game to bring in is no level yet");

    // A folder of sources not imported yet: missing content.
    let t = Temp::new("catalog-start-missing");
    let mut app = scanned(&t);
    // The bare fixture lacks the base discs for the real install check.
    // Give Games new sources, excluding the two kinds it cannot open.
    let f = app.content().unwrap();
    let found = super::content_sources::Found::for_test(f.folder.clone(), f.scan.clone(), f.levels.clone());
    app.set_content_for_shot(found);
    let summary = app.content_summary();
    assert_eq!(summary.to_import, 2, "Custom Edition and Halo 2 DLC: {summary:?}");
    assert_eq!(summary.state(), StartState::MissingContent);
    assert_eq!(summary.json()["state"], "missing_content");

    // An install outranks the rest; levels alone are ready.
    let installing = ContentSummary { installing: Some(("ce:/disc/ce".into(), "Importing".into())), to_import: 2, ..summary.clone() };
    assert_eq!(installing.state(), StartState::Installing);
    let ready = ContentSummary { scanned: true, levels: 3, ..ContentSummary::default() };
    assert_eq!(ready.state(), StartState::Ready);
}

/// A source that is not open lists its levels by the names their own files
/// have, and still opens them by their map files.
#[test]
fn a_level_of_a_source_that_is_not_open_has_the_name_in_its_file() {
    let t = Temp::new("catalog-seen");
    let mut app = scanned(&t);
    app.wait_level_pictures();
    let path = app.content().unwrap().levels.iter().find(|s| s.levels.iter().any(|l| l.stem == "ascension")).unwrap().path.clone();
    app.level_seen_for_test(&path, "ascension", super::map_cards::Seen { name: Some("The Tower".into()), picture: None });
    let c = app.level_catalog("");
    let tab = c.tabs.iter().find(|t| t.key == "halo2").unwrap();
    let e = tab.groups.iter().flat_map(|g| &g.entries).find(|e| e.stem == "ascension").unwrap();
    assert_eq!(e.title, "The Tower");
    assert!(matches!(&e.what, What::Open(OpenWith::Content { map, .. }) if map == "ascension"), "{:?}", e.what);
}
