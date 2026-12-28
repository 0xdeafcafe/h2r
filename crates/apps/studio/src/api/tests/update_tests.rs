//! `studio.update` and `studio.restart` (docs/apps/studio/update.md): what is
//! out of date, and the restart that answers it.

use super::*;

#[test]
fn studio_update_reports_what_the_bar_shows() {
    let t = Temp::new("update");
    let mut app = app(&t);
    let mut api = Api::new();
    let v = api.call(&mut app, m::STUDIO_UPDATE, json!({})).unwrap();
    assert_eq!(v["studio"]["update_ready"], false, "{v}");
    assert_eq!(v["game"]["out_of_date"], false, "{v}");
    assert_eq!(v["items"].as_array().unwrap().len(), 0, "{v}");

    app.update.set_game_stale(true);
    app.update.require_restart("the redraw mode");
    let v = api.call(&mut app, m::STUDIO_UPDATE, json!({})).unwrap();
    assert_eq!(v["game"]["out_of_date"], true, "{v}");
    assert_eq!(v["restart_needed"][0], "the redraw mode", "{v}");
    let items = v["items"].as_array().unwrap();
    assert_eq!(items[0]["restart"], "studio", "{v}");
    assert_eq!(items[0]["label"], "Restart needed", "{v}");
    assert_eq!(items[1]["restart"], "game", "{v}");
    assert_eq!(items[1]["label"], "Game out of date · Restart game", "{v}");
}

#[test]
fn studio_restart_needs_the_window_and_a_known_target() {
    let t = Temp::new("update-restart");
    let mut app = app(&t);
    let mut api = Api::new();
    let e = api
        .call(&mut app, m::STUDIO_RESTART, json!({"what": "studio"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{}", e.message);
    assert!(!app.update.relaunch_requested());
    assert!(!app.should_quit());

    let e = api
        .call(&mut app, m::STUDIO_RESTART, json!({"what": "everything"}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{}", e.message);

    // No game of Studio's own to stop.
    let e = api
        .call(&mut app, m::STUDIO_RESTART, json!({"what": "game"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{}", e.message);
}

#[test]
fn studio_restart_closes_the_window_and_asks_for_the_next_one() {
    let t = Temp::new("update-relaunch");
    let mut app = app(&t);
    let mut api = Api::new();
    app.update.set_can_relaunch(true);
    let v = api
        .call(&mut app, m::STUDIO_RESTART, json!({"what": "studio"}))
        .unwrap();
    assert_eq!(v["requested"], true, "{v}");
    assert_eq!(v["held"], false, "{v}");
    assert_eq!(v["from_pid"], std::process::id());
    assert!(app.update.relaunch_requested());
    assert!(app.should_quit());
}

#[test]
fn studio_restart_status_is_available_before_a_restart() {
    let t = Temp::new("restart-status");
    let mut app = app(&t);
    let status = Api::new().call(&mut app, m::STUDIO_RESTART, json!({"what": "status"})).unwrap();
    assert_eq!(status, json!({"state": "idle", "pending": false}));
}
