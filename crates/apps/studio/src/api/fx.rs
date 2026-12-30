//! The effects family's tag views as the agent API ([`super::Provider`],
//! registered in [`super::seams`]): `fx.read`, what the Effect, Particle,
//! Decal, Sky, Flare and Light tabs show (`app::fx`), and for a scenario
//! the level's placed decals; `fx.render`, the Effect and Particle tabs'
//! **Rendered** stage as a PNG (`app::fx::render::picture`). Writes are `tag.set` at the `path` each
//! answer gives and `function.set` for a curve (the tabs make the same
//! writes). docs/apps/studio/rich-editors.md, "Effects, particles, decals
//! and sky"; docs/apps/studio/agent-api/agent-api-methods-assets.md.

use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::view::Gpu;
use super::{MethodDef, P, Provider, Reply, def, err, tag_fields};
use crate::App;
use crate::app::fx;
use crate::app::fx::render::picture::{self as pic, Orbit, Subject};

/// The provider: a GPU for the renders, held between calls.
#[derive(Default)]
pub struct Fx {
    gpu: Option<Result<Gpu, String>>,
}

const READ: MethodDef = def(
    m::FX_READ,
    "An effect, a particle, a decal, a sky, a flare or a light, read from the tag document with its edits. effe: its locations, looping sound, `length` and each event's `start` and `end` in seconds (the events in order, each after its delay, at the middle of every bound), skip fraction, bounds, its parts (`type` the group word the engine creates, `tag`, location, velocity, cone and the reference's tag.set `path`) and its particle systems with each emitter's shape (index and name), movement, offset, direction and nine properties (name, tag.set `path` of the function field, inputs, modifier, function type and range). prt3: its sprite parameters (name, bitmap, value, colour), shader template, five curves over a particle's life (colour, alpha, size, rotation, frame), collision and death effects and its own systems. deca: type, layer, radius, colours, lifetime and decay bounds, bitmap, next decal. sky: dome model, colours, fog (fog_a, fog_b), lights with yaw, pitch, unit `direction`, colour and power, layer bitmaps. lens: angles, fades, bitmap, reflections. ligh: shape, reach, colours, brightness, bitmap, flare. scnr: the level's placed decals (`decals`: index, palette entry, deca, yaw, pitch, position, normal). Any other group is refused",
    r#"{"tag":"string|integer"}"#,
    r#"{"tag":"string","kind":"effect|particle|decal|sky|lens_flare|light|scenario", "...":"the kind's fields, as the description lists"}"#,
    r#"{"tag":"scnr"}"#,
);

const RENDER: MethodDef = def(
    m::FX_RENDER,
    "An effe or prt3 drawn as the Effect screen draws it, written as a PNG: Studio's particles at `time`, each prt3 built and drawn by the game's GPU particle path (its template, blend, bitmap and sprites), unlit on an empty stage. `map` none or the shown map: that map with the document's edits, `tag` as fx.read takes it. Another map of the open source: as on disk, `tag` as `group:path` (`effe:effects\\...`). An effe plays at `time` (default its first burst) from the orbit `yaw`, `pitch` (degrees) and `distance` (default fitted to its particles). A prt3 is drawn alone, eight births across one life side on, or with `effect` played where that effect emits it. `systems` lists each particle drawn (births, template, blend, bitmap, sprites) and `refused` each the game would not draw and why; `warnings` says what the picture leaves out (no particles yet, parts not drawn, a capped count) and `approximations` what is not the game's. With no GPU the answer has `png` null and the rest",
    r#"{"tag":"string|integer","map?":"string","effect?":"string|integer (prt3: an effe to play it in)","time?":"number (seconds, default the first burst)","size?":"[w, h] (16 to 2048, default [480, 320])","yaw?":"number (degrees)","pitch?":"number (degrees, -89 to 89)","distance?":"number (world units, default fitted)","background?":"dark|light","out?":"string (outside the repo)"}"#,
    r#"{"png":"string|null","width":"integer","height":"integer","sha256":"string|null","covered":"integer","tag":"string","map":"string","edited":"boolean","kind":"effect|particle","effect":"string|null","time":"number","length":"number","first_burst":"number|null","framing":"orbit|alone","camera":"{yaw, pitch (degrees), distance, fitted, eye:[x,y,z], fov (degrees)}","particles":"integer","systems":"[{particle, births, template, blend, bitmap, sprites}]","refused":"[{particle, why}]","warnings":"[string]","approximations":"string","background":"dark|light"}"#,
    r#"{"tag":"effe:effects\\impacts\\plasma_small","time":0.2}"#,
);

/// `fx.render`'s size: `[w, h]`, each 16 to 2048.
fn size(p: &P) -> Result<[u32; 2], agent_proto::RpcError> {
    let Some(v) = p.get("size").filter(|v| !v.is_null()) else {
        return Ok(pic::DEFAULT_SIZE);
    };
    match v.as_array().map(Vec::as_slice) {
        Some([w, h]) => match (w.as_u64(), h.as_u64()) {
            (Some(w), Some(h)) if (16..=2048).contains(&w) && (16..=2048).contains(&h) => Ok([w as u32, h as u32]),
            _ => Err(err(code::INVALID_PARAMS, "size is [w, h], each 16 to 2048")),
        },
        _ => Err(err(code::INVALID_PARAMS, "size is [w, h]")),
    }
}

/// The checked numbers of `fx.render`: time, the orbit, the background.
fn view(p: &P) -> Result<(Option<f32>, Orbit, &'static str), agent_proto::RpcError> {
    let time = p.opt_f32("time")?;
    if time.is_some_and(|t| !(0.0..=86_400.0).contains(&t)) {
        return Err(err(code::INVALID_PARAMS, "time is 0 to 86400 seconds"));
    }
    let mut orbit = Orbit::default();
    if let Some(y) = p.opt_f32("yaw")? {
        orbit.yaw = y.to_radians();
    }
    if let Some(v) = p.opt_f32("pitch")? {
        if !(-89.0..=89.0).contains(&v) {
            return Err(err(code::INVALID_PARAMS, "pitch is -89 to 89 degrees"));
        }
        orbit.pitch = v.to_radians();
    }
    if let Some(d) = p.opt_f32("distance")? {
        if !(d > 0.0 && d <= 10_000.0) {
            return Err(err(code::INVALID_PARAMS, "distance is above 0, at most 10000"));
        }
        orbit.distance = Some(d);
    }
    let background = match p.opt_str("background")? {
        None | Some("dark") => "dark",
        Some("light") => "light",
        Some(o) => return Err(err(code::INVALID_PARAMS, format!("background is dark or light, not {o}"))),
    };
    Ok((time, orbit, background))
}

/// A tag on another map: `group:path` or `path.group`.
fn key(v: Option<&Value>, what: &str) -> Result<tags::repo::TagKey, agent_proto::RpcError> {
    let text = v.and_then(Value::as_str).unwrap_or_default();
    pic::key(text).ok_or_else(|| {
        err(code::INVALID_PARAMS, format!("{what}: on another map, name it as group:path (effe:path), not {text:?}"))
    })
}

/// The id of the tag `key` names in `map`.
fn id_in(map: &crate::app::tag_browse::AnyMap, key: &tags::repo::TagKey) -> Option<map::TagId> {
    map.tags()
        .iter()
        .find(|t| t.group == key.group && t.name.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(&key.path)))
        .map(|t| t.id)
}

fn render(app: &mut App, gpu: &mut Option<Result<Gpu, String>>, p: &P) -> Reply {
    let failed = |e: String| err(code::REFUSED, e);
    let size = size(p)?;
    let (time, orbit, background) = view(p)?;
    let map_name = p.opt_str("map")?.map(str::to_owned);
    let effect_param = p.get("effect").filter(|v| !v.is_null()).cloned();
    // The map and the ids of the tag and the effect named for a prt3.
    let (mut opened, tag, effect_id) = if app.fx_render_is_shown(map_name.as_deref()) {
        let tag = tag_fields::resolve(app, p)?;
        let group = app.shown_tags().tag(tag).map(|t| t.group);
        if let Some(g) = group.filter(|g| *g != fx::EFFE && *g != fx::PRT3) {
            return Err(err(code::REFUSED, pic::not_drawn(g)));
        }
        let effect = match &effect_param {
            Some(v) => Some(tag_fields::resolve(app, &P(&json!({ "tag": v })))?),
            None => None,
        };
        (app.fx_render_shown().map_err(failed)?, tag, effect)
    } else {
        let name = map_name.as_deref().unwrap_or_default();
        let (opened, tag) = app.fx_render_other(name, &key(p.get("tag"), "tag")?).map_err(failed)?;
        let effect = match &effect_param {
            Some(v) => {
                let k = key(Some(v), "effect")?;
                Some(id_in(&opened.map, &k).ok_or_else(|| failed(format!("effect: no {} in {name}", k.path)))?)
            }
            None => None,
        };
        (opened, tag, effect)
    };
    // A tag made here is in the document and not yet in the map.
    let shown = app.fx_render_is_shown(map_name.as_deref());
    let read_of = |map: &mut crate::app::tag_browse::AnyMap, id: map::TagId| match fx::read(app.shown_tags(), id) {
        Ok(found @ (fx::Read::Effect(_) | fx::Read::Particle(_))) if shown => Ok(found),
        _ => pic::read_tag(map, id).map_err(failed),
    };
    let subject = match read_of(&mut opened.map, tag)? {
        fx::Read::Effect(e) => {
            if effect_param.is_some() {
                return Err(err(code::INVALID_PARAMS, "effect is for a prt3: this tag is the effect"));
            }
            Subject::Effect(e)
        }
        fx::Read::Particle(read) => {
            let within = match effect_id {
                Some(id) => match read_of(&mut opened.map, id)? {
                    fx::Read::Effect(e) => Some((id, e)),
                    _ => return Err(err(code::INVALID_PARAMS, "effect: not an effe")),
                },
                None => None,
            };
            Subject::Particle { particle: tag, read, within }
        }
        _ => unreachable!("only an effe and a prt3 are read"),
    };
    let plan = pic::plan(&subject, time, orbit, size);
    let name = |map: &crate::app::tag_browse::AnyMap, id: map::TagId| match app.shown_tags().tag(id).filter(|_| shown) {
        Some(t) => format!("{}:{}", tags::defs::fourcc_text(t.group), t.name),
        None => pic::label(map, id),
    };
    let label = name(&opened.map, tag);
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => {
            let stem = label.rsplit(['\\', '/', ':']).next().unwrap_or("fx").to_owned();
            studio_proto::output_dir().join("fx").join(format!("{stem}_{:.2}.png", plan.time))
        }
    };
    super::docs::outside_git(&out)?;
    let colour = if background == "light" { pic::LIGHT } else { pic::DARK };
    let mut warnings = plan.warnings.clone();
    let picture = match gpu.get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}"))) {
        Ok(g) => pic::render(&mut opened.map, &mut opened.files, &plan, size, colour, Some((&g.device, &g.queue))),
        Err(e) => {
            warnings.push(format!("no renderer here: {e}"));
            pic::render(&mut opened.map, &mut opened.files, &plan, size, colour, None)
        }
    };
    let picture = picture.map_err(failed)?;
    let (png, sha) = match &picture.rgba {
        Some(rgba) => {
            if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir).map_err(|e| failed(format!("{}: {e}", dir.display())))?;
            }
            crate::headless::write_png(&out, rgba, picture.size[0], picture.size[1])
                .map_err(|e| failed(format!("{}: {e:#}", out.display())))?;
            let bytes = std::fs::read(&out).map_err(|e| failed(format!("{}: {e}", out.display())))?;
            (json!(out.display().to_string()), json!(super::shader::sha256_hex(&bytes)))
        }
        None => (Value::Null, Value::Null),
    };
    if picture.rgba.is_some() && picture.covered == 0 && plan.particles() > 0 {
        warnings.push("the picture is the background alone: every particle drawn is outside it, refused or transparent".to_owned());
    }
    let (yaw, pitch, distance, fitted) = match plan.framing {
        pic::Framing::Orbit { yaw, pitch, distance, fitted } => (yaw, pitch, distance, fitted),
        pic::Framing::Alone { .. } => (0.0, 0.0, -plan.camera.position[0], true),
    };
    let systems: Vec<Value> = picture
        .drawn
        .iter()
        .map(|d| {
            json!({
                "particle": pic::label(&opened.map, d.particle),
                "births": d.births,
                "template": d.template,
                "blend": d.blend,
                "bitmap": pic::label(&opened.map, d.bitmap),
                "sprites": d.sprites,
            })
        })
        .collect();
    let refused: Vec<Value> = picture
        .refused
        .iter()
        .map(|(t, why)| json!({ "particle": pic::label(&opened.map, *t), "why": why }))
        .collect();
    let (kind, effect) = match &subject {
        Subject::Effect(_) => ("effect", Value::Null),
        Subject::Particle { within, .. } => ("particle", within.as_ref().map_or(Value::Null, |(id, _)| json!(name(&opened.map, *id)))),
    };
    Ok(json!({
        "png": png,
        "width": picture.size[0],
        "height": picture.size[1],
        "sha256": sha,
        "covered": picture.covered,
        "tag": label,
        "map": opened.name,
        "edited": opened.edited,
        "kind": kind,
        "effect": effect,
        "time": plan.time,
        "length": plan.length,
        "first_burst": plan.first_burst,
        "framing": match plan.framing { pic::Framing::Orbit { .. } => "orbit", pic::Framing::Alone { .. } => "alone" },
        "camera": {
            "yaw": yaw.to_degrees(),
            "pitch": pitch.to_degrees(),
            "distance": distance,
            "fitted": fitted,
            "eye": plan.camera.position,
            "fov": plan.camera.fov.to_degrees(),
        },
        "particles": plan.particles(),
        "systems": systems,
        "refused": refused,
        "warnings": warnings,
        "approximations": fx::render::APPROXIMATIONS,
        "background": background,
    }))
}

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
        vec![READ, RENDER]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::FX_READ => read(app, &p),
            m::FX_RENDER => render(app, &mut self.gpu, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
