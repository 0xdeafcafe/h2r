//! Drop Objects: the original debug menu's submenu of its Cheats menu, with
//! its submenus, labels and order. Each item names the tag the original
//! dropped; it is made in front of the local player (`sim.spawn`, as the
//! World page's pickers make theirs) when the loaded map has the tag
//! (`edit.tags`), and greyed when the map has not.
//!
//! A drop changes the simulation, so every level of it (the Cheats row, this
//! page, each submenu and each item, whichever way the page is reached:
//! search and favourites open a submenu directly) needs all of these, and
//! is greyed with the first reason that fails ([`blocked`]):
//!
//! * `sim.session` allows host writes (not a co-op session, not a client);
//! * `cheat.list` answers and does not refuse the commands (cheats
//!   off, Live, lockstep, co-op, and a networked host, which nothing here
//!   replicates a drop to: [`command_refusal`]);
//! * `session.status` answers and a game is running (not the main menu).
//!
//! A call that fails, or has not answered yet, counts as a refusal: nothing
//! is enabled on a guess.

use serde_json::{Value, json};

use super::method::{CHEAT_LIST, EDIT_TAGS, SIM_SESSION, SIM_SPAWN, SIM_VIEW, STATUS};
use super::world::{OBJECT_AHEAD, VEHICLE_AHEAD, spot};
use super::{at_menu, get, list, problem, str_of, tag_toast, writes_blocked};
use crate::model::{Answer, Call, Row, Section};

/// Why `cheat.list` refuses the commands, and so a drop: its own `refused`
/// (every cheat), else the first refusal of a cheat whose `reach` is
/// `command` (what makes, gives or moves objects: refused wherever the
/// simulation cheats are, and on a networked host too). A list with no such
/// cheat (or an older one that gives no reach) says nothing allows a drop, so
/// it refuses too.
pub(super) fn command_refusal(v: &Value) -> Option<String> {
    if let Some(why) = v["refused"].as_str() {
        return Some(why.to_owned());
    }
    let mut seen = false;
    for c in list(v, "cheats").iter().filter(|c| c["reach"] == "command") {
        seen = true;
        if let Some(why) = c["refused"].as_str() {
            return Some(why.to_owned());
        }
    }
    (!seen).then(|| "the cheat list names no command cheat".to_owned())
}

/// Why a drop is refused, from the answers at `session` (`sim.session`),
/// `cheats` (`cheat.list`) and `status` (`session.status`): the first that
/// says no, a failed or unanswered call included. `None` when all allow.
pub(super) fn blocked(a: &[Answer], session: usize, cheats: usize, status: usize) -> Option<String> {
    if let Some(why) = writes_blocked(a, session) {
        return Some(why);
    }
    match get(a, cheats) {
        Ok(v) => {
            if let Some(why) = command_refusal(&v) {
                return Some(why);
            }
        }
        Err(e) => return Some(e),
    }
    match get(a, status) {
        Ok(_) => at_menu(a, status),
        Err(e) => Some(e),
    }
}

/// The Drop Objects page's id.
pub(super) const PAGE: &str = "cheats/drop";

/// Why an item is greyed when the loaded map has no such tag.
pub(super) const NOT_LOADED: &str = "the loaded map has no such tag";

/// One item: its label, and the group and name of the tag it drops.
pub(super) struct Item {
    pub label: &'static str,
    pub group: &'static str,
    pub name: &'static str,
}

const fn item(label: &'static str, group: &'static str, name: &'static str) -> Item {
    Item { label, group, name }
}

/// One submenu: its page id, title, and items in order.
pub(super) struct Submenu {
    pub id: &'static str,
    pub title: &'static str,
    pub items: &'static [Item],
}

const WEAP: &str = "weap";
const EQIP: &str = "eqip";
const VEHI: &str = "vehi";
const BIPD: &str = "bipd";

/// The original's submenus. The tag names are the original's, less the
/// group extension it gave a weapon or equipment tag.
pub(super) static SUBMENUS: [Submenu; 7] = [
    Submenu {
        id: "cheats/drop/human_weapons",
        title: "Human Weapons",
        items: &[
            item("Frag Grenade", EQIP, "objects\\weapons\\grenade\\frag_grenade\\frag_grenade"),
            item("Pistol", WEAP, "objects\\weapons\\pistol\\magnum\\magnum"),
            item("SMG", WEAP, "objects\\weapons\\rifle\\smg\\smg"),
            item("Battle Rifle", WEAP, "objects\\weapons\\rifle\\battle_rifle\\battle_rifle"),
            item("Shotgun", WEAP, "objects\\weapons\\rifle\\shotgun\\shotgun"),
            item("Sniper Rifle", WEAP, "objects\\weapons\\rifle\\sniper_rifle\\sniper_rifle"),
            item("Rocket Launcher", WEAP, "objects\\weapons\\support_high\\rocket_launcher\\rocket_launcher"),
        ],
    },
    Submenu {
        id: "cheats/drop/covenant_weapons",
        title: "Covenant Weapons",
        items: &[
            item("Plasma Grenade", EQIP, "objects\\weapons\\grenade\\plasma_grenade\\plasma_grenade"),
            item("Plasma Charge", WEAP, "objects\\weapons\\grenade\\plasma_charge\\plasma_charge"),
            item("Energy Sword", WEAP, "objects\\weapons\\melee\\energy_blade\\energy_blade"),
            item("Jackal Shield", WEAP, "objects\\weapons\\melee\\jackal_shield\\jackal_shield"),
            item("Plasma Pistol", WEAP, "objects\\weapons\\pistol\\plasma_pistol\\plasma_pistol"),
            item("Needler", WEAP, "objects\\weapons\\pistol\\needler\\needler"),
            item("Plasma Rifle", WEAP, "objects\\weapons\\rifle\\plasma_rifle\\plasma_rifle"),
            item("Carbine", WEAP, "objects\\weapons\\rifle\\covenant_carbine\\covenant_carbine"),
            item("Beam Rifle", WEAP, "objects\\weapons\\rifle\\beam_rifle\\beam_rifle"),
            item("Flak Cannon", WEAP, "objects\\weapons\\support_high\\flak_cannon\\flak_cannon"),
            item("Brute Shot", WEAP, "objects\\weapons\\support_low\\brute_shot\\brute_shot"),
            item("Disintegrator", WEAP, "objects\\weapons\\support_low\\disintegrator\\disintegrator"),
        ],
    },
    Submenu {
        id: "cheats/drop/sentinel_weapons",
        title: "Sentinel Weapons",
        items: &[
            item("Beam Weapon", WEAP, "objects\\characters\\sentinel_aggressor\\weapons\\beam\\sentinel_aggressor_beam"),
            item("Needler Weapon", WEAP, "objects\\characters\\sentinel_aggressor\\weapons\\needler\\sentinel_aggressor_needler"),
            item(
                "Overcharge Weapon",
                WEAP,
                "objects\\characters\\sentinel_aggressor\\weapons\\charged_bolt\\sentinel_aggressor_charged_bolt",
            ),
            item("Grenade Weapon", WEAP, "objects\\characters\\sentinel_aggressor\\weapons\\grenade\\sentinel_aggressor_grenade"),
        ],
    },
    Submenu {
        id: "cheats/drop/human_vehicles",
        title: "Human Vehicles",
        items: &[
            item("Warthog", VEHI, "objects\\vehicles\\warthog\\warthog"),
            item("Scorpion", VEHI, "objects\\vehicles\\scorpion\\scorpion"),
            item("Pelican", VEHI, "objects\\vehicles\\pelican\\pelican"),
        ],
    },
    Submenu {
        id: "cheats/drop/covenant_vehicles",
        title: "Covenant Vehicles",
        items: &[
            item("Ghost", VEHI, "objects\\vehicles\\ghost\\ghost"),
            item("Banshee", VEHI, "objects\\vehicles\\banshee\\banshee"),
            item("Shadow", VEHI, "objects\\vehicles\\creep\\creep"),
            item("Spectre", VEHI, "objects\\vehicles\\spectre\\spectre"),
            item("Wraith", VEHI, "objects\\vehicles\\wraith\\wraith"),
            item("Phantom", VEHI, "objects\\vehicles\\phantom\\phantom"),
        ],
    },
    Submenu {
        id: "cheats/drop/bipeds",
        title: "Bipeds",
        items: &[
            item("Chief", BIPD, "objects\\characters\\masterchief\\masterchief"),
            item("Elite", BIPD, "objects\\characters\\elite\\elite"),
            item("Grunt", BIPD, "objects\\characters\\grunt\\grunt"),
            item("Marine", BIPD, "objects\\characters\\marine\\marine"),
            item("Jackal", BIPD, "objects\\characters\\jackal\\jackal"),
            item("Hunter", BIPD, "objects\\characters\\hunter\\hunter"),
            item("Cortana", BIPD, "objects\\characters\\cortana\\cortana"),
            item("Miranda", BIPD, "objects\\characters\\miranda\\miranda"),
            item("Lord Hood", BIPD, "objects\\characters\\lord_hood\\lord_hood"),
            item("Dervish", BIPD, "objects\\characters\\dervish\\dervish"),
            item("Brute", BIPD, "objects\\characters\\brute\\brute"),
            item("Prophet", BIPD, "objects\\characters\\prophet\\prophet_minor"),
            item("Heretic", BIPD, "objects\\characters\\heretic\\heretic"),
            item("Heretic Grunt", BIPD, "objects\\characters\\heretic_grunt\\heretic_grunt"),
            item("Gravemind", BIPD, "objects\\characters\\gravemind\\gravemind"),
            item("Flood Juggernaut", BIPD, "objects\\characters\\flood_juggernaut\\flood_juggernaut"),
        ],
    },
    Submenu {
        id: "cheats/drop/misc",
        title: "Misc",
        items: &[
            item("Netgame Ball", WEAP, "objects\\weapons\\multiplayer\\ball\\ball"),
            item("Netgame Flag", WEAP, "objects\\weapons\\multiplayer\\flag\\flag"),
        ],
    },
];

/// The groups a submenu's items are in, in first-use order: one
/// `edit.tags` call each.
fn groups(s: &Submenu) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for i in s.items {
        if !out.contains(&i.group) {
            out.push(i.group);
        }
    }
    out
}

/// Drop Objects and its submenus.
pub(super) fn pages() -> Vec<Section> {
    let mut out = vec![Section {
        id: PAGE.into(),
        title: "Drop Objects".into(),
        about: "the original's objects to drop, those the loaded map has".into(),
        calls: vec![Call::bare(SIM_SESSION), Call::bare(CHEAT_LIST), Call::bare(STATUS)],
        rows: drop_rows,
    }];
    out.push(submenu::<0>());
    out.push(submenu::<1>());
    out.push(submenu::<2>());
    out.push(submenu::<3>());
    out.push(submenu::<4>());
    out.push(submenu::<5>());
    out.push(submenu::<6>());
    out
}

fn drop_rows(a: &[Answer]) -> Vec<Row> {
    let off = blocked(a, 0, 1, 2);
    SUBMENUS
        .iter()
        .map(|s| {
            let row = Row::open(s.title, s.id);
            match &off {
                Some(why) => row.disabled(why.clone()),
                None => row,
            }
        })
        .collect()
}

/// Submenu `K`'s page: `edit.tags` for each of its groups, then `sim.view`,
/// `sim.session`, `cheat.list` and `session.status`.
fn submenu<const K: usize>() -> Section {
    let s = &SUBMENUS[K];
    let mut calls: Vec<Call> = groups(s)
        .into_iter()
        .map(|g| Call::new(EDIT_TAGS, json!({"group": g, "limit": 1000})))
        .collect();
    calls.push(Call::new(SIM_VIEW, json!({"roots": ["player"]})));
    calls.push(Call::bare(SIM_SESSION));
    calls.push(Call::bare(CHEAT_LIST));
    calls.push(Call::bare(STATUS));
    Section {
        id: s.id.into(),
        title: s.title.into(),
        about: format!("drop one of the original's {} in front of you", s.title.to_lowercase()),
        calls,
        rows: submenu_rows::<K>,
    }
}

/// The datum of the loaded tag named `name` in an `edit.tags` answer, by
/// its name as the original wrote it (case and slashes aside).
fn loaded(tags: &Value, name: &str) -> Option<String> {
    let same = |n: &str| n.replace('/', "\\").eq_ignore_ascii_case(name);
    list(tags, "tags")
        .iter()
        .find(|t| t["name"].as_str().is_some_and(same))
        .map(|t| str_of(t, "tag"))
}

fn submenu_rows<const K: usize>(a: &[Answer]) -> Vec<Row> {
    let s = &SUBMENUS[K];
    let groups = groups(s);
    let mut tags = Vec::with_capacity(groups.len());
    for (i, g) in groups.iter().enumerate() {
        match get(a, i) {
            Ok(v) => tags.push((*g, v)),
            Err(e) => return vec![problem(s.title, e)],
        }
    }
    let view = groups.len();
    let off = blocked(a, view + 1, view + 2, view + 3);
    s.items
        .iter()
        .map(|it| {
            let ahead = if it.group == VEHI { VEHICLE_AHEAD } else { OBJECT_AHEAD };
            let found = tags.iter().find(|(g, _)| *g == it.group).and_then(|(_, v)| loaded(v, it.name));
            let Some(tag) = found else {
                return Row::info(it.label, "").disabled(NOT_LOADED);
            };
            let (pos, yaw, why) = match spot(a, view, ahead) {
                Ok((pos, yaw)) => (pos, yaw, off.clone()),
                Err(e) => ([0.0; 3], 0.0, off.clone().or(Some(e))),
            };
            let row = Row::action(it.label, Call::new(SIM_SPAWN, json!({"tag": tag, "pos": pos, "yaw": yaw})))
                .on_ok(|v| tag_toast("dropped", v, "tag"))
                .about("drops it in front of you");
            match why {
                Some(why) => row.disabled(why),
                None => row,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::fake::{Game, page, row, section};
    use super::*;
    use crate::model::Edit;

    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.label.as_str()).collect()
    }

    /// The `sim.spawn` call of a row, its tag and its position.
    fn spawn(r: &Row) -> (String, Vec<f64>) {
        let Edit::Action(call) = &r.edit else { panic!("{} is not an action", r.label) };
        assert_eq!(call.method, "sim.spawn");
        let pos = call.params["pos"].as_array().unwrap().iter().map(|c| c.as_f64().unwrap()).collect();
        (str_of(&call.params, "tag"), pos)
    }

    fn near(got: &[f64], want: [f64; 3]) {
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 1e-9, "{got:?}");
        }
    }

    #[test]
    fn drop_objects_lists_the_original_submenus_in_order() {
        let rows = page(&mut Game::default(), PAGE);
        assert_eq!(
            labels(&rows),
            ["Human Weapons", "Covenant Weapons", "Sentinel Weapons", "Human Vehicles", "Covenant Vehicles", "Bipeds", "Misc"]
        );
        assert_eq!(rows[5].edit, Edit::Open("cheats/drop/bipeds".into()));
        let bipeds = page(&mut Game::default(), "cheats/drop/bipeds");
        assert_eq!(bipeds.len(), 16);
        assert_eq!(bipeds[0].label, "Chief");
        assert_eq!(bipeds[15].label, "Flood Juggernaut");
    }

    #[test]
    fn a_loaded_item_drops_ahead_and_one_the_map_lacks_is_greyed() {
        let mut g = Game::default();
        let rows = page(&mut g, "cheats/drop/human_weapons");
        assert_eq!(
            labels(&rows),
            ["Frag Grenade", "Pistol", "SMG", "Battle Rifle", "Shotgun", "Sniper Rifle", "Rocket Launcher"]
        );
        // One listing a group: the equipment, then the weapons.
        let groups: Vec<Value> = g.made("edit.tags").iter().map(|c| c.params["group"].clone()).collect();
        assert_eq!(groups, [json!("eqip"), json!("weap")]);
        // Player at (36.7, -80.8, 1.7) aiming +y: 3 ahead, half a unit up.
        let (tag, pos) = spawn(&row(&rows, "Battle Rifle"));
        assert_eq!(tag, "0xe1230045");
        near(&pos, [36.7, -77.8, 2.2]);
        assert_eq!(spawn(&row(&rows, "Frag Grenade")).0, "0xe4000001");
        assert_eq!(spawn(&row(&rows, "Pistol")).0, "0xe1230046");
        let smg = row(&rows, "SMG");
        assert_eq!((smg.edit, smg.disabled.as_deref()), (Edit::None, Some(NOT_LOADED)));
    }

    #[test]
    fn a_vehicle_drops_further_ahead_and_a_biped_is_found_by_its_name() {
        let mut g = Game::default();
        let rows = page(&mut g, "cheats/drop/human_vehicles");
        let (tag, pos) = spawn(&row(&rows, "Warthog"));
        assert_eq!(tag, "0xe2000001");
        near(&pos, [36.7, -75.8, 2.2]);
        assert_eq!(row(&rows, "Pelican").disabled.as_deref(), Some(NOT_LOADED));
        let rows = page(&mut g, "cheats/drop/bipeds");
        assert_eq!(spawn(&row(&rows, "Chief")).0, "0xe5000001");
        assert_eq!(row(&rows, "Elite").disabled.as_deref(), Some(NOT_LOADED));
    }

    #[test]
    fn drops_are_greyed_in_co_op_and_with_no_player() {
        let mut g = Game { kind: "coop_host", ..Game::default() };
        assert!(page(&mut g, PAGE).iter().all(|r| r.disabled.is_some()));
        assert!(page(&mut g, "cheats/drop/human_weapons").iter().all(|r| r.disabled.is_some()));
        let mut g = Game { with_players: false, ..Game::default() };
        let rows = page(&mut g, "cheats/drop/human_weapons");
        assert_eq!(row(&rows, "Battle Rifle").disabled.as_deref(), Some("no local player in the game"));
    }
    /// A page's answers over `g`, to change before its rows are made.
    fn answers(g: &mut Game, id: &str) -> Vec<Answer> {
        section(id).calls.iter().map(|c| Some(g.call(c))).collect()
    }

    /// The Drop Objects page and every submenu, with the index of the
    /// answers `sim.session`, `cheat.list` and `session.status` have on
    /// each: the page's own, and the last three of a submenu's.
    fn every_level() -> Vec<(&'static str, usize, usize, usize)> {
        let mut out = vec![(PAGE, 0, 1, 2)];
        for s in &SUBMENUS {
            let n = section(s.id).calls.len();
            out.push((s.id, n - 3, n - 2, n - 1));
        }
        out
    }

    fn rows_of(id: &str, a: &[Answer]) -> Vec<Row> {
        (section(id).rows)(a)
    }

    /// The rows that would send a spawn, or open a submenu.
    fn enabled(rows: &[Row]) -> usize {
        rows.iter()
            .filter(|r| matches!(r.edit, Edit::Action(_) | Edit::Open(_)) && r.disabled.is_none())
            .count()
    }

    /// Every row is greyed, and with `why` when given (a tag the map lacks
    /// is greyed for its own reason).
    fn all_greyed(id: &str, rows: &[Row], why: Option<&str>) {
        for r in rows {
            let d = r.disabled.as_deref().unwrap_or_else(|| panic!("{id}: {} is enabled", r.label));
            if let Some(why) = why
                && d != NOT_LOADED
            {
                assert_eq!(d, why, "{id}: {}", r.label);
            }
        }
    }

    #[test]
    fn every_level_offers_its_rows_when_all_three_allow() {
        for (id, ..) in every_level() {
            let rows = page(&mut Game { every_drop_tag: true, ..Game::default() }, id);
            assert!(enabled(&rows) > 0, "{id}");
            if id != PAGE {
                // Each item has its tag, so none is greyed for the map.
                assert!(rows.iter().all(|r| r.disabled.is_none()), "{id}: {rows:?}");
            }
        }
    }

    #[test]
    fn cheats_being_off_greys_every_level_with_its_reason() {
        let mut g = Game { cheats_refused: Some("cheats are off on Xbox Live".into()), ..Game::default() };
        for (id, ..) in every_level() {
            let rows = page(&mut g, id);
            assert_eq!(enabled(&rows), 0, "{id}");
            all_greyed(id, &rows, Some("cheats are off on Xbox Live"));
        }
    }

    #[test]
    fn the_fixture_gives_each_cheat_its_reach_and_a_co_op_refusal_greys_every_level() {
        let mut g = Game { simulation_refused: Some("a co-op session".into()), ..Game::default() };
        let v = g.call(&crate::model::Call::bare("cheat.list")).unwrap();
        let reach = |n: &str| v["cheats"].as_array().unwrap().iter().find(|c| c["name"] == n).unwrap()["reach"].clone();
        assert_eq!((reach("god"), reach("game_speed"), reach("hide_hud")), (json!("simulation"), json!("clock"), json!("local")));
        assert_eq!((reach("all_weapons"), reach("teleport_to_camera")), (json!("command"), json!("command")));
        for (id, ..) in every_level() {
            let rows = page(&mut g, id);
            assert_eq!(enabled(&rows), 0, "{id}");
            all_greyed(id, &rows, Some("a co-op session"));
        }
    }

    #[test]
    fn a_networked_host_keeps_the_switches_and_greys_every_drop_level() {
        let why = "a networked game: nothing here replicates this command to the guests";
        let mut g = Game { commands_refused: Some(why.into()), ..Game::default() };
        let v = g.call(&crate::model::Call::bare("cheat.list")).unwrap();
        let refused = |n: &str| v["cheats"].as_array().unwrap().iter().find(|c| c["name"] == n).unwrap()["refused"].clone();
        assert_eq!(refused("god"), Value::Null);
        assert_eq!(refused("all_weapons"), json!(why));
        for (id, ..) in every_level() {
            let rows = page(&mut g, id);
            assert_eq!(enabled(&rows), 0, "{id}");
            all_greyed(id, &rows, Some(why));
        }
    }

    #[test]
    fn the_main_menu_greys_every_level() {
        let mut g = Game { mode: "main_menu", ..Game::default() };
        for (id, ..) in every_level() {
            let rows = page(&mut g, id);
            assert_eq!(enabled(&rows), 0, "{id}");
            all_greyed(id, &rows, None);
        }
    }

    #[test]
    fn a_failed_or_unanswered_query_greys_every_level() {
        for (id, session, cheats, status) in every_level() {
            for (which, name) in [(session, "sim.session"), (cheats, "cheat.list"), (status, "session.status")] {
                for answer in [Some(Err(format!("{name} failed"))), None] {
                    let mut a = answers(&mut Game::default(), id);
                    a[which] = answer.clone();
                    let rows = rows_of(id, &a);
                    assert_eq!(enabled(&rows), 0, "{id}: {name} {answer:?}");
                    all_greyed(id, &rows, None);
                }
            }
        }
    }

    #[test]
    fn a_command_refusal_greys_every_level_a_clock_refusal_does_not() {
        let cheat = |name: &str, reach: &str, refused: Option<&str>| {
            json!({"name": name, "reach": reach, "refused": refused, "kind": "bool", "value": false})
        };
        for (id, _, cheats, _) in every_level() {
            let mut a = answers(&mut Game { every_drop_tag: true, ..Game::default() }, id);
            a[cheats] = Some(Ok(json!({"refused": null, "cheats": [
                cheat("all_weapons", "command", Some("a co-op session")),
                cheat("game_speed", "clock", None),
            ]})));
            let rows = rows_of(id, &a);
            assert_eq!(enabled(&rows), 0, "{id}");
            all_greyed(id, &rows, Some("a co-op session"));
            // A networked host refuses the clock cheat alone: drops stay.
            a[cheats] = Some(Ok(json!({"refused": null, "cheats": [
                cheat("all_weapons", "command", None),
                cheat("game_speed", "clock", Some("a networked game")),
            ]})));
            assert!(enabled(&rows_of(id, &a)) > 0, "{id}");
            // A networked host keeps the simulation cheats but not the commands,
            // and a drop is one: nothing replicates it to the guests.
            a[cheats] = Some(Ok(json!({"refused": null, "cheats": [
                cheat("god", "simulation", None),
                cheat("all_weapons", "command", Some("a networked game: nothing here replicates this command to the guests")),
            ]})));
            let rows = rows_of(id, &a);
            assert_eq!(enabled(&rows), 0, "{id}");
            all_greyed(id, &rows, Some("a networked game: nothing here replicates this command to the guests"));
            // A list with no command cheat in it allows nothing.
            a[cheats] = Some(Ok(json!({"refused": null, "cheats": [cheat("hide_hud", "local", None)]})));
            let rows = rows_of(id, &a);
            assert_eq!(enabled(&rows), 0, "{id}");
            all_greyed(id, &rows, Some("the cheat list names no command cheat"));
        }
    }

    #[test]
    fn the_refusal_reads_the_reach_and_nothing_else() {
        let v = json!({"refused": null, "cheats": [
            {"name": "all_weapons", "reach": "command", "refused": "lockstep"},
            {"name": "game_speed", "reach": "clock", "refused": "clock"},
        ]});
        assert_eq!(command_refusal(&v).as_deref(), Some("lockstep"));
        let v = json!({"refused": null, "cheats": [
            {"name": "all_weapons", "reach": "command", "refused": null},
            {"name": "game_speed", "reach": "clock", "refused": "clock"},
        ]});
        assert_eq!(command_refusal(&v), None);
        // The list's own refusal comes first.
        let v = json!({"refused": "cheats are off", "cheats": [{"name": "all_weapons", "reach": "command"}]});
        assert_eq!(command_refusal(&v).as_deref(), Some("cheats are off"));
        // A list with no command cheat is no answer: a simulation cheat is not
        // taken for one, nor any cheat by its name.
        let v = json!({"refused": null, "cheats": [{"name": "god", "reach": "simulation", "refused": null}]});
        assert_eq!(command_refusal(&v).as_deref(), Some("the cheat list names no command cheat"));
        assert!(command_refusal(&json!({})).is_some());
    }
}
