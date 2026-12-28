//! A read-only entry J query on the active structure at a tick boundary.

use std::sync::Arc;

use agent_proto::collision::{TraceLocation, TraceParams, TraceResult, method};
use agent_proto::{Boundary, RpcError, code};
use sim_collision_bridge::queries::query;
use sim_collision::{Bail, CollisionWorld, EPOCH};
use runtime::Runtime;
use serde_json::Value;

use crate::{Access, Agent};

fn params(value: Value) -> Result<TraceParams, RpcError> {
    let p: TraceParams = serde_json::from_value(value)
        .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("collision.trace: {e}")))?;
    if !p.start.iter().chain(&p.delta).all(|x| x.is_finite()) {
        return Err(RpcError::new(
            code::INVALID_PARAMS,
            "coordinates must fit a finite f32",
        ));
    }
    Ok(p)
}

fn declined(why: Bail) -> RpcError {
    let mut err = RpcError::new(
        code::UNAVAILABLE,
        format!("native collision query declined: {}", why.name()),
    );
    err.data = Some(serde_json::json!({ "reason": why.name() }));
    err
}

/// Most samples in one `world.ground`: one patch's 65 by 65 lattice.
pub const GROUND_MAX_SAMPLES: u64 = 4225;
/// The coordinate limit `world.patch.*` uses, in world units.
const GROUND_LIMIT: f64 = 1.0e5;

/// `world.ground`'s request.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GroundParams {
    at: [f64; 2],
    step: f64,
    size: [i64; 2],
    #[serde(default = "ground_top")]
    top: f64,
    #[serde(default = "ground_depth")]
    depth: f64,
    #[serde(default)]
    live: bool,
}

fn ground_top() -> f64 {
    100.0
}

fn ground_depth() -> f64 {
    200.0
}

fn ground_invalid(why: impl std::fmt::Display) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, format!("world.ground: {why}"))
}

fn ground_params(value: Value) -> Result<GroundParams, RpcError> {
    let p: GroundParams = serde_json::from_value(value).map_err(ground_invalid)?;
    let within = |name: &str, n: f64| {
        if n.is_finite() && n.abs() <= GROUND_LIMIT {
            Ok(())
        } else {
            Err(ground_invalid(format!("{name}: {n} is not within {GROUND_LIMIT} world units")))
        }
    };
    if !(0.25..=16.0).contains(&p.step) {
        return Err(ground_invalid(format!("step: 0.25 to 16, not {}", p.step)));
    }
    let [nx, ny] = p.size;
    if nx < 1 || ny < 1 || (nx as u64).saturating_mul(ny as u64) > GROUND_MAX_SAMPLES {
        return Err(ground_invalid(format!(
            "size: nx and ny at least 1 with nx*ny 1 to {GROUND_MAX_SAMPLES}, not [{nx}, {ny}]"
        )));
    }
    if !(p.depth.is_finite() && p.depth > 0.0 && p.depth <= 2.0 * GROUND_LIMIT) {
        return Err(ground_invalid(format!("depth: above 0 and at most {}, not {}", 2.0 * GROUND_LIMIT, p.depth)));
    }
    within("at[0]", p.at[0])?;
    within("at[1]", p.at[1])?;
    within("at[0] + (nx - 1) * step", p.at[0] + (nx - 1) as f64 * p.step)?;
    within("at[1] + (ny - 1) * step", p.at[1] + (ny - 1) as f64 * p.step)?;
    within("top", p.top)?;
    within("top - depth", p.top - p.depth)?;
    Ok(p)
}

/// One downward ray's answer: the hit's height and material index, or none.
type GroundHit = Option<(f32, Option<u16>)>;

/// A shortest-round-trip JSON number for an `f32`.
fn f32_json(x: f32) -> Value {
    x.to_string()
        .parse::<f64>()
        .ok()
        .and_then(serde_json::Number::from_f64)
        .map_or(Value::Null, Value::Number)
}

/// The result for `p`, asking `ray(start, delta)` for each sample in row-major
/// order.
fn ground_sample(
    p: &GroundParams,
    mut ray: impl FnMut([f32; 3], [f32; 3]) -> Result<GroundHit, RpcError>,
) -> Result<Value, RpcError> {
    let [nx, ny] = p.size.map(|n| n as usize);
    let delta = [0.0, 0.0, -p.depth as f32];
    let (mut z, mut material, mut hits) = (Vec::with_capacity(nx * ny), Vec::with_capacity(nx * ny), 0u32);
    for r in 0..ny {
        for c in 0..nx {
            let x = (p.at[0] + c as f64 * p.step) as f32;
            let y = (p.at[1] + r as f64 * p.step) as f32;
            match ray([x, y, p.top as f32], delta)? {
                Some((h, m)) => {
                    hits += 1;
                    z.push(f32_json(h));
                    material.push(m.map_or(Value::Null, Value::from));
                }
                None => {
                    z.push(Value::Null);
                    material.push(Value::Null);
                }
            }
        }
    }
    Ok(serde_json::json!({
        "at": p.at, "step": p.step, "size": p.size, "z": z, "material": material, "hits": hits,
    }))
}

pub fn install(agent: &Agent, runtime: &Arc<Runtime>) {
    crate::probe::spawns::install(agent, runtime);
    let ground_rt = Arc::downgrade(runtime);
    let runtime = Arc::downgrade(runtime);
    // Keep probe decodes out of the simulation's map budget and counters.
    let world = CollisionWorld::new(&EPOCH);
    agent.add_game_method(method::TRACE, Access::Read, move |value, ctx| {
        let p = params(value)?;
        if ctx.at.boundary != Boundary::Tick {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                "collision.trace needs a game tick",
            ));
        }
        let rt = runtime
            .upgrade()
            .ok_or_else(|| RpcError::new(code::UNAVAILABLE, "game has shut down"))?;
        let mut mem = rt.memory();
        if mem.has_trap() {
            return Err(declined(Bail::Trap));
        }
        let result = query::trace(
            &mut *mem,
            &world,
            p.start.map(f32::to_bits),
            p.delta.map(f32::to_bits),
            p.flags,
            [u32::MAX; 2],
        )
        .map_err(declined)?;
        let wire = TraceResult {
            hit_type: result.hit_type,
            fraction: f32::from_bits(result.fraction),
            position: result.position.map(f32::from_bits),
            material: result.material,
            plane: result.plane.map(|v| v.map(f32::from_bits)),
            locations: result.locations.map(|loc| TraceLocation {
                leaf: loc.leaf as i32,
                cluster: loc.cluster,
                bsp: loc.bsp,
            }),
            cluster_marks: result.cluster_marks,
            instance_marks: result.instance_marks,
            object_marks: result.object_marks,
        };
        Ok(serde_json::to_value(wire).expect("collision trace serialises"))
    });

    // `world.ground`: a grid of downward traces with `collision.trace`'s ground flags.
    let world = CollisionWorld::new(&EPOCH);
    agent.add_game_method(agent_proto::hot::method::WORLD_GROUND, Access::Read, move |value, ctx| {
        let p = ground_params(value)?;
        if ctx.at.boundary != Boundary::Tick {
            return Err(RpcError::new(code::UNAVAILABLE, "world.ground needs a game tick"));
        }
        let rt = ground_rt
            .upgrade()
            .ok_or_else(|| RpcError::new(code::UNAVAILABLE, "game has shut down"))?;
        let mut mem = rt.memory();
        if mem.has_trap() {
            return Err(declined(Bail::Trap));
        }
        let mut out = ground_sample(&p, |start, delta| {
            let (start, delta) = (start.map(f32::to_bits), delta.map(f32::to_bits));
            let ignore = [u32::MAX; 2];
            let hit = if p.live {
                query::trace(&mut *mem, &world, start, delta, 1, ignore)
            } else {
                query::trace_structure(&mut *mem, &world, start, delta, 1, ignore)
            }
            .map_err(declined)?;
            Ok((hit.hit_type != 0).then(|| (f32::from_bits(hit.position[2]), hit.material)))
        })?;
        out["live"] = p.live.into();
        Ok(out)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GameStatus, Reader};
    use sim_collision::layout;
    use runtime::{Dispatch, Guest, guest::Permissions};
    use serde_json::json;
    use tags::collision::{Bsp, Child, Leaf, Node3d, Plane};

    #[test]
    fn rejects_bad_vectors_and_unknown_fields() {
        for value in [
            json!({"start":[0,1],"delta":[0,0,3],"flags":1}),
            json!({"start":[1e40,1,0],"delta":[0,0,3],"flags":1}),
            json!({"start":[0,1,2],"delta":[0,0,3],"flags":-1}),
            json!({"start":[0,1,2],"delta":[0,0,3],"flags":1,"unknown":42}),
        ] {
            assert_eq!(params(value).unwrap_err().code, code::INVALID_PARAMS);
        }
    }

    #[test]
    fn query_at_tick_reads_one_leaf_and_leaves_guest_bytes_intact() {
        const BASE: u32 = 0x0040_0000;
        const LENGTH: u32 = 0x0010_0000;
        const STRUCTURE: u32 = BASE + 0x1000;
        const BSP: u32 = BASE + 0x2000;
        const LEAVES: u32 = BASE + 0x3000;
        let mut g = Guest::new();
        g.map_zeroed(BASE, LENGTH, Permissions::RW).unwrap();
        let bsp = Bsp {
            nodes: vec![Node3d {
                plane: 0,
                back: Child::Leaf(0),
                front: Child::None,
            }],
            planes: vec![Plane([1.0, 0.0, 0.0, 6.0])],
            leaves: vec![Leaf {
                flags: 0,
                ref_count: 0,
                first_ref: 0xffff,
            }],
            ..Bsp::default()
        };
        g.write_bytes(BSP, &bsp.encode_blocks(BSP), 1).unwrap();
        g.set_u32(layout::STRUCTURE_BSP, BSP).unwrap();
        g.set_u32(0x004e_0340, BSP).unwrap(); // J's active structure collision BSP
        g.set_u32(layout::ACTIVE_STRUCTURE, STRUCTURE).unwrap();
        g.set_u32(STRUCTURE + layout::STRUCTURE_LEAF_COUNT, 1)
            .unwrap();
        g.set_u32(STRUCTURE + layout::STRUCTURE_LEAVES, LEAVES)
            .unwrap();
        g.set_u16(LEAVES, 3).unwrap();
        g.set_u32(layout::ONE, 1.0f32.to_bits()).unwrap();
        g.set_u32(0x0044_aed4, 1.0f32.to_bits()).unwrap(); // J's limit for the structure trace
        g.set_u32(0x004e_d280, BASE + 0x4000).unwrap(); // live breakable mask base
        let bytes = |guest: &Guest| {
            let mut bytes = vec![0; LENGTH as usize];
            guest.read_bytes(BASE, &mut bytes, 1).unwrap();
            bytes
        };
        let before = bytes(&g);
        let rt = Runtime::new(g, Dispatch::default());
        let agent = Agent::new();
        install(&agent, &rt);
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let conn = agent.connect(tx);
        let request = json!({"jsonrpc":"2.0", "id":1, "method":method::TRACE,
                             "params":{"start":[0,0,0],"delta":[1,2,3],"flags":1}});
        agent.submit(conn, &request.to_string());
        struct Tick;
        impl Reader for Tick {
            fn status(&mut self) -> GameStatus {
                GameStatus {
                    tick: Some(7),
                    ..Default::default()
                }
            }
            fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
                Ok(Vec::new())
            }
        }
        agent.on_tick(&mut Tick);
        let line = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["result"]["at"]["tick"], 7, "{reply}");
        let result: TraceResult = serde_json::from_value(reply["result"].clone()).unwrap();
        assert_eq!(result.hit_type, 0);
        assert_eq!(result.fraction, 1.0);
        assert_eq!(result.position, [1.0, 2.0, 3.0]);
        for loc in result.locations {
            assert_eq!((loc.leaf, loc.cluster, loc.bsp), (0, 3, 0));
        }
        assert!(result.cluster_marks.is_empty());
        assert!(result.instance_marks.is_empty());
        assert!(result.object_marks.is_empty());
        assert!(bytes(&rt.memory()) == before, "trace changed guest RAM");

        rt.memory().set_u32(0x004e_0340, 0x8000_0000).unwrap();
        agent.submit(conn, &request.to_string());
        agent.on_tick(&mut Tick);
        let line = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["error"]["code"], code::UNAVAILABLE, "{reply}");
        assert_eq!(reply["error"]["data"]["reason"], "fault");
        assert!(reply.get("result").is_none());
    }

    fn ground_value(extra: Value) -> Value {
        let mut v = json!({"at": [0, 0], "step": 1, "size": [2, 2]});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    }

    #[test]
    fn ground_limits_are_refused_by_name() {
        let ok = ground_params(ground_value(json!({}))).unwrap();
        assert_eq!((ok.top, ok.depth, ok.live), (100.0, 200.0, false));
        for (extra, named) in [
            (json!({"size": [66, 65]}), "size"),
            (json!({"size": [4226, 1]}), "size"),
            (json!({"size": [0, 4]}), "size"),
            (json!({"size": [-1, 4]}), "size"),
            (json!({"step": 0.2}), "step"),
            (json!({"step": 16.5}), "step"),
            (json!({"at": [1.0e5 + 1.0, 0]}), "at[0]"),
            (json!({"at": [0, -1.0e6]}), "at[1]"),
            (json!({"at": [99999, 0], "step": 16, "size": [2, 1]}), "at[0] + (nx - 1) * step"),
            (json!({"top": 2.0e5}), "top"),
            (json!({"depth": 0}), "depth"),
            (json!({"depth": -5}), "depth"),
            (json!({"top": -1.0e5, "depth": 100}), "top - depth"),
            (json!({"live": "yes"}), "boolean"),
            (json!({"unknown": 1}), "unknown"),
        ] {
            let e = ground_params(ground_value(extra.clone())).unwrap_err();
            assert_eq!(e.code, code::INVALID_PARAMS, "{extra}");
            assert!(e.message.starts_with("world.ground: ") && e.message.contains(named), "{extra}: {}", e.message);
        }
        assert!(ground_params(ground_value(json!({"size": [65, 65], "step": 0.25}))).is_ok());
        assert!(ground_params(ground_value(json!({"size": [4225, 1], "step": 16}))).is_ok());
        assert!(ground_params(json!({"at": [0, 0], "step": 1})).is_err(), "size is required");
    }

    #[test]
    fn ground_is_row_major_with_nulls_for_misses() {
        let p = ground_params(ground_value(json!({"at": [10, 20], "step": 0.5, "size": [3, 2], "top": 50, "depth": 80}))).unwrap();
        let mut seen = Vec::new();
        let out = ground_sample(&p, |start, delta| {
            seen.push(start);
            assert_eq!((start[2], delta), (50.0, [0.0, 0.0, -80.0]));
            // A hole in the middle of row 0; the second row is ground at 2 plus x.
            Ok(if start[1] == 20.0 && start[0] == 10.5 { None } else { Some((start[0] + 2.0, Some(7))) })
        })
        .unwrap();
        assert_eq!(
            seen,
            [[10.0, 20.0, 50.0], [10.5, 20.0, 50.0], [11.0, 20.0, 50.0], [10.0, 20.5, 50.0], [10.5, 20.5, 50.0], [11.0, 20.5, 50.0]]
        );
        assert_eq!(out["z"], json!([12.0, null, 13.0, 12.0, 12.5, 13.0]));
        assert_eq!(out["material"], json!([7, null, 7, 7, 7, 7]));
        assert_eq!((out["hits"].clone(), out["at"].clone(), out["step"].clone(), out["size"].clone()), (json!(5), json!([10.0, 20.0]), json!(0.5), json!([3, 2])));
    }

    #[test]
    fn ground_reads_the_structure_at_a_tick_and_misses_are_null() {
        const BASE: u32 = 0x0040_0000;
        const STRUCTURE: u32 = BASE + 0x1000;
        const BSP: u32 = BASE + 0x2000;
        const LEAVES: u32 = BASE + 0x3000;
        let mut g = Guest::new();
        g.map_zeroed(BASE, 0x0010_0000, Permissions::RW).unwrap();
        // One empty leaf: no ground anywhere, so every sample misses.
        let bsp = Bsp {
            nodes: vec![Node3d { plane: 0, back: Child::Leaf(0), front: Child::None }],
            planes: vec![Plane([1.0, 0.0, 0.0, 6.0])],
            leaves: vec![Leaf { flags: 0, ref_count: 0, first_ref: 0xffff }],
            ..Bsp::default()
        };
        g.write_bytes(BSP, &bsp.encode_blocks(BSP), 1).unwrap();
        g.set_u32(layout::STRUCTURE_BSP, BSP).unwrap();
        g.set_u32(0x004e_0340, BSP).unwrap();
        g.set_u32(layout::ACTIVE_STRUCTURE, STRUCTURE).unwrap();
        g.set_u32(STRUCTURE + layout::STRUCTURE_LEAF_COUNT, 1).unwrap();
        g.set_u32(STRUCTURE + layout::STRUCTURE_LEAVES, LEAVES).unwrap();
        g.set_u16(LEAVES, 3).unwrap();
        g.set_u32(layout::ONE, 1.0f32.to_bits()).unwrap();
        g.set_u32(0x0044_aed4, 1.0f32.to_bits()).unwrap();
        g.set_u32(0x004e_d280, BASE + 0x4000).unwrap();
        let rt = Runtime::new(g, Dispatch::default());
        let agent = Agent::new();
        install(&agent, &rt);
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let conn = agent.connect(tx);
        struct Tick;
        impl Reader for Tick {
            fn status(&mut self) -> GameStatus {
                GameStatus { tick: Some(7), ..Default::default() }
            }
            fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
                Ok(Vec::new())
            }
        }
        for live in [false, true] {
            let request = json!({"jsonrpc":"2.0", "id":1, "method":agent_proto::hot::method::WORLD_GROUND,
                                 "params":{"at":[0,0],"step":2,"size":[3,2],"live":live}});
            agent.submit(conn, &request.to_string());
            agent.on_tick(&mut Tick);
            let line = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            let r = &reply["result"];
            assert_eq!((r["hits"].clone(), r["live"].clone()), (json!(0), json!(live)), "{reply}");
            assert_eq!(r["z"], json!([null, null, null, null, null, null]));
            assert_eq!(r["material"], json!([null, null, null, null, null, null]));
        }
    }
}
