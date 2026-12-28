use serde::Deserialize;
use serde_json::json;

use crate::{
    App,
    app::restore::{HeldSession, SafeStart},
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Session {
    Interrupted,
    MissingDisc,
}

/// Use the same held session Home reads at an ordinary start.
pub(super) fn show(app: &mut App, session: Session) -> (Option<HeldSession>, Option<SafeStart>) {
    let source = match session {
        Session::Interrupted => app.source().map(|disc| disc.path().to_path_buf()),
        Session::MissingDisc => Some(app.data_root().join("tour-stand-in/Downloads/halo2.iso")),
    };
    let snapshot = json!({
        "source": source,
        "map": "beavercreek",
        "tool": "Scenario",
        "chain": {"links": [], "cursor": 0}
    });
    app.tour_home_session(snapshot, matches!(session, Session::Interrupted))
}

#[cfg(test)]
#[test]
fn the_recovery_offer_and_missing_disc_have_distinct_continue_plans() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(dir.path().into());
    let saved = show(&mut app, Session::Interrupted);
    let interrupted = app.continue_check().unwrap();
    assert!(interrupted.interrupted);
    assert_eq!(interrupted.level.as_deref(), Some("beavercreek"));
    show(&mut app, Session::MissingDisc);
    let missing = app.continue_check().unwrap();
    assert!(!missing.ok() && !missing.interrupted);
    assert!(missing.source.unwrap().ends_with("Downloads/halo2.iso"));
    (app.frame.held_session, app.frame.safe_start) = saved;
    assert!(app.continue_check().is_none());
}
