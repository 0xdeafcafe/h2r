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
//! with an actor keeps it: nothing here detaches the AI, so which of the
//! two drives the unit is the engine's (**S**: not read).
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

use std::sync::{Arc, Mutex, MutexGuard};

use agent_proto::possess::{
    self as wire, Capture, CaptureStartParams, MAX_SAMPLES, PossessParams, Possessed, ReleaseParams,
    Sample, Status,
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
    index: u32,
    player: u32,
    unit: u32,
    own: u32,
    actor: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
struct Running {
    unit: u32,
    first_tick: u64,
    samples: Vec<Sample>,
    stopped: Option<String>,
}

#[derive(Debug, Default)]
struct State {
    possessed: Option<Held>,
    capture: Option<Running>,
}

type Shared = Arc<Mutex<State>>;

fn lock(s: &Shared) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn fault(e: MemFault) -> RpcError {
    RpcError::new(code::UNAVAILABLE, format!("guest memory at {:#x} faulted", e.addr))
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
        return Err(RpcError::new(code::UNAVAILABLE, "the scenario's object names block is not valid"));
    }
    let mut seen = Vec::new();
    for i in 0..count {
        let mut bytes = [0u8; NAME_LEN];
        m.read(first.wrapping_add(i * NAME_STRIDE), &mut bytes).map_err(fault)?;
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
        if count as usize > seen.len() { ", ..." } else { "" }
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
fn resolve(m: &dyn GuestMemory, name: Option<&str>, unit: Option<&str>) -> Result<(u32, u32), RpcError> {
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
    let h = DatumHandle::from_raw(handle).ok_or_else(|| RpcError::new(code::GONE, format!("{what}: no object")))?;
    let Some((kind, body)) = objects::get(m, h).map_err(fault)? else {
        return Err(RpcError::new(code::GONE, format!("{what}: the object is gone")));
    };
    if kind != objects::BIPED && kind != objects::VEHICLE {
        return Err(invalid(format!("{what} is not a unit (a biped or a vehicle): it cannot be driven")));
    }
    Ok((handle, body.addr))
}

fn vec3(m: &dyn GuestMemory, at: u32) -> Result<[f32; 3], MemFault> {
    Ok([m.f32(at)?, m.f32(at + 4)?, m.f32(at + 8)?])
}

/// One sample of the unit whose body starts at `body`.
pub fn sample(m: &dyn GuestMemory, body: u32) -> Result<Sample, MemFault> {
    Ok(Sample {
        throttle: [m.f32(body + field::THROTTLE)?, m.f32(body + field::THROTTLE + 4)?],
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
fn tick(s: &mut State, m: &dyn GuestMemory) {
    let Some(run) = s.capture.as_mut() else {
        return;
    };
    if run.stopped.is_some() {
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
    agent.add_game_method(wire::POSSESS, Access::Act, move |v, ctx| possess(&s, &st, v, ctx));
    let (s, st) = (sim.clone(), shared.clone());
    agent.add_game_method(wire::RELEASE, Access::Act, move |v, ctx| release(&s, &st, v, ctx));
    let st = shared.clone();
    agent.add_game_method(wire::CAPTURE_START, Access::Act, move |v, ctx| capture_start(&st, v, ctx));
    let st = shared.clone();
    agent.add_game_method(wire::CAPTURE_STOP, Access::Act, move |_, _| capture_stop(&st));
    let st = shared.clone();
    agent.add_game_method(wire::CAPTURE_STATUS, Access::Read, move |_, _| Ok(status(&lock(&st))));
    let st = shared;
    agent.add_ticker("unit.capture", move |ctx| {
        let mut s = lock(&st);
        if s.capture.as_ref().is_none_or(|r| r.stopped.is_some()) {
            return;
        }
        let ran = ctx.reader.with_guest(&mut |m| tick(&mut s, m));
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
        capturing: s.capture.as_ref().filter(|r| r.stopped.is_none()).map(|r| hex(r.unit)),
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

fn possess(sim: &SimHandle, st: &Shared, v: Value, ctx: &mut GameCtx<'_>) -> Result<Value, RpcError> {
    let p: PossessParams = params(v)?;
    sim.writable_session(ctx)?;
    let index = player_index(p.player.as_deref())?;
    let q = queue(sim)?;
    let kept = lock(st).possessed.clone().filter(|h| h.index == index);
    let (unit, player, own, actor) = ctx.with_guest(|m| {
        let (unit, body) = resolve(m, p.name.as_deref(), p.unit.as_deref())?;
        let player = state::player_handle(m, index)?;
        // A second possession keeps the player's own unit, not the one it
        // possesses now.
        let own = match &kept {
            Some(h) => h.own,
            None => state::unit_handle(m, index)?,
        };
        let actor = m.u32(body + field::ACTOR).map_err(fault)?;
        Ok((unit, player, own, (actor != u32::MAX).then_some(actor)))
    })?;
    if unit == own && kept.is_none() {
        return Err(RpcError::new(code::INVALID_REQUEST, "that is the player's own unit already"));
    }
    let ticket = calls::submit(&q, Call::Possess { player, unit }).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
    let st = st.clone();
    ctx.defer(
        CALL_TICKS,
        Box::new(move |_ctx: &mut GameCtx<'_>| {
            let out = ticket.outcome()?;
            Some(out.map(|_| {
                let held = Held { index, player, unit, own, actor };
                let answer = serde_json::to_value(possessed(&held)).expect("serialises");
                lock(&st).possessed = Some(held);
                answer
            }))
        }),
    );
    Ok(Value::Null)
}

fn release(sim: &SimHandle, st: &Shared, v: Value, ctx: &mut GameCtx<'_>) -> Result<Value, RpcError> {
    let p: ReleaseParams = params(v)?;
    sim.writable_session(ctx)?;
    let index = player_index(p.player.as_deref())?;
    let Some(held) = lock(st).possessed.clone().filter(|h| h.index == index) else {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            format!("player.{index} possesses nothing (unit.possess first)"),
        ));
    };
    let q = queue(sim)?;
    if ctx.read_guest(|m| body_of(m, held.own))?.is_none() {
        // The own unit died while it stood unowned: nothing to give back.
        lock(st).possessed = None;
        return Err(RpcError::new(
            code::GONE,
            "the player's own unit is gone: the player keeps the possessed unit",
        ));
    }
    let ticket = calls::submit(&q, Call::Possess { player: held.player, unit: held.own })
        .map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
    let st = st.clone();
    ctx.defer(
        CALL_TICKS,
        Box::new(move |_ctx: &mut GameCtx<'_>| {
            let out = ticket.outcome()?;
            Some(out.map(|_| {
                lock(&st).possessed = None;
                json!({
                    "player": format!("player.{}", held.index),
                    "unit": hex(held.own),
                    "released": hex(held.unit),
                })
            }))
        }),
    );
    Ok(Value::Null)
}

fn capture_start(st: &Shared, v: Value, ctx: &mut GameCtx<'_>) -> Result<Value, RpcError> {
    let p: CaptureStartParams = params(v)?;
    let index = player_index(p.player.as_deref())?;
    let mut s = lock(st);
    if s.capture.as_ref().is_some_and(|r| r.stopped.is_none()) {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "a capture is running: unit.capture.stop first",
        ));
    }
    let possessed = s.possessed.as_ref().filter(|h| h.index == index).map(|h| h.unit);
    let unit = ctx.with_guest(|m| match (&p.name, &p.unit, possessed) {
        (None, None, Some(u)) => Ok(u),
        (None, None, None) => state::unit_handle(m, index),
        (name, unit, _) => resolve(m, name.as_deref(), unit.as_deref()).map(|(h, _)| h),
    })?;
    let first_tick = ctx.at.tick.map_or(0, |t| t + 1);
    s.capture = Some(Running { unit, first_tick, samples: Vec::new(), stopped: None });
    Ok(json!({ "unit": hex(unit), "first_tick": first_tick }))
}

fn capture_stop(st: &Shared) -> Result<Value, RpcError> {
    let Some(run) = lock(st).capture.take() else {
        return Err(RpcError::new(code::INVALID_REQUEST, "no capture (unit.capture.start first)"));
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
