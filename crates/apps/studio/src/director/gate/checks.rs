//! The checks, in the order of `Check`.

use super::{Check, Gate, Judged, Verdict, VerdictKind};
use crate::director::actions::{Action, Arrive, Reply, Source};
use crate::director::obs::{Obs, Phase};
use crate::director::plan::RoomPlan;

const WINDOW_TICKS: u64 = 300;
const TICKS_S: u64 = 30;

/// Cut to a sentence of at most 120 bytes.
fn reason(s: impl Into<String>) -> String {
    let mut s: String = s.into();
    if s.len() > 120 {
        let mut n = 120;
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        s.truncate(n);
    }
    s
}

fn verdict(index: usize, kind: VerdictKind, check: Check, why: String) -> Verdict {
    Verdict {
        index: index as u8,
        kind,
        check,
        reason: reason(why),
        applied: None,
    }
}

fn no(index: usize, check: Check, why: impl Into<String>) -> Judged {
    let kind = if check == Check::Stale {
        VerdictKind::Stale
    } else {
        VerdictKind::Refused
    };
    Judged {
        verdict: verdict(index, kind, check, why.into()),
        action: None,
    }
}

/// What the actions of one reply have used so far.
struct Local {
    free: u16,
    threat: u16,
    slots_taken: usize,
}

pub(super) fn judge(
    g: &mut Gate,
    reply: &Reply,
    obs: &Obs,
    plan: &RoomPlan,
    source: Source,
) -> Vec<Judged> {
    g.seen.push_back((obs.tick, obs.phase, obs.round, obs.wave));
    while g.seen.len() > 32 {
        g.seen.pop_front();
    }
    g.recent.retain(|t| t + WINDOW_TICKS > obs.tick);
    let n = reply.actions.len();
    let all =
        |check: Check, why: &str| -> Vec<Judged> { (0..n).map(|i| no(i, check, why)).collect() };

    // 1 Shape, the reply's own.
    if n > 3 {
        return all(Check::Shape, "a reply holds at most 3 actions");
    }
    if reply.why.len() > 160 {
        return all(Check::Shape, "why is over 160 bytes");
    }
    // 3 Stale, the reply's own.
    if obs.tick.saturating_sub(reply.based_on_tick) > g.tuning.stale_ticks {
        return all(Check::Stale, "the observation is too old");
    }
    if let Some((_, phase, round, wave)) = g
        .seen
        .iter()
        .rev()
        .find(|(t, ..)| *t <= reply.based_on_tick)
        .copied()
        && (phase, round, wave) != (obs.phase, obs.round, obs.wave)
    {
        return all(
            Check::Stale,
            "the phase or wave changed since the observation",
        );
    }

    let mut local = Local {
        free: obs.budget.actors_free,
        threat: obs.budget.threat_left,
        slots_taken: 0,
    };
    let mut out = Vec::with_capacity(n);
    for (i, action) in reply.actions.iter().enumerate() {
        out.push(one(g, i, action, obs, plan, source, &mut local));
    }
    out
}

/// The spec of a place of the catalogue.
fn place_spec(g: &Gate, id: &str) -> Option<crate::director::terrain::Spec> {
    g.catalogue
        .places
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.spec.clone())
}

fn shape(a: &Action, source: Source, plan: &RoomPlan, g: &Gate) -> Result<(), String> {
    if matches!(a, Action::Wait { .. }) {
        return Ok(());
    }
    if matches!(source, Source::Rush | Source::Scripted) {
        if matches!(a, Action::Jump { .. }) {
            return Err("a model may not use jump".into());
        }
        if !plan.verbs.iter().any(|v| v == a.verb()) {
            return Err(format!("the plan does not allow {}", a.verb()));
        }
    }
    let bad = |what: &str| Err(format!("{}: {what}", a.verb()));
    match a {
        Action::SpawnSquad {
            count, weapon_tier, ..
        } => {
            if *count == 0 || *count > g.catalogue.max_count {
                return bad("count is out of range");
            }
            if *weapon_tier > g.catalogue.max_tier {
                return bad("weapon_tier is out of range");
            }
        }
        Action::GiveLives { add } if !(1..=3).contains(add) => return bad("add is not 1..=3"),
        Action::BonusRound { seconds } if !(20..=90).contains(seconds) => {
            return bad("seconds is not 20..=90");
        }
        Action::SetSun {
            yaw, pitch, scale, ..
        } => {
            if yaw.is_none() && pitch.is_none() && scale.is_none() {
                return bad("nothing to set");
            }
            let finite = |v: &Option<f32>| v.is_none_or(|v| v.is_finite());
            if !finite(yaw) || !finite(pitch) || !finite(scale) || scale.is_some_and(|s| s < 0.0) {
                return bad("a value is out of range");
            }
            if pitch.is_some_and(|p| !(-90.0..=90.0).contains(&p)) {
                return bad("pitch is not -90..=90");
            }
        }
        _ => {}
    }
    Ok(())
}

fn one(
    g: &mut Gate,
    i: usize,
    action: &Action,
    obs: &Obs,
    plan: &RoomPlan,
    source: Source,
    local: &mut Local,
) -> Judged {
    if let Err(why) = shape(action, source, plan, g) {
        return no(i, Check::Shape, why);
    }
    if matches!(action, Action::Wait { .. }) {
        return Judged {
            verdict: verdict(i, VerdictKind::Ok, Check::Confirm, String::new()),
            action: Some(action.clone()),
        };
    }

    // 2 Ids.
    match action {
        Action::SpawnSquad { class, zone, .. } => {
            if !g.catalogue.classes.contains(class) {
                return no(i, Check::Ids, format!("the kit has no class {class}"));
            }
            if !g.catalogue.zones.contains(zone) {
                return no(i, Check::Ids, format!("the kit has no zone {zone}"));
            }
        }
        Action::OpenPlace { place } => {
            if !g.catalogue.places.iter().any(|p| p.id == *place) {
                return no(i, Check::Ids, format!("this map has no place {place}"));
            }
            if g.opened.iter().any(|(id, _)| id == place) {
                return no(i, Check::Ids, "that place is open already");
            }
        }
        Action::SendSquad { slot, .. } | Action::WithdrawSquad { slot } => {
            if *slot >= super::slots::SLOTS {
                return no(i, Check::Ids, "a slot is 0..=15");
            }
            if g.slots.mine(*slot).is_none() {
                return no(i, Check::Ids, "the director did not fill that slot");
            }
        }
        Action::BringBack { player } if !obs.players.iter().any(|p| p.id == *player) => {
            return no(i, Check::Ids, format!("no player {player}"));
        }
        _ => {}
    }

    // 3 Stale, the squad named.
    if let Action::SendSquad { slot, .. } | Action::WithdrawSquad { slot } = action
        && g.slots.mine(*slot).is_some_and(|m| !m.alive)
    {
        return no(i, Check::Stale, "that squad is gone");
    }

    // 4 EngineBudget: what the engine would refuse, and the room it has.
    let phase_ok = match action {
        Action::BringBack { .. } => obs.phase != Phase::Bonus,
        Action::BonusRound { .. } | Action::Jump { .. } => obs.phase == Phase::Intermission,
        Action::SetSun { .. } => matches!(obs.phase, Phase::Cleanup | Phase::Intermission),
        _ => true,
    };
    if !phase_ok {
        return no(
            i,
            Check::EngineBudget,
            format!("{} is not allowed in this phase", action.verb()),
        );
    }
    let mut out = action.clone();
    let mut clipped: Option<Check> = None;
    if let Action::SpawnSquad { class, count, .. } = &mut out {
        if obs
            .budget
            .frame_ms_p99
            .is_some_and(|f| f > g.tuning.frame_ms_p99)
        {
            return no(i, Check::EngineBudget, "the frame time is over the line");
        }
        if g.slots.free_count() <= local.slots_taken {
            return no(i, Check::EngineBudget, "no free slot");
        }
        if local.free == 0 {
            return no(i, Check::EngineBudget, "no room for actors");
        }
        if u16::from(*count) > local.free {
            *count = local.free.min(u16::from(u8::MAX)) as u8;
            clipped = Some(Check::EngineBudget);
        }

        // 5 DirectorBudget, the threat points.
        let cost = g
            .tuning
            .class_cost
            .get(class.as_str())
            .copied()
            .unwrap_or(1)
            .max(1);
        let fits = local.threat / cost;
        if fits == 0 {
            return no(i, Check::DirectorBudget, "not enough threat points left");
        }
        if u16::from(*count) > fits {
            *count = fits.min(u16::from(u8::MAX)) as u8;
            clipped = Some(Check::DirectorBudget);
        }
    }

    // 5 DirectorBudget, the rest. A manual call is the owner's own.
    if source != Source::Manual {
        // `recent` holds this reply's accepted actions too.
        if g.recent.len() >= usize::from(g.tuning.actions_per_10s) {
            return no(i, Check::DirectorBudget, "too many actions in 10 seconds");
        }
        match action {
            Action::SetSkull { id, .. } => {
                if !plan.skulls.contains(id) {
                    return no(
                        i,
                        Check::DirectorBudget,
                        "the plan does not list that skull",
                    );
                }
                let gap = u64::from(g.tuning.skull_gap_s) * TICKS_S;
                if g.skulls
                    .iter()
                    .any(|(s, t)| s == id && obs.tick.saturating_sub(*t) < gap)
                {
                    return no(i, Check::DirectorBudget, "that skull flipped a moment ago");
                }
            }
            Action::OpenPlace { place } => {
                let spec = place_spec(g, place);
                let gap = u64::from(g.tuning.place_gap_s) * TICKS_S;
                if g.last_place
                    .is_some_and(|t| obs.tick.saturating_sub(t) < gap)
                {
                    return no(i, Check::DirectorBudget, "a place opened a moment ago");
                }
                if let Some(spec) = spec
                    && let Err((Check::DirectorBudget, why)) = g.terrain_check(obs, &spec)
                {
                    return no(i, Check::DirectorBudget, why);
                }
            }
            Action::GiveLives { .. } if g.lives_round == Some((obs.set, obs.round)) => {
                return no(
                    i,
                    Check::DirectorBudget,
                    "lives were given already this round",
                );
            }
            _ => {}
        }
    }

    // 6 Reach.
    match action {
        Action::SpawnSquad {
            zone,
            arrival: Arrive::Foot,
            ..
        } => {
            if let Some(z) = obs.zones.iter().find(|z| z.id == *zone)
                && (z.reach_s < g.tuning.reach_s || z.player_wu < g.tuning.min_wu)
            {
                return no(
                    i,
                    Check::Reach,
                    "the players reach that zone too soon for a spawn on foot",
                );
            }
        }
        Action::WithdrawSquad { slot } => {
            if let Some(m) = g.slots.mine(*slot)
                && obs.players.iter().any(|p| p.look_zone == Some(m.zone))
            {
                return no(i, Check::Reach, "a player is looking at that squad");
            }
        }
        Action::OpenPlace { place } => {
            if let Some(spec) = place_spec(g, place)
                && let Err(why) =
                    crate::director::places::clear(&obs.players, &spec, g.tuning.place_clear_wu)
            {
                return no(i, Check::Reach, why);
            }
        }
        _ => {}
    }

    // Accepted: spend.
    if let Action::SpawnSquad { class, count, .. } = &out {
        let cost = g
            .tuning
            .class_cost
            .get(class.as_str())
            .copied()
            .unwrap_or(1)
            .max(1);
        local.free -= u16::from(*count);
        local.threat = local.threat.saturating_sub(cost * u16::from(*count));
        local.slots_taken += 1;
    }
    match &out {
        Action::SetSkull { id, .. } => {
            g.skulls.retain(|(s, _)| s != id);
            g.skulls.push((*id, obs.tick));
        }
        Action::GiveLives { .. } => g.lives_round = Some((obs.set, obs.round)),
        Action::OpenPlace { place } => {
            let cells = place_spec(g, place).map_or(0, |s| s.cells.len());
            g.opened.push((place.clone(), cells));
            g.last_place = Some(obs.tick);
        }
        _ => {}
    }
    g.recent.push_back(obs.tick);

    let (kind, check, why) = match clipped {
        Some(c) => (
            VerdictKind::Clipped,
            c,
            "count was cut to the room left".to_owned(),
        ),
        None => (VerdictKind::Ok, Check::Confirm, String::new()),
    };
    Judged {
        verdict: verdict(i, kind, check, why),
        action: Some(out),
    }
}
