//! A Halo 3 BSP's static lighting as a [`Basis::Halo3`] lightmap bundle
//! (docs/games/h3/lighting.md).
//!
//! | Halo 3 | Bundle |
//! |---|---|
//! | `lightprobe_texture_reference` image `i` (8 DXT5 slices) and `dominant_light_intensity_texture_reference` image `i` (2) | page `i`: `sh0..sh3` decoded, the dominant light in `w` |
//! | `lightmap_compress_scale_0..3`, `_dominant` | multiplied in: the bundle holds the SH itself |
//! | a cluster or instance's `lightprobe_texture_array_index` | a [`Chart`] naming that page |
//! | an instance's `pervertex_block_index` and its buffer in the lighting geometry | a vertex stream ([`decode_vertex`]) and a [`Chart`] naming it; streams numbered in instance order ([`instances`]) |
//! | the scenario's `camera_effects` (`cfxs`), the globals' where it passes a setting on: its exposure and alt exposure fields | the manifest's [`Exposure`] ([`exposure`]) |
//! | the BSP's sky ([`sky_of`]): its object's render model's last `sky_lights` element, default.xex's real sun | the manifest's [`SkySun`] ([`sky_sun`]) |
//!
//! Each coefficient is the sum of a slice pair, the pair's alphas a scale:
//! `L_k = scale_k * a.w * b.w * (2 (a.rgb + b.rgb) - 2)` for slices
//! `a = 2k`, `b = 2k + 1`, and the dominant light the same over the two
//! dominant slices.

pub mod zone;
pub(crate) mod reflections;

use std::io::{Read, Seek};

use level_packs::lightmap_bundle::{AltExposure, Basis, Bundle, Chart, Exposure, ExposureWeights, Feedback, Manifest, Owner, ShLevel, ShPage, SkySun, Stream, StreamData, f16_pack};
use content_hash::{Hasher, Sha256};
use h3_map::bitmap::{Bitmap, Format, Kind, Pages, read_levels};
use h3_map::resource::MapSet;
use h3_map::tag::Struct;
use h3_map::{FourCc, TagId};

use crate::geometry;
use crate::structure::{block, int, resource_of};
use crate::{Error, Result, invalid};

/// The bundle's tier for an import.
pub const TIER: &str = level_packs::lightmap_bundle::IMPORT_TIER;
/// Slices of the SH texture array.
pub const SH_SLICES: u32 = 8;
/// Slices of the dominant light texture array.
pub const DOMINANT_SLICES: u32 = 2;

/// An instance lit per vertex: its `bsp_per_vertex_data` element and that
/// element's buffer of the lighting geometry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerVertex {
    pub owner: Owner,
    pub index: u32,
    /// `bsp_per_vertex_data` element.
    pub block: u32,
    /// Its `light_probe_vertex_buffer_index` into the lighting geometry.
    pub vertex_buffer: i32,
    /// That buffer's declaration, stride and vertex count, once read.
    pub buffer: Option<(u16, u16, u32)>,
}

/// A BSP's lighting: the bundle, the compression scales it was decoded
/// with, and the geometry lit per vertex.
#[derive(Clone, Debug)]
pub struct Lighting {
    pub bundle: Bundle,
    /// `lightmap_compress_scale_0..3` and `_dominant`.
    pub scales: [f32; 5],
    pub per_vertex: Vec<PerVertex>,
    /// Instances with neither a page nor a per-vertex block.
    pub unlit_instances: Vec<u32>,
    /// Why the bundle names no sky sun ([`sky_sun`]), when it names none.
    pub no_sky_sun: Option<String>,
}

/// One `sky_lights` element of a render model: the lights the sky lit the
/// level's lightmaps with, `direction` towards the light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyLight {
    pub direction: [f32; 3],
    pub intensity: [f32; 3],
    pub solid_angle: f32,
}

impl SkyLight {
    /// A decoded `sky_lights` element.
    pub fn read(s: &Struct) -> Result<Self> {
        let v = |n: &str| -> Result<[f32; 3]> {
            let x = s.floats(n).ok_or_else(|| invalid(format!("sky_lights has no {n}")))?;
            <[f32; 3]>::try_from(x).map_err(|_| invalid(format!("sky_lights {n} has {} components", x.len())))
        };
        Ok(Self { direction: v("direction")?, intensity: v("intensity")?, solid_angle: float(s, "solid_angle")? })
    }
}

/// The sun of a sky's lights, as default.xex's real sun takes it
/// (0x8216fbf8): the list's last element, its direction normalised and its
/// colour `intensity * solid_angle` (before 0x8216fbf8's own constant).
/// Guardian's and Valhalla's skies hold 199 dome lights of `4 pi / 199`
/// steradians each, then the sun. `Err` when the list is empty or the last
/// light has no direction: the sky names no sun.
pub fn sun_of(lights: &[SkyLight]) -> std::result::Result<([f32; 3], [f32; 3]), String> {
    let last = lights.last().ok_or("its render model has no sky lights")?;
    let [x, y, z] = last.direction;
    let len = (x * x + y * y + z * z).sqrt();
    if !len.is_finite() || len < 1e-4 {
        return Err(format!("its last sky light has no direction ({:?})", last.direction));
    }
    Ok((last.direction.map(|c| c / len), last.intensity.map(|c| c * last.solid_angle)))
}

/// Which `skies` element lights BSP `bsp`: the BSP's `default_sky_index`
/// when it names one (the sky default.xex's atmosphere takes the real sun
/// from, 0x8216c9ec), else the one sky whose `active_on_bsps` holds the
/// BSP. `Err` names why there is no one sky.
pub fn sky_of(default_sky: i64, active_on_bsps: &[i64], bsp: usize) -> std::result::Result<u32, String> {
    if default_sky >= 0 {
        return match usize::try_from(default_sky) {
            Ok(k) if k < active_on_bsps.len() => Ok(k as u32),
            _ => Err(format!("its default_sky_index {default_sky} names no sky of {}", active_on_bsps.len())),
        };
    }
    let active: Vec<u32> = (0..active_on_bsps.len())
        .filter(|&k| bsp < 64 && (active_on_bsps[k] >> bsp) & 1 != 0)
        .map(|k| k as u32)
        .collect();
    match active.as_slice() {
        [k] => Ok(*k),
        [] => Err(format!("no sky of {} is active on BSP {bsp}", active_on_bsps.len())),
        many => Err(format!("skies {many:?} are all active on BSP {bsp} and it names no default")),
    }
}

/// BSP `bsp`'s sun as its sky names it ([`sky_of`], [`sun_of`]): the sky
/// object's (`scen`) model's (`hlmt`) render model's (`mode`) last
/// `sky_lights` element. `Ok(Err(why))` when the sky names none.
pub fn sky_sun<R: Read + Seek>(set: &mut MapSet<R>, scnr: &Struct, bsp: usize) -> Result<std::result::Result<SkySun, String>> {
    let bsps = block(scnr, "structure_bsps")?;
    let default_sky = bsps.get(bsp).ok_or_else(|| invalid(format!("the scenario has no BSP {bsp}")))?.int("default_sky_index").unwrap_or(-1);
    let skies = scnr.block("skies").unwrap_or_default();
    let active: Vec<i64> = skies.iter().map(|s| s.int("active_on_bsps").unwrap_or(0)).collect();
    let sky = match sky_of(default_sky, &active, bsp) {
        Ok(k) => k,
        Err(why) => return Ok(Err(why)),
    };
    let Some(object) = crate::arsenal::reference(&skies[sky as usize], "sky_object", "scen")? else {
        return Ok(Err(format!("sky {sky} names no object")));
    };
    let scen = set.main.read_typed(object)?;
    let Some(model) = crate::arsenal::reference(&scen.root, "model", "hlmt")? else {
        return Ok(Err(format!("sky {sky}'s object has no model")));
    };
    let refs = crate::objects::ModelRefs::read(&set.main.read_tag(model)?, &format!("sky {sky}'s model"))?;
    let Some(render) = refs.render else {
        return Ok(Err(format!("sky {sky}'s model has no render model")));
    };
    Ok(model_sun(set, render)?.map(|(direction, colour)| SkySun { sky, direction, colour }).map_err(|why| format!("sky {sky}: {why}")))
}

/// The sun a sky's render model `render` names ([`sun_of`] over its
/// `sky_lights`): the unit direction towards it and its colour. The
/// sky's lightmap bundle ([`sky_sun`]) and its converted `sky ` tag
/// ([`crate::objects::sky_root_with_sun`]) take the same one.
pub fn model_sun<R: Read + Seek>(set: &mut MapSet<R>, render: TagId) -> Result<std::result::Result<([f32; 3], [f32; 3]), String>> {
    let mode = set.main.read_typed(render)?;
    let lights = mode.root.block("sky_lights").unwrap_or_default().iter().map(SkyLight::read).collect::<Result<Vec<_>>>()?;
    Ok(sun_of(&lights))
}

fn float(s: &Struct, name: &str) -> Result<f32> {
    s.float(name)
        .ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

/// The exposure fields of a `cfxs` (`camera_fx_settings`) tag, as
/// default.xex applies them (0x8216ae48): bit 0 of `exposure_flags`
/// passes the settings on to the next tag of the chain, bit 2 turns the
/// luminance feedback on. `None` for exposure settings that pass on and
/// no `globals` tag to take them from.
///
/// `globals` is the next tag of retail's chain, the `cfxs` the globals
/// tag names (`matg + 0x4fc`). Each setting passes on alone: the alt
/// exposure's two ([`AltExposure`]) come from `globals` when their own
/// bit 0 is set, as 0x8216ae48 takes the chain's last tag whatever its
/// flags.
pub fn exposure(cfxs: &Struct, globals: Option<&Struct>) -> Result<Option<Exposure>> {
    let inherits = |s: &Struct, field: &str| -> Result<bool> {
        Ok(s.flag_names(field)
            .ok_or_else(|| invalid(format!("{} has no {field}", s.def.name)))?
            .contains(&"inherit"))
    };
    // The tag a setting is taken from: this one, else the globals'.
    let from = |field: &str| -> Result<Option<&Struct>> {
        Ok(if !inherits(cfxs, field)? { Some(cfxs) } else { globals })
    };
    let alt = match (from("alt_exposure_flags")?, from("alt_exposure_blend_flags")?) {
        (Some(a), Some(b)) => Some(AltExposure { stops: float(a, "alt_exposure")?, blend: float(b, "alt_exposure_blend")? }),
        _ => None,
    };
    let Some(e) = from("exposure_flags")? else { return Ok(None) };
    let flags = e.flag_names("exposure_flags").unwrap_or_default();
    // The law's rate and window come with the exposure's setting
    // (0x8216b4b8 reads them from the tag 0x8216ae48 picked for it); the
    // measure's blend is its own setting (`state + 0x10c`).
    let feedback = match from("auto_exposure_blend_flags")? {
        Some(b) => Some(Feedback {
            rate: float(e, "exposure_rate")?,
            window: float(e, "exposure_window")?,
            blend: float(b, "auto_exposure_blend")?,
        }),
        None => None,
    };
    Ok(Some(Exposure {
        auto: flags.contains(&"auto_exposure"),
        exposure: float(e, "exposure")?,
        minimum: float(e, "exposure_minimum")?,
        maximum: float(e, "exposure_maximum")?,
        auto_target: float(e, "auto_exposure_target")?,
        alt,
        feedback,
    }))
}

/// `rasterizer_globals`' default bitmap the luminance measure weighs the
/// frame by (default.xex 0x82185b38 binds it through 0x82185ff0): entry 7
/// of the block at `rasg + 0x0` (0x14 bytes each, the bitmap's datum at
/// `+0x10`), entry 0 when the block has 7 or fewer.
pub const EXPOSURE_WEIGHT_ENTRY: usize = 7;

/// The weight map of the luminance measure ([`ExposureWeights`]): the
/// globals tag's `rasterizer_globals` (`matg + 0x4ec`, its datum at
/// `+0x4f8`), its default bitmap [`EXPOSURE_WEIGHT_ENTRY`], level 0 as
/// `y8` bytes. `None` when the map has no globals tag, it names no
/// `rasg`, or the entry names no bitmap.
pub fn exposure_weights<R: Read + Seek>(set: &mut MapSet<R>) -> Result<Option<ExposureWeights>> {
    let be = |b: &[u8], at: usize| u32::from_be_bytes(b[at..at + 4].try_into().expect("4 bytes"));
    let Ok(matg) = set.main.singleton(FourCc::new("matg").unwrap()) else { return Ok(None) };
    let bytes = set.main.read_tag(matg)?;
    let Some(r) = bytes.get(0x4ec..0x4fc) else { return Ok(None) };
    let rasg = TagId(be(r, 0xc));
    if &r[0..4] != b"rasg" || rasg.is_none() {
        return Ok(None);
    }
    let globals = set.main.read_tag(rasg)?;
    let Some(head) = globals.get(0..8) else { return Ok(None) };
    let (count, addr) = (be(head, 0) as usize, be(head, 4));
    if count == 0 {
        return Ok(None);
    }
    let entry = if count > EXPOSURE_WEIGHT_ENTRY { EXPOSURE_WEIGHT_ENTRY } else { 0 };
    let e = set.main.read_tag_addr(addr + 0x14 * entry as u32, 0x14)?;
    let id = TagId(be(&e, 0x10));
    if id.is_none() {
        return Ok(None);
    }
    let bm = Bitmap::read(&set.main.read_typed(id)?)?;
    let zone = set.main.zone()?;
    let play = set.main.play()?;
    let mut pages = Pages::default();
    let levels = read_levels(set, &play, &zone, &mut pages, &bm, id, 0)?;
    let base = levels
        .iter()
        .find(|l| l.level == 0)
        .ok_or_else(|| invalid("the exposure weight map has no level 0"))?;
    let rgba = base.to_rgba8()?;
    Ok(Some(ExposureWeights {
        width: base.width,
        height: base.height,
        // `y8` replicates its byte to every channel; the shader reads green.
        texels: rgba.chunks_exact(4).map(|p| p[1]).collect(),
    }))
}

/// The `cfxs` the globals tag names (`matg + 0x4fc`, its datum at
/// `+0x508`): the last tag of retail's camera settings chain
/// (0x8216ae48). `None` when the map has no globals tag or it names none.
pub fn globals_camera<R: Read + Seek>(set: &mut MapSet<R>) -> Result<Option<h3_map::Tag>> {
    let Ok(matg) = set.main.singleton(FourCc::new("matg").unwrap()) else { return Ok(None) };
    let bytes = set.main.read_tag(matg)?;
    let Some(r) = bytes.get(0x4fc..0x50c) else { return Ok(None) };
    let datum = TagId(u32::from_be_bytes(r[0xc..0x10].try_into().unwrap()));
    if &r[0..4] != b"cfxs" || datum.is_none() {
        return Ok(None);
    }
    Ok(Some(set.main.read_typed(datum)?))
}

/// One texture array's slices of image `i` as RGBA8, checked to be
/// `slices` DXT5 slices of one size.
fn slices<R: Read + Seek>(
    set: &mut MapSet<R>,
    pages: &mut Pages,
    id: TagId,
    bm: &Bitmap,
    i: usize,
    slices: u32,
) -> Result<(u32, u32, Vec<Vec<u8>>)> {
    let img = &bm.images[i];
    if img.kind != Kind::Array || img.depth != slices || img.format != Format::Dxt5 {
        return Err(invalid(format!(
            "lighting image {i}: {:?} {:?} of depth {}, want a DXT5 array of {slices}",
            img.kind, img.format, img.depth
        )));
    }
    let zone = set.main.zone()?;
    let play = set.main.play()?;
    let levels = read_levels(set, &play, &zone, pages, bm, id, i)?;
    if levels.len() != slices as usize {
        return Err(invalid(format!(
            "lighting image {i}: {} slices read, want {slices}",
            levels.len()
        )));
    }
    let rgba = levels
        .iter()
        .map(|l| l.to_rgba8())
        .collect::<h3_map::Result<Vec<_>>>()?;
    Ok((img.width, img.height, rgba))
}

/// The pair sum's decode: `scale * a.w * b.w * (2 (a.rgb + b.rgb) - 2)`,
/// channels read as `byte / 255`.
pub fn decode_pair(a: [u8; 4], b: [u8; 4], scale: f32) -> [f32; 3] {
    let u = |v: u8| f32::from(v) / 255.0;
    let s = scale * u(a[3]) * u(b[3]);
    std::array::from_fn(|c| s * (2.0 * (u(a[c]) + u(b[c])) - 2.0))
}

/// Bytes of one vertex of a per-vertex SH stream
/// ([`geometry::DECL_PER_VERTEX_SH`]).
pub const PER_VERTEX_STRIDE: usize = 20;

/// `static_per_vertex`'s exponent scale: the vertex shader's `c255.z`.
/// A signed normalised byte times it is the byte over 4.
pub const EXPONENT_SCALE: f32 = 31.75;

/// A `BYTE4N` component: the signed byte over 127, `-128` clamped to -1.
fn snorm8(b: u8) -> f32 {
    (f32::from(b as i8) / 127.0).max(-1.0)
}

/// One `BYTE4N` word as `static_per_vertex` decodes it: red, green and
/// blue times `2^(31.75 * w)`. The word is big-endian; the fetch's `x` is
/// its low byte, so the bytes are `w`, blue, green, red.
pub fn decode_word(b: [u8; 4]) -> [f32; 3] {
    let scale = (EXPONENT_SCALE * snorm8(b[0])).exp2();
    [snorm8(b[3]) * scale, snorm8(b[2]) * scale, snorm8(b[1]) * scale]
}

/// One vertex of a per-vertex SH stream as a bundle texel: `sh[k]` the
/// red, green and blue of SH coefficient `k` (words 1 to 4), its `w` for
/// `k` < 3 the dominant light's red, green, blue (word 0). The vertex
/// shader's interpolators: `o5..o7` the red, green and blue coefficients,
/// `o8` the dominant light (docs/games/h3/lighting.md, "Per-vertex SH").
pub fn decode_vertex(v: &[u8; PER_VERTEX_STRIDE]) -> [[f32; 4]; 4] {
    let word = |i: usize| decode_word(v[4 * i..4 * i + 4].try_into().expect("4 bytes"));
    let d = word(0);
    std::array::from_fn(|k| {
        let c = word(k + 1);
        [c[0], c[1], c[2], if k < 3 { d[k] } else { 0.0 }]
    })
}

/// A per-vertex SH stream's bytes as a stream's texels, one a vertex.
pub fn decode_vertices(data: &[u8]) -> ShLevel {
    let mut level = ShLevel::default();
    for v in data.chunks_exact(PER_VERTEX_STRIDE) {
        let t = decode_vertex(v.try_into().expect("a stride"));
        for (k, layer) in level.sh.iter_mut().enumerate() {
            layer.push(t[k].map(f16_pack));
        }
    }
    level
}

/// A `lightmap_bsp_s` element's instances that Halo 3 lights per vertex,
/// in instance order (their bundle streams are numbered in this order),
/// and the instances with neither a page nor a per-vertex block.
pub fn instances(lit: &Struct) -> Result<(Vec<PerVertex>, Vec<u32>)> {
    let blocks = block(lit, "bsp_per_vertex_data")?;
    let (mut per_vertex, mut unlit) = (Vec::new(), Vec::new());
    for (i, e) in block(lit, "instances")?.iter().enumerate() {
        let p = int(e, "lightprobe_texture_array_index")?;
        let v = int(e, "pervertex_block_index")?;
        if p >= 0 {
            continue;
        } else if v >= 0 {
            let b = blocks.get(v as usize).ok_or_else(|| {
                invalid(format!(
                    "instance {i} names per-vertex block {v} of {}",
                    blocks.len()
                ))
            })?;
            per_vertex.push(PerVertex {
                owner: Owner::Instance,
                index: i as u32,
                block: v as u32,
                vertex_buffer: int(b, "light_probe_vertex_buffer_index")? as i32,
                buffer: None,
            });
        } else {
            unlit.push(i as u32);
        }
    }
    Ok((per_vertex, unlit))
}

/// The lighting geometry's buffer of `p`'s per-vertex light, checked to be
/// [`geometry::DECL_PER_VERTEX_SH`] at its stride.
pub fn per_vertex_buffer<'a>(buffers: &'a geometry::Buffers, p: &PerVertex) -> Result<&'a geometry::VertexBuffer> {
    let b = usize::try_from(p.vertex_buffer)
        .ok()
        .and_then(|i| buffers.vertex.get(i))
        .ok_or_else(|| {
            invalid(format!(
                "instance {} names per-vertex buffer {} of {}",
                p.index,
                p.vertex_buffer,
                buffers.vertex.len()
            ))
        })?;
    if b.declaration != geometry::DECL_PER_VERTEX_SH || usize::from(b.stride) != PER_VERTEX_STRIDE {
        return Err(Error::Unsupported(format!(
            "instance {}'s per-vertex buffer {}: declaration {}, stride {} (want {}, {PER_VERTEX_STRIDE})",
            p.index,
            p.vertex_buffer,
            b.declaration,
            b.stride,
            geometry::DECL_PER_VERTEX_SH
        )));
    }
    Ok(b)
}

/// The array bitmaps [`convert`] reads: each `lightmap_bsp_s`'s
/// `lightprobe_texture_reference` and
/// `dominant_light_intensity_texture_reference`, each once. Empty when the
/// scenario names no lighting tag.
pub fn array_bitmaps<R: Read + Seek>(set: &mut MapSet<R>) -> Result<Vec<TagId>> {
    let scnr_id = set.main.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scnr = set.main.read_typed(scnr_id)?;
    let Some(light_ref) = scnr.root.tag_ref("lightmaps").copied() else { return Ok(Vec::new()) };
    if light_ref.datum.is_none() {
        return Ok(Vec::new());
    }
    let light = set.main.read_typed(light_ref.datum)?;
    let mut out = Vec::new();
    for lit in block(&light.root, "lightmap_bsp_s")?.iter() {
        for name in ["lightprobe_texture_reference", "dominant_light_intensity_texture_reference"] {
            if let Some(r) = lit.tag_ref(name)
                && !r.datum.is_none()
                && !out.contains(&r.datum)
            {
                out.push(r.datum);
            }
        }
    }
    Ok(out)
}

/// The light of the plants BSP `bsp` draws among its own geometry, as page
/// `index`; `None` with none, or when the structure's plants do not read
/// (the structure step names why).
fn plants_page<R: Read + Seek>(set: &mut MapSet<R>, scnr: &Struct, bsp: usize, index: u32) -> Result<Option<ShPage>> {
    let id = block(scnr, "structure_bsps")?.get(bsp).and_then(|b| b.tag_ref("structure_bsp")).map(|r| r.datum);
    let Some(id) = id.filter(|id| !id.is_none()) else { return Ok(None) };
    let sbsp = set.main.read_typed(id)?;
    let Ok(field) = crate::plants::field::read(set, id, &sbsp.root) else { return Ok(None) };
    let (sun, _) = crate::plants::field::light(set, scnr, bsp)?;
    Ok(field.page(index, sun.as_ref()))
}

/// Converts BSP `bsp`'s lighting from `set`'s scenario into a bundle for
/// `map`.
pub fn convert<R: Read + Seek>(set: &mut MapSet<R>, bsp: usize, map: &str) -> Result<Lighting> {
    let scnr_id = set.main.singleton(FourCc::new("scnr").expect("fourcc"))?;
    let scnr = set.main.read_typed(scnr_id)?;
    let light_ref = *scnr
        .root
        .tag_ref("lightmaps")
        .ok_or_else(|| invalid("the scenario has no lightmaps"))?;
    let light = set.main.read_typed(light_ref.datum)?;
    let lit = block(&light.root, "lightmap_bsp_s")?
        .iter()
        .find(|l| l.int("bsp_reference_index") == Some(bsp as i64))
        .ok_or_else(|| invalid(format!("the lighting tag has no data for BSP {bsp}")))?;
    let scales = [
        float(lit, "lightmap_compress_scale_0")?,
        float(lit, "lightmap_compress_scale_1")?,
        float(lit, "lightmap_compress_scale_2")?,
        float(lit, "lightmap_compress_scale_3")?,
        float(lit, "lightmap_compress_scale_dominant")?,
    ];
    let tex = |name: &str| -> Result<TagId> {
        Ok(lit
            .tag_ref(name)
            .ok_or_else(|| invalid(format!("lightmap_bsp_s has no {name}")))?
            .datum)
    };
    let (sh_id, dom_id) = (
        tex("lightprobe_texture_reference")?,
        tex("dominant_light_intensity_texture_reference")?,
    );
    let sh_bm = Bitmap::read(&set.main.read_typed(sh_id)?)?;
    let dom_bm = Bitmap::read(&set.main.read_typed(dom_id)?)?;
    if sh_bm.images.len() != dom_bm.images.len() {
        return Err(invalid(format!(
            "{} SH images and {} dominant light images",
            sh_bm.images.len(),
            dom_bm.images.len()
        )));
    }

    let mut pages = Pages::default();
    let mut hash = Hasher::default();
    for s in scales {
        hash.update(&s.to_le_bytes());
    }
    let mut sh_pages = Vec::with_capacity(sh_bm.images.len());
    for i in 0..sh_bm.images.len() {
        let (w, h, sh) = slices(set, &mut pages, sh_id, &sh_bm, i, SH_SLICES)?;
        let (dw, dh, dom) = slices(set, &mut pages, dom_id, &dom_bm, i, DOMINANT_SLICES)?;
        if (w, h) != (dw, dh) {
            return Err(invalid(format!(
                "lighting image {i}: SH {w}x{h}, dominant light {dw}x{dh}"
            )));
        }
        for s in sh.iter().chain(&dom) {
            hash.update(s);
        }
        let n = (w * h) as usize;
        let px = |s: &Vec<u8>, t: usize| -> [u8; 4] { s[t * 4..t * 4 + 4].try_into().unwrap() };
        let mut level = ShLevel::default();
        for layer in &mut level.sh {
            layer.reserve_exact(n);
        }
        for t in 0..n {
            let d = decode_pair(px(&dom[0], t), px(&dom[1], t), scales[4]);
            for k in 0..4 {
                let l = decode_pair(px(&sh[2 * k], t), px(&sh[2 * k + 1], t), scales[k]);
                let w = if k < 3 { d[k] } else { 0.0 };
                level.sh[k].push([l[0], l[1], l[2], w].map(f16_pack));
            }
        }
        sh_pages.push(ShPage {
            index: i as u32,
            width: w,
            height: h,
            mips: vec![level],
        });
    }

    // The plants drawn as the structure's geometry take their light from
    // one page more, which no owner's chart names (docs/games/h3/plants.md).
    let lit_pages = sh_pages.len();
    if let Some(page) = plants_page(set, &scnr.root, bsp, lit_pages as u32)? {
        for texel in page.mips.iter().flat_map(|l| &l.sh[0]).flatten() {
            hash.update(&texel.to_le_bytes());
        }
        sh_pages.push(page);
    }

    // Charts: who reads which page; and who is lit per vertex.
    let pages_have = |p: i64| p >= 0 && (p as usize) < lit_pages;
    let mut charts = Vec::new();
    for (i, c) in block(lit, "clusters")?.iter().enumerate() {
        let p = int(c, "lightprobe_texture_array_index")?;
        if pages_have(p) {
            charts.push(Chart {
                owner: Owner::Cluster,
                index: i as u32,
                page: Some(p as u32),
                stream: None,
            });
        } else if p >= 0 {
            return Err(invalid(format!("cluster {i} names lighting page {p}")));
        }
    }
    let (mut per_vertex, unlit_instances) = instances(lit)?;
    for (i, e) in block(lit, "instances")?.iter().enumerate() {
        let p = int(e, "lightprobe_texture_array_index")?;
        if pages_have(p) {
            charts.push(Chart {
                owner: Owner::Instance,
                index: i as u32,
                page: Some(p as u32),
                stream: None,
            });
        } else if p >= 0 {
            return Err(invalid(format!("instance {i} names lighting page {p}")));
        }
    }
    let mut streams = Vec::with_capacity(per_vertex.len());
    if !per_vertex.is_empty() {
        let zone = set.main.zone()?;
        let play = set.main.play()?;
        let geo_index = resource_of(
            &zone,
            light_ref.datum,
            int(lit, "zone_asset_datum")? as u32,
            "lighting geometry",
        )?;
        let geo = set.read_resource(&zone, &play, geo_index)?;
        let buffers = geometry::read_buffers(&geo)?;
        for (k, p) in per_vertex.iter_mut().enumerate() {
            let b = per_vertex_buffer(&buffers, p)?;
            p.buffer = Some((b.declaration, b.stride, b.count));
            hash.update(&b.data);
            streams.push(Stream {
                index: k as u32,
                data: StreamData::Halo3(decode_vertices(&b.data)),
            });
            charts.push(Chart {
                owner: p.owner,
                index: p.index,
                page: None,
                stream: Some(k as u32),
            });
        }
    }

    let camera = scnr.root.tag_ref("camera_effects").map(|r| r.datum).filter(|d| !d.is_none());
    let globals = globals_camera(set)?;
    let exposure = match camera {
        Some(id) => exposure(&set.main.read_typed(id)?.root, globals.as_ref().map(|t| &t.root))?,
        None => None,
    };
    if let Some(e) = &exposure {
        let alt = e.alt.map_or([f32::NAN; 2], |a| [a.stops, a.blend]);
        let law = e.feedback.map_or([f32::NAN; 3], |f| [f.rate, f.window, f.blend]);
        for v in [f32::from(u8::from(e.auto)), e.exposure, e.minimum, e.maximum, e.auto_target, alt[0], alt[1], law[0], law[1], law[2]] {
            hash.update(&v.to_le_bytes());
        }
    }
    let exposure_weights = if exposure.is_some() { exposure_weights(set)? } else { None };
    if let Some(w) = &exposure_weights {
        hash.update(&w.width.to_le_bytes());
        hash.update(&w.height.to_le_bytes());
        hash.update(&w.texels);
    }

    let sky = sky_sun(set, &scnr.root, bsp)?;
    if let Ok(sun) = &sky {
        hash.update(&sun.sky.to_le_bytes());
        for v in sun.direction.iter().chain(&sun.colour) {
            hash.update(&v.to_le_bytes());
        }
    }

    let reflection_probes = reflections::read(set, &scnr.root, bsp)?;
    for probe in &reflection_probes {
        hash.update(&probe.cluster.to_le_bytes());
        hash.update(&probe.key.to_le_bytes());
        for v in probe.position {
            hash.update(&v.to_le_bytes());
        }
    }
    let structure_checksum = int(lit, "checksum_from_structure_bsp")? as u32;
    hash.update(&structure_checksum.to_le_bytes());
    let state_hash: Sha256 = hash.finish();
    let mut manifest = Manifest::new(
        map,
        set.main.header().checksum,
        structure_checksum,
        u16::try_from(bsp).map_err(|_| invalid(format!("BSP {bsp}")))?,
        state_hash,
        TIER,
        1,
        Vec::new(),
    );
    manifest.basis = Basis::Halo3;
    manifest.charts = charts;
    manifest.exposure = exposure;
    manifest.exposure_weights = exposure_weights;
    let no_sky_sun = sky.as_ref().err().cloned();
    manifest.sky_sun = sky.ok();
    manifest.reflection_probes = reflection_probes;
    Ok(Lighting {
        bundle: Bundle {
            manifest,
            pages: Vec::new(),
            sh_pages,
            streams,
        },
        scales,
        per_vertex,
        unlit_instances,
        no_sky_sun,
    })
}

#[cfg(test)]
#[path = "lighting_tests.rs"]
mod tests;
