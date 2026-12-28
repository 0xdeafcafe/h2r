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
    let wanting = departures_without_why(app.ui_screens.edit.ours.package_checkout().as_deref(), Some("kit-example"));
    assert_eq!(wanting.len(), 1, "{wanting:?}");
    assert!(wanting[0].1.contains("kit.example.meter") && wanting[0].1.contains("at.anchor"), "{wanting:?}");
    call(
        &mut api,
        &mut app,
        m::HUD_KIT_SET,
        json!({"hud": "kit-example", "element": "kit.example.meter", "field": "why", "value": "the arm bar sits at the left"}),
    );
    assert!(departures_without_why(app.ui_screens.edit.ours.package_checkout().as_deref(), Some("kit-example")).is_empty());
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
    let out = t.path("out/shapes.png");
    let r = call(&mut api, &mut app, m::HUD_KIT_RENDER, json!({"hud": "kit-example", "shapes": true, "centred": true, "out": out.display().to_string()}));
    let cells = r["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 9, "{r}");
    let last = cells.iter().find(|c| c["window"] == "21:9" && c["mode"] == "full").unwrap();
    assert_eq!(last["size"], json!([1120, 480]));
    let from = |v: &Value, i: usize| v[i].as_i64().unwrap();
    assert_eq!(from(&last["frame"], 0) - from(&last["at"], 0), 288, "centred: the 4:3 box is in the middle");
    assert_eq!(r["mode"], "full");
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
    app.ui_screens.edit.ours.set_checkout(None);
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::HUD_KIT_LIST, json!({}))), code::REFUSED);
}

#[test]
fn base_draft_draws_only_the_named_rows_at_the_selected_offsets() {
    use ::hud_kit::{data, layout::Profile, views::objective::base};

    let t = Temp::new("hud-kit-layout");
    let mut app = app(&t);
    let mut api = Api::new();
    let dir = ui_edit_checkout(&mut app, &t).join("content/modes/huds");
    std::fs::create_dir_all(&dir).unwrap();
    let yaml = data::BUILTIN.iter().find(|(name, _)| *name == base::NAME).unwrap().1;
    std::fs::write(dir.join("base.hud.yaml"), yaml).unwrap();
    let read = call(&mut api, &mut app, m::HUD_KIT_READ, json!({"hud": "base"}));
    assert!(read["states"].as_array().unwrap().iter().any(|s| s == "superbounce"));

    let render = |api: &mut Api, app: &mut App, mut params: Value| {
        params["hud"] = json!("base");
        params["out"] = json!(t.path("out/base.png"));
        call(api, app, m::HUD_KIT_RENDER, params)
    };
    let drawn = |r: &Value| {
        r["elements"].as_array().unwrap().iter()
            .filter(|e| e["drawn"] == true)
            .map(|e| e["id"].clone())
            .collect::<Vec<_>>()
    };
    let party = render(&mut api, &mut app, json!({}));
    assert_eq!(party["layout"], "halo2");
    assert_eq!(party["state"], "kills");
    assert_eq!(json!(drawn(&party)), json!([base::SCORE, base::TIME]));
    let start = render(&mut api, &mut app, json!({"state": "superbounce-start"}));
    assert_eq!(json!(drawn(&start)), json!([base::CHAIN, base::LAUNCH, base::CLIMB]));

    let mut neutral = None;
    for layout in ["halo1", "halo2", "halo3"] {
        let r = render(&mut api, &mut app, json!({"layout": layout, "state": "superbounce"}));
        let profile = Profile::named(layout).unwrap();
        let expected = profile.adapt(&base::hud());
        assert_eq!(r["layout"], layout);
        assert_eq!(r["sensor"], json!(profile.sensor));
        assert_eq!(r["pogo_offset"], json!(profile.pogo_offset));
        assert_eq!(json!(drawn(&r)), json!([base::CHAIN, base::LAUNCH, base::CLIMB, base::BOUNCE_TIME]));
        let png = std::fs::read(t.path("out/base.png")).unwrap();
        if layout == "halo2" {
            neutral = Some(png);
        } else if layout == "halo3" {
            assert!(neutral.as_ref().is_some_and(|before| before != &png), "score translation must move pixels");
        }
        let mut spans = Vec::new();
        for e in r["elements"].as_array().unwrap() {
            let id = e["id"].as_str().unwrap();
            assert_eq!(e["offset"], json!(expected.element(id).unwrap().at.full));
            assert_eq!(e["shown"], e["drawn"]);
            if id == base::CHAIN {
                assert_eq!(e["text"], "Longest chain x7");
            }
            if e["drawn"] == true {
                spans.push((e["rect"][1].as_i64().unwrap(), e["rect"][3].as_i64().unwrap()));
            }
        }
        spans.sort_unstable();
        assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0), "{layout}: {spans:?}");
    }
    assert_eq!(
        code_of(api.call(&mut app, m::HUD_KIT_RENDER, json!({"hud": "base", "layout": "unknown"}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn combined_superbounce_preview_uses_registered_moments_without_a_file() {
    let t = Temp::new("hud-kit-combined");
    let mut app = app(&t);
    let mut api = Api::new();
    let read = call(&mut api, &mut app, m::HUD_KIT_READ, json!({"hud": "superbounce-all"}));
    assert!(read["path"].is_null());
    assert!(read["states"].as_array().unwrap().iter().any(|s| s == "3-primed-targets"));
    let r = call(
        &mut api,
        &mut app,
        m::HUD_KIT_RENDER,
        json!({"hud": "superbounce-all", "state": "3-primed-targets", "layout": "halo1", "out": t.path("out/all.png")}),
    );
    assert_eq!(r["state"], "3-primed-targets");
    let elements = r["elements"].as_array().unwrap();
    assert!(elements.iter().any(|e| e["id"] == "sbr.target.1" && e["drawn"] == true));
    assert!(elements.iter().any(|e| e["shown"] == false));
    assert_eq!(
        code_of(api.call(&mut app, m::HUD_KIT_RENDER, json!({"hud": "superbounce-all", "mode": "half"}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn elements_are_copied_moved_and_deleted_as_steps_of_undo() {
    let t = Temp::new("hud-kit-list");
    let mut app = app(&t);
    let mut api = Api::new();
    let checkout = kit_example(&mut api, &mut app, &t);
    let file = checkout.join("content/ui/huds/kit-example.hud.yaml");
    let first = std::fs::read_to_string(&file).unwrap();
    let meter = "kit.example.meter";

    // Words copy nothing of the game's, and go where they are put.
    let new = json!({"hud": "kit-example", "id": "kit.example.words", "kind": "text", "at": 0});
    assert_eq!(call(&mut api, &mut app, m::HUD_KIT_NEW, new)["differs"], json!([]));
    let made = call(&mut api, &mut app, m::HUD_KIT_COPY, json!({"hud": "kit-example", "elements": [meter]}));
    assert_eq!(made["elements"], json!(["kit.example.meter-2"]));
    let moved = call(&mut api, &mut app, m::HUD_KIT_MOVE, json!({"hud": "kit-example", "elements": ["kit.example.words"], "at": 3}));
    assert_eq!(moved["elements"], json!([meter, "kit.example.meter-2", "kit.example.words"]));
    let left = call(&mut api, &mut app, m::HUD_KIT_DELETE, json!({"hud": "kit-example", "elements": [meter]}));
    assert_eq!(left["elements"], json!(["kit.example.meter-2", "kit.example.words"]));

    for (method, params) in [
        (m::HUD_KIT_DELETE, json!({"hud": "kit-example", "elements": [meter]})),
        (m::HUD_KIT_COPY, json!({"hud": "kit-example", "elements": ["no"]})),
        (m::HUD_KIT_MOVE, json!({"hud": "kit-example", "elements": ["no"], "at": 0})),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params)), code::REFUSED, "{method}");
    }
    let none = json!({"hud": "kit-example", "elements": []});
    assert_eq!(code_of(api.call(&mut app, m::HUD_KIT_DELETE, none)), code::INVALID_PARAMS);

    for _ in 0..4 {
        app.package_step("kit-example", true).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), first, "four calls, four steps");
}

#[test]
fn an_element_is_copied_into_another_hud() {
    let t = Temp::new("hud-kit-other");
    let mut app = app(&t);
    let mut api = Api::new();
    kit_example(&mut api, &mut app, &t);
    let new = json!({"hud": "kit-second", "id": "second.words", "kind": "banner", "package": "ui"});
    assert_eq!(call(&mut api, &mut app, m::HUD_KIT_NEW, new)["created"], true);
    let copy = json!({"hud": "kit-example", "elements": ["kit.example.meter"], "to": "kit-second"});
    assert_eq!(call(&mut api, &mut app, m::HUD_KIT_COPY, copy)["elements"], json!(["kit.example.meter"]));
    let read = call(&mut api, &mut app, m::HUD_KIT_READ, json!({"hud": "kit-second"}));
    assert_eq!(read["elements"].as_array().unwrap().len(), 2, "{read}");
}
