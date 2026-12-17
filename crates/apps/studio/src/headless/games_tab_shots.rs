//! The Games tab (`LinkPage::Games`, docs/apps/studio/home.md, "The Games page")
//! drawn headless at 1440x900 and 1100x760: its place in the strip, each
//! state of its list and detail, and its keys with the focus ring they
//! leave. One PNG each in `<temp>/studio-frame-shots/games-tab/<state>-<w>x<h>.png`,
//! with the gate's geometry, text and control checks scoped to the page.
//!
//! | Test | Proves |
//! |---|---|
//! | [`the_games_tab_opens_closes_and_stays_behind_a_level`] | the strip shows a Games tab; open, close, reopen; a card opens World and the tab stays |
//! | [`the_games_tab_in_each_state`] | every row of the design's empty and error states, hover on a card and on Install, search, installing, failed |
//! | [`the_games_tab_keys_move_and_ring_the_focus`] | the focus ring on list, button and card after scripted keys; Escape and Cmd+W |
//! | [`a_clicked_row_wears_no_ring_until_the_keys_move_the_cursor`] | a row the mouse picks gets no ring; a key brings it and a click takes it off |
use super::{Headless, ONE_CONTEXT};
use crate::app::commands::catalogue;
use crate::app::content_sources::{Found, Progress, source_id};
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::script::{Button, Step};
use cmd_import::{Install, Kind, Scan, Source, Unknown};
use dear_imgui_rs::Key;
use level_sources::Mode;

/// The window sizes (points) each state is drawn at.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

const H2_CAMPAIGN: [&str; 6] = ["00a_introduction", "01a_tutorial", "03a_oldmombasa", "04a_gasgiant", "05a_deltaapproach", "06a_sentinelwalls"];
const H2_MULTIPLAYER: [&str; 8] = ["ascension", "beavercreek", "burial_mounds", "coagulation", "colossus", "headlong", "lockout", "waterworks"];
const H1_CAMPAIGN: [&str; 4] = ["a10", "a30", "b30", "c10"];
const H1_MULTIPLAYER: [&str; 3] = ["bloodgulch", "chillout", "damnation"];
const H3_CAMPAIGN: [&str; 3] = ["010_jungle", "020_base", "030_outskirts"];
const H3_MULTIPLAYER: [&str; 4] = ["chill", "construct", "guardian", "isolation"];

const FOLDER: &str = "/Volumes/discs";

fn source(kind: Kind, file: &str, maps: &[&str], bytes: u64) -> Source {
    Source { kind, path: format!("{FOLDER}/{file}").into(), maps: maps.iter().map(|m| (*m).to_owned()).collect(), bytes, mtime: 1_796_000_000 }
}

/// What the finders read of a source: its levels and their modes.
fn finds(game: &'static str, slug: &'static str, s: &Source, campaign: &[&str]) -> level_sources::Found {
    level_sources::Found {
        game,
        slug,
        edition: "Xbox",
        path: s.path.clone(),
        levels: s
            .maps
            .iter()
            .map(|m| level_sources::Level { stem: m.clone(), mode: if campaign.contains(&m.as_str()) { Mode::Campaign } else { Mode::Multiplayer } })
            .collect(),
    }
}

/// The disc folder of the design's mock: Halo 2 (installed), the Map Pack
/// (out of date), Vista maps (not supported), Halo 1 and Custom Edition
/// (not installed) and Halo 3 (not installed), and two files no kind read.
fn mock() -> (Scan, Vec<level_sources::Found>) {
    let h2 = source(Kind::Halo2Xbox, "halo2.iso", &[&H2_CAMPAIGN[..], &H2_MULTIPLAYER[..]].concat(), 4_400_000_000);
    let pack = source(Kind::MapPack, "mappack.iso", &["containment", "desolation", "tombstone"], 900_000_000);
    let vista = source(Kind::Halo2Vista, "vista", &["lockout_v", "zanzibar_v", "warlock_v"], 300_000_000);
    let h1 = source(Kind::Halo1Xbox, "halo1.iso", &[&H1_CAMPAIGN[..], &H1_MULTIPLAYER[..]].concat(), 3_000_000_000);
    let ce = source(Kind::Halo1Ce, "ce", &["bloodgulch_ce", "hangemhigh_ce"], 200_000_000);
    let h3 = source(Kind::Halo3Xbox, "halo3.iso", &[&H3_CAMPAIGN[..], &H3_MULTIPLAYER[..]].concat(), 6_500_000_000);
    let levels = vec![
        finds("halo2", "halo2-xbox", &h2, &H2_CAMPAIGN),
        finds("halo2", "map-pack", &pack, &[]),
        finds("halo1", "halo1-xbox", &h1, &H1_CAMPAIGN),
        finds("halo3", "halo3-xbox", &h3, &H3_CAMPAIGN),
    ];
    let unknown = vec![
        Unknown { path: format!("{FOLDER}/backup.iso").into(), reason: "not a Halo disc image".into() },
        Unknown { path: format!("{FOLDER}/maps/broken.map").into(), reason: "the map's header is cut short".into() },
    ];
    (Scan { sources: vec![h2, pack, vista, h1, ce, h3], unknown }, levels)
}

/// The install states of the mock.
fn states(found: Found) -> Found {
    found
        .with_state(Kind::Halo2Xbox, Install::UpToDate)
        .with_state(Kind::MapPack, Install::Stale)
        .with_state(Kind::Halo1Xbox, Install::New)
        .with_state(Kind::Halo3Xbox, Install::New)
}

/// The id of the source of `kind` in the mock.
fn id_of(kind: Kind) -> String {
    let (scan, _) = mock();
    source_id(scan.sources.iter().find(|s| s.kind == kind).expect("the mock holds it"))
}

/// An app on the mock, with its own data folder.
pub(super) fn app(t: &crate::app::shell_tests::Temp, name: &str) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join(format!("data-{name}")));
    let (scan, levels) = mock();
    app.set_content_for_shot(states(Found::for_test(FOLDER.into(), scan, levels)));
    // A loading-screen picture for one map.
    let pixels: Vec<u8> = (0..640 * 360).flat_map(|i| [(i % 640 / 3) as u8, 90, (i / 640 / 2) as u8, 255]).collect();
    app.level_picture_for_test(
        std::path::Path::new(&format!("{FOLDER}/halo2.iso")),
        "ascension",
        crate::app::map_pack::Picture { width: 640, height: 360, rgba: pixels },
    );
    app
}

/// Findings of the gate, kept until every state is drawn so each PNG is
/// written even when one state fails.
#[derive(Default)]
struct Findings(Vec<String>);

/// Draw `app`, write its PNG and keep what the gate finds.
fn shot(h: &mut Headless, app: &mut App, found_in: &mut Findings, name: &str) {
    let size = h.size;
    let dir = super::frame_shots::out_dir().join("games-tab");
    let _ = std::fs::create_dir_all(&dir);
    let widths = super::gate::measured_shot(h, app, &dir.join(format!("{name}-{}x{}.png", size[0], size[1])));
    let mine = |w: &str| w.contains("games");
    let (items, scene_windows) = (h.scene.items.clone(), h.scene.windows.clone());
    let mut found: Vec<String> = crate::ui::controls::check(&items, &h.controls).into_iter().filter(|f| mine(f.as_str())).collect();
    found.extend(
        crate::layout_check::check(&items, &scene_windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &scene_windows))
            .chain(crate::layout_check::check_text(&items, |t| widths.get(t).copied()))
            .filter(|f| mine(f.window.as_str()))
            .map(|f| f.line()),
    );
    found_in.0.extend(found.into_iter().map(|f| format!("{name} at {size:?}: {f}")));
}

fn click(label: &str) -> Step {
    Step::Click(label.into(), Button::Left)
}

/// A separate launch reuses the renderer but has its own Games state.
fn launch(h: &mut Headless, app: &mut App) {
    h.studio.workspace.games = Default::default();
    app.open_page("games").unwrap();
    h.capture(app, 4).unwrap();
}

/// Click the list row of `kind` in the mock.
fn pick(h: &mut Headless, app: &mut App, kind: Kind) {
    h.step(app, &click(&format!("###games-row-source-{}", id_of(kind)))).unwrap();
    h.capture(app, 3).unwrap();
}

/// A folder holding one loose Halo 2 map, opened as the source: its map is
/// a Downloaded card.
fn loose(t: &crate::app::shell_tests::Temp, name: &str) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join(format!("data-{name}")));
    let source = t.0.join(format!("source-{name}"));
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("loose.map"), scenario_edit::fixture::fixture()).unwrap();
    app.dispatch(Action::OpenSource(source));
    app.wait_loads();
    app
}

/// The strip shows a Games tab; it opens from File > Sources > Games and
/// from `shell.open`'s key, closes, and reopens; a card opens the level as
/// World and the tab stays in the strip behind it.
#[test]
fn the_games_tab_opens_closes_and_stays_behind_a_level() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("games-tab-open");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let tab = "##document-tabs>###page-games";
        // Not in the strip until it is opened.
        let mut a = app(&t, &format!("strip-{}", size[0]));
        h.capture(&mut a, 3).unwrap();
        assert!(h.scene.find(tab).is_err());
        // File > Sources > Games opens it, and the menu marks it.
        let games = catalogue::get("games");
        assert!(!catalogue::current(&a, games));
        let go = catalogue::action(&a, games).expect("Games runs");
        a.dispatch(go);
        h.capture(&mut a, 4).unwrap();
        assert_eq!(a.front_page(), Page::Link(LinkPage::Games));
        assert_eq!(a.page_key(a.front_page()), "games");
        assert!(catalogue::current(&a, games), "the menu ticks Games while it is in front");
        assert!(h.scene.find(tab).is_ok(), "the strip shows a Games tab");
        assert_eq!(a.frame_view()["body"], "page:games");
        shot(&mut h, &mut a, &mut found, "open");
        // Closed, the tab leaves the strip.
        a.close_link_page(LinkPage::Games);
        h.capture(&mut a, 3).unwrap();
        assert_ne!(a.front_page(), Page::Link(LinkPage::Games));
        assert!(h.scene.find(tab).is_err(), "closed, the tab is gone");
        shot(&mut h, &mut a, &mut found, "closed");
        // Reopened by its key.
        a.open_page("games").unwrap();
        h.capture(&mut a, 4).unwrap();
        assert_eq!(a.front_page(), Page::Link(LinkPage::Games));
        assert!(h.scene.find(tab).is_ok());
        assert_eq!(a.strip_pages().iter().filter(|p| **p == Page::Link(LinkPage::Games)).count(), 1);
        shot(&mut h, &mut a, &mut found, "reopened");

        // A card opens World; Games stays in the strip.
        let mut a = loose(&t, &format!("loose-{}", size[0]));
        launch(&mut h, &mut a);
        h.step(&mut a, &click("###games-row-downloaded")).unwrap();
        h.capture(&mut a, 3).unwrap();
        shot(&mut h, &mut a, &mut found, "downloaded");
        h.step(&mut a, &click("###home-level:h2:loose")).unwrap();
        a.wait_loads();
        h.capture(&mut a, 4).unwrap();
        assert_eq!(a.loaded_map(), Some("loose"));
        assert_eq!(a.front_page(), Page::World, "the level comes forward");
        assert!(a.strip_pages().contains(&Page::Link(LinkPage::Games)), "Games stays in the strip");
        assert!(h.scene.find(tab).is_ok());
        shot(&mut h, &mut a, &mut found, "level-opened");
        // Its tab brings the page back as it was left.
        h.step(&mut a, &click(tab)).unwrap();
        h.capture(&mut a, 3).unwrap();
        assert_eq!(a.front_page(), Page::Link(LinkPage::Games));
        assert_eq!(h.studio.workspace.games.probe().3.as_deref(), Some("downloaded"));
        shot(&mut h, &mut a, &mut found, "level-and-back");
    }
    drop(turn);
    assert!(found.0.is_empty(), "{:#?}", found.0);
}

/// Every row of the design's "Empty and error states", the list and the
/// detail with a source of each state, a hover on a card and on Install,
/// and the search in each of its answers.
#[test]
fn the_games_tab_in_each_state() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("games-tab-states");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0] as u32;
        let kind_id = |k: Kind| id_of(k);

        // Scan not back yet: skeleton rows, "Looking in".
        let mut a = App::new();
        a.set_data_root(t.0.join(format!("data-scanning-{w}")));
        a.set_scanning_for_shot(FOLDER.into());
        launch(&mut h, &mut a);
        shot(&mut h, &mut a, &mut found, "scan-not-back");

        // No disc folder.
        let mut a = App::new();
        a.set_data_root(t.0.join(format!("data-nofolder-{w}")));
        launch(&mut h, &mut a);
        shot(&mut h, &mut a, &mut found, "no-disc-folder");

        // The folder is empty.
        let mut a = App::new();
        a.set_data_root(t.0.join(format!("data-empty-{w}")));
        a.set_content_for_shot(Found::for_test(FOLDER.into(), Scan::default(), Vec::new()));
        launch(&mut h, &mut a);
        shot(&mut h, &mut a, &mut found, "folder-empty");

        // A rescan finds only unread files: the list holds Other alone, picked.
        let unknown = vec![Unknown { path: format!("{FOLDER}/backup.iso").into(), reason: "not a Halo disc image".into() }];
        a.set_content_for_shot(Found::for_test(FOLDER.into(), Scan { sources: Vec::new(), unknown }, Vec::new()));
        h.capture(&mut a, 4).unwrap();
        assert_eq!(h.studio.workspace.games.probe().3.as_deref(), Some("unread"));
        let rows: Vec<_> = h.scene.items.iter().filter(|i| i.label.contains("###games-row-")).collect();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].label.ends_with("###games-row-unread"));
        shot(&mut h, &mut a, &mut found, "only-unread-files");

        // The mock: the first source that needs something is picked (the
        // Map Pack is out of date), then each other state in turn.
        let mut a = app(&t, &format!("mock-{w}"));
        launch(&mut h, &mut a);
        assert_eq!(h.studio.workspace.games.probe().3, Some(format!("source-{}", kind_id(Kind::MapPack))));
        shot(&mut h, &mut a, &mut found, "out-of-date");
        pick(&mut h, &mut a, Kind::Halo2Xbox);
        assert!(h.scene.find("###content-0-ascension").is_ok(), "the Halo 2 disc's cards");
        shot(&mut h, &mut a, &mut found, "installed");
        // Hover on a card: name, file and mode on one line.
        h.step(&mut a, &Step::Hover("###content-0-ascension".into())).unwrap();
        shot(&mut h, &mut a, &mut found, "hover-card");
        h.step(&mut a, &Step::Move("2,2".into())).unwrap();

        pick(&mut h, &mut a, Kind::Halo3Xbox);
        shot(&mut h, &mut a, &mut found, "not-installed-halo3-cards-off");
        pick(&mut h, &mut a, Kind::Halo1Xbox);
        h.step(&mut a, &Step::Hover(format!("###content-install-{}", kind_id(Kind::Halo1Xbox)))).unwrap();
        shot(&mut h, &mut a, &mut found, "hover-install");
        h.step(&mut a, &Step::Move("2,2".into())).unwrap();
        pick(&mut h, &mut a, Kind::Halo2Vista);
        assert!(h.scene.find("###content-install-halo2-vista").is_err() && !h.scene.items.iter().any(|i| i.label.contains("###content-install-")), "no Install on a source Studio does not open");
        shot(&mut h, &mut a, &mut found, "not-supported");
        h.step(&mut a, &click("###games-row-unread")).unwrap();
        h.capture(&mut a, 3).unwrap();
        shot(&mut h, &mut a, &mut found, "unread-files");

        // Installing: a bar and Cancel; another source's Install is off.
        let h1 = kind_id(Kind::Halo1Xbox);
        let mut a = app(&t, &format!("installing-{w}"));
        a.install_progress_for_test(Progress { source: h1.clone(), done: 3, total: 10, line: "Converting b30".into(), ..Progress::default() });
        launch(&mut h, &mut a);
        pick(&mut h, &mut a, Kind::Halo1Xbox);
        shot(&mut h, &mut a, &mut found, "installing");
        pick(&mut h, &mut a, Kind::Halo3Xbox);
        h.step(&mut a, &Step::Hover(format!("###content-install-{}", kind_id(Kind::Halo3Xbox)))).unwrap();
        shot(&mut h, &mut a, &mut found, "installing-another-install-off");
        h.step(&mut a, &Step::Move("2,2".into())).unwrap();

        // Install failed: the installer's last error, Retry and Open log.
        let mut a = app(&t, &format!("failed-{w}"));
        a.install_for_test(&h1, Some(Err("b30: the map's tag table is cut short at 0x4f2000".into())));
        a.poll_content();
        launch(&mut h, &mut a);
        assert_eq!(h.studio.workspace.games.probe().3, Some(format!("source-{h1}")), "a failed source is the first that needs something");
        shot(&mut h, &mut a, &mut found, "install-failed");

        h.scene.find(&format!("Retry###content-install-{h1}")).expect("retry the failed install");

        // Search: matches from every source under their headings, the list's
        // counts, rows with none dimmed; a miss; a path that exists.
        let mut a = app(&t, &format!("search-{w}"));
        launch(&mut h, &mut a);
        h.step(&mut a, &click("##games-search")).unwrap();
        assert_eq!(h.studio.workspace.games.probe().0, "search", "clicking the input moves the focus ring");
        h.step(&mut a, &Step::Type("bloodgulch".into())).unwrap();
        h.capture(&mut a, 3).unwrap();
        assert!(h.scene.items.iter().any(|i| i.label.contains("###content-")), "the matches");
        shot(&mut h, &mut a, &mut found, "search-matches");
        h.step(&mut a, &click("##games-search")).unwrap();
        h.step(&mut a, &Step::Key(Key::Backspace, 10)).unwrap();
        h.step(&mut a, &Step::Type("zzzz".into())).unwrap();
        h.capture(&mut a, 3).unwrap();
        assert!(h.scene.find("###games-clear-search").is_ok(), "No maps match offers Clear search");
        shot(&mut h, &mut a, &mut found, "search-no-match");
        h.step(&mut a, &click("###games-clear-search")).unwrap();
        h.capture(&mut a, 3).unwrap();
        assert!(h.studio.workspace.games.probe().2.is_empty());
        h.step(&mut a, &click("##games-search")).unwrap();
        h.step(&mut a, &Step::Type(std::env::temp_dir().display().to_string())).unwrap();
        h.capture(&mut a, 3).unwrap();
        assert!(h.scene.find("###games-open-path").is_ok(), "a path that exists is a row that opens it");
        shot(&mut h, &mut a, &mut found, "search-path");
        // The next launch shares the ImGui context. Leave the field before
        // replacing the app or its active buffer writes the path back into
        // the next fixture's empty query.
        h.step(&mut a, &click("##document-tabs>###page-home")).unwrap();
        assert!(a.home_front());

        // The package rows with nothing in them, then with packages.
        let mut a = App::new();
        a.set_data_root(t.0.join(format!("data-nopkg-{w}")));
        a.set_content_for_shot(states(Found::for_test(FOLDER.into(), mock().0, mock().1)));
        launch(&mut h, &mut a);
        assert!(h.studio.workspace.games.probe().2.is_empty(), "the package fixture starts unfiltered");
        h.step(&mut a, &click("###games-row-mine")).unwrap();
        h.capture(&mut a, 3).unwrap();
        assert_eq!(h.studio.workspace.games.probe().3.as_deref(), Some("mine"));
        assert!(h.scene.find("###games-new-scenario").is_ok());
        shot(&mut h, &mut a, &mut found, "my-content-empty");
        h.step(&mut a, &click("###games-row-downloaded")).unwrap();
        h.capture(&mut a, 3).unwrap();
        assert!(h.scene.find("###games-open-packages").is_ok());
        shot(&mut h, &mut a, &mut found, "downloaded-empty");
        let data = t.0.join(format!("data-packages-{w}"));
        crate::app::content_library_tests::write_packages(&data);
        let mut a = App::new();
        a.set_data_root(data);
        a.load_session_snapshot();
        let (scan, levels) = mock();
        a.set_content_for_shot(states(Found::for_test(FOLDER.into(), scan, levels)));
        launch(&mut h, &mut a);
        for (row, name) in [("mine", "my-content"), ("downloaded", "downloaded"), ("converted", "converted-from-halo-1")] {
            h.step(&mut a, &click(&format!("###games-row-{row}"))).unwrap();
            h.capture(&mut a, 3).unwrap();
            shot(&mut h, &mut a, &mut found, name);
        }
    }
    drop(turn);
    assert!(found.0.is_empty(), "{:#?}", found.0);
}

#[test]
fn matching_source_names_show_the_folder_and_open_its_own_maps() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("games-folders");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let mut a = App::new();
        a.set_data_root(t.0.join(format!("data-{}", size[0])));
        let sources = vec![
            source(Kind::Halo1Ce, "h1pc", &["dangercanyon"], 42),
            source(Kind::Halo1Ce, "custom", &["timberland"], 42),
        ];
        let ids = sources.iter().map(source_id).collect::<Vec<_>>();
        let scan = Scan { sources, unknown: vec![] };
        a.set_content_for_shot(Found::for_test(FOLDER.into(), scan, vec![]));
        launch(&mut h, &mut a);
        for (i, (folder, map)) in [("h1pc", "dangercanyon"), ("custom", "timberland")].into_iter().enumerate() {
            let row = format!("Custom Edition ({folder})###games-row-source-{}", ids[i]);
            h.step(&mut a, &click(&row)).unwrap();
            h.scene.find(&format!("{map}###content-{i}-{map}")).unwrap();
        }
        shot(&mut h, &mut a, &mut found, "custom-edition-folders");
    }
    assert!(found.0.is_empty(), "{:#?}", found.0);
}

#[test]
fn retry_after_a_failed_check_rescans_without_installing() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("games-recheck");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let mut a = App::new();
        a.set_data_root(t.0.join(format!("data-{}", size[0])));
        let (scan, levels) = mock();
        a.set_content_for_shot(states(Found::for_test(FOLDER.into(), scan, levels)).with_state(Kind::Halo3Xbox, Install::Failed));
        let rescanned = a.listen_for_rescan();
        launch(&mut h, &mut a);
        pick(&mut h, &mut a, Kind::Halo3Xbox);
        shot(&mut h, &mut a, &mut found, "probe-failed");
        let id = id_of(Kind::Halo3Xbox);
        h.scene.find(&format!("Install###content-install-{id}")).expect("separate installation");
        assert!(!rescanned());
        h.step(&mut a, &click(&format!("Retry###games-recheck-{id}"))).unwrap();
        assert!(rescanned() && a.content_scanning());
        assert!(a.content_progress().is_none() && a.content_last_install().is_none());
    }
    assert!(found.0.is_empty(), "{:#?}", found.0);
}

/// Keys: Down moves the pick, Enter goes into the cards, Left and Right
/// move among them, Escape steps back, Tab walks the zones, a typed name
/// jumps, Enter on a card opens it, and Cmd+W closes the tab.
#[test]
fn the_games_tab_keys_move_and_ring_the_focus() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("games-tab-keys");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0] as u32;
        let key = |k: Key, n: usize| Step::Key(k, n);
        let mut a = app(&t, &format!("keys-{w}"));
        launch(&mut h, &mut a);
        let pack = format!("source-{}", id_of(Kind::MapPack));
        let probe = |h: &Headless| h.studio.workspace.games.probe();
        // On open the focus is the list, on the first source that needs something.
        assert_eq!((probe(&h).0, probe(&h).3), ("list", Some(pack.clone())));
        shot(&mut h, &mut a, &mut found, "keys-list-ring");

        // Down moves the pick and the detail follows.
        h.step(&mut a, &key(Key::DownArrow, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).3, Some(format!("source-{}", id_of(Kind::Halo2Vista))));
        h.step(&mut a, &key(Key::UpArrow, 1)).unwrap();
        assert_eq!(probe(&h).3, Some(pack.clone()));

        // Tab: the header button (the Map Pack is out of date: Update), then the cards.
        h.step(&mut a, &key(Key::Tab, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).0, "button");
        shot(&mut h, &mut a, &mut found, "keys-button-ring");
        h.step(&mut a, &key(Key::Tab, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).0, "cards");
        shot(&mut h, &mut a, &mut found, "keys-cards-ring");

        // Right and Down move among the cards; Left at the first column goes back to the list.
        h.step(&mut a, &key(Key::RightArrow, 2)).unwrap();
        assert_eq!(probe(&h).1, 2);
        h.step(&mut a, &key(Key::LeftArrow, 2)).unwrap();
        h.step(&mut a, &key(Key::LeftArrow, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).0, "list", "Left from the first card goes back to the list");
        // Enter goes into the cards, Escape back out.
        h.step(&mut a, &key(Key::Enter, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).0, "cards");
        h.step(&mut a, &key(Key::Escape, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).0, "list", "Escape goes from the cards to the list");

        // Type a name: the list jumps to it.
        h.step(&mut a, &Step::Type("halo 3".into())).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).3, Some(format!("source-{}", id_of(Kind::Halo3Xbox))), "a typed name jumps in the list");

        // Tab round to the search, type, Escape clears it and then leaves it.
        h.step(&mut a, &key(Key::Tab, 1)).unwrap();
        h.step(&mut a, &key(Key::Tab, 1)).unwrap();
        h.step(&mut a, &key(Key::Tab, 1)).unwrap();
        h.capture(&mut a, 3).unwrap();
        assert_eq!(probe(&h).0, "search", "Tab cycles to the search");
        h.step(&mut a, &Step::Type("asc".into())).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).2, "asc");
        shot(&mut h, &mut a, &mut found, "keys-search-typed");
        h.step(&mut a, &key(Key::Escape, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert!(probe(&h).2.is_empty(), "Escape clears the search");
        assert_eq!(probe(&h).0, "search", "clearing the query keeps focus in the search");
        h.step(&mut a, &Step::Type("new".into())).unwrap();
        assert_eq!(probe(&h).2, "new", "the field accepts another query without a click");
        h.step(&mut a, &key(Key::Escape, 1)).unwrap();
        assert!(probe(&h).2.is_empty());
        h.step(&mut a, &key(Key::Escape, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).0, "list", "the next Escape leaves it");

        // Cmd+W closes the tab (the command Cmd+W runs).
        a.dispatch(Action::ClosePage);
        h.capture(&mut a, 3).unwrap();
        assert!(!a.strip_pages().contains(&Page::Link(LinkPage::Games)), "Cmd+W closes the Games tab");

        // Enter on a card opens it: the level comes up and Games stays behind it.
        let mut a = loose(&t, &format!("keys-loose-{w}"));
        launch(&mut h, &mut a);
        h.step(&mut a, &click("###games-row-downloaded")).unwrap();
        h.step(&mut a, &key(Key::Enter, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert_eq!(probe(&h).0, "cards");
        shot(&mut h, &mut a, &mut found, "keys-card-ring-before-open");
        h.step(&mut a, &key(Key::Enter, 1)).unwrap();
        a.wait_loads();
        h.capture(&mut a, 4).unwrap();
        assert_eq!(a.loaded_map(), Some("loose"));
        assert_eq!(a.front_page(), Page::World);
        assert!(a.strip_pages().contains(&Page::Link(LinkPage::Games)));
    }
    drop(turn);
    assert!(found.0.is_empty(), "{:#?}", found.0);
}

/// The ring is the keys'. A row the mouse picks keeps its fill alone; the
/// next key puts the ring on the row it moves to, and a click takes it off.
#[test]
fn a_clicked_row_wears_no_ring_until_the_keys_move_the_cursor() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("games-tab-ring");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0] as u32;
        let mut a = app(&t, &format!("ring-{w}"));
        launch(&mut h, &mut a);
        let keyed = |h: &Headless| h.studio.workspace.games.probe().4;
        assert!(!keyed(&h), "nothing has placed the cursor by key");

        // A click picks a row; it keeps its fill and gets no ring.
        pick(&mut h, &mut a, Kind::Halo2Vista);
        assert_eq!(h.studio.workspace.games.probe().3, Some(format!("source-{}", id_of(Kind::Halo2Vista))));
        assert!(!keyed(&h), "a row the mouse picked wears no ring");
        shot(&mut h, &mut a, &mut found, "ring-off-after-click");

        // A key moves the cursor: that row wears the ring.
        h.step(&mut a, &Step::Key(Key::DownArrow, 1)).unwrap();
        h.capture(&mut a, 2).unwrap();
        assert!(keyed(&h), "the key puts the ring on the row it moved to");
        assert_eq!(h.studio.workspace.games.probe().0, "list");
        shot(&mut h, &mut a, &mut found, "ring-on-after-key");

        // A click takes it off again, on whichever row it picks.
        pick(&mut h, &mut a, Kind::MapPack);
        assert_eq!(h.studio.workspace.games.probe().3, Some(format!("source-{}", id_of(Kind::MapPack))));
        assert!(!keyed(&h), "a click hides the ring");
        shot(&mut h, &mut a, &mut found, "ring-off-after-second-click");
    }
    drop(turn);
    assert!(found.0.is_empty(), "{:#?}", found.0);
}
