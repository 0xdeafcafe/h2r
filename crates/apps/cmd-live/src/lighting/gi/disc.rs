//! One BSP of the owner's disc as the transport's inputs: the render
//! triangles with their cutouts, each material's bounce colour and glow,
//! the sources (sky lights, skies, baked placed spheres) and the
//! receivers with their retail values.
use super::transport::{At, Receiver};
use super::{Cutout, Material, PointLight, Sources, SunLight, Tri, V3, luminance, scale, unit};
use crate::lighting::solver::{self, ClusterLookup, GiGeometry};
use anyhow::{Context, Result};
use assets::ResourceFiles;
use map::{FourCC, Map, TagId};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek};
use tags::{DecodedTag, TagData, geometry::TagView, structure::StructureRender};

/// The bounce colour's luminance is held in this range (live-gi.md,
/// "Albedo and normals").
const ALBEDO_LUMINANCE: (f32, f32) = (0.05, 0.85);
/// A point's cluster is looked up this far off its surface.
const OFF_SURFACE: f32 = 0.01;

/// The words of a `shad`'s parameter block (`+0x0c`, element 0) live GI
/// reads (docs/formats/tags, `defs/shad.txt`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::lighting) struct ShaderParams {
    pub base_map: Option<TagId>,
    pub self_illum_map: Option<TagId>,
    pub colour: V3,
    /// `lightmap_emission`, "lightmap emission strength".
    pub power: f32,
}

impl ShaderParams {
    /// A glowing material: a self-illumination map and a colour.
    pub fn glows(&self) -> bool {
        self.self_illum_map.is_some() && self.colour.iter().any(|&c| c > 0.0)
    }

    pub fn decode(element: &[u8]) -> Option<Self> {
        let word = |at: usize| {
            element
                .get(at..at + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        };
        let id = |at: usize| word(at).map(TagId).filter(|&t| t != TagId::NULL);
        let f = |at: usize| {
            word(at)
                .map(f32::from_bits)
                .filter(|x| x.is_finite())
                .unwrap_or(0.0)
        };
        (element.len() >= 0x20).then(|| Self {
            base_map: id(0x4),
            self_illum_map: id(0xc),
            colour: [f(0x10), f(0x14), f(0x18)],
            power: f(0x1c),
        })
    }
}

pub(in crate::lighting) fn shader_params<R: Read + Seek>(
    map: &mut Map<R>,
    shader: TagId,
) -> Result<Option<ShaderParams>> {
    if shader == TagId::NULL {
        return Ok(None);
    }
    let tag = map.tag(shader)?.clone();
    if tag.group != FourCC(*b"shad") {
        return Ok(None);
    }
    let Some(location) = tag.location else {
        return Ok(None);
    };
    let bytes = map.read_tag_bytes(shader)?;
    let view = TagView::new(&bytes, location.address);
    let head = view.at(0, 0x54)?;
    if let Ok(elements) = view.block(head, 0x0c, 0x50) {
        return Ok(elements.first().and_then(|e| ShaderParams::decode(e)));
    }
    // The block may sit outside the shader's own payload (data the map
    // shares between tags): read its first element from the map's
    // metadata at its address.
    let count = u32::from_le_bytes(head[0x0c..0x10].try_into().expect("four bytes"));
    let address = u32::from_le_bytes(head[0x10..0x14].try_into().expect("four bytes"));
    if count == 0 {
        return Ok(None);
    }
    let offset = map.file_offset(address, 0x50)?;
    let element = map.read_file_range(offset, 0x50)?;
    Ok(ShaderParams::decode(&element))
}

/// The level as the transport reads it.
pub(super) struct Level {
    pub tris: Vec<Tri>,
    /// The world's water triangles, which the trace passes
    /// (`GiGeometry::water`), each with its cluster.
    pub water: Vec<Tri>,
    pub materials: Vec<Material>,
    pub geometry: GiGeometry,
    pub sources: Sources,
    /// Each of `sources.suns`' scenario sky index and index within that
    /// sky: the receivers' suns are matched to the fit's by these.
    pub sun_ids: Vec<(usize, usize)>,
    pub receivers: Vec<Receiver>,
    pub targets: Vec<Option<V3>>,
    /// Per receiver: its retail value is unreliable (`GiReceiver::noisy`);
    /// the fit and its error leave it out.
    pub flagged: Vec<bool>,
    pub lookup: ClusterLookup,
    pub warnings: Vec<String>,
    /// Glow groups' shader names, light definitions' names.
    pub glow_names: Vec<String>,
    pub light_names: Vec<String>,
    pub pages: usize,
    /// The page level of the texel receivers (`GiReceivers::level`).
    pub receiver_level: u32,
}

impl Cutout for GiGeometry {
    fn covers(&self, material: u32, uv: [f32; 2]) -> bool {
        GiGeometry::covers(self, material as usize, uv)
    }
    fn uniform(&self, material: u32) -> Option<bool> {
        GiGeometry::uniform(self, material as usize)
    }
    fn sampled(&self, material: u32) -> Option<light_bake::mask::Coverage> {
        Some(GiGeometry::sampled(self, material as usize))
    }
}

pub(super) fn load(
    map: &mut crate::lighting::Cache,
    files: &mut ResourceFiles,
    bsp_index: usize,
    bsp: &StructureRender,
    ltmp: TagId,
    palette: Option<&[u32; 256]>,
) -> Result<Level> {
    let lookup = ClusterLookup::read(map, bsp.tag)?;
    let geometry = solver::gi_geometry(map, files, bsp, palette)?;
    let mut warnings = geometry.warnings.clone();
    let cluster_at = |p: V3, n: V3| {
        lookup
            .cluster(std::array::from_fn(|k| p[k] + n[k] * OFF_SURFACE))
            .or_else(|| lookup.cluster(std::array::from_fn(|k| p[k] - n[k] * OFF_SURFACE)))
    };

    // Materials: one per material index of the geometry.
    let mut means: HashMap<TagId, Option<V3>> = HashMap::new();
    let mut glow_of: BTreeMap<TagId, u32> = BTreeMap::new();
    let mut glow_names = Vec::new();
    let mut materials = Vec::new();
    for &shader in &geometry.shaders {
        let name = map
            .tag(shader)
            .ok()
            .and_then(|t| t.name.clone())
            .unwrap_or_else(|| format!("{:#010x}", shader.0));
        let params = shader_params(map, shader).with_context(|| format!("shader {name}"))?;
        let mut m = Material {
            albedo: [0.5; 3],
            emission: [0.0; 3],
            glow: None,
        };
        match params.and_then(|p| p.base_map) {
            Some(base) => match mean(map, files, base, &mut means)? {
                Some(c) => m.albedo = held(c),
                None => warnings.push(format!(
                    "{name}: base map has no readable 2D level; bounce colour is grey"
                )),
            },
            None => warnings.push(format!("{name}: no base map; bounce colour is grey")),
        }
        if let Some(p) = params.filter(ShaderParams::glows) {
            let map_mean = match p.self_illum_map {
                Some(id) => mean(map, files, id, &mut means)?.unwrap_or([1.0; 3]),
                None => [1.0; 3],
            };
            let power = if p.power > 0.0 { p.power } else { 1.0 };
            m.emission = std::array::from_fn(|k| p.colour[k] * map_mean[k] * power);
            let next = glow_of.len() as u32;
            let g = *glow_of.entry(shader).or_insert_with(|| {
                glow_names.push(name.clone());
                next
            });
            m.glow = Some(g);
        }
        materials.push(m);
    }

    // Triangles: a placement's cluster is the one around it.
    let mut tris = Vec::with_capacity(geometry.tris.len());
    let mut unplaced = 0;
    for t in &geometry.tris {
        let tri = Tri {
            p: t.positions,
            uv: t.uv,
            material: t.material as u32,
            cluster: 0,
        };
        let cluster = match t.cluster {
            Some(c) => Some(c),
            None => tri.normal().and_then(|n| {
                let c: V3 = std::array::from_fn(|k| {
                    (t.positions[0][k] + t.positions[1][k] + t.positions[2][k]) / 3.0
                });
                cluster_at(c, n)
            }),
        };
        match cluster {
            Some(c) => tris.push(Tri {
                cluster: c as u32,
                ..tri
            }),
            None => unplaced += 1,
        }
    }
    if unplaced > 0 {
        warnings.push(format!(
            "{unplaced} placement triangles lie in no cluster; left out of the transport"
        ));
    }
    // Water: senders of the live light, not part of the trace.
    let water: Vec<Tri> = geometry
        .water
        .iter()
        .filter_map(|t| {
            let tri = Tri {
                p: t.positions,
                uv: t.uv,
                material: t.material as u32,
                cluster: 0,
            };
            let cluster = t.cluster.or_else(|| {
                let n = tri.normal()?;
                let c: V3 = std::array::from_fn(|k| {
                    (t.positions[0][k] + t.positions[1][k] + t.positions[2][k]) / 3.0
                });
                cluster_at(c, n)
            })?;
            Some(Tri {
                cluster: cluster as u32,
                ..tri
            })
        })
        .collect();

    // Sources: the clusters' skies, their lights, the baked spheres.
    let bsp_skies = solver::bsp_sky_lights(map, bsp, bsp_index)
        .with_context(|| format!("BSP {bsp_index} sky lights"))?;
    let SkySources {
        suns,
        sun_ids,
        cluster_sky,
        skies,
    } = sky_sources(&bsp_skies, &mut warnings);
    let Placed { lights, names: light_names, colours: light_colours } = placed_lights(map, files, bsp_index, &mut warnings)?;
    let sources = Sources {
        suns,
        cluster_sky,
        skies,
        lights,
        glows: glow_of.len() as u32,
        definitions: light_names.len() as u32,
        light_colours,
    };

    // Receivers and their retail values.
    let read = solver::gi_inputs::gi_receivers(map, files, bsp, ltmp)?;
    warnings.extend(read.warnings);
    let mut receivers = Vec::new();
    let mut targets = Vec::new();
    let mut flagged = Vec::new();
    let mut outside = 0;
    for r in read.receivers {
        // The shading normal comes from the vertex normals; the cluster
        // lookup and the rays' side use the winding normal.
        let (Some(normal), Some(geometric)) = (unit(r.normal), unit(r.geometric)) else {
            continue;
        };
        // Held within `receivers::SMOOTH_LEAN` of the facet, as the bake's
        // texels are: a normal smoothed across a fold lights a triangle
        // from where it cannot see.
        let normal = super::receivers::settle_normal(normal, geometric);
        let Some(cluster) = cluster_at(r.position, geometric) else {
            outside += 1;
            continue;
        };
        let at = match r.place {
            solver::gi_inputs::Place::Texel { page, x, y } => At::Texel { page, x, y },
            solver::gi_inputs::Place::Vertex { run, index } => At::Vertex { run, index },
        };
        receivers.push(Receiver {
            position: r.position,
            normal,
            geometric,
            cluster: cluster as u32,
            chart: r.chart,
            at,
        });
        targets.push(Some(r.retail));
        flagged.push(r.noisy);
    }
    if outside > 0 {
        warnings.push(format!("{outside} receivers lie in no cluster; left out"));
    }
    Ok(Level {
        tris,
        water,
        materials,
        geometry,
        sources,
        sun_ids,
        receivers,
        targets,
        flagged,
        lookup,
        warnings,
        glow_names,
        light_names,
        pages: read.pages,
        receiver_level: read.level,
    })
}

/// The bake's placed lights of one BSP: the lights, numbered by
/// definition, and each definition's name and colour
/// (`light_bake::Sources::light_colours`).
pub(in crate::lighting) struct Placed {
    pub lights: Vec<PointLight>,
    pub names: Vec<String>,
    pub colours: Vec<V3>,
}

/// The scenario's light fixtures baked into BSP `bsp_index` as the bake's
/// placed lights, numbered by definition, with each definition's name and
/// its `ligh` tag's colour; what is refused or noted goes to `warnings`. A
/// served map of any game's level holds them the same way.
pub(in crate::lighting) fn placed_lights(
    map: &mut crate::lighting::Cache,
    files: &mut ResourceFiles,
    bsp_index: usize,
    warnings: &mut Vec<String>,
) -> Result<Placed> {
    let (_, lamps, refused, notes) = solver::lamp::baked(map, files, bsp_index)?;
    warnings.extend(notes.into_iter().map(|n| format!("gel: {n}")));
    warnings.extend(refused.into_iter().map(|r| format!("not a bake source: {r}")));
    let mut definition_of: BTreeMap<u32, u32> = BTreeMap::new();
    let mut light_names = Vec::new();
    let mut colours = Vec::new();
    let lights = lamps
        .iter()
        .map(|l| {
            let next = definition_of.len() as u32;
            let definition = *definition_of.entry(l.definition.0).or_insert_with(|| {
                light_names.push(l.name.clone());
                colours.push(l.colour);
                next
            });
            PointLight {
                position: l.position,
                radius: l.radius,
                definition,
                cone: l.cone.clone(),
            }
        })
        .collect();
    Ok(Placed { lights, names: light_names, colours })
}

/// The transport's skies and suns: the lighting selector's
/// (`solver::bsp_sky_lights`, 0x00130f60), the one the receivers light
/// by, so the fit has every sun a receiver can pick. A cluster's sky is
/// numbered among the BSP's used skies in scenario order.
pub(in crate::lighting) struct SkySources {
    pub suns: Vec<SunLight>,
    /// Each sun's scenario sky index and index within that sky.
    pub sun_ids: Vec<(usize, usize)>,
    pub cluster_sky: Vec<Option<u32>>,
    pub skies: u32,
}

pub(in crate::lighting) fn sky_sources(b: &solver::BspSkies, warnings: &mut Vec<String>) -> SkySources {
    let mut used: Vec<usize> = b.cluster_skies.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    let number = |sky: usize| used.binary_search(&sky).ok().map(|i| i as u32);
    let mut suns = Vec::new();
    let mut sun_ids = Vec::new();
    for light in &b.lights {
        let Some(sky) = number(light.sky_index) else {
            continue;
        };
        if !(light.yaw.is_finite() && light.pitch.is_finite()) {
            warnings.push(format!(
                "{} sky {} light {}: nonfinite angles; not a sun",
                light.name, light.sky_index, light.within
            ));
            continue;
        }
        suns.push(SunLight {
            direction: solver::receiver_to_sky(light.yaw, light.pitch),
            sky,
        });
        sun_ids.push((light.sky_index, light.within));
    }
    SkySources {
        suns,
        sun_ids,
        cluster_sky: b.cluster_skies.iter().map(|s| s.and_then(number)).collect(),
        skies: used.len() as u32,
    }
}

/// Scales a colour so its luminance is inside [`ALBEDO_LUMINANCE`].
fn held(c: V3) -> V3 {
    let l = luminance(c);
    if l <= 0.0 {
        return [ALBEDO_LUMINANCE.0; 3];
    }
    let target = l.clamp(ALBEDO_LUMINANCE.0, ALBEDO_LUMINANCE.1);
    scale(c, target / l)
}

/// A bitmap's mean colour, from its smallest 2D level; `None` for a
/// palette format or a bitmap with no 2D image.
fn mean<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bitmap: TagId,
    cache: &mut HashMap<TagId, Option<V3>>,
) -> Result<Option<V3>> {
    if let Some(&c) = cache.get(&bitmap) {
        return Ok(c);
    }
    let TagData::Bitmap(b) = DecodedTag::read(map, bitmap)?.data else {
        cache.insert(bitmap, None);
        return Ok(None);
    };
    let value = match b.images.first() {
        Some(frame)
            if frame.kind == tags::TextureKind::D2
                && !matches!(
                    frame.format,
                    tags::PixelFormat::P8 | tags::PixelFormat::P8Bump
                ) =>
        {
            let decoded = assets::decode_image(frame, files)?;
            decoded
                .levels
                .iter()
                .filter(|l| l.face == 0 && l.depth == 1 && !l.rgba.is_empty())
                .max_by_key(|l| l.level)
                .map(|l| {
                    let n = (l.rgba.len() / 4).max(1) as f64;
                    let mut sum = [0.0f64; 3];
                    for px in l.rgba.chunks_exact(4) {
                        for k in 0..3 {
                            sum[k] += f64::from(px[k]);
                        }
                    }
                    sum.map(|s| (s / n / 255.0) as f32)
                })
        }
        _ => None,
    };
    cache.insert(bitmap, value);
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_parameters_decode_the_glow_and_its_maps() {
        let mut e = vec![0u8; 0x50];
        e[0x4..0x8].copy_from_slice(&7u32.to_le_bytes());
        e[0xc..0x10].copy_from_slice(&u32::MAX.to_le_bytes());
        e[0x10..0x14].copy_from_slice(&1.0f32.to_le_bytes());
        let p = ShaderParams::decode(&e).unwrap();
        assert_eq!((p.base_map, p.self_illum_map), (Some(TagId(7)), None));
        assert!(!p.glows(), "a colour with no map does not glow");
        e[0xc..0x10].copy_from_slice(&9u32.to_le_bytes());
        e[0x1c..0x20].copy_from_slice(&2.5f32.to_le_bytes());
        let p = ShaderParams::decode(&e).unwrap();
        assert!(p.glows() && p.power == 2.5);
        assert!(ShaderParams::decode(&e[..0x10]).is_none());
    }

    #[test]
    fn bounce_colours_are_held_in_range() {
        assert!((luminance(held([1.0; 3])) - 0.85).abs() < 1e-5);
        assert!((luminance(held([0.01, 0.0, 0.0])) - 0.05).abs() < 1e-5);
        assert_eq!(held([0.5; 3]), [0.5; 3]);
        assert_eq!(held([0.0; 3]), [0.05; 3]);
    }
}
