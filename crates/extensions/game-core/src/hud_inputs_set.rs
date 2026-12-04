//! `hud.inputs.set`: HUD inputs held for the HUD's draw only
//! (docs/apps/studio/benches.md, "1. HUD", slice H3 and decision 3).
//!
//! `{inputs: {<name or input byte>: number | null}, clear?: bool}`. A number
//! holds the input, `null` lets it go, `clear` lets every one go first. The
//! table is `render_bridge::hud_held`'s: the Rust walk reads it when it
//! gives a widget its four inputs, and nothing in the simulation does, so a
//! held shield changes the picture and not the player. Answers the table now
//! held, `{held: {"<byte>": value}}`.

use std::collections::BTreeMap;

use agent_proto::{RpcError, code, method};
use serde_json::{Value, json};

/// One change: hold `Some(value)` or let go of `None`.
type Change = (u8, Option<f32>);

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, why)
}

/// An input key: a name (`shield`), a decimal byte (`16`) or a hex one (`0x31`).
fn input_of(key: &str) -> Result<u8, RpcError> {
    if let Some(n) = render_bridge::hud_held::named(key) {
        return Ok(n);
    }
    let parsed = match key.strip_prefix("0x") {
        Some(hex) => u8::from_str_radix(hex, 16).ok(),
        None => key.parse::<u8>().ok(),
    };
    parsed.ok_or_else(|| invalid(format!("inputs.{key}: not an input name (shield, body, frags, plasmas, heat, rounds, battery) or a byte")))
}

/// Reads the params: whether to clear first, and the changes in key order.
pub fn changes(params: &Value) -> Result<(bool, Vec<Change>), RpcError> {
    let Some(obj) = params.as_object() else {
        return Err(invalid("hud.inputs.set wants {inputs: {<name>: number|null}, clear?: bool}"));
    };
    if let Some(k) = obj.keys().find(|k| !matches!(k.as_str(), "inputs" | "clear")) {
        return Err(invalid(format!("hud.inputs.set takes inputs and clear, not {k:?}")));
    }
    let clear = match obj.get("clear") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| invalid("clear: wants true or false"))?,
    };
    let mut out = Vec::new();
    match obj.get("inputs") {
        None if clear => {}
        None => return Err(invalid("inputs: wants an object of input names to numbers")),
        Some(v) => {
            let map = v.as_object().ok_or_else(|| invalid("inputs: wants an object of input names to numbers"))?;
            for (key, value) in map {
                let held = match value {
                    Value::Null => None,
                    v => {
                        let n = v
                            .as_f64()
                            .filter(|n| n.is_finite())
                            .ok_or_else(|| invalid(format!("inputs.{key}: wants a finite number or null")))?;
                        Some(n as f32)
                    }
                };
                out.push((input_of(key)?, held));
            }
        }
    }
    Ok((clear, out))
}

/// The held table as the answer.
fn answer(table: BTreeMap<u8, f32>) -> Value {
    let held: serde_json::Map<String, Value> = table.into_iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
    json!({ "held": held })
}

/// Applies params to the table, answering what is held.
pub fn set(params: &Value) -> Result<Value, RpcError> {
    let (clear, changes) = changes(params)?;
    if clear {
        render_bridge::hud_held::clear();
    }
    for (input, value) in changes {
        render_bridge::hud_held::set(input, value);
    }
    Ok(answer(render_bridge::hud_held::table()))
}

/// Registers `hud.inputs.set` on `agent`.
pub fn install(agent: &agent::Agent) {
    agent.add_method(method::HUD_INPUTS_SET, agent::Access::Act, |params| set(&params));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_bytes_name_the_same_inputs_and_bad_params_are_refused_by_name() {
        let (clear, c) = changes(&json!({"inputs": {"shield": 0.6, "0x38": 0.1, "20": null}})).unwrap();
        assert!(!clear);
        let mut c = c;
        c.sort_by_key(|(i, _)| *i);
        assert_eq!(c, vec![(16, Some(0.6)), (20, None), (0x38, Some(0.1))]);

        assert_eq!(changes(&json!({"clear": true})).unwrap(), (true, vec![]));
        for p in [
            json!(null),
            json!({}),
            json!({"inputs": 3}),
            json!({"inputs": {"nope": 1}}),
            json!({"inputs": {"shield": "x"}}),
            json!({"inputs": {"300": 1}}),
            json!({"clear": 1, "inputs": {}}),
            json!({"inputs": {}, "also": 1}),
        ] {
            assert_eq!(changes(&p).unwrap_err().code, code::INVALID_PARAMS, "{p}");
        }
    }

    /// One test holds the process's table from start to end.
    #[test]
    fn a_set_holds_the_input_for_the_walk_and_a_clear_lets_it_go() {
        let a = set(&json!({"clear": true, "inputs": {"shield": 0.6, "heat": 0.25}})).unwrap();
        assert_eq!(a["held"]["16"], json!(0.6f32));
        let mut v = [1.0, 1.0, 1.0, 1.0];
        render_bridge::hud_held::apply(&[16, 0x31, 0, 0], &mut v);
        assert_eq!(v, [0.6, 0.25, 1.0, 1.0]);
        let a = set(&json!({"inputs": {"shield": null}})).unwrap();
        assert_eq!(a["held"].as_object().unwrap().len(), 1);
        let a = set(&json!({"clear": true})).unwrap();
        assert!(a["held"].as_object().unwrap().is_empty());
    }
}
