//! The Imports page (docs/apps/studio/imports.md) drawn headless in each
//! state at 1440x900 and 1100x760, with the gate's geometry, text and
//! control checks scoped to the page. One PNG each in
//! `<temp>/studio-frame-shots/imports-<state>-<w>x<h>.png`.
use super::*;
use crate::app::content_sources::{Found, Progress};
use crate::app::App;
use cmd_import::{Install, Kind, Scan, Source};

/// The window sizes (points) each state is drawn at.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

const CAMPAIGN: [&str; 6] = ["010_jungle", "020_base", "030_outskirts", "040_voi", "050_floodvoi", "070_waste"];
const MULTIPLAYER: [&str; 8] = ["chill", "construct", "cyberdyne", "deadlock", "guardian", "isolation", "riverworld", "snowbound"];

/// A disc folder holding a Halo 3 disc of every map above.
fn disc(app: &mut App, state: Install) {
    let maps: Vec<String> = CAMPAIGN.iter().chain(MULTIPLAYER.iter()).map(|s| (*s).to_owned()).collect();
    let source = Source {
        kind: Kind::Halo3Xbox,
        path: "/Volumes/discs/halo3.iso".into(),
        maps,
        bytes: 7_000_000_000,
        mtime: 1_796_000_000,
    };
    let scan = Scan { sources: vec![source], unknown: Vec::new() };
    let found = Found::for_test("/Volumes/discs".into(), scan, Vec::new()).with_state(Kind::Halo3Xbox, state);
    app.set_content_for_shot(found);
}

/// Halo 3's store: most maps converted, one failed, one refused, losses.
fn store(data: &std::path::Path) {
    let dir = ::content::store::tags_root(data).join("halo3");
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    for (i, stem) in CAMPAIGN.iter().chain(MULTIPLAYER.iter()).enumerate() {
        if i == 3 || i == 9 {
            continue;
        }
        let kind = if i < CAMPAIGN.len() { "campaign" } else { "multiplayer" };
        let text = format!("stem = '{stem}'\nkind = '{kind}'\nsource = 'disc'\nsandbox = 'halo3'\nscenario = 'scnr:halo3\\levels\\{stem}'\n");
        std::fs::write(dir.join("levels").join(format!("{stem}.toml")), text).unwrap();
    }
    let mut errors = String::from("error\t040_voi\tscnr\thalo3\\levels\\040_voi\tthe map has no BSP\th3.119\n");
    for n in 0..3 {
        errors.push_str(&format!("error\t010_jungle\tbitm\thalo3\\bitmaps\\jungle_{n}\tno Halo 2 form\th3.119\n"));
    }
    errors.push_str("error\t010_jungle\tshdr\thalo3\\shaders\\foliage\tbad field\th3.119\nrefused\t020_base\tscnr\thalo3\\levels\\020_base\n");
    std::fs::write(dir.join("errors.txt"), errors).unwrap();
    let mut losses = String::from("# Halo 3 import: conversion losses\n\n== 010_jungle ==\n");
    for n in 0..40 {
        losses.push_str(&format!("shdr halo3\\shaders\\rock_{n}: no detail map\n"));
    }
    for n in 0..12 {
        losses.push_str(&format!("effe halo3\\fx\\spark_{n}: particle model dropped\n"));
    }
    losses.push_str("\n== guardian ==\nsnd! halo3\\sound\\hum: mixed down\n");
    std::fs::write(dir.join("losses.txt"), losses).unwrap();
    std::fs::write(dir.join("converter"), "h3.119\n").unwrap();
    std::fs::write(dir.join("import.log"), "== 010_jungle ==\nconverted 1,933 tags\n== guardian ==\nconverted 412 tags\n").unwrap();
}

/// An app on the Imports page of `game`, with its own data folder.
fn page(t: &crate::app::shell_tests::Temp, name: &str, game: h1_store::key::Game, store_too: bool) -> App {
    let mut app = App::new();
    let data = t.0.join(format!("data-{name}"));
    app.set_data_root(data.clone());
    if store_too {
        store(&data);
    }
    app.imports_show(true, Some(game));
    app
}

pub(super) fn mixed(t: &crate::app::shell_tests::Temp) -> App {
    use h1_store::key::Game;
    let mut app = page(t, "mixed", Game::Halo3, true);
    disc(&mut app, Install::UpToDate);
    // A loading-screen picture for one map.
    let pixels: Vec<u8> = (0..640 * 360).flat_map(|i| [(i % 640 / 3) as u8, 90, (i / 640 / 2) as u8, 255]).collect();
    app.level_picture_for_test(std::path::Path::new("/Volumes/discs/halo3.iso"), "010_jungle", crate::app::map_pack::Picture { width: 640, height: 360, rgba: pixels });
    app
}

/// Findings of the gate, kept until every state is drawn so each PNG is
/// written even when one state fails.
#[derive(Default)]
struct Findings(Vec<String>);

/// Draw `app`, write its PNG and keep what the gate finds.
fn shot(h: &mut Headless, app: &mut App, found_in: &mut Findings, name: &str) {
    let size = h.size;

    let dir = super::frame_shots::out_dir().join("imports");
    let _ = std::fs::create_dir_all(&dir);
    h.screenshot(app, 6, &dir.join(format!("imports-{name}-{}x{}.png", size[0], size[1]))).unwrap();
    let mine = |w: &str| w.contains("imports");
    let (items, scene_windows) = (h.scene.items.clone(), h.scene.windows.clone());
    let mut found: Vec<String> = crate::ui::controls::check(&items, &h.controls).into_iter().filter(|f| mine(f.as_str())).collect();
    let widths = super::gate::text_widths(h, items.iter());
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

#[test]
fn shared_maps_count_once_in_the_overview_and_once_per_conversion_source() {
    use h1_store::key::Game;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("imports-shared");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let mut app = page(&t, "shared", Game::Halo1, false);
        let source = |kind, file: &str, maps: &[&str]| Source {
            kind, path: format!("/Volumes/discs/{file}").into(),
            maps: maps.iter().copied().map(String::from).collect(), bytes: 42, mtime: 1,
        };
        let disc = source(Kind::Halo1Xbox, "halo1.iso", &[
            "a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40",
            "beavercreek", "bloodgulch", "boardingaction", "carousel", "chillout", "damnation",
            "hangemhigh", "longest", "prisoner", "putput", "ratrace", "sidewinder", "wizard", "ui",
        ]);
        let ce = source(Kind::Halo1Ce, "custom", &[
            "dangercanyon", "deathisland", "gephyrophobia", "icefields", "infinity", "timberland", "custom", "ui",
        ]);
        let scan = Scan { sources: vec![disc, ce], unknown: vec![] };
        app.set_content_for_shot(Found::for_test("/Volumes/discs".into(), scan, vec![]));
        shot(&mut h, &mut app, &mut found, "shared-maps");
        // The stat line is a readout; a frame after the shot leaves it the
        // last thing drawn, as the page's own checks read it.
        h.frames(&mut app, 1).unwrap();
        assert!(h.controls.iter().any(|c| c.label.starts_with("31 unique maps") && c.label.contains("shared by sources count once")));
        h.scene.find("Convert disc (24 maps)").unwrap();
        h.scene.find("Convert source (8 maps)").unwrap();
        let list = || h.controls.iter().filter(|c| c.window.contains("##imports-maps-"));
        for title in ["Truth and Reconciliation", "The Silent Cartographer", "Assault on the Control Room"] {
            assert!(list().any(|c| c.shown == title && !c.cut), "{size:?} clipped {title}");
        }
        assert_eq!(list().filter(|c| c.shown == "Not converted").count(), 2, "one per expanded group");
    }
    assert!(found.0.is_empty(), "{:#?}", found.0);
}

/// Draw every state at both sizes.
#[test]
fn the_imports_page_in_each_state() {
    use h1_store::key::Game;
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("imports-shots");
    let mut found = Findings::default();
    let iso = Kind::Halo3Xbox.source_id(std::path::Path::new("/Volumes/discs/halo3.iso"));
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut shoot = |name: &str, app: &mut App| shot(&mut h, app, &mut found, name);
        // No disc folder, nothing in the store.
        let mut app = page(&t, "nothing", Game::Halo3, false);
        shoot("nothing", &mut app);
        // The disc folder holds only a Halo 1 source: nothing for Halo 3.
        let mut app = page(&t, "other-game", Game::Halo3, false);
        let ce = Source { kind: Kind::Halo1Ce, path: "/Volumes/discs/ce".into(), maps: vec!["bloodgulch".into()], bytes: 1, mtime: 1_796_000_000 };
        app.set_content_for_shot(Found::for_test("/Volumes/discs".into(), Scan { sources: vec![ce], unknown: Vec::new() }, Vec::new()));
        shoot("other-game", &mut app);
        // A disc folder with its maps, none converted.
        let mut app = page(&t, "fresh", Game::Halo3, false);
        disc(&mut app, Install::New);
        shoot("fresh", &mut app);
        // Most maps converted: the overview, then a map with gaps, a failed
        // map, the problems only, and a search that matches nothing.
        let mut app = mixed(&t);
        shoot("overview", &mut app);
        app.imports.picked = Some("010_jungle".into());
        shoot("picked", &mut app);
        app.imports.picked = Some("deadlock".into());
        shoot("not-converted-map", &mut app);
        app.imports.picked = Some("040_voi".into());
        shoot("failed-map", &mut app);
        app.imports.picked = None;
        app.imports.only_problems = true;
        shoot("problems", &mut app);
        app.imports.only_problems = false;
        app.imports.query = "zzz".into();
        shoot("no-match", &mut app);
        app.imports.query = "o".into();
        shoot("search", &mut app);
        // The source changed since the maps converted.
        let mut app = page(&t, "stale", Game::Halo3, true);
        disc(&mut app, Install::Stale);
        app.imports.picked = Some("guardian".into());
        shoot("stale", &mut app);
        // A conversion running.
        let mut app = page(&t, "running", Game::Halo3, true);
        disc(&mut app, Install::Stale);
        app.install_progress_for_test(Progress { source: iso.clone(), done: 37, total: 100, line: "040_voi".into(), ..Progress::default() });
        shoot("running", &mut app);
        // A conversion that failed.
        let mut app = page(&t, "failed", Game::Halo3, true);
        disc(&mut app, Install::Stale);
        app.install_for_test(&iso, Some(Err("the disc could not be read: input/output error".into())));
        app.poll_content();
        shoot("failed", &mut app);
        // Campaign Evolved, no source open.
        let evolved = Game::all().iter().copied().find(|g| g.dir() == "campaign-evolved").expect("Campaign Evolved");
        let mut app = page(&t, "evolved", evolved, false);
        shoot("evolved", &mut app);
    }
    drop(turn);

    {
        assert!(found.0.is_empty(), "{:#?}", found.0);
    }
}
