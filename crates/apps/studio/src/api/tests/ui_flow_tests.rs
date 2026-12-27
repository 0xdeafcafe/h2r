//! `flow.*` (docs/apps/studio/design/menu-flow.md) over a temporary checkout.

use super::*;

const FROM: &str = "forge.menu";

/// Where the button `button` of `from` goes.
fn to(api: &mut Api, app: &mut App, from: &str, button: &str) -> Value {
    let all = call(api, app, m::FLOW_GRAPH, json!({}));
    let link = all["links"].as_array().unwrap().iter().find(|l| l["from"] == from && l["button"] == button).cloned();
    link.unwrap()["to"].clone()
}

fn ready(tag: &str) -> (Temp, App, Api, PathBuf) {
    let t = Temp::new(tag);
    let mut app = app(&t);
    let checkout = ui_edit_checkout(&mut app, &t);
    (t, app, Api::new(), checkout)
}

#[test]
fn flow_graph_has_every_screen_and_says_how_each_link_is_known() {
    let (_t, mut app, mut api, _) = ready("flow-graph");
    let all = call(&mut api, &mut app, m::FLOW_GRAPH, json!({}));
    let links = all["links"].as_array().unwrap();
    assert_eq!(all["share"]["links"], links.len());
    assert!(links.iter().all(|l| l["how"].is_string() && (l["goes"] != "screen" || l["to"].is_string())));
    let menu = call(&mut api, &mut app, m::FLOW_GRAPH, json!({"area": "menu"}));
    assert!(menu["screens"].as_array().unwrap().iter().any(|s| s["id"] == "game:6"));
    assert!(menu["links"].as_array().unwrap().len() < links.len());
    assert_eq!(code_of(api.call(&mut app, m::FLOW_GRAPH, json!({"area": "nowhere"}))), code::INVALID_PARAMS);
}

#[test]
fn flow_path_and_check_answer_by_name() {
    let (_t, mut app, mut api, _) = ready("flow-path");
    let v = call(&mut api, &mut app, m::FLOW_PATH, json!({"from": "game:6", "to": "game:12", "most": 3}));
    let ways = v["ways"].as_array().unwrap();
    assert!(!ways.is_empty() && ways.len() <= 3);
    assert_eq!(ways[0][0]["from"], "game:6");
    assert_eq!(code_of(api.call(&mut app, m::FLOW_PATH, json!({"from": "game:6", "to": "no.such"}))), code::INVALID_PARAMS);
    let v = call(&mut api, &mut app, m::FLOW_CHECK, json!({}));
    let of = |what: &str| v["findings"].as_array().unwrap().iter().filter(|f| f["what"] == what).count();
    for what in ["missing", "unreached", "no-way-back", "unread"] {
        assert_eq!(v["counts"][what], of(what), "{what}");
    }
}

#[test]
fn flow_link_sends_a_button_elsewhere_with_undo_and_saves_it_in_the_file() {
    let (_t, mut app, mut api, checkout) = ready("flow-link");
    let v = call(&mut api, &mut app, m::FLOW_LINK, json!({"from": FROM, "button": "waves", "to": "forge.settings"}));
    assert_eq!((v["was"].as_str(), v["link"]["to"].as_str()), (Some("forge.waves"), Some("forge.settings")));
    assert_eq!(v["unsaved"], json!([FROM]));
    assert_eq!(to(&mut api, &mut app, FROM, "waves"), "forge.settings");
    call(&mut api, &mut app, m::UI_UNDO, json!({}));
    assert_eq!(to(&mut api, &mut app, FROM, "waves"), "forge.waves");
    call(&mut api, &mut app, m::UI_REDO, json!({}));
    call(&mut api, &mut app, m::UI_SAVE, json!({}));
    let file = std::fs::read_to_string(checkout.join(format!("content/ui/screens/{FROM}.yaml"))).unwrap();
    assert!(file.contains("waves: { text: \"Waves...\", open: forge.settings }"), "{file}");
}

/// A button of ours on a screen of the game, and one branch of it: the file
/// is `links.yaml`, whichever screen is shown.
#[test]
fn flow_link_sends_a_branch_of_a_button_on_a_screen_of_the_game() {
    let (_t, mut app, mut api, checkout) = ready("flow-branch");
    let v = call(&mut api, &mut app, m::FLOW_LINK, json!({"from": "game:186", "button": "coop:guest", "to": "coop"}));
    assert_eq!((v["was"].as_str(), v["link"]["to"].as_str()), (Some("coop.join"), Some("coop")));
    assert_eq!(v["link"]["at"], "content/ui/links.yaml");
    assert_eq!(v["unsaved"], json!(["links"]));
    assert_eq!(to(&mut api, &mut app, "game:186", "coop"), "coop", "the other branch stays");
    call(&mut api, &mut app, m::UI_UNDO, json!({}));
    assert_eq!(to(&mut api, &mut app, "game:186", "coop:guest"), "coop.join");
    call(&mut api, &mut app, m::UI_REDO, json!({}));
    let saved = call(&mut api, &mut app, m::UI_SAVE, json!({}));
    assert_eq!(saved["written"].as_array().unwrap().len(), 1);
    let file = std::fs::read_to_string(checkout.join("content/ui/links.yaml")).unwrap();
    assert!(file.starts_with('#') && file.contains("      guest: coop\n"), "{file}");
    assert!(app.ui_screens.edit.dirty_screens().is_empty());
}

/// A button of the game's own: a line of the package edits go to, and no
/// file of ours. Sent back, the package has none left.
#[test]
fn flow_link_sends_a_button_of_the_game_through_a_package() {
    let (_t, mut app, mut api, checkout) = ready("flow-game");
    let split = |to: &str| json!({"from": "game:6", "button": "row.2", "to": to});
    let folder = app.data_root().join(::workspace::PACKAGES_DIR).join(app.patch_package(None));
    to(&mut api, &mut app, "game:6", "row.2");
    assert!(!folder.exists(), "a look at the map makes no package");
    let v = call(&mut api, &mut app, m::FLOW_LINK, split("video"));
    assert_eq!((v["was"].as_str(), v["link"]["to"].as_str(), v["link"]["was"].as_str()), (Some("game:30"), Some("video"), Some("game:30")));
    assert_eq!(v["unsaved"], json!(["game-links"]));
    call(&mut api, &mut app, m::UI_UNDO, json!({}));
    assert_eq!(to(&mut api, &mut app, "game:6", "row.2"), "game:30");
    call(&mut api, &mut app, m::UI_REDO, json!({}));

    let saved = call(&mut api, &mut app, m::UI_SAVE, json!({}));
    let file = folder.join("links.yaml");
    assert_eq!(saved["written"], json!([file.display().to_string()]));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"game:6\":\n  row.2: { text: \"Split screen\", open: video }\n"), "{text}");
    let manifest = std::fs::read_to_string(folder.join("package.toml")).unwrap();
    assert!(manifest.contains("kind = \"links\""), "{manifest}");
    assert!(!checkout.join("content/ui/links.yaml").exists(), "ours are left");
    assert!(app.ui_screens.edit.dirty_screens().is_empty());

    call(&mut api, &mut app, m::FLOW_LINK, split("game:30"));
    call(&mut api, &mut app, m::UI_SAVE, json!({}));
    assert!(!file.exists());
    assert!(!std::fs::read_to_string(folder.join("package.toml")).unwrap().contains("links"));
    assert_eq!(to(&mut api, &mut app, "game:6", "row.2"), "game:30");
}

/// `flow.open` asks the game that runs, and says what stops it.
#[test]
fn flow_open_asks_the_game_for_a_screen() {
    let (_t, mut app, mut api, _) = ready("flow-open");
    assert_eq!(call(&mut api, &mut app, m::FLOW_OPEN, json!({}))["state"], "none");
    assert_eq!(code_of(api.call(&mut app, m::FLOW_OPEN, json!({"screen": "video"}))), code::REFUSED, "no game");
    app.pairing.published = Some(json!({"state": "connected", "phase": "menu"}));
    assert_eq!(call(&mut api, &mut app, m::FLOW_OPEN, json!({"screen": "video"})), json!({"screen": "video", "state": "asked", "why": null}));
    app.flow_opened(Ok(()));
    assert_eq!(call(&mut api, &mut app, m::FLOW_OPEN, json!({}))["state"], "open");
    assert_eq!(code_of(api.call(&mut app, m::FLOW_OPEN, json!({"screen": "campaigns"}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::FLOW_OPEN, json!({"screen": "nowhere"}))), code::INVALID_PARAMS);
}

#[test]
fn flow_link_makes_a_screen_for_a_button() {
    let (_t, mut app, mut api, checkout) = ready("flow-new");
    call(&mut api, &mut app, m::UI_SCREEN_NEW, json!({"name": "example.menu", "title": "Menu", "actions": [{"text": "More", "open": "clankers"}]}));
    let more = json!({"from": "example.menu", "button": "action.0", "new": "More of it"});
    let v = call(&mut api, &mut app, m::FLOW_LINK, more.clone());
    assert_eq!(v["link"]["to"], "example.more-of-it");
    assert!(checkout.join("content/ui/screens/example.more-of-it.yaml").is_file());
    assert_eq!(code_of(api.call(&mut app, m::FLOW_LINK, more)), code::REFUSED, "there is one by that name");
    let game = json!({"from": FROM, "button": "waves", "new": "Another"});
    assert_eq!(code_of(api.call(&mut app, m::FLOW_LINK, game)), code::REFUSED, "the game has no code for it");
    assert!(!checkout.join("content/ui/screens/forge.another.yaml").exists());
}

#[test]
fn flow_link_refuses_what_no_file_holds() {
    let (_t, mut app, mut api, _) = ready("flow-fixed");
    let refused = |api: &mut Api, app: &mut App, p: Value| code_of(api.call(app, m::FLOW_LINK, p));
    assert_eq!(refused(&mut api, &mut app, json!({"from": "game:6", "button": "row.0", "to": "clankers"})), code::REFUSED);
    assert_eq!(refused(&mut api, &mut app, json!({"from": FROM, "button": "waves", "to": "game:6"})), code::REFUSED);
    assert_eq!(refused(&mut api, &mut app, json!({"from": FROM, "button": "waves", "to": "mods"})), code::REFUSED, "Forge opens no menu page");
    assert_eq!(refused(&mut api, &mut app, json!({"from": "forge.object-actions", "button": "action.3", "to": "forge.tools"})), code::REFUSED);
    assert_eq!(refused(&mut api, &mut app, json!({"from": FROM, "button": "nothing", "to": "forge.tools"})), code::INVALID_PARAMS);
    assert_eq!(refused(&mut api, &mut app, json!({"from": FROM, "button": "waves"})), code::INVALID_PARAMS);
}
