//! `tag.own.*` and the assistant's `change` with `own` and `shared`
//! (docs/apps/studio/click-to-edit.md, "Only here, everywhere on this map,
//! in every map"), over the invented level of `app/own_tags_tests.rs`: two
//! rifles and a pistol with one model. No game data.
use super::*;
use crate::app::own_tags;

const RIFLE: &str = r"weap:objects\test\rifle";
const OWN_RIFLE: &str = r"weap:halo2\user\unsorted-00000001\objects\test\rifle__example";
const GUN: &str = r"hlmt:objects\test\gun";
const OWN_GUN: &str = r"hlmt:halo2\user\unsorted-00000001\objects\test\gun__example";

fn open(t: &Temp) -> (Api, App) {
    let map = t.path("example.map");
    std::fs::write(&map, own_tags::tests::level()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    // A dry run names what the call makes once Unsorted has its folder.
    crate::app::package_doc::ensure_unsorted(&app.data_root()).unwrap();
    app.packages_changed();
    app.dispatch(Action::OpenSource(map));
    app.dispatch(Action::SetAllowGrowth(true));
    assert!(app.session.is_open());
    (Api::new(), app)
}

fn one(index: usize) -> Value {
    json!([{"block": "weapons", "index": index}])
}

/// The tag weapon `index` is.
fn is(api: &mut Api, app: &mut App, index: usize) -> String {
    let read = call(api, app, m::SCENARIO_GET, json!({"block": "weapons", "index": index}));
    read["tag"]["name"].as_str().unwrap().to_owned()
}

fn change(api: &mut Api, app: &mut App, arguments: Value) -> Value {
    call(api, app, m::TOOLS_CALL, json!({"name": "change", "arguments": arguments}))
}

#[test]
fn a_read_says_who_uses_a_tag_and_what_only_here_takes() {
    let t = Temp::new("own-read");
    let (mut api, mut app) = open(&t);
    let look = call(&mut api, &mut app, m::TAG_OWN_READ, json!({"tag": GUN}));
    let uses = look["uses"].as_array().unwrap();
    assert_eq!(uses.len(), 3, "{look}");
    assert!(uses.iter().all(|u| u["kind"] == "placed" && u["takes_own"] == true && u["here"] == false));
    assert!(look["plan"].is_null() && look["refused"].as_str().unwrap().contains("pick which"));

    let look = call(&mut api, &mut app, m::TAG_OWN_READ, json!({"tag": GUN, "here": one(0)}));
    assert_eq!(look["plan"]["others"], 2);
    let copies: Vec<&Value> = look["plan"]["copies"].as_array().unwrap().iter().map(|c| &c["tag"]).collect();
    assert_eq!(copies, [&json!(OWN_RIFLE), &json!(OWN_GUN)]);
    assert_eq!(look["plan"]["points"], json!([{"tag": OWN_RIFLE, "path": "model", "to": OWN_GUN}]));
    assert!(look["room"]["left"].as_i64().unwrap() > 0 && look["room"]["xbox_left"].is_i64(), "{look}");
    assert_eq!(app.unsaved_count(), 0);

    let wrong = json!({"tag": GUN, "here": [{"block": "weapons", "index": 9}]});
    assert_eq!(code_of(api.call(&mut app, m::TAG_OWN_READ, wrong)), code::INVALID_PARAMS);
}

#[test]
fn a_dry_run_and_the_call_answer_alike_and_one_undo_takes_it_back() {
    let t = Temp::new("own-make");
    let (mut api, mut app) = open(&t);
    let of = |dry: bool| json!({"tag": GUN, "here": one(0), "dry_run": dry});
    let mut would = call(&mut api, &mut app, m::TAG_OWN_MAKE, of(true));
    assert_eq!((would["tag"].as_str(), app.unsaved_count()), (Some(OWN_GUN), 0));
    assert_eq!(is(&mut api, &mut app, 0), r"objects\test\rifle");
    let did = call(&mut api, &mut app, m::TAG_OWN_MAKE, of(false));
    would["dry_run"] = json!(false);
    assert_eq!(did, would);
    assert_eq!(is(&mut api, &mut app, 0), r"halo2\user\unsorted-00000001\objects\test\rifle__example");
    assert_eq!(is(&mut api, &mut app, 1), r"objects\test\rifle");

    let own = call(&mut api, &mut app, m::TAG_OWN_LIST, json!({}));
    let rows = own["tags"].as_array().unwrap();
    assert_eq!(rows.iter().map(|r| &r["shared"]).collect::<Vec<_>>(), [&json!(GUN), &json!(RIFLE)]);
    assert!(rows.iter().all(|r| r["uses"].as_array().unwrap().len() == 1 && r["built"] == false), "{own}");

    app.dispatch(Action::Undo);
    assert_eq!(is(&mut api, &mut app, 0), r"objects\test\rifle");
    assert_eq!(call(&mut api, &mut app, m::TAG_OWN_LIST, json!({}))["tags"], json!([]));
}

#[test]
fn share_says_what_goes_and_gives_the_shared_tag_back() {
    let t = Temp::new("own-share");
    let (mut api, mut app) = open(&t);
    assert_eq!(code_of(api.call(&mut app, m::TAG_OWN_SHARE, json!({"tag": GUN}))), code::REFUSED, "it is shared");
    call(&mut api, &mut app, m::TAG_OWN_MAKE, json!({"tag": GUN, "here": one(0)}));
    let would = call(&mut api, &mut app, m::TAG_OWN_SHARE, json!({"tag": OWN_GUN, "dry_run": true}));
    let mut drops: Vec<&str> = would["drops"].as_array().unwrap().iter().map(|d| d.as_str().unwrap()).collect();
    drops.sort_unstable();
    assert_eq!(drops, [OWN_GUN, OWN_RIFLE], "the rifle was copied only to name it");
    assert_eq!((&would["to"], &would["stays"], &would["placed"]), (&json!(GUN), &json!([]), &one(0)));
    assert_eq!(is(&mut api, &mut app, 0), r"halo2\user\unsorted-00000001\objects\test\rifle__example");
    call(&mut api, &mut app, m::TAG_OWN_SHARE, json!({"tag": OWN_GUN}));
    assert_eq!(is(&mut api, &mut app, 0), r"objects\test\rifle");
}

#[test]
fn an_assistant_makes_a_copy_and_edits_it_in_one_change() {
    let t = Temp::new("own-tool");
    let (mut api, mut app) = open(&t);
    let edits = json!([
        {"id": GUN, "do": "own", "here": ["weapons[0]"]},
        {"id": OWN_GUN, "path": "disappear_distance", "value": 12.0},
    ]);
    let dry = change(&mut api, &mut app, json!({"edits": edits, "dry_run": true}));
    assert_eq!(dry["data"]["rows"][0]["now"], OWN_GUN, "{dry}");
    assert_eq!(dry["data"]["rows"][1]["now"], 12.0, "{dry}");
    assert_eq!((is(&mut api, &mut app, 0), app.unsaved_count()), (r"objects\test\rifle".into(), 0));

    let did = change(&mut api, &mut app, json!({"edits": edits}));
    assert!(did["failed"].is_null() && did["data"]["step"].is_u64(), "{did}");
    assert_eq!(is(&mut api, &mut app, 0), r"halo2\user\unsorted-00000001\objects\test\rifle__example");
    app.dispatch(Action::Undo);
    assert_eq!(is(&mut api, &mut app, 0), r"objects\test\rifle", "one step");

    // What does not use it is refused, and so is all of the change.
    let wrong = change(&mut api, &mut app, json!({"edits": [{"id": RIFLE, "do": "own", "here": ["weapons[2]"]}]}));
    assert_eq!(wrong["failed"], true, "{wrong}");
}

#[test]
fn an_assistant_gives_a_shared_tag_back() {
    let t = Temp::new("own-tool-back");
    let (mut api, mut app) = open(&t);
    change(&mut api, &mut app, json!({"edits": [{"id": RIFLE, "do": "own", "here": ["weapons[1]"]}]}));
    assert_eq!(is(&mut api, &mut app, 1), r"halo2\user\unsorted-00000001\objects\test\rifle__example");
    let back = change(&mut api, &mut app, json!({"edits": [{"id": OWN_RIFLE, "do": "shared"}]}));
    assert_eq!(back["data"]["rows"][0]["now"], RIFLE, "{back}");
    assert_eq!(is(&mut api, &mut app, 1), r"objects\test\rifle");
}
