//! `level_mood.*` over the invented map (docs/apps/studio/level-mood.md, "By
//! an agent"). What a mood is made of is `level_mood`'s own test.

use super::*;

#[test]
fn every_mood_method_has_a_short_one_line_help() {
    let brief = call(&mut Api::new(), &mut App::new(), m::METHODS, json!({"prefix": "level_mood.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), 9, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn a_mood_of_ones_own_is_kept_named_given_and_taken_away() {
    let t = Temp::new("level-mood-own");
    let (mut api, mut app) = (Api::new(), app(&t));
    app.edits_to_target();
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_MOOD_GIVE, json!({}))), code::REFUSED);
    call(&mut api, &mut app, m::LEVEL_MOOD_SET, json!({"mood": "dust"}));
    let own = call(&mut api, &mut app, m::LEVEL_MOOD_KEEP, json!({"name": "Red dawn"}));
    let set = call(&mut api, &mut app, m::LEVEL_MOOD_SET, json!({"mood": own["mood"], "mix": "winter"}));
    assert_eq!((&set["mood"], &set["name"], &set["strong"]), (&own["mood"], &json!("Red dawn with 30% of Winter"), &json!(1.0)));
    let list = call(&mut api, &mut app, m::LEVEL_MOOD_RENAME, json!({"mood": "red dawn", "name": "Mars"}));
    assert_eq!(list["own"], json!([{"mood": own["mood"], "name": "Mars"}]));
    for bad in [json!({"mood": "dust", "name": "Mine"}), json!({"mood": "soup", "name": "Mine"}), json!({"mood": "mars", "name": "Dust"})] {
        assert_eq!(code_of(api.call(&mut app, m::LEVEL_MOOD_RENAME, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    assert_eq!(call(&mut api, &mut app, m::LEVEL_MOOD_GIVE, json!({}))["waits"], json!("Mars"));
    assert_eq!(call(&mut api, &mut app, m::LEVEL_MOOD_GIVE, json!({"give": false}))["waits"], Value::Null);
    let list = call(&mut api, &mut app, m::LEVEL_MOOD_REMOVE, json!({"mood": "mars"}));
    assert_eq!(list["own"], json!([]));
    assert_eq!(call(&mut api, &mut app, m::LEVEL_MOOD_STATE, json!({}))["mood"], own["mood"], "the level keeps it");
}

#[test]
fn a_mood_is_one_call_and_one_step_and_locks_hold() {
    let mut api = Api::new();
    assert_eq!(code_of(api.call(&mut App::new(), m::LEVEL_MOOD_STATE, json!({}))), code::NO_DOCUMENT);
    let t = Temp::new("level-mood");
    let mut app = app(&t);
    app.edits_to_target();
    let moods = call(&mut api, &mut app, m::LEVEL_MOOD_LIST, json!({}));
    assert_eq!(moods["moods"].as_array().unwrap().len(), 12);
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_MOOD_SET, json!({"strong": 0.5}))), code::REFUSED);

    let golden = call(&mut api, &mut app, m::LEVEL_MOOD_SET, json!({"mood": "golden-hour", "strong": 1.0}));
    assert_eq!((&golden["mood"], &golden["name"]), (&json!("golden-hour"), &json!("Golden hour")));
    let row = |state: &Value, key: &str| {
        state["rows"].as_array().unwrap().iter().find(|row| row["row"] == key).unwrap_or_else(|| panic!("{key} in {state}")).clone()
    };
    assert_eq!(row(&golden, "fog")["xbox"], json!("same"));
    let storm = call(&mut api, &mut app, m::LEVEL_MOOD_SET, json!({"mood": "big-storm", "locked": ["wind"]}));
    assert_eq!(row(&storm, "wind")["says"], row(&golden, "wind")["says"]);
    assert_eq!(row(&storm, "wind")["locked"], json!(true));
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    let back = call(&mut api, &mut app, m::LEVEL_MOOD_STATE, json!({}));
    assert_eq!((&back["mood"], &back["contrast"]), (&golden["mood"], &golden["contrast"]));

    let warm = call(&mut api, &mut app, m::LEVEL_MOOD_ADJUST, json!({"temperature": 30, "contrast": 0.3}));
    assert_eq!((&warm["wash"]["temperature"], row(&warm, "contrast")["changed"].clone()), (&json!(30.0), json!(true)));
    assert_eq!((&warm["lamps"], row(&warm, "lamps")["off"].is_string()), (&Value::Null, true), "the level has none");
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_MOOD_ADJUST, json!({"lamps": [1, 0.7, 0.4]}))), code::REFUSED);
    let none = call(&mut api, &mut app, m::LEVEL_MOOD_SET, json!({"mood": null}));
    assert_eq!(none["mood"], json!(null));

    let said = call(&mut api, &mut app, m::LEVEL_MOOD_WORDS, json!({"words": "moody at dusk with penguins"}));
    assert_eq!(said["mood"], json!("moody"));
    assert!(said["notes"].to_string().contains("penguins"), "{said}");
    for bad in [json!({}), json!({"mood": "soup"}), json!({"mood": "dust", "strong": 3}), json!({"locked": ["roof"]}), json!({"mood": "dust", "share": 0.4}), json!({"mood": null, "strong": 0.4})] {
        assert_eq!(code_of(api.call(&mut app, m::LEVEL_MOOD_SET, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_MOOD_WORDS, json!({"words": "elephants"}))), code::INVALID_PARAMS);
}
