//! Bones added, named, moved and linked on the invented stickman, which two
//! models and a graph with two clips share.

use std::path::PathBuf;

use anim_edit::Bone as Named;
use tags::defs::Defs;

use super::*;
use crate::api::anim::tests::anim_map_parts;
use crate::app::{Action, tag_tests};

fn rest(bones: &[(&str, i16, [f32; 3])]) -> Vec<RestBone> {
    let one = |&(name, parent, at): &(&str, i16, [f32; 3])| RestBone {
        name: Some(name.to_owned()),
        parent,
        at,
        turn: no_turn(),
    };
    bones.iter().map(one).collect()
}

fn named(name: &str) -> Named {
    Named::Name(name.to_owned())
}

fn add(name: &str, parent: &str, at: [f32; 3]) -> BoneEdit {
    BoneEdit::Add { name: name.to_owned(), parent: named(parent), at, turn: no_turn() }
}

#[test]
fn each_list_is_where_the_tag_has_it() {
    for list in [&MODE, &HLMT, &JMAD, &COLL, &PHMO] {
        let group = String::from_utf8_lossy(&list.group).into_owned();
        let root = Defs::builtin().group(FourCC(list.group)).unwrap();
        assert_eq!(root.field("nodes").map(|f| f.offset), Some(list.at.0), "{group}");
        let bone = root.child("nodes").unwrap();
        assert_eq!(bone.size as usize, list.at.1, "{group}");
        for (field, at) in [("name", 0), list.parent, list.child, list.next] {
            assert_eq!(bone.field(field).map(|f| f.offset as usize), Some(at), "{group} {field}");
        }
    }
}

#[test]
fn a_bone_hangs_after_its_parents_last_and_is_found_again() {
    let link = |parent, child, next| Links { parent, child, next };
    // 0 has 1 and 2 under it; 3 is new.
    let mut rows = vec![link(-1, 1, -1), link(0, -1, 2), link(0, -1, -1), link(-1, -1, -1)];
    assert_eq!(hang(&rows, 3, 1), Ok((true, 1)), "1 has none: it is the first");
    assert_eq!(hang(&rows, 3, 0), Ok((false, 2)), "after 2, the last");
    assert_eq!(before(&rows, 3), None);
    rows[2].next = 3;
    assert_eq!(before(&rows, 3), Some((false, 2)));
    assert_eq!(before(&rows, 1), Some((true, 0)));
    rows[3].next = 1;
    assert!(hang(&rows, 9, 0).unwrap_err().contains("go round"));
}

#[test]
fn a_bone_takes_what_is_under_it_along() {
    let body = rest(&[("body", -1, [0.0; 3]), ("arm", 0, [1.0, 0.0, 0.0]), ("leg", 0, [0.0; 3]), ("hand", 1, [1.0, 0.0, 0.0])]);
    assert_eq!(under(&body, 1), [1, 3]);
    assert_eq!(under(&body, 0), [0, 1, 2, 3]);
    let stands = stand(&body);
    assert_eq!(stands[3].1, [2.0, 0.0, 0.0]);
    assert_eq!(undone(&stands[3]).position, [-2.0, 0.0, 0.0]);
}

#[test]
fn a_name_is_plain_and_the_bones_own() {
    let body = rest(&[("body", -1, [0.0; 3])]);
    assert_eq!(good_name(&body, "l_hand", None), Ok(()));
    assert_eq!(good_name(&body, "Body", Some(0)), Ok(()), "its own name in another case");
    for (name, why) in [("", "needs a name"), ("BODY", "already"), (" tail", "plain"), ("k\u{e9}", "plain"), (&"n".repeat(32), "plain")] {
        let e = good_name(&body, name, None).unwrap_err();
        assert!(e.contains(why), "{name:?}: {e}");
    }
}

#[test]
fn an_edit_reads_from_its_words_and_names_its_step() {
    let body = rest(&[("body", -1, [0.0; 3])]);
    let read = |v: Value| serde_json::from_value::<BoneEdit>(v);
    let new = read(json!({"do": "add", "name": "tail", "parent": 0})).unwrap();
    assert_eq!(new, BoneEdit::Add { name: "tail".into(), parent: Named::Number(0), at: [0.0; 3], turn: no_turn() });
    assert!(read(json!({"do": "move", "bone": "body", "to": [0, 0, 0]})).is_err());
    assert_eq!(label(&[new.clone()], &body), "Add bone tail");
    let go = BoneEdit::Remove { bone: Named::Number(0) };
    assert_eq!(label(&[go.clone()], &body), "Remove bone body");
    assert_eq!(label(&[new, go], &body), "2 bone edits");
}

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-bones-{tag}-{}", std::process::id()));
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

fn open(t: &Temp) -> App {
    let map = anim_map_parts(true, true, &["gun"], &|_, _| ());
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, map, tags::registry::Registry::builtin());
    app.dispatch(Action::SetAllowGrowth(true));
    app
}

fn tag(app: &App, group: &[u8; 4], name: &str) -> TagId {
    let found = app.shown_tags().tags().iter().find(|t| t.group.0 == *group && t.name == name);
    found.unwrap_or_else(|| panic!("no {name}")).id
}

const STICKMAN: &str = r"invented\stickman";

/// How many bones each clip says it is for.
fn clip_counts(app: &App) -> Vec<u8> {
    let graph = tag(app, b"jmad", STICKMAN);
    let root = app.list_root(graph, &JMAD).unwrap();
    app.entries(graph, root + CLIPS.0, CLIPS.1).unwrap().iter().map(|(_, b)| b[CLIP_BONES]).collect()
}

#[test]
fn a_new_bone_is_in_every_list_of_every_model_that_shares_them() {
    let t = Temp::new("add");
    let mut app = open(&t);
    let mode = tag(&app, b"mode", STICKMAN);
    let kin = app.bone_kin(mode, 2).unwrap();
    let mut want: Vec<TagId> = [(b"mode", STICKMAN), (b"jmad", STICKMAN), (b"hlmt", STICKMAN), (b"hlmt", r"invented\gun")]
        .into_iter()
        .map(|(g, n)| tag(&app, g, n))
        .collect();
    want.sort_unstable();
    assert_eq!(kin.keys().copied().collect::<Vec<_>>(), want);

    let done = app.edit_bones(mode, &[add("hand", "arm", [0.5, 0.0, 0.0])], None).unwrap();
    assert_eq!(done, ["Add hand under arm"]);
    for (&tag, list) in &kin {
        let rows = app.list_links(tag, list).unwrap();
        assert_eq!(rows.len(), 3, "{}", list.what);
        assert_eq!(rows[2], Links { parent: 1, child: -1, next: -1 }, "{}", list.what);
        assert_eq!(rows[1].child, 2, "{}", list.what);
    }
    assert_eq!(clip_counts(&app), [3, 3]);
    let bones = app.rest_bones(mode).unwrap();
    assert_eq!(bones[2], RestBone { name: Some("hand".into()), parent: 1, at: [0.5, 0.0, 0.0], turn: no_turn() });
    let root = app.model_root(mode).unwrap();
    let rows = app.entries(mode, root + NODES.0, NODES.1).unwrap();
    assert_eq!(floats::<3>(&rows[2].1, 0x50), [-1.5, 0.0, 0.0], "the way back from where it stands");

    // One step, which undo takes back from every tag.
    assert!(app.shown_tags_mut().undo().is_some());
    for (&tag, list) in &kin {
        assert_eq!(app.list_links(tag, list).unwrap().len(), 2, "{}", list.what);
    }
    assert_eq!(clip_counts(&app), [2, 2]);
    assert!(app.shown_tags_mut().undo().is_none());
}

#[test]
fn a_new_bone_is_in_its_parents_arm() {
    let t = Temp::new("arms");
    let mut app = open(&t);
    let (mode, graph) = (tag(&app, b"mode", STICKMAN), tag(&app, b"jmad", STICKMAN));
    let arms = |app: &App| {
        let root = app.list_root(graph, &JMAD).unwrap();
        ARMS.map(|at| u32_of(&app.shown_tags().read(graph, root + at, 4).unwrap(), 0))
    };
    let root = app.list_root(graph, &JMAD).unwrap();
    let words = vec![(root + ARMS[0], 0b10_u32.to_le_bytes()), (root + ARMS[1], 0b01_u32.to_le_bytes())];
    app.shown_tags_mut().write_words(graph, "arms".into(), words).unwrap();
    app.edit_bones(mode, &[add("hand", "arm", [0.0; 3])], None).unwrap();
    assert_eq!(arms(&app), [0b110, 0b001]);
    app.edit_bones(mode, &[BoneEdit::Remove { bone: named("hand") }], None).unwrap();
    assert_eq!(arms(&app), [0b010, 0b001]);
}

#[test]
fn a_linked_bone_stays_where_it_is() {
    let t = Temp::new("link");
    let mut app = open(&t);
    let mode = tag(&app, b"mode", STICKMAN);
    let quarter = [0.0, 0.0, std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2];
    let edits = [
        add("hand", "arm", [0.5, 0.0, 0.0]),
        BoneEdit::Move { bone: named("arm"), at: None, turn: Some(quarter) },
    ];
    app.edit_bones(mode, &edits, None).unwrap();
    let was = stand(&app.rest_bones(mode).unwrap())[2];
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
    assert!(near(was.1, [1.0, 0.5, 0.0]), "it went round with the arm: {was:?}");
    let link = |bone: &str, parent: &str| BoneEdit::Link { bone: named(bone), parent: named(parent) };
    app.edit_bones(mode, &[link("hand", "body")], None).unwrap();
    let bones = app.rest_bones(mode).unwrap();
    assert_eq!(bones[2].parent, 0);
    assert!(near(bones[2].at, was.1) && near(stand(&bones)[2].1, was.1), "{bones:?}");
    let rows = app.list_links(mode, &MODE).unwrap();
    assert_eq!((rows[1].child, rows[1].next), (-1, 2), "the body's last now");

    for (edit, why) in [
        (link("body", "arm"), "is the root"),
        (link("hand", "hand"), "is under"),
        (link("hand", "body"), "already"),
        (link("tail", "body"), "tail"),
    ] {
        let e = app.edit_bones(mode, &[edit], None).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}

#[test]
fn a_drag_of_a_bone_is_one_step() {
    let t = Temp::new("drag");
    let mut app = open(&t);
    let mode = tag(&app, b"mode", STICKMAN);
    let mark = app.shown_tags().undo_len();
    for x in [1.1, 1.2, 1.3] {
        let to = BoneEdit::Move { bone: named("arm"), at: Some([x, 0.0, 0.0]), turn: None };
        app.edit_bones(mode, &[to], Some(mark)).unwrap();
    }
    assert_eq!(app.rest_bones(mode).unwrap()[1].at, [1.3, 0.0, 0.0]);
    assert_eq!(app.shown_tags().undo_len(), mark + 1);
    app.shown_tags_mut().undo();
    assert_eq!(app.rest_bones(mode).unwrap()[1].at, [1.0, 0.0, 0.0]);
}

#[test]
fn only_a_bone_nothing_uses_goes() {
    let t = Temp::new("remove");
    let mut app = open(&t);
    let mode = tag(&app, b"mode", STICKMAN);
    let go = |name: &str| BoneEdit::Remove { bone: named(name) };
    let e = app.edit_bones(mode, &[go("arm")], None).unwrap_err();
    assert!(e.contains("came with the character"), "{e}");
    app.edit_bones(mode, &[add("hand", "arm", [0.5, 0.0, 0.0])], None).unwrap();

    let grip = MarkerEdit::Add { name: "grip".into(), bone: named("hand"), at: [0.0; 3], turn: no_turn(), scale: 0.0, region: -1, permutation: -1 };
    app.edit_model_markers(mode, &[grip]).unwrap();
    let e = app.edit_bones(mode, &[go("hand")], None).unwrap_err();
    assert!(e.contains("grip"), "{e}");
    app.shown_tags_mut().undo();

    let follow = BoneEdit::Follow { section: 1, bone: named("hand") };
    let e = app.edit_bones(mode, std::slice::from_ref(&follow), None).unwrap_err();
    assert!(e.contains("weight them"), "{e}");
    app.rig_field(mode, "sections[1].rigid_node_index", &json!(0)).unwrap();
    app.edit_bones(mode, &[follow], None).unwrap();
    let e = app.edit_bones(mode, &[go("hand")], None).unwrap_err();
    assert!(e.contains("section 1 follows hand"), "{e}");
    app.shown_tags_mut().undo();

    app.edit_bones(mode, &[go("hand")], None).unwrap();
    assert_eq!(app.rest_bones(mode).unwrap().len(), 2);
    assert_eq!(clip_counts(&app), [2, 2]);
    assert_eq!(app.list_links(mode, &MODE).unwrap()[1].child, -1);

    // A refused edit takes the ones before it out too.
    let both = [add("hand", "arm", [0.5, 0.0, 0.0]), add("HAND", "arm", [0.0; 3])];
    let e = app.edit_bones(mode, &both, None).unwrap_err();
    assert!(e.starts_with("edit 1: ") && e.contains("already"), "{e}");
    assert_eq!(app.rest_bones(mode).unwrap().len(), 2);
}
