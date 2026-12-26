//! `pose.brow` (docs/apps/studio/agent-api/agent-api-pose.md): the Face
//! card's brow sliders, through the `App::pose_brow` they call.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::failed;
use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::pose_brow::Part;

pub(super) const BROW: MethodDef = def(
    m::POSE_BROW,
    "Raise or lower the brows as the Face card's sliders do: `weight` -1 (lowered) to 1 (raised) for the brow bones of `side` (left, right or both, the default) and `part` (inner, outer or both, the default); one undo step of the pose (\"Undo Set brows\"). A weight is a move of the bone's translation key up the face, so pose.set, a mirror or a preset that moves the bone changes it. Without `weight`, only where they are. REFUSED for a skeleton with no brow bones",
    r#"{"weight?":"number","side?":"left|right|both","part?":"inner|outer|both"}"#,
    r#"{"brows":"[{node,name,side,part,weight}]"}"#,
    r#"{"weight":0.6,"part":"inner"}"#,
);

/// Whether `key`'s word picks `is`; both when it is not given.
fn picks(p: &P, key: &str, words: [&str; 2]) -> Result<[bool; 2], agent_proto::RpcError> {
    match p.opt_str(key)? {
        None | Some("both") => Ok([true; 2]),
        Some(w) if w == words[0] => Ok([true, false]),
        Some(w) if w == words[1] => Ok([false, true]),
        Some(w) => Err(err(code::INVALID_PARAMS, format!("{key}: {}, {} or both, not {w}", words[0], words[1]))),
    }
}

pub(super) fn brow(app: &mut App, p: &P) -> Reply {
    let [left, right] = picks(p, "side", ["left", "right"])?;
    let [inner, outer] = picks(p, "part", ["inner", "outer"])?;
    if let Some(weight) = p.opt_f32("weight")? {
        if !(-1.0..=1.0).contains(&weight) {
            return Err(err(code::INVALID_PARAMS, "weight: a number from -1 (lowered) to 1 (raised)"));
        }
        let have = app.pose_brows().map_err(failed)?;
        let set: Vec<(usize, f32)> = have
            .iter()
            .filter(|(b, _)| if b.left { left } else { right })
            .filter(|(b, _)| if b.part == Part::Inner { inner } else { outer })
            .map(|(b, _)| (b.node, weight))
            .collect();
        if set.is_empty() && !have.is_empty() {
            return Err(super::refused("the skeleton has no brow bone on that side"));
        }
        app.pose_brow(&set, None).map_err(failed)?;
    }
    let brows = app.pose_brows().map_err(failed)?;
    if brows.is_empty() {
        return Err(super::refused("the skeleton has no brow bones"));
    }
    let rows: Vec<Value> = brows
        .iter()
        .map(|(b, weight)| {
            json!({
                "node": b.node,
                "name": app.pose_bone_name(b.node),
                "side": if b.left { "left" } else { "right" },
                "part": b.part.name(),
                "weight": weight,
            })
        })
        .collect();
    Ok(json!({"brows": rows}))
}
