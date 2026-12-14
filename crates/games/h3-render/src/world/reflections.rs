//! Bind the two nearest local structure probes at each opaque part.
//! One material can cover both interiors and exterior walls. Keep the
//! original draw order, owners and lightmap pages across probe changes.

use super::{Bundle, H3Look, HashMap, World};
use crate::objects::reflections::{self, Pair};
use level_packs::texture_pack::Pack;
use native_render::world::Batch;

pub(super) type Group = (u16, Option<[u64; 2]>);

/// Only charted, opaque two-lobe materials consume a live environment. A
/// converted map can name one even when it supplies no local probe pair.
pub(super) fn panel(shader: &super::Halo3Shader, lit: bool) -> bool {
    lit && (shader.page.is_some() || shader.per_vertex)
        && shader.blend_mode == h3_tags::shader::BlendMode::OPAQUE
        && shader.phong.is_some_and(|p| {
            p.coefficient > 0.0
                && p.environment > 0.0
                && p.dynamic.is_some_and(|t| t[..3].iter().any(|&x| x > 0.0))
        })
}

/// Keep each pair's uniform buffer so its mip limit, camera atmosphere
/// and animated colour writes reach both paths.
pub(crate) struct Panel {
    pub buffer: wgpu::Buffer,
    pub views: Vec<wgpu::TextureView>,
    pub clamped: wgpu::Sampler,
}

struct Cube {
    view: wgpu::TextureView,
    groups: [HashMap<Group, wgpu::BindGroup>; 2],
}

#[derive(Default)]
pub(super) struct Panels {
    materials: [std::collections::HashSet<u16>; 2],
    inputs: [HashMap<Group, Panel>; 2],
    cached: Vec<Cube>,
    pub active: bool,
}

impl Panels {
    pub fn insert(&mut self, index: usize, key: Group, panel: Panel) {
        self.materials[index].insert(key.0);
        self.inputs[index].insert(key, panel);
    }

    pub fn requested(&self, index: usize, material: u16) -> bool {
        self.materials[index].contains(&material)
    }

    pub fn bound(&self, index: usize, key: &Group) -> Option<&wgpu::BindGroup> {
        if !self.active {
            return None;
        }
        self.cached.first()?.groups[index].get(key)
    }

    pub fn rebind(&mut self, device: &wgpu::Device, layouts: &super::Layouts) {
        let probe = native_render::frame_graph::probe::current();
        self.active = probe.is_some();
        // Replays must never read the cube being written. Keep the cached
        // groups through those draws so the next main view can reuse them.
        let Some(view) = probe else { return };
        if let Some(i) = self.cached.iter().position(|c| c.view == view) {
            self.cached[..=i].rotate_right(1);
            return;
        }
        let groups = self.inputs.each_ref().map(|inputs| {
            inputs.iter().map(|(&key, p)| {
                let group = super::material_group(
                    device, layouts, &p.buffer, &p.views, &p.clamped, &view, &view,
                );
                (key, group)
            }).collect()
        });
        // One complete cube per split-screen player. A target replacement
        // evicts the least recently used view.
        self.cached.truncate(3);
        self.cached.insert(0, Cube { view, groups });
    }
}

/// Reflection bindings indexed by the world's opaque batches.
#[derive(Default)]
pub struct Reflections(Vec<Option<Pair>>);

impl Reflections {
    pub(super) fn pair(&self, index: usize) -> Option<Pair> {
        self.0.get(index).copied().flatten()
    }
}

/// Split consecutive runs before the renderer adds any extra shader levels.
/// The BSP's own probes apply under both original and replacement lighting.
pub fn split_reflections(
    world: &mut World,
    looks: &HashMap<u16, H3Look>,
    bundle: Option<&Bundle>,
    pack: Option<&Pack>,
) -> Reflections {
    let enabled = |m: u16| {
        looks
            .get(&m)
            .and_then(|l| l.shader.phong)
            .and_then(|p| p.dynamic)
            .is_some()
    };
    if !looks.keys().any(|&m| enabled(m)) {
        return Reflections::default();
    }
    let probes = reflections::install(bundle, pack);
    if probes.is_empty() {
        return Reflections::default();
    }
    let original = std::mem::take(&mut world.batches);
    let mut pairs: Vec<Option<Pair>> = Vec::with_capacity(original.len());
    for batch in original {
        let start = batch.first_draw as usize;
        let end = start + batch.draw_count as usize;
        let use_probes = enabled(batch.material);
        for i in start..end {
            let draw = &mut world.draws[i];
            let pair = if use_probes {
                let bounds = draw.bounds;
                let center = std::array::from_fn(|k| (bounds.min[k] + bounds.max[k]) * 0.5);
                reflections::at(&probes, center)
            } else {
                None
            };
            if i == start || pairs.last().copied().flatten().map(|p| p.keys) != pair.map(|p| p.keys)
            {
                world.batches.push(Batch {
                    first_draw: i as u32,
                    draw_count: 0,
                    ..batch
                });
                pairs.push(pair);
            }
            draw.batch = (world.batches.len() - 1) as u32;
            world.batches.last_mut().unwrap().draw_count += 1;
        }
    }
    Reflections(pairs)
}

pub(super) fn put(u: &mut [f32; super::BATCH_FLOATS], tint: [f32; 4], pair: Pair) {
    // Standard materials and terrain never share a shader variant.
    let k = super::ENV + 4;
    u[k..k + 4].copy_from_slice(&tint);
    u[k + 4..k + 6].copy_from_slice(&pair.curves.map(|c| c as u8 as f32));
    u[k + 6] = 1.0;
    u[k + 8..k + 11].copy_from_slice(&pair.origins[0]);
    u[k + 12..k + 15].copy_from_slice(&pair.origins[1]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use h3_tags::shader::{Halo3Shader, TwoLobePhong};
    use level_packs::lightmap_bundle::{Manifest, ReflectionProbe};
    use level_packs::texture_pack::{Curve, Format, Texture};
    use native_render::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};

    #[test]
    fn repeated_panels_split_only_where_the_local_pair_changes() {
        let mut manifest = Manifest::new(
            "level",
            0,
            0,
            0,
            content_hash::Sha256::of(b"panels"),
            "import",
            1,
            Vec::new(),
        );
        let mut pack = Pack {
            structure_checksum: 0,
            textures: vec![],
        };
        for key in 1..=3u64 {
            manifest.reflection_probes.push(ReflectionProbe {
                cluster: key as u32,
                position: [(key - 1) as f32 * 10.0, 0.0, 0.0],
                key,
            });
            pack.textures.push(Texture {
                key,
                width: 1,
                height: 6,
                format: Format::Rgba8,
                curve: Curve::Gamma2,
                levels: vec![vec![0; 24]],
            });
        }
        let bundle = Bundle {
            manifest,
            pages: vec![],
            sh_pages: vec![],
            streams: vec![],
        };
        let mut builder = WorldBuilder::new();
        for (i, x) in [1.0, 8.0, 19.0].into_iter().enumerate() {
            let section = SectionInput {
                positions: vec![[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]],
                uvs: vec![[0.5; 2]; 3],
                normals: vec![[0., 0., 1.]; 3],
                parts: vec![PartInput {
                    material: 40,
                    transparent: false,
                    triangles: vec![[0, 1, 2]],
                }],
                ..Default::default()
            };
            builder.add_section(
                Owner::Cluster(i as u32),
                &section,
                &Placement::IDENTITY,
                None,
            );
        }
        let mut world = builder.finish();
        let mut shader = Halo3Shader {
            page: Some(0),
            phong: Some(TwoLobePhong {
                coefficient: 1.,
                area: 0.,
                analytical: 1.,
                environment: 0.5,
                normal_tint: [1.; 3],
                normal_power: 10.,
                glancing_tint: [0.2; 3],
                glancing_power: 10.,
                fresnel_steepness: 5.,
                albedo_blend: 0.,
                anti_shadow: 0.15,
                dynamic: Some([1.; 4]),
            }),
            ..Default::default()
        };
        assert!(panel(&shader, true));
        assert!(!panel(&shader, false), "no uploaded chart");
        shader.page = None;
        assert!(!panel(&shader, true), "uncharted");
        shader.per_vertex = true;
        assert!(panel(&shader, true), "vertex atlas");
        assert!(!panel(&shader, false), "missing vertex atlas");
        shader.per_vertex = false;
        shader.page = Some(0);
        shader.phong.as_mut().unwrap().environment = 0.;
        assert!(!panel(&shader, true), "zero reflection weight");
        shader.phong.as_mut().unwrap().environment = 0.5;
        let looks = HashMap::from([(
            40,
            H3Look {
                tag: map::TagId(9101),
                shader,
            },
        )]);
        assert_eq!(world.batches.len(), 1);
        assert!(
            split_reflections(&mut world, &looks, Some(&bundle), None)
                .0
                .is_empty()
        );
        let groups = split_reflections(&mut world, &looks, Some(&bundle), Some(&pack));
        assert_eq!(world.batches.len(), 2);
        assert_eq!(
            world.draws.iter().map(|d| d.batch).collect::<Vec<_>>(),
            [0, 0, 1]
        );
        assert_eq!(groups.pair(0).unwrap().keys, [1, 2]);
        let p = groups.pair(1).unwrap();
        assert_eq!(p.keys, [2, 3]);
        let mut u = [0.; super::super::BATCH_FLOATS];
        put(&mut u, [1.; 4], p);
        let env = super::super::ENV;
        assert_eq!(u[env + 10], 1.);
        assert_eq!(u[env + 12], 10.);
        assert_eq!(u[env + 16], 20.);
    }
}
