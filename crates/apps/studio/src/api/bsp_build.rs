//! `bsp.whole.build` and `bsp.whole.check` in JSON: the Geometry tool's
//! operations (`app::bsp_build`) from their params, and whether the game
//! takes the level as edited (docs/apps/studio/bsp-editing.md, "The
//! Geometry tool", "Whether the game takes it").

use agent_proto::RpcError;
use geometry_edit::mesh_edit::SliceKeep;
use geometry_edit::{Fill, Health};
use serde_json::{Value, json};
use studio_proto::code;

use super::{P, err};
use crate::app::bsp_build::{BuildOp, BuildTools, Way};

/// The most opened edges `bsp.whole.check` lists.
const EDGES: usize = 200;

/// `bsp.whole.build`'s params.
pub const PARAMS: &str = r#"{"op":"pull|inset|bevel|cut|divide|slice|bridge|fill|mirror|copy_half|weld|delete","try?":"boolean (one frame of a live try, ended by bsp.whole.drag_end)","distance?":"number (pull; weld)","taper?":"number 0 to 1 (pull)","way?":"out|x|y|up (pull)","alone?":"boolean (pull, inset: each face on its own)","thickness?":"number (inset)","depth?":"number (inset)","width?":"number (bevel)","cuts?":"integer (cut, divide)","at?":"number 0 to 1 (cut)","axis?":"x|y|z (slice, mirror, copy_half)","offset?":"number (the plane, along its axis)","back?":"boolean (the plane's front is the other side)","level_centre?":"boolean (the plane through 0, not the selection's centre)","keep?":"both|front|back (slice)","fill?":"boolean (slice: cap the cut)","copy?":"boolean (mirror: keep the selection)","origin?":"[x,y,z]","dir?":"[x,y,z] (cut: the ray to the edge)"}"#;

/// `bsp.whole.check`'s answer.
pub const CHECK: &str = r#"{"well":"boolean","sealed":"boolean","open":"integer","non_manifold":"integer","open_edges":"[[[x,y,z],[x,y,z]]] (the first 200 the edits opened)","non_manifold_edges":"[[[x,y,z],[x,y,z]]]","faces":"{used,most}","rooms":"{used,most}","openings":"{used,most}","room":"{used,most,area:string|null}","over":"string|null","refused":"[{area,reason}]"}"#;

fn bad(field: &str, got: &str, want: &str) -> RpcError {
    err(code::INVALID_PARAMS, format!("{field}: {got:?} is not {want}"))
}

/// The operation and its numbers: the tool's own, changed by what is given.
pub fn tools(now: &BuildTools, p: &P) -> Result<(BuildOp, BuildTools), RpcError> {
    let name = p.str("op")?;
    let op = BuildOp::parse(name).ok_or_else(|| bad("op", name, "one of the Geometry tool's operations (see the params)"))?;
    let mut t = BuildTools { op, ..*now };
    let number = |field: &str, into: &mut f32| -> Result<(), RpcError> {
        if let Some(v) = p.opt_f32(field)? {
            *into = v;
        }
        Ok(())
    };
    let flag = |field: &str, into: &mut bool| -> Result<(), RpcError> {
        if p.has(field) {
            *into = p.bool(field)?;
        }
        Ok(())
    };
    number("distance", if op == BuildOp::Weld { &mut t.weld } else { &mut t.pull })?;
    number("taper", &mut t.taper)?;
    t.taper = t.taper.clamp(0.0, 1.0);
    number("thickness", &mut t.inset)?;
    number("depth", &mut t.inset_depth)?;
    number("width", &mut t.bevel)?;
    if let Some(at) = p.opt_f32("at")? {
        t.set_amount(BuildOp::Cut, at);
    }
    number("offset", &mut t.plane.offset)?;
    for (field, into) in [
        ("alone", &mut t.alone),
        ("back", &mut t.plane.back),
        ("level_centre", &mut t.plane.level_centre),
        ("fill", &mut t.fill),
        ("copy", &mut t.mirror_copy),
    ] {
        flag(field, into)?;
    }
    if let Some(n) = p.opt_u64("cuts")? {
        *(if op == BuildOp::Divide { &mut t.divide } else { &mut t.cuts }) = n.clamp(1, 16) as u32;
    }
    if let Some(s) = p.opt_str("way")? {
        t.way = Way::ALL.into_iter().find(|w| w.id() == s).ok_or_else(|| bad("way", s, "out, x, y or up"))?;
    }
    if let Some(s) = p.opt_str("axis")? {
        t.plane.axis = ["x", "y", "z"].iter().position(|a| *a == s).ok_or_else(|| bad("axis", s, "x, y or z"))?;
    }
    if let Some(s) = p.opt_str("keep")? {
        t.keep = match s {
            "both" => SliceKeep::Both,
            "front" => SliceKeep::Front,
            "back" => SliceKeep::Back,
            _ => return Err(bad("keep", s, "both, front or back")),
        };
    }
    Ok((op, t))
}

fn fill(f: Fill) -> Value {
    json!({"used": f.used, "most": f.most})
}

/// [`Health`] as `bsp.whole.check` answers it.
pub fn health(h: &Health) -> Value {
    let edges = |e: &[[[f32; 3]; 2]]| json!(e.iter().take(EDGES).collect::<Vec<_>>());
    let mut room = fill(h.room);
    room["area"] = json!(h.fullest.map(|t| t.id()));
    json!({
        "well": h.is_well(),
        "sealed": h.seal.is_sealed(),
        "open": h.seal.open.len(),
        "non_manifold": h.seal.non_manifold.len(),
        "open_edges": edges(&h.seal.open),
        "non_manifold_edges": edges(&h.seal.non_manifold),
        "faces": fill(h.faces),
        "rooms": fill(h.rooms),
        "openings": fill(h.openings),
        "room": room,
        "over": h.over(),
        "refused": h.refused.iter().map(|(t, why)| json!({"area": t.id(), "reason": why})).collect::<Vec<_>>(),
    })
}
