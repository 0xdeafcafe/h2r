//! `ui.setting.add` into a temporary checkout: the page's file, its
//! `settings` item, and the refusals the build would make.

use boot::ui_kit::inject::settings::{self, SettingsDoc};
use ::content::package::{Kind, Manifest};

use super::*;

fn row(page: &str, key: &str, extra: Value) -> Value {
    let mut p = json!({
        "page": page, "key": key, "title": "Gravity", "feed": "ext.gravity",
        "options": [{"value": 50, "label": "50%"}, {"value": 100, "label": "100%"}],
        "default": 100,
    });
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        p[k] = v;
    }
    p
}

#[test]
fn ui_setting_add_writes_the_page_and_lists_it() {
    let t = Temp::new("ui-setting");
    let mut app = app(&t);
    let mut api = Api::new();
    let checkout = ui_edit_checkout(&mut app, &t);

    let first = call(&mut api, &mut app, m::UI_SETTING_ADD, row("mine", "gravity", json!({})));
    assert_eq!(first["page_id"], settings::FIRST_NUMBER);
    assert_eq!(first["number"], settings::FIRST_NUMBER);
    assert_eq!(first["item_added"], true);
    assert_eq!(first["replaced"], false);
    let file = checkout.join(settings::DIR).join("mine.yaml");
    assert_eq!(first["path"], file.display().to_string());

    // A second row on the page takes the next number; the item is listed once.
    let second = call(&mut api, &mut app, m::UI_SETTING_ADD, row("mine", "speed", json!({"title": "Speed"})));
    assert_eq!(second["number"], settings::FIRST_NUMBER + 1);
    assert_eq!(second["item_added"], false);
    // A row with its key again is replaced, keeping its number.
    let again = call(&mut api, &mut app, m::UI_SETTING_ADD, row("mine", "gravity", json!({"title": "Pull"})));
    assert_eq!((again["replaced"].as_bool(), again["number"].as_u64()), (Some(true), Some(4096)));
    // A second page takes the next page id and the next number.
    let other = call(&mut api, &mut app, m::UI_SETTING_ADD, row("quick", "gravity", json!({})));
    assert_eq!(other["page_id"], settings::FIRST_NUMBER + 1);
    assert_eq!(other["number"], settings::FIRST_NUMBER + 2);

    let doc = SettingsDoc::parse("mine", &std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(doc.settings.len(), 2);
    assert_eq!(doc.settings[0].title, "Pull");
    let manifest =
        Manifest::from_toml(&std::fs::read_to_string(checkout.join("content/ui/package.toml")).unwrap())
            .unwrap();
    let listed: Vec<_> = manifest
        .items
        .iter()
        .filter(|i| i.kind == Kind::Settings)
        .filter_map(|i| i.source.clone())
        .collect();
    // The shipped pages are listed already; ours follow them.
    assert_eq!(
        listed,
        [
            "settings/more-options.yaml",
            "settings/graphics.yaml",
            "settings/mine.yaml",
            "settings/quick.yaml"
        ]
    );
}

#[test]
fn ui_setting_add_refuses_what_the_build_refuses() {
    let t = Temp::new("ui-setting-refuse");
    let mut app = app(&t);
    let mut api = Api::new();
    let checkout = ui_edit_checkout(&mut app, &t);
    call(&mut api, &mut app, m::UI_SETTING_ADD, row("mine", "gravity", json!({})));
    let refused = |api: &mut Api, app: &mut App, params: Value| {
        code_of(api.call(app, m::UI_SETTING_ADD, params))
    };
    // A number past retail's only, and one another page has.
    assert_eq!(
        refused(&mut api, &mut app, row("mine", "low", json!({"number": 12}))),
        code::REFUSED
    );
    assert_eq!(
        refused(&mut api, &mut app, row("quick", "clash", json!({"number": 4096}))),
        code::REFUSED
    );
    // A default that is not an option, and options that are not a list.
    assert_eq!(
        refused(&mut api, &mut app, row("quick", "odd", json!({"default": 7}))),
        code::REFUSED
    );
    assert_eq!(
        refused(&mut api, &mut app, row("quick", "odd", json!({"options": 5}))),
        code::INVALID_PARAMS
    );
    // Nothing of the refused rows reached the checkout.
    assert!(!checkout.join(settings::DIR).join("quick.yaml").exists());
    // Outside a checkout.
    app.ui_screens.edit.ours.set_checkout(None);
    assert_eq!(
        refused(&mut api, &mut app, row("mine", "gravity", json!({}))),
        code::REFUSED
    );
}
