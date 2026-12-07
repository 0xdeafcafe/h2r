//! The effects family's tag views as the agent API ([`super::Provider`],
//! registered in [`super::seams`]): `fx.read`, what the Effect, Particle,
//! Decal, Sky, Flare and Light tabs show (`app::fx`), and for a scenario
//! the level's placed decals. Writes are `tag.set` at the `path` each
//! answer gives and `function.set` for a curve (the tabs make the same
//! writes). docs/apps/studio/rich-editors.md, "Effects, particles, decals
//! and sky"; docs/apps/studio/agent-api/agent-api-methods.md.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err, tag_fields};
use crate::App;
use crate::app::fx;

/// The provider.
#[derive(Default)]
pub struct Fx;

const READ: MethodDef = def(
    m::FX_READ,
    "An effects-family tag as its Studio tab shows it, read from the tag document with its edits. effe: its locations, looping sound, `length` and each event's `start` and `end` in seconds (the events in order, each after its delay, at the middle of every bound), skip fraction, bounds, its parts (`type` the group word the engine creates, `tag`, location, velocity, cone and the reference's tag.set `path`) and its particle systems with each emitter's shape (index and name), movement, offset, direction and nine properties (name, tag.set `path` of the function field, inputs, modifier, function type and range). prt3: its sprite parameters (name, bitmap, value, colour), shader template, five curves over a particle's life (colour, alpha, size, rotation, frame), collision and death effects and its own systems. deca: type, layer, radius, colours, lifetime and decay bounds, bitmap, next decal. sky: dome model, colours, fog (fog_a, fog_b), lights with yaw, pitch, unit `direction`, colour and power, layer bitmaps. lens: angles, fades, bitmap, reflections. ligh: shape, reach, colours, brightness, bitmap, flare. scnr: the level's placed decals (`decals`: index, palette entry, deca, yaw, pitch, position, normal). Any other group is refused",
    r#"{"tag":"string|integer"}"#,
    r#"{"tag":"string","kind":"effect|particle|decal|sky|lens_flare|light|scenario", "...":"the kind's fields, as the description lists"}"#,
    r#"{"tag":"scnr"}"#,
);

fn read(app: &mut App, p: &P) -> Reply {
    let tag = tag_fields::resolve(app, p)?;
    let doc = app.shown_tags();
    let t = doc
        .tag(tag)
        .ok_or_else(|| err(code::INVALID_PARAMS, "no such tag"))?;
    let label = |id: map::TagId| match doc.tag(id) {
        Some(e) => format!("{}:{}", tags::defs::fourcc_text(e.group), e.name),
        None => format!("{:#010x}", id.0),
    };
    let name = label(tag);
    let mut out = if t.group == fx::SCNR {
        let placed = fx::placed_decals(&fx::DocBytes { doc, tag }, t.address);
        json!({
            "kind": "scenario",
            "decals": placed.iter().map(|d| json!({
                "index": d.index,
                "palette": d.palette,
                "decal": if d.decal == map::TagId::NULL { Value::Null } else { json!(label(d.decal)) },
                "yaw": d.yaw,
                "pitch": d.pitch,
                "position": d.position,
                "normal": d.normal(),
                "path": format!("decals[{}]", d.index),
            })).collect::<Vec<_>>(),
        })
    } else {
        let r = fx::read(doc, tag).map_err(|e| err(code::REFUSED, e))?;
        fx::json(&r, &label)
    };
    out["tag"] = json!(name);
    Ok(out)
}

impl Provider for Fx {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::FX_READ => read(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
