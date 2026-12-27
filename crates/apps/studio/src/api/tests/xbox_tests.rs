//! `map.check`, `map.export` and `game.preview {as}` over the invented map
//! (docs/apps/studio/xbox-export.md).
use super::*;

/// The invented map with its index laid out as retail's.
fn retail(t: &Temp) -> App {
    let mut app = app(t);
    let map = t.path("retail/example.map");
    std::fs::create_dir_all(t.path("retail")).unwrap();
    std::fs::write(&map, fixture::fixture_retail()).unwrap();
    app.dispatch(Action::OpenSource(map));
    app
}

#[test]
fn map_check_says_what_the_original_gets_and_writes_nothing() {
    let t = Temp::new("map-check");
    let (mut app, mut api) = (retail(&t), Api::new());
    let said = call(&mut api, &mut app, m::MAP_CHECK, json!({}));
    assert_eq!((said["target"].as_str(), said["map"].as_str()), (Some("xbox"), Some("example")));
    assert_eq!((said["fits"].as_bool(), said["of_disc"].as_bool()), (Some(true), Some(false)));
    let gauge = said["gauges"].as_array().unwrap().iter().find(|g| g["what"] == "Tag memory").expect("the tag memory");
    assert!(gauge["unit"] == "bytes" && gauge["over"] == false && gauge["used"].as_u64() < gauge["most"].as_u64());
    assert!(!app.xbox.exporting() && !app.is_dirty());
    let r = api.call(&mut app, m::MAP_CHECK, json!({"target": "this"}));
    assert_eq!(code_of(r), code::INVALID_PARAMS);
    let mut none = App::new();
    assert_eq!(code_of(api.call(&mut none, m::MAP_CHECK, json!({}))), code::NO_DOCUMENT);
}

#[test]
fn map_export_writes_one_level_for_each_game() {
    let t = Temp::new("map-export");
    let (mut app, mut api) = (retail(&t), Api::new());
    let (ours, xbox) = (t.path("ours.map"), t.path("theirs.map"));
    let r = call(&mut api, &mut app, m::MAP_EXPORT, json!({"target": "this", "path": ours}));
    assert_eq!(r["bytes"].as_u64(), Some(std::fs::metadata(&ours).unwrap().len()));
    assert!(r["beside"].is_null() && r["check"].is_null());

    let r = call(&mut api, &mut app, m::MAP_EXPORT, json!({"target": "xbox", "path": xbox}));
    assert_eq!(r["bytes"].as_u64(), Some(std::fs::metadata(&xbox).unwrap().len()));
    assert_eq!(r["check"]["fits"], true);
    assert_eq!(r["beside"].as_str(), Some(t.path("theirs.map.txt").to_str().unwrap()));
    assert!(t.path("theirs.map.txt").is_file());
    let survey = ::tags::cache_export::survey_map(&std::fs::read(&xbox).unwrap(), map::CacheTarget::Xbox).unwrap();
    assert!(survey.is_clean() && survey.refused.is_empty());

    for (params, want) in [
        (json!({"path": xbox}), code::INVALID_PARAMS),
        (json!({"target": "ps2", "path": xbox}), code::INVALID_PARAMS),
        (json!({"target": "xbox"}), code::INVALID_PARAMS),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::MAP_EXPORT, params.clone())), want, "{params}");
    }
}

#[test]
fn game_preview_as_is_the_worlds_switch() {
    let t = Temp::new("preview-as");
    let (mut app, mut api) = (retail(&t), Api::new());
    // The size alone needs no game.
    let r = call(&mut api, &mut app, m::GAME_PREVIEW, json!({"screen": true}));
    assert_eq!(r, json!({"as": "this", "screen": true, "requested": false}));
    let mut refused = |params: Value| code_of(api.call(&mut app, m::GAME_PREVIEW, params));
    assert_eq!(refused(json!({"as": "xbox"})), code::REFUSED, "no window runs the game");
    assert_eq!(refused(json!({"as": "wii"})), code::INVALID_PARAMS);
    assert_eq!(refused(json!({"as": "xbox", "what": "hud"})), code::INVALID_PARAMS);
}
