//! The clipboard, the drops and the shortcut table over the agent API
//! (docs/apps/studio/studio-redesign.md, "Interaction"): placements on the
//! invented map (two spawn points, two weapons of one palette entry),
//! fields and list elements on the invented weapon of `app/tag_tests.rs`
//! (speed 2.5; two parts in a full list: the kit with value 7, no tag
//! with 9).
use scenario_edit::Role;
use scenario_edit::layout;

use super::*;
use crate::app::interact::Clip;
use crate::app::{tag_api, tag_tests};

const SPAWNS: BlockKind = BlockKind::StartingLocations;
const KIT: &str = "itmc:objects\\test\\kit";

fn weapon(t: &Temp) -> (App, Api, String) {
    let (app, ..) = tag_tests::app(&t.0);
    (app, Api::new(), format!("{:#010x}", tag_tests::weap_id().0))
}

/// The weapon's field at `path`, as `tag.set` takes it.
fn field(app: &App, path: &str) -> Value {
    let id = tag_tests::weap_id();
    let (at, _, f) = tag_api::resolve(&app.tags, id, path).unwrap();
    tag_api::value(&app.tags, id, at, &f)
}

/// The `value` of each of the weapon's parts.
fn parts(app: &App) -> Vec<Value> {
    let n = field(app, "parts").as_array().map_or(0, Vec::len);
    (0..n).map(|i| field(app, &format!("parts[{i}].value"))).collect()
}

fn entries(app: &App, kind: BlockKind) -> Vec<Vec<u8>> {
    let b = app.session.scenario().unwrap().block(kind);
    (0..b.len()).map(|i| b.entry(i).unwrap().to_vec()).collect()
}

fn position(app: &App, kind: BlockKind, index: usize) -> [f32; 3] {
    let name = layout::block(kind).role(Role::Position).unwrap().name;
    app.session
        .scenario()
        .unwrap()
        .get(kind, index, name)
        .unwrap()
        .as_vec3()
        .unwrap()
}

fn refusal(api: &mut Api, app: &mut App, method: &str, params: Value) -> String {
    let e = api.call(app, method, params.clone()).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{method} {params}: {e}");
    e.message
}

fn spawn(index: usize) -> Value {
    json!({"what": "placements", "placements": [{"block": "starting_locations", "index": index}]})
}

/// Copy keeps the placement whole; what `clipboard.get` hands back, as
/// JSON and as the system clipboard's text, reads as the same clip.
#[test]
fn a_copied_placement_round_trips_through_the_clipboard() {
    let t = Temp::new("clip-copy");
    let mut app = app(&t);
    let mut api = Api::new();
    let empty = call(&mut api, &mut app, m::CLIPBOARD_GET, json!({}));
    assert_eq!(empty["kind"], Value::Null);

    let before = entries(&app, SPAWNS);
    let copied = call(&mut api, &mut app, m::CLIPBOARD_COPY, spawn(0));
    assert_eq!(copied["clipboard"]["kind"], "placements");
    assert!(!app.is_dirty(), "a copy edits nothing");
    assert_eq!(app.session.selection(), [(SPAWNS, 0)], "the named placement is selected");

    let got = call(&mut api, &mut app, m::CLIPBOARD_GET, json!({}));
    let held = app.clip().cloned().unwrap();
    assert_eq!(Clip::from_json(&got["clip"]), Ok(held.clone()));
    assert_eq!(Clip::from_text(got["text"].as_str().unwrap()), held);
    match &held {
        Clip::Objects(o) => {
            assert_eq!(o.len(), 1);
            assert_eq!(o[0].block, SPAWNS);
            assert_eq!(o[0].entry, before[0]);
            assert_eq!(o[0].map.as_deref(), app.session.map_name());
        }
        other => panic!("{other:?}"),
    }

    let cleared = call(&mut api, &mut app, m::CLIPBOARD_CLEAR, json!({}));
    assert_eq!(cleared["kind"], Value::Null);
    let why = refusal(&mut api, &mut app, m::CLIPBOARD_PASTE, json!({}));
    assert!(why.contains("empty"), "{why}");
}

/// Cut takes the placement out and paste puts it back at the cursor, each
/// one undo step; the entry is the cut one but for where it is.
#[test]
fn cut_and_paste_move_a_placement_to_the_cursor_with_undo() {
    let t = Temp::new("clip-paste");
    let mut app = app(&t);
    let mut api = Api::new();
    let before = entries(&app, SPAWNS);
    let n = before.len();

    // The block is full and growth is off: a paste of a copy is refused.
    call(&mut api, &mut app, m::CLIPBOARD_COPY, spawn(1));
    refusal(&mut api, &mut app, m::CLIPBOARD_PASTE, json!({"at": [1, 2, 3]}));
    assert!(!app.is_dirty());

    let cut = call(&mut api, &mut app, m::CLIPBOARD_CUT, spawn(1));
    assert_eq!(cut["clipboard"]["kind"], "placements");
    assert_eq!(entries(&app, SPAWNS).len(), n - 1);

    call(&mut api, &mut app, m::CLIPBOARD_PASTE, json!({"at": [1, 2, 3]}));
    let after = entries(&app, SPAWNS);
    assert_eq!(after.len(), n);
    assert_eq!(position(&app, SPAWNS, n - 1), [1.0, 2.0, 3.0]);
    assert_eq!(app.session.selection(), [(SPAWNS, n - 1)], "the pasted one is selected");
    // Every byte but the position is the cut entry's.
    let at = layout::block(SPAWNS).role(Role::Position).unwrap().offset as usize;
    assert_eq!(after[n - 1][..at], before[1][..at]);
    assert_eq!(after[n - 1][at + 12..], before[1][at + 12..]);

    // The clipboard still holds it: a second paste needs room it has not got.
    refusal(&mut api, &mut app, m::CLIPBOARD_PASTE, json!({"at": [4, 5, 6]}));

    app.dispatch(Action::Undo);
    assert_eq!(entries(&app, SPAWNS).len(), n - 1, "the paste is one step");
    app.dispatch(Action::Undo);
    assert_eq!(entries(&app, SPAWNS), before, "and the cut another");
}

/// Two placements pasted together keep their layout about the cursor.
#[test]
fn pasted_placements_keep_their_layout() {
    let t = Temp::new("clip-many");
    let mut app = app(&t);
    let mut api = Api::new();
    let n = entries(&app, SPAWNS).len();
    assert!(n >= 2);
    let (a, b) = (position(&app, SPAWNS, 0), position(&app, SPAWNS, 1));
    let both = json!({"what": "placements", "placements": [
        {"block": "starting_locations", "index": 0},
        {"block": "starting_locations", "index": 1},
    ]});
    call(&mut api, &mut app, m::CLIPBOARD_COPY, both);
    app.dispatch(Action::SetAllowGrowth(true));
    call(&mut api, &mut app, m::CLIPBOARD_PASTE, json!({"at": [10, 20, 30]}));
    assert_eq!(entries(&app, SPAWNS).len(), n + 2);
    let (pa, pb) = (position(&app, SPAWNS, n), position(&app, SPAWNS, n + 1));
    for k in 0..3 {
        let middle = (pa[k] + pb[k]) / 2.0;
        assert!((middle - [10.0, 20.0, 30.0][k]).abs() < 1e-3, "{pa:?} {pb:?}");
        assert!(((pb[k] - pa[k]) - (b[k] - a[k])).abs() < 1e-3, "{pa:?} {pb:?}");
    }
    assert_eq!(app.session.selection().len(), 2);
    app.dispatch(Action::Undo);
    assert_eq!(entries(&app, SPAWNS).len(), n, "one step for both");
}

/// Duplicate copies in place and leaves the clipboard alone.
#[test]
fn duplicate_copies_in_place_and_keeps_the_clipboard() {
    let t = Temp::new("clip-dup");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::CLIPBOARD_COPY, json!({"what": "text", "text": "kept"}));
    let n = entries(&app, SPAWNS).len();
    refusal(&mut api, &mut app, m::CLIPBOARD_DUPLICATE, spawn(0));
    app.dispatch(Action::SetAllowGrowth(true));
    call(&mut api, &mut app, m::CLIPBOARD_DUPLICATE, spawn(0));
    let after = entries(&app, SPAWNS);
    assert_eq!(after.len(), n + 1);
    assert_eq!(after[n], after[0]);
    assert_eq!(app.session.selection(), [(SPAWNS, n)]);
    assert_eq!(app.clip(), Some(&Clip::Text("kept".into())));
    // A value is not duplicated or cut.
    refusal(&mut api, &mut app, m::CLIPBOARD_DUPLICATE, json!({"what": "text", "text": "x"}));
    refusal(&mut api, &mut app, m::CLIPBOARD_CUT, json!({"what": "text", "text": "x"}));
}

/// A field's value copies and pastes onto a field; text from another
/// program and a tag's path paste the same way.
#[test]
fn a_field_value_text_and_a_tag_path_paste_onto_fields() {
    let t = Temp::new("clip-field");
    let (mut app, mut api, weap) = weapon(&t);
    assert_eq!(field(&app, "speed"), json!(2.5));
    let copied = call(
        &mut api,
        &mut app,
        m::CLIPBOARD_COPY,
        json!({"what": "field", "tag": weap, "path": "speed"}),
    );
    assert_eq!(copied["clipboard"]["kind"], "field");
    assert_eq!(copied["clipboard"]["clip"]["value"], json!(2.5));
    assert_eq!(copied["clipboard"]["text"], "2.5");
    assert!(!app.is_dirty());

    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "speed", "value": 1.0}));
    let to_speed = json!({"to": "field", "tag": weap, "path": "speed"});
    call(&mut api, &mut app, m::CLIPBOARD_PASTE, to_speed.clone());
    assert_eq!(field(&app, "speed"), json!(2.5));
    app.dispatch(Action::Undo);
    assert_eq!(field(&app, "speed"), json!(1.0), "the paste is one step");

    // The system clipboard changed since: its text is what pastes.
    let mut with_text = to_speed.clone();
    with_text["text"] = json!("4.5");
    let pasted = call(&mut api, &mut app, m::CLIPBOARD_PASTE, with_text);
    assert_eq!(field(&app, "speed"), json!(4.5));
    assert_eq!(pasted["clipboard"]["kind"], "text");

    // A value that is not a tag does not go onto a reference.
    refusal(
        &mut api,
        &mut app,
        m::CLIPBOARD_PASTE,
        json!({"to": "field", "tag": weap, "path": "parts[1].item"}),
    );
    assert_eq!(field(&app, "parts[1].item"), Value::Null);
    // A tag's path does, and it is the path as text outside Studio.
    let tag = call(&mut api, &mut app, m::CLIPBOARD_COPY, json!({"what": "tag", "tag": KIT}));
    assert_eq!(tag["clipboard"]["kind"], "tag");
    assert_eq!(tag["clipboard"]["text"], format!("tag:{KIT}"));
    call(
        &mut api,
        &mut app,
        m::CLIPBOARD_PASTE,
        json!({"to": "field", "tag": weap, "path": "parts[1].item"}),
    );
    assert_eq!(field(&app, "parts[1].item"), json!(KIT));
    // A tag's path is no number.
    refusal(&mut api, &mut app, m::CLIPBOARD_PASTE, to_speed);
    assert_eq!(field(&app, "speed"), json!(4.5));
}

/// A list element cuts and pastes within its list, and a whole list
/// copies as its elements.
#[test]
fn a_list_element_cuts_and_pastes_as_one_undo_step() {
    let t = Temp::new("clip-element");
    let (mut app, mut api, weap) = weapon(&t);
    assert_eq!(parts(&app), [json!(7), json!(9)]);
    let second = json!({"what": "element", "tag": weap, "path": "parts[1]"});
    let first = json!({"to": "element", "tag": weap, "path": "parts[0]"});

    // The list is full: a copy has nowhere to go.
    call(&mut api, &mut app, m::CLIPBOARD_COPY, second.clone());
    let why = refusal(&mut api, &mut app, m::CLIPBOARD_PASTE, first.clone());
    assert!(why.contains("full"), "{why}");
    assert!(!app.is_dirty());

    let cut = call(&mut api, &mut app, m::CLIPBOARD_CUT, second);
    assert_eq!(cut["clipboard"]["kind"], "element");
    assert_eq!(parts(&app), [json!(7)]);
    let held = app.clip().cloned().unwrap();
    assert_eq!(Clip::from_json(&cut["clipboard"]["clip"]), Ok(held.clone()));
    assert_eq!(Clip::from_text(cut["clipboard"]["text"].as_str().unwrap()), held);

    call(&mut api, &mut app, m::CLIPBOARD_PASTE, first);
    assert_eq!(parts(&app), [json!(9), json!(7)], "before the element named");
    app.dispatch(Action::Undo);
    assert_eq!(parts(&app), [json!(7)], "the insert and its bytes are one step");

    // Onto the list itself, it goes at the end.
    call(
        &mut api,
        &mut app,
        m::CLIPBOARD_PASTE,
        json!({"to": "field", "tag": weap, "path": "parts"}),
    );
    assert_eq!(parts(&app), [json!(7), json!(9)]);

    // The whole list copies as its elements; an element of another shape
    // of list is refused by name.
    let list = call(
        &mut api,
        &mut app,
        m::CLIPBOARD_COPY,
        json!({"what": "field", "tag": weap, "path": "parts"}),
    );
    assert_eq!(list["clipboard"]["kind"], "block");
    assert_eq!(list["clipboard"]["clip"]["elements"].as_array().unwrap().len(), 2);
    let why = refusal(
        &mut api,
        &mut app,
        m::CLIPBOARD_PASTE,
        json!({"to": "field", "tag": weap, "path": "speed"}),
    );
    assert!(why.contains("not a list"), "{why}");

    // Duplicate has no room either, and says so.
    refusal(
        &mut api,
        &mut app,
        m::CLIPBOARD_DUPLICATE,
        json!({"what": "element", "tag": weap, "path": "parts[0]"}),
    );
}

/// A chunk of a list copies as a block of its elements in the list's
/// order, pastes over elements (which keep their place) and after one,
/// and cuts as one undo step.
#[test]
fn a_chunk_of_a_list_copies_pastes_over_and_cuts() {
    let t = Temp::new("clip-chunk");
    let (mut app, mut api, weap) = weapon(&t);
    let chunk = |indices: Value| json!({"what": "elements", "tag": weap, "path": "parts", "indices": indices});
    let both = call(&mut api, &mut app, m::CLIPBOARD_COPY, chunk(json!([1, 0])));
    assert_eq!(both["clipboard"]["kind"], "block");
    let held = both["clipboard"]["clip"]["elements"].as_array().unwrap().clone();
    assert_eq!(held.len(), 2);
    assert_ne!(held[0], held[1]);
    assert!(!app.is_dirty(), "a copy edits nothing");

    // Two elements do not fit over the last one; nothing is added.
    let why = refusal(
        &mut api,
        &mut app,
        m::CLIPBOARD_PASTE,
        json!({"to": "over", "tag": weap, "path": "parts[1]"}),
    );
    assert!(why.contains("do not fit"), "{why}");

    // The second element, as a range, over the first.
    call(
        &mut api,
        &mut app,
        m::CLIPBOARD_COPY,
        json!({"what": "elements", "tag": weap, "path": "parts", "from": 1, "to": 1}),
    );
    call(
        &mut api,
        &mut app,
        m::CLIPBOARD_PASTE,
        json!({"to": "over", "tag": weap, "path": "parts[0]"}),
    );
    assert_eq!(parts(&app), [json!(9), json!(9)]);
    assert_eq!(field(&app, "parts[0].item"), Value::Null, "the whole element's values");
    app.dispatch(Action::Undo);
    assert_eq!(parts(&app), [json!(7), json!(9)]);
    assert_eq!(field(&app, "parts[0].item"), json!(KIT));

    // The chunk cuts as one step.
    let cut = call(&mut api, &mut app, m::CLIPBOARD_CUT, chunk(json!([0, 1])));
    assert_eq!(cut["clipboard"]["kind"], "block");
    assert!(parts(&app).is_empty());
    app.dispatch(Action::Undo);
    assert_eq!(parts(&app), [json!(7), json!(9)]);

    // One cut from the front goes back in after the element left.
    call(&mut api, &mut app, m::CLIPBOARD_CUT, chunk(json!([0])));
    assert_eq!(parts(&app), [json!(9)]);
    call(
        &mut api,
        &mut app,
        m::CLIPBOARD_PASTE,
        json!({"to": "after", "tag": weap, "path": "parts[0]"}),
    );
    assert_eq!(parts(&app), [json!(9), json!(7)]);
    refusal(&mut api, &mut app, m::CLIPBOARD_COPY, chunk(json!([4])));
    refusal(&mut api, &mut app, m::CLIPBOARD_DUPLICATE, chunk(json!([0])));
}

/// A tag dropped on a reference field sets it; one of the wrong group is
/// refused with the groups the field takes, and nothing changes.
#[test]
fn a_tag_drops_on_a_reference_field_that_takes_its_group() {
    let t = Temp::new("drop-field");
    let (mut app, mut api, weap) = weapon(&t);
    let target = json!({"field": {"tag": weap, "path": "parts[1].item"}});
    let wrong = json!({"payload": {"tag": "tag:weap:objects\\test\\blaster"}, "target": target});
    let check = call(&mut api, &mut app, m::DROP_CHECK, wrong.clone());
    assert_eq!(check["ok"], false);
    let why = check["why"].as_str().unwrap();
    assert!(why.contains("itmc") && why.contains("weap"), "{why}");
    assert_eq!(refusal(&mut api, &mut app, m::DROP_APPLY, wrong), why);
    assert!(!app.is_dirty());

    let right = json!({"payload": {"tag": format!("tag:{KIT}")}, "target": target});
    let check = call(&mut api, &mut app, m::DROP_CHECK, right.clone());
    assert_eq!(check["ok"], true, "{check}");
    assert!(check["does"].as_str().unwrap().contains("kit"), "{check}");
    assert_eq!(field(&app, "parts[1].item"), Value::Null, "a check edits nothing");
    call(&mut api, &mut app, m::DROP_APPLY, right);
    assert_eq!(field(&app, "parts[1].item"), json!(KIT));
    app.dispatch(Action::Undo);
    assert_eq!(field(&app, "parts[1].item"), Value::Null);

    // Not a reference, and not a tag of this map.
    let number = json!({"payload": {"tag": format!("tag:{KIT}")},
        "target": {"field": {"tag": weap, "path": "speed"}}});
    let why = call(&mut api, &mut app, m::DROP_CHECK, number)["why"].as_str().unwrap().to_owned();
    assert!(why.contains("not a tag reference"), "{why}");
    let absent = json!({"payload": {"tag": "tag:itmc:objects\\none"}, "target": target});
    let why = call(&mut api, &mut app, m::DROP_CHECK, absent)["why"].as_str().unwrap().to_owned();
    assert!(why.contains("not in the open scenario"), "{why}");
}

/// A list element dropped on another of its list takes its place.
#[test]
fn a_list_element_drops_on_another_to_reorder() {
    let t = Temp::new("drop-element");
    let (mut app, mut api, weap) = weapon(&t);
    let drop = |from: &str, to: &str| {
        json!({"payload": {"element": {"tag": weap, "path": from}},
            "target": {"element": {"tag": weap, "path": to}}})
    };
    let same = call(&mut api, &mut app, m::DROP_CHECK, drop("parts[0]", "parts[0]"));
    assert_eq!(same["ok"], false);
    let past = call(&mut api, &mut app, m::DROP_CHECK, drop("parts[0]", "parts[5]"));
    assert_eq!(past["ok"], false);

    call(&mut api, &mut app, m::DROP_APPLY, drop("parts[0]", "parts[1]"));
    assert_eq!(parts(&app), [json!(9), json!(7)]);
    assert_eq!(field(&app, "parts[1].item"), json!(KIT), "the whole element moved");
    app.dispatch(Action::Undo);
    assert_eq!(parts(&app), [json!(7), json!(9)], "one step");
    call(&mut api, &mut app, m::DROP_APPLY, drop("parts[1]", "parts[0]"));
    assert_eq!(parts(&app), [json!(9), json!(7)]);
}

/// A tag of a palette dropped on the viewport is placed where it landed.
#[test]
fn a_palette_tag_drops_on_the_viewport_as_a_placement() {
    let t = Temp::new("drop-view");
    let mut app = app(&t);
    let mut api = Api::new();
    let n = entries(&app, BlockKind::Weapons).len();
    let drop = json!({"payload": {"tag": "tag:weap:objects\\test\\blaster"},
        "target": {"viewport": [3, 4, 5]}});
    // The block is full and growth is off.
    let full = call(&mut api, &mut app, m::DROP_CHECK, drop.clone());
    assert_eq!(full["ok"], false, "{full}");
    refusal(&mut api, &mut app, m::DROP_APPLY, drop.clone());

    app.dispatch(Action::SetAllowGrowth(true));
    let check = call(&mut api, &mut app, m::DROP_CHECK, drop.clone());
    assert_eq!(check["ok"], true, "{check}");
    assert!(check["does"].as_str().unwrap().contains("blaster"), "{check}");
    call(&mut api, &mut app, m::DROP_APPLY, drop);
    assert_eq!(entries(&app, BlockKind::Weapons).len(), n + 1);
    assert_eq!(position(&app, BlockKind::Weapons, n), [3.0, 4.0, 5.0]);
    let s = app.session.scenario().unwrap();
    assert_eq!(
        s.object_tag(BlockKind::Weapons, n).map(|r| r.id),
        s.object_tag(BlockKind::Weapons, 0).map(|r| r.id),
        "the palette's weapon"
    );
    assert_eq!(app.session.selection(), [(BlockKind::Weapons, n)]);
    app.dispatch(Action::Undo);
    assert_eq!(entries(&app, BlockKind::Weapons).len(), n);

    // A tag no palette lists is refused with the reason.
    let kit = json!({"payload": {"tag": "tag:scnr:levels\\test\\fixture"},
        "target": {"viewport": [3, 4, 5]}});
    let why = call(&mut api, &mut app, m::DROP_CHECK, kit)["why"].as_str().unwrap().to_owned();
    assert!(why.contains("palette"), "{why}");
}

/// A weapon the map holds and no palette lists: the drop adds its palette
/// entry with the placement, one undo step for both.
#[test]
fn a_dropped_tag_no_palette_lists_joins_the_palette_in_the_same_step() {
    let t = Temp::new("drop-new-palette-entry");
    let mut app = app(&t);
    let mut api = Api::new();
    open_map(&mut api, &mut app, &t, "spare.map", fixture::fixture_with_spare_weapon());
    let palette = |app: &App| app.session.scenario().unwrap().block(BlockKind::Weapons).palette.len();
    let (n, listed) = (entries(&app, BlockKind::Weapons).len(), palette(&app));
    let tag = "tag:weap:objects\\test\\kit";
    let drop = json!({"payload": {"tag": tag}, "target": {"viewport": [3, 4, 5]}});
    let found = call(&mut api, &mut app, m::TAG_SEARCH, json!({"query": "kit", "placeable": true}));
    assert_eq!((&found["hits"][0]["tag"], &found["hits"][0]["palette"]), (&json!(tag), &Value::Null), "{found}");

    app.dispatch(Action::SetAllowGrowth(false));
    let why = call(&mut api, &mut app, m::DROP_CHECK, drop.clone())["why"].as_str().unwrap().to_owned();
    assert!(why.contains("growing"), "{why}");

    app.dispatch(Action::SetAllowGrowth(true));
    assert_eq!(call(&mut api, &mut app, m::DROP_CHECK, drop.clone())["ok"], true);
    call(&mut api, &mut app, m::DROP_APPLY, drop);
    assert_eq!((entries(&app, BlockKind::Weapons).len(), palette(&app)), (n + 1, listed + 1));
    assert_eq!(app.session.scenario().unwrap().label(BlockKind::Weapons, n), format!("{n}: kit"));
    app.dispatch(Action::Undo);
    assert_eq!((entries(&app, BlockKind::Weapons).len(), palette(&app)), (n, listed), "one step");
}

/// A Scene row dropped on another of its block reorders the block; a
/// named placement and another block's row are refused.
#[test]
fn a_scene_row_drops_on_another_to_reorder_its_block() {
    let t = Temp::new("drop-row");
    let mut app = app(&t);
    let mut api = Api::new();
    let before = entries(&app, SPAWNS);
    let drop = |block: &str, from: usize, onto: &str, to: usize| {
        json!({"payload": {"placements": [{"block": block, "index": from}]},
            "target": {"placement": {"block": onto, "index": to}}})
    };
    let moved = drop("starting_locations", 0, "starting_locations", 1);
    assert_eq!(call(&mut api, &mut app, m::DROP_CHECK, moved.clone())["ok"], true);
    call(&mut api, &mut app, m::DROP_APPLY, moved);
    let after = entries(&app, SPAWNS);
    assert_eq!(after.len(), before.len());
    assert_eq!(after[1], before[0]);
    assert_eq!(after[0], before[1]);
    assert_eq!(app.session.selection(), [(SPAWNS, 1)]);
    app.dispatch(Action::Undo);
    assert_eq!(entries(&app, SPAWNS), before, "one step");

    // The weapons carry scenario object names, which go by index.
    let named = call(&mut api, &mut app, m::DROP_CHECK, drop("weapons", 0, "weapons", 1));
    assert_eq!(named["ok"], false);
    assert!(named["why"].as_str().unwrap().contains("name"), "{named}");
    let other = call(&mut api, &mut app, m::DROP_CHECK, drop("weapons", 0, "starting_locations", 1));
    assert!(other["why"].as_str().unwrap().contains("stays in its block"), "{other}");
}

/// A placement dropped on its own layer shows it; another layer refuses.
#[test]
fn a_placement_drops_on_its_own_layer_only() {
    let t = Temp::new("drop-layer");
    let mut app = app(&t);
    let mut api = Api::new();
    let layer = scenario_edit::layers::LayerId::Placement(BlockKind::Weapons);
    app.layers.set(layer, false);
    let drop = |layer: &str| {
        json!({"payload": {"placements": [{"block": "weapons", "index": 0}]}, "target": {"layer": layer}})
    };
    let why = refusal(&mut api, &mut app, m::DROP_APPLY, drop("vehicles"));
    assert!(why.contains("does not change block"), "{why}");
    assert!(!app.layers.visible(layer));
    call(&mut api, &mut app, m::DROP_APPLY, drop("weapons"));
    assert!(app.layers.visible(layer));
    assert!(!app.is_dirty(), "showing a layer is not an edit");
    assert_eq!(
        code_of(api.call(&mut app, m::DROP_APPLY, drop("no-such-layer"))),
        code::INVALID_PARAMS
    );
}

/// Dropped files: what each would do, and why the others are refused.
#[test]
fn dropped_files_say_what_they_do_or_why_not() {
    let t = Temp::new("drop-files");
    let mut app = app(&t);
    let mut api = Api::new();
    let files = |names: &[&str]| json!({"payload": {"files": names}, "target": {"window": {}}});
    let wav = call(&mut api, &mut app, m::DROP_CHECK, files(&["/tmp/boing.wav"]));
    assert_eq!(wav["does"], "import boing.wav as a sound item");
    // Game types are .rules scripts: a .h2variant is refused, saying so.
    let variant = call(&mut api, &mut app, m::DROP_CHECK, files(&["/tmp/pro.h2variant"]));
    assert_eq!(variant["ok"], false, "{variant}");
    let why = refusal(&mut api, &mut app, m::DROP_APPLY, files(&["/tmp/pro.h2variant"]));
    assert!(why.contains(".rules"), "{why}");
    let map = call(&mut api, &mut app, m::DROP_CHECK, files(&["/tmp/lockout.map"]));
    assert!(map["does"].as_str().unwrap().contains("source"), "{map}");
    let why = refusal(&mut api, &mut app, m::DROP_APPLY, files(&["/tmp/a.docx"]));
    assert!(why.contains(".docx"), "{why}");
    // One file that is refused refuses the drop, before any is imported.
    let mixed = call(&mut api, &mut app, m::DROP_CHECK, files(&["/tmp/boing.wav", "/tmp/a.docx"]));
    assert_eq!(mixed["ok"], false);
    // A mesh is dropped on its own (structure_tests has what one does).
    let mesh = call(&mut api, &mut app, m::DROP_CHECK, files(&["/tmp/boing.wav", "/tmp/crate.obj"]));
    assert_eq!(mesh["ok"], false);
    assert!(mesh.to_string().contains("on its own"), "{mesh}");
    for bad in [
        json!({"payload": {"files": []}, "target": {"window": {}}}),
        json!({"payload": {"tag": "tag:weap:objects\\test\\blaster"}, "target": {"window": {}}}),
    ] {
        assert_eq!(call(&mut api, &mut app, m::DROP_CHECK, bad)["ok"], false);
    }
    for bad in [json!({"payload": {}, "target": {"window": {}}}), json!({"payload": {"files": ["a.wav"]}})] {
        assert_eq!(code_of(api.call(&mut app, m::DROP_CHECK, bad)), code::INVALID_PARAMS);
    }
}

/// `shortcut.list` is the table: no clashes, every context, a filter.
#[test]
fn shortcut_list_is_the_table_without_clashes() {
    let t = Temp::new("shortcuts");
    let mut app = app(&t);
    let mut api = Api::new();
    let all = call(&mut api, &mut app, m::SHORTCUT_LIST, json!({}));
    assert_eq!(all["clashes"], json!([]));
    let rows = all["shortcuts"].as_array().unwrap();
    assert_eq!(rows.len(), crate::app::shortcuts::all().len());
    let has = |keys: &str, context: &str, run: &str| {
        rows.iter().any(|r| r["keys"] == keys && r["context"] == context && r["run"] == run)
    };
    let here = host_shell::words::say;
    assert!(has(&here("Cmd+C"), "scene", "shell"));
    assert!(has(&here("Cmd+C"), "data", "shell"));
    assert!(has(&here("Cmd+/"), "global", "shell"));
    assert!(has("Tab", "form", "panel"));
    assert!(has(&here("Cmd+B"), "mesh-edit", "panel"));
    let contexts = all["contexts"].as_array().unwrap();
    assert!(contexts.iter().any(|c| c["id"] == "viewport" && c["parent"] == "scene"));

    let scene = call(&mut api, &mut app, m::SHORTCUT_LIST, json!({"context": "scene"}));
    let scene = scene["shortcuts"].as_array().unwrap();
    assert!(!scene.is_empty() && scene.iter().all(|r| r["context"] == "scene"));
    assert_eq!(
        code_of(api.call(&mut app, m::SHORTCUT_LIST, json!({"context": "kitchen"}))),
        code::INVALID_PARAMS
    );
}

/// The `fields` of a `clipboard.paste` review, as (label, new) of each
/// change and (label, why) of each skip.
fn review(api: &mut Api, app: &mut App, params: Value) -> (Vec<(String, Value)>, Vec<(String, String)>) {
    let mut params = params;
    params["review"] = json!(true);
    let got = call(api, app, m::CLIPBOARD_PASTE, params);
    let list = |key: &str| got["review"][key].as_array().cloned().unwrap_or_default();
    (
        list("changes")
            .iter()
            .map(|c| (c["label"].as_str().unwrap().to_owned(), c["new"].clone()))
            .collect(),
        list("skipped")
            .iter()
            .map(|c| (c["label"].as_str().unwrap().to_owned(), c["why"].as_str().unwrap().to_owned()))
            .collect(),
    )
}

/// Several fields copy together, with their relative path, label, kind and
/// value; they paste onto another element of the list, matched by name,
/// as one undo step, after a review that edits nothing.
#[test]
fn copied_fields_paste_onto_another_element_as_one_undo_step() {
    let t = Temp::new("clip-fields-element");
    let (mut app, mut api, weap) = weapon(&t);
    let copied = call(
        &mut api,
        &mut app,
        m::CLIPBOARD_COPY,
        json!({"what": "fields", "tag": weap, "path": "parts[0]", "names": ["item", "value"]}),
    );
    assert_eq!(copied["clipboard"]["kind"], "fields");
    assert!(!app.is_dirty(), "a copy edits nothing");
    let fields = copied["clipboard"]["clip"]["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[1]["path"], "value");
    assert_eq!(fields[1]["label"], "Value");
    assert_eq!(fields[1]["value"], json!(7));
    assert_eq!(fields[0]["value"], json!(KIT));
    // The system clipboard holds the same group as readable JSON.
    let text: Value = serde_json::from_str(copied["clipboard"]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text["fields"][1]["value"], json!(7));

    let to = json!({"to": "fields", "tag": weap, "path": "parts[1]"});
    let (changes, skipped) = review(&mut api, &mut app, to.clone());
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(skipped.is_empty(), "{skipped:?}");
    assert_eq!(parts(&app), [json!(7), json!(9)], "a review edits nothing");

    call(&mut api, &mut app, m::CLIPBOARD_PASTE, to);
    assert_eq!(parts(&app), [json!(7), json!(7)]);
    assert_eq!(field(&app, "parts[1].item"), json!(KIT));
    app.dispatch(Action::Undo);
    assert_eq!(parts(&app), [json!(7), json!(9)], "one undo restores both fields");
    assert_eq!(field(&app, "parts[1].item"), Value::Null);
}

/// The same tag's own fields copy and paste back, a paste that changes
/// nothing is refused, and one undo restores every field.
#[test]
fn copied_fields_paste_back_onto_the_same_tag() {
    let t = Temp::new("clip-fields-same");
    let (mut app, mut api, weap) = weapon(&t);
    call(
        &mut api,
        &mut app,
        m::CLIPBOARD_COPY,
        json!({"what": "fields", "tag": weap, "path": "", "names": ["speed", "flags", "mode"]}),
    );
    let to = json!({"to": "fields", "tag": weap, "path": ""});
    // Everything already holds the value.
    refusal(&mut api, &mut app, m::CLIPBOARD_PASTE, to.clone());
    let (speed, flags, mode) = (field(&app, "speed"), field(&app, "flags"), field(&app, "mode"));
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "speed", "value": 1.0}));
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "mode", "value": "off"}));
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "flags", "value": []}));
    call(&mut api, &mut app, m::CLIPBOARD_PASTE, to);
    assert_eq!((field(&app, "speed"), field(&app, "flags"), field(&app, "mode")), (speed, flags, mode));
    app.dispatch(Action::Undo);
    assert_eq!(field(&app, "speed"), json!(1.0));
    assert_eq!(field(&app, "mode"), json!("off"), "one undo takes back all three");
}

/// A field that matches by name needs the kind too; one that does not
/// match by name is found by label and kind; the rest are skipped with a
/// reason.
#[test]
fn fields_match_by_name_then_label_and_skip_with_a_reason() {
    let t = Temp::new("clip-fields-match");
    let (mut app, mut api, weap) = weapon(&t);
    let speed = call(
        &mut api,
        &mut app,
        m::CLIPBOARD_COPY,
        json!({"what": "fields", "tag": weap, "path": "", "names": ["speed"]}),
    );
    let kind = speed["clipboard"]["clip"]["fields"][0]["kind"].clone();
    let group = |fields: Value| {
        json!({"h2studio": 1, "kind": "fields", "group": "weap", "layout": "weapon", "fields": fields})
            .to_string()
    };
    let text = group(json!([
        // By label and kind: no field of this name.
        {"path": "old_speed", "label": "Speed", "kind": kind, "value": 6.5},
        // The name is here, the kind is not.
        {"path": "mode", "label": "Mode", "kind": kind, "value": 1.0},
        {"path": "gone", "label": "Gone", "kind": kind, "value": 1.0},
    ]));
    let to = json!({"to": "fields", "tag": weap, "path": "", "text": text});
    let (changes, skipped) = review(&mut api, &mut app, to.clone());
    assert_eq!(changes, [("Speed".to_owned(), json!(6.5))]);
    assert_eq!(skipped.len(), 2, "{skipped:?}");
    assert!(skipped[0].0 == "Mode" && skipped[0].1.starts_with("kind mismatch"), "{skipped:?}");
    assert!(skipped[1].0 == "Gone" && skipped[1].1.contains("no matching"), "{skipped:?}");
    call(&mut api, &mut app, m::CLIPBOARD_PASTE, to);
    assert_eq!(field(&app, "speed"), json!(6.5));
    assert_eq!(field(&app, "mode"), json!("auto"), "the mismatched kind was left alone");
}

/// Fields copied from one tag paste onto another tag of the same group;
/// a field the other tag does not have is skipped.
#[test]
fn copied_fields_paste_onto_another_tag_of_the_group() {
    let t = Temp::new("clip-fields-a");
    let (mut app, mut api, weap) = weapon(&t);
    let copied = call(
        &mut api,
        &mut app,
        m::CLIPBOARD_COPY,
        json!({"what": "fields", "tag": weap, "path": "", "names": ["speed", "flags", "mode"]}),
    );
    let text = copied["clipboard"]["text"].as_str().unwrap().to_owned();
    // The other tag has `mode` unnamed.
    let other = Temp::new("clip-fields-b");
    let (mut b, ..) = tag_tests::app_partial(&other.0);
    let mut api_b = Api::new();
    call(&mut api_b, &mut b, m::TAG_SET, json!({"tag": weap, "path": "speed", "value": 1.0}));
    let to = json!({"to": "fields", "tag": weap, "path": "", "text": text});
    let (changes, skipped) = review(&mut api_b, &mut b, to.clone());
    assert_eq!(changes, [("Speed".to_owned(), json!(2.5))]);
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0].0, "Mode");
    call(&mut api_b, &mut b, m::CLIPBOARD_PASTE, to);
    let (at, _, f) = tag_api::resolve(&b.tags, tag_tests::weap_id(), "speed").unwrap();
    assert_eq!(tag_api::value(&b.tags, tag_tests::weap_id(), at, &f), json!(2.5));
}

/// A tag that may not be written refuses the paste, with its reason, and
/// nothing changes.
#[test]
fn copied_fields_do_not_paste_onto_a_read_only_tag() {
    let t = Temp::new("clip-fields-readonly");
    let (mut app, mut api, weap) = weapon(&t);
    call(
        &mut api,
        &mut app,
        m::CLIPBOARD_COPY,
        json!({"what": "fields", "tag": weap, "path": "", "names": ["speed"]}),
    );
    // The scenario tag belongs to Scene.
    let scenario = format!("{:#010x}", scenario_edit::fixture::id(1).0);
    let why = refusal(
        &mut api,
        &mut app,
        m::CLIPBOARD_PASTE,
        json!({"to": "fields", "tag": scenario, "path": ""}),
    );
    assert!(!why.is_empty());
    assert!(!app.is_dirty(), "a refused paste edits nothing");
}

#[test]
fn showing_a_conflict_never_changes_a_persons_shortcuts() {
    let t = Temp::new("shortcut-show");
    let mut app = app(&t);
    let mut api = Api::new();
    let before = crate::app::shortcuts::all();
    let asked = json!({"context":"scene","default":"G","try":"F5"});
    let preview = call(&mut api, &mut app, m::SHORTCUT_SHOW, asked);
    assert_eq!(preview["clashes"], json!(["Play"]));
    assert_eq!(crate::app::shortcuts::all(), before);
    assert_eq!(app.interact.show_shortcut.unwrap().1.unwrap().key, "F5");
    let invalid = json!({"context":"scene","default":"G","try":"Escape"});
    assert_eq!(code_of(api.call(&mut app, m::SHORTCUT_SHOW, invalid)), code::INVALID_PARAMS);
}
