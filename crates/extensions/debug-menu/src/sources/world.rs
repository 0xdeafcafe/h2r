//! World: make a vehicle or an object a few steps in front of the local
//! player, switch the structure BSP, and the AI cheats (AI off, Hidden
//! from AI).
//!
//! Time of day and Day cycle set the live sun's clock (`render.sun`'s
//! `time` and `speed`): a private render override, so a co-op session keeps
//! them. The clock moves the sun of Dynamic lighting and the 3D sky.
//!
//! Switch BSP lists the scenario's structure BSPs (`sim.bsps`) and
//! switches to the pick as HaloScript's `switch_bsp` does
//! (`sim.bsp.switch`): a host write, refused in a co-op session.
//!
//! Each picker lists the loaded map's tags of a group (`edit.tags`) and
//! spawns the pick (`sim.spawn`) ahead of the player, found from
//! `sim.view` (its position and the way it aims), a little above the
//! ground so it settles instead of starting inside the floor. Host writes,
//! refused in a co-op session.
//!
//! Kill all enemies is not here: the only delete is `world.object.delete`,
//! an editor edit that frees the object without telling the AI that owned
//! it, so it can't be offered as a safe cheat on a campaign actor.

use serde_json::json;

use super::method::{
    CHEAT_LIST, EDIT_TAGS, RENDER_SUN, SIM_BSP_SWITCH, SIM_BSPS, SIM_SESSION, SIM_SPAWN, SIM_VIEW, STATUS,
};
use super::{at_menu, cheats, get, local_player, nothing, problem, tag_entries, tag_toast, writes_blocked};
use crate::model::{Answer, Call, Row, Section, Setter, text};

/// The cheats on this page, not the Player page's.
pub(super) const AI_CHEATS: [&str; 2] = ["ai_off", "hidden"];

/// The times of day the menu steps through: a name and its clock hour.
pub(super) const TIMES: [(&str, f64); 10] = [
    ("Midnight", 0.0),
    ("Dawn", 6.0),
    ("Sunrise", 6.5),
    ("Morning", 9.0),
    ("Noon", 12.0),
    ("Afternoon", 15.0),
    ("Golden hour", 17.0),
    ("Sunset", 17.5),
    ("Dusk", 19.5),
    ("Night", 22.0),
];

/// How fast the clock runs, in clock hours a game second, and how a person
/// says it.
pub(super) const CYCLES: [(f64, &str); 5] = [
    (0.0, "stopped"),
    (0.04, "a day in 10 minutes"),
    (0.2, "a day in 2 minutes"),
    (0.8, "a day in 30 seconds"),
    (2.4, "a day in 10 seconds"),
];

/// World units ahead of the player: a vehicle needs room.
pub(super) const VEHICLE_AHEAD: f64 = 5.0;
pub(super) const OBJECT_AHEAD: f64 = 3.0;
/// And above the player's position.
const UP: f64 = 0.5;

/// The object kinds a picker makes: (page id, title, tag group, units
/// ahead).
const KINDS: [(&str, &str, &str, f64); 7] = [
    ("world/vehicles", "Spawn vehicle", "vehi", VEHICLE_AHEAD),
    ("world/weapons", "Weapons", "weap", OBJECT_AHEAD),
    ("world/equipment", "Equipment", "eqip", OBJECT_AHEAD),
    ("world/scenery", "Scenery", "scen", OBJECT_AHEAD),
    ("world/crates", "Crates", "bloc", OBJECT_AHEAD),
    ("world/machines", "Machines", "mach", OBJECT_AHEAD),
    ("world/creatures", "Creatures", "crea", OBJECT_AHEAD),
];

pub fn section() -> Section {
    Section {
        id: "world".into(),
        title: "World".into(),
        about: "spawn vehicles and objects, switch the BSP, time of day, AI off".into(),
        calls: vec![Call::bare(SIM_SESSION), Call::bare(CHEAT_LIST), Call::bare(STATUS), Call::bare(RENDER_SUN)],
        rows: world_rows,
    }
}

pub fn pages() -> Vec<Section> {
    let mut out = vec![Section {
        id: "world/bsp".into(),
        title: "Switch BSP".into(),
        about: "the scenario's structure BSPs; select one to load it".into(),
        calls: vec![Call::bare(SIM_BSPS), Call::bare(SIM_SESSION)],
        rows: bsp_rows,
    }, Section {
        id: "world/objects".into(),
        title: "Spawn object".into(),
        about: "weapons, equipment, scenery, crates, machines, creatures".into(),
        calls: vec![Call::bare(SIM_SESSION)],
        rows: object_rows,
    }];
    out.push(picker::<0>());
    out.push(picker::<1>());
    out.push(picker::<2>());
    out.push(picker::<3>());
    out.push(picker::<4>());
    out.push(picker::<5>());
    out.push(picker::<6>());
    out
}

fn picker<const K: usize>() -> Section {
    let (id, title, group, _) = KINDS[K];
    Section {
        id: id.into(),
        title: title.into(),
        about: format!("make one of the map's {group} tags in front of you"),
        calls: vec![
            Call::new(EDIT_TAGS, json!({"group": group, "limit": 1000})),
            Call::new(SIM_VIEW, json!({"roots": ["player"]})),
            Call::bare(SIM_SESSION),
        ],
        rows: spawn_rows::<K>,
    }
}

fn world_rows(a: &[Answer]) -> Vec<Row> {
    let off = writes_blocked(a, 0);
    let mut vehicles = Row::open("Spawn vehicle", KINDS[0].0);
    let mut objects = Row::open("Spawn object", "world/objects");
    let mut bsp = Row::open("Switch BSP", "world/bsp");
    let menu = at_menu(a, 2);
    if let Some(why) = off.or_else(|| menu.clone()) {
        vehicles = vehicles.disabled(why.clone());
        objects = objects.disabled(why.clone());
        bsp = bsp.disabled(why);
    }
    let mut out = vec![vehicles, objects, bsp];
    out.extend(time_rows(a, menu.as_deref()));
    match get(a, 1) {
        Ok(v) => out.extend(cheats::rows(&v, &AI_CHEATS, menu.as_deref())),
        Err(e) => out.push(problem("AI", e)),
    }
    out
}

/// A clock hour as `HH:MM`.
fn clock(hours: f64) -> String {
    let minutes = (hours.rem_euclid(24.0) * 60.0).round() as i64 % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Time of day (the map's own, or one of [`TIMES`]) and Day cycle (one of
/// [`CYCLES`]), from `render.sun`'s answer (`live.time`, `live.speed`). A
/// time between the named ones (the cycle running) shows as its clock.
fn time_rows(a: &[Answer], menu: Option<&str>) -> Vec<Row> {
    let v = match get(a, 3) {
        Ok(v) => v,
        Err(e) => return vec![problem("Time of day", e)],
    };
    // The game holds both as f32: a value a hair off a named one is that one.
    let named = |x: f64, names: &[f64]| names.iter().copied().find(|n| (n - x).abs() < 1e-3).unwrap_or(x);
    let now = v["live"]["time"].as_f64().map(|t| named(t, &TIMES.map(|(_, h)| h)));
    let mut times = vec![(json!(null), "the map's own".to_owned())];
    times.extend(TIMES.iter().map(|(name, h)| (json!(h), format!("{name} {}", clock(*h)))));
    if let Some(t) = now
        && !TIMES.iter().any(|(_, h)| *h == t)
    {
        let at = 1 + TIMES.iter().filter(|(_, h)| *h < t).count();
        times.insert(at, (json!(t), clock(t)));
    }
    let time = Row::choice("Time of day", now.map_or(json!(null), |t| json!(t)), times, Setter::new(RENDER_SUN, json!({}), "time"))
        .about("moves the sun of Dynamic lighting and the 3D sky; the map's own puts the level's sun back");
    let speed = named(v["live"]["speed"].as_f64().unwrap_or(0.0), &CYCLES.map(|(s, _)| s));
    let mut cycles: Vec<_> = CYCLES.iter().map(|(s, name)| (json!(s), (*name).to_owned())).collect();
    if !CYCLES.iter().any(|(s, _)| *s == speed) {
        cycles.push((json!(speed), format!("{speed} hours a second")));
    }
    let mut cycle = Row::choice("Day cycle", json!(speed), cycles, Setter::new(RENDER_SUN, json!({}), "speed"))
        .about("runs the clock on from the time of day");
    if now.is_none() {
        cycle = cycle.disabled("pick a time of day first");
    }
    match menu {
        Some(why) => vec![time.disabled(why), cycle.disabled(why)],
        None => vec![time, cycle],
    }
}

/// Each structure BSP of the scenario, the loaded one marked.
fn bsp_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("BSPs", e)],
    };
    let off = writes_blocked(a, 1);
    let count = v["count"].as_i64().unwrap_or(0);
    if count <= 0 {
        return nothing("No BSPs", "start a level first");
    }
    let loaded = v["loaded"].as_i64().unwrap_or(-1);
    (0..count)
        .map(|i| {
            let label = if i == loaded { format!("BSP {i} (loaded)") } else { format!("BSP {i}") };
            let row = Row::action(label, Call::new(SIM_BSP_SWITCH, json!({ "bsp": i })))
                .on_ok(|v| format!("switched to BSP {}", text(&v["to"])))
                .about("loads it as the script's switch_bsp does; the game switches at its next switch point");
            match &off {
                Some(why) => row.disabled(why.clone()),
                None => row,
            }
        })
        .collect()
}

fn object_rows(a: &[Answer]) -> Vec<Row> {
    let off = writes_blocked(a, 0);
    KINDS[1..]
        .iter()
        .map(|(id, title, _, _)| {
            let row = Row::open(*title, id);
            match &off {
                Some(why) => row.disabled(why.clone()),
                None => row,
            }
        })
        .collect()
}

/// Where to make an object `ahead` units in front of the local player, from
/// the `sim.view {roots: ["player"]}` answer at `i`: its position and yaw,
/// or why there is none. As of this listing: the menu lists again every
/// second, so it follows the player.
pub(super) fn spot(a: &[Answer], i: usize, ahead: f64) -> Result<([f64; 3], f64), String> {
    let v = get(a, i)?;
    local_player(&v)
        .ok_or_else(|| "no local player in the game".to_owned())
        .and_then(|p| p.ahead(ahead, UP).ok_or_else(|| "the player has no position (between lives)".to_owned()))
}

fn spawn_rows<const K: usize>(a: &[Answer]) -> Vec<Row> {
    let (_, title, group, ahead) = KINDS[K];
    let tags = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem(title, e)],
    };
    let entries = tag_entries(&tags);
    if entries.is_empty() {
        return nothing("None in this map", &format!("the loaded map has no {group} tags"));
    }
    let spot = spot(a, 1, ahead);
    let off = writes_blocked(a, 2).or_else(|| spot.clone().err());
    let mut out: Vec<Row> = entries
        .into_iter()
        .map(|e| {
            let (pos, yaw) = spot.clone().unwrap_or(([0.0; 3], 0.0));
            let row = Row::action(
                e.label,
                Call::new(SIM_SPAWN, json!({"tag": e.tag, "pos": pos, "yaw": yaw})),
            )
            .on_ok(|v| tag_toast("spawned", v, "tag"))
            .about("makes it in front of you");
            match &off {
                Some(why) => row.disabled(why.clone()),
                None => row,
            }
        })
        .collect();
    let shown = out.len() as u64;
    if let Some(total) = tags["total"].as_u64().filter(|t| *t > shown) {
        out.push(Row::info("More not shown", total - shown));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Game, page, row};
    use super::*;
    use crate::model::Edit;

    #[test]
    fn the_page_opens_the_pickers() {
        let mut g = Game::default();
        let rows = page(&mut g, "world");
        assert_eq!(rows[0].edit, Edit::Open("world/vehicles".into()));
        assert_eq!(rows[1].edit, Edit::Open("world/objects".into()));
        assert_eq!(rows[2].edit, Edit::Open("world/bsp".into()));
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Spawn vehicle", "Spawn object", "Switch BSP", "Time of day", "Day cycle", "AI off", "Hidden from AI"]
        );
        let objs = page(&mut g, "world/objects");
        let labels: Vec<_> = objs.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Weapons", "Equipment", "Scenery", "Crates", "Machines", "Creatures"]
        );
    }

    #[test]
    fn the_time_of_day_steps_through_the_named_times_and_the_cycle_follows() {
        let mut g = Game::default();
        let rows = page(&mut g, "world");
        let time = row(&rows, "Time of day");
        assert_eq!(time.shown(), "the map's own");
        let Edit::Choice(choices) = &time.edit else { panic!("a choice") };
        assert_eq!(choices.len(), 1 + TIMES.len());
        assert_eq!(choices[5], (json!(12.0), "Noon 12:00".to_owned()));
        assert_eq!(time.set.as_ref().unwrap().call(json!(17.5)), Call::new("render.sun", json!({"time": 17.5})));
        // No clock yet: nothing for the cycle to run.
        assert_eq!(row(&rows, "Day cycle").disabled.as_deref(), Some("pick a time of day first"));

        // The game answers its f32s: 0.2 comes back a hair off.
        g.call(&Call::new("render.sun", json!({"time": 17.5, "speed": f64::from(0.2f32)}))).unwrap();
        let rows = page(&mut g, "world");
        assert_eq!(row(&rows, "Time of day").shown(), "Sunset 17:30");
        let cycle = row(&rows, "Day cycle");
        assert_eq!((cycle.shown().as_str(), cycle.disabled.as_deref()), ("a day in 2 minutes", None));

        // A running clock is between the names: it shows as a clock, in order.
        g.call(&Call::new("render.sun", json!({"time": 14.25}))).unwrap();
        let rows = page(&mut g, "world");
        let time = row(&rows, "Time of day");
        assert_eq!(time.shown(), "14:15");
        let Edit::Choice(choices) = &time.edit else { panic!("a choice") };
        assert_eq!(choices[6].1, "14:15");
        assert_eq!(choices[7].1, "Afternoon 15:00");

        // The map's own puts the level's sun back.
        g.call(&time.set.as_ref().unwrap().call(json!(null))).unwrap();
        assert_eq!(row(&page(&mut g, "world"), "Time of day").shown(), "the map's own");
    }

    #[test]
    fn switch_bsp_lists_each_bsp_and_marks_the_loaded_one() {
        let mut g = Game::default();
        let rows = page(&mut g, "world/bsp");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["BSP 0", "BSP 1 (loaded)", "BSP 2"]);
        let Edit::Action(call) = &rows[2].edit else { panic!("an action") };
        assert_eq!(*call, Call::new("sim.bsp.switch", json!({"bsp": 2})));
        let result = g.call(call).unwrap();
        assert_eq!((rows[2].on_ok.unwrap().0)(&result), "switched to BSP 2");
        let mut g = Game { kind: "coop_host", ..Game::default() };
        assert!(page(&mut g, "world/bsp").iter().all(|r| r.disabled.is_some()));
    }

    #[test]
    fn a_vehicle_is_made_ahead_of_the_player_facing_the_same_way() {
        let mut g = Game::default();
        let rows = page(&mut g, "world/vehicles");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["Scorpion", "Warthog"]);
        let Edit::Action(call) = &row(&rows, "Warthog").edit else {
            panic!("an action")
        };
        assert_eq!(call.method, "sim.spawn");
        // Player at (36.7, -80.8, 1.7) aiming +y: 5 ahead, half a unit up.
        assert_eq!(call.params["tag"], "0xe2000001");
        let pos: Vec<f64> = call.params["pos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_f64().unwrap())
            .collect();
        for (got, want) in pos.iter().zip([36.7, -75.8, 2.2]) {
            assert!((got - want).abs() < 1e-9, "{pos:?}");
        }
        assert_eq!(call.params["yaw"], json!(90.0));
        let result = g.call(call).unwrap();
        let toast = tag_toast("spawned", &result, "tag");
        assert_eq!(toast, "spawned Warthog");
    }

    #[test]
    fn objects_are_greyed_in_co_op_and_with_no_player() {
        let mut g = Game {
            kind: "coop_host",
            ..Game::default()
        };
        assert!(page(&mut g, "world/scenery").iter().all(|r| r.disabled.is_some()));
        assert!(page(&mut g, "world")[0].disabled.is_some());
        let mut g = Game {
            with_players: false,
            ..Game::default()
        };
        let rows = page(&mut g, "world/scenery");
        assert_eq!(
            row(&rows, "Barrel").disabled.as_deref(),
            Some("no local player in the game")
        );
    }
}
