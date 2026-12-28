//! `sky.*` (docs/apps/studio/sky-library.md) over a `content/sky` package
//! of the test's own (`env_tests::preset_package`: `delta`, the invented
//! map's own, and `moon_only`), a preset that draws nothing, the invented
//! level's sky (`env_tests::coag_scene`) and a local root of the test's own.

use super::bench_tests::ready;
use super::env_tests::{coag_scene, preset_package};
use super::*;
use crate::app::sky_library;

/// What a `sky.*` example needs (`every_method_in_methods_has_a_test`): the
/// package, the local root, the level's sky, and a draft to save or revert.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    preset_package(t, app);
    sky_library::set_root(app, Some(t.path("local")));
    app.session.set_scene_for_tests(coag_scene());
    if matches!(name, m::SKY_SAVE | m::SKY_REVERT) {
        call(api, app, m::SKY_SET, json!({"name": "delta", "about": "tuned"}));
    }
}

/// The package, with `orbit_only` (an eye above the air alone: nothing to
/// draw) naming no map.
fn library(t: &Temp) -> (App, Api) {
    let (mut app, api) = ready(t);
    preset_package(t, &mut app);
    let sky = t.0.join("sky");
    let mut manifest = std::fs::read_to_string(sky.join("package.toml")).unwrap();
    manifest.push_str("\n[[item]]\nkind = \"sky-preset\"\nsource = \"tags/orbit_only.skyp.yaml\"\nmaps = []\n");
    std::fs::write(sky.join("package.toml"), manifest).unwrap();
    std::fs::write(sky.join("tags/orbit_only.skyp.yaml"), "format: 1\nlabel: Orbit\natmosphere: {eye: above}\n").unwrap();
    sky_library::set_root(&mut app, Some(t.path("local")));
    app.session.set_scene_for_tests(coag_scene());
    (app, api)
}

fn row(v: &Value, name: &str) -> Value {
    v["skies"].as_array().unwrap().iter().find(|s| s["name"] == name).cloned().unwrap_or_else(|| panic!("no row {name}: {v}"))
}

fn names(v: &Value) -> Vec<String> {
    v["skies"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap().to_owned()).collect()
}

fn clear_renderer() {
    native_render::day_cycle::set_sky_3d(false);
    native_render::sky_bodies::set_bodies(&[]);
    level_light::sky_preset_package::apply(None);
}

/// `sky.list` gives every preset with whether it fits the open level and
/// is live there, narrowed by search and family; `sky.get` gives one whole.
#[test]
fn sky_list_and_get_read_every_preset() {
    let t = Temp::new("sky-list");
    let (mut app, mut api) = library(&t);

    let v = call(&mut api, &mut app, m::SKY_LIST, json!({}));
    assert_eq!(v["skies"].as_array().unwrap().len(), 3, "{v}");
    let delta = row(&v, "delta");
    assert_eq!((delta["fits"].clone(), delta["live"].clone(), delta["worn"].clone()), (json!(true), json!(true), json!(false)), "{delta}");
    assert_eq!((delta["family"].clone(), delta["maps"].clone(), delta["local"].clone()), (json!("Halo 2"), json!(["example"]), json!(false)));
    assert_eq!(delta["bodies"].as_array().unwrap().len(), 3);
    assert_eq!(row(&v, "moon_only")["fits"], json!(true));
    let orbit = row(&v, "orbit_only");
    assert!(orbit["fits"]["refused"].as_str().unwrap().contains("above the air"), "{orbit}");
    assert_eq!(orbit["live"], false);

    assert_eq!(names(&call(&mut api, &mut app, m::SKY_LIST, json!({"family": "halo2"}))), ["delta"]);
    let moons = names(&call(&mut api, &mut app, m::SKY_LIST, json!({"query": "moon"})));
    assert!(moons.contains(&"delta".to_owned()) && moons.contains(&"moon_only".to_owned()) && !moons.contains(&"orbit_only".to_owned()), "{moons:?}");
    assert_eq!(code_of(api.call(&mut app, m::SKY_LIST, json!({"family": "halo9"}))), code::INVALID_PARAMS);

    let v = call(&mut api, &mut app, m::SKY_GET, json!({"name": "delta"}));
    assert_eq!(v["sky"]["label"], "Delta Halo");
    assert!(v["yaml"].as_str().unwrap().contains("label: Delta Halo"));
    assert_eq!(Path::new(v["path"].as_str().unwrap()), t.path("sky/tags/delta.skyp.yaml"));
    assert_eq!((v["draft"].clone(), v["local"].clone()), (json!(false), json!(false)));
    assert_eq!(v["ranges"].as_array().unwrap().len(), 3);
    let size: Vec<f64> = v["ranges"][1]["size"].as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect();
    assert!((size[0] - 0.05).abs() < 1e-6 && size[1] == 60.0, "{size:?}");
    assert_eq!(code_of(api.call(&mut app, m::SKY_GET, json!({"name": "nope"}))), code::REFUSED);
}

/// An edit to the preset the level wears is drawn at once, the pick kept,
/// with no file written; a bad dial or an unknown key is refused and
/// changes nothing; a revert takes the file's preset back.
#[test]
fn sky_set_on_the_worn_preset_is_live_and_revert_takes_it_back() {
    let t = Temp::new("sky-set");
    let (mut app, mut api) = library(&t);
    let file = t.0.join("sky/tags/delta.skyp.yaml");
    let on_disk = std::fs::read_to_string(&file).unwrap();

    call(&mut api, &mut app, m::ENV_SKY, json!({"preset": "delta"}));
    let before = call(&mut api, &mut app, m::ENV_SKY, json!({}))["sky"]["bodies"][1]["size"].clone();
    assert_ne!(before, json!(12.0));

    let v = call(&mut api, &mut app, m::SKY_SET, json!({"name": "delta", "body": {"index": 1, "size": 12.0}}));
    assert_eq!((v["draft"].clone(), v["worn"].clone(), v["live"]["bodies"].clone()), (json!(true), json!(true), json!(true)), "{v}");
    assert_eq!(v["sky"]["bodies"][1]["size"], 12.0);
    let s = call(&mut api, &mut app, m::ENV_SKY, json!({}));
    assert_eq!(s["sky"]["bodies"][1]["size"], 12.0, "drawn on the level: {s}");
    assert_eq!((s["sky"]["preset"].clone(), s["sky"]["edits"].clone()), (json!("delta"), json!([])), "the pick and the edits stay");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), on_disk, "a draft writes no file");

    for bad in [
        json!({"name": "delta", "body": {"index": 1, "size": 99.0}}),
        json!({"name": "delta", "body": {"index": 1, "glow": 1.0}}),
        json!({"name": "delta", "add_body": {"kind": "moon"}}),
        json!({"name": "delta", "remove_body": 7}),
        json!({"name": "delta", "atmosphere": {"rayleigh": 9.0}}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::SKY_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    assert_eq!(call(&mut api, &mut app, m::SKY_GET, json!({"name": "delta"}))["sky"]["bodies"][1]["size"], 12.0, "a refusal changes nothing");
    let listed = call(&mut api, &mut app, m::SKY_LIST, json!({}));
    assert_eq!((row(&listed, "delta")["draft"].clone(), row(&listed, "delta")["worn"].clone(), listed["worn"].clone()), (json!(true), json!(true), json!("delta")));

    let v = call(&mut api, &mut app, m::SKY_REVERT, json!({"name": "delta"}));
    assert_eq!((v["reverted"].clone(), v["draft"].clone()), (json!(true), json!(false)));
    assert_eq!(call(&mut api, &mut app, m::ENV_SKY, json!({}))["sky"]["bodies"][1]["size"], before);
    assert_eq!(call(&mut api, &mut app, m::SKY_REVERT, json!({"name": "delta"}))["reverted"], false);
    clear_renderer();
}

/// A shipped preset is never written: its save copies it into a local
/// package of its own under the same name, its label marked edited and its
/// leading comments kept; the copy stands over the shipped one and later
/// saves write it. A source changed on disk since the draft is refused.
#[test]
fn sky_save_copies_a_shipped_preset_into_a_local_package_keeping_its_comments() {
    let t = Temp::new("sky-save");
    let (mut app, mut api) = library(&t);
    let shipped = t.0.join("sky/tags/delta.skyp.yaml");
    let head = "# Delta Halo: the ring.\n# Seeded from Coagulation.\n";
    let text = format!("{head}{}", std::fs::read_to_string(&shipped).unwrap());
    std::fs::write(&shipped, &text).unwrap();
    let shipped_manifest = std::fs::read_to_string(t.0.join("sky/package.toml")).unwrap();

    assert_eq!(code_of(api.call(&mut app, m::SKY_SAVE, json!({"name": "delta"}))), code::REFUSED, "no draft");
    call(&mut api, &mut app, m::SKY_SET, json!({"name": "delta", "about": "tuned"}));
    let v = call(&mut api, &mut app, m::SKY_SAVE, json!({"name": "delta"}));
    let local = t.path("local/packages/sky-delta/tags/delta.skyp.yaml");
    assert_eq!(Path::new(v["saved_to"].as_str().unwrap()), local, "{v}");
    assert_eq!((v["local"].clone(), v["overrides"].clone(), v["draft"].clone()), (json!(true), json!(true), json!(false)));
    assert_eq!(v["sky"]["label"], "Delta Halo (edited)");
    assert_eq!(std::fs::read_to_string(&shipped).unwrap(), text, "content/sky is never written");
    assert_eq!(std::fs::read_to_string(t.0.join("sky/package.toml")).unwrap(), shipped_manifest);
    let written = std::fs::read_to_string(&local).unwrap();
    assert!(written.starts_with(head), "the leading comments stay: {written}");
    assert_eq!(sky_light::preset::SkyPreset::parse(&written).unwrap().about.as_deref(), Some("tuned"));
    let manifest = std::fs::read_to_string(t.path("local/packages/sky-delta/package.toml")).unwrap();
    assert!(manifest.contains("sky-preset") && manifest.contains("tags/delta.skyp.yaml") && manifest.contains("example"), "{manifest}");

    let v = call(&mut api, &mut app, m::SKY_LIST, json!({}));
    assert_eq!(v["skies"].as_array().unwrap().len(), 3, "the copy stands in the shipped one's place");
    assert_eq!((row(&v, "delta")["local"].clone(), row(&v, "delta")["package"].clone()), (json!(true), json!("sky-delta")));

    // A later save writes the local copy.
    call(&mut api, &mut app, m::SKY_SET, json!({"name": "delta", "about": "again"}));
    let v = call(&mut api, &mut app, m::SKY_SAVE, json!({"name": "delta"}));
    assert_eq!(v["sky"]["label"], "Delta Halo (edited)", "marked once");
    let written = std::fs::read_to_string(&local).unwrap();
    assert!(written.starts_with(head));
    assert_eq!(sky_light::preset::SkyPreset::parse(&written).unwrap().about.as_deref(), Some("again"));
    assert_eq!(std::fs::read_to_string(&shipped).unwrap(), text);

    // Changed on disk since the draft began: refused, nothing written.
    call(&mut api, &mut app, m::SKY_SET, json!({"name": "delta", "about": "third"}));
    let outside = format!("{written}# an edit made outside ick\n");
    std::fs::write(&local, &outside).unwrap();
    assert_eq!(code_of(api.call(&mut app, m::SKY_SAVE, json!({"name": "delta"}))), code::REFUSED);
    assert_eq!(std::fs::read_to_string(&local).unwrap(), outside);
}

/// `sky.new` copies a preset into a new local package of its own, the open
/// level's by default, and is create-only.
#[test]
fn sky_new_makes_a_local_copy_and_is_create_only() {
    let t = Temp::new("sky-new");
    let (mut app, mut api) = library(&t);
    let shipped_manifest = std::fs::read_to_string(t.0.join("sky/package.toml")).unwrap();

    let v = call(&mut api, &mut app, m::SKY_NEW, json!({"from": "delta", "name": "delta_dusk", "label": "Delta dusk"}));
    let file = t.path("local/packages/sky-delta-dusk/tags/delta_dusk.skyp.yaml");
    assert_eq!(Path::new(v["written"].as_str().unwrap()), file, "{v}");
    assert_eq!((v["local"].clone(), v["overrides"].clone(), v["sky"]["label"].clone()), (json!(true), json!(false), json!("Delta dusk")));
    assert_eq!(v["sky"]["family"], "halo2", "the copy stays in its source's family");
    assert!(std::fs::read_to_string(&file).unwrap().starts_with("# Delta dusk: a copy of delta"));
    let listed = call(&mut api, &mut app, m::SKY_LIST, json!({}));
    assert_eq!(row(&listed, "delta_dusk")["maps"], json!(["example"]), "the open level's by default");
    assert_eq!(std::fs::read_to_string(t.0.join("sky/package.toml")).unwrap(), shipped_manifest, "content/sky is never written");

    for (bad, want) in [
        (json!({"from": "delta", "name": "delta_dusk", "label": "Again"}), code::REFUSED),
        (json!({"from": "delta", "name": "delta", "label": "Same"}), code::REFUSED),
        (json!({"from": "nope", "name": "other", "label": "x"}), code::REFUSED),
        (json!({"from": "delta", "name": "Delta Dusk", "label": "x"}), code::INVALID_PARAMS),
        (json!({"from": "delta", "name": "other", "label": " "}), code::INVALID_PARAMS),
        (json!({"from": "delta", "name": "other", "label": "x", "maps": ["not a map!"]}), code::INVALID_PARAMS),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::SKY_NEW, bad.clone())), want, "{bad}");
    }
    let v = call(&mut api, &mut app, m::SKY_NEW, json!({"from": "moon_only", "name": "spare_moon", "label": "Spare", "maps": []}));
    assert_eq!(v["local"], true);
    assert_eq!(row(&call(&mut api, &mut app, m::SKY_LIST, json!({})), "spare_moon")["maps"], json!([]));
}
