//! A campaign level played from its start to its end. The Clanker gets one
//! instruction and works the level out itself (docs/live/bots/journey.md).
//! This only watches: it writes down where the Clanker says it is stuck,
//! where the game stopped and what each cutscene did. It moves the player
//! only once the Clanker's own tries have run out, and counts each time.

mod scene;

use std::collections::{BTreeMap, BTreeSet};

use bot_journey::{By, Outcome, Report, Stuck};
use serde_json::{Value, json};

use crate::checks::{Checks, Fault, FaultKind, choose_physics, point};
use crate::{CheckResult, Group::Campaign as GROUP, Kind, Level, Status};
use scene::Scenes;

/// Ticks between looks.
const LOOK: u64 = 15;
/// A tick that takes this long is a hang.
const HANG_MS: u64 = 60_000;
/// Two hours of play is long enough for any level.
const LONGEST: u64 = 2 * 60 * 60 * 30;
const RESCUES: usize = 40;
const RESTARTS: usize = 6;
/// Looks between checks that nothing can hurt the player.
const GOD_LOOKS: u64 = 40;
/// Looks with no player before it is said to have none.
const NOBODY: u64 = 80;
/// This near a trigger's middle the player has been there.
const THERE: f64 = 4.0;
/// The script a converted Halo 3 level watches its zone boxes with. Their
/// middles are often in the air, and no mission waits for them.
const ZONES: &str = "h3_zone_volumes";
/// How far below a trigger's middle its ground is looked for.
const GROUND: f64 = 12.0;

/// A place the scripts test for the player, as `campaign.route` orders them.
#[derive(Clone, Debug)]
struct Stop {
    name: String,
    index: u64,
    script: String,
    at: [f64; 3],
}

#[derive(Default)]
struct Watch {
    map: String,
    stops: Vec<Stop>,
    been: BTreeSet<usize>,
    /// The furthest stop reached or moved to.
    next: usize,
    /// The stops a rescue has moved the player to.
    moved: BTreeSet<usize>,
    rescues: usize,
    restarts: usize,
    crashes: usize,
    god_lost: bool,
    god_seen: bool,
    places: BTreeSet<String>,
    faults: usize,
    report: Report,
    /// Steps that worked, over every life of the game process.
    steps: (u32, u32),
    saves: BTreeSet<u64>,
    played: u64,
}

pub(crate) fn check<E>(run: &mut Checks<'_, E>, level: &Level, hints: bool) -> Result<(), E> {
    if level.kind == Some(Kind::Multiplayer) {
        return run.emit(CheckResult::new(GROUP, "campaign", Status::NotRun, "This is a multiplayer level."));
    }
    let mut w = Watch::default();
    let mut scenes = Scenes::default();
    let end = loop {
        let fault = match play(run, level, hints, &mut w, &mut scenes)? {
            Ok(end) => break end,
            Err(fault) => fault,
        };
        w.steps.0 += w.report.by_itself;
        w.steps.1 += w.report.by_hint;
        w.report = Report::default();
        if fault.kind == FaultKind::Stopped {
            break End::Stopped(fault.message);
        }
        if !fault.terminal() {
            break End::Refused(fault.message);
        }
        crash(run, &mut w, &fault)?;
        if w.restarts == RESTARTS {
            break End::Refused(format!("The game stopped {} times.", w.crashes));
        }
        w.restarts += 1;
        w.faults = 0;
        if !run.restart() {
            break End::Refused("The game could not be started again.".into());
        }
    };
    summary(run, &w, &scenes, end, hints)
}

enum End {
    Finished,
    /// What it was doing when time or rescues ran out.
    Unfinished(String),
    Refused(String),
    Stopped(String),
}

/// Opens the level and watches it to its end, or to a fault that ends the
/// game process.
fn play<E>(
    run: &mut Checks<'_, E>,
    level: &Level,
    hints: bool,
    w: &mut Watch,
    scenes: &mut Scenes,
) -> Result<Result<End, Fault>, E> {
    if let Err(fault) = open(run, level, hints, w) {
        return Ok(Err(fault));
    }
    // After a crash it goes on from the last place it had reached.
    let mut resume = (w.crashes > 0).then_some(w.next);
    let (mut looks, mut nobody, mut stuck_at) = (0u64, 0u64, None);
    let mut calls = 0;
    loop {
        looks += 1;
        let at = match run.call("session.wait", json!({"until":{"ticks":LOOK},"timeout_ms":HANG_MS})) {
            Ok(reply) => reply["at"].clone(),
            Err(fault) => return Ok(Err(fault)),
        };
        let phase = at["phase"].as_str().unwrap_or("");
        if phase == "loading" {
            continue;
        }
        w.played += LOOK;
        let map = at["map"].as_str().unwrap_or("");
        if map != w.map || phase == "menu" {
            // Another level, or the menu: this one is over. Before the
            // level came up the old map still shows.
            if w.report != Report::default() || w.god_seen {
                scenes.close(run)?;
                return Ok(Ok(End::Finished));
            }
            if looks > 4 * NOBODY {
                return Ok(Ok(End::Refused("The level never came up.".into())));
            }
            continue;
        }
        if w.stops.is_empty() && looks % 8 == 1 {
            w.stops = stops(run);
        }
        if looks % GOD_LOOKS == 1 {
            god(run, w);
        }
        script_faults(run, w)?;
        if phase == "cinematic" && resume.is_some() {
            // The opening was watched before the crash.
            let _ = run.call("cinematic.skip", json!({}));
            continue;
        }
        scenes.look(run, &at, phase == "cinematic")?;
        if won(run, &mut calls) {
            scenes.close(run)?;
            return Ok(Ok(End::Finished));
        }
        if phase == "cinematic" {
            nobody = 0;
            continue;
        }

        let status = match run.call("player.bot", json!({})) {
            Ok(status) => status,
            Err(fault) if fault.terminal() => return Ok(Err(fault)),
            Err(_) => continue,
        };
        if status["on"].as_bool() == Some(false) {
            // Something handed the seat back: the same instruction again.
            if let Err(fault) = instruct(run, hints)
                && fault.terminal()
            {
                return Ok(Err(fault));
            }
            continue;
        }
        if status["driving"].as_bool() != Some(true) {
            nobody += 1;
            if nobody == NOBODY {
                let why = "The level runs but there is no player in it to play.";
                row(run, w, "campaign.player", why, None)?;
                return Ok(Ok(End::Unfinished(why.into())));
            }
            continue;
        }
        nobody = 0;
        if let Ok(report) = serde_json::from_value::<Report>(status["campaign"].clone()) {
            w.report = report;
        }
        let position = position(run);
        mark(w, position);
        if let Ok(save) = run.call("campaign.checkpoint", json!({}))
            && let Some(tick) = save["last_save_tick"].as_u64()
        {
            w.saves.insert(tick);
        }
        if let Some(from) = resume.take() {
            w.rescues += 1;
            move_on(run, w, from, "");
            continue;
        }
        if let Some(stuck) = w.report.stuck.clone()
            && stuck_at != Some(stuck.tick)
        {
            stuck_at = Some(stuck.tick);
            write_stuck(run, w, &stuck)?;
            if w.rescues == RESCUES || !move_on(run, w, w.next, &stuck.why) {
                return Ok(Ok(End::Unfinished(stuck.why)));
            }
            w.rescues += 1;
        }
        if w.played > LONGEST {
            return Ok(Ok(End::Unfinished("Two hours of play did not reach the end.".into())));
        }
    }
}

/// Nothing hurts the player from the first tick: the cheats are asked for
/// at the menu and take hold when the level starts.
fn open<E>(run: &mut Checks<'_, E>, level: &Level, hints: bool, w: &mut Watch) -> Result<(), Fault> {
    choose_physics(run, None)?;
    for name in ["god", "infinite_ammo"] {
        run.call("cheat.set", json!({"name":name,"value":true}))?;
    }
    let queued = run.call("game.load", json!({"scenario":level.load_name}))?;
    let map = queued["name"]
        .as_str()
        .filter(|_| queued["queued"].as_bool() == Some(true))
        .ok_or_else(|| Fault::new(FaultKind::Refused, "The game did not queue the level."))?;
    w.map = map.to_owned();
    run.call(
        "session.wait",
        json!({"until":{"map":map,"map_ticks":1},"timeout_ms":180_000}),
    )?;
    instruct(run, hints)
}

/// The one instruction.
fn instruct<E>(run: &mut Checks<'_, E>, hints: bool) -> Result<(), Fault> {
    run.call("player.bot", json!({"goal":"campaign","hints":hints})).map(|_| ())
}

fn god<E>(run: &mut Checks<'_, E>, w: &mut Watch) {
    let Ok(list) = run.call("cheat.list", json!({})) else { return };
    let on = list["cheats"].as_array().is_some_and(|c| {
        c.iter().any(|c| {
            c["name"] == "god" && c["value"] == true && c["refused"].is_null() && c["pending"].is_null()
        })
    });
    w.god_seen |= on;
    w.god_lost |= !on;
}

fn won<E>(run: &mut Checks<'_, E>, since: &mut u64) -> bool {
    let Ok(reply) = run.call("hs.calls", json!({"builtin":"game_won","since":*since,"limit":1})) else {
        return false;
    };
    *since = reply["next"].as_u64().unwrap_or(*since);
    reply["calls"].as_array().is_some_and(|c| !c.is_empty())
}

fn stops<E>(run: &mut Checks<'_, E>) -> Vec<Stop> {
    let Ok(route) = run.call("campaign.route", json!({})) else { return Vec::new() };
    let text = |v: &Value| v.as_str().unwrap_or("unnamed").to_owned();
    route["route"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(Stop {
                name: text(&s["trigger"]),
                index: s["index"].as_u64()?,
                script: text(&s["script"]),
                at: point(&s["centre"])?,
            })
        })
        .collect()
}

fn position<E>(run: &mut Checks<'_, E>) -> Option<[f64; 3]> {
    let player = crate::checks::player(run).ok()?;
    point(&player["pos"])
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// Notes the stops the player has been at.
fn mark(w: &mut Watch, position: Option<[f64; 3]>) {
    let done = |name: &str| {
        w.report.steps.iter().any(|s| s.by == By::Hint && s.outcome == Outcome::Done && s.name == name)
    };
    let here: Vec<usize> = w
        .stops
        .iter()
        .enumerate()
        .filter(|(_, s)| done(&s.name) || position.is_some_and(|p| far(p, s.at) < THERE))
        .map(|(i, _)| i)
        .collect();
    for i in here {
        w.been.insert(i);
        w.next = w.next.max(i + 1);
    }
}

/// Puts the player at the first stop from `from` on that takes one.
///
/// The stop the Clanker said it was after comes first, then those further on
/// that a script waits for, then the rest in order. One with ground under it
/// goes before one with none: the player would fall out of the level there.
fn move_on<E>(run: &mut Checks<'_, E>, w: &mut Watch, from: usize, why: &str) -> bool {
    let waited = waited(run);
    let mut ways: Vec<usize> = (0..w.stops.len())
        .filter(|i| !w.been.contains(i) && !w.moved.contains(i))
        .filter(|&i| w.stops[i].script != ZONES && !bot_journey::deadly(&w.stops[i].name))
        .filter(|i| *i >= from || names(why, &w.stops[*i].name))
        .collect();
    ways.sort_by_key(|&i| {
        let stop = &w.stops[i];
        (!names(why, &stop.name), !waited.contains(&stop.index), i)
    });
    let grounds: Vec<_> = ways.iter().map(|&i| (i, ground(run, w.stops[i].at))).collect();
    let sure = grounds.iter().filter_map(|&(i, at)| Some((i, at?)));
    let unsure = grounds.iter().filter(|(_, at)| at.is_none()).map(|&(i, _)| (i, w.stops[i].at));
    for (i, at) in sure.chain(unsure) {
        for exact in [false, true] {
            if run.call("sim.state.set", json!({"player":"player.0","pos":at,"exact":exact})).is_ok() {
                w.moved.insert(i);
                w.next = w.next.max(i + 1);
                return true;
            }
        }
    }
    false
}

/// Whether `why` names `stop` as a word of its own.
fn names(why: &str, stop: &str) -> bool {
    why.split(|c: char| c.is_whitespace() || c == ',')
        .any(|word| word.trim_end_matches('.') == stop)
}

/// The triggers a script waits for now, by scenario index.
fn waited<E>(run: &mut Checks<'_, E>) -> BTreeSet<u64> {
    let Ok(reply) = run.call("campaign.waits", json!({})) else { return BTreeSet::new() };
    let waits = reply["waits"].as_array().into_iter().flatten();
    waits
        .filter(|w| w["rest"] == "sleep_until")
        .flat_map(|w| w["triggers"].as_array().into_iter().flatten())
        .filter_map(Value::as_u64)
        .collect()
}

/// Ground to stand on under `at`, or close beside it.
fn ground<E>(run: &mut Checks<'_, E>, [x, y, z]: [f64; 3]) -> Option<[f64; 3]> {
    let beside = [[0.0, 0.0], [2.0, 0.0], [-2.0, 0.0], [0.0, 2.0], [0.0, -2.0]];
    beside.into_iter().find_map(|[dx, dy]| {
        let start = [x + dx, y + dy, z + 0.3];
        let hit = run
            .call("collision.trace", json!({"start":start,"delta":[0.0, 0.0, -GROUND],"flags":13}))
            .ok()?;
        let flat = hit["plane"][2].as_f64().is_some_and(|up| up >= 0.7);
        let [x, y, z] = flat.then(|| point(&hit["position"])).flatten()?;
        Some([x, y, z + 0.05])
    })
}

/// An id that stays the same from run to run for the same place.
fn place(w: &mut Watch, kind: &str) -> (String, Option<Stop>) {
    let stop = w.stops.get(w.next).cloned();
    let name = stop.as_ref().map_or("the_end", |s| s.name.as_str());
    let base = format!("campaign.{kind}.{name}");
    let mut id = base.clone();
    let mut n = 1;
    while !w.places.insert(id.clone()) {
        n += 1;
        id = format!("{base}.{n}");
    }
    (id, stop)
}

/// A failed row with a picture and the place.
fn row<E>(
    run: &mut Checks<'_, E>,
    w: &Watch,
    id: &str,
    message: &str,
    at: Option<[f64; 3]>,
) -> Result<(), E> {
    let pictures = run.picture(id).into_iter().collect();
    let thing = w.stops.get(w.next).map(|s| format!("trigger_volumes:{}", s.index));
    let mut row = CheckResult::new(GROUP, id, Status::Failed, message).at(run.tick, at, thing);
    row.pictures = pictures;
    run.emit(row)
}

fn write_stuck<E>(run: &mut Checks<'_, E>, w: &mut Watch, stuck: &Stuck) -> Result<(), E> {
    let (id, stop) = place(w, "stuck");
    let toward = stop.map_or_else(
        || "after the last trigger the scripts name".to_owned(),
        |s| format!("on the way to {}, which {} tests", s.name, s.script),
    );
    let waits = run.call("campaign.waits", json!({})).ok();
    let waiting = waits
        .as_ref()
        .and_then(|w| w["waits"].as_array())
        .into_iter()
        .flatten()
        .filter(|w| w["rest"] == "sleep_until")
        .take(3)
        .map(|w| {
            let word = |k: &str| w[k].as_str().unwrap_or("?").to_owned();
            format!("{} waits for {}", word("script"), word("expression"))
        })
        .collect::<Vec<_>>();
    let mut message = format!("Stuck {toward}. {}", stuck.why);
    if !stuck.tried.is_empty() {
        let from = stuck.tried.len().saturating_sub(8);
        message.push_str(&format!(" It tried: {}.", stuck.tried[from..].join("; ")));
    }
    if !waiting.is_empty() {
        message.push_str(&format!(" {}.", waiting.join(". ")));
    }
    row(run, w, &id, &message, Some(stuck.at.map(f64::from)))
}

fn crash<E>(run: &mut Checks<'_, E>, w: &mut Watch, fault: &Fault) -> Result<(), E> {
    w.crashes += 1;
    let (id, stop) = place(w, "crash");
    let what = if fault.kind == FaultKind::Timeout {
        format!("The game hung: no tick for {} seconds.", HANG_MS / 1000)
    } else {
        format!("The game stopped. {}", fault.message)
    };
    let before = w.next.checked_sub(1).and_then(|i| w.stops.get(i)).map_or("the start", |s| &s.name);
    let after = stop.as_ref().map_or("the end", |s| &s.name);
    let message = format!("{what} It was between {before} and {after}.");
    // The process is gone: the log cut says the rest, and there is no
    // picture to take.
    run.emit(CheckResult::new(GROUP, id, Status::Failed, message).at(run.tick, stop.map(|s| s.at), None))
}

fn script_faults<E>(run: &mut Checks<'_, E>, w: &mut Watch) -> Result<(), E> {
    let Ok(reply) = run.call("hs.faults", json!({})) else { return Ok(()) };
    let faults = reply["faults"].as_array().cloned().unwrap_or_default();
    for fault in faults.iter().skip(w.faults) {
        let script = fault["script"].as_str().unwrap_or("unnamed");
        let id = format!("campaign.script_fault.{script}");
        if w.places.insert(id.clone()) {
            let why = fault["error"].as_str().unwrap_or("no reason given");
            row(run, w, &id, &format!("The script {script} stopped. {why}"), None)?;
        }
    }
    w.faults = faults.len();
    Ok(())
}

fn summary<E>(
    run: &mut Checks<'_, E>,
    w: &Watch,
    scenes: &Scenes,
    end: End,
    hints: bool,
) -> Result<(), E> {
    let itself = w.steps.0 + w.report.by_itself;
    let hinted = w.steps.1 + w.report.by_hint;
    let moved = match w.rescues {
        0 => "by itself".to_owned(),
        1 => "with 1 rescue".to_owned(),
        n => format!("with {n} rescues"),
    };
    let (status, text) = match &end {
        End::Finished if w.rescues == 0 && w.crashes == 0 => {
            (Status::Passed, "The Clanker finished the level by itself.".to_owned())
        }
        End::Finished => (
            Status::Failed,
            format!("The Clanker finished the level {moved} and after {} crashes.", w.crashes),
        ),
        End::Unfinished(why) => {
            (Status::Failed, format!("The level was not finished ({moved}). {why}"))
        }
        End::Refused(why) => (Status::Failed, format!("The level was not finished. {why}")),
        End::Stopped(why) => (Status::NotRun, why.clone()),
    };
    let mut numbers = BTreeMap::new();
    for (key, value) in [
        ("finished", f64::from(u8::from(matches!(end, End::Finished)))),
        ("rescues", w.rescues as f64),
        ("crashes", w.crashes as f64),
        ("triggers", w.stops.len() as f64),
        ("triggers_reached", w.been.len() as f64),
        ("saves", w.saves.len() as f64),
        ("steps_by_itself", f64::from(itself)),
        ("steps_by_hint", f64::from(hinted)),
        ("hints", f64::from(u8::from(hints))),
        ("played_ticks", w.played as f64),
        ("cutscenes", scenes.seen() as f64),
    ] {
        numbers.insert(key.to_owned(), value);
    }
    let mut row = CheckResult::new(GROUP, "campaign.end", status, text);
    row.numbers = numbers;
    run.emit(row)?;

    let (status, text) = match (w.god_seen, w.god_lost) {
        (true, false) => (Status::Passed, "Nothing could hurt the player at any check."),
        (true, true) => (Status::Failed, "The player could be hurt for a part of the level."),
        (false, _) => (Status::Failed, "The game never said that nothing can hurt the player."),
    };
    run.emit(CheckResult::new(GROUP, "campaign.god", status, text))?;

    let all = itself + hinted;
    let share = if all == 0 { 0.0 } else { 100.0 * f64::from(itself) / f64::from(all) };
    let status = if all == 0 { Status::NotRun } else { Status::Passed };
    let text = match (all, hints) {
        (0, _) => "The Clanker finished no step.".to_owned(),
        (_, false) => format!("The Clanker found all {all} steps by itself, with hints off."),
        _ => format!("The Clanker found {itself} of {all} steps by itself. {hinted} came from where a script waits."),
    };
    run.emit(CheckResult::new(GROUP, "campaign.own_steps", status, text).number("percent", share))
}

#[cfg(test)]
mod tests;
