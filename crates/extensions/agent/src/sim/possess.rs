//! `unit.*`: possess a unit and capture its control input
//! (docs/extensions/agent/agent-api-input.md, "`unit`: possess and
//! capture"; wire types `agent_proto::possess`).
//!
//! **Possess.** `unit.possess` gives the player a unit of the loaded map
//! with the engine's own handoff, `player_set_unit_index` (`0x14cad0`, the
//! Forge body swap's, [`super::calls::Call::Possess`]). From the next tick
//! the player's input drives that unit and the player's camera follows it,
//! as it follows the player's own. The player's own unit is kept, unowned,
//! where it stands, and `unit.release` gives it back the same way. A unit
//! with an actor keeps it. The normal actor control pass skips player-owned
//! units (sim_ai::actors::actor_unit_control) and resumes on release.
//!
//! **Name.** A unit is named by its scenario object name, as a cutscene's
//! script names its actors: the name's index in the scenario's object
//! names block (`scnr +0x48`, `0x24`-byte entries, the name in the first
//! 32), then the engine's object name table (`[0x4de2d0]`, one object
//! handle per name index, as `engine::hs_runtime`'s `object_from_name`
//! reads it).
//!
//! **Capture.** `unit.capture.start` samples the unit's control after
//! every tick ([`Agent::add_ticker`]) until `unit.capture.stop`, which
//! answers the samples. A sample is the unit's own control fields
//! ([`sample`]): the ones a recorded animation's events set, so
//! `hs::recording_capture` encodes them as a stream the recording player
//! plays back.

pub mod abilities;

use std::sync::{Arc, Mutex, MutexGuard};

use agent_proto::possess::{
    self as wire, Capture, CaptureStartParams, MAX_SAMPLES, PossessParams, Possessed,
    ReleaseParams, Sample, Status,
};
use agent_proto::{RpcError, code};
use guest_layout::view::objects;
use guest_layout::{DatumHandle, GuestMemory, MemFault};
use serde_json::{Value, json};

use super::SimHandle;
use super::calls::{self, Call};
use super::state;
use crate::{Access, Agent, GameCtx};

/// The scenario's object names block (count, address) and its element.
const NAMES: u32 = map::scenario_layout::OBJECT_NAMES;
const NAME_STRIDE: u32 = map::scenario_layout::OBJECT_NAME_STRIDE;
const NAME_LEN: usize = 32;
/// The engine's object name table: a pointer to one object handle per
/// name index (`engine::hs_runtime::OBJECT_NAMES`, `object_from_name`).
pub const NAME_TABLE: u32 = 0x004d_e2d0;
/// The table's length (`engine::hs_runtime::OBJECT_NAME_LIMIT`).
pub const NAME_LIMIT: u32 = 0x280;

/// A unit body's fields a sample reads (`guest_layout::Unit`).
pub mod field {
    /// The unit's actor datum, or none.
    pub const ACTOR: u32 = 0x12c;
    /// The control flags word (`sim_objects::unit_part` `+0x1c`).
    pub const CONTROL_FLAGS: u32 = 0x148;
    pub const FACING: u32 = 0x150;
    pub const AIMING: u32 = 0x15c;
    pub const LOOKING: u32 = 0x180;
    pub const THROTTLE: u32 = 0x1b0;
    pub const WEAPON: u32 = 0x212;
    pub const SECOND_WEAPON: u32 = 0x213;
}

/// Ticks a possession's answer may wait (the handoff is made at the start
/// of the next tick).
const CALL_TICKS: u64 = 30;

#[derive(Debug, Clone, PartialEq)]
struct Held {
    map_epoch: u64,
    ready: u64,
    index: u32,
    player: u32,
    unit: u32,
    own: u32,
    actor: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
struct Running {
    map_epoch: u64,
    unit: u32,
    first_tick: u64,
    samples: Vec<Sample>,
    stopped: Option<String>,
}

#[derive(Debug, Default)]
struct State {
    busy: bool,
    possessed: Option<Held>,
    capture: Option<Running>,
}

type Shared = Arc<Mutex<State>>;

fn lock(s: &Shared) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn fault(e: MemFault) -> RpcError {
    RpcError::new(
        code::UNAVAILABLE,
        format!("guest memory at {:#x} faulted", e.addr),
    )
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, why)
}

fn hex(v: u32) -> String {
    format!("{v:08x}")
}

/// The `<n>` of `player.<n>`, default 0.
fn player_index(who: Option<&str>) -> Result<u32, RpcError> {
    match who {
        None => Ok(0),
        Some(w) => w
            .strip_prefix("player.")
            .and_then(|n| n.parse().ok())
            .filter(|&n| n < state::PLAYERS)
            .ok_or_else(|| invalid(format!("player: player.<n>, not {w:?}"))),
    }
}

/// The index of object name `name` (without case) in the loaded
/// scenario's object names block. A miss lists a few of the names it has.
pub fn name_index(m: &dyn GuestMemory, name: &str) -> Result<u32, RpcError> {
    let scenario = m.u32(guest_layout::points::SCENARIO.base).map_err(fault)?;
    if scenario == 0 {
        return Err(RpcError::new(code::UNAVAILABLE, "no scenario is loaded"));
    }
    let count = m.u32(scenario + NAMES).map_err(fault)?;
    let first = m.u32(scenario + NAMES + 4).map_err(fault)?;
    if count > NAME_LIMIT || (count > 0 && first == 0) {
        return Err(RpcError::new(
            code::UNAVAILABLE,
            "the scenario's object names block is not valid",
        ));
    }
    let mut seen = Vec::new();
    for i in 0..count {
        let mut bytes = [0u8; NAME_LEN];
        m.read(first.wrapping_add(i * NAME_STRIDE), &mut bytes)
            .map_err(fault)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(NAME_LEN);
        let n = String::from_utf8_lossy(&bytes[..end]).into_owned();
        if n.eq_ignore_ascii_case(name) {
            return Ok(i);
        }
        if seen.len() < 12 {
            seen.push(n);
        }
    }
    Err(invalid(format!(
        "the loaded scenario has no object named {name:?} ({count} names: {}{})",
        seen.join(", "),
        if count as usize > seen.len() {
            ", ..."
        } else {
            ""
        }
    )))
}

/// The object handle the engine's name table holds for name `index`
/// (`u32::MAX` when the object is not made).
pub fn named_handle(m: &dyn GuestMemory, index: u32) -> Result<u32, RpcError> {
    if index >= NAME_LIMIT {
        return Ok(u32::MAX);
    }
    let table = m.u32(NAME_TABLE).map_err(fault)?;
    if table == 0 {
        return Ok(u32::MAX);
    }
    m.u32(table.wrapping_add(index * 4)).map_err(fault)
}

/// The live unit (biped or vehicle) `name` or `unit` names: its handle and
/// body address.
fn resolve(
    m: &dyn GuestMemory,
    name: Option<&str>,
    unit: Option<&str>,
) -> Result<(u32, u32), RpcError> {
    let handle = match (name, unit) {
        (Some(n), _) => {
            let index = name_index(m, n)?;
            let h = named_handle(m, index)?;
            if h == u32::MAX {
                return Err(RpcError::new(
                    code::GONE,
                    format!("{n} is not in the world now (the script has not made it, or it died)"),
                ));
            }
            h
        }
        (None, Some(u)) => u32::from_str_radix(u.trim_start_matches("0x"), 16)
            .map_err(|_| invalid(format!("unit: eight hex digits, not {u:?}")))?,
        (None, None) => return Err(invalid("name or unit")),
    };
    let what = name.or(unit).unwrap_or_default().to_owned();
    let h = DatumHandle::from_raw(handle)
        .ok_or_else(|| RpcError::new(code::GONE, format!("{what}: no object")))?;
    let Some((kind, body)) = objects::get(m, h).map_err(fault)? else {
        return Err(RpcError::new(
            code::GONE,
            format!("{what}: the object is gone"),
        ));
    };
    if kind != objects::BIPED && kind != objects::VEHICLE {
        return Err(invalid(format!(
            "{what} is not a unit (a biped or a vehicle): it cannot be driven"
        )));
    }
    Ok((handle, body.addr))
}

fn vec3(m: &dyn GuestMemory, at: u32) -> Result<[f32; 3], MemFault> {
    Ok([m.f32(at)?, m.f32(at + 4)?, m.f32(at + 8)?])
}

/// One sample of the unit whose body starts at `body`.
pub fn sample(m: &dyn GuestMemory, body: u32) -> Result<Sample, MemFault> {
    Ok(Sample {
        throttle: [
            m.f32(body + field::THROTTLE)?,
            m.f32(body + field::THROTTLE + 4)?,
        ],
        flags: m.u32(body + field::CONTROL_FLAGS)?,
        facing: vec3(m, body + field::FACING)?,
        aiming: vec3(m, body + field::AIMING)?,
        looking: vec3(m, body + field::LOOKING)?,
        weapon: m.u8(body + field::WEAPON)? as i8,
        second_weapon: m.u8(body + field::SECOND_WEAPON)? as i8,
    })
}

/// The body of live object `handle`, if it is still there.
fn body_of(m: &dyn GuestMemory, handle: u32) -> Option<u32> {
    let h = DatumHandle::from_raw(handle)?;
    objects::get(m, h).ok().flatten().map(|(_, b)| b.addr)
}

/// One tick of the capture running in `s`: a sample, or why it stopped.
fn tick(s: &mut State, m: &dyn GuestMemory, map_epoch: u64) {
    let Some(run) = s.capture.as_mut() else {
        return;
    };
    if run.stopped.is_some() {
        return;
    }
    if run.map_epoch != map_epoch {
        run.stopped = Some("the map changed".into());
        return;
    }
    if run.samples.len() >= MAX_SAMPLES {
        run.stopped = Some(format!("{MAX_SAMPLES} samples, the most a capture keeps"));
        return;
    }
    let Some(body) = body_of(m, run.unit) else {
        run.stopped = Some("the unit is gone (it died, or the map changed)".into());
        return;
    };
    match sample(m, body) {
        Ok(x) => run.samples.push(x),
        // A tick that does not read repeats the one before.
        Err(_) => {
            if let Some(last) = run.samples.last().copied() {
                run.samples.push(last);
            }
        }
    }
}

/// Registers the `unit.*` methods and the capture's ticker.
pub fn install(agent: &Agent, sim: SimHandle) {
    let shared: Shared = Arc::default();

    let (s, st) = (sim.clone(), shared.clone());
    agent.add_game_method(wire::TARGETS, Access::Read, move |v, ctx| {
        abilities::targets(&s, &st, v, ctx)
    });
    let (s, st) = (sim.clone(), shared.clone());
    agent.add_game_method(wire::ABILITY, Access::Act, move |v, ctx| {
        abilities::perform(&s, &st, v, ctx)
    });
    let (s, st) = (sim.clone(), shared.clone());
    agent.add_game_method(wire::POSSESS, Access::Act, move |v, ctx| {
        possess(&s, &st, v, ctx)
    });
    let (s, st) = (sim.clone(), shared.clone());
    agent.add_game_method(wire::RELEASE, Access::Act, move |v, ctx| {
        release(&s, &st, v, ctx)
    });
    let st = shared.clone();
    agent.add_game_method(wire::CAPTURE_START, Access::Act, move |v, ctx| {
        capture_start(&st, v, ctx)
    });
    let st = shared.clone();
    agent.add_game_method(wire::CAPTURE_STOP, Access::Act, move |_, _| {
        capture_stop(&st)
    });
    let st = shared.clone();
    agent.add_game_method(wire::CAPTURE_STATUS, Access::Read, move |_, ctx| {
        current(&st, ctx);
        Ok(status(&lock(&st)))
    });
    let st = shared;
    agent.add_ticker("unit.capture", move |ctx| {
        let mut s = lock(&st);
        if s.capture.as_ref().is_none_or(|r| r.stopped.is_some()) {
            return;
        }
        let map_epoch = ctx.map_epoch;
        let ran = ctx.reader.with_guest(&mut |m| tick(&mut s, m, map_epoch));
        if !ran && let Some(r) = s.capture.as_mut() {
            r.stopped = Some("no guest memory (the game stopped)".into());
        }
    });
}

fn params<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| invalid(e.to_string()))
}

fn queue(sim: &SimHandle) -> Result<calls::Shared, RpcError> {
    match sim.calls() {
        Some(q) if calls::lock(&q).armed() => Ok(q),
        _ => Err(RpcError::new(
            code::UNAVAILABLE,
            "the game's own functions aren't reachable here: the agent-calls feature isn't installed",
        )),
    }
}

fn status(s: &State) -> Value {
    let out = Status {
        possessed: s.possessed.as_ref().map(possessed),
        capturing: s
            .capture
            .as_ref()
            .filter(|r| r.stopped.is_none())
            .map(|r| hex(r.unit)),
        samples: s.capture.as_ref().map_or(0, |r| r.samples.len()),
    };
    serde_json::to_value(out).expect("serialises")
}

fn possessed(h: &Held) -> Possessed {
    Possessed {
        player: format!("player.{}", h.index),
        unit: hex(h.unit),
        own: hex(h.own),
        actor: h.actor.map(hex),
    }
}

fn refused(why: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_REQUEST, why)
}

// Dropping a deferred answer (timeout, map change, client cancellation)
// must unblock the next request just like an explicit error.
struct Busy(Shared);
impl Drop for Busy {
    fn drop(&mut self) {
        lock(&self.0).busy = false;
    }
}
fn begin(st: &Shared) -> Result<Busy, RpcError> {
    let mut s = lock(st);
    if s.busy {
        return Err(refused("A unit handoff or ability is still running"));
    }
    s.busy = true;
    Ok(Busy(st.clone()))
}

fn local_player(m: &dyn GuestMemory, index: u32) -> Result<u32, RpcError> {
    let user = state::player(m, index)?.local_user(m).map_err(fault)?;
    if !(0..4).contains(&user) {
        return Err(refused("Possession requires a local player"));
    }
    state::player_handle(m, index)
}

fn owns(m: &dyn GuestMemory, h: &Held) -> bool {
    local_player(m, h.index).ok() == Some(h.player)
        && state::unit_handle(m, h.index).ok() == Some(h.unit)
}

fn current(st: &Shared, ctx: &mut GameCtx<'_>) -> Option<Held> {
    let h = lock(st).possessed.clone()?;
    if h.map_epoch != ctx.map_epoch || ctx.read_guest(|m| owns(m, &h)).ok() == Some(false) {
        lock(st).possessed = None;
        return None;
    }
    Some(h)
}

fn admission(sim: &SimHandle, ctx: &mut GameCtx<'_>) -> Result<calls::EditCheck, RpcError> {
    let session = sim.writable_session(ctx)?;
    if ctx.at.paused || calls::at_rest() {
        return Err(refused("Resume Play before controlling a unit"));
    }
    sim.lock().edit_check(session, &json!({}), ctx)
}

fn free(m: &dyn GuestMemory, unit: u32) -> Result<abilities::Body, RpcError> {
    let b = abilities::body(m, unit)?;
    if b.owner.is_some() {
        return Err(refused("A player already controls that unit"));
    }
    Ok(b)
}

fn possess(
    sim: &SimHandle,
    st: &Shared,
    v: Value,
    ctx: &mut GameCtx<'_>,
) -> Result<Value, RpcError> {
    let p: PossessParams = params(v)?;
    let index = player_index(p.player.as_deref())?;
    let check = admission(sim, ctx)?;
    let busy = begin(st)?;
    let kept = current(st, ctx);
    if kept.as_ref().is_some_and(|h| h.index != index) {
        return Err(refused("Return the other player to their body first"));
    }
    let (target, player, was, own) = ctx.with_guest(|m| {
        let (unit, _) = resolve(m, p.name.as_deref(), p.unit.as_deref())?;
        let player = local_player(m, index)?;
        let was = state::unit_handle(m, index)?;
        let own = kept.as_ref().map_or(was, |h| h.own);
        if was == unit {
            return Err(refused("That is the player's current unit"));
        }
        if unit == own {
            return Err(refused("Use Return to player to restore your own unit"));
        }
        abilities::body(m, own)?;
        Ok((free(m, unit)?, player, was, own))
    })?;
    let unit = target.unit;
    let held = Held {
        map_epoch: ctx.map_epoch,
        ready: 0,
        index,
        player,
        unit,
        own,
        actor: target.actor,
    };
    let ticket = calls::queue_edit(
        &queue(sim)?,
        Call::Possess { player, unit },
        Box::new(move |m| {
            check(m)?;
            let b = free(m, unit)?;
            if local_player(m, index)? != player
                || state::unit_handle(m, index)? != was
                || b.actor != target.actor
                || b.definition != target.definition
            {
                return Err(refused(
                    "The player or selected unit changed before possession",
                ));
            }
            abilities::body(m, own)?;
            Ok(())
        }),
    )?;
    ctx.defer(
        CALL_TICKS,
        Box::new(move |ctx| {
            let out = ticket.outcome()?;
            Some(out.and_then(|_| {
                if ctx.map_epoch != held.map_epoch || !ctx.read_guest(|m| owns(m, &held))? {
                    return Err(refused("The game changed the player during handoff"));
                }
                let answer = json!(possessed(&held));
                lock(&busy.0).possessed = Some(held.clone());
                Ok(answer)
            }))
        }),
    );
    Ok(Value::Null)
}

fn release(
    sim: &SimHandle,
    st: &Shared,
    v: Value,
    ctx: &mut GameCtx<'_>,
) -> Result<Value, RpcError> {
    let p: ReleaseParams = params(v)?;
    let index = player_index(p.player.as_deref())?;
    let check = admission(sim, ctx)?;
    let busy = begin(st)?;
    let held = current(st, ctx)
        .filter(|h| h.index == index)
        .ok_or_else(|| refused(format!("player.{index} possesses nothing")))?;
    if let Err(e) = ctx.with_guest(|m| free(m, held.own)) {
        if e.code == code::GONE {
            lock(st).possessed = None;
            return Err(RpcError::new(
                code::GONE,
                "The original body is gone. Control stays with the current unit.",
            ));
        }
        return Err(e);
    }
    let (unit, original) = (held.unit, held.own);
    let ticket = calls::queue_edit(
        &queue(sim)?,
        Call::Possess {
            player: held.player,
            unit: original,
        },
        Box::new(move |m| {
            check(m)?;
            if !owns(m, &held) {
                return Err(refused("The player changed before release"));
            }
            free(m, original)?;
            Ok(())
        }),
    )?;
    ctx.defer(
        CALL_TICKS,
        Box::new(move |_| {
            let out = ticket.outcome()?;
            Some(out.map(|_| {
            lock(&busy.0).possessed=None;
            json!({"player":format!("player.{index}"), "unit":hex(original), "released":hex(unit)})
        }))
        }),
    );
    Ok(Value::Null)
}

fn capture_start(st: &Shared, v: Value, ctx: &mut GameCtx<'_>) -> Result<Value, RpcError> {
    let p: CaptureStartParams = params(v)?;
    current(st, ctx);
    let index = player_index(p.player.as_deref())?;
    let mut s = lock(st);
    if s.capture.as_ref().is_some_and(|r| r.stopped.is_none()) {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "a capture is running: unit.capture.stop first",
        ));
    }
    let possessed = s
        .possessed
        .as_ref()
        .filter(|h| h.index == index)
        .map(|h| h.unit);
    let unit = ctx.with_guest(|m| match (&p.name, &p.unit, possessed) {
        (None, None, Some(u)) => Ok(u),
        (None, None, None) => state::unit_handle(m, index),
        (name, unit, _) => resolve(m, name.as_deref(), unit.as_deref()).map(|(h, _)| h),
    })?;
    let first_tick = ctx.at.tick.map_or(0, |t| t + 1);
    s.capture = Some(Running {
        map_epoch: ctx.map_epoch,
        unit,
        first_tick,
        samples: Vec::new(),
        stopped: None,
    });
    Ok(json!({ "unit": hex(unit), "first_tick": first_tick }))
}

fn capture_stop(st: &Shared) -> Result<Value, RpcError> {
    let Some(run) = lock(st).capture.take() else {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "no capture (unit.capture.start first)",
        ));
    };
    let out = Capture {
        unit: hex(run.unit),
        first_tick: run.first_tick,
        samples: run.samples,
        stopped: run.stopped,
    };
    Ok(serde_json::to_value(out).expect("serialises"))
}

#[cfg(test)]
#[path = "possess_tests.rs"]
mod tests;
