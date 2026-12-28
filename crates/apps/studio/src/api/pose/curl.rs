//! `pose.curl` and `pose.blink`
//! (docs/apps/studio/agent-api/agent-api-pose.md): the Hands band's curls
//! and Grips and the Face band's Blinks, through the `App` functions they
//! call.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::failed;
use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};

pub(super) const CURL: MethodDef = def(
    m::POSE_CURL,
    "Close or open the fingers as the Hands band does: `amount` 0 (as the hand rests) to 1 (closed) curls the fingers and thumb of `side` (left, right or both, the default), each joint keeping its turns to the side; or `grip`, a name of `grips`, puts the fingers of both hands as the game's own clip has them with that in hand, and `grip` \"none\" puts them back at rest. One undo step (\"Undo Curl left hand\", \"Undo Grip as Rifle\"). Which way the fingers bend is read off the hand at rest, so `why` says it of a hand that has too few of them or rests too flat. Without either, only how they are. REFUSED for a side that cannot curl",
    r#"{"amount?":"number","side?":"left|right|both","grip?":"string|none"}"#,
    r#"{"hands":"[{side,amount,why}]","grips":"[{name,clip}]"}"#,
    r#"{"amount":0.4,"side":"left"}"#,
);

pub(super) const BLINK: MethodDef = def(
    m::POSE_BLINK,
    "Shut or open both eyes as the Face band's Blinks does: `amount` 0 (as they rest) to 1 (each upper lid where the lower one rests); one undo step (\"Undo Blink\"). Without it, only how far they are shut. REFUSED for a skeleton with no eyelid bones",
    r#"{"amount?":"number"}"#,
    r#"{"amount":"number"}"#,
    r#"{"amount":1}"#,
);

/// A number from 0 to 1.
fn amount(p: &P, whole: &str) -> Result<Option<f32>, agent_proto::RpcError> {
    match p.opt_f32("amount")? {
        Some(to) if !(0.0..=1.0).contains(&to) => Err(err(code::INVALID_PARAMS, format!("amount: a number from 0 (as it rests) to 1 ({whole})"))),
        to => Ok(to),
    }
}

pub(super) fn curl(app: &mut App, p: &P) -> Reply {
    let sides: &[bool] = match p.opt_str("side")? {
        None | Some("both") => &[true, false],
        Some("left") => &[true],
        Some("right") => &[false],
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("side: left, right or both, not {other}"))),
    };
    let to = amount(p, "closed")?;
    let grip = p.opt_str("grip")?;
    if to.is_some() && grip.is_some() {
        return Err(err(code::INVALID_PARAMS, "give an amount or a grip, not both"));
    }
    if let Some(to) = to {
        // Said before anything is turned.
        for &left in sides {
            app.pose_curl(left).map_err(super::refused)?;
        }
        let step = app.pose_drag().map_err(failed)?;
        for &left in sides {
            app.pose_curl_set(left, to, false, Some(step)).map_err(super::refused)?;
        }
    }
    let grips = app.pose_grips();
    if let Some(name) = grip {
        let clip = if name == "none" {
            None
        } else {
            let all = grips.as_ref().map_err(|why| super::refused(why.clone()))?;
            let held = all.iter().find(|grip| grip.name == name);
            Some(held.ok_or_else(|| super::refused(format!("he has no grip {name:?}: grips has their names")))?.clip.clone())
        };
        app.pose_grip(clip.as_deref()).map_err(super::refused)?;
    }
    let hands: Vec<Value> = [(true, "left"), (false, "right")].into_iter().map(|(left, side)| {
        let curl = app.pose_curl(left);
        json!({"side": side, "amount": curl.as_ref().ok(), "why": curl.as_ref().err()})
    }).collect();
    let grips: Vec<Value> = grips.unwrap_or_default().iter().map(|grip| json!({"name": grip.name, "clip": grip.clip})).collect();
    Ok(json!({"hands": hands, "grips": grips}))
}

pub(super) fn blink(app: &mut App, p: &P) -> Reply {
    if let Some(to) = amount(p, "shut")? {
        app.pose_blink_set(to, None).map_err(failed)?;
    }
    let shut = app.pose_blink().map_err(failed)?.ok_or_else(|| super::refused("the skeleton has no eyelid bones"))?;
    Ok(json!({"amount": shut}))
}
