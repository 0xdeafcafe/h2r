//! Resident geometry for the sorted transparent stage.

pub use frame_scene::transparent::{SortedGeometryPart, Source};

/// The layer-15 passes in the order the resident world set draws them.
#[cfg(feature = "gpu")]
pub fn world_implementations(
    material: &tags::material::Material,
) -> Option<Vec<&tags::material::ResolvedImplementation>> {
    let layer = material.layers.iter().find(|l| {
        l.lod == 0 && l.layer == usize::from(crate::layers_load::TRANSPARENT_LAYER)
    })?;
    layer.passes.iter()
        .map(|pass| pass.implementations.iter().find(|imp| imp.index == 0))
        .collect()
}
