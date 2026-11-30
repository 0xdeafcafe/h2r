//! `guest.watch*` (docs/extensions/agent/agent-api-checks.md, "Guest call watch"):
//! the wire over `runtime::guest_watch`, which records the hits where the
//! runner dispatches a guest entry.

use agent_proto::guest_watch::{Count, Hit, ReadParams, WatchParams, WatchStatus, method};
use agent_proto::{At, RpcError, code};
use runtime::guest_watch as rt;
use serde_json::Value;

/// Whether `m` is answered here.
pub(crate) fn is_method(m: &str) -> bool {
    method::ALL.contains(&m)
}

fn params<T: serde::de::DeserializeOwned>(p: Value) -> Result<T, RpcError> {
    let p = if p.is_null() { serde_json::json!({}) } else { p };
    serde_json::from_value(p).map_err(|e| RpcError::new(code::INVALID_PARAMS, e.to_string()))
}

fn wire(active: bool, s: rt::Status, hits: Vec<rt::Hit>) -> Value {
    let hits = hits
        .into_iter()
        .map(|h| Hit {
            seq: h.seq,
            tick: h.tick,
            present: h.present,
            pc: format!("{:#x}", h.pc),
            eax: h.regs[0],
            ecx: h.regs[1],
            edx: h.regs[2],
            ebx: h.regs[3],
            esp: h.regs[4],
            ebp: h.regs[5],
            esi: h.regs[6],
            edi: h.regs[7],
            ret: h.ret,
            words: h.words,
        })
        .collect();
    let counts = s
        .addresses
        .iter()
        .zip(&s.counts)
        .map(|(a, n)| Count {
            address: format!("{a:#x}"),
            hits: *n,
        })
        .collect();
    serde_json::to_value(WatchStatus {
        active,
        limit: s.limit,
        total: s.total,
        counts,
        dropped: s.dropped,
        held: s.held,
        hits,
    })
    .expect("results serialise")
}

fn not_armed() -> RpcError {
    RpcError::new(code::INVALID_REQUEST, "no watch is armed")
}

pub(crate) fn handle(m: &str, p: Value, at: At) -> Result<Value, RpcError> {
    let mut v = body(m, p)?;
    if let Value::Object(o) = &mut v {
        o.insert("at".into(), serde_json::to_value(at).expect("stamps serialise"));
    }
    Ok(v)
}

fn body(m: &str, p: Value) -> Result<Value, RpcError> {
    match m {
        method::WATCH => {
            let p: WatchParams = params(p)?;
            let a = p.addresses.iter().map(|a| a.0).collect();
            let w = p.words.iter().map(|a| a.0).collect();
            let s = rt::arm(a, w, p.limit).map_err(|e| RpcError::new(code::INVALID_PARAMS, e))?;
            Ok(wire(true, s, vec![]))
        }
        method::READ => {
            let p: ReadParams = params(p)?;
            let (s, hits) = rt::read(p.clear).ok_or_else(not_armed)?;
            Ok(wire(true, s, hits))
        }
        method::STOP => {
            let (s, hits) = rt::disarm().ok_or_else(not_armed)?;
            Ok(wire(false, s, hits))
        }
        _ => Err(RpcError::new(code::METHOD_NOT_FOUND, m)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn code_of(r: Result<Value, RpcError>) -> i64 {
        r.unwrap_err().code
    }

    // One test: the watch is process-global.
    #[test]
    fn arm_read_stop_and_their_errors() {
        assert_eq!(code_of(body(method::READ, Value::Null)), code::INVALID_REQUEST);
        assert_eq!(code_of(body(method::STOP, Value::Null)), code::INVALID_REQUEST);
        for bad in [
            json!({}),
            json!({"addresses": []}),
            json!({"addresses": ["zz"]}),
            json!({"addresses": ["0x1"], "limit": 0}),
            json!({"addresses": ["0x1"], "nope": 1}),
        ] {
            assert_eq!(code_of(body(method::WATCH, bad)), code::INVALID_PARAMS);
        }
        let s = body(
            method::WATCH,
            json!({"addresses": ["0x234ebc", 2904751], "words": ["0x4670cd"], "limit": 8}),
        )
        .unwrap();
        assert_eq!(s["active"], true);
        assert_eq!(s["limit"], 8);
        assert_eq!(s["counts"][0]["address"], "0x234ebc");
        assert_eq!(s["counts"][1]["address"], "0x2c52af");
        // A second arm is refused while one is armed.
        assert_eq!(
            code_of(body(method::WATCH, json!({"addresses": [1]}))),
            code::INVALID_PARAMS
        );
        let r = body(method::READ, json!({"clear": true})).unwrap();
        assert_eq!((r["total"].clone(), r["hits"].clone()), (json!(0), json!([])));
        let s = body(method::STOP, Value::Null).unwrap();
        assert_eq!(s["active"], false);
    }
}
