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

/// The newer step is undone as well, so none that is still done is newer than
/// the one it left behind.
#[test]
fn redo_does_what_was_just_undone_and_not_a_step_left_behind() {
    let t = Temp::new("map-undo-left-behind");
    let (mut app, ..) = tag_app(&t.0);
    let was = flag_x(&app);
    set_speed(&mut app, 4.0);
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    app.session.apply(flag(10.0)).unwrap();
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (was, json!(2.5)));

    app.dispatch(Action::RedoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(2.5)));
    assert_eq!(app.doc_can(Doc::Map), (true, false));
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

/// The page of the crate's model, in front.
fn on_a_model(t: &Temp) -> App {
    use scenario_edit::fixture;
    let path = t.0.join("objects.map");
    std::fs::write(&path, fixture::fixture_with_object_collision()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.inline(|app| app.dispatch(Action::OpenSource(path)));
    let key = tags::repo::TagKey::new(map::FourCC(*b"hlmt"), "objects\\test\\crate_model");
    app.frame.chain.hop(super::super::frame::Link {
        address: super::super::graph::Address::tag(&key),
        lens: "primary".into(),
        selection: None,
        scope: super::super::frame::Scope::Everywhere,
    });
    app.dispatch(Action::OpenDoc(Doc::Tag(fixture::id(5))));
    assert_eq!(app.front_tag_doc(), Some(fixture::id(5)));
    app
}

/// The mesh of [`on_a_model`]'s model.
fn its_mesh() -> geometry_edit::Target {
    geometry_edit::Target::new(geometry_edit::TargetKind::Coll, scenario_edit::fixture::id(6), 0)
}

/// Moves the whole of it up, one step of Undo.
fn lift(app: &mut App) {
    use super::super::modeling::ModelAction;
    use geometry_edit::mesh_edit::{MeshOp, SelectMode};
    let up = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]];
    let ops = vec![MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, MeshOp::Transform { matrix: up, pivot: None }];
    app.inline(|app| {
        app.dispatch(Action::Model(ModelAction::Open(its_mesh())));
        app.dispatch(Action::Model(ModelAction::Apply { target: its_mesh(), ops, merge: None }));
    });
}

/// [`lift`], with a picture of two pixels painted all 9 in the same step.
fn lift_and_paint(app: &mut App) -> (map::TagId, bitmap_edit::LayerId) {
    use super::super::model_view::wrap_paint::Repainted;
    use super::super::textures::OpenBitmap;
    use bitmap_edit::{Bitmap, Canvas, LayerId};

    let (tag, layer) = (map::TagId(0x7001_0001), LayerId::new(0, 0, 0));
    let mut bitmap = Bitmap::new();
    bitmap.add_layer(layer, Canvas::from_rgba(2, 1, &[0; 8]).unwrap(), Some("numbers".into()));
    app.sync_textures();
    app.textures.open.insert(tag, OpenBitmap {
        tag,
        name: "test\\skin".into(),
        images: Vec::new(),
        bitmap,
        images_at: 0,
        parts: Err("not read".into()),
        new_sequences: Vec::new(),
        stored_sequences: Vec::new(),
        usage: None,
        far_shared: Vec::new(),
    });
    lift(app);
    let serial = app.modeling.session.step_serial().unwrap();
    app.repaint_with(serial, vec![(tag, layer, Repainted::Flat(vec![9; 8]))]).unwrap();
    assert_eq!((painted(app, tag, layer), app.textures.step_serial(tag)), (vec![9; 8], Some(serial)));
    (tag, layer)
}

fn painted(app: &App, tag: map::TagId, layer: bitmap_edit::LayerId) -> Vec<u8> {
    app.textures.open[&tag].bitmap.layer(layer).unwrap().canvas.to_rgba()
}

/// `doc.undo {"doc": "model"}` takes a painted step of a mesh back in one
/// call, whatever is in front, and the picture's own Undo names it when a
/// newer step of the mesh is on top.
#[cfg(feature = "native")]
#[test]
fn an_agent_takes_a_painted_step_of_a_mesh_back_with_one_call() {
    use crate::api::Api;
    use studio_proto::{code, method as m};

    let t = Temp::new("map-undo-agent");
    let (mut app, mut api) = (on_a_model(&t), Api::new());
    let (tag, layer) = lift_and_paint(&mut app);
    let ops = |app: &App| app.modeling.session.ops(its_mesh()).len();
    let once = ops(&app);
    app.dispatch(Action::ShowHome);

    let back = api.call(&mut app, m::DOC_UNDO, json!({"doc": "bitmaps"})).unwrap();
    assert_eq!((&back["done"], painted(&app, tag, layer), ops(&app)), (&json!(true), vec![0; 8], 0), "{back}");
    let again = api.call(&mut app, m::DOC_REDO, json!({"doc": "model"})).unwrap();
    assert_eq!((&again["done"], &again["can_undo"], &again["can_redo"]), (&json!(true), &json!(true), &json!(false)));
    assert_eq!((painted(&app, tag, layer), ops(&app)), (vec![9; 8], once));

    // The mesh is moved again, and nothing painted with it.
    lift(&mut app);
    let twice = ops(&app);
    assert!(twice > once);
    let e = api.call(&mut app, m::DOC_UNDO, json!({"doc": "bitmaps"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{}", e.message);
    assert!(e.message.ends_with(r#"doc.undo {"doc":"model"}"#), "{}", e.message);
    assert_eq!((painted(&app, tag, layer), ops(&app)), (vec![9; 8], twice), "a refusal takes nothing back");

    let one = api.call(&mut app, m::DOC_UNDO, json!({"doc": "model"})).unwrap();
    assert_eq!((painted(&app, tag, layer), ops(&app)), (vec![9; 8], once), "{one}");
    let two = api.call(&mut app, m::DOC_UNDO, json!({"doc": "model"})).unwrap();
    assert_eq!((painted(&app, tag, layer), ops(&app)), (vec![0; 8], 0), "{two}");
    assert_eq!((&two["done"], &two["can_undo"], &two["can_redo"]), (&json!(true), &json!(false), &json!(true)));
    let none = api.call(&mut app, m::DOC_UNDO, json!({"doc": "model"})).unwrap();
    assert_eq!(none["done"], false);

    // It is no document to save.
    assert_eq!(api.call(&mut app, m::DOC_DIFF, json!({"doc": "model"})).unwrap_err().code, code::INVALID_PARAMS);
}

/// What was repainted with a mesh's step goes back and again with it, from
/// the model's page and from the picture's, and what was painted on it since
/// goes back before it.
#[test]
fn a_repainted_picture_goes_with_the_step_of_its_mesh() {
    use super::super::modeling::ModelAction;
    use super::super::textures::BitmapAction;
    use bitmap_edit::{Bitmap, BitmapOp, Canvas};

    let t = Temp::new("map-undo-paint");
    let mut app = on_a_model(&t);
    let (tag, layer) = lift_and_paint(&mut app);
    let pixels = |app: &App| painted(app, tag, layer);
    let lifted = |app: &App| !app.modeling.session.ops(its_mesh()).is_empty();

    app.dispatch(Action::Undo);
    assert_eq!((pixels(&app), lifted(&app)), (vec![0; 8], false), "one step, though the picture can't be painted by hand");
    app.dispatch(Action::Redo);
    assert_eq!((pixels(&app), lifted(&app)), (vec![9; 8], true));

    assert!(app.textures_undo_in(tag, true));
    assert_eq!((pixels(&app), lifted(&app)), (vec![0; 8], false), "from the picture it is the same step");
    assert!(app.textures_undo_in(tag, false));
    assert_eq!((pixels(&app), lifted(&app)), (vec![9; 8], true));

    // Something is painted on it since.
    app.textures.open.get_mut(&tag).unwrap().bitmap = {
        let mut open = Bitmap::new();
        open.add_layer(layer, Canvas::from_rgba(2, 1, &[0; 8]).unwrap(), None);
        open.repaint(layer, &[9; 8]).unwrap();
        open
    };
    let fill = BitmapOp::Fill { layer, at: Some([0, 0]), rect: None, color: [5; 4], tolerance: 1.0, channels: Default::default() };
    app.dispatch(Action::Bitmap(BitmapAction::Apply { tag, op: fill }));
    assert_eq!(pixels(&app), [5; 8]);
    app.dispatch(Action::Model(ModelAction::Undo));
    assert!(lifted(&app), "the mesh alone would leave its picture behind");
    assert_eq!(app.edit_steps(true, 9), ["Paint the picture", "Move part of the mesh"]);
    app.dispatch(Action::Undo);
    assert_eq!((pixels(&app), lifted(&app)), (vec![9; 8], true));
    app.dispatch(Action::Undo);
    assert_eq!((pixels(&app), lifted(&app)), (vec![0; 8], false));
    assert_eq!(app.edit_steps(false, 9), ["Move part of the mesh", "Paint the picture"]);
    app.dispatch(Action::Redo);
    app.dispatch(Action::Redo);
    assert_eq!((pixels(&app), lifted(&app)), (vec![5; 8], true));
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
    let mut app = on_a_model(&t);
    let (model, coll, phmo) = (fixture::id(5), fixture::id(6), fixture::id(7));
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

/// Images that were added with an edit of a tag go back and again with it,
/// from the bitmap too, and one that was painted since keeps it.
#[test]
fn images_that_were_added_with_a_tags_step_go_with_it() {
    use super::super::textures::BitmapAction;
    use bitmap_edit::{BitmapOp, LayerId};
    use scenario_edit::fixture;

    let t = Temp::new("map-undo-images");
    let path = t.0.join("textured.map");
    std::fs::write(&path, fixture::fixture_with_textured_bsp_last()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.edits_to_target();
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(path));
    app.sync_tags();
    let floor = fixture::id(7);
    let made = app.copy_images(&[(floor, 0), (floor, 0)]).unwrap();
    assert_eq!(made, [1, 2]);
    let edit = set_field(&app.tags, floor, "bump_height", &json!(3.0)).unwrap();
    app.dispatch(Action::Tag(edit));
    app.carry_with(app.tags.newest_step().unwrap(), 2);

    let state = |app: &App| {
        let open = &app.textures.open[&floor];
        (open.images.len(), read_tag(&app.tags, floor).unwrap()["fields"]["bump_height"].clone())
    };
    let was = json!(0.0);
    assert_eq!(state(&app), (3, json!(3.0)));
    let pixels = |app: &App, image| app.textures.open[&floor].bitmap.layer(LayerId::new(image, 0, 0)).unwrap().canvas.to_rgba();
    assert_eq!(pixels(&app, 2), pixels(&app, 0), "it is as it is painted");
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!(state(&app), (1, was.clone()), "one step");
    app.dispatch(Action::RedoIn(ToolKind::Tags));
    assert_eq!(state(&app), (3, json!(3.0)));
    assert!(app.textures_undo_in(floor, true));
    assert_eq!(state(&app), (1, was), "from the bitmap it is the same step");
    assert!(app.textures_undo_in(floor, false));
    assert_eq!(state(&app), (3, json!(3.0)));

    let fill = BitmapOp::Fill { layer: LayerId::new(1, 0, 0), at: Some([0, 0]), rect: None, color: [5; 4], tolerance: 1.0, channels: Default::default() };
    app.dispatch(Action::Bitmap(BitmapAction::Apply { tag: floor, op: fill }));
    assert!(app.map_tags_step(app.tags.newest_step().unwrap(), true));
    assert_eq!(state(&app), (3, json!(3.0)), "it was painted since");
    assert!(app.textures_undo_in(floor, true) && app.textures_undo_in(floor, true));
    assert_eq!(state(&app).0, 1);
}

#[test]
fn one_image_that_cannot_be_copied_copies_none() {
    use scenario_edit::fixture;

    let t = Temp::new("map-undo-no-images");
    let path = t.0.join("textured.map");
    std::fs::write(&path, fixture::fixture_with_textured_bsp_last()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(path));
    app.sync_tags();
    let floor = fixture::id(7);
    assert!(app.copy_images(&[(floor, 0), (floor, 9)]).is_err());
    assert_eq!(app.textures.open[&floor].images.len(), 1);
    assert!(!app.textures.can_undo() && !app.textures.is_edited());
}

#[test]
fn edits_made_together_are_one_step_of_undo_and_of_redo() {
    let t = Temp::new("map-undo-together");
    let (mut app, ..) = tag_app(&t.0);
    let (x, was) = (flag_x(&app), speed(&app));
    app.session.apply(flag(5.0)).unwrap();
    let since = app.step_clock_now();
    set_speed(&mut app, 4.0);
    app.session.apply(flag(10.0)).unwrap();
    app.session.seal();
    app.session.apply(flag(20.0)).unwrap();
    let step = app.keep_together(since, "make it quick".into()).expect("steps were made");
    assert_eq!(app.next_group(true).map(|g| g.steps.last().copied()), Some(Some(step)));
    app.tool = ToolKind::Scenario;
    assert_eq!(app.edit_steps(true, 9)[0], "Make it quick");

    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (5.0, was.clone()));
    // The step before is the owner's own.
    assert!(app.next_group(true).is_none());
    app.dispatch(Action::RedoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (20.0, json!(4.0)));
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (x, was));
}

#[test]
fn edits_tried_and_taken_back_leave_undo_and_redo_as_they_were() {
    let t = Temp::new("map-undo-tried");
    let (mut app, ..) = tag_app(&t.0);
    set_speed(&mut app, 3.0);
    set_speed(&mut app, 4.0);
    app.session.apply(flag(10.0)).unwrap();
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    app.dispatch(Action::UndoIn(ToolKind::Tags));
    let before = (flag_x(&app), speed(&app), app.edit_steps(true, 9), app.edit_steps(false, 9));

    let trial = app.try_edits();
    set_speed(&mut app, 9.0);
    app.session.apply(flag(30.0)).unwrap();
    assert_eq!((flag_x(&app), speed(&app)), (30.0, json!(9.0)));
    app.take_back_edits(trial).unwrap();
    assert_eq!((flag_x(&app), speed(&app), app.edit_steps(true, 9), app.edit_steps(false, 9)), before);
    // Redo still does what was undone before.
    app.dispatch(Action::RedoIn(ToolKind::Tags));
    app.dispatch(Action::RedoIn(ToolKind::Tags));
    assert_eq!((flag_x(&app), speed(&app)), (10.0, json!(4.0)));
}
