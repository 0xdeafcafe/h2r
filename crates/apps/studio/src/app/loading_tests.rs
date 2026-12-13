//! Opening levels on the worker without a window: a read landing, a
//! superseded one dropped, a failed one, and an agent call answered again
//! once its open ended (`app::loading`).
use std::path::PathBuf;

use scenario_edit::fixture;

use super::*;
use crate::app::{Action, App, ToolKind};
use editor_core::Status;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2-loading-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn map(&self, name: &str) -> PathBuf {
        let p = self.0.join(format!("{name}.map"));
        std::fs::write(&p, fixture::fixture()).unwrap();
        p
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app over a folder of `alpha` and `beta`, opening in the background.
fn folder_app(t: &Temp) -> App {
    t.map("alpha");
    t.map("beta");
    folder_app_with(t, &["alpha", "beta"])
}

/// An app over the folder, which lists `maps`, opening in the background.
fn folder_app_with(t: &Temp, maps: &[&str]) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    assert_eq!(app.maps(), maps);
    app
}

fn logged(app: &App) -> Vec<String> {
    app.log().iter().map(|l| l.status.text().to_owned()).collect()
}

#[test]
fn a_level_read_on_the_worker_lands_between_frames() {
    let t = Temp::new("lands");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    // The action returns at once: the level is on its way, not in.
    assert!(app.loads.busy());
    assert_eq!(app.loaded_map(), None);
    assert!(!app.session.is_open());
    assert_eq!(app.tool, ToolKind::Scenario);
    let p = app.loading().expect("an open in flight");
    assert_eq!(p.label, "alpha");
    assert!(p.step <= p.of);
    assert!(p.step_text().starts_with("Opening alpha"), "{}", p.step_text());

    app.wait_loads();
    assert!(!app.loads.busy());
    assert!(app.loading().is_none());
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(app.session.is_open() && !app.is_dirty());
    assert!(matches!(app.status(), Some(Status::Info(m)) if m.starts_with("opened alpha")));
}

#[test]
fn the_worker_fits_the_opening_picture_once_and_respects_a_camera_move() {
    let t = Temp::new("opening-fit");
    let mut app = folder_app(&t);
    app.frame.picture_aspect = Some(0.75);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    let opened = *app.session.camera();
    assert!(app.frame.level_framed);
    assert_eq!(app.frame.level_fit, Some((opened, 0.75, false)));
    assert_eq!(opened, scenario_edit::geometry::Camera::frame_play(&app.session.opening_bounds(), 0.75));
    app.sync_bench();
    assert_eq!(*app.session.camera(), opened);

    app.frame.picture_aspect = Some(1.8);
    app.sync_bench();
    assert_eq!(app.frame.level_fit, Some((*app.session.camera(), 1.8, false)));
    app.session.camera_mut().target[0] += 5.0;
    let moved = *app.session.camera();
    app.frame.picture_aspect = Some(1.0);
    app.sync_bench();
    assert_eq!(*app.session.camera(), moved);
}

#[test]
fn a_newer_open_supersedes_one_in_flight_and_its_result_is_dropped() {
    let t = Temp::new("supersede");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    let first = app.loads.generation();
    app.dispatch(Action::SelectMap("beta".into()));
    assert!(app.loads.generation() > first);
    assert_eq!(app.loading().map(|p| p.label), Some("beta".into()));

    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("beta"));
    let log = logged(&app);
    assert!(log.iter().any(|l| l.starts_with("opened beta")), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("opened alpha")), "alpha's read is dropped unread: {log:?}");
    assert!(matches!(app.loads.ended(&Open::Map { name: "alpha".into() }), Some(Err(_))));
}

#[test]
fn picking_the_level_already_loading_does_not_start_it_again() {
    let t = Temp::new("same");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    let first = app.loads.generation();
    app.dispatch(Action::SelectMap("alpha".into()));
    assert_eq!(app.loads.generation(), first);
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("alpha"));
}

#[test]
fn cancel_stops_the_open_and_leaves_no_level() {
    let t = Temp::new("cancel");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.cancel_load();
    assert!(!app.loads.busy());
    app.wait_loads();
    assert_eq!(app.loaded_map(), None);
    assert!(matches!(app.status(), Some(Status::Info(m)) if m == "stopped opening alpha"));
}

#[test]
fn a_loose_map_opens_on_the_worker_from_its_source() {
    let t = Temp::new("loose");
    let p = t.map("example");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(p));
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("example"));
    assert!(app.session.is_open());
}

#[test]
fn a_failed_read_is_an_error_and_a_replayed_call_fails_the_same_without_reading_again() {
    let t = Temp::new("fails");
    t.map("alpha");
    t.map("beta");
    std::fs::write(t.0.join("broken.map"), b"not a cache file").unwrap();
    let mut app = folder_app_with(&t, &["alpha", "beta", "broken"]);
    app.dispatch(Action::SelectMap("broken".into()));
    assert!(app.loads.busy(), "the read starts on the worker");
    app.wait_loads();
    assert_eq!(app.loaded_map(), None);
    let log = logged(&app);
    assert!(log.iter().any(|l| l.starts_with("broken: ")), "{log:?}");

    // The agent call that started it, answered again once it ended.
    let generation = app.loads.generation();
    let r = app.replay_loads(|app| app.perform(Action::SelectMap("broken".into()), true));
    assert!(r.is_err(), "{r:?}");
    assert_eq!(app.loads.generation(), generation, "the replay does not read again");
    assert!(!app.loads.busy());
}

#[test]
fn a_replayed_call_finds_its_landed_level_open() {
    let t = Temp::new("replay");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    let generation = app.loads.generation();
    let r = app.replay_loads(|app| app.perform(Action::SelectMap("alpha".into()), true));
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(app.loads.generation(), generation);
    assert_eq!(app.loaded_map(), Some("alpha"));
}

#[test]
fn a_tag_of_another_level_opens_once_that_level_lands() {
    let t = Temp::new("then");
    let mut app = folder_app(&t);
    app.dispatch(Action::SelectMap("alpha".into()));
    app.wait_loads();
    // The invented map's scenario tag (its header leaves the scenario
    // path empty, so `source_identity` has none to give).
    app.dispatch(Action::OpenAsset {
        asset: "tag:scnr:levels/test/fixture".into(),
        map: Some("beta".into()),
    });
    assert!(app.loads.busy(), "beta loads first");
    app.wait_loads();
    assert_eq!(app.loaded_map(), Some("beta"));
    assert!(app.loads.then.is_none(), "the action ran again once beta landed");
}
