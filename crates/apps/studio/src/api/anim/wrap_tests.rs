//! How a model's pictures lie on it (`model.wrap.read`, `model.wrap.set`,
//! `app/model_view/laid.rs`), over the invented stickman: one material with
//! no picture, every corner at one place.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::Api;
use crate::app::Action;

const BIPED: &str = r"bipd:invented\stickman";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-wrap-{tag}-{}", std::process::id()));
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

#[test]
fn a_model_says_what_lies_on_it() {
    let t = Temp::new("read");
    let (mut app, mut api) = open(&t);
    let all = call(&mut api, &mut app, m::MODEL_WRAP_READ, json!({ "tag": BIPED }));
    let materials = all["materials"].as_array().unwrap();
    assert_eq!(materials.len(), 1, "{all}");
    assert_eq!(materials[0]["pictures"], json!([]));
    let lies = &all["lies"];
    assert_eq!((&lies["material"], &lies["picture"]), (&materials[0]["material"], &Value::Null));
    assert!(lies["faces"].as_u64().unwrap() > 0 && lies["pieces"].as_u64().unwrap() > 0, "{lies}");
    assert!(lies.get("at").is_none());
    // Every corner is at one place, so none of its faces has room.
    let check = &lies["check"];
    assert!(check["nowhere"].as_array().is_some_and(|n| !n.is_empty()), "{check}");
    assert_eq!((&check["far"], &check["over"], &check["around"]), (&json!([]), &json!([]), &json!([])));

    // It is said who else wears its pictures when that is asked.
    assert!(all.get("worn").is_none());
    let worn = call(&mut api, &mut app, m::MODEL_WRAP_READ, json!({ "tag": BIPED, "worn": true }));
    assert_eq!((&worn["worn"]["models"], &worn["worn"]["level"]), (&json!([]), &json!(false)));

    // A face with no room on the picture is nowhere on it.
    let there = call(&mut api, &mut app, m::MODEL_WRAP_READ, json!({ "tag": BIPED, "at": [0.0, 0.0] }));
    assert_eq!(there["lies"]["at"], json!([]));
}

#[test]
fn what_the_model_does_not_have_is_refused() {
    let t = Temp::new("refused");
    let (mut app, mut api) = open(&t);
    for (name, value) in [("material", json!(99)), ("picture", json!("Base map")), ("at", json!([1.0]))] {
        let e = api.call(&mut app, m::MODEL_WRAP_READ, json!({ "tag": BIPED, name: value })).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{name}: {e}");
        assert!(e.message.starts_with(name), "{e}");
    }
}

#[test]
fn a_change_that_makes_no_sense_is_refused_by_what_is_wrong() {
    let t = Temp::new("set");
    let (mut app, mut api) = open(&t);
    let wrong = [
        ("op", json!({ "op": "stir" })),
        ("by", json!({ "op": "move", "by": 3.0, "faces": [0] })),
        ("by", json!({ "op": "turn", "faces": [0] })),
        ("by", json!({ "op": "size", "by": "large", "faces": [0] })),
        ("paint", json!({ "op": "mirror", "faces": [0], "paint": "no" })),
        ("room", json!({ "op": "mirror", "faces": [0], "room": 40 })),
        ("room", json!({ "op": "mirror", "faces": [0], "paint": false, "room": 2 })),
        ("faces", json!({ "op": "mirror", "faces": "all" })),
        ("faces", json!({ "op": "mirror", "faces": [4_000_000] })),
    ];
    for (name, mut params) in wrong {
        params["tag"] = json!(BIPED);
        let e = api.call(&mut app, m::MODEL_WRAP_SET, params).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{name}: {e}");
        assert!(e.message.starts_with(name), "{e}");
    }
    // A picture of its own is about the whole material, and this one has none.
    let e = api.call(&mut app, m::MODEL_WRAP_SET, json!({ "tag": BIPED, "op": "picture", "faces": [0] })).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    let e = api.call(&mut app, m::MODEL_WRAP_SET, json!({ "tag": BIPED, "op": "picture" })).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    // Nothing is picked, so nothing is done, and it is not said to be.
    let e = api.call(&mut app, m::MODEL_WRAP_SET, json!({ "tag": BIPED, "op": "mirror" })).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
}
