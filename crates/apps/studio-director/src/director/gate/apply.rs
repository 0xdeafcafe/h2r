//! One action, one game call: the mapping, the send and the read-back.

use agent_proto::firefight::{
    Arrival, Command, CommandParams, CommandReply, ShipKind, State, method,
};
use serde_json::{Value, json};

use super::slots::Slots;
use super::{Applied, Verdict};
use crate::director::actions::{Action, Arrive, SendAt};
use crate::director::places::Place;
use crate::director::terrain;

/// The game, as the gate sees it: the observation's link, so the loop
/// hands one connection to both. A test scripts it.
pub use crate::director::obs::GameLink;

const SUN: &str = "render.sun";
const PATCH_SET: &str = "world.patch.set";

/// The `firefight.command` commands one action maps to, in order. `slot` is
/// the slot a spawn took; `lives` the team's pool now.
pub fn commands(action: &Action, slot: Option<u8>, lives: u16) -> Vec<Command> {
    match action {
        Action::SpawnSquad {
            class,
            count,
            zone,
            arrival,
            weapon_tier,
        } => {
            let slot = slot.unwrap_or(0);
            let (class, count, zone, weapon_tier) =
                (class.clone(), u16::from(*count), *zone, *weapon_tier);
            match arrival {
                Arrive::Foot => vec![Command::PlaceSquad {
                    slot,
                    class,
                    count,
                    zone,
                    weapon_tier,
                }],
                Arrive::Pod | Arrive::Ship => vec![Command::DropSquad {
                    slot,
                    class,
                    count,
                    zone,
                    weapon_tier,
                    arrival: if *arrival == Arrive::Pod {
                        Arrival::Pod
                    } else {
                        Arrival::Ship
                    },
                    ship: ShipKind::Phantom,
                }],
            }
        }
        Action::SendSquad { slot, at } => vec![match at {
            SendAt::Players => Command::Target {
                slot: *slot,
                team: 0,
            },
            SendAt::Base => Command::Hunt { slot: *slot },
        }],
        Action::WithdrawSquad { slot } => vec![Command::EraseSquad { slot: *slot }],
        Action::SetSkull { id, on } => vec![Command::Skull { id: *id, on: *on }],
        Action::GiveLives { add } => vec![Command::Lives {
            player: None,
            pool: lives.saturating_add(u16::from(*add)),
        }],
        Action::BringBack { player } => vec![Command::Respawn { player: *player }],
        Action::BonusRound { seconds } => vec![Command::Bonus {
            on: true,
            ticks: u32::from(*seconds) * 30,
        }],
        Action::Jump { round, wave } => vec![
            Command::Round { index: *round },
            Command::Wave { index: *wave },
        ],
        Action::Wait { .. } | Action::SetSun { .. } | Action::OpenPlace { .. } => Vec::new(),
    }
}

/// `render.sun`'s params for a `SetSun`; `live_yaw` is the sun's yaw now,
/// needed to sweep one. None when the action holds nothing to set.
pub fn sun_params(action: &Action, live_yaw: Option<f32>) -> Option<Value> {
    let Action::SetSun {
        yaw,
        pitch,
        scale,
        seconds,
    } = action
    else {
        return None;
    };
    let mut p = serde_json::Map::new();
    match (yaw, live_yaw) {
        (Some(to), Some(from)) if *seconds > 0 => {
            p.insert(
                "sweep".into(),
                json!({"from": from, "to": to, "seconds": seconds}),
            );
        }
        (Some(y), _) => {
            p.insert("yaw".into(), json!(y));
        }
        _ => {}
    }
    if let Some(v) = pitch {
        p.insert("pitch".into(), json!(v));
    }
    if let Some(v) = scale {
        p.insert("scale".into(), json!(v));
    }
    Some(Value::Object(p))
}

fn failed(method: &str, slot: Option<u8>, why: String) -> Applied {
    Applied {
        tick: 0,
        seq: None,
        method: method.to_owned(),
        slot,
        engine_error: Some(why),
    }
}

/// An `open_place` that cannot be sent.
pub(super) fn failed_place(why: &str) -> Applied {
    failed(PATCH_SET, None, why.to_owned())
}

/// Opens `place` in the game: `terrain::run` with the place's id as the
/// prefix. `tick` is the game's answer's, when it gives one; a failure comes
/// back as `engine_error`.
pub fn send_place(link: &mut dyn GameLink, place: &Place) -> Applied {
    match terrain::run(Some(link), &place.spec, &place.id) {
        Ok(v) => {
            let tick = v["game"]
                .as_array()
                .and_then(|a| a.iter().rev().find_map(|r| r["tick"].as_u64()))
                .or_else(|| v["tick"].as_u64())
                .unwrap_or(0);
            Applied {
                tick,
                seq: None,
                method: PATCH_SET.into(),
                slot: None,
                engine_error: None,
            }
        }
        Err(terrain::Fail::Invalid(e) | terrain::Fail::Game(e)) => failed(PATCH_SET, None, e),
    }
}

/// Send one checked action to the game and read the answer. A spawn takes
/// its slot from `slots`; a call that fails comes back as an `Applied`
/// with `engine_error` and no `seq`, and gives the slot back.
pub fn send(link: &mut dyn GameLink, action: &Action, slots: &mut Slots) -> Applied {
    if matches!(action, Action::Wait { .. }) {
        return Applied {
            tick: 0,
            seq: None,
            method: "none".into(),
            slot: None,
            engine_error: None,
        };
    }
    if let Action::SetSun { yaw, seconds, .. } = action {
        return send_sun(link, action, yaw.is_some() && *seconds > 0);
    }
    if matches!(action, Action::OpenPlace { .. }) {
        return failed_place("an open_place is sent with its place");
    }
    if !link.has(method::COMMAND) {
        return failed(
            method::COMMAND,
            None,
            format!("the game does not list {}", method::COMMAND),
        );
    }
    let slot = match action {
        Action::SpawnSquad { class, zone, .. } => match slots.take(class, *zone) {
            Some(s) => Some(s),
            None => return failed(method::COMMAND, None, "no free slot".into()),
        },
        Action::SendSquad { slot, .. } | Action::WithdrawSquad { slot } => Some(*slot),
        _ => None,
    };
    let mut last = None;
    for command in commands(action, slot, slots.lives()) {
        let params = CommandParams {
            command: Some(command),
            director: None,
        };
        let params = serde_json::to_value(&params).expect("command params serialize");
        let reply = link
            .call(method::COMMAND, params)
            .and_then(|v| serde_json::from_value::<CommandReply>(v).map_err(|e| e.to_string()))
            .and_then(|r| {
                r.appended
                    .ok_or_else(|| "the game appended no entry".to_owned())
            });
        match reply {
            Ok(a) => last = Some(a),
            Err(e) => {
                if matches!(action, Action::SpawnSquad { .. })
                    && let Some(s) = slot
                {
                    slots.release(s);
                }
                return failed(method::COMMAND, slot, e);
            }
        }
    }
    let a = last.unwrap_or_default();
    Applied {
        tick: u64::from(a.tick),
        seq: Some(a.seq),
        method: method::COMMAND.into(),
        slot,
        engine_error: None,
    }
}

fn send_sun(link: &mut dyn GameLink, action: &Action, sweeping: bool) -> Applied {
    if !link.has(SUN) {
        return failed(SUN, None, format!("the game does not list {SUN}"));
    }
    let live_yaw = if sweeping {
        match link.call(SUN, json!({})) {
            Ok(v) => match v["live"]["yaw"].as_f64() {
                Some(y) => Some(y as f32),
                None => return failed(SUN, None, "render.sun gave no live yaw".into()),
            },
            Err(e) => return failed(SUN, None, e),
        }
    } else {
        None
    };
    let Some(params) = sun_params(action, live_yaw) else {
        return failed(SUN, None, "no sun to set".into());
    };
    match link.call(SUN, params) {
        // The sun's picture is the called machine's; it has no log entry,
        // so no tick or seq.
        Ok(_) => Applied {
            tick: 0,
            seq: None,
            method: SUN.into(),
            slot: None,
            engine_error: None,
        },
        Err(e) => failed(SUN, None, e),
    }
}

/// Read the next `firefight.state` back: a row in `errors` with an applied
/// verdict's `seq` becomes its `engine_error`. (A `placements_unseen` rise
/// also leaves one `errors` row, so the same match covers it.)
pub fn confirm(state: &State, verdicts: &mut [Verdict]) {
    for v in verdicts {
        let Some(a) = v.applied.as_mut() else {
            continue;
        };
        let Some(seq) = a.seq else { continue };
        if let Some(r) = state.errors.iter().find(|r| r.seq == Some(seq)) {
            a.engine_error = Some(r.error.clone());
        }
    }
}
