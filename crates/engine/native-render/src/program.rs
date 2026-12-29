//! A world material drawn with its own programs: the pass's vertex program
//! and pixel shader definition through `shaders`, the instance constants
//! where the game puts them, and the view's constants from the device
//! each frame (docs/engine/native-render/world/native-world.md, "What a world pass reads").
//! [`compile`] is pure (WGSL and uniform values); [`ProgramSet`] holds the
//! GPU side for [`crate::gpu::GpuWorld`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gfx::compile::PendingPipeline;
use gfx::pipeline::{ShaderId, ShaderProgram};
use gfx::vertex::OwnedVertexBufferLayout;

use shaders::psh::{self, PixelOptions, PixelShaderDef, PixelUniforms, TextureDim};
use shaders::vsh::{self, InputFetch, VertexOptions, VertexUniforms};
use tags_material::Register;
use tags::shader::StageStates;

use crate::gpu::{Image, texture};
use crate::look::{PassLook, Stage, WorldPass};
use crate::pass_state::PassState;
use crate::world::{LightmapKey, ModelRows, Owner, World, WorldDraw, WorldVertex};

/// The per-view vertex constants the device gives the pass
/// (`gfx::external::VIEW_CONSTANTS`).
pub const VIEW_CONSTANTS: usize = 18;

/// The texture-coordinate decompression register the world programs read
/// (`mad r, v1, c[172].xy, c[172].zw`); the BSP's is the identity
/// (`0x0001cf29`).
pub const TEXCOORD_DECOMPRESSION: usize = 172;

/// The model rows the structure draw uploads for a placement
/// (`0x0004d830`, hardware numbering).
pub const MODEL_ROWS: usize = 50;

/// The position decompression a rigid program reads (`v0 · c[170] +
/// c[171]`): scale then offset, the identity for the BSP (`0x0001cdd0`
/// with no compression flags: `c[170]` all `1.0`, `c[171]` zero; uploaded
/// at `c[0xaa]` when the last upload was another, so the registers hold
/// it whenever a structure item draws; the render record's `+4` is `-1`
/// for clusters and placements, which takes that path at `0x0004d7c6`).
pub const POSITION_DECOMPRESSION: usize = 170;

/// The vertex registers a [`WorldVertex`] supplies to a material program,
/// with the field each comes from: `v0` position, `v1` texture coordinate,
/// `v2..v4` the tangent frame (normal, binormal, tangent: the program dots
/// the lighting vector with `v4`, `v3`, `v2` into tangent space), `v5` the
/// lighting vector, `v6` the lightmap coordinate. `v2..v5` are the packed
/// words ([`WorldVertex::packed`]), decoded in the shader
/// ([`WORLD_FETCH`]): the D3D path binds the streams' `NORMPACKED3` words
/// and its translation decodes them so (`xvs_normpacked3`), where the
/// native programs had floats decoded on the CPU (the 2026-11-19 uniform
/// compare: the same constants and inputs, another fetch).
pub const INPUTS: [(u32, u64, wgpu::VertexFormat); 7] = [
    (
        0,
        std::mem::offset_of!(WorldVertex, position) as u64,
        wgpu::VertexFormat::Float32x3,
    ),
    (
        1,
        std::mem::offset_of!(WorldVertex, uv) as u64,
        wgpu::VertexFormat::Float32x2,
    ),
    (
        2,
        std::mem::offset_of!(WorldVertex, packed) as u64,
        wgpu::VertexFormat::Uint32,
    ),
    (
        3,
        std::mem::offset_of!(WorldVertex, packed) as u64 + 4,
        wgpu::VertexFormat::Uint32,
    ),
    (
        4,
        std::mem::offset_of!(WorldVertex, packed) as u64 + 8,
        wgpu::VertexFormat::Uint32,
    ),
    (
        5,
        std::mem::offset_of!(WorldVertex, packed) as u64 + 12,
        wgpu::VertexFormat::Uint32,
    ),
    (
        6,
        std::mem::offset_of!(WorldVertex, lightmap_uv) as u64,
        wgpu::VertexFormat::Float32x2,
    ),
];

/// How a material program's `v` registers arrive ([`INPUTS`]): `v2..v5`
/// as packed words decoded in the shader, the rest as floats.
pub const WORLD_FETCH: [InputFetch; 16] = {
    let mut f = [InputFetch::Float; 16];
    f[2] = InputFetch::NormPacked3;
    f[3] = InputFetch::NormPacked3;
    f[4] = InputFetch::NormPacked3;
    f[5] = InputFetch::NormPacked3;
    f
};

/// Float layout of the placed world's frame and lighting vector.
/// Cluster material and light programs use [`INPUTS`] and [`WORLD_FETCH`].
pub const FLOAT_INPUTS: [(u32, u64, wgpu::VertexFormat); 7] = [
    (
        0,
        std::mem::offset_of!(WorldVertex, position) as u64,
        wgpu::VertexFormat::Float32x3,
    ),
    (
        1,
        std::mem::offset_of!(WorldVertex, uv) as u64,
        wgpu::VertexFormat::Float32x2,
    ),
    (
        2,
        std::mem::offset_of!(WorldVertex, normal) as u64,
        wgpu::VertexFormat::Float32x3,
    ),
    (
        3,
        std::mem::offset_of!(WorldVertex, binormal) as u64,
        wgpu::VertexFormat::Float32x3,
    ),
    (
        4,
        std::mem::offset_of!(WorldVertex, tangent) as u64,
        wgpu::VertexFormat::Float32x3,
    ),
    (
        5,
        std::mem::offset_of!(WorldVertex, lighting) as u64,
        wgpu::VertexFormat::Float32x3,
    ),
    (
        6,
        std::mem::offset_of!(WorldVertex, lightmap_uv) as u64,
        wgpu::VertexFormat::Float32x2,
    ),
];

/// Bit `n` for each supplied `v<n>`.
pub const INPUT_MASK: u16 = 0x7f;

/// Convert the per-vertex lighting classification's input registers into the
/// streams required of a section. The shader still reads v6. Its declaration
/// maps that register to the baked colour from the bucket's second descriptor.
pub fn vertex_lit_inputs(inputs: u16, semantics: &[u16]) -> Result<u16, String> {
    if semantics.len() > 7 || inputs >> semantics.len() != 0 {
        return Err("per-vertex lighting program reads outside its world declaration".into());
    }
    // The geometry binder tests every declared semantic before emitting,
    // including those the vertex microcode happens to leave unused.
    let mut required = 0;
    for (register, &semantic) in semantics.iter().enumerate() {
        // Position, UV, tangent frame, lighting vector and baked colour.
        let mapped = matches!((register, semantic),
            (0, 0) | (1, 3) | (2, 4) | (3, 5) | (4, 6) | (5, 8) | (6, 14));
        if !mapped {
            return Err(format!("per-vertex lighting v{register} has unsupported semantic {semantic}"));
        }
        required |= if register == 6 { crate::world::BAKED_COLOR_INPUT } else { 1 << register };
    }
    Ok(required)
}

fn material_attributes(required: u16) -> [(u32, u64, wgpu::VertexFormat); 7] {
    let mut attributes = INPUTS;
    if required & crate::world::BAKED_COLOR_INPUT != 0 {
        attributes[6] = (6, std::mem::offset_of!(WorldVertex, baked_color) as u64,
            wgpu::VertexFormat::Unorm8x4);
    }
    attributes
}

/// A material's compiled pass.
#[derive(Clone, Debug)]
pub struct MaterialProgram {
    /// The linked module (`vs_main`, `fs_main`).
    pub wgsl: String,
    /// A program compiled in a [`stereo_scope`]: its `vs_stereo` entry,
    /// appended where the device draws multiview
    /// (`crate::stereo::single_pass::program_source`). Its module then
    /// declares the eye block, which its uniforms group binds.
    pub stereo_entry: Option<String>,
    /// What each stage samples, and its sampler.
    pub stages: [Stage; 4],
    pub samplers: [Option<StageStates>; 4],
    /// The texture each stage's fetch expects (`None`: not sampled).
    pub dims: [Option<TextureDim>; 4],
    /// Per stage, the channels (R, G, B, A) read as signed bytes: the
    /// image is stored biased for them ([`bias_signed`]).
    pub signed: [[bool; 4]; 4],
    /// The vertex uniforms but for the view's constants, surface and depth.
    pub vertex: VertexUniforms,
    pub pixel: PixelUniforms,
    /// The final combiner's C0 follows the sky on a registered, unlit
    /// transparent layer. Written after sampling the material's animation.
    pub(crate) sky_modulated: bool,
    /// Required world streams. Bits 0..6 name [`INPUTS`]; a per-vertex
    /// lighting program that reads v6 requires [`crate::world::BAKED_COLOR_INPUT`].
    pub inputs: u16,
    /// The pixel shader definition and options it was translated with.
    pub def: PixelShaderDef,
    pub pixel_options: PixelOptions,
    /// A world pass's own pipeline state ([`compile_world`]); `None`
    /// draws with the opaque world's (depth test `LessEqual` and write, no
    /// blend, no cull).
    pub state: Option<PassState>,
    /// The pass does not set `CULLMODE` and culls as the device does when
    /// layer 3 is drawn ([`crate::look::WorldPass::inherits_cull`],
    /// [`InheritedCull`]); in a later layer's set, as the draw before it
    /// left (`crate::fog_gpu::RunningCull`).
    pub inherits_cull: bool,
    /// The pass with its vertex program's rigid classification, which
    /// draws the material's instanced placements ([`compile_rigid`]);
    /// `None` leaves them to the D3D path.
    pub rigid: Option<Box<RigidProgram>>,
    /// A world layer-3 pass's animated constants
    /// ([`crate::look::layer3_pass_sampled`]): its uniforms hold them at
    /// clock 0, and each frame's selection samples them at the render
    /// clock ([`crate::gpu::GpuWorld::animate_selection`]). `None` for a
    /// pass that animates nothing and for the other paths' programs,
    /// which keep their animation themselves.
    pub animation: Option<crate::layer_pass::PassAnimation>,
    /// Per stage an animated bitmap frame reaches
    /// ([`crate::layer_pass::PassAnimation::frame_counts`]), the stage's
    /// image `i` as the load decoded it (a palettized one through the
    /// stage's palette), in image order; empty for the others. The world
    /// binds the one `frame_image` picks at the render clock
    /// ([`ProgramSet::animate`], `ProgramSet::frame_group`).
    pub frame_images: [Vec<Stage>; 4],
    pub(crate) texaccum_dimensions: Vec<(tags_material::EngineVertexConstant, u8)>,
}

/// A world pass linked with its vertex program's rigid classification
/// (the same pixel shader, stages and pixel uniforms): what the D3D path
/// draws an instanced placement with, each placement's model rows in
/// `c[50..52]` per draw ([`rigid_vertex`]).
#[derive(Clone, Debug)]
pub struct RigidProgram {
    /// The linked module (`vs_main`, `fs_main`).
    pub wgsl: String,
    /// As [`MaterialProgram::stereo_entry`].
    pub stereo_entry: Option<String>,
    /// The vertex uniforms but for the view's constants and the rows.
    pub vertex: VertexUniforms,
    /// Required world streams, as in [`MaterialProgram::inputs`].
    pub inputs: u16,
    /// The program's instruction words (four per instruction, no
    /// header): what the D3D path's draw of a placement binds.
    pub words: Vec<u32>,
}

/// How a material's program compiled from an edited shader differs from
/// the one drawing (docs/apps/studio/realtime-edits.md, "The native refresh").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramChange {
    /// Nothing the GPU holds.
    None,
    /// Only uniform values: the vertex and pixel constants, and the rigid
    /// program's vertex constants. The buffers are rewritten in place.
    Constants,
    /// The module, a stage's image or sampler, a texture's shape, the
    /// inputs, the pass state or the rigid program: the material's
    /// programs are built again.
    Program,
}

impl MaterialProgram {
    pub fn texaccum_stages(&self) -> [bool; 4] {
        std::array::from_fn(|n| self.dims[n].is_some() && self.stages[n] == Stage::Engine(crate::object_program::TEXACCUM_TEXTURE))
    }

    pub(crate) fn needs_texaccum(&self) -> bool {
        self.texaccum_stages().contains(&true) || !self.texaccum_dimensions.is_empty()
    }

    pub(crate) fn apply_texaccum_dimensions(&self, vertex: &mut VertexUniforms, size: (u32, u32)) {
        for &(d, mask) in &self.texaccum_dimensions {
            let row = if d.bank == 1 { &mut vertex.constants[18 + usize::from(d.reg)] }
                else { &mut vertex.defaults[usize::from(d.reg)] };
            let mut value = *row;
            d.eval_size(&mut value, (size.0 as f32, size.1 as f32));
            for (lane, dst) in row.iter_mut().enumerate() {
                if mask & (1 << lane) != 0 { *dst = value[lane]; }
            }
        }
    }

    /// Whether stage `n` is a plain fetch the Texture Filtering row may
    /// raise (docs/engine/native-render/post/graphics-options.md, "Texture Filtering"): a
    /// bitmap's own image (decoded to RGBA8 at upload, so never a depth,
    /// palette or `HILO` format) fetched as an ordinary projective 2D
    /// texture, not a shadow map and with no `COLORSIGN`. The lightmap's
    /// palette, engine textures, cubes, volumes, and the bump, dot-product
    /// and dependent-read modes are data and keep the guest's filter.
    pub fn plain_fetch(&self, n: usize) -> bool {
        self.samplers[n].is_some()
            && matches!(self.stages[n], Stage::Bitmap { .. } | Stage::Host(_))
            && self.dims[n] == Some(TextureDim::D2)
            && self.pixel_options.shadow[n].is_none()
            && self.pixel_options.color_sign[n] == 0
            && self.signed[n] == [false; 4]
            && psh::TexMode::from_bits((self.def.texture_modes >> (5 * n)) & 0x1f) == psh::TexMode::Project2d
    }

    fn samples_lightmap(&self) -> bool {
        self.stages.iter().zip(&self.dims).any(|(s, dim)| *s == Stage::Lightmap && dim.is_some())
    }

    /// What drawing `edited` instead of `self` takes. The pixel shader
    /// definition is not compared: its embedded constants reach the
    /// program only through the pixel uniforms, and everything else of it
    /// is in the module.
    pub fn change_to(&self, edited: &MaterialProgram) -> ProgramChange {
        let rigid_program = match (&self.rigid, &edited.rigid) {
            (None, None) => true,
            (Some(a), Some(b)) => a.wgsl == b.wgsl && a.inputs == b.inputs && a.words == b.words,
            _ => false,
        };
        let program = self.wgsl == edited.wgsl
            && self.stages == edited.stages
            && self.samplers == edited.samplers
            && self.dims == edited.dims
            && self.texaccum_dimensions == edited.texaccum_dimensions
            && self.signed == edited.signed
            && self.inputs == edited.inputs
            && self.pixel_options == edited.pixel_options
            && self.state == edited.state
            && self.inherits_cull == edited.inherits_cull
            && rigid_program;
        if !program {
            return ProgramChange::Program;
        }
        let rigid_constants = match (&self.rigid, &edited.rigid) {
            (Some(a), Some(b)) => a.vertex == b.vertex,
            _ => true,
        };
        if self.vertex == edited.vertex && self.pixel == edited.pixel && rigid_constants {
            ProgramChange::None
        } else {
            ProgramChange::Constants
        }
    }
}

/// Translates `look`'s pass with its vertex program `microcode` (the
/// world-space classification, [`crate::look::world_program`]), or says
/// why it stays on the D3D path.
pub fn compile(look: &PassLook, microcode: &[u8]) -> Result<MaterialProgram, String> {
    compile_pass(look, microcode, None)
}

/// [`compile`] with an alpha test (a transparent pass's
/// [`crate::pass_state::PassState::alpha_test`]): the fragment is killed
/// unless its alpha (in 1/255) passes `func` against `reference`.
pub fn compile_pass(
    look: &PassLook,
    microcode: &[u8],
    alpha_test: Option<(wgpu::CompareFunction, u8)>,
) -> Result<MaterialProgram, String> {
    compile_with_textures(look, microcode, alpha_test, stage_dims(look))
}

/// [`compile_pass`] with each stage's texture shape (`dims`: a cube or
/// a volume where the bound image is one, `crate::stage_images::layered_dimension`).
pub fn compile_pass_dims(
    look: &PassLook,
    microcode: &[u8],
    alpha_test: Option<(wgpu::CompareFunction, u8)>,
    dims: [Option<TextureDim>; 4],
) -> Result<MaterialProgram, String> {
    compile_with_textures(look, microcode, alpha_test, dims)
}

/// Every sampled stage two-dimensional: what a pass whose images are all
/// 2D binds.
pub(crate) fn stage_dims(look: &PassLook) -> [Option<TextureDim>; 4] {
    look.textures
        .map(|stage| (stage != Stage::Empty).then_some(TextureDim::D2))
}

fn compile_with_textures(
    look: &PassLook,
    microcode: &[u8],
    alpha_test: Option<(wgpu::CompareFunction, u8)>,
    dims: [Option<TextureDim>; 4],
) -> Result<MaterialProgram, String> {
    compile_with_sun(look, microcode, alpha_test, dims, None)
}

/// [`compile_with_textures`] with the lightmap stage `sun_stage` fetching
/// `I + D * S` (docs/engine/native-render/lighting/dynamic-lighting.md, "The frame").
fn compile_with_sun(
    look: &PassLook,
    microcode: &[u8],
    alpha_test: Option<(wgpu::CompareFunction, u8)>,
    dims: [Option<TextureDim>; 4],
    sun_stage: Option<u8>,
) -> Result<MaterialProgram, String> {
    if look.per_draw_inputs {
        // Resolved with the instance's inputs only; per-draw ones (object
        // functions, lighting, time) are not evaluated here.
        return Err("per-draw engine inputs".into());
    }
    // The lightmap stage reads the smooth fetch where the Lightmap
    // Filtering row says (`xps.alpha_ref.y`, set per frame by
    // [`frame_pixel`]).
    let _lightmap = lightmap_scope(
        (0..4).filter(|&n| look.textures[n] == Stage::Lightmap).fold(0, |m, n| m | (1 << n)),
    );
    let parts = PassParts {
        microcode,
        pixel_shader: &look.pixel_shader,
        dims,
        // Only a stage's own image is stored biased here.
        biased: look.textures.map(Stage::takes_image),
        stage_states: &look.stage_states,
        vertex_constants: &look.vertex_constants,
        vertex_defaults: &look.vertex_defaults,
        alpha_test,
        provided_inputs: INPUT_MASK,
        input_fetch: WORLD_FETCH,
        w_buffer: true,
        shadow: [None; 4],
        sharp_shadow: 0,
        sun_stage,
        sun_receive: false,
        // The world's, the layers', the fog's and the water's passes draw
        // in a game view (an editor's layers check their own mask first,
        // `layers_load::load_with`).
        view: ViewGiven::game_view("material pass"),
    };
    // A water pass that reads the planar mirror falls back to it where the
    // march misses ([`planar_scope`]).
    let _planar = planar_scope(planar_stages(&look.textures));
    // A water pass's reflection image read through the bump may fall back
    // to the view's lake mirror ([`lake_scope`], [`pool_stages`]).
    let _pool = pool_scope(pool_stages(&look.textures));
    let t = translate_program(&parts, psh::translate, Unsupplied::UnusedDiffuse)?;
    if let Some(found) = &t.arm_bump {
        note_arm_bump(look, found);
    }
    if sun_stage.is_some() && !t.wgsl.contains("xps_sun_lit(xps_frag") && !t.wgsl.contains("xps_sun_lit_soft(xps_frag") {
        return Err("the lightmap stage is not a plain projective fetch, which the live sun replaces".into());
    }
    Ok(MaterialProgram {
        wgsl: t.wgsl,
        stereo_entry: t.vertex_shader.stereo_entry,
        stages: look.textures,
        samplers: t.samplers,
        dims: t.dims,
        signed: t.signed,
        vertex: t.vertex,
        pixel: t.pixel,
        sky_modulated: false,
        inputs: t.inputs,
        def: t.def,
        pixel_options: t.pixel_options,
        state: None,
        inherits_cull: false,
        rigid: None,
        animation: None,
        frame_images: Default::default(),
        texaccum_dimensions: Vec::new(),
    })
}

/// A world material's layer-3 pass, translated for the native world, or
/// why the material stays on the D3D path. On top of [`compile`]:
///
/// - the pass's own state (alpha test, depth, colour writes, cull;
///   [`crate::look::layer3_pass`]);
/// - every vertex constant the program reads is one the native pass sets:
///   the view's (`c[0..18]`, from the device each frame), the instance's
///   (`c[18..]`), the model rows and the texture-coordinate decompression.
///   Anything else is uploaded per draw by the structure draw (`c[21]`,
///   `c[24]`, `c[31]`, `c[174]`, ...) or by the lights, and would read
///   zero here; relative addressing cannot be bounded;
/// - [`world_parity`]: nothing the D3D path takes from device state the
///   native pass does not have (fog, bump matrices, the eye, borders).
pub fn compile_world(pass: &WorldPass, microcode: &[u8]) -> Result<MaterialProgram, String> {
    compile_section(pass, microcode, stage_dims(&pass.look))
}

/// Compile with the texture shapes of this implementation's actual images.
pub fn compile_section(
    pass: &WorldPass,
    microcode: &[u8],
    dims: [Option<TextureDim>; 4],
) -> Result<MaterialProgram, String> {
    compile_section_lit(pass, microcode, dims, false)
}

/// [`compile_section`] for a BSP with a sun bake (`sun`): a pass that
/// samples the lightmap fetches `I + D * S` there, and a pass whose
/// lightmap fetch cannot be replaced is refused by name. A pass that does
/// not sample the lightmap is the retail program.
pub fn compile_section_lit(
    pass: &WorldPass,
    microcode: &[u8],
    dims: [Option<TextureDim>; 4],
    sun: bool,
) -> Result<MaterialProgram, String> {
    // A stage addressed as `BORDER` reads its border colour in the shader
    // (the host has no border addressing): the sentinel viewscreen's
    // default texture is bordered.
    let _border = border_scope();
    world_parity_with(&pass.look, true)?;
    world_constants_read(&pass.look, microcode)?;
    let sun_stage = sun
        .then(|| pass.look.textures.iter().position(|s| *s == Stage::Lightmap))
        .flatten()
        .and_then(|n| u8::try_from(n).ok());
    let mut p = compile_with_sun(&pass.look, microcode, pass.state.alpha_test, dims, sun_stage)?;
    p.texaccum_dimensions.clone_from(&pass.texaccum_dimensions);
    // The pass's polygon offset is its fragments' (`frame_pixel` keeps it).
    crate::pass_state::DepthOffset::apply(pass.state.depth_offset, &mut p.pixel.depth);
    p.state = Some(pass.state);
    p.inherits_cull = pass.inherits_cull;
    Ok(p)
}

/// [`compile_world`]'s constants check on its own: every vertex constant
/// the pass's program reads is one the native pass sets (the view's
/// `c[0..18]`, the instance's, the model rows `c[50..52]` and the
/// decompression rows), and none is addressed relative to `a0.x`. Used
/// by the passes that compile through [`compile_pass`] directly (the fog
/// layer's, `crate::fog_gpu`).
pub fn world_constants_read(look: &PassLook, microcode: &[u8]) -> Result<(), String> {
    let program = vsh::Program::parse(microcode).map_err(|e| format!("vertex program: {e:?}"))?;
    let set = set_constants(&look.vertex_constants);
    constants_read(&program)?;
    if let Some(c) = live_unset_read(&program, &set, dead_texcoords(look)) {
        return Err(format!(
            "vertex program reads c[{c}], which the native pass does not set"
        ));
    }
    Ok(())
}

/// [`world_constants_read`] for a layer pass whose draw makes the structure's
/// parameter block upload (`structure`: [`crate::fog_gpu::Selection::structure`],
/// a flagged shader's prologue `0x0003d000`): a live read of `c[21..26]` the
/// pass does not set is the upload's (`StructureParameters::constants`), not a
/// refusal. Returns the rows read, bit `n` for `c[21 + n]`; the draw must set
/// them ([`crate::fog_gpu::LayerConstants::with_structure_rows`]).
pub fn world_constants_read_structure(look: &PassLook, microcode: &[u8], structure: bool) -> Result<u8, String> {
    const FIRST: u8 = frame_scene::StructureParameters::FIRST_CONSTANT as u8;
    const ROWS: u8 = 5;
    let program = vsh::Program::parse(microcode).map_err(|e| format!("vertex program: {e:?}"))?;
    let set = set_constants(&look.vertex_constants);
    constants_read(&program)?;
    let row = |c: u8| structure && (FIRST..FIRST + ROWS).contains(&c) && !set(c);
    let dead = dead_texcoords(look);
    if let Some(c) = live_unset_read(&program, &|c| set(c) || row(c), dead) {
        return Err(format!("vertex program reads c[{c}], which the native pass does not set"));
    }
    let mut reads = 0u8;
    for n in 0..ROWS {
        // Only this row missing: is it read live?
        if row(FIRST + n) && live_unset_read(&program, &|c| c != FIRST + n, dead).is_some() {
            reads |= 1 << n;
        }
    }
    Ok(reads)
}

/// Explicit register reads in the active general combiners and final combiner.
/// Implicit inputs, such as the initial r0.a from texture 0, are the caller's.
pub(crate) fn combiner_reads(c: &psh::Combiners, reg: psh::Reg) -> bool {
    c.stages.iter().any(|s| {
        s.rgb.inputs.iter().chain(&s.alpha.inputs).any(|i| i.reg == reg)
    }) || c.final_combiner.as_ref().is_some_and(|f| {
        [f.a, f.b, f.c, f.d, f.e, f.f, f.g].iter().any(|i| i.reg == reg)
    })
}

/// Whether the combiners read the interpolated value of `reg` (`v0` or
/// `v1`): an explicit read of a channel no earlier stage wrote. A general
/// stage reads all its inputs before it writes, so a read in the stage
/// that first writes the register still sees the interpolant. The RGB
/// portion and the final combiner's A to F read `.rgb` (or `.a`); the
/// alpha portion and G read `.b` (or `.a`). `two_change_color`'s layer-1
/// pass writes `v0.rgb` and `v1.rgb` as scratch before its final combiner
/// reads them, so it reads neither colour from the vertex program.
pub(crate) fn combiner_reads_interpolant(c: &psh::Combiners, reg: psh::Reg) -> bool {
    // Channels written so far: (rgb, alpha).
    let mut written = (false, false);
    let read = |i: &psh::Input, written: (bool, bool)| i.reg == reg && if i.alpha { !written.1 } else { !written.0 };
    for s in &c.stages {
        if s.rgb.inputs.iter().chain(&s.alpha.inputs).any(|i| read(i, written)) {
            return true;
        }
        let o = &s.rgb.output;
        written.0 |= [o.ab, o.cd, o.sum].contains(&reg);
        written.1 |= (o.ab == reg && o.ab_blue_to_alpha) || (o.cd == reg && o.cd_blue_to_alpha);
        let a = &s.alpha.output;
        written.1 |= [a.ab, a.cd, a.sum].contains(&reg);
    }
    c.final_combiner.as_ref().is_some_and(|f| [f.a, f.b, f.c, f.d, f.e, f.f, f.g].iter().any(|i| read(i, written)))
}

/// Coordinates ignored by the fragment shader. PASSTHRU copies oTn into tn
/// without sampling. Its result matters only if the fragment program reads it.
pub(crate) fn dead_texcoords(look: &PassLook) -> [bool; 4] {
    let Ok(def) = PixelShaderDef::from_bytes(&look.pixel_shader) else {
        return [false; 4];
    };
    dead_texcoords_of(&def)
}

/// [`dead_texcoords`] of a decoded definition.
fn dead_texcoords_of(def: &PixelShaderDef) -> [bool; 4] {
    use psh::TexMode;
    let c = def.decode();
    std::array::from_fn(|n| {
        // Reflection can read other stages' interpolants directly (the
        // normal's third row and the per-vertex eye), even with no fetch.
        if c.texture_modes[2] == TexMode::DotRflctDiff
            || c.texture_modes[3] == TexMode::DotRflctSpec
        {
            return false;
        }
        match c.texture_modes[n] {
            TexMode::None => true,
            TexMode::Passthru => {
                n != 0 // r0.a starts at t0.a
                    && !combiner_reads(&c, psh::Reg::T(n as u8))
                    && !c.texture_modes.iter().enumerate().any(|(i, mode)| {
                        mode.reads_input_texture() && c.input_stage(i) == Some(n)
                    })
            }
            _ => false,
        }
    })
}

fn live_unset_read(
    program: &vsh::Program,
    set: &impl Fn(u8) -> bool,
    dead: [bool; 4],
) -> Option<u8> {
    live_source_read(
        program,
        |reg| match reg {
            vsh::SrcReg::Const { index, .. } if !set(index) => Some(index),
            _ => None,
        },
        |out| matches!(out, vsh::OutReg::T(k) if dead.get(usize::from(k)) == Some(&true)),
    )
}

/// First missing source whose value may reach a live output, address register
/// or constant write. Track a whole temporary conservatively, including after
/// a partial overwrite. Both units read the temporary bank before either writes.
pub(crate) fn live_source_read(
    program: &vsh::Program,
    missing: impl Fn(vsh::SrcReg) -> Option<u8>,
    dead_output: impl Fn(vsh::OutReg) -> bool,
) -> Option<u8> {
    use vsh::{IluOp, MacOp, OutDest, SrcReg, Unit};
    let mut tainted = [None::<u8>; 16];
    let taint = |s: &vsh::Source, tainted: &[Option<u8>; 16]| match s.reg {
        SrcReg::Temp(n) => tainted[usize::from(n) & 15],
        reg => missing(reg),
    };
    for i in &program.instructions {
        let (ra, rb, rc) = i.mac_reads();
        let first = |picks: [(bool, &vsh::Source); 3]| {
            picks
                .into_iter()
                .filter(|(used, _)| *used)
                .find_map(|(_, s)| taint(s, &tainted))
        };
        let mac = first([(ra, &i.a), (rb, &i.b), (rc, &i.c)]);
        let ilu = if i.ilu != IluOp::Nop { taint(&i.c, &tainted) } else { None };
        if i.mac == MacOp::Arl && mac.is_some() {
            return mac;
        }
        if let Some(o) = i.out {
            let value = match o.unit {
                Unit::Mac => mac,
                Unit::Ilu => ilu,
            };
            if let Some(c) = value {
                match o.dest {
                    OutDest::Output(out) if dead_output(out) => {}
                    _ => return Some(c),
                }
            }
        }
        // A temporary write to r12 writes oPos on both paths.
        if i.mac_writes_temp() && mac.is_some() {
            if i.mac_temp == 12 {
                return mac;
            }
            tainted[usize::from(i.mac_temp) & 15] = mac;
        }
        if i.ilu_writes_temp() && ilu.is_some() {
            if i.ilu_temp == 12 {
                return ilu;
            }
            tainted[usize::from(i.ilu_temp) & 15] = ilu;
        }
    }
    None
}

/// `pass` with its vertex program's rigid classification `microcode`
/// ([`crate::look::rigid_program`]), for the material's instanced
/// placements, or why they stay on the D3D path. As [`compile_world`]
/// (whose checks `pass` has passed), and the program must read the model
/// rows `c[50..52]`: the D3D path places a placement's vertices with them
/// on the GPU, and the native pass uploads the same rows per placement.
pub fn compile_rigid(pass: &WorldPass, microcode: &[u8]) -> Result<RigidProgram, String> {
    compile_pass_rigid(&pass.look, pass.state.alpha_test, microcode)
}

/// [`compile_rigid`] for any pass look (the fog layer's placements,
/// `crate::fog_gpu`): the rigid checks (the model rows `c[50..52]` read,
/// every constant one the native pass sets) and the compile with the
/// pass's own alpha test.
pub fn compile_pass_rigid(
    look: &crate::look::PassLook,
    alpha_test: Option<(wgpu::CompareFunction, u8)>,
    microcode: &[u8],
) -> Result<RigidProgram, String> {
    compile_section_rigid(look, alpha_test, microcode, stage_dims(look))
}

pub fn compile_section_rigid(
    look: &PassLook,
    alpha_test: Option<(wgpu::CompareFunction, u8)>,
    microcode: &[u8],
    dims: [Option<TextureDim>; 4],
) -> Result<RigidProgram, String> {
    compile_section_rigid_lit(look, alpha_test, microcode, dims, false)
}

/// [`compile_section_rigid`] with the live sun's lightmap fetch where
/// `sun` ([`compile_section_lit`]): a placement shares its material's
/// texture group, so it must read the same bindings.
pub fn compile_section_rigid_lit(
    look: &PassLook,
    alpha_test: Option<(wgpu::CompareFunction, u8)>,
    microcode: &[u8],
    dims: [Option<TextureDim>; 4],
    sun: bool,
) -> Result<RigidProgram, String> {
    // The material's border reads, as [`compile_section_lit`] translates them.
    let _border = border_scope();
    let program =
        vsh::Program::parse(microcode).map_err(|e| format!("rigid vertex program: {e:?}"))?;
    let read = constants_read(&program)?;
    if !(MODEL_ROWS..MODEL_ROWS + 3).all(|c| read.contains(&(c as u8))) {
        return Err("the rigid vertex program does not read the model rows c[50..52]".into());
    }
    let set = set_constants(&look.vertex_constants);
    if let Some(c) = live_unset_read(&program, &set, dead_texcoords(look)) {
        return Err(format!(
            "rigid vertex program reads c[{c}], which the native pass does not set"
        ));
    }
    let sun_stage = sun
        .then(|| look.textures.iter().position(|s| *s == Stage::Lightmap))
        .flatten()
        .and_then(|n| u8::try_from(n).ok());
    let p = compile_with_sun(look, microcode, alpha_test, dims, sun_stage)?;
    let words = microcode[4..4 + 16 * program.instructions.len()]
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    Ok(RigidProgram {
        wgsl: p.wgsl,
        stereo_entry: p.stereo_entry,
        vertex: p.vertex,
        inputs: p.inputs,
        words,
    })
}

/// Whether every instanced-placement part of `material` in `world` can be
/// drawn with `rigid`: each supplies the registers it reads, and its
/// placement's rows were read at load ([`World::rows`]).
pub fn rigid_fit(world: &World, material: u16, rigid: &RigidProgram) -> Result<(), String> {
    for d in world.draws.iter().filter(|d| d.material == material) {
        let Owner::Instance(i) = d.owner else {
            continue;
        };
        let missing = rigid.inputs & !d.inputs;
        if missing != 0 {
            return Err(format!(
                "a placement's part has no v{}",
                missing.trailing_zeros()
            ));
        }
        if world.rows(i).is_none() {
            return Err("a placement's rows did not read".into());
        }
    }
    Ok(())
}

/// The rigid program's vertex uniforms for one placement in one frame:
/// [`frame_vertex`], then the placement's rows in `c[50..52]` as the
/// structure draw uploads them before the draw (`0x0004d830`).
pub fn rigid_vertex(base: &VertexUniforms, view: &ViewInputs, rows: &ModelRows) -> VertexUniforms {
    let mut u = frame_vertex(base, view);
    u.constants[MODEL_ROWS..MODEL_ROWS + 3].copy_from_slice(rows);
    u
}

/// Whether the native world sets constant `c` (hardware numbering) for a
/// pass with instance constants `instance`.
pub(crate) fn set_constants(instance: &[Register]) -> impl Fn(u8) -> bool + '_ {
    move |c| {
        let c = usize::from(c);
        c < VIEW_CONSTANTS
            || (MODEL_ROWS..MODEL_ROWS + 3).contains(&c)
            || (POSITION_DECOMPRESSION..POSITION_DECOMPRESSION + 2).contains(&c)
            || c == TEXCOORD_DECOMPRESSION
            || instance
                .iter()
                .any(|r| usize::from(r.index) == c && r.written != 0)
    }
}

/// The constant registers (hardware numbering) `program` reads, sorted;
/// an error when one is addressed relative to `a0.x`.
pub fn constants_read(program: &vsh::Program) -> Result<Vec<u8>, String> {
    let mut read = Vec::new();
    for i in &program.instructions {
        for s in i.sources() {
            if let vsh::SrcReg::Const { index, relative } = s.reg {
                if relative {
                    return Err("vertex program addresses constants relative to a0.x".into());
                }
                read.push(index);
            }
        }
    }
    read.sort_unstable();
    read.dedup();
    Ok(read)
}

/// What the D3D path takes from the device's state at a world draw where
/// the native pass has nothing to match it with; a pass that depends on
/// one stays on the D3D path:
///
/// - **Fog.** Any combiner reading the fog register: its colour is
///   `SET_FOG_COLOR` and its factor the fog unit's, and the pass does not
///   set `FOGENABLE`, so both are whatever the device holds. A definition
///   without a final combiner as well: D3D then programs one from the fog
///   and specular states (`PixelShaderDef::with_default_final_combiner`).
///   The world's layer-3 passes on 03a program their own final combiner
///   and read no fog (the world is fogged by a later layer), so this
///   refuses none of them.
/// - **Texture modes** that read device state the native pass does not
///   have: the bump-environment matrices (`D3DTSS_BUMPENV*`, which a
///   later layer's draw takes from the structure's parameter block,
///   `crate::fog_gpu::fog_parity`), the eye vector register of
///   `dot_rflct_spec_const`, BRDF. `dot_rflct_diff` and `dot_rflct_spec`
///   read only the vertex program's `oT1.w` to `oT3.w`, so they are not
///   refused.
/// - **Border addressing** on a sampled stage (the D3D path may supply
///   the border in the shader).
pub fn world_parity(look: &PassLook) -> Result<(), String> {
    world_parity_with(look, false)
}

/// [`world_parity`] with the border of a sampled stage supplied by the
/// shader (`border`, [`border_scope`]) instead of refused.
pub fn world_parity_with(look: &PassLook, border: bool) -> Result<(), String> {
    let def = PixelShaderDef::from_bytes(&look.pixel_shader)
        .map_err(|e| format!("pixel shader: {e:?}"))?;
    pixel_parity_with(
        &def,
        &look.stage_states,
        look.textures.map(|s| s != Stage::Empty),
        border,
    )
}

/// The axes (bit 0 u, 1 v, 2 w) a stage addresses as `D3DTADDRESS_BORDER`.
fn border_axes(s: &StageStates) -> u8 {
    [s.address_u, s.address_v, s.address_w]
        .iter()
        .enumerate()
        .fold(0, |m, (axis, &a)| m | u8::from(a == ADDRESS_BORDER) << axis)
}

/// Pixel dependencies that neither the world nor the light pass supplies,
/// with the border of a sampled stage supplied by the
/// shader (`border`, [`border_scope`]) instead of refused.
pub(crate) fn pixel_parity_with(
    def: &PixelShaderDef,
    stages: &[StageStates],
    sampled: [bool; 4],
    border: bool,
) -> Result<(), String> {
    pixel_parity_fog(def, stages, sampled, border, false)
}

/// Whether any combiner of `def` reads the fog register (its final
/// combiner's inputs or a stage's). The pass then needs the device's fog
/// unit and colour, which the caller supplies per draw
/// ([`crate::fog_gpu::FogWords`]).
pub fn reads_fog(def: &PixelShaderDef) -> bool {
    let c = def.decode();
    let Some(f) = c.final_combiner else { return false };
    c.stages
        .iter()
        .flat_map(|s| s.rgb.inputs.iter().chain(&s.alpha.inputs))
        .chain(&[f.a, f.b, f.c, f.d, f.e, f.f, f.g])
        .any(|i| i.reg == psh::Reg::Fog)
}

/// [`pixel_parity_with`], with a read of the fog register allowed
/// (`fog`) where the pass is given the device's fog per draw: the light
/// passes ([`crate::light_gpu::LightDevice`]).
pub(crate) fn pixel_parity_fog(
    def: &PixelShaderDef,
    stages: &[StageStates],
    sampled: [bool; 4],
    border: bool,
    fog: bool,
) -> Result<(), String> {
    let c = def.decode();
    if c.final_combiner.is_none() {
        return Err("no final combiner (D3D builds one from the fog and specular states)".into());
    }
    if !fog && reads_fog(def) {
        return Err("reads the fog register".into());
    }
    for (n, m) in c.texture_modes.iter().enumerate() {
        use psh::TexMode as M;
        if matches!(
            m,
            M::BumpEnvMap | M::BumpEnvMapLum | M::Brdf | M::DotRflctSpecConst
        ) {
            return Err(format!("stage {n} texture mode {m:?} reads device state"));
        }
    }
    for (n, s) in stages.iter().enumerate().take(4) {
        if !border && sampled[n] && border_axes(s) != 0 {
            return Err(format!("stage {n} addresses the border"));
        }
    }
    Ok(())
}

/// `D3DTADDRESS_BORDER`.
const ADDRESS_BORDER: u8 = 4;

/// Whether every part of `material` in `world` can be drawn with
/// `program`, or why not: each part's section supplies every vertex
/// register the program reads (a missing one would read zero where the
/// D3D path streams the real data or binds another implementation), and
/// where the program samples the lightmap, each part has a page and
/// `page` reports whether it decoded. One part that cannot be drawn keeps
/// the whole material on the D3D path.
pub fn world_fit(
    world: &World,
    material: u16,
    program: &MaterialProgram,
    page: &dyn Fn(LightmapKey) -> Result<(), String>,
) -> Result<(), String> {
    for d in world.draws.iter().filter(|d| d.material == material) {
        part_fit(d, program.inputs, program, page)?;
    }
    Ok(())
}

/// Validate this part against the vertex classification that will draw
/// it. Two sections can use the same material with different streams.
pub fn part_fit(
    d: &WorldDraw,
    inputs: u16,
    program: &MaterialProgram,
    page: &dyn Fn(LightmapKey) -> Result<(), String>,
) -> Result<(), String> {
    const NAMES: [&str; 7] = [
        "positions",
        "texture coordinates",
        "normals",
        "binormals",
        "tangents",
        "lighting vectors",
        "lightmap coordinates",
    ];
    let missing = inputs & !d.inputs;
    if missing == crate::world::BAKED_COLOR_INPUT {
        return Err("a part has no baked vertex colours (v6)".into());
    }
    if missing != 0 {
        let n = missing.trailing_zeros() as usize;
        return Err(format!(
            "a part has no {} (v{n})",
            NAMES.get(n).unwrap_or(&"stream")
        ));
    }
    if program.samples_lightmap() {
        page(d.lightmap.ok_or("a part has no lightmap page")?)?;
    }
    Ok(())
}

thread_local! {
    /// Whether the passes this thread now compiles are a marching layer's.
    static MARCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`march_scope`]'s value until it is dropped.
pub(crate) struct MarchScope(bool);

impl Drop for MarchScope {
    fn drop(&mut self) {
        MARCH.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles mark their
/// cube reflections for the screen-space march (`shaders::psh::ssr`) when
/// `layer` is the marched one ([`crate::frame_graph::reflections::LAYER`]).
/// The marked program binds [`crate::frame_graph::reflections`]'s group 2
/// and draws the same as retail wherever the march finds nothing, so it
/// is made whatever the Reflections row is.
pub(crate) fn march_scope(layer: u8) -> MarchScope {
    MarchScope(MARCH.replace(layer == crate::frame_graph::reflections::LAYER))
}

thread_local! {
    /// Whether the passes this thread now compiles are an object's
    /// ([`probe_scope`]).
    static PROBE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`probe_scope`]'s value until it is dropped.
pub(crate) struct ProbeScope(bool);

impl Drop for ProbeScope {
    fn drop(&mut self) {
        PROBE.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles are an
/// object's (`object`): in the marched layer ([`march_scope`]) their
/// marked cube reflections fall back, where the march misses, to the live
/// environment probe (`shaders::psh::PixelOptions::ssr_probe`,
/// `crate::frame_graph::probe`). Like the march's bit, it is made
/// whatever the Reflections row is: with no probe drawn for the view (the
/// row below Full, a multiplayer game) the program is the cube's.
pub(crate) fn probe_scope(object: bool) -> ProbeScope {
    ProbeScope(PROBE.replace(object))
}

thread_local! {
    /// Whether the passes this thread now compiles are a world surface's
    /// that may lie on the view's floor mirror ([`floor_scope`]).
    static FLOOR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`floor_scope`]'s value until it is dropped.
pub(crate) struct FloorScope(bool);

impl Drop for FloorScope {
    fn drop(&mut self) {
        FLOOR.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles are a
/// world surface's, not water (`world`): in the marched layer
/// ([`march_scope`]) their marked cube reflections fall back, where the
/// march misses, to the view's floor mirror where the fragment lies on its
/// plane, then to the live environment probe, then to the cube
/// (`shaders::psh::PixelOptions::ssr_floor`, `ssr_probe`,
/// `crate::frame_graph::lake`, `crate::frame_graph::probe`). Like the
/// march's bit, it is made whatever the Reflections row is: with no mirror
/// and no probe drawn the program is the cube's.
pub(crate) fn floor_scope(world: bool) -> FloorScope {
    FloorScope(FLOOR.replace(world))
}

thread_local! {
    /// The stages of a live-cube level's layer-3 object pass whose cube
    /// reflections read the live probe ([`probe3_scope`]).
    static PROBE3: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Holds [`probe3_scope`]'s value until it is dropped.
pub(crate) struct Probe3Scope(u8);

impl Drop for Probe3Scope {
    fn drop(&mut self) {
        PROBE3.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles outside
/// the marched layer mark the cube reflections of the stages in `mask`
/// (bit `n` stage `n`: the pass's own bitmaps,
/// `object_program::probe3_stages`) to read the live environment probe
/// (`shaders::psh::PixelOptions::ssr_probe`) with no march: a
/// live-cube level's layer-3 object passes
/// (docs/engine/native-render/h1-live-reflections.md, "Stems"). The
/// marked program binds group 2; under the group of all zeros
/// ([`crate::frame_graph::reflections::no_march`], Retail) it returns the
/// cube's texel. 0 marks nothing: the program is the text it always was.
pub(crate) fn probe3_scope(mask: u8) -> Probe3Scope {
    Probe3Scope(PROBE3.replace(mask))
}

thread_local! {
    /// Whether the passes this thread now compiles are light receivers for
    /// Lighting Dynamic ([`local_shadow_scope`]).
    static LOCAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`local_shadow_scope`]'s value until it is dropped.
pub(crate) struct LocalScope(bool);

impl Drop for LocalScope {
    fn drop(&mut self) {
        LOCAL.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles take the
/// local lights' lookup where they compare a depth map
/// (`shaders::psh::PixelOptions::local_shadow`, docs/engine/native-render/lighting/dynamic-lighting.md,
/// slice 6): a light's receivers for Lighting Dynamic, compiled beside the
/// retail program ([`crate::shadow_look::compile_receiver_local`]).
pub(crate) fn local_shadow_scope() -> LocalScope {
    LocalScope(LOCAL.replace(true))
}

thread_local! {
    /// Whether the lit passes this thread now compiles draw our lightmap
    /// bundle ([`bundle_scope`]).
    static BUNDLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`bundle_scope`]'s value until it is dropped.
pub struct BundleScope(bool);

impl Drop for BundleScope {
    fn drop(&mut self) {
        BUNDLE.set(self.0);
    }
}

/// Until the result is dropped, a lit pass this thread compiles
/// ([`compile_section_lit`] and [`compile_section_rigid_lit`] with `sun`)
/// puts our lightmap bundle's light at its lightmap stage
/// (`shaders::psh::PixelOptions::lightmap_arm`,
/// docs/engine/native-render/lighting/gpu-lightmaps.md, "What layer 3
/// draws") in place of the sun split's `I + D * S`. The same program draws
/// the retail page where its group binds [`crate::bundle_world::retail`].
pub fn bundle_scope() -> BundleScope {
    BundleScope(BUNDLE.replace(true))
}

thread_local! {
    /// Whether a bundle program this thread compiles takes Dynamic's own
    /// lightmap stage ([`dynamic_light_scope`]).
    static DYNAMIC_LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`dynamic_light_scope`]'s value until it is dropped.
pub struct DynamicLightScope(bool);

impl Drop for DynamicLightScope {
    fn drop(&mut self) {
        DYNAMIC_LIGHT.set(self.0);
    }
}

/// Until the result is dropped, a lit pass compiled under [`bundle_scope`]
/// takes Lighting Dynamic's own lightmap stage
/// (`shaders::psh::PixelOptions::dynamic_light`,
/// [`crate::cluster_light`]): no lightmap page, remap or layer is read or
/// bound; the stage binds the device's cluster buffer
/// ([`crate::cluster_light::registered`]) in their place.
pub fn dynamic_light_scope() -> DynamicLightScope {
    DynamicLightScope(DYNAMIC_LIGHT.replace(true))
}

thread_local! {
    /// Whether the passes this thread now compiles supply a stage's border
    /// in the shader ([`border_scope`]).
    static BORDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`border_scope`]'s value until it is dropped.
pub(crate) struct BorderScope(bool);

impl Drop for BorderScope {
    fn drop(&mut self) {
        BORDER.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles read a
/// stage's border colour in the shader on every axis the stage addresses as
/// `BORDER` (`shaders::psh::PixelOptions::border`, the uniforms' `border`
/// the stage's `BORDERCOLOR`), as the host has no border addressing: the
/// sampler clamps to the edge. The light passes use it
/// ([`crate::light_look::compile_light`]); [`pixel_parity_with`] then does
/// not refuse the stage.
pub(crate) fn border_scope() -> BorderScope {
    BorderScope(BORDER.replace(true))
}

thread_local! {
    /// Whether the passes this thread now compiles read a projective
    /// stage's border where `w` is negative ([`behind_scope`]).
    static BEHIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`behind_scope`]'s value until it is dropped.
pub(crate) struct BehindScope(bool);

impl Drop for BehindScope {
    fn drop(&mut self) {
        BEHIND.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles read a
/// stage's border colour for a projective fetch whose `w` is negative
/// (`shaders::psh::PixelOptions::behind_clip`): a light's gel or volume
/// projects from the light, and a fragment behind it would otherwise
/// divide into the texture mirrored and be lit. The light passes use it
/// ([`crate::light_look::compile_light`]).
pub(crate) fn behind_scope() -> BehindScope {
    BehindScope(BEHIND.replace(true))
}

thread_local! {
    /// The stages (bit `n` for stage `n`) of the passes this thread now
    /// compiles that peek a target a stereo run holds as two layers
    /// ([`layered_scope`]).
    static LAYERED: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Holds [`layered_scope`]'s value until it is dropped.
pub(crate) struct LayeredScope(u8);

impl Drop for LayeredScope {
    fn drop(&mut self) {
        LAYERED.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles sample the
/// stages in `mask` (those with a texture bound) as `texture_2d_array`s at
/// the layer of the eye drawn (`shaders::psh::PixelOptions::layered`,
/// docs/engine/native-render/stereo-single-pass.md): a peek of a render
/// target. Their texture group binds `D2Array` views
/// ([`peek_dimension`]): the two-layer copy in a stereo run, the target's
/// own one-layer view (`gfx::external::SampledLevel::layers`) otherwise.
pub(crate) fn layered_scope(mask: u8) -> LayeredScope {
    LayeredScope(LAYERED.replace(mask))
}

thread_local! {
    /// The stages (bit `n` for stage `n`) of the passes this thread now
    /// compiles that fetch the world's lightmap ([`lightmap_scope`]).
    static LIGHTMAP: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Holds [`lightmap_scope`]'s value until it is dropped.
pub(crate) struct LightmapScope(u8);

impl Drop for LightmapScope {
    fn drop(&mut self) {
        LIGHTMAP.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles take the
/// stages in `mask` as the lightmap
/// (`shaders::psh::PixelOptions::bicubic`): the Lightmap Filtering row's
/// Bicubic reads them with four bilinear taps.
pub(crate) fn lightmap_scope(mask: u8) -> LightmapScope {
    LightmapScope(LIGHTMAP.replace(mask))
}

thread_local! {
    /// The stages (bit `n` for stage `n`) of the passes this thread now
    /// compiles that fetch the ocean's planar mirror ([`planar_scope`]).
    static PLANAR: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Holds [`planar_scope`]'s value until it is dropped.
pub(crate) struct PlanarScope(u8);

impl Drop for PlanarScope {
    fn drop(&mut self) {
        PLANAR.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles take the
/// stages in `mask` as the planar mirror
/// (`shaders::psh::PixelOptions::ssr_planar`): where Reflections: Full
/// marches a cube fetch of the same pass and misses, the mirror answers.
pub(crate) fn planar_scope(mask: u8) -> PlanarScope {
    PlanarScope(PLANAR.replace(mask))
}

/// The stages of `textures` that sample the ocean's planar mirror, target
/// [`PLANAR_TARGET`], as the engine textures bind it (a water pass's own
/// reflection stage).
pub(crate) fn planar_stages(textures: &[Stage; 4]) -> u8 {
    use crate::screen_look::{Bound, EngineWords, bound};
    (0..4)
        .filter(|&n| matches!(textures[n], Stage::Engine(id) if bound(id, &EngineWords::LAYER) == Bound::Target(PLANAR_TARGET)))
        .fold(0, |m, n| m | (1 << n))
}

thread_local! {
    /// The stages (bit `n` for stage `n`) of the passes this thread now
    /// compiles whose fetch is the ocean's projected mirror
    /// ([`water_fresnel_scope`]).
    static FRESNEL: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Holds [`water_fresnel_scope`]'s value until it is dropped.
pub(crate) struct FresnelScope(u8);

impl Drop for FresnelScope {
    fn drop(&mut self) {
        FRESNEL.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles take the
/// stages in `mask` as the ocean's mirror, read from the view's projected
/// mirror at the fragment's pixel (`shaders::psh::PixelOptions::water_fresnel`,
/// `shaders::psh::water_fresnel`): the ocean's Planar and Full program
/// (`crate::ocean_gpu`, docs/engine/native-render/post/graphics-options.md,
/// "The ocean's mirror").
pub(crate) fn water_fresnel_scope(mask: u8) -> FresnelScope {
    FresnelScope(FRESNEL.replace(mask))
}

/// The stages [`water_fresnel_scope`] marks on this thread now.
pub(crate) fn water_fresnel_mask() -> u8 {
    FRESNEL.get()
}

thread_local! {
    /// Whether the passes this thread now compiles are a water surface
    /// the frame graph mirrors ([`lake_scope`]).
    static LAKE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`lake_scope`]'s value until it is dropped.
pub(crate) struct LakeScope(bool);

impl Drop for LakeScope {
    fn drop(&mut self) {
        LAKE.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles are a
/// mirrored water surface's (any layer): in the marched layer
/// ([`march_scope`]) a lake's
/// (`shaders::psh::PixelOptions::ssr_mirror`, `crate::frame_graph::lake`):
/// where the march misses, the view's lake mirror answers, and the cube
/// where the view has none; in every layer its reflection image read
/// through the bump does the same ([`pool_scope`]). Like the march's bit, it is made whatever the
/// Reflections row is: with no mirror drawn the program is the cube's.
pub(crate) fn lake_scope(water: bool) -> LakeScope {
    LakeScope(LAKE.replace(water))
}

thread_local! {
    /// The stages of the passes this thread now compiles that may be a
    /// water surface's reflection image ([`pool_scope`]).
    static POOL: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Holds [`pool_scope`]'s value until it is dropped.
pub(crate) struct PoolScope(u8);

impl Drop for PoolScope {
    fn drop(&mut self) {
        POOL.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles under
/// [`lake_scope`] take the first stage in `mask` that reads its image
/// through the bump as the water's reflection
/// (`shaders::psh::PixelOptions::ssr_pool`): the march, then the view's
/// lake mirror, then the image.
pub(crate) fn pool_scope(mask: u8) -> PoolScope {
    PoolScope(POOL.replace(mask))
}

/// The stages of `textures` that may hold a water surface's reflection:
/// after the first (the bump map), an image of the tag's (a pool's
/// `water_reflection`) or the planar target [`PLANAR_TARGET`] (the sea's,
/// engine texture 19). The refraction (engine texture 20) is neither.
pub(crate) fn pool_stages(textures: &[Stage; 4]) -> u8 {
    use crate::screen_look::{Bound, EngineWords, bound};
    (1..4)
        .filter(|&n| match textures[n] {
            Stage::Bitmap { .. } => true,
            Stage::Engine(id) => bound(id, &EngineWords::LAYER) == Bound::Target(PLANAR_TARGET),
            _ => false,
        })
        .fold(0, |m, n| m | (1 << n))
}

/// The game target the ocean's reflection is drawn into (`0x15`,
/// `render_bridge::water_end::ocean::reflection::REFLECTION`).
pub(crate) const PLANAR_TARGET: u32 = 0x15;

/// The view dimension a bound texture layout declares for stage `n` of a
/// program translated with `layered`: `D2Array` for a layered stage, else
/// `dim`'s own.
pub(crate) fn peek_dimension(
    options: &shaders::psh::PixelOptions,
    n: usize,
    dim: wgpu::TextureViewDimension,
) -> wgpu::TextureViewDimension {
    if options.layered & (1 << n) != 0 { wgpu::TextureViewDimension::D2Array } else { dim }
}

thread_local! {
    /// Whether the passes this thread now compiles may draw both eyes in
    /// one multiview pass ([`stereo_scope`]).
    static STEREO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`stereo_scope`]'s value until it is dropped.
pub struct StereoScope(bool);

impl Drop for StereoScope {
    fn drop(&mut self) {
        STEREO.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles read the
/// view's registers `c[0..18]` from the eye block in their `vs_stereo`
/// entry (`shaders::vsh::VertexOptions::stereo_rows`,
/// docs/engine/native-render/stereo-single-pass.md): layer 3's world
/// sections and the objects, the stages a stereo draw records once for
/// both eyes. `vs_main` draws as it did; the program's uniforms group
/// binds the eye block ([`eye_layout`]).
pub fn stereo_scope() -> StereoScope {
    StereoScope(STEREO.replace(true))
}

/// A program's uniforms group layout entries `entries`, with the eye
/// block's where the program is a stereo one.
pub(crate) fn eye_layout(mut entries: Vec<wgpu::BindGroupLayoutEntry>, stereo: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
    if stereo {
        entries.push(crate::stereo::single_pass::eye_layout_entry());
    }
    entries
}

/// `entries` of a program's uniforms group, with the device's eye block
/// where the program is a stereo one ([`eye_layout`]).
pub(crate) fn eye_entries<'a>(
    mut entries: Vec<wgpu::BindGroupEntry<'a>>,
    eyes: Option<&'a wgpu::Buffer>,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    if let Some(eyes) = eyes {
        entries.push(wgpu::BindGroupEntry {
            binding: crate::stereo::single_pass::EYE_VIEWS_BINDING,
            resource: eyes.as_entire_binding(),
        });
    }
    entries
}

/// A program's bind group layouts: its uniforms and textures, and the
/// march's (`march`, [`crate::frame_graph::reflections::layout`]) when it
/// marches.
fn march_layouts<'a>(
    uniforms: &'a wgpu::BindGroupLayout,
    textures: &'a wgpu::BindGroupLayout,
    march: Option<&'a wgpu::BindGroupLayout>,
) -> Vec<Option<&'a wgpu::BindGroupLayout>> {
    vec![Some(uniforms), Some(textures)].into_iter().chain(march.map(Some)).collect()
}

/// What [`translate_pass`] translates: one implementation's programs,
/// what its stages hold and its instance constants.
pub(crate) struct PassParts<'a> {
    pub microcode: &'a [u8],
    pub pixel_shader: &'a [u8; tags::shader::PSDEF_SIZE],
    /// The texture each stage has bound (`None`: nothing).
    pub dims: [Option<TextureDim>; 4],
    /// Stages whose texture can be stored biased for signed channels.
    pub biased: [bool; 4],
    pub stage_states: &'a [StageStates],
    pub vertex_constants: &'a [Register],
    pub vertex_defaults: &'a [Register],
    pub alpha_test: Option<(wgpu::CompareFunction, u8)>,
    /// The `v` registers the vertex buffer supplies (bit `n`: `v<n>`);
    /// [`INPUT_MASK`] for a world vertex.
    pub provided_inputs: u16,
    /// How each supplied register arrives ([`WORLD_FETCH`] for a material
    /// program's world vertex).
    pub input_fetch: [InputFetch; 16],
    /// The fragment writes the W-buffered depth (the world's passes); a
    /// colour-only screen pass (`ZENABLE` 0) writes none.
    pub w_buffer: bool,
    /// Stages that compare a frozen depth map instead of sampling colour.
    pub shadow: [Option<psh::shadow::Shadow>; 4],
    /// The shadow stages (bit `n` for stage `n`) that compare with the
    /// Sharp edge ([`psh::PixelOptions::sharp_shadow`]); 0 is retail's.
    pub sharp_shadow: u8,
    /// The lightmap stage the live sun puts `I + D * S` in
    /// ([`psh::PixelOptions::sun_stage`]); `None` is retail's.
    pub sun_stage: Option<u8>,
    /// An object's lit pass that receives the sun's shadow
    /// ([`psh::PixelOptions::sun_receive`]); `false` is retail's.
    pub sun_receive: bool,
    /// The view constants the stage drawing the pass gives it: a program
    /// reading another is refused, named ([`ViewGiven::check`]).
    pub view: ViewGiven,
}

/// A translated pass.
pub(crate) struct Translated {
    pub wgsl: String,
    pub vertex_shader: vsh::wgsl::VertexShader,
    pub samplers: [Option<StageStates>; 4],
    pub dims: [Option<TextureDim>; 4],
    pub signed: [[bool; 4]; 4],
    pub vertex: VertexUniforms,
    pub pixel: PixelUniforms,
    /// `v<n>` read from the vertex stream (within `provided_inputs`).
    pub inputs: u16,
    pub def: PixelShaderDef,
    pub pixel_options: PixelOptions,
    /// With the layer-3 arm: its bump stage, or why the pass lights the
    /// flat normal ([`psh::bump_dot`]). `None` without the arm.
    pub arm_bump: Option<Result<u8, String>>,
}

/// The vertex program and pixel shader through `shaders`, and the uniforms
/// with the instance's constants; or why the pass stays on the D3D path.
pub(crate) fn translate_pass(p: &PassParts<'_>) -> Result<Translated, String> {
    translate_pass_with_pixel(p, psh::translate)
}

pub(crate) fn translate_pass_with_pixel(
    p: &PassParts<'_>,
    translate_pixel: fn(&PixelShaderDef, &PixelOptions) -> psh::PixelShader,
) -> Result<Translated, String> {
    translate_program(p, translate_pixel, Unsupplied::Refused)
}

/// [`translate_pass_with_pixel`] for an object pass: a vertex register the
/// streams do not supply may be read where its value reaches only outputs
/// the pixel shader ignores ([`only_dead_outputs`]).
pub(crate) fn translate_object_pass(
    p: &PassParts<'_>,
    translate_pixel: fn(&PixelShaderDef, &PixelOptions) -> psh::PixelShader,
) -> Result<Translated, String> {
    translate_program(p, translate_pixel, Unsupplied::DeadOutputs)
}

/// Where a vertex program may read a register the streams do not supply.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unsupplied {
    Refused,
    /// Into a diffuse colour the pixel shader does not read ([`only_unused_diffuse`]).
    UnusedDiffuse,
    /// Into the diffuse colour or texture coordinates the pixel shader
    /// does not read ([`only_dead_outputs`]).
    DeadOutputs,
}

/// The alpha-tested detail pass without a bump map sends only UV to
/// passthrough T2. Its combiner nevertheless uses expanded T2.b as the
/// weight for twice the fitted ambient. Preserve any authored Z output.
fn missing_ambient_weight(program: &vsh::Program, def: &PixelShaderDef) -> bool {
    use psh::{Input, InputMap, OutMap, Reg, TexMode};
    use vsh::{OutDest, OutReg};
    let c = def.decode();
    if c.texture_modes[2] != TexMode::Passthru || !c.unique_c0 || c.stages.len() != 4 {
        return false;
    }
    let alpha = c.stages[0].alpha;
    let rgb = c.stages[2].rgb;
    let xy_only = || {
        let mut mask = 0;
        for i in &program.instructions {
            if let Some(o) = i.out && o.dest == OutDest::Output(OutReg::T(2)) {
                mask |= o.mask.0;
            }
        }
        mask == 0b1100
    };
    alpha.inputs[0] == Input { reg: Reg::T(2), alpha: false, map: InputMap::ExpandNormal }
        && alpha.inputs[1].reg == Reg::Zero && alpha.inputs[1].map == InputMap::UnsignedInvert
        && alpha.output.ab == Reg::T(2) && alpha.output.map == OutMap::Identity
        && rgb.inputs[0] == Input { reg: Reg::T(2), alpha: true, map: InputMap::UnsignedIdentity }
        && rgb.inputs[1] == Input { reg: Reg::C0, alpha: false, map: InputMap::UnsignedIdentity }
        && rgb.output.ab == Reg::T(2) && rgb.output.map == OutMap::Shl1
        && xy_only()
}

fn translate_program(
    p: &PassParts<'_>,
    translate_pixel: fn(&PixelShaderDef, &PixelOptions) -> psh::PixelShader,
    allowed: Unsupplied,
) -> Result<Translated, String> {
    let program = vsh::Program::parse(p.microcode).map_err(|e| format!("vertex program: {e:?}"))?;
    p.view.check(&program)?;
    let unsupplied = program.inputs_read() & !p.provided_inputs & !defaults_mask(p.vertex_defaults);
    let def =
        PixelShaderDef::from_bytes(p.pixel_shader).map_err(|e| format!("pixel shader: {e:?}"))?;
    let dead = match allowed {
        Unsupplied::Refused => false,
        Unsupplied::UnusedDiffuse => only_unused_diffuse(&program, unsupplied, &def),
        Unsupplied::DeadOutputs => only_dead_outputs(&program, unsupplied, &def),
    };
    if unsupplied != 0 && !dead {
        return Err(format!(
            "vertex program reads registers we do not supply ({unsupplied:#06x})"
        ));
    }
    let mut vs = vsh::translate(
        &program,
        &VertexOptions {
            provided_inputs: p.provided_inputs,
            input_fetch: p.input_fetch,
            stereo_rows: if STEREO.get() { VIEW_CONSTANTS as u8 } else { 0 },
            // Dynamic's stage (either program) shades with the smooth normal.
            world_normal: BUNDLE.get() && p.sun_stage.is_some(),
            ..Default::default()
        },
    )
    .map_err(|e| format!("vertex program: {e:?}"))?;
    let samplers: [Option<StageStates>; 4] =
        std::array::from_fn(|n| p.stage_states.get(n).copied());
    // A live-cube level's layer-3 cube reflections ([`probe3_scope`]): the
    // probe, no march (the early rows hold no steps).
    let probe3 = if MARCH.get() { 0 } else { psh::ssr::reflection_stages(&def, p.dims) & PROBE3.get() };
    let mut options = PixelOptions {
        texture_dims: p.dims,
        // The game's world is W-buffered (docs/engine/native-render/native-renderer.md).
        w_buffer: p.w_buffer,
        alpha_test: p.alpha_test.map(|(f, _)| alpha_func(f)),
        shadow: p.shadow,
        sharp_shadow: p.sharp_shadow,
        // Under [`bundle_scope`] the lit stage draws the bundle instead.
        sun_stage: if BUNDLE.get() { None } else { p.sun_stage },
        // Its bump and dot are found below, once the stages' signs are known.
        lightmap_arm: if BUNDLE.get() { p.sun_stage.map(|stage| psh::LightmapArm { stage, bump: None, dot: None }) } else { None },
        dynamic_light: BUNDLE.get() && DYNAMIC_LIGHT.get() && p.sun_stage.is_some(),
        // Every bundle program holds Dynamic's own stage as a branch the
        // Dynamic groups' draw block turns on ([`crate::cluster_light`]):
        // one program draws every Lighting value.
        dynamic_branch: BUNDLE.get() && !DYNAMIC_LIGHT.get() && p.sun_stage.is_some(),
        sun_receive: p.sun_receive,
        fitted_ambient_weight: p.sun_receive && p.alpha_test.is_some() && missing_ambient_weight(&program, &def),
        local_shadow: LOCAL.get(),
        // A pass compiled in a marching layer ([`march_scope`]) marches
        // the view's copies for its reflections.
        ssr: if MARCH.get() { psh::ssr::reflection_stages(&def, p.dims) } else { probe3 },
        ssr_planar: if MARCH.get() { PLANAR.get() } else { 0 },
        // A water pass the frame graph mirrors ([`lake_scope`]) falls back
        // to the view's lake mirror.
        ssr_mirror: MARCH.get() && LAKE.get(),
        // A water pass the frame graph mirrors, in any layer: its
        // reflection image read through the bump takes the march and the
        // lake mirror first.
        ssr_pool: if LAKE.get() { psh::ssr::pool_stage(&def, p.dims, POOL.get()) } else { 0 },
        // An object's pass in the marching layer ([`probe_scope`]) falls
        // back to the live environment probe.
        ssr_probe: (MARCH.get() && (PROBE.get() || FLOOR.get())) || probe3 != 0,
        // A world surface in the marching layer ([`floor_scope`]) reads the
        // view's floor mirror before the probe.
        ssr_floor: MARCH.get() && FLOOR.get(),
        // The ocean's projected mirror program ([`water_fresnel_scope`]).
        water_fresnel: (0..4).filter(|&n| p.dims[n].is_some()).fold(0, |m, n| m | (FRESNEL.get() & (1 << n))),
        layered: (0..4).filter(|&n| p.dims[n] == Some(psh::TextureDim::D2)).fold(0, |m, n| m | (LAYERED.get() & (1 << n))),
        bicubic: (0..4).filter(|&n| p.dims[n] == Some(psh::TextureDim::D2)).fold(0, |m, n| m | (LIGHTMAP.get() & (1 << n))),
        // A shader a material look names (`crate::material_look`).
        shine: crate::material_look::scoped().filter(|k| !k.is_neutral()),
        ..Default::default()
    };
    let mut signed = [[false; 4]; 4];
    for (n, s) in samplers.iter().enumerate() {
        // Behind the projector needs no sampler state: any bound stage.
        if BEHIND.get() && p.dims[n].is_some() {
            options.behind_clip |= 1 << n;
        }
        let Some(s) = s else { continue };
        let sign = psh::bits::color_sign(s.color_sign);
        if sign != 0 {
            if !p.biased[n] {
                return Err(format!(
                    "stage {n} reads signed channels of a texture not stored biased"
                ));
            }
            options.color_sign[n] = sign;
            signed[n] = signed_channels(s.color_sign);
        }
        options.alpha_kill[n] = s.alpha_kill != 0;
        if BORDER.get() && p.dims[n].is_some() {
            options.border[n] = border_axes(s);
        }
    }
    // The arm lights the bump normal where the pass's bump term is a
    // replaceable dot with the lighting vector, else the flat normal.
    let arm_bump = match options.lightmap_arm {
        // Dynamic's stage lights the geometric normal: no bump dot to replace.
        Some(_) if options.dynamic_light => None,
        Some(arm) => {
            let found = arm_bump_dot(&program, &def, p, &options, arm.stage);
            if let Ok(f) = &found {
                options.lightmap_arm = Some(psh::LightmapArm { bump: Some(f.bump), dot: Some(f.dot), ..arm });
            }
            Some(found.map(|f| f.bump))
        }
        None => None,
    };
    let ps = translate_pixel(&def, &options);
    if !ps.warnings.is_empty() {
        return Err(format!("pixel shader: {}", ps.warnings.join("; ")));
    }
    for (n, d) in ps.textures.iter().enumerate() {
        match (d, p.dims[n]) {
            (None, _) => {}
            (Some(_), None) => return Err(format!("stage {n} is sampled with nothing bound")),
            (Some(d), Some(bound)) if *d != bound => {
                return Err(format!("stage {n} is fetched as {d:?}, bound {bound:?}"));
            }
            _ => {}
        }
    }
    let mut wgsl = shaders::link(&vs, &ps).map_err(|e| e.to_string())?;
    // A stereo program's fragment too reads its eye (the sun's block):
    // `fs_stereo` beside the vertex entry, or no stereo program at all.
    if let Some(entry) = vs.stereo_entry.as_mut() {
        match stereo_fragment(&wgsl) {
            Some((mono, stereo)) => {
                wgsl = mono;
                entry.push_str(&stereo);
            }
            None => vs.stereo_entry = None,
        }
    }
    let mut vertex = VertexUniforms::default();
    vertex.constants[TEXCOORD_DECOMPRESSION] = [1.0, 1.0, 0.0, 0.0];
    vertex.constants[POSITION_DECOMPRESSION] = [1.0; 4];
    vertex.constants[POSITION_DECOMPRESSION + 1] = [0.0; 4];
    // The vertices are already placed: the model rows are the identity
    // (clusters never upload them; a program that reads them gets these).
    vertex.constants[MODEL_ROWS..MODEL_ROWS + 3].copy_from_slice(&[
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);
    for r in p.vertex_constants {
        put(&mut vertex.constants, r);
    }
    for r in p.vertex_defaults {
        put(&mut vertex.defaults, r);
    }
    let (c0, c1) = def.embedded_constants();
    // `D3DTSS_MIPMAPLODBIAS`, applied in the shader as the D3D path does
    // (a wgpu sampler has no bias).
    let mut pixel = PixelUniforms {
        c0,
        c1,
        lod_bias: lod_bias(samplers),
        border: std::array::from_fn(|n| match samplers[n] {
            Some(s) if options.border[n] != 0 => psh::argb(s.border_color),
            _ => [0.0; 4],
        }),
        ..Default::default()
    };
    if let Some((_, reference)) = p.alpha_test {
        // Compared with the alpha rounded to 1/255 (`xps.alpha_ref.x`).
        pixel.alpha_ref = [f32::from(reference), 0.0, 0.0, 0.0];
    }
    let inputs = program.inputs_read() & p.provided_inputs;
    Ok(Translated {
        wgsl,
        vertex_shader: vs,
        samplers,
        dims: ps.textures,
        signed,
        vertex,
        pixel,
        inputs,
        def,
        pixel_options: options,
        arm_bump,
    })
}

/// Each pass family (`spas` tag and implementation) the layer-3 arm has
/// compiled, and whether it lit the bump normal.
static ARM_FAMILIES: std::sync::Mutex<std::collections::BTreeMap<(u32, usize), bool>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Logs once per pass family whether the arm lights its bump normal
/// ([`Translated::arm_bump`]), with the running count.
fn note_arm_bump(look: &PassLook, found: &Result<u8, String>) {
    let (bumped, total) = {
        let mut all = ARM_FAMILIES.lock().unwrap_or_else(|e| e.into_inner());
        if all.insert((look.pass.0, look.implementation), found.is_ok()).is_some() {
            return;
        }
        (all.values().filter(|b| **b).count(), all.len())
    };
    let family = format!("pass {:#010x} implementation {}", look.pass.0, look.implementation);
    match found {
        Ok(stage) => logging::info!(
            target: "native_render",
            "lightmap arm: {family}: the bump at stage {stage} is lit at its normal ({bumped} of {total} pass families)"
        ),
        Err(why) => logging::info!(
            target: "native_render",
            "lightmap arm: {family}: lit on the flat normal, {why} ({bumped} of {total} pass families take the bump)"
        ),
    }
}

/// How many pass families the layer-3 arm has compiled this run, and how
/// many of them light the bump normal: `(bumped, total)`.
pub fn arm_bump_families() -> (usize, usize) {
    let all = ARM_FAMILIES.lock().unwrap_or_else(|e| e.into_inner());
    (all.values().filter(|b| **b).count(), all.len())
}

/// The world vertex's lighting vector register ([`INPUTS`]: `v5`).
pub const LIGHTING_VECTOR_INPUT: u8 = 5;

/// The pixel registers a world program carries the lighting vector `v5` in
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "What layer 3
/// draws"): the colours (`oD0`/`oB0` as `v0`, `oD1`/`oB1` as `v1`) and the
/// coordinates its value reaches of a `passthru` stage (the vector) and of
/// a cube stage (the vector normalized: `old_lightmap_tangentspace` fetches
/// the normalization cube at it).
pub(crate) fn lighting_vector_registers(
    program: &vsh::Program,
    provided_inputs: u16,
    def: &PixelShaderDef,
) -> Result<Vec<psh::Reg>, String> {
    if provided_inputs != INPUT_MASK {
        return Err("not a world vertex".into());
    }
    let from_vector = |r: vsh::SrcReg| matches!(r, vsh::SrcReg::Input(LIGHTING_VECTOR_INPUT)).then_some(LIGHTING_VECTOR_INPUT);
    if live_source_read(program, from_vector, |_| true).is_some() {
        return Err("the lighting vector reaches the position, an address or a constant".into());
    }
    let reaches = |out: &[vsh::OutReg]| live_source_read(program, from_vector, |o| !out.contains(&o)).is_some();
    let modes = def.decode().texture_modes;
    let mut regs = Vec::new();
    if reaches(&[vsh::OutReg::D0, vsh::OutReg::B0]) {
        regs.push(psh::Reg::V0);
    }
    if reaches(&[vsh::OutReg::D1, vsh::OutReg::B1]) {
        regs.push(psh::Reg::V1);
    }
    for k in 0..4u8 {
        let direction = matches!(modes[usize::from(k)], psh::TexMode::Passthru | psh::TexMode::Cubemap);
        if direction && reaches(&[vsh::OutReg::T(k)]) {
            regs.push(psh::Reg::T(k));
        }
    }
    if regs.is_empty() {
        return Err("no interpolant carries the lighting vector".into());
    }
    Ok(regs)
}

/// [`psh::bump_dot`], else [`psh::bump_offset`] (the retail lit passes'
/// form), for a pass compiled with the arm at `stage`: its bump stage
/// must be bound as a 2D texture.
fn arm_bump_dot(
    program: &vsh::Program,
    def: &PixelShaderDef,
    p: &PassParts<'_>,
    options: &PixelOptions,
    stage: u8,
) -> Result<psh::BumpDot, String> {
    let vector = lighting_vector_registers(program, p.provided_inputs, def)?;
    let rgb = psh::bits::SIGN_R | psh::bits::SIGN_G | psh::bits::SIGN_B;
    let signed = (0..4).filter(|&n| options.color_sign[n] & rgb == rgb).fold(0u8, |m, n| m | (1 << n));
    let found = psh::bump_dot(def, stage, &vector, signed)
        .or_else(|dot| psh::bump_offset(def, stage, &vector, signed).map_err(|offset| format!("{dot}; as an offset, {offset}")))?;
    if p.dims[usize::from(found.bump)] != Some(TextureDim::D2) {
        return Err(format!("the bump stage {} is not bound as a 2D texture", found.bump));
    }
    Ok(found)
}

/// A linked stereo program's fragment as two entry points
/// (docs/engine/native-render/stereo-single-pass.md): the module with
/// `fs_main` a thin entry over `xps_fragment`, and the text of `fs_stereo`
/// (appended where the device draws multiview) which sets `xps_eye` from
/// `@builtin(view_index)` first, for the sun's block to read its eye's
/// rows. `None` when the module has no `fs_main` of the translator's.
pub(crate) fn stereo_fragment(wgsl: &str) -> Option<(String, String)> {
    const HEAD: &str = "@fragment\nfn fs_main(v: XboxVaryings, @builtin(front_facing) front: bool) -> ";
    // The entry's return type, and the helper's (a plain function's
    // result carries no `@location`).
    let (ret, plain) = [("XpsOut", "XpsOut"), ("@location(0) vec4f", "vec4f")]
        .into_iter()
        .find(|(ret, _)| wgsl.contains(&format!("{HEAD}{ret} {{")))?;
    let mono = wgsl.replacen(&format!("{HEAD}{ret} {{"), &format!("fn xps_fragment(v: XboxVaryings, front: bool) -> {plain} {{"), 1);
    let entry = |name: &str, view: &str, set: &str| {
        format!("\n@fragment\nfn {name}(v: XboxVaryings, @builtin(front_facing) front: bool{view}) -> {ret} {{\n{set}    return xps_fragment(v, front);\n}}\n")
    };
    let set = if wgsl.contains("var<private> xps_eye") { "    xps_eye = view;\n" } else { "" };
    Some((format!("{mono}{}", entry("fs_main", "", "")), entry("fs_stereo", ", @builtin(view_index) view: u32", set)))
}

/// The layer-1 vertex program can forward an unstreamed immediate register
/// to oD0 even when the pixel program only samples textures. The texture
/// units read oT and earlier stages, and only a combiner can consume
/// diffuse. A missing input reaching any other output stays live.
fn only_unused_diffuse(program: &vsh::Program, missing: u16, def: &PixelShaderDef) -> bool {
    diffuse_unread(def)
        && live_source_read(
            program,
            |reg| match reg {
                vsh::SrcReg::Input(n) if missing & (1 << n) != 0 => Some(n),
                _ => None,
            },
            |out| out == vsh::OutReg::D0,
        ).is_none()
}

/// Whether the pixel shader leaves the diffuse colour unread: an explicit
/// final combiner, defined texture modes and no combiner input of `v0`
/// before a stage writes it ([`combiner_reads_interpolant`]).
/// No NV2A texture mode reads the diffuse interpolant: each reads its own
/// `oT` (and, for the dot, dependent and bump modes, earlier stages'
/// results and coordinates), as `psh::wgsl` translates them. So a cube
/// or dot stage leaves `oD0` as unread as a plain fetch does; the sky's
/// `transparent_generic_reflection` pass fetches a cube on stage 0
/// (docs/engine/native-render/objects/native-objects.md, "The sky's vertex colours").
fn diffuse_unread(def: &PixelShaderDef) -> bool {
    let c = def.decode();
    c.final_combiner.is_some()
        && c.texture_modes.iter().all(|m| !matches!(m, psh::TexMode::Reserved(_)))
        && !combiner_reads_interpolant(&c, psh::Reg::V0)
}

/// Whether the `missing` registers reach only outputs the pixel shader
/// ignores: the diffuse colour where [`diffuse_unread`], and the
/// coordinates of [`dead_texcoords`]. The stencil and transparent object
/// programs copy the vertex colours `v10`, `v11` into `oD0` whether or not
/// the pass reads it, and the object streams supply neither.
fn only_dead_outputs(program: &vsh::Program, missing: u16, def: &PixelShaderDef) -> bool {
    let diffuse = diffuse_unread(def);
    let dead = dead_texcoords_of(def);
    live_source_read(
        program,
        |reg| match reg {
            vsh::SrcReg::Input(n) if missing & (1 << n) != 0 => Some(n),
            _ => None,
        },
        |out| match out {
            vsh::OutReg::D0 => diffuse,
            vsh::OutReg::T(k) => dead.get(usize::from(k)) == Some(&true),
            _ => false,
        },
    ).is_none()
}

/// Each stage's `D3DTSS_MIPMAPLODBIAS` (f32 bits), zero when not finite,
/// as the guest passes it (the shader clamps it to the NV2A's range).
pub fn lod_bias(samplers: [Option<StageStates>; 4]) -> [f32; 4] {
    samplers.map(|s| {
        let b = s.map_or(0.0, |s| f32::from_bits(s.mip_lod_bias));
        if b.is_finite() { b } else { 0.0 }
    })
}

pub(crate) fn alpha_func(f: wgpu::CompareFunction) -> psh::AlphaFunc {
    use wgpu::CompareFunction as C;
    match f {
        C::Never => psh::AlphaFunc::Never,
        C::Less => psh::AlphaFunc::Less,
        C::Equal => psh::AlphaFunc::Equal,
        C::LessEqual => psh::AlphaFunc::LessEqual,
        C::Greater => psh::AlphaFunc::Greater,
        C::NotEqual => psh::AlphaFunc::NotEqual,
        C::GreaterEqual => psh::AlphaFunc::GreaterEqual,
        C::Always => psh::AlphaFunc::Always,
    }
}

/// The channels (R, G, B, A) a `D3DTSS_COLORSIGN` value reads as signed
/// (`D3DTSIGN_ASIGNED` is bit 28, `RSIGNED` 29, `GSIGNED` 30, `BSIGNED` 31;
/// as `gfx::texture::DecodeOptions::with_color_sign`).
pub fn signed_channels(color_sign: u32) -> [bool; 4] {
    let bit = |n: u32| color_sign >> n & 1 != 0;
    [bit(29), bit(30), bit(31), bit(28)]
}

/// A cull mode and the winding that faces front, as `gfx`'s
/// `primitive_state` gives them for `CULLMODE` and `FRONTFACE`.
pub type Cull = (Option<wgpu::Face>, wgpu::FrontFace);

/// The cull the device holds when the native world pass is asked for (the
/// layer-3 call), for the passes that do not set `CULLMODE` and inherit it
/// ([`MaterialProgram::inherits_cull`]), and which draws take it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InheritedCull {
    /// `None`: not known; such passes cull nothing.
    pub device: Option<Cull>,
    /// The placements' rigid draws take it (as the D3D path's draws of a
    /// placement do).
    pub placements: bool,
    /// The clusters' draws take it (03a's 02000: 81 cluster pixels on a
    /// curb went with it, nothing else changed).
    pub clusters: bool,
    /// The draws are a planar mirror's (`frame_graph::mirror::turned`):
    /// the camera's basis is mirrored, so every culled pass's winding
    /// turns, the inherited cull's and a pass's own ([`InheritedCull::pass`]).
    pub turned: bool,
    /// The draws replay the view into another target (a mirror or a probe
    /// face, `frame_graph::mirror::Replay`) without the view's earlier
    /// layers, whose depth a pass testing `Equal` draws on: such a pass lays
    /// its own ([`InheritedCull::replay_state`]).
    pub replay: bool,
}

impl InheritedCull {
    /// The cull a program's draws of a cluster (`cluster`) or placement
    /// take: the device's where the program inherits it and those draws
    /// take it, otherwise its pass's own (`None`).
    pub fn of(&self, inherits: bool, cluster: bool) -> Option<Cull> {
        let takes = if cluster {
            self.clusters
        } else {
            self.placements
        };
        if inherits && takes { self.device } else { None }
    }

    /// The cull a pass in `state` draws a cluster (`cluster`) or placement
    /// with: [`InheritedCull::of`], with the winding turned
    /// ([`reversed_winding`]) when the draws are a mirror's
    /// ([`InheritedCull::turned`]). A pass that sets its own `CULLMODE`
    /// turns too: left as it is, a mirror drew its back faces, the world
    /// inside out (05a's temple pool showed the courtyard's grass from
    /// below, its parallax running the wrong way).
    pub fn pass(&self, state: Option<&PassState>, inherits: bool, cluster: bool) -> Option<Cull> {
        let cull = self.of(inherits, cluster);
        if self.turned { reversed_winding(state, cull) } else { cull }
    }

    /// The state a pass in `state` draws with: its own, or under a replay
    /// ([`InheritedCull::replay`]) one that tests `Equal` against an earlier
    /// layer's depth tested `LessEqual`, written where it replaces the colour
    /// (no blend). A replay draws no earlier layer, so an `Equal` pass
    /// there matched the cleared far plane and drew nothing: a Halo 1
    /// level's world was missing from its probe faces, the creek's water
    /// reflecting black.
    pub fn replay_state(&self, state: Option<&PassState>) -> Option<PassState> {
        let s = state.filter(|s| self.replay && s.depth_compare == wgpu::CompareFunction::Equal)?;
        Some(PassState { depth_compare: wgpu::CompareFunction::LessEqual, depth_write: s.depth_write || s.blend.is_none(), ..*s })
    }
}

/// The primitive and the depth write and compare a program's pipeline
/// draws with ([`described_pipeline`]): its pass's state, or the opaque
/// world's (a triangle list, no cull, `LessEqual` and write), with `cull`
/// over its cull and winding ([`InheritedCull::of`]). No depth bias: the
/// polygon offset is the fragment's (`PixelUniforms::depth`).
pub fn pipeline_state(
    state: Option<&PassState>,
    cull: Option<Cull>,
) -> (wgpu::PrimitiveState, (bool, wgpu::CompareFunction)) {
    let mut primitive = state.map_or(
        wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        |s| s.primitive,
    );
    if let Some((cull_mode, front_face)) = cull {
        primitive.cull_mode = cull_mode;
        primitive.front_face = front_face;
    }
    let depth = state.map_or((true, wgpu::CompareFunction::LessEqual), |s| {
        (s.depth_write, s.depth_compare)
    });
    (primitive, depth)
}

/// `cull` (over `state`'s own, as [`pipeline_state`] takes them) with the
/// winding that faces front reversed, for a draw whose triangles wind the
/// other way round than the native index buffer holds them: an odd-start
/// sub-strip of a visible subpart (`crate::subpart_map`). A pass that
/// culls nothing keeps `cull`.
pub fn reversed_winding(state: Option<&PassState>, cull: Option<Cull>) -> Option<Cull> {
    let (primitive, _) = pipeline_state(state, cull);
    let Some(face) = primitive.cull_mode else { return cull };
    let front = match primitive.front_face {
        wgpu::FrontFace::Ccw => wgpu::FrontFace::Cw,
        wgpu::FrontFace::Cw => wgpu::FrontFace::Ccw,
    };
    Some((Some(face), front))
}

/// What an image is uploaded as on a device that takes BC textures
/// (`bc`) or not ([`crate::gpu::texture`]): format, size, levels and an
/// FNV-1a hash of level 0's bytes.
pub fn describe_image(image: &Image, bc: bool) -> String {
    let (format, level0, levels) = match &image.blocks {
        Some(b) if bc => (format!("{:?}", b.format), &b.levels[0], b.levels.len()),
        _ => ("Rgba8Unorm".to_string(), &image.rgba, 1 + image.mips.len()),
    };
    let hash = level0.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!(
        "{format} {}x{} levels {levels} level 0 {hash:016x}",
        image.width, image.height
    )
}

/// Stores the signed channels of an RGBA8 image as `s + 128`, so that
/// filtering interpolates signed values (`shaders::psh::PixelOptions::color_sign`).
pub fn bias_signed(image: &mut Image, signed: [bool; 4]) {
    if signed.iter().any(|&s| s) {
        // BC blocks no longer represent the biased channels.
        image.edit_rgba(|rgba, mips| bias_levels(rgba, mips, signed));
    }
}

/// A cube or volume stage's texture, its signed channels stored biased
/// as [`bias_signed`] stores a 2D image's: what a structure layer's and
/// an object program's layered stage binds.
pub(crate) fn layered_stage_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &crate::light_gpu::LayeredImage,
    signed: [bool; 4],
    label: &str,
) -> wgpu::TextureView {
    if !signed.iter().any(|&s| s) {
        return crate::light_gpu::layered_texture(device, queue, image, label);
    }
    let mut pixels = image.clone();
    bias_levels(&mut pixels.rgba, &mut pixels.mips, signed);
    crate::light_gpu::layered_texture(device, queue, &pixels, label)
}

fn bias_levels(rgba: &mut [u8], mips: &mut [Vec<u8>], signed: [bool; 4]) {
    let flip = signed.map(|s| if s { 0x80 } else { 0 });
    for level in std::iter::once(rgba).chain(mips.iter_mut().map(Vec::as_mut_slice)) {
        for px in level.chunks_exact_mut(4) {
            for (b, f) in px.iter_mut().zip(flip) {
                *b ^= f;
            }
        }
    }
}

/// Bit `n` for each `v<n>` the pass itself sets before its draws
/// (`SET_VERTEX_DATA4F_M`, `0x00018e3b`, a whole register): the D3D path
/// reads those for any input the vertex layout does not stream. The
/// translated program reads them from `xvs.defaults[n]`, which
/// [`compile_pass`] fills from the same registers; the inputs a
/// [`WorldVertex`] supplies still come from the vertex.
pub fn defaults_mask(defaults: &[Register]) -> u16 {
    defaults
        .iter()
        .filter(|r| r.index < 16 && r.written == 0xf)
        .fold(0, |m, r| m | 1 << r.index)
}

/// Writes the components `r` writes into its register of `regs`.
pub(crate) fn put(regs: &mut [[f32; 4]], r: &Register) {
    let Some(reg) = regs.get_mut(usize::from(r.index)) else {
        return;
    };
    for k in 0..4 {
        if r.written & (1 << k) != 0 {
            reg[k] = r.value[k];
        }
    }
}

/// One frame's view of the target: the constants the device gave the pass
/// and the target's sizes and depth scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewInputs {
    /// The frame walker supplied an eye projection for this draw.
    pub eye_view: bool,
    pub constants: [[f32; 4]; VIEW_CONSTANTS],
    /// Guest pixels and this copy's texels.
    pub guest_size: (u32, u32),
    pub size: (u32, u32),
    pub z_scale: f32,
    /// The W-buffer's clip range in depth units and whether out-of-range
    /// depth is clamped rather than culled, as the device holds them when
    /// the pass is issued (`SET_CLIP_MIN`/`MAX`,
    /// `D3DRS_DEPTHCLIPCONTROL`), what the D3D path draws the layer's
    /// draws with. `None`: the whole range, culled.
    pub w_clip: Option<([f32; 2], bool)>,
}

impl ViewInputs {
    /// The view a game-free host (the editor) gives the translated passes
    /// for `camera` drawing a `size` target at the guest's own size, in
    /// the layout the game uploads before a view's draws
    /// (docs/engine/native-render/world/native-world.md, "What a world pass reads"):
    ///
    /// - `c[0..3]`: the view-projection rows (`dph` with the world
    ///   position), scaled by `zs / far` so the clip `w` is the view depth
    ///   in W-buffer units, as the game's own (docs/graphics/
    ///   occlusion-culling.md, "The W scale"; `zs` D24's full scale). The
    ///   z row is the w row: W-buffered, the depth is `w` and z only
    ///   clips, from `w` (`shaders::vsh` `xvs_fixup`).
    /// - `c[5].w` 0.5, the scale that packs a unit vector into a colour.
    /// - `c[10]`, `c[11]`: the viewport scale and offset from clip x, y
    ///   over w to guest pixels, y down, as the game view's
    ///   ([`viewport_constants`] for the viewport `(0, 0, size)`: the
    ///   depth scale, and the half pixel).
    /// - The rest 0 and not given ([`CAMERA_GIVEN`]): `c[4]`, `c[5].xyz`,
    ///   `c[6]`, `c[7..9]`, are not given
    ///   on a camera alone; a game view gives them
    ///   ([`ViewInputs::with_game_view_block`], [`game_view_block`])
    ///   and the fog ramps at `c[12..17]` (`0x00025a10`) from its fog
    ///   block ([`ViewInputs::with_view_fog`]; [`GAME_VIEW_GIVEN`]). A
    ///   pass whose vertex program reads one the caller does not give is
    ///   refused ([`ungiven_view_read`]), not drawn with the zeros.
    ///
    /// The clip range is the game's, `[near / far, 1] · zs`, culled.
    pub fn from_camera(camera: &crate::camera::RenderCamera, size: (u32, u32)) -> Self {
        let zs = crate::camera::D24_SCALE;
        let vp = camera.view_projection();
        let s = zs / camera.far;
        // `vp` is by columns: clip row `i` is `vp[j][i]` over `j`.
        let row = |i: usize| std::array::from_fn(|j| vp[j][i] * s);
        let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
        constants[0] = row(0);
        constants[1] = row(1);
        constants[2] = row(3);
        constants[3] = row(3);
        constants[5] = [0.0, 0.0, 0.0, 0.5];
        let [_, _, c10, c11] = viewport_constants([0, 0, size.1 as i16, size.0 as i16]);
        constants[10] = c10;
        constants[11] = c11;
        let near = (camera.near / camera.far * zs).clamp(0.0, zs);
        Self {
            constants,
            guest_size: size,
            size,
            z_scale: zs,
            eye_view: false,
            w_clip: Some(([near, zs], false)),
        }
    }
}

impl ViewInputs {
    /// These inputs with `c[4..11]` of the view setup's one upload for
    /// `camera` (`0x00012fa0`, `0x003f7330` at `0x000132bb`;
    /// [`game_view_block`]): the view basis, the eye position and the
    /// viewport mapping, as the frame graph gives a game view's stages
    /// (`frame_graph::view_inputs`). With [`Self::with_view_fog`] a
    /// game-free host (the editor) gives every view register a game view
    /// does ([`GAME_VIEW_GIVEN`]).
    pub fn with_game_view_block(mut self, camera: &crate::camera::RenderCamera) -> Self {
        set_game_view_block(&mut self.constants, camera);
        self
    }

    /// These inputs with the fog ramps `c[12..17]` that `0x00025a10`
    /// makes from `fog` for `camera` (`frame_scene::ViewFog::constants`,
    /// the camera's position and forward), as a game view's setup uploads
    /// them before its draws ([`GAME_VIEW_GIVEN`]).
    pub fn with_view_fog(mut self, fog: &ViewFog, camera: &crate::camera::RenderCamera) -> Self {
        let first = frame_scene::view_fog::FIRST;
        let ramps = fog.constants(camera.position, camera.forward);
        self.constants[first..first + frame_scene::view_fog::REGISTERS].copy_from_slice(&ramps);
        self
    }
}

/// The view constants' components [`ViewInputs::from_camera`] gives, as
/// a mask per register (bit `k` component `k`, x first): all of
/// `c[0..3]`; `c[5].w`; all of `c[10]` and `c[11]`, which are the game
/// view's ([`viewport_constants`]).
pub const CAMERA_GIVEN: [u8; VIEW_CONSTANTS] = {
    let mut given = [0u8; VIEW_CONSTANTS];
    given[0] = 0xf;
    given[1] = 0xf;
    given[2] = 0xf;
    given[3] = 0xf;
    given[5] = 0b1000;
    given[10] = 0xf;
    given[11] = 0xf;
    given
};

/// The fog block words and the sky fog a game-free host builds them from
/// (`frame_scene::ViewFog::of_sky`).
pub use frame_scene::{SkyFog, ViewFog};

/// The view constants' components a game view gives its stages
/// (`frame_graph::view_inputs`): all of `c[0..17]`, as the view setup
/// `0x000132d0` uploads them before the view's draws. `c[0..11]` are
/// `0x00012fa0`'s one upload (`0x003f7330` at `0x000132bb`, ECX 0, 48
/// words; [`game_view_block`]), `c[12..17]` the fog ramps `0x00025a10`
/// uploads, which the frame graph makes from the view's fog block and its
/// camera as drawn ([`frame_scene::ViewFog`]).
///
/// No later upload of a view's draws writes these registers but the
/// first person's depth toggle (`c[0..3]`, `0x00012d50`, which the object
/// stage models: `object_program_gpu::with_aux_depth`) and the particle
/// draw's `c[15]` (`0x00174f80`, `0x00025ca0`; the particle stage draws
/// with its own WGSL). The other constant uploads (`0x003f7330`,
/// `0x003f7230`, `0x003f7410`, `0x003f71d0`, `0x003f7280`) start at
/// `c[18]` or above (docs/engine/native-render/world/native-world.md, "What a world pass
/// reads").
pub const GAME_VIEW_GIVEN: [u8; VIEW_CONSTANTS] = [0xf; VIEW_CONSTANTS];

/// What a screen pass's program is given of the view: nothing. The
/// strips draw with the uniforms' surface alone
/// (`screen_gpu::screen_vertex`).
pub const SCREEN_GIVEN: [u8; VIEW_CONSTANTS] = [0; VIEW_CONSTANTS];

/// What a shadow caster's program is given of the view (the lights
/// glue's `caster_view`): the game view's, but `c[10]`, `c[11]` the
/// map's own viewport ([`viewport_constants`], every lane). The game
/// view's window mapping `c[8]`, `c[9]` is not the map's and is not
/// given.
pub const SHADOW_CASTER_GIVEN: [u8; VIEW_CONSTANTS] = {
    let mut given = GAME_VIEW_GIVEN;
    given[8] = 0;
    given[9] = 0;
    given
};

/// The view constants a stage's programs are given, and the stage's
/// name. A program that reads a component outside `mask` is refused at load
/// with both named ([`ViewGiven::check`]), so nothing draws from a zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewGiven {
    pub stage: &'static str,
    pub mask: [u8; VIEW_CONSTANTS],
}

impl ViewGiven {
    /// A stage drawn in a game view ([`GAME_VIEW_GIVEN`]).
    pub const fn game_view(stage: &'static str) -> Self {
        Self {
            stage,
            mask: GAME_VIEW_GIVEN,
        }
    }

    /// Refuses, naming the stage and the component, when `program` reads
    /// a view component the stage is not given ([`ungiven_read`]).
    pub fn check(&self, program: &vsh::Program) -> Result<(), String> {
        match ungiven_read(program, &self.mask) {
            Some(why) => Err(format!("{}: {why}", self.stage)),
            None => Ok(()),
        }
    }
}

/// `[0x0045dbdc]`: the least length `0x0002fd90` divides a vector by.
const LEAST_LENGTH: f32 = 1.0e-4;

/// `v` normalised as `0x0002fd90` does it: the squares summed z, y, x in
/// double precision (x87 control `0x027f`) and rooted; `v` as it is when
/// the root, still double, is under 1e-4 (`fcomip; ja`), else each lane
/// times `1 / root` in single, the root stored to single first.
fn unit(v: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = v.map(f64::from);
    let root = ((z * z + y * y) + x * x).sqrt();
    if f64::from(LEAST_LENGTH) > root.abs() {
        return v;
    }
    let r = 1.0 / root as f32;
    v.map(|k| r * k)
}

/// The view's basis `0x0002fd90` stores in the view-to-world matrix of
/// the projection (`0x004b9e14 + 0x38`, `+0x44`, `+0x50`, the view's
/// `+0xc4` the view setup uploads to `c[4..6].xyz`) from the camera's
/// forward `f` and up `u`, single precision but the roots ([`unit`]):
/// `a = f × u` (right), `b = a × f` with `a` not yet normalised (up),
/// `c = 0 - f` (back), each normalised.
pub fn view_basis(forward: [f32; 3], up: [f32; 3]) -> [[f32; 3]; 3] {
    let ([f0, f1, f2], [u0, u1, u2]) = (forward, up);
    let a = [u2 * f1 - u1 * f2, f2 * u0 - u2 * f0, u1 * f0 - f1 * u0];
    let b = [
        f2 * a[1] - f1 * a[2],
        f0 * a[2] - f2 * a[0],
        f1 * a[0] - f0 * a[1],
    ];
    let c = [0.0 - f0, 0.0 - f1, 0.0 - f2];
    [unit(a), unit(b), unit(c)]
}

/// `Z` of `0x00012fa0`: `[0x004670c8]` clamped to `[1/16, 1]` (or 1),
/// and the word is 1.0 in the image, written by nothing but the script
/// globals' table (its one data reference, `0x00472160`).
const VIEW_SCALE: f32 = 1.0;
/// `[0x0045de50]`, 1/32: the `w` offset of `c[8]` and `c[9]`.
const WINDOW_OFFSET: f32 = 1.0 / 32.0;
/// `[0x0045dd40]`: `c[10].z`, D24's full scale.
const DEPTH_FULL_SCALE: f32 = 16_777_215.0;
/// The half pixel `c[11].xy` add (`[0x0045dbbc]`).
pub const PIXEL_CENTRE: f32 = 0.5;

/// `c[8..11]` as `0x00012fa0` makes them for the viewport `top, left,
/// bottom, right` (the camera record's `+0x30`), in its order of
/// operations, `W` and `H` the integer extents converted:
///
/// | Register | x | y | z | w |
/// |---|---|---|---|---|
/// | `c[8]` | `W/2 Z` | 0 | 0 | `((W + 1)/2 + left) Z + 1/32` |
/// | `c[9]` | 0 | `-H/2 Z` | 0 | `((H + 1)/2 + top) Z + 1/32` |
/// | `c[10]` | `W/2 Z` | `-H/2 Z` | 16777215 | 0 |
/// | `c[11]` | `(W/2 + left) Z + 0.5` | `(H/2 + top) Z + 0.5` | 0 | 0 |
///
/// `Z` is [`VIEW_SCALE`]. View kind 2 (a 128-texel square, `Z` 1, no
/// offset) is not a game view and is not made here.
pub fn viewport_constants(viewport: [i16; 4]) -> [[f32; 4]; 4] {
    let [top, left, bottom, right] = viewport.map(i32::from);
    let (w, h) = ((right - left) as f32, (bottom - top) as f32);
    let (x0, y0, z) = (left as f32, top as f32, VIEW_SCALE);
    let sx = w * 0.5 * z;
    let sy = h * -0.5 * z;
    [
        [sx, 0.0, 0.0, ((w + 1.0) * 0.5 + x0) * z + WINDOW_OFFSET],
        [0.0, sy, 0.0, ((h + 1.0) * 0.5 + y0) * z + WINDOW_OFFSET],
        [sx, sy, DEPTH_FULL_SCALE, 0.0],
        [
            (w * 0.5 + x0) * z + PIXEL_CENTRE,
            (h * 0.5 + y0) * z + PIXEL_CENTRE,
            0.0,
            0.0,
        ],
    ]
}

/// `c[4..11]` of `0x00012fa0`'s upload for `camera`: the basis
/// ([`view_basis`]) with the `w` lanes 1, 0.5 and 2 (`[0x0045dbc0]`,
/// `[0x0045dbbc]`, `[0x0045dc0c]`), the camera's position with 767.8125
/// (`[0x0045e460]`), and its viewport's [`viewport_constants`].
pub fn game_view_block(camera: &crate::camera::RenderCamera) -> [[f32; 4]; 8] {
    let [right, up, back] = view_basis(camera.forward, camera.up);
    let [p0, p1, p2] = camera.position;
    let [c8, c9, c10, c11] = viewport_constants(camera.viewport);
    [
        [right[0], right[1], right[2], 1.0],
        [up[0], up[1], up[2], 0.5],
        [back[0], back[1], back[2], 2.0],
        [p0, p1, p2, 767.8125],
        c8,
        c9,
        c10,
        c11,
    ]
}

/// Sets a game view's `c[4..11]` in `constants` for `camera`
/// ([`game_view_block`]).
pub fn set_game_view_block(
    constants: &mut [[f32; 4]; VIEW_CONSTANTS],
    camera: &crate::camera::RenderCamera,
) {
    constants[4..12].copy_from_slice(&game_view_block(camera));
}
const _: () = assert!(frame_scene::view_fog::FIRST == 12 && frame_scene::view_fog::REGISTERS == 6);

/// The first view constant component (register, component) `microcode`
/// reads that `given` does not give, as a refusal; `None` when it reads
/// only given ones. Every lane a source's swizzle selects counts as
/// read, whatever the write mask keeps, and a relative read based inside
/// the view's registers reads all of them: a pass is refused rather than
/// drawn from a value nobody gave.
pub fn ungiven_view_read(microcode: &[u8], given: &[u8; VIEW_CONSTANTS]) -> Option<String> {
    match vsh::Program::parse(microcode) {
        Ok(program) => ungiven_read(&program, given),
        Err(e) => Some(format!("vertex program: {e:?}")),
    }
}

/// [`ungiven_view_read`] of a parsed program.
pub fn ungiven_read(program: &vsh::Program, given: &[u8; VIEW_CONSTANTS]) -> Option<String> {
    for i in &program.instructions {
        for src in i.sources() {
            let vsh::SrcReg::Const { index, relative } = src.reg else {
                continue;
            };
            let Some(&mask) = given.get(usize::from(index)) else {
                continue;
            };
            if relative {
                return Some(format!(
                    "vertex program reads c[a0.x + {index}], inside the view's constants"
                ));
            }
            if let Some(&k) = src.swizzle.iter().find(|&&k| mask >> k & 1 == 0) {
                let lane = ["x", "y", "z", "w"][usize::from(k & 3)];
                return Some(format!(
                    "vertex program reads c[{index}].{lane}, which the view does not give"
                ));
            }
        }
    }
    None
}

/// `base` with the view's constants, surface and depth for one frame.
pub fn frame_vertex(base: &VertexUniforms, view: &ViewInputs) -> VertexUniforms {
    let mut u = base.clone();
    u.constants[..VIEW_CONSTANTS].copy_from_slice(&view.constants);
    u.surface = [view.guest_size.0 as f32, view.guest_size.1 as f32];
    u.z_max = view.z_scale;
    let (range, clamp) = view.w_clip.unwrap_or(([0.0, view.z_scale], false));
    u.w_clip = Some(range);
    u.w_clamp = clamp;
    u.shift = target_shift(view.guest_size, view.size);
    shift_screen_texels(&mut u.constants, u.shift);
    u
}

/// `c[8]` and `c[9]`: the view's mapping from clip x, y over w to texels
/// of a screen-sized linear target ([`viewport_constants`], 1/32 past the
/// pixel centre), which the `_combined` lighting passes read the texture
/// accumulation target through, and the view and scene copies.
const SCREEN_TEXELS: [usize; 2] = [8, 9];

/// Moves the screen-texel mapping (`c[8].w`, `c[9].w`) by the view's
/// half-pixel `shift` (guest pixels), as `xvs_fixup` moves positions: a
/// scaled target is drawn `shift` up and left, so a screen-space read of
/// one (layer 1's colour in the texture accumulation target, read by
/// layer 3) must look there too. Unmoved, the read lands `(2s - 1) / 4 +
/// s / 32` host texels down and right of its own pixel (1.875 at 4x,
/// 1.34 vertically at 2560x1440): the world's and objects' colour drawn
/// 1 to 3 pixels off their lighting and blended over two texels. Moved,
/// it lands `s / 32` host texels off, retail's 1/32 of a guest texel. At
/// 1x the shift is 0 and nothing moves (docs/engine/native-render/post/
/// high-resolution.md, "Half-pixel and texel offsets").
pub(crate) fn shift_screen_texels(constants: &mut [[f32; 4]], shift: [f32; 2]) {
    for (register, by) in SCREEN_TEXELS.into_iter().zip(shift) {
        if by != 0.0
            && let Some(row) = constants.get_mut(register)
        {
            row[3] -= by;
        }
    }
}

/// Sample offset in guest pixels for each axis of this attachment copy.
pub(crate) fn target_shift(guest: (u32, u32), host: (u32, u32)) -> [f32; 2] {
    [
        gfx::renderer::window_shift(guest.0, host.0),
        gfx::renderer::window_shift(guest.1, host.1),
    ]
}

/// Clip a resolved draw's guest rectangle to this target copy in host pixels.
#[cfg(test)]
pub(crate) fn scaled_scissor(
    clip: &gfx::external::PixelRect,
    scale: crate::render_scale::RenderScale,
    extent: (u32, u32),
) -> Option<gfx::ScissorRect> {
    let [x, y, width, height] = scale.rect(clip.x, clip.y, clip.width, clip.height);
    let rect = gfx::ScissorRect {
        x,
        y,
        width,
        height,
    }
    .intersect(gfx::ScissorRect::full(extent.0, extent.1));
    (!rect.is_empty()).then_some(rect)
}

/// `base` with the frame's depth and raster scales.
pub fn frame_pixel(base: &PixelUniforms, view: &ViewInputs) -> PixelUniforms {
    // Stage 0's `tex_scale` z is the material looks' weight lane
    // (`PixelOptions::shine`; `crate::material_look::weight_lane`).
    let mut tex_scale = base.tex_scale;
    tex_scale[0][2] = crate::material_look::weight_lane();
    PixelUniforms {
        tex_scale,
        // y and z: the pass's polygon offset (`pass_state::DepthOffset`).
        depth: [view.z_scale, base.depth[1], base.depth[2], 1.0],
        // y: the Lightmap Filtering row's Bicubic (`PixelOptions::bicubic`).
        // z: the live lightmap multiplier less 1 (`crate::options::lightmap_scale`),
        // so a block that never sets it (0) leaves the page as it was.
        alpha_ref: [
            base.alpha_ref[0],
            f32::from(crate::options::lightmap_bicubic()),
            crate::options::lightmap_scale() - 1.0,
            // w: the arm's view (`crate::options::lightmap_view`, 0: the light).
            crate::options::lightmap_view(),
        ],
        depth_range: view.w_clip.map_or([0.0, view.z_scale], |(range, _)| range),
        stipple_scale: PixelUniforms::stipple_grid(view.guest_size, view.size),
        ..*base
    }
}

// Byte ranges in the shader uniform ABI. The rest of each block is constant
// for the material (or, for rigid vertices, the material and placement).
const VIEW_PREFIX: usize = VIEW_CONSTANTS * 16;
// The viewport and W-clip vectors follow the two register banks. A
// per-draw UI transform follows them and is independent of the world view.
const VERTEX_VIEW: usize = (vsh::CONSTANT_COUNT + vsh::INPUT_COUNT) * 16;
const PIXEL_TAIL: usize = PixelUniforms::SIZE - 32;

fn view_bytes(view: &ViewInputs) -> [u8; VIEW_PREFIX + 64] {
    let mut bytes = [0; VIEW_PREFIX + 64];
    let mut vertex = [0; VertexUniforms::SIZE];
    frame_vertex(&VertexUniforms::default(), view).write_bytes(&mut vertex);
    let mut pixel = [0; PixelUniforms::SIZE];
    frame_pixel(&PixelUniforms::default(), view).write_bytes(&mut pixel);
    bytes[..VIEW_PREFIX].copy_from_slice(&vertex[..VIEW_PREFIX]);
    bytes[VIEW_PREFIX..VIEW_PREFIX + 32].copy_from_slice(&vertex[VERTEX_VIEW..VERTEX_VIEW + 32]);
    bytes[VIEW_PREFIX + 32..].copy_from_slice(&pixel[PIXEL_TAIL..]);
    bytes
}

/// The wgpu sampler for a stage's states, made as the D3D path makes it
/// (`gfx::translate::SamplerKey::from_stage`: anisotropic filtering,
/// `MAXMIPLEVEL` as the smallest LOD, no mip filter as level 0 only;
/// border addressing clamps to the edge). States `gfx` does not decode
/// fall back to the XDK values read directly (address 1 wrap, 2 mirror,
/// 3 clamp, 4 border, 5 clamp to edge; filter 1 point, else linear; mip
/// filter 0 none, 1 point, 2 linear).
pub fn sampler_descriptor(s: Option<&StageStates>) -> wgpu::SamplerDescriptor<'static> {
    if let Some(k) = s.and_then(sampler_key) {
        let mut d = k.descriptor();
        d.label = Some("native world program");
        return d;
    }
    let address = |a: u8| match a {
        2 => wgpu::AddressMode::MirrorRepeat,
        3..=5 => wgpu::AddressMode::ClampToEdge,
        _ => wgpu::AddressMode::Repeat,
    };
    let filter = |f: u8| {
        if f == 1 {
            wgpu::FilterMode::Nearest
        } else {
            wgpu::FilterMode::Linear
        }
    };
    let Some(s) = s else {
        return wgpu::SamplerDescriptor {
            label: Some("native world program"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        };
    };
    wgpu::SamplerDescriptor {
        label: Some("native world program"),
        address_mode_u: address(s.address_u),
        address_mode_v: address(s.address_v),
        address_mode_w: address(s.address_w),
        mag_filter: filter(s.mag_filter),
        min_filter: filter(s.min_filter),
        mipmap_filter: match s.mip_filter {
            2 => wgpu::MipmapFilterMode::Linear,
            _ => wgpu::MipmapFilterMode::Nearest,
        },
        lod_max_clamp: if s.mip_filter == 0 { 0.0 } else { 32.0 },
        ..Default::default()
    }
}

/// [`sampler_descriptor`] for a stage whose fetch is plain
/// ([`MaterialProgram::plain_fetch`]) under the Texture Filtering row's
/// `clamp`: the stage's own descriptor, with the clamp taken where the
/// guest's filters are linear with a linear mip filter
/// (`gfx::translate::SamplerKey::from_stage_raised`). `None` when the
/// states do not decode, which keep [`sampler_descriptor`]'s.
pub fn raised_sampler_descriptor(s: &StageStates, clamp: u16) -> Option<wgpu::SamplerDescriptor<'static>> {
    let caps = gfx::translate::Capabilities::from_features(wgpu::Features::empty());
    let t = stage_state(s)?;
    let mut d = gfx::translate::SamplerKey::from_stage_raised(&t, caps, Some(clamp)).descriptor();
    d.label = Some("native world program raised");
    Some(d)
}

/// The sampler a stage's states make, as the D3D path keys it
/// (`gfx::translate::SamplerKey::from_stage`), `None` when one does not
/// decode.
pub fn sampler_key(s: &StageStates) -> Option<gfx::translate::SamplerKey> {
    let caps = gfx::translate::Capabilities::from_features(wgpu::Features::empty());
    stage_state(s).map(|t| gfx::translate::SamplerKey::from_stage(&t, caps))
}

/// A stage's sampler states as `gfx` holds them, `None` when one does not
/// decode.
fn stage_state(s: &StageStates) -> Option<gfx::state::TextureStageState> {
    use gfx::state::{TextureAddress as A, TextureFilter as F};
    let mut t = gfx::state::TextureStageState::default_for_stage(0);
    t.address_u = A::from_xbox(u32::from(s.address_u))?;
    t.address_v = A::from_xbox(u32::from(s.address_v))?;
    t.address_w = A::from_xbox(u32::from(s.address_w))?;
    t.mag_filter = F::from_xbox(u32::from(s.mag_filter))?;
    t.min_filter = F::from_xbox(u32::from(s.min_filter))?;
    t.mip_filter = F::from_xbox(u32::from(s.mip_filter))?;
    t.mip_lod_bias = f32::from_bits(s.mip_lod_bias);
    t.max_mip_level = u32::from(s.max_mip_level);
    t.max_anisotropy = u32::from(s.max_anisotropy).max(1);
    t.border_color = s.border_color;
    Some(t)
}

/// One compiled program's GPU side: its module, uniforms, samplers, stage
/// textures and pipelines (by target formats).
pub(crate) struct Gpu {
    /// A program that marks its reflections binds the march's group
    /// ([`crate::frame_graph::reflections::bound`]): this is what it
    /// binds where no stage supplies one.
    pub(crate) march: Option<wgpu::BindGroup>,
    pub(crate) program: MaterialProgram,
    pub(crate) pipelines: WorldPipelines,
    textures_layout: wgpu::BindGroupLayout,
    vertex_buffer: wgpu::Buffer,
    pixel_buffer: wgpu::Buffer,
    pub(crate) uniforms: wgpu::BindGroup,
    samplers: [wgpu::Sampler; 4],
    /// Per clamp of the Texture Filtering row, the stages' samplers where
    /// that clamp changes them (`None`: the stage keeps `samplers`), made
    /// when the row first draws and never pipelines.
    pub(crate) raised: std::sync::Mutex<HashMap<u16, [Option<wgpu::Sampler>; 4]>>,
    /// The accumulation groups made ([`ProgramSet::accumulation_group`]),
    /// by every resource they bind, the newest last: a frame that binds
    /// what the last did makes none
    /// (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
    kept: std::sync::Mutex<Kept>,
    stage_views: [Option<wgpu::TextureView>; 4],
    /// Every image of each stage an animated bitmap frame reaches
    /// ([`MaterialProgram::frame_images`]), in image order.
    frame_views: [Vec<wgpu::TextureView>; 4],
}

/// A world or rigid pipeline's key: target formats, stencil state, the
/// inherited cull it was made with ([`InheritedCull::of`]), whether it
/// draws both eyes in one multiview pass ([`multiview_scope`]) and the
/// depth write and compare of its state ([`InheritedCull::replay_state`]).
type PipelineKey = (
    wgpu::TextureFormat,
    wgpu::TextureFormat,
    wgpu::StencilState,
    Option<Cull>,
    bool,
    Option<(bool, wgpu::CompareFunction)>,
);

/// The depth write and compare `state` draws with, part of its pipeline's key.
fn depth_of(state: Option<&PassState>) -> Option<(bool, wgpu::CompareFunction)> {
    state.map(|s| (s.depth_write, s.depth_compare))
}

thread_local! {
    /// Whether the draws this thread now records go to a multiview pass
    /// ([`multiview_scope`]).
    static MULTIVIEW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds [`multiview_scope`]'s value until it is dropped.
pub struct MultiviewScope(bool);

impl Drop for MultiviewScope {
    fn drop(&mut self) {
        MULTIVIEW.set(self.0);
    }
}

/// Until the result is dropped, the world programs this thread prepares
/// and draws take their multiview pipelines (`PipelineKey::multiview`,
/// the `vs_stereo` entry): the stereo draw's stage that records both eyes
/// at once (docs/engine/native-render/stereo-single-pass.md). A program
/// with no stereo entry has none, and prepares as unavailable.
pub fn multiview_scope() -> MultiviewScope {
    MultiviewScope(MULTIVIEW.replace(true))
}

/// Whether the draws this thread records now go to a multiview pass.
pub fn drawing_multiview() -> bool {
    MULTIVIEW.get()
}

/// A direct render (for example the Theater camera) needs its pipeline now.
/// The live guest can draw with D3D while an admission check is pending.
#[derive(Clone, Copy)]
pub(crate) enum PipelineUse {
    Direct,
    Preflight,
}

/// One program and its immutable vertex layout, scoped to this map's GPU resources.
/// The small key avoids rebuilding a vertex descriptor for an already-seen draw.
pub(crate) struct WorldPipelines {
    archive: crate::pipelines::Pipelines,
    shader: ShaderId,
    vertices: OwnedVertexBufferLayout,
    pending: HashMap<PipelineKey, Arc<PendingPipeline>>,
    /// The module has the `vs_stereo` entry: its multiview pipelines can
    /// be made.
    stereo: bool,
}

impl WorldPipelines {
    pub(crate) fn new(
        device: &wgpu::Device,
        source: &str,
        module: wgpu::ShaderModule,
        layout: wgpu::PipelineLayout,
        shader: ShaderId,
        label: &'static str,
        attributes: Vec<wgpu::VertexAttribute>,
    ) -> Self {
        let program = ShaderProgram {
            module,
            layout,
            vs_entry: "vs_main".into(),
            fs_entry: "fs_main".into(),
        };
        Self {
            archive: crate::pipelines::Pipelines::new(device, source, program, label),
            shader,
            vertices: OwnedVertexBufferLayout {
                stride: std::mem::size_of::<WorldVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes,
            },
            pending: HashMap::new(),
            stereo: false,
        }
    }

    /// `stereo`: `source` has the `vs_stereo` entry
    /// (`crate::stereo::single_pass::program_source`).
    fn material(
        device: &wgpu::Device,
        source: &str,
        layout: wgpu::PipelineLayout,
        shader: ShaderId,
        required: u16,
        stereo: bool,
    ) -> Option<Self> {
        let module = crate::shader_cache::module(device, "native world program", source)?;
        let attributes = material_attributes(required)
            .into_iter()
            .map(|(shader_location, offset, format)| wgpu::VertexAttribute {
                format,
                offset,
                shader_location,
            })
            .collect();
        let made = Self::new(device, source, module, layout, shader, "native world program", attributes);
        Some(Self { stereo, ..made })
    }

    /// The pass state is fixed for this GPU program. Only the attachment formats,
    /// inherited cull and stencil vary between its draws.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        state: Option<&PassState>,
        cull: Option<Cull>,
        stencil: &wgpu::StencilState,
        usage: PipelineUse,
    ) -> bool {
        let multiview = drawing_multiview();
        if multiview && !self.stereo {
            return false;
        }
        let pending = self
            .pending
            .entry((color, depth, stencil.clone(), cull, multiview, depth_of(state)))
            .or_insert_with(|| {
                let mut key =
                    described_pipeline(self.shader, color, depth, state, cull, stencil.clone());
                key.vertex_buffers.push(self.vertices.clone());
                key.multiview = multiview;
                self.archive.request(device, &key)
            });
        match usage {
            PipelineUse::Direct => pending.get().is_some(),
            PipelineUse::Preflight => pending.previous_frame().is_some_and(Option::is_some),
        }
    }

    /// The key [`Self::prepare`] asked its pipeline under: a packet's
    /// description of the draw (`GpuWorld::selection_packets`).
    pub(crate) fn described(
        &self,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        state: Option<&PassState>,
        cull: Option<Cull>,
        stencil: &wgpu::StencilState,
    ) -> gfx::pipeline::PipelineKey {
        let mut key = described_pipeline(self.shader, color, depth, state, cull, stencil.clone());
        key.vertex_buffers.push(self.vertices.clone());
        key.multiview = drawing_multiview();
        key
    }

    pub(crate) fn get(
        &self,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
        cull: Option<Cull>,
        state: Option<&PassState>,
    ) -> Option<&wgpu::RenderPipeline> {
        self.pending
            .get(&(color, depth, stencil.clone(), cull, drawing_multiview(), depth_of(state)))?
            .try_get()?
            .as_ref()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MaterialUse {
    pub cluster: bool,
    pub rigid: bool,
    /// Some placement of the material draws faded: with its rigid
    /// program's stipple variant ([`RigidStipple`]).
    pub stippled: bool,
}

/// The materials drawn with their own programs, and each batch's texture
/// group (its lightmap page bound where the pass samples the lightmap).
pub struct ProgramSet {
    materials: HashMap<u16, Gpu>,
    /// The materials whose placements draw with their rigid programs.
    rigid: HashMap<u16, Rigid>,
    /// Per batch of the world: the texture group, when the batch's
    /// material has a program.
    batch_groups: Vec<Option<BatchTextures>>,
    /// Only groups sampling the structure lightmap have alternate bindings.
    /// `None` keeps ordinary loads free of replacement textures and groups.
    relit: Option<Vec<Option<RelitBatch>>>,
    /// The Dynamic lighting row's groups: each lightmap batch with its
    /// indirect and direct pages bound. `None` without a sun bake.
    sun: Option<SunBatches>,
    /// The Lightmaps row's Rebaked groups: each lightmap batch with its
    /// retail page and our bundle's layers bound, under every Lighting
    /// value. `None` without a bundle.
    bundle: Option<BundleBatches>,
    /// Lighting Dynamic's groups on a BSP with no bundle of ours: each
    /// lightmap batch drawn by the arm with the live sky term and no baked
    /// layer ([`ProgramSet::install_sky`]). `None` with a bundle.
    sky: Option<SkyBatches>,
    /// Dynamic's cluster constants ([`ProgramSet::install_clusters`]).
    clusters: Option<ClusterState>,
    /// Dynamic's probe volume ([`ProgramSet::install_volume`]).
    volume: Option<Arc<crate::level_world::gi_volume::GiVolume>>,
    /// The device's probe volume generation the groups were bound at
    /// ([`ProgramSet::refilter`]).
    volume_generation: u64,
    /// The cull the passes that inherit it draw with
    /// ([`ProgramSet::pipelines`]).
    cull: InheritedCull,
    /// The lightmap pages uploaded for the batch groups, by key (`None`
    /// for one that did not decode): what a rebuilt material's groups bind
    /// ([`ProgramSet::refresh`]) and a live edit rewrites
    /// ([`ProgramSet::page_textures`]).
    pages: HashMap<LightmapKey, Option<wgpu::TextureView>>,
    /// The texture group of every choice of frame images
    /// ([`ProgramSet::frame_group`]) for a material whose pass has animated
    /// bitmap frames, by material, the batch's page and each frame stage's
    /// image: [`frame_choices`](crate::fog_gpu::frame_choices) of them.
    frame_groups: HashMap<(u16, Option<LightmapKey>, [Option<u32>; 4]), wgpu::BindGroup>,
    /// Per batch of the world, its material and lightmap page: what
    /// [`ProgramSet::refilter`] binds the groups again from.
    batch_keys: Vec<(u16, Option<LightmapKey>)>,
    /// Dynamic bindings also depend on the cluster, even for batches
    /// sharing the same material and page.
    batch_clusters: Vec<u32>,
    /// The Texture Filtering row's clamp
    /// ([`crate::options::texture_filtering_clamp`]) the groups' samplers
    /// were made for ([`ProgramSet::refilter`]).
    filtering: Option<u16>,
    /// The cascade generation the groups were bound at ([`ProgramSet::refilter`]).
    sun_generation: u64,
    /// The level's materials a game's shader families draw, bound
    /// ([`ProgramSet::install_family`]), in the order they were installed.
    families: Vec<Box<dyn crate::family::ShaderFamily>>,
    /// The level's water, bound by its game ([`ProgramSet::install_level_water`]).
    level_water: Option<crate::water::gpu::Water>,
    /// The materials given to the set that did not upload, with why
    /// ([`ProgramSet::dropped`]): their parts cannot draw.
    dropped: HashMap<u16, String>,
}

/// The arms of [`BundleBatches::batches`]: the baked `V` and the linear
/// vectors (Retail's Lighting, with the Lightmaps row's Rebaked), the
/// cascades (Dynamic), the baked `V` with Evolved's look.
const ARM_RETAIL: usize = 0;
const ARM_DYNAMIC: usize = 1;
const ARM_EVOLVED: usize = 2;

/// Whether Dynamic's arm reads `ambient` with four bilinear
/// taps (a B-spline, `xps_bicubic`). Off where the stereo draw runs
/// ([`crate::stereo::active`], read each frame by
/// [`ProgramSet::bundle_look_writes`]): the taps cost a draw twice in two
/// eyes.
const BICUBIC_AMBIENT: bool = true;

/// What [`ProgramSet::install_bundle`] publishes.
/// Where a kept bundle's baked layers 1 to 5 come back from.
struct BakedFile {
    path: std::path::PathBuf,
    state_hash: content_hash::Sha256,
    queue: wgpu::Queue,
}

/// Each draw reads one cluster's uniform and that cluster's probe grid.
/// Split *before* reflection and shader-level batches copy the ranges.
/// Keep the draw order, so indirect slots and part indices stay stable.
pub fn split_lighting_clusters(world: &mut World, uses_clusters: impl Fn(u16) -> bool) {
    // Other material families supply their own lighting. In particular,
    // leave their multi-draw ranges intact even on a mixed BSP.
    let placed = if world.draws.iter().any(|d| matches!(d.owner, Owner::Instance(_)) && uses_clusters(d.material)) {
        placement_clusters(world)
    } else {
        HashMap::new()
    };
    split_by_cluster(world, placed, uses_clusters);
}

fn lighting_cluster(owner: Owner, placed: &HashMap<Owner, u32>) -> u32 {
    use crate::cluster_light::OUTDOOR;
    match owner {
        Owner::Cluster(c) => c.min(OUTDOOR),
        Owner::Instance(_) => placed.get(&owner).copied().unwrap_or(OUTDOOR),
    }
}

fn split_by_cluster(world: &mut World, placed: HashMap<Owner, u32>, uses_clusters: impl Fn(u16) -> bool) {
    let original = std::mem::take(&mut world.batches);
    world.batches.reserve(original.len());
    for batch in original {
        let first = batch.first_draw as usize;
        let lit = uses_clusters(batch.material);
        let mut previous = None;
        for i in first..first + batch.draw_count as usize {
            let draw = &mut world.draws[i];
            let cluster = if lit { lighting_cluster(draw.owner, &placed) } else { crate::cluster_light::OUTDOOR };
            if previous != Some(cluster) {
                world.batches.push(crate::world::Batch { first_draw: i as u32, draw_count: 0, ..batch });
                previous = Some(cluster);
            }
            draw.batch = world.batches.len() as u32 - 1;
            world.batches.last_mut().unwrap().draw_count += 1;
        }
    }
    world.lighting_placements = Some(placed);
}

/// Split batches, including their shader levels, share one lighting record.
/// Preview worlds without a placement survey use outdoor placement light.
pub(crate) fn batch_clusters(world: &World) -> Vec<u32> {
    let empty = HashMap::new();
    let placed = world.lighting_placements.as_ref().unwrap_or(&empty);
    world.batches.iter().map(|b| {
        world.draws.get(b.first_draw as usize)
            .map_or(crate::cluster_light::OUTDOOR, |d| lighting_cluster(d.owner, placed))
    }).collect()
}

/// The cluster each placement of `world` is lit as; a placement left out
/// is lit as open sky (the outdoor record). From the centre of a
/// placement's bounds (its own parts let the rays through): where over
/// [`crate::cluster_light::SKY_VIEW_OPEN`] of the sky-view directions
/// (`level_world::sky_view::directions`) meet no opaque part, it is in the
/// open; else it takes the first opaque cluster surface straight down,
/// else straight up (a placement hung under a roof). The centre, not the
/// top: a tall broken wall's top reaches a roof's hole. One hierarchy over
/// the world's opaque triangles answers every ray.
pub fn placement_clusters(world: &World) -> HashMap<Owner, u32> {
    let mut owners: Vec<Owner> = Vec::new();
    let mut index: HashMap<Owner, u32> = HashMap::new();
    let mut bounds: HashMap<Owner, ([f32; 3], [f32; 3])> = HashMap::new();
    let mut tris = Vec::new();
    for d in &world.draws {
        let tag = *index.entry(d.owner).or_insert_with(|| {
            owners.push(d.owner);
            owners.len() as u32 - 1
        });
        if matches!(d.owner, Owner::Instance(_)) {
            let b = bounds.entry(d.owner).or_insert(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]));
            for k in 0..3 {
                b.0[k] = b.0[k].min(d.bounds.min[k]);
                b.1[k] = b.1[k].max(d.bounds.max[k]);
            }
        }
        let first = d.first_index as usize;
        let Some(idx) = world.indices.get(first..first + d.index_count as usize) else { continue };
        for t in idx.chunks_exact(3) {
            if let Some(v) = t.iter().map(|&i| world.vertices.get(i as usize).map(|v| v.position)).collect::<Option<Vec<_>>>() {
                tris.push(([v[0], v[1], v[2]], tag));
            }
        }
    }
    let occ = crate::level_world::sky_view::Occluders::tagged(tris);
    let dirs = crate::level_world::sky_view::directions();
    let cluster_of = |tag: u32| match owners.get(tag as usize) {
        Some(Owner::Cluster(c)) if *c < crate::cluster_light::OUTDOOR => Some(*c),
        _ => None,
    };
    let mut out = HashMap::new();
    for (owner, (lo, hi)) in bounds {
        if !lo.iter().chain(&hi).all(|v| v.is_finite()) {
            continue;
        }
        let own = index[&owner];
        let centre: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
        let open = dirs.iter().filter(|d| !occ.blocked_by(centre, **d, &|t| t != own)).count();
        if open as f32 > crate::cluster_light::SKY_VIEW_OPEN * dirs.len() as f32 {
            continue;
        }
        let under = [[0.0, 0.0, -1.0], [0.0, 0.0, 1.0]]
            .into_iter()
            .find_map(|dir| occ.first(centre, dir, &|t| cluster_of(t).is_some()).and_then(cluster_of));
        if let Some(c) = under {
            out.insert(owner, c);
        }
    }
    out
}

/// What Dynamic's cluster constants follow each frame
/// ([`ProgramSet::cluster_writes`]).
struct ClusterState {
    set: crate::cluster_light::SharedClusters,
    /// The level's authored sky (the day the time of day moves).
    day: crate::cluster_light::SkyFollow,
    shared: std::sync::Arc<crate::cluster_light::Shared>,
    /// The set's generation the buffer last took.
    written: std::sync::atomic::AtomicU64,
}

struct BundleBatches {
    /// Keep the per-cluster draw blocks when rebuilding bind groups.
    draws: HashMap<u32, wgpu::Buffer>,
    /// Per batch of the world, as `batch_groups`: shaded by the baked `V`
    /// (Retail, Evolved), by the cascades (Dynamic), and by the baked `V`
    /// with Evolved's look (Hazel's L1, the smooth `ambient`; [`ARM_EVOLVED`]).
    batches: [Vec<Option<BatchTextures>>; 3],
    /// The layers of each retail page number the groups bind, and the
    /// page's two arm blocks in `batches`' order: each carries the page's
    /// `shade` crop ([`crate::bundle_world::page_block`]). Layers 1 to 5
    /// are the baked ones while `vectors` holds, else `dynamic.zero`.
    pages: HashMap<u16, ([wgpu::TextureView; 6], [wgpu::Buffer; 3])>,
    /// The bundle's file, its state hash and the queue that uploads it, kept
    /// ([`ProgramSet::install_bundle_kept`]) so the baked layers 1 to 5 can be
    /// dropped under Dynamic and read from the file again
    /// ([`ProgramSet::sync_baked_layers`]); the bundle's texels are not kept.
    /// `None` holds the layers always.
    source: Option<BakedFile>,
    /// Whether the pages hold the baked layers 1 to 5 now
    /// ([`crate::bundle_world::layers_needed`]).
    vectors: bool,
    /// The Lighting mode ([`crate::sun_world::receive_enabled`]: Dynamic or
    /// not) the layers were last made to match, so an unchanged mode does
    /// no work and a refused re-read is not tried every frame.
    mode_dynamic: bool,
    /// Each page's chart remap ([`crate::bundle_world::upload_remap`]),
    /// which both arms bind: the live layers lie on the bundle page's
    /// layout as the baked ones do.
    remaps: HashMap<u16, wgpu::TextureView>,
    /// The unit vector towards the bundle's sun, when it has one.
    to_sun: Option<[f32; 3]>,
    /// Dynamic's arm binds these in place of every baked layer
    /// ([`Self::layers`], [`layer_sources`]): under Dynamic nothing of a
    /// baked page draws (dynamic-live-gi.md, "What Dynamic draws").
    dynamic: crate::bundle_world::DynamicLayers,
    /// Each page's Dynamic block (the second of `pages`' buffers, which is
    /// writable), rewritten when the stereo draw starts or stops
    /// ([`ProgramSet::bundle_look_writes`]).
    dynamic_blocks: HashMap<u16, psh::LightmapArmBlock>,
    /// Each page's Evolved block, rewritten when the stereo draw starts
    /// or stops ([`ProgramSet::bundle_look_writes`]).
    campaign_evolved_blocks: HashMap<u16, psh::LightmapArmBlock>,
    /// Whether the blocks' `ambient` fetch is the four-tap one now.
    bicubic: std::sync::atomic::AtomicBool,
}

/// Whether Dynamic's arm reads `ambient` with four taps now:
/// not while the stereo draw runs ([`BICUBIC_AMBIENT`]).
fn bicubic_now() -> bool {
    BICUBIC_AMBIENT && !crate::stereo::active()
}

/// Where a layer an arm of the bundle binds comes from ([`layer_sources`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LayerSource {
    /// The bundle page's own baked layer.
    Baked,
    /// A black texel the arm does not read: its block takes the live sky
    /// term in the ambient's place (`LightmapArmBlock::with_sky_ambient`).
    SkyTerm,
    /// A zero texel: no vector, no baked sun, no shade.
    Zero,
}

/// The source of each of a bundle page's six layers (`ambient`, `red`,
/// `green`, `blue`, `sun0`, `shade0`) under arm `n` (0 the baked `V`:
/// Retail's and Evolved's; 1 the cascades: Dynamic's). Dynamic's arm binds
/// no baked layer whatever the page has (dynamic-live-gi.md, "What Dynamic
/// draws"): the ambient is the live sky term; the vectors, the baked sun
/// and its shade are zero (the cascades give the sun).
pub(crate) fn layer_sources(n: usize) -> [LayerSource; 6] {
    use LayerSource::*;
    if n == 1 { [SkyTerm, Zero, Zero, Zero, Zero, Zero] } else { [Baked; 6] }
}

impl BundleBatches {
    /// The layers of retail page `page` under arm `n` of `batches`
    /// ([`layer_sources`]). Dynamic's arm (`n` 1) binds no baked layer: the
    /// live sky term in the ambient's place; its block says so.
    fn layers(&self, page: u16, n: usize) -> Option<crate::bundle_world::BundleLayers> {
        let (baked, blocks) = self.pages.get(&page)?;
        let sources = layer_sources(n);
        let views: [wgpu::TextureView; 6] = std::array::from_fn(|i| match sources[i] {
            LayerSource::Baked => baked[i].clone(),
            LayerSource::SkyTerm => self.dynamic.ambient.clone(),
            LayerSource::Zero => self.dynamic.zero.clone(),
        });
        let remap = self.remaps.get(&page).cloned().unwrap_or_else(|| self.dynamic.remap.clone());
        Some(crate::bundle_world::BundleLayers { views, block: blocks[n].clone(), remap, draw: None })
    }
}

/// What [`ProgramSet::install_sky`] publishes.
struct SkyBatches {
    /// Per (cluster, missing page). A cluster can have both kinds of batch.
    draws: HashMap<(u32, bool), wgpu::Buffer>,
    /// Per batch of the world, as `batch_groups`: `None` for a batch that
    /// samples no lightmap or whose program has no arm.
    batches: Vec<Option<BatchTextures>>,
    /// The layers and block every group binds.
    layers: crate::bundle_world::BundleLayers,
    /// The sun the level's sky names: the no-bake path's live sun.
    sun: Option<crate::nobake::AuthoredSun>,
    /// `layers`' block, rewritten each Dynamic frame ([`ProgramSet::sky_write`]).
    block: wgpu::Buffer,
    /// The materials with a lightmap batch that draws no sky group, and why
    /// ([`ProgramSet::sky_gaps`]): under Dynamic they draw retail's page.
    gaps: std::collections::BTreeMap<u16, &'static str>,
    /// The sky group of every choice of frame images for a material with
    /// animated bitmap frames, by material, page, cluster and choice
    /// ([`ProgramSet::sky_frame_group`]): what Dynamic draws in place of
    /// the batch's group when the frame selects images.
    frames: HashMap<(u16, Option<LightmapKey>, u32, [Option<u32>; 4]), wgpu::BindGroup>,
    /// Per batch of the world, the cluster its sky group was made for.
    clusters: Vec<u32>,
    /// The white page bound where a batch has none, kept for a rebind
    /// ([`ProgramSet::refilter`]).
    stand_in: Option<wgpu::TextureView>,
}

/// Why a lightmap batch of a material takes no sky group under Dynamic
/// ([`ProgramSet::install_sky`]): `arm`, its program has Dynamic's arm;
/// `frames`, it binds animated frames; `accumulates`, its pass reads the
/// accumulation target.
fn sky_gap_why(arm: bool, frames: bool, accumulates: bool) -> &'static str {
    match (arm, frames, accumulates) {
        (false, _, _) => "its lightmap stage has no Dynamic arm (not a plain projective fetch)",
        (true, true, true) => "it binds animated bitmap frames in an accumulating pass, which the sky groups do not",
        (true, true, false) => "a choice of its animated bitmap frames has no sky group binding",
        (true, false, _) => "its sky group binding is unavailable",
    }
}

/// The sky groups' block: the live sky term as the ambient at `gain`, and
/// with `sun` the live sun at `k` (any direction marks the facing known:
/// with no baked sun layer the arm turns the live sun along the tangent's
/// x, `xps_lm_live_sun`'s "no azimuth" case).
fn sky_block(k: [f32; 3], sun: Option<crate::nobake::AuthoredSun>, gain: f32) -> psh::LightmapArmBlock {
    use level_packs::lightmap_bundle::HALO2_VECTOR_SCALE;
    let k = if sun.is_some() { k } else { [0.0; 3] };
    psh::LightmapArmBlock::bundle(k, HALO2_VECTOR_SCALE, true)
        .with_sky_ambient(true)
        .with_sky_gain(gain)
        .with_baked_sun(sun.map(|s| s.to_sun))
}

/// What [`ProgramSet::install_sun`] publishes.
struct SunBatches {
    /// Per batch of the world, as `batch_groups`.
    batches: Vec<Option<BatchTextures>>,
    /// The indirect and direct page of each lightmap page the groups bind.
    pages: HashMap<LightmapKey, (wgpu::TextureView, wgpu::TextureView)>,
    /// The unit vector towards the sun.
    to_sun: [f32; 3],
}

#[derive(Clone)]
struct RelitBatch {
    on: BatchTextures,
    off: BatchTextures,
    /// The lamp-on and lamp-off pages `on` and `off` bind.
    pages: [wgpu::TextureView; 2],
    /// This page/palette pair includes texels affected by the chosen lamp.
    changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BatchTextures {
    Resident(wgpu::BindGroup),
    /// A program that samples the texture accumulation target, whose group
    /// is made per draw with the target the frame pins
    /// ([`ProgramSet::accumulation_group`]). The rest is resident: the
    /// page (retail or relit), and the sun split's direct page or the
    /// bundle page's layers when the batch draws them (docs/engine/native-render/lighting/gpu-lightmaps.md,
    /// "What layer 3 draws").
    Accumulation {
        page: Option<wgpu::TextureView>,
        direct: Option<wgpu::TextureView>,
        layers: Option<crate::bundle_world::BundleLayers>,
    },
}

impl BatchTextures {
    pub(crate) fn resident(&self) -> Option<&wgpu::BindGroup> {
        match self { Self::Resident(group) => Some(group), Self::Accumulation { .. } => None }
    }
}

/// What [`ProgramSet::refresh`] did, by material, ascending.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Uniform buffers rewritten in place.
    pub constants: Vec<u16>,
    /// Programs, textures and groups built again.
    pub rebuilt: Vec<u16>,
    /// The edited program draws as the old one did.
    pub unchanged: Vec<u16>,
}

/// One material's refresh, checked and built before anything is swapped.
enum Planned {
    Constants(Box<MaterialProgram>),
    Rebuild(
        Box<Gpu>,
        Option<Rigid>,
        Vec<(usize, Option<BatchTextures>)>,
    ),
}

/// A program's stages, shapes, signed channels and frame images, as
/// [`upload_refusal`] reads them.
type UploadStages = ([Stage; 4], [Option<TextureDim>; 4], [[bool; 4]; 4], [Vec<Stage>; 4]);

/// Why [`material_gpu`] gave a program with `stages` no upload, read from
/// the images it asked `images` for: the first sampled stage (or animated
/// frame) whose image did not load, else its shader module or layout.
fn upload_refusal(
    (stages, dims, signed, frames): &UploadStages,
    images: &HashMap<(map::TagId, u32, [bool; 4]), Option<wgpu::TextureView>>,
) -> String {
    let unloaded = |n: usize, stage: Stage| match stage {
        Stage::Bitmap { bitmap, image } => images
            .get(&(bitmap, image, signed[n]))
            .is_some_and(Option::is_none)
            .then(|| format!("stage {n}'s image (bitmap {:#010x} image {image}) did not load", bitmap.0)),
        _ => None,
    };
    let sampled = (0..4).filter(|&n| stages[n].takes_image() && dims[n].is_some()).find_map(|n| unloaded(n, stages[n]));
    let framed = || (0..4).find_map(|n| frames[n].iter().find_map(|&s| unloaded(n, s)));
    sampled
        .or_else(framed)
        .unwrap_or_else(|| "its shader module or layout was refused".to_owned())
}

/// Uploads `program`, each stage's image decoded once per signed variant
/// through `images` (a layered image from `layered`, a two-dimensional
/// one from `stage_image`); `None` when a stage's bitmap does not decode.
pub(crate) fn material_gpu(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    program: MaterialProgram,
    stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
    layered: &HashMap<(map::TagId, u32), crate::light_gpu::LayeredImage>,
    images: &mut HashMap<(map::TagId, u32, [bool; 4]), Option<wgpu::TextureView>>,
) -> Option<Gpu> {
    Gpu::with_images(device, program, &mut |stage, signed| {
        // A host stage (the editor's base look, `crate::base_look`) names
        // no tag: it is the host's lookup's, decoded for this pass alone.
        let Stage::Bitmap { bitmap, image } = stage else {
            let mut decoded = stage_image(stage)?;
            bias_signed(&mut decoded, signed);
            return Some(texture(device, queue, &decoded, "native world stage"));
        };
        images
            .entry((bitmap, image, signed))
            .or_insert_with(|| {
                if let Some(image) = layered.get(&(bitmap, image)) {
                    return Some(layered_stage_texture(device, queue, image, signed, "native world stage"));
                }
                let mut decoded = stage_image(stage)?;
                bias_signed(&mut decoded, signed);
                Some(texture(device, queue, &decoded, "native world stage"))
            })
            .clone()
    })
}

/// Whether stage `n` is the lightmap stage of a program with Dynamic's own
/// light: its page is not bound.
pub(crate) fn dynamic_page(options: &PixelOptions, n: usize) -> bool {
    options.dynamic_light && options.lightmap_arm.is_some_and(|a| usize::from(a.stage) == n)
}

pub(crate) fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// Targets a material keeps accumulation groups for ([`Gpu`]'s `kept`): a
/// view's target and the other eye's, and one more across a resize. Every
/// group of a kept target stays, whatever its page count: a material over
/// many lightmap pages binds one group per page and target each frame, and
/// a count cap below that rebuilt them all each frame.
const KEPT_TARGETS: usize = 3;

/// A material's kept accumulation groups, and the targets they were made
/// for, the newest last.
#[derive(Default)]
struct Kept {
    targets: Vec<(Vec<wgpu::TextureView>, gfx::texture_memory::Bindings)>,
    groups: Vec<(Vec<wgpu::TextureView>, Vec<(u32, KeptBound)>, wgpu::BindGroup)>,
}

impl Kept {
    /// Marks `target` the newest; drops the groups of the oldest target
    /// past [`KEPT_TARGETS`].
    fn touch(&mut self, target: &[wgpu::TextureView]) {
        match self.targets.iter().position(|(t, _)| t == target) {
            Some(at) => {
                let t = self.targets.remove(at);
                self.targets.push(t);
            }
            None => {
                let bindings = gfx::texture_memory::Cache::World.bindings(target.iter());
                self.targets.push((target.to_vec(), bindings));
            }
        }
        if self.targets.len() > KEPT_TARGETS {
            let (old, _) = self.targets.remove(0);
            self.groups.retain(|(t, ..)| *t != old);
        }
    }
}

/// One resource a group binds, by identity.
#[derive(Clone, PartialEq, Eq)]
enum KeptBound {
    View(wgpu::TextureView),
    Sampler(wgpu::Sampler),
    Buffer(wgpu::Buffer, u64, Option<wgpu::BufferSize>),
}

/// `entries` by what each binds; `None` when one binds something else
/// (an array), which is then not kept.
fn bound_key(entries: &[wgpu::BindGroupEntry<'_>]) -> Option<Vec<(u32, KeptBound)>> {
    entries
        .iter()
        .map(|e| {
            let bound = match &e.resource {
                wgpu::BindingResource::TextureView(v) => KeptBound::View((*v).clone()),
                wgpu::BindingResource::Sampler(s) => KeptBound::Sampler((*s).clone()),
                wgpu::BindingResource::Buffer(b) => KeptBound::Buffer(b.buffer.clone(), b.offset, b.size),
                _ => return None,
            };
            Some((e.binding, bound))
        })
        .collect()
}

impl Gpu {
    /// The textures this program's stages sample as `want`, with the stage
    /// and its signed channels, appended to `out` unless `out` holds them.
    pub(crate) fn held(&self, want: Stage, out: &mut Vec<crate::gpu::Held>) {
        for (n, stage) in self.program.stages.iter().enumerate() {
            let Some(view) = self.stage_views[n].as_ref().filter(|_| *stage == want) else {
                continue;
            };
            let t = view.texture().clone();
            if !out.iter().any(|(o, ..)| *o == t) {
                out.push((t, n, self.program.signed[n]));
            }
        }
    }

    /// Uploads `program`; `None` when a stage's bitmap does not decode.
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: MaterialProgram,
        stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
    ) -> Option<Self> {
        Self::with_images(device, program, &mut |stage, signed| {
            let mut image = stage_image(stage)?;
            bias_signed(&mut image, signed);
            Some(texture(device, queue, &image, "native world stage"))
        })
    }

    fn with_images(
        device: &wgpu::Device,
        program: MaterialProgram,
        image: &mut dyn FnMut(Stage, [bool; 4]) -> Option<wgpu::TextureView>,
    ) -> Option<Self> {
        let mut stage_views: [Option<wgpu::TextureView>; 4] = Default::default();
        for (n, &stage) in program.stages.iter().enumerate() {
            if stage.takes_image() && program.dims[n].is_some() {
                stage_views[n] = Some(image(stage, program.signed[n])?);
            }
        }
        let mut frame_views: [Vec<wgpu::TextureView>; 4] = Default::default();
        for (n, stages) in program.frame_images.iter().enumerate() {
            for &stage in stages {
                frame_views[n].push(image(stage, program.signed[n])?);
            }
        }
        let stereo = program.stereo_entry.is_some();
        let uniforms_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native world program uniforms"),
            entries: &eye_layout(
                vec![
                    uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                    uniform_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
                ],
                stereo,
            ),
        });
        let mut entries = Vec::new();
        for (n, &dim) in program.dims.iter().enumerate() {
            let Some(dim) = dim else { continue };
            // Dynamic's lightmap stage binds no page, only its sampler.
            if !dynamic_page(&program.pixel_options, n) {
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: 2 * n as u32,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: peek_dimension(&program.pixel_options, n, crate::light_gpu::view_dimension(dim)),
                        multisampled: false,
                    },
                    count: None,
                });
            }
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 2 * n as u32 + 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            });
        }
        if program.pixel_options.sun_stage.is_some() || program.pixel_options.lightmap_arm.is_some() {
            entries.extend(crate::sun_world::SunShared::layout_entries());
        }
        // The bundle's arm reads the sun's block and cascades as well, and
        // its layers ([`crate::bundle_world`]).
        if program.pixel_options.dynamic_light {
            // Dynamic's own stage: the cluster constants, no page or layer.
            entries.extend(crate::cluster_light::layout_entries());
        } else if program.pixel_options.lightmap_arm.is_some() {
            entries.extend(crate::bundle_world::layout_entries());
            if program.pixel_options.dynamic_branch {
                entries.extend(crate::cluster_light::branch_layout_entries());
            }
            // And the sky's stand-in field, Dynamic's sky term
            // ([`crate::sky_visibility`]).
            entries.extend(crate::sky_visibility::arm_layout_entries());
        }
        let textures_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native world program textures"),
            entries: &entries,
        });
        let march = crate::frame_graph::reflections::marches(&program).then(|| crate::frame_graph::reflections::layout(device));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("native world program"),
            bind_group_layouts: &march_layouts(&uniforms_layout, &textures_layout, march.as_ref()),
            immediate_size: 0,
        });
        let buffer = |label, contents: &[u8]| {
            gfx::churn::create_buffer_init(
                device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    // COPY_SRC: a live refresh's test reads the buffers back.
                    usage: wgpu::BufferUsages::UNIFORM
                        | wgpu::BufferUsages::COPY_DST
                        | wgpu::BufferUsages::COPY_SRC,
                },
            )
        };
        let vertex_buffer = buffer("native world program vertex", &program.vertex.to_bytes());
        let pixel_buffer = buffer("native world program pixel", &program.pixel.to_bytes());
        let eyes = stereo.then(|| crate::stereo::single_pass::eye_buffer(device));
        let uniforms = gfx::churn::create_bind_group(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("native world program uniforms"),
                layout: &uniforms_layout,
                entries: &eye_entries(
                    vec![
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: vertex_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: pixel_buffer.as_entire_binding(),
                        },
                    ],
                    eyes.as_ref(),
                ),
            },
        );
        let samplers = std::array::from_fn(|n| {
            device.create_sampler(&sampler_descriptor(program.samplers[n].as_ref()))
        });
        let source = crate::stereo::single_pass::program_source(device, &program.wgsl, program.stereo_entry.as_deref());
        let drawn_stereo = stereo && crate::stereo::single_pass::multiview(device);
        let pipelines =
            WorldPipelines::material(device, &source, layout, WORLD_CLUSTER_PROGRAM, program.inputs, drawn_stereo)?;
        let fallback = march.is_some().then(|| crate::frame_graph::reflections::no_march(device));
        Some(Gpu {
            program,
            pipelines,
            textures_layout,
            vertex_buffer,
            pixel_buffer,
            uniforms,
            samplers,
            raised: Default::default(),
            kept: Default::default(),
            march: fallback,
            stage_views,
            frame_views,
        })
    }

    /// The texture group of every choice of frame images with `page` bound
    /// ([`crate::fog_gpu::frame_choices`]); none for a program with no
    /// animated frame.
    fn frame_groups(
        &self, device: &wgpu::Device, material: u16, lightmap: Option<LightmapKey>, page: Option<&wgpu::TextureView>,
    ) -> Vec<((u16, Option<LightmapKey>, [Option<u32>; 4]), wgpu::BindGroup)> {
        let mut out = Vec::new();
        for choice in self.frame_choices() {
            if let Some(group) = self.textures_framed(device, page, self.chosen_frames(choice)) {
                out.push(((material, lightmap, choice), group));
            }
        }
        out
    }

    /// Every choice of frame images ([`crate::fog_gpu::frame_choices`]);
    /// none for a program with no animated frame, or with more choices
    /// than the groups are made for.
    fn frame_choices(&self) -> Vec<[Option<u32>; 4]> {
        let counts = self.frame_views.each_ref().map(|v| (!v.is_empty()).then_some(v.len() as u32));
        if counts.iter().all(Option::is_none) {
            return Vec::new();
        }
        crate::fog_gpu::frame_choices(counts).unwrap_or_default()
    }

    fn chosen_frames(&self, choice: [Option<u32>; 4]) -> [Option<&wgpu::TextureView>; 4] {
        std::array::from_fn(|k| choice[k].and_then(|i| self.frame_views[k].get(i as usize)))
    }

    /// The sky group ([`ProgramSet::install_sky`]) of frame images
    /// `choice`: `page` and the sky's `layers` with the chosen images at
    /// their stages.
    fn sky_frame_group(
        &self, device: &wgpu::Device, page: &wgpu::TextureView, layers: &crate::bundle_world::BundleLayers, choice: [Option<u32>; 4],
    ) -> Option<wgpu::BindGroup> {
        self.textures_with(device, Some(page), &HashMap::new(), self.chosen_frames(choice), None, Some(layers), false)
    }

    fn has_frames(&self) -> bool {
        self.frame_views.iter().any(|v| !v.is_empty())
    }

    fn batch_binding(&self, device: &wgpu::Device, page: Option<&wgpu::TextureView>) -> Option<BatchTextures> {
        if self.program.texaccum_stages().contains(&true) {
            if self.program.samples_lightmap() && page.is_none() { return None; }
            Some(BatchTextures::Accumulation { page: page.cloned(), direct: None, layers: None })
        } else {
            self.textures(device, page).map(BatchTextures::Resident)
        }
    }

    /// The texture group with `page` bound where the program samples the
    /// lightmap; `None` when a sampled stage has nothing to bind.
    pub(crate) fn textures(
        &self,
        device: &wgpu::Device,
        page: Option<&wgpu::TextureView>,
    ) -> Option<wgpu::BindGroup> {
        self.textures_supplied(device, page, &HashMap::new())
    }

    /// [`Gpu::textures`] with `supplied` views at their stages: the
    /// engine-texture stages (the water edge blend's scene copy and
    /// reflections, supplied per view by the reservation), stage number
    /// to view. A supplied stage must not be a bitmap stage.
    pub(crate) fn textures_supplied(
        &self,
        device: &wgpu::Device,
        page: Option<&wgpu::TextureView>,
        supplied: &HashMap<usize, wgpu::TextureView>,
    ) -> Option<wgpu::BindGroup> {
        self.textures_with(device, page, supplied, [None; 4], None, None, false)
    }

    /// [`Gpu::textures`] with `frames`' views in place of their stages'
    /// own images: the images an animated bitmap frame selects
    /// ([`Gpu::frame_view`], `crate::fog_gpu::FogSet`'s frame groups).
    pub(crate) fn textures_framed(
        &self,
        device: &wgpu::Device,
        page: Option<&wgpu::TextureView>,
        frames: [Option<&wgpu::TextureView>; 4],
    ) -> Option<wgpu::BindGroup> {
        self.textures_with(device, page, &HashMap::new(), frames, None, None, false)
    }

    /// [`Gpu::textures_supplied`] with `frames`' views at the bitmap
    /// stages an animated frame selects: a pass that samples both.
    pub(crate) fn textures_supplied_framed(
        &self,
        device: &wgpu::Device,
        page: Option<&wgpu::TextureView>,
        supplied: &HashMap<usize, wgpu::TextureView>,
        frames: [Option<&wgpu::TextureView>; 4],
    ) -> Option<wgpu::BindGroup> {
        self.textures_with(device, page, supplied, frames, None, None, false)
    }

    /// Uploads `image` as stage `n` samples it (its signed channels
    /// biased as the stage's own image is): one image of an animated
    /// frame's bitmap.
    pub(crate) fn frame_view(&self, device: &wgpu::Device, queue: &wgpu::Queue, n: usize, mut image: Image) -> wgpu::TextureView {
        bias_signed(&mut image, self.program.signed[n]);
        texture(device, queue, &image, "native world stage frame")
    }

    /// The samplers the Texture Filtering row now draws with in place of
    /// `samplers`: all `None` at Retail, else the plain stages' raised ones.
    fn raised_samplers(&self, device: &wgpu::Device) -> [Option<wgpu::Sampler>; 4] {
        let Some(clamp) = crate::options::texture_filtering_clamp() else { return Default::default() };
        let mut made = self.raised.lock().unwrap_or_else(|e| e.into_inner());
        made.entry(clamp)
            .or_insert_with(|| {
                std::array::from_fn(|n| {
                    let s = self.program.samplers[n].as_ref().filter(|_| self.program.plain_fetch(n))?;
                    let d = raised_sampler_descriptor(s, clamp)?;
                    Some(device.create_sampler(&d))
                })
            })
            .clone()
    }

    /// The texture group of a sun program (docs/engine/native-render/lighting/dynamic-lighting.md)
    /// with `page` its indirect page and `direct` its direct page: a black
    /// page when `direct` is `None`.
    pub(crate) fn textures_sun(
        &self,
        device: &wgpu::Device,
        page: Option<&wgpu::TextureView>,
        direct: Option<&wgpu::TextureView>,
    ) -> Option<wgpu::BindGroup> {
        self.textures_with(device, page, &HashMap::new(), [None; 4], direct, None, false)
    }

    /// The texture group of a bundle program
    /// (docs/engine/native-render/lighting/gpu-lightmaps.md, "What layer 3
    /// draws") with `page` the retail page and `layers` the bundle page's.
    pub(crate) fn textures_bundle(
        &self,
        device: &wgpu::Device,
        page: Option<&wgpu::TextureView>,
        layers: &crate::bundle_world::BundleLayers,
    ) -> Option<wgpu::BindGroup> {
        self.textures_with(device, page, &HashMap::new(), [None; 4], None, Some(layers), false)
    }

    fn textures_with(
        &self,
        device: &wgpu::Device,
        page: Option<&wgpu::TextureView>,
        supplied: &HashMap<usize, wgpu::TextureView>,
        frames: [Option<&wgpu::TextureView>; 4],
        direct: Option<&wgpu::TextureView>,
        layers: Option<&crate::bundle_world::BundleLayers>,
        keep: bool,
    ) -> Option<wgpu::BindGroup> {
        let mut views = Vec::new();
        for (n, d) in self.program.dims.iter().enumerate() {
            if d.is_none() {
                continue;
            }
            let view = match self.program.stages[n] {
                // Dynamic's lightmap stage binds no page, only its sampler.
                Stage::Lightmap if dynamic_page(&self.program.pixel_options, n) => {
                    views.push((n, None));
                    continue;
                }
                Stage::Lightmap => page?.clone(),
                Stage::Engine(_) => supplied.get(&n)?.clone(),
                _ => match frames[n] {
                    Some(view) => view.clone(),
                    None => self.stage_views[n].clone()?,
                },
            };
            views.push((n, Some(view)));
        }
        let raised = self.raised_samplers(device);
        let mut entries = Vec::new();
        for (n, view) in &views {
            if let Some(view) = view {
                entries.push(wgpu::BindGroupEntry {
                    binding: 2 * *n as u32,
                    resource: wgpu::BindingResource::TextureView(view),
                });
            }
            entries.push(wgpu::BindGroupEntry {
                binding: 2 * *n as u32 + 1,
                resource: wgpu::BindingResource::Sampler(raised[*n].as_ref().unwrap_or(&self.samplers[*n])),
            });
        }
        // A sun program also binds the direct page, the sun's block and the
        // cascades; with no sun resources on the device it has no group.
        let options = &self.program.pixel_options;
        let sun = if options.sun_stage.is_some() || options.lightmap_arm.is_some() {
            Some(crate::sun_world::registered(device)?)
        } else {
            None
        };
        if let Some(sun) = &sun {
            entries.extend(sun.entries(direct));
        }
        // A bundle program binds the bundle page's layers, or the black
        // ones whose block draws the retail page.
        let retail_layers = match (options.lightmap_arm, layers) {
            (Some(_), None) if !options.dynamic_light => Some(crate::bundle_world::registered(device)?),
            _ => None,
        };
        // The paged arm binds the device's one sky visibility stand-in
        // ([`crate::sky_visibility`]); Dynamic's stage binds the device's
        // cluster constants and a draw block instead ([`crate::cluster_light`]).
        let paged = options.lightmap_arm.is_some() && !options.dynamic_light;
        let sky = paged.then(|| crate::sky_visibility::registered(device));
        let shared = options.dynamic_light.then(|| crate::cluster_light::registered(device));
        // The level's probe volume, bound with the cluster constants
        // (`ProgramSet::refilter` binds the groups again when it is replaced).
        let volume = shared.as_ref().map(|s| s.volume());
        if let (Some(shared), Some(volume)) = (&shared, &volume) {
            entries.extend(shared.clusters.entries(&shared.draw, volume));
        }
        // A branch program binds the cluster constants beside the page, and
        // the batch's draw block (off unless the group is Dynamic's).
        let branch = (paged && options.dynamic_branch).then(|| crate::cluster_light::registered(device));
        let branch_volume = branch.as_ref().map(|s| s.volume());
        if let (Some(shared), Some(volume)) = (&branch, &branch_volume) {
            let draw = layers.and_then(|l| l.draw.as_ref()).unwrap_or(&shared.draw);
            entries.extend(shared.clusters.branch_entries(draw, volume));
        }
        if paged
            && let Some(layers) = layers.or(retail_layers.as_ref())
        {
            entries.extend(layers.entries());
        }
        if let Some(sky) = &sky {
            entries.extend(sky.entries());
        }
        let key = if keep { bound_key(&entries) } else { None };
        // The views supplied at the stages (the accumulation target) tell
        // which target a kept group belongs to.
        let mut target: Vec<_> = supplied.iter().collect();
        target.sort_by_key(|(n, _)| **n);
        let target: Vec<wgpu::TextureView> = target.into_iter().map(|(_, v)| v.clone()).collect();
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = &key
            && let Some((.., group)) = kept.groups.iter().find(|(t, k, _)| *t == target && k == key)
        {
            let group = group.clone();
            kept.touch(&target);
            return Some(group);
        }
        let group = gfx::churn::create_bind_group(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("native world program textures"),
                layout: &self.textures_layout,
                entries: &entries,
            },
        );
        if let Some(key) = key {
            kept.groups.push((target.clone(), key, group.clone()));
            kept.touch(&target);
        }
        Some(group)
    }

    /// The frame's vertex and pixel uniforms, written through the submission's
    /// upload arena (the
    /// reservation path records into an isolated encoder, where a queue
    /// write would escape cancellation): for a pass whose pixel state is
    /// resolved per view (the fog layer's `PixelUniforms::fog` and
    /// `fog_color`, `crate::fog_gpu`).
    pub(crate) fn prepare_with(
        &self,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        view: &ViewInputs,
        vertex: &VertexUniforms,
        pixel: &PixelUniforms,
    ) {
        uploads.write(
            &self.vertex_buffer,
            0,
            &frame_vertex(vertex, view).to_bytes(),
        );
        uploads.write(&self.pixel_buffer, 0, &frame_pixel(pixel, view).to_bytes());
    }

    /// [`Gpu::prepare_with`]'s two blocks as writes ahead of a pass's
    /// packets (`gfx::external::ExternalDraws::writes`).
    pub(crate) fn prepare_writes(
        &self,
        view: &ViewInputs,
        vertex: &VertexUniforms,
        pixel: &PixelUniforms,
    ) -> [(wgpu::Buffer, u64, Vec<u8>); 2] {
        [
            (
                self.vertex_buffer.clone(),
                0,
                frame_vertex(vertex, view).to_bytes(),
            ),
            (
                self.pixel_buffer.clone(),
                0,
                frame_pixel(pixel, view).to_bytes().to_vec(),
            ),
        ]
    }
}

/// Shader ids the world's packets report to the pass they join (for
/// diagnostics; the pipelines are the programs' own).
pub(crate) const WORLD_CLUSTER_PROGRAM: gfx::pipeline::ShaderId =
    gfx::pipeline::ShaderId(u32::MAX - 1);
pub(crate) const WORLD_RIGID_PROGRAM: gfx::pipeline::ShaderId =
    gfx::pipeline::ShaderId(u32::MAX - 2);
/// A family batch's packets ([`ProgramSet::family_described`]).
pub const WORLD_FAMILY_PROGRAM: gfx::pipeline::ShaderId =
    gfx::pipeline::ShaderId(u32::MAX - 9);

/// The state a pipeline reports in a packet: primitive, depth
/// and stencil, and colour target (its write mask splits merged passes).
/// A pass that sets its own stencil ([`PassState::stencil`]) takes it in
/// place of `stencil`, the device's at the layer.
pub(crate) fn described_pipeline(
    shader: gfx::pipeline::ShaderId,
    color: wgpu::TextureFormat,
    depth: wgpu::TextureFormat,
    state: Option<&PassState>,
    cull: Option<Cull>,
    stencil: wgpu::StencilState,
) -> gfx::pipeline::PipelineKey {
    let (primitive, (depth_write, depth_compare)) = pipeline_state(state, cull);
    let stencil = match state.and_then(|s| s.stencil) {
        Some(own) => crate::fog_gpu::layer_stencil(&own, depth),
        None => stencil,
    };
    let (blend, write_mask) = state.map_or((None, wgpu::ColorWrites::ALL), |s| {
        (s.blend, s.color_writes)
    });
    gfx::pipeline::PipelineKey {
        shader,
        vertex_buffers: Vec::new(),
        primitive,
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth,
            depth_write_enabled: Some(depth_write),
            depth_compare: Some(depth_compare),
            stencil,
            bias: wgpu::DepthBiasState::default(),
        }),
        color_target: wgpu::ColorTargetState {
            format: color,
            blend,
            write_mask,
        },
        samples: 1,
        multiview: false,
    }
}

/// A material's rigid program on the GPU ([`RigidProgram`]): one vertex
/// uniform buffer with a slot per placement the material draws, bound at
/// that slot's dynamic offset for the placement's draws, with the
/// material's pixel uniforms and texture groups.
pub(crate) struct Rigid {
    pub(crate) program: RigidProgram,
    buffer: wgpu::Buffer,
    pub(crate) uniforms: wgpu::BindGroup,
    /// Bytes between slots (the device's offset alignment).
    stride: u64,
    /// Per slot, ascending: the placement and its rows.
    slots: Vec<(u32, ModelRows)>,
    pub(crate) pipelines: WorldPipelines,
    /// The program's stipple variant, made when a faded placement is first
    /// selected ([`Rigid::stipple_for`]).
    stipple: Option<RigidStipple>,
}

/// The number of patterns in the engine's stipple table (`0x00487288`).
pub const STIPPLE_LEVELS: usize = 17;

/// A rigid program with the polygon stipple test
/// ([`crate::object_program::stipple_module`]) for the placements the
/// structure draws faded (retail's LOD display fade): the rigid vertex
/// slots bound as for the plain program, and one pixel block per table
/// pattern ([`STIPPLE_LEVELS`]), bound at the pattern's dynamic offset, so a
/// faded draw takes its pattern's rows without a block of its own.
pub(crate) struct RigidStipple {
    pipelines: WorldPipelines,
    uniforms: wgpu::BindGroup,
    pixel: wgpu::Buffer,
    /// Bytes between the pattern blocks (the device's offset alignment).
    stride: u64,
}

/// The placements `material`'s draws in `world` name, ascending, each with
/// its rows; `None` when one has none.
pub fn rigid_slots(world: &World, material: u16) -> Option<Vec<(u32, ModelRows)>> {
    // A level slot's placements are its base material's.
    let material = crate::world::material_level(material).map_or(material, |(base, _)| base);
    let mut slots: Vec<(u32, ModelRows)> = Vec::new();
    for d in world.draws.iter().filter(|d| d.material == material) {
        let Owner::Instance(i) = d.owner else {
            continue;
        };
        if slots.last().is_some_and(|s| s.0 == i) {
            continue;
        }
        slots.push((i, *world.rows(i)?));
    }
    slots.sort_by_key(|s| s.0);
    slots.dedup_by_key(|s| s.0);
    Some(slots)
}

/// [`rigid_vertex`] of every slot, `stride` bytes apart: the slot buffer's
/// contents for one frame.
pub fn rigid_slot_bytes(
    base: &VertexUniforms,
    view: &ViewInputs,
    slots: &[(u32, ModelRows)],
    stride: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; stride * slots.len().saturating_sub(1) + VertexUniforms::SIZE];
    for (n, (_, rows)) in slots.iter().enumerate() {
        rigid_vertex(base, view, rows)
            .write_bytes(&mut out[n * stride..n * stride + VertexUniforms::SIZE]);
    }
    out
}

impl Rigid {
    /// Uploads `gpu`'s rigid program for `material`'s placements in
    /// `world`; `None` without one, or with no placement to draw.
    pub(crate) fn new(
        device: &wgpu::Device,
        gpu: &Gpu,
        world: &World,
        material: u16,
    ) -> Option<Self> {
        Self::with_slots(device, gpu, rigid_slots(world, material)?)
    }

    pub(crate) fn with_slots(
        device: &wgpu::Device,
        gpu: &Gpu,
        slots: Vec<(u32, ModelRows)>,
    ) -> Option<Self> {
        let program = gpu.program.rigid.clone()?;
        if slots.is_empty() {
            return None;
        }
        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(1));
        let size = VertexUniforms::SIZE as u64;
        let stride = size.div_ceil(align) * align;
        let mut vertex = uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT);
        if let wgpu::BindingType::Buffer {
            has_dynamic_offset,
            min_binding_size,
            ..
        } = &mut vertex.ty
        {
            *has_dynamic_offset = true;
            *min_binding_size = wgpu::BufferSize::new(size);
        }
        let stereo = program.stereo_entry.is_some();
        let uniforms_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native world rigid uniforms"),
            entries: &eye_layout(vec![vertex, uniform_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT)], stereo),
        });
        let march = crate::frame_graph::reflections::marches(&gpu.program).then(|| crate::frame_graph::reflections::layout(device));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("native world rigid program"),
            bind_group_layouts: &march_layouts(&uniforms_layout, &gpu.textures_layout, march.as_ref()),
            immediate_size: 0,
        });
        let mut initial = vec![0; (stride * (slots.len() as u64 - 1) + size) as usize];
        for (i, (_, rows)) in slots.iter().enumerate() {
            let mut v = program.vertex.clone();
            v.constants[MODEL_ROWS..MODEL_ROWS + 3].copy_from_slice(rows);
            let start = i * stride as usize;
            v.write_bytes(&mut initial[start..start + VertexUniforms::SIZE]);
        }
        let buffer = gfx::churn::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("native world rigid vertex"),
                contents: &initial,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            },
        );
        let eyes = stereo.then(|| crate::stereo::single_pass::eye_buffer(device));
        let uniforms = gfx::churn::create_bind_group(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("native world rigid uniforms"),
                layout: &uniforms_layout,
                entries: &eye_entries(
                    vec![
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &buffer,
                                offset: 0,
                                size: wgpu::BufferSize::new(size),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: gpu.pixel_buffer.as_entire_binding(),
                        },
                    ],
                    eyes.as_ref(),
                ),
            },
        );
        let source = crate::stereo::single_pass::program_source(device, &program.wgsl, program.stereo_entry.as_deref());
        let drawn_stereo = stereo && crate::stereo::single_pass::multiview(device);
        let pipelines =
            WorldPipelines::material(device, &source, layout, WORLD_RIGID_PROGRAM, program.inputs, drawn_stereo)?;
        Some(Self {
            program: *program,
            buffer,
            uniforms,
            stride,
            slots,
            pipelines,
            stipple: None,
        })
    }

    /// The stipple variant of this program over `g`'s pixel shader, made on
    /// first use. A module that does not link or validate is logged once
    /// and gives none (the stippled draws are skipped).
    fn stipple_for(&mut self, device: &wgpu::Device, g: &Gpu) -> Option<&mut RigidStipple> {
        if self.stipple.is_none() {
            let wgsl = match crate::object_program::stipple_module(&self.program.wgsl, &g.program) {
                Ok(wgsl) => wgsl,
                Err(e) => {
                    logging::error_once!(target: "native_render", "native world: a rigid program's stipple variant: {e}; it draws nothing");
                    return None;
                }
            };
            let align = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(1));
            let size = PixelUniforms::SIZE as u64;
            let stride = size.div_ceil(align) * align;
            let dynamic = |binding| {
                let mut entry = uniform_entry(binding, wgpu::ShaderStages::VERTEX_FRAGMENT);
                if let wgpu::BindingType::Buffer { has_dynamic_offset, min_binding_size, .. } = &mut entry.ty {
                    *has_dynamic_offset = true;
                    *min_binding_size = wgpu::BufferSize::new(if binding == 0 { VertexUniforms::SIZE as u64 } else { size });
                }
                entry
            };
            let stereo = self.program.stereo_entry.is_some();
            let uniforms_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("native world rigid stipple uniforms"),
                entries: &eye_layout(vec![dynamic(0), dynamic(1)], stereo),
            });
            let march = crate::frame_graph::reflections::marches(&g.program).then(|| crate::frame_graph::reflections::layout(device));
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("native world rigid stipple program"),
                bind_group_layouts: &march_layouts(&uniforms_layout, &g.textures_layout, march.as_ref()),
                immediate_size: 0,
            });
            let eyes = stereo.then(|| crate::stereo::single_pass::eye_buffer(device));
            let pixel = gfx::churn::create_buffer_init(
                device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("native world rigid stipple pixel"),
                    contents: &vec![0; (stride * (STIPPLE_LEVELS as u64 - 1) + size) as usize],
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                },
            );
            let uniforms = gfx::churn::create_bind_group(
                device,
                &wgpu::BindGroupDescriptor {
                    label: Some("native world rigid stipple uniforms"),
                    layout: &uniforms_layout,
                    entries: &eye_entries(
                        vec![
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: &self.buffer,
                                    offset: 0,
                                    size: wgpu::BufferSize::new(VertexUniforms::SIZE as u64),
                                }),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: &pixel,
                                    offset: 0,
                                    size: wgpu::BufferSize::new(size),
                                }),
                            },
                        ],
                        eyes.as_ref(),
                    ),
                },
            );
            let source = crate::stereo::single_pass::program_source(device, &wgsl, self.program.stereo_entry.as_deref());
            let drawn_stereo = stereo && crate::stereo::single_pass::multiview(device);
            let Some(pipelines) = WorldPipelines::material(device, &source, layout, WORLD_RIGID_PROGRAM, self.program.inputs, drawn_stereo) else {
                logging::error_once!(target: "native_render", "native world: a rigid program's stipple variant does not validate; it draws nothing");
                return None;
            };
            self.stipple = Some(RigidStipple { pipelines, uniforms, pixel, stride });
        }
        self.stipple.as_mut()
    }

    /// The frame's view and rows in every slot.
    pub(crate) fn prepare(&self, uploads: &mut gfx::ring::EncoderUploads<'_>, view: &ViewInputs) {
        let v = frame_vertex(&self.program.vertex, view).to_bytes();
        // Only c[0..18] and the viewport/clip tail depend on the view.
        // Every placement keeps its own original c[50..53] in the GPU block.
        uploads.repeat(
            &self.buffer,
            0,
            self.stride,
            self.slots.len(),
            &v[..VIEW_CONSTANTS * 16],
        );
        uploads.repeat(
            &self.buffer,
            VERTEX_VIEW as u64,
            self.stride,
            self.slots.len(),
            &v[VERTEX_VIEW..VERTEX_VIEW + 32],
        );
    }

    /// Upload the sampled material registers and each placement's own rows.
    pub(crate) fn prepare_sampled(
        &self, uploads: &mut gfx::ring::EncoderUploads<'_>, view: &ViewInputs, vertex: &VertexUniforms,
    ) {
        for (slot, (_, rows)) in self.slots.iter().enumerate() {
            uploads.write(&self.buffer, self.stride * slot as u64, &rigid_vertex(vertex, view, rows).to_bytes());
        }
    }

    /// [`Rigid::prepare`]'s view rows for the slots of `instances` only, as
    /// writes ahead of a pass's packets. Unknown instances are skipped.
    pub(crate) fn prepare_writes(
        &self,
        view: &ViewInputs,
        instances: impl IntoIterator<Item = u32>,
        sampled: Option<&VertexUniforms>,
    ) -> Vec<(wgpu::Buffer, u64, Vec<u8>)> {
        let v = frame_vertex(&self.program.vertex, view).to_bytes();
        let mut writes = Vec::new();
        for instance in instances {
            let Ok(slot) = self.slots.binary_search_by_key(&instance, |s| s.0) else { continue };
            let offset = self.stride * slot as u64;
            if let Some(vertex) = sampled {
                let vertex = rigid_vertex(vertex, view, &self.slots[slot].1);
                writes.push((self.buffer.clone(), offset, vertex.to_bytes()));
                continue;
            }
            writes.push((
                self.buffer.clone(),
                offset,
                v[..VIEW_CONSTANTS * 16].to_vec(),
            ));
            writes.push((
                self.buffer.clone(),
                offset + VERTEX_VIEW as u64,
                v[VERTEX_VIEW..VERTEX_VIEW + 32].to_vec(),
            ));
        }
        writes
    }

    /// The dynamic offset of `instance`'s slot.
    pub(crate) fn offset(&self, instance: u32) -> Option<u32> {
        let n = self.slots.binary_search_by_key(&instance, |s| s.0).ok()?;
        u32::try_from(n as u64 * self.stride).ok()
    }

    /// Takes `program`'s constants (same module and inputs, a
    /// [`ProgramChange::Constants`] edit): every slot written again as
    /// [`Rigid::with_slots`] writes it.
    pub(crate) fn rewrite(&mut self, queue: &wgpu::Queue, program: &RigidProgram) {
        let stride = self.stride as usize;
        let mut bytes = vec![0; stride * (self.slots.len().max(1) - 1) + VertexUniforms::SIZE];
        for (i, (_, rows)) in self.slots.iter().enumerate() {
            let mut v = program.vertex.clone();
            v.constants[MODEL_ROWS..MODEL_ROWS + 3].copy_from_slice(rows);
            v.write_bytes(&mut bytes[i * stride..i * stride + VertexUniforms::SIZE]);
        }
        queue.write_buffer(&self.buffer, 0, &bytes);
        self.program = program.clone();
    }
}

/// Each batch's texture group (`keys`: its material and lightmap page)
/// with its page of `pages` bound, and the frame groups of each material
/// with animated frames: one group per material and page, shared by its
/// batches. A batch whose material has no program, or whose group does
/// not bind, has none.
#[allow(clippy::type_complexity)]
fn bind_batches(
    device: &wgpu::Device,
    materials: &HashMap<u16, Gpu>,
    keys: &[(u16, Option<LightmapKey>)],
    pages: &HashMap<LightmapKey, Option<wgpu::TextureView>>,
) -> (Vec<Option<BatchTextures>>, HashMap<(u16, Option<LightmapKey>, [Option<u32>; 4]), wgpu::BindGroup>) {
    let mut groups = HashMap::new();
    let mut frame_groups = HashMap::new();
    let batch_groups = keys
        .iter()
        .map(|&(material, lightmap)| {
            let g = materials.get(&material)?;
            groups
                .entry((material, lightmap))
                .or_insert_with(|| {
                    let page = lightmap.and_then(|k| pages.get(&k).cloned().flatten());
                    frame_groups.extend(g.frame_groups(device, material, lightmap, page.as_ref()));
                    g.batch_binding(device, page.as_ref())
                })
                .clone()
        })
        .collect();
    (batch_groups, frame_groups)
}

impl ProgramSet {
    /// Uploads `programs` (by material) for `world`. `stage_image` decodes
    /// a stage's bitmap image; `lightmap` gives a batch's page. A material
    /// whose bitmaps do not decode is left out (it keeps stage 1's program).
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        programs: HashMap<u16, MaterialProgram>,
        stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
        lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
    ) -> Self {
        Self::with_layered(
            device,
            queue,
            world,
            programs,
            stage_image,
            lightmap,
            &HashMap::new(),
        )
    }

    pub fn with_layered(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        programs: HashMap<u16, MaterialProgram>,
        stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
        lightmap: &mut dyn FnMut(LightmapKey) -> Option<Image>,
        layered: &HashMap<(map::TagId, u32), crate::light_gpu::LayeredImage>,
    ) -> Self {
        let mut materials = HashMap::new();
        let mut rigid = HashMap::new();
        let mut images = HashMap::new();
        // A program with a sun stage binds the device's sun resources.
        if programs.values().any(|p| p.pixel_options.sun_stage.is_some() || p.pixel_options.lightmap_arm.is_some()) {
            crate::sun_world::shared(device, queue);
        }
        // A bundle program binds the black layers until a bundle is installed.
        if programs.values().any(|p| p.pixel_options.lightmap_arm.is_some()) {
            crate::bundle_world::retail(device, queue);
        }
        let mut dropped = HashMap::new();
        for (material, program) in programs {
            let stages = (program.stages, program.dims, program.signed, program.frame_images.clone());
            let g = material_gpu(device, queue, program, stage_image, layered, &mut images);
            if let Some(g) = g {
                if let Some(r) = Rigid::new(device, &g, world, material) {
                    rigid.insert(material, r);
                }
                materials.insert(material, g);
            } else {
                dropped.insert(material, upload_refusal(&stages, &images));
            }
        }
        // The pages the program batches sample, each uploaded once.
        let mut pages: HashMap<LightmapKey, Option<wgpu::TextureView>> = HashMap::new();
        for b in &world.batches {
            if let (true, Some(k)) = (materials.contains_key(&b.material), b.lightmap) {
                pages.entry(k).or_insert_with(|| {
                    lightmap(k).map(|i| texture(device, queue, &i, "native world lightmap"))
                });
            }
        }
        let batch_keys: Vec<_> = world.batches.iter().map(|b| (b.material, b.lightmap)).collect();
        let filtering = crate::options::texture_filtering_clamp();
        let (batch_groups, frame_groups) = bind_batches(device, &materials, &batch_keys, &pages);
        Self {
            materials,
            rigid,
            batch_groups,
            relit: None,
            sun: None,
            bundle: None,
            sky: None,
            clusters: None,
            volume: None,
            volume_generation: crate::cluster_light::volume_generation(),
            cull: InheritedCull::default(),
            pages,
            frame_groups,
            batch_keys,
            batch_clusters: batch_clusters(world),
            filtering,
            sun_generation: crate::sun_world::registered(device).map_or(0, |s| s.generation),
            families: Vec::new(),
            level_water: None,
            dropped,
        }
    }

    /// Installs the game's `family` of the level's materials, bound to the
    /// world's batches by its game crate ([`crate::family::ShaderFamily`]),
    /// in place of any installed family of `name`: `None` removes it. The
    /// family holds nothing for a world with no batch of its materials.
    pub fn install_family(&mut self, name: &str, family: Option<Box<dyn crate::family::ShaderFamily>>) {
        self.families.retain(|f| f.name() != name);
        self.families.extend(family);
    }

    /// The installed families, in the order they were installed.
    pub fn families(&self) -> impl Iterator<Item = &dyn crate::family::ShaderFamily> {
        self.families.iter().map(|f| &**f)
    }

    /// The installed family of type `T`: a game crate reaches its own.
    pub fn family<T: crate::family::ShaderFamily>(&self) -> Option<&T> {
        self.families.iter().find_map(|f| f.as_any().downcast_ref())
    }

    /// [`ProgramSet::family`], mutable.
    pub fn family_mut<T: crate::family::ShaderFamily>(&mut self) -> Option<&mut T> {
        self.families.iter_mut().find_map(|f| f.as_any_mut().downcast_mut())
    }

    /// Binds the level's water, built by its game's crate over the game-
    /// neutral water module (docs/engine/native-render/water.md); `None`
    /// leaves the level with none.
    pub fn install_level_water(&mut self, water: Option<crate::water::gpu::Water>) {
        self.level_water = water;
    }

    /// The level's water, when it has any.
    pub(crate) fn level_water(&self) -> Option<&crate::water::gpu::Water> {
        self.level_water.as_ref()
    }

    /// Whether `material` draws as a family look, which keeps no program
    /// state.
    pub fn has_family(&self, material: u16) -> bool {
        self.families.iter().any(|f| f.has(material))
    }

    /// Whether batch `index` is bound as a family batch.
    pub(crate) fn has_family_batch(&self, index: usize) -> bool {
        self.families.iter().any(|f| f.has_batch(index))
    }

    /// Batch `index`'s family pipeline, view group and own group.
    pub(crate) fn family_batch(
        &self,
        index: usize,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, &wgpu::BindGroup)> {
        self.families.iter().find(|f| f.has_batch(index))?.batch(index, material, color, depth, stencil)
    }

    /// What a world packet drawing family batch `index` reports to the
    /// pass it joins: the state [`ProgramSet::family_batch`]'s pipeline was
    /// made with.
    pub(crate) fn family_described(
        &self,
        index: usize,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<gfx::pipeline::PipelineKey> {
        self.families.iter().find(|f| f.has_batch(index))?.described(material, color, depth, stencil)
    }

    /// Makes the families' pipelines for these formats and stencil state;
    /// true when there is nothing to make or every one is made.
    pub(crate) fn family_pipelines(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> bool {
        let mut all = true;
        for family in &mut self.families {
            all &= family.pipelines(device, color, depth, stencil);
        }
        all
    }

    /// Makes the baked layers 1 to 5 (red, green, blue, sun, shade) of every
    /// bundle page match the Lighting value drawing now
    /// ([`crate::bundle_world::layers_needed`], [`crate::sun_world::receive_enabled`]):
    /// uploaded from the kept bundle when a value that reads them draws,
    /// replaced by the one-texel zero layer under Dynamic. The bundle groups
    /// are bound again. Returns whether it changed them.
    pub(crate) fn sync_baked_layers(&mut self, device: &wgpu::Device) -> bool {
        let dynamic = crate::sun_world::receive_enabled();
        let Some(b) = self.bundle.as_mut() else { return false };
        if b.mode_dynamic == dynamic {
            return false;
        }
        b.mode_dynamic = dynamic;
        let Some(want) = crate::bundle_world::vectors_step(b.vectors, dynamic) else { return false };
        let zero = b.dynamic.zero.clone();
        if want {
            // Read from the file and dropped after the upload; refused, with
            // the zero layers kept, when the file is not the installed bundle.
            let Some(file) = &b.source else { return false };
            let bundle = match crate::bundle_world::reread(&file.path, &file.state_hash) {
                Ok(bundle) => bundle,
                Err(why) => {
                    logging::gap!((), "the baked lightmap layers are not read again: {why}; the world keeps drawing without them until the map reloads");
                    return false;
                }
            };
            let queue = file.queue.clone();
            for (number, (views, _)) in b.pages.iter_mut() {
                let Some(page) = bundle.pages.iter().find(|p| p.index == u32::from(*number)) else { continue };
                let rest = crate::bundle_world::upload_vectors(device, &queue, page);
                views[1..].clone_from_slice(&rest);
            }
            drop(bundle);
        } else {
            for (views, _) in b.pages.values_mut() {
                views[1..].fill(zero.clone());
            }
        }
        b.vectors = want;
        self.rebind_bundle(device);
        true
    }

    /// The bundle's three arms' groups made again from the pages as they
    /// are ([`BundleBatches::layers`]); an accumulating batch keeps its
    /// per-draw group and takes the new layers.
    fn rebind_bundle(&mut self, device: &wgpu::Device) {
        let keys = &self.batch_keys;
        let Some(bundle) = &mut self.bundle else { return };
        for n in 0..3 {
            let mut made: HashMap<(u16, LightmapKey, u32), Option<BatchTextures>> = HashMap::new();
            let mut batches = std::mem::take(&mut bundle.batches[n]);
            for ((batch, key), &cluster) in batches.iter_mut().zip(keys).zip(&self.batch_clusters) {
                let (Some(batch), Some(gpu), Some(k)) = (batch.as_mut(), self.materials.get(&key.0), key.1) else { continue };
                let (Some(mut layers), Some(page)) = (bundle.layers(k.page, n), self.pages.get(&k).and_then(Option::as_ref)) else {
                    continue;
                };
                if n == ARM_DYNAMIC {
                    layers.draw = bundle.draws.get(&cluster).cloned();
                }
                if let BatchTextures::Accumulation { layers: held, .. } = batch {
                    *held = Some(layers);
                    continue;
                }
                let group = made.entry((key.0, k, cluster)).or_insert_with(|| gpu.textures_bundle(device, Some(page), &layers).map(BatchTextures::Resident));
                if let Some(group) = group {
                    *batch = group.clone();
                }
            }
            bundle.batches[n] = batches;
        }
    }

    /// Binds the batch, frame, relit and sun groups again when the Texture
    /// Filtering row's clamp ([`crate::options::texture_filtering_clamp`])
    /// is not the one they were built with, so a change of the row reaches
    /// the world's stages at the next draw
    /// (docs/engine/native-render/post/graphics-options.md, "Texture
    /// Filtering"). The programs and pipelines stay; the groups are made
    /// as the load made them, from the kept pages. Returns whether it
    /// bound them again.
    pub(crate) fn refilter(&mut self, device: &wgpu::Device) -> bool {
        // The baked layers follow the Lighting value drawing now, at the
        // same points the groups are checked.
        self.sync_baked_layers(device);
        let clamp = crate::options::texture_filtering_clamp();
        // The groups that bind the sun's cascades are made again when the
        // array was built or freed ([`crate::sun_world::cascade_generation`]).
        let sun = crate::sun_world::registered(device).map_or(0, |s| s.generation);
        // And the groups that bind Dynamic's probe volume, when a level
        // replaced the device's ([`ProgramSet::install_volume`]).
        let volume = crate::cluster_light::volume_generation();
        if clamp == self.filtering && sun == self.sun_generation && volume == self.volume_generation {
            return false;
        }
        self.filtering = clamp;
        self.sun_generation = sun;
        self.volume_generation = volume;
        let (batch_groups, frame_groups) = bind_batches(device, &self.materials, &self.batch_keys, &self.pages);
        self.batch_groups = batch_groups;
        self.frame_groups = frame_groups;
        let keys = &self.batch_keys;
        if let Some(relit) = &mut self.relit {
            let mut made: HashMap<(u16, Option<LightmapKey>), (Option<BatchTextures>, Option<BatchTextures>)> = HashMap::new();
            for (batch, key) in relit.iter_mut().zip(keys) {
                let (Some(batch), Some(gpu)) = (batch.as_mut(), self.materials.get(&key.0)) else { continue };
                let (on, off) = made.entry(*key).or_insert_with(|| {
                    (gpu.batch_binding(device, Some(&batch.pages[0])), gpu.batch_binding(device, Some(&batch.pages[1])))
                });
                // A group that does not bind again keeps the one it had.
                if let (Some(on), Some(off)) = (on, off) {
                    (batch.on, batch.off) = (on.clone(), off.clone());
                }
            }
        }
        if let Some(sun) = &mut self.sun {
            let mut made: HashMap<(u16, Option<LightmapKey>), Option<BatchTextures>> = HashMap::new();
            for (batch, key) in sun.batches.iter_mut().zip(keys) {
                let (Some(batch), Some(gpu), Some((i, d))) =
                    (batch.as_mut(), self.materials.get(&key.0), key.1.and_then(|k| sun.pages.get(&k)))
                else {
                    continue;
                };
                let group = made.entry(*key).or_insert_with(|| {
                    gpu.textures_sun(device, Some(i), Some(d)).map(BatchTextures::Resident)
                });
                if let Some(group) = group {
                    *batch = group.clone();
                }
            }
        }
        self.rebind_bundle(device);
        if let Some(sky) = &mut self.sky {
            let mut made = HashMap::new();
            for ((batch, key), &cluster) in sky.batches.iter_mut().zip(&self.batch_keys).zip(&self.batch_clusters) {
                let (Some(BatchTextures::Resident(group)), Some(gpu), Some(page)) =
                    (batch.as_mut(), self.materials.get(&key.0), key.1.and_then(|k| self.pages.get(&k)).and_then(Option::as_ref))
                else {
                    continue;
                };
                let made = made.entry((*key, cluster)).or_insert_with(|| {
                    let mut layers = sky.layers.clone();
                    layers.draw = sky.draws.get(&(cluster, false)).cloned();
                    gpu.textures_bundle(device, Some(page), &layers)
                });
                if let Some(made) = made {
                    *group = made.clone();
                }
            }
            // The frame groups again, each with the layers it was made with.
            for (&(material, lightmap, cluster, choice), group) in &mut sky.frames {
                let Some(gpu) = self.materials.get(&material) else { continue };
                let decoded = lightmap.and_then(|k| self.pages.get(&k)).and_then(Option::as_ref);
                let Some(page) = decoded.or(sky.stand_in.as_ref()) else { continue };
                let layers = if gpu.program.pixel_options.dynamic_branch {
                    crate::bundle_world::BundleLayers { draw: sky.draws.get(&(cluster, decoded.is_none())).cloned(), ..sky.layers.clone() }
                } else {
                    sky.layers.clone()
                };
                if let Some(made) = gpu.sky_frame_group(device, page, &layers, choice) {
                    *group = made;
                }
            }
        }
        true
    }

    /// Bind complete reconstructed RGBA pages at the same sampler slots as
    /// retail. Both arms share all other stage views, programs and uniforms.
    /// Publish only after every lightmap-using batch has both bindings.
    pub fn install_relight(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World,
        [on, off]: &[HashMap<LightmapKey, Image>; 2],
    ) -> Result<(), &'static str> {
        let mut pages = HashMap::new();
        let mut groups = HashMap::new();
        let mut batches = Vec::with_capacity(world.batches.len());
        for (index, batch) in world.batches.iter().enumerate() {
            let gpu = self.materials.get(&batch.material).ok_or("world material unavailable")?;
            if !gpu.program.samples_lightmap() {
                batches.push(None);
                continue;
            }
            if gpu.has_frames() {
                return Err("a world material that samples the lightmap also binds animated frames");
            }
            let key = batch.lightmap.ok_or("world batch has no lightmap key")?;
            self.lit_batch_binding(index, crate::lighting::Lighting::Retail).ok_or("world batch has no retail binding")?;
            let (on_view, off_view, changed) = match pages.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let a = on.get(&key).ok_or("lamp-on lightmap page missing")?;
                    let b = off.get(&key).ok_or("lamp-off lightmap page missing")?;
                    e.insert((texture(device, queue, a, "lamp on"), texture(device, queue, b, "lamp off"), a != b))
                }
            };
            let bindings = match groups.entry((batch.material, key)) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(RelitBatch {
                    on: gpu.batch_binding(device, Some(on_view)).ok_or("lamp-on binding unavailable")?,
                    off: gpu.batch_binding(device, Some(off_view)).ok_or("lamp-off binding unavailable")?,
                    pages: [on_view.clone(), off_view.clone()],
                    changed: *changed,
                }),
            };
            batches.push(Some(bindings.clone()));
        }
        if !batches.iter().flatten().any(|b| b.changed) {
            return Err("no native world batch samples a changed lightmap page");
        }
        self.relit = Some(batches);
        Ok(())
    }

    /// Bind the split's pages for the Dynamic row: every batch that samples
    /// the lightmap gets a group with its indirect page `I` (`pages[0]`) and
    /// its direct page `D` (`pages[1]`), and the sun's direction
    /// `to_sun` is kept for the view's block. Published only when every
    /// lightmap batch has its group, and every lightmap material's program
    /// is a sun program ([`compile_section_lit`]).
    pub fn install_sun(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World,
        [indirect, direct]: &[HashMap<LightmapKey, Image>; 2], to_sun: [f32; 3],
    ) -> Result<(), &'static str> {
        let mut pages: HashMap<LightmapKey, (wgpu::TextureView, wgpu::TextureView)> = HashMap::new();
        let mut groups: HashMap<(u16, LightmapKey), BatchTextures> = HashMap::new();
        let mut batches = Vec::with_capacity(world.batches.len());
        for batch in &world.batches {
            let gpu = self.materials.get(&batch.material).ok_or("world material unavailable")?;
            if !gpu.program.samples_lightmap() {
                batches.push(None);
                continue;
            }
            if gpu.program.pixel_options.sun_stage.is_none() {
                return Err("a world material that samples the lightmap is not a sun program");
            }
            if gpu.has_frames() {
                return Err("a world material that samples the lightmap also binds animated frames");
            }
            let key = batch.lightmap.ok_or("world batch has no lightmap key")?;
            if let std::collections::hash_map::Entry::Vacant(e) = pages.entry(key) {
                let i = indirect.get(&key).ok_or("indirect lightmap page missing")?;
                let d = direct.get(&key).ok_or("direct lightmap page missing")?;
                e.insert((texture(device, queue, i, "sun indirect"), texture(device, queue, d, "sun direct")));
            }
            let (i, d) = &pages[&key];
            let group = match groups.get(&(batch.material, key)) {
                Some(group) => group.clone(),
                None => {
                    let group = if gpu.program.texaccum_stages().contains(&true) {
                        BatchTextures::Accumulation { page: Some(i.clone()), direct: Some(d.clone()), layers: None }
                    } else {
                        BatchTextures::Resident(gpu.textures_sun(device, Some(i), Some(d)).ok_or("sun binding unavailable")?)
                    };
                    groups.insert((batch.material, key), group.clone());
                    group
                }
            };
            batches.push(Some(group));
        }
        if batches.iter().flatten().next().is_none() {
            return Err("no native world batch samples a lightmap page");
        }
        self.sun = Some(SunBatches { batches, pages, to_sun });
        Ok(())
    }

    /// Whether the world has a live sun to cast: a sun split's, a
    /// bundle's with a sun, or the sun a family's level names
    /// ([`crate::family::ShaderFamily::to_sun`]).
    pub(crate) fn has_sun(&self) -> bool {
        self.sun.is_some()
            || self.bundle.as_ref().is_some_and(|b| b.to_sun.is_some())
            || self.family_sun().is_some()
            || self.sky_sun().is_some()
    }

    /// The unit vector towards the installed sun (the bundle's first; last
    /// the sky's, which the no-bake path lights with).
    pub(crate) fn sun_direction(&self) -> Option<[f32; 3]> {
        self.bundle
            .as_ref()
            .and_then(|b| b.to_sun)
            .or_else(|| self.sun.as_ref().map(|s| s.to_sun))
            .or_else(|| self.family_sun())
            .or_else(|| self.sky_sun().map(|s| s.to_sun))
    }

    /// Whether [`Self::sun_direction`] is the sun a family's level names
    /// (retail's own, not a bake of ours): the clouds then take it
    /// under every Lighting value, as the Sun Glare does.
    pub(crate) fn sun_is_sky(&self) -> bool {
        self.bundle.as_ref().and_then(|b| b.to_sun).is_none() && self.sun.is_none() && self.family_sun().is_some()
    }

    fn family_sun(&self) -> Option<[f32; 3]> {
        self.families.iter().find_map(|f| f.to_sun())
    }

    pub(crate) fn discard_sun(&mut self) -> bool {
        let bundle = self.bundle.take().is_some();
        self.sun.take().is_some() || bundle
    }

    /// Whether our lightmap bundle is installed.
    pub fn has_bundle(&self) -> bool {
        self.bundle.is_some()
    }

    /// Bind our lightmap bundle (docs/engine/native-render/lighting/gpu-lightmaps.md,
    /// "What layer 3 draws") for the Lightmaps row's Rebaked: every batch
    /// that samples the lightmap gets two groups, its retail page and the
    /// bundle page of the same number with the arm's block, the sun shaded
    /// by its baked `V` in one and by the cascades in the other. `k` is the
    /// sun's colour times its power and `to_sun` the direction the sun layer
    /// was baked with (`None`, and `k` black, for a bundle with no sun),
    /// which the Dynamic block carries so the arm turns the live sun into
    /// each texel's frame (`LightmapArmBlock::with_baked_sun`). Published only when every
    /// lightmap batch has both groups and every lightmap material's program
    /// is a bundle program ([`bundle_scope`]).
    pub fn install_bundle(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World,
        bundle: &level_packs::lightmap_bundle::Bundle, k: [f32; 3], to_sun: Option<[f32; 3]>,
    ) -> Result<(), &'static str> {
        self.install_bundle_from(device, queue, world, bundle, None, k, to_sun)
    }

    /// [`Self::install_bundle`] with `file`, the bundle's path: the set keeps
    /// the path and the bundle's state hash, not the bundle, and holds the
    /// baked layers 1 to 5 only while a Lighting value that reads them draws
    /// ([`Self::sync_baked_layers`]), reading the file again when one does.
    /// Under Dynamic they are not uploaded.
    pub fn install_bundle_kept(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World,
        bundle: &level_packs::lightmap_bundle::Bundle, file: Option<&std::path::Path>, k: [f32; 3], to_sun: Option<[f32; 3]>,
    ) -> Result<(), &'static str> {
        self.install_bundle_from(device, queue, world, bundle, file, k, to_sun)
    }

    fn install_bundle_from(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World,
        bundle: &level_packs::lightmap_bundle::Bundle, file: Option<&std::path::Path>,
        k: [f32; 3], to_sun: Option<[f32; 3]>,
    ) -> Result<(), &'static str> {
        use level_packs::lightmap_bundle::{HALO2_VECTOR_SCALE, Transfer};
        use psh::LightmapArmBlock;
        // The bundle's light is linear in page units; the arm encodes it
        // as the retail page's value (gpu-lightmaps.md, "Units").
        let gamma = match bundle.manifest.transfer {
            Some(Transfer::Linear) => false,
            Some(Transfer::Gamma22) => true,
            None => return Err("the bundle names no transfer: it was baked before page units"),
        };
        let base = |live| LightmapArmBlock::bundle(k, HALO2_VECTOR_SCALE, live).with_gamma(gamma).with_baked_sun(to_sun);
        let mut out = BundleBatches {
            draws: HashMap::new(),
            batches: [Vec::new(), Vec::new(), Vec::new()],
            pages: HashMap::new(),
            // Without the bundle kept the layers cannot come back: all
            // are held. With it, the vectors wait for a value that reads them.
            vectors: file.is_none() || crate::bundle_world::layers_needed(crate::sun_world::receive_enabled())[1],
            mode_dynamic: crate::sun_world::receive_enabled(),
            source: file.map(|path| BakedFile { path: path.to_owned(), state_hash: bundle.manifest.state_hash, queue: queue.clone() }),
            remaps: HashMap::new(),
            to_sun,
            dynamic: crate::bundle_world::dynamic_layers(device, queue),
            dynamic_blocks: HashMap::new(),
            campaign_evolved_blocks: HashMap::new(),
            bicubic: std::sync::atomic::AtomicBool::new(bicubic_now()),
        };
        let mut groups: HashMap<(u16, LightmapKey, u32), [BatchTextures; 3]> = HashMap::new();
        // The clusters the set was built with, when it was built over this world.
        let clusters_of = if self.batch_clusters.len() == world.batches.len() { self.batch_clusters.clone() } else { batch_clusters(world) };
        for (batch_index, batch) in world.batches.iter().enumerate() {
            let gpu = self.materials.get(&batch.material).ok_or("world material unavailable")?;
            if !gpu.program.samples_lightmap() {
                out.batches.iter_mut().for_each(|b| b.push(None));
                continue;
            }
            if gpu.program.pixel_options.lightmap_arm.is_none() {
                return Err("a world material that samples the lightmap is not a bundle program");
            }
            if gpu.has_frames() {
                return Err("a world material that samples the lightmap also binds animated frames");
            }
            let key = batch.lightmap.ok_or("world batch has no lightmap key")?;
            if let std::collections::hash_map::Entry::Vacant(e) = out.pages.entry(key.page) {
                let page = bundle.pages.iter().find(|p| p.index == u32::from(key.page)).ok_or("the bundle has no page the world samples")?;
                let bicubic = bicubic_now();
                let blocks = [(false, false), (true, true), (false, true)].map(|(live, soft)| {
                    let block = crate::bundle_world::page_block(page, base(live)).with_sky_ambient(live).with_look(soft, soft && bicubic);
                    if live {
                        out.dynamic_blocks.insert(key.page, block);
                        crate::bundle_world::block_writable(device, block)
                    } else if soft {
                        out.campaign_evolved_blocks.insert(key.page, block);
                        crate::bundle_world::block_writable(device, block)
                    } else {
                        crate::bundle_world::block(device, block)
                    }
                });
                out.remaps.insert(key.page, crate::bundle_world::upload_remap(device, queue, bundle, page));
                let ambient = crate::bundle_world::upload_ambient(device, queue, page);
                let rest: [wgpu::TextureView; 5] = if out.vectors {
                    crate::bundle_world::upload_vectors(device, queue, page)
                } else {
                    std::array::from_fn(|_| out.dynamic.zero.clone())
                };
                let layers: [wgpu::TextureView; 6] = std::array::from_fn(|i| if i == 0 { ambient.clone() } else { rest[i - 1].clone() });
                e.insert((layers, blocks));
            }
            let cluster = clusters_of[batch_index];
            let pair = match groups.get(&(batch.material, key, cluster)) {
                Some(pair) => pair.clone(),
                None => {
                    let page = self.pages.get(&key).and_then(Option::as_ref).ok_or("a retail lightmap page did not decode")?;
                    let mut made = Vec::with_capacity(3);
                    for n in 0..3 {
                        let mut layers = out.layers(key.page, n).ok_or("bundle page missing")?;
                        if n == ARM_DYNAMIC && gpu.program.pixel_options.dynamic_branch {
                            let buffer = out.draws
                                .entry(cluster)
                                .or_insert_with(|| crate::cluster_light::draw_buffer(device, crate::cluster_light::DrawBlock::dynamic(cluster, gamma)));
                            layers.draw = Some(buffer.clone());
                        }
                        // An accumulating pass (a lighting pass over the
                        // colour its layer-1 pass left in the target) binds
                        // the target per draw, beside these layers.
                        made.push(if gpu.program.texaccum_stages().contains(&true) {
                            BatchTextures::Accumulation { page: Some(page.clone()), direct: None, layers: Some(layers) }
                        } else {
                            BatchTextures::Resident(gpu.textures_bundle(device, Some(page), &layers).ok_or("bundle binding unavailable")?)
                        });
                    }
                    let pair: [BatchTextures; 3] = made.try_into().map_err(|_| "bundle binding unavailable")?;
                    groups.insert((batch.material, key, cluster), pair.clone());
                    pair
                }
            };
            for (b, g) in out.batches.iter_mut().zip(pair) {
                b.push(Some(g));
            }
        }
        if out.batches[0].iter().flatten().next().is_none() {
            return Err("no native world batch samples a lightmap page");
        }
        self.bundle = Some(out);
        Ok(())
    }

    /// Lighting Dynamic on a BSP with no bundle of ours (dynamic-live-gi.md,
    /// "No bake"): every lightmap batch whose program has the arm (the
    /// world compiled under [`bundle_scope`]) gets a group with its retail
    /// page (which the arm does not draw; a white stand-in where the batch
    /// has no page, as a level with no lightmap) and no baked layer, under
    /// a block that takes the live sky term as the ambient and `sun`, the
    /// sun the level's sky names, as its live sun: `N.L` on the bump or
    /// vertex normal under the cascades, its `k` written each Dynamic frame
    /// ([`Self::sky_write`]). With no `sun` the block has none and Dynamic
    /// draws the sky term alone. A material with animated bitmap frames
    /// also gets a sky group for every choice of frame images, by cluster
    /// ([`Self::sky_frame_group`]). Answers how many lightmap batches could
    /// not take it (no arm, animated frames in an accumulating pass, a
    /// frame choice that does not bind): those draw retail's page under
    /// Dynamic, which the caller logs. Refused when no batch takes it.
    pub fn install_sky(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, world: &World, sun: Option<crate::nobake::AuthoredSun>,
    ) -> Result<usize, &'static str> {
        let block = sky_block([0.0; 3], sun, crate::nobake::sky_gain());
        let d = crate::bundle_world::dynamic_layers(device, queue);
        let buffer = crate::bundle_world::block_writable(device, block);
        let layers = crate::bundle_world::BundleLayers {
            views: [d.ambient.clone(), d.zero.clone(), d.zero.clone(), d.zero.clone(), d.zero.clone(), d.zero.clone()],
            block: buffer.clone(),
            remap: d.remap.clone(),
            draw: None,
        };
        let mut stand_in: Option<wgpu::TextureView> = None;
        let mut groups: HashMap<(u16, Option<LightmapKey>, u32), Option<BatchTextures>> = HashMap::new();
        let mut frames = HashMap::new();
        let mut draws = HashMap::new();
        let mut batches = Vec::with_capacity(world.batches.len());
        let mut missing = 0;
        let mut gaps = std::collections::BTreeMap::new();
        // The clusters the set was built with, when it was built over this world.
        let clusters_of = if self.batch_clusters.len() == world.batches.len() { self.batch_clusters.clone() } else { batch_clusters(world) };
        for (batch_index, batch) in world.batches.iter().enumerate() {
            let Some(gpu) = self.materials.get(&batch.material).filter(|g| g.program.samples_lightmap()) else {
                batches.push(None);
                continue;
            };
            let arm = gpu.program.pixel_options.lightmap_arm.is_some();
            let framed = gpu.has_frames();
            let accumulates = gpu.program.texaccum_stages().contains(&true);
            let group = if arm && !(framed && accumulates) {
                let cluster = clusters_of[batch_index];
                // The sky groups are Dynamic's alone: the stage is on, in
                // the batch's cluster.
                let decoded = batch.lightmap.and_then(|key| self.pages.get(&key).and_then(Option::as_ref));
                let layers = if gpu.program.pixel_options.dynamic_branch {
                    let buffer = draws.entry((cluster, decoded.is_none())).or_insert_with(|| {
                        let mut draw = crate::cluster_light::DrawBlock::dynamic(cluster, false);
                        draw.missing_page = decoded.is_none();
                        crate::cluster_light::draw_buffer(device, draw)
                    });
                    crate::bundle_world::BundleLayers { draw: Some(buffer.clone()), ..layers.clone() }
                } else {
                    layers.clone()
                };
                groups
                    .entry((batch.material, batch.lightmap, cluster))
                    .or_insert_with(|| {
                        // The stand-in satisfies the binding only. Its white
                        // texel must never become the surface's daylight.
                        let page = match decoded {
                            Some(page) => page.clone(),
                            None => stand_in.get_or_insert_with(|| texture(device, queue, &Image::solid([255; 4]), "no-bake page")).clone(),
                        };
                        if accumulates {
                            return Some(BatchTextures::Accumulation { page: Some(page), direct: None, layers: Some(layers.clone()) });
                        }
                        // A material with animated frames draws the group of
                        // the frame's choice; it takes the sky only when every
                        // choice binds, so a frame never falls back to the page.
                        if framed {
                            let choices = gpu.frame_choices();
                            let made: Vec<_> = choices.iter().filter_map(|&c| Some((c, gpu.sky_frame_group(device, &page, &layers, c)?))).collect();
                            if choices.is_empty() || made.len() != choices.len() {
                                return None;
                            }
                            frames.extend(made.into_iter().map(|(c, g)| ((batch.material, batch.lightmap, cluster, c), g)));
                        }
                        gpu.textures_bundle(device, Some(&page), &layers).map(BatchTextures::Resident)
                    })
                    .clone()
            } else {
                None
            };
            if group.is_none() {
                missing += 1;
                gaps.entry(batch.material).or_insert_with(|| sky_gap_why(arm, framed, accumulates));
            }
            batches.push(group);
        }
        if batches.iter().flatten().next().is_none() {
            return Err("no native world batch that samples a lightmap draws through the arm");
        }
        self.sky = Some(SkyBatches { draws, batches, layers, sun, block: buffer, gaps, frames, clusters: clusters_of, stand_in });
        Ok(missing)
    }

    /// Dynamic's cluster constants: `set` (shared with tooling) is followed
    /// each frame from `day`, the level's authored sky
    /// ([`Self::cluster_writes`]). Call before the set is moved into a world.
    pub fn install_clusters(&mut self, device: &wgpu::Device, set: crate::cluster_light::SharedClusters, day: crate::cluster_light::SkyFollow) {
        self.clusters = Some(ClusterState {
            set,
            day,
            shared: crate::cluster_light::registered(device),
            written: std::sync::atomic::AtomicU64::new(u64::MAX),
        });
    }

    /// Dynamic's probe volume (`level_world::gi_volume`): its texture is
    /// uploaded to the device's shared one, which the lit groups bind
    /// ([`Self::refilter`] binds the groups again), and its header is
    /// written with the cluster constants ([`Self::cluster_writes`]). Call
    /// with [`Self::install_clusters`], before the set is moved into a world.
    pub fn install_volume(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, volume: Arc<crate::level_world::gi_volume::GiVolume>) {
        let gpu = crate::level_world::gi_volume::GiGpu::of(device, queue, &volume);
        crate::cluster_light::registered(device).set_volume(gpu);
        // Each interior cluster's record names its grid in the atlas.
        if let Some(state) = &self.clusters {
            state.set.lock().unwrap_or_else(|e| e.into_inner()).set_boxes(&volume.layout.records());
        }
        self.volume = Some(volume);
    }

    /// The installed probe volume.
    pub fn volume(&self) -> Option<&Arc<crate::level_world::gi_volume::GiVolume>> {
        self.volume.as_ref()
    }

    /// The per-frame probe volume step for `to_sun`, the live direction
    /// towards the sun: a finished background bake of the sun's bounce is
    /// written to the texture, and one starts when the sun has moved
    /// ([`crate::level_world::gi_volume::GiVolume::poll`]).
    pub(crate) fn volume_frame(&self, device: &wgpu::Device, queue: &wgpu::Queue, to_sun: [f32; 3]) {
        let Some(volume) = &self.volume else { return };
        if let Some(bytes) = volume.poll(to_sun) {
            crate::cluster_light::registered(device).volume().write(queue, &bytes);
        }
    }

    /// Whether cluster constants are installed.
    pub fn has_clusters(&self) -> bool {
        self.clusters.is_some()
    }

    /// The frame's cluster constants: the authored sky under the live
    /// light's tint (`tint`, 1 at the authored sun;
    /// `atmosphere::sky_mean_tint`) and the night's share, followed into the
    /// set, and the buffer's writes when the set changed (the sky, an
    /// override or the first frame). The sun's direction, colour and strength
    /// are the sun block's: the record holds the authored sun.
    pub(crate) fn cluster_writes(&self, tint: [f32; 3], night: Option<&crate::cluster_light::NightShare>) -> Vec<crate::sun_tiles_gpu::BufferWrite> {
        use std::sync::atomic::Ordering;
        let Some(state) = &self.clusters else { return Vec::new() };
        let mut sky = crate::cluster_light::dials::apply(state.day);
        sky.hemisphere = sky.hemisphere.map(|h| std::array::from_fn(|c| h[c] * tint[c]));
        if let Some(n) = night {
            sky = sky.with_night(n);
        }
        let mut set = state.set.lock().unwrap_or_else(|e| e.into_inner());
        let gain = crate::cluster_light::dials::ambient() / crate::cluster_light::dials::AMBIENT;
        set.follow_tinted(&sky, tint.map(|c| c * gain), night.map_or(0.0, |n| n.night.clamp(0.0, 1.0)));
        // The probe volume's header follows the dials each frame.
        let mut header = crate::cluster_light::gi_header(self.volume.as_ref().filter(|v| v.ready()).map(|v| v.layout.atlas));
        let suns = self.sun_direction().zip(crate::sun_live::noted_light().map(|l| l.to_sun));
        header.set_daylight(tint.map(|v| v * gain), night.map_or(0.0, |n| n.night.clamp(0.0, 1.0)), suns, crate::sun_live::scale());
        let mut writes = vec![state.shared.clusters.header_write(&header)];
        if state.written.swap(set.generation(), Ordering::Relaxed) != set.generation() {
            writes.extend(state.shared.clusters.writes(&set));
        }
        writes
    }

    /// The sun the sky groups light with ([`Self::install_sky`]): the
    /// no-bake path's, `None` with a bundle or with no sky sun.
    pub fn sky_sun(&self) -> Option<crate::nobake::AuthoredSun> {
        self.sky.as_ref().and_then(|s| s.sun).filter(|_| self.bundle.is_none())
    }

    /// The sky groups' block for this frame: the sun's `k` (page units,
    /// the dial times the live sun's strength and colour) and the sky
    /// term's `gain`. `None` without sky groups.
    pub(crate) fn sky_write(&self, k: [f32; 3], gain: f32) -> Option<crate::sun_tiles_gpu::BufferWrite> {
        let sky = self.sky.as_ref()?;
        Some((sky.block.clone(), 0, sky_block(k, sky.sun, gain).to_bytes()))
    }

    /// The Dynamic blocks again when the stereo draw has
    /// started or stopped since they were written, with the four-tap
    /// `ambient` off in it; empty otherwise (and with no bundle).
    pub(crate) fn bundle_look_writes(&self) -> Vec<crate::sun_tiles_gpu::BufferWrite> {
        use std::sync::atomic::Ordering;
        let Some(b) = self.bundle.as_ref() else { return Vec::new() };
        let now = bicubic_now();
        if b.bicubic.swap(now, Ordering::Relaxed) == now {
            return Vec::new();
        }
        let mut writes = Vec::new();
        for (arm, blocks) in [(ARM_EVOLVED, &b.campaign_evolved_blocks), (ARM_DYNAMIC, &b.dynamic_blocks)] {
            for (page, block) in blocks {
                if let Some((_, buffers)) = b.pages.get(page) {
                    writes.push((buffers[arm].clone(), 0, block.with_look(true, now).to_bytes()));
                }
            }
        }
        writes
    }

    /// Whether Dynamic's sky groups are installed ([`Self::install_sky`]).
    pub fn has_sky(&self) -> bool {
        self.sky.is_some()
    }

    /// The materials whose lightmap batches draw no sky group under Dynamic
    /// ([`Self::install_sky`]), each with why, in material order: the
    /// caller names them as gaps. Empty before the install.
    pub fn sky_gaps(&self) -> Vec<(u16, &'static str)> {
        self.sky.as_ref().map_or_else(Vec::new, |s| s.gaps.iter().map(|(m, why)| (*m, *why)).collect())
    }

    pub(crate) fn has_relight(&self) -> bool {
        self.relit.is_some()
    }

    pub(crate) fn discard_relight(&mut self) -> bool {
        self.relit.take().is_some()
    }

    pub(crate) fn changed_lightmap_batch(&self, index: usize) -> bool {
        self.relit.as_ref().and_then(|v| v.get(index)).and_then(Option::as_ref)
            .is_some_and(|b| b.changed)
    }

    pub(crate) fn lit_batch_binding(&self, index: usize, lighting: crate::lighting::Lighting) -> Option<&BatchTextures> {
        self.lit_batch_pick(index, lighting).map(|(b, _)| b)
    }

    /// [`Self::lit_batch_binding`] with the light its lightmap stage draws
    /// (the retail page for a batch that samples none too: the caller
    /// knows whether it samples one).
    pub(crate) fn lit_batch_pick(
        &self, index: usize, lighting: crate::lighting::Lighting,
    ) -> Option<(&BatchTextures, crate::bundle_world::LightmapSource)> {
        use crate::bundle_world::LightmapSource;
        // Dynamic draws no baked page (dynamic-live-gi.md, "What Dynamic
        // draws"), whatever the Lightmaps row or `lightmap.source` say: the
        // bundle's live arm, or with no bundle the live sky term.
        if lighting == crate::lighting::Lighting::Dynamic {
            if let Some(batch) = self.bundle.as_ref().and_then(|b| b.batches[ARM_DYNAMIC].get(index)).and_then(Option::as_ref) {
                return Some((batch, LightmapSource::BundleLive));
            }
            if let Some(batch) = self.sky.as_ref().and_then(|s| s.batches.get(index)).and_then(Option::as_ref) {
                return Some((batch, LightmapSource::Sky));
            }
        }
        // The Lightmaps row's Rebaked: our bundle under Retail's and
        // Evolved's Lighting, its sun shaded by the baked `V`.
        // Retail's vectors are linear; Evolved's are Hazel's (ARM_EVOLVED).
        let arm = if lighting == crate::lighting::Lighting::Retail { ARM_RETAIL } else { ARM_EVOLVED };
        if crate::options::lightmaps_rebaked()
            && !lighting.is_relight()
            && lighting != crate::lighting::Lighting::Dynamic
            && let Some(bundle) = &self.bundle
            && let Some(batch) = bundle.batches[arm].get(index).and_then(Option::as_ref)
        {
            return Some((batch, LightmapSource::Bundle));
        }
        if let Some(batch) = self.relit.as_ref().and_then(|v| v.get(index)).and_then(Option::as_ref) {
            match lighting {
                crate::lighting::Lighting::RelightOn => return Some((&batch.on, LightmapSource::Relight)),
                crate::lighting::Lighting::RelightOff => return Some((&batch.off, LightmapSource::Relight)),
                _ => {}
            }
        }
        Some((self.batch_groups.get(index)?.as_ref()?, LightmapSource::Retail))
    }

    /// The group of an [`BatchTextures::Accumulation`] batch of `material`
    /// with `target` at its accumulation stages and the batch's `page`,
    /// `direct` page and bundle `layers`.
    pub(crate) fn accumulation_group(
        &self, device: &wgpu::Device, material: u16, page: Option<&wgpu::TextureView>,
        direct: Option<&wgpu::TextureView>, layers: Option<&crate::bundle_world::BundleLayers>, target: &wgpu::TextureView,
    ) -> Option<wgpu::BindGroup> {
        let gpu = self.materials.get(&material)?;
        let supplied = gpu.program.texaccum_stages().into_iter().enumerate()
            .filter(|(_, on)| *on).map(|(n, _)| (n, target.clone())).collect();
        gpu.textures_with(device, page, &supplied, [None; 4], direct, layers, true)
    }

    /// The program material `material` draws with, if it has one.
    pub fn program(&self, material: u16) -> Option<&MaterialProgram> {
        self.materials.get(&material).map(|g| &g.program)
    }

    /// Whether material `material` draws with its own program.
    pub fn has(&self, material: u16) -> bool {
        self.materials.contains_key(&material)
    }

    /// Puts `edited` (by material, each compiled from the edited shader as
    /// the load compiles it) in place of the materials' programs
    /// (docs/apps/studio/realtime-edits.md, "The native refresh"). A
    /// constants-only change ([`ProgramChange::Constants`]) rewrites the
    /// material's uniform buffers (and its rigid program's slots); any
    /// other builds its program, stage textures, rigid program and batch
    /// groups again, binding the lightmap pages the load uploaded. Every
    /// material is checked and built before the first is swapped: a
    /// material with no program here or a stage that does not decode
    /// refuses them all and writes nothing.
    pub fn refresh(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        edited: HashMap<u16, MaterialProgram>,
        stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
        layered: &HashMap<(map::TagId, u32), crate::light_gpu::LayeredImage>,
    ) -> Result<Refreshed, String> {
        let mut edited: Vec<(u16, MaterialProgram)> = edited.into_iter().collect();
        edited.sort_by_key(|(m, _)| *m);
        let mut done = Refreshed::default();
        let mut plan = Vec::new();
        let mut images = HashMap::new();
        for (m, program) in edited {
            let old = self
                .materials
                .get(&m)
                .ok_or_else(|| format!("material {m} has no program to refresh"))?;
            if old.has_frames() {
                return Err(format!("material {m} binds animated frames, which a refresh does not rebuild"));
            }
            match old.program.change_to(&program) {
                ProgramChange::None => done.unchanged.push(m),
                ProgramChange::Constants => plan.push((m, Planned::Constants(Box::new(program)))),
                ProgramChange::Program => {
                    let g = material_gpu(device, queue, program, stage_image, layered, &mut images)
                        .ok_or_else(|| format!("material {m}: a stage's bitmap does not decode or the program does not build"))?;
                    // One group per page, as the load makes them; a page
                    // that did not decode leaves its batches unbound, as
                    // at the load.
                    let mut by_page: HashMap<Option<LightmapKey>, Option<BatchTextures>> =
                        HashMap::new();
                    let mut groups = Vec::new();
                    for (n, b) in world
                        .batches
                        .iter()
                        .enumerate()
                        .filter(|(_, b)| b.material == m)
                    {
                        let group = by_page.entry(b.lightmap).or_insert_with(|| {
                            let page = b
                                .lightmap
                                .and_then(|k| self.pages.get(&k).cloned().flatten());
                            g.batch_binding(device, page.as_ref())
                        });
                        groups.push((n, group.clone()));
                    }
                    let rigid = Rigid::new(device, &g, world, m);
                    plan.push((m, Planned::Rebuild(Box::new(g), rigid, groups)));
                }
            }
        }
        for (m, p) in plan {
            match p {
                Planned::Constants(program) => {
                    let g = self.materials.get_mut(&m).expect("checked above");
                    queue.write_buffer(&g.vertex_buffer, 0, &program.vertex.to_bytes());
                    queue.write_buffer(&g.pixel_buffer, 0, &program.pixel.to_bytes());
                    if let (Some(r), Some(edited)) =
                        (self.rigid.get_mut(&m), program.rigid.as_ref())
                    {
                        r.rewrite(queue, edited);
                    }
                    g.program = *program;
                    done.constants.push(m);
                }
                Planned::Rebuild(g, rigid, groups) => {
                    self.materials.insert(m, *g);
                    match rigid {
                        Some(r) => {
                            self.rigid.insert(m, r);
                        }
                        None => {
                            self.rigid.remove(&m);
                        }
                    }
                    for (n, group) in groups {
                        if let Some(slot) = self.batch_groups.get_mut(n) {
                            *slot = group;
                        }
                    }
                    done.rebuilt.push(m);
                    // The sun's and the bundle's groups were made for the
                    // program they replace; their pages bind again at the
                    // next load.
                    self.sun = None;
                    self.bundle = None;
                    self.sky = None;
                }
            }
        }
        Ok(done)
    }

    /// The textures that hold lightmap page `key`, for
    /// [`crate::gpu::rewrite_pages`].
    pub fn page_textures(&self, key: LightmapKey) -> Vec<wgpu::Texture> {
        self.pages
            .get(&key)
            .and_then(|page| page.as_ref().map(|view| view.texture().clone()))
            .into_iter()
            .collect()
    }

    /// Every texture the materials' stages sample as image `image` of
    /// `bitmap`, with the stage and its signed channels, each texture once.
    pub fn held(&self, bitmap: map::TagId, image: u32) -> Vec<crate::gpu::Held> {
        self.image_textures(bitmap, image)
    }

    /// The stages whose programs sample image `image` of `bitmap`,
    /// ascending, each once.
    pub fn image_stages(&self, bitmap: map::TagId, image: u32) -> Vec<usize> {
        let mut stages: Vec<usize> = self
            .image_textures(bitmap, image)
            .into_iter()
            .map(|(_, n, _)| n)
            .collect();
        stages.sort_unstable();
        stages.dedup();
        stages
    }

    /// Each texture made from image `image` of `bitmap` (loads share one
    /// per signed variant), once, with a stage that samples it and the
    /// channels stored biased there.
    fn image_textures(
        &self,
        bitmap: map::TagId,
        image: u32,
    ) -> Vec<(wgpu::Texture, usize, [bool; 4])> {
        let want = Stage::Bitmap { bitmap, image };
        // `wgpu::Texture` hashes and compares by its id, not its interior state.
        #[allow(clippy::mutable_key_type)]
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut materials: Vec<_> = self.materials.iter().collect();
        materials.sort_by_key(|(m, _)| **m);
        for (_, g) in materials {
            for (n, stage) in g.program.stages.iter().enumerate() {
                let Some(view) = g.stage_views[n].as_ref().filter(|_| *stage == want) else {
                    continue;
                };
                let t = view.texture().clone();
                if seen.insert(t.clone()) {
                    out.push((t, n, g.program.signed[n]));
                }
            }
        }
        out
    }

    /// Rewrite every texture made from image `image` of `bitmap` in place
    /// with `decoded` (by stage, [`ProgramSet::image_stages`]), biased for
    /// its signed channels as at load (docs/apps/studio/realtime-edits.md,
    /// "The native refresh"). Every texture is checked before the first
    /// write; a size, level count or format change refuses them all.
    /// Returns how many textures were written.
    pub fn rewrite_image(
        &self,
        queue: &wgpu::Queue,
        bitmap: map::TagId,
        image: u32,
        decoded: &HashMap<usize, Image>,
    ) -> Result<usize, crate::gpu::ImageRefusal> {
        let mut writes = Vec::new();
        for (t, n, signed) in self.image_textures(bitmap, image) {
            let mut pixels = decoded
                .get(&n)
                .ok_or(crate::gpu::ImageRefusal::NotDecoded)?
                .clone();
            bias_signed(&mut pixels, signed);
            crate::gpu::check_rewrite(&t, &pixels)?;
            writes.push((t, pixels));
        }
        for (t, pixels) in &writes {
            crate::gpu::rewrite_texture(queue, t, pixels)?;
        }
        Ok(writes.len())
    }

    /// How many materials draw with their own programs.
    pub fn len(&self) -> usize {
        self.materials.len()
    }

    pub fn is_empty(&self) -> bool {
        self.materials.is_empty()
    }

    /// The frame's uniforms for every material.
    pub fn prepare(&self, uploads: &mut gfx::ring::EncoderUploads<'_>, view: &ViewInputs) {
        for g in self.materials.values() {
            uploads.write(
                &g.vertex_buffer,
                0,
                &frame_vertex(&g.program.vertex, view).to_bytes(),
            );
            uploads.write(
                &g.pixel_buffer,
                0,
                &frame_pixel(&g.program.pixel, view).to_bytes(),
            );
        }
        for r in self.rigid.values() {
            r.prepare(uploads, view);
        }
    }

    /// Makes the pipelines for these target formats, the stencil state
    /// the layer draws with and the cull the passes that inherit it take
    /// (before the pass; [`ProgramSet::batch`] and [`ProgramSet::rigid`]
    /// then give those).
    pub fn pipelines(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
        cull: InheritedCull,
    ) {
        self.cull = cull;
        self.family_pipelines(device, color, depth, stencil);
        for (&material, g) in &mut self.materials {
            Self::material_pipelines(
                g,
                self.rigid.get_mut(&material),
                device,
                color,
                depth,
                stencil,
                cull,
                true,
                false,
                PipelineUse::Direct,
            );
        }
    }

    fn material_pipelines(
        g: &mut Gpu,
        rigid: Option<&mut Rigid>,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
        cull: InheritedCull,
        cluster: bool,
        stippled: bool,
        usage: PipelineUse,
    ) -> bool {
        let relaid = cull.replay_state(g.program.state.as_ref());
        let state = relaid.as_ref().or(g.program.state.as_ref());
        let mut ready = true;
        if cluster {
            let c = cull.pass(state, g.program.inherits_cull, true);
            ready &= g
                .pipelines
                .prepare(device, color, depth, state, c, stencil, usage);
        }
        if let Some(r) = rigid {
            let c = cull.pass(state, g.program.inherits_cull, false);
            ready &= r
                .pipelines
                .prepare(device, color, depth, state, c, stencil, usage);
            if stippled {
                ready &= r
                    .stipple_for(device, g)
                    .is_some_and(|s| s.pipelines.prepare(device, color, depth, state, c, stencil, usage));
            }
        }
        ready
    }

    /// Makes the pipelines of the selected `materials` for these formats
    /// and stencil; the materials that cannot draw, each with why, in
    /// material order (empty: every one can).
    pub(crate) fn selected_pipelines(
        &mut self,
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
        materials: &HashMap<u16, MaterialUse>,
        usage: PipelineUse,
    ) -> Vec<(u16, String)> {
        let mut refused = Vec::new();
        for (&material, selected) in materials {
            let Some(g) = self.materials.get_mut(&material) else {
                let why = self.dropped.get(&material).map_or("it has no program here", String::as_str);
                refused.push((material, why.to_owned()));
                continue;
            };
            let rigid = if selected.rigid {
                self.rigid.get_mut(&material)
            } else {
                None
            };
            let ready = Self::material_pipelines(
                g,
                rigid,
                device,
                color,
                depth,
                stencil,
                self.cull,
                selected.cluster,
                selected.stippled,
                usage,
            );
            if !ready {
                refused.push((material, match usage {
                    PipelineUse::Direct => format!(
                        "the device refused its pipeline for {color:?} and {depth:?} (the error is in the log, `gfx: GPU resource refused`)"
                    ),
                    PipelineUse::Preflight => "its pipeline is still compiling".to_owned(),
                }));
            }
        }
        refused.sort_by_key(|(m, _)| *m);
        refused
    }

    /// Why material `material`, given to this set, has no program in it
    /// (its stage image or its shader module did not upload).
    pub fn dropped(&self, material: u16) -> Option<&str> {
        self.dropped.get(&material).map(String::as_str)
    }

    /// All selected programs see the same view bytes. Only the material constants
    /// and the model rows between these ranges differ, and those were uploaded at load.
    pub(crate) fn write_selected(
        &self,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        view: &ViewInputs,
        selection: &crate::gpu::WorldSelection,
    ) {
        // A sampled material's blocks are written whole, its view parts in.
        for (buffer, offset, bytes) in self.sampled_writes(view, selection) {
            uploads.write(&buffer, offset, &bytes);
        }
        for family in &self.families {
            for (buffer, offset, bytes) in family.frame_write(view) {
                uploads.write(&buffer, offset, &bytes);
            }
        }
        let bytes = view_bytes(view);
        for (buffer, offset, block) in self.stipple_writes(view, selection, &bytes[VIEW_PREFIX + 32..]) {
            uploads.write(&buffer, offset, &block);
        }
        let (source, start) = uploads
            .arena
            .stage(uploads.device, uploads.queue, &bytes);
        let viewport = start + VIEW_PREFIX as u64;
        for material in selection.materials.keys() {
            if selection.constants.contains_key(material) || self.materials[material].program.needs_texaccum() {
                continue;
            }
            uploads.copy(
                &source,
                viewport + 32,
                &self.materials[material].pixel_buffer,
                PIXEL_TAIL as u64,
                32,
            );
        }
        for &(material, instance) in &selection.vertices {
            if selection.constants.contains_key(&material) || self.materials[&material].program.needs_texaccum() {
                continue;
            }
            let (buffer, offset) = if let Some(n) = instance {
                let r = &self.rigid[&material];
                (&r.buffer, u64::from(r.offset(n).expect("selected slot")))
            } else {
                (&self.materials[&material].vertex_buffer, 0)
            };
            uploads.copy(&source, start, buffer, offset, VIEW_PREFIX as u64);
            uploads.copy(&source, viewport, buffer, offset + VERTEX_VIEW as u64, 32);
        }
    }

    /// [`ProgramSet::write_selected`]'s copies as writes ahead of the
    /// world's packets (`gfx::external::ExternalDraws::writes`).
    pub(crate) fn selected_writes(
        &self,
        view: &ViewInputs,
        selection: &crate::gpu::WorldSelection,
    ) -> Vec<(wgpu::Buffer, u64, Vec<u8>)> {
        let bytes = view_bytes(view);
        let (prefix, rest) = bytes.split_at(VIEW_PREFIX);
        let (viewport, pixel) = rest.split_at(32);
        let mut writes = self.sampled_writes(view, selection);
        writes.extend(self.families.iter().flat_map(|f| {
            if selection.replay { f.replay_write(view) } else { f.frame_write(view) }
        }));
        writes.extend(self.stipple_writes(view, selection, pixel));
        for material in selection.materials.keys() {
            if selection.constants.contains_key(material) || self.materials[material].program.needs_texaccum() {
                continue;
            }
            writes.push((
                self.materials[material].pixel_buffer.clone(),
                PIXEL_TAIL as u64,
                pixel.to_vec(),
            ));
        }
        for &(material, instance) in &selection.vertices {
            if selection.constants.contains_key(&material) || self.materials[&material].program.needs_texaccum() {
                continue;
            }
            let (buffer, offset) = if let Some(n) = instance {
                let r = &self.rigid[&material];
                (&r.buffer, u64::from(r.offset(n).expect("selected slot")))
            } else {
                (&self.materials[&material].vertex_buffer, 0)
            };
            writes.push((buffer.clone(), offset, prefix.to_vec()));
            writes.push((
                buffer.clone(),
                offset + VERTEX_VIEW as u64,
                viewport.to_vec(),
            ));
        }
        writes
    }

    /// The pixel blocks of the faded placements' stipple variants
    /// ([`RigidStipple`]) for the patterns the selection uses: the
    /// material's pixel block (sampled as [`ProgramSet::sampled_writes`]
    /// has it), the frame's scales, the pattern's rows, and the view's
    /// pixel tail (`pixel`) unless the block is sampled whole.
    fn stipple_writes(
        &self,
        view: &ViewInputs,
        selection: &crate::gpu::WorldSelection,
        tail: &[u8],
    ) -> Vec<(wgpu::Buffer, u64, Vec<u8>)> {
        let mut writes = Vec::new();
        let Some(table) = selection.stipple_table() else { return writes };
        let mut done = HashSet::new();
        for &(material, instance) in &selection.vertices {
            let Some(level) = instance.and_then(|n| selection.fade_level(n)) else { continue };
            if !done.insert((material, level)) { continue; }
            let Some(s) = self.rigid.get(&material).and_then(|r| r.stipple.as_ref()) else { continue };
            let program = &self.materials[&material].program;
            let sampled = selection.constants.get(&material);
            let size = selection.texaccum.filter(|_| program.needs_texaccum());
            let mut pixel = sampled.map_or(program.pixel, |c| c.pixel(&program.pixel));
            if let Some(size) = size {
                crate::object_program_gpu::texaccum_scale(&mut pixel, program.texaccum_stages(), size);
            }
            pixel.stipple = table[usize::from(level).min(STIPPLE_LEVELS - 1)];
            let mut bytes = frame_pixel(&pixel, view).to_bytes().to_vec();
            if sampled.is_none() && size.is_none() {
                bytes[PIXEL_TAIL..].copy_from_slice(tail);
            }
            writes.push((s.pixel.clone(), u64::from(level) * s.stride, bytes));
        }
        writes
    }

    /// The selected materials' animated constants at the render clock
    /// `time` ([`MaterialProgram::animation`]) into `selection`, which
    /// [`ProgramSet::write_selected`] and [`ProgramSet::selected_writes`]
    /// then write whole for those materials. Counted in
    /// `native_shader_animation_layer3_*`; an error is how many selected
    /// materials' animation refused (the clock did not read), and leaves
    /// none sampled.
    pub(crate) fn animate(&self, selection: &mut crate::gpu::WorldSelection, time: Option<f64>) -> Result<(), usize> {
        use timeline::native::ShaderAnimation;
        selection.constants.clear();
        selection.frames.clear();
        let mut refused = 0;
        for material in selection.materials.keys() {
            let Some(animation) = self.materials.get(material).and_then(|g| g.program.animation.as_ref()) else {
                continue;
            };
            match animation.sample_with_frames(time).map(|(c, frames)| (c, Self::frame_choice(animation.frame_counts(), frames))) {
                Ok((c, Some(choice))) => {
                    selection.constants.insert(*material, c);
                    if choice.iter().any(Option::is_some) {
                        selection.frames.insert(*material, choice);
                    }
                }
                Ok((_, None)) | Err(_) => refused += 1,
            }
        }
        if refused > 0 {
            ShaderAnimation::Layer3Refused.count(refused as u64);
            selection.constants.clear();
            selection.frames.clear();
            return Err(refused);
        }
        ShaderAnimation::Layer3Drawn.count(selection.constants.len() as u64);
        Ok(())
    }

    /// The image each frame stage binds at the sampled `frames`
    /// (`layer_pass::frame_image` over the stage's image count); `None`
    /// when a frame binds the rasterizer default texture
    /// (`0x000143c0`), which no frame group holds.
    fn frame_choice(counts: [Option<u32>; 4], frames: crate::layer_pass::StageFrames) -> Option<[Option<u32>; 4]> {
        let mut choice = [None; 4];
        for (k, count) in counts.iter().enumerate() {
            let Some(count) = *count else { continue };
            choice[k] = Some(crate::layer_pass::frame_image(frames[k]?, count)?);
        }
        Some(choice)
    }

    /// The texture group of batch `material` on page `lightmap` with each
    /// frame stage's image `choice` ([`WorldSelection::frames`]).
    pub(crate) fn frame_group(
        &self, material: u16, lightmap: Option<LightmapKey>, choice: [Option<u32>; 4],
    ) -> Option<&wgpu::BindGroup> {
        self.frame_groups.get(&(material, lightmap, choice))
    }

    /// [`Self::frame_group`] under Dynamic's sky groups: batch `index`
    /// (of `material` on page `lightmap`) with frame images `choice` and the
    /// sky's layers ([`Self::install_sky`]). `None` before the install.
    pub(crate) fn sky_frame_group(
        &self, index: usize, material: u16, lightmap: Option<LightmapKey>, choice: [Option<u32>; 4],
    ) -> Option<&wgpu::BindGroup> {
        let sky = self.sky.as_ref()?;
        sky.frames.get(&(material, lightmap, *sky.clusters.get(index)?, choice))
    }

    /// The whole blocks of the selection's sampled materials
    /// ([`ProgramSet::animate`]) with `view` in: the material's pixel
    /// block, its clusters' vertex block, and each selected placement's
    /// slot with its rows.
    fn sampled_writes(&self, view: &ViewInputs, selection: &crate::gpu::WorldSelection) -> Vec<(wgpu::Buffer, u64, Vec<u8>)> {
        let mut writes = Vec::new();
        for material in selection.materials.keys() {
            let sampled = selection.constants.get(material);
            let program = &self.materials[material].program;
            let size = selection.texaccum.filter(|_| program.needs_texaccum());
            if sampled.is_none() && size.is_none() { continue; }
            let mut pixel = sampled.map_or(program.pixel, |s| s.pixel(&program.pixel));
            if let Some(size) = size {
                crate::object_program_gpu::texaccum_scale(&mut pixel, program.texaccum_stages(), size);
            }
            let g = &self.materials[material];
            writes.push((g.pixel_buffer.clone(), 0, frame_pixel(&pixel, view).to_bytes()));
        }
        for &(material, instance) in &selection.vertices {
            let sampled = selection.constants.get(&material);
            let program = &self.materials[&material].program;
            let size = selection.texaccum.filter(|_| program.needs_texaccum());
            if sampled.is_none() && size.is_none() { continue; }
            let vertex = |base: &VertexUniforms| {
                let mut vertex = sampled.map_or_else(|| base.clone(), |s| s.vertex(base));
                if let Some(size) = size { program.apply_texaccum_dimensions(&mut vertex, size); }
                vertex
            };
            match instance {
                Some(n) => {
                    let r = &self.rigid[&material];
                    let slot = r.slots.binary_search_by_key(&n, |s| s.0).expect("selected slot");
                    let vertex = rigid_vertex(&vertex(&r.program.vertex), view, &r.slots[slot].1);
                    writes.push((r.buffer.clone(), r.stride * slot as u64, vertex.to_bytes()));
                }
                None => {
                    let g = &self.materials[&material];
                    writes.push((g.vertex_buffer.clone(), 0, frame_vertex(&vertex(&g.program.vertex), view).to_bytes()));
                }
            }
        }
        writes
    }

    /// Whether `material`'s pass draws a polygon offset: its fragments may
    /// draw in front of the depth that hides its bounds, so its draws keep
    /// their order (the frustum alone culls them, as [`crate::gpu::keeps_order`]'s).
    pub(crate) fn offsets_depth(&self, material: u16) -> bool {
        self.materials
            .get(&material)
            .is_some_and(|g| g.program.state.is_some_and(|s| s.depth_offset.is_some()))
    }

    /// What a world packet drawing `material`'s clusters (or, `rigid`, a
    /// placement's parts) reports to the pass it joins: the state its
    /// pipeline was made with ([`ProgramSet::cluster`], [`ProgramSet::rigid`]).
    pub(crate) fn described(
        &self,
        material: u16,
        rigid: bool,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<gfx::pipeline::PipelineKey> {
        let g = self.materials.get(&material)?;
        let cull = self.cull.pass(g.program.state.as_ref(), g.program.inherits_cull, !rigid);
        let relaid = self.cull.replay_state(g.program.state.as_ref());
        let shader = if rigid {
            WORLD_RIGID_PROGRAM
        } else {
            WORLD_CLUSTER_PROGRAM
        };
        Some(described_pipeline(
            shader,
            color,
            depth,
            relaid.as_ref().or(g.program.state.as_ref()),
            cull,
            stencil.clone(),
        ))
    }

    /// Batch `index`'s pipeline and groups, when its material has a
    /// program and the pipelines for these formats and stencil state are
    /// made.
    pub fn batch(
        &self,
        index: usize,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, &wgpu::BindGroup)> {
        let (pipeline, uniforms) = self.cluster(material, color, depth, stencil)?;
        Some((pipeline, uniforms, self.batch_textures(index)?))
    }

    pub(crate) fn batch_textures(&self, index: usize) -> Option<&wgpu::BindGroup> {
        self.batch_groups.get(index)?.as_ref()?.resident()
    }

    pub(crate) fn cluster(
        &self,
        material: u16,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup)> {
        let g = self.materials.get(&material)?;
        let cull = self.cull.pass(g.program.state.as_ref(), g.program.inherits_cull, true);
        let relaid = self.cull.replay_state(g.program.state.as_ref());
        let state = relaid.as_ref().or(g.program.state.as_ref());
        Some((g.pipelines.get(color, depth, stencil, cull, state)?, &g.uniforms))
    }

    /// The rigid pipeline, uniforms and dynamic offset placement
    /// `instance`'s draws of `material` take, when it has a rigid program
    /// and a slot for the placement, and the pipelines for these formats
    /// are made (its texture group is the batch's, [`ProgramSet::batch`]).
    pub fn rigid(
        &self,
        material: u16,
        instance: u32,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, u32)> {
        let r = self.rigid.get(&material)?;
        let program = &self.materials.get(&material)?.program;
        let cull = self.cull.pass(program.state.as_ref(), program.inherits_cull, false);
        let relaid = self.cull.replay_state(program.state.as_ref());
        let state = relaid.as_ref().or(program.state.as_ref());
        Some((
            r.pipelines.get(color, depth, stencil, cull, state)?,
            &r.uniforms,
            r.offset(instance)?,
        ))
    }

    /// [`ProgramSet::rigid`] for a faded placement: the stipple variant's
    /// pipeline and uniforms, with the dynamic offsets of the placement's
    /// vertex slot and of pattern `level`'s pixel block
    /// ([`STIPPLE_LEVELS`]). `None` while its pipeline is not made.
    pub(crate) fn rigid_stipple(
        &self,
        material: u16,
        instance: u32,
        level: u8,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState,
    ) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, [u32; 2])> {
        let r = self.rigid.get(&material)?;
        let s = r.stipple.as_ref()?;
        let program = &self.materials.get(&material)?.program;
        let cull = self.cull.pass(program.state.as_ref(), program.inherits_cull, false);
        let pixel = u32::try_from(u64::from(level.min(STIPPLE_LEVELS as u8 - 1)) * s.stride).ok()?;
        let relaid = self.cull.replay_state(program.state.as_ref());
        let state = relaid.as_ref().or(program.state.as_ref());
        Some((s.pipelines.get(color, depth, stencil, cull, state)?, &s.uniforms, [r.offset(instance)?, pixel]))
    }

    /// How many materials draw their placements with rigid programs.
    pub fn rigid_len(&self) -> usize {
        self.rigid.len()
    }

    /// The cull the passes that inherit it draw with, until the next
    /// [`ProgramSet::pipelines`] gives another.
    pub fn set_cull(&mut self, cull: InheritedCull) {
        self.cull = cull;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags_material::Origin;

    /// A water pass's reflection stage (engine texture 19, target `0x15`)
    /// is the planar stage; a bitmap, the refraction (20, `0x16`) and an
    /// empty stage are not, so a non-water layer-8 pass keeps its cube.
    #[test]
    fn only_the_stage_that_samples_the_ocean_mirror_is_planar() {
        let water = [Stage::Bitmap { bitmap: map::TagId(1), image: 0 }, Stage::Engine(20), Stage::Empty, Stage::Engine(19)];
        assert_eq!(planar_stages(&water), 0b1000);
        let other = [Stage::Bitmap { bitmap: map::TagId(1), image: 0 }, Stage::Engine(20), Stage::Empty, Stage::Empty];
        assert_eq!(planar_stages(&other), 0);
        // Compiled outside the marched layer the bit is not carried.
        let _scope = planar_scope(0b1000);
        assert_eq!(PLANAR.get(), 0b1000);
    }

    /// A pool's pass (`water_pool`: the bump map, the reflection image,
    /// the refraction, the Fresnel image) and the sea's (`water_static`:
    /// the bump map, target `0x15`, the refraction): the stages after the
    /// bump map that read an image or the planar target may be the
    /// reflection; the refraction never is.
    #[test]
    fn a_waters_reflection_candidates_skip_the_bump_map_and_the_refraction() {
        let image = Stage::Bitmap { bitmap: map::TagId(1), image: 0 };
        assert_eq!(pool_stages(&[image, image, Stage::Engine(20), image]), 0b1010);
        assert_eq!(pool_stages(&[image, Stage::Engine(19), Stage::Engine(20), image]), 0b1010);
        assert_eq!(pool_stages(&[image, Stage::Engine(20), Stage::Empty, Stage::Empty]), 0);
    }

    #[test]
    fn the_inputs_follow_the_vertex_fields_and_registers() {
        let regs: Vec<u32> = INPUTS.iter().map(|i| i.0).collect();
        assert_eq!(regs, (0..7).collect::<Vec<_>>());
        assert_eq!(INPUT_MASK, INPUTS.iter().fold(0, |m, i| m | (1 << i.0)));
        assert_eq!(INPUTS[6], (6, 20, wgpu::VertexFormat::Float32x2));
        assert_eq!(
            FLOAT_INPUTS[6].1, 20,
            "the lights still read the float coordinate"
        );
        assert_eq!(
            INPUTS[5].1, 88,
            "v5 is the lighting vector's word, the last"
        );
        assert_eq!(
            FLOAT_INPUTS[5].1, 64,
            "the float lighting vector, before the words"
        );
        // The packed registers are words, decoded in the shader.
        for (n, (reg, _, format)) in INPUTS.iter().enumerate() {
            let packed = (2..=5).contains(reg);
            assert_eq!(*format == wgpu::VertexFormat::Uint32, packed, "v{n}");
            assert_eq!(WORLD_FETCH[n] == InputFetch::NormPacked3, packed, "v{n}");
        }
        assert_eq!(FLOAT_INPUTS.iter().map(|i| i.0).collect::<Vec<_>>(), regs);
        assert_eq!(std::mem::size_of::<WorldVertex>(), 96);
    }

    #[test]
    fn classified_baked_colour_uses_v6_without_a_lightmap() {
        use crate::world::{BAKED_COLOR_INPUT, Owner, PartInput, Placement, SectionInput, WorldBuilder};
        let mut section = SectionInput {
            positions: vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]],
            uvs: vec![[0.; 2]; 3],
            normals: vec![[0., 0., 1.]; 3],
            binormals: vec![[0., 1., 0.]; 3],
            tangents: vec![[1., 0., 0.]; 3],
            lighting: vec![[1., 0., 0.]; 3],
            baked_colors: vec![[11, 31, 52, 73]; 3],
            parts: vec![PartInput { material: 2, transparent: false, triangles: vec![[0, 1, 2]] }],
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Instance(2), &section, &Placement::IDENTITY, None);
        section.baked_colors.clear();
        section.lightmap_uvs = vec![[0.25, 0.75]; 3];
        b.add_section(Owner::Instance(3), &section, &Placement::IDENTITY, None);
        let w = b.finish();
        let mut program = compile(&plain_look(), &plain_program()).unwrap();
        program.stages = [Stage::Empty; 4];
        // The synthetic shader reads only position and colour. Admission
        // also checks the tangent frame declared by this classification.
        let semantics = [0, 3, 4, 5, 6, 8, 14];
        let required = vertex_lit_inputs(0x41, &semantics).unwrap();
        assert_eq!(required, 0x3f | BAKED_COLOR_INPUT);
        let no_page = |_| panic!("a vertex-lit pass has no lightmap fetch");
        assert_eq!(part_fit(&w.draws[0], required, &program, &no_page), Ok(()));
        assert!(part_fit(&w.draws[1], required, &program, &no_page).is_err());
        let (_, offset, format) = material_attributes(required)[6];
        assert_eq!(format, wgpu::VertexFormat::Unorm8x4);
        let offset = offset as usize;
        assert_eq!(&bytemuck::bytes_of(&w.program_vertices[0])[offset..offset + 4], &[11, 31, 52, 73]);
        assert_eq!(material_attributes(0x41)[6], INPUTS[6]);
        assert!(vertex_lit_inputs(0x41, &[0, 1, 2]).is_err());
        assert!(vertex_lit_inputs(0x41, &[0, 1, 2, 3, 4, 5, 9]).is_err());
    }

    #[test]
    fn instance_constants_write_only_their_components() {
        let mut regs = [[9.0f32; 4]; 4];
        put(
            &mut regs,
            &Register {
                index: 2,
                value: [1.0, 2.0, 3.0, 4.0],
                written: 0b0101,
                origin: Origin::Instance,
            },
        );
        assert_eq!(regs[2], [1.0, 9.0, 3.0, 9.0]);
        put(
            &mut regs,
            &Register {
                index: 7,
                value: [0.0; 4],
                written: 0xf,
                origin: Origin::Instance,
            },
        );
        assert_eq!(regs[3], [9.0; 4], "out of range: ignored");
    }

    /// A program reading only what the camera's view gives passes; one
    /// that reads `c[6]`, the block at `c[12..17]`, `c[5].x` or `c[10].w`
    /// is named, so its pass is refused rather than drawn from zeros.
    #[test]
    fn a_program_reading_an_ungiven_view_constant_is_named() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let row = |c: u8, mask| {
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(
                false,
                OutReg::Pos,
                mask,
            )
        };
        let reads = |extra: Option<Inst>| {
            let mut code = vec![row(0, 8), row(1, 4), row(2, 2), row(3, 1)];
            code.extend(extra);
            code.push(Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(
                false,
                OutReg::T(0),
                0xf,
            ));
            program(&code)
        };
        let mov = |c: O| {
            Some(Inst::mac(MacOp::Mov, Some(c), None, None).to_out(false, OutReg::T(1), 0xf))
        };
        assert_eq!(ungiven_view_read(&reads(None), &CAMERA_GIVEN), None);
        assert_eq!(
            ungiven_view_read(&reads(mov(O::c(5).swz("w"))), &CAMERA_GIVEN),
            None,
            "the pack scale"
        );
        assert_eq!(
            ungiven_view_read(&reads(mov(O::c(10).swz("xyz"))), &CAMERA_GIVEN),
            None
        );
        for (operand, named) in [
            (O::c(6), "c[6].x"),
            (O::c(12).swz("y"), "c[12].y"),
            (O::c(17).swz("z"), "c[17].z"),
            (O::c(5).swz("xw"), "c[5].x"),
            (O::c(9).swz("w"), "c[9].w"),
            (O::c_rel(0).swz("x"), "c[a0.x + 0]"),
        ] {
            let why = ungiven_view_read(&reads(mov(operand)), &CAMERA_GIVEN).expect(named);
            assert!(why.contains(named), "{why}");
        }
        // The instance's and the model rows' registers are not the view's.
        assert_eq!(
            ungiven_view_read(&reads(mov(O::c(18))), &CAMERA_GIVEN),
            None
        );
        assert_eq!(
            ungiven_view_read(&reads(mov(O::c_rel(50))), &CAMERA_GIVEN),
            None
        );
    }

    /// Retail uploads no view constant before a screen-space draw (none of
    /// `0x003f7330`'s calls in the screen, bloom, menu and HUD paths
    /// starts below `c[18]` but the view setup's `0x000132bb`,
    /// `0x00025c75` and the particles'), so a screen pass is given none
    /// ([`SCREEN_GIVEN`]), and a shadow caster the game view's but
    /// `c[8]`, `c[9]` ([`SHADOW_CASTER_GIVEN`]).
    #[test]
    fn screen_passes_get_no_view_registers_and_casters_the_viewport_pair() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let reads = |c: O| {
            let code = program(&[
                Inst::mac(MacOp::Mov, Some(c), None, None).to_out(false, OutReg::Pos, 0xf),
                Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
            ]);
            vsh::Program::parse(&code).unwrap()
        };
        assert_eq!(SCREEN_GIVEN, [0; VIEW_CONSTANTS]);
        let why = ungiven_read(&reads(O::c(0)), &SCREEN_GIVEN).expect("c[0] is not given");
        assert!(why.contains("c[0].x"), "{why}");
        for c in [10u8, 11] {
            assert_eq!(SHADOW_CASTER_GIVEN[usize::from(c)], 0xf, "c[{c}] is the map's viewport");
            assert_eq!(ungiven_read(&reads(O::c(c)), &SHADOW_CASTER_GIVEN), None);
        }
        for c in [8u8, 9] {
            assert!(ungiven_read(&reads(O::c(c)), &SHADOW_CASTER_GIVEN).is_some());
        }
        assert_eq!(SHADOW_CASTER_GIVEN[12], 0xf, "the fog ramps are the view's");
    }

    /// Engine vertex shader 3 (`decal`, 01b_spacestation) reads `c[0..3]`,
    /// `c[10]` (a `mul` into `oPos.xyz` whose `w` lane the swizzle
    /// selects), `c[11].xyz`, `c[12]` (`dph`) and `c[15]` (`mul`): every
    /// register of that list is given on a game view; on a camera alone the
    /// first the camera lacks is named. The list is the decoded retail
    /// program's, written here with the same operand forms.
    #[test]
    fn engine_vertex_shader_3s_registers_are_all_given_on_a_game_view() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let mut code = vec![
            Inst::mac(MacOp::Mul, Some(O::r(1)), Some(O::c(10)), None).to_out(
                false,
                OutReg::Pos,
                0xe,
            ),
            Inst::mac(
                MacOp::Mad,
                Some(O::r(1)),
                Some(O::r(1).swz("wwww")),
                Some(O::c(11).swz("xyzz")),
            )
            .to_out(false, OutReg::Pos, 0xe),
            Inst::mac(MacOp::Dph, Some(O::v(0)), Some(O::c(12)), None).to_temp(8, 2),
            Inst::mac(MacOp::Mul, Some(O::r(8)), Some(O::c(15)), None).to_temp(8, 2),
        ];
        for (k, mask) in [(0, 8), (1, 4), (2, 2), (3, 1)] {
            code.push(
                Inst::mac(MacOp::Dph, Some(O::v(0)), Some(O::c(k)), None).to_out(
                    false,
                    OutReg::Pos,
                    mask,
                ),
            );
        }
        let code = program(&code);
        assert_eq!(ungiven_view_read(&code, &GAME_VIEW_GIVEN), None);
        assert_eq!(
            ungiven_view_read(&code, &CAMERA_GIVEN).as_deref(),
            Some("vertex program reads c[12].x, which the view does not give")
        );
        // A game view gives every component of the block; a relative read
        // based inside it is still named.
        for operand in [O::c(4), O::c(5), O::c(6), O::c(8), O::c(9)] {
            let read = program(&[Inst::mac(MacOp::Mov, Some(operand), None, None).to_out(
                false,
                OutReg::Pos,
                0xf,
            )]);
            assert_eq!(ungiven_view_read(&read, &GAME_VIEW_GIVEN), None);
        }
        let mov = Inst::mac(MacOp::Mov, Some(O::c_rel(3)), None, None);
        let relative = program(&[mov.to_out(false, OutReg::Pos, 0xf)]);
        assert_eq!(
            ungiven_view_read(&relative, &GAME_VIEW_GIVEN).as_deref(),
            Some("vertex program reads c[a0.x + 3], inside the view's constants")
        );
    }

    /// `0x00012fa0`'s `c[4..11]` for a camera at (1, 2, 3) looking down +x
    /// (forward not unit), z up, on a full 640 by 480 viewport and on the
    /// lower half of a split.
    #[test]
    fn the_view_block_is_the_view_setups_upload() {
        let mut camera = crate::camera::RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [2.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        let block = game_view_block(&camera);
        assert_eq!(block[0], [0.0, -1.0, 0.0, 1.0], "c[4]: right, w 1");
        assert_eq!(block[1], [0.0, 0.0, 1.0, 0.5], "c[5]: up, w 0.5");
        assert_eq!(block[2], [-1.0, 0.0, 0.0, 2.0], "c[6]: back, w 2");
        assert_eq!(block[3], [1.0, 2.0, 3.0, 767.8125], "c[7]: the position");
        assert_eq!(block[4], [320.0, 0.0, 0.0, 320.53125], "c[8]");
        assert_eq!(block[5], [0.0, -240.0, 0.0, 240.53125], "c[9]");
        assert_eq!(block[6], [320.0, -240.0, 16_777_215.0, 0.0], "c[10]");
        assert_eq!(block[7], [320.5, 240.5, 0.0, 0.0], "c[11]");
        camera.viewport = [240, 0, 480, 640];
        let [.., c9, _, c11] = game_view_block(&camera);
        assert_eq!(c9, [0.0, -120.0, 0.0, 360.53125]);
        assert_eq!(c11, [320.5, 360.5, 0.0, 0.0]);
        let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
        set_game_view_block(&mut constants, &camera);
        assert_eq!(constants[4..12], game_view_block(&camera));
        assert_eq!((constants[3], constants[12]), ([0.0; 4], [0.0; 4]));
    }

    /// The basis is normalised as `0x0002fd90` does it: `up` from the
    /// raw right, and a vector shorter than 1e-4 left as it is.
    #[test]
    fn the_view_basis_normalises_as_the_projection_builder() {
        let [right, up, back] = view_basis([0.0, 3.0, 4.0], [0.0, 0.0, 1.0]);
        assert_eq!(right, [1.0, 0.0, 0.0]);
        let len = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        assert!((len(up) - 1.0).abs() < 1e-6 && up[2] > 0.0, "{up:?}");
        assert_eq!(back, [0.0, -0.6, -0.8]);
        let [short, ..] = view_basis([1.0e-5, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(short, [0.0, -1.0e-5, 0.0], "under 1e-4: not normalised");
    }

    /// The material passes (world, layers, fog, water) draw in a game
    /// view: a relative read into the view's block is refused at load, named.
    #[test]
    fn a_material_pass_reading_relative_to_the_view_block_is_refused_named() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let code = program(&[
            Inst::mac(MacOp::Mov, Some(O::c_rel(3)), None, None).to_out(false, OutReg::Pos, 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
        ]);
        let why = compile(&plain_look(), &code).expect_err("refused");
        assert!(why.contains("material pass: vertex program reads c[a0.x + 3], inside the view's constants"), "{why}");
    }

    /// A camera at the origin looking down +x, z up, 90 degrees vertical,
    /// The sky's fog block reaches `c[12..17]` as `0x00025a10` makes it
    /// for the camera, the rest of the editor's view unchanged, and the
    /// mask that gives it is the camera's with all six registers.
    #[test]
    fn a_views_fog_ramps_are_the_blocks_for_its_camera() {
        let camera = crate::camera::RenderCamera {
            position: [3.0, 0.0, 1.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 90f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        let sky = |density, start, opaque| Some(SkyFog { colour: [0.5; 3], density, start, opaque });
        let fog = ViewFog::of_sky(sky(0.5, 10.0, 110.0), None);
        let plain = ViewInputs::from_camera(&camera, (640, 480));
        let v = plain.with_view_fog(&fog, &camera);
        assert_eq!(v.constants[12..18], fog.constants(camera.position, camera.forward)[..]);
        assert_eq!(v.constants[..12], plain.constants[..12]);
        // The near ramp is 0 at the fog's start and 1 at its opaque
        // distance along the view.
        let at = |x: f32| v.constants[12][0] * x + v.constants[12][3];
        assert_eq!(at(13.0), 0.0);
        assert!((at(113.0) - 1.0).abs() < 1e-5, "{}", at(113.0));
        assert_eq!(v.constants[15][2], 0.5, "fog_a's density");
    }

    /// The editor's view (`from_camera`, the game view block, the fog
    /// ramps) is the frame graph's for the same camera: `c[4..11]` are
    /// `0x00012fa0`'s for it, `c[0..3]` and the ramps unchanged, and a
    /// program reading `c[4].w`, `c[6].x` or `c[7].x` (the basis' `w`
    /// lanes, the back vector, the eye) passes [`GAME_VIEW_GIVEN`],
    /// which [`CAMERA_GIVEN`] refuses.
    #[test]
    fn the_editors_view_gives_the_game_view_block() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let camera = crate::camera::RenderCamera {
            position: [3.0, -2.0, 1.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 90f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        let fog = ViewFog::of_sky(Some(SkyFog { colour: [0.5; 3], density: 0.5, start: 10.0, opaque: 110.0 }), None);
        let plain = ViewInputs::from_camera(&camera, (640, 480));
        let v = plain.with_game_view_block(&camera).with_view_fog(&fog, &camera);
        assert_eq!(v.constants[4..12], game_view_block(&camera)[..]);
        assert_eq!(v.constants[..4], plain.constants[..4]);
        assert_eq!(v.constants[12..18], fog.constants(camera.position, camera.forward)[..]);
        // The camera's own viewport constants are the block's.
        assert_eq!(v.constants[10..12], plain.constants[10..12]);
        assert_eq!(v.constants[5][3], plain.constants[5][3], "the pack scale");
        // Back is minus forward, the eye the camera's with 767.8125.
        assert_eq!(v.constants[6], [-1.0, 0.0, 0.0, 2.0]);
        assert_eq!(v.constants[7], [3.0, -2.0, 1.0, 767.8125]);
        let row = |c: u8, mask| {
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(false, OutReg::Pos, mask)
        };
        for operand in [O::c(4).swz("w"), O::c(6).swz("x"), O::c(7).swz("x")] {
            let code = program(&[
                row(0, 8),
                row(1, 4),
                row(2, 2),
                row(3, 1),
                Inst::mac(MacOp::Mov, Some(operand), None, None).to_out(false, OutReg::T(0), 0xf),
            ]);
            assert!(ungiven_view_read(&code, &CAMERA_GIVEN).is_some());
            assert_eq!(ungiven_view_read(&code, &GAME_VIEW_GIVEN), None);
        }
    }

    /// 640x480, near 1/16, far 1024: the editor's constants are the
    /// game's layout for that view.
    #[test]
    fn a_cameras_view_constants_put_points_where_its_projection_does() {
        let camera = crate::camera::RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 90f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        };
        let v = ViewInputs::from_camera(&camera, (640, 480));
        let zs = crate::camera::D24_SCALE;
        let s = zs / 1024.0;
        let c = &v.constants;
        // Known rows: right is -y, up is z, w the depth along x, all by
        // zs / far; x by 1 / aspect, y by 1 (tan 45 degrees).
        let near = |a: [f32; 4], b: [f32; 4]| (0..4).all(|k| (a[k] - b[k]).abs() <= 1e-3 * s);
        assert!(near(c[0], [0.0, -0.75 * s, 0.0, 0.0]), "{:?}", c[0]);
        assert!(near(c[1], [0.0, 0.0, s, 0.0]), "{:?}", c[1]);
        assert!(near(c[3], [s, 0.0, 0.0, 0.0]), "{:?}", c[3]);
        assert_eq!(c[2], c[3], "z clips from w");
        assert_eq!(c[5][3], 0.5);
        assert_eq!(
            (c[10], c[11]),
            (
                [320.0, -240.0, 16_777_215.0, 0.0],
                [320.5, 240.5, 0.0, 0.0]
            ),
            "the game view's viewport constants (viewport_constants)"
        );
        assert_eq!(
            (c[10], c[11]),
            (
                viewport_constants([0, 0, 480, 640])[2],
                viewport_constants([0, 0, 480, 640])[3]
            )
        );
        // The game's epilogue: window = clip.xy / w * c[10] + c[11].
        let window = |p: [f32; 3]| {
            let dph = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
            let w = dph(c[3]);
            (
                [
                    dph(c[0]) / w * c[10][0] + c[11][0],
                    dph(c[1]) / w * c[10][1] + c[11][1],
                ],
                w,
            )
        };
        let close = |(a, w): ([f32; 2], f32), b: [f32; 2], depth: f32| {
            assert!(
                (a[0] - b[0]).abs() < 1e-2 && (a[1] - b[1]).abs() < 1e-2,
                "{a:?} {b:?}"
            );
            assert!(
                (w - depth * s).abs() <= 1e-3 * depth * s,
                "w {w} for depth {depth}"
            );
        };
        close(window([10.0, 0.0, 0.0]), [320.5, 240.5], 10.0);
        close(window([10.0, 0.0, 10.0]), [320.5, 0.5], 10.0);
        close(
            window([20.0, -20.0 * 640.0 / 480.0, 0.0]),
            [640.5, 240.5],
            20.0,
        );
        close(window([5.0, 5.0 * 640.0 / 480.0, -5.0]), [0.5, 480.5], 5.0);
        // The game's clip range and size; frame_vertex takes them as given.
        assert_eq!(v.w_clip, Some(([0.0625 / 1024.0 * zs, zs], false)));
        assert_eq!(
            (v.guest_size, v.size, v.z_scale),
            ((640, 480), (640, 480), zs)
        );
        let u = frame_vertex(&VertexUniforms::default(), &v);
        assert_eq!(u.constants[..VIEW_CONSTANTS], v.constants[..]);
        assert_eq!(u.shift, [0.0; 2]);
    }

    /// A screen-space read of a scaled target (layer 3 over the texture
    /// accumulation target) at a host pixel lands on that pixel's own
    /// texel, `s / 32` past its centre as retail's 1/32 at 1x, at every
    /// scale and on each axis.
    #[test]
    fn screen_texel_reads_land_on_their_own_pixel_at_every_scale() {
        let guest = (640u32, 480u32);
        let [c8, c9, c10, c11] = viewport_constants([0, 0, guest.1 as i16, guest.0 as i16]);
        for size in [(640, 480), (1280, 960), (1920, 1440), (2560, 1920), (2560, 1440), (3840, 2160), (3024, 1964)] {
            let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
            (constants[8], constants[9], constants[10], constants[11]) = (c8, c9, c10, c11);
            let view = ViewInputs {
                constants,
                guest_size: guest,
                size,
                z_scale: 16_777_215.0,
                eye_view: false,
                w_clip: None,
            };
            let u = frame_vertex(&VertexUniforms::default(), &view);
            for axis in 0..2 {
                let (g, h) = if axis == 0 { (guest.0, size.0) } else { (guest.1, size.1) };
                let s = h as f32 / g as f32;
                // `xvs_fixup`: host pixel centre j + 0.5 is guest window
                // position (j + 0.5) / s + shift, made by `c[10]`, `c[11]`.
                let (scale, centre) = (u.constants[10][axis], u.constants[11][axis]);
                let texel = u.constants[8 + axis];
                for j in [0u32, 7, h / 2, h - 1] {
                    let window = (j as f32 + 0.5) / s + u.shift[axis];
                    let ndc = (window - centre) / scale;
                    let read = (texel[axis] * ndc + texel[3]) * s;
                    let want = j as f32 + 0.5 + s / 32.0;
                    assert!((read - want).abs() < 5e-3, "{size:?} axis {axis} pixel {j}: {read} not {want}");
                }
            }
        }
        // Unscaled, the view's own constants are passed as they are.
        let mut c = [[1.0; 4]; VIEW_CONSTANTS];
        shift_screen_texels(&mut c, [0.0; 2]);
        assert_eq!(c, [[1.0; 4]; VIEW_CONSTANTS]);
        shift_screen_texels(&mut c, [0.375, 0.25]);
        assert_eq!((c[8][3], c[9][3], c[10][3]), (0.625, 0.75, 1.0));
    }

    #[test]
    fn a_frame_puts_the_view_constants_first_and_scales_the_shift() {
        let mut base = VertexUniforms::default();
        base.constants[18] = [10.0, 10.0, 0.0, 0.0];
        let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
        constants[0] = [1.0, 2.0, 3.0, 4.0];
        let view = ViewInputs {
            constants,
            guest_size: (640, 480),
            size: (1280, 960),
            z_scale: 16_777_215.0,
            eye_view: false,
            w_clip: None,
        };
        let u = frame_vertex(&base, &view);
        assert_eq!(u.constants[0], [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            u.constants[18],
            [10.0, 10.0, 0.0, 0.0],
            "instance constants kept"
        );
        assert_eq!(u.surface, [640.0, 480.0]);
        assert_eq!(u.w_clip, Some([0.0, 16_777_215.0]));
        assert_eq!(u.shift, [3.0 / 8.0; 2], "(2s - 1) / 4s at 2x");
        assert_eq!(
            frame_vertex(
                &base,
                &ViewInputs {
                    size: (640, 480),
                    ..view
                }
            )
            .shift,
            [0.0; 2]
        );
        let wide = ViewInputs {
            size: (1600, 480),
            ..view
        };
        assert_eq!(frame_vertex(&base, &wide).shift, [0.4, 0.0]);
        let p = frame_pixel(
            &PixelUniforms::default(),
            &ViewInputs {
                z_scale: 65_535.0,
                ..view
            },
        );
        assert_eq!((p.depth[0], p.depth_range[1]), (65_535.0, 65_535.0));
        let mut offset = PixelUniforms::default();
        crate::pass_state::DepthOffset::apply(
            Some(crate::pass_state::DepthOffset { units: -2.0, slope: 1.5 }),
            &mut offset.depth,
        );
        let p = frame_pixel(&offset, &ViewInputs { z_scale: 65_535.0, ..view });
        assert_eq!(p.depth, [65_535.0, -2.0, 1.5, 1.0], "the pass's polygon offset over the frame's scale");
        // The device's clip range and clamp, as the D3D path takes them
        // (`w_clip_range`, `depth_clamp`): a cinematic's
        // range past the camera's far, clamped.
        let clipped = ViewInputs {
            w_clip: Some(([0.0, 33_554_430.0], true)),
            ..view
        };
        let u = frame_vertex(&base, &clipped);
        assert_eq!((u.w_clip, u.w_clamp), (Some([0.0, 33_554_430.0]), true));
        let p = frame_pixel(&PixelUniforms::default(), &clipped);
        assert_eq!(p.depth_range, [0.0, 33_554_430.0]);
        assert_eq!(
            p.stipple_scale,
            PixelUniforms::stipple_grid((640, 480), (1280, 960))
        );
        assert!(
            !frame_vertex(&base, &view).w_clamp,
            "none: the whole range, culled"
        );
    }

    #[test]
    fn selected_view_patches_match_the_full_uniform_blocks_byte_for_byte() {
        let mut vertex = VertexUniforms::default();
        vertex.constants[MODEL_ROWS] = [-0.0, 2.0, f32::from_bits(0x7fc1_2345), 4.0];
        vertex.defaults[1] = [3.0; 4];
        let pixel = PixelUniforms {
            lod_bias: [0.25; 4],
            stipple: [17; 32],
            ..Default::default()
        };
        let mut vb = vertex.to_bytes();
        let mut pb = pixel.to_bytes();
        for (size, w_clip) in [((8, 4), None), ((20, 9), Some(([2.0, 7.0], true)))] {
            let view = ViewInputs {
                constants: [[1.0, -0.0, 3.0, 4.0]; VIEW_CONSTANTS],
                size,
                guest_size: (8, 4),
                z_scale: 10.0,
                eye_view: false,
                w_clip,
            };
            let bytes = view_bytes(&view);
            vb[..VIEW_PREFIX].copy_from_slice(&bytes[..VIEW_PREFIX]);
            vb[VERTEX_VIEW..VERTEX_VIEW + 32]
                .copy_from_slice(&bytes[VIEW_PREFIX..VIEW_PREFIX + 32]);
            pb[PIXEL_TAIL..].copy_from_slice(&bytes[VIEW_PREFIX + 32..]);
            assert_eq!(vb, frame_vertex(&vertex, &view).to_bytes());
            assert_eq!(pb, frame_pixel(&pixel, &view).to_bytes());
        }
    }

    #[test]
    fn a_change_of_texture_filtering_binds_the_world_groups_again_at_the_next_draw() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        use crate::options::{TextureFiltering, set_texture_filtering};
        let page = LightmapKey { page: 1, palette: Some(2) };
        let batch = |material| crate::world::Batch { material, lightmap: Some(page), first_draw: 0, draw_count: 0 };
        let world = World { batches: vec![batch(0), batch(0), batch(1)], ..Default::default() };
        let mut program = compile(&plain_look(), &plain_program()).unwrap();
        program.dims[..2].fill(Some(TextureDim::D2));
        program.stages[0] = Stage::Bitmap { bitmap: map::TagId(7), image: 1 };
        program.stages[1] = Stage::Lightmap;
        program.samplers[0] = Some(stage_states());
        set_texture_filtering(TextureFiltering::Retail);
        let mut set = ProgramSet::new(
            &ctx.device,
            &ctx.queue,
            &world,
            [(0, program.clone()), (1, program)].into(),
            &mut |_| Some(Image::solid([7; 4])),
            &mut |_| Some(Image::solid([9; 4])),
        );
        let built = set.batch_groups.clone();
        assert!(built.iter().all(Option::is_some));
        assert!(!set.refilter(&ctx.device), "the row the groups were built with binds nothing again");
        assert_eq!(set.batch_groups, built);

        set_texture_filtering(TextureFiltering::X16);
        assert!(set.refilter(&ctx.device));
        for (n, (now, then)) in set.batch_groups.iter().zip(&built).enumerate() {
            assert!(now.is_some());
            assert_ne!(now, then, "batch {n} binds the raised samplers");
        }
        assert_eq!(set.batch_groups[0], set.batch_groups[1], "a material and page still share one group");
        for m in [0, 1] {
            let raised = set.materials[&m].raised.lock().unwrap();
            assert!(raised.contains_key(&16), "material {m}'s groups read the row's clamp");
        }
        let raised = set.batch_groups.clone();
        assert!(!set.refilter(&ctx.device));
        assert_eq!(set.batch_groups, raised, "an unchanged row keeps the groups");

        set_texture_filtering(TextureFiltering::Retail);
        assert!(set.refilter(&ctx.device));
        assert_ne!(set.batch_groups, raised, "back to retail binds the guest's samplers again");
    }

    #[test]
    fn bsp_resources_share_matching_signed_images_and_material_page_groups_only_within_the_load() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let page = LightmapKey {
            page: 1,
            palette: Some(2),
        };
        let other = LightmapKey { palette: Some(3), ..page };
        let batch = |material, lightmap| crate::world::Batch {
            material,
            lightmap: Some(lightmap),
            first_draw: 0,
            draw_count: 0,
        };
        let world = World {
            batches: vec![
                batch(0, page),
                batch(0, page),
                batch(0, other),
                batch(1, page),
                batch(2, page),
            ],
            ..Default::default()
        };
        let make = || {
            let mut program = compile(&plain_look(), &plain_program()).unwrap();
            program.dims[..2].fill(Some(TextureDim::D2));
            program.stages[0] = Stage::Bitmap {
                bitmap: map::TagId(7),
                image: 1,
            };
            program.stages[1] = Stage::Lightmap;
            let mut signed = program.clone();
            signed.signed[0][0] = true;
            let mut images = 0;
            let mut pages = 0;
            let set = ProgramSet::new(
                &ctx.device,
                &ctx.queue,
                &world,
                [(0, program.clone()), (1, program), (2, signed)].into(),
                &mut |_| {
                    images += 1;
                    Some(Image::solid([7; 4]))
                },
                &mut |_| {
                    pages += 1;
                    Some(Image::solid([9; 4]))
                },
            );
            assert_eq!((images, pages), (2, 2));
            set
        };
        let mut set = make();
        assert_eq!(
            set.materials[&0].stage_views[0],
            set.materials[&1].stage_views[0]
        );
        assert_ne!(
            set.materials[&0].stage_views[0],
            set.materials[&2].stage_views[0]
        );
        let groups = &set.batch_groups;
        assert!(groups.iter().all(Option::is_some));
        assert_eq!(groups[0], groups[1]);
        assert_ne!(groups[0], groups[2]);
        assert_ne!(groups[0], groups[3]);
        let replacement = make();
        assert_ne!(groups[0], replacement.batch_groups[0]);
        assert_ne!(
            set.materials[&0].stage_views[0],
            replacement.materials[&0].stage_views[0]
        );

        let format = wgpu::TextureFormat::Rgba8Unorm;
        let depth = wgpu::TextureFormat::Depth24PlusStencil8;
        let stencil = wgpu::StencilState::default();
        // A pending compile must refuse the whole reservation without running
        // the compiler on the frame thread. This pending value has no worker.
        let key = (format, depth, stencil.clone(), None, false, depth_of(set.materials[&1].program.state.as_ref()));
        let pending = PendingPipeline::new(|| panic!("admission tried to compile a pipeline"));
        set.materials
            .get_mut(&1)
            .unwrap()
            .pipelines
            .pending
            .insert(key.clone(), pending.clone());
        let selected = [(
            1,
            MaterialUse {
                cluster: true,
                rigid: false,
                stippled: false,
            },
        )]
        .into();
        assert_eq!(
            set.selected_pipelines(&ctx.device, format, depth, &stencil, &selected, PipelineUse::Preflight),
            vec![(1, "its pipeline is still compiling".to_owned())],
        );
        assert!(pending.built_on().is_none());
        assert!(set.batch(3, 1, format, depth, &stencil).is_none());
        set.materials
            .get_mut(&1)
            .unwrap()
            .pipelines
            .pending
            .remove(&key);
        set.selected_pipelines(
            &ctx.device,
            format,
            depth,
            &stencil,
            &selected,
            PipelineUse::Direct,
        );
        let pipeline = set.batch(3, 1, format, depth, &stencil).unwrap().0.clone();
        set.selected_pipelines(
            &ctx.device,
            format,
            depth,
            &stencil,
            &selected,
            PipelineUse::Direct,
        );
        assert_eq!(
            &pipeline,
            set.batch(3, 1, format, depth, &stencil).unwrap().0
        );
        assert!(set.materials[&0].pipelines.pending.is_empty());
        assert!(replacement.materials[&1].pipelines.pending.is_empty());
    }

    /// `len` bytes of `buffer` from its start.
    fn read_buffer(ctx: &gfx::GfxContext, buffer: &wgpu::Buffer, len: u64) -> Vec<u8> {
        let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: len,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(buffer, 0, &out, 0, len);
        ctx.queue.submit([enc.finish()]);
        out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        ctx.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        out.slice(..).get_mapped_range().unwrap().to_vec()
    }

    /// A program with a bitmap stage and a lightmap stage, as a world
    /// material's.
    /// A world pass's animated frame binds the image `0x0001b0a0` picks
    /// (`layer_pass::frame_image`) for its stage, the other stages none;
    /// one that lands on the rasterizer default texture, or a frame stage
    /// with no sampled frame, has no choice.
    #[test]
    fn an_animated_frame_picks_each_frame_stage_s_image() {
        let counts = [None, Some(3), None, Some(4)];
        assert_eq!(
            ProgramSet::frame_choice(counts, [None, Some(7.5), None, Some(5e-5)]),
            Some([None, Some(1), None, Some(0)]),
            "fmod(7.5, 3) floors to 1; a frame under 1e-4 binds image 0"
        );
        assert_eq!(ProgramSet::frame_choice(counts, [None, Some(6.0), None, Some(2.75)]), Some([None, Some(0), None, Some(2)]));
        assert_eq!(ProgramSet::frame_choice(counts, [None, Some(-1.5), None, Some(1.0)]), None, "fmod keeps the sign: the default texture");
        assert_eq!(ProgramSet::frame_choice(counts, [None, Some(1.0), None, None]), None, "no frame sampled for stage 3");
        assert_eq!(ProgramSet::frame_choice([None; 4], [None; 4]), Some([None; 4]));
    }

    fn staged_program() -> MaterialProgram {
        let mut program = compile(&plain_look(), &plain_program()).unwrap();
        program.dims[..2].fill(Some(TextureDim::D2));
        program.stages[0] = Stage::Bitmap {
            bitmap: map::TagId(7),
            image: 1,
        };
        program.stages[1] = Stage::Lightmap;
        program
    }

    #[test]
    fn a_constant_edit_changes_constants_and_anything_else_the_program() {
        let base = staged_program();
        assert_eq!(base.change_to(&base.clone()), ProgramChange::None);
        let mut constant = base.clone();
        constant.vertex.constants[20][0] += 1.0;
        assert_eq!(base.change_to(&constant), ProgramChange::Constants);
        let mut colour = base.clone();
        colour.pixel = constant.pixel;
        colour.def.constant0[0] ^= 1;
        assert_eq!(
            base.change_to(&colour),
            ProgramChange::None,
            "the definition's constants reach the GPU through the uniforms"
        );
        let mut bitmap = base.clone();
        bitmap.stages[0] = Stage::Bitmap {
            bitmap: map::TagId(8),
            image: 1,
        };
        assert_eq!(base.change_to(&bitmap), ProgramChange::Program);
        let mut module = base.clone();
        module.wgsl.push_str("\n// edited");
        assert_eq!(base.change_to(&module), ProgramChange::Program);
    }

    /// A constants-only refresh rewrites the buffers in place; the set
    /// then holds what a set built from the edited program holds.
    #[test]
    fn a_refreshed_set_equals_one_built_from_the_edited_shader() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let page = LightmapKey {
            page: 0,
            palette: Some(0),
        };
        let world = World {
            batches: vec![crate::world::Batch {
                material: 0,
                lightmap: Some(page),
                first_draw: 0,
                draw_count: 0,
            }],
            ..Default::default()
        };
        let build = |program: &MaterialProgram| {
            ProgramSet::new(
                &ctx.device,
                &ctx.queue,
                &world,
                [(0, program.clone())].into(),
                &mut |_| Some(Image::solid([7; 4])),
                &mut |_| Some(Image::solid([9; 4])),
            )
        };
        let base = staged_program();
        let mut edited = base.clone();
        edited.vertex.constants[20] = [0.25, 0.5, 0.75, 1.0];
        edited.pixel.c0[0] = [0.5; 4];
        let mut set = build(&base);
        let (vertex, pixel) = (
            set.materials[&0].vertex_buffer.clone(),
            set.materials[&0].pixel_buffer.clone(),
        );
        let done = set
            .refresh(
                &ctx.device,
                &ctx.queue,
                &world,
                [(0, edited.clone())].into(),
                &mut |_| panic!("no decode for constants"),
                &HashMap::new(),
            )
            .unwrap();
        assert_eq!(
            done,
            Refreshed {
                constants: vec![0],
                ..Default::default()
            }
        );
        assert_eq!(set.materials[&0].vertex_buffer, vertex, "in place");
        let fresh = build(&edited);
        assert_eq!(
            set.program(0).unwrap().vertex,
            fresh.program(0).unwrap().vertex
        );
        assert_eq!(
            set.program(0).unwrap().pixel,
            fresh.program(0).unwrap().pixel
        );
        let (vl, pl) = (
            VertexUniforms::SIZE as u64,
            set.materials[&0].program.pixel.to_bytes().len() as u64,
        );
        assert_eq!(
            read_buffer(&ctx, &vertex, vl),
            read_buffer(&ctx, &fresh.materials[&0].vertex_buffer, vl)
        );
        assert_eq!(
            read_buffer(&ctx, &pixel, pl),
            read_buffer(&ctx, &fresh.materials[&0].pixel_buffer, pl)
        );
    }

    /// A change past the constants (a template's: another stage image)
    /// builds only the edited material again, with the load's lightmap
    /// page; the other material keeps every resource it had.
    #[test]
    fn a_program_change_rebuilds_only_the_materials_that_use_it() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let page = LightmapKey {
            page: 0,
            palette: Some(0),
        };
        let batch = |material| crate::world::Batch {
            material,
            lightmap: Some(page),
            first_draw: 0,
            draw_count: 0,
        };
        let world = World {
            batches: vec![batch(0), batch(1), batch(0)],
            ..Default::default()
        };
        let base = staged_program();
        let mut pages = 0;
        let mut set = ProgramSet::new(
            &ctx.device,
            &ctx.queue,
            &world,
            [(0, base.clone()), (1, base.clone())].into(),
            &mut |_| Some(Image::solid([7; 4])),
            &mut |_| {
                pages += 1;
                Some(Image::solid([9; 4]))
            },
        );
        assert_eq!(pages, 1);
        let other = (
            set.materials[&1].vertex_buffer.clone(),
            set.batch_groups[1].clone(),
        );
        let old = (
            set.materials[&0].vertex_buffer.clone(),
            set.batch_groups[0].clone(),
        );
        let mut edited = base.clone();
        edited.stages[0] = Stage::Bitmap {
            bitmap: map::TagId(8),
            image: 0,
        };
        let mut decoded = Vec::new();
        let done = set
            .refresh(
                &ctx.device,
                &ctx.queue,
                &world,
                [(0, edited)].into(),
                &mut |s| {
                    decoded.push(s);
                    Some(Image::solid([3; 4]))
                },
                &HashMap::new(),
            )
            .unwrap();
        assert_eq!(
            done,
            Refreshed {
                rebuilt: vec![0],
                ..Default::default()
            }
        );
        assert_eq!(
            decoded,
            vec![Stage::Bitmap {
                bitmap: map::TagId(8),
                image: 0
            }]
        );
        assert_ne!(set.materials[&0].vertex_buffer, old.0);
        assert_ne!(set.batch_groups[0], old.1);
        assert_eq!(
            set.batch_groups[0], set.batch_groups[2],
            "one group per material and page"
        );
        assert_eq!(
            (
                set.materials[&1].vertex_buffer.clone(),
                set.batch_groups[1].clone()
            ),
            other
        );
        let texture = set.materials[&0].stage_views[0]
            .as_ref()
            .unwrap()
            .texture()
            .clone();
        assert_eq!(first_texel(&ctx, &texture), [3; 4]);
        // A material with no program refuses the whole refresh.
        let refused = set.refresh(
            &ctx.device,
            &ctx.queue,
            &world,
            [(0, base.clone()), (5, base)].into(),
            &mut |_| None,
            &HashMap::new(),
        );
        assert!(refused.is_err());
        assert_eq!(
            set.program(0).unwrap().stages[0],
            Stage::Bitmap {
                bitmap: map::TagId(8),
                image: 0
            },
            "nothing swapped"
        );
    }

    /// The texel at the origin of `t`'s first level (an RGBA8 texture).
    fn first_texel(ctx: &gfx::GfxContext, t: &wgpu::Texture) -> [u8; 4] {
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            t.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        ctx.queue.submit([enc.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        ctx.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        [bytes[0], bytes[1], bytes[2], bytes[3]]
    }

    /// A live edit's pixels land in every texture made from the image,
    /// each signed variant biased as at load; a size change is refused
    /// and writes nothing (docs/apps/studio/realtime-edits.md, "The native
    /// refresh").
    #[test]
    fn an_image_rewrite_reaches_every_variant_and_a_size_change_is_refused() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let world = World {
            batches: vec![crate::world::Batch {
                material: 0,
                lightmap: None,
                first_draw: 0,
                draw_count: 0,
            }],
            ..Default::default()
        };
        let bitmap = map::TagId(7);
        let mut program = compile(&plain_look(), &plain_program()).unwrap();
        program.dims[0] = Some(TextureDim::D2);
        program.stages[0] = Stage::Bitmap { bitmap, image: 1 };
        let mut signed = program.clone();
        signed.signed[0][0] = true;
        let set = ProgramSet::new(
            &ctx.device,
            &ctx.queue,
            &world,
            [(0, program.clone()), (1, program), (2, signed)].into(),
            &mut |_| Some(Image::solid([1, 2, 3, 4])),
            &mut |_| None,
        );
        assert_eq!(set.image_stages(bitmap, 1), vec![0]);
        assert!(set.image_stages(bitmap, 0).is_empty());
        let plain = set.materials[&0].stage_views[0]
            .as_ref()
            .unwrap()
            .texture()
            .clone();
        let biased = set.materials[&2].stage_views[0]
            .as_ref()
            .unwrap()
            .texture()
            .clone();

        let decoded = HashMap::from([(0, Image::solid([10, 20, 30, 40]))]);
        assert_eq!(
            set.rewrite_image(&ctx.queue, bitmap, 1, &decoded),
            Ok(2),
            "shared plain texture once, signed once"
        );
        assert_eq!(first_texel(&ctx, &plain), [10, 20, 30, 40]);
        assert_eq!(first_texel(&ctx, &biased), [10 ^ 0x80, 20, 30, 40]);

        let bigger = HashMap::from([(0, Image::level(2, 2, vec![99; 16]).unwrap())]);
        assert_eq!(
            set.rewrite_image(&ctx.queue, bitmap, 1, &bigger),
            Err(crate::gpu::ImageRefusal::Size)
        );
        assert_eq!(
            first_texel(&ctx, &plain),
            [10, 20, 30, 40],
            "refused: nothing written"
        );
        assert_eq!(
            set.rewrite_image(&ctx.queue, bitmap, 1, &HashMap::new()),
            Err(crate::gpu::ImageRefusal::NotDecoded)
        );
        assert_eq!(
            set.rewrite_image(&ctx.queue, map::TagId(8), 1, &decoded),
            Ok(0),
            "no texture of another bitmap"
        );
    }

    /// A lightmap page rewritten in place changes the texel the batch
    /// group samples, and every holder of the page is one texture; a size
    /// change is refused and writes nothing (docs/apps/studio/realtime-edits.md,
    /// "The native refresh").
    #[test]
    fn a_lightmap_page_rewrite_changes_the_sampled_texel() {
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let page = LightmapKey {
            page: 3,
            palette: Some(1),
        };
        let mut b = WorldBuilder::new();
        b.add_section(
            Owner::Cluster(0),
            &SectionInput {
                positions: vec![
                    [10.0, 2.0, -2.0],
                    [10.0, -2.0, -2.0],
                    [10.0, 2.0, 2.0],
                    [10.0, -2.0, 2.0],
                ],
                uvs: vec![[0.5; 2]; 4],
                lightmap_uvs: vec![[0.5; 2]; 4],
                normals: vec![[-1.0, 0.0, 0.0]; 4],
                parts: vec![PartInput {
                    material: 0,
                    transparent: false,
                    triangles: vec![[0, 1, 2], [1, 3, 2]],
                }],
                ..Default::default()
            },
            &Placement::IDENTITY,
            Some(page),
        );
        let world = b.finish();
        let mut program = compile(&plain_look(), &plain_program()).unwrap();
        program.dims[..2].fill(Some(TextureDim::D2));
        program.stages[0] = Stage::Bitmap {
            bitmap: map::TagId(7),
            image: 1,
        };
        program.stages[1] = Stage::Lightmap;
        let set = ProgramSet::new(
            &ctx.device,
            &ctx.queue,
            &world,
            [(0, program)].into(),
            &mut |_| Some(Image::solid([1, 2, 3, 4])),
            &mut |_| Some(Image::solid([7, 8, 9, 10])),
        );
        let held = set.page_textures(page);
        assert_eq!(held.len(), 1, "one texture holds the page");
        assert_eq!(first_texel(&ctx, &held[0]), [7, 8, 9, 10]);
        assert!(
            set.page_textures(LightmapKey {
                page: 3,
                palette: Some(2)
            })
            .is_empty(),
            "another palette is another page"
        );
        assert_eq!(
            crate::gpu::rewrite_pages(&ctx.queue, &held, &Image::solid([70, 80, 90, 100])),
            Ok(1)
        );
        assert_eq!(first_texel(&ctx, &held[0]), [70, 80, 90, 100]);
        let bigger = Image::level(2, 2, vec![99; 16]).unwrap();
        assert_eq!(
            crate::gpu::rewrite_pages(&ctx.queue, &held, &bigger),
            Err(crate::gpu::ImageRefusal::Size)
        );
        assert_eq!(
            first_texel(&ctx, &held[0]),
            [70, 80, 90, 100],
            "refused: nothing written"
        );
        assert_eq!(
            set.held(map::TagId(7), 1).len(),
            1,
            "the stage image is held beside the page"
        );
    }

    /// The world's packets (`GpuWorld::selection_draws`) with their view
    /// rows written at the front of the submission draw what the selected
    /// pass draws on its own encoder, adjacent triangle lists joined, and
    /// write exactly the ranges the ordered path writes.
    #[test]
    fn world_packets_draw_what_the_selected_pass_draws_with_the_view_written_up_front() {
        draw_world_samples(false);
    }

    #[test]
    fn combined_world_packets_sample_each_copys_accumulation_level_in_guest_texels() {
        draw_world_samples(true);
    }

    /// A lighting pass over its layer-1 colour: stage 0 the texture
    /// accumulation target, stage 1 the lightmap (`t0 * t1`), the
    /// accumulation and lightmap of `opaque\tex_bump_detail_blend_detail`'s
    /// lit pass without its bump ([`tangentspace_look`] has it), compiled
    /// with the lightmap at stage 1 replaced (by the bundle's arm under
    /// [`bundle_scope`], else by the sun split's `I + D * S`).
    fn accumulating_lit_program(bundle: bool) -> MaterialProgram {
        use psh::bits::{REG_T0, REG_T1, TEX_PROJECT2D, texture_modes};
        let shader = PixelShaderDef {
            final_inputs_abcd: u32::from(REG_T0) << 24 | u32::from(REG_T1) << 16,
            texture_modes: texture_modes([TEX_PROJECT2D, TEX_PROJECT2D, 0, 0]),
            ..Default::default()
        };
        let look = PassLook {
            textures: [Stage::Engine(crate::object_program::TEXACCUM_TEXTURE), Stage::Lightmap, Stage::Empty, Stage::Empty],
            pixel_shader: shader.to_bytes(),
            ..plain_look()
        };
        let _bundle = bundle.then(bundle_scope);
        compile_with_sun(&look, &plain_program(), None, stage_dims(&look), Some(1)).expect("compiles")
    }

    /// One wall of material 0 on lightmap page 0, and its key.
    fn one_lit_wall() -> (World, LightmapKey) {
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        let key = LightmapKey { page: 0, palette: Some(0) };
        let wall = SectionInput {
            positions: vec![[10.0, 2.0, -2.0], [10.0, -2.0, -2.0], [10.0, 2.0, 2.0], [10.0, -2.0, 2.0]],
            uvs: vec![[0.5; 2]; 4],
            lightmap_uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &wall, &Placement::IDENTITY, Some(key));
        (b.finish(), key)
    }

    /// A 4x2 view standing in for the texture accumulation target.
    fn accumulation_target(device: &wgpu::Device) -> wgpu::TextureView {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("test texaccum"),
                size: wgpu::Extent3d { width: 4, height: 2, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default())
    }

    #[test]
    fn a_bundle_takes_a_lightmap_pass_that_reads_the_accumulation_target() {
        use level_packs::lightmap_bundle::{Bundle, Level, Manifest, Page};
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let program = accumulating_lit_program(true);
        assert!(program.pixel_options.lightmap_arm.is_some(), "the bundle's arm is at the lightmap");
        assert_eq!(program.texaccum_stages(), [true, false, false, false]);
        let (world, _) = one_lit_wall();
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, program)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        let level = Level { ambient: vec![0], sh: [vec![[0; 4]], vec![[0; 4]], vec![[0; 4]]], suns: Vec::new() };
        let mut bundle = Bundle {
            manifest: Manifest::new("test", 0, 0, 0, content_hash::Sha256([0; 32]), "draft", 1, Vec::new()),
            pages: vec![Page { index: 0, width: 1, height: 1, mips: vec![level], shade: None }],
            sh_pages: Vec::new(),
            streams: Vec::new(),
        };
        assert_eq!(
            set.install_bundle(&ctx.device, &ctx.queue, &world, &bundle, [0.0; 3], None).err(),
            Some("the bundle names no transfer: it was baked before page units"),
            "a bundle baked before page units would draw 255 times over"
        );
        bundle.manifest.transfer = Some(level_packs::lightmap_bundle::Transfer::Linear);
        set.install_bundle(&ctx.device, &ctx.queue, &world, &bundle, [0.0; 3], None)
            .expect("an accumulating lightmap pass takes the bundle");
        let target = accumulation_target(&ctx.device);
        let installed = set.bundle.as_ref().expect("installed");
        for (n, arm) in installed.batches.iter().enumerate() {
            let Some(BatchTextures::Accumulation { page, direct, layers }) = &arm[0] else {
                panic!("the batch's group is made per draw, with the target");
            };
            assert!(page.is_some() && direct.is_none());
            let layers = layers.as_ref().expect("the bundle page's layers");
            if n != ARM_DYNAMIC {
                assert_eq!(&layers.views, &installed.pages[&0].0, "the layers of the page the batch samples");
            } else {
                // Dynamic's arm binds no baked layer (`layer_sources`).
                assert_ne!(&layers.views, &installed.pages[&0].0, "Dynamic draws no baked page");
            }
            assert!(set.accumulation_group(&ctx.device, 0, page.as_ref(), None, Some(layers), &target).is_some());
        }
        assert_ne!(installed.batches[ARM_RETAIL][0], installed.batches[ARM_DYNAMIC][0], "Retail and Dynamic bind their own blocks");
        assert_ne!(installed.batches[ARM_RETAIL][0], installed.batches[ARM_EVOLVED][0], "Retail's vectors are linear, Evolved's are Hazel's");
        // Without the bundle the same program draws the retail page through
        // the black layers.
        let Some(BatchTextures::Accumulation { page, layers: None, .. }) = &set.batch_groups[0] else {
            panic!("the retail group is made per draw too");
        };
        assert!(set.accumulation_group(&ctx.device, 0, page.as_ref(), None, None, &target).is_some());
    }

    #[test]
    fn a_material_over_many_pages_keeps_one_accumulation_group_per_page_and_target() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let program = accumulating_lit_program(false);
        let (world, _) = one_lit_wall();
        let set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, program)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        let pages: Vec<_> = (0..12).map(|_| accumulation_target(&ctx.device)).collect();
        let target = accumulation_target(&ctx.device);
        let frame = |target: &wgpu::TextureView| -> Vec<wgpu::BindGroup> {
            pages.iter().map(|p| set.accumulation_group(&ctx.device, 0, Some(p), None, None, target).expect("group")).collect()
        };
        let first = frame(&target);
        // Past the old four-group cap: every later frame binds the same groups.
        assert_eq!(first, frame(&target));
        assert_eq!(first, frame(&target));
        let kept = set.materials[&0].kept.lock().unwrap();
        assert_eq!((kept.groups.len(), kept.targets.len()), (12, 1));
    }

    #[test]
    fn a_sun_split_takes_a_lightmap_pass_that_reads_the_accumulation_target() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let program = accumulating_lit_program(false);
        assert!(program.pixel_options.sun_stage.is_some());
        let (world, key) = one_lit_wall();
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, program)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        let indirect = HashMap::from([(key, Image::solid([40, 40, 40, 255]))]);
        let direct = HashMap::from([(key, Image::solid([200, 180, 160, 255]))]);
        set.install_sun(&ctx.device, &ctx.queue, &world, &[indirect, direct], [0.0, 0.0, 1.0])
            .expect("an accumulating lightmap pass takes the split");
        let Some(BatchTextures::Accumulation { page, direct, layers: None }) = &set.sun.as_ref().expect("installed").batches[0] else {
            panic!("the batch's group is made per draw, with the target");
        };
        assert!(page.is_some() && direct.is_some(), "the indirect and direct pages");
        let target = accumulation_target(&ctx.device);
        assert!(set.accumulation_group(&ctx.device, 0, page.as_ref(), direct.as_ref(), None, &target).is_some());
    }

    /// `lightmap_tex` in brief, the layer-3 pass of the later shader levels
    /// of `opaque\tex_bump_three_detail_blend`: the lightmap at stage 0,
    /// drawn as it is (no accumulation target), compiled with its lightmap
    /// fetch replaced as a level-0 pass is (the bundle's arm under
    /// [`bundle_scope`], else the sun split's `I + D * S`).
    fn level_lit_program(bundle: bool) -> MaterialProgram {
        use psh::bits::{REG_T0, TEX_PROJECT2D, inputs, texture_modes};
        let shader = PixelShaderDef {
            final_inputs_abcd: inputs(0, 0, 0, REG_T0),
            texture_modes: texture_modes([TEX_PROJECT2D, 0, 0, 0]),
            ..Default::default()
        };
        let look = PassLook {
            textures: [Stage::Lightmap, Stage::Empty, Stage::Empty, Stage::Empty],
            pixel_shader: shader.to_bytes(),
            ..plain_look()
        };
        let _bundle = bundle.then(bundle_scope);
        compile_with_sun(&look, &plain_program(), None, stage_dims(&look), Some(0)).expect("compiles")
    }

    /// The wall of [`one_lit_wall`] with a level-1 batch over its batch
    /// (`World::add_level_batches`), and its level slot.
    fn one_lit_wall_with_a_level() -> (World, LightmapKey, u16) {
        let (mut world, key) = one_lit_wall();
        world.add_level_batches(&[(0, vec![1])].into());
        let slot = crate::world::level_material(0, 1).expect("a level slot");
        assert_eq!(world.batches.len(), 2);
        assert_eq!(world.batches[1].material, slot);
        (world, key, slot)
    }

    /// A part the guest puts at level 1 draws `lightmap_tex`, which reads
    /// no accumulation target: its batch's group is resident, while level
    /// 0's, `old_lightmap_tangentspace` in brief, is made per draw with the
    /// target the frame pins.
    #[test]
    fn a_level_one_part_samples_no_accumulation_target_and_level_zero_does() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let (world, _, slot) = one_lit_wall_with_a_level();
        let (base, level) = (accumulating_lit_program(false), level_lit_program(false));
        assert_eq!(base.texaccum_stages(), [true, false, false, false]);
        assert_eq!(level.texaccum_stages(), [false; 4]);
        let set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, base), (slot, level)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        assert!(set.program(0).is_some_and(|p| p.needs_texaccum()), "level 0 lights the layer-1 colour");
        assert!(set.program(slot).is_some_and(|p| !p.needs_texaccum()), "level 1 does not read it");
        assert!(matches!(set.batch_groups[0], Some(BatchTextures::Accumulation { .. })));
        assert!(matches!(set.batch_groups[1], Some(BatchTextures::Resident(_))), "the level batch binds its page");
    }

    /// Every level's layer-3 program takes the lighting rows' arms as level
    /// 0's does: the Dynamic row's sun split and the Rebaked row's bundle
    /// bind the level batch too, so the rows switch on a part whatever
    /// level the guest puts it at.
    #[test]
    fn a_level_one_part_takes_the_sun_split_and_the_bundle() {
        use level_packs::lightmap_bundle::{Bundle, Level, Manifest, Page, Transfer};
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let (world, key, slot) = one_lit_wall_with_a_level();
        let sun = level_lit_program(false);
        assert!(sun.pixel_options.sun_stage.is_some(), "the level's lightmap fetch takes the split");
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, accumulating_lit_program(false)), (slot, sun)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        let indirect = HashMap::from([(key, Image::solid([40, 40, 40, 255]))]);
        let direct = HashMap::from([(key, Image::solid([200, 180, 160, 255]))]);
        set.install_sun(&ctx.device, &ctx.queue, &world, &[indirect, direct], [0.0, 0.0, 1.0])
            .expect("both levels take the split");
        let batches = &set.sun.as_ref().expect("installed").batches;
        assert!(matches!(batches[0], Some(BatchTextures::Accumulation { direct: Some(_), .. })));
        assert!(matches!(batches[1], Some(BatchTextures::Resident(_))), "the level batch's split group");

        let lit = level_lit_program(true);
        assert!(lit.pixel_options.lightmap_arm.is_some(), "the level's lightmap fetch takes the bundle's arm");
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, accumulating_lit_program(true)), (slot, lit)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        let level = Level { ambient: vec![0], sh: [vec![[0; 4]], vec![[0; 4]], vec![[0; 4]]], suns: Vec::new() };
        let mut bundle = Bundle {
            manifest: Manifest::new("test", 0, 0, 0, content_hash::Sha256([0; 32]), "draft", 1, Vec::new()),
            pages: vec![Page { index: 0, width: 1, height: 1, mips: vec![level], shade: None }],
            sh_pages: Vec::new(),
            streams: Vec::new(),
        };
        bundle.manifest.transfer = Some(Transfer::Linear);
        set.install_bundle(&ctx.device, &ctx.queue, &world, &bundle, [0.0; 3], None)
            .expect("both levels take the bundle");
        for arm in &set.bundle.as_ref().expect("installed").batches {
            assert!(matches!(arm[0], Some(BatchTextures::Accumulation { layers: Some(_), .. })));
            assert!(matches!(arm[1], Some(BatchTextures::Resident(_))), "the level batch's bundle group");
        }
    }

    /// Dynamic's arm binds no baked layer of a bundle page (the live sky
    /// term in the ambient's place); Retail's and Evolved's arm keep the
    /// page's layers.
    #[test]
    fn dynamics_arm_binds_no_baked_layer() {
        let dynamic = layer_sources(1);
        assert!(!dynamic.contains(&LayerSource::Baked), "Dynamic: {dynamic:?}");
        assert_eq!(dynamic[0], LayerSource::SkyTerm);
        assert_eq!(dynamic[1..], [LayerSource::Zero; 5], "no baked vectors, sun or shade");
        assert_eq!(layer_sources(0), [LayerSource::Baked; 6], "Retail's and Evolved's arm: the page's layers");
    }

    /// A BSP with no bundle of ours under Dynamic: the world compiled with
    /// the arm takes the sky groups, which Dynamic picks and every other
    /// Lighting value leaves for the retail page.
    #[test]
    fn dynamic_with_no_bundle_draws_the_sky_term_not_the_page() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let (world, _, slot) = one_lit_wall_with_a_level();
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, accumulating_lit_program(true)), (slot, level_lit_program(true))].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        assert!(set.lit_batch_pick(1, crate::lighting::Lighting::Dynamic).is_some_and(|(_, s)| s == crate::bundle_world::LightmapSource::Retail));
        let missing = set.install_sky(&ctx.device, &ctx.queue, &world, None).expect("the arm's batches take the sky");
        assert_eq!(missing, 0);
        assert!(set.has_sky());
        assert!(!set.has_sun(), "a sky that names no sun: the sky term alone");
        let sky = &set.sky.as_ref().expect("installed").batches;
        assert!(matches!(sky[0], Some(BatchTextures::Accumulation { layers: Some(_), .. })));
        assert!(matches!(sky[1], Some(BatchTextures::Resident(_))));
        for index in 0..2 {
            let (_, source) = set.lit_batch_pick(index, crate::lighting::Lighting::Dynamic).expect("a group");
            assert_eq!(source, crate::bundle_world::LightmapSource::Sky, "batch {index} under Dynamic");
            let (_, source) = set.lit_batch_pick(index, crate::lighting::Lighting::Retail).expect("a group");
            assert_eq!(source, crate::bundle_world::LightmapSource::Retail, "batch {index} under Retail");
        }
    }

    /// A level pass with animated bitmap frames takes the sky under
    /// Dynamic: a group for each choice of frame images, which the draw
    /// picks in place of the batch's when the frame selects images
    /// (`gpu.rs`), and keeps after the Texture Filtering row rebinds.
    #[test]
    fn animated_frames_take_a_sky_group_for_every_choice() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let (world, key, slot) = one_lit_wall_with_a_level();
        let mut framed = level_lit_program(true);
        framed.frame_images[1] = (0..3).map(|image| Stage::Bitmap { bitmap: map::TagId(0xe000_0042), image }).collect();
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, accumulating_lit_program(true)), (slot, framed)].into(),
            &mut |_| Some(Image::solid([128; 4])), &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        assert_eq!(set.install_sky(&ctx.device, &ctx.queue, &world, None), Ok(0));
        assert!(set.sky_gaps().is_empty(), "{:?}", set.sky_gaps());
        let (_, source) = set.lit_batch_pick(1, crate::lighting::Lighting::Dynamic).expect("a group");
        assert_eq!(source, crate::bundle_world::LightmapSource::Sky);
        for image in 0..3 {
            let choice = [None, Some(image), None, None];
            assert!(set.sky_frame_group(1, slot, Some(key), choice).is_some(), "frame {image}");
            assert!(set.frame_group(slot, Some(key), choice).is_some(), "retail's frame {image}");
        }
        assert!(set.sky_frame_group(1, slot, Some(key), [None, Some(3), None, None]).is_none());
        assert_eq!(set.sky.as_ref().expect("installed").frames.len(), 3);
        set.refilter(&ctx.device);
        assert_eq!(set.sky.as_ref().expect("installed").frames.len(), 3, "a rebind keeps every choice");
    }

    /// An accumulating pass with animated frames takes no sky group, and
    /// the log names why.
    #[test]
    fn an_accumulating_pass_with_frames_keeps_retails_page() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let (world, _, slot) = one_lit_wall_with_a_level();
        let mut framed = accumulating_lit_program(true);
        framed.frame_images[1] = (0..2).map(|image| Stage::Bitmap { bitmap: map::TagId(0xe000_0042), image }).collect();
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, framed), (slot, level_lit_program(true))].into(),
            &mut |_| Some(Image::solid([128; 4])), &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        assert_eq!(set.install_sky(&ctx.device, &ctx.queue, &world, None), Ok(1));
        assert_eq!(set.sky_gaps(), vec![(0, sky_gap_why(true, true, true))]);
    }

    /// An accumulating material's batches in two clusters, on one page,
    /// take sky groups with each cluster's own draw block, and the frame's
    /// group cache (`gpu::accumulation_key`) keeps them apart: the second
    /// cluster's batch never draws with the first's light.
    #[test]
    fn an_accumulating_material_keeps_each_clusters_light_under_dynamic() {
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let key = LightmapKey { page: 0, palette: Some(0) };
        let wall = |x: f32| SectionInput {
            positions: vec![[x, 2.0, -2.0], [x, -2.0, -2.0], [x, 2.0, 2.0], [x, -2.0, 2.0]],
            uvs: vec![[0.5; 2]; 4],
            lightmap_uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &wall(10.0), &Placement::IDENTITY, Some(key));
        b.add_section(Owner::Cluster(1), &wall(20.0), &Placement::IDENTITY, Some(key));
        let mut world = b.finish();
        split_lighting_clusters(&mut world, |_| true);
        assert_eq!(world.batches.len(), 2, "one batch a cluster");
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, accumulating_lit_program(true))].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        assert_eq!(set.install_sky(&ctx.device, &ctx.queue, &world, None), Ok(0));
        assert!(set.sky_gaps().is_empty());
        let sky = &set.sky.as_ref().expect("installed").batches;
        let (Some(first), Some(second)) = (&sky[0], &sky[1]) else { panic!("both batches take a sky group") };
        let draw = |t: &BatchTextures| match t {
            BatchTextures::Accumulation { layers: Some(l), .. } => l.draw.clone(),
            other => panic!("an accumulating group, not {other:?}"),
        };
        assert!(draw(first).is_some() && draw(first) != draw(second), "each cluster's own draw block");
        assert_ne!(crate::gpu::accumulation_key(0, first), crate::gpu::accumulation_key(0, second));
    }

    /// Each reason a lightmap batch takes no sky group is named.
    #[test]
    fn a_sky_gap_names_its_cause() {
        assert!(sky_gap_why(false, false, false).contains("no Dynamic arm"));
        assert!(sky_gap_why(true, true, true).contains("accumulating"));
        assert!(sky_gap_why(true, true, false).contains("frames"));
        assert!(sky_gap_why(true, false, false).contains("unavailable"));
    }

    /// The no-bake path (dynamic-live-gi.md, "No bake"): with the sky's sun
    /// the sky groups draw the live sun under the cascades and the sky
    /// term, and bind no baked layer: the layers are the black ambient and
    /// zero layers, the block's ambient is the sky term, its sun live
    /// (`p.y`) with a known facing (`d.w`), and the world casts the sun.
    /// The block's `k` is the frame's: a write changes it, not a bake.
    #[test]
    fn a_no_bundle_dynamic_batch_binds_the_live_sun_and_no_baked_layer() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let (world, _, slot) = one_lit_wall_with_a_level();
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, accumulating_lit_program(true)), (slot, level_lit_program(true))].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        let sun = crate::nobake::AuthoredSun::new([0.5, 0.0, 0.8], Some([1.0, 0.9, 0.8])).unwrap();
        assert_eq!(set.install_sky(&ctx.device, &ctx.queue, &world, Some(sun)), Ok(0));
        assert!(set.has_sun(), "the sky's sun casts: the cascades draw");
        assert_eq!(set.sun_direction(), Some(sun.to_sun));
        assert_eq!(set.sky_sun(), Some(sun));
        assert!(!set.has_bundle());
        let sky = set.sky.as_ref().expect("installed");
        // No baked layer: one black ambient texel the block replaces with
        // the sky term, and zero vectors, sun and shade.
        let d = crate::bundle_world::dynamic_layers(&ctx.device, &ctx.queue);
        let formats: Vec<_> = sky.layers.views.iter().map(|v| v.texture().format()).collect();
        assert_eq!(formats[0], d.ambient.texture().format());
        assert!(formats[1..].iter().all(|f| *f == d.zero.texture().format()));
        assert!(sky.layers.views.iter().all(|v| v.texture().width() == 1 && v.texture().height() == 1), "no page-sized layer: nothing baked");
        let block = sky_block([0.9, 0.8, 0.7], Some(sun), 1.4);
        assert_eq!(block.a, [1.0, 0.0, 1.4, 0.0], "the sky term as the ambient, at the no-bake gain");
        assert_eq!(block.p[1], 1.0, "shaded by the cascades");
        assert_eq!(block.d, [sun.to_sun[0], sun.to_sun[1], sun.to_sun[2], 1.0], "the live sun's facing is known");
        assert_eq!(&block.k[..3], &[0.9, 0.8, 0.7]);
        assert_eq!(sky_block([0.9; 3], None, 1.0).k, [0.0, 0.0, 0.0, 1.0], "no sky sun: no sun term");
        // The frame's write carries the block, so the sun's strength and
        // the dials move with no bake.
        let (buffer, offset, bytes) = set.sky_write([0.9, 0.8, 0.7], 1.4).expect("sky groups");
        assert_eq!((buffer, offset, bytes), (sky.block.clone(), 0, block.to_bytes()));
        for index in 0..2 {
            let (_, source) = set.lit_batch_pick(index, crate::lighting::Lighting::Dynamic).expect("a group");
            assert_eq!(source, crate::bundle_world::LightmapSource::Sky, "batch {index} under Dynamic");
        }
    }

    /// A level with no lightmap page at all still takes the no-bake path:
    /// the arm reads no page texel under Dynamic, so a batch whose page is
    /// missing binds a white stand-in.
    #[test]
    fn a_world_with_no_lightmap_page_takes_the_sky_groups() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let (world, _, slot) = one_lit_wall_with_a_level();
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, accumulating_lit_program(true)), (slot, level_lit_program(true))].into(),
            &mut |_| None, &mut |_| None,
        );
        let sun = crate::nobake::AuthoredSun::new([0.0, 0.0, 1.0], None);
        assert_eq!(set.install_sky(&ctx.device, &ctx.queue, &world, sun), Ok(0), "every lit batch takes the sky groups");
        for index in 0..2 {
            assert!(set.lit_batch_pick(index, crate::lighting::Lighting::Dynamic).is_some_and(|(_, s)| s == crate::bundle_world::LightmapSource::Sky));
        }
    }

    /// `old_lightmap_tangentspace` (the lit pass of
    /// `opaque\tex_bump_detail_blend_detail`) in brief: stage 0 the texture
    /// accumulation target, 1 the normalization cube at the lighting
    /// vector, 2 the bump map, 3 the lightmap. Combiner 0 dots the bump
    /// with the cube into `r0` and puts the cube's blue (the flat normal's
    /// dot) in `r0.a`; 1 makes the offset `v1.a = v1.a * r0.b - v1.a *
    /// r0.a`; 2 offsets the page, `r0 = t3 + t3 * v1.a`; 3 lights the
    /// layer-1 colour, `r0 = r0 * t0 * 2`.
    fn tangentspace_look() -> PassLook {
        use psh::bits::*;
        let mut shader = PixelShaderDef {
            texture_modes: texture_modes([TEX_PROJECT2D, TEX_CUBEMAP, TEX_PROJECT2D, TEX_PROJECT2D]),
            final_inputs_abcd: inputs(0, 0, 0, REG_R0),
            final_inputs_efg: final_efg(0, 0, REG_T3 | CHAN_ALPHA, 0),
            combiner_count: 4,
            ..Default::default()
        };
        shader.rgb_inputs[0] = inputs(REG_T2 | MAP_EXPAND_NORMAL, REG_T1 | MAP_EXPAND_NORMAL, 0, 0);
        shader.rgb_outputs[0] = outputs(REG_R0, 0, 0, OUT_AB_DOT_PRODUCT);
        shader.alpha_inputs[0] = inputs(REG_T1 | CHAN_BLUE | MAP_EXPAND_NORMAL, ONE, 0, 0);
        shader.alpha_outputs[0] = outputs(REG_R0, 0, 0, 0);
        shader.alpha_inputs[1] = inputs(
            REG_V1 | CHAN_ALPHA,
            REG_R0 | CHAN_BLUE | MAP_SIGNED_IDENTITY,
            REG_V1 | CHAN_ALPHA | MAP_SIGNED_NEGATE,
            REG_R0 | CHAN_ALPHA | MAP_SIGNED_IDENTITY,
        );
        shader.alpha_outputs[1] = outputs(0, 0, REG_V1, 0);
        shader.rgb_inputs[2] = inputs(REG_T3, ONE, REG_T3, REG_V1 | CHAN_ALPHA | MAP_SIGNED_IDENTITY);
        shader.rgb_outputs[2] = outputs(0, 0, REG_R0, 0);
        shader.rgb_inputs[3] = inputs(REG_R0, REG_T0, 0, 0);
        shader.rgb_outputs[3] = outputs(REG_R0, 0, 0, OUT_SHIFTLEFT_1);
        let image = |n: u32| Stage::Bitmap { bitmap: map::TagId(0xe000_0010 + n), image: 0 };
        PassLook {
            textures: [Stage::Engine(crate::object_program::TEXACCUM_TEXTURE), image(0), image(1), Stage::Lightmap],
            pixel_shader: shader.to_bytes(),
            ..plain_look()
        }
    }

    /// `dp4 oPos, v0, c[0..3]`, the coordinates `v1` at stages 0 and 2, the
    /// lightmap's `v6` at 3, and at the cube's stage 1 the lighting vector
    /// `v5` when `vector` (else the normal `v2`).
    fn tangentspace_program(vector: bool) -> Vec<u8> {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let row = |c, mask| Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(false, OutReg::Pos, mask);
        let mov = |v, k| Inst::mac(MacOp::Mov, Some(O::v(v)), None, None).to_out(false, OutReg::T(k), 0xf);
        program(&[
            row(0, 8),
            row(1, 4),
            row(2, 2),
            row(3, 1),
            mov(1, 0),
            mov(if vector { LIGHTING_VECTOR_INPUT } else { 2 }, 1),
            mov(1, 2),
            mov(6, 3),
        ])
    }

    /// Under the bundle the retail lit pass's bump is lit at its normal:
    /// the arm reads the bump stage and zeroes the bump's offset from the
    /// flat normal where the bundle draws (`psh::bump_offset`), the
    /// lighting vector reaching the pass through the normalization cube's
    /// coordinates. The split, and the bundle without the lighting vector,
    /// keep retail's combiners.
    #[test]
    fn the_bundle_lights_the_retail_tangentspace_bump_at_its_normal() {
        let dims = [Some(TextureDim::D2), Some(TextureDim::Cube), Some(TextureDim::D2), Some(TextureDim::D2)];
        let look = tangentspace_look();
        let bundle = |vector: bool| {
            let _bundle = bundle_scope();
            compile_with_sun(&look, &tangentspace_program(vector), None, dims, Some(3)).expect("compiles")
        };
        let lit = bundle(true);
        assert_eq!(lit.texaccum_stages(), [true, false, false, false]);
        let arm = lit.pixel_options.lightmap_arm.expect("the bundle's arm");
        assert_eq!((arm.stage, arm.bump), (3, Some(2)), "lit at the bump");
        assert_eq!(arm.dot, Some(psh::ArmDot { combiner: 1, cd: false, offset: true }));
        let offset = "clamp(al_s, f32(-1.0), f32(1.0))";
        assert!(lit.wgsl.contains(&format!("select({offset}, mix(0.0, {offset}, dl_detail), xps_lm.k.w > 0.5)")),
            "the combiner bumps the page share only, leaving the analytic light at its own bumped normal");
        assert!(lit.wgsl.contains("xps_lm_normal(t2.xyz * 2.0 - 1.0)"));
        shaders::validate(&lit.wgsl).expect("valid WGSL");
        // The lighting vector reaches no stage: the flat normal, retail's
        // combiners.
        let flat = bundle(false);
        let arm = flat.pixel_options.lightmap_arm.expect("the bundle's arm");
        assert_eq!((arm.bump, arm.dot), (None, None));
        assert!(!flat.wgsl.contains("0.0, xps_lm.k.w"));
        // The split puts `I + D * S` at the page and leaves the offset to
        // retail's combiners, which bump it.
        let split = compile_with_sun(&look, &tangentspace_program(true), None, dims, Some(3)).expect("compiles");
        assert_eq!((split.pixel_options.sun_stage, split.pixel_options.lightmap_arm), (Some(3), None));
        assert!(!split.wgsl.contains("xps_lm.k.w"));
        assert!(split.wgsl.contains("xps_sun_lit(xps_frag"));
    }

    /// One material whose program did not upload (its stage image did not
    /// load) is named with why, and leaves out only its own parts: the
    /// rest of the world draws (`level_world::GameWorldDraw::encoded`).
    #[test]
    fn a_material_that_did_not_upload_leaves_out_only_its_own_parts() {
        use crate::gpu::GpuWorld;
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        use psh::bits::{CHAN_ALPHA, REG_T0, TEX_PROJECT2D, texture_modes};
        use wgpu::TextureFormat as F;
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let wall = |x: f32, material| SectionInput {
            positions: vec![[x, 2.0, -2.0], [x, -2.0, -2.0], [x, 2.0, 2.0], [x, -2.0, 2.0]],
            uvs: vec![[0.5; 2]; 4],
            lightmap_uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput { material, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &wall(10.0, 0), &Placement::IDENTITY, None);
        b.add_section(Owner::Cluster(1), &wall(12.0, 1), &Placement::IDENTITY, None);
        let world = b.finish();
        let shader = PixelShaderDef {
            final_inputs_abcd: u32::from(REG_T0),
            final_inputs_efg: u32::from(REG_T0 | CHAN_ALPHA) << 8,
            texture_modes: texture_modes([TEX_PROJECT2D, 0, 0, 0]),
            ..Default::default()
        };
        let look = |bitmap| PassLook {
            textures: [Stage::Bitmap { bitmap: map::TagId(bitmap), image: 0 }, Stage::Empty, Stage::Empty, Stage::Empty],
            pixel_shader: shader.to_bytes(),
            ..plain_look()
        };
        let loads = compile(&look(0xe000_0010), &plain_program()).unwrap();
        let unloaded = compile(&look(0xe000_0011), &plain_program()).unwrap();
        let set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, loads), (1, unloaded)].into(),
            &mut |s| matches!(s, Stage::Bitmap { bitmap: map::TagId(0xe000_0010), .. }).then(|| Image::solid([200, 100, 50, 255])),
            &mut |_| None,
        );
        let why = "stage 0's image (bitmap 0xe0000011 image 0) did not load";
        assert_eq!(set.dropped(0), None);
        assert_eq!(set.dropped(1), Some(why));
        let mut gpu = GpuWorld::with_programs(&ctx.device, &ctx.queue, world, set);
        let (color, depth) = (F::Rgba8Unorm, F::Depth24PlusStencil8);
        let parts = [(Owner::Cluster(0), 0), (Owner::Cluster(1), 0)];
        let all = gpu.select_unculled(&parts).expect("both parts are resident");
        // The whole selection is refused, the material and why named.
        assert_eq!(
            gpu.prepare_refusal(&ctx.device, color, depth, &all).as_deref(),
            Some(format!("material 1's pipeline: {why}").as_str()),
        );
        let unready = gpu.unready_materials(&ctx.device, color, depth, &all);
        assert_eq!(unready, vec![(1, why.to_owned())]);
        // Without material 1's part, material 0's draws.
        let kept = gpu.without_materials(&parts, &unready);
        assert_eq!(kept, vec![(Owner::Cluster(0), 0)]);
        let rest = gpu.select_unculled(&kept).expect("its part is resident");
        assert_eq!(gpu.prepare_refusal(&ctx.device, color, depth, &rest), None);
    }

    /// A game view's debug view (`GpuWorld::write_debug_frame`): with the
    /// fixed pass's maps bound and a mode that replaces the programs, the
    /// next selection's packets draw with the fixed pass's shader; without
    /// the maps, or in the lit view, the programs draw.
    #[test]
    fn a_game_view_draws_its_debug_view_with_the_fixed_pass_once_the_world_has_its_maps() {
        use crate::debug_mode::{self, DebugMode};
        use crate::gpu::GpuWorld;
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        use wgpu::TextureFormat as F;
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        let wall = SectionInput {
            positions: vec![[10.0, 2.0, -2.0], [10.0, -2.0, -2.0], [10.0, 2.0, 2.0], [10.0, -2.0, 2.0]],
            uvs: vec![[0.5; 2]; 4],
            lightmap_uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &wall, &Placement::IDENTITY, None);
        let world = b.finish();
        let set = |world: &World| {
            let program = compile(&plain_look(), &plain_program()).unwrap();
            ProgramSet::new(&ctx.device, &ctx.queue, world, [(0, program)].into(), &mut |_| None, &mut |_| None)
        };
        let camera = crate::camera::RenderCamera {
            position: [0.0, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 90f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 64, 64],
            near: 0.0625,
            far: 1024.0,
        };
        let view = ViewInputs::from_camera(&camera, (64, 64));
        let (color, depth) = (F::Rgba8Unorm, F::Depth24PlusStencil8);
        let shader = |gpu: &mut GpuWorld| {
            let selection = gpu.select_unculled(&[(Owner::Cluster(0), 0)]).expect("the wall is resident");
            assert!(gpu.prepare_selection(&ctx.device, color, depth, &selection));
            gpu.write_debug_frame(&camera, [0.0, 0.0, 64.0, 64.0], (64, 64));
            let draws = gpu.selection_draws(color, depth, (64, 64), &selection, &view).expect("the wall draws");
            draws.packets[0].summary().shader
        };
        let mut plain = GpuWorld::with_programs(&ctx.device, &ctx.queue, world.clone(), set(&world));
        let mut mapped = GpuWorld::with_programs_and_debug_maps(
            &ctx.device, &ctx.queue, world.clone(), set(&world),
            &mut |_| Some(Image::solid([200, 100, 50, 255])), &mut |_| None, &HashMap::new(),
        );
        debug_mode::set(DebugMode::Lit);
        let lit = shader(&mut mapped);
        assert!(!mapped.write_debug_frame(&camera, [0.0, 0.0, 64.0, 64.0], (64, 64)), "the lit view draws the programs");
        debug_mode::set(DebugMode::Flat);
        assert!(!plain.write_debug_frame(&camera, [0.0, 0.0, 64.0, 64.0], (64, 64)), "no maps: the programs draw");
        assert_eq!(shader(&mut plain), lit);
        assert!(mapped.draws_debug_view());
        assert_ne!(shader(&mut mapped), lit, "the fixed pass draws the debug view");
        debug_mode::set(DebugMode::Lit);
        assert_eq!(shader(&mut mapped), lit, "back to the programs");
    }

    fn draw_world_samples(accumulation: bool) {
        use crate::camera::RenderCamera;
        use crate::gpu::{DepthRule, GpuWorld, PassViewport};
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        use wgpu::{TextureFormat as F, TextureUsages as U};
        let Ok(ctx) = gfx::GfxContext::headless() else {
            return;
        };
        const SIZE: u32 = 32;
        let wall = |x: f32, material| SectionInput {
            positions: vec![
                [x, 2.0, -2.0],
                [x, -2.0, -2.0],
                [x, 2.0, 2.0],
                [x, -2.0, 2.0],
            ],
            uvs: vec![[0.5; 2]; 4],
            lightmap_uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput {
                material,
                transparent: false,
                triangles: vec![[0, 1, 2], [1, 3, 2]],
            }],
            ..Default::default()
        };
        let key = LightmapKey {
            page: 0,
            palette: Some(0),
        };
        let page = Some(key);
        let mut b = WorldBuilder::new();
        b.add_section(
            Owner::Cluster(0),
            &wall(10.0, 0),
            &Placement::IDENTITY,
            page,
        );
        b.add_section(
            Owner::Cluster(1),
            &wall(12.0, 0),
            &Placement::IDENTITY,
            page,
        );
        b.add_section(
            Owner::Cluster(2),
            &wall(14.0, 1),
            &Placement::IDENTITY,
            page,
        );
        let world = b.finish();
        // The shader returns the bound atlas texel, making a wrong copy
        // or a missed bind visible in the target (including the packet path).
        use psh::bits::{CHAN_ALPHA, REG_T1, TEX_PROJECT2D, texture_modes};
        let shader = PixelShaderDef {
            final_inputs_abcd: u32::from(REG_T1),
            final_inputs_efg: u32::from(REG_T1 | CHAN_ALPHA) << 8,
            texture_modes: texture_modes([0, TEX_PROJECT2D, 0, 0]),
            ..Default::default()
        };
        let stage = if accumulation { Stage::Engine(crate::object_program::TEXACCUM_TEXTURE) } else { Stage::Lightmap };
        let look = PassLook {
            textures: [Stage::Empty, stage, Stage::Empty, Stage::Empty],
            pixel_shader: shader.to_bytes(),
            ..plain_look()
        };
        let mut program = compile(&look, &plain_program()).unwrap();
        if accumulation {
            program.texaccum_dimensions.push((
                tags_material::EngineVertexConstant { bank: 1, reg: 2, mode: 9, stage: 2, source: 0 },
                0b0011,
            ));
            program.vertex.constants[20] = [0.0, 0.0, -7.0, 11.0];
        }
        let mut set = ProgramSet::new(
            &ctx.device, &ctx.queue, &world, [(0, program.clone()), (1, program)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])),
        );
        if !accumulation {
            let on = HashMap::from([(key, Image::solid([240, 60, 90, 255]))]);
            let off = HashMap::from([(key, Image::solid([20, 60, 90, 255]))]);
            assert!(set.install_relight(&ctx.device, &ctx.queue, &world, &[on.clone(), HashMap::new()]).is_err());
            assert!(!set.has_relight(), "a missing lamp-off page refuses both arms");
            set.install_relight(&ctx.device, &ctx.queue, &world, &[on, off]).unwrap();
        }
        let mut gpu = GpuWorld::with_programs(&ctx.device, &ctx.queue, world, set);
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 60f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, SIZE as i16, SIZE as i16],
            near: 0.0625,
            far: 1024.0,
        };
        let parts = [
            (Owner::Cluster(0), 0),
            (Owner::Cluster(1), 0),
            (Owner::Cluster(2), 0),
        ];
        let mut selection = gpu
            .select_parts(&parts, &camera)
            .expect("all parts in view");
        if accumulation {
            assert!(!gpu.select_texaccum(&mut selection, None));
            let target = crate::world_layers::Texaccum { surface: Some(17), texture: 21, size: (4, 2) };
            assert!(gpu.select_texaccum(&mut selection, Some(target)));
        }
        assert!(gpu.prepare_selection(&ctx.device, F::Rgba8Unorm, F::Depth32Float, &selection));
        let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
        constants[..4].copy_from_slice(&[
            [0.0, -2.0, 0.0, 16.0],
            [0.0, 0.0, -2.0, 16.0],
            [0.5, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
        ]);
        let view = ViewInputs {
            constants,
            guest_size: (SIZE, SIZE),
            size: (SIZE, SIZE),
            z_scale: 16_777_215.0,
            eye_view: false,
            w_clip: None,
        };
        let texture = |format| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: SIZE,
                    height: SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: U::RENDER_ATTACHMENT | U::COPY_SRC,
                view_formats: &[],
            })
        };
        assert_eq!(gpu.relit_lightmap_ranges(&selection), if accumulation { 0 } else { parts.len() });
        let mut images = Vec::new();
        // Packets first: the rows they read are only those written ahead.
        let retail_cases = [
            (crate::lighting::Lighting::Retail, true, [10, 50, 90]),
            (crate::lighting::Lighting::Retail, false, [10, 50, 90]),
            (crate::lighting::Lighting::RelightOn, true, [240, 60, 90]),
            (crate::lighting::Lighting::RelightOn, false, [240, 60, 90]),
            (crate::lighting::Lighting::RelightOff, true, [20, 60, 90]),
            (crate::lighting::Lighting::RelightOff, false, [20, 60, 90]),
            (crate::lighting::Lighting::Retail, true, [10, 50, 90]),
        ];
        let combined_cases = [
            (crate::lighting::Lighting::Retail, true, [31, 75, 95]),
            (crate::lighting::Lighting::Retail, true, [75, 31, 95]),
        ];
        let cases: &[_] = if accumulation { &combined_cases } else { &retail_cases };
        for &(lighting, packets, expected) in cases {
            let (color, depth) = (texture(F::Rgba8Unorm), texture(F::Depth32Float));
            let (cv, dv) = (
                color.create_view(&Default::default()),
                depth.create_view(&Default::default()),
            );
            let target = gfx::RenderTarget {
                color: &cv,
                color_format: F::Rgba8Unorm,
                depth: Some(&dv),
                depth_format: Some(F::Depth32Float),
                size: (SIZE, SIZE),
                samples: 1,
            };
            let arena = gfx::ring::UploadPool::default().begin();
            let mut enc = ctx.device.create_command_encoder(&Default::default());
            drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &cv,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &dv,
                    stencil_ops: None,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            }));
            let source = accumulation.then(|| {
                // The constant texture coordinate (.5,.5) is the centre of
                // guest texel zero. Scale this copy 2x; every texel outside
                // its top-left 2x2 is black.
                let mut rgba = vec![0; 8 * 4 * 4];
                for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let at = (y * 8 + x) * 4;
                    rgba[at..at + 4].copy_from_slice(&[expected[0], expected[1], expected[2], 255]);
                }
                crate::gpu::texture(&ctx.device, &ctx.queue, &Image::level(8, 4, rgba).unwrap(), "synthetic target 1")
            });
            if accumulation {
                assert!(gpu.selection_draws_lit(F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE),
                    &selection, &view, lighting).is_err());
            }
            let draws = gpu
                .selection_draws_bound(
                    F::Rgba8Unorm,
                    F::Depth32Float,
                    (SIZE, SIZE),
                    &selection,
                    &view,
                    lighting,
                    source.as_ref().map(|v| (&ctx.device, v)),
                )
                .unwrap();
            assert_eq!(
                (draws.ranges, draws.packets.len()),
                (3, 2),
                "clusters 0 and 1 join"
            );
            assert_eq!(
                draws.writes.len(),
                if accumulation { 4 } else { 2 + 2 * 2 },
                "each material's pixel tail, its vertex prefix and viewport"
            );
            if accumulation {
                let vertex_blocks: Vec<_> = draws.writes.iter().filter(|(_, _, data)| data.len() == VertexUniforms::SIZE).collect();
                assert_eq!(vertex_blocks.len(), 2);
                for (_, offset, data) in vertex_blocks {
                    assert_eq!(*offset, 0);
                    assert_eq!(&data[20 * 16..21 * 16], bytemuck::bytes_of(&[4.0f32, 2.0, -7.0, 11.0]));
                }
            }
            if packets {
                // Ahead of the submission (`GfxBackend::write_ahead`).
                for (buffer, offset, bytes) in &draws.writes {
                    arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
                }
                gfx::renderer::encode_pass(
                    &mut enc,
                    &target,
                    gfx::Clear::NONE,
                    &draws.packets,
                );
            } else {
                let mut uploads = gfx::ring::EncoderUploads {
                    device: &ctx.device,
                    queue: &ctx.queue,
                    arena: &arena,
                    encoder: &mut enc,
                };
                assert!(gpu.write_selection(
                    &mut uploads,
                    &selection,
                    Some(&view),
                    &camera,
                    DepthRule::D24
                ));
                assert!(
                    draws
                        .writes
                        .iter()
                        .all(|(buffer, ..)| arena.wrote_in_order(buffer))
                );
                let vp = PassViewport {
                    x: 0.0,
                    y: 0.0,
                    width: SIZE as f32,
                    height: SIZE as f32,
                };
                assert_eq!(
                    gpu.encode_selection_lit(
                        &mut enc,
                        &cv,
                        F::Rgba8Unorm,
                        &dv,
                        F::Depth32Float,
                        vp,
                        (SIZE, SIZE),
                        &selection,
                        lighting,
                    ),
                    3
                );
            }
            let front = arena.upload_commands(&ctx.queue);
            ctx.queue.submit(front.into_iter().chain([enc.finish()]));
            ctx.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            let read = |t, aspect| gfx::readback::read_texture(&ctx, t, aspect, 4, (SIZE, SIZE));
            let pixels = read(&color, wgpu::TextureAspect::All);
            assert!(pixels.chunks_exact(4).any(|p| p[..3] == expected), "{lighting:?}, packets {packets}");
            images.push((pixels, read(&depth, wgpu::TextureAspect::DepthOnly)));
        }
        if accumulation {
            assert_ne!(images[0].0, images[1].0);
            assert_eq!(images[0].1, images[1].1);
            return;
        }
        assert_eq!(images[0], images[1]);
        assert_eq!(images[2], images[3]);
        assert_eq!(images[4], images[5]);
        assert_eq!(images[0], images[6], "reference survives both display draws");
        assert_eq!(images[0].1, images[4].1, "swapping the lightmap cannot move a surface");
        assert!(gpu.discard_relight());
        assert_eq!(gpu.relit_lightmap_ranges(&selection), 0);
    }

    /// A game view's selected parts culled on the GPU
    /// (`GpuWorld::culled_selection_draws`): the guest's list whole, a part
    /// behind the camera and a repeated part included, draws what the
    /// frustum-checked packets of its visible parts draw, and the cull's
    /// slots keep exactly the parts `Frustum::sides` keeps.
    #[test]
    fn culled_world_packets_draw_what_the_admitted_packets_draw() {
        use crate::camera::RenderCamera;
        use crate::cull::Frustum;
        use crate::gpu::GpuWorld;
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        use wgpu::{TextureFormat as F, TextureUsages as U};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        const SIZE: u32 = 32;
        let wall = |x: f32, y: f32| SectionInput {
            positions: vec![[x, y + 2.0, -2.0], [x, y - 2.0, -2.0], [x, y + 2.0, 2.0], [x, y - 2.0, 2.0]],
            uvs: vec![[0.5; 2]; 4],
            lightmap_uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        };
        let key = LightmapKey { page: 0, palette: Some(0) };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &wall(10.0, 0.0), &Placement::IDENTITY, Some(key));
        // Behind the camera, and far to its side: both outside the lens.
        b.add_section(Owner::Cluster(1), &wall(-10.0, 0.0), &Placement::IDENTITY, Some(key));
        b.add_section(Owner::Cluster(2), &wall(10.0, 60.0), &Placement::IDENTITY, Some(key));
        let world = b.finish();
        let program = compile(&plain_look(), &plain_program()).unwrap();
        let set = ProgramSet::new(&ctx.device, &ctx.queue, &world, [(0, program)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])));
        let mut gpu = GpuWorld::with_programs(&ctx.device, &ctx.queue, world, set);
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 60f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, SIZE as i16, SIZE as i16],
            near: 0.0625,
            far: 1024.0,
        };
        let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
        constants[..4].copy_from_slice(&[
            [0.0, -2.0, 0.0, 16.0], [0.0, 0.0, -2.0, 16.0], [0.5, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0],
        ]);
        let view = ViewInputs { constants, guest_size: (SIZE, SIZE), size: (SIZE, SIZE), z_scale: 16_777_215.0, eye_view: false, w_clip: None };
        let guest = [(Owner::Cluster(0), 0), (Owner::Cluster(1), 0), (Owner::Cluster(2), 0), (Owner::Cluster(0), 0)];
        assert!(gpu.select_parts(&guest, &camera).is_none(), "the CPU admission refuses the list");
        let all = gpu.select_unculled(&guest).unwrap();
        let visible = gpu.select_parts(&[(Owner::Cluster(0), 0); 2], &camera).unwrap();
        let mut images = Vec::new();
        for culled in [false, true] {
            let selection = if culled { &all } else { &visible };
            assert!(gpu.prepare_selection(&ctx.device, F::Rgba8Unorm, F::Depth32Float, selection));
            let texture = |format| ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
                mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
                usage: U::RENDER_ATTACHMENT | U::COPY_SRC, view_formats: &[],
            });
            let (color, depth) = (texture(F::Rgba8Unorm), texture(F::Depth32Float));
            let (cv, dv) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
            let target = gfx::RenderTarget {
                color: &cv, color_format: F::Rgba8Unorm, depth: Some(&dv), depth_format: Some(F::Depth32Float),
                size: (SIZE, SIZE), samples: 1,
            };
            let arena = gfx::ring::UploadPool::default().begin();
            let mut enc = ctx.device.create_command_encoder(&Default::default());
            drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &cv, depth_slice: None, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &dv, stencil_ops: None,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                }),
                timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
            }));
            let draws = if culled {
                let crate::gpu::CulledSelection { draws, late, dispatch } = gpu.culled_selection_draws(&arena,
                    &ctx.device, &ctx.queue, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), selection, &view, &camera,
                    crate::lighting::Lighting::Retail, None, None).unwrap();
                assert!(late.is_empty() && !dispatch.has_late(), "no depth to test: the frustum's set");
                assert_eq!((draws.ranges, draws.packets.len()), (4, 2), "slots 0..3 in one run, the repeat its own");
                dispatch.record(&mut enc);
                draws
            } else {
                gpu.selection_draws_bound(F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), selection, &view,
                    crate::lighting::Lighting::Retail, None).unwrap()
            };
            for (buffer, offset, bytes) in &draws.writes {
                arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
            }
            gfx::renderer::encode_pass(&mut enc, &target, gfx::Clear::NONE, &draws.packets);
            let front = arena.upload_commands(&ctx.queue);
            ctx.queue.submit(front.into_iter().chain([enc.finish()]));
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let read = |t, aspect| gfx::readback::read_texture(&ctx, t, aspect, 4, (SIZE, SIZE));
            images.push((read(&color, wgpu::TextureAspect::All), read(&depth, wgpu::TextureAspect::DepthOnly)));
        }
        assert!(images[0].1.chunks_exact(4).any(|d| f32::from_le_bytes([d[0], d[1], d[2], d[3]]) < 1.0), "the wall is drawn");
        assert_eq!(images[0], images[1], "culled packets draw what the admitted ones draw");
        let frustum = Frustum::sides(&camera.view_projection());
        let want: Vec<bool> = gpu.world().draws.iter().map(|d| frustum.may_see(&d.bounds)).collect();
        assert_eq!(want, [true, false, false]);
        assert_eq!(gpu.read_guest_drawn(&ctx.device, &ctx.queue), want);
        let stats = gpu.read_guest_cull_stats(&ctx.device, &ctx.queue);
        assert_eq!((stats.visible, stats.total), (1, 3));

        // The pyramid's model of the programs' depth bounds what they wrote,
        // to the step: the wall's least stored depth is its nearest corner's.
        let model = crate::cull_gpu::DepthModel::program(&view);
        let least = images[1].1.chunks_exact(4).map(|d| f32::from_le_bytes([d[0], d[1], d[2], d[3]]))
            .fold(f32::INFINITY, f32::min);
        let nearest = model.nearest(&gpu.world().draws[0].bounds);
        assert!(nearest <= least && least - nearest <= 1.0 / view.z_scale, "model {nearest}, stored {least}");
        // A clip range above the wall clamps it up: the model follows.
        let clamped = crate::cull_gpu::DepthModel::program(&ViewInputs { w_clip: Some(([40.0, 1000.0], true)), ..view });
        assert_eq!(clamped.nearest(&gpu.world().draws[0].bounds), 40.0 / view.z_scale);
    }

    /// A replay of the view (a mirror, a probe face) draws no earlier
    /// layer, so a pass that tests its depth `Equal` against one lays its
    /// own there (`InheritedCull::replay_state`): on a cleared depth the
    /// view's draw leaves the colour clear and the replay's draws the wall.
    #[test]
    fn a_replay_draws_a_depth_equal_pass_on_a_cleared_depth() {
        use crate::camera::RenderCamera;
        use crate::gpu::GpuWorld;
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        use wgpu::{TextureFormat as F, TextureUsages as U};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        const SIZE: u32 = 16;
        let wall = SectionInput {
            positions: vec![[10.0, 8.0, -8.0], [10.0, -8.0, -8.0], [10.0, 8.0, 8.0], [10.0, -8.0, 8.0]],
            uvs: vec![[0.5; 2]; 4],
            lightmap_uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &wall, &Placement::IDENTITY, Some(LightmapKey { page: 0, palette: Some(0) }));
        let world = b.finish();
        let mut equal = compile(&plain_look(), &game_program()).unwrap();
        equal.state = Some(PassState { depth_compare: wgpu::CompareFunction::Equal, depth_write: false, ..world_pass(plain_look()).state });
        let set = ProgramSet::new(&ctx.device, &ctx.queue, &world, [(0, equal)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])));
        let mut gpu = GpuWorld::with_programs(&ctx.device, &ctx.queue, world, set);
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 60f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, SIZE as i16, SIZE as i16],
            near: 0.0625,
            far: 1024.0,
        };
        let view = ViewInputs::from_camera(&camera, (SIZE, SIZE));
        let texture = |format, usage| ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
            usage, view_formats: &[],
        });
        let color = texture(F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let depth = texture(F::Depth32Float, U::RENDER_ATTACHMENT);
        let centre = |gpu: &mut GpuWorld, replay: bool| {
            gpu.set_inherited_cull(InheritedCull { replay, ..InheritedCull::default() });
            let selection = gpu.select_unculled(&[(Owner::Cluster(0), 0)]).unwrap();
            assert!(gpu.prepare_selection(&ctx.device, F::Rgba8Unorm, F::Depth32Float, &selection));
            let draws = gpu.selection_draws_bound(F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), &selection, &view,
                crate::lighting::Lighting::Retail, None).unwrap();
            let (cv, dv) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
            let target = gfx::RenderTarget {
                color: &cv, color_format: F::Rgba8Unorm, depth: Some(&dv), depth_format: Some(F::Depth32Float),
                size: (SIZE, SIZE), samples: 1,
            };
            let arena = gfx::ring::UploadPool::default().begin();
            for (buffer, offset, bytes) in &draws.writes {
                arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
            }
            let mut enc = ctx.device.create_command_encoder(&Default::default());
            let clear = gfx::Clear { color: Some([0.0; 4]), depth: Some(1.0), ..gfx::Clear::NONE };
            gfx::renderer::encode_pass(&mut enc, &target, clear, &draws.packets);
            let front = arena.upload_commands(&ctx.queue);
            ctx.queue.submit(front.into_iter().chain([enc.finish()]));
            let pixels = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
            let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
            pixels[at..at + 4].to_vec()
        };
        assert_eq!(centre(&mut gpu, false), [0, 0, 0, 0], "the view's Equal pass finds no earlier depth");
        assert_ne!(centre(&mut gpu, true), [0, 0, 0, 0], "the replay's lays its own and draws the wall");
    }

    /// A game view's occlusion (`GpuWorld::culled_selection_draws` with
    /// its depth): a box behind a wall drawn last view is drawn early and
    /// found hidden, so the next view draws only the wall; the box is drawn
    /// in the view the wall leaves, by the late run. A binding whose order
    /// matters (here depth-equal) has no late packets and draws from the
    /// frustum alone, early. A depth target the pass cannot read is a
    /// named skip.
    #[test]
    fn game_view_occlusion_hides_what_the_wall_covers_and_keeps_ordered_draws_early() {
        use crate::camera::RenderCamera;
        use crate::gpu::{CulledSelection, GpuWorld, PassViewport, keeps_order};
        use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
        use wgpu::{TextureFormat as F, TextureUsages as U};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        const SIZE: u32 = 32;
        let quad = |x: f32, half: f32, material: u16| SectionInput {
            positions: vec![[x, half, -half], [x, -half, -half], [x, half, half], [x, -half, half]],
            uvs: vec![[0.5; 2]; 4],
            lightmap_uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput { material, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        };
        let key = LightmapKey { page: 0, palette: Some(0) };
        let mut b = WorldBuilder::new();
        // The wall fills the lens; both boxes lie behind it.
        b.add_section(Owner::Cluster(0), &quad(10.0, 8.0, 0), &Placement::IDENTITY, Some(key));
        b.add_section(Owner::Cluster(1), &quad(20.0, 1.0, 0), &Placement::IDENTITY, Some(key));
        b.add_section(Owner::Cluster(2), &quad(20.0, 1.0, 1), &Placement::IDENTITY, Some(key));
        let world = b.finish();
        let opaque = compile(&plain_look(), &game_program()).unwrap();
        let mut equal = opaque.clone();
        equal.state = Some(PassState { depth_compare: wgpu::CompareFunction::Equal, ..world_pass(plain_look()).state });
        let set = ProgramSet::new(&ctx.device, &ctx.queue, &world, [(0, opaque), (1, equal)].into(),
            &mut |_| None, &mut |_| Some(Image::solid([10, 50, 90, 255])));
        let mut gpu = GpuWorld::with_programs(&ctx.device, &ctx.queue, world, set);
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 60f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, SIZE as i16, SIZE as i16],
            near: 0.0625,
            far: 1024.0,
        };
        let view = ViewInputs::from_camera(&camera, (SIZE, SIZE));
        let full = PassViewport { x: 0.0, y: 0.0, width: SIZE as f32, height: SIZE as f32 };
        let texture = |format, usage| ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
            usage, view_formats: &[],
        });
        let color = texture(F::Rgba8Unorm, U::RENDER_ATTACHMENT | U::COPY_SRC);
        let frame = |gpu: &mut GpuWorld, guest: &[(Owner, u32)], depth: &wgpu::Texture| {
            let selection = gpu.select_unculled(guest).unwrap();
            assert!(gpu.prepare_selection(&ctx.device, F::Rgba8Unorm, F::Depth32Float, &selection));
            let (cv, dv) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
            let target = gfx::RenderTarget {
                color: &cv, color_format: F::Rgba8Unorm, depth: Some(&dv), depth_format: Some(F::Depth32Float),
                size: (SIZE, SIZE), samples: 1,
            };
            let arena = gfx::ring::UploadPool::default().begin();
            let mut enc = ctx.device.create_command_encoder(&Default::default());
            drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &cv, depth_slice: None, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &dv, stencil_ops: None,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                }),
                timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
            }));
            let CulledSelection { draws, late, dispatch } = gpu.culled_selection_draws(&arena, &ctx.device,
                &ctx.queue, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), &selection, &view, &camera,
                crate::lighting::Lighting::Retail, None, Some((depth, &camera, full, 1))).unwrap();
            for (buffer, offset, bytes) in &draws.writes {
                arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
            }
            dispatch.record(&mut enc);
            gfx::renderer::encode_pass(&mut enc, &target, gfx::Clear::NONE, &draws.packets);
            dispatch.record_late(&mut enc);
            if !late.is_empty() {
                gfx::renderer::encode_pass(&mut enc, &target, gfx::Clear::NONE, &late);
            }
            let front = arena.upload_commands(&ctx.queue);
            ctx.queue.submit(front.into_iter().chain([enc.finish()]));
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let stats = gpu.read_guest_cull_stats(&ctx.device, &ctx.queue);
            (draws.packets.len(), late.len(), gpu.read_guest_drawn(&ctx.device, &ctx.queue), stats.occluded)
        };
        let depth = texture(F::Depth32Float, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
        let all = [(Owner::Cluster(0), 0), (Owner::Cluster(1), 0), (Owner::Cluster(2), 0)];
        // The first view knows no history: all late but the ordered box.
        // The second draws the last view's set early and finds the box
        // hidden; the third leaves it out.
        let first = frame(&mut gpu, &all, &depth);
        assert_eq!(first, (2, 1, vec![true, true, true], 0), "one late packet: the opaque binding's");
        frame(&mut gpu, &all, &depth);
        for _ in 0..2 {
            assert_eq!(frame(&mut gpu, &all, &depth), (2, 1, vec![true, false, true], 1), "the box is hidden");
        }
        // Without the wall the box is drawn the view it is revealed.
        let open = [(Owner::Cluster(1), 0), (Owner::Cluster(2), 0)];
        assert_eq!(frame(&mut gpu, &open, &depth), (2, 1, vec![false, true, true], 0), "revealed, drawn late");
        assert_eq!(gpu.guest_occlusion_skips().depth_unsampled, 0);
        // A depth the pyramid cannot read: the frustum's set, counted.
        let unread = texture(F::Depth32Float, U::RENDER_ATTACHMENT);
        assert_eq!(frame(&mut gpu, &all, &unread), (2, 0, vec![true, true, true], 0));
        let skips = gpu.guest_occlusion_skips();
        assert_eq!((skips.depth_unsampled, skips.depth_model), (1, 0));

        let pipeline = |state: Option<&PassState>| described_pipeline(WORLD_CLUSTER_PROGRAM, F::Rgba8Unorm,
            F::Depth32Float, state, None, wgpu::StencilState::default());
        let opaque = world_pass(plain_look()).state;
        assert!(!keeps_order(&pipeline(None)) && !keeps_order(&pipeline(Some(&opaque))));
        let blended = PassState { blend: Some(wgpu::BlendState::ALPHA_BLENDING), ..opaque };
        let equal = PassState { depth_compare: wgpu::CompareFunction::Equal, ..opaque };
        let unwritten = PassState { depth_write: false, ..opaque };
        for state in [blended, equal, unwritten] {
            assert!(keeps_order(&pipeline(Some(&state))), "{state:?}");
        }
    }

    /// A pass that sets its own stencil draws it, not the device's at the
    /// layer; one that sets none takes the device's.
    #[test]
    fn a_pass_with_its_own_stencil_describes_it_over_the_layers() {
        use gfx::state::{CompareFunc, StencilOp, StencilState};
        use wgpu::TextureFormat as F;
        let device = crate::fog_gpu::layer_stencil(
            &StencilState { enable: true, pass: StencilOp::Replace, ..Default::default() },
            F::Depth24PlusStencil8,
        );
        let own = StencilState { enable: true, func: CompareFunc::Equal, reference: 0x80, write_mask: 0, ..Default::default() };
        let opaque = world_pass(plain_look()).state;
        let key = |state: &PassState| {
            described_pipeline(WORLD_CLUSTER_PROGRAM, F::Rgba8Unorm, F::Depth24PlusStencil8, Some(state), None, device.clone())
                .depth_stencil
                .unwrap()
                .stencil
        };
        assert_eq!(key(&opaque), device);
        let with_own = PassState { stencil: Some(own), ..opaque };
        assert_eq!(key(&with_own), crate::fog_gpu::layer_stencil(&own, F::Depth24PlusStencil8));
        assert_eq!(key(&with_own).front.compare, wgpu::CompareFunction::Equal);
        let off = PassState { stencil: Some(StencilState::default()), ..opaque };
        assert_eq!(key(&off), wgpu::StencilState::default(), "the pass's own test off");
    }

    /// The game's convention: the clip position divided by w, then
    /// `c[10]` and `c[11]` to guest pixels (`ViewInputs::from_camera`);
    /// `oPos.w` keeps w for the W-buffer. `dp4 r0, v0, c[0..3];
    /// rcc r1.x, r0.w; mul r0.xyz, r0, c10; mad oPos.xyz, r0, r1.x, c11;
    /// mov oPos.w, r0.w`, with `plain_program`'s texcoords.
    fn game_program() -> Vec<u8> {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{IluOp, MacOp, OutReg};
        let row = |c, mask| Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_temp(0, mask);
        program(&[
            row(0, 8),
            row(1, 4),
            row(2, 2),
            row(3, 1),
            Inst::ilu(IluOp::Rcc, O::r(0).swz("w")).ilu_to_temp(1, 8),
            Inst::mac(MacOp::Mul, Some(O::r(0)), Some(O::c(10)), None).to_temp(0, 0xe),
            Inst::mac(MacOp::Mad, Some(O::r(0)), Some(O::r(1).swz("x")), Some(O::c(11))).to_out(false, OutReg::Pos, 0xe),
            Inst::mac(MacOp::Mov, Some(O::r(0)), None, None).to_out(false, OutReg::Pos, 1),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(6)), None, None).to_out(false, OutReg::T(1), 0xf),
        ])
    }

    #[test]
    fn per_draw_engine_inputs_keep_the_material_on_the_d3d_path() {
        let look = PassLook {
            per_draw_inputs: true,
            ..plain_look()
        };
        assert_eq!(
            compile(&look, &plain_program()).unwrap_err(),
            "per-draw engine inputs"
        );
        assert!(
            compile(&plain_look(), b"")
                .unwrap_err()
                .starts_with("vertex program"),
            "no microcode"
        );
    }

    fn plain_look() -> PassLook {
        PassLook {
            pass: map::TagId(0xe000_0001),
            implementation: 0,
            vertex_shader: map::TagId(0xe000_0002),
            textures: [Stage::Empty; 4],
            stage_states: Vec::new(),
            pixel_shader: shaders::PixelShaderDef::default().to_bytes(),
            vertex_constants: vec![Register {
                index: 19,
                value: [2.0, 3.0, 0.0, 0.0],
                written: 0b0011,
                origin: Origin::Instance,
            }],
            vertex_defaults: Vec::new(),
            per_draw_inputs: false,
        }
    }

    /// `dp4 oPos, v0, c[0..3]; mov oT0, v1; mov oT1, v6`.
    fn plain_program() -> Vec<u8> {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let row = |c, mask| {
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(
                false,
                OutReg::Pos,
                mask,
            )
        };
        program(&[
            row(0, 8),
            row(1, 4),
            row(2, 2),
            row(3, 1),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(6)), None, None).to_out(false, OutReg::T(1), 0xf),
        ])
    }

    #[test]
    fn a_plain_pass_links_into_a_valid_module_with_its_constants() {
        let p = compile(&plain_look(), &plain_program()).expect("compiles");
        shaders::validate(&p.wgsl).expect("valid WGSL");
        assert_eq!(p.vertex.constants[19], [2.0, 3.0, 0.0, 0.0]);
        assert_eq!(
            p.vertex.constants[TEXCOORD_DECOMPRESSION],
            [1.0, 1.0, 0.0, 0.0]
        );
        assert_eq!(p.vertex.constants[MODEL_ROWS + 1], [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(p.dims, [None; 4], "samples nothing");
        assert_eq!(p.signed, [[false; 4]; 4]);
    }

    #[test]
    fn a_transparent_pass_carries_its_alpha_test() {
        let p = compile_pass(
            &plain_look(),
            &plain_program(),
            Some((wgpu::CompareFunction::Greater, 0x40)),
        )
        .unwrap();
        shaders::validate(&p.wgsl).expect("valid WGSL");
        assert!(
            p.wgsl.contains("xps.alpha_ref.x"),
            "the test is in the fragment shader"
        );
        assert_eq!(p.pixel.alpha_ref[0], 64.0);
        let plain = compile(&plain_look(), &plain_program()).unwrap();
        assert_eq!(plain.pixel.alpha_ref[0], 0.0);
        assert!(!plain.wgsl.contains("xps.alpha_ref.x"));
    }

    #[test]
    fn a_program_reading_an_unsupplied_register_stays_on_the_d3d_path() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let reads_v9 = program(&[Inst::mac(MacOp::Mov, Some(O::v(9)), None, None).to_out(
            false,
            OutReg::Pos,
            0xf,
        )]);
        let e = compile(&plain_look(), &reads_v9).unwrap_err();
        assert!(e.contains("do not supply"), "{e}");
    }

    #[test]
    fn layer_1_accepts_an_unstreamed_colour_only_when_its_diffuse_output_is_unused() {
        use crate::fog_gpu::{FogPass, FogProgram};
        use psh::bits;
        use vsh::encode::{Inst, Operand as O, program};

        let mov = |src, dst| Inst::mac(vsh::MacOp::Mov, Some(src), None, None)
            .to_out(false, dst, 0xf);
        let colour = mov(O::v(10), vsh::OutReg::D0);
        let pos = mov(O::v(0), vsh::OutReg::Pos);
        let uv = mov(O::v(1), vsh::OutReg::T(0));
        let code = program(&[pos.clone(), uv.clone(), colour.clone()]);
        let mut pass = FogPass {
            state: world_pass(plain_look()).state,
            look: plain_look(),
            fog: Default::default(),
            planar: None,
            frames: [None; 4],
            inherits_cull: false,
        };
        pass.look.textures[0] = Stage::Bitmap { bitmap: map::TagId(9), image: 0 };
        let mut def = PixelShaderDef {
            texture_modes: bits::TEX_PROJECT2D,
            final_inputs_abcd: bits::inputs(0, 0, 0, bits::REG_T0),
            final_inputs_efg: bits::final_efg(0, 0, bits::REG_T0 | bits::CHAN_ALPHA, 0),
            ..Default::default()
        };
        pass.look.pixel_shader = def.to_bytes();
        let layer = FogProgram::compile(&pass, &code).unwrap();
        assert_eq!(layer.program.inputs, 0b11);
        shaders::validate(&layer.program.wgsl).unwrap();
        struct Texture;
        impl psh::interp::Sampler for Texture {
            fn sample(&self, _: usize, _: TextureDim, _: [f32; 3]) -> [f32; 4] {
                [0.25, 0.5, 0.75, 1.0]
            }
        }
        for d0 in [[0.0; 4], [1.0; 4]] {
            let inputs = psh::interp::Inputs { d0, t: [[0.0, 0.0, 0.0, 1.0]; 4], ..Default::default() };
            let result = psh::interp::run(
                &def, &layer.program.pixel_options, &inputs, &layer.program.pixel, &Texture,
            );
            assert_eq!(result, Some([0.25, 0.5, 0.75, 1.0]));
        }

        let refused = |pass: &FogPass, code: &[u8]| {
            assert!(FogProgram::compile(pass, code).unwrap_err().contains("0x0400"));
        };
        // The diffuse copy is dead, but the same immediate also reaches oPos.
        refused(&pass, &program(&[pos, uv, colour, mov(O::v(10), vsh::OutReg::Pos)]));
        // Both the general and the final combiners can consume diffuse.
        def.final_inputs_efg = bits::final_efg(0, 0, bits::REG_V0 | bits::CHAN_ALPHA, 0);
        pass.look.pixel_shader = def.to_bytes();
        refused(&pass, &code);
        def.final_inputs_efg = bits::final_efg(0, 0, bits::REG_T0 | bits::CHAN_ALPHA, 0);
        def.combiner_count = 1;
        def.rgb_inputs[0] = bits::inputs(bits::REG_V0, bits::ONE, 0, 0);
        def.rgb_outputs[0] = bits::outputs(bits::REG_T0, 0, 0, 0);
        pass.look.pixel_shader = def.to_bytes();
        refused(&pass, &code);
    }

    #[test]
    fn fitted_ambient_reaches_the_no_bump_alpha_pass_even_in_full_shadow() {
        use psh::bits::*;
        use vsh::encode::{Inst, Operand as O, program};
        use vsh::{MacOp, OutReg};

        let vertex = |mask| {
            let uv = Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(2), mask);
            vsh::Program::parse(&program(&[uv])).unwrap()
        };
        let mut def = PixelShaderDef {
            texture_modes: texture_modes([0, 0, TEX_PASSTHRU, 0]),
            combiner_count: 4 | COUNT_UNIQUE_C0,
            ..Default::default()
        };
        def.alpha_inputs[0] = inputs(REG_T2 | MAP_EXPAND_NORMAL, ONE, REG_T0 | CHAN_ALPHA, ONE);
        def.alpha_outputs[0] = outputs(REG_T2, REG_R0, 0, OUT_IDENTITY);
        def.rgb_inputs[2] = inputs(REG_T2 | CHAN_ALPHA, REG_C0, 0, 0);
        def.rgb_outputs[2] = outputs(REG_T2, 0, 0, OUT_SHIFTLEFT_1);
        def.rgb_inputs[3] = inputs(REG_T2, ONE, 0, 0);
        def.rgb_outputs[3] = outputs(REG_R0, 0, 0, OUT_IDENTITY);
        assert!(missing_ambient_weight(&vertex(0xc), &def));
        assert!(!missing_ambient_weight(&vertex(0xe), &def));
        let options = PixelOptions { fitted_ambient_weight: true, ..Default::default() };
        let shader = psh::translate(&def, &options);
        assert!(shader.body.contains("bitcast<i32>(xps.eye.w) < 0"));
        struct NoTextures;
        impl psh::interp::Sampler for NoTextures {
            fn sample(&self, _: usize, _: TextureDim, _: [f32; 3]) -> [f32; 4] {
                unreachable!()
            }
        }
        let mut u = psh::interp::Uniforms::default();
        u.c0[2] = [0.125, 0.25, 0.375, 0.0];
        for share in [0.0_f32, 0.5, -0.0, -0.5] {
            u.eye[3] = share;
            let result = psh::interp::run(&def, &options, &Default::default(), &u, &NoTextures).unwrap();
            let expected = if share.is_sign_negative() { [0.125, 0.25, 0.375] } else { [0.; 3] };
            assert_eq!(result[..3], expected);
        }
        def.alpha_inputs[0] = inputs(REG_T2 | CHAN_ALPHA, ONE, 0, 0);
        assert!(!missing_ambient_weight(&vertex(0xc), &def));
    }

    /// The sky's `transparent_generic_reflection` program blends the
    /// unbound `v10` and `v11` into `oD0` (`r7 = v11 · r11.y`, then
    /// `oD0 = v10 · r11.x + r7`), and its pass fetches a cube on stage 0
    /// with a final combiner that never reads `v0`. No texture mode reads
    /// the diffuse interpolant, so the copy is dead whatever the stages
    /// fetch; a combiner input of `v0`, a second output or a reserved
    /// mode keeps it live.
    #[test]
    fn an_unbound_colour_into_diffuse_is_dead_behind_any_defined_texture_mode() {
        use psh::bits;
        use vsh::encode::{Inst, Operand as O, program};
        use vsh::{MacOp, OutReg};

        let blend = [
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(0)), None).to_out(false, OutReg::Pos, 0xf),
            Inst::mac(MacOp::Mul, Some(O::v(11)), Some(O::c(20)), None).to_temp(7, 0xf),
            Inst::mac(MacOp::Mad, Some(O::v(10)), Some(O::c(21)), Some(O::r(7))).to_out(false, OutReg::D0, 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
        ];
        let parse = |insts: &[Inst]| vsh::Program::parse(&program(insts)).unwrap();
        let code = parse(&blend);
        let missing = (1 << 10) | (1 << 11);
        // As the sky's pass: t0 a cube, t1..t3 plain fetches, the final
        // combiner over t3 and r0.
        let mut def = PixelShaderDef {
            texture_modes: bits::TEX_CUBEMAP
                | bits::TEX_PROJECT2D << 5
                | bits::TEX_PROJECT2D << 10
                | bits::TEX_PROJECT2D << 15,
            final_inputs_abcd: bits::inputs(bits::REG_T3, bits::REG_T3 | bits::CHAN_ALPHA, 0, bits::REG_EF_PROD),
            final_inputs_efg: bits::final_efg(bits::REG_R0, bits::REG_V1 | bits::CHAN_ALPHA, bits::REG_T3 | bits::CHAN_ALPHA, 0),
            ..Default::default()
        };
        assert!(only_dead_outputs(&code, missing, &def), "a cube stage leaves oD0 unread");
        assert!(only_unused_diffuse(&code, missing, &def));
        for mode in [bits::TEX_PROJECT3D, bits::TEX_BUMPENVMAP_LUM, bits::TEX_DOT_RFLCT_SPEC, bits::TEX_DPNDNT_GB] {
            def.texture_modes = bits::TEX_PROJECT2D | mode << 5;
            assert!(only_dead_outputs(&code, missing, &def), "mode {mode:#x}");
        }
        // A reserved mode is not known to leave it unread.
        def.texture_modes = 0x1f;
        assert!(!only_dead_outputs(&code, missing, &def));
        def.texture_modes = bits::TEX_CUBEMAP;
        // The final combiner reading v0.
        let efg = def.final_inputs_efg;
        def.final_inputs_efg = bits::final_efg(bits::REG_R0, bits::REG_V0 | bits::CHAN_ALPHA, bits::REG_T3 | bits::CHAN_ALPHA, 0);
        assert!(!only_dead_outputs(&code, missing, &def));
        def.final_inputs_efg = efg;
        // The same colour also reaching the specular output.
        let mut both = blend.to_vec();
        both.push(Inst::mac(MacOp::Mov, Some(O::v(10)), None, None).to_out(false, OutReg::D1, 0xf));
        assert!(!only_dead_outputs(&parse(&both), missing, &def));
    }

    /// `fp_arms`' layer-1 pass (`default_texture_two_change_color_zwrite`,
    /// `stencil_texture`): the program copies the unbound `v10` into `oD0`,
    /// and the combiners write `v0.rgb` and `v1.rgb` as scratch (stages 1
    /// and 2) before the final combiner reads them as E and F. The
    /// interpolant is never read, so the copy is dead; a read of `v0` in
    /// stage 0, or of `v0.a`, which no stage writes, keeps it live.
    #[test]
    fn a_diffuse_written_before_it_is_read_leaves_the_interpolant_unread() {
        use psh::bits::{self, *};
        use vsh::encode::{Inst, Operand as O, program};
        use vsh::{MacOp, OutReg};

        let code = vsh::Program::parse(&program(&[
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(0)), None).to_out(false, OutReg::Pos, 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(10)), None, None).to_out(false, OutReg::D0, 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
        ]))
        .unwrap();
        let missing = 1 << 10;
        let mut def = PixelShaderDef {
            texture_modes: bits::texture_modes([TEX_PROJECT2D, TEX_PROJECT2D, 0, TEX_PROJECT2D]),
            input_texture: bits::input_texture(0, 0),
            combiner_count: 4 | COUNT_MUX_MSB | COUNT_UNIQUE_C0 | COUNT_UNIQUE_C1,
            final_inputs_abcd: bits::inputs(REG_R0, REG_EF_PROD, REG_ZERO, REG_ZERO),
            final_inputs_efg: bits::final_efg(REG_V0, REG_V1, REG_R0 | CHAN_ALPHA, 0x80),
            ..Default::default()
        };
        // r0 = c0 . t3, r1 = c1 . t3
        def.rgb_inputs[0] = bits::inputs(REG_C0, REG_T3, REG_C1, REG_T3);
        def.rgb_outputs[0] = bits::outputs(REG_R0, REG_R1, REG_ZERO, OUT_AB_DOT_PRODUCT | OUT_CD_DOT_PRODUCT);
        // v0 = (1 - r0) + r0 * c0, v1 = (1 - r1) + r1 * c0
        def.rgb_inputs[1] = bits::inputs(REG_R0 | MAP_UNSIGNED_INVERT, ONE, REG_R0, REG_C0);
        def.rgb_outputs[1] = bits::outputs(REG_ZERO, REG_ZERO, REG_V0, 0);
        def.rgb_inputs[2] = bits::inputs(REG_R1 | MAP_UNSIGNED_INVERT, ONE, REG_R1, REG_C0);
        def.rgb_outputs[2] = bits::outputs(REG_ZERO, REG_ZERO, REG_V1, 0);
        // r0 = t0 * t1 x2, r0.a = t0.a * t1.a
        def.rgb_inputs[3] = bits::inputs(REG_T0, REG_T1, REG_ZERO, REG_ZERO);
        def.rgb_outputs[3] = bits::outputs(REG_R0, REG_ZERO, REG_ZERO, OUT_SHIFTLEFT_1);
        def.alpha_inputs[3] = bits::inputs(REG_T0 | CHAN_ALPHA, REG_T1 | CHAN_ALPHA, REG_ZERO, REG_ZERO);
        def.alpha_outputs[3] = bits::outputs(REG_R0, REG_ZERO, REG_ZERO, 0);
        let c = def.decode();
        assert!(combiner_reads(&c, psh::Reg::V0), "the final combiner names v0");
        assert!(!combiner_reads_interpolant(&c, psh::Reg::V0));
        assert!(!combiner_reads_interpolant(&c, psh::Reg::V1));
        assert!(only_dead_outputs(&code, missing, &def), "the interpolated v0 is never read");
        // Stage 1 reading v0 as it writes it reads the interpolant.
        let stage1 = def.rgb_inputs[1];
        def.rgb_inputs[1] = bits::inputs(REG_V0 | MAP_UNSIGNED_INVERT, ONE, REG_R0, REG_C0);
        assert!(!only_dead_outputs(&code, missing, &def));
        def.rgb_inputs[1] = stage1;
        // G reading v0.a: stage 1 wrote only its colour.
        def.final_inputs_efg = bits::final_efg(REG_V0, REG_V1, REG_V0 | CHAN_ALPHA, 0x80);
        assert!(!only_dead_outputs(&code, missing, &def));
        // Unless stage 1 also copies its blue into v0's alpha.
        def.rgb_outputs[1] = bits::outputs(REG_V0, REG_ZERO, REG_ZERO, OUT_AB_BLUE_TO_ALPHA);
        def.rgb_inputs[1] = bits::inputs(REG_R0, REG_C0, REG_ZERO, REG_ZERO);
        assert!(only_dead_outputs(&code, missing, &def));
    }

    #[test]
    fn registers_the_pass_sets_come_from_its_defaults() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        // 03a's transparents read v10 and v11 (mask 0x0c00), colours the
        // pass sets with SET_VERTEX_DATA4F_M.
        let reads = program(&[
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(0)), None).to_out(
                false,
                OutReg::Pos,
                0xf,
            ),
            Inst::mac(MacOp::Mov, Some(O::v(10)), None, None).to_out(false, OutReg::D0, 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(11)), None, None).to_out(false, OutReg::D1, 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
        ]);
        let colour = |index, value| Register {
            index,
            value,
            written: 0xf,
            origin: Origin::Instance,
        };
        let look = PassLook {
            vertex_defaults: vec![
                colour(10, [0.45, 0.47, 0.43, 0.0]),
                colour(11, [0.29, 0.27, 0.25, 0.0]),
            ],
            ..plain_look()
        };
        let p = compile(&look, &reads).expect("v10 and v11 are the pass's");
        shaders::validate(&p.wgsl).expect("valid WGSL");
        assert!(p.wgsl.contains("xvs.defaults[10]") && p.wgsl.contains("xvs.defaults[11]"));
        assert_eq!(p.vertex.defaults[10], [0.45, 0.47, 0.43, 0.0]);
        assert_eq!(p.vertex.defaults[11], [0.29, 0.27, 0.25, 0.0]);
        // Only v11 set: v10 is still nobody's.
        let only_11 = PassLook {
            vertex_defaults: vec![colour(11, [0.0; 4])],
            ..plain_look()
        };
        let e = compile(&only_11, &reads).unwrap_err();
        assert!(e.contains("(0x0400)"), "{e}");
        assert_eq!(
            defaults_mask(&[colour(1, [0.0; 4]), colour(10, [0.0; 4])]),
            0x0402
        );
        assert_eq!(
            defaults_mask(&[Register {
                written: 0b0111,
                ..colour(10, [0.0; 4])
            }]),
            0
        );
    }

    #[test]
    fn signed_channels_are_stored_biased() {
        assert_eq!(
            signed_channels(1 << 29 | 1 << 28),
            [true, false, false, true]
        );
        let mut i = Image::from_levels(vec![
            (2, 1, vec![0x7f, 0x01, 0xff, 0x80, 0, 0, 0, 0]),
            (1, 1, vec![0x81, 0, 0, 0]),
        ])
        .unwrap();
        bias_signed(&mut i, [true, false, false, true]);
        assert_eq!(i.rgba, vec![0xff, 0x01, 0xff, 0x00, 0x80, 0, 0, 0x80]);
        assert_eq!(i.mips, vec![vec![0x01, 0, 0, 0x80]], "every level");
        // A signed channel keeps a DXT image off BC, as on the D3D path.
        let dxt = || {
            Image::from_levels(vec![(4, 4, vec![0; 64])])
                .unwrap()
                .with_blocks(wgpu::TextureFormat::Bc1RgbaUnorm, vec![vec![0; 8]])
        };
        let mut d = dxt();
        bias_signed(&mut d, [false; 4]);
        assert!(d.blocks.is_some(), "nothing signed: the blocks stay");
        assert!(
            describe_image(&d, true).starts_with("Bc1RgbaUnorm 4x4 levels 1"),
            "{}",
            describe_image(&d, true)
        );
        assert!(describe_image(&d, false).starts_with("Rgba8Unorm 4x4 levels 1"));
        bias_signed(&mut d, [true, false, false, false]);
        assert_eq!(d.blocks, None);
    }

    #[test]
    fn samplers_follow_the_stage_states() {
        let mut s = StageStates {
            address_u: 1,
            address_v: 3,
            address_w: 2,
            mag_filter: 1,
            min_filter: 2,
            mip_filter: 0,
            mip_lod_bias: 0,
            max_mip_level: 0,
            max_anisotropy: 0,
            color_key_op: 0,
            color_sign: 0,
            alpha_kill: 0,
            border_color: 0,
            color_key_color: 0,
            unread: [0; 2],
        };
        let d = sampler_descriptor(Some(&s));
        assert_eq!(
            (d.address_mode_u, d.address_mode_v, d.address_mode_w),
            (
                wgpu::AddressMode::Repeat,
                wgpu::AddressMode::ClampToEdge,
                wgpu::AddressMode::MirrorRepeat
            )
        );
        assert_eq!(
            (d.mag_filter, d.min_filter),
            (wgpu::FilterMode::Nearest, wgpu::FilterMode::Linear)
        );
        assert_eq!(d.lod_max_clamp, 0.0, "no mip filter: level 0 only");
        s.mip_filter = 2;
        assert_eq!(
            sampler_descriptor(Some(&s)).mipmap_filter,
            wgpu::MipmapFilterMode::Linear
        );
    }

    #[test]
    fn the_rows_clamp_raises_a_trilinear_stage_only() {
        let mut s = stage_states();
        (s.mag_filter, s.min_filter, s.mip_filter, s.max_anisotropy) = (2, 2, 2, 0);
        let d = raised_sampler_descriptor(&s, 8).unwrap();
        assert_eq!(d.anisotropy_clamp, 8);
        assert_eq!(sampler_descriptor(Some(&s)).anisotropy_clamp, 1, "retail is untouched");
        s.mip_filter = 1;
        assert_eq!(raised_sampler_descriptor(&s, 8).unwrap().anisotropy_clamp, 1, "a point mip filter keeps its filter");
        s.mip_filter = 2;
        s.min_filter = 1;
        assert_eq!(raised_sampler_descriptor(&s, 16).unwrap().anisotropy_clamp, 1, "a point min filter keeps its filter");
        // A world bump stage: anisotropic (filter 3) at 4, trilinear.
        (s.mag_filter, s.min_filter, s.mip_filter, s.max_anisotropy) = (3, 3, 2, 4);
        assert_eq!(sampler_descriptor(Some(&s)).anisotropy_clamp, 4, "retail");
        assert_eq!(raised_sampler_descriptor(&s, 16).unwrap().anisotropy_clamp, 16, "16x raises the guest's 4");
        assert_eq!(raised_sampler_descriptor(&s, 4).unwrap().anisotropy_clamp, 4);
    }

    #[test]
    fn samplers_are_made_as_the_d3d_path_makes_them() {
        // 03a's bump stage: anisotropic (filter 3) at 4, trilinear.
        let mut s = stage_states();
        (s.mag_filter, s.min_filter, s.mip_filter, s.max_anisotropy) = (3, 3, 2, 4);
        (s.address_u, s.address_v, s.address_w) = (5, 4, 1);
        s.max_mip_level = 2;
        let d = sampler_descriptor(Some(&s));
        let caps = gfx::translate::Capabilities::from_features(wgpu::Features::empty());
        let want =
            gfx::translate::SamplerKey::from_stage(&stage_state(&s).unwrap(), caps).descriptor();
        assert_eq!(d.anisotropy_clamp, 4);
        assert_eq!(
            (d.mag_filter, d.min_filter, d.mipmap_filter),
            (want.mag_filter, want.min_filter, want.mipmap_filter)
        );
        assert_eq!(
            (d.address_mode_u, d.address_mode_v, d.address_mode_w),
            (
                wgpu::AddressMode::ClampToEdge,
                wgpu::AddressMode::ClampToEdge,
                wgpu::AddressMode::Repeat
            ),
            "5 is clamp to edge, not mirror; the border clamps to the edge"
        );
        assert_eq!(
            (d.lod_min_clamp, d.lod_max_clamp),
            (2.0, 32.0),
            "MAXMIPLEVEL is the smallest LOD"
        );
        // A value gfx does not decode still makes a sampler.
        s.mag_filter = 9;
        assert_eq!(
            sampler_descriptor(Some(&s)).address_mode_u,
            wgpu::AddressMode::ClampToEdge
        );
    }

    fn stage_states() -> StageStates {
        StageStates {
            address_u: 1,
            address_v: 1,
            address_w: 1,
            mag_filter: 2,
            min_filter: 2,
            mip_filter: 2,
            mip_lod_bias: 0,
            max_mip_level: 0,
            max_anisotropy: 0,
            color_key_op: 0,
            color_sign: 0,
            alpha_kill: 0,
            border_color: 0,
            color_key_color: 0,
            unread: [0; 2],
        }
    }

    #[test]
    fn the_lod_bias_reaches_the_pixel_uniforms() {
        let mut s = stage_states();
        s.mip_lod_bias = (-0.5f32).to_bits();
        let mut nan = stage_states();
        nan.mip_lod_bias = f32::NAN.to_bits();
        let look = PassLook {
            stage_states: vec![s, nan],
            ..plain_look()
        };
        let p = compile(&look, &plain_program()).unwrap();
        assert_eq!(p.pixel.lod_bias, [-0.5, 0.0, 0.0, 0.0]);
    }

    /// `plain_look` with a final combiner (`rgb = r0`, D3D's own without
    /// fog), as the world's layer-3 passes have one.
    fn final_look(fog: bool) -> PassLook {
        let mut def = shaders::PixelShaderDef::default();
        (def.final_inputs_abcd, def.final_inputs_efg) = psh::d3d_default_final_combiner(fog, false);
        PassLook {
            pixel_shader: def.to_bytes(),
            ..plain_look()
        }
    }

    fn world_pass(look: PassLook) -> WorldPass {
        let state = PassState {
            blend: None,
            blend_constant: wgpu::Color::TRANSPARENT,
            color_writes: wgpu::ColorWrites::ALL,
            depth_write: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            primitive: wgpu::PrimitiveState::default(),
            alpha_test: Some((wgpu::CompareFunction::Greater, 0x40)),
            stencil: None,
            depth_offset: None,
        };
        WorldPass {
            look,
            state,
            inherits_cull: false,
            texaccum_dimensions: Vec::new(),
        }
    }

    #[test]
    fn a_reversed_winding_flips_the_culled_face_s_front_and_leaves_an_unculled_pass() {
        let cw: Cull = (Some(wgpu::Face::Back), wgpu::FrontFace::Cw);
        assert_eq!(
            reversed_winding(None, Some(cw)),
            Some((Some(wgpu::Face::Back), wgpu::FrontFace::Ccw)),
            "an inherited cull"
        );
        assert_eq!(reversed_winding(None, None), None, "nothing culled stays so");
        let own = PassState {
            blend: None,
            blend_constant: wgpu::Color::BLACK,
            color_writes: wgpu::ColorWrites::ALL,
            depth_write: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Front),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            alpha_test: None,
            stencil: None,
            depth_offset: None,
        };
        assert_eq!(
            reversed_winding(Some(&own), None),
            Some((Some(wgpu::Face::Front), wgpu::FrontFace::Cw)),
            "the pass's own cull"
        );
    }

    #[test]
    fn a_pass_that_inherits_its_cull_takes_the_device_s() {
        let cw: Cull = (Some(wgpu::Face::Front), wgpu::FrontFace::Cw);
        let cull = InheritedCull {
            device: Some(cw),
            placements: true,
            clusters: false,
            turned: false,
            replay: false,
        };
        assert_eq!(cull.of(true, false), Some(cw), "a placement");
        assert_eq!(cull.of(true, true), None, "a cluster, unless asked");
        assert_eq!(cull.of(false, false), None, "a pass that sets its own");
        assert_eq!(
            InheritedCull {
                clusters: true,
                ..cull
            }
            .of(true, true),
            Some(cw)
        );
        assert_eq!(
            InheritedCull {
                device: None,
                ..cull
            }
            .of(true, false),
            None,
            "not known"
        );
        let mut pass = world_pass(final_look(false));
        let (primitive, depth) = pipeline_state(Some(&pass.state), cull.of(true, false));
        assert_eq!((primitive.cull_mode, primitive.front_face), cw);
        assert_eq!(depth, (true, wgpu::CompareFunction::LessEqual));
        pass.state.primitive.front_face = wgpu::FrontFace::Ccw;
        assert_eq!(
            pipeline_state(Some(&pass.state), None).0,
            pass.state.primitive,
            "its own without one"
        );
        let world = pipeline_state(None, None).0;
        assert_eq!(
            (world.topology, world.cull_mode),
            (wgpu::PrimitiveTopology::TriangleList, None)
        );
        pass.inherits_cull = true;
        let p = compile_world(&pass, &plain_program()).expect("compiles");
        assert!(p.inherits_cull);
    }

    /// Under a replay a pass testing `Equal` tests `LessEqual`, writing
    /// depth unless it blends; any other pass, and every pass of the view,
    /// keeps its state.
    #[test]
    fn a_replay_lays_the_depth_an_equal_pass_tested() {
        let view = InheritedCull::default();
        let replay = InheritedCull { replay: true, ..view };
        let opaque = world_pass(final_look(false)).state;
        let equal = PassState { depth_compare: wgpu::CompareFunction::Equal, depth_write: false, ..opaque };
        let blended = PassState { blend: Some(wgpu::BlendState::ALPHA_BLENDING), ..equal };
        assert_eq!(view.replay_state(Some(&equal)), None, "the view draws on its layers' depth");
        let laid = replay.replay_state(Some(&equal)).expect("relaid");
        assert_eq!((laid.depth_compare, laid.depth_write), (wgpu::CompareFunction::LessEqual, true));
        let over = replay.replay_state(Some(&blended)).expect("relaid");
        assert_eq!((over.depth_compare, over.depth_write), (wgpu::CompareFunction::LessEqual, false), "a blend writes no depth");
        assert_eq!(replay.replay_state(Some(&opaque)), None, "a pass that lays its own depth");
        assert_eq!(replay.replay_state(None), None);
    }

    /// In a mirror every culled pass's winding turns: the inherited cull's
    /// and a pass's own `CULLMODE`. A pass that culls nothing still culls
    /// nothing.
    #[test]
    fn a_mirror_turns_the_winding_of_every_culled_pass() {
        let cw: Cull = (Some(wgpu::Face::Front), wgpu::FrontFace::Cw);
        let view = InheritedCull { device: Some(cw), placements: true, clusters: true, turned: false, replay: false };
        let mirror = InheritedCull { turned: true, ..view };
        let mut own = world_pass(final_look(false)).state;
        own.primitive.cull_mode = Some(wgpu::Face::Back);
        own.primitive.front_face = wgpu::FrontFace::Ccw;
        for cluster in [false, true] {
            assert_eq!(view.pass(Some(&own), true, cluster), Some(cw), "the view: the device's");
            assert_eq!(mirror.pass(Some(&own), true, cluster), Some((Some(wgpu::Face::Front), wgpu::FrontFace::Ccw)), "the mirror: the device's, turned");
            assert_eq!(view.pass(Some(&own), false, cluster), None, "the view: its own");
            let (primitive, _) = pipeline_state(Some(&own), mirror.pass(Some(&own), false, cluster));
            assert_eq!((primitive.cull_mode, primitive.front_face), (Some(wgpu::Face::Back), wgpu::FrontFace::Cw), "the mirror: its own, turned");
        }
        own.primitive.cull_mode = None;
        assert_eq!(mirror.pass(Some(&own), false, false), None, "no cull stays none");
        assert_eq!(mirror.pass(None, false, false), None, "the opaque world's: no cull");
    }

    #[test]
    fn a_world_pass_draws_its_polygon_offset_in_its_fragments() {
        let mut pass = world_pass(final_look(false));
        pass.state.depth_offset = Some(crate::pass_state::DepthOffset { units: -1.0, slope: 4.0 });
        let p = compile_world(&pass, &plain_program()).expect("compiles");
        assert_eq!((p.pixel.depth[1], p.pixel.depth[2]), (-1.0, 4.0));
        assert_eq!(p.state.and_then(|s| s.depth_offset), pass.state.depth_offset);
        let plain = compile_world(&world_pass(final_look(false)), &plain_program()).unwrap();
        assert_eq!((plain.pixel.depth[1], plain.pixel.depth[2]), (0.0, 0.0));
    }

    #[test]
    fn a_world_pass_compiles_with_its_state() {
        let p = compile_world(&world_pass(final_look(false)), &plain_program()).expect("compiles");
        shaders::validate(&p.wgsl).expect("valid WGSL");
        let state = p.state.expect("its own state");
        assert_eq!(
            state.alpha_test,
            Some((wgpu::CompareFunction::Greater, 0x40))
        );
        assert!(
            p.wgsl.contains("xps.alpha_ref.x"),
            "the alpha test is in the fragment shader"
        );
        assert_eq!(p.inputs, 0b100_0011, "v0, v1, v6");
        assert!(
            compile(&final_look(false), &plain_program())
                .unwrap()
                .state
                .is_none()
        );
    }

    #[test]
    fn world_passes_that_read_device_state_stay_on_the_d3d_path() {
        let refusal =
            |look: PassLook| compile_world(&world_pass(look), &plain_program()).unwrap_err();
        assert!(refusal(plain_look()).contains("no final combiner"));
        assert_eq!(refusal(final_look(true)), "reads the fog register");
        let mut def = PixelShaderDef::from_bytes(&final_look(false).pixel_shader).unwrap();
        def.texture_modes = 0x06 << 5;
        let bump = PassLook {
            pixel_shader: def.to_bytes(),
            ..final_look(false)
        };
        assert!(refusal(bump).contains("BumpEnvMap"));
        // The reflection modes read only the vertex program's oT1.w..oT3.w.
        let mut reflect = PixelShaderDef::from_bytes(&final_look(false).pixel_shader).unwrap();
        reflect.texture_modes = 0x0b << 10 | 0x0c << 15;
        assert_eq!(
            world_parity(&PassLook { pixel_shader: reflect.to_bytes(), ..final_look(false) }),
            Ok(())
        );
        reflect.texture_modes = 0x12 << 15;
        assert!(refusal(PassLook { pixel_shader: reflect.to_bytes(), ..final_look(false) }).contains("DotRflctSpecConst"));
        let mut border = stage_states();
        border.address_v = 4;
        let bordered = PassLook {
            textures: [Stage::Lightmap, Stage::Empty, Stage::Empty, Stage::Empty],
            stage_states: vec![border],
            ..final_look(false)
        };
        // `world_parity` still refuses a border; `compile_world` supplies it
        // from the shader (`border_scope`), so the pass compiles.
        assert_eq!(
            world_parity(&bordered).unwrap_err(),
            "stage 0 addresses the border"
        );
        assert!(
            compile_world(&world_pass(bordered), &plain_program()).is_ok(),
            "the shader reads the border colour"
        );
        let unsampled = PassLook {
            stage_states: vec![border],
            ..final_look(false)
        };
        assert!(
            compile_world(&world_pass(unsampled), &plain_program()).is_ok(),
            "only a sampled stage counts"
        );
    }

    /// A layer pass whose draw makes the structure's upload takes the rows of
    /// `c[21..26]` its program reads; without it the read refuses, and a row
    /// the pass sets itself is never the upload's.
    #[test]
    fn a_structure_row_a_program_reads_is_the_uploads_where_the_draw_makes_it() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let code = program(&[
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(0)), None).to_out(false, OutReg::Pos, 8),
            Inst::mac(MacOp::Mov, Some(O::c(23)), None, None).to_out(false, OutReg::Pos, 4),
        ]);
        let look = final_look(false);
        assert_eq!(
            world_constants_read_structure(&look, &code, false).unwrap_err(),
            "vertex program reads c[23], which the native pass does not set"
        );
        assert_eq!(world_constants_read_structure(&look, &code, true), Ok(1 << 2));
        let set = PassLook {
            vertex_constants: vec![Register {
                index: 23,
                value: [1.0; 4],
                written: 0xf,
                origin: tags_material::Origin::Instance,
            }],
            ..look
        };
        assert_eq!(world_constants_read_structure(&set, &code, true), Ok(0), "the pass's own row stays");
    }

    /// A light pass reads its border in the shader (`border_scope`): the
    /// parity check lets a bordered, sampled stage through, the pixel
    /// options carry its axes and the uniforms its colour.
    #[test]
    fn a_bordered_stage_of_a_light_pass_reads_its_border_in_the_shader() {
        let mut border = stage_states();
        border.address_w = 4;
        border.border_color = 0x80ff_4020;
        let def = PixelShaderDef::from_bytes(&final_look(false).pixel_shader).unwrap();
        assert!(pixel_parity_with(&def, &[border], [true, false, false, false], false).is_err());
        assert_eq!(pixel_parity_with(&def, &[border], [true, false, false, false], true), Ok(()));
        let _scope = border_scope();
        let look = PassLook {
            textures: [Stage::Lightmap, Stage::Empty, Stage::Empty, Stage::Empty],
            stage_states: vec![border],
            ..final_look(false)
        };
        let t = translate_pass(&PassParts {
            microcode: &plain_program(),
            pixel_shader: &look.pixel_shader,
            dims: [Some(TextureDim::D2), None, None, None],
            biased: [false; 4],
            stage_states: &look.stage_states,
            vertex_constants: &look.vertex_constants,
            vertex_defaults: &look.vertex_defaults,
            alpha_test: None,
            provided_inputs: 0xffff,
            input_fetch: [InputFetch::Float; 16],
            w_buffer: true,
            shadow: [None; 4],
            sharp_shadow: 0,
            sun_stage: None,
            sun_receive: false,
            view: ViewGiven::game_view("test"),
        });
        if let Ok(t) = t {
            assert_eq!(t.pixel_options.border, [4, 0, 0, 0]);
            assert_eq!(t.pixel.border[0], psh::argb(0x80ff_4020));
        }
    }

    #[test]
    fn a_world_program_reads_only_the_constants_the_native_pass_sets() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let reads = |c: u8| {
            program(&[
                Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(
                    false,
                    OutReg::Pos,
                    0xf,
                ),
                Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
            ])
        };
        let pass = world_pass(final_look(false));
        for c in [0, 7, 17, 19, 50, 52, 170, 171, 172] {
            assert!(compile_world(&pass, &reads(c)).is_ok(), "c[{c}] is set");
        }
        for c in [18, 21, 24, 31, 53, 174] {
            let e = compile_world(&pass, &reads(c)).unwrap_err();
            assert_eq!(
                e,
                format!("vertex program reads c[{c}], which the native pass does not set")
            );
        }
        let relative = program(&[
            Inst::mac(MacOp::Mov, Some(O::c_rel(10)), None, None).to_out(false, OutReg::Pos, 0xf),
        ]);
        assert!(
            compile_world(&pass, &relative)
                .unwrap_err()
                .contains("relative")
        );
    }

    /// The world programs' stage-2 coordinate: `oT2.xy = v1 · c[20].xy +
    /// c[20].zw`, optionally through a temporary, after the position.
    fn stage_two_program(via_temp: bool, also_pos: bool) -> Vec<u8> {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let mut v = vec![
            Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(0)), None).to_out(false, OutReg::Pos, 8),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
        ];
        if via_temp {
            v.push(
                Inst::mac(MacOp::Mad, Some(O::v(1)), Some(O::c(20)), Some(O::c(20))).to_temp(3, 0xf),
            );
            v.push(Inst::mac(MacOp::Mov, Some(O::r(3)), None, None).to_out(false, OutReg::T(2), 3));
        } else {
            v.push(
                Inst::mac(MacOp::Mad, Some(O::v(1)), Some(O::c(20)), Some(O::c(20)))
                    .to_out(false, OutReg::T(2), 3),
            );
        }
        if also_pos {
            v.push(Inst::mac(MacOp::Mov, Some(O::c(20)), None, None).to_out(false, OutReg::Pos, 4));
        }
        program(&v)
    }

    #[test]
    fn an_unset_constant_that_only_feeds_a_dead_texcoord_is_not_a_read() {
        let read = |look: &PassLook, program: Vec<u8>| world_constants_read(look, &program);
        const C20: &str = "vertex program reads c[20], which the native pass does not set";
        // c[20] unbound, stage 2's texture mode NONE (the default): oT2
        // is never fetched with, directly or through a temporary.
        let dead = final_look(false);
        for via_temp in [false, true] {
            assert_eq!(read(&dead, stage_two_program(via_temp, false)), Ok(()), "{via_temp}");
        }
        // The same value also reaching oPos is a live read.
        assert_eq!(read(&dead, stage_two_program(false, true)).unwrap_err(), C20);
        // Stage 2 fetching (a 2D projective mode): the coordinate is live.
        let mut def = PixelShaderDef::from_bytes(&dead.pixel_shader).unwrap();
        def.texture_modes = 0x01 << 10;
        let live = PassLook { pixel_shader: def.to_bytes(), ..final_look(false) };
        for via_temp in [false, true] {
            assert_eq!(read(&live, stage_two_program(via_temp, false)).unwrap_err(), C20);
        }
        // A bound c[20] was never in question.
        let bound = PassLook {
            vertex_constants: vec![Register {
                index: 20,
                value: [1.0; 4],
                written: 0xf,
                origin: tags_material::Origin::Instance,
            }],
            ..live
        };
        assert_eq!(read(&bound, stage_two_program(false, true)), Ok(()));
    }

    #[test]
    fn c20_can_feed_a_passthrough_coordinate_unused_by_the_fragment() {
        let mut look = final_look(false);
        let mut def = PixelShaderDef::from_bytes(&look.pixel_shader).unwrap();
        def.texture_modes = 4 << 10; // stage 2 passes its coordinates through
        let code = stage_two_program(true, false);
        look.pixel_shader = def.to_bytes();
        let program = compile_world(&world_pass(look.clone()), &code).unwrap();
        shaders::validate(&program.wgsl).unwrap();

        let rejected = |def: PixelShaderDef| {
            let mut live = look.clone();
            live.pixel_shader = def.to_bytes();
            assert_eq!(world_constants_read(&live, &code),
                Err("vertex program reads c[20], which the native pass does not set".into()));
        };
        let mut general = def.clone();
        general.combiner_count = 1;
        general.rgb_inputs[0] = 0xa; // t2
        rejected(general.clone());
        general.rgb_inputs[0] = 0;
        general.alpha_inputs[0] = 0x1a; // t2.a
        rejected(general);
        let mut final_read = def.clone();
        final_read.final_inputs_abcd = 0xa; // D takes t2
        rejected(final_read);
        let mut dependent = def.clone();
        dependent.texture_modes |= 0x0f << 15; // stage 3 samples using the selected stage's AR
        dependent.input_texture = 2 << 20;
        rejected(dependent);
        let mut clip = def;
        clip.texture_modes = 5 << 10; // clip plane can discard without a combiner read
        rejected(clip);
    }

    /// The rigid classification's shape: `r10 = v0 · c[170] + c[171]`,
    /// `dph r0.xyz, r10, c[50..52]` (the placement's rows), then
    /// `dph oPos, r0, c[0..3]`, `mov oT0, v1`; `rows: false` places with
    /// `c[53..55]` instead.
    fn rigid_program(rows: bool) -> Vec<u8> {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let model = if rows {
            MODEL_ROWS as u8
        } else {
            MODEL_ROWS as u8 + 3
        };
        // One constant per instruction: the scale, then the offset.
        let mut code = vec![
            Inst::mac(MacOp::Mul, Some(O::v(0)), Some(O::c(170)), None).to_temp(10, 0xf),
            Inst::mac(MacOp::Add, Some(O::r(10)), None, Some(O::c(171))).to_temp(10, 0xf),
        ];
        for k in 0..3u8 {
            code.push(
                Inst::mac(MacOp::Dph, Some(O::r(10)), Some(O::c(model + k)), None)
                    .to_temp(0, 8 >> k),
            );
        }
        for k in 0..4u8 {
            code.push(
                Inst::mac(MacOp::Dph, Some(O::r(0)), Some(O::c(k)), None).to_out(
                    false,
                    OutReg::Pos,
                    8 >> k,
                ),
            );
        }
        code.push(Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(
            false,
            OutReg::T(0),
            0xf,
        ));
        program(&code)
    }

    /// The native module is the D3D path's for the same draw, text for
    /// text: `guest_shader` decodes the words as `Normal`, with
    /// the layout's fetch (the world's frame and lighting vector bound as
    /// `NORMPACKED3` words, as 03a's draws bind them), and links the
    /// pixel shader from the same definition and options. So the position
    /// math (and any fused multiply-add the compiler makes of it) is the
    /// same code on both paths.
    #[test]
    fn a_world_program_s_module_is_the_d3d_path_s() {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg, ProgramKind};
        let mut code = vec![
            Inst::mac(MacOp::Mul, Some(O::v(0)), Some(O::c(170)), None).to_temp(10, 0xf),
            Inst::mac(MacOp::Add, Some(O::r(10)), None, Some(O::c(171))).to_temp(10, 0xf),
        ];
        for k in 0..3u8 {
            code.push(
                Inst::mac(
                    MacOp::Dph,
                    Some(O::r(10)),
                    Some(O::c(MODEL_ROWS as u8 + k)),
                    None,
                )
                .to_temp(0, 8 >> k),
            );
        }
        for k in 0..4u8 {
            code.push(
                Inst::mac(MacOp::Dph, Some(O::r(0)), Some(O::c(k)), None).to_out(
                    false,
                    OutReg::Pos,
                    8 >> k,
                ),
            );
        }
        code.push(Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(
            false,
            OutReg::T(0),
            0xf,
        ));
        code.push(Inst::mac(MacOp::Mov, Some(O::v(2)), None, None).to_out(
            false,
            OutReg::T(1),
            0xf,
        ));
        code.push(Inst::mac(MacOp::Mov, Some(O::v(5)), None, None).to_out(
            false,
            OutReg::T(2),
            0xf,
        ));
        let microcode = program(&code);
        let pass = world_pass(final_look(false));
        let p = compile_pass(&pass.look, &microcode, pass.state.alpha_test).expect("compiles");
        let words: Vec<u32> = microcode[4..]
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        let d3d_with = |fetch: [InputFetch; 16], def: &PixelShaderDef| {
            let program = vsh::Program::from_words(ProgramKind::Normal, &words).unwrap();
            let options = VertexOptions {
                provided_inputs: INPUT_MASK,
                flat_shading: false,
                input_fetch: fetch,
                stereo_rows: 0,
                world_normal: false,
            };
            let vs = vsh::translate(&program, &options).unwrap();
            shaders::link(&vs, &psh::translate(def, &p.pixel_options)).unwrap()
        };
        let d3d = |fetch: [InputFetch; 16]| d3d_with(fetch, &p.def);
        assert_eq!(p.wgsl, d3d(WORLD_FETCH));
        assert!(
            p.wgsl.contains("xvs_normpacked3"),
            "v2 and v5 decoded in the shader"
        );
        assert_ne!(
            p.wgsl,
            d3d([InputFetch::Float; 16]),
            "floats were another module"
        );
        // The D3D path's definition carries the device's final-combiner
        // latch (`explicit_final`); with the final combiner's inputs set,
        // as a world pass's are, it translates to the same module.
        assert!(p.def.final_inputs_abcd != 0 || p.def.final_inputs_efg != 0);
        let latched = PixelShaderDef {
            explicit_final: true,
            ..p.def.clone()
        };
        assert_eq!(p.wgsl, d3d_with(WORLD_FETCH, &latched));
        shaders::validate(&p.wgsl).expect("valid WGSL");
    }

    #[test]
    fn a_rigid_program_draws_a_placement_with_its_rows() {
        let pass = world_pass(final_look(false));
        let r = compile_rigid(&pass, &rigid_program(true)).expect("compiles");
        shaders::validate(&r.wgsl).expect("valid WGSL");
        assert_eq!(r.inputs, 0b11, "v0, v1");
        assert_eq!(
            r.vertex.constants[POSITION_DECOMPRESSION], [1.0; 4],
            "the BSP's decompression is the identity"
        );
        assert_eq!(r.vertex.constants[POSITION_DECOMPRESSION + 1], [0.0; 4]);
        assert_eq!(
            r.vertex.constants[19],
            [2.0, 3.0, 0.0, 0.0],
            "the instance's constants"
        );
        let code = rigid_program(true);
        let count = vsh::Program::parse(&code).unwrap().instructions.len();
        assert_eq!(
            r.words.len(),
            4 * count,
            "four words an instruction, no header"
        );
        assert_eq!(
            r.words[0],
            u32::from_le_bytes([code[4], code[5], code[6], code[7]])
        );
        assert_eq!(
            compile_rigid(&pass, &rigid_program(false)).unwrap_err(),
            "the rigid vertex program does not read the model rows c[50..52]"
        );
        assert_eq!(
            compile_rigid(&pass, &plain_program()).unwrap_err(),
            "the rigid vertex program does not read the model rows c[50..52]",
            "the world classification places nothing"
        );
        // Per placement and frame: the view's constants, then its rows,
        // bit for bit (a NaN payload and a negative zero too).
        let rows = [
            [1.0, -0.0, f32::from_bits(0x7fc0_0001), 10.0],
            [0.0, 1.0, 0.0, f32::INFINITY],
            [0.0, 0.0, 1.0, -3.5],
        ];
        let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
        constants[3] = [5.0, 6.0, 7.0, 8.0];
        let view = ViewInputs {
            constants,
            guest_size: (640, 480),
            size: (640, 480),
            z_scale: 16_777_215.0,
            eye_view: false,
            w_clip: None,
        };
        let u = rigid_vertex(&r.vertex, &view, &rows);
        assert_eq!(u.constants[3], [5.0, 6.0, 7.0, 8.0]);
        assert_eq!(u.z_max, 16_777_215.0);
        let bits = |rows: &[[f32; 4]]| rows.iter().map(|r| r.map(f32::to_bits)).collect::<Vec<_>>();
        assert_eq!(
            bits(&u.constants[MODEL_ROWS..MODEL_ROWS + 3]),
            bits(&rows[..])
        );
        // The slot buffer: one placement's uniforms per stride.
        let other = [[2.0; 4]; 3];
        let stride = 0x1000;
        let bytes = rigid_slot_bytes(&r.vertex, &view, &[(4, rows), (9, other)], stride);
        assert_eq!(bytes.len(), stride + VertexUniforms::SIZE);
        assert_eq!(&bytes[..VertexUniforms::SIZE], &u.to_bytes()[..]);
        assert_eq!(
            &bytes[stride..],
            &rigid_vertex(&r.vertex, &view, &other).to_bytes()[..]
        );
    }

    #[test]
    fn a_rigid_program_fits_only_placements_with_their_rows_and_streams() {
        use crate::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};
        let section = |material, uvs: bool| SectionInput {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            uvs: if uvs { vec![[0.0; 2]; 3] } else { Vec::new() },
            normals: vec![[0.0, 0.0, 1.0]; 3],
            parts: vec![PartInput {
                material,
                transparent: false,
                triangles: vec![[0, 1, 2]],
            }],
            ..Default::default()
        };
        let rows = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let mut b = WorldBuilder::new();
        b.add_section(
            Owner::Cluster(0),
            &section(1, false),
            &Placement::IDENTITY,
            None,
        );
        b.add_section(
            Owner::Instance(5),
            &section(1, true),
            &Placement::IDENTITY,
            None,
        );
        b.add_section(
            Owner::Instance(2),
            &section(1, true),
            &Placement::IDENTITY,
            None,
        );
        b.add_section(
            Owner::Instance(6),
            &section(2, false),
            &Placement::IDENTITY,
            None,
        );
        b.add_section(
            Owner::Instance(7),
            &section(3, true),
            &Placement::IDENTITY,
            None,
        );
        b.place_rows(5, rows);
        b.place_rows(2, [[3.0; 4]; 3]);
        b.place_rows(6, rows);
        let world = b.finish();
        let r = compile_rigid(&world_pass(final_look(false)), &rigid_program(true)).unwrap();
        assert_eq!(
            rigid_fit(&world, 1, &r),
            Ok(()),
            "a cluster without the stream is not the rigid program's"
        );
        assert_eq!(
            rigid_fit(&world, 2, &r),
            Err("a placement's part has no v1".to_string())
        );
        assert_eq!(
            rigid_fit(&world, 3, &r),
            Err("a placement's rows did not read".to_string())
        );
        let slots = rigid_slots(&world, 1).unwrap();
        assert_eq!(
            slots.iter().map(|s| s.0).collect::<Vec<_>>(),
            vec![2, 5],
            "by placement, the cluster has none"
        );
        assert_eq!(slots[0].1, [[3.0; 4]; 3]);
        assert_eq!(rigid_slots(&world, 3), None);
        assert_eq!(rigid_slots(&world, 9), Some(Vec::new()));
    }

    #[test]
    fn a_material_fits_the_world_only_when_every_part_can_be_drawn() {
        use crate::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};
        let page = LightmapKey {
            page: 1,
            palette: Some(0),
        };
        let section = |material, lit: bool, lighting: bool| SectionInput {
            source: None,
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            uvs: vec![[0.0; 2]; 3],
            lightmap_uvs: if lit { vec![[0.5; 2]; 3] } else { Vec::new() },
            normals: vec![[0.0, 0.0, 1.0]; 3],
            binormals: vec![[1.0, 0.0, 0.0]; 3],
            tangents: vec![[0.0, 1.0, 0.0]; 3],
            baked_colors: Vec::new(),
            bucket_colors: false,
            lighting: if lighting {
                vec![[0.0, 0.0, 1.0]; 3]
            } else {
                Vec::new()
            },
            parts: vec![PartInput {
                material,
                transparent: false,
                triangles: vec![[0, 1, 2]],
            }],
        };
        let mut b = WorldBuilder::new();
        b.add_section(
            Owner::Cluster(0),
            &section(1, true, true),
            &Placement::IDENTITY,
            Some(page),
        );
        b.add_section(
            Owner::Cluster(1),
            &section(2, true, true),
            &Placement::IDENTITY,
            Some(page),
        );
        b.add_section(
            Owner::Cluster(2),
            &section(2, true, false),
            &Placement::IDENTITY,
            Some(page),
        );
        b.add_section(
            Owner::Cluster(3),
            &section(3, false, true),
            &Placement::IDENTITY,
            Some(page),
        );
        // A colour page (render info palette -1, the converted Halo 1
        // pages) is a page like any other.
        let colour = LightmapKey { page: 2, palette: None };
        b.add_section(Owner::Cluster(4), &section(4, true, true), &Placement::IDENTITY, Some(colour));
        let world = b.finish();
        // The per-pixel lightmap program: every register, the lightmap at
        // stage 3.
        let mut p = compile(&plain_look(), &plain_program()).unwrap();
        p.inputs = INPUT_MASK;
        p.stages[3] = Stage::Lightmap;
        p.dims[3] = Some(TextureDim::D2);
        let all = |_: LightmapKey| Ok(());
        let missing = |key| {
            assert_eq!(key, page);
            Err("a part's lightmap page does not decode".to_string())
        };
        assert_eq!(world_fit(&world, 1, &p, &all), Ok(()));
        assert_eq!(world_fit(&world, 4, &p, &|k| if k == colour { Ok(()) } else { Err(format!("{k:?}")) }), Ok(()));
        assert!(part_fit(&world.draws[1], p.inputs, &p, &all).is_ok());
        assert!(part_fit(&world.draws[2], p.inputs, &p, &all).is_err());
        assert!(part_fit(&world.draws[2], p.inputs & !(1 << 5), &p, &all).is_ok());
        assert_eq!(
            world_fit(&world, 2, &p, &all),
            Err("a part has no lighting vectors (v5)".to_string())
        );
        assert_eq!(
            world_fit(&world, 3, &p, &all),
            Err("a part has no lightmap coordinates (v6)".to_string())
        );
        assert_eq!(
            world_fit(&world, 1, &p, &missing),
            Err("a part's lightmap page does not decode".to_string())
        );
        // A program that reads neither: the unlit part fits.
        p.inputs = 0b11;
        p.stages[3] = Stage::Empty;
        p.dims[3] = None;
        assert_eq!(world_fit(&world, 3, &p, &missing), Ok(()));
    }
}
