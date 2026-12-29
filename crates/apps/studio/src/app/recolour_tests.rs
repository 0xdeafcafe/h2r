use bitmap_edit::Tint;
use scenario_edit::fixture;

use super::*;
use crate::app::level_file::tests::Temp;

const FLOOR: &str = r"levels\test\bitmaps\floor";

fn open(name: &str) -> (Temp, App, TagId) {
    let t = Temp::with(name, &fixture::fixture_with_textured_bsp());
    let mut app = t.open();
    app.sync_tags();
    let id = floor(&app);
    (t, app, id)
}

fn floor(app: &App) -> TagId {
    app.tags.tags().iter().find(|t| t.name == FLOOR).unwrap().id
}

fn night() -> Recolour {
    Recolour {
        light: -0.4,
        tint: Some(Tint { colour: [0.1, 0.5, 0.6], how_far: 0.5, keep_brightness: true }),
        ..Recolour::default()
    }
}

#[test]
fn a_recipe_is_kept_in_the_package_and_read_when_the_level_opens() {
    let (t, mut app, id) = open("recolour-round");
    assert_eq!(app.recolour_off(id), None);
    assert_eq!((app.recolour_kept(id), app.recolours_kept()), (None, Vec::new()));
    let said = app.recolour_keep(&[(id, night())]).unwrap();
    assert_eq!(said, ["1 picture of example recoloured in mine"]);
    assert_eq!(app.recolour_kept(id), Some(night()));
    let file = t.package("mine").join(colours::file("example"));
    assert!(std::fs::read_to_string(&file).unwrap().contains("floor"));
    assert_eq!(app.recolour_keep(&[(id, night())]), Ok(Vec::new()), "nothing to write");
    assert!(!app.is_dirty(), "it is written at once");

    let mut again = t.open();
    again.sync_tags();
    let id = floor(&again);
    assert_eq!(again.recolours_kept(), [(id, night())]);
    let said = again.recolour_keep(&[(id, Recolour::default())]).unwrap();
    assert_eq!(said, ["1 picture of example as the disc has them again"]);
    assert!(!file.exists() && again.recolour_kept(id).is_none());
}

#[test]
fn one_picture_that_cannot_be_recoloured_keeps_none() {
    let (_t, mut app, id) = open("recolour-off");
    let other = app.tags.tags().iter().find(|t| t.group.0 != *b"bitm").unwrap().id;
    let off = app.recolours_off(&[id, other]);
    assert_eq!(off[0], None);
    assert!(off[1].as_ref().unwrap().contains("not a picture"));
    assert!(app.recolour_keep(&[(id, night()), (other, night())]).is_err());
    assert!(app.recolour_keep(&[(id, Recolour { light: 7.0, ..Recolour::default() })]).unwrap_err().contains("the light is 7"));
    assert!(app.recolours_kept().is_empty());
}

#[test]
fn a_document_that_does_not_open_is_not_replaced() {
    let (t, mut app, id) = open("recolour-unread");
    app.recolour_keep(&[(id, night())]).unwrap();
    let file = t.package("mine").join(colours::file("example"));
    std::fs::write(&file, "version = 99\nmap = \"example\"\n").unwrap();
    app.packages_changed();
    let why = app.recolour_keep(&[(id, night())]).unwrap_err();
    assert!(why.contains("mine") && why.contains("version 99"), "{why}");
    assert!(std::fs::read_to_string(&file).unwrap().contains("99"));
}

#[test]
fn what_a_picture_is_for_says_whether_it_has_colours() {
    let why = |usage, path| role_refusal(&role_of(usage, path), usage, path);
    assert_eq!(why(Some(1), r"a\wall"), None);
    assert_eq!(why(None, r"a\sky_cube"), None);
    for (usage, path) in [(Some(2), r"a\wall"), (Some(10), r"a\wall"), (Some(8), r"a\wall"), (None, r"a\wall_bump")] {
        assert!(why(usage, path).unwrap().contains("faces"), "{usage:?} {path}");
    }
    assert!(why(Some(3), r"a\grain").unwrap().contains("laid over"));
    assert!(why(Some(4), r"a\lit").unwrap().contains("the level's light"));
    assert!(why(Some(1), r"a\wall_multipurpose").unwrap().contains("channels"));
}

/// With the Geometry tool in hand Undo is the mesh's, which has no step for a
/// recolour: it said there was nothing to undo, and the colour stayed.
#[test]
fn a_recolour_is_undone_with_the_geometry_in_hand() {
    use crate::app::Action;
    use crate::app::bsp_edit::BspAction;
    use crate::app::bsp_whole::{WholeAction, WholeSelect};
    use crate::app::world_tool::WorldTool;
    use geometry_edit::mesh_edit::MeshOp;

    let t = Temp::with("recolour-geometry", &fixture::fixture_with_textured_level());
    let mut app = t.open();
    app.sync_tags();
    let id = floor(&app);
    app.inline(|app| {
        app.open_world().unwrap();
        app.take_world_tool(WorldTool::Geometry).unwrap();
        assert!(app.bsp.whole.is_some(), "the level's geometry is open");

        app.pictures_change(&[(id, night())]).unwrap();
        assert_eq!(app.edit_steps(true, 9), ["Recolour a picture"]);
        app.dispatch(Action::Undo);
        assert_eq!((app.recolour_kept(id), app.can_undo(), app.can_redo()), (None, false, true));
        app.dispatch(Action::Redo);
        assert_eq!((app.recolour_kept(id), app.can_redo()), (Some(night()), false));

        // A change of the mesh made since is taken before it.
        let whole = |app: &mut App, a| app.dispatch(Action::Bsp(BspAction::Whole(a)));
        whole(app, WholeAction::Select(WholeSelect::All));
        let up = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]];
        whole(app, WholeAction::Op { ops: vec![MeshOp::Transform { matrix: up, pivot: None }], merge: None });
        while app.recolour_kept(id).is_some() && app.can_undo() {
            let first = app.geometry_can().0;
            app.dispatch(Action::Undo);
            assert_eq!(app.recolour_kept(id).is_some(), first, "the mesh's steps go first");
        }
        assert_eq!(app.recolour_kept(id), None);
        app.dispatch(Action::Redo);
        assert_eq!(app.recolour_kept(id), Some(night()), "and it is the first to come again");
    });
}

/// What was done to the level's shape is saved with it once the tool is put
/// away, so Undo still has it, in its turn with what else the map holds. What
/// was only selected shows nowhere by then and takes no press.
#[test]
fn a_change_of_the_levels_shape_is_undone_once_geometry_is_put_away() {
    use crate::app::Action;
    use crate::app::bsp_edit::BspAction;
    use crate::app::bsp_whole::{WholeAction, WholeSelect};
    use crate::app::world_tool::WorldTool;
    use geometry_edit::mesh_edit::MeshOp;

    let t = Temp::with("geometry-away", &fixture::fixture_with_textured_level());
    let mut app = t.open();
    app.sync_tags();
    let id = floor(&app);
    app.inline(|app| {
        let whole = |app: &mut App, a| app.dispatch(Action::Bsp(BspAction::Whole(a)));
        app.open_world().unwrap();
        app.pictures_change(&[(id, night())]).unwrap();
        app.take_world_tool(WorldTool::Geometry).unwrap();
        whole(app, WholeAction::Select(WholeSelect::All));
        let up = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]];
        whole(app, WholeAction::Op { ops: vec![MeshOp::Transform { matrix: up, pivot: None }], merge: None });
        whole(app, WholeAction::Select(WholeSelect::All));
        app.take_world_tool(WorldTool::Move).unwrap();
        assert!(app.bsp.whole.is_none() && app.modeling.session.has_changes());

        let named = |app: &App, undo| app.edit_steps(undo, 9);
        assert_eq!(named(app, true)[0], "Move part of the mesh");
        app.dispatch(Action::Undo);
        assert_eq!((app.modeling.session.has_changes(), app.recolour_kept(id)), (false, Some(night())));
        assert_eq!(named(app, false)[0], "Move part of the mesh");
        app.dispatch(Action::Undo);
        assert_eq!((app.recolour_kept(id), app.can_undo()), (None, false));
        app.dispatch(Action::Redo);
        assert_eq!((app.modeling.session.has_changes(), app.recolour_kept(id)), (false, Some(night())), "the first made comes first");
        app.dispatch(Action::Redo);
        assert!(app.modeling.session.has_changes());
        assert!(!app.can_redo(), "a selection made since is nothing to redo");
    });
}

/// The switch that lets geometry be written is a person's. While it is off a
/// save keeps the rest and names the geometry; it refuses with nothing else
/// to save.
#[test]
fn geometry_a_person_has_not_allowed_does_not_refuse_the_save_of_the_rest() {
    use crate::api::Api;
    use crate::app::Action;
    use crate::app::bsp_edit::BspAction;
    use crate::app::bsp_whole::{WholeAction, WholeSelect};
    use crate::app::tag_api::set_field;
    use crate::app::world_tool::WorldTool;
    use geometry_edit::mesh_edit::MeshOp;
    use serde_json::json;
    use studio_proto::{code, method as m};

    let t = Temp::with("geometry-held", &fixture::fixture_with_textured_level());
    let (mut app, mut api) = (t.open(), Api::new());
    app.sync_tags();
    let id = floor(&app);
    app.inline(|app| {
        let whole = |app: &mut App, a| app.dispatch(Action::Bsp(BspAction::Whole(a)));
        app.take_world_tool(WorldTool::Geometry).unwrap();
        whole(app, WholeAction::Select(WholeSelect::All));
        let up = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]];
        whole(app, WholeAction::Op { ops: vec![MeshOp::Transform { matrix: up, pivot: None }], merge: None });
    });
    let e = api.call(&mut app, m::DOC_SAVE, json!({"doc": "map"})).unwrap_err();
    assert!(e.code == code::REFUSED && e.message.contains("Allow unverified geometry writes"), "{}", e.message);

    let bump = set_field(&app.tags, id, "bump_height", &json!(3.0)).unwrap();
    app.dispatch(Action::Tag(bump));
    let v = api.call(&mut app, m::DOC_SAVE, json!({"doc": "map"})).unwrap();
    assert_eq!(v["saved"], true);
    assert!(v["not_saved"][0].as_str().unwrap().contains("level geometry"), "{v}");
    assert!(v["log"].to_string().contains("Not saved: the level geometry"), "{v}");
    assert!(app.is_dirty(), "leaving still asks about it");
}

/// `doc.undo {"doc":"map"}` with the level's shape open and nothing done to it
/// takes the map's last step: it said there was nothing to undo.
#[test]
fn an_open_shape_with_no_step_leaves_undo_to_the_map() {
    use crate::app::world_tool::WorldTool;
    use crate::app::{Action, ToolKind};

    let t = Temp::with("geometry-no-step", &fixture::fixture_with_textured_level());
    let mut app = t.open();
    app.sync_tags();
    let id = floor(&app);
    app.inline(|app| {
        app.open_world().unwrap();
        app.take_world_tool(WorldTool::Geometry).unwrap();
        app.pictures_change(&[(id, night())]).unwrap();
        app.dispatch(Action::UndoIn(ToolKind::Scenario));
        assert_eq!(app.recolour_kept(id), None);
        app.dispatch(Action::RedoIn(ToolKind::Scenario));
        assert_eq!(app.recolour_kept(id), Some(night()));
    });
}
