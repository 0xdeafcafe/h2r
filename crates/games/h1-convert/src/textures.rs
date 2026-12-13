//! Halo 1's own shaders on the converted structure and models: for each
//! Halo 1 shader, a Halo 2 `shad` rebuilt from its definition
//! ([`crate::shad`]) drawing Halo 1's bitmaps, converted by `h1bitmaps`
//! and added as new tags. Shared by the multiplayer converter and
//! `h1_campaign` (both write the structure through
//! [`crate::structure::Structure`]), and by `h1_objects` for model shaders
//! ([`ModelTemplate`]).
//!
//! **Which Halo 1 bitmaps.** `senv` (environment shaders, every structure
//! surface on the multiplayer maps but water): base map `+0x88`, primary
//! detail map `+0xb8`, secondary `+0xcc`, micro detail `+0xfc`, bump map
//! `+0x128`. D: on the 13 multiplayer maps every `senv` reference at those
//! offsets is a `bitm` named for its role (179 base maps, 16 primary
//! details, 118 micro details, 144 bump maps), and `h1_view::art`
//! draws `+0x88` as the base. `swat` (water): base map `+0x4c`. The
//! detail map is the primary one, else the micro detail.
//!
//! Structure render and collision records use the source palette order.
//! Each material points at its rebuilt shader and uses its program's part kind.

use std::collections::HashMap;
use std::io::{Read, Seek};

use h1_map::{H1Map, TagRef};
use map::build::{Block, TagPayload, TagSet};
use map::{Map, TagId};
use tags::shader::SHAD;

use crate::Result;
use crate::shad;
use crate::structure::Templates;

/// Halo 1 `bitm` format number of a palettized bump map (Halo 2's too).
pub const P8_BUMP: u16 = 17;

/// A Halo 1 shader's bitmaps by role (Halo 1 tag ids).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct H1Maps {
    pub base: Option<h1_map::TagId>,
    pub detail: Option<h1_map::TagId>,
    pub bump: Option<h1_map::TagId>,
}

/// The bitmaps of the Halo 1 shader `name` (any shader group), by role.
/// `None` for a shader this doesn't read.
pub fn h1_maps(h1: &H1Map, name: &str) -> Option<H1Maps> {
    let tag = h1
        .tags()
        .iter()
        .find(|t| t.name == name && h1_maps_of(h1, t).is_some())?;
    h1_maps_of(h1, tag)
}

/// The bitmaps of the Halo 1 shader `tag`, by role, through
/// `h1_contract::shaders::maps`: `senv` base, primary detail (else micro
/// detail) and bump; `swat` and `smet` their map; `soso` base and detail;
/// `schi` and `sotr` the first element of their maps block (the bitmap of
/// the first map, wherever extra layers put it); `sgla` its diffuse map.
/// `None` for any other group (`scex` and `spla` too: the sky and
/// plasma routes read them) and for a tag the contract refuses.
pub fn h1_maps_of(h1: &H1Map, tag: &h1_map::Tag) -> Option<H1Maps> {
    use h1_contract::shaders::{self as c, Group as G};
    let group = crate::h1_shaders::group_of(tag)?;
    if matches!(group, G::ChicagoExtended | G::Plasma) {
        return None;
    }
    let d = h1.tag_data(tag).ok()?;
    let m = if group == G::Glass {
        // The diffuse map only: the reflection map before it in the root
        // is the glass's cube ([`crate::shad::read_h1`]).
        c::Maps {
            base: c::glass::Glass::read(d).ok()?.diffuse(),
            ..c::Maps::default()
        }
    } else {
        c::maps(group, d, &crate::h1_shaders::resolver(h1)).ok()?
    };
    let id = |r: Option<c::Ref>| r.map(|r| h1_map::TagId(r.id));
    Some(H1Maps {
        base: id(m.base),
        detail: id(m.detail),
        bump: id(m.bump),
    })
}

/// How many times a Halo 1 shader tiles its detail and bump maps across
/// its base map's texture coordinates (1 where it names none).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct H1Scales {
    /// The detail map's tiling in u and v.
    pub detail: [f32; 2],
    pub bump: f32,
}

/// `soso` detail map scale (`+0xd8`, the f32 before the detail map
/// `+0xdc`) and its v multiplier (`+0xec`, after the reference). V (Blood
/// Gulch's `soso`): 16 on the Warthog's hull and chain gun and the
/// Scorpion's hull, 8 on the Ghost's hull and the Scorpion's treads, 10
/// on the cyborg's armour, 12 on the boulders; the v multiplier 1 on
/// every one read. Halo 1 tiles the detail by the scale in u and by the
/// scale times the multiplier in v.
pub const SOSO_DETAIL_SCALE: usize = h1_contract::shaders::model::DETAIL_SCALE;
pub const SOSO_DETAIL_V_SCALE: usize = h1_contract::shaders::model::DETAIL_V_SCALE;

/// The tiling of the Halo 1 shader `tag`'s detail and bump maps
/// ([`scales_from`] on its bytes). A shader whose bytes do not read is an
/// error, not a scale of one.
pub fn h1_scales_of(h1: &H1Map, tag: &h1_map::Tag) -> std::result::Result<H1Scales, h1_map::Error> {
    Ok(scales_from(&tag.group.to_string(), h1.tag_data(tag)?))
}

/// The tiling of a Halo 1 shader of `group` whose bytes are `d`. `senv`:
/// each map reference's scale is the f32 before it, primary detail
/// `+0xb4`, micro detail `+0xf8`, bump `+0x128 - 4`. V (every `senv` on
/// the disc): 1 wherever the map is null; 1 to 800 where it is set (micro
/// details mostly 16 to 60, bump maps 1 to 100). The detail's is the
/// map's [`h1_maps_of`] takes. `soso`: the detail map's scale
/// ([`SOSO_DETAIL_SCALE`], v times [`SOSO_DETAIL_V_SCALE`]); before
/// converter version 84 a model's detail was tiled once over its base
/// map, so the Warthog's corroded metal (16×) lay over the hull as a
/// few big smears. The base map has none: its coordinates are the
/// surface's. Other groups (and a scale that isn't positive) are 1.
pub fn scales_from(group: &str, d: &[u8]) -> H1Scales {
    let mut out = H1Scales {
        detail: [1.0; 2],
        bump: 1.0,
    };
    let scale = |o: usize| {
        d.get(o..o + 4)
            .map(|b| f32::from_le_bytes(b.try_into().expect("4")))
            .filter(|f| f.is_finite() && *f > 0.0)
            .unwrap_or(1.0)
    };
    let set = |o: usize| TagRef::read(d, o).is_some_and(|r| !r.id.is_none());
    use h1_contract::shaders::{environment as senv, model};
    // A scale is the `f32` before its map's reference.
    match group {
        "senv" => {
            let detail = if set(senv::PRIMARY) {
                scale(senv::PRIMARY - 4)
            } else if set(senv::MICRO) {
                scale(senv::MICRO - 4)
            } else {
                1.0
            };
            out.detail = [detail; 2];
            out.bump = if set(senv::BUMP) { scale(senv::BUMP - 4) } else { 1.0 };
        }
        "soso" if set(model::DETAIL) => {
            let u = scale(SOSO_DETAIL_SCALE);
            out.detail = [u, u * scale(SOSO_DETAIL_V_SCALE)];
        }
        _ => {}
    }
    out
}

/// The instance vector that scales texture stage `stage`'s coordinates in
/// the implementation `bindings` of the template `tp`: the vector bound to
/// vertex constant `c[18 + stage]` (bank 1, register `stage`) with its x
/// and y. D: on the opaque templates the base's structure shaders use,
/// `c[18 + s]` carries stage `s`'s tiling (Coagulation's `coag_ground`:
/// its base 1×, grass and pebble detail 60×; `blood_cliffs`: base and bump
/// 1×, sandstone detail 12×).
pub fn stage_vector(
    tp: &tags::shader::TemplatePostprocess,
    bindings: tags::shader::ImplementationBindings,
    stage: usize,
) -> Option<usize> {
    tp.bindings
        .get(bindings.vertex_constants.indices())?
        .iter()
        .find(|b| {
            let mode = usize::from((b.word >> 5) & 0x1f);
            usize::from(b.word & 0xf) == stage
                && (b.word >> 4) & 1 == 1
                && tags_material::VECTOR_MODE_MASKS
                    .get(mode)
                    .is_some_and(|m| m & 0b11 == 0b11)
        })
        .map(|b| usize::from(b.source))
}

/// One rebuilt shader: the layout its Halo 1 shader chose and the Halo 1
/// maps it draws.
#[derive(Debug, Clone)]
pub struct ShaderCopy {
    /// The Halo 1 shader it is for (its name is the new tag's).
    pub h1_shader: String,
    /// The base material whose head (and so placement in the structure)
    /// it takes ([`Templates::material_heads`] index).
    pub material: usize,
    /// The stem and parameter layout ([`crate::shad`]).
    pub layout: &'static shad::Layout,
    /// Values over the layout's (tints).
    pub extras: shad::Extras,
    /// (role, index into [`Retexture::bitmaps`], tiling, LOD offset).
    pub maps: Vec<(shad::Role, usize, [f32; 2], f32)>,
    /// What Halo 1 supplies, by role, as (role, Halo 1 bitmap name).
    pub swapped: Vec<(&'static str, String)>,
}

/// Halo 1 bitmaps converted, and the shaders rebuilt to draw them: made
/// by [`plan`], added to the map by [`Retexture::install`].
#[derive(Debug, Clone, Default)]
pub struct Retexture {
    /// (Halo 1 bitmap name, its conversion).
    pub bitmaps: Vec<(String, h1_assets::models::Converted)>,
    pub copies: Vec<ShaderCopy>,
    /// Source shader name and translated globals index per collision material.
    pub collision: Vec<(Option<String>, u16)>,
    /// Informational conversion notes.
    pub notes: Vec<String>,
    /// The base's stems and default bitmaps.
    pub library: shad::Library,
    /// The shaders of groups in [`crate::h1_shaders::NATIVE_GROUPS`], as
    /// they are, in dependency order (an extra layer's shader before the
    /// shader that names it).
    pub natives: Vec<NativeShader>,
    /// Lens flares the natives name: (tag name, the lens, the index of
    /// its bitmap in [`Retexture::bitmaps`]).
    pub lenses: Vec<(String, crate::lens::H1Lens, Option<usize>)>,
    /// Per planned material, (material, shader name, index in
    /// [`Retexture::natives`]).
    pub native_materials: Vec<(usize, String, usize)>,
}

/// What one reference of a [`NativeShader`] stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeRef {
    /// A bitmap, by index in [`Retexture::bitmaps`].
    Bitmap(usize),
    /// A lens flare, by index in [`Retexture::lenses`].
    Lens(usize),
    /// Another native shader, by index in [`Retexture::natives`].
    Shader(usize),
}

/// A shader stored as it is ([`crate::h1_shaders::as_is`]) for a structure
/// or a collision material. Its datums are placeholders ([`NativeRef`]
/// by datum) until [`Retexture::install`] has the set's own.
#[derive(Debug, Clone)]
pub struct NativeShader {
    /// The Halo 1 shader's tag name (its name in the set).
    pub name: String,
    /// Its group.
    pub group: h1_contract::shaders::Group,
    /// Its tag as it is.
    pub block: Block,
    /// What each placeholder datum of the block stands for.
    pub refs: Vec<(TagId, NativeRef)>,
}

/// The part kind a structure part drawn by a native shader of `group` has:
/// the opaque groups draw as retail's opaque templates, the transparent
/// ones as `shader_templates\transparent\`.
pub fn native_part_kind(group: h1_contract::shaders::Group) -> u16 {
    use h1_contract::shaders::Group;
    match group {
        Group::Environment | Group::Model => crate::structure::PART_KIND,
        _ => crate::structure::PART_KIND_TRANSPARENT,
    }
}

/// A role's name in reports.
pub fn role_name(r: shad::Role) -> &'static str {
    match r {
        shad::Role::Base => "base",
        shad::Role::Detail => "detail",
        shad::Role::OpaqueDetail => "detail where the base is opaque",
        shad::Role::Micro => "micro detail",
        shad::Role::Cube => "reflection cube",
        shad::Role::Bump => "bump",
        shad::Role::Mask => "mask",
        shad::Role::Tile => "tile",
        shad::Role::ChangeColour => "change colour",
    }
}

/// Rebuild the shaders at their source material indices, converting each bitmap once.
pub fn plan<R: Read + Seek>(
    h1: &H1Map,
    base: &mut Map<R>,
    _templates: &Templates,
    materials: &[(usize, String)],
) -> Result<Retexture> {
    plan_with(h1, shad::Library::read(base), materials, |library, shader| {
        if shader.extras.illumination.is_some() {
            library.load_lighting(base, shader.layout)
        } else {
            library.load_detail_program(base)
        }
    })
}

fn plan_with(
    h1: &H1Map,
    library: shad::Library,
    materials: &[(usize, String)],
    mut load_program: impl FnMut(&mut shad::Library, &shad::H1Shader) -> Result<()>,
) -> Result<Retexture> {
    let mut out = Retexture {
        library,
        ..Retexture::default()
    };
    let mut converted = HashMap::<(h1_map::TagId, Option<u32>), usize>::new();
    let mut half_alpha = HashMap::new();
    let mut done: HashMap<(usize, String), ()> = HashMap::new();
    for (i, name) in materials {
        if done.insert((*i, name.clone()), ()).is_some() {
            continue;
        }
        let fail = |why: &str| crate::Error::no_rebuild(&h1.header().name, name, why);
        let mut candidates = h1
            .tags()
            .iter()
            .filter(|t| &t.name == name && shad::H1_GROUPS.contains(&t.group.to_string().as_str()));
        let tag = candidates
            .next()
            .ok_or_else(|| fail("missing source shader"))?;
        if candidates.next().is_some() {
            return Err(fail("ambiguous source shader path"));
        }
        if crate::sky_shaders::draws_nothing(h1, tag) {
            out.notes.push(no_draw_note(name));
            continue;
        }
        if crate::h1_shaders::is_native(&tag.group.0.to_be_bytes()) {
            let n = plan_native(h1, tag, &mut out, &mut converted, &mut Vec::new())?;
            out.native_materials.push((*i, name.clone(), n));
            continue;
        }
        let s = shad::read_h1(h1, tag).ok_or_else(|| fail(&shad::unsupported_definition(h1, tag)))?;
        if !out.library.has(s.layout) {
            return Err(fail(s.layout.stem));
        }
        let chosen = &s;
        if shad::uses_detail_program(chosen.layout, &chosen.extras)
            || chosen.extras.illumination.is_some()
        {
            load_program(&mut out.library, chosen)?;
        }
        let mut maps = Vec::new();
        let mut swapped = Vec::new();
        for (role, m) in &chosen.maps {
            // A plasma's picture with its brightness as alpha (converter
            // version 90, `shad::plasma_shader`), else the bitmap as it is.
            let gain = (*role == shad::Role::Mask)
                .then_some(chosen.extras.brightest_mask)
                .flatten();
            // The level emits this shader in place of the asset pass.
            // Keep the same reflection mask as bind_to_store, separate
            // from any ordinary use of that bitmap (including the mask).
            let k = if chosen.extras.illumination.is_some()
                && chosen.layout.stem == shad::TEX_BUMP_ENV.stem
                && *role == shad::Role::Base
            {
                if let Some(&k) = half_alpha.get(&m.bitmap) {
                    k
                } else {
                    let bitmap = h1.tag(m.bitmap)?;
                    let image = h1_assets::bitmaps::mask::convert_half_alpha(h1, bitmap)
                        .map_err(|e| fail(&e.to_string()))?;
                    let k = out.bitmaps.len();
                    out.bitmaps.push((format!("{}_reflection_half", bitmap.name), image));
                    half_alpha.insert(m.bitmap, k);
                    k
                }
            } else {
                bitmap_index(h1, &mut out, &mut converted, m.bitmap, gain)?
            };
            maps.push((*role, k, m.scale, shad::h1_lod_offset(h1, m.bitmap)));
            swapped.push((role_name(*role), out.bitmaps[k].0.clone()));
        }
        out.copies.push(ShaderCopy {
            h1_shader: name.clone(),
            material: *i,
            layout: chosen.layout,
            extras: chosen.extras.clone(),
            maps,
            swapped,
        });
    }
    Ok(out)
}

/// Converts the Halo 1 bitmap `id` once for the set ([`Retexture::bitmaps`]),
/// a plasma's brightness mask (`gain`) as its own copy, and returns its
/// index.
fn bitmap_index(
    h1: &H1Map,
    out: &mut Retexture,
    converted: &mut HashMap<(h1_map::TagId, Option<u32>), usize>,
    id: h1_map::TagId,
    gain: Option<f32>,
) -> Result<usize> {
    let key = (id, gain.map(f32::to_bits));
    if let Some(&k) = converted.get(&key) {
        return Ok(k);
    }
    let bitmap = h1.tag(id)?;
    let fail = |why: String| crate::Error::no_rebuild(&h1.header().name, &bitmap.name, why);
    let (name, image) = if let Some(gain) = gain {
        let image = h1_assets::bitmaps::mask::convert_brightest(h1, bitmap, gain)
            .map_err(|e| fail(e.to_string()))?;
        (shad::brightness_mask_name(&bitmap.name, gain), image)
    } else {
        let (_, image, _) =
            h1_assets::bitmaps::convert_bitmap(h1, bitmap).map_err(|e| fail(e.to_string()))?;
        (bitmap.name.clone(), image)
    };
    let k = out.bitmaps.len();
    out.bitmaps.push((name, image));
    converted.insert(key, k);
    Ok(k)
}

/// The first datum of the placeholders a [`NativeShader`]'s block holds.
const NATIVE_PLACEHOLDER: u32 = 0xfd00_0000;

/// Plans the shader `tag`, of a native group, as it is ([`crate::h1_shaders::as_is`]):
/// its bitmaps converted, its lens flare and its extra layers' shaders
/// planned before it. Returns its index in [`Retexture::natives`].
/// `stack` holds the shaders being planned, so a layer that names an
/// ancestor is an error.
pub fn plan_native(
    h1: &H1Map,
    tag: &h1_map::Tag,
    out: &mut Retexture,
    converted: &mut HashMap<(h1_map::TagId, Option<u32>), usize>,
    stack: &mut Vec<h1_map::TagId>,
) -> Result<usize> {
    use h1_contract::shaders::Group;
    let group = crate::h1_shaders::group_of(tag).ok_or_else(|| {
        crate::Error::no_rebuild(&h1.header().name, &tag.name, "not a shader group")
    })?;
    if let Some(i) = out
        .natives
        .iter()
        .position(|n| n.name == tag.name && n.group == group)
    {
        return Ok(i);
    }
    let fail = |why: String| crate::Error::no_rebuild(&h1.header().name, &tag.name, why);
    if stack.contains(&tag.id) {
        return Err(fail("its extra layers name the shader itself".into()));
    }
    stack.push(tag.id);
    let mut refs: Vec<(TagId, NativeRef)> = Vec::new();
    let block = {
        let mut target = |id: h1_map::TagId, _named: [u8; 4]| -> std::result::Result<TagId, String> {
            let t = h1.tag(id).map_err(|e| e.to_string())?;
            let code = t.group.0.to_be_bytes();
            let kind = match &code {
                b"bitm" => NativeRef::Bitmap(
                    bitmap_index(h1, out, converted, id, None).map_err(|e| e.to_string())?,
                ),
                b"lens" => {
                    let at = match out.lenses.iter().position(|l| l.0 == t.name) {
                        Some(i) => i,
                        None => {
                            let l = crate::lens::H1Lens::read(h1, t).map_err(|e| e.to_string())?;
                            let bitmap = l
                                .bitmap
                                .map(|b| bitmap_index(h1, out, converted, b, None))
                                .transpose()
                                .map_err(|e| e.to_string())?;
                            out.lenses.push((t.name.clone(), l, bitmap));
                            out.lenses.len() - 1
                        }
                    };
                    NativeRef::Lens(at)
                }
                c if Group::from_code(c).is_some() => NativeRef::Shader(
                    plan_native(h1, t, out, converted, stack).map_err(|e| e.to_string())?,
                ),
                c => return Err(format!("names a `{}`", String::from_utf8_lossy(c))),
            };
            let datum = TagId(NATIVE_PLACEHOLDER + refs.len() as u32);
            refs.push((datum, kind));
            Ok(datum)
        };
        crate::h1_shaders::as_is(h1, tag, &mut target).map_err(fail)?
    };
    stack.pop();
    out.natives.push(NativeShader {
        name: tag.name.clone(),
        group,
        block,
        refs,
    });
    Ok(out.natives.len() - 1)
}

/// Replaces each placeholder datum in `block` (and its children) by its
/// entry of `ids`.
fn substitute(block: &mut Block, ids: &HashMap<u32, TagId>) {
    use map::build::FixupKind;
    for f in &mut block.fixups {
        match &mut f.kind {
            FixupKind::TagId(id) | FixupKind::TagRef(id) => {
                if let Some(r) = ids.get(&id.0) {
                    *id = *r;
                }
            }
            FixupKind::Block { child, .. } | FixupKind::Data(child) | FixupKind::Pointer(child) => {
                substitute(child, ids)
            }
            _ => {}
        }
    }
}

/// Binds the maps of the shader `s` (read from `tag`) for a conversion
/// into the store, by [`shad::bindings`], the object converter's rule: a
/// plain role names `halo1\<bitmap path>.bitm`, which is converted on its
/// own; a derived bitmap ([`shad::Derive`]) is a part of its source
/// bitmap ([`derived_part`]), put here and returned with the bindings.
/// The extras are the ones to build with.
#[allow(clippy::type_complexity)]
pub fn bind_to_store(
    ctx: &mut h1_assets::store::Ctx<'_>,
    tag: &h1_map::Tag,
    s: &shad::H1Shader,
    refs: &mut h1_store::Refs,
) -> h1_assets::store::Result<(
    HashMap<shad::Role, shad::Bound>,
    shad::Extras,
    Vec<h1_assets::store::Stored>,
)> {
    use h1_assets::bitmaps::mask;
    let (bindings, extras) = shad::bindings(ctx.map, tag, s);
    let mut maps = HashMap::new();
    let mut stored = Vec::new();
    for b in &bindings {
        let m = b.map;
        let bitmap = ctx.map.tag(m.bitmap).map_err(|e| ctx.fail(tag, e))?.clone();
        let key = match derived_part(ctx.map, b.derive) {
            None => ctx.key(&bitmap, b"bitm")?,
            Some(part) => {
                let key = ctx.part(&bitmap, b"bitm", &part)?;
                let c = match b.derive {
                    shad::Derive::ReflectionMask(id) => {
                        let multipurpose = ctx.map.tag(id).map_err(|e| ctx.fail(tag, e))?.clone();
                        mask::convert_reflection_mask(ctx.map, &bitmap, &multipurpose)
                    }
                    shad::Derive::Brightest(gain) => mask::convert_brightest(ctx.map, &bitmap, gain),
                    shad::Derive::ChangeColour(slot) => mask::convert_change_colour(
                        ctx.map,
                        &bitmap,
                        shad::SOSO_CHANGE_COLOUR_CHANNEL,
                        slot,
                    ),
                    shad::Derive::CutoutBump => mask::convert_cutout_bump(ctx.map, &bitmap),
                    shad::Derive::HalfAlpha => mask::convert_half_alpha(ctx.map, &bitmap),
                    shad::Derive::Plain => unreachable!("a plain map has no part"),
                }
                .map_err(|e| ctx.fail(&bitmap, e))?;
                stored.push(ctx.put_converted(&bitmap, key.clone(), &c, &h1_store::Refs::new(), None)?);
                key
            }
        };
        maps.insert(
            b.role,
            shad::Bound {
                id: refs.id(&key),
                scale: m.scale,
                lod_offset: shad::h1_lod_offset(ctx.map, m.bitmap),
            },
        );
    }
    Ok((maps, extras, stored))
}

/// The part of its source bitmap's key a derived bitmap is stored as
/// (`halo1\<bitmap path>\<part>.bitm`); `None` for [`shad::Derive::Plain`].
///
/// | Derive | Source | Part |
/// |---|---|---|
/// | reflection mask | the base | `reflection_<multipurpose map's leaf>` |
/// | brightness | the picture | `brightness_<gain × 1000>` |
/// | change colour | the multipurpose map | `change_color_<slot>` |
/// | cut-out bump | the base | `alpha_test_bump` |
/// | half alpha | an `senv` base | `reflection_half` |
pub fn derived_part(h1: &H1Map, derive: shad::Derive) -> Option<String> {
    Some(match derive {
        shad::Derive::Plain => return None,
        shad::Derive::ReflectionMask(id) => {
            let name = h1.tag(id).map_or_else(|_| format!("{:08x}", id.0), |t| t.name.clone());
            let leaf = name.rsplit('\\').next().unwrap_or(&name).to_owned();
            format!("reflection_{leaf}")
        }
        shad::Derive::Brightest(gain) => format!("brightness_{}", (gain * 1000.0).round() as u32),
        shad::Derive::ChangeColour(slot) => format!("change_color_{slot}"),
        shad::Derive::CutoutBump => "alpha_test_bump".to_owned(),
        shad::Derive::HalfAlpha => "reflection_half".to_owned(),
    })
}

/// The report line for a shader Halo 1 draws as nothing.
pub fn no_draw_note(shader: &str) -> String {
    format!("{shader}: Halo 1 draws nothing (no stage has a map); its parts are left out")
}

/// Removes the parts of `parts` whose shader Halo 1 draws as nothing
/// (`no_draw`, [`crate::sky_shaders::draws_nothing`]); returns the names of
/// those shaders, sorted, once each, for the report ([`no_draw_note`]).
pub fn drop_no_draw_parts<T>(
    parts: &mut Vec<T>,
    shader: impl Fn(&T) -> &str,
    mut no_draw: impl FnMut(&str) -> bool,
) -> Vec<String> {
    let mut seen: std::collections::BTreeMap<String, bool> = std::collections::BTreeMap::new();
    parts.retain(|p| {
        let name = shader(p);
        let drops = match seen.get(name) {
            Some(&d) => d,
            None => {
                let d = no_draw(name);
                seen.insert(name.to_owned(), d);
                d
            }
        };
        !drops
    });
    seen.into_iter().filter_map(|(n, d)| d.then_some(n)).collect()
}

/// [`drop_no_draw_parts`] for a map's shaders: those Halo 1 draws as nothing.
/// A name no shader tag has is left for [`plan`]'s named error.
pub fn drop_no_draw_meshes(h1: &H1Map, parts: &mut Vec<crate::structure::Mesh>) -> Vec<String> {
    drop_no_draw_parts(
        parts,
        |m| m.shader.as_str(),
        |name| {
            h1.tags()
                .iter()
                .filter(|t| t.name == name && shad::H1_GROUPS.contains(&t.group.to_string().as_str()))
                .any(|t| crate::sky_shaders::draws_nothing(h1, t))
        },
    )
}

/// Plan render and collision shaders together so a collision-only shader also gets a datum.
pub fn plan_bsp<R: Read + Seek>(
    h1: &H1Map,
    base: &mut Map<R>,
    materials: &[(usize, String)],
    collision: &[TagRef],
) -> Result<Retexture> {
    let meta =
        tags::object::Metadata::read(base).map_err(|e| crate::Error::Textures(e.to_string()))?;
    let globals = crate::materials::global_materials(base, &meta).map_err(crate::Error::Textures)?;
    plan_materials(h1, &globals, materials, collision, |all| {
        plan(h1, base, &Templates::default(), all)
    })
}

/// Compile the material palettes against the exported gameplay tags.
pub fn stored_bsp(
    h1: &H1Map,
    globals: &[String],
    library: &shad::Library,
    materials: &[(usize, String)],
    collision: &[TagRef],
) -> Result<Retexture> {
    plan_materials(h1, globals, materials, collision, |all| {
        // The exported library includes the compiled detail program.
        plan_with(h1, library.clone(), all, |_, _| Ok(()))
    })
}

fn plan_materials(
    h1: &H1Map,
    globals: &[String],
    materials: &[(usize, String)],
    collision: &[TagRef],
    make: impl FnOnce(&[(usize, String)]) -> Result<Retexture>,
) -> Result<Retexture> {
    let mut all = materials.to_vec();
    let mut palette = Vec::with_capacity(collision.len());
    for r in collision {
        let tag = h1.tag(r.id)?;
        let fail = |why: &str| crate::Error::no_rebuild(&h1.header().name, &tag.name, why);
        let bytes = h1.tag_data(tag)?;
        let material = bytes
            .get(0x22..0x24)
            .ok_or_else(|| fail("short source shader header"))?;
        let index = usize::from(u16::from_le_bytes([material[0], material[1]]));
        let (_, global) = crate::materials::MATERIALS
            .get(index)
            .ok_or_else(|| fail("unknown source material type"))?;
        let index = globals
            .iter()
            .position(|n| n.as_str() == *global)
            .and_then(|i| u16::try_from(i).ok())
            .ok_or_else(|| fail(global))?;
        if crate::sky_shaders::draws_nothing(h1, tag) {
            // Collision keeps its material; there is no shader to draw.
            palette.push((None, index));
            continue;
        }
        palette.push((Some(tag.name.clone()), index));
        if !all.iter().any(|(_, name)| name == &tag.name) {
            all.push((all.len(), tag.name.clone()));
        }
    }
    let mut textures = make(&all)?;
    textures.collision = palette;
    Ok(textures)
}

impl Retexture {
    /// Install the source images and shaders and build both material palettes.
    /// Multiple BSPs may share a shader already rebuilt for this output map.
    pub fn install(
        &self,
        set: &mut TagSet,
        templates: &Templates,
        materials: &[(usize, String)],
    ) -> Result<(Templates, Vec<usize>)> {
        let mut ids = Vec::new();
        for (name, c) in &self.bitmaps {
            let have = set.converted(c.group, name);
            ids.push(match have {
                Some(id) => id,
                None => c.clone().install(set, name)?,
            });
        }
        set.add_group(SHAD, None, None);
        let mut out = templates.clone();
        let mut heads: HashMap<(usize, &str), usize> = HashMap::new();
        // The shaders stored as they are: lens flares, then each shader
        // after the ones it names.
        let mut lens_ids = Vec::new();
        for (name, lens, bitmap) in &self.lenses {
            let root = crate::lens::rebuild(lens, bitmap.map(|k| ids[k]))?;
            let c = h1_assets::models::Converted {
                group: map::FourCC(*b"lens"),
                root,
                raw: Vec::new(),
            };
            lens_ids.push(match set.converted(c.group, name) {
                Some(id) => id,
                None => c.install(set, name)?,
            });
        }
        let mut native_ids: Vec<TagId> = Vec::new();
        for n in &self.natives {
            let class = map::FourCC(n.group.code());
            set.add_group(class, None, None);
            let id = match set.converted(class, &n.name) {
                Some(id) => id,
                None => {
                    let by_datum: HashMap<u32, TagId> = n
                        .refs
                        .iter()
                        .map(|(d, r)| {
                            (
                                d.0,
                                match *r {
                                    NativeRef::Bitmap(k) => ids[k],
                                    NativeRef::Lens(k) => lens_ids[k],
                                    NativeRef::Shader(k) => native_ids[k],
                                },
                            )
                        })
                        .collect();
                    let mut block = n.block.clone();
                    substitute(&mut block, &by_datum);
                    let id = set.add_tag(class, &n.name, TagPayload::Built(block))?;
                    set.record_conversion(class, &n.name, id);
                    id
                }
            };
            native_ids.push(id);
        }
        for (material, name, at) in &self.native_materials {
            let n = &self.natives[*at];
            let mut head = [0u8; 16];
            head[4..8].copy_from_slice(&TagId::NULL.0.to_le_bytes());
            head[0x8..0xc].copy_from_slice(&map::FourCC(n.group.code()).as_u32().to_le_bytes());
            head[0xc..0x10].copy_from_slice(&native_ids[*at].0.to_le_bytes());
            out.material_heads.push(head);
            out.part_kinds.push(native_part_kind(n.group));
            heads.insert((*material, name.as_str()), out.material_heads.len() - 1);
        }
        for c in &self.copies {
            let id = match set.converted(SHAD, &c.h1_shader) {
                Some(id) => id,
                None => {
                    let maps: HashMap<shad::Role, shad::Bound> = c
                        .maps
                        .iter()
                        .map(|&(r, k, scale, lod_offset)| {
                            (
                                r,
                                shad::Bound {
                                    id: ids[k],
                                    scale,
                                    lod_offset,
                                },
                            )
                        })
                        .collect();
                    let tree = self.library.build_surface(set, &c.h1_shader, c.layout, &maps, &c.extras)?;
                    let id = set.add_tag(SHAD, &c.h1_shader, TagPayload::Built(tree))?;
                    set.record_conversion(SHAD, &c.h1_shader, id);
                    id
                }
            };
            let mut head = [0u8; 16];
            head[4..8].copy_from_slice(&TagId::NULL.0.to_le_bytes());
            head[0x8..0xc].copy_from_slice(&SHAD.as_u32().to_le_bytes());
            head[0xc..0x10].copy_from_slice(&id.0.to_le_bytes());
            out.material_heads.push(head);
            out.part_kinds
                .push(crate::structure::part_kind(c.layout.stem));
            heads.insert(
                (c.material, c.h1_shader.as_str()),
                out.material_heads.len() - 1,
            );
        }
        for (name, global) in &self.collision {
            let id = match name {
                Some(name) => set
                    .converted(SHAD, name)
                    .or_else(|| {
                        self.natives
                            .iter()
                            .position(|n| &n.name == name)
                            .map(|i| native_ids[i])
                    })
                    .ok_or_else(|| {
                        crate::Error::no_rebuild(&set.name, name, "missing collision shader")
                    })?,
                None => TagId::NULL, // Object collision materials have a substance and no shader.
            };
            let mut row = [0u8; crate::structure::COLLISION_MATERIAL];
            row[4..8].copy_from_slice(&TagId::NULL.0.to_le_bytes());
            row[8..10].copy_from_slice(&global.to_le_bytes());
            row[10..12].copy_from_slice(&(-1i16).to_le_bytes());
            row[12..16].copy_from_slice(&SHAD.as_u32().to_le_bytes());
            row[16..20].copy_from_slice(&id.0.to_le_bytes());
            out.collision_materials.push(row);
        }
        let used = materials
            .iter()
            .map(|(i, n)| {
                heads.get(&(*i, n.as_str())).copied().ok_or_else(|| {
                    crate::Error::no_rebuild(&set.name, n, "missing planned structure material")
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((out, used))
    }
}

/// The compiled templates and rasterizer resources used to build model materials.
#[derive(Debug, Clone)]
pub struct ModelTemplate {
    pub library: shad::Library,
}

pub const MODEL_TEMPLATE: &str = shad::TEX_BUMP.stem;

pub fn model_template<R: Read + Seek>(base: &mut Map<R>) -> ModelTemplate {
    let mut library = shad::Library::read(base);
    library.load_model_lighting(base);
    ModelTemplate { library }
}

/// Model and terrain programs from the shared, relocated loose tags.
pub fn stored_model_template(
    meta: &tags::object::Metadata,
    tags: &[(TagId, map::FourCC, String, u32)],
) -> Result<ModelTemplate> {
    Ok(ModelTemplate {
        library: shad::Library::stored(meta, tags)?,
    })
}

impl ModelTemplate {
    /// A [`shad::TEX_BUMP`] drawing `base` as its base map and `detail`
    /// (else the default detail) as its detail map, tiled `detail_scale`
    /// times (u, v) over the base, its bump map flat.
    /// The datums are [`map::build::FixupKind::TagId`] fixups, so a datum
    /// not yet installed (an `h1_objects` tree's local one) is filled in
    /// later.
    pub fn build_opaque(
        &self,
        base: TagId,
        detail: Option<TagId>,
        detail_scale: [f32; 2],
    ) -> Result<Block> {
        let bound = |id, scale| shad::Bound {
            id,
            scale,
            lod_offset: 0.0,
        };
        let mut maps = HashMap::new();
        maps.insert(shad::Role::Base, bound(base, [1.0, 1.0]));
        if let Some(d) = detail {
            maps.insert(shad::Role::Detail, bound(d, detail_scale));
        }
        self.library.build(&shad::TEX_BUMP, &maps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use h1_map::Group;
    use tags::shader::{ImplementationBindings, IndexRange, ParameterBinding, TemplatePostprocess};

    #[test]
    fn a_shader_that_draws_nothing_drops_its_parts() {
        use crate::sky_shaders::maps_draw_nothing;
        // Two elements of 0x14 bytes, bitmap reference at 4 (16 bytes: group,
        // name address, name length, id): the id is the last four bytes.
        let element = |id: u32| {
            let mut e = [0u8; 0x14];
            e[4..8].copy_from_slice(&Group::new(b"bitm").0.to_le_bytes());
            e[16..20].copy_from_slice(&id.to_le_bytes());
            e
        };
        let null = element(u32::MAX);
        let lit = element(7);
        assert!(maps_draw_nothing(&[], 0x14, 4), "no stages");
        assert!(maps_draw_nothing(&[null, null].concat(), 0x14, 4));
        assert!(!maps_draw_nothing(&[null, lit].concat(), 0x14, 4));
        assert!(!maps_draw_nothing(&null[..8], 0x14, 4), "a short element is an error");

        let mut parts = vec!["glow", "wall", "glow", "floor"];
        let dropped = drop_no_draw_parts(&mut parts, |p| p, |n| n == "glow");
        assert_eq!(parts, ["wall", "floor"]);
        assert_eq!(dropped, ["glow"]);
        assert!(no_draw_note("glow").starts_with("glow:"));
    }

    #[test]
    fn native_shader_names_cannot_fill_a_missing_source_material() {
        let mut set = TagSet::new(map::CacheType::Multiplayer, "source_map", "scenario");
        set.add_group(SHAD, None, None);
        set.add_tag(SHAD, "stone", TagPayload::Empty).unwrap();
        let textures = Retexture {
            collision: vec![(Some("stone".into()), 5)],
            ..Default::default()
        };
        let error = textures
            .install(&mut set, &Templates::default(), &[])
            .unwrap_err();
        assert!(
            matches!(error, crate::Error::NoRebuild { map, tag, .. } if map == "source_map" && tag == "stone")
        );
    }

    #[test]
    fn collision_materials_keep_their_own_global_indices_and_shader_datums() {
        let mut set = TagSet::new(map::CacheType::Multiplayer, "source", "scenario");
        set.add_group(SHAD, None, None);
        let mut textures = Retexture::default();
        let mut expected = Vec::new();
        for (name, material) in [("snow", 8u16), ("ice", 2u16)] {
            let shader = set.add_tag(SHAD, name, TagPayload::Empty).unwrap();
            set.record_conversion(SHAD, name, shader);
            textures.collision.push((Some(name.into()), material));
            expected.push((material, shader));
        }
        let (templates, _) = textures
            .install(&mut set, &Templates::default(), &[])
            .unwrap();
        for (row, (material, shader)) in templates.collision_materials.iter().zip(expected) {
            assert_eq!(&row[8..10], &material.to_le_bytes());
            assert_eq!(&row[16..20], &shader.0.to_le_bytes());
        }
    }

    /// A vector binding: register `reg`, `bank`, component `mode`, from
    /// instance vector `source`.
    fn vector(reg: u16, bank: u16, mode: u16, source: u8) -> ParameterBinding {
        ParameterBinding {
            word: reg | bank << 4 | mode << 5,
            b2: 0,
            source,
        }
    }

    #[test]
    fn a_stage_is_tiled_by_the_vector_bound_to_its_constant_x_and_y() {
        let tp = TemplatePostprocess {
            lods: Vec::new(),
            layers: Vec::new(),
            passes: Vec::new(),
            implementations: Vec::new(),
            bindings: vec![
                // Another implementation's.
                vector(0, 1, 13, 9),
                // c[18] from vector 3 (all of it), c[19] from vector 2;
                // vector 5 fills c[20]'s z and w only (mode 10), vector 4
                // its x and y (mode 11); vector 7 a vertex default.
                vector(0, 1, 13, 3),
                vector(1, 1, 13, 2),
                vector(2, 1, 10, 5),
                vector(2, 1, 11, 4),
                vector(3, 0, 13, 7),
            ],
        };
        let ib = ImplementationBindings {
            vertex_constants: IndexRange { start: 1, count: 5 },
            ..Default::default()
        };
        let got: Vec<_> = (0..4).map(|s| stage_vector(&tp, ib, s)).collect();
        assert_eq!(got, [Some(3), Some(2), Some(4), None]);
    }

    /// A `soso`'s detail is tiled by its own scale (invented bytes): u the
    /// scale, v the scale times its multiplier; 1 without a detail map,
    /// and for a scale that isn't positive.
    #[test]
    fn a_model_shader_tiles_its_detail_by_its_scale() {
        let mut d = vec![0u8; 0x1b8];
        let put = |d: &mut Vec<u8>, at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut d, SOSO_DETAIL_SCALE, 16f32.to_bits());
        put(&mut d, SOSO_DETAIL_V_SCALE, 0.5f32.to_bits());
        // No detail map (a null reference): 1.
        put(&mut d, 0xdc + 12, u32::MAX);
        assert_eq!(scales_from("soso", &d).detail, [1.0, 1.0]);
        put(&mut d, 0xdc, u32::from_le_bytes(*b"mtib"));
        put(&mut d, 0xdc + 12, 0xe1ad_0039);
        assert_eq!(scales_from("soso", &d).detail, [16.0, 8.0]);
        put(&mut d, SOSO_DETAIL_SCALE, (-2f32).to_bits());
        put(&mut d, SOSO_DETAIL_V_SCALE, 0);
        assert_eq!(scales_from("soso", &d).detail, [1.0, 1.0]);
        // An `senv` reads its own offsets, not these.
        assert_eq!(scales_from("senv", &d).detail, [1.0, 1.0]);
    }
}
