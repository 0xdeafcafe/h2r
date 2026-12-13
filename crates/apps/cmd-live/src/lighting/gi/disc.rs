//! One BSP of the served map as the transport's inputs: the render
//! triangles with their cutouts, each material's bounce colour and glow,
//! the sources (sky lights, skies, baked placed spheres) and the
//! receivers on its existing charts.
use super::transport::{At, Receiver};
use super::{Cutout, Material, PointLight, Sources, SunLight, Tri, V3, unit};
use crate::lighting::solver::{self, ClusterLookup, GiGeometry};
use anyhow::{Context, Result};
use assets::ResourceFiles;
use map::{Map, TagId};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek};
use tags::structure::StructureRender;

/// A point's cluster is looked up this far off its surface.
const OFF_SURFACE: f32 = 0.01;

pub(in crate::lighting) use native_render::level_world::materials::ShaderParams;

/// The `shad` tag's parameter block, as the renderer reads it
/// (`native_render::level_world::materials`).
pub(in crate::lighting) fn shader_params<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> Result<Option<ShaderParams>> {
    native_render::level_world::materials::shader_params(map, shader).map_err(anyhow::Error::msg)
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
    pub sky_colours: Vec<V3>,
    pub sun_colours: Vec<V3>,
    pub receivers: Vec<Receiver>,
    pub lookup: ClusterLookup,
    pub warnings: Vec<String>,
    pub pages: usize,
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
                Some(c) => m.albedo = native_render::level_world::materials::held(c),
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
            let g = *glow_of.entry(shader).or_insert(next);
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
        sun_colours,
        sky_colours,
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

    // Only receiver positions and chart coordinates enter the solve.
    let read = solver::gi_inputs::gi_receivers(map, files, bsp, ltmp)?;
    warnings.extend(read.warnings);
    let mut receivers = Vec::new();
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
        sun_colours,
        sky_colours,
        receivers,
        lookup,
        warnings,
        pages: read.pages,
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
/// by. A cluster's sky is
/// numbered among the BSP's used skies in scenario order.
pub(in crate::lighting) struct SkySources {
    pub suns: Vec<SunLight>,
    pub sun_colours: Vec<V3>,
    pub sky_colours: Vec<V3>,
    pub cluster_sky: Vec<Option<u32>>,
    pub skies: u32,
}

pub(in crate::lighting) fn sky_sources(b: &solver::BspSkies, warnings: &mut Vec<String>) -> SkySources {
    let mut used: Vec<usize> = b.cluster_skies.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    let number = |sky: usize| used.binary_search(&sky).ok().map(|i| i as u32);
    let mut suns = Vec::new();
    let mut sun_colours = Vec::new();
    let sky_colours = used.iter().map(|&i| b.colours[i].map(|c| c.max(0.0))).collect();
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
        let Some(params) = &light.params else { continue };
        let colour = params.color.map(|c| (c * params.power).max(0.0));
        if !colour.iter().all(|c| c.is_finite()) {
            warnings.push(format!("{}: nonfinite sun colour", light.name));
            continue;
        }
        suns.push(SunLight {
            direction: solver::receiver_to_sky(light.yaw, light.pitch),
            sky,
        });
        sun_colours.push(colour);
    }
    SkySources {
        suns,
        sun_colours,
        sky_colours,
        cluster_sky: b.cluster_skies.iter().map(|s| s.and_then(number)).collect(),
        skies: used.len() as u32,
    }
}

/// A bitmap's mean colour (`native_render::level_world::materials::mean`).
fn mean<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut ResourceFiles,
    bitmap: TagId,
    cache: &mut HashMap<TagId, Option<V3>>,
) -> Result<Option<V3>> {
    native_render::level_world::materials::mean(map, files, bitmap, cache).map_err(anyhow::Error::msg)
}
