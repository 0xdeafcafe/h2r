//! The frame's screens (docs/apps/studio/frame.md, "The window"), drawn
//! headless over an invented tree and map, one PNG each, in
//! `<temp>/studio-frame-shots/`. Each screen is also checked for its shape:
//! the global bar and document strip, Here and the Bench either side of
//! the divider at the share asked, and the status bar at the foot.
use std::path::{Path, PathBuf};

use super::*;
use crate::app::frame::{Drawer, Link, Scope};
use crate::app::graph::Address;
use crate::app::{Action, App};
use crate::play::testing::fake;
use agent_proto::sim::SessionKind;
use tags::repo::TagKey;

/// The rectangle of the window `name` drawn last frame.
fn rect(h: &Headless, name: &str) -> Option<[f32; 4]> {
    h.scene.find(&format!("win:{name}")).ok().map(|(r, _)| r)
}

/// Where the screens are written.
pub(crate) fn out_dir() -> PathBuf {
    std::env::temp_dir().join("studio-frame-shots")
}

/// Where the level's picture is.
fn world(h: &Headless) -> Option<[f32; 4]> {
    rect(h, "screen-world")
}

/// Example gauges for block-out mode's shot: the figures of the doc's mockup, not read from a disc.
fn example_gauges() -> blockout_build::Gauges {
    use blockout_build::gauges::{Measured, Vehicle, VehicleMeasure};
    blockout_build::Gauges {
        biped: "example".into(),
        stand: 0.72,
        crouch: 0.50,
        radius: 0.14,
        jump_velocity: 1.2,
        slope_degrees: 45.0,
        run_speed: 1.9,
        vehicles: vec![Vehicle {
            name: "warthog".into(),
            tag: "example".into(),
            bound_radius: 1.0,
            grip_degrees: None,
            measure: VehicleMeasure { width: Some(1.8), height: Some(1.5), turn: Some(5.6) },
        }],
        measured: Measured { gravity: Some(1.2), ..Measured::default() },
    }
}

fn hop(app: &mut App, a: Address, lens: &str, scope: Scope) {
    app.frame.chain.hop(Link { address: a, lens: lens.into(), selection: None, scope });
}

fn tag(group: &[u8; 4], path: &str) -> Address {
    Address::tag(&TagKey::new(map::FourCC(*group), path))
}

fn shot(h: &mut Headless, app: &mut App, dir: &Path, name: &str) {
    h.screenshot(app, 6, &dir.join(format!("{name}.png"))).unwrap();
    assert!(rect(h, "studio-bar").is_some(), "{name}: no global bar");
    assert!(rect(h, "studio-chain").is_none(), "{name}: the chain row is part of the bar");
    assert!(rect(h, "status-row").is_some(), "{name}: no status bar");
    // Every control is one of the kinds and looks like it ("Controls").
    let mut found = crate::ui::kit::audit::check(&h.scene.items, &h.controls);
    // No text of the World's overlay over another, or off its picture, and
    // no empty kind listed while Show empty kinds is off.
    found.extend(crate::ui::kit::overlay::check_overlay(&h.overlay, world(h)));
    found.extend(crate::ui::kit::audit::check_empty_kinds(&h.scene.items, h.studio.outline_empty));
    found.extend(crate::ui::kit::audit::check_id_conflicts(&std::mem::take(&mut h.id_conflicts)));
    // Nothing overlaps, is cut, out of reach, outside its panel or squeezed
    // under the minimum width (docs/apps/studio/ui-quality-gate.md).
    let size = h.size;
    let geometry = crate::layout_check::check(&h.scene.items, &h.scene.windows, size)
        .into_iter()
        .chain(crate::layout_check::check_items(&h.scene.items, &h.scene.windows));
    found.extend(geometry.map(|f| f.line()));
    assert!(found.is_empty(), "{name}: {found:#?}");
}

#[test]
fn the_frame_screens_render_with_one_shape() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("frame-shots");

    // First start: no store, no source.
    let mut app = App::new();
    app.set_data_root(t.0.join("empty"));
    app.load_session_snapshot();
    shot(&mut h, &mut app, &dir, "1-first-start");
    assert!(rect(&h, "screen-home").is_some());
    assert!(rect(&h, "bench-head").is_none(), "Home is a document");

    // The invented tree with its Index, and its map `example` open as Here.
    super::tests::browser_tree(&t.0.join("data"));
    let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
        &t.0,
        crate::app::tag_tests::map(),
        crate::app::shell_tests::registry(),
    );
    app.start_index();
    app.wait_index();
    assert_eq!(app.loaded_map(), Some("example"));

    // Opened a level (frame.md, "Opening a level"): Here is the whole
    // map, the Bench its scenario, the chain's first link.
    shot(&mut h, &mut app, &dir, "0-opened-a-level");
    let link = app.frame.chain.current().expect("the scenario's link");
    assert!(
        matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"scnr"),
        "{}",
        link.address
    );
    assert_eq!(app.scenario_link(), Some(0));
    for pane in ["pane-world-level", "pane-world-properties"] {
        assert!(rect(&h, pane).is_some(), "{pane} is beside the level");
    }
    assert!(world(&h).is_some(), "the level's picture");
    use crate::app::level_tab::LevelTab;
    let jobs = LevelTab::ALL;
    assert_eq!(app.level_tab(), Some(LevelTab::Outliner));
    // The fixture has a typed flag with no script name and two weapons
    // named by the scenario.
    app.filter = "bomb spawn".into();
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.items.iter().any(|i| i.label == "Bomb spawn###place:netgame_flags:0"));
    app.filter = "blaster".into();
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.items.iter().any(|i| i.label == "nm###place:weapons:0"));
    app.filter.clear();

    for job in jobs.into_iter().skip(1).chain([jobs[0]]) {
        let name = job.label();
        app.choose_level_tab(job);
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.level_tab(), Some(job));
        let body = match job {
            LevelTab::Outliner => "pane-world-properties",
            LevelTab::Environment => "pane-world-sky",
            LevelTab::Lighting => "pane-world-light",
            LevelTab::Encounters => "pane-world-squad",
            LevelTab::Geometry => "pane-world-geometry",
            LevelTab::Firefight => "pane-world-firefight",
            LevelTab::Siege => "pane-world-siege",
            LevelTab::Playtest => "pane-world-playtest",
            LevelTab::Scripts => "screen-scripts",
            LevelTab::Cinematics => "screen-cinematic",
            LevelTab::Sky => "screen-skybox",
        };
        let pane = rect(&h, body).unwrap_or_else(|| panic!("missing tool body for {name}"));
        assert!(pane[2] > pane[0], "{name} has room to draw");
        match job {
            LevelTab::Sky => {
                let region = |id: &str| h.scene.windows.iter()
                    .find(|w| w.name.contains(id)).unwrap_or_else(|| panic!("missing {id}")).rect;
                assert!(region("pane-skybox-layers")[2] <= pane[0], "what is in it is at the left");
                assert!(pane[2] <= region("pane-skybox-picked")[0], "what is picked is at the right");
                assert!(pane[3] <= region("pane-skybox-pieces")[1], "the pieces, with the day under them, are under the picture");
            }
            // Its list stands beside it once the level's scripts read
            // (`ui/screens/script/tests.rs`); this level has no executable.
            LevelTab::Scripts => assert!(world(&h).is_none(), "Scripts takes the whole workspace"),
            LevelTab::Cinematics => {
                let region = |id: &str| h.scene.windows.iter()
                    .find(|w| w.name.contains(id)).unwrap_or_else(|| panic!("missing {id}")).rect;
                assert!(region("pane-cinematic-cinematic")[2] <= pane[0], "what is in it is at the left");
                assert!(pane[2] <= region("pane-cinematic-properties")[0], "what is picked is at the right");
                assert!(pane[3] <= region("pane-cinematic-timeline")[1], "the tracks are under the picture");
            }
            _ => {
                let picture = world(&h).unwrap_or_else(|| panic!("{name}: missing World"));
                assert!(picture[2] <= pane[0], "{name} sits beside the map");
            }
        }
    }

    // Opened, the World is framed on the level (`Session::frame_play`: low
    // and three-quarter), not left on the default camera.
    assert_eq!(
        app.session.camera().pitch,
        scenario_edit::geometry::PLAY_PITCH,
        "opening a level frames it"
    );
    // ... and fits it: the corners of the placements' bounds cover most of
    // the picture's width or height, not a few specks in the middle. (The
    // example's placements lie along one diagonal, which the framing's view
    // looks nearly along, so the placements alone would project to a line.)
    {
        let view = world(&h).expect("the World");
        let (w, ht) = (view[2] - view[0], view[3] - view[1]);
        let mut bounds = scenario_edit::geometry::Bounds::EMPTY;
        app.session.markers().iter().for_each(|m| bounds.add(m.position));
        let points: Vec<[f32; 2]> = (0..8)
            .filter_map(|k| {
                let p = std::array::from_fn(|a| if k >> a & 1 == 1 { bounds.max[a] } else { bounds.min[a] });
                app.session.camera().project(p, w / ht.max(1.0))
            })
            .collect();
        assert!(!points.is_empty(), "the level has placements to frame");
        let span = |k: usize| {
            let lo = points.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
            let hi = points.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
            hi - lo
        };
        assert!(
            span(0) > 0.4 || span(1) > 0.4,
            "the placements cover {:.0}% by {:.0}% of the picture",
            span(0) * 100.0,
            span(1) * 100.0
        );
    }

    // Blockout mode (blockout.md, "The block-out tools"): the courtyard's
    // brushes over the grid, drawn by the viewport's renderer. Nothing is picked, so
    // the Bench stays on the level.
    // Example gauges: no disc here.
    {
        let doc = starter_map::Template::named("courtyard")
            .expect("the courtyard template")
            .structure
            .expect("a structure");
        app.blockout.open_in_memory("yard", doc, Some(example_gauges()));
        *app.session.camera_mut() = scenario_edit::geometry::Camera {
            target: [0.0, 0.0, 0.0],
            distance: 26.0,
            ..Default::default()
        };
        shot(&mut h, &mut app, &dir, "0b-block-out");
        assert!(
            app.blockout.preview.built.is_some(),
            "the courtyard builds for the Draft preview: {:?}",
            app.blockout.preview.error
        );
        let labels = |h: &Headless, what: &str| -> Vec<String> {
            h.scene.items.iter().filter(|i| i.label.contains(what)).map(|i| i.label.clone()).collect()
        };
        assert!(labels(&h, "brush-form").is_empty(), "nothing picked, no brush bench");
        assert!(world(&h).is_some(), "the World is still drawn");

        // The ramp picked: a hop to its node, whose bench holds its form,
        // material and size, and whose row the Level pane marks.
        app.blockout.selected = Some("ramp".into());
        shot(&mut h, &mut app, &dir, "0c-block-out-brush");
        assert_eq!(
            app.frame.chain.current().map(|l| l.address.clone()),
            Some(crate::app::blockout_bench::address("yard", "ramp")),
            "a picked brush is a hop to its node"
        );
        for id in ["brush-form", "brush-material", "brush-size-0", "brush-size-2"] {
            assert!(!labels(&h, id).is_empty(), "the brush bench draws {id}: {:?}", labels(&h, "brush"));
        }
        let click = |target: &str| Step::Click(target.into(), Button::Left);
        assert!(app.layers.blockout_edges && !app.blockout.show_gauges);
        for (row, edges, guides) in [("###menu-show-edges", false, false), ("###menu-show-guides", false, true), ("###menu-show-edges", true, true), ("###menu-show-guides", true, false)] {
            h.step(&mut app, &click("tools-world>###world-show")).unwrap();
            h.step(&mut app, &click("###menu-show-drawing")).unwrap();
            h.step(&mut app, &click(row)).unwrap();
            // A tick leaves the list open. Escape is pressed only while it
            // is: with nothing left to close it leaves Block-out.
            for _ in 0..2 {
                if h.scene.find("###menu-show-drawing").is_ok() {
                    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
                }
            }
            assert!(app.blockout.on, "closing the list leaves Block-out on: {row}");
            assert_eq!((app.layers.blockout_edges, app.blockout.show_gauges), (edges, guides), "{row}");
        }
        app.filter = "ramp".into();
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("pane-world-level>###brush-ramp").is_ok(), "the Level pane lists the ramp under Block-out");
        assert_eq!(app.blockout.selected.as_deref(), Some("ramp"));
        app.filter.clear();
        assert!(world(&h).is_some(), "the World is still drawn");
        for id in ["brush-group", "brush-snap-face", "brush-snap-gauge"] {
            assert!(!labels(&h, id).is_empty(), "the brush bench draws {id}: {:?}", labels(&h, "brush"));
        }

        // Each brush tool made its brush by its gesture (the same function
        // the pointer calls), picked it, and the frame still passes the gate.
        let tools: [(&str, [f32; 2], [f32; 2], &str); 11] = [
            ("floor", [-6.0, -6.0], [-3.0, -3.0], "floor_plate"),
            ("wall", [-6.0, 4.0], [-2.0, 4.0], "wall"),
            ("ramp", [2.0, -8.0], [6.0, -8.0], "ramp"),
            ("wedge", [2.0, -5.0], [4.0, -5.0], "wedge"),
            ("stairs", [2.0, 6.0], [6.0, 6.0], "stairs"),
            ("platform", [-2.0, 6.0], [0.0, 8.0], "block"),
            ("cover", [-6.0, 7.0], [-6.0, 7.0], "block"),
            ("pillar", [8.0, 0.0], [8.0, 0.0], "cylinder"),
            ("arch", [8.0, 3.0], [8.0, 3.0], "arch"),
            ("rock", [8.0, 6.0], [8.0, 6.0], "boulder"),
            ("bridge", [-8.0, -1.0], [-4.0, -1.0], "block"),
        ];
        for (tool, from, to, shape) in tools {
            let (ids, _) = app.blockout.place(&app.tool_store(), tool, from, to).unwrap_or_else(|e| panic!("{tool}: {e}"));
            let made = app.blockout.doc().and_then(|d| d.brush(&ids[0])).expect("the brush is in the document");
            assert_eq!(made.shape.name(), shape, "{tool}");
            assert_eq!(app.blockout.selected.as_deref(), Some(ids[0].as_str()));
            shot(&mut h, &mut app, &dir, &format!("0e-block-out-{tool}"));
            assert!(!labels(&h, "brush-form").is_empty(), "{tool}: the new brush's bench");
            assert!(app.blockout.preview.built.is_some(), "{tool}: still builds: {:?}", app.blockout.preview.error);
        }
        // The three pieces are one group.
        let members = app.blockout.doc().map_or(0, |d| d.brushes.iter().filter(|b| b.group.as_deref() == Some("bridge-1")).count());
        assert_eq!(members, 3, "the bridge's deck and two rails are its group");

        // Leaving the mode drops the pick and the bench goes back to the level.
        app.blockout_set_mode(false, None).expect("the mode turns off");
        shot(&mut h, &mut app, &dir, "0d-block-out-off");
        assert!(labels(&h, "brush-form").is_empty(), "leaving the mode leaves the brush's bench");
        assert!(rect(&h, "pane-world-properties").is_some(), "the level's own panes are back");
    }

    // Placing: a placement picked in the level is a hop from the
    // scenario.
    let first = {
        let s = app.session.scenario().expect("the map's scenario");
        crate::app::places::places("example", s).into_iter().next().expect("a placement")
    };
    app.dispatch(Action::Select(Some((first.kind, first.index))));
    app.filter = "blaster".into();
    h.frames(&mut app, 2).unwrap();
    shot(&mut h, &mut app, &dir, "2-placing-here-75");
    // Only placements with no name of their own fold: the fixture's object
    // names call both blasters "nm", so each keeps its row.
    for row in ["pane-world-level>###place:weapons:0", "pane-world-level>###place:weapons:1"] {
        assert!(h.scene.find(row).is_ok(), "the named blaster {row} keeps its row");
    }
    app.filter.clear();
    let link = app.frame.chain.current().expect("the placement's link");
    assert_eq!(link.address, first.address());
    assert_eq!(app.frame.chain.cursor, Some(1), "after the scenario");
    let (picture, page) = (world(&h).unwrap(), h.size[0]);
    assert!(picture[2] - picture[0] > 0.5 * page, "the level has most of the window: {picture:?}");

    // A tag is a document of its own: the library at its left, its panes at
    // its right.
    hop(&mut app, tag(b"weap", "objects\\test\\blaster"), "data", Scope::Level("example".into()));
    shot(&mut h, &mut app, &dir, "3-tag-data");
    let weapon = format!("###section-{:x}-", crate::app::tag_tests::WEAP);
    h.scene.find(&weapon).expect("the weapon's own section");
    assert_eq!(app.frame.chain.links.len(), 3);
    assert!(rect(&h, "viewport").is_none(), "the form has the document");
    let (library, page) = (rect(&h, "pane-tag-library").unwrap(), rect(&h, "screen-tag").unwrap());
    assert!(library[2] <= page[0] + 0.5, "{library:?} {page:?}");

    // A bitmap is a document of its own too: its picture has most of the
    // window, with the library at its left and no level beside it.
    hop(&mut app, tag(b"bitm", "objects\\pixels"), "primary", Scope::Level("example".into()));
    shot(&mut h, &mut app, &dir, "4-bitmap");
    assert_eq!(app.frame.chain.links.len(), 4);
    assert!(rect(&h, "viewport").is_none() && world(&h).is_none(), "the picture has the document");
    let (library, picture) = (rect(&h, "pane-picture-library").unwrap(), rect(&h, "screen-picture").unwrap());
    assert!(library[2] <= picture[0] + 0.5, "{library:?} {picture:?}");
    assert!(picture[2] - picture[0] > 0.5 * h.size[0], "the picture has most of the window: {picture:?}");

    // Back along the chain: the weapon's bench again, nothing closed.
    app.frame.chain.back(None).unwrap();
    shot(&mut h, &mut app, &dir, "5-back-to-tag");
    assert_eq!(app.frame.chain.links.len(), 4);
    assert_eq!(app.frame.chain.cursor, Some(2));

    // Every tag of every map, in the library beside the tag, the level
    // still open behind it; no pane at the foot lists tags.
    let kept = app.frame.chain.cursor;
    app.show_library(Some(crate::app::frame::LibraryScope::Everything));
    shot(&mut h, &mut app, &dir, "6-tags-home");
    assert!(rect(&h, "pane-tag-library").is_some());
    assert!(h.scene.find("##library-text-here").is_ok());
    assert!(!h.studio.library.shown().is_empty(), "the library lists the tree");
    assert_eq!(app.loaded_map(), Some("example"));
    let foot: Vec<_> = h.scene.items.iter()
        .filter(|i| i.window == "##edge-row" && i.label != "##edge-row")
        .map(|i| i.label.as_str())
        .collect();
    assert!(
        foot.len() == Drawer::ALL.len()
            && Drawer::ALL.iter().all(|tab| {
                let id = format!("###edge-{}", tab.id());
                foot.iter().any(|label| label.ends_with(&id))
            }),
        "the window's own panes are put away along its edge: {foot:?}"
    );
    app.frame.chain.restore(kept);

    // The package page.
    app.open_page("package:kit-test").unwrap();
    shot(&mut h, &mut app, &dir, "7-packages");
    assert!(rect(&h, "screen-package").is_some());
    assert!(h.scene.find("pane-package-packages>##changes-import").is_ok());
    assert!(h.scene.find("pane-package-packages>##changes-new").is_ok());

    // Game types are global: the Game menu opens their workspace
    // over whatever level is open (the menu also shows the floating
    // surfaces' padding, border and shadow), and no level tab edits them.
    let click = |target: &str| Step::Click(target.into(), Button::Left);
    h.step(&mut app, &click("##menu-row>###menus-head-5")).unwrap();
    shot(&mut h, &mut app, &dir, "7a-game-types-menu");
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    assert!(crate::app::level_tab::LevelTab::parse("Game types").is_none());
    app.frame.chain.restore(None);
    app.rules.open_starter("slayer").unwrap();
    app.dispatch(Action::OpenDoc(crate::app::Doc::Rules));
    shot(&mut h, &mut app, &dir, "7b-game-types-workspace");
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Rules));
    app.dispatch(Action::SetTool(crate::app::ToolKind::Scenario));

    // The game: a paired game, the Engine Session page.
    let game = fake::Game::start("frame-shots", "example", SessionKind::Local);
    // The Session page reads the players by world.query (be8609a9c8).
    game.allow_world_query();
    fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
    app.frame.drawer = Some(Drawer::Console);
    app.frame.chain.restore(None);
    hop(&mut app, Address::Other { kind: "game".into(), rest: "session".into() }, "primary", Scope::Everywhere);
    shot(&mut h, &mut app, &dir, "8-engine");
    // The running game has a screen of its own, not the bench.
    assert!(rect(&h, "screen-running").is_some() && rect(&h, "pane-running-session").is_some());

    app.open_game_edits();
    shot(&mut h, &mut app, &dir, "9-edits-for-the-game");
    assert!(rect(&h, "pane-running-game-edits").is_some());

    // The Face lens (inspect.md, "A face"): a pick's face explained from an
    // invented level, its seam finding, the other hit as a rail row, and the
    // strip, with the Inspect tool on. The level's own sbsp is not read here:
    // the explanation is the one `app::inspect::tests::level` makes.
    let level = crate::app::inspect::tests::level();
    let face = crate::app::inspect::FaceAddr {
        bsp: 0,
        area: crate::app::inspect::Area::Cluster(4),
        part: 1,
        triangle: 0,
    };
    let explained = crate::app::inspect::explain(&level, &face, None).unwrap();
    assert!(!explained.findings.is_empty(), "the seam is on the face");
    app.seed_face(explained);
    app.open_world().unwrap();
    app.take_world_tool(crate::app::world_tool::WorldTool::Inspect).unwrap();
    app.pairing.inspect.rail = vec![crate::app::places::game_address(0x0001_0007)];
    app.frame.chain.restore(None);
    hop(&mut app, face.address(), "primary", Scope::Everywhere);
    shot(&mut h, &mut app, &dir, "10-face-lens");
    assert!(rect(&h, "pane-world-inspect-details").is_some(), "the Face lens is in World Inspect");
    assert!(
        h.controls.iter().any(|c| c.label.starts_with("1/10")),
        "the strip's speed is a segmented control of the helpers"
    );

    drop(game);
    drop(turn);
}

/// The Properties panel (editor-scenario.md, "Properties") for each kind
/// of placement on the invented map, one PNG each, then two weapons
/// together and a moved flag put back by its reset mark: one set of field
/// controls for every kind, and every frame passes the gate.
#[test]
fn the_properties_panel_draws_every_kind_with_one_set_of_controls() {
    use scenario_edit::BlockKind::{self, *};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::play::testing::Temp::new("props-shots");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(t.map("example")));
    // A flag shows over the scenario's lens, an object in its Place lens:
    // the ids are the panel's own, so any window will do.
    let has = |h: &Headless, id: &str| h.scene.items.iter().any(|i| i.label.contains(id));
    let kinds: [(BlockKind, &str, &[&str]); 5] = [
        (NetgameFlags, "flag", &["placed-position-0", "placed-facing", "placed-type", "placed-team", "placed-identifier", "placed-group", "placed-free"]),
        (StartingLocations, "spawn", &["placed-position-0", "placed-facing", "placed-team"]),
        (Weapons, "weapon", &["placed-position-0", "placed-rotation-2", "placed-palette-index", "placed-scale"]),
        (Scenery, "scenery", &["placed-position-0", "placed-rotation-0", "placed-palette-index"]),
        (NetgameEquipment, "item", &["placed-position-0", "placed-orientation-2", "placed-item", "placed-type", "placed-ground", "placed-respawn-mode"]),
    ];
    for (kind, name, rows) in kinds {
        app.dispatch(Action::Select(Some((kind, 0))));
        shot(&mut h, &mut app, &dir, &format!("11-properties-{name}"));
        for id in ["placed-tools", "properties-copy", "properties-paste", "properties-lock", "properties-text", "placed-search"] {
            assert!(has(&h, id), "{name}: the header draws {id}");
        }
        for id in rows.iter().copied() {
            assert!(has(&h, id), "{name}: no {id} among {:?}", h.scene.items.iter().map(|i| &i.label).collect::<Vec<_>>());
        }
    }

    // Two weapons: the fields they share, "differ" where they do, and no
    // previous or next of one kind.
    app.dispatch(Action::SelectMany(vec![(Weapons, 0), (Weapons, 1)]));
    shot(&mut h, &mut app, &dir, "11-properties-two-weapons");
    assert!(has(&h, "placed-position-0") && has(&h, "placed-tools"));
    assert!(!has(&h, "placed-previous"), "a multi-selection has no previous");

    // A moved flag: its reset mark puts the map's value back, one click.
    app.dispatch(Action::Select(Some((NetgameFlags, 0))));
    let position = |app: &App| app.session.scenario().unwrap().get(NetgameFlags, 0, "position").unwrap();
    let shipped = position(&app);
    app.dispatch(Action::MovePlacement { block: NetgameFlags, index: 0, position: [9.0, 9.0, 9.0], ypr: None });
    shot(&mut h, &mut app, &dir, "11-properties-flag-moved");
    assert_ne!(position(&app), shipped);
    h.step(&mut app, &Step::Click("##placed-position-mark".into(), Button::Left)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert_eq!(position(&app), shipped, "the reset mark puts the shipped position back");
    drop(turn);
}

/// The gizmo on a selected flag (editor-scenario.md, "The gizmo"): its
/// label sits beside the flag's bracket and clear of the gizmo, in Move
/// and in Rotate; two weapons share one bracket and a count. Screenshots
/// go in [`out_dir`].
#[cfg(unix)]
#[test]
fn the_selected_flag_shows_the_gizmo_and_a_clear_label() {
    use crate::viewport::{GizmoOp, gizmo_look};
    use scenario_edit::BlockKind::{NetgameFlags, Weapons};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::play::testing::Temp::new("gizmo-shots");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(t.map("example")));
    // The gizmo and the label draw over the game's picture.
    let _world = super::tests::world_picture(&mut h, &mut app, "gizmo-shots");
    app.dispatch(Action::Select(Some((NetgameFlags, 0))));
    app.dispatch(Action::FocusSelected);
    for (op, name) in [(GizmoOp::Translate, "12-gizmo-flag-move"), (GizmoOp::Rotate, "12-gizmo-flag-rotate")] {
        h.studio.viewport.op = op;
        shot(&mut h, &mut app, &dir, name);
        let (disc, chip) = h.studio.viewport.gizmo_widgets();
        let disc = disc.unwrap_or_else(|| panic!("{name}: no gizmo on the selected flag"));
        let (r, text) = chip.unwrap_or_else(|| panic!("{name}: no label on the selected flag"));
        assert!(!text.is_empty(), "{name}: the label names the flag");
        assert!(
            !gizmo_look::label_meets_disc([r[0], r[1]], [r[2] - r[0], r[3] - r[1]], disc),
            "{name}: the label {r:?} is on the gizmo {disc:?}"
        );
    }
    h.studio.viewport.op = GizmoOp::Translate;
    app.dispatch(Action::SelectMany(vec![(Weapons, 0), (Weapons, 1)]));
    app.dispatch(Action::FocusSelected);
    shot(&mut h, &mut app, &dir, "12-gizmo-two-weapons");
    let (_, chip) = h.studio.viewport.gizmo_widgets();
    assert_eq!(chip.map(|(_, text)| text.as_str()), Some("2 selected"), "one combined label");
    drop(turn);
}

/// The toolbar's Open a level opens the grouped picker, keyed by
/// game and map name (both games have `beavercreek`). The bar's Package menu
/// can still be opened between picker visits. Screenshots go in [`out_dir`].
#[test]
fn the_levels_picker_is_grouped_and_keys_maps_by_game() {
    use crate::app::map_cards::Kind::{Campaign, Multiplayer};
    use crate::script::{Button, Step};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("levels-picker");
    super::tests::browser_tree(&t.0.join("data"));
    let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
        &t.0,
        crate::app::tag_tests::map(),
        crate::app::shell_tests::registry(),
    );
    app.start_index();
    app.wait_index();
    app.set_map_lists_for_test(
        &[
            ("03b_newmombasa", "Metropolis", Some(Campaign)),
            ("01a_tutorial", "Armory", Some(Campaign)),
            ("zanzibar", "Zanzibar", Some(Multiplayer)),
            ("beavercreek", "Beaver Creek", Some(Multiplayer)),
            ("example", "Example", Some(Multiplayer)),
            ("shared", "", None),
            ("mainmenu", "", None),
            ("single_player_shared", "", None),
        ],
        &[
            ("c10", "Silent Cartographer", Some(Campaign)),
            ("a10", "Pillar of Autumn", Some(Campaign)),
            ("beavercreek", "Battle Creek", Some(Multiplayer)),
            ("bloodgulch", "Blood Gulch", Some(Multiplayer)),
            ("ui", "", None),
        ],
    );
    // The scenario is in front; the bar has no level menu of its own.
    shot(&mut h, &mut app, &dir, "9-levels-opened");
    assert_eq!(app.frame.chain.cursor, Some(0));
    assert!(h.controls.iter().all(|d| !d.label.ends_with("###chain-here-menu")));
    assert!(rect(&h, "pane-world-level").is_some(), "what is in the level is listed beside it");
    h.scene.find("pane-world-level>###level-root").expect("the open level heads its list");

    let opener = "##studio-bar>##bar-maps";
    assert!(h.scene.find("##document-tabs>###document-Map").is_ok(), "the level is on the strip");
    let (button, _) = h.scene.find(opener).unwrap();

    // Open shows the level list and the selected preview side by side.
    let row_ids = |h: &Headless| -> Vec<String> {
        let mut rows: Vec<_> = h.scene.items.iter().filter(|i| i.label.contains("###here-h")).collect();
        rows.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
        rows.iter().map(|i| i.label.rsplit("###here-").next().unwrap().to_owned()).collect()
    };
    h.step(&mut app, &Step::Click(opener.into(), Button::Left)).unwrap();
    h.step(&mut app, &Step::Wait(2)).unwrap();
    shot(&mut h, &mut app, &dir, "10-levels-picker");
    // The picker starts on the open level's game: Halo 2's tab, each group
    // in turn (Halo 1's maps are on the Halo 1 tab).
    let want = [
        "h2-01a_tutorial", "h2-03b_newmombasa", // Opened · Campaign, in play order
        "h2-beavercreek", "h2-example", "h2-zanzibar", // Opened · Multiplayer
        "h2-mainmenu", "h2-shared", "h2-single_player_shared", // Opened · Shared / UI
    ];
    // Its pictured rows are taller than the list has room for: what is not
    // seen at the top is a turn of the wheel away.
    let listed = |h: &mut Headless, app: &mut App| {
        let mut rows = row_ids(h);
        h.step(app, &Step::Move(format!("###here-{}", rows[0]))).unwrap();
        h.step(app, &Step::Wheel(-20.0)).unwrap();
        for id in row_ids(h) {
            if !rows.contains(&id) {
                rows.push(id);
            }
        }
        rows
    };
    assert_eq!(listed(&mut h, &mut app), want);
    h.step(&mut app, &Step::Wheel(20.0)).unwrap();
    // Every row has room, the picker fits the window, none is clipped.
    // ImGui names a popup's window by hash: it is the window the rows sit in.
    let rows_window = h.scene.items.iter().find(|i| i.label.contains("###here-h")).expect("a row").window.clone();
    let picker = h.scene.windows.iter().find(|w| w.name == rows_window).expect("the picker").clone();
    assert!(picker.rect[1] >= button[3], "the dialog leaves the toolbar clear");
    assert!(picker.rect[3] <= 900.0 && picker.rect[2] - picker.rect[0] >= 300.0, "{:?}", picker.rect);
    for i in h.scene.items.iter().filter(|i| i.label.contains("###here-h")) {
        assert!(i.rect[3] - i.rect[1] >= 20.0, "{}: row height {:?}", i.label, i.rect);
        // Rows past the picker's height scroll; none starts above it.
        assert!(i.rect[1] >= picker.rect[1], "{}: above {:?}", i.label, picker.rect);
    }
    // Hovering a shared name raises no duplicate-ID count.
    {
        let id = "h2-beavercreek";
        h.step(&mut app, &Step::Move(format!("###here-{id}"))).unwrap();
    }
    let found = crate::ui::kit::audit::check_id_conflicts(&std::mem::take(&mut h.id_conflicts));
    assert!(found.is_empty(), "{found:#?}");

    h.step(&mut app, &Step::Click("##here-tabs".into(), Button::Left)).unwrap();
    h.step(&mut app, &Step::Click("###menu-here-tabs-0".into(), Button::Left)).unwrap();
    assert_eq!(row_ids(&h), ["h1-a10", "h1-c10", "h1-beavercreek", "h1-bloodgulch", "h1-ui"]);

    // Package: every row shows, none over another.
    h.step(&mut app, &Step::Click("###open-selection-cancel".into(), Button::Left)).unwrap();
    h.step(&mut app, &Step::Wait(2)).unwrap();
    for _ in 0..2 {
        if h.scene.items.iter().any(|i| i.label.contains("All packages")) {
            break;
        }
        h.step(&mut app, &Step::Click("###bar-writes".into(), Button::Left)).unwrap();
    }
    h.step(&mut app, &Step::Wait(5)).unwrap();
    shot(&mut h, &mut app, &dir, "11-writes-to-menu");
    let menu_window = h.scene.items.iter().find(|i| i.label.contains("All packages")).expect("the All packages row").window.clone();
    let menu = h.scene.windows.iter().find(|w| w.name == menu_window).expect("the menu").clone();
    let rows: Vec<_> = h
        .scene
        .items
        .iter()
        .filter(|i| i.window == menu.name && !i.label.is_empty() && !i.label.starts_with("##Popup"))
        .collect();
    let stack = rows.iter().find(|i| i.label.contains("All packages")).expect("the All packages row");
    // Rich rows have flush hit boxes, with no extra reach below the row.
    assert!(stack.rect[2] <= menu.rect[2] + 0.5 && stack.rect[3] <= menu.rect[3] + 0.5, "{:?} in {:?}", stack.rect, menu.rect);
    for (n, a) in rows.iter().enumerate() {
        for b in &rows[n + 1..] {
            let over = a.rect[1].max(b.rect[1]) < a.rect[3].min(b.rect[3]) - 0.5;
            assert!(!over, "{} overlaps {}", a.label, b.label);
        }
    }

    // A click outside closes Package before the level picker can reopen.
    for _ in 0..3 {
        if !row_ids(&h).is_empty() {
            break;
        }
        h.step(&mut app, &Step::Click(opener.into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
    }
    assert_eq!(listed(&mut h, &mut app), want, "the bar opens the same picker again");
    assert!(h.scene.find("##document-tabs>###chain-here-menu").is_err());
    for gone in ["###chain-here", "###chain-link-0"] {
        assert!(!h.scene.items.iter().any(|i| i.label.ends_with(gone)), "{gone} is gone");
    }
    drop(turn);
}

/// The Everything tree beside Home opens a tag's form and links
/// without a level open. One PNG in [`out_dir`].
#[test]
fn the_repository_is_a_tree_with_the_tags_fields_and_links() {
    use crate::script::{Button, Step};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("repository-columns");
    // A tree whose map `example` is the test map: its blaster is a tag of it.
    {
        use tags::repo::store::Manifest;
        use tags::repo::{TagKey, TagRepo};
        let mut repo = TagRepo::create(t.0.join("data/tags")).unwrap();
        let blaster = TagKey::new(map::FourCC(*b"weap"), "objects\\test\\blaster");
        let scenario = TagKey::new(map::FourCC(*b"scnr"), "scenarios\\example");
        for k in [&blaster, &scenario] {
            let p = repo.path_of(k, None);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"placeholder").unwrap();
        }
        let manifest = Manifest {
            map: "example".into(),
            name: "example".into(),
            scenario: Some(scenario.clone()),
            tags: vec![(blaster, None), (scenario, None)],
            ..Default::default()
        };
        repo.put_manifest(&manifest, b"header").unwrap();
    }
    let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
        &t.0,
        crate::app::tag_tests::map(),
        crate::app::shell_tests::registry(),
    );
    app.start_index();
    app.wait_index();
    // Closing the last document returns to Home. Open the existing repository there.
    app.dispatch(Action::CloseDoc(crate::app::Doc::Map));
    h.frames(&mut app, 4).unwrap();
    app.open_page("tags").unwrap();
    assert!(app.home_front(), "opening the sidebar leaves Home in front");
    shot(&mut h, &mut app, &dir, "12-repository-empty");
    assert!(world(&h).is_none(), "the Repository has no World");
    assert!(rect(&h, "pane-home-library").is_some(), "the tree stands beside Home");
    assert!(
        h.scene.items.iter().any(|i| i.label.contains("##lib-here-dir-objects")),
        "the folders are rows: {:?}",
        h.scene.items.iter().filter(|i| i.window.contains("library")).map(|i| &i.label).collect::<Vec<_>>()
    );
    // A click opens a folder; its tags are rows only then.
    let rifle = "##lib-here-tag:weap:objects\\test\\blaster";
    assert!(!h.scene.items.iter().any(|i| i.label.contains(rifle)), "closed folders draw no rows");
    for folder in ["objects", "objects\\test"] {
        h.step(&mut app, &Step::Click(format!("##lib-here-dir-{folder}"), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
    }
    h.step(&mut app, &Step::Click(rifle.into(), Button::Left)).unwrap();
    h.frames(&mut app, 4).unwrap();
    shot(&mut h, &mut app, &dir, "12-repository-tag-form");
    assert_eq!(
        app.frame.chain.current().map(|l| l.address.to_string()).as_deref(),
        Some("tag:weap:objects\\test\\blaster")
    );
    assert!(app.shown_tags().selected.is_some(), "the middle column reads the tag's fields");
    let page = rect(&h, "screen-tag").expect("the form");
    let tree = rect(&h, "pane-tag-library").expect("the tree stands beside the tag too");
    assert!(tree[2] <= page[0] + 1.0, "the tree is left of the fields: {tree:?} {page:?}");
    // The levels it is in stand over the tags in the Used by pane.
    h.step(&mut app, &Step::Click("###tag-below-1".into(), Button::Left)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(rect(&h, "pane-tag-used-by").is_some(), "its tab brings Used by in front");
    h.scene.find("Levels###tag-links-in maps").expect("the levels it is in");
    drop(turn);
}

/// The World's Library lists the open level's tags. Search by name and by
/// class, reveal a placement's tag, ask what uses one, and show and keep
/// tags with the Library beside them.
#[test]
fn the_library_lists_the_levels_tags_and_a_click_previews_one() {
    use scenario_edit::BlockKind;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("frame-shots-level-tags");
    super::tests::browser_tree(&t.0.join("data"));
    let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
        &t.0,
        crate::app::tag_tests::map(),
        crate::app::shell_tests::registry(),
    );
    app.start_index();
    app.wait_index();
    h.frames(&mut app, 4).unwrap();
    let click = |target: &str| Step::Click(target.into(), Button::Left);
    // The classes of what the list holds.
    let shown = |h: &Headless| -> Vec<String> {
        let mut classes: Vec<String> = h.studio.library.shown().iter().filter_map(|a| a.split(':').nth(1).map(str::to_owned)).collect();
        classes.sort();
        classes
    };
    // The tags drawn: the matches of a search, or those of the open folders.
    let rows = |h: &Headless| -> Vec<String> {
        let mut rows: Vec<String> = h
            .scene
            .items
            .iter()
            .filter(|i| i.label.contains("###library-result-tag:") || i.label.contains("###lib-here-tag:"))
            .map(|i| crate::ui::kit::audit::visible(&i.label).to_owned())
            .collect();
        rows.sort();
        rows
    };

    // The level's tags are in the Library, apart from what is placed in it.
    app.show_library(Some(crate::app::frame::LibraryScope::Scenario));
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, &dir, "0g-level-tags");
    assert!(rect(&h, "pane-world-library").is_some());
    h.scene.find("##library-filter").expect("the filter chooses whose tags they are");
    assert_eq!(shown(&h), ["itmc", "matg", "scnr", "weap"]);

    // The search has the keyboard.
    h.step(&mut app, &Step::Type("test".into())).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(shown(&h), ["itmc", "scnr", "weap"]);
    // The filter's menu narrows to a class; All types lists every match again.
    h.step(&mut app, &click("##library-filter")).unwrap();
    h.frames(&mut app, 2).unwrap();
    shot(&mut h, &mut app, &dir, "0g-level-tags-filter");
    h.step(&mut app, &click("###menu-library-type-4")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(shown(&h).is_empty(), "the level has no bitmap");
    h.step(&mut app, &click("##library-filter")).unwrap();
    h.frames(&mut app, 2).unwrap();
    h.step(&mut app, &click("###menu-library-type-0")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(shown(&h).len(), 3);

    // A class's name narrows to it too.
    h.step(&mut app, &click("##library-text-here")).unwrap();
    h.step(&mut app, &Step::Type(" weapon".into())).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert_eq!(rows(&h), ["blaster.weapon"]);
    h.step(&mut app, &click("##library-text-here-clear")).unwrap();
    h.frames(&mut app, 2).unwrap();

    // A placement selected in the view opens the folders of its tag.
    // The tree's rows are their names alone: the class is beside each.
    assert!(!rows(&h).iter().any(|r| r == "blaster"), "its folder is shut: {:?}", rows(&h));
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    shot(&mut h, &mut app, &dir, "0h-level-tags-selected");
    assert!(rows(&h).iter().any(|r| r == "blaster"), "{:?}", rows(&h));
    app.dispatch(Action::Select(None));

    // A click shows the tag in a tab for looking, the Library still beside it.
    let weap = crate::app::Doc::Tag(crate::app::tag_tests::weap_id());
    let row = "###library-result-tag:weap:objects\\test\\blaster".to_owned();
    h.step(&mut app, &click("##library-text-here")).unwrap();
    h.step(&mut app, &Step::Type("blaster".into())).unwrap();
    h.frames(&mut app, 2).unwrap();
    h.step(&mut app, &click(&row)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.front_doc(), Some(weap));
    assert!(app.tabs().iter().any(|t| t.doc == weap && t.preview));
    assert_eq!(app.tags.selected, Some(crate::app::tag_tests::weap_id()));
    assert!(rect(&h, "screen-tag").is_some() && rect(&h, "pane-tag-library").is_some());
    assert_eq!(rows(&h), ["blaster.weapon"], "the search stays");
    shot(&mut h, &mut app, &dir, "0i-level-tag-edit");

    // What uses it, from the row's menu, keeps the tab with that pane in front.
    h.step(&mut app, &Step::Click(row.clone(), Button::Right)).unwrap();
    assert!(h.scene.find("###menu-library-row-path").is_ok() && h.scene.find("###menu-library-row-open").is_ok());
    h.step(&mut app, &click("###menu-library-row-uses")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(rect(&h, "pane-tag-used-by").is_some(), "what uses it is in front");
    assert_eq!(app.front_doc(), Some(weap));
    assert!(app.tabs().iter().any(|t| t.doc == weap && !t.preview), "the tab is kept");
    let link = app.frame.chain.current().expect("the tag's link");
    assert!(matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"weap"), "{}", link.address);
    let words = super::package_shots::label_of(&h, "###bar-writes");
    assert!(words.starts_with("Unsorted"), "the toolbar says where edits go: {words}");
    h.scene.find("###tag-reach").expect("the tag's bar says which levels they change");
    shot(&mut h, &mut app, &dir, "0j-level-tag-tab");

    // Its placements have a frame in the picture. The pane stops them, and
    // outlines them again with the level in front; the status bar stops them.
    assert_eq!(app.highlighted.len(), 2);
    h.step(&mut app, &click("###tag-links-outline")).unwrap();
    assert!(app.highlighted.is_empty());
    h.frames(&mut app, 2).unwrap();
    h.step(&mut app, &click("###tag-links-outline")).unwrap();
    h.frames(&mut app, 4).unwrap();
    assert_eq!(app.highlighted.len(), 2);
    assert_eq!(app.front_page(), crate::app::shell::Page::World);
    shot(&mut h, &mut app, &dir, "0j-level-uses-outlined");
    h.step(&mut app, &click("##status-row>###world-uses")).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(app.highlighted.is_empty());

    // The next preview leaves the kept tag in the strip.
    app.open_page("world").unwrap();
    h.frames(&mut app, 3).unwrap();
    h.step(&mut app, &click("##library-text-here-clear")).unwrap();
    h.step(&mut app, &click("##library-text-here")).unwrap();
    h.step(&mut app, &Step::Type("kit".into())).unwrap();
    h.frames(&mut app, 3).unwrap();
    let kit = crate::app::shell_tests::kit_id();
    h.step(&mut app, &click("###library-result-tag:itmc:objects\\test\\kit")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.tags.selected, Some(kit));
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(kit)));
    assert!(app.tabs().iter().any(|t| t.doc == crate::app::Doc::Tag(kit) && t.preview));
    assert!(app.tabs().iter().any(|t| t.doc == weap && !t.preview));
    shot(&mut h, &mut app, &dir, "0k-level-tag-preview-replaced");
}

/// The World through a level's life: a source open with no level picked
/// (the panel ready, nothing on show), a level open, a second level's
/// open in flight (the viewport waits on it under the strip) and that
/// open landed. Every frame ends the World's window on an item: a cursor
/// set under the strip with nothing after it makes Dear ImGui abort at
/// the window's end ("Code uses SetCursorPos()/SetCursorScreenPos() to
/// extend window/parent boundaries").
#[test]
fn the_world_draws_through_a_load_in_flight() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let t = crate::play::testing::Temp::new("world-load-in-flight");
    t.map("alpha");
    t.map("beta");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    h.frames(&mut app, 3).unwrap();
    assert!(!app.session.is_open(), "no level picked yet");

    app.dispatch(Action::SelectMap("alpha".into()));
    h.frames(&mut app, 2).unwrap();
    app.wait_loads();
    h.frames(&mut app, 3).unwrap();
    assert!(app.session.is_open(), "alpha is open");
    assert!(world(&h).is_some(), "the World draws the level");

    app.dispatch(Action::SelectMap("beta".into()));
    assert!(app.loading().is_some(), "beta's open is in flight");
    h.frames(&mut app, 3).unwrap();
    assert!(world(&h).is_some(), "the World draws while beta loads");
    app.wait_loads();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.loaded_map(), Some("beta"));
    drop(turn);
}

/// [`crate::ui::kit::touch::settle_cursor`] ends a window whose last call set the
/// cursor past its content on a zero-size item, and adds nothing after an
/// item.
#[test]
fn a_cursor_set_last_in_a_window_is_settled_on_an_item() {
    use dear_imgui_rs::{Condition, WindowFlags};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([640.0, 480.0], 1.0) else {
        return;
    };
    let mut seen = Vec::new();
    for _ in 0..2 {
        h.draw(|ui| {
            ui.window("Settle###settle")
                .size([240.0, 200.0], Condition::Always)
                .position([20.0, 20.0], Condition::Always)
                .flags(WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SAVED_SETTINGS)
                .build(|| {
                    ui.button("Strip");
                    ui.set_cursor_pos([0.0, 120.0]);
                    let set = crate::ui::kit::touch::cursor_set_last(ui);
                    crate::ui::kit::touch::settle_cursor(ui);
                    seen.push((set, crate::ui::kit::touch::cursor_set_last(ui)));
                    let before = ui.cursor_pos();
                    crate::ui::kit::touch::settle_cursor(ui);
                    assert_eq!(ui.cursor_pos(), before, "after an item it adds nothing");
                });
        })
        .unwrap();
    }
    assert_eq!(seen, [(true, false), (true, false)]);
    drop(turn);
}

/// Every region of the kit settles its own end, so a page that finishes on a
/// cursor move past its content draws without an error.
#[test]
fn a_region_that_ends_on_a_cursor_move_draws() {
    use dear_imgui_rs::{Condition, WindowFlags};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([640.0, 480.0], 1.0) else {
        return;
    };
    let past = |ui: &dear_imgui_rs::Ui| {
        ui.button("Strip");
        ui.set_cursor_pos([0.0, 400.0]);
    };
    for _ in 0..2 {
        h.draw(|ui| {
            ui.window("Regions###regions")
                .size([400.0, 300.0], Condition::Always)
                .position([20.0, 20.0], Condition::Always)
                .flags(WindowFlags::NO_SAVED_SETTINGS)
                .build(|| {
                    crate::ui::kit::touch::still(ui, "still", [200.0, 80.0], || past(ui));
                    crate::ui::kit::touch::across(ui, "across", [200.0, 80.0], || past(ui));
                    crate::ui::kit::pane::window::list_above(ui, "list", 100.0, 20.0, || past(ui));
                });
            crate::ui::shell::row(ui, "Row###row", crate::ui::kit::layout::Area::new([0.0, 440.0], [640.0, 40.0]), || past(ui));
        })
        .expect("each region ends on an item");
    }
    drop(turn);
}

/// A window that ends on a cursor set past its content, the error behind
/// the `__assert_rtn` abort in `ImGui::End()` under `dock_panel`, is
/// recovered: the process goes on, and the headless frame fails naming
/// the window (`imgui_errors`), with the frame after it clean.
#[test]
fn a_recoverable_imgui_error_fails_the_frame_naming_the_window() {
    use dear_imgui_rs::{Condition, WindowFlags};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([640.0, 480.0], 1.0) else {
        return;
    };
    let window = |ui: &dear_imgui_rs::Ui, settled: bool| {
        ui.window("Unsettled###unsettled")
            .size([240.0, 200.0], Condition::Always)
            .position([20.0, 20.0], Condition::Always)
            .flags(WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SAVED_SETTINGS)
            .build(|| {
                ui.button("Strip");
                ui.set_cursor_pos([0.0, 400.0]);
                if settled {
                    ui.dummy([0.0, 0.0]);
                }
            });
    };
    let error = h.draw(|ui| window(ui, false)).expect_err("the cursor past the content is an error").to_string();
    assert!(error.contains("in window 'Unsettled###unsettled'"), "{error}");
    assert!(error.contains("SetCursorPos"), "{error}");
    h.draw(|ui| window(ui, true)).expect("an item after the cursor move settles it");
    drop(turn);
}

/// A synthetic scene, `w` by `h`: a sky, a far ridge and a lit ground, so a
/// shot of the film player or the viewer reads as a game's picture.
fn scene_rgba(w: u32, h: u32, seed: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let ridge = 0.52 + 0.05 * (u * 9.0 + seed).sin() + 0.03 * (u * 23.0 + seed * 2.0).sin();
            let [r, g, b] = if v < ridge {
                let t = v / ridge;
                [0.36 + 0.30 * t, 0.52 + 0.28 * t, 0.78 + 0.12 * t]
            } else {
                let t = (v - ridge) / (1.0 - ridge);
                let stripe = if (u * 40.0 + t * 12.0).sin() > 0.6 { 0.04 } else { 0.0 };
                [0.34 - 0.16 * t + stripe, 0.40 - 0.18 * t + stripe, 0.26 - 0.12 * t]
            };
            out.extend([r, g, b].map(|c: f32| (c.clamp(0.0, 1.0) * 255.0) as u8));
            out.push(255);
        }
    }
    out
}

/// Captures (docs/apps/studio/design/captures.md): the library, the film
/// player on an injected picture and state, and the screenshot viewer, at
/// 1600x1000, each one large picture or grid with the inspector at the right.
#[test]
fn films_and_screenshots_render_the_browser_player_and_viewer() {
    use crate::app::films::{self, Phase, Pose, ShotMeta};
    use crate::play::picture::Picture;
    use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};
    use std::time::Instant;

    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1600.0, 1000.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("films-shots");
    let root = t.0.join("data");
    std::fs::create_dir_all(root.join("films/screenshots")).unwrap();
    std::fs::create_dir_all(root.join("screenshots")).unwrap();
    for (name, map, ticks) in [
        ("auto-1", "lockout", 30 * 612),
        ("auto-2", "ascension", 30 * 905),
        ("auto-3", "zanzibar", 30 * 1340),
        ("auto-4", "midship", 30 * 488),
        ("auto-5", "beavercreek", 30 * 721),
        ("auto-6", "coagulation", 30 * 1102),
    ] {
        films::tests::write_film(&root.join(format!("films/{name}.h2film")), map, ticks);
    }
    let film = root.join("films/auto-1.h2film");
    // Screenshots: the game's own, without text, and one from the film
    // player with its map and camera.
    let write = |path: &Path, seed: f32, texts: &[(String, String)]| {
        let (w, hh) = (1280u32, 720u32);
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, w, hh);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&scene_rgba(w, hh, seed)).unwrap();
        }
        let bytes = if texts.is_empty() { bytes } else { films::png_meta::with_texts(&bytes, texts).unwrap() };
        std::fs::write(path, bytes).unwrap();
    };
    for i in 0..4 {
        write(&root.join(format!("screenshots/h2-176500{i}000000000000.png")), i as f32 * 1.7, &[]);
    }
    let placed = root.join("films/screenshots/film-auto-1-tick-900.png");
    let meta = ShotMeta {
        map: Some("lockout".into()),
        camera: Some(Pose { position: [12.5, -4.25, 6.0], yaw: 0.8, pitch: -0.15, fov: 70.0 }),
        tick: Some(900),
        film: Some(film.display().to_string()),
    };
    write(&placed, 4.2, &meta.texts());

    let mut app = App::new();
    app.set_data_root(root.clone());
    app.films.rescan_now(&root);
    // The pictures decoded up front: the shot is not a race with the
    // decoding thread.
    for s in app.films.shots.clone() {
        for thumb in [true, false] {
            app.films.pictures.put(&s.path, thumb, films::decode(&s.path, thumb).unwrap());
        }
    }

    // 1. The browser, a film selected.
    app.dispatch(Action::OpenFilms);
    app.films.pick(Some(film.clone().into()));
    shot(&mut h, &mut app, &dir, "films-1-browser");
    for part in ["screen-captures", "pane-captures-show", "pane-captures-properties"] {
        assert!(rect(&h, part).is_some(), "{part}");
    }

    // 2. The player: its session's picture and state injected, as the
    // theater player would publish them.
    let ring_path = t.0.join("film.ring");
    let (w, hh) = (1280u32, 720u32);
    let writer = Ring::create(&ring_path, (w, hh)).unwrap();
    writer.publish(
        SlotMeta { camera: None, frame: 1, tick: Some(900), present: 1, time_us: 0, width: w, height: hh },
        &scene_rgba(w, hh, 0.6),
    );
    let opened = Opened {
        id: 1,
        transport: Transport::Ring,
        path: Some(ring_path.clone()),
        size: [w, hh],
        format: "rgba8".into(),
        fps: 60,
    };
    app.pairing.picture = Some(Picture::with_ring(Ring::open(&ring_path).unwrap(), opened, Instant::now()));
    let row = app.films.film(&film).cloned().unwrap();
    app.films.player = films::Player::idle(row, None);
    let state: agent_proto::theater::State = serde_json::from_value(serde_json::json!({
        "id": "auto-1",
        "tick": 900,
        "length_ticks": 30 * 612,
        "paused": false,
        "speed": 2.0,
        "seeking": false,
        "camera": "follow",
        "camera_player": "Chief",
        "kills": [1200, 2400, 2460, 5100, 9000, 14000],
    }))
    .unwrap();
    app.films.player.take_state(state, Instant::now());
    hop(&mut app, Address::Other { kind: films::FILM.into(), rest: film.display().to_string() }, "primary", Scope::Everywhere);
    app.leave_home();
    shot(&mut h, &mut app, &dir, "films-2-player");
    assert_eq!(app.films.player.phase, Phase::Playing);

    // 3. The viewer on the screenshot that knows its map and camera.
    app.pairing.picture = None;
    hop(&mut app, Address::Other { kind: films::SHOT.into(), rest: placed.display().to_string() }, "primary", Scope::Everywhere);
    shot(&mut h, &mut app, &dir, "films-3-viewer");
    drop(writer);
    drop(turn);
}

// ---- The VR page (docs/apps/studio/design/vr.md) ----

/// A colour of the invented scene at a ray: the sky, a sandy ground in two
/// metre tiles fading into haze, and a few pillars.
fn vr_scene_ray(o: [f32; 3], d: [f32; 3]) -> [f32; 3] {
    let sky = |y: f32| {
        let t = y.clamp(0.0, 1.0).powf(0.6);
        [0.78 - 0.40 * t, 0.84 - 0.30 * t, 0.92 - 0.14 * t]
    };
    let mut best = f32::MAX;
    let mut colour = sky(d[1]);
    // Pillars: x, z, radius, height, colour.
    let pillars = [
        (-3.0, 9.0, 0.6, 5.0, [0.55, 0.56, 0.60]),
        (4.5, 13.0, 0.8, 7.0, [0.50, 0.52, 0.58]),
        (1.2, 22.0, 1.0, 9.0, [0.58, 0.58, 0.62]),
        (-8.0, 18.0, 1.2, 6.0, [0.47, 0.50, 0.55]),
    ];
    for (px, pz, r, h, c) in pillars {
        let (ox, oz) = (o[0] - px, o[2] - pz);
        let a = d[0] * d[0] + d[2] * d[2];
        let b = 2.0 * (ox * d[0] + oz * d[2]);
        let k = ox * ox + oz * oz - r * r;
        let disc = b * b - 4.0 * a * k;
        if a > 1e-6 && disc > 0.0 {
            let t = (-b - disc.sqrt()) / (2.0 * a);
            let y = o[1] + t * d[1];
            if t > 0.0 && t < best && (0.0..h).contains(&y) {
                best = t;
                let nx = (o[0] + t * d[0] - px) / r;
                let lit = 0.55 + 0.45 * (nx * 0.6 + 0.4).max(0.0);
                colour = c.map(|v| v * lit);
            }
        }
    }
    if d[1] < 0.0 {
        let t = -o[1] / d[1];
        if t < best {
            best = t;
            let (x, z) = (o[0] + t * d[0], o[2] + t * d[2]);
            let tile = ((x * 0.5).floor() as i32 + (z * 0.5).floor() as i32) & 1;
            colour = if tile == 0 { [0.66, 0.60, 0.48] } else { [0.60, 0.54, 0.43] };
        }
    }
    if best < f32::MAX {
        let haze = (1.0 - (-best / 40.0).exp()).clamp(0.0, 0.85);
        let h = sky(0.02);
        colour = [0, 1, 2].map(|i| colour[i] * (1.0 - haze) + h[i] * haze);
    }
    colour
}

/// An image of the scene from `eye`, turned `yaw` and tilted `pitch`
/// (radians), `fov` across in degrees; `shade` paints over it per pixel.
fn vr_render(w: u32, h: u32, eye: [f32; 3], yaw: f32, pitch: f32, fov: f32, shade: impl Fn(u32, u32, [f32; 3], [f32; 3]) -> [f32; 3]) -> Vec<u8> {
    let f = (fov.to_radians() * 0.5).tan();
    let aspect = w as f32 / h as f32;
    let (sy, cy, sp, cp) = (yaw.sin(), yaw.cos(), pitch.sin(), pitch.cos());
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for j in 0..h {
        for i in 0..w {
            let u = ((i as f32 + 0.5) / w as f32 * 2.0 - 1.0) * f;
            let v = (1.0 - (j as f32 + 0.5) / h as f32 * 2.0) * f / aspect;
            // Camera space (x right, y up, z forward), tilted then turned.
            let (y1, z1) = (v * cp + sp, -v * sp + cp);
            let d = [u * cy + z1 * sy, y1, -u * sy + z1 * cy];
            let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let d = d.map(|c| c / n);
            let c = shade(i, j, d, vr_scene_ray(eye, d));
            out.extend(c.map(|v| (v.clamp(0.0, 1.0).powf(1.0 / 1.1) * 255.0) as u8));
            out.push(255);
        }
    }
    out
}

/// Both eyes side by side, as `vr.capture {view: "eyes"}` writes them: the
/// left eye then the right, each darkening towards the lens's edge.
fn vr_eyes(w: u32, h: u32) -> Vec<u8> {
    let eye = |dx: f32, nose: f32| {
        vr_render(w, h, [dx, 1.62, 0.0], 0.08, -0.06, 104.0, move |i, j, _, c| {
            let x = (i as f32 / w as f32 - 0.5 - nose) * 2.0;
            let y = (j as f32 / h as f32 - 0.5) * 2.0;
            let r = (x * x + y * y).sqrt();
            let fall = (1.15 - r).clamp(0.0, 0.35) / 0.35;
            c.map(|v| v * (0.25 + 0.75 * fall))
        })
    };
    let (l, r) = (eye(-0.032, 0.04), eye(0.032, -0.04));
    let row = (w * 4) as usize;
    let mut out = Vec::with_capacity(row * 2 * h as usize);
    for j in 0..h as usize {
        out.extend_from_slice(&l[j * row..(j + 1) * row]);
        out.extend_from_slice(&r[j * row..(j + 1) * row]);
    }
    out
}

/// The body camera's picture: the player as a simple armoured figure from
/// 35 degrees round, 2.5 m away, 1.5 m up, over the scene.
fn vr_body(w: u32, h: u32) -> Vec<u8> {
    let az = 35f32.to_radians();
    let eye = [-az.sin() * 2.5, 1.5, 6.0 - az.cos() * 2.5];
    let look = [0.0, 1.2, 6.0];
    let d = [look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]];
    let yaw = d[0].atan2(d[2]);
    let pitch = (d[1] / (d[0] * d[0] + d[2] * d[2]).sqrt()).atan();
    vr_render(w, h, eye, yaw, pitch, 70.0, move |_, _, d, c| {
        // Spheres down the body: centre, radius, colour.
        let parts = [
            ([0.0, 1.72, 6.0], 0.17, [0.34, 0.42, 0.28]),
            ([0.0, 1.38, 6.0], 0.26, [0.30, 0.38, 0.25]),
            ([0.0, 1.08, 6.0], 0.24, [0.28, 0.35, 0.23]),
            ([-0.12, 0.62, 6.0], 0.16, [0.25, 0.30, 0.21]),
            ([0.12, 0.62, 6.0], 0.16, [0.25, 0.30, 0.21]),
            ([-0.12, 0.22, 6.0], 0.14, [0.22, 0.26, 0.19]),
            ([0.12, 0.22, 6.0], 0.14, [0.22, 0.26, 0.19]),
            ([0.18, 1.25, 5.62], 0.09, [0.20, 0.21, 0.24]),
            ([0.12, 1.28, 5.38], 0.07, [0.20, 0.21, 0.24]),
            ([0.06, 1.30, 5.16], 0.06, [0.20, 0.21, 0.24]),
            ([0.02, 1.71, 5.86], 0.08, [0.85, 0.66, 0.26]),
        ];
        let mut best = f32::MAX;
        let mut out = c;
        for (p, r, col) in parts {
            let oc = [eye[0] - p[0], eye[1] - p[1], eye[2] - p[2]];
            let b = oc[0] * d[0] + oc[1] * d[1] + oc[2] * d[2];
            let k = oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2] - r * r;
            let disc = b * b - k;
            if disc > 0.0 {
                let t = -b - disc.sqrt();
                if t > 0.0 && t < best {
                    best = t;
                    let n = [0, 1, 2].map(|i| (eye[i] + t * d[i] - p[i]) / r);
                    let lit = 0.35 + 0.65 * (n[0] * -0.4 + n[1] * 0.7 + n[2] * -0.55).max(0.0);
                    out = col.map(|v| v * lit + 0.04);
                }
            }
        }
        out
    })
}

/// A status of the headset service with a minute's numbers wobbling about
/// a 72 Hz stream over USB; `i` moves the wobble.
fn vr_status(i: usize) -> agent_proto_vr::VrStreamStatus {
    use agent_proto_vr::{VrStageMs, VrStreamStatus};
    let t = i as f32 * 0.37;
    let wob = |a: f32, b: f32| a + b * (t.sin() * 0.6 + (t * 2.3).cos() * 0.4);
    let mut s = VrStreamStatus { on: true, port: Some(8771), stereo: true, pose_held: true, pid: 70719, ..Default::default() };
    s.opened_by = Some("vr.stream.start".into());
    let stage = |p50: f32, p95: f32| VrStageMs { p50: Some(p50), p95: Some(p95) };
    s.timing.frames = 72;
    s.timing.window_age_ms = Some(300);
    s.timing.draw = stage(wob(3.1, 0.3), 4.2);
    s.timing.record = stage(wob(0.9, 0.1), 1.3);
    s.timing.gpu = stage(wob(2.4, 0.2), 3.0);
    s.timing.readback = stage(1.1, 1.6);
    s.timing.copy = stage(0.6, 0.9);
    s.timing.encode = stage(wob(6.2, 0.8), 8.4);
    s.timing.encode_queue = stage(1.0, 1.8);
    s.timing.encode_work = stage(wob(5.2, 0.8), 7.1);
    s.timing.send = stage(wob(1.4, 0.3), 2.6);
    s.timing.total = stage(wob(15.0, 1.2), 19.5);
    let p = &mut s.perf;
    p.window_age_ms = Some(300);
    p.encoding.codec = Some("hevc".into());
    p.encoding.eye_width = Some(1832);
    p.encoding.eye_height = Some(1920);
    p.encoding.target_mbps = Some(60.0);
    p.encoding.actual_mbps = Some(wob(46.0, 4.0));
    p.encoding.keyframes_total = 14;
    p.transport.route = Some("usb".into());
    p.transport.sent_bytes_per_s = Some(f64::from(wob(46.0, 4.0)) * 1e6 / 8.0);
    p.transport.pose_to_photon_ms = Some(wob(38.0, 3.0));
    p.transport.client_fps = Some(wob(71.6, 0.5));
    p.transport.client_display_hz = Some(72.0);
    p.transport.client_decode_ms = Some(4.1);
    p.transport.client_display_ms = Some(9.8);
    p.transport.ack_rtt_ms = stage(2.2, 3.4);
    p.wire.protocol = Some("h2-eye-wire/1".into());
    p.wire.one_way_ms = stage(wob(3.2, 0.5), 5.1);
    p.wire.app_queue_ms = stage(0.7, 1.5);
    p.wire.decode_ms = stage(wob(4.1, 0.4), 5.9);
    p.wire.display_ms = stage(wob(9.8, 1.0), 13.2);
    p.wire.pose_to_photon_ms = stage(wob(39.0, 2.0), 46.0);
    p.wire.dropped_headset = i as u64 / 40;
    p.wire.superseded = i as u64 / 25;
    p.wire.recoveries = i as u64 / 40;
    p.frames.game_fps = Some(wob(72.0, 0.4));
    p.frames.stream_fps = Some(wob(71.8, 0.6));
    p.frames.headset_fps = Some(wob(71.5, 0.7));
    p.frames.display_hz = Some(72.0);
    p.frames.dropped_per_s = wob(0.4, 0.4).max(0.0);
    p.frames.interval_stddev_ms = Some(wob(1.9, 0.4));
    p.frames.interval_p50_ms = Some(13.9);
    p.frames.interval_p99_ms = Some(17.2);
    p.process.cpu_percent = Some(wob(142.0, 8.0));
    p.process.guest_cpu_percent = Some(61.0);
    p.process.render_cpu_percent = Some(38.0);
    p.process.encoder_cpu_percent = Some(29.0);
    p.process.sender_cpu_percent = Some(7.0);
    p.process.resident_bytes = Some(1_380_000_000);
    p.process.gpu_ms = Some(2.4);
    s
}

/// The VR page wide and narrow: each view with no game, where the hands, the
/// menu and the HUD stand over a stage nothing drew (no renderer's process
/// runs in a test), then with a paired game and the headset on USB. The eyes
/// come through the real `vr.capture` path and the frames through
/// `vr.stream.frames`; the body and wide pictures are invented.
#[test]
fn the_vr_page_shots() {
    for width in [1440.0, 1000.0] {
        vr_page_shots(width);
    }
}

fn vr_page_shots(width: f32) {
    use std::sync::{Arc, Mutex};

    use crate::app::vr_desk::hold::{LookFrom, Moves};
    use crate::app::vr_desk::wear::Shows;
    use crate::app::vr_desk::{See, View};
    use crate::play::vr_bench::{Class, Hold, Pair, Slot, Weapon};
    use agent::Access;
    use agent_proto_vr::method;
    use dear_imgui_rs::Key;
    use serde_json::json;

    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([width, 900.0], 1.0) else {
        return;
    };
    let shot = |h: &mut Headless, app: &mut App, dir: &Path, name: &str| shot(h, app, dir, &format!("{name}-{width}"));
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("vr-shots");
    super::tests::browser_tree(&t.0.join("data"));
    let (mut app, _, _) =
        crate::app::tag_tests::opened_with_registry(&t.0, crate::app::tag_tests::map(), crate::app::shell_tests::registry());
    app.start_index();
    app.wait_index();
    h.frames(&mut app, 4).unwrap();
    // A `content/vr` of its own: what the shots set is saved nowhere else.
    crate::api::vr_desk::test_setup(&mut app, &t.0);
    app.vr_desk.discard();
    app.vr_desk.frames.follow(None);
    app.dispatch(Action::OpenEngineVr);
    shot(&mut h, &mut app, &dir, "vr-0-look");
    assert!(h.scene.find("win:screen-vr").is_ok(), "the VR page is drawn");
    assert!(app.vr_desk.wear.feet.is_some(), "it stands in the level with no game");
    app.vr_desk.wear.show(Shows::Menu);
    app.vr_desk.start_from("seated").unwrap();
    app.vr_desk.wear.sit(true);
    shot(&mut h, &mut app, &dir, "vr-1-look-seated-with-the-menu");
    app.vr_desk.wear.show(Shows::Nothing);
    app.vr_desk.wear.both = false;
    shot(&mut h, &mut app, &dir, "vr-2-look-one-eye");
    app.vr_desk.wear.both = true;
    app.vr_desk.view = View::Weapons;
    for from in LookFrom::ALL {
        app.vr_desk.hold.from = from;
        shot(&mut h, &mut app, &dir, &format!("vr-3-weapons-{}", from.id()));
    }
    app.vr_desk.hold.play(Moves::Reload, std::time::Instant::now());
    shot(&mut h, &mut app, &dir, "vr-4-weapons-reload");
    app.vr_desk.hold.play(Moves::Rest, std::time::Instant::now());
    app.vr_desk.hold.from = LookFrom::Outside;
    app.vr_desk.view = View::Controls;
    let (jump, b) = (workspace::vr_tuning::Act::Jump, workspace::vr_tuning::Input::B);
    app.vr_desk.put_button(workspace::vr_tuning::Place::Foot, jump, b, true).unwrap();
    shot(&mut h, &mut app, &dir, "vr-5-controls-with-a-clash");
    app.vr_desk.view = View::Speed;
    shot(&mut h, &mut app, &dir, "vr-6-speed-of-the-last-game");
    app.vr_desk.discard();

    // A game with VR on and a headset on USB.
    let (eye_w, eye_h) = (640u32, 672u32);
    let eyes = Arc::new(vr_eyes(eye_w, eye_h));
    let game = fake::Game::start("vr-shots", "example", SessionKind::Local);
    let status = Arc::new(Mutex::new(vr_status(120)));
    {
        let status = Arc::clone(&status);
        game.agent.add_method(method::VR_STREAM_STATUS, Access::Read, move |_| {
            Ok(serde_json::to_value(&*status.lock().unwrap()).unwrap())
        });
    }
    {
        let eyes = Arc::clone(&eyes);
        game.agent.add_method(method::VR_CAPTURE, Access::Read, move |params| {
            let out = params["out"].as_str().unwrap_or_default().to_owned();
            write_png(Path::new(&out), &eyes, eye_w * 2, eye_h).unwrap();
            Ok(json!({"path": out, "size": [eye_w * 2, eye_h], "view": "eyes", "present": 1, "epoch": 1, "pose_id": 1}))
        });
    }
    game.agent.add_method(method::VR_STREAM_FRAMES, Access::Read, |_| {
        let frames = crate::app::vr_desk::runs::sample_rows(300);
        let said = agent_proto_vr::VrStreamFramesReply { active: true, refresh_hz: Some(72.0), clock_rtt_ms: Some(0.6), frames, next: 300, ..Default::default() };
        Ok(serde_json::to_value(said).unwrap())
    });
    game.agent.add_method(method::VR_HANDS, Access::Read, |_| Ok(json!({"live": true})));
    game.agent.add_method("settings.list", Access::Read, |_| {
        Ok(json!({"settings": [
            {"key": "graphics.fov", "label": "Field of View", "help": "", "apply": "live", "kind": "int", "min": 60, "max": 110, "value": 90, "pending": false},
            {"key": "skulls.iron", "label": "Iron", "help": "", "apply": "next_map", "kind": "bool", "value": false, "pending": false},
            {"key": "graphics.vr_resolution", "label": "VR Resolution", "help": "How many pixels each eye of the headset stream has.", "apply": "live", "kind": "choice",
             "choices": [{"value": 50, "name": "50", "label": "50%"}, {"value": 75, "name": "75", "label": "75%"}, {"value": 100, "name": "100", "label": "100%"}, {"value": 125, "name": "125", "label": "125%"}],
             "value": 125, "pending": false},
            {"key": "vr.world_scale", "label": "VR World Scale", "help": "The world's size against you.", "apply": "live", "kind": "int", "min": 50, "max": 150, "value": 100, "pending": false},
            {"key": "vr.on_headset", "label": "VR Headset", "help": "What a headset plugged in does.", "apply": "live", "kind": "choice",
             "choices": [{"value": 0, "name": "ask", "label": "Ask"}, {"value": 1, "name": "always", "label": "Always"}, {"value": 2, "name": "never", "label": "Never"}],
             "value": 0, "pending": false},
        ]}))
    });
    for name in ["settings.set", method::VR_RECORD_STATUS, method::VR_RECORDINGS, agent_proto_render::method::RENDER_VIEW] {
        game.agent.add_method(name, Access::Act, |_| Ok(json!({})));
    }
    fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
    // Pairing may move the frame to the game's level: come back to VR.
    app.dispatch(Action::OpenEngineVr);
    {
        let play = &mut h.studio.play.play;
        let history: Vec<_> = (0..121).map(vr_status).collect();
        play.vr.status = Some(vr_status(120));
        play.vr.perf.seed(std::time::Instant::now(), &history);
        play.vr.recordings = vec![
            agent_proto_vr::VrRecordingInfo { name: "session-12-07-2104".into(), span_s: 184.0, samples: 13_248, ..Default::default() },
            agent_proto_vr::VrRecordingInfo { name: "session-12-06-1840".into(), span_s: 96.0, samples: 6_912, ..Default::default() },
        ];
        let rifle = Weapon { name: "battle_rifle".into(), tag: "objects\\weapons\\rifle\\battle_rifle\\battle_rifle".into(), class: Class::TwoHand };
        let magnum = Weapon { name: "magnum".into(), tag: "objects\\weapons\\pistol\\magnum\\magnum".into(), class: Class::OneHand };
        play.bench.weapons = vec![rifle.clone(), magnum];
        play.bench.equipped = Some(rifle);
        let hold = Hold { support_in_m: 0.18, support_out_m: 0.42, shoulder: [0.05, -0.12, -0.08], damping_cutoff_hz: 1.6, damping_beta: 0.7 };
        play.bench.sets.insert(Class::TwoHand, Pair { a: hold, b: hold, active: Slot::A });
    }
    let (w, hgt) = (1280u32, 720u32);
    let body = vr_body(w, hgt);
    let wide = vr_render(w, hgt, [0.0, 1.62, 0.0], 0.08, -0.03, 78.0, |_, _, _, c| c);
    let still = |rgba: &[u8]| {
        crate::play::picture::Picture::still(crate::play::picture::Frame {
            camera: None,
            width: w,
            height: hgt,
            rgba: rgba.to_vec(),
            number: 1,
            tick: Some(1),
            present: 1,
            rev: 1,
            surface: None,
            own: None,
        })
    };

    // The headset is on Devices too, so the pane has its picture.
    crate::app::device_hub::stand_in::give(&mut app, crate::app::device_hub::stand_in::board());
    // The page turns the eye stream on, and shows the left eye beside the
    // controllers.
    h.frames(&mut app, 4).unwrap();
    app.vr_desk.view = View::Look;
    app.vr_desk.see = See::Eye;
    h.frames(&mut app, 4).unwrap();
    fake::until(&mut h.studio.play.play, &mut app, "the eyes", |p, _| p.vr.shot.is_some());
    shot(&mut h, &mut app, &dir, "vr-7-the-games-eye");
    app.pairing.picture = Some(still(&body));
    app.vr_desk.see = See::Body;
    shot(&mut h, &mut app, &dir, "vr-8-body");
    app.pairing.picture = Some(still(&wide));
    app.vr_desk.see = See::Wide;
    shot(&mut h, &mut app, &dir, "vr-9-wide");
    app.vr_desk.view = View::Controls;
    h.studio.play.play.editor.keys.listening = Some((workspace::vr_tuning::Place::Foot, workspace::vr_tuning::Act::Crouch));
    shot(&mut h, &mut app, &dir, "vr-10-a-button-waited-for");
    h.studio.play.play.editor.keys.listening = None;

    // The keyboard in the document, then its views by their keys.
    h.step(&mut app, &Step::Click("win:###screen-vr".into(), Button::Left)).unwrap();
    let press = |h: &mut Headless, app: &mut App, key: Key| {
        h.step(app, &Step::Key(key, 1)).unwrap();
        h.frames(app, 3).unwrap();
    };
    press(&mut h, &mut app, Key::Key2);
    assert_eq!(app.vr_desk.view, View::Weapons);
    shot(&mut h, &mut app, &dir, "vr-11-weapons-with-a-game");
    press(&mut h, &mut app, Key::Key4);
    fake::until(&mut h.studio.play.play, &mut app, "the eye frames", |_, app| !app.vr_desk.frames.live().rows.is_empty());
    press(&mut h, &mut app, Key::Period);
    assert_eq!(app.vr_desk.frames.picked, Some(10));
    shot(&mut h, &mut app, &dir, "vr-12-speed-and-a-late-one");
    h.step(&mut app, &Step::Hover("screen-vr>##vr-smooth".into())).unwrap();
    shot(&mut h, &mut app, &dir, "vr-13-what-smooth-means");

    drop(game);
    drop(turn);
}

/// One list, the optional picture, a tag's context menu and an empty search.
#[test]
fn the_command_pane_shows_the_picked_result_and_what_it_takes() {
    use dear_imgui_rs::Key;
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("palette-preview-shots");
    super::tests::browser_tree(&t.0.join("data"));
    let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
        &t.0,
        crate::app::tag_tests::map(),
        crate::app::shell_tests::registry(),
    );
    app.start_index();
    app.wait_index();
    let click = |target: &str| Step::Click(target.into(), Button::Left);
    let open = |h: &mut Headless, app: &mut App, query: &str| {
        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(app, &Step::Key(Key::K, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(app, 2).unwrap();
        h.step(app, &Step::Type(query.into())).unwrap();
        h.command_frame(app, "Ask the assistant###command-pane-", true).unwrap();
        // Let the selected picture settle.
        h.frames(app, 30).unwrap();
    };

    open(&mut h, &mut app, "hello");
    h.scene.find("Ask the assistant###command-pane-0").unwrap();
    for absent in ["###command-pane-1", "###command-pane-kind-", "###command-pane-ok", "###command-pane-cancel", "###command-pane-go-"] {
        assert!(h.scene.find(absent).is_err(), "unexpected {absent}");
    }
    shot(&mut h, &mut app, &dir, "palette-0-hello");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();

    // A bitmap and its context menu.
    open(&mut h, &mut app, "#pixels");
    shot(&mut h, &mut app, &dir, "palette-1-bitmap");
    let menu = |h: &mut Headless, app: &mut App| {
        h.step(app, &Step::Click("###command-pane-0".into(), Button::Right)).unwrap();
        h.frames(app, 3).unwrap();
    };
    menu(&mut h, &mut app);
    // Open, beside, in the Library, inside, what uses it, copy.
    for n in 0..6 {
        h.scene.find(&format!("###command-pane-go-{n}")).unwrap_or_else(|e| panic!("{n}: {e}"));
    }
    h.step(&mut app, &click("###command-pane-go-5")).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(h.scene.find("win:###palette").is_ok(), "copying a path keeps the pane open");
    // Shown in the Library, the pane closes.
    menu(&mut h, &mut app);
    h.step(&mut app, &click("###command-pane-go-2")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(h.scene.find("win:###palette").is_err());
    shot(&mut h, &mut app, &dir, "palette-2-revealed-in-tags");

    // A tag with fields.
    open(&mut h, &mut app, "#blaster");
    shot(&mut h, &mut app, &dir, "palette-3-weapon");
    // Tab searches inside it, Backspace with nothing typed comes back out,
    // and Escape closes.
    h.step(&mut app, &Step::Key(Key::Tab, 1)).unwrap();
    h.frames(&mut app, 30).unwrap();
    shot(&mut h, &mut app, &dir, "palette-3b-inside-the-weapon");
    assert!(h.scene.find("###command-pane-kind-0").is_err(), "no kinds inside a tag");
    h.step(&mut app, &Step::Key(Key::Backspace, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    h.command_frame(&mut app, "blaster###command-pane-", true).unwrap();
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(h.scene.find("win:###palette").is_err());

    // A voice uses the whole width.
    open(&mut h, &mut app, "guilty");
    shot(&mut h, &mut app, &dir, "palette-4-voice");
    h.scene.find("###command-pane-0").unwrap();
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();

    // A command shows its shortcut.
    open(&mut h, &mut app, ">redo");
    shot(&mut h, &mut app, &dir, "palette-5-command");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    drop(turn);
}

/// The assistant's tests: Studio on the invented map with programs of the
/// tests' own behind the panel, and what a hand does there. The PNGs go to
/// `<temp>/studio-assistant-shots/`.
struct Asked {
    h: Headless,
    app: App,
    fake: crate::assistant::tests::Fakes,
    dir: PathBuf,
    _files: crate::app::shell_tests::Temp,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl Asked {
    /// `None` on a machine that says it has no renderer (`gate::renderer`).
    fn new(tag: &str, size: [f32; 2]) -> Option<Self> {
        let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let h = super::gate::renderer(size, 1.0)?;
        let dir = std::env::temp_dir().join("studio-assistant-shots");
        let _ = std::fs::create_dir_all(&dir);
        let files = crate::app::shell_tests::Temp::new(&format!("assistant-{tag}"));
        super::tests::browser_tree(&files.0.join("data"));
        let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(&files.0, crate::app::tag_tests::map(), crate::app::shell_tests::registry());
        app.start_index();
        app.wait_index();
        let fake = crate::assistant::tests::Fakes::install(&mut app);
        let mut it = Self { h, app, fake, dir, _files: files, _turn: turn };
        it.frames(4);
        Some(it)
    }

    fn frames(&mut self, n: usize) {
        self.h.frames(&mut self.app, n).unwrap();
    }

    fn step(&mut self, step: Step) {
        self.h.step(&mut self.app, &step).unwrap();
    }

    fn key(&mut self, key: dear_imgui_rs::Key) {
        self.step(Step::Key(key, 1));
    }

    /// `key` with Cmd, and Shift too when `shift`.
    fn chord(&mut self, key: dear_imgui_rs::Key, shift: bool) {
        use dear_imgui_rs::Key;
        self.h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        self.h.ctx.io_mut().add_key_event(Key::ModShift, shift);
        self.key(key);
        self.h.ctx.io_mut().add_key_event(Key::ModShift, false);
        self.h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        self.frames(2);
    }

    /// The program says `lines`, and what comes is let in to its end.
    fn says(&mut self, lines: &[serde_json::Value]) {
        self.fake.say(lines);
        self.frames(60);
    }

    fn shot(&mut self, name: &str) {
        shot(&mut self.h, &mut self.app, &self.dir, name);
    }

    fn has(&self, label: &str) -> bool {
        self.h.scene.items.iter().any(|i| i.label.contains(label))
    }

    fn shown(&self) -> String {
        self.app.assistant.shown.clone().expect("a conversation is shown")
    }
}

/// Brought out from the View menu, the box takes what is typed at once,
/// though the menu gives the keyboard back as it closes. Its key then puts
/// it away, and the draft stays.
#[test]
fn the_assistant_picked_from_a_menu_is_typed_in_at_once() {
    use dear_imgui_rs::Key;
    let Some(mut it) = Asked::new("menu", [1440.0, 900.0]) else {
        return;
    };
    it.step(Step::Click("##menu-row>###menus-head-2".into(), Button::Left));
    it.step(Step::Click("###menu-assistant".into(), Button::Left));
    it.frames(4);
    assert!(it.app.frame.assistant.out);
    it.step(Step::Type("what is this".into()));
    it.frames(2);
    assert_eq!(it.app.assistant.draft.text, "what is this");
    it.chord(Key::J, true);
    assert!(!it.app.frame.assistant.out, "its key puts it away");
    it.chord(Key::J, true);
    it.step(Step::Type("?".into()));
    it.frames(2);
    assert_eq!(it.app.assistant.draft.text, "what is this?");
}

/// The panel by the keyboard alone: its key, a message, an answer with its
/// tools, a change with its card, a question and the next message, which
/// waits (docs/apps/studio/assistant.md, "The panel").
#[test]
fn the_assistant_is_asked_and_answers() {
    use crate::assistant::tests::{init, text, uses};
    use dear_imgui_rs::Key;
    use serde_json::json;
    let Some(mut it) = Asked::new("answers", [1440.0, 900.0]) else {
        return;
    };
    it.chord(Key::J, true);
    assert!(it.app.frame.assistant.out, "its key brings it out");
    it.shot("00-nothing-said");
    it.step(Step::Type("make the warthog heavier".into()));
    it.frames(2);
    it.h.ctx.io_mut().add_key_event(Key::ModShift, true);
    it.key(Key::Enter);
    it.h.ctx.io_mut().add_key_event(Key::ModShift, false);
    it.frames(2);
    assert!(it.fake.sent().is_empty());
    assert!(it.app.assistant.draft.text.ends_with('\n'));
    it.shot("01-typed");
    it.key(Key::Enter);
    it.frames(3);
    let sent = it.fake.sent();
    assert!(sent.len() == 1 && sent[0].starts_with("make the warthog heavier"), "{sent:?}");
    assert!(sent[0].contains("Map open: "), "what is in front goes along: {}", sent[0]);
    assert!(it.app.assistant.draft.is_empty(), "the box is empty again");

    let id = it.shown();
    let args = json!({"label": "Heavier", "edits": [{"id": "x"}]});
    let reply = json!({"text": "1 changed", "data": {"subject": "vehi warthog", "step": null, "rows": [
        {"id": "x", "path": "Mass", "was": 1700, "now": 2600}, {"id": "y", "path": "Turn scale", "was": 0.8, "now": 0.65}]}});
    it.app.assistant_ran(&json!({"conversation": id, "name": "change", "arguments": args}), &reply);
    let said = "I found it. The warthog's weight is its **mass**, and `Turn scale` keeps it from rolling:\n\n- Mass goes to 2600\n- Turn scale goes to 0.65\n\n```rules\nwhen spawn { mass = 2600 }\n```";
    it.says(&[init("s"), text("m1", said), uses("t1", "mcp__studio__change", args)]);
    it.shot("02-answer-and-change");
    assert!(it.has("###assistant-keep-t1") && it.has("###assistant-stop"));

    it.step(Step::Type("and louder".into()));
    it.key(Key::Enter);
    it.frames(3);
    assert!(it.has("###assistant-waits-0"), "a message sent while it works waits");
    let ask = json!({"questions": [{"question": "How loud?", "header": "Engine", "multiSelect": false, "options": [
        {"label": "A little", "description": "3 dB more"}, {"label": "A lot", "description": "9 dB more"}]}]});
    it.app.assistant_ask(&id, "AskUserQuestion", ask, Some("q1")).unwrap();
    it.frames(4);
    it.shot("03-question-and-waiting");
    it.step(Step::Click("###assistant-pick-q1-0-1".into(), Button::Left));
    it.step(Step::Click("###assistant-tell-q1".into(), Button::Left));
    assert!(it.app.assistant.talk(&id).unwrap().asks.is_empty(), "it is answered in its place");

    it.step(Step::Click("###assistant-keep-t1".into(), Button::Left));
    it.frames(2);
    assert!(!it.has("###assistant-keep-t1"), "it is not asked again");
    // The card says that it is kept, and then folds.
    it.frames(160);
    assert!(it.app.assistant.get(&id).unwrap().entries.iter().any(|e| {
        matches!(e, crate::assistant::conversation::Entry::Used { changed: Some(c), .. } if c.kept && !c.undone)
    }));
    assert!(!it.has("###assistant-keep-t1") && it.has("###assistant-card-t1"), "an accepted change is one line");
    it.chord(Key::Period, false);
    assert!(it.app.assistant.talk(&id).unwrap().stopping, "Cmd and a full stop end it");
    it.shot("04-stopping");
}

#[test]
fn assistant_scope_and_refusals_stay_with_the_draft() {
    use crate::app::assistants::WorksIn;
    use crate::assistant::conversation::Entry;
    use crate::assistant::tests::{done, init, uses};
    use dear_imgui_rs::Key;
    use serde_json::json;
    let Some(mut it) = Asked::new("scope", [1440.0, 900.0]) else { return };
    it.chord(Key::J, true);
    for (n, to, label) in [(1, WorksIn::Copy, "Work in a copy"), (0, WorksIn::Live, "This draft only")] {
        it.step(Step::Click("###assistant-scope".into(), Button::Left));
        it.frames(2);
        it.step(Step::Click(format!("###menu-assistant-scope-{n}"), Button::Left));
        it.frames(4);
        assert_eq!(it.app.assistants.works_in(), to);
        assert!(it.has(&format!("{label}###assistant-scope")));
    }
    it.app.ask_assistant("Move the flag").unwrap();
    let id = it.shown();
    let args = json!({"label": "Flag move", "edits": [{"id": "flags[0]"}]});
    let why = "The flag must stay inside the room";
    let reply = json!({"failed": true, "refused": {"words": why}, "data": {"rows": [{"path":"position", "refused":why}]}});
    it.app.assistant_ran(&json!({"conversation": id, "name": "change", "arguments": args}), &reply);
    it.says(&[init("s"), uses("t1", "mcp__studio__change", args), done()]);
    assert!(matches!(it.app.assistant.get(&id).unwrap().entries.last(),
        Some(Entry::Used { changed: Some(c), .. }) if c.refused.as_deref() == Some(why) && c.step.is_none()));
    assert!(it.app.assistant_keep(&id, "t1").is_err());
    assert!(!it.has("###assistant-keep-t1") && !it.has("###assistant-undo-t1"));
    let y = |part: &str| it.h.scene.items.iter().find(|i| i.label.contains(part)).unwrap().rect[1];
    assert!(y("###assistant-you-0") < y("##assistant-list") + 100.0, "a short thread begins at the top");
    assert!(y("###assistant-you-0") < y("##assistant-say"));

    // The test map's blaster has a real, editable speed. Use the same
    // change reply as the assistant, then press the card's own Undo.
    let mut api = crate::api::Api::new();
    let tag = r"weap:objects\test\blaster";
    let read = json!({"name":"read", "arguments":{"id":tag, "path":"speed"}});
    let speed = |api: &mut crate::api::Api, app: &mut App| {
        api.call(app, "tools.call", read.clone()).unwrap()["data"]["value"].clone()
    };
    let was = speed(&mut api, &mut it.app);
    it.app.assistant_send(&id, crate::assistant::wire::Message::text("Double the blaster speed")).unwrap();
    let args = json!({"label":"Double speed","edits":[{"id":tag,"path":"speed","times":2}]});
    let mut call = json!({"name":"change","arguments":args});
    let reply = api.call(&mut it.app, "tools.call", call.clone()).unwrap();
    assert!(reply["data"]["step"].is_u64(), "{reply}");
    call["conversation"] = json!(id);
    it.app.assistant_ran(&call, &reply);
    it.says(&[uses("t2", "mcp__studio__change", args), done()]);
    assert_ne!(was, speed(&mut api, &mut it.app));
    it.step(Step::Click("###assistant-undo-t2".into(), Button::Left));
    it.frames(40);
    assert_eq!(was, speed(&mut api, &mut it.app));
    assert!(it.has("###assistant-card-t2") && !it.has("###assistant-keep-t2"));
}

/// More of an answer keeps the end in view, and leaves the page alone once
/// the owner went up to read.
#[test]
fn what_comes_does_not_move_what_is_read() {
    use crate::assistant::tests::{init, text};
    let Some(mut it) = Asked::new("follows", [900.0, 700.0]) else {
        return;
    };
    it.app.ask_assistant("go through every squad").unwrap();
    it.frames(4);
    let long = |n: usize| (0..n).map(|i| format!("Squad {i} holds the bridge and falls back when its leader dies.")).collect::<Vec<_>>().join("\n\n");
    it.says(&[init("s"), text("m1", &long(40))]);
    assert!(!it.has("###assistant-newest"), "it is at the end");
    it.shot("05-long-at-the-end-900");
    it.step(Step::Move("win:##assistant-said".into()));
    it.step(Step::Wheel(6.0));
    it.frames(20);
    assert!(it.has("###assistant-newest"), "the owner went up");
    it.says(&[text("m2", &long(20))]);
    assert!(it.has("###assistant-newest"), "and more does not take them down");
    it.step(Step::Click("###assistant-newest".into(), Button::Left));
    it.frames(20);
    assert!(!it.has("###assistant-newest"));
    it.shot("06-narrow-900");
}

/// The command pane's Ask goes to the panel (docs/apps/studio/assistant.md,
/// "The command pane").
#[test]
fn the_command_panes_ask_goes_to_the_assistant() {
    use dear_imgui_rs::Key;
    const SENTENCE: &str = "make the grunts on the bridge more aggressive";
    let Some(mut it) = Asked::new("pane", [1440.0, 900.0]) else {
        return;
    };
    it.chord(Key::K, false);
    it.step(Step::Type(SENTENCE.into()));
    it.h.command_frame(&mut it.app, "Ask the assistant###command-pane-0", true).unwrap();
    it.shot("07-command-pane");
    assert!(it.has("Ask the assistant###command-pane-"), "a sentence nothing matches can be asked");
    it.key(Key::Enter);
    it.frames(4);
    assert!(it.h.scene.find("win:###palette").is_err(), "the pane closes");
    assert!(it.app.frame.assistant.out && it.fake.sent()[0].starts_with(SENTENCE));
    it.shot("08-asked-from-the-pane");
}

/// Signed out: the message stays, and the card has the sign-in of the
/// program itself. Then the connections.
#[test]
fn signed_out_the_panel_opens_the_programs_own_sign_in() {
    use crate::assistant::tests::init;
    use serde_json::json;
    let Some(mut it) = Asked::new("signed-out", [1440.0, 900.0]) else {
        return;
    };
    it.app.ask_assistant("make it night").unwrap();
    it.frames(4);
    let out = json!({"type": "assistant", "error": "authentication_failed", "message": {"content": [{"type": "text", "text": "Not signed in"}]}});
    it.says(&[init("s"), out, json!({"type": "result", "subtype": "success", "is_error": true, "result": "Not signed in"})]);
    assert!(it.has("###assistant-sign-in") && it.has("###assistant-other"));
    assert!(it.has("###assistant-you-0") && !it.has("###assistant-waits-0"), "the message stays where it was said");
    it.shot("09-signed-out");
    it.step(Step::Click("###assistant-sign-in".into(), Button::Left));
    let dir = it.app.data_root().join("studio").join("assistant");
    let sign_in = std::fs::read_dir(dir).unwrap().map(|file| file.unwrap().path())
        .find(|path| path.file_stem().and_then(|stem| stem.to_str()) == Some("sign-in-claude"))
        .expect("Sign in starts Claude's own sign-in");
    assert!(std::fs::read_to_string(sign_in).unwrap().contains("auth login"));
    it.step(Step::Click("###assistant-again".into(), Button::Left));
    assert_eq!(it.fake.sent().len(), 2, "Try now sends it again");
    it.step(Step::Click("##assistant-connect".into(), Button::Left));
    it.frames(4);
    assert!(it.app.assistant.connect, "Connections opens from the toolbar");
    assert!(it.has("###assistant-claude-key") || it.has("##assistant-claude-key"));
    it.shot("10-connections");
    // The test's fake vault takes the key. Neither the setting nor the
    // control that replaces the field can give the key back.
    if host_shell::can(host_shell::Offer::Vault).is_ok() {
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        it.step(click("##assistant-claude-key"));
        it.step(Step::Type("sk-invented".into()));
        it.step(click("###assistant-claude-key-in"));
        it.frames(2);
        assert!(it.app.assistant.settings().claude_key);
        let settings = std::fs::read_to_string(it.app.data_root().join("studio/assistant.json")).unwrap();
        assert!(!settings.contains("sk-invented"));
        assert!(it.has("###assistant-claude-key-out") && !it.has("sk-invented"));
        it.step(click("###assistant-claude-key-out"));
        it.frames(2);
        assert!(!it.app.assistant.settings().claude_key);
        assert!(it.has("##assistant-claude-key") && !it.has("###assistant-claude-key-out"));
    }
}
