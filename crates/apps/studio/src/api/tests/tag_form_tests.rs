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

/// `tag.reference` reads a reference row's buttons and presses Clear.
#[test]
fn reference_reads_the_row_and_clears_it() {
    let t = Temp::new("form-reference");
    let (mut app, mut api, weap) = weapon(&t);
    let row = call(&mut api, &mut app, m::TAG_REFERENCE, json!({"tag": weap, "path": "parts[0].item"}));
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
    assert_eq!(cleared["target"], Value::Null);
    assert_eq!(cleared["text"], "No tag");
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
    assert_eq!((page["in_project"].clone(), page["chip"].clone()), (json!(false), Value::Null));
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
    assert_eq!(
        (edited["in_project"].clone(), edited["chip"].clone()),
        (json!(true), json!("In project"))
    );
    assert_eq!(app.edits.picker, None, "nothing was asked");
    app.dispatch(Action::Undo);
    let undone = call(&mut api, &mut app, m::TAG_FORM, json!({"tag": weap}));
    assert_eq!(undone["in_project"], false, "the disc's tag again");
}
