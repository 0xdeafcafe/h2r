//! `playlist.*` is a Live admin's tool: each method refuses with
//! `why: not_admin` unless the signed-in Live account is an admin.

use super::*;
use crate::app::live_account::tests::{account, admin};

const ALL: [&str; 5] = [
    m::PLAYLIST_LIST,
    m::PLAYLIST_GET,
    m::PLAYLIST_SET,
    m::PLAYLIST_ENTRY,
    m::PLAYLIST_ENTRY_VARIANT,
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
        m::PLAYLIST_LIST => json!({}),
        m::PLAYLIST_ENTRY => json!({"playlist": 0, "op": "weight", "entry": 0, "weight": 7}),
        m::PLAYLIST_ENTRY_VARIANT => json!({"playlist": 0, "entry": 0, "script": "open"}),
        _ => json!({"playlist": 0}),
    }
}

/// Every other way into Playlists refuses or hides for an account that is
/// not a Live admin: `doc.open`, `shell.open`, `shell.panel`, the
/// palette's and the command bar's rows and the page route. (`--hopper`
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
    assert!(!ids.iter().any(|id| id.starts_with("panel:playlists")), "the command bar hides its panels: {ids:?}");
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
