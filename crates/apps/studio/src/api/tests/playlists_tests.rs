//! `playlist.*` is a Live admin's tool: each method refuses with
//! `why: not_admin` unless the signed-in Live account is an admin.

use super::*;
use crate::app::live_account::tests::{account, admin};

const ALL: [&str; 9] = [
    m::PLAYLIST_LIST,
    m::PLAYLIST_GET,
    m::PLAYLIST_SET,
    m::PLAYLIST_ENTRY,
    m::PLAYLIST_ENTRY_VARIANT,
    m::PLAYLIST_LIVE_OPEN,
    m::PLAYLIST_LIVE_CHANGES,
    m::PLAYLIST_LIVE_PUBLISH,
    m::PLAYLIST_LIVE_RESTORE,
];

/// An app with a playlist file open, opened as an admin and then signed
/// out.
fn with_playlists(name: &str) -> (Temp, App, Api) {
    let t = Temp::new(name);
    let mut app = app(&t);
    let mut api = Api::new();
    let hop = t.path("multiplayer_hopper.dat").display().to_string();
    app.live_account = admin();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": hop}));
    app.live_account = account().0;
    (t, app, api)
}

fn assert_not_admin(r: Reply, method: &str) {
    let e = r.expect_err(method);
    assert_eq!(e.code, code::REFUSED, "{method}: {e}");
    let data = e.data.expect("the refusal says why");
    assert_eq!(data["why"], "not_admin", "{method}");
    assert_eq!(data["scope"], "live", "{method}");
    assert_eq!(data["method"], method);
}

#[test]
fn playlists_refuse_an_account_that_is_not_a_live_admin() {
    let (_t, mut app, mut api) = with_playlists("playlists-not-admin");
    // Signed out.
    for method in ALL {
        assert_not_admin(api.call(&mut app, method, params(method)), method);
    }
    // Signed in, but not one of Live's admins.
    let (mut live, _, _) = account();
    live.sign_in("Maker", "123456", "https://live.test").unwrap();
    app.live_account = live;
    for method in ALL {
        assert_not_admin(api.call(&mut app, method, params(method)), method);
    }
    assert_eq!(call(&mut api, &mut app, m::LIVE_STATUS, json!({}))["admin"], false);
}

#[test]
fn playlists_answer_a_live_admin() {
    let (_t, mut app, mut api) = with_playlists("playlists-admin");
    app.live_account = admin();
    assert_eq!(call(&mut api, &mut app, m::LIVE_STATUS, json!({}))["admin"], true);
    let list = call(&mut api, &mut app, m::PLAYLIST_LIST, json!({}));
    assert_eq!(list["playlists"].as_array().map(Vec::len), Some(live_proto::hopper::HOPPERS));
    call(&mut api, &mut app, m::PLAYLIST_SET, json!({"playlist": 0, "title": "Admin"}));
    assert_eq!(call(&mut api, &mut app, m::PLAYLIST_GET, json!({"playlist": 0}))["title"], "Admin");
    // Signing out takes the tool away again.
    call(&mut api, &mut app, m::LIVE_SIGN_OUT, json!({}));
    assert_not_admin(api.call(&mut app, m::PLAYLIST_LIST, json!({})), m::PLAYLIST_LIST);
}

/// Params each method takes, so the call reaches the admin check.
fn params(method: &str) -> Value {
    match method {
        m::PLAYLIST_LIST | m::PLAYLIST_LIVE_OPEN | m::PLAYLIST_LIVE_CHANGES | m::PLAYLIST_LIVE_RESTORE => json!({}),
        m::PLAYLIST_LIVE_PUBLISH => json!({"seen": "none"}),
        m::PLAYLIST_ENTRY => json!({"playlist": 0, "op": "weight", "entry": 0, "weight": 7}),
        m::PLAYLIST_ENTRY_VARIANT => json!({"playlist": 0, "entry": 0, "script": "open"}),
        _ => json!({"playlist": 0}),
    }
}

/// Every other way into Playlists refuses or hides for an account that is
/// not a Live admin: `doc.open`, `shell.open`, `shell.panel`, the
/// palette's and the command pane's rows and the page route. (`--hopper`
/// and `--tool playlists` ask the same, in `main.rs`.)
#[test]
fn every_way_into_playlists_asks_for_a_live_admin() {
    let t = Temp::new("playlists-routes");
    let mut app = app(&t);
    let mut api = Api::new();
    let hop = t.path("multiplayer_hopper.dat").display().to_string();
    for (method, params) in [
        (m::DOC_OPEN, json!({"playlists": hop})),
        (m::DOC_OPEN, json!({"playlists": "default"})),
        (m::SHELL_OPEN, json!({"page": "playlists"})),
        (m::SHELL_PANEL, json!({"panel": "playlists-list"})),
    ] {
        assert_not_admin(api.call(&mut app, method, params), method);
    }
    assert!(!app.hoppers.is_open());
    let palette = crate::app::commands::palette(&app, "playlists");
    assert!(!palette.entries.iter().any(|e| e.label == "Open editor: Playlists"), "the palette hides the editor");
    let bar = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query": "playlist"}));
    let ids: Vec<&str> = bar["entries"].as_array().unwrap().iter().filter_map(|e| e["id"].as_str()).collect();
    assert!(!ids.iter().any(|id| id.starts_with("panel:playlists")), "the command pane hides its panels: {ids:?}");
    // The page route (a link, the menu's row) asks too.
    app.dispatch(Action::OpenPage("playlists".into()));
    assert!(!app.tabs().iter().any(|t| t.doc == crate::app::Doc::Playlists));
    app.dispatch(Action::Show(crate::app::Surface::Playlists));
    assert!(!app.tabs().iter().any(|t| t.doc == crate::app::Doc::Playlists));
    // An admin gets every one of them.
    app.live_account = admin();
    let palette = crate::app::commands::palette(&app, "playlists");
    assert!(palette.entries.iter().any(|e| e.label == "Open editor: Playlists"));
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": "default"}));
    assert!(app.hoppers.is_open());
    call(&mut api, &mut app, m::SHELL_OPEN, json!({"page": "playlists"}));
}

/// An entry round-trips with its Forge map variant: given by the asset
/// `forge.variant.list` answers, saved beside the exported file, back with
/// it, and taken off again. A variant of another map is refused by name.
/// Map variants for another version of the file at `path`, beside it.
fn mismatch(path: &std::path::Path) -> PathBuf {
    use live_proto::hopper::map_variants::{Table, beside, write_beside};
    let table = Table::from([((0, 0), live_proto::maps::MapId([1; 32]))]);
    write_beside(path, b"another version", &table).unwrap();
    beside(path)
}

#[test]
fn a_save_over_map_variants_that_were_not_read_is_refused_until_confirmed() {
    let (t, mut app, mut api) = with_playlists("playlist-mismatch");
    let file = t.path("multiplayer_hopper.dat");
    let beside = mismatch(&file);
    let was = std::fs::read(&beside).unwrap();
    let to = json!({"doc": "playlists", "path": file.display().to_string()});
    let refused = |r: Reply| {
        let e = r.unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{e}");
        assert!(e.message.contains("another version of the playlist file"), "{e}");
        assert_eq!(e.data.unwrap()["why"], "map_variants_mismatch");
    };
    refused(api.call(&mut app, m::DOC_SAVE_AS, to.clone()));
    assert_eq!(std::fs::read(&beside).unwrap(), was);
    let mut sure = to;
    sure["replace_map_variants"] = json!(true);
    call(&mut api, &mut app, m::DOC_SAVE_AS, sure);
    assert!(!beside.exists(), "the entries have no map variants");

    // The same for the package item Save updates.
    let saved = call(&mut api, &mut app, m::DOC_SAVE, json!({"doc": "playlists"}));
    let beside = mismatch(std::path::Path::new(saved["path"].as_str().unwrap()));
    refused(api.call(&mut app, m::DOC_SAVE, json!({"doc": "playlists"})));
    assert!(beside.exists() && app.playlist_table.ask.is_none(), "the window asks nothing");
    let again = call(&mut api, &mut app, m::DOC_SAVE, json!({"doc": "playlists", "replace_map_variants": true}));
    assert_eq!(again["path"], saved["path"]);
    assert!(!beside.exists());
}

#[test]
fn the_window_asks_before_a_save_replaces_map_variants_and_the_held_quit_goes_on() {
    use crate::app::Answer;
    let (t, mut app, _) = with_playlists("playlist-mismatch-ask");
    let file = t.path("multiplayer_hopper.dat");
    let beside = mismatch(&file);
    let was = std::fs::read(&file).unwrap();
    app.hoppers.edit(|h| h[0].title = "Edited".into());

    app.dispatch(Action::SaveHopper);
    let why = app.playlist_table.ask.as_ref().map(|a| a.why.clone()).unwrap();
    assert!(why.contains("another version of the playlist file"), "{why}");
    app.playlist_table_answer(false);
    assert!(app.playlist_table.ask.is_none() && app.hoppers.is_dirty() && beside.exists());
    assert_eq!(std::fs::read(&file).unwrap(), was);

    // From the unsaved-changes prompt: Quit waits for the answer.
    app.dispatch(Action::Quit);
    app.resolve(Answer::Save);
    assert!(app.playlist_table.ask.is_some() && app.pending().is_some());
    app.playlist_table_answer(true);
    assert!(!app.hoppers.is_dirty() && !beside.exists());
    assert!(app.pending().is_none() && app.should_quit());
}

#[test]
fn an_entry_round_trips_with_its_map_variant() {
    use live_proto::hopper::defaults;
    let t = Temp::new("playlists-map-variant");
    let mut app = app(&t);
    let mut api = Api::new();
    app.live_account = admin();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": "default"}));

    // The first entry whose map has a file, and one of another map.
    let hs = app.hoppers.hoppers().unwrap();
    let (playlist, entry, map) = hs
        .iter()
        .enumerate()
        .flat_map(|(i, h)| h.records.iter().enumerate().map(move |(j, r)| (i, j, r.id)))
        .find_map(|(i, j, id)| defaults::map_file(id).map(|map| (i, j, map)))
        .unwrap();
    let (far, other) = hs
        .iter()
        .enumerate()
        .flat_map(|(i, h)| h.records.iter().enumerate().map(move |(j, r)| ((i, j), r.id)))
        .find(|(_, id)| defaults::map_file(*id).is_some_and(|m| m != map))
        .unwrap();
    let other = defaults::map_file(other).unwrap();

    // `Castle`, as a variant of that map, in the package `mine`.
    super::forge_tests::castle_package(&mut api, &mut app);
    let mut doc = super::forge_tests::castle();
    doc.base.map = map.into();
    let source = app.data_root().join("packages/mine/map-variants/fixture/castle.h2mapvariant");
    std::fs::write(source, doc.canonical_json().unwrap()).unwrap();
    app.packages_changed();
    let listed = call(&mut api, &mut app, m::FORGE_VARIANT_LIST, json!({}));
    let asset = listed["rows"][0]["asset"].as_str().unwrap().to_owned();
    let id = ::content::MapId::forge(doc.base.sha256, doc.id().unwrap()).to_string();

    let give = json!({"playlist": playlist, "op": "map_variant", "entry": entry, "map_variant": asset});
    call(&mut api, &mut app, m::PLAYLIST_ENTRY, give);
    let read = |api: &mut Api, app: &mut App| {
        call(api, app, m::PLAYLIST_GET, json!({ "playlist": playlist }))["entries"][entry]["map_variant"].clone()
    };
    let want = json!({"id": id, "name": "Castle", "asset": asset});
    assert_eq!(read(&mut api, &mut app), want);

    // Another map's entry refuses it, and so does a name there is not.
    let e = api
        .call(
            &mut app,
            m::PLAYLIST_ENTRY,
            json!({"playlist": far.0, "op": "map_variant", "entry": far.1, "map_variant": asset}),
        )
        .unwrap_err();
    let why = format!("Castle is a variant of {map}, and the entry's map is {other}");
    assert!(e.message.contains(&why), "{e}");
    let e = api
        .call(
            &mut app,
            m::PLAYLIST_ENTRY,
            json!({"playlist": playlist, "op": "map_variant", "entry": entry, "map_variant": "item:mine:9"}),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);

    // The default lineup can hold like entries, which must agree: they are
    // given the same one.
    let hs = app.hoppers.hoppers().unwrap();
    let base = app.hoppers.base().unwrap();
    let game = |r| hopper_edit::model::slot_bytes(base, r).unwrap()[live_proto::hopper::VARIANT_AT..].to_vec();
    let drawn = &hs[playlist].records[entry];
    let like: Vec<usize> = (0..hs[playlist].records.len())
        .filter(|&j| {
            let r = &hs[playlist].records[j];
            j != entry && r.id == drawn.id && game(r) == game(drawn)
        })
        .collect();
    for j in like {
        // By the id playlist.get answers this time.
        let give = json!({"playlist": playlist, "op": "map_variant", "entry": j, "map_variant": id});
        call(&mut api, &mut app, m::PLAYLIST_ENTRY, give);
    }

    // Saved beside the exported file, and back with it.
    let out = t.path("lineup.dat");
    app.perform(crate::app::Action::ExportPlaylist(out.clone()), false).unwrap();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": "blank", "discard": true}));
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": out.display().to_string(), "discard": true}));
    assert_eq!(read(&mut api, &mut app), want);
    assert_eq!(call(&mut api, &mut app, m::PLAYLIST_LIST, json!({}))["dirty"], false);

    // And off again.
    call(&mut api, &mut app, m::PLAYLIST_ENTRY, json!({"playlist": playlist, "op": "map_variant", "entry": entry}));
    assert_eq!(read(&mut api, &mut app), Value::Null);
}

/// Levels, sizes, a game type and a preset, each by call, and a refusal
/// that leaves the playlist as it was.
#[test]
fn a_playlist_is_made_whole_by_calls() {
    use live_proto::hopper::defaults;
    let (_t, mut app, mut api) = with_playlists("playlists-form");
    app.live_account = admin();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": "default"}));
    let get = |api: &mut Api, app: &mut App| call(api, app, m::PLAYLIST_GET, json!({"playlist": 0}));
    let was = get(&mut api, &mut app);
    let n = was["entries"].as_array().unwrap().len();

    let dirty = app.hoppers.is_dirty();
    call(&mut api, &mut app, m::PLAYLIST_ENTRY, json!({"playlist": 1, "op": "show"}));
    assert_eq!(app.hopper_selected, 1);
    assert_eq!(app.hoppers.is_dirty(), dirty);
    assert_eq!(was, get(&mut api, &mut app));

    // By name, by file and by id.
    call(&mut api, &mut app, m::PLAYLIST_ENTRY, json!({"playlist": 0, "op": "add", "map": "Midship"}));
    call(&mut api, &mut app, m::PLAYLIST_ENTRY, json!({"playlist": 0, "op": "map", "entry": 0, "map": "lockout"}));
    call(&mut api, &mut app, m::PLAYLIST_SET, json!({"playlist": 0, "players": {"fewest": 3, "most": 6}}));
    let now = get(&mut api, &mut app);
    assert_eq!(now["entries"][n]["map"], defaults::MIDSHIP);
    assert_eq!(now["entries"][0]["level"], "Lockout");
    assert_eq!(now["players"]["words"], "3 to 6 players");

    let refused = |api: &mut Api, app: &mut App, method: &str, p: Value| api.call(app, method, p).unwrap_err().message;
    let why = refused(&mut api, &mut app, m::PLAYLIST_SET, json!({"playlist": 0, "title": "Half", "players": {"fewest": 1, "most": 40}}));
    assert_eq!(why, "A match holds 16 players, not 40");
    let why = refused(&mut api, &mut app, m::PLAYLIST_ENTRY, json!({"playlist": 0, "op": "map", "entry": 0, "map": "Delta Halo"}));
    assert!(why.contains("no multiplayer level"), "{why}");
    assert_eq!(get(&mut api, &mut app), now, "a refusal changes nothing");

    let list = call(&mut api, &mut app, m::PLAYLIST_LIST, json!({}));
    assert_eq!(list["maps"].as_array().unwrap().len(), defaults::retail_map_ids().len());
    let game = list["game_types"][0]["variant"].as_str().expect("the built-in game types").to_owned();
    call(&mut api, &mut app, m::PLAYLIST_ENTRY_VARIANT, json!({"playlist": 0, "entry": 0, "variant": game}));
    let key = list["presets"][0]["preset"].clone();
    // With no disc its levels are not known, and it says so.
    let why = refused(&mut api, &mut app, m::PLAYLIST_SET, json!({"playlist": 0, "preset": key}));
    assert!(why.contains("can be used here"), "{why}");
}

/// Publishing takes the playlists that were read, and none by an older
/// name.
#[test]
fn live_playlists_are_published_by_what_was_seen() {
    let (_t, mut app, mut api) = with_playlists("playlists-live");
    let (live, fake) = crate::app::live_account::tests::serving();
    app.live_account = live;
    let open = call(&mut api, &mut app, m::PLAYLIST_LIVE_OPEN, json!({}));
    assert_eq!((open["changes"].as_array().map(Vec::len), &open["can_put_back"]), (Some(0), &json!(false)));
    call(&mut api, &mut app, m::PLAYLIST_SET, json!({"playlist": 0, "title": "Renamed"}));
    // Opening them again would lose that.
    assert!(api.call(&mut app, m::PLAYLIST_LIVE_OPEN, json!({})).is_err());
    let changes = call(&mut api, &mut app, m::PLAYLIST_LIVE_CHANGES, json!({}));
    assert_eq!(changes["changes"][0]["words"][0], "Called Renamed, was Rumble Pit");
    let e = api.call(&mut app, m::PLAYLIST_LIVE_PUBLISH, json!({"seen": "older"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    let before = fake.playlists.lock().unwrap().clone();
    let done = call(&mut api, &mut app, m::PLAYLIST_LIVE_PUBLISH, json!({"seen": changes["seen"]}));
    assert_eq!(done["can_put_back"], true);
    assert_ne!(fake.playlists.lock().unwrap().bytes, before.bytes);
    call(&mut api, &mut app, m::PLAYLIST_LIVE_RESTORE, json!({}));
    assert_eq!(*fake.playlists.lock().unwrap(), before);
}

#[test]
fn studio_tour_can_preview_local_playlists_without_a_live_account() {
    let t = Temp::new("studio-tour-playlists");
    let mut app = app(&t);
    let mut api = Api::new();
    app.live_account = crate::app::live_account::LiveAccount::isolated();
    call(&mut api, &mut app, m::DOC_OPEN, json!({"playlists": "default"}));
    assert!(app.hoppers.is_open());
    assert_eq!(call(&mut api, &mut app, m::LIVE_STATUS, json!({}))["signed_in"], false);
    assert_not_admin(api.call(&mut app, m::PLAYLIST_LIVE_OPEN, json!({})), m::PLAYLIST_LIVE_OPEN);
}
