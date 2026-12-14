//! Compact patches with an explicit lightmap emission strength in the BSP.
//! Use the same material colours as probe tracing and the same ranking,
//! reach and fade as glowing objects. Large surfaces stay in the probe bake.

use frame_scene::NodeMatrix;
use map::TagId;
use native_render::gpu::Image;
use native_render::level_world::materials;
use native_render::world::{Owner, World};
use render_bridge::native_lights::glow::{self, Glow, GlowTriangle, ModelGlow, RegionGlow};

#[derive(Default)]
pub(crate) struct Patches {
    bsp: u32,
    groups: Vec<Group>,
}

struct Group {
    cluster: u16,
    first: u16,
    shader: u32,
    glow: ModelGlow,
}

impl Patches {
    pub(super) fn gather(&self, visible: &[u16], scale: f32, out: &mut Vec<Glow>) {
        if scale <= 0.0 {
            return;
        }
        for group in &self.groups {
            if !visible.contains(&group.cluster) {
                continue;
            }
            let lights = glow::glows_of(u32::MAX, self.bsp, group.shader, &[NodeMatrix::IDENTITY], &group.glow, scale);
            out.extend(lights.into_iter().map(|mut g| {
                g.region += group.first;
                g
            }));
        }
    }
}

pub(crate) fn patches<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    files: &mut assets::ResourceFiles,
    bsp: TagId,
    world: &World,
    shaders: &[TagId],
) -> Patches {
    // A material may shine without supplying light to a bake. Respect
    // that distinction, including on modded levels.
    let mut masks = std::collections::HashMap::new();
    let sources: Vec<_> = shaders
        .iter()
        .map(|&id| {
            let params = materials::shader_params(map, id).ok()??;
            if params.power <= 0.0 || !params.glows() {
                return None;
            }
            let mask = match params.self_illum_map {
                Some(key) => Some(
                    masks
                        .entry(key)
                        .or_insert_with(|| native_render::load::decode_first(map, files, key))
                        .clone()?,
                ),
                None => None,
            };
            let emission = params.colour.map(|c| c.max(0.0) * params.power);
            Some(Source {
                shader: id.0,
                emission: if mask.is_some() { masked_emission(emission) } else { emission },
                mask,
            })
        })
        .collect();
    collect(bsp.0, world, &sources)
}

/// Compensate for the sphere's falloff. Give dim masked tips up to
/// another stop before ranking, stopping at half intensity (full colour
/// at the default 2x glow scale). Brighter fixtures keep their reach.
fn masked_emission(raw: [f32; 3]) -> [f32; 3] {
    let peak = raw.into_iter().fold(0.0, f32::max);
    let gain = (0.5 / peak.max(0.0625)).clamp(4.0, 8.0);
    raw.map(|c| c * gain)
}

struct Source {
    shader: u32,
    emission: [f32; 3],
    mask: Option<Image>,
}

/// The final mip can be nearly black when only the tip of a mesh
/// shines. Test the triangle centroid at the base level before joining,
/// so the unlit stem cannot connect separate patches or shift a light.
fn lit(mask: &Image, uv: [[f32; 2]; 3]) -> bool {
    let texel = |i: usize, size: u32| {
        let v = (uv[0][i] + uv[1][i] + uv[2][i]) / 3.0;
        ((v.rem_euclid(1.0) * size as f32) as usize).min(size as usize - 1)
    };
    let start = 4 * (texel(1, mask.height) * mask.width as usize + texel(0, mask.width));
    mask.rgba[start..start + 3].iter().any(|&c| c >= 51)
}

fn collect(bsp: u32, world: &World, sources: &[Option<Source>]) -> Patches {
    let mut groups = Vec::new();
    let mut first = 0u16;
    let opaque = world
        .draws
        .iter()
        .map(|p| (p.owner, p.material, p.first_index, p.index_count));
    let transparent = world
        .transparents
        .iter()
        .map(|p| (p.owner, p.material, p.first_index, p.index_count));
    for (owner, material, start, count) in opaque.chain(transparent) {
        let Owner::Cluster(cluster) = owner else { continue };
        let Ok(cluster) = u16::try_from(cluster) else { continue };
        let Some(Some(source)) = sources.get(usize::from(material)) else {
            continue;
        };
        let (shader, emission) = (source.shader, source.emission);
        let Some(indices) = world.indices.get(start as usize..start as usize + count as usize) else {
            continue;
        };
        let triangles: Vec<_> = indices
            .chunks_exact(3)
            .filter_map(|t| {
                let vertex = |k: usize| world.vertices.get(t[k] as usize);
                let vertices = [vertex(0)?, vertex(1)?, vertex(2)?];
                if source.mask.as_ref().is_some_and(|mask| !lit(mask, vertices.map(|v| v.uv))) {
                    return None;
                }
                Some(GlowTriangle {
                    shader,
                    node: 0,
                    corners: vertices.map(|v| v.position),
                })
            })
            .collect();
        let regions: Vec<_> = glow::regions(&triangles, &[NodeMatrix::IDENTITY])
            .into_iter()
            .filter(|r| r.radius <= 1.0 && r.area >= glow::MIN_AREA)
            .map(|region| RegionGlow { region, emission })
            .collect();
        if regions.is_empty() {
            continue;
        }
        let Some(next) = first.checked_add(regions.len() as u16) else {
            break;
        };
        groups.push(Group {
            cluster,
            first,
            shader,
            glow: ModelGlow { regions },
        });
        first = next;
    }
    Patches { bsp, groups }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::world::{Aabb, TransparentDraw, WorldVertex};

    #[test]
    fn only_a_compact_emitter_in_a_reached_cluster_makes_a_light() {
        let mut world = World::default();
        for x in [0.0, 3.0, 6.0] {
            let size = if x == 6.0 { 4.0 } else { 0.5 };
            let first_index = world.indices.len() as u32;
            for position in [[x, 0., 2.], [x + size, 0., 2.], [x, size, 2.]] {
                world.indices.push(world.vertices.len() as u32);
                world.vertices.push(WorldVertex {
                    position,
                    ..Default::default()
                });
            }
            world.transparents.push(TransparentDraw {
                owner: Owner::Cluster(7),
                part: first_index as u8,
                material: u16::from(x == 3.0),
                lightmap: None,
                first_index,
                index_count: 3,
                bounds: Aabb::EMPTY,
                inputs: 1,
            });
        }
        let p = collect(
            23,
            &world,
            &[
                Some(Source {
                    shader: 78,
                    emission: [0.1, 0.5, 0.2],
                    mask: None,
                }),
                None,
            ],
        );
        let mut lights = Vec::new();
        p.gather(&[3], 2.0, &mut lights);
        p.gather(&[7], 0.0, &mut lights);
        assert!(lights.is_empty());
        p.gather(&[7], 2.0, &mut lights);
        assert_eq!(lights.len(), 1);
        assert_eq!(lights[0].origin, [1.0 / 6.0, 1.0 / 6.0, 2.0]);
        assert_eq!(lights[0].colour, [0.2, 1.0, 0.4]);
        assert_eq!((lights[0].definition, lights[0].model), (23, 78));
    }

    #[test]
    fn dim_masked_tips_compete_for_light_slots_without_boosting_bright_fixtures() {
        let dim = masked_emission([0.052, 0.07, 0.038]);
        assert_eq!(dim[1], 0.5);
        assert!((dim[0] / dim[1] - 0.052 / 0.07).abs() < 1e-6);
        assert_eq!(masked_emission([0.25, 0.5, 0.0]), [1.0, 2.0, 0.0]);
        assert_eq!(masked_emission([0.01; 3]), [0.08; 3]);
        assert_eq!(masked_emission([0.0; 3]), [0.0; 3]);
    }

    #[test]
    fn a_dark_stem_does_not_join_emitting_tips_even_when_the_mask_wraps() {
        let mask = Image::level(2, 1, vec![0, 0, 0, 255, 130, 220, 70, 255]).unwrap();
        assert!(!lit(&mask, [[0.25, 0.0]; 3]));
        assert!(lit(&mask, [[-0.25, 0.0]; 3]));
        assert!(lit(&mask, [[1.75, 0.0]; 3]));
        assert!(!lit(&mask, [[0.0, 0.0], [0.0, 0.0], [0.8, 0.0]]));
    }
}
