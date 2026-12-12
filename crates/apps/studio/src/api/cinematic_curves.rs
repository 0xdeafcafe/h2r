//! `cine.read`'s recording channels and `cine.set`'s `recording` edit
//! (docs/apps/studio/cinematics.md, "Recording curves"): an actor's
//! recording as channels of keys, and one channel's keys replaced.

use hs::recording_curves::Key;
use serde_json::{Value, json};
use studio_proto::code;

use super::cinematics::refusal;
use super::{P, Reply, err};
use crate::App;
use crate::app::cinematics::curves::curves_json;
use crate::app::cinematics::set_piece::Actor;

/// The actor's recording and its channels, when it plays one the map
/// has and the stream reads. `problem` says why a recording does not.
pub(crate) fn actor_recording(app: &App, actor: &Actor) -> Option<Value> {
    let name = app.cinematic_actor_recording(actor)?;
    Some(match app.cinematic_curves(&name) {
        Ok((curves, _)) => curves_json(&name, &curves),
        Err(e) => json!({"name": name, "problem": e.message()}),
    })
}

/// `cine.set {recording: {name, channel, keys}}`.
pub(crate) fn recording_set(app: &mut App, p: &P) -> Reply {
    let a = P(p.get("recording").unwrap_or(&Value::Null));
    let name = a.str("name")?.to_owned();
    let channel = a.str("channel")?.to_owned();
    let keys: Vec<Key> = serde_json::from_value(a.get("keys").cloned().unwrap_or(Value::Null))
        .map_err(|e| err(code::INVALID_PARAMS, format!("recording.keys: [{{tick, value, interp?: step|linear|smooth}}]: {e}")))?;
    let slot = app.cinematic_recording_set(&name, &channel, keys).map_err(refusal)?;
    let (curves, _) = app.cinematic_curves(&slot.name).map_err(refusal)?;
    let mut recording = curves_json(&slot.name, &curves);
    recording["index"] = json!(slot.index);
    Ok(json!({"landed": "recording", "recording": recording}))
}
