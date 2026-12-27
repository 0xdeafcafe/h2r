//! `model.bumps.*`: what a model bumps into things with, for the look in
//! its picture (`app/model_view/bumps.rs`; docs/apps/studio/design/model.md,
//! "Bumps").
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::collision::ShapeType;

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::edit_lines::tag_ref;
use crate::app::model_view::bumps::{Body, Bumps, SKIN_FACES, Size, Skin};

/// The provider.
#[derive(Default)]
pub struct ModelBumps;

/// The most faces a part's skin is asked for.
const MOST: usize = 2000;

const READ: MethodDef = def(
    m::MODEL_BUMPS_READ,
    "What a model bumps into things with, for the look and versions its page shows: the shapes it moves by (its phmo's) and the skin shots hit (its coll's, a BSP for each bone of each part). Sizes and places are in the space of the bone each follows. Change a shape with model.physics.set (kind and index), what it is made of with tag.set (path), and a skin as the mesh its target names. off says why none of it can be changed, wrong what could not be read",
    r#"{"tag":"string (hlmt, vehi, bipd, weap or another object)"}"#,
    r#"{"coll":"string|null","phmo":"string|null","moves":"[{kind,index,name,body,mass,with,follows,material,size,packed}]","skins":"[{target,part,version,follows,material,mixed,faces,refused}]","move_materials":"[string]","skin_materials":"[string]","bones":"[string]","off":"string|null","wrong":"[string]"}"#,
    r#"{"tag":"bipd:invented\\stickman"}"#,
);

const MAKE: MethodDef = def(
    m::MODEL_BUMPS_MAKE,
    "Make what shots hit again from what the look draws: at most faces faces for each part (a bone's share is never under 12), each bone's in its own skin, as one undo step. What each skin is made of stays. A bone with no skin of its own goes to the nearest over it that has one; kept counts the skins nothing is drawn on, which stay as they were",
    r#"{"tag":"string (hlmt, vehi, bipd, weap or another object)","faces?":"integer (12 to 2000, default 120)"}"#,
    r#"{"skins":"integer","faces":"integer","kept":"integer"}"#,
    r#"{"tag":"bipd:invented\\stickman","faces":60}"#,
);

impl Provider for ModelBumps {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, MAKE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MODEL_BUMPS_READ => Some(read(app, &p)),
            m::MODEL_BUMPS_MAKE => Some(make(app, &p)),
            _ => None,
        }
    }
}

/// The kind as `model.physics.set` takes it.
fn kind_word(kind: ShapeType) -> &'static str {
    match kind {
        ShapeType::Sphere => "sphere",
        ShapeType::Pill => "pill",
        ShapeType::Box => "box",
        _ => "polyhedron",
    }
}

fn size_json(size: &Size) -> Value {
    match size {
        Size::Ball { radius, at } => json!({ "radius": radius, "at": at }),
        Size::Pill { radius, ends: [bottom, top] } => json!({ "radius": radius, "bottom": bottom, "top": top }),
        Size::Box { half, at } => json!({ "half_extents": half, "at": at }),
        Size::Shape { points, half, at } => json!({ "points": points, "half_extents": half, "at": at }),
    }
}

fn body_json(bumps: &Bumps, b: &Body) -> Value {
    json!({
        "kind": kind_word(b.kind),
        "index": b.index,
        "name": b.name,
        "body": b.body,
        "mass": b.mass,
        "with": b.with,
        "follows": b.node.and_then(|n| bumps.bones.get(n)),
        "material": bumps.move_materials.get(b.material),
        "size": size_json(&b.size),
        "packed": b.packed,
    })
}

fn skin_json(bumps: &Bumps, s: &Skin) -> Value {
    json!({
        "target": s.target.id(),
        "part": s.part,
        "version": s.version,
        "follows": s.follows,
        "material": s.material.and_then(|m| bumps.skin_materials.get(m)),
        "mixed": s.mixed,
        "faces": s.faces,
        "refused": s.refused,
    })
}

fn read(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let bumps = app.model_bumps(tag).map_err(|e| err(code::REFUSED, e))?;
    let name = |id: Option<map::TagId>| id.map(|id| tag_ref(app.shown_tags(), id));
    Ok(json!({
        "coll": name(bumps.coll),
        "phmo": name(bumps.phmo),
        "moves": bumps.moves.iter().map(|b| body_json(&bumps, b)).collect::<Vec<_>>(),
        "skins": bumps.skins.iter().map(|s| skin_json(&bumps, s)).collect::<Vec<_>>(),
        "move_materials": bumps.move_materials,
        "skin_materials": bumps.skin_materials,
        "bones": bumps.bones,
        "off": bumps.off,
        "wrong": bumps.wrong,
    }))
}

fn make(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let faces = match p.opt_usize("faces")? {
        None => SKIN_FACES,
        Some(n) if (12..=MOST).contains(&n) => n as u32,
        Some(n) => return Err(err(code::INVALID_PARAMS, format!("faces: from 12 to {MOST}, not {n}"))),
    };
    let made = app.skin_from_shape(tag, faces).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({ "skins": made.skins, "faces": made.faces, "kept": made.kept }))
}
