//! Player > Appearance: the local player's Halo 2 appearance as a profile
//! holds it (docs/extensions/game/player-appearance.md): Player Model,
//! the primary and secondary player colours, the emblem's two colours,
//! its foreground and its background, with retail's names.
//!
//! Each is a setting (`appearance.*`, saved in `settings.toml`), listed by
//! `settings.list {"prefix": "appearance."}` and set by `settings.set`
//! like any other setting row. The game puts a change on the player at
//! once, except the model, which it reads at a spawn; each row's text says
//! which. Below them, `player.appearance` says whose profile slot holds
//! the look and whether the game has it yet.

use serde_json::{Value, json};

use super::method::{PLAYER_APPEARANCE, SETTINGS_LIST, SIM_SESSION};
use super::{get, list, problem, setting_row, str_of, writes_blocked};
use crate::model::{Answer, Call, Row, Section};

pub fn page() -> Section {
    Section {
        id: "player/appearance".into(),
        title: "Appearance".into(),
        about: "your model, colours and emblem, as a profile holds them".into(),
        calls: vec![
            Call::new(SETTINGS_LIST, json!({"prefix": "appearance."})),
            Call::bare(PLAYER_APPEARANCE),
            Call::bare(SIM_SESSION),
        ],
        rows: appearance_rows,
    }
}

fn appearance_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Appearance", e)],
    };
    // A co-op session's refusal; a failed `sim.session` (no game yet)
    // leaves the rows on, as settings and the profile slot need no game.
    let blocked = get(a, 2).is_ok().then(|| writes_blocked(a, 2)).flatten();
    let mut out: Vec<Row> = list(&v, "settings")
        .iter()
        .map(|s| {
            let row = setting_row(s);
            match (&blocked, &row.disabled) {
                (Some(why), None) => row.disabled(why.clone()),
                _ => row,
            }
        })
        .collect();
    if out.is_empty() {
        return vec![Row::info("Appearance", "unavailable").disabled("this build has no appearance settings")];
    }
    out.push(state_row(get(a, 1)));
    out
}

/// Whose profile slot holds the look, and whether the game has the
/// settings yet, from `player.appearance`.
fn state_row(r: Result<Value, String>) -> Row {
    let v = match r {
        Ok(v) => v,
        Err(e) => return problem("Profile", e),
    };
    if let Some(note) = v["note"].as_str() {
        return Row::info("Profile", "not applied").disabled(note.to_owned());
    }
    let p = &v["profile"];
    if p.is_null() {
        return Row::info("Profile", "no local player")
            .about("saved; the game takes it when a local player signs in");
    }
    let who = match str_of(p, "name") {
        n if n.is_empty() => format!("port {} (no profile)", str_of(p, "port")),
        n => n,
    };
    let about = if v["pending"].as_bool() == Some(true) {
        "the game takes the settings at its next tick".to_owned()
    } else if v["live"].is_null() {
        "the profile slot holds the settings; no player is in a game".to_owned()
    } else {
        "the profile slot holds the settings; your player wears them (the model from your next spawn)"
            .to_owned()
    };
    Row::info("Profile", who).about(about)
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Game, page, row};
    use super::*;
    use crate::model::Edit;

    #[test]
    fn the_rows_are_retails_in_its_order_and_set_the_settings() {
        let mut g = Game::default();
        let rows = page(&mut g, "player/appearance");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Player Model",
                "Primary Player Color",
                "Secondary Player Color",
                "Primary Emblem Color",
                "Secondary Emblem Color",
                "Emblem Foreground",
                "Emblem Background",
                "Profile",
            ]
        );
        assert_eq!(
            g.made("settings.list")[0].params,
            json!({"prefix": "appearance."})
        );
        let model = row(&rows, "Player Model");
        assert_eq!(model.shown(), "Covenant Elite");
        assert!(model.about.contains("next spawn"));
        let primary = row(&rows, "Primary Player Color");
        assert_eq!(primary.shown(), "Red");
        assert!(primary.about.contains("at once"));
        let Edit::Choice(choices) = &primary.edit else {
            panic!("a choice")
        };
        assert_eq!(choices[1], (json!(2), "Red".to_owned()));
        assert_eq!(
            primary.set.as_ref().unwrap().call(json!(11)).to_string(),
            r#"settings.set {"key":"appearance.primary","value":11}"#
        );
        assert!(rows.iter().all(|r| r.disabled.is_none()));
        let profile = row(&rows, "Profile");
        assert_eq!(profile.value, json!("afr"));
        assert!(profile.about.contains("wears them"));
    }

    #[test]
    fn a_co_op_session_greys_the_rows_with_its_reason() {
        let mut g = Game {
            kind: "coop_host",
            ..Game::default()
        };
        let rows = page(&mut g, "player/appearance");
        assert!(
            rows.iter()
                .filter(|r| r.label != "Profile")
                .all(|r| r.disabled.as_deref().is_some_and(|d| d.contains("co-op")))
        );
    }

    #[test]
    fn the_state_row_reads_each_answer() {
        let none = state_row(Ok(json!({"profile": null, "live": null, "pending": false})));
        assert_eq!(none.value, json!("no local player"));
        let pending = state_row(Ok(json!({
            "profile": {"port": 1, "name": null}, "live": null, "pending": true
        })));
        assert_eq!(pending.value, json!("port 1 (no profile)"));
        assert!(pending.about.contains("next tick"));
        let off = state_row(Ok(json!({"note": "the appearance feature is off", "profile": null})));
        assert!(off.disabled.as_deref().unwrap().contains("off"));
        assert!(state_row(Err("no method".into())).disabled.is_some());
    }
}
