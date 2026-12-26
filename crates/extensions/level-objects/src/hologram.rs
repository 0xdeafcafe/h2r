//! What a model's mounted hologram override draws of it: the passes of
//! each section's parts in the hologram layer.

use super::*;
use frame_scene::NodeMatrix;
use native_render::object_program_gpu::HOLOGRAM_LAYER;

pub struct Pass {
    pub part: u8,
    pub index: u8,
    pub implementation: usize,
    pub strip: bool,
}

/// Per-model description of the mounted hologram override. Passes must
/// cover every drawn part of a section before that section can project.
pub struct Geometry {
    pub shaders: std::collections::BTreeMap<(u8, u32), HashMap<u16, Vec<Pass>>>,
    pub regions: Vec<tags::model::Region>,
    pub inverse_binds: Vec<NodeMatrix>,
}

impl Geometry {
    pub fn complete_shader(&self, indices: &[u16]) -> Option<((u8, u32), &HashMap<u16, Vec<Pass>>)> {
        self.shaders
            .iter()
            .find(|(_, sections)| indices.iter().all(|s| sections.contains_key(s)))
            .map(|(&material, sections)| (material, sections))
    }

    pub fn from_model(geo: &RenderModelGeometry, lit: &LitModelInput) -> Self {
        let mut shaders = std::collections::BTreeMap::<_, HashMap<u16, Vec<Pass>>>::new();
        for part in lit.layers.iter().filter(|p| p.layer == HOLOGRAM_LAYER) {
            let Some(section) = geo.sections.get(usize::from(part.section)) else {
                continue;
            };
            let Some(mesh) = section.geometry.parts.get(usize::from(part.part)) else {
                continue;
            };
            let Some(passes) = part
                .passes
                .iter()
                .enumerate()
                .map(|(index, pass)| {
                    // Dynamic-object implementation, or the pass's sole implementation.
                    let implementation = if pass.count == 1 { 0 } else { 2 };
                    let implementation = pass
                        .implementations
                        .get(implementation)
                        .filter(|i| i.is_some())
                        .map(|_| implementation)
                        .or_else(|| pass.implementations.iter().position(Option::is_some))?;
                    Some(Pass {
                        part: part.part,
                        index: u8::try_from(index).ok()?,
                        implementation,
                        strip: !mesh.is_triangle_list(),
                    })
                })
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let parts = shaders
                .entry((part.level, part.shader_tag))
                .or_default()
                .entry(part.section)
                .or_default();
            // A part's own layer and the compiled override can name the same shader.
            if !parts.iter().any(|p| p.part == part.part) {
                parts.extend(passes);
            }
        }
        for sections in shaders.values_mut() {
            sections.retain(|&index, passes| {
                geo.sections[usize::from(index)]
                    .geometry
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.is_drawn())
                    .all(|(i, _)| passes.iter().any(|p| usize::from(p.part) == i))
            });
        }
        shaders.retain(|_, sections| !sections.is_empty());
        if shaders.is_empty() {
            return Self {
                shaders,
                regions: Vec::new(),
                inverse_binds: Vec::new(),
            };
        }
        let inverse_binds = geo
            .nodes
            .iter()
            .map(|n| native_render::model_load::inverse_bind(&n.wire.unknown_028))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        Self {
            shaders,
            regions: geo.regions.clone(),
            inverse_binds,
        }
    }

    /// A preview has no simulation RNG. When a region allows a choice,
    /// take its highest-weight authored permutation.
    pub fn variant(&self, variant: &[tags::object::RegionChoice]) -> Vec<u16> {
        let mut sections = Vec::new();
        for region in &self.regions {
            let permutation = variant
                .iter()
                .find(|v| v.region.is_some() && v.region == region.name)
                .and_then(|v| {
                    v.permutations
                        .iter()
                        .max_by(|a, b| a.probability.total_cmp(&b.probability))
                })
                .and_then(|p| region.permutations.iter().find(|r| r.name == p.name))
                .or_else(|| region.permutations.first());
            if let Some(section) = permutation
                .and_then(|p| p.best_section())
                .and_then(|i| u16::try_from(i).ok())
                && !sections.contains(&section)
            {
                sections.push(section);
            }
        }
        sections
    }
}
