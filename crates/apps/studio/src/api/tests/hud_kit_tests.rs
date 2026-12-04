//! The HUD bench's kit methods (docs/apps/studio/benches.md, "1. HUD",
//! slice H2) over a temporary checkout, and the headless Draft: an edit
//! changes the PNG `hud.kit.render` writes.

use super::super::hud_kit::departures_without_why;
use super::*;

const TEMPLATE: &str = "ui\\hud\\scoreboard:bomb_defusal";

/// The HUD every test starts from: one meter copied from the template.
pub(super) fn kit_example(api: &mut Api, app: &mut App, t: &Temp) -> PathBuf {
    let checkout = ui_edit_checkout(app, t);
    let made = call(
        api,
        app,
        m::HUD_KIT_NEW,
        json!({"hud": "kit-example", "id": "kit.example.meter", "template": TEMPLATE, "kind": "meter", "package": "ui"}),
    );
    assert_eq!(made["created"], true, "{made}");
    checkout
}

#[test]
fn a_new_element_copies_its_template_and_is_listed_in_the_package() {
    let t = Temp::new("hud-kit-new");
    let mut app = app(&t);
    let mut api = Api::new();
    let checkout = kit_example(&mut api, &mut app, &t);

    let file = checkout.join("content/ui/huds/kit-example.hud.yaml");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("bomb_defusal"), "{text}");
    // The package lists the file as a hud item, once.
    let manifest = std::fs::read_to_string(checkout.join("content/ui/package.toml")).unwrap();
    assert_eq!(manifest.matches("huds/kit-example.hud.yaml").count(), 1, "{manifest}");

    let listed = call(&mut api, &mut app, m::HUD_KIT_LIST, json!({}));
    let rows = listed["huds"].as_array().unwrap();
    assert!(rows.iter().any(|h| h["name"] == "kit-example" && h["elements"] == 1), "{listed}");

    // A copy of its template departs from nothing.
    let read = call(&mut api, &mut app, m::HUD_KIT_READ, json!({"hud": "kit-example"}));
    assert_eq!(read["elements"][0]["id"], "kit.example.meter");
    assert_eq!(read["elements"][0]["differs"], json!([]), "{read}");
    assert_eq!(read["states"], json!(["shown"]));

    // A second element goes in the same file; a taken id, no template, a
    // template of no widget and a kind that is not one are refused.
    let second = call(
        &mut api,
        &mut app,
        m::HUD_KIT_NEW,
        json!({"hud": "kit-example", "id": "kit.example.icon", "template": TEMPLATE}),
    );
    assert_eq!(second["created"], false);
    let refused = |api: &mut Api, app: &mut App, p: Value| code_of(api.call(app, m::HUD_KIT_NEW, p));
    assert_eq!(
        refused(&mut api, &mut app, json!({"hud": "kit-example", "id": "kit.example.icon", "template": TEMPLATE})),
        code::REFUSED
    );
    assert_eq!(refused(&mut api, &mut app, json!({"hud": "kit-example", "id": "x", "template": "blank"})), code::REFUSED);
    assert_eq!(
        refused(&mut api, &mut app, json!({"hud": "kit-example", "id": "x", "template": "ui\\hud\\scoreboard:nothing"})),
        code::REFUSED
    );
    assert_eq!(
        refused(&mut api, &mut app, json!({"hud": "kit-example", "id": "x", "template": TEMPLATE, "kind": "text"})),
        code::INVALID_PARAMS
    );
    // A HUD that is not there yet needs a package to go in.
    assert_eq!(
        refused(&mut api, &mut app, json!({"hud": "kit-other", "id": "x", "template": TEMPLATE})),
        code::INVALID_PARAMS
    );
}

#[test]
fn a_departure_from_the_template_is_listed_and_wants_a_why() {
    let t = Temp::new("hud-kit-differs");
    let mut app = app(&t);
    let mut api = Api::new();
    kit_example(&mut api, &mut app, &t);

    let read = call(&mut api, &mut app, m::HUD_KIT_READ, json!({"hud": "kit-example"}));
    let was = read["elements"][0]["at"]["anchor"].as_str().unwrap().to_owned();
    let other = if was == "top-left" { "bottom-right" } else { "top-left" };
    let set = call(
        &mut api,
        &mut app,
        m::HUD_KIT_SET,
        json!({"hud": "kit-example", "element": "kit.example.meter", "field": "at.anchor", "value": other}),
    );
    assert_eq!(set["differs"][0]["field"], "at.anchor", "{set}");
    assert_eq!(set["differs"][0]["kit"], other);
    assert_eq!(set["differs"][0]["template"], was);

    // check.run's hud.kit names it until the element says why.
    let wanting = departures_without_why(&app, Some("kit-example"));
    assert_eq!(wanting.len(), 1, "{wanting:?}");
    assert!(wanting[0].1.contains("kit.example.meter") && wanting[0].1.contains("at.anchor"), "{wanting:?}");
    call(
        &mut api,
        &mut app,
        m::HUD_KIT_SET,
        json!({"hud": "kit-example", "element": "kit.example.meter", "field": "why", "value": "the arm bar sits at the left"}),
    );
    assert!(departures_without_why(&app, Some("kit-example")).is_empty());
    let read = call(&mut api, &mut app, m::HUD_KIT_READ, json!({"hud": "kit-example"}));
    assert_eq!(read["elements"][0]["why"], "the arm bar sits at the left");
    assert_eq!(read["elements"][0]["differs"][0]["field"], "at.anchor");

    // An empty why is not one; what the kit refuses leaves the file as it was.
    let file = std::fs::read_to_string(
        read["path"].as_str().map(PathBuf::from).unwrap(),
    )
    .unwrap();
    for (field, value) in [("why", json!("  ")), ("at.anchor", json!("sideways")), ("nope", json!(1))] {
        assert_eq!(
            code_of(api.call(
                &mut app,
                m::HUD_KIT_SET,
                json!({"hud": "kit-example", "element": "kit.example.meter", "field": field, "value": value}),
            )),
            code::REFUSED,
            "{field}"
        );
    }
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::HUD_KIT_SET,
            json!({"hud": "kit-example", "element": "no.such", "field": "why", "value": "x"}),
        )),
        code::REFUSED
    );
    let after = std::fs::read_to_string(read["path"].as_str().map(PathBuf::from).unwrap()).unwrap();
    assert_eq!(file, after);
}

#[test]
fn an_edit_changes_the_headless_draft_picture() {
    let t = Temp::new("hud-kit-draft");
    let mut app = app(&t);
    let mut api = Api::new();
    kit_example(&mut api, &mut app, &t);

    let render = |api: &mut Api, app: &mut App, name: &str| {
        let out = t.path(&format!("out/{name}.png"));
        let r = call(api, app, m::HUD_KIT_RENDER, json!({"hud": "kit-example", "out": out.display().to_string()}));
        assert_eq!((r["width"].as_u64(), r["height"].as_u64()), (Some(640), Some(480)), "{r}");
        std::fs::read(&out).unwrap()
    };
    let before = render(&mut api, &mut app, "before");
    call(
        &mut api,
        &mut app,
        m::HUD_KIT_SET,
        json!({"hud": "kit-example", "element": "kit.example.meter", "field": "at.full", "value": [250, 180]}),
    );
    let after = render(&mut api, &mut app, "after");
    assert!(!before.is_empty() && before != after, "the Draft did not change with the edit");
    // The picture is never written into the checkout.
    let inside = Path::new(env!("CARGO_MANIFEST_DIR")).join("kit.png");
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::HUD_KIT_RENDER,
            json!({"hud": "kit-example", "out": inside.display().to_string()}),
        )),
        code::REFUSED
    );
    assert!(!inside.exists());
    assert_eq!(
        code_of(api.call(&mut app, m::HUD_KIT_RENDER, json!({"hud": "kit-example", "state": "no such"}))),
        code::INVALID_PARAMS
    );
    assert_eq!(code_of(api.call(&mut app, m::HUD_KIT_READ, json!({"hud": "no-such"}))), code::INVALID_PARAMS);
}

#[test]
fn a_kit_method_without_a_checkout_is_refused() {
    let t = Temp::new("hud-kit-none");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::HUD_KIT_LIST, json!({}))), code::REFUSED);
}
