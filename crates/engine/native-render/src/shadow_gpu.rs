//! A light's shadow map as its receivers sample it.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKind {
    Depth,
    ColourMask,
}

/// A sampled output owned by this generation. Layer 11 binds the depth
/// bits through the normal NV2A pixel translation, or samples the colour
/// mask directly. The gel and all the receiver state stay per draw.
#[derive(Clone)]
pub struct SampledMap {
    pub kind: MapKind,
    pub view: wgpu::TextureView,
    pub size: (u32, u32),
}
