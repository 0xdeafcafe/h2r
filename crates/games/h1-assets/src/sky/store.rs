//! Skies into the tag store (docs/games/h1/asset-store.md, "Assets into
//! the store").
//!
//! The sky's model scale puts the model behind the level, so it depends on
//! the level's size. A stored sky has scale 1 and, as a resource no field
//! names, the model's nearest surface ([`nearest_payload`]); the map build
//! picks `convert::model_scale(nearest, level reach)` (slice 6).

use std::collections::HashSet;

use h1_map::{Group, Tag};
use h1_store::Refs;

use crate::models::h1::Model;
use crate::sky::convert::{convert_sky_with_flares, drop_edge_on, nearest_surface};
use crate::sky::h1::Sky;
use crate::store::{Ctx, Result, Stored, datum, ref_key};

/// The sky models and shaders of a map: what [`crate::models::store::model_to_store`]
/// takes `sky` for, and what draws with the sky shader layouts.
#[derive(Clone, Debug, Default)]
pub struct SkyUse {
    /// The render models the map's skies name.
    pub models: HashSet<h1_map::TagId>,
    /// The shaders those models name.
    pub shaders: HashSet<h1_map::TagId>,
}

/// The models and shaders the skies of the map name. A tag that is a sky's
/// is a sky's in every map it is in.
pub fn used_by_skies(ctx: &Ctx<'_>) -> Result<SkyUse> {
    let mut out = SkyUse::default();
    for t in ctx.map.tags().iter().filter(|t| t.group == Group::new(b"sky ")) {
        let sky = Sky::from_map(ctx.map, t).map_err(|e| ctx.fail(t, e))?;
        if sky.model.id.is_none() {
            continue;
        }
        let model = ctx.map.tag(sky.model.id).map_err(|e| ctx.fail(t, e))?;
        if model.group != Group::new(b"mode") && model.group != Group::new(b"mod2") {
            continue;
        }
        let at = crate::models::tag_address(ctx.map, model, b"mode").map_err(|e| ctx.fail(model, e))?;
        let m = Model::read(ctx.map, at).map_err(|e| ctx.fail(model, e))?;
        out.models.insert(sky.model.id);
        out.shaders.extend(m.shaders.iter().map(|s| s.tag));
    }
    Ok(out)
}

/// The payload of a stored sky: `H1SK`, a version `u32`, the nearest
/// surface of the model as an `f32` (infinity: none).
pub fn nearest_payload(nearest: Option<f32>) -> Vec<u8> {
    let mut out = b"H1SK".to_vec();
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&nearest.unwrap_or(f32::INFINITY).to_le_bytes());
    out
}

/// The nearest surface of a [`nearest_payload`], `None` if it names none or
/// is not one.
pub fn nearest_of(payload: &[u8]) -> Option<f32> {
    if payload.len() != 12 || &payload[..4] != b"H1SK" {
        return None;
    }
    let v = f32::from_le_bytes(payload[8..12].try_into().ok()?);
    v.is_finite().then_some(v)
}

/// The model scale a stored sky takes in a level `reach` wide
/// ([`crate::sky::convert::model_scale`] of the payload's nearest surface),
/// written into `sky`, the built `sky ` block of the stored tag
/// (`model_scale` at `+0x14`). This is the per-build half of [`to_store`].
/// Returns the scale.
pub fn place(payload: &[u8], reach: f32, sky: &mut map::build::Block) -> Option<f32> {
    const MODEL_SCALE: usize = 0x14;
    let scale = crate::sky::convert::model_scale(nearest_of(payload), reach);
    sky.bytes
        .get_mut(MODEL_SCALE..MODEL_SCALE + 4)?
        .copy_from_slice(&scale.to_le_bytes());
    Some(scale)
}

/// Converts the `sky ` `tag` and puts it as `halo1\<path>.sky `: its model
/// and each light's lens flare named by key.
pub fn to_store(ctx: &mut Ctx<'_>, tag: &Tag) -> Result<Stored> {
    let key = ctx.key(tag, b"sky ")?;
    let sky = Sky::from_map(ctx.map, tag).map_err(|e| ctx.fail(tag, e))?;
    let mut refs = Refs::new();
    let model_key = ref_key(ctx, tag, sky.model.id, b"mode")?;
    let model = datum(&mut refs, model_key.as_ref());
    let mut flares = Vec::new();
    for l in &sky.lights {
        let k = ref_key(ctx, tag, l.lens_flare.id, b"lens")?;
        flares.push(k.map(|k| refs.id(&k)));
    }
    let nearest = if sky.model.id.is_none() {
        None
    } else {
        let model = ctx.map.tag(sky.model.id).map_err(|e| ctx.fail(tag, e))?;
        if model.group != Group::new(b"mode") && model.group != Group::new(b"mod2") {
            return Err(ctx.fail(
                tag,
                format!("its model {} is a {}, which no converter reads", model.name, model.group),
            ));
        }
        let at = crate::models::tag_address(ctx.map, model, b"mode").map_err(|e| ctx.fail(tag, e))?;
        let mut m = Model::read(ctx.map, at).map_err(|e| ctx.fail(tag, e))?;
        drop_edge_on(&mut m);
        nearest_surface(&m)
    };
    let id = model_key.as_ref().map(|_| model);
    let c = convert_sky_with_flares(&sky, id, 1.0, &flares);
    ctx.put_converted(tag, key, &c, &refs, Some(&nearest_payload(nearest)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_surface_survives_its_payload() {
        assert_eq!(nearest_of(&nearest_payload(Some(2.5))), Some(2.5));
        assert_eq!(nearest_of(&nearest_payload(None)), None);
        assert_eq!(nearest_of(b"nope"), None);
    }
}
