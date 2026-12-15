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
        // A variant to edit, and for the playlist route a playlist file.
        m::VARIANTS_SET | m::VARIANTS_SAVE | m::VARIANTS_USE | m::GAME_TYPE_SAVE => {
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
fn the_content_menu_lists_forge_and_game_content() {
    let rows = crate::app::commands::menu_bar::entries(&App::new());
    for (id, label, place) in [("menu:forge", "Forge", "Content › Scenario · "), ("menu:game-content", "Game content", "Content › Game content · ")] {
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

/// The open variant's name, as the page holds it.
fn open_name(app: &mut App) -> Option<String> {
    app.variants_editor().current().map(|v| v.name())
}

/// Game content lists a custom script, a scriptless variant and the
/// playlist entry a variant was copied into, and the game type page saves
/// each lens to its own place: the script's save leaves the variants, the
/// variant's save leaves the script file and the playlist file.
#[test]
fn game_content_lists_a_scriptless_variant_a_custom_script_and_a_copied_entry() {
    let t = Temp::new("game-content");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "rules-example", "name": "rules-example"}));
    call(&mut api, &mut app, m::RULES_OPEN, json!({"source": "rules \"Invented\" 1\ntype slayer\nuses slayer\n"}));
    let saved = call(&mut api, &mut app, m::GAME_TYPE_SAVE, json!({"lens": "script", "package": "rules-example"}));
    assert_eq!(saved["lens"], "script");
    let script_file = PathBuf::from(saved["path"].as_str().unwrap());
    let script_before = std::fs::read_to_string(&script_file).unwrap();

    call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    call(&mut api, &mut app, m::VARIANTS_SET, json!({"name": "Copied"}));
    let variant = call(&mut api, &mut app, m::GAME_TYPE_SAVE, json!({"lens": "variants"}));
    assert_eq!(variant["lens"], "variants");
    assert!(variant["path"].as_str().unwrap().ends_with("Copied.h2variant"), "{variant}");
    assert_eq!(std::fs::read_to_string(&script_file).unwrap(), script_before, "the variant's save wrote the script");

    let playlist = t.path("multiplayer_hopper.dat");
    let playlist_before = std::fs::read(&playlist).unwrap();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": playlist.display().to_string()}));
    let entries = call(&mut api, &mut app, m::VARIANTS_TARGET, json!({}));
    let first = entries["entries"][0].clone();
    call(&mut api, &mut app, m::VARIANTS_USE, json!({"playlist": first["playlist"], "entry": first["entry"]}));
    assert_eq!(std::fs::read(&playlist).unwrap(), playlist_before, "giving an entry the variant wrote the playlist file");

    let list = call(&mut api, &mut app, m::GAME_CONTENT_LIST, json!({}));
    let rows = list["rows"].as_array().unwrap();
    let copied = rows.iter().find(|r| r["kind"] == "variant" && r["title"] == "Copied").expect("the saved variant is listed");
    assert!(copied["settings"].as_str().unwrap().contains("no script"), "{copied}");
    assert_eq!(copied["usage"], "in 1 playlist entry");
    assert!(copied["actions"].as_array().unwrap().contains(&json!("edit-variants")));
    let script = rows
        .iter()
        .find(|r| r["kind"] == "script" && r["source"] == "Package rules-example")
        .expect("the package's script is listed");
    assert_eq!(script["ok"], true, "{script}");
    assert_eq!(script["game_type"], script["id"]);
    let only_variants = call(&mut api, &mut app, m::GAME_CONTENT_LIST, json!({"kind": "variant", "search": "copied"}));
    assert!(only_variants["rows"].as_array().unwrap().iter().all(|r| r["kind"] == "variant"));
    assert_eq!(code_of(api.call(&mut app, m::GAME_CONTENT_LIST, json!({"kind": "clip"}))), code::INVALID_PARAMS);

    // The script's own game type opens on its Variants lens with no question.
    let opened = call(&mut api, &mut app, m::GAME_CONTENT_OPEN, json!({"id": script["id"], "action": "edit-variants"}));
    assert_eq!(opened["lens"], "variants");
    assert_eq!(opened["game_type"], script["id"]);
    let status = call(&mut api, &mut app, m::GAME_TYPE_STATUS, json!({}));
    assert_eq!(status["key"], script["id"]);
    assert!(status["lenses"][2]["save_refused"].is_string(), "an invented script has no map setup: {status}");
    assert_eq!(code_of(api.call(&mut app, m::GAME_TYPE_SAVE, json!({"lens": "map-setup"}))), code::REFUSED);
}

/// Opening another game type over a changed script, or a saved variant
/// over a changed one, is UNSAVED unless `discard`; the page's own route
/// waits on Save, Discard or Cancel instead.
#[test]
fn game_content_never_drops_a_changed_script_or_variant() {
    let t = Temp::new("game-content-unsaved");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::GAME_CONTENT_OPEN, json!({"id": "firefight", "action": "edit-script"}));
    assert_eq!(app.game_type_key().as_deref(), Some("Firefight (built in)"));
    app.rules.set_text(format!("{}\n// mine\n", app.rules.text));
    let other = crate::play::mode::Mode::catalogue()
        .into_iter()
        .find(|e| e.mode != crate::play::mode::Mode::Default && e.mode != crate::play::mode::Mode::Firefight && e.mode.starter().is_some())
        .unwrap()
        .mode
        .id();
    let r = api.call(&mut app, m::GAME_CONTENT_OPEN, json!({"id": other, "action": "edit-script"}));
    assert_eq!(code_of(r), code::UNSAVED);
    assert!(app.rules.text.ends_with("// mine\n"));
    // The page asks instead.
    app.dispatch(Action::GameSetup(SetupAction::ContentOpen { id: other.clone(), act: RowAction::EditScript }));
    assert!(app.rules.replacing.is_some());
    assert!(app.rules.text.ends_with("// mine\n"));
    app.rules_resolve(crate::app::rules_edit::Resolve::Cancel).unwrap();
    assert!(app.rules.text.ends_with("// mine\n"));
    call(&mut api, &mut app, m::GAME_CONTENT_OPEN, json!({"id": other, "action": "edit-script", "discard": true}));
    assert!(!app.rules.text.ends_with("// mine\n"));
}

/// Save never overwrites a different variant saved under the same file
/// name (`A:B` and `A?B` both give `A_B.h2variant`): it saves a copy under
/// a free name, and only `replace` overwrites.
#[test]
fn a_variant_save_keeps_a_different_variant_under_the_same_file_name() {
    let t = Temp::new("variant-names");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    call(&mut api, &mut app, m::VARIANTS_SET, json!({"name": "A:B"}));
    let first = call(&mut api, &mut app, m::VARIANTS_SAVE, json!({}));
    let taken = PathBuf::from(first["path"].as_str().unwrap());
    assert!(taken.ends_with("A_B.h2variant"), "{first}");
    let kept = std::fs::read_to_string(&taken).unwrap();
    // Saving the same variant again writes its own file.
    let again = call(&mut api, &mut app, m::VARIANTS_SAVE, json!({}));
    assert_eq!(again["path"], first["path"]);

    call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    call(&mut api, &mut app, m::VARIANTS_SET, json!({"name": "A?B"}));
    let list = call(&mut api, &mut app, m::VARIANTS_LIST, json!({}));
    assert_eq!(list["destination"]["taken"], true, "{}", list["destination"]);
    let copy = call(&mut api, &mut app, m::VARIANTS_SAVE, json!({}));
    assert_ne!(copy["path"], first["path"]);
    assert_eq!(copy["name"], "A?B 2");
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), kept, "Save overwrote a different variant");

    call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    call(&mut api, &mut app, m::VARIANTS_SET, json!({"name": "A*B"}));
    let replaced = call(&mut api, &mut app, m::VARIANTS_SAVE, json!({"replace": true}));
    assert_eq!(replaced["path"], first["path"]);
    assert!(std::fs::read_to_string(&taken).unwrap().contains("A*B"));
}

/// New, a file, a built-in and Close never drop a changed variant: the
/// API refuses without `discard`, and the page's controls wait on Save,
/// Discard or Cancel, keeping the draft when the save fails.
#[test]
fn a_changed_variant_is_never_replaced_or_closed_without_a_choice() {
    use crate::app::game_setup::game_variants::{Resolve, VariantsEdit};
    let t = Temp::new("variant-draft");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    call(&mut api, &mut app, m::VARIANTS_SET, json!({"name": "Draft"}));
    for params in [json!({"new": "oddball"}), json!({"close": true}), json!({"builtin": 0})] {
        assert_eq!(code_of(api.call(&mut app, m::VARIANTS_OPEN, params.clone())), code::UNSAVED, "{params}");
        assert_eq!(open_name(&mut app).as_deref(), Some("Draft"), "{params}");
    }
    let edit = |app: &mut App, e: VariantsEdit| app.dispatch(Action::GameSetup(SetupAction::Variants(e)));
    edit(&mut app, VariantsEdit::Close);
    assert!(app.game_setup.variants.pending.is_some());
    assert_eq!(open_name(&mut app).as_deref(), Some("Draft"));
    edit(&mut app, VariantsEdit::Resolve(Resolve::Cancel));
    assert!(app.game_setup.variants.pending.is_none());
    assert!(app.game_setup.variants.dirty());
    // A save that fails (the folder cannot be made) keeps the draft and
    // the question.
    let dir = app.data_root().join("game-variants");
    let aside = dir.with_extension("aside");
    if dir.exists() {
        std::fs::rename(&dir, &aside).unwrap();
    }
    std::fs::write(&dir, "not a folder").unwrap();
    edit(&mut app, VariantsEdit::New(variants::GameType::Oddball));
    edit(&mut app, VariantsEdit::Resolve(Resolve::Save));
    assert!(app.game_setup.variants.pending.is_some());
    assert!(app.game_setup.variants.dirty());
    assert_eq!(open_name(&mut app).as_deref(), Some("Draft"));
    std::fs::remove_file(&dir).unwrap();
    if aside.exists() {
        std::fs::rename(&aside, &dir).unwrap();
    }
    edit(&mut app, VariantsEdit::Resolve(Resolve::Save));
    assert!(dir.join("Draft.h2variant").exists());
    assert_eq!(app.variants_editor().current().map(|v| v.game_type()), Some(variants::GameType::Oddball));
    // Discard, by the API.
    call(&mut api, &mut app, m::VARIANTS_SET, json!({"name": "Second"}));
    let closed = call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"close": true, "discard": true}));
    assert!(closed["open"].is_null(), "{closed}");
}

#[test]
fn undo_in_the_edit_menu_takes_the_variant_pages_step_while_it_is_in_front() {
    let t = Temp::new("variants-undo");
    let mut app = app(&t);
    let mut api = Api::new();
    let open = call(&mut api, &mut app, m::VARIANTS_OPEN, json!({"new": "slayer"}));
    let name = open["open"]["name"].clone();
    call(&mut api, &mut app, m::VARIANTS_SET, json!({"name": "Renamed"}));
    assert_eq!(app.front_doc(), Some(crate::app::Doc::GameVariants));
    assert!(app.edit_menu_text(true).starts_with("Undo in "), "{}", app.edit_menu_text(true));
    // The same step as the page's own Undo and Redo.
    let v = call(&mut api, &mut app, m::DOC_UNDO, json!({}));
    assert_eq!(v["done"], true, "{v}");
    assert_eq!(call(&mut api, &mut app, m::VARIANTS_LIST, json!({}))["open"]["name"], name);
    call(&mut api, &mut app, m::DOC_REDO, json!({}));
    assert_eq!(call(&mut api, &mut app, m::VARIANTS_LIST, json!({}))["open"]["name"], "Renamed");
}

/// Closing the game type page asks only about the drafts the close takes
/// away: the variant is left alone while its own tab is open (and closing
/// that tab leaves it to the game type page); with both to ask about, the
/// script and the variant are a row each, named, saved on their own, and
/// Discard puts back only the rows listed.
#[test]
fn closing_the_game_type_asks_only_about_the_drafts_it_drops() {
    use crate::app::game_setup::game_variants::VariantsEdit;
    use crate::app::pending_edits::{Draft, Item, PendingEdit};
    use crate::app::{Answer, Doc};
    let t = Temp::new("game-type-close");
    let mut app = app(&t);
    let edit = |app: &mut App, e: VariantsEdit| app.dispatch(Action::GameSetup(SetupAction::Variants(e)));
    edit(&mut app, VariantsEdit::New(variants::GameType::Slayer));
    edit(&mut app, VariantsEdit::Name("Draft".into()));
    assert!(app.game_setup.variants.dirty());
    app.open_page("game-variants").unwrap();
    app.rules.open_starter("slayer").unwrap();
    app.rules.text.push_str(" changed");
    app.sync_tabs();
    let open = |app: &App, doc: Doc| app.tabs().iter().any(|t| t.doc == doc);
    assert!(open(&app, Doc::Rules) && open(&app, Doc::GameVariants));
    let rows = |app: &App| app.pending_list().map(|l| l.edits.clone()).unwrap_or_default();
    let is_rules = |e: &PendingEdit| matches!(e, PendingEdit::Draft(Draft { item: Item::Rules { .. }, .. }));
    let is_variant = |e: &PendingEdit| matches!(e, PendingEdit::Draft(Draft { item: Item::GameVariant { .. }, .. }));

    // The variant's own tab is open: the close asks about the script alone.
    app.dispatch(Action::CloseDoc(Doc::Rules));
    let held = rows(&app);
    assert_eq!(held.len(), 1, "{held:?}");
    assert!(is_rules(&held[0]), "{held:?}");
    app.resolve(Answer::Discard);
    assert!(!open(&app, Doc::Rules));
    assert!(!app.rules.dirty(), "Discard put the script back");
    assert!(app.game_setup.variants.dirty(), "the variant its own tab holds is kept");
    assert_eq!(open_name(&mut app).as_deref(), Some("Draft"));

    // The game type page open again: closing the variant's tab leaves the
    // variant to it, with nothing to ask.
    app.rules.open_starter("slayer").unwrap();
    app.rules.text.push_str(" changed");
    app.sync_tabs();
    app.dispatch(Action::CloseDoc(Doc::GameVariants));
    assert!(app.pending_list().is_none(), "{:?}", rows(&app));
    assert!(!open(&app, Doc::GameVariants) && app.game_setup.variants.dirty());

    // Now the close takes both: a named row each, each with its own Save.
    app.dispatch(Action::CloseDoc(Doc::Rules));
    let held = rows(&app);
    assert_eq!(held.len(), 2, "{held:?}");
    let script = held.iter().find(|e| is_rules(e)).cloned().expect("the script's row");
    let variant = held.iter().find(|e| is_variant(e)).cloned().expect("the variant's row");
    assert!(script.saves_here() && variant.saves_here());
    assert!(script.label(&app).starts_with("Rules script · "), "{}", script.label(&app));
    assert_eq!(variant.label(&app), "Game variant · Draft");

    // The variant's Save writes the variant alone; the script still waits.
    app.save_pending_row(&variant);
    assert!(!app.game_setup.variants.dirty(), "the variant saved");
    assert_eq!(rows(&app), [script.clone()]);
    assert!(app.rules.dirty() && open(&app, Doc::Rules));
    app.resolve(Answer::Discard);
    assert!(!open(&app, Doc::Rules) && !app.rules.dirty());
}
