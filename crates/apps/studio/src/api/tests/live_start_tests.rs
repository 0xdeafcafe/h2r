//! The World on Live with no game starts Studio's own game into the open
//! level by itself (docs/apps/studio/game-view.md, "The one session").

use super::*;

#[test]
fn live_with_no_game_starts_the_own_game_once_and_shows_it_starting() {
    use crate::app::panel_state::{Kind, Panel};
    use crate::play::OwnGame;
    use crate::play::pair::Request;
    let t = Temp::new("world-live-start");
    let mut app = app(&t);
    app.pairing.published = Some(json!({"state": "none"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.can_play = true;
    app.pairing.link = Some(std::sync::Arc::new(view.clone()));

    // Frame after frame on Live with no game: one request.
    for _ in 0..5 {
        app.world_live_wanted();
    }
    assert_eq!(app.pairing.requests, [Request::StartPreview]);
    let level = app.session.map_name().unwrap().to_owned();
    assert_eq!(app.pairing.auto_live.as_deref(), Some(level.as_str()));

    // The game is starting: the World says so, and nothing more is asked.
    app.pairing.requests.clear();
    let own = OwnGame {
        level: level.clone(),
        socket: "/c/editor-1-1.sock".into(),
        editor: true,
        forge: false,
        running: false,
    };
    view.own = Some(own.clone());
    app.pairing.link = Some(std::sync::Arc::new(view.clone()));
    app.world_live_wanted();
    assert!(app.pairing.requests.is_empty());
    let state = app.panel_state(Panel::Game);
    assert_eq!((state.kind(), state.text()), (Kind::Loading, format!("Preparing the live view of {level}\u{2026}").as_str()));

    // A failure shows its reason, and is not retried until the level changes.
    view.own = None;
    app.pairing.link = Some(std::sync::Arc::new(view.clone()));
    app.pairing.start_failure = Some("no h2 binary".into());
    app.world_live_wanted();
    assert!(app.pairing.requests.is_empty());
    let state = app.panel_state(Panel::Game);
    assert_eq!((state.kind(), state.text()), (Kind::Error, "The live view did not start"));

    // A held preview may switch maps; a test stays where it is running.
    app.pairing.held = true;
    app.pairing.auto_live = Some("elsewhere".into());
    view.own = Some(OwnGame { running: true, ..own });
    app.pairing.link = Some(std::sync::Arc::new(view.clone()));
    app.world_live_wanted();
    assert_eq!(app.pairing.requests, [Request::StartPreview]);
    assert_eq!(app.pairing.start_failure, None);

    app.pairing.requests.clear();
    app.pairing.held = false;
    app.pairing.auto_live = Some("elsewhere".into());
    app.world_live_wanted();
    assert!(app.pairing.requests.is_empty(), "a running test keeps its map");

    // A game started any other way is left alone.
    app.pairing.requests.clear();
    app.pairing.auto_live = None;
    app.world_live_wanted();
    assert!(app.pairing.requests.is_empty());
}

#[test]
fn the_preview_boots_held_and_run_releases_it_once() {
    use crate::play::pair::Request;
    let t = Temp::new("world-live-hold");
    let mut app = app(&t);
    app.pairing.published = Some(json!({"state": "none"}));
    let mut view = crate::play::Play::new().link_view(&app);
    view.can_play = true;
    app.pairing.link = Some(std::sync::Arc::new(view));
    // The auto start asks for a held launch.
    app.world_live_wanted();
    assert_eq!(app.pairing.requests, [Request::StartPreview]);
    assert!(app.pairing.hold_next);
    // Not held yet (no launch happened): Run has nothing to release.
    app.pairing.requests.clear();
    app.world_release();
    assert!(app.pairing.requests.is_empty());
    // The launch took the hold: Full resumes it once.
    app.pairing.hold_next = false;
    app.pairing.held = true;
    app.world_release();
    app.world_release();
    assert_eq!(app.pairing.requests, [Request::Resume]);
    assert!(!app.pairing.held);
}
