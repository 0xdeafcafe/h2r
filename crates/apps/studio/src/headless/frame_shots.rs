//! The frame's screens (docs/apps/studio/frame.md, "The window"), drawn
//! headless over an invented tree and map, one PNG each, in
//! `<temp>/studio-frame-shots/`. Each screen is also checked for its shape:
//! the global bar and chain rows, Here and the Bench either side of the one
//! divider at the share asked, and the drawer's row at the foot.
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
    // Every screen has the two bar rows and the drawer's row.
    for id in ["studio-bar", "studio-chain", "drawer-row"] {
        assert!(rect(h, id).is_some(), "{name}: no {id}");
    }
    // Every control is one of the kinds and looks like it ("Controls").
    let mut found = crate::ui::controls::check(&h.scene.items, &h.controls);
    found.extend(crate::ui::controls::check_chips(&h.chips));
    // No text of the World's overlay over another, or off its picture, and
    // no empty kind listed while Show empty kinds is off.
    found.extend(crate::ui::controls::check_overlay(&h.overlay, rect(h, "viewport")));
    found.extend(crate::ui::controls::check_empty_kinds(&h.scene.items, h.studio.outline_empty));
    assert!(found.is_empty(), "{name}: {found:#?}");
}

#[test]
fn the_frame_screens_render_with_one_shape() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("frame-shots");

    // First start: no store, no source.
    let mut app = App::new();
    app.set_data_root(t.0.join("empty"));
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
    // Opened, the World is framed on the level (`Session::frame_all`: the
    // angled view from above), not left on the default camera.
    assert_eq!(app.session.camera().pitch, 0.85, "opening a level frames all of it");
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

    // Block-out mode (blockout.md, "The block-out tools"): the courtyard's
    // brushes over the grid, with the gauges stood at the origin and the
    // Draft built (drawn by the viewport's renderer). Nothing is picked: the
    // Outline has its Block-out kind and the Bench stays on the level.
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
        // material and size, and whose row the Outline marks.
        app.blockout.selected = Some("ramp".into());
        shot(&mut h, &mut app, &dir, "0c-block-out-brush");
        assert_eq!(
            app.frame.chain.current().map(|l| l.address.clone()),
            Some(crate::app::blockout_bench::address("yard", "ramp")),
            "a picked brush is a hop to its node"
        );
        assert!(rect(&h, "bench-brush").is_some(), "the brush's bench");
        for id in ["brush-form", "brush-material", "brush-size-0", "brush-size-2"] {
            assert!(!labels(&h, id).is_empty(), "the brush bench draws {id}: {:?}", labels(&h, "brush"));
        }
        assert!(!labels(&h, "brush-ramp").is_empty(), "the Outline lists the ramp under Block-out");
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
            let (ids, _) = app.blockout_place(tool, from, to).unwrap_or_else(|e| panic!("{tool}: {e}"));
            let made = app.blockout.doc().and_then(|d| d.brush(&ids[0])).expect("the brush is in the document");
            assert_eq!(made.shape.name(), shape, "{tool}");
            assert_eq!(app.blockout.selected.as_deref(), Some(ids[0].as_str()));
            shot(&mut h, &mut app, &dir, &format!("0e-block-out-{tool}"));
            assert!(rect(&h, "bench-brush").is_some(), "{tool}: the new brush's bench");
            assert!(app.blockout.preview.built.is_some(), "{tool}: still builds: {:?}", app.blockout.preview.error);
        }
        // The bridge is a group of three: the Outline has its node and the bench its name.
        assert!(!labels(&h, "bridge-1  (3)").is_empty(), "the bridge is a group node in the Outline");

        // Real graphics (blockout.md, "Base textures", "Lighting"): the
        // starter materials on the level's roles, each shader a picture of the
        // test's own making (no disc here), lit by Quick with the sun's shadows.
        // The Draft stood until this was ready.
        {
            use crate::viewport::blockout_textured::{Looks, tests::fixture_resolution};
            let mut doc = app.blockout.doc().cloned().expect("the document");
            for (role, m) in [("floor", "starter/human_floor"), ("wall", "starter/human_wall"), ("trim", "starter/human_trim")] {
                doc.materials.insert(role.to_owned(), m.to_owned());
            }
            app.blockout_edit(|_| Ok((doc.clone(), "starter materials".to_owned(), ()))).expect("the materials are set");
            app.blockout.selected = None;
            assert!(app.blockout.preview.built.is_some(), "still builds: {:?}", app.blockout.preview.error);
            shot(&mut h, &mut app, &dir, "0f-block-out-textured");
            let built = app.blockout.preview.built.clone().expect("built");
            let rev = app.blockout.preview_rev();
            h.studio.viewport.blockout_textured.start(rev, built.clone(), Looks::Made(fixture_resolution(&built)));
            h.studio.viewport.blockout_textured.wait();
            shot(&mut h, &mut app, &dir, "0f-block-out-textured");
            let shown = h.studio.viewport.blockout_textured.shown.clone().expect("the textured preview was drawn");
            assert_eq!(shown.textured, shown.shaders, "{shown:?}");
            // Floor and wall faces only: the courtyard has no trim.
            assert!(shown.shaders >= 2, "{shown:?}");
            assert!(shown.quick.is_some(), "Quick light: {:?}", shown.quick_error);
            let rendered = h.viewport(&mut app, 2).expect("the World");
            let mean = ViewportShot::mean(&rendered.rendered);
            assert!(mean.iter().any(|&c| c > 20.0), "the World is lit: {mean:?}");
        }

        // Leaving the mode drops the pick and the bench goes back to the level.
        app.blockout_set_mode(false, None).expect("the mode turns off");
        shot(&mut h, &mut app, &dir, "0d-block-out-off");
        assert!(rect(&h, "bench-brush").is_none(), "leaving the mode leaves the brush's bench");
        assert!(rect(&h, "bench-scenario").is_some(), "the level's own lens is back");
    }

    // Placing, Here at 75 %: a placement picked in Here is a hop from the
    // scenario.
    app.frame.split = Split::Wide;
    let first = {
        let s = app.session.scenario().expect("the map's scenario");
        crate::app::places::places("example", s).into_iter().next().expect("a placement")
    };
    app.dispatch(Action::Select(Some((first.kind, first.index))));
    // The Outline searched for the weapon: one tag placed twice is one
    // row, "blaster ×2", and no row repeats its block's type as a chip.
    app.filter = "blaster".into();
    shot(&mut h, &mut app, &dir, "2-placing-here-75");
    assert!(
        h.scene.items.iter().any(|i| i.label.contains("blaster \u{d7}2")),
        "the two blasters fold: {:?}",
        h.scene.items.iter().filter(|i| i.window.contains("outliner")).map(|i| &i.label).collect::<Vec<_>>()
    );
    app.filter.clear();
    let link = app.frame.chain.current().expect("the placement's link");
    assert_eq!(link.address, first.address());
    assert_eq!(app.frame.chain.cursor, Some(1), "after the scenario");
    let share = here_share(&h, "viewport", "bench-head");
    assert!(share > 0.6, "Here at 75 %: World is wide, {share}");

    // Tag data, Here at 20 %: a hop from the placement to the weapon.
    app.frame.split = Split::Narrow;
    hop(&mut app, tag(b"weap", "objects\\test\\blaster"), "primary", Scope::Level("example".into()));
    shot(&mut h, &mut app, &dir, "3-tag-data-here-20");
    assert_eq!(app.frame.chain.links.len(), 3);
    let share = here_share(&h, "viewport", "bench-head");
    assert!(share < 0.3, "Here at 20 %: {share}");

    // Bitmap: a texture of the tree, reached from the weapon.
    app.frame.split = Split::Half;
    hop(&mut app, tag(b"bitm", "objects\\pixels"), "primary", Scope::Level("example".into()));
    shot(&mut h, &mut app, &dir, "4-bitmap");
    assert_eq!(app.frame.chain.links.len(), 4);

    // Back along the chain: the weapon's bench again, nothing closed.
    app.frame.chain.back(None).unwrap();
    shot(&mut h, &mut app, &dir, "5-back-to-tag");
    assert_eq!(app.frame.chain.links.len(), 4);
    assert_eq!(app.frame.chain.cursor, Some(2));

    // Library in the drawer.
    app.frame.drawer = Some(Drawer::Library);
    shot(&mut h, &mut app, &dir, "6-library-drawer");
    assert!(rect(&h, "drawer-library").is_some());
    assert!(!h.studio.library.shown().is_empty(), "the Library lists the tree");

    // Packages: the [K] bench.
    app.frame.drawer = Some(Drawer::Patches);
    app.frame.chain.restore(None);
    hop(&mut app, Address::Other { kind: "pkg".into(), rest: "kit-test".into() }, "primary", Scope::Everywhere);
    shot(&mut h, &mut app, &dir, "7-packages");
    assert!(rect(&h, "bench-packages").is_some());

    // The game: a paired game, the Engine bench.
    let game = fake::Game::start("frame-shots", "example", SessionKind::Local);
    fake::pair_for_view(&mut h.studio.play.play, &mut app, &game);
    app.frame.drawer = Some(Drawer::Console);
    app.frame.chain.restore(None);
    hop(&mut app, Address::Other { kind: "game".into(), rest: "session".into() }, "primary", Scope::Everywhere);
    shot(&mut h, &mut app, &dir, "8-engine");
    assert!(rect(&h, "bench").is_some());

    // Generate in the drawer, at Here on the level.
    app.frame.chain.restore(None);
    app.frame.drawer = Some(Drawer::Generate);
    shot(&mut h, &mut app, &dir, "9-generate-drawer");
    assert!(rect(&h, "drawer-generate").is_some());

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

/// On the owner's disc: the courtyard in each set's own shaders, drawn
/// through the viewport as the window draws it (the document's base, else
/// the map its set was picked from), one PNG per set,
/// `0f-block-out-textured-<set>.png`. Run with
/// `cargo xtask test -p studio -- --ignored disc_the_block_out`.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_the_block_out_draws_with_each_sets_real_shaders() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else {
        return;
    };
    let dir = out_dir();
    let _ = std::fs::create_dir_all(&dir);
    let t = crate::app::shell_tests::Temp::new("frame-shots-disc");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let iso = std::env::var_os("H2_DISC").map_or_else(|| root.join("disc/halo2.iso"), PathBuf::from);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(iso));
    for set in ["human", "covenant", "forerunner"] {
        let mut doc = starter_map::Template::named("courtyard")
            .expect("the courtyard template")
            .structure
            .expect("a structure");
        for role in ["floor", "wall", "trim"] {
            doc.materials.insert(role.to_owned(), format!("starter/{set}_{role}"));
        }
        app.blockout.open_in_memory("yard", doc, Some(example_gauges()));
        *app.session.camera_mut() = scenario_edit::geometry::Camera {
            target: [0.0, 0.0, 0.0],
            distance: 26.0,
            ..Default::default()
        };
        h.screenshot(&mut app, 3, &dir.join(format!("0f-block-out-draft-{set}.png"))).unwrap();
        h.studio.viewport.blockout_textured.wait();
        h.screenshot(&mut app, 3, &dir.join(format!("0f-block-out-textured-{set}.png"))).unwrap();
        let shown = h.studio.viewport.blockout_textured.shown.clone().expect("the textured preview was drawn");
        assert_eq!(shown.missing, Vec::<String>::new(), "{set}: {shown:?}");
        assert!(shown.shaders >= 3 && shown.textured == shown.shaders, "{set}: {shown:?}");
        assert!(shown.quick.is_some(), "{set}: {:?}", shown.quick_error);
    }
    drop(turn);
}
