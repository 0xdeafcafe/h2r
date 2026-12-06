//! A Halo 3 BSP's static lighting as a [`Basis::Halo3`] lightmap bundle
//! (docs/tools/h3/lighting.md).
//!
//! | Halo 3 | Bundle |
//! |---|---|
//! | `lightprobe_texture_reference` image `i` (8 DXT5 slices) and `dominant_light_intensity_texture_reference` image `i` (2) | page `i`: `sh0..sh3` decoded, the dominant light in `w` |
//! | `lightmap_compress_scale_0..3`, `_dominant` | multiplied in: the bundle holds the SH itself |
//! | a cluster or instance's `lightprobe_texture_array_index` | a [`Chart`] naming that page |
//! | an instance's `pervertex_block_index` and its buffer in the lighting geometry | a vertex stream ([`decode_vertex`]) and a [`Chart`] naming it; streams numbered in instance order ([`instances`]) |
//! | the scenario's `camera_effects` (`cfxs`): its exposure fields | the manifest's [`Exposure`] ([`exposure`]) |
//!
//! Each coefficient is the sum of a slice pair, the pair's alphas a scale:
//! `L_k = scale_k * a.w * b.w * (2 (a.rgb + b.rgb) - 2)` for slices
//! `a = 2k`, `b = 2k + 1`, and the dominant light the same over the two
//! dominant slices.

use std::io::{Read, Seek};

use content::lightmap_bundle::{Basis, Bundle, Chart, Exposure, Manifest, Owner, ShLevel, ShPage, Stream, StreamData, f16_pack};
use content::{Hasher, Sha256};
use h3map::bitmap::{Bitmap, Format, Kind, Pages, read_levels};
use h3map::resource::MapSet;
use h3map::tag::Struct;
use h3map::{FourCc, TagId};

use crate::geometry;
use crate::structure::{block, int, resource_of};
use crate::{Error, Result, invalid};

/// The bundle's tier for an import.
pub const TIER: &str = "import";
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
}

fn float(s: &Struct, name: &str) -> Result<f32> {
    s.float(name)
        .ok_or_else(|| invalid(format!("{} has no {name}", s.def.name)))
}

/// The exposure fields of a `cfxs` (`camera_fx_settings`) tag, as
/// default.xex applies them (0x8216ae48): bit 0 of `exposure_flags`
/// passes the settings on to the next tag of the chain, bit 2 turns the
/// luminance feedback on. `None` for settings that pass on: the next tag
/// of retail's chain is the globals', which is not read.
pub fn exposure(cfxs: &Struct) -> Result<Option<Exposure>> {
    let flags = cfxs
        .flag_names("exposure_flags")
        .ok_or_else(|| invalid(format!("{} has no exposure_flags", cfxs.def.name)))?;
    if flags.contains(&"inherit") {
        return Ok(None);
    }
    Ok(Some(Exposure {
        auto: flags.contains(&"auto_exposure"),
        exposure: float(cfxs, "exposure")?,
        minimum: float(cfxs, "exposure_minimum")?,
        maximum: float(cfxs, "exposure_maximum")?,
        auto_target: float(cfxs, "auto_exposure_target")?,
    }))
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
        .collect::<h3map::Result<Vec<_>>>()?;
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
/// `o8` the dominant light (docs/tools/h3/lighting.md, "Per-vertex SH").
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

    // Charts: who reads which page; and who is lit per vertex.
    let pages_have = |p: i64| p >= 0 && (p as usize) < sh_pages.len();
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
    let exposure = match camera {
        Some(id) => exposure(&set.main.read_typed(id)?.root)?,
        None => None,
    };
    if let Some(e) = &exposure {
        for v in [f32::from(u8::from(e.auto)), e.exposure, e.minimum, e.maximum, e.auto_target] {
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
    })
}

#[cfg(test)]
#[path = "lighting_tests.rs"]
mod tests;
