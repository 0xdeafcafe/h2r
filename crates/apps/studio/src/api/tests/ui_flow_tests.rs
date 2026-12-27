//! `flow.*` (docs/apps/studio/design/menu-flow.md) over a temporary checkout.

use super::*;

const FROM: &str = "forge.object-actions";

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
    let v = call(&mut api, &mut app, m::FLOW_LINK, json!({"from": FROM, "button": "action.3", "to": "forge.settings"}));
    assert_eq!((v["was"].as_str(), v["link"]["to"].as_str()), (Some("forge.properties"), Some("forge.settings")));
    assert_eq!(v["unsaved"], json!([FROM]));
    let to = |api: &mut Api, app: &mut App| {
        let all = call(api, app, m::FLOW_GRAPH, json!({}));
        let link = all["links"].as_array().unwrap().iter().find(|l| l["from"] == FROM && l["button"] == "action.3").cloned();
        link.unwrap()["to"].clone()
    };
    assert_eq!(to(&mut api, &mut app), "forge.settings");
    call(&mut api, &mut app, m::UI_UNDO, json!({}));
    assert_eq!(to(&mut api, &mut app), "forge.properties");
    call(&mut api, &mut app, m::UI_REDO, json!({}));
    call(&mut api, &mut app, m::UI_SAVE, json!({}));
    let file = std::fs::read_to_string(checkout.join(format!("content/ui/screens/{FROM}.yaml"))).unwrap();
    assert!(file.contains("open: forge.settings"), "{file}");
}

#[test]
fn flow_link_makes_a_screen_for_a_button() {
    let (_t, mut app, mut api, checkout) = ready("flow-new");
    let v = call(&mut api, &mut app, m::FLOW_LINK, json!({"from": FROM, "button": "action.3", "new": "More of it"}));
    assert_eq!(v["link"]["to"], "forge.more-of-it");
    assert!(checkout.join("content/ui/screens/forge.more-of-it.yaml").is_file());
    let again = json!({"from": FROM, "button": "action.3", "new": "More of it"});
    assert_eq!(code_of(api.call(&mut app, m::FLOW_LINK, again)), code::REFUSED, "there is one by that name");
}

#[test]
fn flow_link_refuses_what_no_file_holds() {
    let (_t, mut app, mut api, _) = ready("flow-fixed");
    let refused = |api: &mut Api, app: &mut App, p: Value| code_of(api.call(app, m::FLOW_LINK, p));
    assert_eq!(refused(&mut api, &mut app, json!({"from": "game:6", "button": "row.0", "to": "account"})), code::REFUSED);
    assert_eq!(refused(&mut api, &mut app, json!({"from": FROM, "button": "action.3", "to": "game:6"})), code::REFUSED);
    assert_eq!(refused(&mut api, &mut app, json!({"from": FROM, "button": "action.9", "to": "account"})), code::INVALID_PARAMS);
    assert_eq!(refused(&mut api, &mut app, json!({"from": FROM, "button": "action.3"})), code::INVALID_PARAMS);
}
