//! Clipboard round trips on two invented weapons with two levels of lists,
//! an opaque payload, a function, and references below the second list.
use super::*;
use crate::app::tag_tests;
use crate::play::testing::Temp;
use scenario_edit::fixture::{self, META, META_FILE, id, put};
use tags::effects::function::FunctionType;
use tags::registry::Registry;

fn transition(k: usize) -> Vec<u8> {
    let mut blob = vec![0; FunctionType::Transition.blob_len().unwrap()];
    blob[0] = 2;
    blob[8..12].copy_from_slice(&(1.0 + k as f32).to_le_bytes());
    blob[12] = 0xfe; // Preserve uninterpreted header bytes too.
    blob
}

fn weapons(t: &Temp, other_map: bool) -> App {
    static REGISTRY: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = REGISTRY.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "clipboard",
            "group weap 0x10
  0x0 block parts 0x14 align 4
    0x0 block bones 0xc align 4
      0x0 block keys 0x18 align 4
        0x0 data curve align 4 view=function
        0x8 tagref target groups=weap
        0x10 datum alternate
        0x14 string label
      0x8 u32 number
    0x8 data blob align 4
    0x10 u32 value
  0x8 pad 8
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    });
    let mut b = fixture::fixture_with_spare_weapon();
    if other_map {
        fixture::tag_names(
            &mut b,
            b"globals\0levels\\test\\fixture\0objects\\test\\other\0objects\\test\\blaster\0",
        );
    }
    let base = META_FILE + 0x1100;
    let pair = |b: &mut [u8], offset: usize, count: u32, to: usize| {
        put(b, base + offset, count);
        put(b, base + offset + 4, META + 0x1100 + to as u32);
    };
    pair(&mut b, 0, 2, 0x10);
    for k in 0..2usize {
        let (part, bone, key) = (0x10 + k * 0x14, 0x40 + k * 0x10, 0x60 + k * 0x20);
        pair(&mut b, part, 1, bone);
        pair(&mut b, part + 8, 3, 0xa0 + k * 0x10);
        put(&mut b, base + part + 0x10, 77 + k as u32);
        pair(&mut b, bone, 1, key);
        put(&mut b, base + bone + 8, 11 + k as u32);
        let data = transition(k);
        let curve = 0x200 + k * 0x40;
        pair(&mut b, key, data.len() as u32, curve);
        b[base + curve..base + curve + data.len()].copy_from_slice(&data);
        put(&mut b, base + key + 8, map::FourCC(*b"weap").as_u32());
        put(&mut b, base + key + 12, id(2).0);
        put(&mut b, base + key + 16, id(3).0);
        put(&mut b, base + key + 20, 0);
        let blob = base + 0xa0 + k * 0x10;
        b[blob..blob + 3].copy_from_slice(&[0xfe, 0, k as u8]);
    }
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, b, registry);
    app.dispatch(Action::SetAllowGrowth(true));
    app
}

fn source(i: u32) -> Source {
    Source::Element {
        tag: id(2),
        path: format!("parts[{i}]"),
    }
}

fn over(i: u32) -> PasteTo {
    PasteTo::Over {
        tag: id(2),
        path: format!("parts[{i}]"),
    }
}

fn entry(app: &App, tag: TagId, i: u32) -> Entry {
    let list = structure::list(&app.tags, tag, "parts").unwrap();
    assert!(i < list.count);
    Entry::read(&app.tags, tag, list.address + i * list.child.size, &list.child).unwrap()
}

// Compare every byte, including the original addresses when undoing.
// After relocation only the four addresses can differ.
fn bytes(app: &App, tag: TagId, i: u32, relocated: bool) -> Vec<u8> {
    let list = structure::list(&app.tags, tag, "parts").unwrap();
    let part = list.address + i * list.child.size;
    let mut out = Vec::new();
    let mut read = |at, len, pairs: &[usize]| {
        let mut b = app.tags.read(tag, at, len).unwrap();
        if relocated {
            for p in pairs {
                b[p + 4..p + 8].fill(0);
            }
        }
        out.extend(b);
    };
    let child = |at| app.tags.pair(tag, at).unwrap().1;
    let bone = child(part);
    let key = child(bone);
    read(part, 0x14, &[0, 8]);
    read(bone, 0xc, &[0]);
    read(key, 0x18, &[0]);
    read(child(part + 8), 3, &[]);
    let (n, curve, _) = crate::fields::curve::function(&app.tags, tag, key).unwrap();
    read(curve, n, &[]);
    out
}

#[test]
fn cut_then_paste_restores_two_levels_and_all_payload_bytes() {
    let t = Temp::new("clip-cut-tree");
    let mut app = weapons(&t, false);
    let original = bytes(&app, id(2), 0, false);
    let expected = bytes(&app, id(2), 0, true);
    let second = bytes(&app, id(2), 1, false);
    app.clip_cut(&source(0)).unwrap();
    assert_eq!(bytes(&app, id(2), 0, false), second);
    let text = app.take_clipboard_text().unwrap();
    assert_eq!(Clip::from_text(&text), app.clip().unwrap().clone());
    app.interact.clear();
    let mark = app.tags.undo_len();
    app.clip_paste(
        &PasteTo::Element {
            tag: id(2),
            path: "parts[0]".into(),
        },
        Some(&text),
    )
    .unwrap();
    assert_eq!(app.tags.undo_len(), mark + 1);
    assert_eq!(bytes(&app, id(2), 0, true), expected);
    assert_eq!(bytes(&app, id(2), 1, false), second);
    app.dispatch(Action::Undo);
    assert_eq!(structure::list(&app.tags, id(2), "parts").unwrap().count, 1);
    assert_eq!(bytes(&app, id(2), 0, false), second);
    app.dispatch(Action::Undo);
    assert_eq!(bytes(&app, id(2), 0, false), original);
}

#[test]
fn paste_over_replaces_children_independently_and_undo_restores_the_original_pairs() {
    let t = Temp::new("clip-over-tree");
    let mut app = weapons(&t, false);
    let old = bytes(&app, id(2), 1, false);
    let expected = bytes(&app, id(2), 0, true);
    app.clip_copy(&source(0)).unwrap();
    let mark = app.tags.undo_len();
    app.clip_paste(&over(1), None).unwrap();
    assert_eq!(app.tags.undo_len(), mark + 1);
    assert_eq!(bytes(&app, id(2), 1, true), expected);
    for field in ["bones", "bones[0].keys", "bones[0].keys[0].curve", "blob"] {
        let address = |i| {
            let (at, _, f) = tag_api::resolve(&app.tags, id(2), &format!("parts[{i}].{field}")).unwrap();
            app.tags.pair(id(2), at + f.offset).unwrap().1
        };
        assert_ne!(address(0), address(1), "{field}");
    }
    app.dispatch(Action::Undo);
    assert_eq!(bytes(&app, id(2), 1, false), old);
    assert!(app.tags.grown_trees().is_empty());
}

#[test]
fn a_whole_list_pastes_into_another_tag_and_undo_removes_the_tree() {
    let t = Temp::new("clip-other-tag");
    let mut app = weapons(&t, false);
    app.clip_copy(&Source::Field {
        tag: id(2),
        path: "parts".into(),
    })
    .unwrap();
    let clip = app.take_clipboard_text().unwrap();
    app.interact.clear();
    let to = PasteTo::Field {
        tag: id(3),
        path: "parts".into(),
    };
    app.clip_paste(&to, Some(&clip)).unwrap();
    for i in 0..2 {
        assert_eq!(bytes(&app, id(3), i, true), bytes(&app, id(2), i, true));
    }
    assert_eq!(app.tags.grown_trees().len(), 1);
    app.dispatch(Action::Undo);
    assert_eq!(structure::list(&app.tags, id(3), "parts").unwrap().count, 0);
    assert!(!app.tags.has_edits());
}

#[test]
fn foreign_entries_resolve_nested_names_and_report_missing_targets() {
    let t = Temp::new("clip-map-source");
    let mut a = weapons(&t, false);
    let field = "parts[0].bones[0].keys[0].label";
    let (at, _, f) = tag_api::resolve(&a.tags, id(2), field).unwrap();
    a.tags.set_string(id(2), at + f.offset, "new_marker", field).unwrap();
    a.clip_copy(&Source::Elements {
        tag: id(2),
        path: "parts".into(),
        indices: vec![0],
    })
    .unwrap();
    let mut envelope = a.clip().unwrap().to_json();
    envelope["from"]["map"] = json!("foreign");
    let other = Temp::new("clip-map-destination");
    let mut b = weapons(&other, true);
    let old = bytes(&b, id(2), 1, false);
    let note = b.clip_paste(&over(1), Some(&envelope.to_string())).unwrap();
    assert!(
        note.contains("parts[1].bones[0].keys[0].alternate") && note.contains("kit"),
        "{note}"
    );
    let (key, _, _) = tag_api::resolve(&b.tags, id(2), "parts[1].bones[0].keys[0].label").unwrap();
    assert_eq!(b.tags.read(id(2), key + 12, 4).unwrap(), id(3).0.to_le_bytes());
    assert_eq!(b.tags.read(id(2), key + 16, 4).unwrap(), u32::MAX.to_le_bytes());
    assert_eq!(
        b.tags.read(id(2), key + 20, 4).unwrap(),
        b.tags.string_id("new_marker").unwrap().to_le_bytes()
    );
    let (n, curve) = b.tags.pair(id(2), key).unwrap();
    assert_eq!(b.tags.read(id(2), curve, n).unwrap(), transition(0));
    b.dispatch(Action::Undo);
    assert_eq!(bytes(&b, id(2), 1, false), old);
    assert!(b.tags.string_id("new_marker").is_none());
}

#[test]
fn a_missing_tree_or_refused_growth_never_leaves_a_partial_replacement() {
    let t = Temp::new("clip-incomplete");
    let mut app = weapons(&t, false);
    let before = entry(&app, id(2), 1);
    app.clip_copy(&source(0)).unwrap();
    let mut old = app.clip().unwrap().to_json();
    old.as_object_mut().unwrap().remove("contents");
    let mark = app.tags.undo_len();
    assert!(app.clip_paste(&over(1), Some(&old.to_string())).unwrap_err().contains("missing"));
    app.clip_copy(&source(0)).unwrap();
    app.dispatch(Action::SetAllowGrowth(false));
    assert!(app.clip_paste(&over(1), None).is_err());
    assert_eq!(entry(&app, id(2), 1), before);
    assert_eq!(app.tags.undo_len(), mark);
}

#[test]
fn pasting_empty_children_removes_the_old_children_and_undo_restores_them() {
    let t = Temp::new("clip-empty-tree");
    let mut app = weapons(&t, false);
    let old = bytes(&app, id(2), 1, false);
    app.structure(structure::Command {
        tag: id(2),
        path: "parts".into(),
        op: structure::Op::Block(BlockOp::Add),
    })
    .unwrap();
    app.clip_copy(&source(2)).unwrap();
    let rev = app.tags.shape_rev();
    app.clip_paste(&over(1), None).unwrap();
    assert!(app.tags.shape_rev() > rev);
    assert_eq!(entry(&app, id(2), 1), entry(&app, id(2), 2));
    app.dispatch(Action::Undo);
    assert_eq!(bytes(&app, id(2), 1, false), old);
}
