//! `profile.entries` (docs/extensions/agent/agent-api-render.md, "Entry counts"): how
//! often each lifted function entry in a set is entered, over the wire.
//! `runtime::entry_count` does the counting; this parses the set, expands
//! ranges to the lifted entries in them, and lists every one, hit or not.

use agent_proto::guest_watch::Addr;
use agent_proto::{RpcError, code};
use runtime::Runtime;
use serde::Deserialize;
use serde_json::{Value, json};

/// The most addresses one set may hold.
pub const MAX_ADDRS: usize = 65536;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// Entry addresses to count.
    addrs: Option<Vec<Addr>>,
    /// `[start, end)` ranges: every lifted function entry inside is counted.
    ranges: Option<Vec<(Addr, Addr)>>,
    /// Zero the counts that are read.
    #[serde(default)]
    reset: bool,
}

fn invalid(m: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, m.into())
}

fn answer(rt: &Runtime, addrs: &[u32], reset: bool) -> Value {
    let rows: Vec<Value> = rt
        .entry_counts(addrs, reset)
        .into_iter()
        .map(|(a, n)| json!({"addr": format!("{a:#x}"), "entries": n}))
        .collect();
    let total: u64 = rows.iter().filter_map(|r| r["entries"].as_u64()).sum();
    let entered = rows.iter().filter(|r| r["entries"].as_u64() > Some(0)).count();
    json!({
        "watching": !rt.watched_entries().is_empty(),
        "rows": rows,
        "total": total,
        "entered": entered,
        "never": addrs.len() - entered,
        "reset": reset,
    })
}

/// The method. Neither `addrs` nor `ranges`: read the set already counted.
/// Both empty (or one empty, the other absent): stop counting and forget it.
pub fn handle(rt: &Runtime, v: Value) -> Result<Value, RpcError> {
    let p: Params = serde_json::from_value(if v.is_null() { json!({}) } else { v })
        .map_err(|e| invalid(e.to_string()))?;
    let asked = p.addrs.is_some() || p.ranges.is_some();
    let ranges: Vec<(u32, u32)> = p.ranges.unwrap_or_default().iter().map(|(a, b)| (a.0, b.0)).collect();
    if let Some(r) = ranges.iter().find(|r| r.0 >= r.1) {
        return Err(invalid(format!("range {:#x}..{:#x} is empty or backwards", r.0, r.1)));
    }
    let mut addrs: Vec<u32> = p.addrs.unwrap_or_default().iter().map(|a| a.0).collect();
    if !asked {
        return Ok(answer(rt, &rt.watched_entries(), p.reset));
    }
    if addrs.is_empty() && ranges.is_empty() {
        rt.clear_watched_entries();
        return Ok(answer(rt, &[], false));
    }
    addrs.extend(rt.read_dispatch(|d| d.lifted_entries_in(&ranges)));
    addrs.sort_unstable();
    addrs.dedup();
    if addrs.len() > MAX_ADDRS {
        return Err(invalid(format!("the set holds {} addresses; at most {MAX_ADDRS}", addrs.len())));
    }
    rt.watch_entries(&addrs).map_err(invalid)?;
    Ok(answer(rt, &addrs, p.reset))
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::{Dispatch, Guest};

    fn runtime_with(entries: &[u32]) -> std::sync::Arc<Runtime> {
        let mut d = Dispatch::default();
        for &a in entries {
            d.register_generated_rust(a, |_, _, _| Ok(runtime::TransferAbi::stop(0))).unwrap();
        }
        Runtime::new(Guest::new(), d)
    }

    #[test]
    fn a_range_lists_every_lifted_entry_in_it_hit_or_not() {
        let rt = runtime_with(&[0x337000, 0x337100, 0x388000, 0x400000]);
        let r = handle(&rt, json!({"ranges": [["0x337000", "0x388000"]]})).unwrap();
        assert_eq!(r["rows"], json!([
            {"addr": "0x337000", "entries": 0},
            {"addr": "0x337100", "entries": 0},
        ]));
        assert_eq!((r["total"].clone(), r["entered"].clone(), r["never"].clone()), (json!(0), json!(0), json!(2)));
        assert_eq!(r["watching"], true);
        // The runner's counting is tested in runtime (tests/runner.rs).
        let r = handle(&rt, json!({"addrs": [0x337100, "0x500000"], "reset": true})).unwrap();
        assert_eq!(r["total"], 0);
        assert_eq!(r["rows"][1], json!({"addr": "0x500000", "entries": 0}));
        assert_eq!(handle(&rt, Value::Null).unwrap()["rows"].as_array().unwrap().len(), 3, "reads the set kept: the two ranged entries and 0x500000");
    }

    #[test]
    fn an_empty_set_stops_and_bad_params_are_refused() {
        let rt = runtime_with(&[0x1000]);
        handle(&rt, json!({"addrs": [0x1000]})).unwrap();
        let r = handle(&rt, json!({"addrs": []})).unwrap();
        assert_eq!((r["watching"].clone(), r["rows"].clone()), (json!(false), json!([])));
        assert!(rt.watched_entries().is_empty());
        for bad in [
            json!({"ranges": [["0x2000", "0x1000"]]}),
            json!({"ranges": [["0x2000", "0x2000"]]}),
            json!({"addrs": ["zz"]}),
            json!({"nope": 1}),
            json!({"addrs": [0x1000], "reset": "yes"}),
        ] {
            assert_eq!(handle(&rt, bad.clone()).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
        }
    }
}
