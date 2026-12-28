//! Scenario scripts and globals at the interpreter's current tick boundary.
use std::collections::BTreeMap;

use agent_proto::hs::{ThreadAt, ThreadRow};
use agent_proto::{RpcError, code};
use guest_layout::{GuestMemory, MemFault, datum::{DatumArray, layout}, points};
use serde_json::{Value, json};

use crate::{Access, Agent};

use engine::hs_actions;
use engine::hs_pool::{EXTERNALS, GLOBALS as CELLS, THREADS};
// hs_new_map at 0x20915f offsets scenario globals past the external cells.
const EXTERNAL_CELLS: usize = EXTERNALS as usize;
const KINDS: [&str; 6] = ["startup", "dormant", "continuous", "static", "stub", "command"];

pub fn install(agent: &Agent) {
    agent.add_game_method("hs.threads", Access::Read, |_, ctx| ctx.with_guest(|m| threads(m)));
    agent.add_game_method("hs.player_actions", Access::Read, |_, ctx| ctx.with_guest(|m| player_actions(m)));
    agent.add_game_method("hs.globals", Access::Read, |_, ctx| ctx.with_guest(|m| globals(m)));
    agent.add_game_method("hs.faults", Access::Read, |params, _| {
        let script = name_filter(&params, "script")?;
        let since = fault_since(&params)?;
        engine::hs_runtime::inspect(|vm| faults(vm, script.as_deref(), since))|params, _| {
        let script = name_filter(&params, "script")?;
        engine::hs_runtime::inspect(|vm| faults(vm, script.as_deref()))
            .ok_or_else(|| unavailable("no map's scripts are loaded"))
    });
    agent.add_game_method("hs.calls", Access::Read, |params, _| {
        let query = CallQuery::parse(&params)?;
        let (named, next) = engine::hs_runtime::recent_calls(query.since)
            .ok_or_else(|| unavailable("no map's scripts are loaded"))?;
        Ok(calls(named, next, &query))
    });
    crate::hs_eval::install(agent);
    crate::hs_stops::install(agent);
}

/// Where the thread in each slot of the VM stands, and whether it is held.
type Standing = BTreeMap<usize, (Option<ThreadAt>, bool)>;

fn standing(vm: &hs::vm::Vm<'_>) -> Standing {
    vm.threads()
        .map(|(slot, _)| {
            let at = vm.position(slot).and_then(|p| {
                let within = vm.scenario().scripts().get(usize::from(p.within))?;
                let place = vm.scenario().place(usize::from(p.within), p.datum)?;
                Some(ThreadAt { token: place.token as u32, line: place.line, within: within.name().ok()?.to_owned() })
            });
            (slot, (at, vm.is_held(slot)))
        })
        .collect()
}

fn name_filter(params: &Value, key: &str) -> Result<Option<String>, RpcError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(RpcError::new(code::INVALID_PARAMS, format!("{key}: a name"))),
    }
}

/// `hs.faults`'s `since`: the `next` of an earlier answer.
fn fault_since(params: &Value) -> Result<usize, RpcError> {
    match params.get("since") {
        None | Some(Value::Null) => Ok(0),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| RpcError::new(code::INVALID_PARAMS, "since: an earlier answer's next, 0 or more")),
    }
}

/// Where `fault` is in the scripts' text: in the thread's own script, or in
/// a static one it called. Writes the text of each script it looks in.
fn fault_place(vm: &hs::vm::Vm<'_>, fault: &hs::vm::Fault) -> Option<ThreadAt> {
    if fault.expression == hs::Datum::NULL {
        return None;
    }
    let own = usize::from(fault.script?);
    let scenario = vm.scenario();
    let others = (0..scenario.scripts().len()).filter(|i| *i != own);
    std::iter::once(own).chain(others).find_map(|i| {
        let place = scenario.place(i, fault.expression)?;
        Some(ThreadAt { token: place.token as u32, line: place.line, within: scenario.scripts()[i].name().ok()?.to_owned() })
    })
}

/// The function `error` is about, as the map's scripts spell it.
fn fault_function(vm: &hs::vm::Vm<'_>, error: &hs::vm::VmError) -> Option<String> {
    use hs::vm::VmError as E;
    let (E::NullEvaluator { index } | E::UnsupportedCustom { index } | E::Argument { index, .. } | E::Engine { index, .. }) = error else {
        return None;
    };
    vm.catalog().function(*index).ok().and_then(|f| f.name()).map(str::to_owned)
}

/// Faults stay available to the game and other readers. The VM records
/// the failing thread and expression but does not timestamp a fault. Those
/// before `since` were answered already.
fn faults(vm: &hs::vm::Vm<'_>, filter: Option<&str>, since: usize) -> Value {
    let mut rows = Vec::new();
    for fault in vm.faults().iter().skip(since) {
        let script = fault
            .script
            .and_then(|i| vm.scenario().scripts().get(usize::from(i)))
            .and_then(|s| s.name().ok());
        if let Some(want) = filter
            && !script.is_some_and(|s| s.eq_ignore_ascii_case(want))
        {
            continue;
        }
        let expression = (fault.expression != hs::Datum::NULL)
            .then(|| format!("{:#010x}", fault.expression.0));
        rows.push(json!({
            "thread": fault.thread,
            "script": script,
            "script_index": fault.script,
            "expression": expression,
            "at": fault_place(vm, fault),
            "builtin": fault_function(vm, &fault.error),
            "error": fault.error.to_string(),
        }));
    }
    json!({"faults":rows,"next":vm.faults().len()})
}

/// The calls `hs.calls` answers by default, and at most.
const CALLS_DEFAULT: usize = 256;
const CALLS_MAX: usize = engine::hs_runtime::calls::CAPACITY;

/// `hs.calls`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CallQuery {
    /// Only calls with `seq` at or after this.
    since: u64,
    /// The newest this many of the calls that match.
    limit: usize,
    /// Only calls in this script: the thread's or the static one it is in.
    script: Option<String>,
    /// Only calls of this builtin.
    builtin: Option<String>,
}

impl CallQuery {
    fn parse(params: &Value) -> Result<Self, RpcError> {
        let bad = |what: &str| RpcError::new(code::INVALID_PARAMS, what.to_owned());
        let since = match params.get("since") {
            None | Some(Value::Null) => 0,
            Some(v) => v.as_u64().ok_or_else(|| bad("since: a call's seq, 0 or more"))?,
        };
        let limit = match params.get("limit") {
            None | Some(Value::Null) => CALLS_DEFAULT,
            Some(v) => match v.as_u64() {
                Some(n) if (1..=CALLS_MAX as u64).contains(&n) => n as usize,
                _ => return Err(bad(&format!("limit: 1 to {CALLS_MAX}"))),
            },
        };
        Ok(Self {
            since,
            limit,
            script: name_filter(params, "script")?,
            builtin: name_filter(params, "builtin")?,
        })
    }
}

/// The calls `query` asks for, oldest first, and the `seq` to ask from next.
fn calls(named: Vec<engine::hs_runtime::calls::Named>, next: u64, query: &CallQuery) -> Value {
    let is = |name: &Option<String>, want: &str| name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(want));
    let matching: Vec<_> = named
        .into_iter()
        .filter(|c| query.script.as_deref().is_none_or(|s| is(&c.script, s) || is(&c.within, s)))
        .filter(|c| query.builtin.as_deref().is_none_or(|b| is(&c.builtin, b)))
        .collect();
    let skip = matching.len().saturating_sub(query.limit);
    let rows: Vec<Value> = matching[skip..]
        .iter()
        .map(|c| {
            json!({"seq":c.call.seq,"tick":c.call.tick,"thread":c.call.thread,"script":c.script,
                   "within":c.within,"builtin":c.builtin,"index":c.call.index,"args":c.arguments,
                   "result":c.result.as_ref().map(result_json)})
        })
        .collect();
    json!({"calls":rows,"next":next})
}

/// A call's return value: `{type, value}`; an object handle is its bits in
/// hex, and null for the none handle.
fn result_json(v: &engine::hs_runtime::calls::Value) -> Value {
    use engine::hs_runtime::calls::Value as V;
    let value = match v {
        V::Boolean(b) => json!(b),
        V::Short(n) => json!(n),
        V::Long(n) => json!(n),
        V::Real(n) => json!(n),
        V::Text(t) => json!(t),
        V::Handle(h) => h.map_or(Value::Null, |h| json!(format!("{h:#010x}"))),
    };
    json!({"type":v.kind(),"value":value})
}

fn unavailable(message: &str) -> RpcError {
    RpcError::new(code::UNAVAILABLE, message)
}

fn fault(e: MemFault) -> RpcError {
    unavailable(&format!("HS state unreadable at {:#010x}", e.addr))
}

fn pointer(m: &dyn GuestMemory, at: u32) -> Result<u32, RpcError> {
    let p = m.u32(at).map_err(fault)?;
    if p == 0 { Err(unavailable("HS state has not been initialized")) } else { Ok(p) }
}

fn player_actions(m: &dyn GuestMemory) -> Result<Value, RpcError> {
    let control = pointer(m, hs_actions::PLAYER_CONTROL)?;
    if control.checked_add(hs_actions::UNTIL_RELEASE + 3).is_none() {
        return Err(unavailable("invalid player-control address"));
    }
    Ok(json!({
        "latched": m.u32(control + hs_actions::LATCHED).map_err(fault)?,
        "capture": m.u32(control + hs_actions::CAPTURE).map_err(fault)?,
        "until_release": m.u32(control + hs_actions::UNTIL_RELEASE).map_err(fault)?,
    }))
}

fn definitions(m: &dyn GuestMemory, offset: u32) -> Result<(usize, u32), RpcError> {
    let at = pointer(m, points::SCENARIO.base)?.checked_add(offset)
        .ok_or_else(|| unavailable("invalid scenario address"))?;
    let count = m.u32(at).map_err(fault)? as usize;
    let address = at.checked_add(4).ok_or_else(|| unavailable("invalid scenario address"))?;
    let defs = m.u32(address).map_err(fault)?;
    if count > 0x8000 || (count > 0 && (defs == 0 || defs.checked_add(count as u32 * 40).is_none())) {
        return Err(unavailable("invalid HS definition table"));
    }
    Ok((count, defs))
}

fn name(m: &dyn GuestMemory, at: u32) -> Result<String, RpcError> {
    let mut bytes = [0; 32];
    m.read(at, &mut bytes).map_err(fault)?;
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

fn threads(m: &dyn GuestMemory) -> Result<Value, RpcError> {
    Ok(json!({"threads":rows(m)?}))
}

/// The guest's thread records, with what the VM knows of where each stands.
pub(crate) fn rows(m: &dyn GuestMemory) -> Result<Vec<ThreadRow>, RpcError> {
    let mut standing = engine::hs_runtime::inspect(standing).unwrap_or_default();
    let (count, defs) = definitions(m, 0x1b8)?;
    let array = DatumArray::at(pointer(m, THREADS)?);
    // The guest's records mirror the VM's threads; the map's load sized the
    // array (engine::hs_pool), so its own capacity bounds the slots.
    let used = array.header_field(m, layout::HIGH_WATER).map_err(fault)?;
    let records = array.header_field(m, layout::MAXIMUM_COUNT).map_err(fault)?;
    if !(0..=records).contains(&used) || records > hs::vm::RETAIL_THREADS as i32 {
        return Err(unavailable("invalid HS thread count"));
    }
    let mut out = Vec::new();
    for slot in 0..used {
        let Some(at) = array.get_absolute(m, slot).map_err(fault)? else { continue };
        let category = m.u8(at + 2).map_err(fault)?;
        let index = m.u16(at + 4).map_err(fault)? as usize;
        let (script, kind) = if matches!(category, 0 | 4) && index < count {
            let def = defs + index as u32 * 40;
            let kind = m.u16(def + 32).map_err(fault)? as usize;
            (Some(name(m, def)?), KINDS.get(kind))
        } else {
            (None, None)
        };
        let (place, held) = standing.remove(&(slot as usize)).unwrap_or_default();
        out.push(ThreadRow {
            slot: slot as u32,
            category,
            script,
            kind: kind.map(|&k| k.to_owned()),
            wake: m.i32(at + 8).map_err(fault)?,
            at: place,
            held,
        });
    }
    Ok(out)
}

fn globals(m: &dyn GuestMemory) -> Result<Value, RpcError> {
    let (count, defs) = definitions(m, 0x1c0)?;
    let array = DatumArray::at(pointer(m, CELLS)?);
    if array.header_field(m, layout::MAXIMUM_COUNT).map_err(fault)? < (count + EXTERNAL_CELLS) as i32 {
        return Err(unavailable("invalid HS global count"));
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let def = defs + i as u32 * 40;
        let cell = array.get_absolute(m, (EXTERNAL_CELLS + i) as i32).map_err(fault)?
            .ok_or_else(|| unavailable("scenario global has no live cell"))?;
        let bits = m.u32(cell + 4).map_err(fault)?;
        let ty = m.u16(def + 32).map_err(fault)?;
        let mut value = json!({"bits": bits});
        let label = match ty {
            5 => { value["boolean"] = json!(bits as u8 != 0); "boolean" }
            6 => { value["real"] = json!(f32::from_bits(bits)); "real" }
            7 => { value["number"] = json!(bits as i16); "short" }
            8 => { value["number"] = json!(bits as i32); "long" }
            9 => "string",
            10 => "script",
            11 => "string_id",
            _ => "other",
        };
        out.push(json!({"name":name(m, def)?,"type":label,"type_index":ty,"value":value}));
    }
    Ok(json!({"globals":out}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn faults_keep_initializer_and_woken_script_errors_across_reads() {
        use hs::fixture::{Exe, Tables};
        use hs::vm::mock::{Policy, RecordingEngine};
        use hs::vm::{Vm, VmImage};

        let mut tables = Tables::new();
        let bad = tables.global(99, "missing", 7);
        tables.global_definition("timer", 7, bad);
        tables.script("bridge", 1, 7, bad);
        let scenario = tables.scenario();
        let catalog = Exe::default().catalog();
        let image = VmImage::without_stubs();
        let mut vm = Vm::new(&scenario, &catalog, &image);
        let mut engine = RecordingEngine::new(Policy::Neutral);
        vm.initialize(&mut engine).unwrap();
        assert_eq!(faults(&vm, Some("bridge"), 0), json!({"faults":[],"next":1}));
        let thread = vm.script_thread(0).unwrap();
        vm.wake_script(0).unwrap();
        vm.update(&mut engine);

        let all = faults(&vm, None, 0);
        assert_eq!(all["faults"].as_array().unwrap().len(), 2);
        assert_eq!(all["faults"][0]["script"], Value::Null);
        assert_eq!(all["faults"][0]["script_index"], Value::Null);
        let script = name_filter(&json!({"script":"BRIDGE"}), "script").unwrap();
        assert_eq!(faults(&vm, script.as_deref(), 0), json!({"faults":[{
            "thread":thread,"script":"bridge","script_index":0,"expression":null,
            "at":null,"builtin":null,"error":"global index 0x0063 out of range"
        }],"next":2}));
        assert_eq!(faults(&vm, None, 1)["faults"].as_array().unwrap().len(), 1, "since leaves out what was answered");
        assert_eq!(faults(&vm, None, 2), json!({"faults":[],"next":2}));
        assert!(fault_since(&json!({"since":-1})).is_err());
        assert_eq!(faults(&vm, None, 0), all);
        assert!(name_filter(&json!({"script":3}), "script").is_err());
    }

    #[test]
    fn player_actions_distinguish_a_press_from_a_script_claim() {
        let mut m = FakeGuest::new();
        m.put_u32(hs_actions::PLAYER_CONTROL, 0);
        assert!(player_actions(&m).is_err());
        m.put_u32(hs_actions::PLAYER_CONTROL, 0x1000)
            .put_u32(0x1004, 0x401).put_u32(0x1008, 0).put_u32(0x100c, 1);
        assert_eq!(player_actions(&m).unwrap(),
                   json!({"latched":0x401, "capture":0, "until_release":1}));
    }

    #[test]
    fn scenario_globals_follow_external_cells_and_keep_signed_values() {
        let mut m = FakeGuest::new();
        let index = EXTERNAL_CELLS as u32;
        m.put_u32(points::SCENARIO.base, 0x1000).put_u32(0x11c0, 1).put_u32(0x11c4, 0x2000)
            .put(0x2000, &[0;32]).put(0x2000, b"timer").put_u16(0x2020, 7)
            .put_u32(0x3000 + layout::MAXIMUM_COUNT, 3072)
            .put_u32(CELLS, 0x3000).put_u32(0x3000 + layout::ELEMENT_SIZE, 8)
            .put_u32(0x3000 + layout::HIGH_WATER, index + 1).put_u32(0x3000 + layout::DATA, 0x4000)
            .put_u16(0x4000 + 8 * index, 1).put_u32(0x4004 + 8 * index, 0xfffe);
        let v = globals(&m).unwrap();
        assert_eq!(v["globals"][0]["name"], "timer");
        assert_eq!(v["globals"][0]["value"], json!({"bits":65534,"number":-2}));
    }

    #[test]
    fn calls_filter_by_script_or_builtin_and_keep_the_newest() {
        use engine::hs_runtime::calls::{Named, Ring};
        use hs::vm::{Cell, Traced};
        let mut ring = Ring::new();
        let name = |s: &str| Some(s.to_owned());
        let rows = [
            (Some(0), Some(1), 22, "wake", "mission", Some("x05_01_setup"), "x05_score_01"),
            (Some(0), None, 597, "sound_impulse_start", "mission", None, "none"),
            (Some(2), None, 597, "sound_impulse_start", "x05_score_01", None, "none"),
        ];
        let named: Vec<Named> = rows
            .iter()
            .enumerate()
            .map(|(tick, &(script, within, index, builtin, s, w, arg))| {
                ring.record(tick as i32, &Traced { thread: 0, script, within, index, parameters: &[], arguments: &[Cell(0)] });
                let call = *ring.since(0).0.last().unwrap();
                Named { call, builtin: name(builtin), script: name(s), within: w.map(str::to_owned), arguments: vec![arg.to_owned()], result: (tick == 1).then_some(engine::hs_runtime::calls::Value::Boolean(false)) }
            })
            .collect();
        let all = CallQuery::parse(&json!({})).unwrap();
        assert_eq!((all.since, all.limit), (0, CALLS_DEFAULT));
        let v = calls(named.clone(), 3, &all);
        assert_eq!(v["next"], 3);
        assert_eq!(v["calls"][0], json!({"seq":0,"tick":0,"thread":0,"script":"mission","within":"x05_01_setup",
                                         "builtin":"wake","index":22,"args":["x05_score_01"],"result":null}));
        assert_eq!(v["calls"][1]["result"], json!({"type":"boolean","value":false}));
        let setup = CallQuery::parse(&json!({"script":"X05_01_SETUP"})).unwrap();
        assert_eq!(calls(named.clone(), 3, &setup)["calls"].as_array().unwrap().len(), 1, "the static script a call is in");
        let sounds = CallQuery::parse(&json!({"builtin":"sound_impulse_start","limit":1})).unwrap();
        let v = calls(named, 3, &sounds);
        assert_eq!(v["calls"].as_array().unwrap().len(), 1);
        assert_eq!(v["calls"][0]["script"], "x05_score_01", "the newest of those that match");
        assert!(CallQuery::parse(&json!({"limit":0})).is_err());
        assert!(CallQuery::parse(&json!({"since":-1})).is_err());
        assert!(CallQuery::parse(&json!({"script":3})).is_err());
    }

    #[test]
    fn live_script_threads_use_script_metadata_and_signed_wake() {
        let mut m = FakeGuest::new();
        m.put_u32(points::SCENARIO.base, 0x1000).put_u32(0x11b8, 1).put_u32(0x11bc, 0x2000)
            .put(0x2000, &[0;32]).put(0x2000, b"wave").put_u16(0x2020, 1)
            .put_u32(THREADS, 0x3000).put_u32(0x3000 + layout::ELEMENT_SIZE, 0x418)
            .put_u32(0x3000 + layout::HIGH_WATER, 2).put_u32(0x3000 + layout::DATA, 0x4000)
            .put_u32(0x3000 + layout::MAXIMUM_COUNT, 320)
            .put_u16(0x4000, 0).put_u16(0x4418, 8).put_u8(0x441a, 0)
            .put_u16(0x441c, 0).put_u32(0x4420, (-2i32) as u32);
        let v = threads(&m).unwrap();
        assert_eq!(v["threads"], json!([{"slot":1,"category":0,"script":"wave","kind":"dormant","wake":-2,
                                        "at":null,"held":false}]));
    }
}
