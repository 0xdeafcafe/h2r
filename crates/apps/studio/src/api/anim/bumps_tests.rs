//! What a model bumps into (`model.bumps.*`, `app/model_view/bumps.rs`)
//! over the invented stickman with a skin and a ball to move by.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::collision::shape_edit::ShapeEdit;

use crate::App;
use crate::api::Api;
use crate::app::{Action, tag_api};

const BIPED: &str = r"bipd:invented\stickman";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-bumps-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(t: &Temp) -> (App, Api) {
    let path = t.0.join("example.map");
    std::fs::write(&path, super::tests::anim_map_solid()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.edits_to_target();
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(path));
    (app, Api::new())
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    match api.call(app, method, params.clone()) {
        Ok(v) => v,
        Err(e) => panic!("{method} {params}: {e}"),
    }
}

fn biped(app: &App) -> map::TagId {
    tag_api::lookup(&app.tags, &json!(BIPED)).unwrap()
}

fn read(api: &mut Api, app: &mut App) -> Value {
    call(api, app, m::MODEL_BUMPS_READ, json!({ "tag": BIPED }))
}

#[test]
fn what_a_look_bumps_into_is_read_with_the_bone_each_follows() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let bumps = read(&mut api, &mut app);
    assert_eq!((&bumps["off"], &bumps["wrong"]), (&Value::Null, &json!([])));
    assert_eq!(bumps["bones"], json!(["body", "arm"]));
    assert_eq!(
        bumps["moves"],
        json!([{
            "kind": "sphere", "index": 0, "name": "torso", "body": 0, "mass": 80.0, "with": 1, "follows": "body",
            "material": "soft_organic_flesh", "size": {"radius": 0.125, "at": [0.0, 0.0, 0.5]}, "packed": false,
        }])
    );
    let skins: Vec<_> = bumps["skins"].as_array().unwrap().iter().map(|s| (&s["part"], &s["version"], &s["follows"], &s["material"], &s["faces"])).collect();
    let (one, base, metal, six) = (json!("one"), json!("base"), json!("hard_metal_solid"), json!(6));
    assert_eq!(skins, [(&one, &base, &json!("body"), &metal, &six), (&one, &base, &json!("arm"), &metal, &six)]);
}

/// The stickman draws a flat square on each bone, so each skin is one face,
/// where its bone is and of what it was made of.
#[test]
fn a_skin_is_made_from_what_is_drawn_in_one_step() {
    let t = Temp::new("make");
    let (mut app, mut api) = open(&t);
    let was = read(&mut api, &mut app);
    let e = api.call(&mut app, m::MODEL_BUMPS_MAKE, json!({"tag": BIPED, "faces": 3})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);

    let made = call(&mut api, &mut app, m::MODEL_BUMPS_MAKE, json!({ "tag": BIPED }));
    assert_eq!(made, json!({"skins": 2, "faces": 2, "kept": 0}));
    let now = read(&mut api, &mut app);
    for n in 0..2 {
        assert_eq!((&now["skins"][n]["faces"], &now["skins"][n]["material"]), (&json!(1), &json!("hard_metal_solid")), "{n}");
    }
    let tag = biped(&app);
    let bumps = app.model_bumps(tag).unwrap();
    // The arm is drawn from 0.9 to 1.6 out and its bone is 1 out.
    let across = bumps.skins[1].lines.iter().flatten().map(|p| p[0]);
    let (lo, hi) = across.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    assert!((lo + 0.1).abs() < 1e-3 && (hi - 0.6).abs() < 1e-3, "{lo} to {hi}");
    assert_eq!(app.modeling.session.active, None);

    assert!(app.modeling.session.undo());
    assert_eq!(read(&mut api, &mut app)["skins"], was["skins"]);
    assert!(!app.modeling.session.undo());
}

#[test]
fn a_shape_is_changed_from_the_page_and_not_in_forge_mode() {
    let t = Temp::new("change");
    let (mut app, mut api) = open(&t);
    read(&mut api, &mut app);
    let tag = biped(&app);
    let (phmo, body, skin) = {
        let bumps = app.model_bumps(tag).unwrap();
        (bumps.phmo.unwrap(), bumps.moves[0].clone(), bumps.skins[1].clone())
    };
    app.body_shape(phmo, &body, ShapeEdit::Shift([0.25, 0.0, 0.0])).unwrap();
    app.body_material(phmo, &body, 1).unwrap();
    app.body_follows(phmo, &body, 1).unwrap();
    app.skin_material(skin.target, 0).unwrap();
    let now = read(&mut api, &mut app);
    let ball = &now["moves"][0];
    assert_eq!((&ball["follows"], &ball["material"]), (&json!("arm"), &json!("hard_metal_solid")));
    assert_eq!(ball["size"]["at"], json!([0.25, 0.0, 0.5]));
    assert_eq!((&now["skins"][0]["material"], &now["skins"][1]["material"]), (&json!("hard_metal_solid"), &json!("soft_organic_flesh")));

    app.forge_mode.on = true;
    assert!(app.body_shape(phmo, &body, ShapeEdit::Grow(2.0)).unwrap_err().starts_with("Forge mode"));
    assert!(app.skin_material(skin.target, 1).unwrap_err().starts_with("Forge mode"));
    assert!(app.skin_from_shape(tag, 60).unwrap_err().starts_with("Forge mode"));
    assert!(api.call(&mut app, m::MODEL_BUMPS_MAKE, json!({ "tag": BIPED })).is_err());
}
