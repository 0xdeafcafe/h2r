//! Game setup's methods over the invented map and packages under a
//! temporary data root: the Skulls page, the Campaigns page and the
//! Firefight and Siege tools (docs/apps/studio/agent-api/agent-api-extensions.md,
//! "Game setup").

use super::*;

/// What a game setup method's example needs (the `setup` of
/// `every_method_in_methods_has_a_test`).
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    let package = |api: &mut Api, app: &mut App, id: &str| {
        call(api, app, m::PACKAGE_NEW, json!({"id": id, "name": id}));
    };
    match name {
        m::SKULLS_SAVE => package(api, app, "skulls-example"),
        m::CAMPAIGN_SAVE | m::CAMPAIGN_OPEN => {
            package(api, app, "campaign-example");
            call(
                api,
                app,
                m::CAMPAIGN_EDIT,
                json!({"info": {"key": "mixed", "name": "Mixed"}, "add": {"game": "halo1", "map": "a10"}}),
            );
            if name == m::CAMPAIGN_OPEN {
                call(api, app, m::CAMPAIGN_SAVE, json!({"package": "campaign-example"}));
                call(api, app, m::CAMPAIGN_EDIT, json!({"new": true}));
            }
        }
        m::CAMPAIGN_PLAY => {
            let map = app.session.map_name().unwrap().to_owned();
            call(api, app, m::CAMPAIGN_EDIT, json!({"add": {"game": "halo2", "map": map}}));
        }
        m::FIREFIGHT_PLACE => app.session.set_allow_growth(true),
        m::FIREFIGHT_SAVE => {
            app.session.set_allow_growth(true);
            call(api, app, m::FIREFIGHT_PLACE, json!({"label": "ff_drop", "position": [1, 2, 0]}));
            package(api, app, "firefight-example");
        }
        m::SIEGE_PLAN | m::SIEGE_SET => siege_tests::line_map(api, app, t),
        m::SIEGE_SAVE => {
            siege_tests::line_map(api, app, t);
            call(api, app, m::SIEGE_PLAN, json!({"per_side": 1}));
            package(api, app, "siege-example");
        }
        _ => {}
    }
}

#[test]
fn skulls_switch_tune_save_and_open_again() {
    let t = Temp::new("skulls");
    let mut app = app(&t);
    let mut api = Api::new();
    let list = call(&mut api, &mut app, m::SKULLS_LIST, json!({}));
    let skulls = list["skulls"].as_array().unwrap();
    assert_eq!(skulls.len(), ::content::skull_set::KEYS.len());
    assert_eq!(skulls[0]["key"], "envy");
    assert_eq!(skulls[15]["ours"], true, "ours start at index 15");
    let card = call(&mut api, &mut app, m::SKULLS_SET, json!({"skull": "low_gravity", "on": true, "dials": {"gravity_scale": 0.3}}));
    assert_eq!(card["on"], true, "{card}");
    // A dial out of its range changes nothing, the switch included.
    let r = api.call(&mut app, m::SKULLS_SET, json!({"skull": "iron", "on": true, "dials": {"nope": 1.0}}));
    assert_eq!(code_of(r), code::INVALID_PARAMS);
    let list = call(&mut api, &mut app, m::SKULLS_LIST, json!({}));
    assert_eq!(list["on"], json!(["low_gravity"]), "{list}");
    assert_eq!(code_of(api.call(&mut app, m::SKULLS_SAVE, json!({}))), code::NO_TARGET);
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "s", "name": "s"}));
    call(&mut api, &mut app, m::SKULLS_SET, json!({"name": "Floaty"}));
    let saved = call(&mut api, &mut app, m::SKULLS_SAVE, json!({"package": "s"}));
    let path = saved["path"].as_str().unwrap().to_owned();
    assert!(path.starts_with("skulls/") && path.ends_with(".skulls.toml"), "{path}");
    call(&mut api, &mut app, m::SKULLS_OPEN, json!({"new": true}));
    let open = call(&mut api, &mut app, m::SKULLS_OPEN, json!({"package": "s", "path": path}));
    assert_eq!(open["on"], json!(["low_gravity"]));
    assert_eq!(open["dirty"], false);
}

#[test]
fn a_campaign_mixes_games_reorders_and_saves() {
    let t = Temp::new("campaign");
    let mut app = app(&t);
    let mut api = Api::new();
    let add = |api: &mut Api, app: &mut App, game: &str, map: &str| {
        call(api, app, m::CAMPAIGN_EDIT, json!({"add": {"game": game, "map": map}}))
    };
    add(&mut api, &mut app, "halo1", "a10");
    add(&mut api, &mut app, "halo2", "01a_tutorial");
    let r = add(&mut api, &mut app, "halo3", "010_jungle");
    assert_eq!(r["missions"].as_array().unwrap().len(), 3);
    let r = call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"move": {"from": 2, "to": 0}, "mission": 0, "set": {"difficulty": "legendary", "coop": 4}}));
    assert_eq!(r["missions"][0]["map"], "010_jungle");
    assert_eq!(r["missions"][0]["difficulty"], "legendary");
    // A refused edit changes nothing, the move before it included.
    let r = api.call(&mut app, m::CAMPAIGN_EDIT, json!({"move": {"from": 0, "to": 1}, "mission": 0, "set": {"coop": 9}}));
    assert_eq!(code_of(r), code::REFUSED);
    let s = call(&mut api, &mut app, m::CAMPAIGN_STATUS, json!({}));
    assert_eq!(s["missions"][0]["map"], "010_jungle");
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "c", "name": "c"}));
    let saved = call(&mut api, &mut app, m::CAMPAIGN_SAVE, json!({"package": "c"}));
    assert_eq!(saved["path"], "campaigns/my_campaign/campaign.toml");
    let s = call(&mut api, &mut app, m::CAMPAIGN_STATUS, json!({}));
    assert_eq!(s["dirty"], false);
    // A mission whose level no source holds is refused by name.
    let r = api.call(&mut app, m::CAMPAIGN_PLAY, json!({"mission": 1}));
    assert_eq!(code_of(r), code::REFUSED);
}

#[test]
fn firefight_places_marks_edits_waves_and_saves_a_variant() {
    let t = Temp::new("firefight");
    let mut app = app(&t);
    let mut api = Api::new();
    app.session.set_allow_growth(true);
    let r = api.call(&mut app, m::FIREFIGHT_SAVE, json!({"package": "f"}));
    assert!(r.is_err(), "no package, no drop");
    call(&mut api, &mut app, m::FIREFIGHT_PLACE, json!({"label": "ff_drop", "position": [1, 2, 0]}));
    call(&mut api, &mut app, m::FIREFIGHT_PLACE, json!({"label": "ff_base", "position": [5, 2, 0]}));
    assert_eq!(code_of(api.call(&mut app, m::FIREFIGHT_PLACE, json!({"label": "siege_site"}))), code::INVALID_PARAMS);
    let s = call(&mut api, &mut app, m::FIREFIGHT_STATUS, json!({}));
    assert_eq!(s["places"].as_array().unwrap().len(), 2, "{s}");
    call(&mut api, &mut app, m::FIREFIGHT_SQUAD, json!({"round": 0, "wave": 0, "squad": 0, "set": {"arrival": "pod"}}));
    let bad = api.call(&mut app, m::FIREFIGHT_SQUAD, json!({"round": 0, "wave": 0, "squad": 0, "set": {"weapon_tier": 9}}));
    assert_eq!(code_of(bad), code::REFUSED);
    let r = call(&mut api, &mut app, m::FIREFIGHT_ROUND, json!({"add": true}));
    let rounds = r["rounds"].as_u64().unwrap();
    call(&mut api, &mut app, m::FIREFIGHT_ROUND, json!({"round": rounds - 1, "remove": true}));
    call(&mut api, &mut app, m::FIREFIGHT_SUPPLY, json!({"kind": "ammo", "item": "multiplayer\\powerups\\ammo", "position": [0, 0, 1]}));
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "f", "name": "f"}));
    let saved = call(&mut api, &mut app, m::FIREFIGHT_SAVE, json!({"package": "f"}));
    let path = saved["path"].as_str().unwrap();
    assert!(path.starts_with("map-variants/") && path.ends_with("/firefight.h2mapvariant"), "{path}");
    let bytes = std::fs::read(t.path("data/packages/f").join(path)).unwrap();
    let doc = ::workspace::read_map_variant(&bytes).unwrap();
    assert!(doc.waves.is_some());
    assert_eq!(doc.waves.unwrap().rounds[0].waves[0].squads[0].arrival, firefight::Arrival::Pod);
    let s = call(&mut api, &mut app, m::FIREFIGHT_STATUS, json!({}));
    assert_eq!(s["dirty"], false, "{s}");
}

#[test]
fn siege_plans_edits_the_timeline_and_saves_a_variant() {
    let t = Temp::new("siege-tool");
    let mut app = app(&t);
    let mut api = Api::new();
    siege_tests::line_map(&mut api, &mut app, &t);
    let r = call(&mut api, &mut app, m::SIEGE_PLAN, json!({"per_side": 1}));
    assert_eq!(r["phases"], 2, "{r}");
    // The last phase there may be is the goal's: a site may not be in it.
    let last = crate::app::game_setup::siege::MAX_PHASES;
    assert_eq!(code_of(api.call(&mut app, m::SIEGE_SET, json!({"site": {"flag": 2, "phase": last}}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::SIEGE_SET, json!({"site": {"flag": 40, "phase": 0}}))), code::INVALID_PARAMS);
    call(&mut api, &mut app, m::SIEGE_SET, json!({"site": {"flag": 3, "phase": 0}}));
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "s", "name": "s"}));
    let saved = call(&mut api, &mut app, m::SIEGE_SAVE, json!({"package": "s"}));
    let path = saved["path"].as_str().unwrap();
    assert!(path.ends_with("/siege.h2mapvariant"), "{path}");
    let bytes = std::fs::read(t.path("data/packages/s").join(path)).unwrap();
    let doc = ::workspace::read_map_variant(&bytes).unwrap();
    assert!(!doc.ops.is_empty());
}
