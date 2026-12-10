//! `player.appearance` (docs/extensions/agent/agent-api-sim.md, "The
//! appearance: `player.appearance`"): the local player's appearance as the
//! settings, the profile slot and the living player hold it, with every
//! choice's name; given fields, it sets them.
//!
//! A set goes to the settings store as `settings.set` would; the feature's
//! tick writes it into the slot and publishes it (the module above). The
//! answer is made before that tick, so `pending` says the slot does not
//! hold the settings yet.

use std::sync::Arc;

use agent::Access;
use agent_proto::{RpcError, code};
use guest_layout::memory::GuestMemory;
use serde_json::{Value, json};
use settings::Store;

use super::{FIELDS, Field, Look, Shared, local_slot, live_look, look_json, palette};

pub const METHOD: &str = "player.appearance";

fn invalid(m: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, m)
}

fn field_names() -> String {
    FIELDS.map(Field::name).join(", ")
}

/// The fields `params` sets, checked: `(field, value)` in [`FIELDS`]
/// order. A value is a choice's number or name.
pub fn parse(params: &Value) -> Result<Vec<(Field, i64)>, RpcError> {
    let o = match params {
        Value::Null => return Ok(Vec::new()),
        Value::Object(o) => o,
        _ => return Err(invalid("params must be an object")),
    };
    if let Some(k) = o.keys().find(|k| Field::by_name(k).is_none()) {
        return Err(invalid(format!("{k}: not a field; the fields are {}", field_names())));
    }
    let mut out = Vec::new();
    for f in FIELDS {
        let Some(v) = o.get(f.name()) else { continue };
        let parsed = agent::menu::setting_value(f.def(), v).map_err(|e| invalid(format!("{}: {e}", f.name())))?;
        out.push((f, parsed.as_int().unwrap_or(0)));
    }
    Ok(out)
}

/// The answer over the feature's settings and guest memory `m`
/// (unreadable memory reads as no slot and no player). `installed`: the
/// feature that applies the settings is on.
pub fn answer(shared: &Shared, m: &dyn GuestMemory, installed: bool) -> Value {
    let w = shared.wanted();
    let mut setting: Look = [0; 8];
    let fields: Vec<Value> = FIELDS
        .iter()
        .map(|&f| {
            let s = w[f as usize];
            setting[f.byte()] = s.value;
            let choice = f.choice(s.value);
            json!({
                "field": f.name(),
                "key": f.def().key,
                "label": f.def().label,
                "value": s.value,
                "name": choice.map(|c| c.name),
                "text": choice.map(|c| c.label),
                "set": s.set,
                "applies": f.applies().as_str(),
            })
        })
        .collect();
    let slot = local_slot(m).ok().flatten();
    let live = live_look(m).ok().flatten();
    // The look the tick compares the settings with: the slot's, and with no
    // slot the living player's.
    let held = slot.as_ref().map(|s| s.look).or_else(|| live.as_ref().map(|(_, l)| *l));
    let pending = held.is_some_and(|l| FIELDS.iter().any(|f| l[f.byte()] != setting[f.byte()]));
    let rgb = palette(m).unwrap_or_default();
    let colours: Vec<Value> = FIELDS[1]
        .choices()
        .iter()
        .map(|c| {
            json!({
                "index": c.value,
                "name": c.name,
                "label": c.label,
                "rgb": rgb.get(c.value as usize),
            })
        })
        .collect();
    let mut o = json!({
        "fields": fields,
        "setting": look_json(setting),
        "profile": slot.as_ref().map(|s| json!({
            "port": s.port,
            "name": s.profile,
            "look": look_json(s.look),
        })),
        "live": live.map(|(player, look)| json!({
            "player": player,
            "look": look_json(look),
        })),
        "pending": pending,
        "colours": colours,
        "feature": installed,
    });
    if !installed {
        o["note"] = json!("the appearance feature is off (H2_FEATURES=-appearance): the settings are kept, not put on the player");
    }
    o
}

/// Sets `fields` in `store`: the fields whose saved value changed.
pub fn set(store: &Store, fields: &[(Field, i64)]) -> Result<Vec<&'static str>, RpcError> {
    let mut changed = Vec::new();
    for &(f, v) in fields {
        let key = f.def().key;
        let out = store
            .set(key, settings::Value::Int(v))
            .map_err(|e| invalid(e.to_string()))?;
        if out.state.locked {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                format!("{key}: set by {} for this run", out.state.source),
            ));
        }
        if out.changed {
            changed.push(f.name());
        }
    }
    Ok(changed)
}

/// Adds `player.appearance` to `agent`, over the feature's settings and
/// the game's memory.
pub fn add_method(agent: &agent::Agent, rt: Arc<runtime::Runtime>, shared: Arc<Shared>, installed: bool) {
    agent.add_method(METHOD, Access::Act, move |params| {
        let fields = parse(&params)?;
        let changed = set(&shared.store, &fields)?;
        let mem = rt.memory();
        let mut o = answer(&shared, &*mem, installed);
        if !fields.is_empty() {
            o["changed"] = json!(changed);
        }
        Ok(o)
    });
}
