//! `cinematic.*`: the loaded map's cutscenes listed, played, stopped and
//! skipped, and a camera point moved (docs/extensions/agent/agent-api-input.md,
//! "`cinematic`: play a cutscene"; docs/apps/studio/cinematics.md).
//!
//! A cutscene is a script (`hs::cinematic`): `cinematic.list` decompiles
//! the scripts the VM holds and names the ones whose own source takes the
//! camera or shows a title, each with its timeline and its thread's
//! state. `cinematic.play` starts one from its top on the VM
//! (`engine::hs_runtime::play_script`), where the tick's script update
//! runs it as it runs the map's own threads, engine calls included.
//! `cinematic.stop` ends its thread. `cinematic.point.set` writes a
//! camera point's position and orientation into the loaded scenario, so
//! the next `camera_set` that names it goes to the new place.
//! `cinematic.skip` asks for the skip a player's accept press (A) asks for
//! (`engine::cinematic_skip::ask`): the main loop reverts to the
//! cutscene's checkpoint and its script passes the cutscene over.
//!
//! The four acts change the game's state: they are refused where a host
//! write is (`SimHandle::writable_session`), a co-op session included.

use agent_proto::cinematic::{
    self as wire, Cinematic, Event, Flag, List, Played, Point, PointSetParams, Skipped, Stopped,
};
use agent_proto::{RpcError, code};
use guest_layout::{GuestMemory, MemFault, points};
use hs::cinematic::level;
use hs::vm::{ThreadState, Vm};
use hs::{Catalog, Item, Scenario};
use serde_json::Value;

use crate::sim::SimHandle;
use crate::{Access, Agent, GameCtx};

pub mod scrub;

/// The script kinds by index (`hs_state::KINDS`).
const KINDS: [&str; 6] = [
    "startup",
    "dormant",
    "continuous",
    "static",
    "stub",
    "command",
];

/// What `cinematic.stop` says of the state it leaves.
pub const STOP_NOTE: &str = "the script's own cinematic_stop and camera_control did not run: \
    the camera and the letterbox stay as it left them";

pub fn install(agent: &Agent, sim: SimHandle) {
    agent.add_game_method(wire::LIST, Access::Read, |_, ctx| list(ctx));
    let s = sim.clone();
    agent.add_game_method(wire::PLAY, Access::Act, move |params, ctx| {
        let p: wire::PlayParams = parse(params)?;
        let out = s.writable_session(ctx).and_then(|_| play(&p.name, ctx.at.tick));
        logged(wire::PLAY, &p.name, &out);
        out
    });
    let s = sim.clone();
    agent.add_game_method(wire::STOP, Access::Act, move |params, ctx| {
        let p: wire::StopParams = parse(params)?;
        let out = s.writable_session(ctx).and_then(|_| stop(p.name.as_deref()));
        logged(wire::STOP, p.name.as_deref().unwrap_or("every played script"), &out);
        out
    });
    let s = sim.clone();
    agent.add_game_method(wire::SKIP, Access::Act, move |params, ctx| {
        let _: wire::SkipParams = parse(params)?;
        s.writable_session(ctx)?;
        let tick = ctx.at.tick;
        let a = ctx.with_guest(|m| engine::cinematic_skip::ask(m).map_err(fault))?;
        answer(&skipped(a, tick))
    });
    // The scrub: seek, pause, step and restore hold the simulation and run
    // ticks in bursts (`scrub.rs`). A read of where it stands is free; the
    // rest follow the host-write rule.
    let s = sim.clone();
    agent.add_game_method(wire::SEEK, Access::Act, move |params, ctx| {
        let p: wire::SeekParams = parse(params)?;
        // A poll (no tick) is asked every few frames while a burst runs:
        // only a seek that asks for a tick is logged.
        let asked = p.tick.map(|t| format!("{} to tick {t} from {}", p.name.as_deref().unwrap_or("the cutscene"), p.from.unwrap_or(0)));
        if p.tick.is_some()
            && let Err(e) = s.writable_session(ctx)
        {
            logged(wire::SEEK, asked.as_deref().unwrap_or(""), &Err(e.clone()));
            return Err(e);
        }
        let tick = ctx.at.tick;
        let out = scrub::seek(p, |name| {
            let played: Played = serde_json::from_value(play(name, tick)?)
                .map_err(|e| unavailable(e.to_string()))?;
            Ok(played.name)
        });
        match &asked {
            Some(what) => logged(wire::SEEK, what, &out),
            None => {
                if let Err(e) = &out {
                    logging::warn!(target: "cinematic", "{} refused: {}", wire::SEEK, e.message);
                }
            }
        }
        out
    });
    let s = sim.clone();
    agent.add_game_method(wire::PAUSE, Access::Act, move |params, ctx| {
        let p: wire::PauseParams = parse(params)?;
        let what = match p.on {
            Some(true) => "hold the simulation",
            Some(false) => "run the simulation in real time",
            None => "read",
        };
        let out = match p.on {
            Some(_) => s.writable_session(ctx).and_then(|_| scrub::pause(p)),
            None => scrub::pause(p),
        };
        if what != "read" || out.is_err() {
            logged(wire::PAUSE, what, &out);
        }
        out
    });
    let s = sim.clone();
    agent.add_game_method(wire::STEP, Access::Act, move |params, ctx| {
        let p: wire::StepParams = parse(params)?;
        let what = format!("{} ticks", p.ticks.unwrap_or(1));
        let out = s.writable_session(ctx).and_then(|_| scrub::step(p));
        logged(wire::STEP, &what, &out);
        out
    });
    let s = sim.clone();
    agent.add_game_method(wire::RESTORE, Access::Act, move |params, ctx| {
        let p: wire::RestoreParams = parse(params)?;
        if let Err(e) = s.writable_session(ctx) {
            logged(wire::RESTORE, "put back", &Err(e.clone()));
            return Err(e);
        }
        logging::info!(target: "cinematic", "{}: the scrub ends{}", wire::RESTORE, if p.loaded == Some(true) { " (the start was loaded)" } else { "" });
        // After a `state.load` of the checkpoint the machine is as it was:
        // no thread is ended. Without one only the scrubbed script's is.
        scrub::restore(p.loaded.unwrap_or(false), |name| {
            engine::hs_runtime::stop_scripts(Some(name)).unwrap_or_default()
        })
    });
    agent.add_game_method(wire::POINT_SET, Access::Act, move |params, ctx| {
        let p: PointSetParams = parse(params)?;
        sim.writable_session(ctx)?;
        let point = ctx.with_guest(|m| point_set(m, &p))?;
        answer(&point)
    });
}

/// One line in the game's log for an act: what was asked and what came of
/// it, a refusal with its reason (docs/apps/studio/cinematics.md, "Play and
/// stop").
fn logged(method: &str, what: &str, out: &Result<Value, RpcError>) {
    match out {
        Ok(_) => logging::info!(target: "cinematic", "{method}: {what}"),
        Err(e) => logging::warn!(target: "cinematic", "{method} refused ({what}): {}", e.message),
    }
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() {
        Value::Object(Default::default())
    } else {
        params
    };
    serde_json::from_value(params).map_err(|e| invalid(e.to_string()))
}

fn answer<T: serde::Serialize>(v: &T) -> Result<Value, RpcError> {
    serde_json::to_value(v).map_err(|e| unavailable(e.to_string()))
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, why.into())
}

fn unavailable(why: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, why.into())
}

fn fault(e: MemFault) -> RpcError {
    unavailable(format!("guest memory at {:#x} faulted", e.addr))
}

const NOT_LOADED: &str = "no map's scripts are loaded";

fn kind_name(kind: u16) -> String {
    KINDS
        .get(usize::from(kind))
        .map_or_else(|| format!("kind {kind}"), |k| (*k).to_owned())
}

/// A script's thread as `cinematic.list` words it: `idle` with no thread
/// or a finished one, `running` when it is due, `sleeping` until a later
/// tick, `dormant` otherwise.
pub fn thread_state(state: Option<ThreadState>, tick: Option<u64>) -> (&'static str, Option<i32>) {
    match state {
        None | Some(ThreadState::Finished) => ("idle", None),
        Some(ThreadState::Dormant | ThreadState::Suspended(_)) => ("dormant", None),
        Some(ThreadState::Waiting(wake)) => {
            if tick.is_none_or(|t| i64::from(wake) <= t as i64) {
                ("running", None)
            } else {
                ("sleeping", Some(wake))
            }
        }
    }
}

/// The scripts of `scenario` that are cutscenes, in table order, each
/// with its timeline. `state` gives a script's thread state.
pub fn cinematics(
    scenario: &Scenario,
    catalog: &Catalog,
    state: &dyn Fn(u16) -> (&'static str, Option<i32>),
) -> Result<Vec<Cinematic>, String> {
    let sources = scenario
        .decompile_each(catalog)
        .map_err(|e| format!("the loaded map's scripts do not decompile: {e}"))?;
    let names: Vec<String> = sources
        .iter()
        .filter(|s| matches!(s.item, Item::Script(_)))
        .map(|s| s.name.to_ascii_lowercase())
        .collect();
    let is_script = |n: &str| names.iter().any(|s| s.eq_ignore_ascii_case(n));
    let mut out = Vec::new();
    for s in &sources {
        let Item::Script(index) = s.item else {
            continue;
        };
        let timeline = hs::cinematic::timeline(&s.source, &s.name, &is_script)
            .map_err(|e| format!("script {}: {e}", s.name))?;
        if !timeline.is_cinematic() {
            continue;
        }
        let script = index as u16;
        let (thread, wake) = state(script);
        out.push(Cinematic {
            name: s.name.clone(),
            script: index as u32,
            kind: kind_name(scenario.scripts()[index].kind()),
            ticks: timeline.ticks,
            open: timeline.open,
            camera_points: timeline
                .camera_points()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            titles: timeline.titles().into_iter().map(str::to_owned).collect(),
            events: timeline
                .events
                .iter()
                .map(|e| Event {
                    tick: e.tick,
                    track: e.track.name().to_owned(),
                    call: e.call.clone(),
                    args: e.args.clone(),
                    ticks: e.ticks,
                    after_open: e.after_open,
                })
                .collect(),
            state: thread.to_owned(),
            wake,
        });
    }
    Ok(out)
}

fn vm_cinematics(vm: &Vm<'_>, tick: Option<u64>) -> Result<(Vec<Cinematic>, u32), String> {
    let state = |script: u16| {
        let state = vm
            .script_thread(script)
            .and_then(|slot| vm.thread(slot))
            .map(|t| t.state());
        thread_state(state, tick)
    };
    let rows = cinematics(vm.scenario(), vm.catalog(), &state)?;
    Ok((rows, vm.scenario().scripts().len() as u32))
}

/// One block of the loaded scenario: its elements' address and each
/// element's bytes.
fn block(m: &dyn GuestMemory, field: (usize, usize)) -> Result<(u32, Vec<Vec<u8>>), RpcError> {
    let scenario = m.u32(points::SCENARIO.base).map_err(fault)?;
    if scenario == 0 {
        return Err(unavailable("no scenario is loaded"));
    }
    let (offset, stride) = (field.0 as u32, field.1);
    let count = m.u32(scenario + offset).map_err(fault)? as usize;
    let at = m.u32(scenario + offset + 4).map_err(fault)?;
    if count > level::MAX || (count > 0 && at == 0) {
        return Err(unavailable(format!(
            "the scenario's block at +{offset:#x} is not valid"
        )));
    }
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let mut e = vec![0u8; stride];
        m.read(at.wrapping_add((i * stride) as u32), &mut e)
            .map_err(fault)?;
        rows.push(e);
    }
    Ok((at, rows))
}

/// The loaded scenario's camera points.
pub fn camera_points(m: &dyn GuestMemory) -> Result<Vec<Point>, RpcError> {
    Ok(block(m, level::CAMERA_POINTS)?
        .1
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let p = level::CameraPoint::parse(e)?;
            Some(Point {
                index: i as u32,
                name: p.name,
                position: p.position,
                orientation: p.orientation,
            })
        })
        .collect())
}

/// The loaded scenario's cutscene flags.
pub fn flags(m: &dyn GuestMemory) -> Result<Vec<Flag>, RpcError> {
    Ok(block(m, level::FLAGS)?
        .1
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let f = level::Flag::parse(e)?;
            Some(Flag {
                index: i as u32,
                name: f.name,
                position: f.position,
                facing: f.facing,
            })
        })
        .collect())
}

fn list(ctx: &mut GameCtx<'_>) -> Result<Value, RpcError> {
    let tick = ctx.at.tick;
    let (cinematics, scripts) = engine::hs_runtime::inspect(|vm| vm_cinematics(vm, tick))
        .ok_or_else(|| unavailable(NOT_LOADED))?
        .map_err(unavailable)?;
    let (camera_points, flags) = ctx.with_guest(|m| Ok((camera_points(m)?, flags(m)?)))?;
    answer(&List {
        cinematics,
        camera_points,
        flags,
        scripts,
        tick,
    })
}

fn play(name: &str, tick: Option<u64>) -> Result<Value, RpcError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid("name: the script to play"));
    }
    let known = engine::hs_runtime::inspect(|vm| {
        vm.scenario()
            .scripts()
            .iter()
            .any(|s| s.name().is_ok_and(|n| n.eq_ignore_ascii_case(name)))
    })
    .ok_or_else(|| unavailable(NOT_LOADED))?;
    if !known {
        return Err(invalid(format!(
            "name: no script {name:?} in the loaded map (cinematic.list names its cutscenes)"
        )));
    }
    let played = engine::hs_runtime::play_script(name).map_err(unavailable)?;
    answer(&Played {
        name: played.name,
        script: u32::from(played.script),
        kind: kind_name(played.kind),
        slot: played.slot as u32,
        tick,
    })
}

fn stop(name: Option<&str>) -> Result<Value, RpcError> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    if !engine::hs_runtime::loaded() {
        return Err(unavailable(NOT_LOADED));
    }
    let stopped = engine::hs_runtime::stop_scripts(name).map_err(|why| match name {
        Some(_) => invalid(format!("name: {why}")),
        None => unavailable(why),
    })?;
    answer(&Stopped {
        note: if stopped.is_empty() {
            String::new()
        } else {
            STOP_NOTE.to_owned()
        },
        stopped,
    })
}

/// `cinematic.skip`'s answer from the engine's.
pub fn skipped(a: engine::cinematic_skip::Answer, tick: Option<u64>) -> Skipped {
    Skipped {
        skipped: a.skipped,
        why: a.why,
        tick,
    }
}

/// Write `p`'s position and orientation into the camera point it names.
/// Returns the point as the scenario then holds it.
pub fn point_set(m: &mut dyn GuestMemory, p: &PointSetParams) -> Result<Point, RpcError> {
    let finite = |v: &[f32]| v.iter().all(|x| x.is_finite() && x.abs() < 1.0e6);
    if p.position.is_some_and(|v| !finite(&v)) {
        return Err(invalid("position: three finite world coordinates"));
    }
    if p.orientation.is_some_and(|v| !finite(&v)) {
        return Err(invalid("orientation: yaw, pitch and roll in radians"));
    }
    if p.position.is_none() && p.orientation.is_none() {
        return Err(invalid("position or orientation: what to give the point"));
    }
    let (at, rows) = block(m, level::CAMERA_POINTS)?;
    let points: Vec<level::CameraPoint> = rows
        .iter()
        .filter_map(|e| level::CameraPoint::parse(e))
        .collect();
    let index = match (p.index, p.name.as_deref()) {
        (Some(i), _) => {
            let i = i as usize;
            if i >= points.len() {
                return Err(invalid(format!(
                    "index: no camera point {i} (the loaded scenario has {})",
                    points.len()
                )));
            }
            i
        }
        (None, Some(n)) => points
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(n))
            .ok_or_else(|| {
                invalid(format!(
                    "name: no camera point {n:?} in the loaded scenario (it has {})",
                    points.len()
                ))
            })?,
        (None, None) => return Err(invalid("index or name: which camera point")),
    };
    let mut point = points[index].clone();
    if let Some(v) = p.position {
        point.position = v;
    }
    if let Some(v) = p.orientation {
        point.orientation = v;
    }
    let mut e = rows[index].clone();
    point.place(&mut e);
    m.write(at.wrapping_add((index * level::CAMERA_POINTS.1) as u32), &e)
        .map_err(fault)?;
    Ok(Point {
        index: index as u32,
        name: point.name,
        position: point.position,
        orientation: point.orientation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use hs::fixture::{Builtin, Exe, Tables};

    const SCNR: u32 = 0x8110_0000;
    const POINTS: u32 = 0x8111_0000;
    const FLAGS: u32 = 0x8112_0000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(points::SCENARIO.base, SCNR);
        g.put(SCNR, &[0; 0x3e0]);
        let cams = [
            level::CameraPoint {
                name: "cam_a".into(),
                position: [1.0, 2.0, 3.0],
                orientation: [0.5, 0.0, 0.0],
            },
            level::CameraPoint {
                name: "cam_b".into(),
                position: [4.0, 5.0, 6.0],
                orientation: [0.0, 0.25, 0.0],
            },
        ];
        g.put_u32(SCNR + level::CAMERA_POINTS.0 as u32, cams.len() as u32);
        g.put_u32(SCNR + level::CAMERA_POINTS.0 as u32 + 4, POINTS);
        for (i, c) in cams.iter().enumerate() {
            let mut e = level::camera_point_element(c);
            e[0] = 7;
            g.put(POINTS + (i * level::CAMERA_POINTS.1) as u32, &e);
        }
        let flag = level::Flag {
            name: "flag_one".into(),
            position: [7.0, 8.0, 9.0],
            facing: [1.0, 0.0],
        };
        g.put_u32(SCNR + level::FLAGS.0 as u32, 1);
        g.put_u32(SCNR + level::FLAGS.0 as u32 + 4, FLAGS);
        g.put(FLAGS, &level::flag_element(&flag));
        g
    }

    #[test]
    fn the_loaded_scenarios_points_and_flags_read() {
        let g = guest();
        let points = camera_points(&g).unwrap();
        assert_eq!(points.len(), 2);
        assert_eq!((points[1].index, points[1].name.as_str()), (1, "cam_b"));
        assert_eq!(points[1].position, [4.0, 5.0, 6.0]);
        assert_eq!(points[1].orientation, [0.0, 0.25, 0.0]);
        let flags = flags(&g).unwrap();
        assert_eq!(flags.len(), 1);
        assert_eq!(
            (flags[0].name.as_str(), flags[0].position),
            ("flag_one", [7.0, 8.0, 9.0])
        );
        // No scenario, and a block that cannot be one, are named.
        let mut none = FakeGuest::new();
        none.put_u32(points::SCENARIO.base, 0);
        assert_eq!(camera_points(&none).unwrap_err().code, code::UNAVAILABLE);
        let mut bad = guest();
        bad.put_u32(SCNR + level::CAMERA_POINTS.0 as u32, 0x10_0000);
        assert_eq!(camera_points(&bad).unwrap_err().code, code::UNAVAILABLE);
    }

    #[test]
    fn point_set_writes_only_the_place_of_the_named_point() {
        let mut g = guest();
        let set = |g: &mut FakeGuest, p: Value| point_set(g, &serde_json::from_value(p).unwrap());
        let before = block(&g, level::CAMERA_POINTS).unwrap().1;
        let p = set(
            &mut g,
            serde_json::json!({"name": "CAM_B", "position": [9.0, 9.5, 10.0]}),
        )
        .unwrap();
        assert_eq!((p.index, p.name.as_str()), (1, "cam_b"));
        assert_eq!(p.position, [9.0, 9.5, 10.0]);
        // The orientation it was not given stays.
        assert_eq!(p.orientation, [0.0, 0.25, 0.0]);
        let after = block(&g, level::CAMERA_POINTS).unwrap().1;
        assert_eq!(after[0], before[0]);
        assert_eq!(
            after[1][..level::POINT_POSITION],
            before[1][..level::POINT_POSITION]
        );
        assert_eq!(camera_points(&g).unwrap()[1].position, [9.0, 9.5, 10.0]);
        let p = set(
            &mut g,
            serde_json::json!({"index": 0, "orientation": [1.0, 0.5, 0.25]}),
        )
        .unwrap();
        assert_eq!(
            (p.position, p.orientation),
            ([1.0, 2.0, 3.0], [1.0, 0.5, 0.25])
        );
        for bad in [
            serde_json::json!({"index": 2, "position": [0.0, 0.0, 0.0]}),
            serde_json::json!({"name": "nope", "position": [0.0, 0.0, 0.0]}),
            serde_json::json!({"position": [0.0, 0.0, 0.0]}),
            serde_json::json!({"index": 0}),
            serde_json::json!({"index": 0, "position": [0.0, 1.0e9, 0.0]}),
        ] {
            let e = set(&mut g, bad.clone()).unwrap_err();
            assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {}", e.message);
        }
    }

    /// Invented tables: `intro` (static) is a cutscene that calls `helper`,
    /// `helper` (static) is not one, `opening` (dormant) is one with a
    /// wait.
    fn tables() -> (Scenario, Catalog) {
        let b = |returns, parameters: &[u16]| Builtin {
            returns,
            parameters: parameters.to_vec(),
            ..Builtin::default()
        };
        let mut types: Vec<String> = (0..62).map(|i| format!("invented_{i}")).collect();
        for (i, n) in [
            (4, "void"),
            (5, "boolean"),
            (7, "short"),
            (21, "cutscene_camera_point"),
        ] {
            types[i] = n.to_owned();
        }
        // One builtin a name: 0 and 6 take their own arguments.
        let own = Builtin {
            returns: 4,
            flags: 2,
            ..Builtin::default()
        };
        let exe = Exe {
            types,
            builtins: vec![
                own.clone(),
                b(4, &[]),
                b(4, &[21, 7]),
                b(4, &[7]),
                b(5, &[]),
                b(4, &[]),
                own,
            ],
            ..Exe::default()
        };
        let mut t = Tables::new();
        let root = t.call(1, "invented_noop", 4, &[]);
        t.script("helper", 3, 4, root);
        let start = t.call(5, "cinematic_start", 4, &[]);
        let cam = t.literal(21, "cam_a", 0);
        let zero = t.value(7, 0);
        let set = t.call(2, "camera_set", 4, &[cam, zero]);
        let thirty = t.value(7, 30);
        let wait = t.call(3, "sleep", 4, &[thirty]);
        let helper = t.script_call(0, "helper", 4, &[]);
        let root = t.call(0, "begin", 4, &[start, set, wait, helper]);
        t.script("intro", 3, 4, root);
        let test = t.call(4, "invented_ready", 5, &[]);
        let until = t.call(6, "sleep_until", 4, &[test]);
        let cam = t.literal(21, "cam_b", 1);
        let ticks = t.value(7, 45);
        let set = t.call(2, "camera_set", 4, &[cam, ticks]);
        let root = t.call(0, "begin", 4, &[until, set]);
        t.script("opening", 1, 4, root);
        (t.scenario(), exe.catalog())
    }

    #[test]
    fn the_cutscenes_are_the_scripts_that_take_the_camera() {
        let (scenario, mut catalog) = tables();
        catalog.observe(&scenario).unwrap();
        let rows = cinematics(&scenario, &catalog, &|script| {
            if script == 2 {
                ("sleeping", Some(90))
            } else {
                ("idle", None)
            }
        })
        .unwrap();
        let names: Vec<_> = rows
            .iter()
            .map(|c| (c.name.as_str(), c.script, c.kind.as_str()))
            .collect();
        assert_eq!(names, [("intro", 1, "static"), ("opening", 2, "dormant")]);
        let intro = &rows[0];
        assert_eq!(
            (intro.ticks, intro.open, intro.state.as_str()),
            (30, 0, "idle")
        );
        assert_eq!(intro.camera_points, ["cam_a"]);
        let calls: Vec<_> = intro
            .events
            .iter()
            .map(|e| (e.tick, e.track.as_str(), e.call.as_str()))
            .collect();
        assert_eq!(
            calls,
            [
                (0, "control", "cinematic_start"),
                (0, "camera", "camera_set"),
                (30, "script", "helper")
            ]
        );
        let opening = &rows[1];
        assert_eq!((opening.open, opening.ticks), (1, 45));
        assert_eq!(
            (opening.state.as_str(), opening.wake),
            ("sleeping", Some(90))
        );
        assert!(opening.events[1].after_open);
    }

    /// `cinematic.skip` over a guest in a cutscene: the press's bytes, then
    /// the reasons it gives when it does nothing.
    #[test]
    fn skip_asks_as_the_press_does_and_says_why_not() {
        use engine::cinematic_skip::{self as cs, ask};
        const BLOCK: u32 = 0x8130_0000;
        let mut g = FakeGuest::new();
        g.put_u32(cs::CINEMATIC, BLOCK).put_u8(BLOCK + cs::SKIP, 1).put_u8(BLOCK + cs::OUTRO, 0);
        g.put_u32(cs::SAVE_LEVEL, 0).put_u8(cs::SAVING, 0).put_u8(cs::BSP_PENDING, 1);
        g.put_u8(cs::REQUEST, 0).put_u8(cs::REVERT_NOW, 0);
        let s = skipped(ask(&mut g).unwrap(), Some(40));
        assert!(s.skipped, "{}", s.why);
        assert_eq!(s.tick, Some(40));
        assert_eq!(g.u8(cs::REQUEST).unwrap(), 1);
        assert_eq!(g.u8(cs::BSP_PENDING).unwrap(), 0);
        let again = skipped(ask(&mut g).unwrap(), None);
        assert_eq!((again.skipped, again.why.as_str()), (false, cs::PENDING));
        g.put_u8(cs::REQUEST, 0).put_u8(BLOCK + cs::SKIP, 0);
        let none = skipped(ask(&mut g).unwrap(), None);
        assert_eq!((none.skipped, none.why.as_str()), (false, cs::NOT_SKIPPABLE));
        let v = serde_json::to_value(&none).unwrap();
        assert_eq!(v["skipped"], false);
        assert!(v.get("tick").is_none());
    }

    #[test]
    fn a_thread_reads_as_idle_running_sleeping_or_dormant() {
        assert_eq!(thread_state(None, Some(10)), ("idle", None));
        assert_eq!(
            thread_state(Some(ThreadState::Finished), Some(10)),
            ("idle", None)
        );
        assert_eq!(
            thread_state(Some(ThreadState::Dormant), Some(10)),
            ("dormant", None)
        );
        assert_eq!(
            thread_state(Some(ThreadState::Waiting(0)), Some(10)),
            ("running", None)
        );
        assert_eq!(
            thread_state(Some(ThreadState::Waiting(40)), Some(10)),
            ("sleeping", Some(40))
        );
        assert_eq!(
            thread_state(Some(ThreadState::Waiting(40)), None),
            ("running", None)
        );
    }

    #[test]
    fn without_a_maps_scripts_the_acts_say_so() {
        // No test of this crate loads the engine's VM.
        assert_eq!(play("intro", Some(1)).unwrap_err().code, code::UNAVAILABLE);
        assert_eq!(stop(None).unwrap_err().code, code::UNAVAILABLE);
        assert_eq!(play("  ", None).unwrap_err().code, code::INVALID_PARAMS);
        assert!(parse::<wire::PlayParams>(Value::Null).is_err());
        assert_eq!(parse::<wire::StopParams>(Value::Null).unwrap().name, None);
    }
}
