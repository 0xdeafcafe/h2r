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
        // A variant to edit, and for the playlist route a playlist file.
        m::VARIANTS_SET | m::VARIANTS_SAVE | m::VARIANTS_USE => {
            call(api, app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
            if name == m::VARIANTS_USE {
                call(api, app, m::DOC_OPEN, json!({"playlists": t.path("multiplayer_hopper.dat").display().to_string()}));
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
    assert_eq!(checks[1]["done"], true, "a red defend point for the red home");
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

/// The first setting of the open variant's pages: its id, title and value.
fn first_setting(open: &Value) -> (u64, String, i64) {
    let s = open["open"]["pages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|p| p["settings"].as_array().unwrap().iter())
        .next()
        .expect("a page with a setting");
    (s["id"].as_u64().unwrap(), s["title"].as_str().unwrap().to_owned(), s["value"].as_i64().unwrap())
}

#[test]
fn a_game_variant_is_made_edited_saved_opened_again_and_given_to_a_playlist_entry() {
    let t = Temp::new("variants");
    let mut app = app(&t);
    let mut api = Api::new();
    let list = call(&mut api, &mut app, m::VARIANTS_LIST, json!({}));
    assert!(list["open"].is_null());
    assert!(list["types"].as_array().unwrap().iter().any(|t| t["key"] == "slayer"), "{list}");
    // With nothing open, an edit and a save are refused, and a bad type is invalid.
    assert_eq!(code_of(api.call(&mut app, m::VARIANTS_SET, json!({"name": "x"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::VARIANTS_SAVE, json!({}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::VARIANTS_OPEN, json!({"new": "golf"}))), code::INVALID_PARAMS);
    assert_eq!(code_of(api.call(&mut app, m::VARIANTS_OPEN, json!({}))), code::INVALID_PARAMS);

    let open = call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    // A new Slayer runs the built-in slayer rules script: its record is a
    // script variant (`variants::panel::VariantEditor::new_variant`).
    assert_eq!(open["open"]["type"], "script");
    assert_eq!(open["open"]["dirty"], false, "a new variant nobody has changed has no edits");
    assert!(open["open"]["script"]["label"].as_str().unwrap().ends_with("rules script"), "{open}");
    assert!(open.get("builtins").is_none() && open.get("types").is_none(), "variants.open answers the variant, not the page's lists");
    let (id, title, value) = first_setting(&open);

    // Every change or none: a setting that is not there changes nothing.
    let bad = api.call(&mut app, m::VARIANTS_SET, json!({"name": "Half", "settings": {id.to_string(): value, "no such setting": 1}}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
    let now = call(&mut api, &mut app, m::VARIANTS_LIST, json!({}));
    assert_eq!(now["open"]["name"], open["open"]["name"]);

    // The first value the setting takes is set, by its title.
    let mut set = None;
    for candidate in [value + 1, value - 1, 0, 1, 2, 5] {
        if candidate == value {
            continue;
        }
        let r = api.call(&mut app, m::VARIANTS_SET, json!({"name": "My slayer", "settings": {title.clone(): candidate}}));
        if let Ok(v) = r {
            set = Some((candidate, v));
            break;
        }
    }
    let (candidate, after) = set.expect("one value is taken");
    assert_eq!(after["open"]["name"], "My slayer");
    assert_eq!(after["open"]["dirty"], true);
    assert_eq!(first_setting(&after).2, candidate);

    let saved = call(&mut api, &mut app, m::VARIANTS_SAVE, json!({}));
    let path = std::path::PathBuf::from(saved["path"].as_str().unwrap());
    assert_eq!(path, t.path("data").join("game-variants").join("My slayer.h2variant"));
    assert!(path.is_file());
    let listed = call(&mut api, &mut app, m::VARIANTS_LIST, json!({}));
    assert_eq!(listed["open"]["dirty"], false);
    assert_eq!(listed["files"][0]["name"], "My slayer");

    // Closed, and opened again from the file: the same record.
    call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"close": true}));
    let back = call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"file": path.display().to_string()}));
    assert_eq!(back["open"]["name"], "My slayer");
    assert_eq!(first_setting(&back).2, candidate);

    // A playlist entry takes the record; nothing says which when none is named.
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": t.path("multiplayer_hopper.dat").display().to_string()}));
    let used = call(&mut api, &mut app, m::VARIANTS_USE, json!({"playlist": 0, "entry": 0}));
    assert_eq!(used["used"], "playlist 0 entry 0");
    assert_eq!(code_of(api.call(&mut app, m::VARIANTS_USE, json!({}))), code::INVALID_PARAMS);
}

#[test]
fn the_game_variants_dialogs_and_the_entry_pick_are_methods_too() {
    let t = Temp::new("variants-pickers");
    let mut app = app(&t);
    let mut api = Api::new();
    // The built-in dialog opens and closes.
    let up = call(&mut api, &mut app, m::VARIANTS_PICKER, json!({"which": "builtin", "open": true}));
    assert_eq!((up["builtin"].as_bool(), up["entry"].as_bool()), (Some(true), Some(false)));
    let down = call(&mut api, &mut app, m::VARIANTS_PICKER, json!({"which": "builtin", "open": false}));
    assert_eq!(down["builtin"], false);
    // The entry dialog needs a playlist file; with none the dialog is refused and nothing is picked.
    assert_eq!(code_of(api.call(&mut app, m::VARIANTS_PICKER, json!({"which": "entry", "open": true}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::VARIANTS_TARGET, json!({"playlist": 0, "entry": 0}))), code::REFUSED);
    assert!(call(&mut api, &mut app, m::VARIANTS_TARGET, json!({}))["entries"].as_array().unwrap().is_empty());

    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": t.path("multiplayer_hopper.dat").display().to_string()}));
    let entries = call(&mut api, &mut app, m::VARIANTS_TARGET, json!({}));
    let first = entries["entries"][0].clone();
    let (playlist, entry) = (first["playlist"].as_u64().unwrap(), first["entry"].as_u64().unwrap());
    let up = call(&mut api, &mut app, m::VARIANTS_PICKER, json!({"which": "entry", "open": true}));
    assert_eq!(up["entry"], true);
    // The pick is the page's, and variants.use with no numbers gives the variant there.
    let picked = call(&mut api, &mut app, m::VARIANTS_TARGET, json!({"playlist": playlist, "entry": entry}));
    assert_eq!(picked["target"]["playlist"], playlist);
    call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    let used = call(&mut api, &mut app, m::VARIANTS_USE, json!({}));
    assert_eq!(used["used"], format!("playlist {playlist} entry {entry}"));
    let cleared = call(&mut api, &mut app, m::VARIANTS_TARGET, json!({"clear": true}));
    assert!(cleared["target"].is_null());
    assert_eq!(code_of(api.call(&mut app, m::VARIANTS_USE, json!({}))), code::INVALID_PARAMS);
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
fn the_content_menu_lists_forge_and_game_variants() {
    let rows = crate::app::commands::menu_bar::entries(&App::new());
    for (id, label, place) in [("menu:forge", "Forge", "Content › Scenario · "), ("menu:game-variants", "Game variants and rules", "Content › Game content · ")] {
        let row = rows.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("{id} is in the command bar"));
        assert_eq!(row.label, label);
        assert!(row.detail.starts_with(place), "{id}: {}", row.detail);
    }
}

#[test]
fn variants_open_brief_leaves_out_help_and_choices() {
    let t = Temp::new("variants-brief");
    let mut app = app(&t);
    let mut api = Api::new();
    let brief = call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer", "brief": true}));
    assert_eq!(brief["open"]["type"], "script");
    let setting = &brief["open"]["pages"][0]["settings"][0];
    assert!(setting["id"].is_number() && setting["title"].is_string(), "{setting}");
    assert!(setting.get("help").is_none() && setting.get("choices").is_none(), "{setting}");
    let full = call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    assert!(full["open"]["pages"][0]["settings"][0].get("choices").is_some());
    assert!(brief.to_string().len() < full.to_string().len());
}
