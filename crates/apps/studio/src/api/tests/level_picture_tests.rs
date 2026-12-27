//! `level.picture.*` over the invented map in a package of its own: set,
//! put back and undone, its words, the frame, and what is refused.

use super::*;

/// The invented map, open from a package.
fn packaged(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    let form = app.session.form_defaults();
    app.save_map_package(&form);
    assert!(app.session.package_dir().is_some());
    (Api::new(), app)
}

fn picture(t: &Temp, name: &str) -> PathBuf {
    let path = t.path(name);
    let rgba = [30u8, 90, 160, 255].repeat(440 * 414);
    std::fs::write(&path, bitmap_edit::encode_png(440, 414, &rgba).unwrap()).unwrap();
    path
}

#[test]
fn a_picture_is_set_and_put_back_and_one_undo_takes_it() {
    let t = Temp::new("level-picture");
    let (mut api, mut app) = packaged(&t);
    let was = call(&mut api, &mut app, m::LEVEL_PICTURE_GET, json!({}));
    assert_eq!((&was["own"], &was["disc"], &was["at_once"], &was["size"]), (&json!(false), &json!(false), &json!(true), &Value::Null));

    let file = picture(&t, "still.png");
    let set = call(&mut api, &mut app, m::LEVEL_PICTURE_SET, json!({"file": file}));
    assert_eq!((&set["own"], &set["size"], &set["older"]), (&json!(true), &json!([440, 414]), &json!(true)));
    app.dispatch(Action::UndoIn(crate::app::ToolKind::Scenario));
    let undone = call(&mut api, &mut app, m::LEVEL_PICTURE_GET, json!({}));
    assert_eq!(undone["own"], json!(false));
    app.dispatch(Action::RedoIn(crate::app::ToolKind::Scenario));
    let back = call(&mut api, &mut app, m::LEVEL_PICTURE_SET, json!({"back": true}));
    assert_eq!((&back["own"], &back["older"]), (&json!(false), &json!(false)));
}

#[test]
fn the_words_are_kept_within_the_games_lists() {
    let t = Temp::new("level-picture-words");
    let (mut api, mut app) = packaged(&t);
    let set = call(&mut api, &mut app, m::LEVEL_PICTURE_WORDS, json!({"name": "Quiet Harbour"}));
    assert_eq!(set["name"], "Quiet Harbour");
    let long = api.call(&mut app, m::LEVEL_PICTURE_WORDS, json!({"description": "d".repeat(128)})).unwrap_err();
    assert_eq!(long.code, code::REFUSED);
    let none = api.call(&mut app, m::LEVEL_PICTURE_WORDS, json!({})).unwrap_err();
    assert_eq!(none.code, code::INVALID_PARAMS);
}

#[test]
fn the_frame_is_placed_in_parts_of_the_view() {
    let t = Temp::new("level-picture-frame");
    let (mut api, mut app) = packaged(&t);
    let set = |api: &mut Api, app: &mut App| api.call(app, m::LEVEL_PICTURE_SET, json!({"view": true}));
    assert!(set(&mut api, &mut app).unwrap_err().message.contains("frame"));
    let up = call(&mut api, &mut app, m::LEVEL_PICTURE_FRAME, json!({"at": [0.25, 0.5], "tall": 0.5}));
    assert_eq!((&up["frame"]["up"], &up["frame"]["at"], &up["frame"]["tall"]), (&json!(true), &json!([0.25, 0.5]), &json!(0.5)));
    for bad in [json!({"at": [2, 0]}), json!({"at": [0.5]}), json!({"tall": 0})] {
        assert_eq!(api.call(&mut app, m::LEVEL_PICTURE_FRAME, bad).unwrap_err().code, code::INVALID_PARAMS);
    }
    let away = call(&mut api, &mut app, m::LEVEL_PICTURE_FRAME, json!({"on": false}));
    assert_eq!(away["frame"]["up"], json!(false));
}

#[test]
fn one_way_to_set_it_is_named_and_the_screens_need_a_disc() {
    let t = Temp::new("level-picture-refused");
    let (mut api, mut app) = packaged(&t);
    for bad in [json!({}), json!({"view": true, "clear": true})] {
        assert_eq!(api.call(&mut app, m::LEVEL_PICTURE_SET, bad).unwrap_err().code, code::INVALID_PARAMS);
    }
    let bad = api.call(&mut app, m::LEVEL_PICTURE_RENDER, json!({"shape": "square"})).unwrap_err();
    assert_eq!(bad.code, code::INVALID_PARAMS);
    let no_disc = api.call(&mut app, m::LEVEL_PICTURE_RENDER, json!({"out": t.path("screens")})).unwrap_err();
    assert_eq!(no_disc.code, code::REFUSED);
    assert!(no_disc.message.contains("disc"), "{}", no_disc.message);

    let nothing = api.call(&mut App::new(), m::LEVEL_PICTURE_GET, json!({})).unwrap_err();
    assert_eq!(nothing.code, code::REFUSED);
}
