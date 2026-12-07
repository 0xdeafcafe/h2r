//! `fx.read` over the scenario crate's invented cache (no game data): its
//! scenario answers the level's placed decals, and a group with no
//! effects view is refused. The readers themselves are `app::fx`'s tests.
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
