//! Assets into the tag store: one entry for every group slice 3 converts
//! (docs/games/h1/asset-store.md, "Assets into the store").
//!
//! | Halo 1 group | Entry | Halo 2 key |
//! |---|---|---|
//! | `bitm` | `h1_assets::bitmaps::store::to_store` | `.bitm` |
//! | `snd!`, `lsnd`, `snde` | `h1_assets::sounds::store` | `.snd!`, `.lsnd`, `.snde` |
//! | `mode` | `h1_assets::models::store::model_to_store`, with the markers its objects add ([`Env::model_markers`]) and its counter digits ([`crate::shad::counter_to_store`], [`Env::model_rounds`]) | `.mode`, and `<shader path>_<place>.shad` per digit |
//! | `antr` | `h1_assets::models::store::graph_to_store` (a graph with no nodes of its own: the object stage, `h1_objects::to_store`) | `.jmad` |
//! | `sky ` | `h1_assets::sky::store::to_store` | `.sky ` |
//! | `ustr`, `hmt ` | `h1_assets::text::store` | `.unic` |
//! | `lens` | [`crate::lens::to_store`] | `.lens` |
//! | shaders ([`crate::shad::H1_GROUPS`]) | [`crate::shad::to_store`], or [`crate::sky_shaders::to_store`] for a sky's | `.shad` |
//! | shaders in [`crate::h1_shaders::NATIVE_GROUPS`] | [`crate::h1_shaders::to_store`] | `.<h1 group>` (Halo 1's tag as it is) |
//!
//! [`to_store`] is the one call a driver makes per tag. A group nothing
//! handles, and any conversion error, is recorded for the key
//! ([`h1_store::Store::record_error`]) and returned: a named error with the
//! map, the group and the path, and no Halo 2 tag put in its place.

use std::collections::HashMap;

use h1_assets::sky::store::{SkyUse, used_by_skies};
use h1_assets::store::{Ctx, Error, Result, Stored};
use h1_map::{Group, Tag};
use h1_store::key;
use map::FourCC;
use tags::repo::TagKey;

use h1_contract::shaders::Group as ShaderGroup;

use crate::h1_shaders;
use crate::shad::{self, StoreTemplates};

/// What a map's tags are converted against: the Halo 2 templates, and
/// which of the map's models and shaders are a sky's.
pub struct Env {
    /// The Halo 2 templates.
    pub templates: StoreTemplates,
    /// The map's sky models and shaders.
    pub sky: SkyUse,
    /// The shader groups stored as they are
    /// ([`h1_shaders::NATIVE_GROUPS`]).
    pub native: Vec<ShaderGroup>,
    /// The markers the map's objects add to their models, by the model's
    /// Halo 1 tag: a vehicle's powered mass points, which its friction and
    /// hover points and its graph's suspension name
    /// (`h1_objects::convert::vehicle_model_markers`, which the import
    /// driver fills in: this crate does not see the objects). Empty from
    /// [`Env::new`].
    pub model_markers: HashMap<h1_map::TagId, Vec<h1_assets::models::h1::Marker>>,
    /// The loaded maximum of the weapon showing each model whose counters
    /// count its rounds, by the model's Halo 1 tag
    /// (`h1_objects::convert::weapon_model_rounds`, which the import driver
    /// fills in): a numeric `schi` entry of such a model names the rounds
    /// digit its permutation picks ([`shad::counter_to_store`]). The
    /// level countdown's digits need none. Empty from [`Env::new`].
    pub model_rounds: HashMap<h1_map::TagId, i16>,
}

impl Env {
    /// The environment of the map `ctx` reads.
    pub fn new(ctx: &Ctx<'_>, templates: StoreTemplates) -> Result<Self> {
        Ok(Self {
            templates,
            sky: used_by_skies(ctx)?,
            native: h1_shaders::NATIVE_GROUPS.to_vec(),
            model_markers: HashMap::new(),
            model_rounds: HashMap::new(),
        })
    }
}

/// The Halo 2 group a Halo 1 tag of group `g` converts to, `None` for a
/// group no converter of this slice handles.
pub fn h2_group(g: Group) -> Option<[u8; 4]> {
    h2_group_in(g, h1_shaders::NATIVE_GROUPS)
}

/// [`h2_group`] with `native` the shader groups stored as they are: such a
/// shader keeps its own group, the others are `shad`.
pub fn h2_group_in(g: Group, native: &[ShaderGroup]) -> Option<[u8; 4]> {
    let name = g.to_string();
    Some(match name.as_str() {
        "bitm" => *b"bitm",
        "snd!" => *b"snd!",
        "lsnd" => *b"lsnd",
        "snde" => *b"snde",
        // A Custom Edition model (`mod2`) is stored as the `mode` of its
        // path.
        "mode" | "mod2" => *b"mode",
        "antr" => *b"jmad",
        "sky " => *b"sky ",
        "ustr" | "hmt " => *b"unic",
        "lens" => *b"lens",
        n if shad::H1_GROUPS.contains(&n) => {
            let code = g.0.to_be_bytes();
            if h1_shaders::is_native_in(native, &code) {
                code
            } else {
                *b"shad"
            }
        }
        _ => return None,
    })
}

fn sky_shader(g: Group) -> bool {
    ["schi", "scex", "sotr", "swat"]
        .iter()
        .any(|n| g == Group::new(n.as_bytes().try_into().expect("4")))
}

fn convert(ctx: &mut Ctx<'_>, tag: &Tag, env: &Env) -> Result<Vec<Stored>> {
    use h1_assets::{bitmaps, models, sky, sounds, text};
    let name = tag.group.to_string();
    Ok(match name.as_str() {
        "bitm" => vec![bitmaps::store::to_store(ctx, tag)?],
        "snd!" => vec![sounds::store::to_store(ctx, tag)?],
        "lsnd" => vec![sounds::store::looping_to_store(ctx, tag)?],
        "snde" => vec![sounds::store::environment_to_store(ctx, tag)?],
        "mode" | "mod2" => {
            // Each counter digit the model names, put before the model.
            let rounds = env.model_rounds.get(&tag.id).copied();
            let mut digits = Vec::new();
            let mut digit = |ctx: &mut Ctx<'_>, s: &models::h1::ShaderRef| {
                Ok(shad::counter_to_store(ctx, s.tag, s.permutation, rounds, &env.templates)?
                    .map(|(key, stored)| {
                        digits.push(stored);
                        key
                    }))
            };
            let model = models::store::model_to_store(
                ctx,
                tag,
                env.sky.models.contains(&tag.id),
                &h1_shaders::codes(&env.native),
                env.model_markers.get(&tag.id).map_or(&[], Vec::as_slice),
                &mut digit,
            )?;
            digits.push(model);
            digits
        }
        "antr" => {
            // A graph with no nodes of its own takes its skeleton (and a
            // vehicle's mass point markers) from the object that animates
            // it: `h1_objects::to_store` converts and stores it, with that
            // object. It is not an error here, and no Halo 2 tag stands in.
            if models::graph_needs_skeleton(ctx.map, tag).map_err(|e| ctx.fail(tag, e))? {
                return Ok(Vec::new());
            }
            vec![models::store::graph_to_store(
                ctx,
                tag,
                None,
                &models::jmad::GraphOptions::default(),
            )?]
        }
        "sky " => vec![sky::store::to_store(ctx, tag)?],
        "ustr" => vec![text::store::ustr_to_store(ctx, tag)?],
        "hmt " => vec![text::store::hmt_to_store(ctx, tag)?],
        "lens" => vec![crate::lens::to_store(ctx, tag)?],
        n if shad::H1_GROUPS.contains(&n) => {
            if h1_shaders::is_native_in(&env.native, &tag.group.0.to_be_bytes()) {
                h1_shaders::to_store(ctx, tag)?
            } else if sky_shader(tag.group) && env.sky.shaders.contains(&tag.id) {
                crate::sky_shaders::to_store(ctx, tag, &env.templates)?
            } else {
                shad::to_store(ctx, tag, &env.templates)?
            }
        }
        _ => return Err(ctx.unhandled(tag)),
    })
}

/// Converts the Halo 1 `tag` of the map `ctx` reads and puts what it gives.
/// An error is recorded for the tag's key in the store (so every level
/// reaching it is refused) and returned.
pub fn to_store(ctx: &mut Ctx<'_>, tag: &Tag, env: &Env) -> Result<Vec<Stored>> {
    match convert(ctx, tag, env) {
        Ok(v) => Ok(v),
        Err(e) => {
            // The key the tag would have: its converted group, or its own
            // when nothing converts it.
            let group = h2_group_in(tag.group, &env.native).unwrap_or(tag.group.0.to_be_bytes());
            if let Ok(k) = key::key(FourCC(group), &tag.name.to_ascii_lowercase()) {
                record(ctx, &k, &e)?;
            }
            Err(e)
        }
    }
}

fn record(ctx: &mut Ctx<'_>, k: &TagKey, e: &Error) -> Result<()> {
    let level = ctx.source.stem.clone();
    ctx.store.record_error(&level, k, &e.to_string())?;
    Ok(())
}
