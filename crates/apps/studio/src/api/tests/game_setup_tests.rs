//! Game setup's methods over the invented map and packages under a
//! temporary data root: the Skulls page, the Campaigns page and the
//! Firefight and Siege tools (docs/apps/studio/agent-api/agent-api-extensions.md,
//! "Game setup").

use super::*;
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::RowAction;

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
        // A game type with a preset, and for the save a package.
        m::GAME_TYPE_SAVE => {
            slayer_with_pro(app);
            package(api, app, "rules-example");
        }
        // The import's example reads the file the export's writes.
        n if n.starts_with("game_type.preset.") => {
            slayer_with_pro(app);
            if n == m::GAME_TYPE_PRESET_IMPORT {
                call(api, app, m::GAME_TYPE_PRESET_EXPORT, json!({"path": "/tmp/pro.h2variant"}));
            }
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
    // No package and no edit target: Unsorted (`scratch`); nothing asks.
    let unsorted = call(&mut api, &mut app, m::SKULLS_SAVE, json!({}));
    assert_eq!(unsorted["package"], "scratch", "{unsorted}");
    assert!(t.path("data/packages/scratch").join(unsorted["path"].as_str().unwrap()).is_file(), "{unsorted}");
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

/// With the mission's level open, campaign.play asks for the game with the
/// settings the page has, not yet saved.
#[test]
fn playing_an_open_mission_sends_its_settings() {
    use crate::play::pair::Request;
    let t = Temp::new("mission-play");
    let mut app = app(&t);
    let mut api = Api::new();
    let map = app.session.map_name().unwrap().to_owned();
    call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"add": {"game": "halo2", "map": map}}));
    let set = json!({"difficulty": "legendary", "skulls": ["iron"], "start": 1, "end": "tv_end"});
    call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"mission": 0, "set": set}));
    app.pairing.published = Some(json!({"state": "none"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.can_play = true;
    app.pairing.link = Some(std::sync::Arc::new(view));
    let r = call(&mut api, &mut app, m::CAMPAIGN_PLAY, json!({"mission": 0}));
    assert_eq!((&r["started"], &r["settings_sent"]), (&json!(true), &json!(true)));
    let [Request::StartMission(sent)] = app.pairing.requests.as_slice() else {
        panic!("{:?}", app.pairing.requests);
    };
    assert_eq!(**sent, app.game_setup.campaign.missions[0]);
    let setup = sent.setup();
    assert_eq!((setup.difficulty, setup.skulls.len(), setup.start), (Some(3), 1, Some(1)));
    assert_eq!(setup.end.as_deref(), Some("tv_end"));
}

/// Where Play goes to a device the mission is played there, again with each
/// new start until its game has ended.
#[test]
fn a_mission_is_played_where_play_goes() {
    use crate::devices::{Ask, Play};
    let t = Temp::new("mission-device");
    let (mut app, mut api) = (app(&t), Api::new());
    let asked = super::devices_tests::setup(&mut app);
    let map = app.session.map_name().unwrap().to_owned();
    call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"add": {"game": "halo2", "map": map}}));
    call(&mut api, &mut app, m::DEVICE_TARGET, json!({"device": "phone"}));
    let r = call(&mut api, &mut app, m::CAMPAIGN_PLAY, json!({"mission": 0}));
    assert_eq!((&r["started"], &r["on"]), (&json!(true), &json!("Sam's iPhone")));
    assert_eq!(asked.borrow().last(), Some(&Ask::Play { device: "phone".into(), play: Play::Front }));
    assert!(app.pairing.requests.is_empty(), "no game is started here");
    app.poll_devices();
    assert_eq!(app.mission_on("phone"), Some(&app.game_setup.campaign.missions[0]));
    assert_eq!(app.mission_on("tv"), None);
    // One is on its way: refused, and what is played there stays.
    assert_eq!(code_of(api.call(&mut app, m::CAMPAIGN_PLAY, json!({"mission": 0}))), code::REFUSED);
    assert!(app.mission_on("phone").is_some());
    app.ask_device(&Ask::Stop { device: "phone".into() }).unwrap();
    app.poll_devices();
    assert_eq!(app.mission_on("phone"), None);
}

/// skulls.save and campaign.save over a different set or campaign: left
/// out, `replace` refuses naming the one there, which stays; false saves a
/// copy under a free name; true overwrites it, as the page's Replace.
#[test]
fn a_save_over_a_different_set_or_campaign_takes_the_pages_choice() {
    let t = Temp::new("save-replace");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "r", "name": "r"}));
    let set_name = |api: &mut Api, app: &mut App, name: &str, skull: &str| {
        call(api, app, m::SKULLS_OPEN, json!({"new": true}));
        call(api, app, m::SKULLS_SET, json!({"name": name, "skull": skull, "on": true}));
    };
    set_name(&mut api, &mut app, "Winter Storm", "iron");
    let first = call(&mut api, &mut app, m::SKULLS_SAVE, json!({"package": "r"}))["path"].as_str().unwrap().to_owned();
    set_name(&mut api, &mut app, "Winter-Storm", "low_gravity");
    let r = api.call(&mut app, m::SKULLS_SAVE, json!({"package": "r"}));
    match r {
        Err(e) => assert!(e.code == code::REFUSED && e.message.contains("Winter Storm"), "{}", e.message),
        Ok(v) => panic!("saved over Winter Storm: {v}"),
    }
    let copy = call(&mut api, &mut app, m::SKULLS_SAVE, json!({"package": "r", "replace": false}));
    assert_ne!(copy["path"].as_str(), Some(first.as_str()), "a copy beside it");
    assert_eq!(call(&mut api, &mut app, m::SKULLS_LIST, json!({}))["name"], "Winter-Storm 2");
    let kept = call(&mut api, &mut app, m::SKULLS_OPEN, json!({"package": "r", "path": first}));
    assert_eq!(kept["on"], json!(["iron"]), "Winter Storm is kept");
    set_name(&mut api, &mut app, "Winter-Storm", "low_gravity");
    let replaced = call(&mut api, &mut app, m::SKULLS_SAVE, json!({"package": "r", "replace": true}));
    assert_eq!(replaced["path"].as_str(), Some(first.as_str()));
    let now = call(&mut api, &mut app, m::SKULLS_OPEN, json!({"package": "r", "path": first}));
    assert_eq!(now["on"], json!(["low_gravity"]), "replaced, as chosen");

    let tour = |api: &mut Api, app: &mut App, name: &str| {
        call(api, app, m::CAMPAIGN_EDIT, json!({"new": true, "info": {"key": "tour", "name": name}, "add": {"game": "halo1", "map": "a10"}}));
    };
    tour(&mut api, &mut app, "Winter tour");
    call(&mut api, &mut app, m::CAMPAIGN_SAVE, json!({"package": "r"}));
    tour(&mut api, &mut app, "Summer tour");
    assert_eq!(code_of(api.call(&mut app, m::CAMPAIGN_SAVE, json!({"package": "r"}))), code::REFUSED);
    let copy = call(&mut api, &mut app, m::CAMPAIGN_SAVE, json!({"package": "r", "replace": false}));
    assert_eq!(copy["path"], "campaigns/tour_2/campaign.toml");
    tour(&mut api, &mut app, "Autumn tour");
    let replaced = call(&mut api, &mut app, m::CAMPAIGN_SAVE, json!({"package": "r", "replace": true}));
    assert_eq!(replaced["path"], "campaigns/tour/campaign.toml");
    let name_at = |api: &mut Api, app: &mut App, path: &str| {
        call(api, app, m::CAMPAIGN_OPEN, json!({"package": "r", "path": path}))["campaign"]["name"].clone()
    };
    assert_eq!(name_at(&mut api, &mut app, "campaigns/tour/campaign.toml"), "Autumn tour", "replaced, as chosen");
    assert_eq!(name_at(&mut api, &mut app, "campaigns/tour_2/campaign.toml"), "Summer tour");
}

/// campaign.edit's `undo_remove` is the page's Undo Remove: the removed
/// mission back in its place with its settings; with none removed it is
/// refused and changes nothing.
#[test]
fn campaign_edit_undoes_a_remove() {
    let t = Temp::new("campaign-undo");
    let mut app = app(&t);
    let mut api = Api::new();
    for map in ["a10", "b30", "c10"] {
        call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"add": {"game": "halo1", "map": map}}));
    }
    call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"mission": 1, "set": {"difficulty": "heroic", "coop": 2}}));
    let before = call(&mut api, &mut app, m::CAMPAIGN_STATUS, json!({}))["missions"].clone();
    let r = call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"remove": 1}));
    assert_eq!(r["missions"].as_array().unwrap().len(), 2);
    assert_eq!(r["removed"], json!({"map": "b30", "at": 1}));
    let r = call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"undo_remove": true}));
    assert_eq!(r["missions"], before, "back in its place with its settings");
    assert_eq!(r["removed"], Value::Null);
    let r = api.call(&mut app, m::CAMPAIGN_EDIT, json!({"move": {"from": 0, "to": 2}, "undo_remove": true}));
    assert_eq!(code_of(r), code::REFUSED);
    let s = call(&mut api, &mut app, m::CAMPAIGN_STATUS, json!({}));
    assert_eq!(s["missions"], before, "a refused call changes nothing");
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
    // A wave's gap and the set's rules; a round's five waves stay five.
    call(&mut api, &mut app, m::FIREFIGHT_ROUND, json!({"round": 0, "wave": 1, "gap_ticks": 900}));
    assert_eq!(code_of(api.call(&mut app, m::FIREFIGHT_ROUND, json!({"round": 0, "wave": 9, "gap_ticks": 30}))), code::REFUSED);
    let set = call(&mut api, &mut app, m::FIREFIGHT_SET, json!({"endless": true, "scale": 200}));
    assert_eq!((set["endless"].as_bool(), set["scale"].as_u64()), (Some(true), Some(200)), "{set}");
    assert_eq!(code_of(api.call(&mut app, m::FIREFIGHT_SET, json!({"scale": 900}))), code::REFUSED);
    let s = call(&mut api, &mut app, m::FIREFIGHT_STATUS, json!({}));
    assert_eq!(s["waves"]["rounds"][0]["waves"][1]["gap_ticks"], 900, "{s}");
    let checks = s["checklist"].as_array().unwrap();
    assert_eq!(checks[0]["label"], "Wave drop");
    assert_eq!(checks[0]["done"], true, "{s}");
    assert_eq!(checks[1]["done"], false, "red alone has a defend point");
    let one = api.call(&mut app, m::FIREFIGHT_SET, json!({"playtest": true}));
    assert!(format!("{one:?}").contains("one for each team"), "{one:?}");
    call(&mut api, &mut app, m::FIREFIGHT_PLACE, json!({"label": "ff_base", "position": [9, 2, 0]}));
    let s = call(&mut api, &mut app, m::FIREFIGHT_STATUS, json!({}));
    assert_eq!(s["checklist"][1]["done"], true, "the second is the other team's: {s}");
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
    // Test my waves boots the editor's own set: an unsaved edit goes too.
    call(&mut api, &mut app, m::FIREFIGHT_ROUND, json!({"round": 0, "wave": 2, "gap_ticks": 450}));
    let r = call(&mut api, &mut app, m::FIREFIGHT_SET, json!({"playtest": true}));
    let said = r["playtest"].as_str().unwrap();
    assert!(said.contains("unsaved edits") && said.contains("Test waves"), "{said}");
    let open = app.forge_variants.open.as_ref().expect("the waves are Forge's open variant");
    let booted = open.doc.waves.as_ref().expect("the document carries the set");
    assert_eq!(booted.rounds[0].waves[2].gap_ticks, 450, "the draft, not the saved set");
    assert_eq!(booted.rounds[0].waves[0].squads[0].arrival, firefight::Arrival::Pod);
    assert!(app.pairing.requests.iter().any(|r| matches!(r, crate::play::pair::Request::StartOwnForge)));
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
    // Walk phases runs the siege script over this layout, not a built-in one.
    let s = call(&mut api, &mut app, m::SIEGE_STATUS, json!({"walk": true}));
    let walk = &s["walk"];
    assert_eq!(walk["won"], true, "{walk}");
    assert_eq!(walk["stale"], false);
    assert_eq!(walk["phases"].as_array().unwrap().len() as i64, s["phases"].as_i64().unwrap() + 1, "{walk}");
    let s = call(&mut api, &mut app, m::SIEGE_STATUS, json!({}));
    let checks = s["checklist"].as_array().unwrap();
    assert_eq!(checks[0]["label"], "Sites");
    assert!(checks.iter().filter(|c| c["blocks"] == true).all(|c| c["done"] == true), "a saved layout waits on nothing: {s}");
    assert_eq!(checks.last().unwrap()["note"], "Up to date");
    let bytes = std::fs::read(t.path("data/packages/s").join(path)).unwrap();
    let doc = ::workspace::read_map_variant(&bytes).unwrap();
    assert!(!doc.ops.is_empty());
}

/// A mission has no two flag stands to plan between; what the plan is refused
/// for is the level itself, with where to open one that will do.
#[test]
fn siege_on_a_mission_says_it_is_one() {
    let t = Temp::new("siege-mission");
    let mut app = app(&t);
    let mut api = Api::new();
    let mut bytes = fixture::fixture_at_end();
    bytes[0x140..0x144].copy_from_slice(&0u32.to_le_bytes());
    open_map(&mut api, &mut app, &t, "mission.map", bytes);
    let status = call(&mut api, &mut app, m::SIEGE_STATUS, json!({}));
    let why = status["blocked"].as_str().unwrap();
    assert!(why.contains("campaign mission"), "{why}");
    let refused = api.call(&mut app, m::SIEGE_PLAN, json!({})).unwrap_err();
    assert_eq!((refused.code, refused.message.as_str()), (code::REFUSED, why));
}

/// Slayer's built-in script with the preset "Pro" added, open on the
/// Presets lens: what the `game_type.preset.*` examples act on.
pub(super) fn slayer_with_pro(app: &mut App) {
    use crate::app::game_setup::game_type::Lens;
    assert!(app.game_type_open("Slayer (built in)", None, Lens::Presets, true).unwrap());
    let text = format!("{}\npreset \"Pro\" {{\n    about \"Fifty kills.\"\n    score_limit = 50\n}}\n", app.rules.text.trim_end());
    app.rules.set_text(text);
    // Slayer has presets of its own: open the one added.
    app.game_setup.presets.selected = Some("Pro".into());
    app.presets_sync();
}

#[test]
fn content_forge_turns_the_mode_on_with_the_variant_in_front() {
    let t = Temp::new("open-forge");
    let mut app = app(&t);
    assert!(!app.forge_mode_on());
    app.dispatch(Action::OpenForge);
    assert!(app.forge_mode_on());
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Forge));
    // Again, it only brings the document forward; Leave turns the mode off.
    app.dispatch(Action::OpenForge);
    assert!(app.forge_mode_on());
    app.dispatch(Action::LeaveForge);
    assert!(!app.forge_mode_on());
}

#[test]
fn the_level_and_game_menus_list_forge_and_game_types() {
    let rows = crate::app::commands::menu_bar::entries(&App::new());
    for (id, label, place) in [("menu:forge", "Forge", "Level \u{203a} Level · "), ("menu:game-content", "Game types", "Game \u{203a} Game types · ")] {
        let row = rows.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("{id} is in the command pane"));
        assert_eq!(row.label, label);
        assert!(row.detail.starts_with(place), "{id}: {}", row.detail);
    }
}

/// Game content lists every game type, a package's `.rules` file among
/// them with its presets' names; the origin filter keeps one origin, and
/// a row opens on the lens asked for.
#[test]
fn game_content_lists_each_game_type_with_its_presets() {
    let t = Temp::new("game-content");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "rules-example", "name": "rules-example"}));
    let source = "rules \"Invented\" 1\ntype slayer\nuses slayer\n\npreset \"Short\" {\n    score_limit = 10\n}\n";
    call(&mut api, &mut app, m::RULES_OPEN, json!({"source": source}));
    // A game type made from source is named by its `rules` line: its tab,
    // and the file its first Save writes.
    assert_eq!(app.doc_title(crate::app::Doc::Rules), "Invented");
    let saved = call(&mut api, &mut app, m::GAME_TYPE_SAVE, json!({"lens": "rules", "package": "rules-example"}));
    assert_eq!(saved["lens"], "rules");
    assert!(saved["path"].as_str().unwrap().ends_with("invented.rules"), "{saved}");
    assert_eq!(app.doc_title(crate::app::Doc::Rules), "Invented");
    assert!(std::fs::read_to_string(saved["path"].as_str().unwrap()).unwrap().contains("preset \"Short\""));

    let list = call(&mut api, &mut app, m::GAME_CONTENT_LIST, json!({}));
    let rows = list["rows"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["origin"] == "built-in" && r["title"] == "Slayer"), "{list}");
    let mine = rows.iter().find(|r| r["origin"] == "package").expect("the package's game type is listed");
    assert_eq!(mine["source"], "Package rules-example");
    assert_eq!(mine["presets"], json!(["Short"]));
    assert_eq!(mine["ok"], true, "{mine}");
    assert_eq!(mine["game_type"], mine["id"]);
    assert!(mine["actions"].as_array().unwrap().contains(&json!("reveal")));
    let only = call(&mut api, &mut app, m::GAME_CONTENT_LIST, json!({"origin": "package"}));
    assert!(only["rows"].as_array().unwrap().iter().all(|r| r["origin"] == "package"));
    let found = call(&mut api, &mut app, m::GAME_CONTENT_LIST, json!({"search": "short"}));
    assert_eq!(found["rows"].as_array().unwrap().len(), 1, "a preset's name finds its game type");
    assert_eq!(code_of(api.call(&mut app, m::GAME_CONTENT_LIST, json!({"origin": "variant"}))), code::INVALID_PARAMS);

    let opened = call(&mut api, &mut app, m::GAME_CONTENT_OPEN, json!({"id": mine["id"], "lens": "presets"}));
    assert_eq!((opened["lens"].as_str(), opened["game_type"].clone()), (Some("presets"), mine["id"].clone()));
    let status = call(&mut api, &mut app, m::GAME_TYPE_STATUS, json!({}));
    assert_eq!(status["presets"], json!([{"name": "Short", "values": 1}]));
    assert!(status["lenses"][2]["save_refused"].is_string(), "an invented script has no map setup: {status}");
    assert_eq!(code_of(api.call(&mut app, m::GAME_TYPE_SAVE, json!({"lens": "map-setup"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::GAME_TYPE_LENS, json!({"lens": "variants"}))), code::INVALID_PARAMS);
}

/// Opening another game type over a changed script is UNSAVED unless
/// `discard`; the page's own route waits on Save, Discard or Cancel.
#[test]
fn game_content_never_drops_a_changed_script() {
    let t = Temp::new("game-content-unsaved");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::GAME_CONTENT_OPEN, json!({"id": "firefight"}));
    assert_eq!(app.game_type_key().as_deref(), Some("Firefight (built in)"));
    app.rules.set_text(format!("{}\n// mine\n", app.rules.text));
    let other = crate::play::mode::Mode::catalogue()
        .into_iter()
        .find(|e| e.mode != crate::play::mode::Mode::Default && e.mode != crate::play::mode::Mode::Firefight && e.mode.starter().is_some())
        .unwrap()
        .mode
        .id();
    let r = api.call(&mut app, m::GAME_CONTENT_OPEN, json!({"id": other, "action": "open"}));
    assert_eq!(code_of(r), code::UNSAVED);
    assert!(app.rules.text.ends_with("// mine\n"));
    // The page asks instead.
    app.dispatch(Action::GameSetup(SetupAction::ContentOpen { id: other.clone(), act: RowAction::Open }));
    assert!(app.rules.replacing.is_some());
    assert!(app.rules.text.ends_with("// mine\n"));
    app.rules_resolve(crate::app::rules_edit::Resolve::Cancel).unwrap();
    assert!(app.rules.text.ends_with("// mine\n"));
    call(&mut api, &mut app, m::GAME_CONTENT_OPEN, json!({"id": other, "discard": true}));
    assert!(!app.rules.text.ends_with("// mine\n"));
}

/// The form says which values the preset sets and the game type's own
/// value of each; null puts that back, which takes the line out of the
/// preset. The page offers Map setup to Firefight and Siege alone.
#[test]
fn a_preset_value_says_it_is_set_and_null_puts_back_the_game_types_own() {
    let t = Temp::new("presets-api-default");
    let mut app = app(&t);
    let mut api = Api::new();
    slayer_with_pro(&mut app);
    let setting = |form: &serde_json::Value, title: &str| -> serde_json::Value {
        form["pages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|p| p["settings"].as_array().unwrap().iter())
            .find(|s| s["title"].as_str().is_some_and(|t| t.to_lowercase().starts_with(&title.to_lowercase())))
            .cloned()
            .unwrap_or_else(|| panic!("{title} is on the form: {}", form["pages"]))
    };
    let form = call(&mut api, &mut app, m::GAME_TYPE_PRESET_OPEN, json!({"name": "Pro"}));
    let score = setting(&form, "Score to win");
    assert_eq!((score["value"].clone(), score["set"].clone()), (json!(50), json!(true)), "{score}");
    let own = score["default"].as_i64().expect("the game type has its own score to win");
    let time = setting(&form, "Time limit");
    assert_eq!(time["set"], false, "{time}");
    assert_eq!(time["value"], time["default"], "a value the preset leaves is the game type's own: {time}");

    let form = call(&mut api, &mut app, m::GAME_TYPE_PRESET_SET, json!({"settings": {"score_limit": null}}));
    let score = setting(&form, "Score to win");
    assert_eq!((score["value"].as_i64(), score["set"].clone()), (Some(own), json!(false)), "{score}");
    let pro = &app.rules.text[app.rules.text.find("preset \"Pro\"").expect("Pro is in the file")..];
    assert!(!pro.contains("score_limit"), "the line is out of the preset: {pro}");
    assert_eq!(form["values"], 0, "{form}");

    let status = call(&mut api, &mut app, m::GAME_TYPE_STATUS, json!({}));
    let offered: Vec<&str> = status["lenses"].as_array().unwrap().iter().filter(|l| l["offered"] == true).filter_map(|l| l["lens"].as_str()).collect();
    assert_eq!(offered, ["rules", "presets", "map-setup"], "every lens is a tab on every view: {status}");
    assert!(status["map_mode"].is_null(), "Slayer has no map setup of its own: {status}");
}

/// A preset through the API: made, set by a setting's name and a choice's
/// label, renamed, exported, imported back and deleted; each change is the
/// script's text, and a refused change leaves it as it was.
#[test]
fn a_preset_is_made_set_renamed_exported_imported_and_deleted() {
    let t = Temp::new("presets-api");
    let mut app = app(&t);
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut app, m::GAME_TYPE_PRESET_LIST, json!({}))), code::REFUSED, "no game type open");
    slayer_with_pro(&mut app);
    // Slayer's own presets come first, in the file's order, then Pro.
    let own: Vec<String> = rules::lang::diagnose(rules::builtin::SLAYER).presets.into_iter().map(|p| p.name).collect();
    assert!(!own.is_empty() && !own.iter().any(|n| n == "Pro"), "{own:?}");
    let names_of = |v: &serde_json::Value| -> Vec<String> {
        v["presets"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str().map(str::to_owned)).collect()
    };
    let with = |more: &[&str]| -> Vec<String> { own.iter().cloned().chain(more.iter().map(|s| s.to_string())).collect() };
    let list = call(&mut api, &mut app, m::GAME_TYPE_PRESET_LIST, json!({}));
    assert_eq!(names_of(&list), with(&["Pro"]), "{list}");
    assert_eq!(list["presets"].as_array().unwrap().last(), Some(&json!({"name": "Pro", "values": 1, "about": "Fifty kills."})), "{list}");
    assert_eq!(list["selected"], "Pro");

    let form = call(&mut api, &mut app, m::GAME_TYPE_PRESET_SET, json!({"name": "Pro", "settings": {"score_limit": 30}}));
    let tail = |t: &str| t[t.find("preset \"").unwrap_or(0)..].to_owned();
    assert!(app.rules.text.contains("score_limit = 30"), "{}\n{form}", tail(&app.rules.text));
    let score = form["pages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|p| p["settings"].as_array().unwrap().iter())
        .find(|s| s["title"].as_str().is_some_and(|t| t == "Score to win"))
        .cloned()
        .expect("the score to win is on the form");
    assert_eq!(score["value"], 30);
    let before = app.rules.text.clone();
    let r = api.call(&mut app, m::GAME_TYPE_PRESET_SET, json!({"settings": {"score_limit": 35, "no such setting": 1}}));
    assert_eq!(code_of(r), code::INVALID_PARAMS);
    assert_eq!(app.rules.text, before, "every change or none");

    let made = call(&mut api, &mut app, m::GAME_TYPE_PRESET_NEW, json!({"name": "Quick"}));
    assert_eq!(made["selected"], "Quick");
    let renamed = call(&mut api, &mut app, m::GAME_TYPE_PRESET_RENAME, json!({"name": "Quick", "to": "Quicker"}));
    assert_eq!(names_of(&renamed), with(&["Pro", "Quicker"]));
    assert_eq!(code_of(api.call(&mut app, m::GAME_TYPE_PRESET_RENAME, json!({"name": "Quicker", "to": "pro"}))), code::REFUSED);

    let file = t.path("out/Pro.h2variant");
    call(&mut api, &mut app, m::GAME_TYPE_PRESET_EXPORT, json!({"name": "Pro", "path": file.display().to_string()}));
    let bundle = variants::portable::read(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(bundle.name, "Pro");
    let deleted = call(&mut api, &mut app, m::GAME_TYPE_PRESET_DELETE, json!({"name": "Pro"}));
    assert_eq!(names_of(&deleted), with(&["Quicker"]));
    let imported = call(&mut api, &mut app, m::GAME_TYPE_PRESET_IMPORT, json!({"path": file.display().to_string()}));
    assert_eq!(imported["said"], "imported Pro", "{imported}");
    assert!(app.rules.text.contains("score_limit = 30"), "the values came back: {}", app.rules.text);
    assert!(rules::lang::diagnose(&app.rules.text).ir.is_some(), "the file still builds");
    assert_eq!(app.game_setup.game_type.lens.word(), "presets");
}

/// Undo in the Edit menu takes the Presets lens's step while it is in
/// front: the script's text before the change.
#[test]
fn undo_in_the_edit_menu_takes_the_presets_lens_step() {
    let t = Temp::new("presets-undo");
    let mut app = app(&t);
    let mut api = Api::new();
    slayer_with_pro(&mut app);
    let before = app.rules.text.clone();
    call(&mut api, &mut app, m::GAME_TYPE_PRESET_SET, json!({"about": "Shorter."}));
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Rules));
    let v = call(&mut api, &mut app, m::DOC_UNDO, json!({}));
    assert_eq!(v["done"], true, "{v}");
    assert_eq!(app.rules.text, before);
    call(&mut api, &mut app, m::DOC_REDO, json!({}));
    assert!(app.rules.text.contains("about \"Shorter.\""));
}

/// Closing the game type page with a changed preset asks once, about its
/// file: Discard puts the text back and drops the numbers being typed.
#[test]
fn closing_the_game_type_asks_about_its_file_once() {
    use crate::app::pending_edits::{Draft, Item, PendingEdit};
    use crate::app::{Answer, Doc};
    let t = Temp::new("game-type-close");
    let mut app = app(&t);
    let mut api = Api::new();
    slayer_with_pro(&mut app);
    app.sync_tabs();
    call(&mut api, &mut app, m::GAME_TYPE_PRESET_SET, json!({"about": "Changed."}));
    app.dispatch(Action::CloseDoc(Doc::Rules));
    let held = app.pending_list().map(|l| l.edits.clone()).unwrap_or_default();
    assert_eq!(held.len(), 1, "{held:?}");
    assert!(matches!(&held[0], PendingEdit::Draft(Draft { item: Item::Rules { .. }, .. })), "{held:?}");
    app.resolve(Answer::Discard);
    assert!(!app.tabs().iter().any(|t| t.doc == Doc::Rules));
    assert!(!app.rules.dirty());
}

#[test]
fn patch_one_rules_line_then_run_the_capture_scenario() {
    let t = Temp::new("award");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::RULES_OPEN, json!({"starter":"Capture the Flag"}));
    let before = app.rules.text.clone();
    let patch = json!({"line":239,"was":"score(p, flag_points)","source":"score(p, 2)"});
    call(&mut api, &mut app, m::RULES_SET, patch.clone());
    assert_eq!(app.rules.text, before.replacen("score(p, flag_points)", "score(p, 2)", 1));
    assert_eq!(code_of(api.call(&mut app, m::RULES_SET, patch)), code::REFUSED);
    call(&mut api, &mut app, m::RULES_SCENARIOS_RUN, json!({}));
    assert!(app.rules.score_fix("ctf_capture").is_some());
    assert_eq!(app.rules.ask_pane, Some("scenarios"));
}

#[test]
fn game_content_objects_do_not_invent_tags_without_a_map() {
    let t = Temp::new("game-objects");
    let mut app = app(&t);
    let mut api = Api::new();
    let rows = call(&mut api, &mut app, m::GAME_CONTENT_LIST, json!({"objects":true}));
    assert_eq!(rows["objects"], json!([]));
    call(&mut api, &mut app, m::GAME_CONTENT_OPEN, json!({"objects":true}));
    assert_eq!(app.game_setup.objects.show, Some(true));
    let bad = api.call(&mut app, m::GAME_CONTENT_OPEN, json!({"object":"missing","angle":32}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
    assert_eq!(app.game_setup.objects.id, None);
}
