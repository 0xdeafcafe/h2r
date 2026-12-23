//! The game's cheats as `cheat.list` gives them, shared by the Player page
//! (god, ammo, fly, noclip, HUD) and the Time page (game speed).
//!
//! When every cheat is refused (a lockstep run, Xbox Live) the answer says
//! why and every row is greyed with it; a cheat refused on its own (in
//! co-op, those that change the simulation) carries its own reason and
//! only its row greys. At the main menu nothing acts, so the rows say so
//! instead of looking accepted.

use serde_json::{Value, json};

use super::method::CHEAT_SET;
use super::{humanize, list, str_of};
use crate::model::{Call, Row, Setter};

/// The cheat rows named in `names`, in that order. `at_menu` is the reason
/// cheats do nothing now, when there is one.
pub(super) fn rows(v: &Value, names: &[&str], at_menu: Option<&str>) -> Vec<Row> {
    let refused = v["refused"].as_str().map(str::to_owned);
    let cheats = list(v, "cheats");
    let mut out = Vec::new();
    if let Some(why) = &refused {
        out.push(Row::info("Cheats are off", "").disabled(why.clone()));
    }
    for name in names {
        if let Some(c) = cheats.iter().find(|c| c["name"] == *name) {
            out.push(row(c, refused.as_deref(), at_menu));
        }
    }
    out
}

/// The cheats `names` does not list, for a cheat added later.
pub(super) fn others(v: &Value, listed: &[&str], at_menu: Option<&str>) -> Vec<Row> {
    let refused = v["refused"].as_str().map(str::to_owned);
    list(v, "cheats")
        .iter()
        .filter(|c| !listed.contains(&c["name"].as_str().unwrap_or("")))
        .map(|c| row(c, refused.as_deref(), at_menu))
        .collect()
}

/// The help text of a cheat row: its `about`, and for a one-shot that could
/// do nothing the last time it ran, why (an action row shows no value, so
/// the reason goes here, never a success). Empty `about`s add nothing.
pub(super) fn about(c: &Value) -> String {
    with_last(c, &str_of(c, "about"))
}

/// `about` for a cheat row, led by why the cheat's last try did nothing when
/// it did none: the help is a few short lines, and what is cut is the end,
/// so the reason comes first (`Last try failed: this map lists no powerups.`).
pub(super) fn with_last(c: &Value, about: &str) -> String {
    if c["kind"] != "action" || c["last"]["done"] != false {
        return about.to_owned();
    }
    let why = str_of(&c["last"], "why");
    let why = why.trim().trim_end_matches('.');
    let said = if why.is_empty() { "Last try failed.".to_owned() } else { format!("Last try failed: {why}.") };
    if about.is_empty() { said } else { format!("{said} {about}") }
}

fn row(c: &Value, all_refused: Option<&str>, at_menu: Option<&str>) -> Row {
    let name = str_of(c, "name");
    let label = if c["label"].is_string() {
        str_of(c, "label")
    } else {
        humanize(&name)
    };
    let set = Setter::new(CHEAT_SET, json!({ "name": name }), "value");
    let row = match str_of(c, "kind").as_str() {
        "choice" => {
            let choices = list(c, "choices")
                .iter()
                .map(|x| (x["value"].clone(), str_of(x, "label")))
                .collect();
            Row::choice(label, c["value"].clone(), choices, set)
        }
        // A command that runs once when set to true: it has no value to show.
        "action" => Row::action(label, Call::new(CHEAT_SET, json!({ "name": name, "value": true }))),
        _ => Row::toggle(label, c["value"].as_bool().unwrap_or(false), set),
    }
    .about(about(c));
    let own = c["refused"].as_str();
    match all_refused.or(own).or(at_menu) {
        Some(why) => row.disabled(why),
        None => row,
    }
}

/// What to list for the cheats that are on, from a `cheat.list` answer
/// (the watermark's cheat line): each switch that is on by its label, and
/// a choice that is not at its normal value (game speed other than 1x) by
/// the choice's label (`0.5x`). A one-shot (`kind` `action`) is never on: its
/// `value` says only that it waits for the next tick.
pub fn active_cheats(v: &Value) -> Vec<String> {
    list(v, "cheats")
        .iter()
        .filter_map(|c| {
            let label = if c["label"].is_string() {
                str_of(c, "label")
            } else {
                humanize(&str_of(c, "name"))
            };
            match str_of(c, "kind").as_str() {
                "action" => None,
                "choice" => {
                    let now = c["value"].as_f64()?;
                    if now == 1.0 {
                        return None;
                    }
                    let name = list(c, "choices")
                        .iter()
                        .find(|x| x["value"].as_f64() == Some(now))
                        .map(|x| str_of(x, "label"))
                        .unwrap_or_else(|| format!("{now}x"));
                    Some(name)
                }
                _ => (c["value"].as_bool() == Some(true)).then_some(label),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::model::Call;
    use crate::sources::fake::Game;

    #[test]
    fn active_cheats_are_the_switches_on_and_a_speed_that_is_not_1x() {
        let mut g = Game {
            god: true,
            speed: 0.5,
            ..Game::default()
        };
        let v = g.call(&Call::bare("cheat.list")).unwrap();
        // God mode (set here), the speed, and noclip (on in the fake).
        assert_eq!(active_cheats(&v), ["God mode", "0.5x", "Noclip"]);
        g.speed = 1.0;
        g.god = false;
        let v = g.call(&Call::bare("cheat.list")).unwrap();
        assert_eq!(active_cheats(&v), ["Noclip"]);
        assert!(active_cheats(&json!({"cheats": []})).is_empty());
    }

    #[test]
    fn a_one_shot_is_never_on_in_the_watermark_and_is_an_action_row() {
        let v = json!({"refused": null, "cheats": [
            {"name": "god", "label": "God mode", "kind": "bool", "value": true},
            {"name": "all_weapons", "label": "All weapons", "kind": "action", "value": true,
             "about": "puts every weapon in", "refused": null},
        ]});
        // A queued action is a value of true for a tick: not an active cheat.
        assert_eq!(active_cheats(&v), ["God mode"]);
        let out = rows(&v, &["all_weapons"], None);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].edit,
            crate::model::Edit::Action(Call::new("cheat.set", json!({"name": "all_weapons", "value": true})))
        );
        assert_eq!(out[0].disabled, None);
        // Refused, or at the main menu, it is greyed like any cheat row.
        let off = rows(&json!({"refused": null, "cheats": [
            {"name": "all_weapons", "kind": "action", "value": false, "refused": "a co-op session"},
        ]}), &["all_weapons"], None);
        assert_eq!(off[0].disabled.as_deref(), Some("a co-op session"));
        let menu = rows(&v, &["all_weapons"], Some("no game is running"));
        assert_eq!(menu[0].disabled.as_deref(), Some("no game is running"));
        // The others list picks one up for a cheat no page names.
        let other = others(&v, &["god"], None);
        assert_eq!(other.len(), 1);
        assert!(matches!(other[0].edit, crate::model::Edit::Action(_)));
    }

    #[test]
    fn an_action_that_did_nothing_says_why_in_its_help_and_one_that_did_does_not() {
        let v = json!({"refused": null, "cheats": [
            {"name": "all_powerups", "kind": "action", "value": false, "about": "puts every powerup in",
             "last": {"done": false, "why": "this map lists no powerups"}},
            {"name": "all_weapons", "kind": "action", "value": false, "about": "puts every weapon in",
             "last": {"done": true}},
            {"name": "all_vehicles", "kind": "action", "value": false, "about": "", "last": null},
            {"name": "medusa", "kind": "bool", "value": false, "about": "kills"},
        ]});
        let out = rows(&v, &["all_powerups", "all_weapons", "all_vehicles", "medusa"], None);
        assert_eq!(
            out[0].about,
            "Last try failed: this map lists no powerups. puts every powerup in"
        );
        assert_eq!(out[1].about, "puts every weapon in");
        assert_eq!(out[2].about, "");
        assert_eq!(out[3].about, "kills");
    }

    #[test]
    fn a_cheat_refused_on_its_own_greys_only_its_row() {
        // A networked game's host: game speed refused, the rest on offer.
        let why = "a networked game: game speed would not reach the guests";
        let v = json!({"refused": null, "cheats": [
            {"name": "god", "label": "God mode", "kind": "bool", "value": false, "about": ""},
            {"name": "game_speed", "label": "Game speed", "kind": "choice", "value": 1.0,
             "refused": why, "choices": [{"value": 1.0, "label": "1x"}, {"value": 2.0, "label": "2x"}]},
        ]});
        let out = rows(&v, &["god", "game_speed"], None);
        let labels: Vec<_> = out.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["God mode", "Game speed"], "no Cheats are off row");
        assert_eq!(out[0].disabled, None);
        assert_eq!(out[1].disabled.as_deref(), Some(why));
    }
}
