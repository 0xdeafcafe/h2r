//! Isolated Live playlist comparison using the ordinary playlist editor.

use serde_json::json;
use studio_proto::{code, method as m};

use super::super::{Api, MethodDef, P, Reply, def, err};
use crate::{App, app::panes::Place};

pub(in crate::api) const METHOD: MethodDef = def(
    "tour.playlists",
    "In --serve --isolated, use stand-in Live playlists. ready installs the built-in set as a read-only baseline; compare reads it through playlist.live.changes and shows the Live pane after local edits; off clears it. No authentication or outside requests",
    r#"{"mode":"ready|compare|off"}"#,
    r#"{"stand_in":"boolean","comparison?":"object"}"#,
    r#"{"mode":"ready"}"#,
);

pub(in crate::api) fn set(api: &mut Api, app: &mut App, params: &P) -> Reply {
    match params.str("mode")? {
        mode @ ("ready" | "off") => {
            let on = mode == "ready";
            app.live_account.tour_playlists(on).map_err(|why| err(code::REFUSED, why))?;
            app.playlist_live = Default::default();
            Ok(json!({"stand_in": on}))
        }
        "compare" => {
            if !app.live_account.tour_playlists_ready() {
                return Err(err(code::REFUSED, "Install the local playlist baseline first"));
            }
            let comparison = api.call(app, m::PLAYLIST_LIVE_CHANGES, json!({}))?;
            app.frame.panes.edit("playlists").show("live", Place::Foot);
            app.frame.drawer = None;
            Ok(json!({"stand_in": true, "comparison": comparison}))
        }
        _ => Err(err(code::INVALID_PARAMS, "mode must be ready, compare or off")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::live_account::LiveAccount;

    #[test]
    fn live_comparison_uses_only_the_read_only_isolated_baseline() {
        let mut app = App::new();
        let mut api = Api::isolated();
        assert!(Api::new().call(&mut app, METHOD.name, json!({"mode": "ready"})).is_err());
        assert!(api.call(&mut app, METHOD.name, json!({"mode": "ready"})).is_err());
        app.live_account = LiveAccount::isolated();
        api.call(&mut app, METHOD.name, json!({"mode": "ready"})).unwrap();
        api.call(&mut app, m::PLAYLIST_LIVE_OPEN, json!({})).unwrap();
        api.call(&mut app, m::PLAYLIST_ENTRY, json!({"playlist": 1, "op": "weight", "entry": 0, "weight": 99})).unwrap();
        let result = api.call(&mut app, METHOD.name, json!({"mode": "compare"})).unwrap();
        let seen = result["comparison"]["seen"].as_str().unwrap();
        assert!(app.playlist_live.read());
        assert_eq!(app.playlist_changes().len(), 1);
        let baseline = app.live_account.read_playlists().unwrap();
        assert!(app.live_account.replace_playlists(seen, &baseline).is_err());
        api.call(&mut app, METHOD.name, json!({"mode": "off"})).unwrap();
        assert!(!app.playlist_live.read());
        assert!(!app.live_account.is_admin());
    }
}
