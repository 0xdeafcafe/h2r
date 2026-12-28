//! The Screen bench's methods (docs/apps/studio/benches.md, "2. Screen",
//! slices U2, U3 and U6) over a temporary checkout, and the headless Draft:
//! an edit changes the PNG `ui.render` writes.

use boot::ui_kit::inject::settings::{self, SettingsDoc};
use ::content::package::{Kind, Manifest};

use super::super::stage_checks::Picture;
use super::*;

fn menu(name: &str, actions: Value) -> Value {
    json!({"name": name, "title": "Crate", "actions": actions})
}

fn actions() -> Value {
    json!([{"text": "Edit", "open": "forge.coordinates"}, {"text": "Delete", "act": "delete"}])
}

fn found(v: &Value, code: &str) -> Vec<Value> {
    v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["code"] == code)
        .cloned()
        .collect()
}

#[test]
fn ui_screen_new_writes_a_screen_of_the_package_that_draws() {
    let t = Temp::new("ui-screen-new");
    let mut app = app(&t);
    let mut api = Api::new();
    let checkout = ui_edit_checkout(&mut app, &t);
    let package = checkout.join("content/ui/package.toml");
    let was = std::fs::read_to_string(&package).unwrap();
    assert!(was.contains('#'), "the file has comments to keep");

    let made = call(&mut api, &mut app, m::UI_SCREEN_NEW, menu("bench.menu", actions()));
    assert_eq!(made["screen"], "bench.menu");
    assert_eq!(made["item_added"], true);
    let file = checkout.join("content/ui/screens/bench.menu.yaml");
    assert_eq!(Path::new(made["path"].as_str().unwrap()), file);
    assert!(std::fs::read_to_string(&file).unwrap().contains("floating:"));
    // The package lists it in its screens item, once.
    let manifest = Manifest::from_toml(&std::fs::read_to_string(checkout.join("content/ui/package.toml")).unwrap()).unwrap();
    let item = manifest.items.iter().find(|i| i.kind == Kind::Screens).unwrap();
    assert_eq!(item.inputs.iter().filter(|i| *i == "screens/bench.menu.yaml").count(), 1);
    // Its line is all that is new in the file.
    let now = std::fs::read_to_string(&package).unwrap();
    assert_eq!(now.replacen("    \"screens/bench.menu.yaml\",\n", "", 1), was);

    // ui.screens lists it, ui.pick shows it and ui.render draws it.
    let listed = call(&mut api, &mut app, m::UI_SCREENS, json!({}));
    assert!(listed["screens"].as_array().unwrap().iter().any(|s| s["screen"] == "bench.menu"), "{listed}");
    call(&mut api, &mut app, m::UI_PICK, json!({"screen": "bench.menu"}));
    let png = t.path("out/bench-menu.png");
    let drawn = call(&mut api, &mut app, m::UI_RENDER, json!({"out": png.display().to_string()}));
    assert!(png.exists() && drawn["width"].as_u64().unwrap() > 0, "{drawn}");

    // The refusals: a name taken, an action with both or neither of open
    // and act, a name that is not one, no actions.
    let refused = |api: &mut Api, app: &mut App, p: Value| code_of(api.call(app, m::UI_SCREEN_NEW, p));
    assert_eq!(refused(&mut api, &mut app, menu("bench.menu", actions())), code::REFUSED);
    assert_eq!(
        refused(&mut api, &mut app, menu("bench.both", json!([{"text": "A", "open": "x", "act": "y"}]))),
        code::REFUSED
    );
    assert_eq!(refused(&mut api, &mut app, menu("bench.none", json!([{"text": "A"}]))), code::REFUSED);
    assert_eq!(refused(&mut api, &mut app, menu("Bad Name", actions())), code::INVALID_PARAMS);
    assert_eq!(refused(&mut api, &mut app, menu("bench.empty", json!([]))), code::INVALID_PARAMS);
    assert!(!checkout.join("content/ui/screens/bench.both.yaml").exists());
}

#[test]
fn ui_setting_list_writes_a_list_page_beside_the_rows() {
    let t = Temp::new("ui-setting-list");
    let mut app = app(&t);
    let mut api = Api::new();
    let checkout = ui_edit_checkout(&mut app, &t);
    let list = |key: &str, extra: Value| {
        let mut p = json!({"page": "mine", "key": key, "source": "script_options", "max": 8, "choices": 4});
        for (k, v) in extra.as_object().cloned().unwrap_or_default() {
            p[k] = v;
        }
        p
    };
    let first = call(&mut api, &mut app, m::UI_SETTING_LIST, list("opt", json!({})));
    assert_eq!((first["number"].as_u64(), first["slots"].as_u64()), (Some(4096), Some(8)));
    assert_eq!((first["item_added"].clone(), first["replaced"].clone()), (json!(true), json!(false)));
    // A second list starts after the first's slots; the same key is replaced in place.
    let second = call(&mut api, &mut app, m::UI_SETTING_LIST, list("more", json!({"source": "other"})));
    assert_eq!(second["number"], 4096 + 8);
    assert_eq!(second["item_added"], false);
    let again = call(&mut api, &mut app, m::UI_SETTING_LIST, list("opt", json!({"max": 4})));
    assert_eq!((again["replaced"].clone(), again["number"].as_u64()), (json!(true), Some(4096)));
    let doc = SettingsDoc::parse("mine", &std::fs::read_to_string(checkout.join(settings::DIR).join("mine.yaml")).unwrap()).unwrap();
    assert_eq!(doc.lists.len(), 2);
    assert_eq!(doc.lists[0].max, 4);
    // What the build refuses is refused: no slots, one choice.
    for bad in [json!({"max": 0}), json!({"choices": 1}), json!({"max": 65})] {
        assert_eq!(code_of(api.call(&mut app, m::UI_SETTING_LIST, list("bad", bad))), code::REFUSED);
    }
}

#[test]
fn an_arrow_row_is_found_and_made_a_picker() {
    let t = Temp::new("ui-rule-arrows");
    let mut app = app(&t);
    let mut api = Api::new();
    let checkout = ui_edit_checkout(&mut app, &t);

    // Our example screen has a row that cycles On and Off.
    let v = call(&mut api, &mut app, m::UI_RULE_CHECK, json!({"screen": UI_EDIT_SCREEN, "rule": "arrows"}));
    let arrows = found(&v, "ui.rule.arrows");
    assert_eq!(arrows.len(), 1, "{v}");
    assert_eq!((arrows[0]["id"].clone(), arrows[0]["screen"].clone()), (json!("row.0"), json!(UI_EDIT_SCREEN)));
    assert_eq!(v["counts"]["arrows"], 1);

    let fixed = call(&mut api, &mut app, m::UI_RULE_FIX, json!({"rule": "arrows", "screen": UI_EDIT_SCREEN, "row": "row.0"}));
    assert_eq!(fixed["changed"], json!(["row.0"]));
    let file = checkout.join("content/ui/screens").join(format!("{UI_EDIT_SCREEN}.yaml"));
    assert_eq!(Path::new(fixed["path"].as_str().unwrap()), file);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("kind: pick") && !text.contains("kind: value"), "{text}");
    // The file is what the check reads now: nothing cycles, and the fix
    // cannot be made twice.
    let after = call(&mut api, &mut app, m::UI_RULE_CHECK, json!({"screen": UI_EDIT_SCREEN, "rule": "arrows"}));
    assert!(found(&after, "ui.rule.arrows").is_empty(), "{after}");
    assert_eq!(
        code_of(api.call(&mut app, m::UI_RULE_FIX, json!({"rule": "arrows", "screen": UI_EDIT_SCREEN, "row": "row.0"}))),
        code::REFUSED
    );
    for bad in [
        json!({"rule": "arrows", "screen": UI_EDIT_SCREEN, "row": "row.9"}),
        json!({"rule": "arrows", "screen": "no.such"}),
        json!({"rule": "nope", "screen": UI_EDIT_SCREEN}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::UI_RULE_FIX, bad)), code::INVALID_PARAMS);
    }
    assert_eq!(
        code_of(api.call(&mut app, m::UI_RULE_FIX, json!({"rule": "icon", "screen": UI_EDIT_SCREEN}))),
        code::REFUSED
    );
}

#[test]
fn an_icon_that_is_not_white_and_copy_with_stray_spaces_are_found() {
    let t = Temp::new("ui-rule-icon-copy");
    let mut app = app(&t);
    let mut api = Api::new();
    let checkout = ui_edit_checkout(&mut app, &t);

    let art = checkout.join("content/ui/art");
    std::fs::create_dir_all(&art).unwrap();
    let mut good = Picture::filled(8, 8, [0, 0, 0, 0]);
    good.paint(2, 2, 6, 6, [255, 255, 255, 255]);
    good.write(&art.join("icon-good.png")).unwrap();
    let mut bad = good.clone();
    bad.paint(3, 3, 4, 4, [255, 0, 0, 255]);
    bad.write(&art.join("icon-red.png")).unwrap();
    // Only icons are read: a picture is any colour.
    bad.write(&art.join("live-picture.png")).unwrap();

    let v = call(&mut api, &mut app, m::UI_RULE_CHECK, json!({"rule": "icon"}));
    let icons = found(&v, "ui.rule.icon");
    assert_eq!(icons.len(), 1, "{v}");
    assert_eq!(icons[0]["id"], "icon-red.png");
    assert_eq!(icons[0]["path"], "content/ui/art/icon-red.png");

    // Copy: an action's words with two spaces, found and fixed.
    call(
        &mut api,
        &mut app,
        m::UI_SCREEN_NEW,
        menu("bench.copy", json!([{"text": "Edit  crate", "open": "forge.coordinates"}])),
    );
    let v = call(&mut api, &mut app, m::UI_RULE_CHECK, json!({"screen": "bench.copy", "rule": "copy"}));
    assert_eq!(found(&v, "ui.rule.copy").len(), 1, "{v}");
    let fixed = call(&mut api, &mut app, m::UI_RULE_FIX, json!({"rule": "copy", "screen": "bench.copy"}));
    assert_eq!(fixed["changed"], json!(["action.0"]));
    let v = call(&mut api, &mut app, m::UI_RULE_CHECK, json!({"screen": "bench.copy", "rule": "copy"}));
    assert!(found(&v, "ui.rule.copy").is_empty(), "{v}");
    assert_eq!(code_of(api.call(&mut app, m::UI_RULE_CHECK, json!({"rule": "nope"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::UI_RULE_CHECK, json!({"screen": "no.such"}))), code::INVALID_PARAMS);
}

#[test]
fn flow_lists_what_a_screen_opens_and_what_opens_it() {
    let t = Temp::new("ui-flow");
    let mut app = app(&t);
    let mut api = Api::new();
    ui_edit_checkout(&mut app, &t);
    // Three invented screens: top opens middle, middle opens leaf, leaf a Forge sheet.
    let open = |to: &str| json!([{"text": "Next", "open": to}]);
    call(&mut api, &mut app, m::UI_SCREEN_NEW, menu("flow.leaf", open("forge.coordinates")));
    call(&mut api, &mut app, m::UI_SCREEN_NEW, menu("flow.middle", open("flow.leaf")));
    call(&mut api, &mut app, m::UI_SCREEN_NEW, menu("flow.top", open("flow.middle")));

    let middle = call(&mut api, &mut app, m::UI_FLOW, json!({"screen": "flow.middle"}));
    assert_eq!(middle["opens"], json!([{"screen": "flow.leaf", "via": "action.0"}]));
    assert_eq!(middle["opened_by"], json!([{"screen": "flow.top", "via": "action.0"}]));
    let top = call(&mut api, &mut app, m::UI_FLOW, json!({"screen": "flow.top"}));
    assert_eq!(top["opened_by"], json!([]));
    let leaf = call(&mut api, &mut app, m::UI_FLOW, json!({"screen": "flow.leaf"}));
    assert_eq!(leaf["opens"], json!([{"screen": "forge.coordinates", "via": "action.0"}]));
    assert_eq!(code_of(api.call(&mut app, m::UI_FLOW, json!({"screen": "no.such"}))), code::INVALID_PARAMS);
}

#[test]
fn an_edit_changes_the_headless_draft_picture() {
    let t = Temp::new("ui-draft");
    let (mut api, mut app, _) = ui_edit_app(&t);
    let before = t.path("out/before.png");
    let after = t.path("out/after.png");
    call(&mut api, &mut app, m::UI_RENDER, json!({"out": before.display().to_string()}));
    call(&mut api, &mut app, m::UI_SET_TEXT, json!({"id": "title", "text": "A much longer title"}));
    call(&mut api, &mut app, m::UI_RENDER, json!({"out": after.display().to_string()}));
    let (a, b) = (std::fs::read(&before).unwrap(), std::fs::read(&after).unwrap());
    assert!(!a.is_empty() && a != b, "the Draft did not change with the edit");
    let was = t.path("out/was.png");
    call(&mut api, &mut app, m::UI_RENDER, json!({"out": was.display().to_string(), "before": true}));
    assert_eq!(std::fs::read(&was).unwrap(), a, "before is without the edit");
    // At every shape of the window, with the menu in the middle of each.
    let r = call(&mut api, &mut app, m::UI_RENDER, json!({"out": was.display().to_string(), "shapes": true}));
    let cells = r["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 4, "a menu has no split screen: {r}");
    let left = |c: &Value| c["frame"][0].as_i64().unwrap() - c["at"][0].as_i64().unwrap();
    assert_eq!(left(&cells[2]) - left(&cells[0]), 240);
}
