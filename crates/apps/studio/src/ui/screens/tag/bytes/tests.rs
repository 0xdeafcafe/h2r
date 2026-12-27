//! The bytes page on the invented weapon of `tag_tests`: speed, flags, mode
//! and two parts, each an item and a value.

use super::*;
use crate::app::tag_data_tests::{INNER, app_with_inner_data};
use crate::app::tag_doc::TagWrite;
use crate::app::tag_tests::{self, PARTS, WEAP, weap_id};

struct Temp(std::path::PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-tag-bytes-{name}-{}", std::process::id()));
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

fn weapon(name: &str) -> (App, Temp) {
    let t = Temp::new(name);
    let (app, ..) = tag_tests::app(&t.0);
    (app, t)
}

/// The page on `app`'s weapon, and the form's own state.
fn page(app: &App) -> (Bytes, PanelState) {
    let (mut b, mut panel) = (Bytes::default(), PanelState::default());
    b.sync(app.shown_tags(), weap_id(), &mut panel);
    (b, panel)
}

/// The writes asked for: where, and what.
fn writes(actions: &[Action]) -> Vec<(u32, Vec<u8>)> {
    let write = |a: &Action| match a {
        Action::Tag(TagAction::Write(TagWrite { address, bytes, .. })) => Some((*address, bytes.clone())),
        _ => None,
    };
    actions.iter().filter_map(write).collect()
}

#[test]
fn only_open_fields_show_what_is_under_them() {
    let (app, _t) = weapon("rows");
    let (b, _) = page(&app);
    let rows = |open: &[usize]| {
        let open = open.iter().copied().collect();
        tree::visible(&b.map, &open).into_iter().map(|i| b.map.nodes[i].path.clone()).collect::<Vec<_>>()
    };
    assert_eq!(rows(&[]), ["speed", "flags", "mode", "parts"]);
    assert_eq!(rows(&[3]), ["speed", "flags", "mode", "parts", "parts[0]", "parts[1]"]);
    assert_eq!(rows(&[3, 7])[5..], ["parts[1]", "parts[1].item", "parts[1].value"]);
}

#[test]
fn a_field_picked_here_is_the_forms_and_back() {
    let (app, _t) = weapon("pick");
    let doc = app.shown_tags();
    let (mut b, mut panel) = page(&app);
    assert_eq!(b.caret.span(), (0, 3), "it opens on the first field");
    b.pick_node(b.map.by_path("parts[1].value").unwrap());
    let from = PARTS - WEAP + 0xc + 8;
    assert_eq!(b.caret.span(), (from, from + 3));
    assert!(b.open.contains(&3) && b.open.contains(&7), "its list and entry open");
    b.sync(doc, weap_id(), &mut panel);
    let s = panel.selected.clone().unwrap();
    assert_eq!((s.address, s.prefix.as_str(), s.path.as_str()), (WEAP + from, "parts[1].", "parts[1].value"));
    // And a row picked in the form is picked here.
    panel.selected = Some(Selected { address: WEAP + 6, path: "mode".into(), prefix: String::new(), ..s });
    b.sync(doc, weap_id(), &mut panel);
    assert_eq!(b.caret.span(), (6, 7));
    assert_eq!(b.node, b.map.by_path("mode"));
    assert!(!b.select_path(&FieldPath::new("nothing")));
}

#[test]
fn data_is_picked_by_its_own_path() {
    let t = Temp::new("data");
    let app = app_with_inner_data(&t.0);
    let (mut b, mut panel) = page(&app);
    assert!(b.select_path(&FieldPath::new("blob#data")));
    let at = INNER - b.map.base;
    assert_eq!(b.caret.span(), (at, at + 5));
    assert_eq!(b.map.nodes[b.current().unwrap()].kind, NodeKind::Payload);
    // The form has a row for the field alone.
    b.sync(app.shown_tags(), weap_id(), &mut panel);
    assert_eq!(panel.selected.as_ref().map(|s| s.path.as_str()), Some("blob"));
    assert!(b.select_path(&FieldPath::new("blob")));
    assert_eq!(b.caret.span(), (0x30, 0x37), "where the data is, and how long");
    assert_eq!(b.holds(), Some(INNER));
}

#[test]
fn digits_go_over_the_bytes_and_the_caret_on_to_the_next() {
    let (app, _t) = weapon("type");
    let doc = app.shown_tags();
    let (mut b, _) = page(&app);
    b.pick_node(b.map.by_path("flags").unwrap());
    let was = doc.read(weap_id(), WEAP + 4, 1).unwrap()[0];
    let mut actions = Vec::new();
    // Both digits of a byte in one frame: the second keeps the first.
    b.type_over(doc, weap_id(), &[0xa, 0x5], &mut actions);
    assert_eq!(writes(&actions), [(WEAP + 4, vec![0xa0 | was & 0xf]), (WEAP + 4, vec![0xa5])]);
    assert_eq!((b.caret.at(), b.caret.span()), (5, (4, 5)), "the next byte, of the same field");
    assert_eq!(b.note, None);
}

#[test]
fn a_pointer_is_not_typed_over() {
    let (app, _t) = weapon("pointer");
    let doc = app.shown_tags();
    let (mut b, _) = page(&app);
    b.pick_node(b.map.by_path("parts").unwrap());
    let mut actions = Vec::new();
    b.type_over(doc, weap_id(), &[1], &mut actions);
    assert!(actions.is_empty());
    assert_eq!(b.note.as_deref(), Some(POINTER));
    // Nor by a write that only ends in one.
    b.write(doc, weap_id(), 6, vec![0; 4], &mut actions);
    assert!(actions.is_empty() && b.note.is_some());
}

#[test]
fn put_back_writes_the_saved_bytes() {
    let (mut app, _t) = weapon("back");
    let (mut b, mut panel) = page(&app);
    assert!(!b.changed());
    app.dispatch(Action::Tag(byte_map::write(weap_id(), WEAP, 4.0f32.to_le_bytes().to_vec(), "speed".into(), None)));
    b.sync(app.shown_tags(), weap_id(), &mut panel);
    assert!(b.changed());
    let mut actions = Vec::new();
    b.put_back(app.shown_tags(), weap_id(), &mut actions);
    assert_eq!(writes(&actions), [(WEAP, 2.5f32.to_le_bytes().to_vec())]);
}

#[test]
fn a_byte_is_in_a_run_or_is_not() {
    let runs = [(4, 2), (10, 1)];
    let found: Vec<u32> = (0..12).filter(|at| within(&runs, *at)).collect();
    assert_eq!(found, [4, 5, 10]);
    assert!(!within(&[], 0));
}

#[test]
fn the_fields_give_way_to_the_bytes_when_it_is_narrow() {
    let needs = [600.0, 330.0];
    assert_eq!(share(1400.0, needs, TREE_W), (Some(TREE_W), 16));
    assert_eq!(share(1400.0, needs, 400.0), (Some(400.0), 16), "as a drag left it");
    // Narrower, then eight bytes to a row, then no list of fields.
    assert_eq!(share(600.0 + size::PANE_GAP + 200.0, needs, TREE_W), (Some(200.0), 16));
    assert_eq!(share(700.0, needs, TREE_W), (Some(TREE_W), 8));
    assert_eq!(share(480.0, needs, TREE_W), (None, 8));
}
