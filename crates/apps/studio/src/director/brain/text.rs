//! What Studio says to the model: the first message and each push
//! (docs/apps/studio/director.md, "The Rush conversation"). Plain lines,
//! not JSON: the reader is the model, and the full `Obs` is in the trace.

use std::fmt::Write as _;

use serde_json::Value;

use crate::director::obs::{Obs, PlayerObs, ZoneObs};
use crate::director::plan::RoomPlan;
use crate::director::trace::WindowRow;

/// The model's instructions, sent once.
const FIRST: &str = include_str!("../../../assets/director/first.md");

/// One squad the director placed and the game still lists, so the model
/// names slots it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mine {
    pub slot: u16,
    pub class: String,
    pub count: u8,
    pub zone: u8,
}

/// `value` as JSON with every object's keys sorted, so one catalogue always
/// gives the same bytes, and every fraction rounded to four places, so an
/// `f32` of 0.3 reads `0.3`.
pub fn canonical(value: &Value) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                let mut out = serde_json::Map::new();
                for k in keys {
                    out.insert(k.clone(), sorted(&m[k]));
                }
                Value::Object(out)
            }
            Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
            Value::Number(n) if n.is_f64() => {
                let x = n.as_f64().unwrap_or(0.0);
                serde_json::json!((x * 1e4).round() / 1e4)
            }
            other => other.clone(),
        }
    }
    // Without serde_json's `preserve_order` a map iterates in key order;
    // the explicit sort keeps the bytes the same if that feature is on.
    sorted(value).to_string()
}

/// The session's first message: the instructions, the catalogue, the first
/// plan and the run id. Byte-stable for one catalogue and plan.
pub fn first_message(catalogue: &Value, plan: &Value, places: &[String], run_id: &str) -> String {
    format!(
        "{}\n\nCatalogue:\n{}\n\nPlan:\n{}\n{}\n{}\n\nRun: {run_id}\n",
        FIRST.trim_end(),
        canonical(catalogue),
        canonical(plan),
        places_block(places),
        crate::director::templates::first_message_line(),
    )
}

/// `places:` and one line for each place (`id: note (N cells, open|closed)`),
/// with a newline after; empty when the map has none. The spec is never shown.
pub fn places_block(places: &[String]) -> String {
    if places.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nplaces:\n");
    for p in places {
        let _ = writeln!(out, "  {p}");
    }
    out
}

/// A `[plan ...]` push: the plan's `id`, `note`, `pace_target`, `skulls`,
/// `threat_points` and `verbs` as JSON.
pub fn plan_text(plan: &RoomPlan, places: &[String]) -> String {
    let body = serde_json::json!({
        "id": plan.id,
        "note": plan.note,
        "pace_target": plan.pace_target,
        "skulls": plan.skulls,
        "threat_points": plan.threat_points,
        "verbs": plan.verbs,
    });
    let mut out = format!("[plan {}] {}", plan.id, canonical(&body));
    if !places.is_empty() {
        out.push_str(places_block(places).trim_end());
    }
    out
}

/// An `[event ...]` push: one line into a turn under way.
pub fn event_text(now: &Obs, what: &str) -> String {
    format!(
        "[event t={} tick={}] {what} | lives {}",
        now.t, now.tick, now.team.lives
    )
}

/// An `[obs ...]` push. `prev` is the observation of the last push, `closed`
/// the windows closed since, `mine` the director's own squads.
pub fn push_text(prev: Option<&Obs>, now: &Obs, closed: &[WindowRow], mine: &[Mine]) -> String {
    let mut out = String::new();
    let phase = serde_json::to_value(now.phase)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "[obs t={} tick={}] {phase} r{} w{} | pace {:.2}, target {:.2}, avg30 {:.2}",
        now.t, now.tick, now.round, now.wave, now.pace.now, now.pace.target, now.pace.avg_30s
    );
    for p in &now.players {
        let _ = writeln!(out, "{}", player_line(p));
    }
    let th = &now.threat;
    let nearest = th
        .nearest_wu
        .map_or("none".to_owned(), |w| format!("{w:.0} wu"));
    let _ = writeln!(
        out,
        "threat live {} of {}, mine {}, far {}, nearest {nearest}, engaging {} | since kill {}, spawn {}",
        th.live, th.cap, th.mine, th.far, th.engaging, now.pace.since_kill, now.pace.since_spawn
    );
    let _ = writeln!(
        out,
        "budget actors {}, threat {}, acts {}",
        now.budget.actors_free, now.budget.threat_left, now.budget.actions_left_10s
    );
    let _ = writeln!(out, "{}", mine_line(mine));
    let zones: Vec<String> = now
        .zones
        .iter()
        .filter(|z| zone_changed(prev, z))
        .map(zone_text)
        .collect();
    if !zones.is_empty() {
        let _ = writeln!(out, "zones: {}", zones.join(" | "));
    }
    if !closed.is_empty() {
        let after: Vec<String> = closed.iter().map(window_text).collect();
        let _ = writeln!(out, "after: {}", after.join(" | "));
    }
    if !now.events.is_empty() {
        let _ = writeln!(out, "events: {}", now.events.join("; "));
    }
    if prev.is_none_or(|p| p.gaps != now.gaps) && (prev.is_some() || !now.gaps.is_empty()) {
        let gaps = if now.gaps.is_empty() {
            "none".to_owned()
        } else {
            now.gaps.join(", ")
        };
        let _ = writeln!(out, "gaps: {gaps}");
    }
    out.trim_end().to_owned()
}

fn player_line(p: &PlayerObs) -> String {
    let bar = |v: Option<f32>| v.map_or("?".to_owned(), |v| format!("{v:.1}"));
    let state = if p.alive { "" } else { " dead" };
    let ride = p.vehicle.as_deref().unwrap_or("on foot");
    let look = serde_json::to_value(p.look_at)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let at = match p.look_zone {
        Some(z) => format!("zone {z}, {look}"),
        None => look,
    };
    format!(
        "p{}{state} hp {} sh {} | zone {} at {:.0} wu | {ride}, speed {:.1} | idle {} | looking at {at}",
        p.id,
        bar(p.hp),
        bar(p.shield),
        p.zone,
        p.zone_wu,
        p.speed,
        p.idle
    )
}

fn mine_line(mine: &[Mine]) -> String {
    if mine.is_empty() {
        return "mine: none".to_owned();
    }
    let squads: Vec<String> = mine
        .iter()
        .map(|m| format!("slot {} {} x{} zone {}", m.slot, m.class, m.count, m.zone))
        .collect();
    format!("mine: {}", squads.join(", "))
}

/// A zone is listed when it is new, or its `actors` or `looked_30s` changed,
/// or its `reach_s` moved by a quarter since the last push.
fn zone_changed(prev: Option<&Obs>, z: &ZoneObs) -> bool {
    let Some(old) = prev.and_then(|p| p.zones.iter().find(|o| o.id == z.id)) else {
        return true;
    };
    old.actors != z.actors
        || old.looked_30s != z.looked_30s
        || (z.reach_s - old.reach_s).abs() >= 0.25 * old.reach_s.max(1.0)
}

fn zone_text(z: &ZoneObs) -> String {
    let seen = if z.looked_30s { "looked" } else { "unseen" };
    format!("{} reach {:.0}s actors {} {seen}", z.id, z.reach_s, z.actors)
}

fn window_text(w: &WindowRow) -> String {
    format!(
        "#{}.{} +{}s: pace {:+.2}, deaths {}, kills {}",
        w.decision, w.index, w.after_s, w.pace_delta, w.deaths, w.kills
    )
}
