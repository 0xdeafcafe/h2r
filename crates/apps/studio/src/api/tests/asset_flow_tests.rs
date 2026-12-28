//! `asset.*` of the new asset flow, as an agent calls it.

use super::*;

const BOX: &str = "o body\nv -1 0 -1\nv 1 0 -1\nv 1 0 1\nv -1 0 1\nv -1 1 -1\nv 1 1 -1\nv 1 1 1\nv -1 1 1\nf 1 2 3 4\nf 5 8 7 6\nf 1 5 6 2\nf 2 6 7 3\nf 3 7 8 4\nf 4 8 5 1\n";

/// The methods here that need an asset in front.
pub(super) fn is(method: &str) -> bool {
    const NEW: &[&str] = &[
        "asset.documents", "asset.open", "asset.state", "asset.set", "asset.step", "asset.mend", "asset.save", "asset.like", "asset.pictures",
        "asset.pick", "asset.picture.own", "asset.sheet", "asset.scale", "asset.model.file", "asset.model.shape", "asset.marks.guess", "asset.try",
        "asset.concept.draw", "asset.view", "asset.marks.copy", "asset.damage.file", "asset.damage.preview", "asset.attachment.file",
    ];
    NEW.contains(&method)
}

/// `farm_truck` in the package `mine`, with a concept, a sheet and a box for
/// a model.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp) {
    image_gen_tests::fake(app, t);
    import_tests::package(&t.path("data/packages/mine"), "mine");
    std::fs::create_dir_all(t.path("out")).unwrap();
    std::fs::write(t.path("out/truck.obj"), BOX).unwrap();
    let wave = ::sound_edit::Wave { channels: 1, rate: 22_050, pcm: vec![0; 220] };
    std::fs::write(t.path("out/hit.wav"), wave.to_wav()).unwrap();
    // Four dark blocks on white: a picture, and a sheet of four views.
    let (w, h) = (400u32, 240u32);
    let dark = |n: u32, of: u32| (n % of) > of / 8 && (n % of) < of - of / 8;
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| if dark(i % w, w / 2) && dark(i / w, h / 2) { [40, 60, 40, 255] } else { [255; 4] }).collect();
    std::fs::write(t.path("out/own.png"), bitmap_edit::encode_png(w, h, &rgba).unwrap()).unwrap();
    let own = t.path("out/own.png").display().to_string();
    call(api, app, "asset.new", json!({"kind": "vehicle", "name": "farm_truck", "package": "mine"}));
    call(api, app, "asset.set", json!({"field": "concept.words", "value": "a farm truck"}));
    call(api, app, "asset.picture.own", json!({"path": own}));
    call(api, app, "asset.picture.own", json!({"path": own, "as": "sheet"}));
    call(api, app, "asset.model.file", json!({"path": t.path("out/truck.obj").display().to_string()}));
}

#[test]
fn a_new_vehicle_is_made_set_and_saved() {
    let t = Temp::new("asset-flow");
    let mut app = app(&t);
    let mut api = Api::new();
    setup(&mut api, &mut app, &t);
    let state = call(&mut api, &mut app, "asset.state", json!({}));
    assert_eq!(state["kind"], "vehicle");
    assert_eq!(state["asset"]["concept"]["words"], "a farm truck");
    assert_eq!(state["model"]["triangles"], 12);
    let step = |name: &str| state["steps"].as_array().unwrap().iter().find(|s| s["step"] == name).cloned().unwrap();
    assert_eq!(step("concept")["state"], "done");
    assert!(state["try_off"].is_string());
    // A field there is none of is said, and nothing is changed.
    assert!(api.call(&mut app, "asset.set", json!({"field": "concept.wrods", "value": "x"})).is_err());
    call(&mut api, &mut app, "asset.save", json!({}));
    assert_eq!(call(&mut api, &mut app, "asset.state", json!({}))["unsaved"], false);
    let list = call(&mut api, &mut app, "asset.documents", json!({}));
    assert_eq!(list["assets"][0]["name"], "farm_truck");
}

#[test]
fn an_agent_makes_the_document_and_the_owner_the_pictures() {
    let t = Temp::new("asset-flow-gate");
    let mut app = app(&t);
    let mut api = Api::new();
    setup(&mut api, &mut app, &t);
    let owners = |app: &App, method: &str, params: Value| crate::api::tools::gate::owners(app, method, &params).is_some();
    assert!(!owners(&app, "asset.new", json!({"kind": "weapon", "name": "pogo"})));
    assert!(owners(&app, "asset.new", json!({"kind": "icon", "prompt": "a badge"})));
    assert!(owners(&app, "asset.pictures", json!({})));
    assert!(owners(&app, "asset.sheet", json!({})));
}

#[test]
fn protected_model_pictures_are_refused_by_both_agent_job_routes() {
    let t = Temp::new("asset-model-provenance");
    let mut app = app(&t);
    let mut api = Api::new();
    setup(&mut api, &mut app, &t);
    let path = t.path("out/own.png");
    call(&mut api, &mut app, "asset.picture.own", json!({"path":path,"as":"sheet","from_game":true}));
    call(&mut api, &mut app, "asset.scale", json!({"from":[30,60],"to":[170,60],"metres":4.0}));
    let params = json!({"asset":"farm_truck","package":"mine","source":"codex"});
    let refusal = api.call(&mut app, "asset.model.build", params.clone()).unwrap_err();
    assert_eq!(refusal.data.unwrap()["error"], "ai.disc_upload");
    assert!(app.start_job("asset-model", &params).unwrap_err().starts_with("ai.disc_upload"));
    let mut spoof = params;
    spoof["window"] = json!(true);
    assert!(app.start_job("asset-model", &spoof).unwrap_err().contains("unknown parameter window"));
}
