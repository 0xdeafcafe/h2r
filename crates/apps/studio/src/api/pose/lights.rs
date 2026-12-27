//! `pose.lights` and `pose.light` (docs/apps/studio/agent-api/
//! agent-api-pose.md, "Lighting"): the stage's light rig, its presets and
//! the rigs saved under the data root, through the `app::stage_light`
//! functions the Light and background pane's Lighting card calls.

use serde_json::{Map, Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::stage_light::{PRESETS, Rig};

pub(super) const LIGHTS: MethodDef = def(
    m::POSE_LIGHTS,
    "The stage's light as the Light and background pane's Lighting card shows it: the fixed presets (each its id, label, tip and rig), the rigs saved under the data root (studio/pose-lights.json), and the stage's rig: `name` the preset or saved rig it came from, `(changed)` after it once edited, and `record` the lighting record the game's object shaders take from it at the stage's camera (the ambient and two lights; null with no character drawn). A rig: `key`, `fill`, `rim` each {yaw, pitch (degrees, yaw 0 from the right, 90 from behind, 180 from the left, 270 from the camera), colour [r,g,b] 0..1, strength (key and rim 0 to 4, fill 0 to 2)}, `ambient` {sky, ground, strength 0 to 2}, `follow_camera`, `exposure` (-3 to 3 stops)",
    "{}",
    r#"{"presets":"[{id,label,tip,rig}]","saved":"[{name,rig}]","current":"{name,preset,changed,rig,record}"}"#,
    "{}",
);
pub(super) const LIGHT: MethodDef = def(
    m::POSE_LIGHT,
    "Set the stage's light as the Lighting card does: `preset` a fixed preset's id or label or a saved rig's name first (L and Shift+L step the fixed ones), then any of `key`, `fill`, `rim` ({yaw?, pitch?, colour?, strength?}), `ambient` ({sky?, ground?, strength?}), `follow_camera`, `exposure` over it, each value clamped to its range; `reset` puts back the preset or saved rig it came from; `save_as` keeps the rig under that name (a fixed preset's name is refused). Not on the undo stack. The reply is pose.lights' `current`",
    r#"{"preset?":"string","key?":"{yaw?,pitch?,colour?,strength?}","fill?":"{...}","rim?":"{...}","ambient?":"{sky?,ground?,strength?}","follow_camera?":"boolean","exposure?":"number","reset?":"boolean","save_as?":"string"}"#,
    r#"{"name":"string","preset":"string|null","changed":"boolean","rig":"{key,fill,rim,ambient,follow_camera,exposure}","record":"{ambient,primary,primary_direction,secondary,secondary_direction}|null","saved?":"string (the file written)"}"#,
    r#"{"preset":"dusk","exposure":0.5}"#,
);

/// A rig as JSON.
pub(super) fn rig_json(r: &Rig) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}

/// The stage's rig, its name and its record at the stage's camera.
fn current(app: &mut App) -> Value {
    let record = app.pose_picture().ok().and_then(|f| f.pose.model.clone()).map(|model| {
        let camera = app.pose.view.camera(&model, [640, 480]);
        let l = app.pose.light.rig.object_light(&camera);
        json!({
            "ambient": l.ambient,
            "primary": l.primary,
            "primary_direction": l.primary_direction,
            "secondary": l.secondary,
            "secondary_direction": l.secondary_direction,
        })
    });
    let s = &app.pose.light;
    json!({
        "name": s.name(),
        "preset": s.preset_shown().map(|i| PRESETS[i].id),
        "changed": s.changed(),
        "rig": rig_json(&s.rig),
        "record": record,
    })
}

pub(super) fn lights(app: &mut App) -> Reply {
    let presets: Vec<Value> = PRESETS.iter().map(|p| json!({"id": p.id, "label": p.label, "tip": p.tip, "rig": rig_json(&p.rig)})).collect();
    let saved: Vec<Value> = app
        .pose_lights_saved()
        .map_err(|e| err(code::FAILED, e))?
        .iter()
        .map(|r| json!({"name": r.name, "rig": rig_json(&r.rig)}))
        .collect();
    Ok(json!({"presets": presets, "saved": saved, "current": current(app)}))
}

/// `over`'s fields onto `base` (both objects), refusing a field `base`
/// has not, one level of objects deep.
fn merge(base: &mut Value, over: &Value, path: &str) -> Result<(), agent_proto::RpcError> {
    let (Some(b), Some(o)) = (base.as_object_mut(), over.as_object()) else {
        return Err(err(code::INVALID_PARAMS, format!("{path}: an object, not {over}")));
    };
    for (k, v) in o {
        let Some(slot) = b.get_mut(k) else {
            let known: Vec<&String> = b.keys().collect();
            return Err(err(code::INVALID_PARAMS, format!("{path}.{k}: not a field (one of {known:?})")));
        };
        if slot.is_object() {
            merge(slot, v, &format!("{path}.{k}"))?;
        } else {
            *slot = v.clone();
        }
    }
    Ok(())
}

pub(super) fn light(app: &mut App, p: &P) -> Reply {
    if let Some(name) = p.opt_str("preset")? {
        app.pose_light_pick(name).map_err(|e| err(code::INVALID_PARAMS, e))?;
    }
    if p.get("reset").and_then(Value::as_bool) == Some(true) {
        app.pose.light.reset();
    }
    let mut over = Map::new();
    for k in ["key", "fill", "rim", "ambient", "follow_camera", "exposure"] {
        if let Some(v) = p.get(k) {
            over.insert(k.to_owned(), v.clone());
        }
    }
    if !over.is_empty() {
        let mut rig = rig_json(&app.pose.light.rig);
        merge(&mut rig, &Value::Object(over), "rig")?;
        let rig: Rig = serde_json::from_value(rig).map_err(|e| err(code::INVALID_PARAMS, format!("the rig: {e}")))?;
        app.pose.light.rig = rig.clamped();
    }
    let saved = match p.opt_str("save_as")? {
        Some(name) => Some(app.pose_light_save(name).map_err(|e| err(code::REFUSED, e))?),
        None => None,
    };
    let mut out = current(app);
    if let Some(path) = saved {
        out["saved"] = json!(path.display().to_string());
    }
    Ok(out)
}
