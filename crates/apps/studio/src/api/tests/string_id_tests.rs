//! `string_id.*` (docs/apps/studio/string-ids.md): the map's names, what
//! uses them, and a rename or a merge of one everywhere, on the invented
//! weapon and kit of `app/tag_tests.rs::names_registry`.
use super::*;
use crate::app::string_ids;
use crate::app::{tag_api, tag_tests};

/// The weapon's label and its second part's mount, and the kit's label,
/// all joined by `gunner`; the parts are `left` and `right`.
fn joined(t: &Temp) -> (App, Api) {
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map(), tag_tests::names_registry());
    let mut api = Api::new();
    for (tag, path, name) in [
        ("weap", "label", "gunner"),
        ("weap", "marker", "gunner_enter"),
        ("weap", "parts[0].name", "left"),
        ("weap", "parts[1].name", "right"),
        ("weap", "parts[1].attach_to", "gunner"),
        ("itmc", "label", "gunner"),
    ] {
        call(&mut api, &mut app, m::TAG_SET, json!({"tag": tag, "path": path, "value": name}));
    }
    (app, api)
}

fn held(app: &App, group: &str, path: &str) -> String {
    let tag = tag_api::lookup(&app.tags, &json!(group)).unwrap();
    let (at, _, f) = tag_api::resolve(&app.tags, tag, path).unwrap();
    let b = app.tags.read(tag, at + f.offset, 4).unwrap();
    app.tags.string(u32::from_le_bytes(b.try_into().unwrap())).unwrap_or_default().to_owned()
}

fn warned(v: &Value) -> Vec<&str> {
    v["warnings"].as_array().unwrap().iter().map(|w| w["kind"].as_str().unwrap()).collect()
}

/// The list counts each name's uses, and a name's uses say the tag, the
/// field and the kinds of field it joins.
#[test]
fn names_say_where_they_are_from_and_what_uses_them() {
    let t = Temp::new("names-list");
    let (mut app, mut api) = joined(&t);
    let all = call(&mut api, &mut app, m::STRING_ID_LIST, json!({"from": "yours", "sort": "uses"}));
    assert_eq!(all["yours"], 4, "{all}");
    assert_eq!(all["matched"], 4);
    assert_eq!(all["names"][0]["name"], "gunner");
    assert_eq!(all["names"][0]["uses"], 3);
    assert_eq!(all["names"][0]["from"], "yours");
    let paged = call(&mut api, &mut app, m::STRING_ID_LIST, json!({"from": "yours", "offset": 1, "limit": 2}));
    assert_eq!(paged["names"].as_array().unwrap().len(), 2);
    assert_eq!(paged["truncated"], true);

    let uses = call(&mut api, &mut app, m::STRING_ID_USES, json!({"name": "gunner"}));
    assert_eq!((&uses["count"], &uses["tags"]), (&json!(3), &json!(2)), "{uses}");
    let part = uses["uses"].as_array().unwrap().iter().find(|u| u["path"] == "parts[1].attach_to").unwrap();
    assert_eq!(part["group"], "weap");
    assert_eq!(part["place"], "Parts 1 \u{203a} Attach to");
    assert!(part.get("read_only").is_none());
    let joins: Vec<&str> = uses["joins"].as_array().unwrap().iter().map(|j| j["path"].as_str().unwrap()).collect();
    assert_eq!(joins.len(), 3, "{uses}");
    assert!(joins.contains(&"parts.attach_to"));
    assert_eq!(code_of(api.call(&mut app, m::STRING_ID_USES, json!({"name": "nobody"}))), code::INVALID_PARAMS);
}

/// A new name is one undo step, and one the map has is refused.
#[test]
fn a_new_name_is_added_with_nothing_using_it() {
    let t = Temp::new("names-new");
    let (mut app, mut api) = joined(&t);
    let new = call(&mut api, &mut app, m::STRING_ID_NEW, json!({"name": "spare"}));
    assert_eq!((&new["from"], &new["uses"]), (&json!("yours"), &json!(0)));
    let unused = call(&mut api, &mut app, m::STRING_ID_LIST, json!({"used": false, "query": "spare"}));
    assert_eq!(unused["matched"], 1, "{unused}");
    for bad in ["spare", "gunner", "", " padded"] {
        assert_eq!(code_of(api.call(&mut app, m::STRING_ID_NEW, json!({"name": bad}))), code::REFUSED, "{bad:?}");
    }
    app.dispatch(Action::Undo);
    assert_eq!(app.tags.string_id("spare"), None);
    assert_eq!(held(&app, "itmc", "label"), "gunner", "only the name was undone");
}

/// A rename reaches every tag in one undo step; its preview says the same
/// and changes nothing.
#[test]
fn a_rename_reaches_every_tag_in_one_step() {
    let t = Temp::new("names-rename");
    let (mut app, mut api) = joined(&t);
    let steps = app.tags.undo_len();
    let ask = |preview: bool| json!({"from": "gunner", "to": "rear_gunner", "preview": preview});
    let asked = call(&mut api, &mut app, m::STRING_ID_RENAME, ask(true));
    assert_eq!((&asked["changed"], &asked["tags"], &asked["added"]), (&json!(3), &json!(2), &json!(true)));
    assert_eq!(warned(&asked), ["built"], "gunner_enter stays: {asked}");
    assert_eq!(app.tags.undo_len(), steps);
    assert_eq!(app.tags.string_id("rear_gunner"), None);

    let done = call(&mut api, &mut app, m::STRING_ID_RENAME, ask(false));
    assert_eq!(done["changed"], 3);
    assert_eq!(app.tags.undo_len(), steps + 1);
    let now = |app: &App| {
        [held(app, "weap", "label"), held(app, "weap", "parts[1].attach_to"), held(app, "itmc", "label")]
    };
    assert_eq!(now(&app), ["rear_gunner"; 3]);
    assert_eq!(held(&app, "weap", "marker"), "gunner_enter");
    let left = call(&mut api, &mut app, m::STRING_ID_USES, json!({"name": "gunner"}));
    assert_eq!(left["count"], 0);

    app.dispatch(Action::Undo);
    assert_eq!(now(&app), ["gunner"; 3]);
    assert_eq!(app.tags.string_id("rear_gunner"), None, "the new name goes with the step");
    app.dispatch(Action::Redo);
    assert_eq!(now(&app), ["rear_gunner"; 3]);
}

/// A rename of one tag's use, or one field's, says which fields it stops
/// matching.
#[test]
fn a_rename_of_some_uses_warns_of_the_match_it_breaks() {
    let t = Temp::new("names-some");
    let (mut app, mut api) = joined(&t);
    let tag = json!({"from": "gunner", "to": "driver", "tag": "weap", "preview": true});
    let asked = call(&mut api, &mut app, m::STRING_ID_RENAME, tag);
    assert_eq!(asked["changed"], 2, "{asked}");
    let kept = &asked["warnings"][0];
    assert_eq!((&kept["kind"], &kept["count"]), (&json!("kept"), &json!(1)));
    assert_eq!(kept["uses"][0]["group"], "itmc");
    assert_eq!(kept["text"], "1 field keeps \"gunner\", so it no longer matches the 2 renamed");

    let field = json!({"from": "gunner", "to": "left", "tag": "weap", "path": "parts[1].attach_to"});
    let done = call(&mut api, &mut app, m::STRING_ID_RENAME, field);
    assert_eq!((&done["changed"], &done["added"]), (&json!(1), &json!(false)));
    assert_eq!(held(&app, "weap", "parts[1].attach_to"), "left");
    assert_eq!(held(&app, "weap", "label"), "gunner");
    let wrong = json!({"from": "gunner", "to": "driver", "tag": "weap", "path": "marker"});
    assert_eq!(code_of(api.call(&mut app, m::STRING_ID_RENAME, wrong)), code::REFUSED);
}

/// A rename to a name the map has is a merge, asked for by its own call;
/// two entries of a list that end with one name are warned of.
#[test]
fn a_merge_is_asked_for_and_warns_of_a_clash() {
    let t = Temp::new("names-merge");
    let (mut app, mut api) = joined(&t);
    let slip = api.call(&mut app, m::STRING_ID_RENAME, json!({"from": "left", "to": "right"})).unwrap_err();
    assert_eq!(slip.code, code::REFUSED);
    assert!(slip.message.contains("merge"), "{}", slip.message);
    let none = json!({"from": ["left"], "into": "nobody"});
    assert_eq!(code_of(api.call(&mut app, m::STRING_ID_MERGE, none)), code::REFUSED);

    let steps = app.tags.undo_len();
    let done = call(&mut api, &mut app, m::STRING_ID_MERGE, json!({"from": ["left", "gunner"], "into": "right"}));
    assert_eq!((&done["changed"], &done["added"]), (&json!(4), &json!(false)), "{done}");
    assert_eq!(warned(&done), ["clash", "built"]);
    assert_eq!(done["warnings"][0]["count"], 2);
    assert_eq!(app.tags.undo_len(), steps + 1);
    assert_eq!(held(&app, "weap", "parts[0].name"), "right");
    assert_eq!(held(&app, "itmc", "label"), "right");
    app.dispatch(Action::Undo);
    assert_eq!(held(&app, "weap", "parts[0].name"), "left");
    assert_eq!(held(&app, "itmc", "label"), "gunner");
}

/// A list the game searches by name is put back in its order when a rename
/// moves an entry past another, each entry whole.
#[test]
fn a_searched_list_goes_back_in_order() {
    let t = Temp::new("names-sorted");
    let (mut app, mut api) = joined(&t);
    let value = |app: &App, i: u32| {
        let tag = tag_tests::weap_id();
        app.tags.read(tag, tag_tests::PARTS + i * 0xc + 8, 4).unwrap()[0]
    };
    assert_eq!([value(&app, 0), value(&app, 1)], [7, 9]);
    let only = string_ids::Only::default();
    let plan = string_ids::plan(&app.tags, &["left".into()], "a_much_longer_name", false, &only).unwrap();
    call(&mut api, &mut app, m::STRING_ID_RENAME, json!({"from": "left", "to": "a_much_longer_name"}));
    // The invented weapon's parts stand for a list the game searches.
    let sorted = [(*b"weap", "parts")];
    assert_eq!(string_ids::sort_lists(&mut app.tags, &plan.change, &sorted), Ok(1));
    assert_eq!(held(&app, "weap", "parts[0].name"), "right");
    assert_eq!(held(&app, "weap", "parts[1].name"), "a_much_longer_name");
    assert_eq!([value(&app, 0), value(&app, 1)], [9, 7]);
    assert_eq!(string_ids::sort_lists(&mut app.tags, &plan.change, &sorted), Ok(0));
}
