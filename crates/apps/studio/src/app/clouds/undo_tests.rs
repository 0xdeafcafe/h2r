//! Undo of the clouds and the world of an open map that holds their tag, on
//! the invented map (docs/apps/studio/environment-state.md, "Undo").

use scenario_edit::{BlockKind, Command, Value, fixture};
use sky_light::world::{self, WorldKind};

use super::*;
use crate::app::Action;
use crate::app::environment_undo::note_dial;
use crate::app::shell_tests::Temp;
use crate::app::world_tag;
use crate::app::world_tool::WorldTool;

/// The invented map open, with its last tag one of `group` that is `root`,
/// and a sky package that gives it none.
fn opened(t: &Temp, group: [u8; 4], root: &[u8]) -> App {
    let mut bytes = fixture::fixture();
    let (mut classes, mut payloads) = (fixture::CLASSES, fixture::PAYLOADS);
    classes[3] = group;
    payloads[3].1 = root.len();
    fixture::tag_index(&mut bytes, &classes, &payloads);
    bytes[fixture::META_FILE + payloads[3].0..][..root.len()].copy_from_slice(root);
    let map = t.0.join("example.map");
    std::fs::write(&map, bytes).unwrap();
    let sky = t.0.join("sky");
    std::fs::create_dir_all(sky.join("tags")).unwrap();
    std::fs::write(sky.join("package.toml"), "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n").unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.pairing.engine.sky_package = Some(sky);
    app.dispatch(Action::OpenSource(map));
    app
}

fn clouded(t: &Temp) -> App {
    let mut app = opened(t, sky_clouds::tag::GROUP, &sky_clouds::tag::write_root(&SkyClouds::default())[..SIZE]);
    assert!(find(&mut app).unwrap().doc.is_some(), "the open map holds the tag");
    app
}

fn layer(app: &mut App) -> SkyClouds {
    let t = find(app).unwrap();
    now(app, &t).unwrap()
}

/// One change of the clouds, begun and over.
fn thicken(app: &mut App, thickness: f32) {
    set_fields(app, &[("thickness", Some(thickness))], "cloud depth", true).unwrap();
}

const THICKEN: &str = "Set cloud depth";
const DIAL: &str = "Change the test.order dial";

/// A change that is not of the clouds: a step of the level's own.
fn place(app: &mut App, x: f32) {
    app.session.apply(Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([x, 3.0, 3.0]))).unwrap();
}

#[test]
fn each_undo_takes_one_change_of_the_clouds_back_whatever_tool_is_in_hand() {
    let _turn = CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    for tool in [WorldTool::Select, WorldTool::Fog, WorldTool::Light, WorldTool::Sky] {
        let t = Temp::new("clouds-undo-each");
        let mut app = clouded(&t);
        app.take_world_tool(tool).unwrap();
        let mut was = vec![layer(&mut app)];
        for thickness in [810.0, 820.0, 830.0] {
            thicken(&mut app, thickness);
            was.push(layer(&mut app));
        }
        assert_eq!(was[1..].iter().map(|l| l.thickness).collect::<Vec<_>>(), [810.0, 820.0, 830.0]);
        assert_eq!(app.edit_steps(true, 9), [THICKEN; 3], "{tool:?}: one change is one step");
        for at in [2, 1, 0] {
            app.dispatch(Action::Undo);
            assert_eq!(layer(&mut app), was[at], "{tool:?}: undone to {at}");
        }
        assert!(!app.can_undo(), "{tool:?}");
        assert_eq!(app.edit_steps(false, 9), [THICKEN; 3], "{tool:?}");
        for at in [1, 2, 3] {
            app.dispatch(Action::Redo);
            assert_eq!(layer(&mut app), was[at], "{tool:?}: done again to {at}");
        }
        assert!(!app.can_redo(), "{tool:?}");
    }
}

#[test]
fn the_clouds_and_the_level_s_own_steps_are_taken_in_the_order_they_were_made() {
    let _turn = CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    for tool in [WorldTool::Select, WorldTool::Fog, WorldTool::Light] {
        let t = Temp::new("clouds-undo-placed");
        let mut app = clouded(&t);
        app.take_world_tool(tool).unwrap();
        place(&mut app, 5.0);
        thicken(&mut app, 810.0);
        place(&mut app, 6.0);
        thicken(&mut app, 820.0);
        let names = app.edit_steps(true, 9);
        assert_eq!(names.iter().map(|name| name == THICKEN).collect::<Vec<_>>(), [true, false, true, false], "{tool:?}: {names:?}");
        let mut seen = Vec::new();
        for _ in 0..4 {
            app.dispatch(Action::Undo);
            seen.push((layer(&mut app).thickness, app.edit_steps(true, 9).len()));
        }
        let first = SkyClouds::default().thickness;
        assert_eq!(seen, [(810.0, 3), (810.0, 2), (first, 1), (first, 0)], "{tool:?}");
        for thickness in [first, 810.0, 810.0, 820.0] {
            app.dispatch(Action::Redo);
            assert_eq!(layer(&mut app).thickness, thickness, "{tool:?}");
        }
    }
}

#[test]
fn a_dial_and_the_clouds_are_taken_in_turn_and_a_new_change_drops_what_was_undone() {
    let _turn = CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    for tool in [WorldTool::Light, WorldTool::Sky] {
        let t = Temp::new("clouds-undo-dial");
        let mut app = clouded(&t);
        app.take_world_tool(tool).unwrap();
        // Nothing declares this one, so no other test reads it.
        let dial = |app: &mut App| note_dial(app, "test.order");
        dial(&mut app);
        thicken(&mut app, 810.0);
        dial(&mut app);
        thicken(&mut app, 820.0);
        assert_eq!(app.edit_steps(true, 9), [THICKEN, DIAL, THICKEN, DIAL], "{tool:?}");
        app.dispatch(Action::Undo);
        app.dispatch(Action::Undo);
        assert_eq!((layer(&mut app).thickness, app.edit_steps(true, 9)), (810.0, vec![THICKEN.to_owned(), DIAL.to_owned()]), "{tool:?}");
        assert_eq!(app.edit_steps(false, 9), [DIAL, THICKEN], "{tool:?}");

        dial(&mut app);
        assert!(!app.can_redo(), "{tool:?}: the clouds that were undone are gone");
        app.dispatch(Action::Undo);
        assert_eq!(app.edit_steps(false, 9), [DIAL], "{tool:?}: and stay gone");
        thicken(&mut app, 830.0);
        assert!(!app.can_redo(), "{tool:?}: a change of the clouds drops the dial's");
        app.dispatch(Action::Undo);
        assert_eq!((layer(&mut app).thickness, app.edit_steps(false, 9)), (810.0, vec![THICKEN.to_owned()]), "{tool:?}");
    }
}

/// A drag is one step, and one that is put back is none: the change before it
/// stays, also when the drag had changed nothing.
#[test]
fn a_drag_that_is_put_back_leaves_no_step_and_takes_no_other() {
    let _turn = CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("clouds-undo-drag");
    let mut app = clouded(&t);
    thicken(&mut app, 810.0);
    let first = layer(&mut app);
    let drag = |app: &mut App, to: [f32; 2]| {
        for (frame, thickness) in to.into_iter().enumerate() {
            set_fields(app, &[("thickness", Some(thickness))], "cloud depth", frame == 0).unwrap();
        }
    };
    for to in [[820.0, 830.0], [810.0, 830.0], [810.0, 810.0]] {
        drag(&mut app, to);
        take_back(&mut app).unwrap();
        assert_eq!(layer(&mut app), first, "{to:?}");
        assert_eq!((app.edit_steps(true, 9), app.can_redo()), (vec![THICKEN.to_owned()], false), "{to:?}");
    }
    drag(&mut app, [820.0, 830.0]);
    assert_eq!(app.edit_steps(true, 9).len(), 2);
    app.dispatch(Action::Undo);
    assert_eq!(layer(&mut app), first, "the whole drag is one step");
}

/// What differs from the source is what a save writes and the unsaved edits
/// list, so it goes with the tag's Undo and Redo.
#[test]
fn the_unsaved_clouds_go_with_undo_and_redo() {
    let _turn = CLOUD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("clouds-undo-draft");
    let mut app = clouded(&t);
    let sky = t.0.join("sky");
    let item = "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n[[item]]\nkind = \"tag\"\nsource = \"tags/example.clds.yaml\"\ntag = 'sky\\clouds'\nmaps = [\"example\"]\n";
    std::fs::write(sky.join("package.toml"), item).unwrap();
    std::fs::write(sky.join("tags/example.clds.yaml"), source_text("example", &SkyClouds::default())).unwrap();
    forget(&mut app);
    thicken(&mut app, 810.0);
    let unsaved = |app: &mut App| {
        sync(app);
        app.pairing.environment.draft.clouds.get("thickness").copied()
    };
    assert_eq!(unsaved(&mut app), Some(810.0));
    app.dispatch(Action::Undo);
    assert_eq!(unsaved(&mut app), None);
    app.dispatch(Action::Redo);
    assert_eq!(unsaved(&mut app), Some(810.0));
}

#[test]
fn a_change_of_the_world_is_one_step_whatever_tool_is_in_hand() {
    let planet = world::tag::read_source("fields:\n  kind: planet\n").unwrap();
    let ring = world_tag::with_kind(&planet, WorldKind::Ring);
    for tool in [WorldTool::Select, WorldTool::Fog, WorldTool::Light, WorldTool::Sky] {
        let t = Temp::new("world-undo-each");
        let mut app = opened(&t, world::tag::GROUP, &world::tag::write_root(&planet));
        app.take_world_tool(tool).unwrap();
        world_tag::set(&mut app, ring, true).unwrap();
        assert_eq!(app.edit_steps(true, 9), ["Set world"], "{tool:?}");
        app.dispatch(Action::Undo);
        assert_eq!((world_tag::world_now(&mut app), app.can_undo()), (Some(planet), false), "{tool:?}");
        app.dispatch(Action::Redo);
        assert_eq!((world_tag::world_now(&mut app), app.can_redo()), (Some(ring), false), "{tool:?}");
    }
}
