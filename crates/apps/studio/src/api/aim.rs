//! `view.aim`: where the owner is looking in the viewport
//! (docs/apps/studio/agent-api/agent-api-methods-editor.md, "Where the owner looks"):
//! the open map, the camera's eye and facing, the ground point
//! under the view's centre and the selection. The assistant's panel gives the
//! model this answer as context every turn (`api/chat.rs`), so "place 10
//! elites" lands where the owner looks.

use scenario_edit::geometry::{self, Ray};
use serde_json::{Value, json};
use studio_proto::method as m;

use super::{MethodDef, P, Provider, Reply, def};
use crate::App;
use crate::viewport::placing;

/// The most selected placements listed.
pub const MAX_SELECTION: usize = 16;

const AIM: MethodDef = def(
    m::VIEW_AIM,
    "Where the owner is looking in the viewport: the open `map`, the `camera` (its `eye`, the unit `forward` it looks along, `heading` degrees around +z from +x, `pitch` degrees, positive looking down, and view.camera's `yaw`, `distance` and `target`), the `aim` (the first surface the ray through the view's centre meets; else the ground under the orbit target; else the target itself; `on` says which, `distance` is from the eye) and the `selection` (block, index, label and position of each selected placement, at most 16, and `count`). Reads only. A place-around-here request scatters round `aim.point`",
    "{}",
    r#"{"map":"string|null","camera":"{eye:[x,y,z],forward:[x,y,z],heading,pitch,yaw,distance,target:[x,y,z]}","aim":"{point:[x,y,z],normal:[x,y,z],on:surface|ground|target,distance}","selection":"{count,items:[{block,index,label,position?}]}"}"#,
    "{}",
);

pub struct AimApi;

impl Provider for AimApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![AIM]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::VIEW_AIM).then(|| aim(app, &P(params)))
    }
}

/// The point the view's centre lands on: the first surface along the
/// view ray, else the ground under the orbit target, else the target.
pub(crate) fn aim_point(world: &[geometry::Tri], eye: [f32; 3], forward: [f32; 3], target: [f32; 3]) -> (placing::Hit, &'static str) {
    let ray = Ray { origin: eye, dir: forward };
    if let Some(hit) = placing::surface_hit(world, &ray) {
        return (hit, "surface");
    }
    if let Some(hit) = placing::drop_to_surface(world, target, placing::DROP_LIFT) {
        return (hit, "ground");
    }
    (placing::Hit { point: target, normal: [0.0, 0.0, 1.0] }, "target")
}

fn round(v: [f32; 3]) -> [f32; 3] {
    v.map(|x| (x * 1000.0).round() / 1000.0)
}

fn aim(app: &App, _p: &P) -> Reply {
    let s = super::scenario::open(app)?;
    let map = app.loaded_map().or_else(|| app.session.map_name()).map(str::to_owned);
    let cam = app.session.camera();
    let (eye, forward, target) = (cam.eye(), cam.forward(), cam.target);
    let (hit, on) = aim_point(app.session.world().0, eye, forward, target);
    let d = geometry::sub(hit.point, eye);
    let distance = geometry::dot(d, d).sqrt();
    let heading = forward[1].atan2(forward[0]).to_degrees();
    let pitch = (-forward[2]).clamp(-1.0, 1.0).asin().to_degrees();

    let selected = app.session.selection();
    let items: Vec<Value> = selected
        .iter()
        .take(MAX_SELECTION)
        .map(|&(kind, index)| {
            let mut v = json!({
                "block": super::params::block_name(kind),
                "index": index,
                "label": crate::app::tag_api::placement_label(s, kind, index),
            });
            if let Some(at) = s.get(kind, index, "position").ok().and_then(|v| v.as_vec3()) {
                v["position"] = json!(round(at));
            }
            v
        })
        .collect();
    Ok(json!({
        "map": map,
        "camera": {
            "eye": round(eye),
            "forward": round(forward),
            "heading": heading.round(),
            "pitch": pitch.round(),
            "yaw": cam.yaw.to_degrees(),
            "distance": cam.distance,
            "target": round(target),
        },
        "aim": {
            "point": round(hit.point),
            "normal": round(hit.normal),
            "on": on,
            "distance": (distance * 100.0).round() / 100.0,
        },
        "selection": {"count": selected.len(), "items": items},
    }))
}
