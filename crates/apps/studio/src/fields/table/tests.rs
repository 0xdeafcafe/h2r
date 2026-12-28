//! The element table and the list commands on the invented weapon grown
//! to 900 parts, on a weapon whose parts hold a nested list, and on the
//! structure BSP fixture's full list (`app/tag_tests.rs`).
use std::path::PathBuf;
use std::sync::Arc;

use map::TagId;
use scenario_edit::fixture::{META_FILE, put};
use serde_json::json;
use tags::registry::Registry;

use super::*;
use crate::App;
use crate::app::tag_doc::{self, TAG_READS};
use crate::app::tag_structure::{self as structure, Command, Copied, Op};
use crate::app::tag_tests::{self, WEAP};
use crate::app::{Action, BlockOp};

/// The weapon with a `favourite` part (an index into `parts`) and parts
/// of three one-value fields, none of them a title.
fn indexed_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "table",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 i16 favourite -- E index into parts
  0x8 block parts 0xc align 4
    0x0 u32 frames
    0x4 f32 weight
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// The weapon whose parts each hold a list of bones.
fn nested_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "nested",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 block parts 0xc align 4
    0x0 block bones 0x4 align 4
      0x0 u32 bone
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2studio-table-{tag}-{}", std::process::id()));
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

fn weap() -> TagId {
    tag_tests::weap_id()
}

fn parts(app: &App, path: &str) -> (row::List, Arc<Layout>, u32) {
    let l = structure::list(&app.tags, weap(), path).unwrap();
    let list = row::List { count: l.count, address: l.address, capacity: l.capacity };
    (list, l.child, l.pair)
}

fn set(app: &mut App, path: &str, v: serde_json::Value) {
    let a = tag_api::set_field(&app.tags, weap(), path, &v).unwrap();
    app.dispatch(Action::Tag(a));
}

fn get(app: &App, path: &str) -> serde_json::Value {
    let (at, _, f) = tag_api::resolve(&app.tags, weap(), path).unwrap();
    tag_api::value(&app.tags, weap(), at, &f)
}

fn reads() -> u64 {
    TAG_READS.with(|n| n.get())
}

/// The invented weapon with its parts grown to 900 elements.
fn nine_hundred(t: &Temp) -> App {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map_at_end(), indexed_registry());
    app.dispatch(Action::SetAllowGrowth(true));
    let (_, child, pair) = parts(&app, "parts");
    while app.tags.pair(weap(), pair).unwrap().0 < 900 {
        app.tags.block_op(weap(), pair, &child, &BlockOp::Add).unwrap();
    }
    app
}

#[test]
fn a_list_opens_by_its_count() {
    assert_eq!(Opens::of(0), Opens::Empty);
    assert_eq!(Opens::of(1), Opens::Element);
    assert_eq!(Opens::of(2), Opens::List);
    assert_eq!(Opens::of(19_365).id(), "list");
}

#[test]
fn fixed_names_are_an_editable_title_column() {
    let t = Temp::new("nine-names");
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("names", "\
group weap 0x10
  0x0 unknown 0x8
  0x8 block parts 0x20 align 4
    0x0 char[32] behavior_name
").unwrap();
        Registry::build(&schema, &defs)
    });
    let mut src = tag_tests::map_at_end();
    put(&mut src, META_FILE + 0x1108, 1);
    src[META_FILE + 0x1110..META_FILE + 0x1130].fill(0);
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, src, registry);
    app.dispatch(Action::SetAllowGrowth(true));
    let (_, child, pair) = parts(&app, "parts");
    for _ in 1..9 {
        app.tags.block_op(weap(), pair, &child, &BlockOp::Add).unwrap();
    }
    let (list, child, pair) = parts(&app, "parts");
    set(&mut app, "parts[8].behavior_name", json!("007"));
    assert_eq!(default_columns(&child), ["behavior_name"]);
    assert!(name_column(&child, &child.fields));
    assert!(editable(&child.fields[0]));
    let view = View { filter: "=007".into(), ..View::default() };
    let p = page(&app.tags, weap(), pair, &list, &child, &view, 0, 9);
    assert_eq!(p.columns, ["behavior_name"]);
    assert_eq!(p.matched, 1);
    assert_eq!(p.lines[0].index, 8);
    assert_eq!(p.lines[0].title, "007");
    assert_eq!(p.lines[0].cells, [json!("007")]);
    let p = page(&app.tags, weap(), pair, &list, &child, &View::default(), 0, 1);
    assert_eq!(p.lines[0].title, "0", "index for an empty name");
}

#[test]
fn only_the_rows_shown_are_built() {
    let t = Temp::new("visible");
    let app = nine_hundred(&t);
    let (list, child, pair) = parts(&app, "parts");
    assert_eq!(list.count, 900);
    let view = View::default();
    let titles = titles::of_list(&app.tags, weap(), pair, &list, &child);
    let before = reads();
    let all = order(&app.tags, weap(), &list, &child, &titles, &view);
    assert_eq!(all.len(), 900);
    assert_eq!(reads(), before, "no filter, no sort: the order reads nothing");

    let before = reads();
    let p = page(&app.tags, weap(), pair, &list, &child, &view, 892, 8);
    let spent = reads() - before;
    assert_eq!(p.lines.iter().map(|l| l.index).collect::<Vec<_>>(), (892..900).collect::<Vec<_>>());
    assert_eq!((p.count, p.matched), (900, 900));
    assert_eq!(p.columns, ["frames", "weight", "value"]);
    assert!(spent < 100, "a page of 8 read {spent} times, not 900 elements' worth");
}

#[test]
fn the_box_jumps_to_the_last_index_and_refuses_past_it() {
    assert_eq!(jump(" 899 ", 900), Ok(899));
    assert_eq!(jump("900", 900), Err("type an index from 0 to 899".to_owned()));
    assert_eq!(jump("x", 900), Err("type an index from 0 to 899".to_owned()));
    assert_eq!(jump("0", 0), Err("the list has no elements".to_owned()));
    let t = Temp::new("jump");
    let app = nine_hundred(&t);
    let (list, child, pair) = parts(&app, "parts");
    let p = page(&app.tags, weap(), pair, &list, &child, &View::default(), 899, 8);
    assert_eq!(p.lines.len(), 1);
    assert_eq!(p.lines[0].index, 899);
    assert!(p.lines[0].changed, "a grown element is a change");
}

#[test]
fn the_filter_counts_its_matches_and_a_value_matches_by_equals() {
    let t = Temp::new("filter");
    let mut app = nine_hundred(&t);
    set(&mut app, "parts[899].value", json!(4242));
    set(&mut app, "parts[3].weight", json!(0.65));
    let (list, child, pair) = parts(&app, "parts");
    let mut view = View { filter: "=4242".into(), ..View::default() };
    let p = page(&app.tags, weap(), pair, &list, &child, &view, 0, 50);
    assert_eq!((p.matched, p.lines[0].index), (1, 899));
    view.filter = "=0.65".into();
    let p = page(&app.tags, weap(), pair, &list, &child, &view, 0, 50);
    assert_eq!(p.lines.iter().map(|l| l.index).collect::<Vec<_>>(), [3]);
    assert!(matches("=0.65", 3, "", &["0.6499999761581421".into()]));
    assert!(!matches("=0.65", 3, "", &["0.7".into()]));
    assert!(matches("kit 3", 3, "scope kit", &[]));
}

#[test]
fn a_sort_is_a_view_and_keeps_the_real_indices() {
    let t = Temp::new("sort");
    let mut app = nine_hundred(&t);
    set(&mut app, "parts[899].value", json!(4242));
    let (list, child, pair) = parts(&app, "parts");
    let view = View {
        sort: Some(Sort { by: SortBy::Field("value".into()), descending: true }),
        ..View::default()
    };
    let p = page(&app.tags, weap(), pair, &list, &child, &view, 0, 3);
    assert_eq!(p.lines.iter().map(|l| l.index).collect::<Vec<_>>(), [899, 1, 0]);
    assert_eq!(p.lines[0].cells[2], json!(4242));
    let bytes = app.tags.read(weap(), list.address, list.count * child.size).unwrap();
    let again = page(&app.tags, weap(), pair, &list, &child, &View::default(), 0, 1);
    assert_eq!(again.lines[0].index, 0, "the list's own order is unchanged");
    assert_eq!(app.tags.read(weap(), list.address, list.count * child.size).unwrap(), bytes);
}

#[test]
fn equal_titles_are_told_apart_by_the_first_field_that_differs() {
    let t = Temp::new("titles");
    let (mut app, ..) = tag_tests::app_titled(&t.0);
    set(&mut app, "parts[1].value", json!(7));
    let (list, child, _) = parts(&app, "parts");
    let titles = titles::read(&app.tags, weap(), &list, &child);
    let (a, b) = (titles[0].clone().unwrap(), titles[1].clone().unwrap());
    assert!(a.starts_with("7 \u{b7} item[") && b.starts_with("7 \u{b7} item["), "{a} / {b}");
    assert_ne!(a, b);
}

#[test]
fn a_duplicate_copies_its_nested_list() {
    let t = Temp::new("deep");
    let mut src = tag_tests::map_at_end();
    // Both parts' bones lists empty.
    let p = META_FILE + 0x1100 + 0x10;
    for at in [p, p + 4, p + 0xc, p + 0x10] {
        put(&mut src, at, 0);
    }
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, src, nested_registry());
    app.dispatch(Action::SetAllowGrowth(true));
    let run = |app: &mut App, path: &str, op: BlockOp| {
        structure::apply(&mut app.tags, &Command { tag: weap(), path: path.into(), op: Op::Block(op) })
    };
    run(&mut app, "parts", BlockOp::Remove(1)).unwrap();
    run(&mut app, "parts[0].bones", BlockOp::Add).unwrap();
    run(&mut app, "parts[0].bones", BlockOp::Add).unwrap();
    set(&mut app, "parts[0].bones[0].bone", json!(11));
    set(&mut app, "parts[0].bones[1].bone", json!(12));

    let l = structure::list(&app.tags, weap(), "parts").unwrap();
    assert_eq!((l.count, l.capacity), (1, 2));
    let plan = structure::copy_plan(&app.tags, weap(), &l, 0).unwrap();
    assert_eq!(plan, Copied { lists: 1, elements: 2, data: 0 });
    assert_eq!(plan.words().as_deref(), Some("copies 1 list, 2 elements"));
    let steps = app.tags.undo_len();
    let done = run(&mut app, "parts", BlockOp::Duplicate(0)).unwrap();
    assert_eq!((done.count, done.index, done.copied), (2, Some(1), plan));
    assert_eq!(app.tags.undo_len(), steps + 1, "one undo step");
    assert_eq!(get(&app, "parts[1].value"), get(&app, "parts[0].value"));
    assert_eq!(get(&app, "parts[1].bones[0].bone"), json!(11));
    assert_eq!(get(&app, "parts[1].bones[1].bone"), json!(12));
    let bones = |i: u32| structure::list(&app.tags, weap(), &format!("parts[{i}].bones")).unwrap();
    assert_ne!(bones(0).address, bones(1).address, "the copy's list is its own");
    set(&mut app, "parts[1].bones[0].bone", json!(99));
    assert_eq!(get(&app, "parts[0].bones[0].bone"), json!(11));

    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(structure::list(&app.tags, weap(), "parts").unwrap().count, 1);
}

#[test]
fn a_full_list_disables_add_with_its_reason_and_changes_nothing() {
    let (bytes, [first, ..]) = tag_tests::bsp_fixture();
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let mut doc = crate::app::TagDoc::default();
    doc.load(&mut map).unwrap();
    doc.allow_growth = true;
    let l = structure::list(&doc, first, "weather_polyhedra").unwrap();
    assert!(structure::is_full(&doc, first, &l));
    assert_eq!(
        structure::refusal(&doc, first, &l, &Op::Block(BlockOp::Add)).as_deref(),
        Some(tag_doc::BSP_GROWTH_REFUSAL)
    );
    assert_eq!(
        structure::count_words(l.count, l.capacity),
        "2 of 2"
    );
    let before = doc.read(first, l.address, l.count * l.child.size).unwrap();
    let steps = doc.undo_len();
    let cmd = Command { tag: first, path: "weather_polyhedra".into(), op: Op::Block(BlockOp::Add) };
    assert_eq!(structure::apply(&mut doc, &cmd), Err(tag_doc::BSP_GROWTH_REFUSAL.to_owned()));
    assert_eq!(doc.undo_len(), steps);
    assert_eq!(doc.pair(first, l.pair).unwrap().0, 2);
    assert_eq!(doc.read(first, l.address, l.count * l.child.size).unwrap(), before);
}

#[test]
fn a_delete_renumbers_the_index_fields_in_one_undo_step() {
    let t = Temp::new("renumber");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map(), indexed_registry());
    set(&mut app, "favourite", json!(1));
    let refs = structure::index_refs(&app.tags, weap(), "parts");
    assert_eq!(refs.len(), 1);
    assert_eq!((refs[0].path.as_str(), refs[0].address, refs[0].value), ("favourite", WEAP + 6, 1));
    let remove = Op::Block(BlockOp::Remove(0));
    assert_eq!(
        structure::renumber_preview(&refs, &remove, 2).as_deref(),
        Some("1 index field renumbers: favourite")
    );
    assert!(structure::renumber_preview(&refs, &Op::Block(BlockOp::Remove(1)), 2).is_some());
    assert_eq!(structure::renumber_preview(&refs, &Op::Block(BlockOp::Add), 2), None);

    let steps = app.tags.undo_len();
    let done = structure::apply(&mut app.tags, &Command { tag: weap(), path: "parts".into(), op: remove }).unwrap();
    assert_eq!((done.count, done.renumbered), (1, 1));
    assert_eq!(get(&app, "favourite"), json!(0), "it follows its element down");
    assert_eq!(app.tags.undo_len(), steps + 1, "the delete and the renumber are one step");
    app.dispatch(Action::Undo);
    assert_eq!(get(&app, "favourite"), json!(1));
    assert_eq!(app.tags.pair(weap(), WEAP + 8).unwrap().0, 2);

    // The element it named is deleted: a signed index becomes none.
    let cmd = Command { tag: weap(), path: "parts".into(), op: Op::Block(BlockOp::Remove(1)) };
    structure::apply(&mut app.tags, &cmd).unwrap();
    assert_eq!(get(&app, "favourite"), json!(-1));
}

fn run(app: &mut App, op: Op) -> Result<structure::Outcome, String> {
    structure::apply(&mut app.tags, &Command { tag: weap(), path: "parts".into(), op })
}

/// Many entries go in, out and round at once, and the field that names an
/// entry by its number follows it, all one undo step.
#[test]
fn many_entries_change_in_one_step_and_the_index_follows() {
    let t = Temp::new("many");
    let mut app = nine_hundred(&t);
    set(&mut app, "favourite", json!(500));
    set(&mut app, "parts[20].value", json!(77));
    let steps = app.tags.undo_len();

    let done = run(&mut app, Op::Duplicate(vec![30, 10, 20, 20])).unwrap();
    assert_eq!((done.count, done.index, done.renumbered), (903, Some(31), 1));
    assert_eq!(get(&app, "favourite"), json!(503));
    assert_eq!(get(&app, "parts[32].value"), json!(77), "the copies keep the list's order");
    assert_eq!(app.tags.undo_len(), steps + 1);
    app.dispatch(Action::Undo);
    assert_eq!((get(&app, "favourite"), parts(&app, "parts").0.count), (json!(500), 900));

    let done = run(&mut app, Op::Remove((0..100).collect())).unwrap();
    assert_eq!((done.count, done.index, done.renumbered), (800, None, 1));
    assert_eq!(get(&app, "favourite"), json!(400));
    assert_eq!(app.tags.undo_len(), steps + 1);
    app.dispatch(Action::Undo);
    assert_eq!(get(&app, "parts[20].value"), json!(77));

    run(&mut app, Op::Remove(vec![500, 3])).unwrap();
    assert_eq!(get(&app, "favourite"), json!(-1), "the entry it named is gone");
    app.dispatch(Action::Undo);

    let done = run(&mut app, Op::Insert { at: 0, count: 2 }).unwrap();
    assert_eq!((done.count, done.index), (902, Some(0)));
    assert_eq!(get(&app, "favourite"), json!(502));
    assert_eq!(get(&app, "parts[22].value"), json!(77));
    app.dispatch(Action::Undo);

    for bad in [Op::Remove(vec![]), Op::Remove(vec![0, 900]), Op::Duplicate(vec![900]), Op::Insert { at: 901, count: 1 }] {
        assert!(run(&mut app, bad.clone()).is_err(), "{bad:?}");
    }
    assert_eq!(app.tags.undo_len(), steps, "a refused command makes no step");
}

/// Parts that name the next part by its number.
fn chained_registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "chained",
            "\
group weap 0x10
  0x0 f32 speed
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 block parts 0xc align 4
    0x0 i16 next -- E index into parts
    0x2 unknown 0x2
    0x4 f32 weight
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// An entry pasted back into its list names what it named; one from
/// elsewhere keeps its numbers, and they are counted.
#[test]
fn a_pasted_entry_follows_in_its_own_list_and_is_counted_from_another() {
    use crate::app::tag_structure::PasteFrom;
    let t = Temp::new("paste-numbers");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map_at_end(), chained_registry());
    app.dispatch(Action::SetAllowGrowth(true));
    run(&mut app, Op::Insert { at: 2, count: 2 }).unwrap();
    for (i, next) in [3, -1, -1, -1].into_iter().enumerate() {
        set(&mut app, &format!("parts[{i}].next"), json!(next));
    }
    let l = structure::list(&app.tags, weap(), "parts").unwrap();
    let first = app.tags.read(weap(), l.address, l.child.size).unwrap();
    let paste = |from| Op::Paste { at: 0, elements: vec![first.clone().into()], from };

    let done = run(&mut app, paste(PasteFrom::ThisList)).unwrap();
    assert_eq!((done.count, done.index, done.renumbered, done.unchecked), (5, Some(0), 2, 0));
    assert_eq!((get(&app, "parts[0].next"), get(&app, "parts[1].next")), (json!(4), json!(4)));
    app.dispatch(Action::Undo);

    let done = run(&mut app, paste(PasteFrom::Elsewhere)).unwrap();
    assert_eq!((done.renumbered, done.unchecked), (1, 1));
    assert_eq!((get(&app, "parts[0].next"), get(&app, "parts[1].next")), (json!(3), json!(4)));
    assert_eq!(done.words(), "; 1 index field renumbered; 1 index number in them left as copied, check it");
    assert!(run(&mut app, Op::Paste { at: 0, elements: vec![vec![0; 4].into()], from: PasteFrom::Elsewhere }).is_err());
}

/// A number no note describes follows by the table of links.
#[test]
fn a_barrel_deleted_renumbers_the_triggers() {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "links",
            "\
group weap 0x10
  0x0 block triggers 0x4 align 4
    0x0 i16 primary_barrel_index
    0x2 i16 secondary_barrel_index
  0x8 block barrels 0xc align 4
    0x0 u32 frames
    0x4 f32 weight
    0x8 u32 value
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    });
    let t = Temp::new("links");
    let mut src = tag_tests::map();
    let w = META_FILE + 0x1100;
    // One trigger after the two barrels, on barrel 1 and none.
    put(&mut src, w, 1);
    put(&mut src, w + 4, WEAP + 0x28);
    put(&mut src, w + 0x28, 0xffff_0001);
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, src, registry);
    let refs = structure::index_refs(&app.tags, weap(), "barrels");
    let paths: Vec<&str> = refs.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["triggers[0].primary_barrel_index", "triggers[0].secondary_barrel_index"]);
    let cmd = Command { tag: weap(), path: "barrels".into(), op: Op::Remove(vec![0]) };
    let done = structure::apply(&mut app.tags, &cmd).unwrap();
    assert_eq!((done.count, done.renumbered), (1, 1));
    assert_eq!(get(&app, "triggers[0].primary_barrel_index"), json!(0));
    assert_eq!(get(&app, "triggers[0].secondary_barrel_index"), json!(-1));
}

/// A list's own grown list moves with its entry, and is still written at
/// the save; the outer list grows round it, and a new entry's own list
/// grows too: all three are in the saved map.
#[test]
fn a_grown_list_inside_an_entry_moves_with_it() {
    let t = Temp::new("grown-moves");
    let mut src = tag_tests::map_at_end();
    let p = META_FILE + 0x1100 + 0x10;
    for at in [p, p + 4, p + 0xc, p + 0x10] {
        put(&mut src, at, 0);
    }
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, src, nested_registry());
    app.dispatch(Action::SetAllowGrowth(true));
    let bones = Command { tag: weap(), path: "parts[0].bones".into(), op: Op::Insert { at: 0, count: 2 } };
    structure::apply(&mut app.tags, &bones).unwrap();
    let pair = |app: &App, i: u32| structure::list(&app.tags, weap(), &format!("parts[{i}].bones")).unwrap().pair;
    assert_eq!(app.tags.grown().iter().map(|g| g.root).collect::<Vec<_>>(), [pair(&app, 0)]);
    run(&mut app, Op::Move(vec![1, 0])).unwrap();
    assert_eq!(app.tags.grown().iter().map(|g| g.root).collect::<Vec<_>>(), [pair(&app, 1)]);
    let bone = |app: &mut App, path: &str, v: u32| set(app, path, json!(v));
    bone(&mut app, "parts[1].bones[1].bone", 21);
    run(&mut app, Op::Block(BlockOp::Add)).unwrap();
    let more = Command { tag: weap(), path: "parts[2].bones".into(), op: Op::Insert { at: 0, count: 3 } };
    structure::apply(&mut app.tags, &more).unwrap();
    bone(&mut app, "parts[2].bones[2].bone", 32);
    set(&mut app, "parts[2].value", json!(5));
    // The two lists of bones lie inside the grown list of parts, so the
    // three are written as one.
    assert!(app.tags.grown().is_empty());
    let trees = app.tags.grown_trees();
    assert_eq!((trees.len(), trees[0].root, trees[0].count, trees[0].rebase.len()), (1, WEAP + 8, 3, 2));

    let out = t.0.join("nested.map");
    app.dispatch(Action::SaveMapAs(out.clone()));
    let mut saved = map::Map::from_reader(std::io::Cursor::new(std::fs::read(&out).unwrap())).unwrap();
    saved.validate_checksum().unwrap();
    let mut doc = tag_doc::TagDoc::new(nested_registry());
    doc.load(&mut saved).unwrap();
    let read = |path: &str| {
        let (at, _, f) = tag_api::resolve(&doc, weap(), path).unwrap();
        tag_api::value(&doc, weap(), at, &f)
    };
    let count = |i: u32| structure::list(&doc, weap(), &format!("parts[{i}].bones")).unwrap().count;
    assert_eq!([count(0), count(1), count(2)], [0, 2, 3]);
    assert_eq!([read("parts[1].bones[1].bone"), read("parts[2].bones[2].bone")], [json!(21), json!(32)]);
    assert_eq!([read("parts[0].value"), read("parts[1].value"), read("parts[2].value")], [json!(9), json!(7), json!(5)]);

    // Undone, nothing of any of them is left.
    while app.tags.can_undo() {
        app.dispatch(Action::Undo);
    }
    assert!(app.tags.grown().is_empty() && app.tags.grown_trees().is_empty());
    assert!(app.tags.patches().is_empty(), "{:x?}", app.tags.patches());
}

/// A page of a long list reads its own rows; a search stops when the page
/// is full.
#[test]
fn a_page_of_rows_reads_only_its_own_entries() {
    use crate::app::tag_rows;
    let t = Temp::new("rows");
    let mut app = nine_hundred(&t);
    for i in 0..60 {
        set(&mut app, &format!("parts[{}].value", i * 15), json!(i + 1));
    }
    set(&mut app, "parts[0].weight", json!(0.0));
    set(&mut app, "parts[0].frames", json!(0));
    set(&mut app, "parts[450].weight", json!(2.5));
    let l = structure::list(&app.tags, weap(), "parts").unwrap();
    let before = reads();
    let page = tag_rows::page(&app.tags, weap(), &l, "", 440, 20);
    assert!(reads() - before < 450, "{} reads", reads() - before);
    assert_eq!((page.rows.len(), page.rows[0].index, page.more), (20, 440, true));
    let row = &page.rows[10];
    assert_eq!(row.index, 450);
    let facts: Vec<&str> = row.facts.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(facts, ["Value 31", "Weight 2.5"]);

    let before = reads();
    let found = tag_rows::page(&app.tags, weap(), &l, "VALUE 2", 0, 1);
    assert_eq!(found.rows[0].index, 2, "every word, in the index, the name or the facts");
    assert!(found.more);
    assert!(reads() - before < 300, "{} reads: the search ran on", reads() - before);
    let last = tag_rows::page(&app.tags, weap(), &l, "", 890, 50);
    assert_eq!((last.rows.len(), last.more), (10, false));
}
