//! The Pose page's state and commands (`app::pose`): the side pairing and
//! the mirror on an invented biped's skeleton, and the page's commands on
//! the invented stickman (`api::anim::tests::anim_map`: a `bipd` whose
//! model has `body` at the root and `arm` one unit along x, no talk overlay
//! and no jaw).

use std::path::PathBuf;

use anim_edit::Node;
use tags::anim_keys::Kind;
use tags::anim_sample::NodeDefault;

use super::*;
use crate::app::tag_tests;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-pose-{tag}-{}", std::process::id()));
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

const BIPED: &str = r"invented\stickman";

fn stickman(t: &Temp) -> App {
    let (app, ..) =
        tag_tests::app_with_registry(&t.0, crate::api::anim::tests::anim_map(true), tag_tests::registry());
    app
}

fn biped_id(app: &App) -> TagId {
    app.shown_tags()
        .tags()
        .iter()
        .find(|t| t.group.0 == *b"bipd" && t.name == BIPED)
        .expect("the invented biped")
        .id
}

fn node(name: &str, parent: i16) -> Node {
    Node { name: Some(name.to_owned()), parent }
}

fn rest(parent: i16, translation: [f32; 3]) -> NodeDefault {
    NodeDefault { parent, rotation: [0.0, 0.0, 0.0, 1.0], translation, scale: 1.0 }
}

/// A turn of `degrees` about `axis` (unit).
fn turn(axis: [f32; 3], degrees: f32) -> [f32; 4] {
    let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}

fn close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
}

/// The same turn, either sign of the quaternion.
fn same_turn(a: [f32; 4], b: [f32; 4]) -> bool {
    close(&a, &b) || close(&a, &b.map(|v| -v))
}

#[test]
fn opposite_names_swap_the_side_word_in_its_case() {
    assert_eq!(opposite_name("bip01 l thigh").as_deref(), Some("bip01 r thigh"));
    assert_eq!(opposite_name("r_hand").as_deref(), Some("l_hand"));
    assert_eq!(opposite_name("Left Arm").as_deref(), Some("Right Arm"));
    assert_eq!(opposite_name("LEFT_EYE").as_deref(), Some("RIGHT_EYE"));
    assert_eq!(opposite_name("LeftArm").as_deref(), Some("RightArm"));
    assert_eq!(opposite_name("rightfoot").as_deref(), Some("leftfoot"));
    assert_eq!(opposite_name("pelvis"), None);
    assert_eq!(opposite_name("spine1"), None);
    // `left` alone in a word is a side; `leftover` is not a word of its own
    // but a run-in prefix, so it pairs with `rightover` only if one exists.
    let nodes = [node("pelvis", -1), node("l_arm", 0), node("r_arm", 0), node("leftover", 0)];
    assert_eq!(opposite(&nodes, 1), Some(2));
    assert_eq!(opposite(&nodes, 2), Some(1));
    assert_eq!(opposite(&nodes, 0), None);
    assert_eq!(opposite(&nodes, 3), None, "no rightover in the skeleton");
    assert_eq!(whole_pairs(&nodes), [(0, 0), (1, 2), (2, 1), (3, 3)]);
}

/// pelvis with an arm each side, a unit out along y, at rest unturned.
fn arms() -> (Vec<Node>, Vec<NodeDefault>) {
    (
        vec![node("pelvis", -1), node("l_arm", 0), node("r_arm", 0)],
        vec![rest(-1, [0.0; 3]), rest(0, [0.0, 1.0, 0.0]), rest(0, [0.0, -1.0, 0.0])],
    )
}

#[test]
fn mirroring_a_bone_reflects_its_turn_and_move_onto_the_other_side() {
    let (nodes, rest) = arms();
    let identity = [0.0, 0.0, 0.0, 1.0];
    for (axis, mirrored) in [([1.0, 0.0, 0.0], -30.0), ([0.0, 1.0, 0.0], 30.0), ([0.0, 0.0, 1.0], -30.0)] {
        let local = vec![
            (identity, [0.0; 3]),
            (turn(axis, 30.0), [0.0, 1.2, 0.1]),
            (identity, [0.0, -1.0, 0.0]),
        ];
        let values = mirror_values(&nodes, &rest, &local, &[(2, 1)]);
        assert_eq!(values.len(), 2, "{values:?}");
        let rotation = values.iter().find(|v| v.0 == 2 && v.1 == Kind::Rotation).unwrap().2;
        let translation = values.iter().find(|v| v.0 == 2 && v.1 == Kind::Translation).unwrap().2;
        assert!(same_turn(rotation, turn(axis, mirrored)), "{axis:?}: {rotation:?}");
        assert!(close(&translation[..3], &[0.0, -1.2, 0.1]), "{translation:?}");
    }
}

#[test]
fn mirroring_the_whole_pose_swaps_the_sides_and_reflects_the_centre() {
    let (nodes, rest) = arms();
    let identity = [0.0, 0.0, 0.0, 1.0];
    // The pelvis turned 20 degrees about z, the left arm raised about x;
    // the right arm at rest.
    let local = vec![
        (turn([0.0, 0.0, 1.0], 20.0), [0.0; 3]),
        (turn([1.0, 0.0, 0.0], 40.0), [0.0, 1.0, 0.0]),
        (identity, [0.0, -1.0, 0.0]),
    ];
    let values = mirror_values(&nodes, &rest, &local, &whole_pairs(&nodes));
    let rotation = |n: usize| values.iter().find(|v| v.0 == n && v.1 == Kind::Rotation).unwrap().2;
    assert!(same_turn(rotation(0), turn([0.0, 0.0, 1.0], -20.0)), "{:?}", rotation(0));
    // Under the mirrored pelvis, the right arm takes the left's raise
    // reflected, and the left arm the right's rest.
    assert!(same_turn(rotation(2), turn([1.0, 0.0, 0.0], -40.0)), "{:?}", rotation(2));
    assert!(same_turn(rotation(1), identity), "{:?}", rotation(1));
}

#[test]
fn characters_group_by_kind_and_search_by_word() {
    let row = |name: &str, group: &str| CharacterRow { object: TagId(1), name: name.into(), group: group.into(), graph: TagId(2) };
    let rows = [row(r"vehicles\hog", "vehi"), row(r"characters\elite", "bipd"), row(r"characters\brute", "bipd")];
    let groups = grouped(&rows, "");
    let labels: Vec<&str> = groups.iter().map(|g| g.label).collect();
    assert_eq!(labels, ["Bipeds", "Vehicles"]);
    assert_eq!(groups[0].rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), [r"characters\brute", r"characters\elite"]);
    let found = grouped(&rows, "ELITE char");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rows[0].name, r"characters\elite");
    assert_eq!(grouped(&rows, "vehicles").len(), 1, "a group's label is searched too");
    assert!(grouped(&rows, "flood").is_empty());
}

#[test]
fn the_view_eases_the_short_way_round_and_settles() {
    let mut shown = View { yaw: 3.0, ..View::default() };
    let goal = View { yaw: -3.0, zoom: 0.5, ..View::default() };
    shown.ease_to(&goal, 0.5);
    // 3 to -3 is 0.28 the short way, through pi.
    assert!(shown.yaw > 3.0, "{}", shown.yaw);
    assert!((shown.zoom - 0.75).abs() < 1e-5);
    for _ in 0..60 {
        shown.ease_to(&goal, 0.5);
    }
    assert!(shown.settled(&goal), "{shown:?}");
}

#[test]
fn the_stickman_opens_at_rest_with_its_arm_along_x() {
    let t = Temp::new("open");
    let mut app = stickman(&t);
    let rows = app.pose_characters().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].name.as_str(), rows[0].group.as_str()), (BIPED, "bipd"));
    let id = biped_id(&app);
    assert!(app.pose_character().is_err(), "nothing open yet");
    let c = app.pose_open(id).unwrap().clone();
    assert_eq!((c.object, c.group.as_str(), c.rest.len()), (id, "bipd", 2));
    let face = app.pose_picture().unwrap();
    assert_eq!(face.drive, crate::app::anim::Drive::None, "no talk, no jaw");
    let model = face.pose.model.as_ref().expect("the biped is posed");
    assert_eq!(model.object, id);
    let arm = face.pose.nodes[1].world.unwrap();
    assert!(close(&arm[3][..3], &[1.0, 0.0, 0.0]), "{arm:?}");
    assert!(app.pose.view.bounds.is_some(), "framed as it opened");
    assert_eq!(app.pose_node("ARM").unwrap(), 1);
    assert_eq!(app.pose_node("#0").unwrap(), 0);
    assert!(app.pose_node("leg").is_err());
    // The page's document is its own: no draft of the graph, no unsaved edit.
    assert!(app.anim_docs(c.graph).is_empty());
    assert!(app.unsaved_animation_docs().is_empty());
}

#[test]
fn a_bone_turned_is_one_step_and_undo_and_reset_take_it_back() {
    let t = Temp::new("set");
    let mut app = stickman(&t);
    let id = biped_id(&app);
    app.pose_open(id).unwrap();
    // The body turned a quarter about z carries the arm round to +y.
    let quarter = turn([0.0, 0.0, 1.0], 90.0);
    assert_eq!(app.pose_set(0, Some(quarter), None).unwrap(), 1);
    assert_eq!(app.pose_keyed(0).unwrap(), [true, false]);
    let arm = app.pose_picture().unwrap().pose.nodes[1].world.unwrap();
    assert!(close(&arm[3][..3], &[0.0, 1.0, 0.0]), "{arm:?}");
    assert_eq!(app.pose_history().unwrap(), [true, false]);
    assert!(app.pose_undo(false).unwrap());
    let arm = app.pose_picture().unwrap().pose.nodes[1].world.unwrap();
    assert!(close(&arm[3][..3], &[1.0, 0.0, 0.0]), "undone: {arm:?}");
    assert!(app.pose_undo(true).unwrap(), "redo");
    assert_eq!(app.pose_keyed(0).unwrap(), [true, false]);
    // A move and a turn of the arm in one step.
    assert_eq!(app.pose_set(1, Some(quarter), Some([1.5, 0.0, 0.0])).unwrap(), 2);
    assert!(close(&app.pose_local(1).unwrap().1, &[1.5, 0.0, 0.0]));
    // Reset the arm: its two keys go in one step; the body stays turned.
    assert_eq!(app.pose_reset(Some(1)).unwrap(), 2);
    assert_eq!(app.pose_keyed(1).unwrap(), [false, false]);
    assert!(close(&app.pose_local(1).unwrap().1, &[1.0, 0.0, 0.0]), "back to its rest");
    assert!(app.pose_undo(false).unwrap());
    assert_eq!(app.pose_keyed(1).unwrap(), [true, true], "the reset undone at once");
    assert_eq!(app.pose_reset(None).unwrap(), 3);
    assert!(app.pose_set(5, Some(quarter), None).is_err());
    assert!(app.pose_set(0, None, None).is_err());
}

#[test]
fn cmd_z_on_the_pose_page_undoes_a_turned_bone_and_redo_turns_it_again() {
    use crate::app::Action;
    use crate::app::edit_owner::EditOwner;
    let t = Temp::new("keys");
    let mut app = stickman(&t);
    let id = biped_id(&app);
    app.open_link_page(crate::app::shell::LinkPage::Pose);
    app.pose_open(id).unwrap();
    assert!(!app.can_undo(), "a fresh pose has no step, and nothing behind the page is taken");
    let quarter = turn([0.0, 0.0, 1.0], 90.0);
    app.pose_set(0, Some(quarter), None).unwrap();
    // The pose is a document of its graph: its step is the graph's.
    let graph = app.pose_character().unwrap().graph;
    assert_eq!(app.edit_owner(true), Some(EditOwner::Doc(crate::app::Doc::Tag(graph))));
    assert_eq!(app.anim_step_serial(graph), app.pose_serial(), "the graph's document takes the pose's step");
    assert_eq!(app.edit_menu_text(true), "Undo Rotate body");
    // Cmd+Z and Edit > Undo run this one action.
    app.dispatch(Action::Undo);
    assert_eq!(app.pose_keyed(0).unwrap(), [false, false], "the turn undone");
    let arm = app.pose_picture().unwrap().pose.nodes[1].world.unwrap();
    assert!(close(&arm[3][..3], &[1.0, 0.0, 0.0]), "back at rest: {arm:?}");
    assert_eq!(app.edit_menu_text(false), "Redo Rotate body");
    assert!(!app.can_undo());
    // Shift+Cmd+Z.
    app.dispatch(Action::Redo);
    assert_eq!(app.pose_keyed(0).unwrap(), [true, false], "the turn back");
    let arm = app.pose_picture().unwrap().pose.nodes[1].world.unwrap();
    assert!(close(&arm[3][..3], &[0.0, 1.0, 0.0]), "turned again: {arm:?}");
    // Each kind of edit names its step.
    app.pose_reset(None).unwrap();
    assert_eq!(app.edit_menu_text(true), "Undo Reset pose");
    app.dispatch(Action::Undo);
    assert_eq!(app.edit_menu_text(true), "Undo Rotate body");
}

#[test]
fn the_stickman_mirrors_its_centre_bones_and_has_no_sides() {
    let t = Temp::new("mirror");
    let mut app = stickman(&t);
    let id = biped_id(&app);
    app.pose_open(id).unwrap();
    app.pose_set(1, Some(turn([0.0, 0.0, 1.0], 45.0)), None).unwrap();
    let e = app.pose_mirror(Some(1)).unwrap_err();
    assert!(e.to_string().contains("other side"), "{e}");
    assert_eq!(app.pose_mirror(None).unwrap(), [0, 1]);
    let (rotation, _) = app.pose_local(1).unwrap();
    assert!(same_turn(rotation, turn([0.0, 0.0, 1.0], -45.0)), "{rotation:?}");
    assert!(app.pose_undo(false).unwrap(), "the mirror is one step");
    let (rotation, _) = app.pose_local(1).unwrap();
    assert!(same_turn(rotation, turn([0.0, 0.0, 1.0], 45.0)), "{rotation:?}");
}

#[test]
fn a_preset_is_kept_under_the_data_root_and_applies_by_bone_name() {
    let t = Temp::new("preset");
    let mut app = stickman(&t);
    let id = biped_id(&app);
    app.pose_open(id).unwrap();
    assert!(app.pose_preset_save("rest").is_err(), "nothing posed");
    let raised = turn([0.0, 1.0, 0.0], -60.0);
    app.pose_set(1, Some(raised), None).unwrap();
    let saved = app.pose_preset_save("Wave").unwrap().clone();
    assert_eq!(saved.nodes.len(), 1);
    assert_eq!(saved.nodes[0].node, "arm");
    assert!(app.data_root().join(PRESETS_FILE).is_file());
    app.pose_reset(None).unwrap();
    app.pose_set(0, Some(turn([0.0, 0.0, 1.0], 10.0)), None).unwrap();
    let (bones, missing) = app.pose_preset_apply("wave").unwrap();
    assert_eq!((bones, missing.len()), (1, 0));
    assert_eq!(app.pose_keyed(0).unwrap(), [false, false], "the preset starts from rest");
    assert!(same_turn(app.pose_local(1).unwrap().0, raised));
    assert!(app.pose_undo(false).unwrap(), "applied in one step");
    assert_eq!(app.pose_keyed(0).unwrap(), [true, false]);
    assert!(app.pose_preset_apply("no such").is_err());
    // Read again from the file: the same preset.
    app.pose.presets = None;
    assert_eq!(app.pose_presets().unwrap(), std::slice::from_ref(&saved));
}

#[test]
fn the_mouth_takes_a_weight_and_refuses_one_out_of_range() {
    let t = Temp::new("mouth");
    let mut app = stickman(&t);
    assert!(app.pose_mouth(0.5).is_err(), "no character");
    let id = biped_id(&app);
    app.pose_open(id).unwrap();
    assert_eq!(app.pose_mouth(0.5).unwrap(), 0.5);
    assert!(app.pose_mouth(1.5).is_err());
    let face = app.pose_picture().unwrap();
    assert_eq!(face.weight, 0.5);
    assert!(face.pose.notes.iter().any(|n| n.contains("does not move")), "{:?}", face.pose.notes);
    // The stickman's map has no sound.
    assert!(app.pose_sounds().is_empty());
}

#[test]
fn the_pose_page_in_front_takes_cmd_z_for_the_pose() {
    use crate::app::edit_owner::EditOwner;
    use crate::app::{Action, Doc};
    let t = Temp::new("keys");
    let mut app = stickman(&t);
    let id = biped_id(&app);
    app.pose_open(id).unwrap();
    app.open_page("pose").unwrap();
    let graph = app.pose_character().unwrap().graph;
    assert_eq!(app.edit_owner(true), None, "nothing to undo yet");
    app.pose_set(0, Some(turn([0.0, 0.0, 1.0], 90.0)), None).unwrap();
    // The page's Undo, Cmd+Z and pose.undo are one step of the graph's document.
    assert_eq!(app.edit_owner(true), Some(EditOwner::Doc(Doc::Tag(graph))));
    assert_eq!(app.pose_history().unwrap(), [true, false]);
    app.perform(Action::Undo, true).unwrap();
    assert_eq!(app.pose_keyed(0).unwrap(), [false, false], "Cmd+Z took the turn back");
    assert_eq!(app.pose_history().unwrap(), [false, true]);
    app.perform(Action::Redo, true).unwrap();
    assert_eq!(app.pose_keyed(0).unwrap(), [true, false], "and Shift+Cmd+Z put it back");
}
