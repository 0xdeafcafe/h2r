//! Read the actor's decisions at the same tick boundary as world.query.

use agent_proto::{Kind, ObjectId, RpcError, code};
use guest_layout::view::{Datums, objects};
use guest_layout::{GuestMemory, MemFault, actor::Actor, global::ACTORS};
use serde_json::{Value, json};

use crate::game_state::ArrayHead;
use crate::peaks::{self, Game, Peaks};
use crate::{Access, Agent};

const ACTIVE_BSP: u32 = 0x004e0348;
const PROP_REFS: u32 = 0x00502418;
const COMMAND_SCRIPTS: u32 = 0x00502408;
// The retail behavior descriptors and their parallel name table. Slots
// 0..=130 have names. The names themselves come from the loaded image.
const BEHAVIOR_NAMES: u32 = 0x0046f0c8;
const NAMED_BEHAVIORS: u16 = 131;

guest_layout::record! {
    // 0x001b368a follows actor +0x338 through this array, then uses
    // the object handle at +0x20 to read the target's object body.
    struct PropRef: 0x3c {
        object @ 0x20: u32,
    }
}

guest_layout::record! {
    // AI scheduler record. The command verbs in sim-script's cs_commands
    // reuse the operands, so decode only the ones owned by the current kind.
    struct Command: 0xd4 {
        kind @ 0x04: u16,
        radius @ 0x08: f32,
        direction @ 0x0c: f32,
        point @ 0x28: u32,
        script @ 0x34: u16,
    }
}

fn active_command(m: &dyn GuestMemory, actor: Actor) -> Result<Value, MemFault> {
    let id = guest_layout::handle::DatumHandle(m.u32(actor.addr + 0x858)?);
    if id.is_none() {
        return Ok(Value::Null);
    }
    let Some(commands) = Datums::<Command>::from_global(m, COMMAND_SCRIPTS)? else {
        return Ok(Value::Null);
    };
    let Some(command) = commands.get(m, id)? else {
        return Ok(Value::Null);
    };
    let kind = command.kind(m)?;
    let mut result = json!({
        "datum": format!("{:08x}", id.raw()),
        "script": command.script(m)?,
        "kind": kind,
        "origin": m.vec3(actor.addr + 0x238)?,
        "facing": m.vec3(actor.addr + 0x290)?,
    });
    match kind {
        1 => {
            result["point"] = json!(command.point(m)?);
            result["radius"] = json!(command.radius(m)?);
        }
        4 => result["direction"] = json!(command.direction(m)?),
        _ => {}
    }
    Ok(result)
}

/// Count live actors without reading their bodies or behavior records.
pub(crate) fn actor_count(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    use guest_layout::datum::layout::ACTIVE_COUNT;
    let Some(pool) = Datums::<Actor>::from_global(m, ACTORS.base)? else {
        return Ok(0);
    };
    Ok(pool.array.header_field(m, ACTIVE_COUNT)?.max(0) as u32)
}

fn sector_count(m: &dyn GuestMemory) -> Result<i32, MemFault> {
    let bsp = m.u32(ACTIVE_BSP)?;
    if bsp == 0 || m.i32(bsp + 0xc4)? != 1 {
        return Ok(0);
    }
    let mesh = m.u32(bsp + 0xc8)?;
    if mesh == 0 { Ok(0) } else { m.i32(mesh) }
}

/// The two bytes `ai_update` (0x001c83c0) gates on: `on` is the script's
/// `ai` switch (globals +0), `initialised` is set once AI is set up for the
/// map (+1). `None` before the globals exist.
fn globals(m: &dyn GuestMemory) -> Result<Option<Value>, MemFault> {
    let g = m.u32(guest_layout::points::AI_GLOBALS.base)?;
    if g == 0 {
        return Ok(None);
    }
    Ok(Some(json!({
        "on": m.u8(g)? != 0,
        "initialised": m.u8(g.wrapping_add(1))? != 0,
    })))
}

fn movement_requested(p: &Value) -> Result<bool, RpcError> {
    if p.is_null() || p.as_object().is_some_and(|o| o.is_empty()) {
        return Ok(false);
    }
    if let Some(o) = p.as_object()
        && o.len() == 1
        && let Some(Value::Bool(v)) = o.get("movement")
    {
        return Ok(*v);
    }
    Err(RpcError::new(code::INVALID_PARAMS, "world.ai accepts only an optional movement boolean"))
}

// 0x1fd406 dispatches the firing state. 0x1fd478 blends weapon patterns
// and 0x1fd77d advances the burst offset. Between bursts the aim vectors
// still contain the last shot, so do not report them as current.
fn firing(m: &dyn GuestMemory, actor: Actor) -> Result<Value, MemFault> {
    let at = actor.addr;
    let state = m.u16(at + 0x6fe)? as i16;
    let phase = match state {
        0 => "idle",
        1 => "delay",
        2 => "burst",
        3 => "pause",
        4 => "direct",
        _ => "unknown",
    };
    let mut result = json!({"state": state, "phase": phase});
    if matches!(state, 1..=3) {
        result["ticks_left"] = json!(m.u16(at + 0x700)? as i16);
        result["pattern_blend"] = json!(m.f32(at + 0x710)?);
    }
    if state == 2 {
        // 0x1fd98d holds the countdown while the friendly-fire check
        // rejects the shot. Aim can keep moving during the hold.
        result["blocked_ticks"] = json!(m.u16(at + 0x706)? as i16);
        // 0x1fddd0 uses the solved direction only when +0x7a8 is set.
        let direction = (m.u8(at + 0x7a8)? != 0)
            .then(|| m.vec3(at + 0x7b0))
            .transpose()?;
        result["burst"] = json!({
            "tracked": m.vec3(at + 0x778)?,
            "offset": m.vec3(at + 0x784)?,
            "step": m.vec3(at + 0x790)?,
            "target": m.vec3(at + 0x79c)?,
            "direction": direction,
            "error_radians": m.f32(at + 0x7bc)?,
        });
    }
    Ok(result)
}

fn snapshot(m: &dyn GuestMemory, movement: bool) -> Result<Vec<Value>, MemFault> {
    let Some(pool) = Datums::<Actor>::from_global(m, ACTORS.base)? else {
        return Ok(Vec::new());
    };
    let props = Datums::<PropRef>::from_global(m, PROP_REFS)?;
    let count = sector_count(m)?;
    let mut actors = Vec::new();
    for (handle, a) in pool.live(m, 256)? {
        let depth = a.behavior_depth(m)?;
        let behavior = if (0..4).contains(&depth) {
            Some(m.u16(a.addr + 0x90 + 0x40 * depth as u32)?)
        } else {
            None
        };
        let behavior = behavior.filter(|&v| v != u16::MAX);
        let behavior_name = if let Some(id) = behavior.filter(|&id| id < NAMED_BEHAVIORS) {
            let name = m.u32(BEHAVIOR_NAMES + 4 * u32::from(id))?;
            if name == 0 {
                None
            } else {
                Some(String::from_utf8_lossy(&m.cstr(name, 96)?).into_owned())
            }
        } else {
            None
        };
        let unit = a.unit(m)?;
        let character = a.character(m)?;
        let squad = a.squad(m)? as i32;
        let cached = a.location_cached(m)? != 0;
        let sector = a.sector(m)?;
        let focus = match (props, a.focus(m)?) {
            (Some(refs), Some(id)) => refs.get(m, id)?.map(|r| r.object(m)).transpose()?,
            _ => None,
        };
        let mut row = json!({
            "datum": format!("{:08x}", handle.raw()),
            "active": a.active(m)? != 0,
            "unit": unit.map(|unit| ObjectId { kind: Kind::Actor, key: unit.raw() }.to_string()),
            "character": character.map(|character| format!("{:08x}", character.raw())),
            "team": a.team(m)?,
            "focus_object": focus.filter(|&v| v != u32::MAX).map(|v| format!("{v:08x}")),
            "squad": (squad >= 0).then_some(squad),
            "behavior": behavior,
            "behavior_name": behavior_name,
            "combat_status": a.combat_status(m)?,
            "location_cached": cached,
            "sector": (cached && (0..count).contains(&sector)).then_some(sector),
        });
        if movement {
            // sim_ai::actors::actor_unit_control (0x1e4390) passes actor +0x810
            // to the unit. The biped's consumed flags can differ.
            row["requested_flags"] = json!(m.u32(a.addr + 0x810)?);
            row["firing"] = firing(m, a)?;
            row["command"] = active_command(m, a)?;
            row["movement"] = match unit {
                Some(id) => match objects::get(m, id)? {
                    Some((objects::BIPED, body)) => crate::probe::move_state(m, body.addr, id.raw())
                        .unwrap_or_else(|e| json!({"unreadable": e.message})),
                    _ => Value::Null,
                },
                None => Value::Null,
            };
        }
        actors.push(row);
    }
    Ok(actors)
}

/// The AI's datum arrays in the store's import order (`sim_ai::guest::at`,
/// docs/engine/sim-ai/ai-port-plan.md, "The store"): our name, the global
/// that holds the header, and the count the store's limits give it
/// (`None` for the recorded animation, which no limit sizes).
fn pool_table(l: &sim_ai::Limits) -> [(&'static str, u32, Option<u32>); 15] {
    use sim_ai::guest::at;
    [
        ("actors", at::ACTORS, Some(l.actors)),
        ("props", at::PROPS, Some(l.props)),
        ("prop_refs", at::PROP_REFS, Some(l.prop_refs)),
        ("tracks", at::TRACKS, Some(l.tracks)),
        ("clumps", at::CLUMPS, Some(l.clumps)),
        ("joints", at::JOINTS, Some(l.joints)),
        ("firing_sets", at::FIRING_SETS, Some(l.firing_sets)),
        ("squads", at::SQUADS, Some(l.squads)),
        ("squad_groups", at::SQUAD_GROUPS, Some(l.squad_groups)),
        ("swarms", at::SWARMS, Some(l.swarms)),
        ("flocks", at::FLOCKS, Some(l.flocks)),
        ("command_scripts", at::COMMAND_SCRIPTS, Some(l.command_scripts)),
        ("cs_records", at::CS_RECORDS, Some(l.cs_records)),
        ("vocalisations", at::VOCALISATIONS, Some(l.vocalisations)),
        ("recorded_animation", at::RECORDED, None),
    ]
}

/// Each AI array's header and its marks: the most live elements and the
/// highest high-water mark this game. A pool whose global is null or whose
/// header fails its check has null figures, never a fault.
pub(crate) fn pools(m: &dyn GuestMemory, peaks: &mut Peaks, game: &Game) -> Vec<Value> {
    let store = sim_ai::Limits::default();
    let retail = pool_table(&sim_ai::Limits::RETAIL);
    let block = crate::game_state::Block::read(m).base;
    pool_table(&store)
        .into_iter()
        .zip(retail)
        .map(|((name, global, store_limit), (_, _, retail_limit))| {
            let header = m.u32(global).ok().filter(|h| *h != 0);
            let head = header.and_then(|h| ArrayHead::read(m, h));
            let in_block = header.zip(block).map(|(h, b)| h.wrapping_sub(b) < crate::game_state::SIZE);
            let mut row = json!({
                "name": name,
                "global": global,
                "header": header,
                "readable": head.is_some(),
                "in_game_state": in_block,
                "store_limit": store_limit,
                "retail_limit": retail_limit,
            });
            if let Some(a) = head {
                row["retail_name"] = json!(a.name);
                row["element_size"] = json!(a.element_size);
                row["capacity"] = json!(a.capacity);
                row["live"] = json!(a.live);
                row["high_water"] = json!(a.high_water);
                row["bytes"] = json!(a.bytes());
                row["peak_live"] = json!(peaks.note(game, "live", name, a.header, a.live.into()));
                row["peak_high_water"] = json!(peaks.note(game, "high_water", name, a.header, a.high_water.into()));
            }
            row
        })
        .collect()
}

/// Notes every pool's marks, for the ticker.
fn note_pools(m: &dyn GuestMemory, peaks: &mut Peaks, game: &Game) {
    for (name, global, _) in pool_table(&sim_ai::Limits::RETAIL) {
        if let Some(a) = m.u32(global).ok().and_then(|h| ArrayHead::read(m, h)) {
            peaks.note(game, "live", name, a.header, a.live.into());
            peaks.note(game, "high_water", name, a.header, a.high_water.into());
        }
    }
}

/// Registers the read-only actor snapshot, and the ticker that keeps the
/// pools' marks.
pub fn install(agent: &Agent) {
    agent.add_game_method("world.ai", Access::Read, |p, ctx| {
        let movement = movement_requested(&p)?;
        let game = Game::of(&ctx.at);
        let (globals, actors, pools) = ctx.with_guest(|m| {
            let m: &dyn GuestMemory = m;
            globals(m)
                .and_then(|g| Ok((g, snapshot(m, movement)?)))
                .map(|(g, a)| (g, a, peaks::with(|p| pools(m, p, &game))))
                .map_err(|e| {
                    RpcError::new(code::UNAVAILABLE, format!("reading AI at {:#x}", e.addr))
                })
        })?;
        Ok(json!({ "at": ctx.at, "globals": globals, "actors": actors, "pools": pools, "path_search": path_search(sim_ai::stats::path_search()), "path_state": path_state(sim_ai::stats::path_state()) }))
    });
    agent.add_ticker("world.ai.pools", |ctx| {
        let game = Game::of(&ctx.at);
        ctx.reader.with_guest(&mut |m| {
            let m: &dyn GuestMemory = m;
            peaks::with(|p| note_pools(m, p, &game));
        });
    });
}

/// The route search's counts since the process started (`sim_ai::stats`): how often a search filled
/// its block or open list at the limits it ran with, and how often it went past retail's 64.
pub(crate) fn path_search(s: sim_ai::stats::PathSearch) -> Value {
    let l = sim_ai::Limits::default();
    json!({
        "searches": s.searches,
        "full_nodes": s.full_nodes,
        "full_open": s.full_open,
        "past_retail_nodes": s.past_retail_nodes,
        "past_retail_open": s.past_retail_open,
        "limits": { "nodes": l.path_nodes, "open": l.path_open, "waypoints": l.path_waypoints, "reach": l.path_reach },
    })
}

/// The sector-graph search's counts since the process started (`sim_ai::stats::path_state`): how often the path state
/// refused a record, dropped an open-list push or a record for its cost, and how often a search went past retail's
/// `0x400` records or `0x7fff` cost.
pub(crate) fn path_state(s: sim_ai::stats::PathState) -> Value {
    let l = sim_ai::Limits::default();
    json!({
        "searches": s.searches,
        "full_records": s.full_records,
        "full_open": s.full_open,
        "cost_drops": s.cost_drops,
        "past_retail_records": s.past_retail_records,
        "past_retail_cost": s.past_retail_cost,
        "limits": { "records": l.path_records, "cost": l.path_cost },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{testing::FakeGuest, view::fake};

    #[test]
    fn movement_reports_the_current_command_without_reusing_stale_operands() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<Actor>(&mut m, 0x10000, 4);
        let (_, actor) = fake::push(&mut m, &pool);
        let scripts = fake::datums::<Command>(&mut m, 0x20000, 4);
        let (id, command) = fake::push(&mut m, &scripts);
        m.put_u32(COMMAND_SCRIPTS, scripts.array.addr)
            .put_u32(actor.addr + 0x858, id.raw())
            .put_u16(command.addr + 0x34, 13)
            .put_u16(command.addr + 4, 1)
            .put_u32(command.addr + 0x28, 123)
            .put_f32(command.addr + 8, 0.25);
        let go = active_command(&m, actor).unwrap();
        assert_eq!(go["script"], 13);
        assert_eq!(go["point"], 123);
        assert_eq!(go["radius"], 0.25);
        assert!(go.get("direction").is_none());
        m.put_u16(command.addr + 4, 4).put_f32(command.addr + 12, 90.0);
        let turn = active_command(&m, actor).unwrap();
        assert_eq!(turn["direction"], 90.0);
        assert!(turn.get("point").is_none());
        m.put_u32(actor.addr + 0x858, id.raw() ^ 0x10000);
        assert!(active_command(&m, actor).unwrap().is_null());
    }

    #[test]
    fn each_actor_reports_the_active_byte_the_iterators_gate_on() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<Actor>(&mut m, 0x10000, 4);
        let (_, a) = fake::push(&mut m, &pool);
        let (_, b) = fake::push(&mut m, &pool);
        let (_, c) = fake::push(&mut m, &pool);
        m.put_u32(ACTORS.base, pool.array.addr)
            .put_u32(ACTIVE_BSP, 0)
            .put_u32(PROP_REFS, 0)
            .put_u8(a.addr + 9, 1)
            .put_u8(b.addr + 9, 0)
            .put_u8(c.addr + 9, 2);
        // An invalid behaviour depth (4) keeps the snapshot off the behaviour
        // name table, which this guest does not map.
        for actor in [a, b, c] {
            m.put_u16(actor.addr + 0x190, 4);
        }
        let active = |m: &FakeGuest| -> Vec<Value> {
            snapshot(m, false).unwrap().iter().map(|row| row["active"].clone()).collect()
        };
        // Any non-zero byte is active, as the iterator tests it.
        assert_eq!(active(&m), [json!(true), json!(false), json!(true)]);
        // The bytes either side of it are other flags (`updating` is +6,
        // `o8` +8, `oa` +0xa): they do not change the answer.
        m.put_u8(b.addr + 8, 1).put_u8(b.addr + 0xa, 1).put_u8(b.addr + 6, 1);
        m.put_u8(a.addr + 8, 0).put_u8(a.addr + 0xa, 0);
        assert_eq!(active(&m), [json!(true), json!(false), json!(true)]);
        // The teardown clears it, and the row follows without a new actor.
        m.put_u8(a.addr + 9, 0);
        assert_eq!(active(&m), [json!(false), json!(false), json!(true)]);
    }

    #[test]
    fn movement_limits_firing_vectors_to_the_live_burst() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<Actor>(&mut m, 0x10000, 4);
        let (_, actor) = fake::push(&mut m, &pool);
        let at = actor.addr;
        m.put_u16(at + 0x6fe, 2)
            .put_u16(at + 0x700, 9)
            .put_u16(at + 0x706, 17)
            .put_f32(at + 0x710, 0.25)
            .put_f32(at + 0x778, 12.)
            .put_f32(at + 0x784, 0.5)
            .put_f32(at + 0x790, -0.03125)
            .put_f32(at + 0x79c, 12.5)
            .put_f32(at + 0x7b0, 1.);
        let sample = firing(&m, actor).unwrap();
        assert_eq!(sample["phase"], "burst");
        assert_eq!(sample["ticks_left"], 9);
        assert_eq!(sample["blocked_ticks"], 17);
        assert_eq!(sample["pattern_blend"], 0.25);
        let burst = &sample["burst"];
        assert_eq!(burst["tracked"][0], 12.);
        assert_eq!(burst["offset"][0], 0.5);
        assert_eq!(burst["step"][0], -0.03125);
        assert_eq!(burst["target"][0], 12.5);
        assert!(burst["direction"].is_null());
        m.put_u8(at + 0x7a8, 1);
        assert_eq!(firing(&m, actor).unwrap()["burst"]["direction"], json!([1., 0., 0.]));
        for state in [0, 1, 3, 4, u16::MAX] {
            m.put_u16(at + 0x6fe, state);
            let sample = firing(&m, actor).unwrap();
            assert!(sample.get("burst").is_none());
            assert!(sample.get("blocked_ticks").is_none());
            assert_eq!(sample.get("pattern_blend").is_some(), matches!(state, 1 | 3));
        }
    }

    #[test]
    fn movement_is_opt_in_and_follows_only_the_live_biped() {
        assert!(!movement_requested(&Value::Null).unwrap());
        assert!(!movement_requested(&json!({})).unwrap());
        assert!(!movement_requested(&json!({"movement": false})).unwrap());
        assert!(movement_requested(&json!({"movement": true})).unwrap());
        assert!(movement_requested(&json!({"movement": 1})).is_err());
        assert!(movement_requested(&json!({"movement": true, "other": 1})).is_err());

        let mut m = FakeGuest::new();
        let pool = fake::datums::<Actor>(&mut m, 0x10000, 4);
        let (_, a) = fake::push(&mut m, &pool);
        let objects = fake::datums::<objects::Header>(&mut m, 0x20000, 4);
        let (unit, header) = fake::push(&mut m, &objects);
        header.set_kind(&mut m, objects::BIPED).unwrap();
        header.set_body(&mut m, 0x30000).unwrap();
        m.map(0x30000, 0x600);
        m.put_u32(ACTORS.base, pool.array.addr)
            .put_u32(guest_layout::points::OBJECTS.base, objects.array.addr)
            .put_u32(ACTIVE_BSP, 0)
            .put_u32(PROP_REFS, 0)
            .put_u32(a.addr + 0x858, u32::MAX)
            .put_u16(a.addr + 0x190, 4)
            .put_u32(a.addr + 0x18, unit.raw())
            .put_u32(a.addr + 0x810, 0x0800_0010)
            .put_u16(0x30000 + sim_objects::ObjectCore::ANIMATION_MANAGER.offset, u16::MAX)
            .put_f32(0x30000 + sim_objects::unit_part::BODY_OFFSET as u32 + sim_objects::UnitPart::THROTTLE.offset, 0.75);
        assert!(snapshot(&m, false).unwrap()[0].get("movement").is_none());
        assert!(snapshot(&m, false).unwrap()[0].get("requested_flags").is_none());
        assert!(snapshot(&m, false).unwrap()[0].get("firing").is_none());
        assert_eq!(snapshot(&m, true).unwrap()[0]["firing"]["phase"], "idle");
        assert_eq!(snapshot(&m, true).unwrap()[0]["requested_flags"], 0x0800_0010u32);
        let row = &snapshot(&m, true).unwrap()[0]["movement"];
        assert_eq!(row["control"]["flags"], 0);
        assert_eq!(row["control"]["throttle"], json!([0.75, 0., 0.]));
        assert!(row["animation"].is_null());
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        assert!(snapshot(&m, true).unwrap()[0]["movement"].is_null());
        header.set_kind(&mut m, objects::BIPED).unwrap();
        m.put_u32(a.addr + 0x18, unit.raw() ^ 0x10000);
        assert!(snapshot(&m, true).unwrap()[0]["movement"].is_null());
    }

    #[test]
    fn pools_report_each_array_header_and_keep_its_marks() {
        let mut m = FakeGuest::new();
        for (_, global, _) in pool_table(&sim_ai::Limits::RETAIL) {
            m.put_u32(global, 0);
        }
        m.put_u32(guest_layout::points::GAME_STATE_BASE.base, 0x10000);
        let pool = fake::datums::<Actor>(&mut m, 0x10040, 4);
        let (first, _) = fake::push(&mut m, &pool);
        let (second, _) = fake::push(&mut m, &pool);
        m.put_u32(ACTORS.base, pool.array.addr);
        let (mut p, g) = (Peaks::new(), Game::default());
        let rows = pools(&m, &mut p, &g);
        assert_eq!(rows.len(), 15);
        let a = &rows[0];
        assert_eq!(a["name"], "actors");
        assert_eq!(a["readable"], true);
        assert_eq!(a["retail_name"], "fake");
        assert_eq!((a["capacity"].as_i64(), a["live"].as_i64(), a["high_water"].as_i64()), (Some(4), Some(2), Some(2)));
        assert_eq!(a["element_size"], 0x888);
        assert_eq!(a["in_game_state"], true);
        assert_eq!((a["store_limit"].as_u64(), a["retail_limit"].as_u64()), (Some(256), Some(256)));
        assert_eq!(a["peak_live"], 2);
        // The header falls when the actors go; the marks stay.
        pool.array.delete(&mut m, first).unwrap();
        pool.array.delete(&mut m, second).unwrap();
        let a = &pools(&m, &mut p, &g)[0];
        assert_eq!((a["live"].as_i64(), a["high_water"].as_i64()), (Some(0), Some(0)));
        assert_eq!((a["peak_live"].as_i64(), a["peak_high_water"].as_i64()), (Some(2), Some(2)));
        // A null global, and a header that fails its check, have no figures.
        let props = &pools(&m, &mut p, &g)[1];
        assert_eq!(props["name"], "props");
        assert!(props["header"].is_null() && props.get("live").is_none());
        m.put_u32(sim_ai::guest::at::PROPS, 0x30000).put_u32(0x30000, 0);
        let props = &pools(&m, &mut p, &g)[1];
        assert_eq!(props["header"], 0x30000);
        assert_eq!(props["readable"], false);
        assert!(props.get("capacity").is_none());
        assert!(pools(&m, &mut p, &g)[14]["store_limit"].is_null());
    }

    #[test]
    fn the_ticker_notes_the_marks_the_method_reports() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<Actor>(&mut m, 0x10040, 8);
        let handles: Vec<_> = (0..5).map(|_| fake::push(&mut m, &pool).0).collect();
        m.put_u32(ACTORS.base, pool.array.addr);
        let (mut p, g) = (Peaks::new(), Game::default());
        note_pools(&m, &mut p, &g);
        for h in handles {
            pool.array.delete(&mut m, h).unwrap();
        }
        // The guest's other globals are unmapped: those rows are null, not faults.
        let a = &pools(&m, &mut p, &g)[0];
        assert_eq!(a["live"], 0);
        assert_eq!(a["peak_live"], 5);
        assert!(a["in_game_state"].is_null());
    }

    #[test]
    fn reports_the_route_searchs_counts_and_the_games_limits() {
        let s = sim_ai::stats::PathSearch { searches: 9, full_nodes: 2, full_open: 0, past_retail_nodes: 3, past_retail_open: 1 };
        let v = path_search(s);
        assert_eq!((v["searches"].as_u64(), v["full_nodes"].as_u64(), v["past_retail_nodes"].as_u64()), (Some(9), Some(2), Some(3)));
        assert_eq!(v["limits"]["nodes"], sim_ai::Limits::GAME.path_nodes);
        assert_eq!(v["limits"]["waypoints"], 4);
    }

    #[test]
    fn reports_the_path_states_counts_and_the_games_limits() {
        let s = sim_ai::stats::PathState { searches: 5, full_records: 1, full_open: 0, cost_drops: 2, past_retail_records: 0, past_retail_cost: 0 };
        let v = path_state(s);
        assert_eq!((v["searches"].as_u64(), v["full_records"].as_u64(), v["cost_drops"].as_u64()), (Some(5), Some(1), Some(2)));
        assert_eq!(v["limits"]["records"], 0x400);
        assert_eq!(v["limits"]["cost"], 0x7fff);
    }

    #[test]
    fn reports_the_ai_globals_bytes() {
        let mut m = FakeGuest::new();
        m.put_u32(guest_layout::points::AI_GLOBALS.base, 0);
        assert!(globals(&m).unwrap().is_none());
        m.put_u32(guest_layout::points::AI_GLOBALS.base, 0x50000)
            .put_u8(0x50000, 0)
            .put_u8(0x50001, 1);
        let g = globals(&m).unwrap().unwrap();
        assert_eq!(g["on"], false);
        assert_eq!(g["initialised"], true);
        m.put_u8(0x50000, 1);
        assert_eq!(globals(&m).unwrap().unwrap()["on"], true);
    }

    #[test]
    fn reports_the_active_frame_and_only_a_current_in_range_sector() {
        let mut m = FakeGuest::new();
        m.put_u32(ACTORS.base, 0);
        assert!(snapshot(&m, false).unwrap().is_empty());
        let pool = fake::datums::<Actor>(&mut m, 0x10000, 4);
        let (id, a) = fake::push(&mut m, &pool);
        let props = fake::datums::<PropRef>(&mut m, 0x30000, 2);
        let (focus, target) = fake::push(&mut m, &props);
        m.put_u32(PROP_REFS, props.array.addr)
            .put_u32(a.addr + 0x338, focus.raw())
            .put_u32(target.addr + 0x20, 0xe1230042);
        m.put_u32(ACTORS.base, pool.array.addr)
            .put_u32(ACTIVE_BSP, 0x20000)
            .put_u32(0x200c4, 1)
            .put_u32(0x200c8, 0x21000)
            .put_u32(0x21000, 8);
        m.put(0x40000, b"invented behavior\0");
        m.put_u32(BEHAVIOR_NAMES + 4 * 17, 0x40000);
        m.put_u32(a.addr + 0x18, 0xabcd0002)
            .put_u32(a.addr + 0x30, 5)
            .put_u16(a.addr + 0x86, 6)
            .put_u16(a.addr + 0x190, 2)
            .put_u16(a.addr + 0x110, 17)
            .put_u8(a.addr + 0x278, 1)
            .put_u32(a.addr + 0x28c, 7);
        let row = &snapshot(&m, false).unwrap()[0];
        assert_eq!(row["datum"], format!("{:08x}", id.raw()));
        assert_eq!(row["unit"], "actor.abcd0002");
        assert_eq!(row["behavior"], 17);
        assert_eq!(row["behavior_name"], "invented behavior");
        assert_eq!(row["focus_object"], "e1230042");
        assert_eq!(row["combat_status"], 6);
        assert_eq!(row["squad"], 5);
        assert_eq!(row["sector"], 7);
        m.put_u8(a.addr + 0x278, 0);
        assert!(snapshot(&m, false).unwrap()[0]["sector"].is_null());
        m.put_u8(a.addr + 0x278, 1)
            .put_u32(a.addr + 0x28c, 8)
            .put_u16(a.addr + 0x190, 4)
            .put_u32(a.addr + 0x338, focus.raw() ^ (1 << 16));
        let row = &snapshot(&m, false).unwrap()[0];
        assert!(row["sector"].is_null());
        assert!(row["behavior"].is_null());
        assert!(row["behavior_name"].is_null());
        assert!(row["focus_object"].is_null());
    }
}
