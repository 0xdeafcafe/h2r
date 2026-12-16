//! `pose.background` (docs/apps/studio/agent-api/agent-api-pose.md,
//! "Background"): what the stage's character stands against, as the Look
//! tab's Background card sets it (`app::pose_background`).

use serde_json::Value;
use studio_proto::{code, method as m};

use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::pose_background::{Background, CHIPS, Kind};

pub(super) const BACKGROUND: MethodDef = def(
    m::POSE_BACKGROUND,
    "Set what the stage's character stands against, as the Look tab's Background card does; with no params only the background answers. `kind` studio (a floor curving into a backdrop, no horizon, the character's contact shadow on the floor, cast away from the key light), colour (one colour) or transparent (a checker on the stage; pose.render writes alpha 0 there). `colour` the Colour kind's: [r,g,b] 0..1 (gamma) or a chip's name (black, stage, grey, white, green, blue); `floor` and `wall` the sweep's floor and backdrop colours [r,g,b]; `floor_shown` false leaves the backdrop's colour alone (no floor, no shadow); `shadow` the contact shadow's strength 0 to 1; `reset` the stage's own (studio). Each kind keeps its settings while another is shown. Not on the undo stack",
    r#"{"kind?":"studio|colour|transparent","colour?":"[r,g,b]|black|stage|grey|white|green|blue","floor?":"[r,g,b]","wall?":"[r,g,b]","floor_shown?":"boolean","shadow?":"number (0 to 1)","reset?":"boolean"}"#,
    r#"{"kind":"studio|colour|transparent","colour":"[r,g,b]","chip":"string|null (the Colour's chip, if it is one)","floor":"[r,g,b]","wall":"[r,g,b]","floor_shown":"boolean","shadow":"number"}"#,
    r#"{"kind":"colour","colour":"green"}"#,
);

/// A kind by name, refused by the names there are.
pub(super) fn kind(name: &str) -> Result<Kind, agent_proto::RpcError> {
    Kind::parse(name).ok_or_else(|| {
        let names: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
        err(code::INVALID_PARAMS, format!("background is {}, not {name:?}", names.join(", ")))
    })
}

fn colour(p: &P, key: &str) -> Result<Option<[f32; 3]>, agent_proto::RpcError> {
    match p.get(key) {
        Some(Value::String(name)) => CHIPS.iter().find(|c| c.0 == name.as_str()).map(|c| Some(c.2)).ok_or_else(|| {
            let names: Vec<&str> = CHIPS.iter().map(|c| c.0).collect();
            err(code::INVALID_PARAMS, format!("{key}: [r,g,b] or a chip ({}), not {name:?}", names.join(", ")))
        }),
        _ => p.opt_vec3(key),
    }
}

pub(super) fn background(app: &mut App, p: &P) -> Reply {
    let mut b = if p.bool("reset")? { Background::default() } else { app.pose.background };
    if let Some(k) = p.opt_str("kind")? {
        b.kind = kind(k)?;
    }
    if let Some(c) = colour(p, "colour")? {
        b.colour = c;
    }
    if let Some(c) = p.opt_vec3("floor")? {
        b.sweep.floor = c;
    }
    if let Some(c) = p.opt_vec3("wall")? {
        b.sweep.wall = c;
    }
    if let Some(v) = p.get("floor_shown") {
        b.sweep.floor_shown = v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, format!("floor_shown: true or false, not {v}")))?;
    }
    if let Some(s) = p.opt_f32("shadow")? {
        b.sweep.shadow = s;
    }
    app.pose.background = b.clamped();
    Ok(app.pose.background.json())
}
