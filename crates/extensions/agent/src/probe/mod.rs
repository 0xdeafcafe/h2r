//! Tick-boundary measurements with scoped capture of transient engine events.
pub(crate) mod animation;
mod hooks;
pub(crate) mod spawns;
mod weapon;
use crate::{
    Access, Agent,
    sim::{SimHandle, calls, state},
};
use agent_proto::{
    Boundary, RpcError, code, method,
    probe::{self, Animation, Hit, Move, Weapon},
};
use guest_layout::{DatumHandle, GuestMemory, MemFault, view::objects};
use live_telemetry::layout as l;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

fn lock<T>(v: &Mutex<T>) -> MutexGuard<'_, T> {
    v.lock().unwrap_or_else(|e| e.into_inner())
}
fn invalid(s: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, s)
}
fn unavailable(s: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, s)
}
fn fault(e: MemFault) -> RpcError {
    unavailable(format!("probe read fault at {:#x}", e.addr))
}
fn params<T: serde::de::DeserializeOwned>(p: Value) -> Result<T, RpcError> {
    serde_json::from_value(p).map_err(|e| invalid(e.to_string()))
}

#[derive(Default)]
struct Capture {
    weapon: Option<u32>,
    shots: Vec<Value>,
    impacts: Vec<Value>,
    damage: Vec<Value>,
    error: Option<String>,
}

#[derive(Clone, Default)]
pub struct Probes {
    active: Arc<Mutex<Weak<Mutex<Capture>>>>,
    round: Arc<Mutex<hooks::Round>>,
}

fn datum(s: &str) -> Result<u32, RpcError> {
    if s.len() != 8 {
        return Err(invalid("expected an eight-digit object datum"));
    }
    u32::from_str_radix(s, 16).map_err(|e| invalid(e.to_string()))
}

fn weapon_state(m: &dyn GuestMemory, object: u32) -> Result<Value, RpcError> {
    let Some((objects::WEAPON, w)) = objects::get(m, DatumHandle(object)).map_err(fault)? else {
        return Err(unavailable("the measured weapon no longer exists"));
    };
    let heat = m.f32(w.addr + 0x180).map_err(fault)?;
    if !heat.is_finite() {
        return Err(unavailable("non-finite weapon heat"));
    }
    Ok(
        json!({"loaded": m.u16(w.addr + l::WEAPON_MAGAZINE_LOADED).map_err(fault)? as i16,
        "reserve": m.u16(w.addr + l::WEAPON_MAGAZINE_RESERVE).map_err(fault)? as i16,
        "magazine_state": m.u8(w.addr + 0x228).map_err(fault)?, "heat":heat}),
    )
}

/// A `probe.weapon` sample: the weapon's magazine and heat, its trigger and
/// barrel bytes, the holder's handle (`unit`) and grenade slots (`grenades`,
/// when the player has a unit) and `store`, each game store's reading of the weapon (`weapon`)
/// and of the unit (`unit`; absent when no store holds either).
fn weapon_sample(m: &dyn GuestMemory, player: u32, object: u32) -> Result<Value, RpcError> {
    let mut row = weapon_state(m, object)?;
    let Some((_, w)) = objects::get(m, DatumHandle(object)).map_err(fault)? else {
        return Err(unavailable("the measured weapon no longer exists"));
    };
    if let (Value::Object(row), Value::Object(extra)) = (&mut row, weapon::barrel_state(m, w.addr)?) {
        row.extend(extra);
    }
    let unit = state::unit(m, state::player(m, player)?)?;
    let handle = state::unit_handle(m, player).ok();
    if let (Some(unit), Some(handle)) = (unit, handle) {
        row["unit"] = json!(format!("{handle:08x}"));
        row["grenades"] = weapon::grenade_state(m, unit.addr, handle)?;
    }
    let stores = weapon::stores_json(object, handle.unwrap_or(0));
    if stores.as_object().is_some_and(|o| !o.is_empty()) {
        row["store"] = stores;
    }
    Ok(row)
}

/// A biped's movement state at a tick boundary: position, velocity,
/// horizontal speed, the physics mode byte, the airborne flag and counter,
/// the ground support (its normal, `null` while nothing supports it), and
/// `store`: each game store's reading of the object by name
/// ([`store_json`]; absent when no store holds it).
pub(crate) fn move_state(m: &dyn GuestMemory, body: u32, handle: u32) -> Result<Value, RpcError> {
    let position = m.vec3(body + l::BODY_POSITION).map_err(fault)?;
    let velocity = m.vec3(body + l::BODY_VELOCITY).map_err(fault)?;
    let normal = m.vec3(body + l::BIPED_SUPPORT_NORMAL).map_err(fault)?;
    if !position.iter().chain(&velocity).all(|v| v.is_finite()) {
        return Err(unavailable("non-finite biped position or velocity"));
    }
    let flags = m.u16(body + l::BIPED_FLAGS).map_err(fault)?;
    let supported = m.u8(body + l::BIPED_SUPPORT_FLAGS).map_err(fault)? & l::BIPED_SUPPORT_COPIED != 0
        && normal.iter().all(|v| v.is_finite());
    let mut row = json!({
        "position": position,
        "velocity": velocity,
        "speed": (velocity[0] * velocity[0] + velocity[1] * velocity[1]).sqrt(),
        "mode": m.u8(body + l::BIPED_PHYSICS_MODE).map_err(fault)?,
        "airborne": flags & 1 != 0,
        "airborne_ticks": m.u8(body + l::BIPED_AIRBORNE_TICKS).map_err(fault)? as i8,
        "ground_normal": supported.then_some(normal),
    });
    if let Some((tick, model)) = sim_objects::movers::mover(handle) {
        row["moved_by"] = json!(model.word());
        row["moved_tick"] = json!(tick);
    }
    add_pose(m, body, handle, &mut row)?;
    row["control"] = control_json(m, body)?;
    row["animation"] = animation_json(m, body)?;
    row["children"] = children_json(m, body).unwrap_or_else(|e| json!({"unreadable": e.message}));
    row["weapon"] = weapon_json(m, body).unwrap_or_else(|e| json!({"unreadable": e.message}));
    if let Some(slide) = sim_objects::biped::step_host::last_slide(handle) {
        row["slide"] = json!({
            "delta": slide.delta,
            "travelled": slide.travelled,
            "hits": slide.hits.iter().map(|h| hit_json(m, h)).collect::<Vec<_>>(),
            "velocity_in": slide.velocity_in,
            "velocity_out": slide.velocity_out,
        });
    }
    if let Some(store) = store_json(handle) {
        row["store"] = store;
    }
    Ok(row)
}

fn add_pose(m: &dyn GuestMemory, body: u32, handle: u32, row: &mut Value) -> Result<(), RpcError> {
    use sim_objects::{ObjectCore, UnitPart, unit_part::BODY_OFFSET};
    row["handle"] = json!(format!("{handle:08x}"));
    row["definition"] = json!(format!("0x{:08x}", m.u32(body + ObjectCore::DEFINITION.offset).map_err(fault)?));
    row["forward"] = json!(m.vec3(body + ObjectCore::FORWARD.offset).map_err(fault)?);
    row["up"] = json!(m.vec3(body + ObjectCore::UP.offset).map_err(fault)?);
    row["angular"] = json!(m.vec3(body + ObjectCore::ANGULAR_VELOCITY.offset).map_err(fault)?);
    row["health"] = json!(m.f32(body + ObjectCore::HEALTH.offset).map_err(fault)?);
    row["shield"] = json!(m.f32(body + ObjectCore::SHIELD.offset).map_err(fault)?);
    row["crouch"] = json!(m.f32(body + BODY_OFFSET as u32 + UnitPart::CROUCH.offset).map_err(fault)?);
    Ok(())
}

fn move_sample(m: &dyn GuestMemory, body: u32, handle: u32, vehicle: Option<u32>) -> Result<Value, RpcError> {
    let mut row = move_state(m, body, handle)?;
    let parent = m.u32(body + sim_objects::ObjectCore::PARENT.offset).map_err(fault)?;
    let id = vehicle.unwrap_or(parent);
    if id != u32::MAX {
        match objects::get(m, DatumHandle(id)).map_err(fault)? {
            Some((objects::VEHICLE, v)) => {
                let mut sample = json!({
                    "position": m.vec3(v.addr + l::BODY_POSITION).map_err(fault)?,
                    "velocity": m.vec3(v.addr + l::BODY_VELOCITY).map_err(fault)?,
                    "control": control_json(m, v.addr)?,
                    "occupied_by_player": parent == id,
                    "store": store_json(id),
                });
                add_pose(m, v.addr, id, &mut sample)?;
                row["vehicle"] = sample;
            }
            _ if vehicle.is_some() => return Err(unavailable("the measured vehicle is gone")),
            _ => {}
        }
    }
    Ok(row)
}

/// The unit's control input as the movement step reads it, from the unit
/// part of the body at `body`: `throttle` (forward, left, up),
/// `desired_facing`, `desired_aim`, `aim` and the control `flags` word.
fn control_json(m: &dyn GuestMemory, body: u32) -> Result<Value, RpcError> {
    use sim_objects::{UnitPart, unit_part::BODY_OFFSET};
    let part = body + BODY_OFFSET as u32;
    Ok(json!({
        "throttle": m.vec3(part + UnitPart::THROTTLE.offset).map_err(fault)?,
        "desired_facing": m.vec3(part + UnitPart::DESIRED_FACING.offset).map_err(fault)?,
        "desired_aim": m.vec3(part + UnitPart::DESIRED_AIM.offset).map_err(fault)?,
        "aim": m.vec3(part + UnitPart::AIM.offset).map_err(fault)?,
        "flags": m.u32(part + UnitPart::CONTROL_FLAGS.offset).map_err(fault)?,
    }))
}

/// What the unit's animation block plays, the clips a root motion is
/// sampled from: `name_a` and `name_b` (the state names the block plays, as
/// string-id words in hex: compare them with a run under another movement
/// model) and, per channel, its `name`, `clip` (the word at `+4` the sampler
/// takes), `frame`, and whether it is `live` and `plays`. `null` for a body
/// with no animation block.
fn animation_json(m: &dyn GuestMemory, body: u32) -> Result<Value, RpcError> {
    use sim_objects::anim_channels::{NONE, block};
    let manager = m.u16(body + sim_objects::ObjectCore::ANIMATION_MANAGER.offset).map_err(fault)? as i16;
    if manager < 0 {
        return Ok(Value::Null);
    }
    let at = body + manager as u32;
    let channels = block::CHANNELS
        .iter()
        .map(|c| {
            let ch = at + *c as u32;
            let name = m.u32(ch).map_err(fault)?;
            let word6 = m.u16(ch + 6).map_err(fault)?;
            let flags_a = m.u8(ch + 0x11).map_err(fault)?;
            let live = m.u8(ch + 0x12).map_err(fault)? & 1 != 0;
            let clip_graph = m.u16(ch + 4).map_err(fault)?;
            let clip_index = word6;
            Ok(json!({
                "name": format!("{name:08x}"),
                "name_id": string_id_json(name),
                "clip": format!("{:08x}", m.u32(ch + 4).map_err(fault)?),
                "clip_name": own_clip_name(m, body + manager as u32, clip_graph, clip_index)?,
                "frame": m.f32(ch + 0x1c).map_err(fault)?,
                "live": live,
                "plays": name != NONE && word6 != 0xffff && live && flags_a & 9 == 0,
            }))
        })
        .collect::<Result<Vec<_>, RpcError>>()?;
    let name_a = m.u32(at + block::NAME_A as u32).map_err(fault)?;
    Ok(json!({
        "mode_id": string_id_json(name_a),
        "name_a": format!("{name_a:08x}"),
        "name_b": format!("{:08x}", m.u32(at + block::NAME_B as u32).map_err(fault)?),
        "channels": channels,
    }))
}

/// A string id as its parts: `length` (the top byte) and `index` (the low
/// 24 bits) and the raw `word`. The text is the loaded map's string table
/// at `index` (the agent has no handle on that table; `length` checks it).
fn string_id_json(id: u32) -> Value {
    json!({"word": format!("{id:08x}"), "length": id >> 24, "index": id & 0x00ff_ffff})
}

/// The name (a string id) of the animation `index` in the manager's own
/// graph, for a channel whose graph word is `0xffff` (the graph's own
/// clip); `null` for an inherited clip, an empty channel or an index
/// outside the graph's animation block.
fn own_clip_name(m: &dyn GuestMemory, manager: u32, graph_word: u16, index: u16) -> Result<Value, RpcError> {
    use guest_layout::{DatumHandle, tags::GroupTag, view::Tags};
    const ANIMATIONS: u32 = 0x2c;
    const ANIMATION_SIZE: u32 = 0x6c;
    if graph_word != u16::MAX || index == u16::MAX {
        return Ok(Value::Null);
    }
    let graph = m.u32(manager + live_telemetry::layout::MANAGER_GRAPH).map_err(fault)?;
    let Some(root) = Tags.get(m, DatumHandle(graph), GroupTag::from_chars(*b"jmad")).map_err(fault)? else {
        return Ok(Value::Null);
    };
    let count = m.i32(root + ANIMATIONS).map_err(fault)?;
    let first = m.u32(root + ANIMATIONS + 4).map_err(fault)?;
    if index as i32 >= count || first == 0 {
        return Ok(Value::Null);
    }
    let id = m.u32(first + index as u32 * ANIMATION_SIZE).map_err(fault)?;
    Ok(string_id_json(id))
}

/// A slide hit as JSON: `normal`, `fraction` and, while a `probe.move`
/// capture runs,
/// `source`: `"structure"`, or the object's `handle`, `type` and
/// `definition` (the tag datum), or `null` when it could not be told.
fn hit_json(m: &dyn GuestMemory, h: &sim_objects::biped::step_host::SlideHit) -> Value {
    use guest_layout::{DatumHandle, view::objects};
    use sim_objects::biped::step_host::HitSource;
    let source = match h.source {
        None => Value::Null,
        Some(HitSource::Structure) => json!("structure"),
        Some(HitSource::Object(handle)) => {
            let found = objects::get(m, DatumHandle(handle)).ok().flatten();
            let definition = found.and_then(|(_, b)| m.u32(b.addr + sim_objects::ObjectCore::DEFINITION.offset).ok());
            json!({
                "object": format!("{handle:08x}"),
                "type": found.map(|(k, _)| k),
                "definition": definition.map(|d| format!("{d:08x}")),
            })
        }
    };
    json!({"normal": h.normal, "fraction": h.fraction, "source": source})
}

/// The objects attached to the biped (its children, in the order the object
/// tree lists them): `handle`, object `type` and `collides`, the body state's
/// bit 22, which the step's collision queries (flags `0x84000d`) take an
/// object by. The queries ignore the biped and its first child only, so a
/// second child that collides is a surface the pill meets.
fn children_json(m: &dyn GuestMemory, body: u32) -> Result<Value, RpcError> {
    use guest_layout::{DatumHandle, view::objects};
    use sim_objects::ObjectCore;
    let mut rows = Vec::new();
    let mut handle = m.u32(body + ObjectCore::FIRST_CHILD.offset).map_err(fault)?;
    while handle != u32::MAX && rows.len() < 16 {
        let Some((kind, child)) = objects::get(m, DatumHandle(handle)).map_err(fault)? else { break };
        let state = m.u32(child.addr + 4).map_err(fault)?;
        rows.push(json!({"handle": format!("{handle:08x}"), "type": kind, "collides": state & (1 << 22) != 0}));
        handle = m.u32(child.addr + ObjectCore::NEXT_SIBLING.offset).map_err(fault)?;
    }
    Ok(Value::Array(rows))
}

/// The held weapon's `weapon_class` (`+0x288`) and `weapon_name` (`+0x28c`)
/// string ids from its definition tag, the class and type the animation
/// lookup takes; `null` when no weapon is held.
fn weapon_json(m: &dyn GuestMemory, body: u32) -> Result<Value, RpcError> {
    use guest_layout::{DatumHandle, view::{Tags, objects}};
    use sim_objects::{ObjectCore, UnitPart, unit_part::BODY_OFFSET};
    let part = body + BODY_OFFSET as u32;
    let slot = m.u8(part + UnitPart::WEAPON_INDEX.offset).map_err(fault)? as i8;
    if !(0..4).contains(&slot) {
        return Ok(Value::Null);
    }
    let held = m.u32(part + UnitPart::WEAPONS.offset + 4 * slot as u32).map_err(fault)?;
    let Some((_, weapon)) = objects::get(m, DatumHandle(held)).map_err(fault)? else {
        return Ok(Value::Null);
    };
    let def = m.u32(weapon.addr + ObjectCore::DEFINITION.offset).map_err(fault)?;
    let Some(entry) = Tags.entry(m, DatumHandle(def)).map_err(fault)? else {
        return Ok(Value::Null);
    };
    let at = entry.address(m).map_err(fault)?;
    Ok(json!({
        "definition": format!("{def:08x}"),
        "class": string_id_json(m.u32(at + 0x288).map_err(fault)?),
        "type": string_id_json(m.u32(at + 0x28c).map_err(fault)?),
    }))
}

/// A field of a game store's report as JSON.
fn field_json(f: &sim_objects::steps::Field) -> Value {
    use sim_objects::steps::Field;
    match f {
        Field::Bool(b) => json!(b),
        Field::Int(i) => json!(i),
        Field::Float(x) => json!(x),
        Field::Text(t) => json!(t),
    }
}

/// A report's fields as a JSON object, in order.
fn fields_json(fields: &[(&'static str, sim_objects::steps::Field)]) -> Value {
    Value::Object(fields.iter().map(|(k, v)| ((*k).to_owned(), field_json(v))).collect())
}

/// Every game store's reading of the object `handle`, an object keyed by
/// the report's name (`{"h3": {"mode": "ground", ...}}`); `None` when no
/// store holds state for it (an object under Halo 2's update). Read
/// through the engine's report seam, so no game is named here.
pub(crate) fn store_json(handle: u32) -> Option<Value> {
    let reports = sim_objects::steps::store_reports(handle);
    if reports.is_empty() {
        return None;
    }
    Some(Value::Object(reports.iter().map(|(name, fields)| ((*name).to_owned(), fields_json(fields))).collect()))
}

/// `probe.move`'s `model` and `gaps`: the match's physics and the
/// named gaps hit so far, the definitions that lack the model's data
/// (`definition`) and the steps' `Unported` answers (`unported`).
fn model_json() -> Value {
    use sim_objects::{movement, steps};
    json!({
        "model": movement::physics().to_string(),
        "gaps": {
            "definition": movement::gaps().iter().map(|g| json!({
                "model": g.model.to_string(),
                "kind": g.kind.word(),
                "definition": format!("{:08x}", g.definition),
            })).collect::<Vec<_>>(),
            "unported": steps::unported().iter().map(|g| json!({
                "model": g.model.to_string(),
                "kind": g.kind,
                "reason": g.reason,
            })).collect::<Vec<_>>(),
        },
    })
}

/// `probe.move`'s result: the model and gaps (read at the end), `initial`
/// and one row per tick.
fn move_result(initial: Value, rows: Vec<Value>) -> Value {
    let mut out = model_json();
    out["initial"] = initial;
    out["ticks"] = Value::Array(rows);
    out
}

/// A `probe.move` script: each step a whole positive tick count, valid
/// pad values, the total within the capture.
fn check_move_steps(steps: &[agent_proto::PadStep], ticks: u64) -> Result<(), RpcError> {
    if steps.is_empty() {
        return Err(invalid("steps must fit the capture"));
    }
    let mut duration = 0;
    for step in steps {
        step.check().map_err(invalid)?;
        if step.ms.is_some() || step.reads.is_some() {
            return Err(invalid("use tick durations"));
        }
        duration += step
            .ticks
            .filter(|n| (1..=ticks).contains(n))
            .ok_or_else(|| invalid("each step needs a positive tick duration within the capture"))?;
    }
    if duration > ticks {
        return Err(invalid("steps must fit the capture"));
    }
    Ok(())
}

pub(crate) fn line(
    m: &dyn GuestMemory,
    target: u32,
    node: Option<u16>,
    from: [f32; 3],
    to: [f32; 3],
) -> Result<Option<([f32; 3], [f32; 3], objects::Body)>, MemFault> {
    let Some((objects::BIPED | objects::VEHICLE, body)) = objects::get(m, DatumHandle(target))?
    else {
        return Ok(None);
    };
    let (from, to) = if let Some(node) = node {
        let size = m.u16(body.addr + 0x114)? as u32;
        let offset = m.u16(body.addr + 0x116)? as i16;
        if offset < 0 || (u32::from(node) + 1) * 0x34 > size {
            return Ok(None);
        }
        let matrix = body.addr + offset as u32 + u32::from(node) * 0x34;
        let origin = m.vec3(matrix + 0x28)?;
        let axes = [
            m.vec3(matrix + 4)?,
            m.vec3(matrix + 0x10)?,
            m.vec3(matrix + 0x1c)?,
        ];
        let scale = m.f32(matrix)?;
        let world = |p: [f32; 3]| -> [f32; 3] {
            std::array::from_fn(|i| {
                origin[i] + scale * (p[0] * axes[0][i] + p[1] * axes[1][i] + p[2] * axes[2][i])
            })
        };
        (world(from), world(to))
    } else {
        (from, to)
    };
    let delta: [f32; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let len = delta.iter().map(|v| v * v).sum::<f32>().sqrt();
    Ok((len.is_finite() && len > 0.).then(|| (from, delta.map(|v| v / len), body)))
}

impl Probes {
    fn begin(&self, ticks: u64, weapon: Option<u32>) -> Result<Arc<Mutex<Capture>>, RpcError> {
        if !(1..=290).contains(&ticks) {
            return Err(invalid("ticks must be 1..290"));
        }
        let mut active = lock(&self.active);
        if active.upgrade().is_some() {
            return Err(unavailable("another probe is capturing"));
        }
        let capture = Arc::new(Mutex::new(Capture {
            weapon,
            ..Default::default()
        }));
        *active = Arc::downgrade(&capture);
        Ok(capture)
    }

    pub fn install(&self, agent: &Agent, sim: &SimHandle) {
        let (probes, session) = (self.clone(), sim.clone());
        agent.add_game_method(probe::method::WEAPON, Access::Act, move |p, ctx| {
            session.writable_session(ctx)?;
            let p: Weapon = params(p)?;
            let weapon = datum(&p.object)?;
            let capture = probes.begin(p.ticks, Some(weapon))?;
            let trace = weapon::TraceGuard::begin();
            let (initial, port) = ctx.with_guest(|m| {
                if state::held_object(m, p.player).as_deref() != Some(&p.object) {
                    return Err(unavailable(
                        "the player is not holding the specified weapon",
                    ));
                }
                let player = state::player(m, p.player)?;
                let port = m.i32(player.addr + l::PLAYER_CONTROLLER).map_err(fault)?;
                if !(0..4).contains(&port) {
                    return Err(invalid("weapon probe needs a local controller"));
                }
                Ok((weapon_sample(m, p.player, weapon)?, port))
            })?;
            let mut duration = 0;
            for step in &p.steps {
                step.check().map_err(invalid)?;
                let n = step
                    .ticks
                    .filter(|n| (1..=p.ticks).contains(n))
                    .ok_or_else(|| {
                        invalid("each step needs a positive tick duration within the capture")
                    })?;
                if step.ms.is_some() || step.reads.is_some() {
                    return Err(invalid("use tick durations"));
                }
                duration += n;
            }
            if duration > p.ticks || p.steps.is_empty() {
                return Err(invalid("steps must fit the capture"));
            }
            let start = ctx
                .at
                .tick
                .ok_or_else(|| unavailable("missing engine tick"))?;
            ctx.host(method::INPUT_PAD, json!({"player":port, "steps":p.steps}))
                .ok_or_else(|| unavailable("no input tap"))??;
            let mut rows = Vec::new();
            ctx.defer(
                p.ticks + 2,
                Box::new(move |ctx| {
                    if ctx.at.boundary != Boundary::Tick {
                        return None;
                    }
                    let _hold = &trace;
                    let sample = (|| {
                        let tick = ctx
                            .at
                            .tick
                            .ok_or_else(|| unavailable("missing engine tick"))?;
                        if tick != start + rows.len() as u64 + 1 {
                            return Err(unavailable("non-contiguous engine ticks"));
                        }
                        let mut row = ctx.with_guest(|m| {
                            if state::held_object(m, p.player).as_deref() != Some(&p.object) {
                                return Err(unavailable("weapon changed during capture"));
                            }
                            weapon_sample(m, p.player, weapon)
                        })?;
                        let mut c = lock(&capture);
                        if let Some(e) = c.error.take() {
                            return Err(unavailable(e));
                        }
                        row["tick"] = json!(tick);
                        row["shots"] = json!(std::mem::take(&mut c.shots));
                        let unit = row["unit"].as_str().and_then(|u| u32::from_str_radix(u, 16).ok());
                        row["commands"] = weapon::commands_json(sim_objects::steps::trace_take(), weapon, unit);
                        rows.push(row);
                        Ok(())
                    })();
                    if let Err(e) = sample {
                        return Some(Err(e));
                    }
                    (rows.len() as u64 == p.ticks)
                        .then(|| Ok(weapon::result(initial.clone(), std::mem::take(&mut rows))))
                }),
            );
            Ok(Value::Null)
        });

        let (probes, session) = (self.clone(), sim.clone());
        agent.add_game_method(probe::method::MOVE, Access::Act, move |p, ctx| {
            session.writable_session(ctx)?;
            let p: Move = params(p)?;
            check_move_steps(&p.steps, p.ticks)?;
            let vehicle = p.vehicle.as_deref().map(datum).transpose()?;
            if vehicle == Some(u32::MAX) { return Err(invalid("vehicle cannot be the null handle")); }
            let capture = probes.begin(p.ticks, None)?;
            // The step names each slide hit's source for these ticks only.
            let classify = sim_objects::biped::step_host::Classifying::start();
            let (initial, port) = ctx.with_guest(|m| {
                let player = state::player(m, p.player)?;
                let port = m.i32(player.addr + l::PLAYER_CONTROLLER).map_err(fault)?;
                if !(0..4).contains(&port) {
                    return Err(invalid("move probe needs a local controller"));
                }
                let body = state::unit(m, player)?
                    .ok_or_else(|| unavailable("the player has no unit now"))?;
                let handle = state::unit_handle(m, p.player)?;
                Ok((move_sample(m, body.addr, handle, vehicle)?, port))
            })?;
            let start = ctx
                .at
                .tick
                .ok_or_else(|| unavailable("missing engine tick"))?;
            ctx.host(method::INPUT_PAD, json!({"player":port, "steps":p.steps}))
                .ok_or_else(|| unavailable("no input tap"))??;
            let mut rows = Vec::new();
            ctx.defer(
                p.ticks + 2,
                Box::new(move |ctx| {
                    if ctx.at.boundary != Boundary::Tick {
                        return None;
                    }
                    let _hold = (&capture, &classify);
                    let sample = (|| {
                        let tick = ctx
                            .at
                            .tick
                            .ok_or_else(|| unavailable("missing engine tick"))?;
                        if tick != start + rows.len() as u64 + 1 {
                            return Err(unavailable("non-contiguous engine ticks"));
                        }
                        let mut row = ctx.with_guest(|m| {
                            let player = state::player(m, p.player)?;
                            let body = state::unit(m, player)?
                                .ok_or_else(|| unavailable("the biped is gone during capture"))?;
                            let handle = state::unit_handle(m, p.player)?;
                            move_sample(m, body.addr, handle, vehicle)
                        })?;
                        row["tick"] = json!(tick);
                        rows.push(row);
                        Ok(())
                    })();
                    if let Err(e) = sample {
                        return Some(Err(e));
                    }
                    (rows.len() as u64 == p.ticks)
                        .then(|| Ok(move_result(initial.clone(), std::mem::take(&mut rows))))
                }),
            );
            Ok(Value::Null)
        });

        let session = sim.clone();
        agent.add_game_method(probe::method::ANIMATION, Access::Act, move |p, ctx| {
            session.writable_session(ctx)?;
            let p: Animation = params(p)?;
            let queue = session.probe_queue()?;
            let [mode, class, kind, action] = &p.path;
            let path = [
                session.string_id(mode)?,
                session.string_id(class)?,
                session.string_id(kind)?,
                session.string_id(action)?,
            ];
            let ticket = calls::submit(
                &queue,
                calls::Call::Animation {
                    unit: datum(&p.unit)?,
                    path,
                    overlay: p.overlay,
                },
            )
            .map_err(unavailable)?;
            let session = session.clone();
            ctx.defer(
                30,
                Box::new(move |_| {
                    let out = ticket.outcome()?;
                    Some(out.and_then(|mut v| {
                        let graph = v["graph"]
                            .as_u64()
                            .ok_or_else(|| unavailable("missing graph"))?
                            as u32;
                        v["graph_name"] =
                            json!(session.probe_tag(&format!("0x{graph:08x}"), "jmad")?.name);
                        v["clip"] = json!(
                            session.string(
                                v["animation"]
                                    .as_u64()
                                    .ok_or_else(|| unavailable("missing animation"))?
                                    as u32
                            )?
                        );
                        v["request"] = json!(p.path);
                        let mut names = Vec::new();
                        for id in v["selected"]
                            .as_array()
                            .ok_or_else(|| unavailable("missing selected path"))?
                        {
                            let id = id
                                .as_u64()
                                .ok_or_else(|| unavailable("invalid selected path"))?
                                as u32;
                            names.push(if id == u32::MAX {
                                None
                            } else {
                                Some(session.string(id)?)
                            });
                        }
                        v["selected_names"] = json!(names);
                        Ok(v)
                    }))
                }),
            );
            Ok(Value::Null)
        });

        let (probes, session) = (self.clone(), sim.clone());
        agent.add_game_method(probe::method::HIT, Access::Act, move |p, ctx| {
            session.writable_session(ctx)?;
            let p: Hit = params(p)?;
            let target = datum(&p.target)?;
            let dir: [f32; 3] = std::array::from_fn(|i| p.to[i] - p.from[i]);
            let len = dir.iter().map(|n| n * n).sum::<f32>().sqrt();
            if !len.is_finite()
                || !(0.0001..1e6).contains(&len)
                || !p.from.iter().chain(&p.to).all(|v| v.abs() < 1e6)
            {
                return Err(invalid("expected two distinct finite world coordinates"));
            }
            ctx.with_guest(
                |m| match objects::get(m, DatumHandle(target)).map_err(fault)? {
                    Some((objects::BIPED | objects::VEHICLE, _)) => Ok(()),
                    _ => Err(unavailable("target unit is gone")),
                },
            )?;
            let tag = session.probe_tag(&p.projectile, "proj")?;
            if tag.group != "proj" {
                return Err(invalid("expected a projectile"));
            }
            if p.shield.is_some_and(|s| !(0.0..=1.0).contains(&s)) {
                return Err(invalid("shield must be 0..1"));
            }
            let queue = session.probe_queue()?;
            let capture = probes.begin(p.ticks, None)?;
            let ticket = calls::submit(
                &queue,
                calls::Call::Projectile {
                    tag: tag.datum,
                    target,
                    node: p.node,
                    from: p.from,
                    to: p.to,
                    shield: p.shield,
                },
            )
            .map_err(unavailable)?;
            let mut projectile = None;
            let mut elapsed = 0;
            ctx.defer(
                p.ticks + 2,
                Box::new(move |ctx| {
                    if ctx.at.boundary != Boundary::Tick {
                        return None;
                    }
                    if projectile.is_none() {
                        let result = ticket.outcome()?;
                        match result.and_then(|v| datum(v["object"].as_str().unwrap_or("")))
                        {
                            Ok(id) => projectile = Some(id),
                            Err(e) => return Some(Err(e)),
                        }
                    }
                    elapsed += 1;
                    let mut c = lock(&capture);
                    if let Some(e) = c.error.take() {
                        return Some(Err(unavailable(e)));
                    }
                    if let Some(hit) = c
                        .impacts
                        .iter()
                        .find(|v| v["projectile"].as_u64() == projectile.map(u64::from))
                    {
                        let damage: Vec<_> = c
                            .damage
                            .iter()
                            .filter(|v| {
                                v["projectile"] == hit["projectile"]
                                    && v["victim"].as_u64() == Some(target.into())
                            })
                            .collect();
                        return Some(Ok(json!({"hit":hit, "target":target, "damage":damage})));
                    }
                    (elapsed >= p.ticks)
                        .then(|| Err(unavailable("no impact in the requested tick window")))
                }),
            );
            Ok(Value::Null)
        });
        let probes = self.clone();
        agent.add_game_method(probe::method::ROUND, Access::Read, move |p, _| {
            if !p.is_null() && p != json!({}) {
                return Err(invalid("probe.round takes no arguments"));
            }
            Ok(lock(&probes.round).view())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aborted_captures_release_the_slot() {
        let p = Probes::default();
        let active = p.begin(1, Some(42)).unwrap();
        assert!(p.begin(1, None).is_err());
        drop(active);
        assert!(p.begin(290, None).is_ok());
        assert!(p.begin(291, None).is_err());
    }
    fn body(kind: u8) -> (guest_layout::testing::FakeGuest, u32, u32) {
        use guest_layout::view::fake;
        let mut m = guest_layout::testing::FakeGuest::new();
        m.put_u32(guest_layout::points::OBJECTS.base, 0x2000);
        let table = fake::datums::<objects::Header>(&mut m, 0x2000, 4);
        let (id, h) = fake::push(&mut m, &table);
        h.set_kind(&mut m, kind).unwrap();
        h.set_body(&mut m, 0x4000).unwrap();
        m.map(0x4000, 0x400);
        (m, id.raw(), 0x4000)
    }

    #[test]
    fn weapon_samples_use_the_salted_weapon_instance() {
        let (mut m, id, at) = body(objects::WEAPON);
        m.put_f32(at + 0x180, 0.375)
            .put_u16(at + l::WEAPON_MAGAZINE_LOADED, 5)
            .put_u16(at + l::WEAPON_MAGAZINE_RESERVE, 32)
            .put_u8(at + 0x228, 2);
        assert_eq!(
            weapon_state(&m, id).unwrap(),
            json!({"heat":0.375,"loaded":5,"reserve":32,"magazine_state":2})
        );
        assert!(weapon_state(&m, id ^ 0x10000).is_err());
    }

    #[test]
    fn posed_ray_uses_node_scale_axes_and_translation() {
        let (mut m, id, at) = body(objects::BIPED);
        m.put_u16(at + 0x114, 0x34)
            .put_u16(at + 0x116, 0x200)
            .put_f32(at + 0x200, 2.)
            .put_f32(at + 0x208, 1.)
            .put_f32(at + 0x228, 5.)
            .put_f32(at + 0x22c, 7.);
        let (origin, dir, _) = line(&m, id, Some(0), [1., 0., 0.], [2., 0., 0.])
            .unwrap()
            .unwrap();
        assert_eq!(origin, [5., 9., 0.]);
        assert_eq!(dir, [0., 1., 0.]);
        assert!(line(&m, id, Some(1), [1.; 3], [2.; 3]).unwrap().is_none());
    }

    fn pad(left: [f32; 2], ticks: Option<u64>) -> agent_proto::PadStep {
        agent_proto::PadStep { left, ticks, ..Default::default() }
    }

    #[test]
    fn move_state_reports_the_biped_fields() {
        let mut m = guest_layout::testing::FakeGuest::new();
        m.map(0x4000, 0x600);
        let at = 0x4000;
        m.put_f32(at + l::BODY_POSITION, 1.)
            .put_f32(at + l::BODY_POSITION + 4, 2.)
            .put_f32(at + l::BODY_POSITION + 8, 3.)
            .put_f32(at + l::BODY_VELOCITY, 3.)
            .put_f32(at + l::BODY_VELOCITY + 4, 4.)
            .put_f32(at + l::BODY_VELOCITY + 8, -1.)
            .put_u8(at + l::BIPED_PHYSICS_MODE, 1)
            .put_u16(at + l::BIPED_FLAGS, 0)
            .put_f32(at + l::BIPED_SUPPORT_NORMAL + 8, 1.)
            .put_u8(at + l::BIPED_SUPPORT_FLAGS, l::BIPED_SUPPORT_COPIED);
        let v = move_state(&m, at, 0x0a0b_0001).unwrap();
        assert_eq!(v["position"], json!([1., 2., 3.]));
        assert_eq!(v["velocity"], json!([3., 4., -1.]));
        assert_eq!(v["speed"], json!(5.));
        assert_eq!(v["handle"], "0a0b0001");
        assert_eq!(v["forward"], json!([0.0, 0.0, 0.0]));
        assert_eq!(v["mode"], json!(1));
        assert_eq!(v["airborne"], json!(false));
        assert_eq!(v["ground_normal"], json!([0., 0., 1.]));
    }

    #[test]
    fn move_state_carries_the_units_control_input_as_the_step_reads_it() {
        use sim_objects::{UnitPart, unit_part::BODY_OFFSET};
        let mut m = guest_layout::testing::FakeGuest::new();
        m.map(0x4000, 0x600);
        let at = 0x4000;
        let part = at + BODY_OFFSET as u32;
        m.put_f32(part + UnitPart::THROTTLE.offset, 1.)
            .put_f32(part + UnitPart::THROTTLE.offset + 4, -0.5)
            .put_f32(part + UnitPart::DESIRED_FACING.offset + 4, 1.)
            .put_f32(part + UnitPart::DESIRED_AIM.offset, 0.5)
            .put_f32(part + UnitPart::AIM.offset + 8, 0.25)
            .put_u32(part + UnitPart::CONTROL_FLAGS.offset, 0x10);
        let v = move_state(&m, at, 0xdead_0001).unwrap();
        assert_eq!(v["control"]["throttle"], json!([1., -0.5, 0.]));
        assert_eq!(v["control"]["desired_facing"], json!([0., 1., 0.]));
        assert_eq!(v["control"]["desired_aim"], json!([0.5, 0., 0.]));
        assert_eq!(v["control"]["aim"], json!([0., 0., 0.25]));
        assert_eq!(v["control"]["flags"], json!(0x10));
    }

    #[test]
    fn move_state_names_the_clips_the_animation_block_plays() {
        let mut m = guest_layout::testing::FakeGuest::new();
        m.map(0x4000, 0x600);
        let at = 0x4000;
        m.put_u16(at + sim_objects::ObjectCore::ANIMATION_MANAGER.offset, 0x300);
        let block = at + 0x300;
        m.put_u32(block, 0x1111)
            .put_u32(block + 4, 0x0003_0002)
            .put_u8(block + 0x12, 1)
            .put_f32(block + 0x1c, 15.)
            .put_u32(block + 0x20, u32::MAX)
            .put_u32(block + 0x70, 0xaaaa)
            .put_u32(block + 0x7c, 0xbbbb);
        let v = move_state(&m, at, 0xdead_0001).unwrap();
        let a = &v["animation"];
        assert_eq!((a["name_a"].as_str(), a["name_b"].as_str()), (Some("0000aaaa"), Some("0000bbbb")));
        assert_eq!(a["channels"][0]["clip"], json!("00030002"));
        assert_eq!(a["channels"][0]["frame"], json!(15.));
        assert_eq!(a["channels"][0]["plays"], json!(true));
        assert_eq!(a["channels"][1]["plays"], json!(false));
    }

    #[test]
    fn a_string_id_is_reported_as_its_length_and_index() {
        let v = string_id_json(0x0a00_0014);
        assert_eq!((&v["word"], &v["length"], &v["index"]), (&json!("0a000014"), &json!(10), &json!(20)));
    }

    #[test]
    fn move_state_airborne_has_no_ground_and_counts_ticks() {
        let mut m = guest_layout::testing::FakeGuest::new();
        m.map(0x4000, 0x600);
        let at = 0x4000;
        m.put_u8(at + l::BIPED_PHYSICS_MODE, 2)
            .put_u16(at + l::BIPED_FLAGS, 1)
            .put_u8(at + l::BIPED_AIRBORNE_TICKS, 7)
            .put_u8(at + l::BIPED_SUPPORT_FLAGS, 0);
        let v = move_state(&m, at, 0x0a0b_0001).unwrap();
        assert_eq!(v["airborne"], json!(true));
        assert_eq!(v["airborne_ticks"], json!(7));
        assert_eq!(v["mode"], json!(2));
        assert!(v["ground_normal"].is_null());
    }

    #[test]
    fn move_state_rejects_non_finite_and_unmapped() {
        let mut m = guest_layout::testing::FakeGuest::new();
        m.map(0x4000, 0x600);
        m.put_f32(0x4000 + l::BODY_VELOCITY, f32::NAN);
        assert!(move_state(&m, 0x4000, 0x0a0b_0001).is_err());
        assert!(move_state(&m, 0x9000, 0x0a0b_0001).is_err());
    }

    #[test]
    fn move_state_has_no_store_key_for_an_object_no_store_holds() {
        let mut m = guest_layout::testing::FakeGuest::new();
        m.map(0x4000, 0x600);
        // A handle no registered report answers for.
        let v = move_state(&m, 0x4000, 0xdead_0001).unwrap();
        assert!(v.get("store").is_none());
    }

    #[test]
    fn store_fields_become_a_json_object() {
        use sim_objects::steps::Field;
        let v = fields_json(&[
            ("mode", Field::Text("airborne")),
            ("landing", Field::Bool(true)),
            ("since_jump", Field::Int(12)),
            ("scale", Field::Float(0.5)),
        ]);
        assert_eq!(v, json!({"mode":"airborne","landing":true,"since_jump":12,"scale":0.5}));
    }

    #[test]
    fn move_result_carries_the_model_the_gaps_and_the_rows() {
        let r = move_result(json!({"mode": 1}), vec![json!({"tick": 5})]);
        assert_eq!(r["initial"], json!({"mode": 1}));
        assert_eq!(r["ticks"], json!([{"tick": 5}]));
        assert!(r["model"].is_string());
        assert!(r["gaps"]["definition"].is_array());
        assert!(r["gaps"]["unported"].is_array());
    }

    #[test]
    fn move_script_validation() {
        let fwd = [0., 1.];
        assert!(check_move_steps(&[pad(fwd, Some(60)), pad([0.; 2], Some(30))], 90).is_ok());
        assert!(check_move_steps(&[], 90).is_err());
        assert!(check_move_steps(&[pad(fwd, Some(91))], 90).is_err());
        assert!(check_move_steps(&[pad(fwd, Some(50)), pad(fwd, Some(50))], 90).is_err());
        assert!(check_move_steps(&[pad(fwd, None)], 90).is_err());
        assert!(check_move_steps(&[pad(fwd, Some(0))], 90).is_err());
        assert!(check_move_steps(&[pad([2., 0.], Some(5))], 90).is_err());
        let mut ms = pad(fwd, Some(5));
        ms.ms = Some(100);
        assert!(check_move_steps(&[ms], 90).is_err());
        let mut btn = pad(fwd, Some(5));
        btn.buttons = vec!["jump".into()];
        assert!(check_move_steps(&[btn], 90).is_err());
    }
}
