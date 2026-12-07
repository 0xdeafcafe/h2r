//! Settings: every setting `settings.list {}` gives (no prefix), grouped by
//! what it is for into sub-pages (Video, Controls, Co-op, Skulls, ...).
//!
//! The first page of Settings lists the groups that have settings. Each
//! group is a page of its own that asks for the whole list and keeps the
//! keys whose prefix it owns; a key no group owns lands in Other, so a
//! setting added later is never missing from the menu.
//!
//! A setting that applies after a restart is greyed ("takes effect on
//! restart"), and so is one locked for this run by a flag or env var.
//!
//! The Sandbox page leads with one action, [`APPLY`]: the sandbox rows
//! change what the level's next load builds, and the action reloads the
//! running level in it now (`sandbox.apply`). A row change does not reload
//! by itself: stepping through a choice, or a preset that moves five axes
//! at once, would reload the level at every step.

use serde_json::{Value, json};

use super::method::{METHODS, SANDBOX_APPLY, SETTINGS_LIST, SETTINGS_SET, SIM_SESSION, STATUS};
use super::{at_menu, get, humanize, list, problem, str_of, writes_blocked};
use crate::model::{Answer, Call, Row, Section, Setter, text};

/// (id, title, key prefixes), in the order shown. A key goes to the first
/// group with a prefix of it.
const GROUPS: [(&str, &str, &[&str]); 9] = [
    ("video", "Video", &["graphics."]),
    (
        "controls",
        "Controls",
        &["controls.", "pad.", "pad_speaker.", "steam_pad.", "touch."],
    ),
    ("coop", "Co-op", &["coop."]),
    ("skulls", "Skulls", &["skulls."]),
    ("theater", "Theater", &["theater."]),
    ("superbounce", "Superbounce", &["superbounce."]),
    (
        "sandbox",
        "Sandbox",
        &["game.sandbox", "game.physics", "halo1."],
    ),
    (
        "modes",
        "Game modes",
        &["campaign.", "multiplayer.", "variants.", "live."],
    ),
    ("appearance", "Appearance", &["appearance."]),
];

/// The group a key belongs to, as an index into [`GROUPS`]; `GROUPS.len()`
/// is Other.
fn group_of(key: &str) -> usize {
    GROUPS
        .iter()
        .position(|(_, _, ps)| ps.iter().any(|p| key.starts_with(p)))
        .unwrap_or(GROUPS.len())
}

pub fn section() -> Section {
    Section {
        id: "settings".into(),
        title: "Settings".into(),
        about: "every setting, by what it is for".into(),
        calls: vec![Call::bare(SETTINGS_LIST)],
        rows: group_rows,
    }
}

pub fn pages() -> Vec<Section> {
    let mut out = vec![
        page::<0>(),
        page::<1>(),
        page::<2>(),
        page::<3>(),
        page::<4>(),
        page::<5>(),
        sandbox_page(),
        page::<7>(),
        page::<8>(),
    ];
    out.push(Section {
        id: "settings/other".into(),
        title: "Other".into(),
        about: "settings no group owns".into(),
        calls: vec![Call::bare(SETTINGS_LIST)],
        rows: settings_in::<9>,
    });
    out
}

fn page<const G: usize>() -> Section {
    let (id, title, _) = GROUPS[G];
    Section {
        id: format!("settings/{id}"),
        title: title.into(),
        about: format!("{title} settings"),
        calls: vec![Call::bare(SETTINGS_LIST)],
        rows: settings_in::<G>,
    }
}

/// The Sandbox group's index in [`GROUPS`].
const SANDBOX: usize = 6;

/// The Sandbox page's action row.
pub const APPLY: &str = "Apply to this game (reloads the level)";

/// The Sandbox group's page: [`APPLY`], then its settings. Besides the
/// list it asks what the session allows (`sim.session`), whether a game
/// runs (`session.status`) and whether this game offers the reload
/// (`session.methods`), to grey the action with the reason.
fn sandbox_page() -> Section {
    let (id, title, _) = GROUPS[SANDBOX];
    Section {
        id: format!("settings/{id}"),
        title: title.into(),
        about: format!("{title} settings, and reloading this game in them"),
        calls: vec![
            Call::bare(SETTINGS_LIST),
            Call::bare(SIM_SESSION),
            Call::bare(STATUS),
            Call::bare(METHODS),
        ],
        rows: sandbox_rows,
    }
}

fn sandbox_rows(a: &[Answer]) -> Vec<Row> {
    let mut rows = vec![apply_row(a)];
    rows.extend(settings_in::<SANDBOX>(a));
    rows
}

/// [`APPLY`]: `sandbox.apply`, asked twice as Restart map is, since it
/// starts the level again. Greyed with the reason when the session takes
/// no host writes, no game runs, or the game serves no store levels.
fn apply_row(a: &[Answer]) -> Row {
    let row = Row::action(APPLY, Call::bare(SANDBOX_APPLY))
        .confirm()
        .on_ok(applied_toast)
        .about(
            "reloads the level in the sandbox below: the same map, mode, game variant and \
             players; press again to confirm. A sandbox that can't build the level says why, \
             and the game goes on as it was",
        );
    let why = writes_blocked(a, 1)
        .or_else(|| at_menu(a, 2))
        .or_else(|| not_offered(a, 3));
    match why {
        Some(w) => row.disabled(w),
        None => row,
    }
}

/// Why `session.methods` at `i` has no `sandbox.apply`; `None` when it has.
fn not_offered(a: &[Answer], i: usize) -> Option<String> {
    let v = match get(a, i) {
        Ok(v) => v,
        Err(e) => return Some(e),
    };
    let offered = v
        .as_array()
        .is_some_and(|m| m.iter().any(|n| n.as_str() == Some(SANDBOX_APPLY)));
    (!offered).then(|| {
        "this game can't reload in another sandbox (no store levels, or a film is \
         playing); the sandbox applies at the next load"
            .to_owned()
    })
}

/// `sandbox.apply`'s answer (`{map, sandbox, ...}`) as the toast says it.
fn applied_toast(v: &Value) -> String {
    let map = v["map"].as_str().unwrap_or("the level");
    format!("reloading {map} in {}", sandbox_name(v["sandbox"].as_str().unwrap_or("")))
}

/// A sandbox id as a player says it.
fn sandbox_name(id: &str) -> String {
    match id {
        "native" => "its own game's sandbox".into(),
        "halo1" => "Halo 1's sandbox".into(),
        "halo2" => "Halo 2's sandbox".into(),
        "halo3" => "Halo 3's sandbox".into(),
        "" => "the chosen sandbox".into(),
        id if id.starts_with("mix:") => "the custom sandbox".into(),
        id => format!("sandbox {id}"),
    }
}

/// The first page: a row for each group that has settings, saying how many.
fn group_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Settings", e)],
    };
    let mut counts = [0usize; GROUPS.len() + 1];
    for s in list(&v, "settings") {
        counts[group_of(&str_of(&s, "key"))] += 1;
    }
    let mut out: Vec<Row> = GROUPS
        .iter()
        .enumerate()
        .filter(|(i, _)| counts[*i] > 0)
        .map(|(i, (id, title, _))| {
            Row::open(*title, &format!("settings/{id}")).about(format!("{} settings", counts[i]))
        })
        .collect();
    if counts[GROUPS.len()] > 0 {
        out.push(Row::open("Other", "settings/other").about(format!(
            "{} settings",
            counts[GROUPS.len()]
        )));
    }
    if out.is_empty() {
        out.push(Row::info("No settings", ""));
    }
    out
}

/// A group's page: the settings it owns.
fn settings_in<const G: usize>(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Settings", e)],
    };
    let rows: Vec<Row> = list(&v, "settings")
        .iter()
        .filter(|s| group_of(&str_of(s, "key")) == G)
        .map(setting_row)
        .collect();
    if rows.is_empty() {
        return vec![Row::info("No settings", "")];
    }
    rows
}

/// A `settings.list` entry: `{key, label, kind, value, apply, locked?,
/// choices?, steps?, min?, max?, help}`.
pub fn setting_row(s: &Value) -> Row {
    let key = str_of(s, "key");
    let label = if s["label"].is_string() {
        str_of(s, "label")
    } else {
        humanize(key.rsplit('.').next().unwrap_or(&key))
    };
    let set = Setter::new(SETTINGS_SET, json!({ "key": key }), "value");
    let v = s["value"].clone();
    let row = match str_of(s, "kind").as_str() {
        "bool" => Row::toggle(label, v.as_bool().unwrap_or(false), set),
        "choice" => {
            let choices = list(s, "choices")
                .iter()
                .map(|c| (c["value"].clone(), str_of(c, "label")))
                .collect();
            Row::choice(label, v, choices, set)
        }
        "int" => {
            // The Video screen's steps (`{value, label}` or bare numbers),
            // as a choice.
            let steps: Vec<(Value, String)> = list(s, "steps")
                .iter()
                .map(|x| match x.get("value") {
                    Some(v) => (v.clone(), str_of(x, "label")),
                    None => (x.clone(), text(x)),
                })
                .collect();
            if steps.len() > 1 {
                Row::choice(label, v, steps, set)
            } else {
                let min = s["min"].as_i64().unwrap_or(i64::MIN);
                let max = s["max"].as_i64().unwrap_or(i64::MAX);
                Row::int(label, v.as_i64().unwrap_or(min), 1, (min, max), set)
            }
        }
        _ => Row::info(label, v),
    };
    let help = str_of(s, "help");
    let row = match s["apply"].as_str() {
        Some("next_map") => row.about(format!("{help} Applies at the next map.").trim().to_owned()),
        _ => row.about(help),
    };
    match (s["apply"].as_str(), s["locked"].as_str()) {
        (_, Some(by)) => row.disabled(format!("set by {by} for this run")),
        (Some("restart"), _) => row.disabled("takes effect on restart"),
        _ => match s["restart"].as_str() {
            Some(why) => row.disabled(format!("takes effect on restart: {why}")),
            None => row,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Game, page, row};
    use super::*;
    use crate::model::Edit;

    #[test]
    fn every_setting_lands_in_a_group_with_no_prefix_asked() {
        let mut g = Game::default();
        let rows = page(&mut g, "settings");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Video", "Controls", "Co-op", "Skulls", "Superbounce", "Sandbox", "Appearance", "Other"]
        );
        assert_eq!(row(&rows, "Video").edit, Edit::Open("settings/video".into()));
        assert_eq!(row(&rows, "Video").about, "2 settings");
        // The list was asked for whole.
        assert!(g.made("settings.list").iter().all(|c| c.params == json!({})));
    }

    #[test]
    fn video_lists_readable_rows_and_greys_restart_only_ones() {
        let mut g = Game::default();
        let rows = page(&mut g, "settings/video");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["Field of view", "Resolution"]);
        let fov = row(&rows, "Field of view");
        assert_eq!(fov.shown(), "70");
        assert_eq!(fov.stepped(-1), Some(json!(60)));
        assert_eq!(fov.disabled, None);
        let res = row(&rows, "Resolution");
        assert_eq!(res.disabled.as_deref(), Some("takes effect on restart"));
        assert_eq!(
            fov.set.as_ref().unwrap().call(json!(60)).to_string(),
            r#"settings.set {"key":"graphics.fov","value":60}"#
        );
    }

    #[test]
    fn locked_and_next_map_settings_say_so() {
        let mut g = Game::default();
        let sb = page(&mut g, "settings/superbounce");
        assert_eq!(sb[0].disabled.as_deref(), Some("set by env for this run"));
        let coop = page(&mut g, "settings/coop");
        assert_eq!(coop[0].label, "Max players");
        assert!(coop[0].about.contains("next map"));
        assert!(coop[0].disabled.is_none());
        assert_eq!(page(&mut g, "settings/skulls")[0].label, "Envy");
    }

    #[test]
    fn a_key_no_group_owns_goes_to_other() {
        let mut g = Game::default();
        let rows = page(&mut g, "settings/other");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "Brand new");
        assert_eq!(group_of("halo1.anything"), 6);
        assert_eq!(group_of("game.sandbox"), 6);
        assert_eq!(group_of("campaign.other"), 7);
        assert_eq!(group_of("appearance.primary"), 8);
        assert_eq!(group_of("zzz.q"), 9);
    }

    #[test]
    fn the_sandbox_page_leads_with_one_apply_action_over_its_settings() {
        let mut g = Game::default();
        let rows = page(&mut g, "settings/sandbox");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, [APPLY, "Sandbox"]);
        let apply = row(&rows, APPLY);
        assert_eq!(apply.edit, Edit::Action(Call::bare("sandbox.apply")));
        assert!(apply.confirm, "it starts the level again: asked twice");
        assert_eq!(apply.disabled, None);
        assert!(apply.about.contains("same map, mode, game variant and players"), "{}", apply.about);
        // A sandbox row only saves the setting: no reload rides on it.
        let set = row(&rows, "Sandbox").set.unwrap().call(json!(1));
        assert_eq!(set.method, "settings.set");
        assert!(g.made("sandbox.apply").is_empty());
        // The toast names the level and the sandbox it reloads in.
        let toast = apply.on_ok.unwrap().0;
        assert_eq!(
            toast(&json!({"queued": true, "map": "coagulation", "activation": 3, "sandbox": "halo1"})),
            "reloading coagulation in Halo 1's sandbox"
        );
        assert_eq!(
            toast(&json!({"map": "lockout", "sandbox": "mix:hud=halo1,weapons=halo2"})),
            "reloading lockout in the custom sandbox"
        );
    }

    #[test]
    fn the_apply_action_says_why_it_cannot_reload() {
        // No store levels, or a film: the game does not offer it.
        let mut g = Game { sandbox_reload: false, ..Game::default() };
        let apply = row(&page(&mut g, "settings/sandbox"), APPLY);
        assert!(apply.disabled.as_deref().unwrap().contains("next load"), "{:?}", apply.disabled);
        // A co-op session takes no host writes.
        let mut g = Game { kind: "coop_host", ..Game::default() };
        let apply = row(&page(&mut g, "settings/sandbox"), APPLY);
        assert!(apply.disabled.as_deref().unwrap().contains("co-op"), "{:?}", apply.disabled);
        // The main menu has no game to reload; the settings still change.
        let mut g = Game { mode: "main_menu", ..Game::default() };
        let rows = page(&mut g, "settings/sandbox");
        assert!(row(&rows, APPLY).disabled.as_deref().unwrap().contains("main menu"));
        assert_eq!(row(&rows, "Sandbox").disabled, None);
    }

    #[test]
    fn a_sandbox_that_cannot_build_is_the_calls_error() {
        // The menu shows a failed call's error as its toast
        // (`model::Menu`, "Waiting::Change"); the fake answers as the agent
        // does when the store refuses the level.
        let why = "coagulation cannot load in sandbox halo1: weapon.rifle.automatic: no row";
        let mut g = Game { sandbox_refusal: Some(why.into()), ..Game::default() };
        let apply = row(&page(&mut g, "settings/sandbox"), APPLY);
        let Edit::Action(call) = &apply.edit else { panic!("an action") };
        assert_eq!(g.call(call).unwrap_err(), why);
    }

    #[test]
    fn a_setting_without_a_label_is_named_from_its_key() {
        let r = setting_row(&json!({"key": "touch.auto_fire", "kind": "bool", "value": true, "help": "x"}));
        assert_eq!(r.label, "Auto fire");
    }
}
