//! `skybox.*` over the invented map (docs/apps/studio/design/skybox.md): a
//! mesh of the maker's own is put in the level's sky, seen, picked and taken
//! back. Pieces of the game's skies are `skybox`'s own tests.

use super::*;
use crate::app::shortcuts::Command;
use crate::app::sky_list::{Item, Press, SkyAction, Turns};

const METRES: f32 = 3.048;

/// An upright square, 400 units a side, that looks along x.
pub(crate) fn spire() -> Vec<u8> {
    let s = 200.0 * METRES;
    let mut bin: Vec<u8> = Vec::new();
    for v in [[0.0, -s, -s], [0.0, -s, s], [0.0, s, s], [0.0, s, -s]].iter().flatten() {
        bin.extend(v.to_le_bytes());
    }
    for i in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(i.to_le_bytes());
    }
    let doc = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48}, {"buffer": 0, "byteOffset": 48, "byteLength": 12}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0.0, -s, -s], "max": [0.0, s, s]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ]
    });
    let mut text = serde_json::to_vec(&doc).unwrap();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = b"glTF".to_vec();
    for v in [2, (28 + text.len() + bin.len()) as u32, text.len() as u32, 0x4E4F_534A] {
        out.extend(v.to_le_bytes());
    }
    out.extend(text);
    for v in [bin.len() as u32, 0x004E_4942] {
        out.extend(v.to_le_bytes());
    }
    out.extend(bin);
    out
}

/// A sky with the mesh `spire` in it as a piece of that name.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp) {
    let file = t.path("out/spire.glb");
    std::fs::create_dir_all(t.path("out")).unwrap();
    std::fs::write(&file, spire()).unwrap();
    call(api, app, m::LEVEL_SKY_START, json!({"preset": "clear day"}));
    assert_eq!(call(api, app, m::SKYBOX_MESH, json!({"file": file}))["name"], json!("spire"));
    let put = json!({"mesh": "spire", "azimuth": 40, "up": 10, "distance": 3000});
    assert_eq!(call(api, app, m::SKYBOX_ADD, put)["id"], json!("spire"));
}

#[test]
fn every_skybox_method_has_a_short_one_line_help() {
    let brief = call(&mut Api::new(), &mut App::new(), m::METHODS, json!({"prefix": "skybox.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), 22, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn a_mesh_stands_where_it_is_put_and_is_what_a_click_there_picks() {
    let t = Temp::new("skybox-add");
    let (mut api, mut app) = (Api::new(), app(&t));
    assert_eq!(code_of(api.call(&mut app, m::SKYBOX_PIECES, json!({}))), code::REFUSED, "no sky of its own");
    setup(&mut api, &mut app, &t);
    let pieces = call(&mut api, &mut app, m::SKYBOX_PIECES, json!({}));
    let row = &pieces["pieces"][0];
    let near = |k: &str, want: f64, by: f64| assert!((row[k].as_f64().unwrap() - want).abs() < by, "{k}: {row}");
    near("azimuth", 40.0, 0.1);
    near("up", 10.0, 0.1);
    near("distance", 3000.0, 1.0);
    assert_eq!((&row["mesh"], &row["triangles"], &row["missing"]), (&json!("spire"), &json!(2), &Value::Null));

    let look = json!({"azimuth": 40, "up": 10, "across": 40, "size": [64, 36]});
    let with = |more: Value| {
        let mut all = look.clone();
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        all
    };
    let hit = call(&mut api, &mut app, m::SKYBOX_PICK, with(json!({"at": [32, 18]})));
    assert_eq!(hit["pieces"][0]["id"], json!("spire"), "{hit}");
    assert_eq!(call(&mut api, &mut app, m::SKYBOX_PICK, with(json!({"at": [1, 1]})))["pieces"], json!([]));

    let mut picture = |name: &str, marked: Value| {
        let out = t.path(name);
        let v = call(&mut api, &mut app, m::SKYBOX_RENDER, with(json!({"out": out, "marked": marked})));
        assert_eq!((&v["width"], &v["notes"]), (&json!(64), &json!([])));
        image::open(out).unwrap().to_rgba8()
    };
    let (plain, marked) = (picture("out/a.png", json!([])), picture("out/b.png", json!(["spire"])));
    assert_eq!(plain.get_pixel(32, 18).0, [255; 4], "a mesh with no picture is white");
    assert_ne!(plain.get_pixel(32, 18), marked.get_pixel(32, 18));
    assert_eq!(plain.get_pixel(1, 1), marked.get_pixel(1, 1));

    let check = call(&mut api, &mut app, m::SKYBOX_CHECK, json!({}));
    assert_eq!((&check["fits"], &check["pieces"]), (&json!(true), &json!(1)), "{check}");
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert_eq!(call(&mut api, &mut app, m::SKYBOX_PIECES, json!({}))["pieces"], json!([]));
}

#[test]
fn what_cannot_go_in_is_said() {
    let t = Temp::new("skybox-refused");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let mut code = |method: &str, p: Value| code_of(api.call(&mut app, method, p));
    assert_eq!(code(m::SKYBOX_ADD, json!({})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_ADD, json!({"retail": {}})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_ADD, json!({"retail": {"map": "example", "sort": "soup"}})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_ADD, json!({"mesh": "spire", "retail": {"map": "example"}})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_ADD, json!({"mesh": "spire", "id": "spire"})), code::REFUSED, "there is one");
    let nowhere = json!({"cut": {"map": "nowhere", "model": "m", "section": 0, "part": 0, "shader": "s"}});
    assert_eq!(code(m::SKYBOX_ADD, nowhere), code::REFUSED);
    assert_eq!(code(m::SKYBOX_LIBRARY, json!({"map": "example", "sort": "soup"})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_MESH, json!({"file": t.path("example.map")})), code::REFUSED);
    assert_eq!(code(m::SKYBOX_RENDER, json!({"size": [0, 10]})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_SPLIT, json!({"id": "spire"})), code::REFUSED);
}

#[test]
fn skybox_view_can_show_the_day_next_to_the_pieces_library() {
    let t = Temp::new("skybox-view-day");
    let (mut api, mut app) = (Api::new(), app(&t));
    let mut view = |params| call(&mut api, &mut app, m::SKYBOX_VIEW, params);
    assert_eq!(view(json!({"pane": "pieces", "day_below": true}))["day_below"], true);
    assert_eq!(view(json!({}))["day_below"], true);
    assert_eq!(view(json!({"day_below": false}))["day_below"], false);
}

/// The ids of the list, the nearest first.
fn order(rows: &Value) -> Vec<&str> {
    rows["layers"].as_array().unwrap().iter().filter_map(|r| r["id"].as_str()).collect()
}

fn picked(rows: &Value) -> Vec<&str> {
    rows["layers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["picked"] == json!(true))
        .filter_map(|r| r["id"].as_str())
        .collect()
}

#[test]
fn the_list_is_picked_ordered_named_and_taken_from_in_steps_of_undo() {
    let t = Temp::new("skybox-list");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let mut ask = |method: &str, p: Value| call(&mut api, &mut app, method, p);
    let was = ask(m::SKYBOX_LIST, json!({}));
    assert_eq!(order(&was)[0], "spire", "what was put in last is nearest");
    let count = order(&was).len();
    assert!(count > 1, "a clear day has clouds: {was}");

    let last = json!({"do": "to", "ids": ["spire"], "row": count});
    let moved = ask(m::SKYBOX_ARRANGE, last);
    assert_eq!(order(&moved).last(), Some(&"spire"));
    assert_eq!((picked(&moved), &moved["lead"]), (vec!["spire"], &json!("spire")));
    ask(m::LEVEL_SKY_UNDO, json!({}));
    assert_eq!(order(&ask(m::SKYBOX_LIST, json!({}))), order(&was));

    let two = ask(m::SKYBOX_ARRANGE, json!({"do": "duplicate"}));
    assert_eq!(order(&two).len(), count + 1);
    assert_eq!(picked(&two), [order(&two)[0]], "the new one, before the one it is of");
    let named = ask(m::SKYBOX_ARRANGE, json!({"do": "rename", "name": "Tall Rock"}));
    assert_eq!(picked(&named), ["Tall-Rock"]);
    let alone = ask(m::SKYBOX_ARRANGE, json!({"do": "only"}));
    let hidden =
        |rows: &Value| rows["layers"].as_array().unwrap().iter().filter(|r| r["hidden"] == json!(true)).count();
    assert_eq!(hidden(&alone), count);
    assert_eq!(hidden(&ask(m::SKYBOX_ARRANGE, json!({"do": "show_all"}))), 0);

    let text = ask(m::SKYBOX_COPY, json!({"ids": ["spire", "Tall-Rock"]}));
    assert_eq!(order(&ask(m::SKYBOX_ARRANGE, json!({"do": "remove"}))).len(), count - 1);
    let back = ask(m::SKYBOX_PASTE, text);
    assert_eq!((order(&back).len(), picked(&back).len()), (count + 1, 2));

    let sun = ask(m::SKYBOX_SELECT, json!({"sun": true}));
    assert_eq!(sun["sun"], true);
    assert!(picked(&sun).is_empty());
    assert_eq!(ask(m::SKYBOX_LIST, json!({}))["sun"], true);
    let clear = ask(m::SKYBOX_SELECT, json!({}));
    assert_eq!(picked(&clear), Vec::<&str>::new());
    assert_eq!(clear["sun"], false);
}

#[test]
fn a_turn_takes_what_is_picked_round_and_one_undo_puts_it_back() {
    let t = Temp::new("skybox-turn");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let near = |v: &Value, want: f64| assert!((v.as_f64().unwrap() - want).abs() < 0.1, "{v}: not {want}");
    let stands = |api: &mut Api, app: &mut App| call(api, app, m::SKYBOX_PIECES, json!({}))["pieces"][0].clone();
    let turned = json!({"what": "picked", "ids": ["spire"], "round": 25, "up": 5});
    assert_eq!(call(&mut api, &mut app, m::SKYBOX_TURN, turned)["turns"], json!("picked"));
    let row = stands(&mut api, &mut app);
    near(&row["azimuth"], 65.0);
    near(&row["up"], 15.0);
    near(&row["distance"], 3000.0);
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    near(&stands(&mut api, &mut app)["azimuth"], 40.0);

    call(&mut api, &mut app, m::SKYBOX_TURN, json!({"what": "sky", "round": -10}));
    assert_eq!(app.level_sky().map(|s| s.turn), Some(-10.0));
    // Along its path the sun stands at another hour, and off it where it is put.
    let day = |app: &App| app.level_sky().unwrap().day;
    let was = day(&app);
    let [from, to] = [was.hour(0.0), 15.0].map(|hour| sky_edit::angles(was.sun(hour)));
    call(&mut api, &mut app, m::SKYBOX_TURN, json!({"what": "sun", "round": to[0] - from[0], "up": to[1] - from[1]}));
    near(&json!(day(&app).hour(0.0)), 15.0);
    assert_eq!(day(&app).path, was.path);
    call(&mut api, &mut app, m::SKYBOX_TURN, json!({"what": "sun", "up": 20}));
    assert!(matches!(day(&app).path, sky_edit::Path::Fixed { .. }));
}

#[test]
fn a_drag_over_the_sky_is_one_step_and_escape_puts_it_back() {
    let t = Temp::new("skybox-drag");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let at = |app: &App| app.level_sky().cloned().unwrap();
    let was = at(&app);
    app.sky_list.turns = Turns::Picked;
    let way = sky_edit::way;
    assert!(app.sky_turn_begin(way(40.0, 10.0)).unwrap_err().contains("Pick something"));
    app.sky_pick(vec![Item::Layer("spire".into())]);
    for put_back in [true, false] {
        app.sky_turn_begin(way(40.0, 10.0)).unwrap();
        for round in [42.0, 50.0, 70.0] {
            app.sky_turn_to(way(round, 20.0), false).unwrap();
        }
        assert_ne!(at(&app), was);
        app.sky_turn_end(put_back).unwrap();
        assert!(!app.sky_turning());
        if put_back {
            let piece = |sky: &sky_edit::Sky| sky.way_to("spire", 12.0).unwrap();
            assert!(sky_edit::apart(piece(&at(&app)), piece(&was)) < 0.01);
        }
    }
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    let back = at(&app).way_to("spire", 12.0).unwrap();
    assert!(sky_edit::apart(back, was.way_to("spire", 12.0).unwrap()) < 0.01, "the whole drag is one step");
}

#[test]
fn a_click_picks_the_nearest_and_again_what_is_behind_it() {
    let t = Temp::new("skybox-click");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let cut = call(&mut api, &mut app, m::SKYBOX_COPY, json!({"ids": ["spire"]}));
    call(&mut api, &mut app, m::SKYBOX_PASTE, cut);
    let names = |app: &App| app.sky_picked().layers();
    let second = names(&app).remove(0);
    let to = sky_edit::way(40.0, 10.0);
    app.sky_pick(Vec::new());
    app.sky_click(to, Press::One);
    assert_eq!(names(&app), [second.as_str()], "it is drawn over the first");
    app.sky_click(to, Press::One);
    assert_eq!(names(&app), ["spire"]);
    assert!(app.sky_list.show, "the pane goes to the list");
    app.sky_click(to, Press::More);
    assert_eq!(names(&app).len(), 2, "Command picks one more");
}

#[test]
fn the_levels_keys_are_the_skys_while_its_tool_is_in_hand() {
    let t = Temp::new("skybox-keys");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    app.sky_pick(vec![Item::Layer("spire".into())]);
    assert_eq!(app.sky_key(Command::Delete, || None), None, "another tool is in hand");
    app.open_skybox(Some("spire")).unwrap();
    assert_eq!(app.sky_key(Command::Undo, || None), None);
    app.sky_act(&SkyAction::Cut).unwrap();
    let text = app.take_clipboard_text().expect("it goes to the clipboard");
    let gone = |app: &App| app.level_sky().unwrap().layer("spire").is_none();
    assert!(gone(&app));
    assert_eq!(app.sky_key(Command::Delete, || None), None, "nothing is picked");
    assert_eq!(app.sky_key(Command::Paste, || Some("a word".into())), None, "it is the level's to paste");
    let paste = app.sky_key(Command::Paste, || Some(text)).expect("it is of a sky");
    app.sky_act(&paste).unwrap();
    assert!(!gone(&app));
    assert!(app.open_skybox(Some("nothing")).is_err());
}

#[test]
fn what_cannot_be_done_to_the_list_is_said() {
    let t = Temp::new("skybox-list-refused");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let mut code = |method: &str, p: Value| code_of(api.call(&mut app, method, p));
    assert_eq!(code(m::SKYBOX_SELECT, json!({"ids": ["nothing"]})), code::REFUSED);
    assert_eq!(code(m::SKYBOX_SELECT, json!({"depth": true})), code::REFUSED, "the level has no clouds with depth");
    assert_eq!(code(m::SKYBOX_ARRANGE, json!({"do": "nearer"})), code::REFUSED, "nothing is picked");
    assert_eq!(code(m::SKYBOX_ARRANGE, json!({"do": "polish", "ids": ["spire"]})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_TURN, json!({"what": "moon"})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_PASTE, json!({"text": "a word"})), code::REFUSED);
}

#[test]
fn a_layer_is_put_and_sized_by_its_numbers_each_one_step() {
    let t = Temp::new("skybox-numbers");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    // It stands upright, so from 10 degrees below it is seen a little less
    // tall than its 400 units.
    let near = |row: &Value, k: &str, want: f64| {
        assert!((row[k].as_f64().unwrap() - want).abs() < 0.03 * want.abs(), "{k}: not {want} in {row}");
    };
    let mut ask = |method: &str, p: Value| call(&mut api, &mut app, method, p);
    let row = ask(m::SKYBOX_LAYER, json!({"id": "spire"}));
    for (k, want) in [("azimuth", 40.0), ("up", 10.0), ("away", 3000.0), ("tall", 400.0)] {
        near(&row, k, want);
    }
    let row = ask(m::SKYBOX_PUT, json!({"id": "spire", "azimuth": 200, "away": 1500}));
    for (k, want) in [("azimuth", 200.0), ("up", 10.0), ("away", 1500.0), ("tall", 400.0)] {
        near(&row, k, want);
    }
    let row = ask(m::SKYBOX_SIZE, json!({"id": "spire", "tall": 200}));
    near(&row, "tall", 200.0);
    let wide = row["wide"].as_f64().unwrap();
    near(&ask(m::SKYBOX_SIZE, json!({"id": "spire", "times": [1, 3]})), "tall", 600.0);
    near(&ask(m::SKYBOX_LAYER, json!({"id": "spire"})), "wide", wide);
    ask(m::LEVEL_SKY_UNDO, json!({}));
    ask(m::LEVEL_SKY_UNDO, json!({}));
    near(&ask(m::SKYBOX_LAYER, json!({"id": "spire"})), "tall", 400.0);
    near(&ask(m::SKYBOX_LAYER, json!({"id": "spire"})), "azimuth", 200.0);

    let row = ask(m::SKYBOX_FACE, json!({"id": "spire", "on": true}));
    near(&row, "wide", 400.0);
    let turned = ask(m::SKYBOX_PUT, json!({"id": "spire", "azimuth": 100, "up": 30}));
    near(&turned, "wide", 400.0);
}

#[test]
fn a_corner_that_is_dragged_goes_from_what_the_layer_was() {
    let t = Temp::new("skybox-corner");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let was = app.sky_size("spire").unwrap()[1];
    let is = |app: &mut App, times: f32| {
        let tall = app.sky_size("spire").unwrap()[1] / was;
        assert!((tall - times).abs() < 0.01, "{tall} times as tall, not {times}");
    };
    let drag = app.sky_new_drag();
    for times in [1.2, 1.7, 0.01, 2.0] {
        app.sky_size_to("spire", [times; 2], drag).unwrap();
    }
    is(&mut app, 2.0);
    let drag = app.sky_new_drag();
    app.sky_size_to("spire", [0.5; 2], drag).unwrap();
    is(&mut app, 1.0);
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    is(&mut app, 2.0);
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    is(&mut app, 1.0);
}

#[test]
fn a_sky_is_kept_among_your_own_and_worn_again() {
    let t = Temp::new("skybox-mine");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let was = app.level_sky().cloned().unwrap();
    let kept = call(&mut api, &mut app, m::SKYBOX_MINE, json!({"do": "keep", "name": "Spires"}));
    assert_eq!((&kept["skies"][0]["name"], &kept["skies"][0]["files"]), (&json!("Spires"), &json!(["spire.glb"])));
    for name in ["Spires", "  "] {
        assert_eq!(code_of(api.call(&mut app, m::SKYBOX_MINE, json!({"do": "keep", "name": name}))), code::REFUSED);
    }
    call(&mut api, &mut app, m::LEVEL_SKY_START, json!({"preset": "clear day"}));
    assert_ne!(app.level_sky(), Some(&was));
    call(&mut api, &mut app, m::SKYBOX_MINE, json!({"do": "wear", "name": "Spires"}));
    assert_eq!(app.level_sky(), Some(&was));

    let mut other = App::new();
    other.set_data_root(t.path("data"));
    assert_eq!(other.sky_mine(), [("Spires".to_owned(), was)], "they are for any level");
    let left = call(&mut api, &mut app, m::SKYBOX_MINE, json!({"do": "remove", "name": "Spires"}));
    assert_eq!(left["skies"], json!([]));
    assert_eq!(code_of(api.call(&mut app, m::SKYBOX_MINE, json!({"do": "wear", "name": "Spires"}))), code::REFUSED);
}

#[test]
fn what_a_game_does_not_do_of_a_layer_is_said_beside_it() {
    let t = Temp::new("skybox-in-game");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let said = |app: &App| app.sky_in_game("spire").join(" ");
    let was = said(&app);
    let mut sky = app.level_sky().cloned().unwrap();
    let layer = sky.layers.iter_mut().find(|l| l.id == "spire").unwrap();
    let sky_edit::Kind::Piece(piece) = &mut layer.kind else { panic!("a piece") };
    piece.held = sky_edit::Held::Level;
    sky.follows = 1.0;
    app.level_sky_wear(sky).unwrap();
    assert!(said(&app).len() > was.len(), "{}", said(&app));
    assert!(app.sky_in_game("nothing").is_empty());
}

#[test]
fn what_cannot_be_put_sized_or_taken_is_said() {
    let t = Temp::new("skybox-place-refused");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let was = app.level_sky().cloned();
    let mut code = |method: &str, p: Value| code_of(api.call(&mut app, method, p));
    for method in [m::SKYBOX_LAYER, m::SKYBOX_PUT] {
        assert_eq!(code(method, json!({"id": "nothing"})), code::REFUSED);
    }
    assert_eq!(code(m::SKYBOX_SIZE, json!({"id": "spire"})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_SIZE, json!({"id": "spire", "wide": 0})), code::REFUSED);
    assert_eq!(code(m::SKYBOX_FACE, json!({"id": "spire"})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_TAKE, json!({"to": "the moon"})), code::INVALID_PARAMS);
    assert_eq!(code(m::SKYBOX_TAKE, json!({"to": "level", "map": "nowhere"})), code::REFUSED);
    assert_eq!(code(m::SKYBOX_MINE, json!({"do": "polish"})), code::INVALID_PARAMS);
    assert_eq!(app.level_sky().cloned(), was, "nothing of it is done");
}

#[test]
fn the_screen_is_looked_at_from_where_a_call_says_with_the_hand_and_the_pane_it_names() {
    use crate::app::shell::Page;
    let t = Temp::new("skybox-view");
    let (mut api, mut app) = (Api::new(), app(&t));
    setup(&mut api, &mut app, &t);
    let was = call(&mut api, &mut app, m::SKYBOX_VIEW, json!({}));
    assert_eq!((&was["from"], &was["hand"], &was["in_front"]), (&json!("level"), &json!("pick"), &json!(false)));
    assert_ne!(app.front_page(), Page::Sky, "a read opens nothing");

    let asked = json!({"from": "outside", "orbit": [370, 200], "far": 2, "look": [90, 5], "across": 40, "hand": "turn", "pane": "day", "window": true});
    let v = call(&mut api, &mut app, m::SKYBOX_VIEW, asked);
    assert_eq!((&v["from"], &v["hand"], &v["window"], &v["in_front"]), (&json!("outside"), &json!("turn"), &json!(true), &json!(true)));
    assert_eq!((&v["orbit"], &v["far"]), (&json!([10.0, 85.0]), &json!(2.0)), "round again, and no further up than one can turn it");
    assert_eq!((&v["look"], &v["across"]), (&json!([90.0, 5.0]), &json!(40.0)));
    assert_eq!((app.front_page(), app.sky_screen.pane), (Page::Sky, Some("day")));
    assert_eq!(call(&mut api, &mut app, m::SKYBOX_VIEW, json!({})), v, "and it stays so");

    // One that is not known is refused, and changes nothing beside it.
    for (bad, why) in [
        (json!({"from": "level", "hand": "paint"}), code::INVALID_PARAMS),
        (json!({"from": "level", "pane": "not-a-pane"}), code::INVALID_PARAMS),
        (json!({"from": "level", "across": 200}), code::INVALID_PARAMS),
        (json!({"from": "level", "stand": "nowhere"}), code::REFUSED),
        (json!({"from": "level", "window": "nowhere"}), code::REFUSED),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::SKYBOX_VIEW, bad.clone())), why, "{bad}");
    }
    assert_eq!(call(&mut api, &mut app, m::SKYBOX_VIEW, json!({})), v);
    let shut = call(&mut api, &mut app, m::SKYBOX_VIEW, json!({"window": false, "stand": "", "pane": "history"}));
    assert_eq!(app.sky_screen.pane, Some("history"));
    assert_eq!((&shut["window"], &shut["stand"]), (&json!(false), &Value::Null));
}

/// The ground is in hand over the level, as it is on a new map.
#[test]
fn undo_with_the_ground_in_hand_takes_a_later_change_of_the_sky_first() {
    let t = Temp::new("skybox-ground");
    let (mut api, mut app) = (Api::new(), app(&t));
    super::terrain_tests::ramped(&mut api, &mut app);
    setup(&mut api, &mut app, &t);
    let mut ask = |method: &str, p: Value| call(&mut api, &mut app, method, p);
    let ramp = json!({"op": "ramp", "path": [[0, 0, 1], [10, 0, 3]], "width": 3, "soft": 1});
    ask(m::TERRAIN_DO, json!({"ops": [ramp], "name": "Late ramp"}));
    ask(m::TERRAIN_TOOL, json!({"hand": "ground", "tool": "ramp"}));
    let hidden = |rows: &Value| rows["layers"].as_array().unwrap().iter().filter(|r| r["hidden"] == json!(true)).count();
    let steps = |state: &Value| state["ground"]["steps"].clone();
    let ground = steps(&ask(m::TERRAIN_STATE, json!({})));

    assert_eq!(hidden(&ask(m::SKYBOX_ARRANGE, json!({"do": "hide", "ids": ["spire"]}))), 1);
    assert_eq!(ask(m::DOC_UNDO, json!({}))["done"], true);
    assert_eq!(hidden(&ask(m::SKYBOX_LIST, json!({}))), 0, "the piece is seen again");
    assert_eq!(steps(&ask(m::TERRAIN_STATE, json!({}))), ground, "the ground is as it was");
    assert_eq!(ask(m::DOC_REDO, json!({}))["done"], true);
    assert_eq!(hidden(&ask(m::SKYBOX_LIST, json!({}))), 1);

    // Then the ground's, which was made before it.
    ask(m::DOC_UNDO, json!({}));
    ask(m::DOC_UNDO, json!({}));
    assert_ne!(steps(&ask(m::TERRAIN_STATE, json!({}))), ground);
}
