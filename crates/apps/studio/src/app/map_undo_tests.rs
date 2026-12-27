//! The map's one timeline, on the invented map and tag layout of
//! `app/tag_tests.rs`.
use super::super::tag_api::{read_tag, set_field};
use super::super::tag_tests::{app as tag_app, map, weap_id};
use super::super::{Action, App, Doc, TagAction, ToolKind};
use scenario_edit::{BlockKind, Command, Value};
use serde_json::{Value as Json, json};
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn set_speed(app: &mut App, speed: f32) {
    let edit = set_field(&app.tags, weap_id(), "speed", &json!(speed)).unwrap();
    app.dispatch(Action::Tag(edit));
}

fn speed(app: &App) -> Json {
    read_tag(&app.tags, weap_id()).unwrap()["fields"]["speed"].clone()
}

fn flag(x: f32) -> Command {
    Command::set(BlockKind::NetgameFlags, 0, "position", Value::Vec3([x, 3.0, 3.0]))
}

fn flag_x(app: &App) -> f32 {
    app.session
        .scenario()
        .unwrap()
        .get(BlockKind::NetgameFlags, 0, "position")
        .unwrap()
        .as_vec3()
        .unwrap()[0]
}

#[test]
fn placements_and_tag_edits_undo_and_redo_in_the_order_made() {
    let t = Temp::new("map-undo-order");
    let (mut app, ..) = tag_app(&t.0);
    let was = flag_x(&app);
    app.session.apply(flag(10.0)).unwrap();
    set_speed(&mut app, 4.0);
    app.session.apply(flag(20.0)).unwrap();
    assert_eq!(app.doc_can(Doc::Map), (true, false));

    // Either tool, and the map's document, step the one timeline.
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(4.0)));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(2.5)));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (was, json!(2.5)));
    assert_eq!(app.doc_can(Doc::Map), (false, true));

    app.dispatch(Action::RedoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(2.5)));
    app.dispatch(Action::RedoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(4.0)));
    app.dispatch(Action::RedoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (20.0, json!(4.0)));
    assert_eq!(app.doc_can(Doc::Map), (true, false));
}

#[test]
fn a_step_made_after_an_undo_leaves_older_undone_steps_behind() {
    let t = Temp::new("map-undo-newer");
    let (mut app, ..) = tag_app(&t.0);
    set_speed(&mut app, 4.0);
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!(app.doc_can(Doc::Map), (false, true));
    app.session.apply(flag(10.0)).unwrap();
    assert_eq!(app.doc_can(Doc::Map), (true, false));
    app.dispatch(Action::RedoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(2.5)));
    // The tag's own tab still has its step.
    assert_eq!(app.doc_can(Doc::Tag(weap_id())), (false, true));
}

#[test]
fn a_browsed_maps_draft_keeps_its_own_stack() {
    let t = Temp::new("map-undo-browse");
    let (mut app, ..) = tag_app(&t.0);
    std::fs::write(t.0.join("shared.map"), map()).unwrap();
    app.session.apply(flag(10.0)).unwrap();
    app.inline(|app| app.dispatch(Action::BrowseTags(Some("shared".into()))));
    assert_eq!(app.browsing(), Some("shared"));
    app.dispatch(Action::Tag(TagAction::Select(weap_id())));
    let edit = set_field(app.shown_tags(), weap_id(), "speed", &json!(1.0)).unwrap();
    app.dispatch(Action::Tag(edit));
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    let shown = read_tag(app.shown_tags(), weap_id()).unwrap();
    assert_eq!(shown["fields"]["speed"], json!(2.5));
    // With the draft's steps gone, the open map's are not taken for it.
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!(flag_x(&app), 10.0);
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_ne!(flag_x(&app), 10.0);
}

#[test]
fn a_tag_edit_ends_a_drag() {
    let t = Temp::new("map-undo-drag");
    let (mut app, ..) = tag_app(&t.0);
    let was = flag_x(&app);
    app.session.apply(flag(10.0).merging(7)).unwrap();
    app.session.apply(flag(11.0).merging(7)).unwrap();
    set_speed(&mut app, 4.0);
    app.session.apply(flag(12.0).merging(7)).unwrap();
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (11.0, json!(4.0)));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    app.dispatch(Action::UndoIn(ToolKind::Scenario));
    assert_eq!((flag_x(&app), speed(&app)), (was, json!(2.5)));
}

/// On a model's page a mesh's step and a tag's are one order, and neither
/// brings another page forward.
#[test]
fn a_models_page_steps_its_meshes_and_its_tags_in_the_order_made() {
    use super::super::edit_owner::EditOwner;
    use super::super::modeling::ModelAction;
    use geometry_edit::mesh_edit::{MeshOp, SelectMode};
    use geometry_edit::{Target, TargetKind};
    use scenario_edit::fixture;
    use tags::collision::ShapeType;
    use tags::collision::shape_edit::ShapeEdit;

    let t = Temp::new("map-undo-model");
    let path = t.0.join("objects.map");
    std::fs::write(&path, fixture::fixture_with_object_collision()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.inline(|app| app.dispatch(Action::OpenSource(path)));
    let (model, coll, phmo) = (fixture::id(5), fixture::id(6), fixture::id(7));
    let key = tags::repo::TagKey::new(map::FourCC(*b"hlmt"), "objects\\test\\crate_model");
    app.frame.chain.hop(super::super::frame::Link {
        address: super::super::graph::Address::tag(&key),
        lens: "primary".into(),
        selection: None,
        scope: super::super::frame::Scope::Everywhere,
    });
    app.dispatch(Action::OpenDoc(Doc::Tag(model)));
    assert_eq!(app.front_tag_doc(), Some(model));

    let target = Target::new(TargetKind::Coll, coll, 0);
    let radius = |app: &App| app.physics_model(phmo).unwrap().spheres[0].radius;
    let lifted = |app: &App| !app.modeling.session.ops(target).is_empty();
    let was = radius(&app);
    let grow = TagAction::SetPhysicsShape { tag: phmo, kind: ShapeType::Sphere, index: 0, edit: ShapeEdit::Grow(2.0) };
    let up = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]];
    let ops = vec![
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::SelectAll,
        MeshOp::Transform { matrix: up, pivot: None },
    ];
    app.inline(|app| {
        app.dispatch(Action::Tag(grow.clone()));
        app.dispatch(Action::Model(ModelAction::Open(target)));
        app.dispatch(Action::Model(ModelAction::Apply { target, ops, merge: None }));
        app.dispatch(Action::Tag(grow));
    });
    // Collision that is no longer being worked on is undone as well.
    app.modeling.session.active = None;
    let grown = radius(&app);
    assert!(grown > was * 3.9 && lifted(&app));

    assert_eq!(app.edit_owner(true), Some(EditOwner::Model));
    app.dispatch(Action::Undo);
    assert!(radius(&app) < grown && radius(&app) > was && lifted(&app));
    app.dispatch(Action::Undo);
    assert!(radius(&app) > was && !lifted(&app));
    app.dispatch(Action::Undo);
    assert_eq!(radius(&app), was);
    assert_eq!((app.edit_owner(true), app.front_tag_doc()), (None, Some(model)));

    app.dispatch(Action::Redo);
    assert!(radius(&app) > was && !lifted(&app));
    app.dispatch(Action::Redo);
    assert!(lifted(&app));
    app.dispatch(Action::Redo);
    assert_eq!((radius(&app), app.edit_owner(false)), (grown, None));
}
