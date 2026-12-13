//! `fx.read` and `fx.render` over the scenario crate's invented cache (no
//! game data): its scenario answers the level's placed decals, a group
//! with no effects view is refused, and `fx.render` checks its params and
//! how a tag on another map is named. The readers and the render's plan
//! are `app::fx`'s tests; the invented cache has no effe to draw.
use std::path::PathBuf;

use scenario_edit::fixture;
use serde_json::json;
use studio_proto::{code, method as m};

use crate::api::Api;
use crate::app::tag_tests;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-fx-{tag}-{}", std::process::id()));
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

fn open(t: &Temp) -> (crate::App, Api) {
    let (app, ..) = tag_tests::app_with_registry(&t.0, fixture::fixture(), tag_tests::registry());
    (app, Api::new())
}

#[test]
fn the_method_is_listed() {
    let t = Temp::new("list");
    let (mut app, mut api) = open(&t);
    let list = api.call(&mut app, m::METHODS, json!({})).unwrap();
    assert!(
        list.to_string().contains(m::FX_READ),
        "methods lists fx.read"
    );
    assert!(list.to_string().contains(m::FX_RENDER), "methods lists fx.render");
}

#[test]
fn a_scenario_answers_its_placed_decals() {
    let t = Temp::new("scnr");
    let (mut app, mut api) = open(&t);
    let r = api.call(&mut app, m::FX_READ, json!({"tag": "scnr"})).unwrap();
    assert_eq!(r["kind"], "scenario");
    assert!(r["decals"].is_array());
    assert!(r["tag"].as_str().unwrap().starts_with("scnr:"));
}

#[test]
fn a_group_with_no_effects_view_is_refused() {
    let t = Temp::new("weap");
    let (mut app, mut api) = open(&t);
    let e = api.call(&mut app, m::FX_READ, json!({"tag": "weap"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    assert!(e.message.contains("effe"), "{e}");
}

#[test]
fn render_refuses_a_group_with_no_rendered_preview() {
    let t = Temp::new("render-weap");
    let (mut app, mut api) = open(&t);
    let e = api.call(&mut app, m::FX_RENDER, json!({"tag": "weap"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    assert!(e.message.contains("effe and prt3"), "{e}");
}

#[test]
fn render_checks_its_size_pitch_distance_and_background() {
    let t = Temp::new("render-params");
    let (mut app, mut api) = open(&t);
    for bad in [
        json!({"tag": "weap", "size": [8, 8]}),
        json!({"tag": "weap", "size": [480]}),
        json!({"tag": "weap", "pitch": 120.0}),
        json!({"tag": "weap", "distance": 0.0}),
        json!({"tag": "weap", "time": -1.0}),
        json!({"tag": "weap", "background": "pink"}),
    ] {
        let e = api.call(&mut app, m::FX_RENDER, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {e}");
    }
}

#[test]
fn render_on_another_map_names_its_tag_by_group_and_path() {
    let t = Temp::new("render-other");
    let (mut app, mut api) = open(&t);
    let e = api
        .call(&mut app, m::FX_RENDER, json!({"tag": "weap", "map": "no_such_map"}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    assert!(e.message.contains("group:path"), "{e}");
    let e = api
        .call(&mut app, m::FX_RENDER, json!({"tag": "effe:effects\\none", "map": "no_such_map"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
}
