//! `shell.*` over the invented map: the document tabs as the agent API
//! opens, focuses and closes them, and the same state from the window's
//! commands (docs/apps/studio/studio-redesign.md, "The shell").

use super::*;
use crate::app::Doc;
use crate::app::shell_tests as tabbed;
use crate::app::tag_tests::weap_id;

const KIT: &str = "itmc:objects\\test\\kit";

/// The window's commands and `shell.*` calls, one after the other on two
/// apps, leave the same tabs, front, tools and edits.
#[test]
fn the_window_commands_and_shell_calls_leave_the_same_state() {
    let (ta, tb) = (tabbed::Temp::new("window"), tabbed::Temp::new("api"));
    let mut window = tabbed::app(&ta.0);
    let mut agent = tabbed::app(&tb.0);
    let mut api = Api::new();
    let (weap, kit) = (Doc::Tag(weap_id()), Doc::Tag(tabbed::kit_id()));

    window.dispatch(Action::OpenDoc(weap));
    window.dispatch(Action::OpenDoc(kit));
    window.dispatch(Action::FocusDoc(Doc::Map));
    tabbed::set(&mut window, tabbed::kit_id(), "count", json!(9));
    window.dispatch(Action::UndoDoc(kit));
    window.dispatch(Action::CloseDoc(weap));

    let weap_id_text = format!("{:#010x}", weap_id().0);
    let opened = call(
        &mut api,
        &mut agent,
        m::SHELL_OPEN,
        json!({"tag": weap_id_text}),
    );
    assert_eq!(opened["tab"]["kind"], "tag");
    assert_eq!(opened["tab"]["editor"], "tag_data_panel");
    let weap_doc = opened["tab"]["doc"].as_str().unwrap().to_owned();
    call(&mut api, &mut agent, m::SHELL_OPEN, json!({"tag": "itmc"}));
    call(&mut api, &mut agent, m::SHELL_FOCUS, json!({"doc": "map"}));
    call(
        &mut api,
        &mut agent,
        m::TAG_SET,
        json!({"tag": KIT, "path": "count", "value": 9}),
    );
    let undone = call(&mut api, &mut agent, m::DOC_UNDO, json!({"doc": KIT}));
    assert_eq!(
        (undone["done"].clone(), undone["can_redo"].clone()),
        (json!(true), json!(true))
    );
    let closed = call(
        &mut api,
        &mut agent,
        m::SHELL_CLOSE,
        json!({"doc": weap_doc}),
    );
    assert_eq!(closed["closed"], true);

    let tabs = |app: &mut App| call(&mut Api::new(), app, m::SHELL_TABS, Value::Null);
    let (a, b) = (tabs(&mut window), tabs(&mut agent));
    assert_eq!(a, b);
    assert_eq!(a["front"], "map");
    assert_eq!(a["tabs"].as_array().unwrap().len(), 2, "{a}");
    assert_eq!(a["tabs"][1]["doc"], KIT);
    assert_eq!(a["tabs"][1]["can_redo"], true);
    assert_eq!(window.tool, agent.tool);
    let docs = |app: &mut App| call(&mut Api::new(), app, m::DOC_LIST, Value::Null);
    assert_eq!(docs(&mut window), docs(&mut agent));
}

/// What each call answers, the tab's own undo through `doc.*`, and the
/// refusals: an unknown tab, nothing to open, a dirty map closed without
/// discard.
#[test]
fn shell_open_focus_and_close_answer_with_the_tab() {
    let t = Temp::new("shell");
    let mut app = app(&t);
    let mut api = Api::new();
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert_eq!(tabs["front"], "map");
    assert_eq!(tabs["tabs"][0]["kind"], "map");
    assert_eq!(tabs["tabs"][0]["title"], "example");

    let kit = call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": "itmc"}));
    assert_eq!(kit["tab"]["doc"], KIT);
    assert_eq!(kit["tab"]["group"], "itmc");
    assert_eq!(kit["tab"]["tool"], "tags");
    assert_eq!(kit["tab"]["map"], "example");
    assert_eq!(kit["front"], KIT);
    // The scenario tag is the map's own tab.
    let scnr = call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": "scnr"}));
    assert_eq!(
        (scnr["front"].clone(), scnr["tab"]["tool"].clone()),
        (json!("map"), json!("scenario"))
    );
    assert_eq!(
        call(&mut api, &mut app, m::SHELL_TABS, Value::Null)["tabs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    call(&mut api, &mut app, m::SHELL_FOCUS, json!({"doc": KIT}));
    assert_eq!(app.tool, crate::ToolKind::Tags);
    call(
        &mut api,
        &mut app,
        m::TAG_SET,
        json!({"tag": "itmc", "path": "+0x8", "value": 7}),
    );
    let list = call(&mut api, &mut app, m::DOC_LIST, Value::Null);
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["doc"] == KIT)
        .unwrap()
        .clone();
    assert_eq!(
        (row["can_undo"].clone(), row["dirty"].clone()),
        (json!(true), json!(true))
    );
    let undone = call(&mut api, &mut app, m::DOC_UNDO, json!({"doc": KIT}));
    assert_eq!(
        (undone["can_undo"].clone(), undone["can_redo"].clone()),
        (json!(false), json!(true))
    );
    assert!(!app.is_dirty());

    assert_eq!(
        code_of(api.call(&mut app, m::SHELL_FOCUS, json!({"doc": "nope"}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(api.call(&mut app, m::SHELL_OPEN, json!({}))),
        code::INVALID_PARAMS
    );

    // A dirty map asks first; with discard its tab and its tags' close.
    call(
        &mut api,
        &mut app,
        m::TAG_SET,
        json!({"tag": "scnr", "path": "netgame_flags[0].position", "value": [7, 7, 7]}),
    );
    assert_eq!(
        code_of(api.call(&mut app, m::SHELL_CLOSE, json!({"doc": "map"}))),
        code::UNSAVED
    );
    let closed = call(
        &mut api,
        &mut app,
        m::SHELL_CLOSE,
        json!({"doc": "map", "discard": true}),
    );
    assert_eq!(
        (closed["closed"].clone(), closed["front"].clone()),
        (json!(true), Value::Null)
    );
    assert_eq!(
        call(&mut api, &mut app, m::SHELL_TABS, Value::Null)["tabs"],
        json!([])
    );

    // A map and a tag in one call.
    let both = call(
        &mut api,
        &mut app,
        m::SHELL_OPEN,
        json!({"map": "example", "tag": "itmc"}),
    );
    assert_eq!(both["front"], KIT);
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    let ids: Vec<&str> = tabs["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["doc"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["map", KIT]);
}

/// One local package, `items`, whose items open the editors of what they
/// build: a `rules` script and a `variant` of it (the window fixture
/// `app::tests::items_package` is the same invention).
fn items_app(t: &tabbed::Temp) -> App {
    std::fs::create_dir_all(t.0.join("data/packages/items/scripts")).unwrap();
    std::fs::write(
        t.0.join("data/packages/items/package.toml"),
        r#"[package]
format = 1
id = "items"
name = "Items"

[[item]]
kind = "rules"
source = "scripts/hill.rules"

[[item]]
kind = "variant"
source = "scripts/hill.variant.rules"
"#,
    )
    .unwrap();
    for name in ["hill.rules", "hill.variant.rules"] {
        std::fs::write(
            t.0.join("data/packages/items/scripts").join(name),
            "rules \"Hill\" 1\ntype slayer\nuses slayer\n",
        )
        .unwrap();
    }
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app
}

/// `shell.open {asset}` for a package item runs the way in the window's
/// double-click runs ([`Action::OpenAsset`]), so both leave the same
/// tabs, with the item's id as the tab's id
/// (docs/apps/studio/studio-flow.md, "One way in").
#[test]
fn shell_open_of_an_item_leaves_the_windows_tabs() {
    let (ta, tb) = (
        tabbed::Temp::new("items-window"),
        tabbed::Temp::new("items-agent"),
    );
    let mut window = items_app(&ta);
    let mut agent = items_app(&tb);
    let mut api = Api::new();
    for asset in ["item:items:0", "item:items:1"] {
        window.dispatch(Action::OpenAsset {
            asset: asset.to_owned(),
            map: None,
        });
        let opened = call(
            &mut api,
            &mut agent,
            m::SHELL_OPEN,
            json!({ "asset": asset, "discard": true }),
        );
        assert_eq!(opened["tab"]["doc"], asset, "{opened}");
        assert_eq!(opened["front"], asset);
    }
    let tabs = |app: &mut App| call(&mut Api::new(), app, m::SHELL_TABS, Value::Null);
    assert_eq!(tabs(&mut window), tabs(&mut agent), "the two ways agree");
    let tabs = tabs(&mut agent);
    let ids: Vec<&str> = tabs["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["doc"].as_str().unwrap())
        .collect();
    // A script and a variant item both open the one script editor, whose
    // tab takes the id of the item opened last.
    assert_eq!(ids, ["item:items:1"]);
    assert_eq!(tabs["front"], "item:items:1");
    assert_eq!(tabs["tabs"][0]["kind"], "rules");

    // The tab the two ways left answers `shell.focus` by the item's id
    // and by the tool document's name.
    call(
        &mut api,
        &mut agent,
        m::SHELL_FOCUS,
        json!({"doc": "rules"}),
    );
    assert_eq!(agent.front_doc(), Some(Doc::Rules));
    call(
        &mut api,
        &mut agent,
        m::SHELL_FOCUS,
        json!({"doc": "item:items:1"}),
    );
    assert_eq!(agent.front_doc(), Some(Doc::Rules));

    // An item the set does not hold is refused by name.
    let why = api
        .call(
            &mut agent,
            m::SHELL_OPEN,
            json!({ "asset": "item:items:9" }),
        )
        .unwrap_err();
    assert_eq!(why.code, code::REFUSED, "{}", why.message);
}

/// `shell.state` lists the panels of the scope shown with their states:
/// with nothing open each says what goes there, and an open level's are
/// ready.
#[test]
fn shell_state_lists_each_panel_of_the_scope_with_its_state() {
    let dir = std::env::temp_dir().join(format!("h2studio-shell-state-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut blank = App::new();
    blank.set_data_root(dir.join("data"));
    blank.set_scope(crate::app::shell::Scope::Level);
    let mut api = Api::new();
    let got = call(&mut api, &mut blank, m::SHELL_STATE, Value::Null);
    assert_eq!(got["scope"], "level");
    let panel = |got: &Value, id: &str| -> Value {
        got["panels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["panel"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("no panel {id} in {got}"))
    };
    let viewport = panel(&got, "viewport");
    assert_eq!(viewport["state"], "empty");
    assert_eq!(viewport["title"], "Viewport");
    assert_eq!(viewport["text"], "Open a level to get started");
    assert_eq!(viewport["action"]["id"], "open_source");
    assert_eq!(panel(&got, "outliner")["state"], "empty");
    assert_eq!(panel(&got, "game")["state"], "stale");
    assert_eq!(panel(&got, "game")["text"], "No game paired: open a level, then start or pair a game");
    assert_eq!(panel(&got, "pane-window-problems")["action"]["id"], "check_problems");
    // No panel is ready and blank: every one that is not ready has a line.
    for p in got["panels"].as_array().unwrap() {
        assert!(p["state"] == "ready" || p["text"].as_str().is_some_and(|t| !t.is_empty()), "{p}");
    }
    std::fs::remove_dir_all(&dir).unwrap();

    // An open level: its scene and viewport are ready, and the game is
    // still away, with the command that starts it.
    let t = Temp::new("shell-state");
    let mut app = app(&t);
    let got = call(&mut api, &mut app, m::SHELL_STATE, Value::Null);
    assert_eq!(got["scope"], "level");
    assert_eq!(got["tool"], crate::api::tool_name(app.tool), "the tool the window shows");
    assert_eq!(panel(&got, "outliner")["state"], "ready");
    assert_eq!(panel(&got, "viewport")["state"], "ready");
    let game = panel(&got, "game");
    assert_eq!((game["state"].as_str(), game["action"]["id"].as_str()), (Some("stale"), Some("start_game")));
    // Disc's own windows carry the layout's name: a tag's tab brings it.
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": "itmc"}));
    let got = call(&mut api, &mut app, m::SHELL_STATE, Value::Null);
    assert_eq!(got["scope"], "disc");
    assert_eq!(panel(&got, "disc-viewport")["state"], "ready");
    // The by-type tag tree and the bytes window are not panels: browsing by type
    // is the Library's Type filter, the bytes a lens of the Bench.
    for gone in ["tags", "tag-bytes"] {
        assert!(got["panels"].as_array().unwrap().iter().all(|p| p["panel"] != gone), "{gone}");
    }
}

/// `shell.capture` draws the open state at a size and scale, writes the
/// picture, names the panels and answers the geometry findings; the
/// window asks its own next frame instead. Skipped (NO_GPU) on a machine with no renderer.
#[test]
fn shell_capture_draws_the_state_and_answers_its_geometry() {
    let t = Temp::new("shell-capture");
    let mut app = app(&t);
    let out = t.path("shell.png");
    let params = json!({"size": [1024, 700], "scale": 2, "out": out.display().to_string()});
    let mut api = Api::new();
    let got = match api.call(&mut app, m::SHELL_CAPTURE, params.clone()) {
        Ok(got) => got,
        Err(e) if e.code == code::NO_GPU => return,
        Err(e) => panic!("{e}"),
    };
    assert!(out.exists());
    assert_eq!((got["size"].clone(), got["scale"].clone()), (json!([1024.0, 700.0]), json!(2.0)));
    assert_eq!(got["scope"], "level");
    let windows = got["windows"].as_array().unwrap();
    assert!(windows.iter().any(|w| w["name"].as_str().is_some_and(|n| n.ends_with("###screen-world"))), "{got}");
    assert!(got["findings"].is_array());
    // The panels and widgets come with their rectangles, and the body the
    // frame drew is the one shell.tabs reports.
    assert!(got["panels"].as_array().is_some_and(|p| p.iter().all(|p| p["width"].is_number())), "{got}");
    assert!(got["items"].as_array().is_some_and(|i| !i.is_empty() && i.iter().all(|i| i["rect"].is_array())), "{got}");
    assert!(got["body"].is_string(), "{got}");
    assert_eq!(call(&mut api, &mut app, m::SHELL_TABS, Value::Null)["body"], got["body"]);
    let lean = call(&mut api, &mut app, m::SHELL_CAPTURE, json!({"size": [1024, 700], "items": false, "settle": true, "out": out.display().to_string()}));
    assert_eq!(lean["items"], json!([]));
    let bad = api.call(&mut app, m::SHELL_CAPTURE, json!({"settle": "no"})).unwrap_err();
    assert_eq!(bad.code, code::INVALID_PARAMS);
    // A size or scale off the table is refused.
    let bad = api.call(&mut app, m::SHELL_CAPTURE, json!({"scale": 3})).unwrap_err();
    assert_eq!(bad.code, code::INVALID_PARAMS);
}

#[test]
fn bsp_picker_survives_captures_of_the_current_and_another_structure() {
    let t = Temp::new("shell-bsp-picker");
    let mut app = app(&t);
    let mut api = Api::new();
    // Two entries sharing the invented floor keep the starting view the
    // same for both picks. Opening the menu cannot depend on a camera move.
    let mut bytes = fixture::fixture_with_textured_bsp();
    let entry = fixture::sfile(fixture::BSPS_AT);
    bytes.copy_within(entry..entry + 0x44, entry + 0x44);
    fixture::block(&mut bytes, 0x210, 2, fixture::BSPS_AT);
    let map = t.path("two.map");
    std::fs::write(&map, bytes).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map}));
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "world"}));
    assert_eq!(call(&mut api, &mut app, m::AREA_RENDERED, json!({}))["current"], 0);

    for (request, index, visible) in [
        (Some(json!({"bsp": 0, "menu": true})), 0, true),
        (None, 0, true), // A fresh capture after a status read.
        (Some(json!({"bsp": 1, "menu": true})), 1, true),
        (Some(json!({"menu": false})), 1, false),
    ] {
        if let Some(params) = request {
            call(&mut api, &mut app, m::AREA_RENDER, params);
        }
        let state = call(&mut api, &mut app, m::AREA_RENDERED, json!({}));
        assert_eq!(state["current"], index);
        let params = json!({"out": t.path("picker.png"), "size": [1024, 700]});
        let got = match api.call(&mut app, m::SHELL_CAPTURE, params) {
            Ok(got) => got,
            Err(e) if e.code == code::NO_GPU => return,
            Err(e) => panic!("{e}"),
        };
        let shown = got["items"].as_array().unwrap().iter().any(|item| {
            item["label"].as_str().is_some_and(|s| s.ends_with("###bsp-plan"))
        });
        assert_eq!(shown, visible, "BSP {index}, windows: {}", got["windows"]);
    }
}

/// A fresh capture creates the docks and the popup in the same UI context.
/// A queued request alone does not prove that the popup made it on screen.
#[test]
fn play_setup_survives_the_first_capture_of_the_world() {
    let t = Temp::new("play-setup-capture");
    let mut app = app(&t);
    let mut api = Api::new();
    for width in [1024, 1440] {
        call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id":"play-setup"}));
        let out = t.path("setup.png");
        let params = json!({"size":[width,700], "out":out.display().to_string()});
        let got = match api.call(&mut app, m::SHELL_CAPTURE, params) {
            Ok(got) => got,
            Err(e) if e.code == code::NO_GPU => return,
            Err(e) => panic!("{e}"),
        };
        assert!(app.dialog_open("play-setup"), "{got}");
        let windows = got["windows"].as_array().unwrap();
        let popup = windows.iter().find(|w| w["name"].as_str().is_some_and(|name| name.starts_with("##Popup")));
        let popup = popup.unwrap_or_else(|| panic!("missing Play setup in {got}"));
        let rect = &popup["rect"];
        assert!(rect[0].as_f64().unwrap() >= 0.0 && rect[2].as_f64().unwrap() <= f64::from(width), "{popup}");
        assert!(rect[1].as_f64().unwrap() >= 0.0 && rect[3].as_f64().unwrap() <= 700.0, "{popup}");
    }
}

/// In the window `shell.capture` asks the window's next frame, which
/// writes the picture and answers; one capture runs at a time.
#[test]
fn shell_capture_in_the_window_waits_for_the_windows_own_frame() {
    let t = Temp::new("shell-capture-window");
    let mut app = app(&t);
    let out = t.path("window.png");
    let mut windowed = Api::new();
    windowed.window = true;
    let asked = call(&mut windowed, &mut app, m::SHELL_CAPTURE, json!({"out": out.display().to_string()}));
    assert_eq!(asked["pending"], true);
    assert!(app.window_capture.wanted());
    // No other capture starts until the frame answers.
    let again = windowed.call(&mut app, m::SHELL_CAPTURE, json!({"out": out.display().to_string()})).unwrap_err();
    assert_eq!(again.code, code::REFUSED);
    // The frame has not been drawn: no answer yet.
    let path = out.display().to_string();
    assert!(super::super::shell_capture::window_answer(&mut app, &path).is_none());
    // The window's frame takes the request and writes the picture.
    for _ in 0..crate::app::window_capture::SETTLE {
        assert_eq!(app.window_capture.take(), None);
    }
    assert_eq!(app.window_capture.take(), Some(out.clone()));
    app.window_capture.finish(Ok([1600, 1000]));
    let got = super::super::shell_capture::window_answer(&mut app, &path).unwrap().unwrap();
    assert_eq!((got["size"].clone(), got["source"].clone()), (json!([1600, 1000]), json!("window")));
    assert_eq!(got["path"], path.as_str());
    assert!(!app.window_capture.busy());
}

/// `shell.menus` lists every id `shell.menu` takes, and an unknown item
/// is refused naming them.
#[test]
fn shell_menus_lists_the_items_and_an_unknown_item_names_them() {
    let t = Temp::new("shell-menus");
    let mut app = app(&t);
    let mut api = Api::new();
    let all = call(&mut api, &mut app, m::SHELL_MENUS, json!({}));
    let rows = all["items"].as_array().unwrap();
    let item = |id: &str| rows.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("missing {id}"));
    for (menu, ids) in [
        ("File", &["maps", "open-source", "codex", "games"][..]),
        ("Level", &["lightmaps"][..]),
        ("Game", &["skulls", "playlists"][..]),
        ("Tag", &["tags"][..]),
        ("View", &["snap-grid"][..]),
        ("Tools", &["account"][..]),
    ] {
        for &id in ids {
            assert_eq!(item(id)["menu"], menu, "{id}");
        }
    }
    // The catalogue includes the admin-only Playlists, disabled when signed out.
    assert_eq!(item("playlists")["enabled"], false);
    assert_eq!(item("playlists")["why"], "Sign in to Live as an admin first");
    for id in ["new-playlist", "default-playlist", "open-playlist"] {
        assert!(rows.iter().all(|r| r["id"] != id), "unexpected {id}");
    }
    let file = call(&mut api, &mut app, m::SHELL_MENUS, json!({"menu": "file"}));
    let file = file["items"].as_array().unwrap();
    assert!(file.iter().all(|r| r["menu"] == "File") && file.iter().any(|r| r["id"] == "open-source"));
    let found = call(&mut api, &mut app, m::SHELL_MENUS, json!({"match": "grid"}));
    assert!(found["items"].as_array().unwrap().iter().any(|r| r["id"] == "snap-grid"));
    let e = api.call(&mut app, m::SHELL_MENU, json!({"item": "Nonsense"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert!(e.message.contains("open-source") && e.message.contains("account"), "{}", e.message);
    // The label in any case names the item; Account answers the Live status.
    let acct = call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "LIVE ACCOUNT"}));
    assert!(acct["result"].is_object(), "{acct}");
    // A file picker needs the window. New... asks in ick's own, so it opens.
    let e = api.call(&mut app, m::SHELL_MENU, json!({"item": "open-source"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "New..."}))["ran"], "new-map");
}

/// An agent opens both menus of the Play bar and reads what the bar says. It
/// picks a way there; a place is `device.target`'s, and linking no method's.
#[test]
fn an_agent_opens_and_reads_the_play_bar() {
    use crate::app::play_way::{Menu, Way};
    let t = Temp::new("shell-play-bar");
    let mut app = app(&t);
    let mut api = Api::new();
    for (item, menu) in [("play-ways", Menu::Ways), ("play-where", Menu::Places)] {
        assert_eq!(call(&mut api, &mut app, m::SHELL_MENU, json!({"item": item}))["opened"], item);
        assert_eq!(app.play_bar.opens, Some(menu));
    }
    let bar = call(&mut api, &mut app, m::SHELL_MENUS, json!({"match": "play"}))["play"].clone();
    assert_eq!(bar["words"], app.play_bar().words);
    assert_eq!(bar["place"], app.play_place());
    assert_eq!(bar["ways"].as_array().unwrap().len(), Way::ALL.len());

    let e = api.call(&mut app, m::SHELL_MENU, json!({"item": "play-where", "pick": "tv"})).unwrap_err();
    assert!(e.code == code::INVALID_PARAMS && e.message.contains("device.target"), "{}", e.message);
    let e = api.call(&mut app, m::SHELL_MENU, json!({"item": "play-ways", "pick": "fly"})).unwrap_err();
    assert!(e.message.contains("walk, round, watch, forge"), "{}", e.message);
    let e = api.call(&mut app, m::SHELL_MENU, json!({"item": "play-ways", "pick": "round"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "starting it needs the window");
}

/// `session.methods` narrows by prefix and words, and `brief` is one line
/// a method.
#[test]
fn session_methods_filters_by_prefix_and_word_with_one_line_help() {
    let t = Temp::new("methods-filter");
    let mut app = app(&t);
    let mut api = Api::new();
    let shell = call(&mut api, &mut app, m::METHODS, json!({"prefix": "shell."}));
    let shell = shell.as_array().unwrap();
    assert!(!shell.is_empty() && shell.iter().all(|d| d["name"].as_str().unwrap().starts_with("shell.")));
    let brief = call(&mut api, &mut app, m::METHODS, json!({"match": "NEW map", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert!(brief.iter().any(|d| d["name"] == "map.new"), "{brief:?}");
    for d in brief {
        assert!(d["params"].is_null() && d["help"].as_str().unwrap().chars().count() <= 140);
    }
    let all = call(&mut api, &mut app, m::METHODS, json!({}));
    assert!(all.as_array().unwrap().len() > brief.len());
}

/// `shell.front` reads the tab in front, `home` or a document, and brings
/// another forward as a click on the strip does: Home first in the list,
/// no tab closes, and the layout follows the tab.
#[test]
fn shell_front_reads_the_front_tab_and_brings_another_forward() {
    let t = Temp::new("shell-front");
    let mut app = app(&t);
    let mut api = Api::new();
    let front = |api: &mut Api, app: &mut App, params: Value| call(api, app, m::SHELL_FRONT, params);

    // The open level's tab is in front, and Home leads the list.
    let got = front(&mut api, &mut app, Value::Null);
    assert_eq!(got["front"], "map");
    assert_eq!(got["home"], false);
    assert_eq!(got["scope"], "level");
    assert_eq!(got["tool"], "scenario");
    assert_eq!(got["tabs"], json!(["home", "map"]));

    // A tag's tab is the disc's: opening it brings it forward.
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": "itmc"}));
    let got = front(&mut api, &mut app, json!({}));
    assert_eq!((got["front"].clone(), got["scope"].clone()), (json!(KIT), json!("disc")));
    assert_eq!(got["tabs"], json!(["home", "map", KIT]));

    // A document id brings its tab forward, with its own layout.
    let map = front(&mut api, &mut app, json!({"tab": "map"}));
    assert_eq!(
        (map["front"].clone(), map["scope"].clone(), map["tool"].clone()),
        (json!("map"), json!("level"), json!("scenario"))
    );
    let kit = front(&mut api, &mut app, json!({"tab": KIT}));
    assert_eq!((kit["front"].clone(), kit["tool"].clone()), (json!(KIT), json!("tags")));

    // Home closes nothing; `shell.tabs` says it is in front and has no
    // front document.
    let home = front(&mut api, &mut app, json!({"tab": "home"}));
    assert_eq!((home["front"].clone(), home["home"].clone()), (json!("home"), json!(true)));
    assert_eq!(home["tabs"], json!(["home", "map", KIT]));
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert_eq!((tabs["front"].clone(), tabs["home"].clone()), (Value::Null, json!(true)));
    assert_eq!(tabs["tabs"].as_array().unwrap().len(), 2);
    assert!(tabs["tabs"].as_array().unwrap().iter().all(|t| t["front"] == false));

    // A focus leaves Home: the document's tab is in front again.
    call(&mut api, &mut app, m::SHELL_FOCUS, json!({"doc": "map"}));
    let got = front(&mut api, &mut app, Value::Null);
    assert_eq!((got["front"].clone(), got["home"].clone()), (json!("map"), json!(false)));
    assert_eq!(app.scope(), crate::app::shell::Scope::Level);

    // A tab that is not open is refused by name, and the front stays.
    let unknown = api.call(&mut app, m::SHELL_FRONT, json!({"tab": "forge"})).unwrap_err();
    assert_eq!(unknown.code, code::INVALID_PARAMS);
    assert!(unknown.message.contains("no tab"), "{}", unknown.message);
    assert_eq!(
        code_of(api.call(&mut app, m::SHELL_FRONT, json!({"tab": 2}))),
        code::INVALID_PARAMS
    );
    assert_eq!(front(&mut api, &mut app, Value::Null)["front"], "map");
}

/// `shell.dialogs` lists each dialog and `shell.dialog` opens and closes
/// it, as its menu item and its Cancel do.
#[test]
fn shell_dialogs_open_and_close_each_dialog() {
    let t = Temp::new("shell-dialogs");
    let mut app = app(&t);
    let mut api = Api::new();
    let listed = call(&mut api, &mut app, m::SHELL_DIALOGS, json!({}));
    let ids: Vec<&str> = listed["dialogs"].as_array().unwrap().iter().map(|d| d["id"].as_str().unwrap()).collect();
    for id in ["play-setup", "command-bar", "new-map", "new-asset", "imports", "new-tag", "scenarios", "open-package", "about"] {
        assert!(ids.contains(&id), "{id} in {ids:?}");
    }
    assert!(!ids.contains(&"lightmaps"), "Lightmaps is the World's Bake section, not a dialog");
    assert!(ids.contains(&"bring"));
    let copy = json!({"id":"bring","fields":{"tag":"weap:rifle","copy":true}});
    assert_eq!(call(&mut api, &mut app, m::SHELL_DIALOG, copy)["open"], true);
    let bad = api.call(&mut app, m::SHELL_DIALOG, json!({"id":"bring","fields":{"tag":"weap:rifle","write":true}}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
    let draft = app.patch_state.bring.as_ref().unwrap();
    assert_eq!(draft.text, "rifle_copy");
    assert!(draft.copy && draft.preview.is_none());
    let take = json!({"id":"bring","fields":{"tag":"weap:rifle","text":"lockout","count":true}});
    call(&mut api, &mut app, m::SHELL_DIALOG, take);
    let draft = app.patch_state.bring.as_ref().unwrap();
    assert_eq!(draft.text, "lockout");
    assert!(!draft.copy && draft.preview.is_some());
    call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id":"bring","open":false}));
    assert!(app.patch_state.bring.is_none());
    for id in ["new-map", "new-asset", "imports", "new-tag"] {
        let opened = call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id": id}));
        assert_eq!(opened["open"], true, "{id}");
        assert!(app.dialog_open(id), "{id}");
        let closed = call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id": id, "open": false}));
        assert_eq!(closed["open"], false, "{id}");
        assert!(!app.dialog_open(id), "{id}");
    }
    let preset = json!({"id":"command-bar","fields":{"query":"#warthog"}});
    let shown = call(&mut api, &mut app, m::SHELL_DIALOG, preset);
    assert_eq!(shown["open"], true);
    assert_eq!(app.dialogs.command_query.as_deref(), Some("#warthog"));
    let bad = api.call(&mut app, m::SHELL_DIALOG, json!({"id":"command-bar","fields":{"mode":"open"}}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
    assert_eq!(app.dialogs.command_query.as_deref(), Some("#warthog"));
    call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id":"command-bar","open":false}));
    assert!(!app.dialog_open("command-bar"));
    assert_eq!(app.dialogs.command_query, None);
    // New map opens with its fields set.
    call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id": "new-map", "fields": {"name": "Hill", "starter": "empty"}}));
    let form = app.dialogs.new_map.clone().unwrap();
    assert_eq!((form.title.as_str(), form.template), ("Hill", "empty"));
    // Open can be drawn in shell.capture with the query in place.
    call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id": "new-map", "open":false}));
    let open = json!({"id":"scenarios","fields":{"query":"zanzibar"}});
    assert_eq!(call(&mut api, &mut app, m::SHELL_DIALOG, open)["open"], true);
    assert_eq!(app.dialogs.open_query.as_deref(), Some("zanzibar"));
    let invalid = json!({"id":"scenarios","fields":{"query":false}});
    assert_eq!(code_of(api.call(&mut app, m::SHELL_DIALOG, invalid)), code::INVALID_PARAMS);
    assert_eq!(app.dialogs.open_query.as_deref(), Some("zanzibar"));
    let mut windowed = Api::new();
    windowed.window = true;
    assert_eq!(call(&mut windowed, &mut app, m::SHELL_DIALOG, json!({"id": "open-package"}))["open"], true);
    assert!(!app.dialog_open("scenarios"));
    // Both the window and shell.capture draw the About dialog.
    assert_eq!(call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id": "about"}))["open"], true);
    assert_eq!(call(&mut windowed, &mut app, m::SHELL_DIALOG, json!({"id": "about"}))["open"], true);
    assert!(app.dialog_open("about"));
    // An unknown id names the dialogs.
    let unknown = api.call(&mut app, m::SHELL_DIALOG, json!({"id": "nope"})).unwrap_err();
    assert_eq!(unknown.code, code::INVALID_PARAMS);
    assert!(unknown.message.contains("new-map"), "{}", unknown.message);
}

/// Each tool is a page of the strip (docs/apps/studio/frame.md, "Tool
/// pages"): `shell.dialog {id}` and `shell.open {page}` open its one tab,
/// a second open brings the same tab forward, and `shell.dialog {id,
/// open: false}` closes it.
#[test]
fn shell_dialog_and_open_bring_each_tool_page_forward() {
    use crate::app::shell::{LinkPage, Page, TOOL_PAGES};
    let t = Temp::new("shell-tool-pages");
    let mut app = app(&t);
    let mut api = Api::new();
    for page in TOOL_PAGES {
        let id = page.key();
        let opened = call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id": id}));
        assert_eq!(opened["open"], true, "{id}");
        assert_eq!(app.front_page(), Page::Link(page), "{id}");
        call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "tags"}));
        let again = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": id}));
        assert_eq!(again["page"], id, "{id}");
        assert_eq!(app.strip_pages().into_iter().filter(|p| *p == Page::Link(page)).count(), 1, "{id}: one tab");
        let closed = call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id": id, "open": false}));
        assert_eq!(closed["open"], false, "{id}");
        assert!(!app.link_page_open(page), "{id}");
    }
    assert!(LinkPage::ALL.iter().filter(|p| p.is_tool()).count() == TOOL_PAGES.len());
}

#[test]
fn old_change_page_keys_open_the_package_or_history() {
    use crate::app::shell::{LinkPage, Page};

    let t = Temp::new("shell-change-page-keys");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let mut api = Api::new();
    for key in ["packages", "changes", "patches", "pkg:scratch"] {
        app.open_page("history").unwrap();
        call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": key}));
        assert_eq!(app.front_page(), Page::Doc(Doc::Package), "{key}");
        assert_eq!(app.package_document.id(), Some("scratch"));
    }
    assert!(!app.data_root().join(::workspace::PACKAGES_DIR).join("scratch").exists());
    for key in ["git", "review", "history"] {
        let opened = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": key}));
        assert_eq!(opened["page"], "history");
        assert_eq!(app.front_page(), Page::Link(LinkPage::History), "{key}");
    }
    assert_eq!(app.strip_pages().iter().filter(|&&page| page == Page::Link(LinkPage::History)).count(), 1);
    app.show_home();
    call(&mut api, &mut app, m::SHELL_PANEL, json!({"panel": "review"}));
    assert_eq!(app.front_page(), Page::Link(LinkPage::History));
    call(&mut api, &mut app, m::SHELL_PANEL, json!({"panel": "patches"}));
    assert_eq!(app.front_page(), Page::Link(LinkPage::Session));
}

/// Skulls, Campaigns, Game content, Playlists and the rules script are
/// tabs of their own, one of each, each opened by its key with nothing in
/// it; `shell.focus` takes a tab as `doc` or as `tab`.
#[test]
fn every_rules_entry_is_a_tab_of_its_own() {
    let t = Temp::new("shell-setup-tabs");
    let mut app = app(&t);
    let keys = ["skulls", "campaigns", "game-content", "playlists", "rules"];
    for key in keys {
        app.open_page(key).unwrap();
        let front = app.front_doc().expect("a tab in front");
        assert_eq!(app.doc_key(front), key);
        assert_eq!(app.front_page(), crate::app::shell::Page::Doc(front));
        app.open_page(key).unwrap();
        assert_eq!(app.tabs().iter().filter(|t| app.doc_key(t.doc) == key).count(), 1, "{key} twice is one tab");
    }
    let strip: Vec<String> = app.strip_pages().into_iter().map(|p| app.page_key(p)).collect();
    for key in keys {
        assert!(strip.iter().any(|k| k == key), "{key} is on the strip: {strip:?}");
    }
    assert_eq!(app.doc_title(Doc::GameContent), "Game content");
    assert_eq!(app.doc_id(Doc::Skulls), "skulls");
    // Closed, a tab leaves the strip; the menu row brings it back.
    app.dispatch(Action::CloseDoc(Doc::Campaigns));
    assert!(!app.tabs().iter().any(|t| t.doc == Doc::Campaigns));
    app.dispatch(Action::OpenPage("campaigns".into()));
    assert_eq!(app.front_doc(), Some(Doc::Campaigns));
    let mut api = Api::new();
    let none = api.call(&mut app, m::SHELL_FOCUS, json!({})).unwrap_err();
    assert_eq!(none.code, code::INVALID_PARAMS);
    let by_tab = call(&mut api, &mut app, m::SHELL_FOCUS, json!({"tab": "skulls"}));
    let by_doc = call(&mut api, &mut app, m::SHELL_FOCUS, json!({"doc": "skulls"}));
    assert_eq!(by_tab["front"], by_doc["front"]);
}

/// Each Game setup tab keeps its own edits and mark: edit Skulls, visit
/// Campaigns, edit and save the campaign, and Skulls comes back with the
/// same unsaved set.
#[test]
fn skulls_stay_dirty_across_a_campaign_save() {
    use crate::app::game_setup::skulls::SkullsEdit;
    let t = Temp::new("shell-setup-dirty");
    let mut app = app(&t);
    let mut api = Api::new();
    app.open_page("skulls").unwrap();
    app.game_setup.skulls.apply(SkullsEdit::Name("Changed".into())).unwrap();
    assert!(app.doc_dirty(Doc::Skulls));
    assert!(!app.doc_dirty(Doc::Campaigns));
    app.open_page("campaigns").unwrap();
    call(&mut api, &mut app, m::CAMPAIGN_EDIT, json!({"add": {"game": "halo1", "map": "a10"}}));
    assert!(app.doc_dirty(Doc::Campaigns));
    call(&mut api, &mut app, m::PACKAGE_NEW, json!({"id": "c", "name": "c"}));
    call(&mut api, &mut app, m::CAMPAIGN_SAVE, json!({"package": "c"}));
    assert!(!app.doc_dirty(Doc::Campaigns));
    assert_eq!(app.front_doc(), Some(Doc::Campaigns));
    app.open_page("skulls").unwrap();
    assert_eq!(app.front_doc(), Some(Doc::Skulls));
    assert!(app.doc_dirty(Doc::Skulls), "the skull set's edits wait in its own tab");
    let list = call(&mut api, &mut app, m::SKULLS_LIST, json!({}));
    assert_eq!(list["name"], "Changed", "{list}");
}

#[test]
fn shell_panel_opens_connections_or_a_conversation_without_sending() {
    let t = Temp::new("shell-panel-assistant");
    let mut app = app(&t);
    let mut api = Api::new();
    let fake = crate::assistant::tests::Fakes::install(&mut app);
    let id = app.assistant_new();
    app.assistant.shown = None;
    call(&mut api, &mut app, m::SHELL_PANEL, json!({"panel":"assistant","connections":true}));
    assert!(app.assistant.connect);
    for bad in [
        json!({"panel":"assistant","conversation":"unknown"}),
        json!({"panel":"assistant","connections":true,"conversation":id}),
        json!({"panel":"console","connections":true}),
    ] {
        assert_eq!(api.call(&mut app, m::SHELL_PANEL, bad).unwrap_err().code, code::INVALID_PARAMS);
        assert!(app.assistant.connect);
    }
    call(&mut api, &mut app, m::SHELL_PANEL, json!({"panel":"assistant","conversation":id}));
    assert!(!app.assistant.connect);
    assert_eq!(app.assistant.shown, Some(id));
    assert!(fake.sent().is_empty());
}

/// `shell.panel {panel: "outliner"}` chooses the open level's Outliner
/// tab, and is refused in editor words with none open.
#[test]
fn shell_panel_outliner_chooses_the_scenarios_outliner_tab() {
    use crate::app::level_tab::LevelTab;
    let t = Temp::new("shell-panel-outliner");
    let mut app = app(&t);
    let mut api = Api::new();
    app.choose_level_tab(LevelTab::Environment);
    call(&mut api, &mut app, m::SHELL_PANEL, json!({"panel": "outliner"}));
    assert_eq!(app.level_tab(), Some(LevelTab::Outliner));
    let mut blank = App::new();
    let why = api.call(&mut blank, m::SHELL_PANEL, json!({"panel": "outliner"})).unwrap_err();
    assert_eq!(why.code, code::REFUSED);
    assert!(why.message.starts_with("Open a level first"), "{}", why.message);
}

/// Every Modes page row is a tab from `shell.menu`: Game types (and the
/// old id Game variants, which names it), Skulls, Campaigns and the game
/// type page; Game content's title, key and mark are its own. Playlists
/// are a Live admin's row, off for anyone else.
#[test]
fn shell_menu_opens_every_rules_row_as_a_tab() {
    let t = Temp::new("shell-menu-rules");
    let mut app = app(&t);
    let mut api = Api::new();
    for (id, key) in [
        ("game-modes", "game-content"),
        ("skulls", "skulls"),
        ("campaigns", "campaigns"),
        ("rules-script", "rules"),
    ] {
        call(&mut api, &mut app, m::SHELL_MENU, json!({"item": id}));
        let front = app.front_doc().unwrap_or_else(|| panic!("{id}: a tab in front"));
        assert_eq!(app.doc_key(front), key, "{id}");
    }
    assert_eq!(app.doc_title(Doc::GameContent), "Game content");
    assert!(!app.doc_dirty(Doc::GameContent));
    call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "game-variants"}));
    assert_eq!(app.front_doc(), Some(Doc::GameContent));
    assert_eq!(app.tabs().iter().filter(|t| t.doc == Doc::GameContent).count(), 1);
    // Closed, Game content leaves the strip and its hold.
    app.dispatch(Action::CloseDoc(Doc::GameContent));
    assert!(!app.game_setup.hub && !app.tabs().iter().any(|t| t.doc == Doc::GameContent));
}

/// The game type page is one tab keyed by its game type; another game
/// type replaces the script through the editor's dirty check.
#[test]
fn the_game_type_page_is_keyed_by_its_game_type() {
    use crate::app::game_setup::game_type::Lens;
    let t = Temp::new("shell-game-type");
    let mut app = app(&t);
    let first = crate::app::rules_edit::starters()[0].0.clone();
    let key = format!("game-type:{first}");
    app.open_page(&key).unwrap();
    assert_eq!(app.front_doc(), Some(Doc::Rules));
    assert_eq!(app.doc_key(Doc::Rules), key);
    app.open_page(&key).unwrap();
    assert_eq!(app.tabs().iter().filter(|t| t.doc == Doc::Rules).count(), 1);
    // A changed script marks the tab, and another game type waits on it.
    let text = format!("{}\n", app.rules.text);
    app.rules.set_text(text);
    assert!(app.game_type_dirty(Lens::Rules) && app.doc_dirty(Doc::Rules));
    app.open_page("game-type:Firefight (built in)").unwrap();
    assert_eq!(app.doc_key(Doc::Rules), key, "waits on Save, Discard or Cancel");
    assert!(app.rules.replacing.is_some());
}

/// A request for another game type over an edited script is held whole:
/// the lens and the page stay until the script's question is answered.
/// Cancel puts back the page and lens; Discard opens the request on the
/// lens it asked for. A closed edited script reopens to ask.
#[test]
fn a_game_type_request_waits_whole_on_the_scripts_question() {
    use crate::app::game_setup::game_type::Lens;
    use crate::app::rules_edit::Resolve;
    let t = Temp::new("shell-game-type-held");
    let mut app = app(&t);
    let first = crate::app::rules_edit::starters()[0].0.clone();
    app.open_page(&format!("game-type:{first}")).unwrap();
    let text = format!("{}\n", app.rules.text);
    app.rules.set_text(text);
    app.open_page("skulls").unwrap();
    // The edited script's tab was closed: its text stays.
    app.rules.opened = false;

    let open = app.game_type_open("Firefight (built in)", None, Lens::Presets, false).unwrap();
    assert!(!open, "waits on Save, Discard or Cancel");
    assert_eq!(app.front_doc(), Some(Doc::Rules), "the edited script reopens to ask");
    assert!(app.rules.opened && app.rules.replacing.is_some());
    assert_eq!(app.game_setup.game_type.lens, Lens::Rules, "the lens waits with the request");
    assert_eq!(app.rules.title, first);

    app.rules_resolve(Resolve::Cancel).unwrap();
    assert_eq!(app.front_doc(), Some(Doc::Skulls), "Cancel puts back the page");
    assert_eq!((app.game_setup.game_type.lens, app.rules.title.clone()), (Lens::Rules, first.clone()));
    assert!(app.game_setup.game_type.held.is_none() && app.rules.dirty());

    app.game_type_open("Firefight (built in)", None, Lens::Presets, false).unwrap();
    app.rules_resolve(Resolve::Discard).unwrap();
    assert_eq!(app.rules.title, "Firefight (built in)");
    assert_eq!(app.game_setup.game_type.lens, Lens::Presets, "the request opens on its lens");
    assert_eq!(app.front_doc(), Some(Doc::Rules));
    assert!(app.game_setup.game_type.held.is_none());
}

/// Game content's rows follow its filter and search: an origin keeps its
/// own rows, a search the rows with every word, and both together.
#[test]
fn game_content_shows_the_rows_its_filter_and_search_keep() {
    use crate::app::game_setup::game_content::Origin;
    let t = Temp::new("shell-content-filter");
    let mut app = app(&t);
    app.open_page("game-content").unwrap();
    let all = app.game_content_shown();
    assert!(all.iter().any(|r| r.origin == Origin::BuiltIn), "the built-in game types are listed");
    app.dispatch(Action::GameSetup(crate::app::game_setup::SetupAction::ContentOrigin(Some(Origin::Example))));
    let examples = app.game_content_shown();
    assert!(examples.iter().all(|r| r.origin == Origin::Example));
    assert!(examples.len() < all.len());
    app.dispatch(Action::GameSetup(crate::app::game_setup::SetupAction::ContentOrigin(None)));
    app.game_setup.content_query = "no row is called this".into();
    assert!(app.game_content_shown().is_empty());
    let first = all[0].title.clone();
    app.game_setup.content_query = first.to_lowercase();
    assert!(app.game_content_shown().iter().all(|r| r.matches(&first)));
    app.open_page("game-content:example").unwrap();
    assert_eq!(app.game_setup.content_origin, Some(Origin::Example), "the address names the origin");
}

/// A tab that holds its own edits closes through the one unsaved-edits
/// list: Cancel keeps it, Discard drops the edits and closes it.
#[test]
fn closing_a_dirty_setup_tab_asks_first() {
    use crate::app::Answer;
    use crate::app::game_setup::skulls::SkullsEdit;
    use crate::app::pending_edits::PendingEdit;
    let t = Temp::new("shell-setup-close");
    let mut app = app(&t);
    app.open_page("skulls").unwrap();
    app.game_setup.skulls.apply(SkullsEdit::Name("Changed".into())).unwrap();
    app.dispatch(Action::CloseDoc(Doc::Skulls));
    assert_eq!(app.pending_list().map(|l| l.edits.clone()), Some(vec![PendingEdit::Doc(Doc::Skulls)]));
    app.resolve(Answer::Cancel);
    assert!(app.tabs().iter().any(|t| t.doc == Doc::Skulls) && app.doc_dirty(Doc::Skulls));
    app.dispatch(Action::CloseDoc(Doc::Skulls));
    app.resolve(Answer::Discard);
    assert!(!app.tabs().iter().any(|t| t.doc == Doc::Skulls));
    assert!(!app.doc_dirty(Doc::Skulls), "Discard dropped the set's edits");
    // A clean tab closes at once.
    app.open_page("campaigns").unwrap();
    app.dispatch(Action::CloseDoc(Doc::Campaigns));
    assert!(app.pending_list().is_none() && !app.tabs().iter().any(|t| t.doc == Doc::Campaigns));
}

/// Every Content row runs from `shell.menu`: the rows of the open
/// scenario are refused in editor words with none open, and a row that
/// opens a dialog opens it.
#[test]
fn shell_menu_runs_the_content_rows_that_had_no_id() {
    let t = Temp::new("shell-menu-content");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "imports"}));
    assert!(app.dialog_open("imports"));
    // Lightmaps brings the World's Light tool on the map's lightmaps
    // section: a shipped map is not baked, so it is how its baked light is
    // drawn (`bounce`, `App::lightmaps_section`).
    call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "lightmaps"}));
    assert_eq!(app.level_tab(), Some(crate::app::level_tab::LevelTab::Lighting));
    assert!(app.light_bake_custom_map().is_none(), "the test's level is a shipped map");
    assert_eq!(app.env_tab.now, "bounce");
    assert!(app.lightmaps_shown());
    call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "games"}));
    assert_eq!(app.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::Games));
    assert_eq!(app.page_key(app.front_page()), "games");
    let mut blank = App::new();
    let why = api.call(&mut blank, m::SHELL_MENU, json!({"item": "engine-patches"})).unwrap_err();
    assert_eq!(why.code, code::REFUSED);
    assert!(why.message.starts_with("Open a level first"), "{}", why.message);
    let front = app.front_page();
    call(&mut api, &mut app, m::SHELL_MENU, json!({"item": "maps"}));
    assert!(app.dialog_open("scenarios"));
    assert_eq!(app.front_page(), front);
    call(&mut api, &mut app, m::SHELL_DIALOG, json!({"id":"scenarios","open":false}));
    assert!(!app.dialog_open("scenarios"));
    call(&mut api, &mut app, m::SHELL_MENU, json!({"item":"new-sound"}));
    assert_eq!(app.dialogs.new_map.as_ref().unwrap().route, 3);
    assert_eq!(app.front_page(), front);
}

#[test]
fn the_console_takes_a_draft_without_a_game_or_a_terminal_command() {
    let mut app = App::new();
    let mut api = Api::new();
    call(&mut api, &mut app, m::SHELL_PANEL, json!({"panel":"console","query":"(object_"}));
    assert_eq!(app.dialogs.game_query.as_deref(), Some("(object_"));
    for params in [json!({"panel":"jobs","query":"x"}), json!({"panel":"console","query":"a\nb"})] {
        assert_eq!(code_of(api.call(&mut app, m::SHELL_PANEL, params)), code::INVALID_PARAMS);
    }
    assert_eq!(app.dialogs.game_query.as_deref(), Some("(object_"));
}

#[test]
fn shell_panel_opens_each_footer_drawer_without_changing_scope() {
    use crate::app::frame::Drawer;
    let check = |app: &mut App| {
        let mut api = Api::new();
        app.show_home();
        let scope = app.scope();
        for d in Drawer::ALL {
            let id = if d == Drawer::Review { "review-drawer" } else { d.id() };
            call(&mut api, app, m::SHELL_PANEL, json!({"panel": id}));
            assert!(app.home_front(), "{d:?} stays under Home");
            assert_eq!(app.frame.drawer, Some(d));
            assert_eq!(app.scope(), scope);
        }
    };
    check(&mut App::new());
    // With no other page, the Home fallback would hide a change of focus.
    let t = Temp::new("shell-drawers");
    check(&mut app(&t));
}

#[test]
fn shell_capture_opens_a_menu_in_the_capture_only() {
    let t = Temp::new("capture-menu");
    let mut app = app(&t);
    let mut api = Api::new();
    // The menu row has none of these.
    for menu in ["unknown", "rules", "maps", "modes", "assets"] {
        let invalid = api.call(&mut app, m::SHELL_CAPTURE, json!({"menu": menu}));
        assert_eq!(code_of(invalid), code::INVALID_PARAMS, "{menu}");
    }
    let mixed = api.call(&mut app, m::SHELL_CAPTURE, json!({"menu":"file","components":"compact"}));
    assert_eq!(code_of(mixed), code::INVALID_PARAMS);
    for name in ["file", "Level", "tools", "help", "closed"] {
        let mut args = json!({"size":[900,640],"out":t.path("menu.png")});
        if name != "closed" {
            args["menu"] = json!(name);
        }
        let got = match api.call(&mut app, m::SHELL_CAPTURE, args) {
            Ok(v) => v,
            Err(e) if e.code == code::NO_GPU => return,
            Err(e) => panic!("{e}"),
        };
        let popup = got["windows"].as_array().unwrap().iter()
            .any(|w| w["name"].as_str().unwrap().starts_with("##Popup"));
        assert_eq!(popup, name != "closed", "{name}: {}", got["windows"]);
    }
}

#[test]
fn shell_capture_draws_the_native_component_catalogue_without_touching_a_document() {
    let t = Temp::new("component-gallery");
    let mut app = app(&t);
    let mut api = Api::new();
    let scope = app.scope();
    for args in [
        json!({"components":"invalid"}),
        json!({"components":"compact","menu":"rules"}),
        json!({"components":"comfortable","menu":"file"}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::SHELL_CAPTURE, args)), code::INVALID_PARAMS);
    }
    for density in ["comfortable", "compact"] {
        let args = json!({"size":[900,640], "out":t.path("controls.png"), "components":density});
        let got = match api.call(&mut app, m::SHELL_CAPTURE, args) {
            Ok(v) => v,
            Err(e) if e.code == code::NO_GPU => return,
            Err(e) => panic!("{e}"),
        };
        assert!(got["windows"].as_array().unwrap().iter()
            .any(|w| w["name"].as_str().unwrap().contains("studio-components")), "{got}");
        assert_eq!(app.scope(), scope);
    }
}

/// `shell.tabs` only reads: it reports the body the last frame drew (none
/// before one), and calling it changes nothing. `shell.open {page}` opens
/// a page by its tab id.
#[test]
fn shell_tabs_only_reads_and_open_page_opens_by_id() {
    let t = Temp::new("shell-page");
    let mut app = app(&t);
    let mut api = Api::new();
    let first = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert!(first["body"].is_null(), "{first}");
    assert_eq!(call(&mut api, &mut app, m::SHELL_TABS, Value::Null), first);
    assert!(app.frame.body_drawn.is_none());
    app.frame.body_drawn = Some("dock");
    assert_eq!(call(&mut api, &mut app, m::SHELL_TABS, Value::Null)["body"], "dock");

    let home = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "home"}));
    assert_eq!(home["home"], true, "{home}");
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert_eq!((tabs["home"].clone(), tabs["front"].clone()), (json!(true), Value::Null));

    let map = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "map"}));
    assert_eq!(map["tab"]["doc"], "map", "{map}");
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert_eq!((tabs["home"].clone(), tabs["front"].clone()), (json!(false), json!("map")));

    let unknown = api.call(&mut app, m::SHELL_OPEN, json!({"page": "nowhere"})).unwrap_err();
    assert_eq!(unknown.code, code::INVALID_PARAMS);
    let mixed = api.call(&mut app, m::SHELL_OPEN, json!({"page": "map", "tag": "itmc"})).unwrap_err();
    assert_eq!(mixed.code, code::INVALID_PARAMS);
}

/// `shell.tabs` reports Home, which closes, then World, which is pinned, and
/// each tab's stable `key`. World never
/// closes, the scenario closes as `map`.
#[test]
fn shell_tabs_describes_the_frame_and_world_never_closes() {
    let t = Temp::new("shell-frame");
    let mut app = app(&t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "map"}));
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    let frame = &tabs["frame"];
    assert_eq!(frame["strip"][0], json!({"key": "home", "title": "Home", "pinned": false, "front": false}), "{tabs}");
    assert_eq!(frame["strip"][1], json!({"key": "world", "title": "World", "pinned": true, "front": true}), "{tabs}");
    assert_eq!((frame["front"].clone(), frame["body"].clone()), (json!("world"), json!("dock")));
    assert!(frame["drawn"].is_null() && frame["agrees"].is_null());
    assert_eq!(frame["mismatches"]["count"], 0);
    let map = tabs["tabs"].as_array().unwrap().iter().find(|t| t["doc"] == "map").unwrap();
    assert_eq!(map["key"], "world");

    let refused = api.call(&mut app, m::SHELL_CLOSE, json!({"doc": "world"})).unwrap_err();
    assert_eq!(refused.code, code::REFUSED);
    assert!(refused.message.contains("pinned"), "{}", refused.message);
    assert!(app.tabs().iter().any(|t| t.doc == Doc::Map));
}

/// `shell.open {page}` opens every page the menus open, by its key, as the
/// menu row does (`App::open_page`): one of each, in front, with no game,
/// headset, screen or HUD; `shell.tabs` stays a pure read throughout; and
/// `shell.close` with a link page's key gives the front back to World
/// (docs/apps/studio/frame.md, "Pages and focus").
#[test]
fn shell_open_page_opens_each_page_once_and_close_gives_the_front_back() {
    let t = Temp::new("shell-pages");
    let mut app = app(&t);
    // Playlists are a Live admin's.
    app.live_account = crate::app::live_account::tests::admin();
    let mut api = Api::new();
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "world"}));
    let links = [
        "games", "session", "rendering", "objects", "devices", "pose", "mocap", "extract", "vr", "strings", "fonts", "controls", "films",
        "guide", "history", "make",
    ];
    let documents = ["ui", "hud", "playlists", "rules", "skulls", "campaigns", "game-content"];
    for page in ["home"].into_iter().chain(links).chain(documents) {
        for _ in 0..2 {
            let opened = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": page}));
            assert_eq!(opened["page"], page, "{opened}");
            assert_eq!(opened["frame"]["front"], page, "{opened}");
        }
        let first = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
        assert_eq!(call(&mut api, &mut app, m::SHELL_TABS, Value::Null), first, "{page}: a pure read");
        let strip = first["frame"]["strip"].as_array().unwrap();
        assert_eq!(strip.iter().filter(|p| p["key"] == page).count(), 1, "{page}: one of it, {strip:?}");
        assert_ne!(first["frame"]["body"], "dock", "{page}: {first}");
        assert!(strip.iter().all(|p| p["key"] != "tags"), "Tags belong to the Library");
        call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "world"}));
    }

    for page in links {
        call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": page}));
        let closed = call(&mut api, &mut app, m::SHELL_CLOSE, json!({"page": page}));
        assert_eq!((closed["closed"].clone(), closed["page"].clone()), (json!(true), json!("world")), "{closed}");
    }
    for page in documents {
        call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": page}));
        let closed = call(&mut api, &mut app, m::SHELL_CLOSE, json!({"tab": page}));
        assert_eq!(closed["closed"], true, "{closed}");
        let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
        assert_eq!(tabs["frame"]["front"], "world", "{tabs}");
    }
    let unknown = api.call(&mut app, m::SHELL_OPEN, json!({"page": "engine"})).unwrap_err();
    assert_eq!(unknown.code, code::INVALID_PARAMS);
}

#[test]
fn studio_tour_covers_the_page_and_dialog_registries() {
    use crate::app::dialogs::DIALOGS;
    use crate::app::game_setup::game_content::Origin;
    use crate::app::guide::{self, Shelf};
    use crate::app::shell::{LEVEL_PAGES, LinkPage, SHELL_PAGE_KEYS, TOOL_DOCS};
    use std::collections::BTreeSet;

    let steps: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../tools/xtask/src/studio-tour.json"
    ))
    .unwrap();
    let has_call = |step: &Value, method: &str, field: &str, expected: &str| {
        step["calls"].as_array().unwrap().iter().any(|call| {
            call[0] == method && call[1][field] == expected
        })
    };
    let opens_page = |page: &str| {
        steps.iter().any(|step| step["page"] == page && has_call(step, m::SHELL_OPEN, "page", page))
    };
    let mut missing = BTreeSet::new();
    for key in LinkPage::ALL.into_iter().map(LinkPage::key)
        .chain(TOOL_DOCS.into_iter().filter_map(Doc::tool_id))
        .chain(SHELL_PAGE_KEYS.iter().copied())
        .chain(LEVEL_PAGES.iter().map(|(key, _)| *key))
    {
        if !opens_page(key) {
            missing.insert(format!("page {key}"));
        }
    }
    for (key, _) in LEVEL_PAGES {
        let page = format!("{key}:$level");
        if !opens_page(&page) {
            missing.insert(format!("page {page}"));
        }
    }
    for origin in Origin::ALL {
        let page = format!("game-content:{}", origin.word());
        if !opens_page(&page) {
            missing.insert(format!("page {page}"));
        }
    }
    let mut app = App::new();
    let mut api = Api::new();
    for page in [Shelf::Alone].into_iter().chain(Shelf::FOLDERS).flat_map(guide::pages) {
        let key = format!("guide:{page}");
        let reply = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": key}));
        assert_eq!(reply["page"], "guide", "{key} must open in the Guide page");
        if !opens_page(&key) {
            missing.insert(format!("page {key}"));
        }
    }
    for dialog in DIALOGS {
        if !steps.iter().any(|step| {
            step["dialog"] == dialog.id && has_call(step, m::SHELL_DIALOG, "id", dialog.id)
        }) {
            missing.insert(format!("dialog {}", dialog.id));
        }
    }
    for tool in crate::ui::world_tools() {
        if !steps.iter().any(|step| has_call(step, m::WORLD_TOOL, "tool", tool.id())) {
            missing.insert(format!("World tool {}", tool.id()));
        }
    }
    for menu in crate::ui::native_menu::menu_titles() {
        if !steps.iter().any(|step| step["capture"]["menu"] == menu.as_str()) {
            missing.insert(format!("menu {menu}"));
        }
    }
    assert!(missing.is_empty(), "add tour steps for {missing:?}");
}

/// `shell.command` is the bar's Enter (docs/apps/studio/assistant.md,
/// "The command pane"): a row that names the text runs and says which;
/// anything else is refused, or with `ask` asked of the assistant, in a new
/// conversation when none is shown, and its panel opens. The assistant's own tools may not use it.
#[test]
fn shell_command_runs_a_match_and_asks_the_assistant_anything_else() {
    let dir = Temp::new("shell-command");
    let mut app = app(&dir);
    let mut api = Api::new();
    // A match runs, as command.run runs it.
    let ran = call(&mut api, &mut app, m::SHELL_COMMAND, json!({"text": ">scene outliner"}));
    assert_eq!(ran["kind"], "panel", "{ran}");
    assert!(ran["ran"].as_str().is_some_and(|id| !id.is_empty()), "{ran}");
    assert_eq!(ran["result"]["panel"], "outliner");
    assert_eq!(app.level_tab(), Some(crate::app::level_tab::LevelTab::Outliner));
    assert!(app.assistant.shown.is_none(), "a match sends nothing");

    // Anything else is the assistant's: a new conversation, named in the answer.
    let text = "Make the grunts in this level more aggressive";
    let e = api.call(&mut app, m::SHELL_COMMAND, json!({"text": text})).unwrap_err();
    assert_eq!((e.code, e.data.unwrap()["why"].clone()), (code::REFUSED, json!("no_match")));
    assert!(app.assistant.shown.is_none(), "a miss alone sends nothing");
    let e = api.call(&mut app, m::SHELL_COMMAND, json!({"text": text, "ask": true})).unwrap_err();
    assert!(e.message.contains("no claude"), "with nobody to answer it says so: {}", e.message);
    let asked = crate::assistant::tests::Fakes::install(&mut app);
    app.assistant.shown = None;
    let sent = call(&mut api, &mut app, m::SHELL_COMMAND, json!({"text": text, "ask": true}));
    let id = sent["sent"]["conversation"].as_str().unwrap().to_owned();
    assert_eq!((sent["sent"]["new"].clone(), sent["sent"]["queued"].clone()), (json!(true), json!(0)));
    assert!(sent.get("ran").is_none());
    assert_eq!(app.assistant.shown.as_ref(), Some(&id));
    assert!(app.frame.assistant.front, "its panel opens");
    assert!(asked.sent()[0].starts_with(text));
    // The next goes to the same one, after the first.
    let again = call(&mut api, &mut app, m::SHELL_COMMAND, json!({"text": "and give them plasma pistols", "ask": true}));
    assert_eq!((again["sent"]["conversation"].as_str(), again["sent"]["new"].clone()), (Some(id.as_str()), json!(false)));
    assert_eq!(again["sent"]["queued"], 1);

    // Nothing to route, or a question that waits for the owner, is refused.
    assert_eq!(code_of(api.call(&mut app, m::SHELL_COMMAND, json!({"text": "  "}))), code::INVALID_PARAMS);
    app.assistant_ask(&id, "Bash", json!({"command": "ls"}), None).unwrap();
    let e = api.call(&mut app, m::SHELL_COMMAND, json!({"text": "carry on", "ask": true})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(e.data.unwrap()["why"], "needs_you");

    // The assistant's tools: the owner's bar would send to itself.
    let e = crate::api::scope::chat_call_refusal(&agent_proto::Request::new(1, m::SHELL_COMMAND, json!({"text": text})))
        .expect("refused for the assistant");
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(e.data.unwrap()["why"], "owner_bar");
    // And the bar never lists itself as a method row.
    let rows = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query": "> shell.command"}));
    assert!(!rows["entries"].as_array().unwrap().iter().any(|r| r["id"] == "method:shell.command"));
}

/// Home comes first in front, behind a level or alone, and closes by any of its names.
#[test]
fn home_is_first_and_every_shell_close_closes_it() {
    let t = Temp::new("home-tab");
    let mut app = app(&t);
    let mut api = Api::new();
    let strip = |v: &Value| -> Vec<String> {
        v["frame"]["strip"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap().to_owned()).collect()
    };

    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert_eq!((tabs["frame"]["front"].clone(), tabs["home"].clone()), (json!("world"), json!(false)));
    assert_eq!(strip(&tabs)[0], "home");

    let opened = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "home"}));
    assert_eq!((opened["page"].clone(), opened["home"].clone(), opened["front"].clone()), (json!("home"), json!(true), Value::Null));
    assert!(app.session.is_open(), "Home leaves the level open");
    let tabs = call(&mut api, &mut app, m::SHELL_TABS, Value::Null);
    assert_eq!((tabs["front"].clone(), tabs["home"].clone()), (Value::Null, json!(true)));
    assert_eq!(tabs["frame"]["strip"][0], json!({"key":"home","title": "Home","front":true,"pinned":false}));
    for arg in [json!({"page":"home"}), json!({"tab":"home"}), json!({"doc":"home","discard":true})] {
        let closed = call(&mut api, &mut app, m::SHELL_CLOSE, arg);
        assert_eq!((closed["closed"].clone(), strip(&closed).contains(&"home".to_owned())), (json!(true), false));
        assert_eq!(call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "home"}))["page"], "home");
    }
    let reopened = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "home"}));
    assert_eq!(reopened["page"], "home");
    assert_eq!(strip(&reopened), strip(&tabs));

    // Alone: the window is empty.
    let mut blank = App::new();
    let tabs = call(&mut api, &mut blank, m::SHELL_TABS, Value::Null);
    assert_eq!((strip(&tabs), tabs["home"].clone()), (vec!["home".to_owned()], json!(true)));
    let closed = call(&mut api, &mut blank, m::SHELL_CLOSE, json!({"page": "home"}));
    assert_eq!((closed["closed"].clone(), strip(&closed)), (json!(true), Vec::<String>::new()));
}

/// `shell.open {page: "tags"}` and `shell.panel` name the Library: it
/// shows, the page in front stays, and the answer carries `library`.
/// `scenario-tags` and `map-tags` also set the scope, and need a level.
#[test]
fn shell_open_tags_shows_the_library_and_keeps_the_front() {
    let t = tabbed::Temp::new("shell-library");
    let mut app = tabbed::app(&t.0);
    let mut api = Api::new();
    app.close_library();
    assert!(!app.library_open());
    let front = call(&mut api, &mut app, m::SHELL_TABS, Value::Null)["frame"]["front"].clone();

    let v = call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "tags"}));
    assert_eq!(v["library"]["open"], true, "{v}");
    assert_eq!(v["page"], front, "the Library is no page: the front stays");
    assert!(app.frame.library.focus, "its search takes the keys");
    let keys: Vec<String> = v["frame"]["strip"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap().to_owned()).collect();
    assert!(!keys.contains(&"tags".to_owned()), "no Tags tab: {keys:?}");

    for (id, scope) in [("scenario-tags", "scenario"), ("map-tags", "scenario"), ("repository", "all"), ("tags-home", "all"), ("library", "all")] {
        let v = call(&mut api, &mut app, m::SHELL_PANEL, json!({"panel": id}));
        assert_eq!((v["panel"].clone(), v["library"]["scope"].clone(), v["library"]["open"].clone()), (json!("library"), json!(scope), json!(true)), "{id}");
    }

    // A scenario's tags need a scenario.
    let mut blank = App::new();
    let why = api.call(&mut blank, m::SHELL_PANEL, json!({"panel": "scenario-tags"})).unwrap_err();
    assert_eq!(why.code, code::REFUSED);
    let v = call(&mut api, &mut blank, m::SHELL_OPEN, json!({"page": "tags"}));
    assert_eq!(v["library"]["scope"], "all", "{v}");
}

#[test]
fn theme_is_a_preference_and_captures_can_override_it() {
    let (mut api, mut app) = (Api::new(), App::new());
    let before = crate::theme::choice();
    let got = call(&mut api, &mut app, m::SHELL_THEME, json!({"theme":"light"}));
    assert_eq!(got, json!({"theme":"light","effective":"light"}));
    for method in [m::SHELL_THEME, m::SHELL_CAPTURE] {
        assert_eq!(code_of(api.call(&mut app, method, json!({"theme":"other"}))), code::INVALID_PARAMS);
    }
    {
        let _shot = crate::theme::photograph(crate::theme::Theme::Dark);
        assert!(!crate::theme::is_light());
        assert_eq!(call(&mut api, &mut app, m::SHELL_THEME, json!({})), got);
    }
    crate::theme::choose(before).unwrap();
}

/// A page that is no document comes to the front and moves along the strip
/// by its key, as a drag of its tab does.
#[test]
fn a_page_of_the_strip_is_focused_and_moved_by_its_key() {
    let t = Temp::new("focus-page");
    let mut app = app(&t);
    let mut api = Api::new();
    let keys = |app: &mut App| -> Vec<String> {
        app.sync_tabs();
        app.strip_pages().into_iter().map(|p| app.page_key(p)).collect()
    };
    for page in ["shortcuts", "history"] {
        call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": page}));
    }
    let before = keys(&mut app);
    let from = before.iter().position(|k| k == "history").expect("History is in the strip");
    let to = before.iter().position(|k| k == "shortcuts").expect("Shortcuts is in the strip");
    assert!(to < from, "{before:?}");
    let v = call(&mut api, &mut app, m::SHELL_FOCUS, json!({"doc": "shortcuts"}));
    assert_eq!(v["front"], "shortcuts");
    let v = call(&mut api, &mut app, m::SHELL_FOCUS, json!({"doc": "history", "at": to}));
    assert_eq!((v["front"].clone(), v["tab"].clone()), (json!("history"), Value::Null));
    let after = keys(&mut app);
    assert!(after.iter().position(|k| k == "history") < after.iter().position(|k| k == "shortcuts"), "{after:?}");
}

/// The script stays in the editor when its tab closes, edits and all, so
/// `discard` has to put it back: the next save wrote what was thrown away.
#[test]
fn closing_a_script_with_discard_drops_what_was_typed() {
    let t = tabbed::Temp::new("rules-discard");
    let mut app = tabbed::app(&t.0);
    let mut api = Api::new();
    let text = |api: &mut Api, app: &mut App| call(api, app, m::RULES_GET, json!({"text": true}))["text"].clone();
    call(&mut api, &mut app, m::RULES_OPEN, json!({"starter": "slayer"}));
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "rules"}));
    let was = text(&mut api, &mut app);

    call(&mut api, &mut app, m::RULES_SET, json!({"source": "on kill do nonsense"}));
    call(&mut api, &mut app, m::SHELL_CLOSE, json!({"doc": "rules", "discard": true}));
    assert_eq!(text(&mut api, &mut app), was);

    // `doc.close` takes it by the name `doc.save` has for it.
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "rules"}));
    call(&mut api, &mut app, m::RULES_SET, json!({"source": "on kill do nonsense"}));
    assert_eq!(code_of(api.call(&mut app, m::DOC_CLOSE, json!({"doc": "rules"}))), code::UNSAVED);
    call(&mut api, &mut app, m::DOC_CLOSE, json!({"doc": "rules", "discard": true}));
    assert_eq!(text(&mut api, &mut app), was);
}

/// It left the page of the tag that was in front, with nothing in it.
#[test]
fn closing_the_level_leaves_no_page_of_its_tags() {
    let t = tabbed::Temp::new("close-level");
    let mut app = tabbed::app(&t.0);
    let mut api = Api::new();
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"tag": KIT}));
    tabbed::set(&mut app, tabbed::kit_id(), "count", json!(9));
    assert_eq!(code_of(api.call(&mut app, m::DOC_CLOSE, json!({"doc": "map"}))), code::UNSAVED);
    assert!(app.session.is_open());

    call(&mut api, &mut app, m::DOC_CLOSE, json!({"doc": "map", "discard": true}));
    assert!(!app.session.is_open() && app.tabs().is_empty());
    assert_eq!(app.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::Home));
    // With no level open there is nothing to do, and it is no fault.
    assert_eq!(call(&mut api, &mut app, m::DOC_CLOSE, json!({"doc": "map"}))["closed"], true);
}
