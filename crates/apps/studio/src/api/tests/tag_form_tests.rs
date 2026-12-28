//! The one-page form over the agent API (docs/apps/studio/editor-tags.md, "The
//! form"): `tag.block.insert`, `tag.block.clear`, `tag.reference` and
//! `tag.form`, on the invented weapon of `app/tag_tests.rs` (two parts in
//! a block with room for two: the kit with value 7, no tag with 9).
use super::*;
use crate::app::tag_tests;

fn weapon(t: &Temp) -> (App, Api, String) {
    let (app, ..) = tag_tests::app(&t.0);
    (app, Api::new(), format!("{:#010x}", tag_tests::weap_id().0))
}

fn values(api: &mut Api, app: &mut App, weap: &str) -> Vec<Value> {
    let read = call(api, app, m::TAG_READ, json!({"tag": weap}));
    read["fields"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["value"].clone())
        .collect()
}

/// `tag.block.insert` puts a blank element at the index, one undo step;
/// a full block and an index past the count are refused with the reason.
#[test]
fn block_insert_puts_a_blank_element_at_the_index() {
    let t = Temp::new("form-insert");
    let (mut app, mut api, weap) = weapon(&t);
    let full = api
        .call(&mut app, m::TAG_BLOCK_INSERT, json!({"tag": weap, "path": "parts", "index": 0}))
        .unwrap_err();
    assert_eq!(full.code, code::REFUSED);
    assert!(full.message.contains("full"), "{}", full.message);
    assert!(!app.is_dirty());

    call(&mut api, &mut app, m::TAG_BLOCK_REMOVE, json!({"tag": weap, "path": "parts", "index": 1}));
    let v = call(
        &mut api,
        &mut app,
        m::TAG_BLOCK_INSERT,
        json!({"tag": weap, "path": "parts", "index": 0}),
    );
    assert_eq!(v, json!({"count": 2, "index": 0}));
    assert_eq!(values(&mut api, &mut app, &weap), [json!(0), json!(7)]);
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::TAG_BLOCK_INSERT,
            json!({"tag": weap, "path": "parts", "index": 3}),
        )),
        code::REFUSED
    );
    app.dispatch(Action::Undo);
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7)]);
    // The scenario's placement lists are the Scenario tool's.
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::TAG_BLOCK_INSERT,
            json!({"tag": "scnr", "path": "netgame_flags", "index": 0}),
        )),
        code::REFUSED
    );
}

/// `tag.block.clear` empties the block in one undo step; an empty block
/// is refused.
#[test]
fn block_clear_removes_every_element_in_one_step() {
    let t = Temp::new("form-clear");
    let (mut app, mut api, weap) = weapon(&t);
    let v = call(&mut api, &mut app, m::TAG_BLOCK_CLEAR, json!({"tag": weap, "path": "parts"}));
    assert_eq!(v, json!({"count": 0, "removed": 2}));
    assert!(values(&mut api, &mut app, &weap).is_empty());
    let again = api
        .call(&mut app, m::TAG_BLOCK_CLEAR, json!({"tag": weap, "path": "parts"}))
        .unwrap_err();
    assert_eq!(again.code, code::REFUSED);
    assert!(again.message.contains("no elements"), "{}", again.message);
    // The room it had takes an add again.
    let add = call(&mut api, &mut app, m::TAG_BLOCK_ADD, json!({"tag": weap, "path": "parts"}));
    assert_eq!(add["count"], 1);
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7), json!(9)]);
    assert!(!app.is_dirty());
}

/// `tag.block.move` puts an element at another index in one undo step,
/// and `tag.block.remove` takes a chunk (`indices`, or `from` to `to`) as
/// one step too; an index past the count is refused.
#[test]
fn block_move_reorders_and_remove_takes_a_chunk() {
    let t = Temp::new("form-move");
    let (mut app, mut api, weap) = weapon(&t);
    let moved = call(
        &mut api,
        &mut app,
        m::TAG_BLOCK_MOVE,
        json!({"tag": weap, "path": "parts", "from": 0, "to": 1}),
    );
    assert_eq!(moved, json!({"count": 2, "index": 1}));
    assert_eq!(values(&mut api, &mut app, &weap), [json!(9), json!(7)]);
    app.dispatch(Action::Undo);
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7), json!(9)]);
    assert!(!app.is_dirty(), "one undo step");
    for (from, to) in [(0, 0), (0, 2), (2, 0)] {
        assert_eq!(
            code_of(api.call(
                &mut app,
                m::TAG_BLOCK_MOVE,
                json!({"tag": weap, "path": "parts", "from": from, "to": to}),
            )),
            code::REFUSED,
            "{from} to {to}"
        );
    }

    let gone = call(
        &mut api,
        &mut app,
        m::TAG_BLOCK_REMOVE,
        json!({"tag": weap, "path": "parts", "indices": [1, 0]}),
    );
    assert_eq!(gone, json!({"count": 0, "removed": 2}));
    app.dispatch(Action::Undo);
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7), json!(9)], "the chunk is one step");
    assert!(!app.is_dirty());
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::TAG_BLOCK_REMOVE,
            json!({"tag": weap, "path": "parts", "indices": [0, 5]}),
        )),
        code::REFUSED
    );
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7), json!(9)], "all of the chunk, or none");
    let one = call(
        &mut api,
        &mut app,
        m::TAG_BLOCK_REMOVE,
        json!({"tag": weap, "path": "parts", "from": 1, "to": 1}),
    );
    assert_eq!(one, json!({"count": 1, "removed": 1}));
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7)]);
}

/// The well's picker and arrow and the row menu's Import and Clear keep
/// their API action keys. Clearing leaves the picker available, preserves
/// the kind word and can be undone once.
#[test]
fn reference_reads_the_row_and_clears_it() {
    let t = Temp::new("form-reference");
    let (mut app, mut api, weap) = weapon(&t);
    let row = call(&mut api, &mut app, m::TAG_REFERENCE, json!({"tag": weap, "path": "parts[0].item"}));
    assert_eq!(row["state"], "set");
    assert_eq!(row["text"], "itmc  kit");
    assert_eq!(row["target"]["name"], "objects\\test\\kit");
    assert_eq!(row["target"]["group"], "itmc");
    assert_eq!(row["kinds"][0]["group"], "itmc");
    // The kit's group has no layout in the invented registry: Import is refused.
    assert_eq!(
        row["buttons"],
        json!({"pick": null, "open": null, "import": crate::app::tag_doc::NO_LAYOUT, "clear": null})
    );
    assert!(row.get("cleared").is_none(), "nothing was asked");

    let cleared = call(
        &mut api,
        &mut app,
        m::TAG_REFERENCE,
        json!({"tag": weap, "path": "parts[0].item", "clear": true}),
    );
    assert_eq!(cleared["cleared"], true);
    assert_eq!(cleared["state"], "none");
    assert_eq!(cleared["target"], Value::Null);
    assert_eq!(cleared["text"], "No tag");
    assert_eq!(cleared["buttons"]["pick"], Value::Null);
    assert_eq!(
        app.tags.read(tag_tests::weap_id(), tag_tests::PARTS, 4).unwrap(),
        map::FourCC(*b"itmc").as_u32().to_le_bytes()
    );
    assert!(cleared["buttons"]["clear"].is_string(), "nothing left to clear");
    assert!(cleared["buttons"]["open"].is_string());
    let again = call(
        &mut api,
        &mut app,
        m::TAG_REFERENCE,
        json!({"tag": weap, "path": "parts[0].item", "clear": true}),
    );
    assert_eq!(again["cleared"], false, "no step for a reference to no tag");
    app.dispatch(Action::Undo);
    let back = call(&mut api, &mut app, m::TAG_REFERENCE, json!({"tag": weap, "path": "parts[0].item"}));
    assert_eq!(back["target"]["name"], "objects\\test\\kit");
    assert!(!app.is_dirty(), "one undo step");
    assert_eq!(
        code_of(api.call(&mut app, m::TAG_REFERENCE, json!({"tag": weap, "path": "speed"}))),
        code::INVALID_PARAMS
    );
}

/// `tag.form` opens and folds bars, picks the element one shows, says
/// which commands are on, and says when the first edit has brought the
/// tag into the project.
#[test]
fn form_drives_the_bars_and_says_when_the_tag_is_in_the_project() {
    let t = Temp::new("form-bars");
    let (mut app, mut api, weap) = weapon(&t);
    let page = call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap}));
    assert_eq!(page["path"], "");
    assert_eq!(page["in_project"], false);
    assert!(page.get("chip").is_none(), "the head and the Changes tab say it, not a chip on the form");
    assert_eq!(page["notes"], json!([]));
    let bar = &page["blocks"][0];
    assert_eq!(page["blocks"].as_array().unwrap().len(), 1);
    assert_eq!(
        (bar["path"].clone(), bar["label"].clone(), bar["open"].clone()),
        (json!("parts"), json!("Parts"), json!(false))
    );
    assert_eq!((bar["count"].clone(), bar["capacity"].clone()), (json!(2), json!(2)));
    assert_eq!(
        (bar["element"].clone(), bar["element_text"].clone(), bar["position"].clone()),
        (json!(0), json!("0  kit"), json!("1 of 2"))
    );
    assert_eq!(bar["opens"], "list");
    // Full: the commands that add say so; the deletions are on.
    assert!(bar["buttons"]["add"].as_str().unwrap().contains("full"));
    assert!(bar["buttons"]["insert"].is_string() && bar["buttons"]["duplicate"].is_string());
    assert!(bar["buttons"]["delete"].is_null() && bar["buttons"]["delete_all"].is_null());

    let opened = call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap, "open": ["parts"]}));
    assert_eq!(opened["blocks"][0]["open"], true);
    assert!(app.tag_fields.form.is_open(tag_tests::weap_id(), "parts"), "the window's state");
    let picked = call(
        &mut api,
        &mut app,
        m::TAG_FORM,
        json!({"tag": weap, "all": "closed", "element": {"path": "parts", "index": 1}}),
    );
    assert_eq!(
        (picked["blocks"][0]["open"].clone(), picked["blocks"][0]["element_text"].clone()),
        (json!(true), json!("1")),
        "a pick opens the bar"
    );
    assert_eq!(picked["blocks"][0]["position"], "2 of 2");
    assert_eq!(picked["blocks"][0]["buttons"]["add"], crate::app::tag_doc::GROWTH_REFUSAL);
    let folded = call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap, "close": ["parts"]}));
    assert_eq!(folded["blocks"][0]["open"], false);
    assert_eq!(folded["blocks"][0]["element"], 1, "the pick is kept");
    let all = call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap, "all": "open"}));
    assert_eq!(all["blocks"][0]["open"], true);
    for bad in [
        json!({"tag": weap, "open": ["speed"]}),
        json!({"tag": weap, "all": "ajar"}),
        json!({"tag": weap, "element": {"path": "parts", "index": 2}}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::TAG_FORM, bad)), code::INVALID_PARAMS);
    }

    // An element shown alone has its own page: the part has no list.
    let part = call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap, "path": "parts[1]"}));
    assert_eq!((part["path"].clone(), part["blocks"].clone()), (json!("parts[1]"), json!([])));

    // The first edit brings the tag into the project, with nothing asked.
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "speed", "value": 4.0}));
    let edited = call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap}));
    assert_eq!(edited["in_project"], true);
    assert_eq!(app.edits.picker, None, "nothing was asked");
    app.dispatch(Action::Undo);
    let undone = call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap}));
    assert_eq!(undone["in_project"], false, "the disc's tag again");
}

/// The speed's bytes as a float.
fn speed(app: &App) -> f32 {
    let b = app.tags.read(tag_tests::weap_id(), tag_tests::WEAP, 4).unwrap();
    f32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// The page key of a tag of the open map (`tag:<group>:<path>`).
fn tag_key(app: &App, id: map::TagId) -> String {
    let t = app.tags.tag(id).unwrap();
    format!("tag:{}:{}", ::tags::defs::fourcc_text(t.group), t.name)
}

/// A drag on a number row writes every frame with the row's merge key
/// (`fields::write_action`) and seals when it ends: the whole drag is one
/// undo step, and the next drag is another.
#[test]
fn a_drag_on_a_number_row_is_one_undo_step() {
    let t = Temp::new("form-drag");
    let (mut app, ..) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let at = tag_tests::WEAP;
    for v in [2.6f32, 2.9, 3.4] {
        app.dispatch(crate::fields::write_action(weap, at, v.to_le_bytes().to_vec(), "speed"));
    }
    app.dispatch(Action::Tag(crate::app::TagAction::Seal));
    assert_eq!(speed(&app), 3.4);
    for v in [3.0f32, 1.5] {
        app.dispatch(crate::fields::write_action(weap, at, v.to_le_bytes().to_vec(), "speed"));
    }
    app.dispatch(Action::Tag(crate::app::TagAction::Seal));
    app.dispatch(Action::Undo);
    assert_eq!(speed(&app), 3.4, "the second drag is its own step");
    app.dispatch(Action::Undo);
    assert_eq!(speed(&app), 2.5, "the first drag is one step");
    assert!(!app.is_dirty());
}

/// An edit made in a tag's form is the document's, not the page's: away
/// to another tab and back, the row still holds it, marked edited, and
/// one undo takes it back.
#[test]
fn an_edit_survives_a_tab_round_trip() {
    let t = Temp::new("form-tab-trip");
    let (mut app, ..) = tag_tests::app(&t.0);
    let (mut api, weap) = (Api::new(), tag_tests::weap_id());
    let (weap_key, kit_key) = (tag_key(&app, weap), tag_key(&app, fixture::id(3)));
    app.go(crate::app::shell::Dest::Key(weap_key.clone())).unwrap();
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(weap)));
    let id = format!("{:#010x}", weap.0);
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": id, "path": "speed", "value": 4.0}));

    app.go(crate::app::shell::Dest::Key(kit_key)).unwrap();
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(fixture::id(3))));
    app.go(crate::app::shell::Dest::Key(weap_key)).unwrap();
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(weap)));
    assert_eq!(speed(&app), 4.0);
    let rows = crate::fields::rows(
        &app.tags,
        weap,
        app.tags.tag(weap).unwrap().address,
        app.tags.layout(weap).unwrap(),
        &crate::fields::row::Context {
            link: crate::fields::Link::Off,
            issues: crate::play::issues::IssueIndex::empty(),
            prefix: "",
        },
    );
    let row = rows.iter().find(|r| r.path == "speed").unwrap();
    assert!(row.edited, "the row is marked edited after the round trip");
    app.dispatch(Action::Undo);
    assert_eq!(speed(&app), 2.5);
}

/// A reference row's **Open** goes through `App::go`: the target's tab,
/// the one every other link to the tag opens. In the inspector it follows
/// the trail (Back returns to the field); on a browsed map it shows the
/// tag in place.
#[test]
fn a_reference_rows_open_goes_through_app_go() {
    let t = Temp::new("form-ref-open");
    let (mut app, ..) = tag_tests::app(&t.0);
    let (weap, kit) = (tag_tests::weap_id(), fixture::id(3));
    let key = tag_key(&app, kit);
    let jump = crate::fields::reference_jump(&app.tags, None, "parts[0].", "item", kit, false);
    assert_eq!(jump, Action::Go(crate::app::shell::Dest::Key(key)));
    app.dispatch(jump);
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(kit)));
    let tabs = app.tabs().len();
    app.dispatch(crate::fields::reference_jump(&app.tags, None, "parts[0].", "item", kit, false));
    assert_eq!(app.tabs().len(), tabs, "the same tab again, not a second one");

    let follow = crate::fields::reference_jump(&app.tags, Some(&[weap]), "parts[0].", "item", kit, false);
    assert_eq!(follow, crate::fields::reference_action(Some(&[weap]), "parts[0].", "item", kit));
    assert!(matches!(follow, Action::Navigate(crate::app::NavAction::Follow { .. })));
    let browsed = crate::fields::reference_jump(&app.tags, None, "parts[0].", "item", kit, true);
    assert_eq!(browsed, Action::Tag(crate::app::TagAction::Select(kit)));
}

/// A row's **Reset to saved** runs `tag_api::reset`: the file's value
/// back in one undo step, and nothing to do (the menu item off) once it
/// has it.
#[test]
fn a_rows_reset_puts_the_file_value_back() {
    let t = Temp::new("form-reset");
    let (mut app, ..) = tag_tests::app(&t.0);
    let weap = tag_tests::weap_id();
    let set = crate::app::tag_api::set_field(&app.tags, weap, "speed", &json!(4.0)).unwrap();
    app.dispatch(Action::Tag(set));
    let reset = crate::app::tag_api::reset(&app.tags, weap, "speed").unwrap().unwrap();
    app.dispatch(Action::Tag(reset));
    app.dispatch(Action::Tag(crate::app::TagAction::Seal));
    assert_eq!(speed(&app), 2.5);
    assert_eq!(crate::app::tag_api::reset(&app.tags, weap, "speed"), Ok(None), "nothing to put back");
    app.dispatch(Action::Undo);
    assert_eq!(speed(&app), 4.0, "the reset is one step");

    // A package changes Saved, leaving Disc untouched.
    app.tags.fold_base();
    let reset = |app: &App, disc| crate::app::tag_api::reset_to(&app.tags, weap, "speed", disc).unwrap();
    assert_eq!(reset(&app, false), None);
    app.dispatch(Action::Tag(reset(&app, true).unwrap()));
    app.dispatch(Action::Tag(crate::app::TagAction::Seal));
    assert_eq!(speed(&app), 2.5);
    assert_eq!(reset(&app, true), None);
    app.dispatch(Action::Tag(reset(&app, false).unwrap()));
    assert_eq!(speed(&app), 4.0);
    assert!(crate::app::tag_api::reset_to(&app.tags, weap, "parts", true).is_err());
}

/// `tag.table` reads a page of a list's element table with its head: the
/// count and room, where its changes are kept and why each command is
/// off. A sort and a filter keep the real indices; `compare` lays two
/// elements side by side; a bad sort or compare is refused.
#[test]
fn table_reads_a_page_with_its_head() {
    let t = Temp::new("form-table");
    let (mut app, mut api, weap) = weapon(&t);
    let parts = |extra: Value| {
        let mut p = json!({"tag": weap, "path": "parts"});
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    let v = call(&mut api, &mut app, m::TAG_TABLE, parts(json!({})));
    assert_eq!((v["count"].clone(), v["matched"].clone()), (json!(2), json!(2)));
    assert_eq!(v["opens"], "list");
    assert_eq!(v["columns"], json!(["item", "value"]));
    assert_eq!(v["rows"][0]["title"], "kit");
    assert_eq!(v["rows"][1]["cells"][1], 9);
    assert_eq!(v["rows"][1]["title"], "1", "index fallback for an unset reference");
    assert_eq!(v["head"], "2 of 2");
    assert_eq!(v["destination"], "export_map");
    assert_eq!(v["full"], true);
    assert!(v["commands"]["add"].as_str().unwrap().contains("full"));
    assert_eq!(v["commands"]["delete"], Value::Null);
    assert_eq!(v["index_fields"], json!([]));

    let sorted = call(&mut api, &mut app, m::TAG_TABLE, parts(json!({"sort": "-value"})));
    assert_eq!(sorted["rows"][0]["index"], 1, "a sort keeps the real indices");
    let found = call(&mut api, &mut app, m::TAG_TABLE, parts(json!({"filter": "=9"})));
    assert_eq!((found["matched"].clone(), found["rows"][0]["index"].clone()), (json!(1), json!(1)));
    let compared = call(&mut api, &mut app, m::TAG_TABLE, parts(json!({"compare": [0, 1]})));
    assert_eq!(compared["compare"]["differing"], 2);
    for bad in [json!({"sort": "nope"}), json!({"compare": [0, 5]}), json!({"columns": ["nope"]})] {
        assert_eq!(code_of(api.call(&mut app, m::TAG_TABLE, parts(bad.clone()))), code::INVALID_PARAMS, "{bad}");
    }
    assert!(!app.is_dirty(), "a table only reads");
}

/// Many elements go in, move and are copied by one call each, one undo
/// step each; `tag.elements` gives the facts that tell them apart and
/// pages around an entry.
#[test]
fn chunks_are_copied_moved_and_inserted_in_one_step() {
    let t = Temp::new("form-chunks");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map_at_end(), tag_tests::registry());
    app.dispatch(Action::SetAllowGrowth(true));
    let mut api = Api::new();
    let weap = format!("{:#010x}", tag_tests::weap_id().0);
    let on = |more: Value| {
        let mut p = json!({"tag": weap, "path": "parts"});
        for (k, v) in more.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };
    let copied = call(&mut api, &mut app, m::TAG_BLOCK_DUPLICATE, on(json!({"from": 0, "to": 1})));
    assert_eq!(copied, json!({"count": 4, "index": 2}));
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7), json!(9), json!(7), json!(9)]);
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "parts[2].value", "value": 1}));
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "parts[3].value", "value": 2}));

    let moved = call(&mut api, &mut app, m::TAG_BLOCK_MOVE, on(json!({"indices": [3, 2], "to": 0})));
    assert_eq!(moved, json!({"count": 4, "index": 0}));
    assert_eq!(values(&mut api, &mut app, &weap), [json!(1), json!(2), json!(7), json!(9)]);

    let blank = call(&mut api, &mut app, m::TAG_BLOCK_INSERT, on(json!({"index": 1, "count": 2})));
    assert_eq!(blank, json!({"count": 6, "index": 1}));
    app.dispatch(Action::Undo);
    assert_eq!(values(&mut api, &mut app, &weap).len(), 4, "one step");
    assert_eq!(code_of(api.call(&mut app, m::TAG_BLOCK_INSERT, on(json!({"index": 1, "count": 0})))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::TAG_BLOCK_MOVE, on(json!({"indices": [9], "to": 0})))), code::REFUSED);

    let rows = call(&mut api, &mut app, m::TAG_ELEMENTS, on(json!({"around": 3, "limit": 2})));
    assert_eq!((&rows["offset"], &rows["elements"][1]["index"]), (&json!(2), &json!(3)));
    assert_eq!(rows["elements"][1]["facts"][0], json!({"field": "value", "label": "Value", "text": "Value 9"}));
    assert_eq!(rows["elements"][1]["path"], "parts[3]");
    let found = call(&mut api, &mut app, m::TAG_ELEMENTS, on(json!({"filter": "value 9"})));
    assert_eq!(found["elements"].as_array().unwrap().len(), 1);
    assert_eq!(code_of(api.call(&mut app, m::TAG_ELEMENTS, on(json!({"around": 4})))), code::INVALID_PARAMS);
}

/// Copied elements paste into a list of the same element as one step, and
/// the clip says where it is from; a chunk duplicates in place.
#[test]
fn the_clipboard_takes_a_chunk_and_says_where_it_is_from() {
    let t = Temp::new("form-clip");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map_at_end(), tag_tests::registry());
    app.dispatch(Action::SetAllowGrowth(true));
    let mut api = Api::new();
    let weap = format!("{:#010x}", tag_tests::weap_id().0);
    let both = json!({"what": "elements", "tag": weap, "path": "parts", "indices": [0, 1]});
    let held = call(&mut api, &mut app, m::CLIPBOARD_COPY, both.clone());
    let from = &held["clipboard"]["clip"]["from"];
    assert_eq!((&from["path"], &from["count"]), (&json!("parts"), &json!(2)), "{from}");
    let done = call(&mut api, &mut app, m::CLIPBOARD_PASTE, json!({"to": "element", "tag": weap, "path": "parts[0]"}));
    assert_eq!(done["index"], 0);
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7), json!(9), json!(7), json!(9)]);
    app.dispatch(Action::Undo);
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7), json!(9)], "one step");
    let done = call(&mut api, &mut app, m::CLIPBOARD_DUPLICATE, both);
    assert_eq!(done["index"], 2);
    assert_eq!(values(&mut api, &mut app, &weap), [json!(7), json!(9), json!(7), json!(9)]);

    // Elements that name tags are numbers of the map they were copied in:
    // with the names beside them they are found by name, without they are
    // left empty, never the number, and the answer says which.
    let mut clip = held["clipboard"]["clip"].clone();
    clip["from"]["map"] = json!("somewhere_else");
    let named = json!({"to": "field", "tag": weap, "path": "parts", "text": clip.to_string()});
    assert!(api.call(&mut app, m::CLIPBOARD_PASTE, named).is_ok());
    clip.as_object_mut().unwrap().remove("contents");
    let paste = json!({"to": "field", "tag": weap, "path": "parts", "text": clip.to_string()});
    let done = call(&mut api, &mut app, m::CLIPBOARD_PASTE, paste);
    let at = done["index"].as_u64().unwrap() as u32;
    let did = done["did"][0].as_str().unwrap();
    assert!(did.contains("cleared unresolved references from somewhere_else") && did.contains(&format!("parts[{at}].item")), "{did}");
    let item = |n: u32| {
        let (at, _, f) = crate::app::tag_api::resolve(&app.tags, tag_tests::weap_id(), &format!("parts[{n}].item")).unwrap();
        app.tags.read(tag_tests::weap_id(), at + f.offset + 4, 4).unwrap()
    };
    assert_eq!(item(at), u32::MAX.to_le_bytes());
    assert_ne!(item(0), u32::MAX.to_le_bytes(), "the ones here keep theirs");
}

#[test]
fn form_queues_a_picker_and_validates_the_whole_selection() {
    let t = Temp::new("form-picker");
    let (mut app, mut api, weap) = weapon(&t);
    let params = |picked: Value, search: Value| json!({
        "tag": weap, "element": {"path": "parts", "index": 1, "picked": picked, "search": search}
    });
    let page = call(&mut api, &mut app, m::TAG_FORM, params(json!([1, 0, 0]), json!("kit")));
    assert_eq!(page["blocks"][0]["element"], 1);
    let request = app.tag_fields.form.picker.as_ref().unwrap();
    assert_eq!(request.picked, [0, 1]);
    assert_eq!(request.search.as_deref(), Some("kit"));
    for bad in [params(json!([0]), json!("")), params(json!([1, 2]), json!("")), params(json!([1]), json!(1))] {
        assert_eq!(code_of(api.call(&mut app, m::TAG_FORM, bad)), code::INVALID_PARAMS);
    }
    call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap, "close": ["parts"]}));
    assert!(app.tag_fields.form.picker.is_none());
}

#[test]
fn link_field_drag_validates_the_destination_and_undoes_once() {
    let t = Temp::new("link-field");
    let (mut app, mut api, weap) = weapon(&t);
    let path = "parts[1].item";
    let payload = json!({"field": {"tag": weap, "path": path}});
    let kit = "tag:itmc:objects\\test\\kit";
    let before = app.tags.undo_len();

    let wrong = json!({"payload": payload, "target": {"tag": "tag:itmc:unknown"}});
    let check = call(&mut api, &mut app, m::DROP_CHECK, wrong.clone());
    assert_eq!(check["ok"], false);
    assert_eq!(code_of(api.call(&mut app, m::DROP_APPLY, wrong)), code::REFUSED);
    assert_eq!(app.tags.undo_len(), before);

    let drop = json!({"payload": payload, "target": {"tag": kit}});
    assert_eq!(call(&mut api, &mut app, m::DROP_CHECK, drop.clone())["ok"], true);
    call(&mut api, &mut app, m::DROP_APPLY, drop);
    assert_eq!(app.tags.undo_len(), before + 1);
    let row = call(&mut api, &mut app, m::TAG_REFERENCE, json!({"tag": weap, "path": path}));
    assert_eq!(row["target"]["name"], "objects\\test\\kit");
    let choices = call(&mut api, &mut app, m::TAG_CHOICES, json!({"tag": weap, "path": path}));
    assert_eq!(choices["recent"][0]["name"], "objects\\test\\kit");

    app.dispatch(Action::Undo);
    let row = call(&mut api, &mut app, m::TAG_REFERENCE, json!({"tag": weap, "path": path}));
    assert_eq!(row["state"], "none");
    assert_eq!(app.tags.undo_len(), before);

    let other_field = json!({"payload": payload, "target": {"field": {"tag": weap, "path": "parts[0].item"}}});
    call(&mut api, &mut app, m::DROP_APPLY, other_field);
    assert_eq!(app.tags.undo_len(), before + 1);
    let row = call(&mut api, &mut app, m::TAG_REFERENCE, json!({"tag": weap, "path": path}));
    assert_eq!(row["target"]["name"], "objects\\test\\kit");
}
