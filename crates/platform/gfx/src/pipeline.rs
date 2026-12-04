//! Pipeline keys and shader programs.
//!
//! A [`PipelineKey`] is the *translated* state: wgpu's own hashable
//! descriptor types plus the vertex layouts and a shader id. Two native
//! passes whose state translates identically share a pipeline.

use crate::vertex::OwnedVertexBufferLayout;

/// Identifies a shader program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ShaderId(pub u32);

/// The meaning of a serialized [`PipelineKey`]. Bump it when a key that
/// still parses would build a different pipeline than it did (a field's
/// interpretation, a translation the key is made from): persisted keys of
/// another version are not loaded (`pipeline_store`).
pub const KEY_VERSION: u32 = 1;

/// Everything that distinguishes one wgpu render pipeline from another.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PipelineKey {
    /// Shader program.
    pub shader: ShaderId,
    /// Vertex buffer layouts as the host sees them, one per stream.
    pub vertex_buffers: Vec<OwnedVertexBufferLayout>,
    /// Topology, culling and fill.
    pub primitive: wgpu::PrimitiveState,
    /// Depth/stencil (absent without a depth attachment).
    pub depth_stencil: Option<wgpu::DepthStencilState>,
    /// Colour target: format, blend, write mask.
    pub color_target: wgpu::ColorTargetState,
    /// MSAA sample count.
    pub samples: u32,
    /// Both eyes in one multiview pass (`MULTIVIEW_MASK`), drawn by the
    /// program's [`STEREO_VS_ENTRY`] (docs/rewrites/native-render/stereo-single-pass.md).
    #[serde(default)]
    pub multiview: bool,
}

/// The vertex entry point a [`PipelineKey::multiview`] pipeline draws
/// with: the program's eye picked by `@builtin(view_index)`
/// (`shaders::vsh::VertexOptions::stereo_rows`).
pub const STEREO_VS_ENTRY: &str = "vs_stereo";

/// The fragment entry point a [`PipelineKey::multiview`] pipeline draws
/// with when the program's is `fs_main`: it reads its eye by
/// `@builtin(view_index)` for the programs that need it (the sun's block).
pub const STEREO_FS_ENTRY: &str = "fs_stereo";

/// A multiview pipeline's and pass's views: layer 0 the left eye, layer 1
/// the right.
pub const MULTIVIEW_MASK: std::num::NonZeroU32 = std::num::NonZeroU32::new(0b11).unwrap();

/// A compiled shader program that pipelines can be built from.
///
/// This is the plug-in point for shader generators (register combiners,
/// vertex microcode): translate guest state to WGSL elsewhere, wrap the module
/// and its pipeline layout here, and put a [`ShaderId`] in
/// [`PipelineKey::shader`]. The pipeline layout and the bind groups a draw
/// supplies must agree; nothing here interprets them.
#[derive(Clone)]
pub struct ShaderProgram {
    /// The compiled module.
    pub module: wgpu::ShaderModule,
    /// Bind group layouts the program expects.
    pub layout: wgpu::PipelineLayout,
    /// Vertex entry point.
    pub vs_entry: String,
    /// Fragment entry point.
    pub fs_entry: String,
}

/// Builds a wgpu render pipeline from a key and the program it names.
pub fn create_render_pipeline(
    device: &wgpu::Device,
    key: &PipelineKey,
    program: &ShaderProgram,
    label: &str,
) -> wgpu::RenderPipeline {
    let _scope = mem_watch::scope("render.pipeline");
    let buffers: Vec<Option<wgpu::VertexBufferLayout<'_>>> =
        key.vertex_buffers.iter().map(|b| Some(b.as_wgpu())).collect();
    let targets = [Some(key.color_target.clone())];
    crate::churn::create_render_pipeline(device, &wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&program.layout),
        vertex: wgpu::VertexState {
            module: &program.module,
            entry_point: Some(if key.multiview { STEREO_VS_ENTRY } else { &program.vs_entry }),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        primitive: key.primitive,
        depth_stencil: key.depth_stencil.clone(),
        multisample: wgpu::MultisampleState { count: key.samples, mask: !0, alpha_to_coverage_enabled: false },
        fragment: Some(wgpu::FragmentState {
            module: &program.module,
            entry_point: Some(if key.multiview && program.fs_entry == "fs_main" { STEREO_FS_ENTRY } else { &program.fs_entry }),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview_mask: key.multiview.then_some(MULTIVIEW_MASK),
        cache: None,
    })
}
