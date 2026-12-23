//! Cheats: the original debug menu's Cheats menu, its labels and its order,
//! over `cheat.list` and `cheat.set`, then its Drop Objects
//! ([`super::drop`]). Below them are the debug build's other cheats: the
//! reflexive damage switch its Objects menu kept under damage debugging,
//! `cheat_all_weapons`, the last row of its Audio menu, and the two its
//! console alone offered, by their console names. The camouflage command
//! also takes false: its "off" row sits under the divider, so the original's
//! nine rows (Drop Objects the ninth) keep their place. The globals it kept
//! on no menu (valhalla, chevy, omnipotent, super jump) follow, each only
//! when the game lists it.
//!
//! A switch is a toggle of its `cheat.set {name, value}`; a one-shot (a
//! cheat `cheat.list` gives the kind `action`) is an action that sends
//! `cheat.set {name, value: true}`. A cheat this game does not list keeps
//! its place, greyed. Refusals grey rows as on every cheat row: all of
//! them while cheats are off, one with its own reason, every one at the
//! main menu.

use serde_json::{Value, json};

use super::method::{CHEAT_LIST, CHEAT_SET, SIM_SESSION, STATUS};
use super::{at_menu, get, list, problem, str_of};
use crate::model::{Answer, Call, Row, Section, Setter};

/// The page's id.
pub(super) const PAGE: &str = "cheats";

/// The original Cheats menu's cheats, in its order: (label, cheat name).
/// Drop Objects follows them.
pub(super) const MENU: [(&str, &str); 8] = [
    ("teleport to camera", "teleport_to_camera"),
    ("deathless player", "god"),
    ("infinite ammo", "infinite_ammo"),
    ("bottomless clip", "bottomless_clip"),
    ("bump possession", "bump_possession"),
    ("jetpack", "jetpack"),
    ("medusa", "medusa"),
    ("active camouflage", "active_camouflage"),
];

/// The second row of a command that also takes false: (label, cheat name).
/// The debug build's command takes a boolean; the menu offers both values as
/// two actions, since the command keeps no state a switch could show. It
/// stays out of the original's rows above the divider.
pub(super) const OFF_ROW: (&str, &str) = ("active camouflage off", "active_camouflage");

/// The debug build's other cheats: (label, cheat name).
pub(super) const ELSEWHERE: [(&str, &str); 4] = [
    ("reflexive damage", "reflexive_damage_effects"),
    ("cheat_all_weapons", "all_weapons"),
    ("cheat_all_vehicles", "all_vehicles"),
    ("cheat_all_powerups", "all_powerups"),
];

/// Switches the debug build has as globals on none of its menus, named as its
/// console names them. A row appears only when this game lists the cheat, in
/// this order after [`ELSEWHERE`]; none is shown for one it does not.
pub(super) const LISTED_LATER: [(&str, &str); 4] = [
    ("cheat_valhalla", "valhalla"),
    ("cheat_chevy", "chevy"),
    ("cheat_omnipotent", "omnipotent"),
    ("cheat_super_jump", "super_jump"),
];

/// The divider over [`ELSEWHERE`].
pub(super) const ELSEWHERE_HEADING: &str = "Other cheats";

/// Why a cheat this game does not list is greyed.
pub(super) const NOT_OFFERED: &str = "this game does not offer this cheat";

/// Every cheat name the page shows, so the Player page does not list them
/// again among its others.
pub(super) fn names() -> impl Iterator<Item = &'static str> {
    MENU.iter()
        .chain(&ELSEWHERE)
        .chain(&LISTED_LATER)
        .map(|(_, name)| *name)
}

pub fn section() -> Section {
    Section {
        id: PAGE.into(),
        title: "Cheats".into(),
        about: "the original debug menu's cheats, and Drop Objects".into(),
        calls: vec![Call::bare(CHEAT_LIST), Call::bare(SIM_SESSION), Call::bare(STATUS)],
        rows: cheat_rows,
    }
}

fn cheat_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Cheats", e)],
    };
    let menu = at_menu(a, 2);
    let refused = v["refused"].as_str();
    let cheats = list(&v, "cheats");
    let row = |(label, name): &(&str, &str)| original(&cheats, label, name, refused, menu.as_deref());
    let mut out: Vec<Row> = MENU.iter().map(row).collect();
    let mut drop = Row::open("Drop Objects", super::drop::PAGE).about("drop the original's objects in front of you");
    // A drop writes the simulation: the session, the cheats' own refusal and
    // the main menu all grey it, a failed call included (the pages under it
    // check again, as search and favourites reach them directly).
    if let Some(why) = super::drop::blocked(a, 1, 0, 2) {
        drop = drop.disabled(why);
    }
    out.push(drop);
    out.push(Row::heading(ELSEWHERE_HEADING));
    out.push(original_off(&cheats, OFF_ROW.0, OFF_ROW.1, refused, menu.as_deref()));
    out.extend(ELSEWHERE.iter().map(row));
    // A switch that came last has a row once the game lists it.
    out.extend(LISTED_LATER.iter().filter(|(_, name)| cheats.iter().any(|c| c["name"] == *name)).map(row));
    out
}

/// The row of cheat `name` under its original `label`: a one-shot's
/// action, or a switch's toggle; greyed when this game does not list it,
/// or with the first reason it is refused.
fn original(cheats: &[Value], label: &str, name: &str, all_refused: Option<&str>, at_menu: Option<&str>) -> Row {
    let Some(c) = cheats.iter().find(|c| c["name"] == name) else {
        return Row::info(label, "").disabled(NOT_OFFERED);
    };
    let row = match str_of(c, "kind").as_str() {
        "action" => Row::action(label, Call::new(CHEAT_SET, json!({"name": name, "value": true}))),
        _ => Row::toggle(
            label,
            c["value"].as_bool().unwrap_or(false),
            Setter::new(CHEAT_SET, json!({"name": name}), "value"),
        ),
    }
    .about(super::cheats::about(c));
    match all_refused.or(c["refused"].as_str()).or(at_menu) {
        Some(why) => row.disabled(why),
        None => row,
    }
}

/// The row that sends `false` to a command that takes a boolean (camouflage
/// off): greyed like [`original`], and when this game's cheat is not an
/// action that takes false.
fn original_off(cheats: &[Value], label: &str, name: &str, all_refused: Option<&str>, at_menu: Option<&str>) -> Row {
    let Some(c) = cheats.iter().find(|c| c["name"] == name && c["kind"] == "action") else {
        return Row::info(label, "").disabled(NOT_OFFERED);
    };
    let row = Row::action(label, Call::new(CHEAT_SET, json!({"name": name, "value": false})))
        .about(super::cheats::with_last(c, "takes the effect of the command off again"));
    match all_refused.or(c["refused"].as_str()).or(at_menu) {
        Some(why) => row.disabled(why),
        None => row,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::fake::{Game, page, row};
    use super::*;
    use crate::model::Edit;

    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.label.as_str()).collect()
    }

    #[test]
    fn the_page_is_the_original_cheats_menu_then_the_other_cheats() {
        let rows = page(&mut Game::default(), PAGE);
        assert_eq!(
            labels(&rows),
            [
                "teleport to camera",
                "deathless player",
                "infinite ammo",
                "bottomless clip",
                "bump possession",
                "jetpack",
                "medusa",
                "active camouflage",
                "Drop Objects",
                ELSEWHERE_HEADING,
                "active camouflage off",
                "reflexive damage",
                "cheat_all_weapons",
                "cheat_all_vehicles",
                "cheat_all_powerups",
            ]
        );
        assert_eq!(row(&rows, "Drop Objects").edit, Edit::Open("cheats/drop".into()));
        assert!(row(&rows, ELSEWHERE_HEADING).heading);
    }

    #[test]
    fn a_switch_sets_its_cheat_and_a_one_shot_sends_true() {
        let mut g = Game::default();
        let rows = page(&mut g, PAGE);
        let jet = row(&rows, "jetpack");
        assert_eq!(jet.edit, Edit::Bool);
        assert_eq!(
            jet.set.as_ref().unwrap().call(json!(true)),
            Call::new("cheat.set", json!({"name": "jetpack", "value": true}))
        );
        let god = row(&rows, "deathless player");
        assert_eq!(god.set.as_ref().unwrap().call(json!(true)).params["name"], "god");
        for (label, name) in [
            ("teleport to camera", "teleport_to_camera"),
            ("active camouflage", "active_camouflage"),
            ("cheat_all_weapons", "all_weapons"),
        ] {
            assert_eq!(
                row(&rows, label).edit,
                Edit::Action(Call::new("cheat.set", json!({"name": name, "value": true}))),
                "{label}"
            );
        }
        g.jetpack = true;
        assert_eq!(row(&page(&mut g, PAGE), "jetpack").value, json!(true));
    }

    #[test]
    fn a_cheat_the_game_does_not_list_keeps_its_place_greyed() {
        let rows = page(&mut Game::default(), PAGE);
        for label in ["cheat_all_vehicles", "cheat_all_powerups"] {
            let r = row(&rows, label);
            assert_eq!((r.edit.clone(), r.disabled.as_deref()), (Edit::None, Some(NOT_OFFERED)), "{label}");
        }
    }

    #[test]
    fn refusals_grey_the_rows() {
        // One cheat's own refusal greys only its row.
        let mut g = Game { bump_refused: Some("a co-op session".into()), ..Game::default() };
        let rows = page(&mut g, PAGE);
        assert_eq!(row(&rows, "bump possession").disabled.as_deref(), Some("a co-op session"));
        assert_eq!(row(&rows, "jetpack").disabled, None);
        // Cheats off greys every cheat; a co-op session's writes grey Drop Objects.
        let mut g = Game { cheats_refused: Some("Xbox Live".into()), kind: "coop_host", ..Game::default() };
        let rows = page(&mut g, PAGE);
        for (label, _) in MENU {
            assert_eq!(row(&rows, label).disabled.as_deref(), Some("Xbox Live"), "{label}");
        }
        assert!(row(&rows, "Drop Objects").disabled.is_some());
        // At the main menu nothing acts.
        let mut g = Game { mode: "main_menu", ..Game::default() };
        let rows = page(&mut g, PAGE);
        assert!(row(&rows, "medusa").disabled.is_some());
        assert!(row(&rows, "Drop Objects").disabled.is_some());
    }
    #[test]
    fn a_command_that_did_nothing_says_why_in_its_row_help() {
        let mut a: Vec<Answer> = super::super::fake::section(PAGE)
            .calls
            .iter()
            .map(|c| Some(Game::default().call(c)))
            .collect();
        a[0] = Some(Ok(json!({"refused": null, "cheats": [
            {"name": "all_powerups", "kind": "action", "value": false, "refused": null,
             "about": "puts every powerup in", "last": {"done": false, "why": "this map lists no powerups"}},
            {"name": "all_weapons", "kind": "action", "value": false, "refused": null,
             "about": "puts every weapon in", "last": {"done": true}},
        ]})));
        let rows = cheat_rows(&a);
        assert_eq!(
            row(&rows, "cheat_all_powerups").about,
            "Last try failed: this map lists no powerups. puts every powerup in"
        );
        assert_eq!(row(&rows, "cheat_all_weapons").about, "puts every weapon in");
    }

    /// What the classic page shows of a help text: 40 columns, three lines.
    fn shown(text: &str) -> String {
        let lines = crate::layout::wrap_phrases(text, crate::layout::CLASSIC_COLS);
        lines.into_iter().take(3).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_reason_a_command_failed_survives_the_classic_help_clipping() {
        let mut a: Vec<Answer> = super::super::fake::section(PAGE)
            .calls
            .iter()
            .map(|c| Some(Game::default().call(c)))
            .collect();
        let failed = json!({"done": false, "why": "this map lists no powerups"});
        a[0] = Some(Ok(json!({"refused": null, "cheats": [
            {"name": "all_powerups", "kind": "action", "value": false, "refused": null,
             "about": "drops every powerup the game lists around the first player", "last": failed},
            {"name": "active_camouflage", "kind": "action", "value": false, "refused": null,
             "about": "puts the first local user's unit in active camouflage, or takes it off", "last": failed},
        ]})));
        let rows = cheat_rows(&a);
        for label in ["cheat_all_powerups", "active camouflage", "active camouflage off"] {
            let about = row(&rows, label).about.clone();
            assert!(about.starts_with("Last try failed: this map lists no powerups."), "{label}: {about}");
            assert!(shown(&about).contains("this map lists no powerups."), "{label}: {about}");
        }
    }

    #[test]
    fn the_first_nine_rows_are_the_originals_with_drop_objects_ninth() {
        let rows = page(&mut Game { late_switches: true, ..Game::default() }, PAGE);
        assert_eq!(
            labels(&rows)[..9],
            [
                "teleport to camera",
                "deathless player",
                "infinite ammo",
                "bottomless clip",
                "bump possession",
                "jetpack",
                "medusa",
                "active camouflage",
                "Drop Objects",
            ]
        );
        assert!(rows[9].heading);
    }

    #[test]
    fn later_switches_show_under_other_cheats_once_listed() {
        // Not listed: no row at all, not even a greyed one.
        let rows = page(&mut Game::default(), PAGE);
        for (label, _) in LISTED_LATER {
            assert!(rows.iter().all(|r| r.label != label), "{label}");
        }
        // Listed: after the other cheats, in this order, as switches.
        let mut g = Game { late_switches: true, ..Game::default() };
        let rows = page(&mut g, PAGE);
        let labels = labels(&rows);
        let tail = labels.len() - 4;
        assert_eq!(labels[tail..], ["cheat_valhalla", "cheat_chevy", "cheat_omnipotent", "cheat_super_jump"]);
        assert!(tail > rows.iter().position(|r| r.label == ELSEWHERE_HEADING).unwrap());
        for (label, name) in LISTED_LATER {
            let r = row(&rows, label);
            assert_eq!(r.edit, Edit::Bool, "{label}");
            assert_eq!(r.set.as_ref().unwrap().call(json!(true)).params["name"], name);
            assert_eq!(r.disabled, None);
        }
        // And the Player page does not list the later ones twice.
        let player = page(&mut g, "player");
        assert!(player.iter().all(|r| r.label != "Valhalla" && r.label != "Super jump"));
    }

    #[test]
    fn a_simulation_refusal_greys_the_cheats_and_the_drop_row_alike() {
        let mut g = Game { simulation_refused: Some("a co-op session".into()), ..Game::default() };
        let rows = page(&mut g, PAGE);
        assert_eq!(row(&rows, "jetpack").disabled.as_deref(), Some("a co-op session"));
        assert_eq!(row(&rows, "Drop Objects").disabled.as_deref(), Some("a co-op session"));
        assert_eq!(row(&rows, "active camouflage off").disabled.as_deref(), Some("a co-op session"));
    }

    #[test]
    fn a_networked_host_greys_the_commands_and_drop_objects_but_not_the_switches() {
        let why = "a networked game: nothing here replicates this command to the guests";
        let mut g = Game { commands_refused: Some(why.into()), late_switches: true, ..Game::default() };
        let rows = page(&mut g, PAGE);
        for label in ["teleport to camera", "active camouflage", "active camouflage off", "cheat_all_weapons", "Drop Objects"] {
            assert_eq!(row(&rows, label).disabled.as_deref(), Some(why), "{label}");
        }
        for label in ["deathless player", "jetpack", "medusa", "reflexive damage", "cheat_valhalla", "cheat_super_jump"] {
            assert_eq!(row(&rows, label).disabled, None, "{label}");
        }
    }

    #[test]
    fn camouflage_has_an_on_row_and_an_explicit_off_row() {
        let rows = page(&mut Game::default(), PAGE);
        assert_eq!(
            row(&rows, "active camouflage").edit,
            Edit::Action(Call::new("cheat.set", json!({"name": "active_camouflage", "value": true})))
        );
        let off = row(&rows, "active camouflage off");
        assert_eq!(
            off.edit,
            Edit::Action(Call::new("cheat.set", json!({"name": "active_camouflage", "value": false})))
        );
        assert_eq!(off.disabled, None);
        // It stays under the divider: the original's nine rows keep theirs.
        let divider = rows.iter().position(|r| r.label == ELSEWHERE_HEADING).unwrap();
        let at = rows.iter().position(|r| r.label == "active camouflage off").unwrap();
        assert_eq!(at, divider + 1);
        let mut g = Game { mode: "main_menu", ..Game::default() };
        let rows = page(&mut g, PAGE);
        assert!(row(&rows, "active camouflage off").disabled.is_some());
        let mut g = Game { cheats_refused: Some("Xbox Live".into()), ..Game::default() };
        let rows = page(&mut g, PAGE);
        assert_eq!(row(&rows, "active camouflage off").disabled.as_deref(), Some("Xbox Live"));
    }

    #[test]
    fn the_cheats_page_greys_drop_objects_when_a_drop_is_refused() {
        // Cheats off, the main menu and a co-op session each grey it.
        for g in [
            Game { cheats_refused: Some("Xbox Live".into()), ..Game::default() },
            Game { mode: "main_menu", ..Game::default() },
            Game { kind: "coop_host", ..Game::default() },
        ] {
            let mut g = g;
            assert!(row(&page(&mut g, PAGE), "Drop Objects").disabled.is_some());
        }
        assert_eq!(row(&page(&mut Game::default(), PAGE), "Drop Objects").disabled, None);
        // A failed session query greys it too.
        let mut a: Vec<Answer> = super::super::fake::section(PAGE)
            .calls
            .iter()
            .map(|c| Some(Game::default().call(c)))
            .collect();
        a[1] = Some(Err("sim.session failed".into()));
        assert_eq!(
            row(&cheat_rows(&a), "Drop Objects").disabled.as_deref(),
            Some("sim.session failed")
        );
    }
}
