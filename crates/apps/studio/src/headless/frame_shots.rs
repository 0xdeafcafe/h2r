//! The frame's screens (docs/apps/studio/frame.md, "The window"), drawn
//! headless over an invented tree and map, one PNG each, in
//! `<temp>/studio-frame-shots/`. Each screen is also checked for its shape:
//! the global bar and document strip, Here and the Bench either side of
//! the divider at the share asked, and the drawer row at the foot.
use std::path::{Path, PathBuf};

use super::*;
use crate::app::frame::{Drawer, Link, Scope, Split};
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

/// Here's share of the width Here and the Bench split.
fn here_share(h: &Headless, here: &str, bench: &str) -> f32 {
    let (Some(a), Some(b)) = (rect(h, here), rect(h, bench)) else {
        panic!("no {here} or {bench} among {:?}", h.scene.windows.iter().map(|w| &w.name).collect::<Vec<_>>());
    };
    let left = a[2] - a[0];
    let right = b[2] - b[0];
    left / (left + right)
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
    {
        let id = "drawer-row";
        assert!(rect(h, id).is_some(), "{name}: {id}");
    }
    // Every control is one of the kinds and looks like it ("Controls").
    let mut found = crate::ui::controls::check(&h.scene.items, &h.controls);
    found.extend(crate::ui::controls::check_chips(&h.chips));
    // No text of the World's overlay over another, or off its picture, and
    // no empty kind listed while Show empty kinds is off.
    found.extend(crate::ui::controls::check_overlay(&h.overlay, rect(h, "viewport")));
    found.extend(crate::ui::controls::check_empty_kinds(&h.scene.items, h.studio.outline_empty));
    found.extend(crate::ui::controls::check_id_conflicts(&std::mem::take(&mut h.id_conflicts)));
    // Nothing overlaps, is cut, out of reach, outside its panel or squeezed
    // under the minimum width (docs/apps/studio/ui-quality-gate.md).
    let size = h.size;
    let geometry = crate::layout_check::check(&h.scene.items, &h.scene.windows, size)
        .into_iter()
        .chain(crate::layout_check::check_items(&h.scene.items, &h.scene.windows));
    found.extend(geometry.map(|f| f.line()));
    assert!(found.is_empty(), "{name}: {found:#?}");
}

/// The toolbar keeps its tools and moves Find placements into More
/// when the sidebar and Inspector leave too little room for the picker.
fn find_placements(h: &mut Headless, app: &mut App) {
    let click = |id: &str| Step::Click(id.into(), Button::Left);
    if h.scene.find("###find-placements").is_ok() {
        h.step(app, &click("###find-placements")).unwrap();
    } else {
        h.step(app, &click("###toolbar-more")).unwrap();
        h.step(app, &click("###more-find")).unwrap();
    }
    h.scene.find("win:viewport-placement-picker").expect("Find placements opens the picker");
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
    assert!(rect(&h, "first-start").is_some());
    assert!(rect(&h, "bench-head").is_none(), "the first start fills Here and the Bench");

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
    assert!(rect(&h, "bench-scenario").is_some(), "the scenario's own lens");
    assert!(rect(&h, "viewport").is_some(), "Here is the map");
    // Follow the side panel's rail of tools: one rail, beside the tool's head.
    let rails = h.scene.windows.iter().filter(|w| w.name.contains("##side-rail")).count();
    assert_eq!(rails, 1, "the map tools share one rail");
    let panel_w = |h: &Headless| {
        let strip = rect(h, "side-head").expect("the tool's name above it");
        // The head over the tool, and the rail beside it.
        strip[2] - strip[0] + crate::ui::frame::docking::RAIL_W + crate::app::dock::GAP
    };
    let w = panel_w(&h);
    assert!((339.0..=421.0).contains(&w), "the default tool panel is a narrow column: {w}");
    use crate::app::level_tab::LevelTab;
    let jobs = LevelTab::ALL;
    let click = |target: &str| Step::Click(target.into(), Button::Left);
    // The Map home has its tools in one place of the dock, Map tags and
    // Environment among them, and no row of views in its panel.
    shot(&mut h, &mut app, &dir, "0-map-tools-row");
    use crate::app::dock::{Panel, Region};
    assert_eq!(Panel::Library.region(), Region::Library, "the tag library has a region of its own");
    assert_eq!(Panel::Environment.region(), Region::Side, "Environment is a tool");
    assert!(rect(&h, "scenario-view").is_none(), "one place of tools");
    // The place's rail lists its tools, and a click brings one to the front.
    for job in jobs {
        let label = format!("###level-tab-{}", job.label());
        assert!(h.controls.iter().any(|d| d.label.ends_with(&label)), "{} is on the rail", job.label());
    }
    assert!(rect(&h, "side-rail").is_some(), "the rail is beside the side panel's body");
    h.step(&mut app, &click("###level-tab-Environment")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.level_tab(), Some(LevelTab::Environment), "a click on the rail picks the tool");
    let side = app.frame.dock_seen.iter().find(|(p, _)| p.region() == Region::Side).map(|(p, _)| *p);
    assert_eq!(side, Some(Panel::Environment), "and brings it to the front of the side panel");
    app.choose_level_tab(LevelTab::Outliner);
    h.frames(&mut app, 3).unwrap();
    app.choose_level_tab(LevelTab::Environment);
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.level_tab(), Some(LevelTab::Environment));
    assert_eq!(app.frame.chain.current().unwrap().lens, "primary", "a tool is not a lens of the scenario tag");
    assert!(rect(&h, "level-light").is_some());
    shot(&mut h, &mut app, &dir, "0b-environment-tool");
    app.choose_level_tab(LevelTab::Outliner);
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.level_tab(), Some(LevelTab::Outliner));

    // With the user's wide World, the panel and its rail stay at 360 pt
    // and every tool is on the rail. The fixture has a typed flag
    // with no script name and two weapons named by the scenario.
    crate::app::bench_share::set_user(&mut app, Split::Wide);
    app.filter = "bomb spawn".into();
    h.frames(&mut app, 4).unwrap();
    let w = panel_w(&h);
    assert!((w - 360.0).abs() <= 2.0, "the divider choice holds: {w}");
    assert!(h.scene.items.iter().any(|i| i.label == "Bomb spawn###NetgameFlags-0"));
    app.filter = "blaster".into();
    h.frames(&mut app, 4).unwrap();
    assert!(h.scene.items.iter().any(|i| i.label == "nm###Weapons-0"));
    app.filter.clear();

    for job in jobs.into_iter().skip(1).chain([jobs[0]]) {
        let name = job.label();
        app.choose_level_tab(job);
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.level_tab(), Some(job));
        let body = match job {
            LevelTab::Outliner => "bench-scenario",
            LevelTab::Environment => "level-light",
            LevelTab::Lighting => "level-lighting",
            LevelTab::Geometry => "level-geometry",
            LevelTab::Encounters => "level-encounters",
            LevelTab::Firefight => "level-firefight",
            LevelTab::Siege => "level-siege",
            LevelTab::Playtest => "playtest",
            LevelTab::Scripts => "scripts",
            LevelTab::Cinematics => "##cine-document",
        };
        let pane = rect(&h, body).unwrap_or_else(|| panic!("missing tool body for {name}"));
        assert!(pane[2] > pane[0], "{name} has room to draw");
        match job {
            LevelTab::Scripts => {
                let source = rect(&h, "bench-script").expect("the source beside the definitions");
                assert!(rect(&h, "viewport").is_none(), "Scripts takes the whole workspace");
                assert!(pane[2] <= source[0] && source[2] - source[0] >= 520.0, "{pane:?} {source:?}");
            }
            LevelTab::Cinematics => {
                let region = |id: &str| h.scene.windows.iter()
                    .find(|w| w.name.contains(id)).unwrap_or_else(|| panic!("missing {id}")).rect;
                let stage = region("##cine-stage");
                let tracks = region("##cine-timeline");
                assert!(region("##cine-outline")[2] <= stage[0]);
                assert!(stage[2] <= region("##cine-inspector")[0]);
                assert!(stage[3] <= region("##cine-transport")[1]);
                assert!(stage[3] <= tracks[1] && (tracks[2] - pane[2]).abs() < 2.0);
            }
            _ => {
                let viewport = rect(&h, "viewport").unwrap_or_else(|| panic!("{name}: missing World"));
                assert!(viewport[2] <= pane[0], "{name} sits beside the map");
            }
        }
    }

    crate::app::bench_share::set_user(&mut app, Split::Half);
    h.frames(&mut app, 4).unwrap();
    assert!(jobs.iter().all(|job| Panel::of_tool(*job).region() == Region::Side));
    crate::app::bench_share::reset(&mut app);
    h.frames(&mut app, 4).unwrap();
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
        let view = rect(&h, "viewport").expect("the World");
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
        assert!(!labels(&h, "blockout-mode").is_empty(), "the tool strip has the mode");
        assert!(!labels(&h, "blockout-cut").is_empty(), "and the Cut tool");
        assert!(labels(&h, "blockout-strip").is_empty(), "no strip over the World");
        assert!(rect(&h, "bench-brush").is_none(), "nothing picked, no brush bench");
        assert!(rect(&h, "viewport").is_some(), "the World is still drawn");

        // The ramp picked: a hop to its node, whose bench holds its form,
        // material and size, and whose row the placement picker marks.
        app.blockout.selected = Some("ramp".into());
        shot(&mut h, &mut app, &dir, "0c-block-out-brush");
        assert_eq!(
            app.frame.chain.current().map(|l| l.address.clone()),
            Some(crate::app::blockout_bench::address("yard", "ramp")),
            "a picked brush is a hop to its node"
        );
        assert!(rect(&h, "bench-brush").is_some(), "the brush's bench");
        assert!(rect(&h, "bench-head").is_none(), "the brush has one inspector heading");
        let run = h.scene.find("###launch-level").unwrap().0;
        let more = h.scene.find("###toolbar-more").unwrap().0;
        let camera = h.scene.find("Camera###Camera mode").unwrap().0;
        let view = h.scene.find("View###viewport-overlays").unwrap().0;
        assert!(run[2] <= more[0] && more[2] <= camera[0] && camera[2] <= view[0]);
        assert!((run[1] - view[1]).abs() < 4.0, "the wide viewport uses one tool rail");
        for (id, name) in [("Camera mode", "Camera"), ("viewport-show", "Show"), ("viewport-overlays", "View")] {
            assert!(h.controls.iter().any(|c| c.kind == crate::ui::controls::Kind::Menu
                && c.label == format!("{name}###{id}")), "{name} uses the dropdown control");
        }
        for id in ["brush-form", "brush-material", "brush-size-0", "brush-size-2"] {
            assert!(!labels(&h, id).is_empty(), "the brush bench draws {id}: {:?}", labels(&h, "brush"));
        }
        h.step(&mut app, &Step::Click("###Camera mode".into(), Button::Left)).unwrap();
        // Outside Play the editor camera is the only camera: the list has
        // the framing commands and no mode segments (Play's Spartan and
        // Free cam, a stream's follow modes, are offered with a game).
        assert!(h.scene.find("###camera-mode-1").is_err(), "no follow modes with no game");
        assert!(h.scene.find("###camera-play-1").is_err(), "no Play modes outside Play");
        assert!(h.scene.find("###camera-frame-selection").is_ok());
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        assert!(h.scene.find("###camera-frame-selection").is_err(), "Escape closes Camera");
        h.step(&mut app, &Step::Click("###viewport-overlays".into(), Button::Left)).unwrap();
        assert!(app.layers.blockout_edges);
        for enabled in [false, true] {
            h.step(&mut app, &Step::Click("###blockout-edges".into(), Button::Left)).unwrap();
            assert_eq!(app.layers.blockout_edges, enabled);
        }
        assert!(!app.blockout.show_gauges);
        for enabled in [true, false] {
            h.step(&mut app, &Step::Click("###blockout-scale-guides".into(), Button::Left)).unwrap();
            assert_eq!(app.blockout.show_gauges, enabled);
        }
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        app.filter = "ramp".into();
        find_placements(&mut h, &mut app);
        assert!(!labels(&h, "brush-ramp").is_empty(), "the picker lists the ramp under Block-out");
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        assert_eq!(app.blockout.selected.as_deref(), Some("ramp"));
        app.filter.clear();
        assert!(rect(&h, "viewport").is_some(), "the World is still drawn");
        for id in ["brush-group", "brush-snap-face", "brush-snap-gauge"] {
            assert!(!labels(&h, id).is_empty(), "the brush bench draws {id}: {:?}", labels(&h, "brush"));
        }
        assert!(!labels(&h, "blockout-brush").is_empty(), "the tool strip has the brush tool's list");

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
            let (ids, _) = app.blockout.place(tool, from, to).unwrap_or_else(|e| panic!("{tool}: {e}"));
            let made = app.blockout.doc().and_then(|d| d.brush(&ids[0])).expect("the brush is in the document");
            assert_eq!(made.shape.name(), shape, "{tool}");
            assert_eq!(app.blockout.selected.as_deref(), Some(ids[0].as_str()));
            shot(&mut h, &mut app, &dir, &format!("0e-block-out-{tool}"));
            assert!(rect(&h, "bench-brush").is_some(), "{tool}: the new brush's bench");
            assert!(app.blockout.preview.built.is_some(), "{tool}: still builds: {:?}", app.blockout.preview.error);
        }
        // The placement picker lists all three pieces under their bridge group.
        app.filter = "bridge".into();
        find_placements(&mut h, &mut app);
        // A fold row's label is its title and key (`tree::Line::label`);
        // the count is the row's faint meta, not in the label.
        assert!(
            !labels(&h, "bridge-1###block-group-bridge-1").is_empty(),
            "the bridge is a group node in the picker: {:?}",
            labels(&h, "block-group-")
        );
        let members = app.blockout.doc().map_or(0, |d| d.brushes.iter().filter(|b| b.group.as_deref() == Some("bridge-1")).count());
        assert_eq!(members, 3, "the bridge's deck and two rails are its group");
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
        app.filter.clear();

        // Leaving the mode drops the pick and the bench goes back to the level.
        app.blockout_set_mode(false, None).expect("the mode turns off");
        shot(&mut h, &mut app, &dir, "0d-block-out-off");
        assert!(rect(&h, "bench-brush").is_none(), "leaving the mode leaves the brush's bench");
        assert!(rect(&h, "bench-scenario").is_some(), "the level's own lens is back");
    }

    // Placing, Here at 75 %: a placement picked in Here is a hop from the
    // scenario.
    crate::app::bench_share::set_user(&mut app, Split::Wide);
    let first = {
        let s = app.session.scenario().expect("the map's scenario");
        crate::app::places::places("example", s).into_iter().next().expect("a placement")
    };
    app.dispatch(Action::Select(Some((first.kind, first.index))));
    // The map stays full height until the placement picker opens: no
    // Scene panel (`###outliner`) under it. The Outliner tool's own panes
    // (`##outliner-properties`) sit in the side panel.
    app.filter = "blaster".into();
    h.frames(&mut app, 2).unwrap();
    assert!(rect(&h, "###outliner").is_none());
    find_placements(&mut h, &mut app);
    shot(&mut h, &mut app, &dir, "2-placing-here-75");
    // The picker's own tree (the popup over the side panel's). Only
    // unnamed placements of one tag fold (frame.md, "Folds"; 4c720d44c7):
    // the fixture's object names call both blasters "nm", so each keeps its
    // row, `{title}###{Kind}-{i}` (`tree::Line::label`).
    let picker: Vec<(&str, &str)> = h
        .scene
        .items
        .iter()
        .filter(|i| i.window.contains("viewport-placement-picker") && i.label.contains("Weapons"))
        .map(|i| (i.label.as_str(), i.window.as_str()))
        .collect();
    for row in ["nm###Weapons-0", "nm###Weapons-1"] {
        assert!(picker.iter().any(|(l, _)| *l == row), "the named blaster {row} keeps its row: {picker:?}");
    }
    assert!(!picker.iter().any(|(l, _)| l.contains("###fold-Weapons-")), "named blasters do not fold: {picker:?}");
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    app.filter.clear();
    let link = app.frame.chain.current().expect("the placement's link");
    assert_eq!(link.address, first.address());
    assert_eq!(app.frame.chain.cursor, Some(1), "after the scenario");
    let share = here_share(&h, "viewport", "side-head");
    assert!(share > 0.6, "Here at 75 %: World is wide, {share}");

    // A tag keeps the World beside it, at the form's 50 / 50 share, so an
    // edit is seen in the game as it is made. World beside off parks it.
    hop(&mut app, tag(b"weap", "objects\\test\\blaster"), "data", Scope::Level("example".into()));
    shot(&mut h, &mut app, &dir, "3-tag-data-here-20");
    // The type filter and the section fold share a caption but have
    // distinct names even without the surrounding panels.
    h.scene.find("Weapon section###card-fold").expect("the named section fold");
    for (label, name) in [("Weapon###sidebar-tags-type-weapon", "Weapon"), ("Weapon section###card-fold", "Weapon section")] {
        let toggle = h.controls.iter().find(|c| c.label == label).unwrap_or_else(|| panic!("missing {label}"));
        assert_eq!(toggle.kind, crate::ui::controls::Kind::Toggle);
        assert_eq!(toggle.shown, "Weapon");
        assert_eq!(toggle.field.as_deref().unwrap_or(&toggle.shown), name);
    }
    assert_eq!(app.frame.chain.links.len(), 3);
    assert!(rect(&h, "viewport").is_some(), "the tag keeps the World beside it");
    app.frame.world_beside = Some(false);
    h.frames(&mut app, 3).unwrap();
    assert!(rect(&h, "viewport").is_none(), "World beside off parks the World");
    app.frame.world_beside = None;
    h.frames(&mut app, 3).unwrap();
    // The Bench holds the tag's page alone: no Scenario tags column.
    assert!(rect(&h, "bench-map-tags").is_none(), "a tag page has no Scenario tags column");
    let (here, head) = (rect(&h, "viewport").unwrap(), rect(&h, "bench-head").unwrap());
    let bench = head[2] - head[0];
    let share = (here[2] - here[0]) / (here[2] - here[0] + bench);
    assert!((0.4..0.6).contains(&share), "a Form is 50 / 50: {share}");

    // Bitmap: an Editor, so the bench has the room: Here at 20 %, 288 pt
    // of this 1440 pt window, over the 260 pt floor (`bench_share::widths`
    // hides a narrower one).
    hop(&mut app, tag(b"bitm", "objects\\pixels"), "primary", Scope::Level("example".into()));
    shot(&mut h, &mut app, &dir, "4-bitmap");
    assert_eq!(app.frame.chain.links.len(), 4);
    let share = here_share(&h, "viewport", "bench-head");
    assert!(share < 0.3, "an Editor is 20 / 80: {share}");

    // Back along the chain: the weapon's bench again, nothing closed.
    app.frame.chain.back(None).unwrap();
    shot(&mut h, &mut app, &dir, "5-back-to-tag");
    assert_eq!(app.frame.chain.links.len(), 4);
    assert_eq!(app.frame.chain.cursor, Some(2));

    // The Tags home: every tag of every map in Here's place, the level
    // still open behind it; no drawer lists tags.
    let kept = app.frame.chain.cursor;
    app.show_library(Some(crate::app::frame::LibraryScope::Everything));
    shot(&mut h, &mut app, &dir, "6-tags-home");
    assert!(rect(&h, "tag-library").is_some());
    assert!(rect(&h, "drawer-library").is_none() && rect(&h, "drawer-map-tags").is_none());
    assert!(!h.studio.library.shown().is_empty(), "the Tags home lists the tree");
    assert_eq!(app.loaded_map(), Some("example"));
    let footer: Vec<_> = h.controls.iter()
        .filter(|d| d.window == "##drawer-row")
        .map(|d| crate::ui::controls::visible(&d.label).to_owned())
        .collect();
    assert!(
        footer.iter().all(|label| ["Console", "Problems", "Jobs", "Game sync", "Review"].iter().any(|tab| label.starts_with(tab))),
        "the footer is the console, problems, jobs, pending edits and review: {footer:?}"
    );
    app.frame.chain.restore(kept);

    // The Changes page: the [K] bench.
    app.frame.drawer = Some(Drawer::Patches);
    app.frame.chain.restore(None);
    hop(&mut app, Address::Other { kind: "pkg".into(), rest: "kit-test".into() }, "primary", Scope::Everywhere);
    shot(&mut h, &mut app, &dir, "7-packages");
    assert!(rect(&h, "bench-packages").is_some());
    // Its header is the page's one title, with its commands.
    assert!(h.scene.find("Import\u{2026}###changes-import").is_ok());
    assert!(h.scene.find("New package\u{2026}###changes-new").is_ok());

    // Game types are global: the bar's Modes menu opens their workspace
    // over whatever level is open (the menu also shows the floating
    // surfaces' padding, border and shadow), and no level tab edits them.
    let click = |target: &str| Step::Click(target.into(), Button::Left);
    h.step(&mut app, &click("##studio-bar>###bar-menu-modes")).unwrap();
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
    // An Engine page draws its own page, not the bench (9cb94ebf53).
    assert!(rect(&h, "page-body-session").is_some());

    // The Game sync drawer, at Here on the level: the edits waiting for the
    // game take it whole; the generation pane stands beside them only
    // while an image is picked.
    app.frame.chain.restore(None);
    app.frame.drawer = Some(Drawer::Patches);
    assert!(app.image_panel.slot.is_none());
    shot(&mut h, &mut app, &dir, "9-jobs-drawer");
    assert!(rect(&h, "drawer-generate").is_none());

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
    app.pairing.inspect.on = true;
    app.pairing.inspect.rail = vec![crate::app::places::game_address(0x0001_0007)];
    app.frame.chain.restore(None);
    hop(&mut app, face.address(), "primary", Scope::Everywhere);
    shot(&mut h, &mut app, &dir, "10-face-lens");
    assert!(rect(&h, "bench-face").is_some(), "the Face lens is the bench");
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
        (NetgameFlags, "flag", &["position-0", "facing-dial", "flag-type", "###team", "identifier-int", "props-group", "props-next-free"]),
        (StartingLocations, "spawn", &["position-0", "facing-dial", "###team"]),
        (Weapons, "weapon", &["position-0", "rotation-0", "palette index-palette", "scale-scale"]),
        (Scenery, "scenery", &["position-0", "rotation-0", "palette index-palette"]),
        (NetgameEquipment, "item", &["position-0", "orientation-0", "item-tag"]),
    ];
    for (kind, name, rows) in kinds {
        app.dispatch(Action::Select(Some((kind, 0))));
        shot(&mut h, &mut app, &dir, &format!("11-properties-{name}"));
        for id in ["props-frame", "props-copy", "props-previous"] {
            assert!(has(&h, id), "{name}: the header draws {id}");
        }
        for id in rows.iter().copied().chain(["props-ground", "props-face"]) {
            assert!(has(&h, id), "{name}: no {id} among {:?}", h.scene.items.iter().map(|i| &i.label).collect::<Vec<_>>());
        }
    }

    // Two weapons: the fields they share, Mixed where they differ, and no
    // previous or next of one kind.
    app.dispatch(Action::SelectMany(vec![(Weapons, 0), (Weapons, 1)]));
    shot(&mut h, &mut app, &dir, "11-properties-two-weapons");
    assert!(has(&h, "position-0") && has(&h, "props-copy"));
    assert!(!has(&h, "props-previous"), "a multi-selection has no previous");

    // A moved flag: its reset mark puts the map's value back, one click.
    app.dispatch(Action::Select(Some((NetgameFlags, 0))));
    let position = |app: &App| app.session.scenario().unwrap().get(NetgameFlags, 0, "position").unwrap();
    let shipped = position(&app);
    app.dispatch(Action::MovePlacement { block: NetgameFlags, index: 0, position: [9.0, 9.0, 9.0], ypr: None });
    shot(&mut h, &mut app, &dir, "11-properties-flag-moved");
    assert_ne!(position(&app), shipped);
    h.step(&mut app, &Step::Click("##position-reset".into(), Button::Left)).unwrap();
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

/// The Scenarios row of the bar's Maps menu opens the grouped picker, keyed by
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
    assert!(h.controls.iter().any(|d| d.label.ends_with("###level-tab-Outliner")));

    let opener = "##studio-bar>###bar-menu-maps";
    assert!(h.scene.find("##document-tabs>###document-Map").is_ok(), "the Scenario home is on the strip");
    let (button, _) = h.scene.find(opener).unwrap();

    // The grouped list opens below the bar.
    let row_ids = |h: &Headless| -> Vec<String> {
        let mut rows: Vec<_> = h.scene.items.iter().filter(|i| i.label.contains("###here-h")).collect();
        rows.sort_by(|a, b| a.rect[1].total_cmp(&b.rect[1]));
        rows.iter().map(|i| i.label.rsplit("###here-").next().unwrap().to_owned()).collect()
    };
    h.step(&mut app, &Step::Click(opener.into(), Button::Left)).unwrap();
    h.step(&mut app, &Step::Click("###bar-maps".into(), Button::Left)).unwrap();
    shot(&mut h, &mut app, &dir, "10-levels-picker");
    // The picker starts on the open level's game: Halo 2's tab, each group
    // in turn (Halo 1's maps are on the Halo 1 tab).
    let want = [
        "h2-01a_tutorial", "h2-03b_newmombasa", // Opened · Campaign, in play order
        "h2-beavercreek", "h2-zanzibar",        // Opened · Multiplayer
        "h2-mainmenu", "h2-shared", "h2-single_player_shared", // Opened · Shared / UI
    ];
    assert_eq!(row_ids(&h), want);
    // Every row has room, the picker fits the window, none is clipped.
    // ImGui names a popup's window by hash: it is the window the rows sit in.
    let rows_window = h.scene.items.iter().find(|i| i.label.contains("###here-h")).expect("a row").window.clone();
    let picker = h.scene.windows.iter().find(|w| w.name == rows_window).expect("the picker").clone();
    assert!(picker.rect[1] >= button[3], "the list opens under the control");
    assert!(picker.rect[3] <= 900.0 && picker.rect[2] - picker.rect[0] >= 400.0, "{:?}", picker.rect);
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
    let found = crate::ui::controls::check_id_conflicts(&std::mem::take(&mut h.id_conflicts));
    assert!(found.is_empty(), "{found:#?}");

    // Package: every row shows, none over another.
    // The first click outside the picker only closes it.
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

    // A click outside closes Package before the Maps picker can reopen.
    for _ in 0..3 {
        if !row_ids(&h).is_empty() {
            break;
        }
        h.step(&mut app, &Step::Click(opener.into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        let _ = h.step(&mut app, &Step::Click("###bar-maps".into(), Button::Left));
        h.step(&mut app, &Step::Wait(2)).unwrap();
    }
    assert_eq!(row_ids(&h), want, "the bar opens the same picker again");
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
    assert!(rect(&h, "viewport").is_none(), "the Repository has no World");
    let tree = rect(&h, "tag-library").expect("the tree");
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
    // The fields and references share a form beside the tree.
    let head = rect(&h, "bench-head").expect("the form's header");
    assert!(tree[2] <= head[0] + 1.0, "the tree is left of the fields: {tree:?} {head:?}");
    assert!(rect(&h, "bench-links").is_none());
    // Links is an aside part (tag-editing.md): beside the form where the page
    // has an aside, else behind its drawer button on the tab row. One
    // Links section with its chips, and the path row's copy button.
    if h.scene.find("tag-drawer-links").is_ok() {
        h.step(&mut app, &Step::Click("tag-drawer-links".into(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
    }
    h.scene.find("###tag-links-all").expect("the Links part is in the aside or the drawer");
    h.scene.find("In maps 1###tag-links-maps").expect("the link names its relationship to the map");
    h.scene.find("##tag-path-copy").expect("the path row has a copy button");
    assert!(h.scene.find("###tag-links-References").is_err(), "no References fold beside Links");
    drop(turn);
}

/// This scenario lists the map's tags by type. Filter, reveal a placement,
/// find uses and preview and keep tags beside the World.
#[test]
fn the_map_home_lists_the_maps_tags_by_type() {
    use scenario_edit::BlockKind;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("frame-shots-sidebar-tags");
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
    let rows = |h: &Headless| -> Vec<String> {
        h.scene
            .items
            .iter()
            .filter(|i| i.label.contains("###sidebar-tag-"))
            .map(|i| crate::ui::controls::visible(&i.label).to_owned())
            .collect()
    };

    // The scenario scope lives in the sidebar, separate from the Outliner.
    assert!(h.scene.find("###level-sidebar-0").is_err());
    app.show_library(Some(crate::app::frame::LibraryScope::Scenario));
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, &dir, "0g-map-tags-tool");
    assert!(rect(&h, "tag-library").is_some());
    assert!(h.scene.find("##sidebar-tags-filter").is_ok());
    assert!(h.scene.find("###sidebar-tags-type-weapon").is_ok(), "a chip for a type the map holds");
    assert!(h.scene.find("###sidebar-tags-type-vehicle").is_err(), "none for a type it lacks");

    // The search has the keyboard. Type into its live input buffer so
    // ImGui and the filters see the same words.
    h.step(&mut app, &Step::Type("test".into())).unwrap();
    assert_eq!(app.frame.map_tags.text, "test");
    h.frames(&mut app, 3).unwrap();
    let mut shown = rows(&h);
    shown.sort();
    assert_eq!(shown, ["blaster", "fixture", "kit"]);
    // A chip narrows to its type; All lists every type again.
    h.step(&mut app, &click("###sidebar-tags-type-weapon")).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert_eq!(rows(&h), ["blaster"]);
    h.step(&mut app, &click("###sidebar-tags-type-all")).unwrap();
    assert!(app.frame.map_tags.classes.is_empty());
    h.step(&mut app, &click("##sidebar-tags-filter-clear")).unwrap();

    // A placement selected in the view opens and marks its tag's group.
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    shot(&mut h, &mut app, &dir, "0h-map-tags-selected");
    assert!(rows(&h).iter().any(|r| r == "blaster"), "{:?}", rows(&h));

    // Find uses from the row's menu lists the referrers and outlines the
    // placements; Show all tags lists every tag again.
    let row = format!("###sidebar-tag-{:08x}", crate::app::tag_tests::weap_id().0);
    h.step(&mut app, &Step::Click(row.clone(), Button::Right)).unwrap();
    assert!(h.scene.find("Copy path").is_ok() && h.scene.find("Open in Tags").is_ok());
    h.step(&mut app, &click("Find uses")).unwrap();
    assert_eq!(app.frame.map_tags.uses_of, Some(crate::app::tag_tests::weap_id()));
    assert!(app.highlighted.contains(&(BlockKind::Weapons, 0)));
    h.frames(&mut app, 2).unwrap();
    assert!(!rows(&h).iter().any(|r| r == "blaster"), "the tag is not its own use");
    h.step(&mut app, &click("###sidebar-tags-all")).unwrap();
    assert_eq!(app.frame.map_tags.uses_of, None);
    app.dispatch(Action::Select(None));
    h.frames(&mut app, 3).unwrap();

    // A click previews the tag in the editor beside the World.
    h.step(&mut app, &click("##sidebar-tags-filter")).unwrap();
    h.step(&mut app, &Step::Type("blaster".into())).unwrap();
    h.frames(&mut app, 2).unwrap();
    h.step(&mut app, &click(&row)).unwrap();
    h.frames(&mut app, 3).unwrap();
    let weap = crate::app::Doc::Tag(crate::app::tag_tests::weap_id());
    assert_eq!(app.front_doc(), Some(weap));
    assert!(app.tabs().iter().any(|t| t.doc == weap && t.preview));
    assert_eq!(app.tags.selected, Some(crate::app::tag_tests::weap_id()));
    assert!(rect(&h, "viewport").is_some() && rect(&h, "bench-head").is_some());
    assert!(h.scene.find("win:##map-tags-form").is_err(), "only one editor");
    shot(&mut h, &mut app, &dir, "0i-level-tag-edit");

    // Open in a tab keeps the same preview and its package chip.
    h.step(&mut app, &Step::Click(row.clone(), Button::Right)).unwrap();
    h.step(&mut app, &click("Open in a tab")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.front_doc(), Some(weap));
    assert!(app.tabs().iter().any(|t| t.doc == weap && !t.preview), "the tab is kept");
    let link = app.frame.chain.current().expect("the tag's link");
    assert!(matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"weap"), "{}", link.address);
    assert!(rect(&h, "bench-map-tags").is_none(), "a tag page has no Scenario tags column");
    let (_, words) = h.studio.tags.drawn.chip.clone().expect("the write chip says where edits go");
    assert_eq!(words, "Package: Unsorted · example only", "the chip names the package and this map");
    shot(&mut h, &mut app, &dir, "0j-level-tag-tab");

    // The next preview leaves the kept tag in the strip.
    app.open_page("world").unwrap();
    h.frames(&mut app, 3).unwrap();
    h.step(&mut app, &click("##sidebar-tags-filter-clear")).unwrap();
    h.step(&mut app, &click("##sidebar-tags-filter")).unwrap();
    h.step(&mut app, &Step::Type("kit".into())).unwrap();
    h.frames(&mut app, 3).unwrap();
    let kit = crate::app::shell_tests::kit_id();
    h.step(&mut app, &click(&format!("###sidebar-tag-{:08x}", kit.0))).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.tags.selected, Some(kit));
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(kit)));
    assert!(app.tabs().iter().any(|t| t.doc == crate::app::Doc::Tag(kit) && t.preview));
    assert!(app.tabs().iter().any(|t| t.doc == weap && !t.preview));
    shot(&mut h, &mut app, &dir, "0k-level-tag-edit-replaced");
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
    assert!(rect(&h, "viewport").is_some(), "the World draws the level");

    app.dispatch(Action::SelectMap("beta".into()));
    assert!(app.loading().is_some(), "beta's open is in flight");
    h.frames(&mut app, 3).unwrap();
    assert!(rect(&h, "viewport").is_some(), "the World draws while beta loads");
    app.wait_loads();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.loaded_map(), Some("beta"));
    drop(turn);
}

/// [`crate::theme::settle_cursor`] ends a window whose last call set the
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
                    let set = crate::theme::cursor_set_last(ui);
                    crate::theme::settle_cursor(ui);
                    seen.push((set, crate::theme::cursor_set_last(ui)));
                    let before = ui.cursor_pos();
                    crate::theme::settle_cursor(ui);
                    assert_eq!(ui.cursor_pos(), before, "after an item it adds nothing");
                });
        })
        .unwrap();
    }
    assert_eq!(seen, [(true, false), (true, false)]);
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

/// Films & Screenshots (docs/apps/studio/films.md): the browser, the film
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
    app.films.selected = Some(film.clone());
    shot(&mut h, &mut app, &dir, "films-1-browser");
    assert!(rect(&h, "bench-films").is_some(), "the browser is the bench");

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

// ---- The VR workspace (game-view.md, "Enable VR") ----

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

/// The VR workspace at 1600x1000: no game, then a paired game with the
/// headset on USB, one shot per view and per inspector tab, the test pose
/// open, and the status pill's and Rec's lists. The eyes come through the
/// real `vr.capture` path; the body and wide pictures are invented frames.
#[test]
fn the_vr_workspace_shots() {
    use std::sync::{Arc, Mutex};

    use crate::play::vr_bench::{Class, Hold, Pair, Slot, Weapon};
    use crate::ui::vr_shots::{Tab, View, open_test_pose, show};
    use agent::Access;
    use agent_proto_vr::method;
    use serde_json::json;

    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1600.0, 1000.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("vr-shots");
    super::tests::browser_tree(&t.0.join("data"));
    let (mut app, _, _) =
        crate::app::tag_tests::opened_with_registry(&t.0, crate::app::tag_tests::map(), crate::app::shell_tests::registry());
    app.start_index();
    app.wait_index();
    h.frames(&mut app, 4).unwrap();
    // Game → VR's bench, opened as the Engine shot opens its own.
    let open_vr = |app: &mut App| {
        app.frame.drawer = None;
        app.frame.chain.restore(None);
        hop(app, Address::Other { kind: "game".into(), rest: "vr".into() }, "primary", Scope::Everywhere);
    };
    open_vr(&mut app);

    show(View::Headset, Tab::Performance);
    shot(&mut h, &mut app, &dir, "vr-0-no-game");
    let on_vr = |h: &Headless| h.scene.find("###vr-status").is_ok() && h.scene.find("###vr-test-scene").is_ok();
    assert!(h.scene.find("###start-vr-test").is_ok(), "the idle canvas offers a VR test");
    assert!(on_vr(&h), "the VR workspace is the bench: {:?}", h.scene.windows.iter().map(|w| &w.name).collect::<Vec<_>>());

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
    open_vr(&mut app);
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
        })
    };

    // Headset: the workspace turns the eye stream on; the left eye at the
    // lens's centre, with Performance.
    h.frames(&mut app, 4).unwrap();
    fake::until(&mut h.studio.play.play, &mut app, "the eyes", |p, _| p.vr.shot.is_some());
    shot(&mut h, &mut app, &dir, "vr-1-headset-performance");
    assert!(on_vr(&h), "still on the VR workspace after pairing");
    assert!(h.scene.find("###start-vr-test").is_err(), "a paired game keeps its own scene");
    show(View::LeftEye, Tab::Hold);
    shot(&mut h, &mut app, &dir, "vr-2-left-eye-hold");
    app.pairing.picture = Some(still(&body));
    show(View::Body, Tab::Body);
    shot(&mut h, &mut app, &dir, "vr-3-body-body");
    app.pairing.picture = Some(still(&wide));
    h.studio.play.play.editor.keys.listening = Some(crate::play::vr_keys::SLOTS[1].id.to_owned());
    show(View::Wide, Tab::Controls);
    shot(&mut h, &mut app, &dir, "vr-4-wide-controls");
    h.studio.play.play.editor.keys.listening = None;
    show(View::Headset, Tab::Settings);
    shot(&mut h, &mut app, &dir, "vr-5-headset-settings");
    open_test_pose(true);
    show(View::Headset, Tab::Performance);
    shot(&mut h, &mut app, &dir, "vr-6-test-pose");
    open_test_pose(false);
    h.step(&mut app, &Step::Click("###vr-status".into(), Button::Left)).unwrap();
    shot(&mut h, &mut app, &dir, "vr-7-connection");
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    h.step(&mut app, &Step::Click("###vr-rec".into(), Button::Left)).unwrap();
    shot(&mut h, &mut app, &dir, "vr-8-rec");
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();

    drop(game);
    drop(turn);
}

/// The command bar's preview pane and its actions, by kind
/// (frame.md, "Command bar"): a bitmap's picture, a weapon's facts, a
/// voice, a command; each with its action row.
#[test]
fn the_command_bar_previews_the_selected_row_with_its_actions() {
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
        // Past the 0.15 s the selection holds before its preview is read,
        // and the frame of "Loading" before the read.
        h.frames(app, 30).unwrap();
    };

    // A bitmap: the picture, then the actions of a tag.
    open(&mut h, &mut app, "#pixels");
    shot(&mut h, &mut app, &dir, "palette-1-bitmap");
    for id in ["palette-open", "palette-beside", "palette-reveal", "palette-copy"] {
        h.scene.find(&format!("###{id}")).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    h.step(&mut app, &click("###palette-copy")).unwrap();
    h.frames(&mut app, 2).unwrap();
    assert!(h.scene.find("win:###palette").is_ok(), "Copy path keeps the bar open");
    // Reveal in Tags closes the bar and shows the tag in the Tags home.
    h.step(&mut app, &click("###palette-reveal")).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(h.scene.find("win:###palette").is_err());
    shot(&mut h, &mut app, &dir, "palette-2-revealed-in-tags");

    // A weapon tag: no picture, its facts and users.
    open(&mut h, &mut app, "#blaster");
    shot(&mut h, &mut app, &dir, "palette-3-weapon");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();

    // A voice with no dataset: its state, and Set up voice.
    open(&mut h, &mut app, "guilty");
    shot(&mut h, &mut app, &dir, "palette-4-voice");
    h.scene.find("###palette-open").unwrap();
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();

    // A command: its description, and Run.
    open(&mut h, &mut app, ">redo");
    shot(&mut h, &mut app, &dir, "palette-5-command");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    drop(turn);
}

/// A fake Rush for the one bar's shots: Claude signed in or not, a
/// session it starts and lists, a transcript that grows with each send,
/// and sends that go through, hold until released, or fail.
mod fake_rush {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::{Value, json};

    use crate::app::rush_run::{Invocation, Runner};

    pub const OK: u8 = 0;
    pub const HOLD: u8 = 1;
    pub const FAIL: u8 = 2;

    #[derive(Clone)]
    pub struct Fake {
        pub signed: Arc<AtomicU8>,
        pub send: Arc<AtomicU8>,
        session: Arc<Mutex<Option<String>>>,
        entries: Arc<Mutex<Vec<Value>>>,
        cwd: String,
    }

    /// The agent's answer to `message`, as a short transcript would read.
    fn reply(message: &str) -> Vec<Value> {
        vec![
            json!({"who": "tool", "tool": "studio", "text": "encounters.list {\"squad\": \"bridge_grunts\"}"}),
            json!({"who": "tool", "tool": "studio", "text": "encounters.edit set aggression 0.4 -> 0.8"}),
            json!({"who": "agent", "text": format!(
                "Done for \u{201c}{}\u{201d}: I staged the change and put it up as review 12. Accept it in the Review panel when it looks right.",
                message.chars().take(60).collect::<String>()
            )}),
        ]
    }

    impl Fake {
        pub fn new(cwd: &std::path::Path, signed: bool) -> Self {
            Self {
                signed: Arc::new(AtomicU8::new(signed as u8)),
                send: Arc::new(AtomicU8::new(OK)),
                session: Arc::default(),
                entries: Arc::default(),
                cwd: cwd.display().to_string(),
            }
        }

        pub fn runner(&self) -> Runner {
            let me = self.clone();
            Arc::new(move |inv: &Invocation| {
                let a: Vec<&str> = inv.args.iter().map(String::as_str).collect();
                Ok(match a.as_slice() {
                    ["--version"] => (true, "rush 0.1.0-beta.41 (57b303767b01)".into()),
                    ["spawn", "claude", ..] => (true, format!("{{\"loggedIn\": {}}}", me.signed.load(Ordering::SeqCst) == 1)),
                    ["spawn", "codex", ..] => (false, "Not logged in".into()),
                    ["session", "info", ..] => (false, String::new()),
                    ["session", "start", rest @ ..] => {
                        let id = rest.windows(2).find(|w| w[0] == "--session-id").map(|w| w[1].to_owned());
                        *me.session.lock().unwrap() = id;
                        (true, "{}".into())
                    }
                    ["session", "list", ..] => {
                        let rows: Vec<Value> = me.session.lock().unwrap().iter().map(|id| json!({
                            "id": crate::app::chat_session::short_id(id), "sessionId": id,
                            "meta": {"studio": "chat"}, "cwd": me.cwd, "kind": "claude", "name": "Studio",
                            "state": "idle", "updatedAt": "2026-12-15T10:42:00Z",
                        })).collect();
                        (true, json!(rows).to_string())
                    }
                    ["session", "read", ..] => (true, json!({"agent": "claude", "entries": *me.entries.lock().unwrap()}).to_string()),
                    ["session", "send", ..] => {
                        while me.send.load(Ordering::SeqCst) == HOLD {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        if me.send.load(Ordering::SeqCst) == FAIL {
                            return Ok((false, "rush: session 0f1e2d3c is not running (exit 1)".into()));
                        }
                        let message = inv.input.clone().unwrap_or_default();
                        let mut entries = me.entries.lock().unwrap();
                        entries.push(json!({"who": "you", "text": message}));
                        entries.extend(reply(&message));
                        (true, String::new())
                    }
                    _ => (true, String::new()),
                })
            })
        }
    }
}

/// The one bar (docs/apps/studio/studio-chat.md, "One bar"): the command
/// bar with a command that matches, with a sentence nothing matches (the
/// Ask row first), while it sends, and the Agent panel with the reply and
/// the bar as its input; at 1440 by 900, 900 and 720 wide; signed out, a
/// failed send and a long message. Rush is a fake: nothing reaches a real
/// session. The PNGs go to `<temp>/studio-one-bar-shots/`.
#[test]
fn the_one_bar_sends_what_matches_nothing_to_the_agent() {
    use crate::app::chat_session::SendState;
    use dear_imgui_rs::Key;
    use fake_rush::{FAIL, Fake, HOLD, OK};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = std::env::temp_dir().join("studio-one-bar-shots");
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("one-bar-shots");
    super::tests::browser_tree(&t.0.join("data"));
    let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
        &t.0,
        crate::app::tag_tests::map(),
        crate::app::shell_tests::registry(),
    );
    app.start_index();
    app.wait_index();
    let rush = PathBuf::from("/opt/homebrew/bin/rush");
    let fake = Fake::new(&app.chat_cwd(), true);
    h.studio.fake_chat(fake.runner(), rush.clone());

    let open = |h: &mut Headless, app: &mut App, query: &str| {
        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(app, &Step::Key(Key::K, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(app, 2).unwrap();
        h.step(app, &Step::Type(query.into())).unwrap();
        h.frames(app, 30).unwrap();
    };
    // Frames in real time until `done`, the fake's threads answering.
    let until = |h: &mut Headless, app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(app) {
            assert!(Instant::now() < deadline, "{what}");
            h.frames(app, 1).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let settle = |h: &mut Headless, app: &mut App| {
        for _ in 0..40 {
            h.frames(app, 1).unwrap();
            std::thread::sleep(Duration::from_millis(15));
        }
    };
    let bar_open = |h: &Headless| h.scene.find("win:###palette").is_ok();
    let has = |h: &Headless, label: &str| h.scene.items.iter().any(|i| i.label.contains(label));
    let state = |app: &App| app.chat_sent.as_ref().map(|s| s.state.clone());

    // No session yet: the Agent panel's start, with the bar as its input.
    h.studio.open_chat();
    settle(&mut h, &mut app);
    shot(&mut h, &mut app, &dir, "00-no-session-panel-1440");
    assert!(has(&h, "Ask in the command bar###agent-bar"), "the start view has the bar's button");
    assert!(!has(&h, "##agent-draft"), "no text box of its own");

    let sentence = "make the grunts on the bridge more aggressive";
    for (size, tag) in [([1440.0, 900.0], "1440"), ([900.0, 700.0], "900")] {
        h.resize(size);
        // A command that matches: it runs on Enter, the Ask row under it.
        open(&mut h, &mut app, "scene outliner");
        shot(&mut h, &mut app, &dir, &format!("01-command-match-{tag}"));
        assert!(has(&h, "##palette-ask-"), "the Ask row is offered");
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        // A sentence nothing matches: the Ask row first.
        open(&mut h, &mut app, sentence);
        shot(&mut h, &mut app, &dir, &format!("02-no-match-{tag}"));
        // Enter sends; the bar says so while Rush has it.
        fake.send.store(HOLD, Ordering::SeqCst);
        h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
        until(&mut h, &mut app, "the send starts", &|a| state(a) == Some(SendState::Sending));
        h.frames(&mut app, 3).unwrap();
        shot(&mut h, &mut app, &dir, &format!("03-sending-{tag}"));
        assert!(bar_open(&h), "the bar stays while it sends");
        // Rush takes it: the bar closes on the Agent panel and its reply.
        fake.send.store(OK, Ordering::SeqCst);
        until(&mut h, &mut app, "the send ends", &|a| state(a) == Some(SendState::Sent));
        settle(&mut h, &mut app);
        assert!(!bar_open(&h), "the bar closes once Rush has it");
        shot(&mut h, &mut app, &dir, &format!("04-agent-reply-{tag}"));
        assert!(has(&h, "##agent-bar") && !has(&h, "##agent-draft"));
    }

    // A long message, at 900: the row cuts it, the preview and card wrap it.
    let long = "Go through every squad on the bridge and in the hangar, make the grunts more aggressive and the elites \
        more careful, give the jackals on the upper walkway beam rifles, move the second wave's spawn behind the crates so \
        they do not drop in front of the player, and then check the encounter and put the whole change up for review \
        with one line per squad saying what changed and why";
    open(&mut h, &mut app, long);
    shot(&mut h, &mut app, &dir, "05-long-text-bar-900");
    fake.send.store(HOLD, Ordering::SeqCst);
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    until(&mut h, &mut app, "the long send starts", &|a| state(a) == Some(SendState::Sending));
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, &dir, "06-long-text-sending-900");
    fake.send.store(OK, Ordering::SeqCst);
    until(&mut h, &mut app, "the long send ends", &|a| state(a) == Some(SendState::Sent));
    settle(&mut h, &mut app);
    shot(&mut h, &mut app, &dir, "07-long-text-reply-900");

    // A send Rush refuses: the card says so and keeps the message.
    fake.send.store(FAIL, Ordering::SeqCst);
    open(&mut h, &mut app, "rename the blaster to plasma rifle");
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    until(&mut h, &mut app, "the send fails", &|a| matches!(state(a), Some(SendState::Failed(_))));
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, &dir, "08-send-failed-900");
    assert!(bar_open(&h), "a failed send stays on screen");
    assert!(app.has_chat_messages(), "and the message is kept");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    settle(&mut h, &mut app);
    shot(&mut h, &mut app, &dir, "09-send-failed-panel-900");
    // The panel's Try again sends the kept message.
    fake.send.store(OK, Ordering::SeqCst);
    let again = h.scene.items.iter().find(|i| i.label.starts_with("Try again")).expect("Try again").label.clone();
    h.step(&mut app, &Step::Click(again, Button::Left)).unwrap();
    until(&mut h, &mut app, "the kept message goes", &|a| state(a) == Some(SendState::Sent));
    settle(&mut h, &mut app);

    // Narrow: 720 wide.
    h.resize([720.0, 640.0]);
    open(&mut h, &mut app, "why is the warthog so slow on this map");
    shot(&mut h, &mut app, &dir, "10-narrow-no-match-720");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    settle(&mut h, &mut app);
    shot(&mut h, &mut app, &dir, "11-narrow-panel-720");

    // Signed out, with no session: the panel's card, then the bar warns
    // and its send waits for the sign-in.
    h.resize([1440.0, 900.0]);
    while app.next_chat_message().is_some() {}
    app.set_chat_session(None);
    app.chat_sent = None;
    let out = Fake::new(&app.chat_cwd(), false);
    h.studio.fake_chat(out.runner(), rush);
    h.studio.open_chat();
        settle(&mut h, &mut app);
    shot(&mut h, &mut app, &dir, "12-signed-out-no-session-panel-1440");
    open(&mut h, &mut app, sentence);
    shot(&mut h, &mut app, &dir, "13-signed-out-bar-1440");
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    until(&mut h, &mut app, "the sign-in card after a send", &|a| a.chat_link == crate::app::chat_session::ChatLink::SignedOut);
    h.frames(&mut app, 3).unwrap();
    shot(&mut h, &mut app, &dir, "14-signed-out-waiting-1440");
    assert!(bar_open(&h) && app.has_chat_messages(), "it waits for the sign-in");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    settle(&mut h, &mut app);
    shot(&mut h, &mut app, &dir, "15-signed-out-panel-1440");
    // Now the bar knows: its Ask row says the message waits for a sign-in.
    open(&mut h, &mut app, "and add a second wave");
    shot(&mut h, &mut app, &dir, "16-signed-out-bar-known-1440");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    // A message some API methods hold every word of: they wait behind
    // one "Show N API methods" row under the Ask row.
    open(&mut h, &mut app, "open the map");
    shot(&mut h, &mut app, &dir, "17-ask-first-methods-hidden-1440");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    drop(turn);
}
