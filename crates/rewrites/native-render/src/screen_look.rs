//! Stage 5: a screen effect's layer-15 template pass (`0x00016610` from
//! `0x0002d140`; docs/rewrites/native-render/post/native-post-hud.md, "Stage 5", "The screen
//! effects") as the native renderer would draw it.
//!
//! `0x0002d140` draws each of its egor's passes through the shader's
//! layer-15 template, then pushes the strips by hand: per vertex the four
//! texture coordinates as attributes 1..4 (`0x00101a10 + 16 s`) and the
//! position as attribute 0 (`0x00101a00`), so the vertex program reads
//! `v0`..`v4` ([`STRIP_INPUTS`]).
//!
//! `0x00016610(shader, layer, pass, implementation, target, flag)`
//! (Code): the layer's passes are the template's word at its layer index
//! (low 9 bits the first, high 7 the count); `pass` -1 draws them all,
//! else only that one (`engine::screen_effect::Pass::implementation`, the
//! layer's pass), each with implementation `implementation`
//! (`Pass::selector`; `0x132` bytes each in the `spas`, its vertex shader
//! at `+0x100`, a pass whose shader is -1 not drawn). After
//! `0x0001bbf0` sets the pass up, `0x0001c590` loads that vertex shader
//! with classification 0 (`push 0`; `0x0001c2e0`: `0x1c` bytes per
//! classification in the `vrtx`), so a screen pass always runs its vertex
//! shader's first program ([`SCREEN_CLASSIFICATION`]).
//!
//! [`screen_look`] takes the egor's shader resolved
//! (`tags::material::ShaderLibrary::material`) and returns what the native
//! pass draws, or why the effect keeps its D3D draws; [`compile_screen`]
//! translates it through `program::translate_pass`.

use map::TagId;
use tags::material::{
    EngineInputs, EngineVertexConstant, INSTANCE_INTS, INSTANCE_SCALARS, InputReads, Material,
    Origin, Register, TextureSource, VectorBinding, VectorTarget, engine_scalar,
    pack_engine_colour,
};
use tags::shader::{PSDEF_SIZE, StageStates};

use shaders::psh::{PixelUniforms, TextureDim};
use shaders::vsh::VertexUniforms;

use crate::engine_states::{EngineStateRefusal, apply_static};
use crate::pass_state::{PassState, StateRefusal, pass_state};
use crate::program::{PassParts, translate_pass};

/// The template layer `0x0002d140` draws.
pub const TEMPLATE_LAYER: usize = 15;

/// The vertex registers the hand-pushed strips supply: `v0` the position,
/// `v1`..`v4` the four texture coordinates.
pub const STRIP_INPUTS: u16 = 0x1f;

/// The vertex shader classification a screen pass runs (`0x00016610`
/// loads its pass's vertex shader through `0x0001c590` with 0).
pub const SCREEN_CLASSIFICATION: u32 = 0;

/// The vertex registers past the strips' that a screen program may read
/// (`screen_xform_4` moves `v5`, `v6` into the colours and `v7.w` into
/// fog): the strips do not push them, so they hold whatever an earlier
/// draw left. The native pass gives them [`VertexUniforms`]' defaults and
/// is only made for a pixel side that reads no colour or fog
/// ([`reads_vertex_colours`]), where they cannot show.
pub const LEFT_INPUTS: u16 = 0xe0;

/// The engine scalar inputs a screen effect's call supplies: 41 and 42
/// its first two values. `0x0002d140` copies the call's four values to
/// `0x004c19b0`; the scalar evaluator `0x000336f0` (its jump table at
/// `0x000338d4`, by input) returns `[0x004c19b0]` for 41 and
/// `[0x004c19b4]` for 42 (Code). Blur's `copy_texaccum_to_fb` reads 41
/// into its `c0.a`, the mix of its two stages.
pub const SCREEN_SCALARS: u64 = 1 << 41 | 1 << 42;

/// The input [`SCREEN_SCALARS`]' first value lands in (the second is
/// one above).
pub const FIRST_VALUE_SCALAR: usize = 41;

/// The constants a pass takes from its call ([`ScreenConstants::apply`]):
/// those reading [`SCREEN_SCALARS`] and the vertex constants sized by an
/// engine texture's stage. The rest the load resolved for good (the
/// instance's own inputs; the pixel side's sizes, which `0x00019ca0`
/// takes as 1 by 1; a bitmap stage's size).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreenConstants {
    /// Combiner constants from the values (`tags::material::VectorTarget::Pixel`).
    pub pixel: Vec<VectorBinding>,
    /// Vertex constants from the values or an engine stage's size, in
    /// `0x00019be0`'s order, each with the components no later binding of
    /// its register overwrites.
    pub vertex: Vec<(EngineVertexConstant, u8)>,
}

impl ScreenConstants {
    /// `vertex` and `pixel` (the compiled pass's) with the call's values
    /// (f32 bits) put in, `sizes[n]` the guest size of the engine texture
    /// at stage `n` (a size mode's stage `k` reads stage `k - 1`'s, stage 0
    /// 1 by 1): a combiner constant packed as `0x00019ca0` packs it (the
    /// scalar through its transform, `engine_scalar`, then
    /// `pack_engine_colour`) into its lanes, a vertex constant as
    /// `0x00019be0` writes it.
    pub fn apply(
        &self,
        vertex: &mut VertexUniforms,
        pixel: &mut PixelUniforms,
        values: [u32; 4],
        sizes: [(u32, u32); 4],
    ) {
        let mut inputs = EngineInputs::default();
        inputs.scalars[FIRST_VALUE_SCALAR] = f32::from_bits(values[0]);
        inputs.scalars[FIRST_VALUE_SCALAR + 1] = f32::from_bits(values[1]);
        for &(c, keep) in &self.vertex {
            let row = match c.bank {
                1 => vertex.constants.get_mut(18 + usize::from(c.reg)),
                _ => vertex.defaults.get_mut(usize::from(c.reg)),
            };
            let Some(row) = row else { continue };
            let size = match usize::from(c.stage) {
                0 => (1.0, 1.0),
                k => sizes
                    .get(k - 1)
                    .map_or((0.0, 0.0), |s| (s.0 as f32, s.1 as f32)),
            };
            let mut v = *row;
            if c.eval(&mut v, size, &inputs).is_err() {
                continue;
            }
            for (n, x) in row.iter_mut().enumerate() {
                if keep & 1 << n != 0 {
                    *x = v[n];
                }
            }
        }
        for b in &self.pixel {
            let VectorTarget::Pixel {
                c1,
                slot,
                mask,
                half,
                transform,
            } = b.target
            else {
                continue;
            };
            let Some(&x) = inputs.scalars.get(usize::from(b.source)) else {
                continue;
            };
            let x = engine_scalar(x, usize::from(transform));
            let bank = if c1 { &mut pixel.c1 } else { &mut pixel.c0 };
            if let Some(c) = bank.get_mut(usize::from(slot)) {
                *c = shaders::psh::argb(
                    (crate::light_look::repack(*c) & !mask)
                        | (pack_engine_colour([x; 4], half) & mask),
                );
            }
        }
    }
}

/// Of `externals` (an implementation's engine vertex constants in order,
/// `tags::material::engine_vertex_constants`), the ones a call puts in
/// ([`ScreenConstants::vertex`]) for stages `textures`.
fn call_vertex_constants(
    externals: &[EngineVertexConstant],
    textures: &[ScreenStage; 4],
) -> Vec<(EngineVertexConstant, u8)> {
    let per_call = |c: &EngineVertexConstant| match c.mode {
        0..=3 => SCREEN_SCALARS & 1u64 << (c.source & 63) != 0,
        _ if c.reads_size() => {
            c.stage != 0
                && matches!(
                    textures.get(usize::from(c.stage) - 1),
                    Some(ScreenStage::Engine(_))
                )
        }
        _ => false,
    };
    let mut out = Vec::new();
    for (i, c) in externals.iter().enumerate() {
        if !per_call(c) {
            continue;
        }
        let over = externals[i + 1..]
            .iter()
            .filter(|l| (l.bank, l.reg) == (c.bank, c.reg))
            .fold(0, |a, l| a | l.components());
        let keep = c.components() & !over;
        if keep != 0 {
            out.push((*c, keep));
        }
    }
    out
}

/// What a template pass's stage binds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenStage {
    Empty,
    /// A bitmap of the shader's.
    Bitmap {
        bitmap: TagId,
        image: u32,
    },
    /// An engine texture (a render target: the view's colour, a glow
    /// target), supplied by the draw.
    Engine(u8),
}

/// What engine texture `id` binds (`0x00019530`, a jump table at
/// `0x00019b68` indexed by id - 1; Code). Render targets go through
/// `0x00014f60`; the bitmaps are the globals' rasterizer data
/// (`[0x00485a80]`) at the offset given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineTexture {
    /// A bitmap reference in the rasterizer data, at this offset (1:
    /// `+0xc`, the normalization cube; 9: `+4`, the attenuation volume;
    /// 14 and 15: `+0x14`, image 0 and image 1).
    Rasterizer(u32),
    /// Render target `n` (2 and 3: 1; 6: 3; 8: 10; 13: 9; 17: `0x13`; 19:
    /// `0x15`; 20: `0x16`; 21: 13; 22: `0x11`; 23: `0x17`).
    Target(u32),
    /// The view's bound target (`[0x004858b8]`, 5).
    View,
    /// The target the word `[0x00485a18 + 4 id]` names (24 and 25): with
    /// `0x19`..`0x1b` sized through `0x0001dd60`, the screen effects'
    /// targets.
    Slot(u32),
    /// The stage is cleared (4).
    Cleared,
    /// The light's texture (10, 12): never a screen effect's.
    Light,
    /// Chosen at run time from other state (16: a global bitmap
    /// `[0x004e6978]`; 18: `0x00025960`'s target or the rasterizer's
    /// `+0x64`; 26: a bitmap parameter of the drawn shader, which
    /// `tags::material` resolves to its bitmap (`PROPERTY_BITMAP_TEXTURE`);
    /// 27: target `0x10` or another by `[0x00485a76]`).
    Dynamic,
    /// Past the table (0, above 27) or a null entry (7, 11, logged once by
    /// [`engine_texture`]).
    Invalid,
}

/// [`EngineTexture`] for `id`. Entries 7 and 11 of the table at
/// `0x00019b68` are zero (checked: the jump at `0x0001954c` would leave the
/// function for address 0), so no retail shader names them: they are
/// [`EngineTexture::Invalid`], logged once.
pub fn engine_texture(id: u8) -> EngineTexture {
    use EngineTexture::*;
    match id {
        7 | 11 => {
            logging::error_once!(target: "native_render", "engine texture {id} is a null entry of the jump table at 0x00019b68; it binds nothing");
            Invalid
        }
        1 => Rasterizer(0xc),
        9 => Rasterizer(4),
        14 | 15 => Rasterizer(0x14),
        2 | 3 => Target(1),
        6 => Target(3),
        8 => Target(10),
        13 => Target(9),
        17 => Target(0x13),
        19 => Target(0x15),
        20 => Target(0x16),
        21 => Target(0xd),
        22 => Target(0x11),
        23 => Target(0x17),
        5 => View,
        24 | 25 => Slot(0x0048_5a18 + 4 * u32::from(id)),
        4 => Cleared,
        10 | 12 => Light,
        16 | 18 | 26 | 27 => Dynamic,
        _ => Invalid,
    }
}

/// The words the engine-texture switch (`0x00019530`) reads to choose
/// what ids 10, 12, 18 and 27 bind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineWords {
    /// `[0x004858c8]` (its low word) non-zero: a light's pass is drawing
    /// (10, 12).
    pub light_context: bool,
    /// The fog byte `[0x00485a76]` (27).
    pub fog: bool,
    /// The byte `[0x00485607]` (18).
    pub flag_485607: bool,
    /// What `0x00025960` returns for 18: target `0x14` when it is live,
    /// else `0x12` when it is, else none.
    pub target_18: Option<u32>,
}

impl EngineWords {
    /// A pass outside a light's: no light context, the fog byte and the
    /// byte at `0x00485607` clear, neither target live. The state a
    /// layer's load assumes ([`bound`] with it names the fallbacks).
    pub const LAYER: Self = Self { light_context: false, fog: false, flag_485607: false, target_18: None };
}

/// What engine texture `id` binds for a draw, given the words the switch
/// reads: [`engine_texture`] with the dynamic ids chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    /// Image `image` of the rasterizer data's bitmap at `offset`
    /// (`tags::material::RASTERIZER_*`).
    Bitmap { offset: u32, image: u32 },
    /// Render target `n`, as the frame graph's.
    Target(u32),
    /// The target the guest word at this address names (24, 25).
    Slot(u32),
    /// The view's bound colour (5), as a copy.
    View,
    /// Nothing (4).
    Cleared,
    /// The drawing light's texture (10, 12), the lights stage's.
    Light,
    /// The widget's global bitmap `[0x004e6978]`, image `[0x004e697c]`
    /// (16), the HUD's.
    Global,
    /// The drawn shader's bitmap parameter (26), which `tags::material`
    /// resolves to a bitmap before the draw.
    ShaderBitmap,
}

/// [`Bound`] for `id` under `words`: the switch's cases (`0x00019553`
/// for 10, `0x00019716` for 12, `0x000198bf` for 18, `0x00019ad5` for
/// 27; the rest by [`engine_texture`]). An id past the table, or a null
/// entry, is logged once and binds nothing ([`Bound::Cleared`]).
pub fn bound(id: u8, words: &EngineWords) -> Bound {
    use EngineTexture as E;
    let default = Bound::Bitmap { offset: tags::material::RASTERIZER_DEFAULT, image: 0 };
    match engine_texture(id) {
        E::Rasterizer(offset) => Bound::Bitmap { offset, image: u32::from(id == 15) },
        E::Target(t) => Bound::Target(t),
        E::View => Bound::View,
        E::Slot(address) => Bound::Slot(address),
        E::Cleared => Bound::Cleared,
        E::Light if words.light_context => Bound::Light,
        // `0x000196d3` leaves ECX at the 1 `0x00019538` loaded: image 1.
        E::Light if id == 10 => Bound::Bitmap { offset: tags::material::RASTERIZER_DEFAULT, image: 1 },
        E::Light => Bound::Bitmap { offset: tags::material::RASTERIZER_ATTENUATION, image: 0 },
        E::Dynamic => match id {
            16 => Bound::Global,
            26 => Bound::ShaderBitmap,
            18 => match words.target_18.filter(|_| !words.flag_485607) {
                Some(t) => Bound::Target(t),
                None => default,
            },
            _ if words.fog => Bound::Target(0x10),
            _ => default,
        },
        E::Invalid => {
            logging::error_once!(target: "native_render", "engine texture {id} is past the jump table at 0x00019b68; it binds nothing");
            Bound::Cleared
        }
    }
}

/// One implementation of an effect's template pass.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenLook {
    /// The `spas` tag.
    pub pass: TagId,
    /// Its index among the layer's passes (`0x00016610`'s third argument).
    pub layer_pass: usize,
    pub implementation: usize,
    /// The `vrtx` tag.
    pub vertex_shader: TagId,
    pub textures: [ScreenStage; 4],
    pub stage_states: Vec<StageStates>,
    pub pixel_shader: [u8; PSDEF_SIZE],
    pub vertex_constants: Vec<Register>,
    pub vertex_defaults: Vec<Register>,
    /// What the call puts in.
    pub constants: ScreenConstants,
    pub state: PassState,
}

impl ScreenLook {
    /// The engine textures the draw must supply, in stage order.
    pub fn engine_textures(&self) -> Vec<u8> {
        self.textures
            .iter()
            .filter_map(|t| match t {
                ScreenStage::Engine(id) => Some(*id),
                _ => None,
            })
            .collect()
    }
}

/// Why an effect's template pass stays on the D3D path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenRefusal {
    /// The template has no layer-15 pass at the first level of detail.
    NoLayer,
    /// The layer has no pass of this index.
    NoPass(usize),
    /// The chosen implementation is not in the pass.
    NoImplementation(usize),
    NoVertexShader,
    /// Something in the pass is animated.
    Animated,
    /// It reads engine inputs nobody supplies here (beyond the shader
    /// instance's own).
    Reads(InputReads),
    UnsetSlot(u8),
    DefaultTexture,
    Lightmap,
    /// Its render states do not fit the native pass.
    State(StateRefusal),
    /// Its engine-driven render or stage states do not fit
    /// ([`crate::engine_states::apply_static`]).
    EngineStates(EngineStateRefusal),
    /// A vertex register resolved from the engine that none of the
    /// engine vertex constants given names (not this implementation's).
    EngineVertexConstants,
    /// It tests or writes depth (the native pass is colour-only).
    Depth,
    /// A stage binds an engine texture the draw cannot supply
    /// ([`engine_texture`]: the light's, one chosen at run time, or an
    /// invalid id).
    EngineTexture(u8),
}

/// Implementation `implementation` of the layer-15 pass `layer_pass` of
/// `material` (first level of detail), `material` the egor's shader
/// resolved without engine inputs and `externals` the implementation's
/// engine vertex constants (`tags::material::engine_vertex_constants` of
/// its `spas`).
pub fn screen_look(
    material: &Material,
    layer_pass: usize,
    implementation: usize,
    externals: &[EngineVertexConstant],
) -> Result<ScreenLook, ScreenRefusal> {
    template_look(material, TEMPLATE_LAYER, layer_pass, implementation, externals)
}

/// [`screen_look`] over template layer `layer` (first level of detail):
/// any full-target pass `0x00016610` draws with hand-pushed strips, such
/// as a light's gel into target 13 (layer 1, `crate::gels`).
pub fn template_look(
    material: &Material,
    layer: usize,
    layer_pass: usize,
    implementation: usize,
    externals: &[EngineVertexConstant],
) -> Result<ScreenLook, ScreenRefusal> {
    let l = material
        .layers
        .iter()
        .find(|l| l.lod == 0 && l.layer == layer)
        .filter(|l| !l.passes.is_empty())
        .ok_or(ScreenRefusal::NoLayer)?;
    let pass = l
        .passes
        .iter()
        .find(|p| p.index == layer_pass)
        .ok_or(ScreenRefusal::NoPass(layer_pass))?;
    let imp = pass
        .implementations
        .iter()
        .find(|i| i.index == implementation)
        .ok_or(ScreenRefusal::NoImplementation(implementation))?;
    let vertex_shader = imp.vertex_shader.ok_or(ScreenRefusal::NoVertexShader)?;
    if !imp.animated.is_empty() {
        return Err(ScreenRefusal::Animated);
    }
    let r = imp.input_reads;
    let unsupplied = InputReads {
        scalars: r.scalars & !(INSTANCE_SCALARS | SCREEN_SCALARS),
        vectors: r.vectors,
        ints: r.ints & !INSTANCE_INTS,
    };
    if unsupplied != InputReads::default() {
        return Err(ScreenRefusal::Reads(unsupplied));
    }
    // Engine-driven states over the pass's own, from the instance's
    // inputs in `material`'s.
    let applied = apply_static(imp, &material.inputs).map_err(ScreenRefusal::EngineStates)?;
    // Every register the resolver took from the engine is one of these.
    let index = |c: &EngineVertexConstant| if c.bank == 1 { 18 + c.reg } else { c.reg };
    let named = |bank: u8, i: u8| externals.iter().any(|c| c.bank == bank && index(c) == i);
    let engine = |regs: &[Register], bank: u8| {
        regs.iter()
            .filter(|r| r.origin == Origin::Engine)
            .all(|r| named(bank, r.index))
    };
    if !engine(&imp.vertex_constants, 1) || !engine(&imp.vertex_defaults, 0) {
        return Err(ScreenRefusal::EngineVertexConstants);
    }
    let mut textures = [ScreenStage::Empty; 4];
    for (stage, t) in textures.iter_mut().zip(&imp.textures) {
        *stage = match t.map(|t| t.source) {
            None | Some(TextureSource::None) => ScreenStage::Empty,
            Some(TextureSource::Bitmap { bitmap, image, .. }) => {
                ScreenStage::Bitmap { bitmap, image }
            }
            Some(TextureSource::Engine(id)) => match engine_texture(id) {
                EngineTexture::Light | EngineTexture::Dynamic | EngineTexture::Invalid => {
                    return Err(ScreenRefusal::EngineTexture(id));
                }
                _ => ScreenStage::Engine(id),
            },
            Some(TextureSource::UnsetSlot(s)) => return Err(ScreenRefusal::UnsetSlot(s)),
            Some(TextureSource::Default) => return Err(ScreenRefusal::DefaultTexture),
            Some(TextureSource::Lightmap) => return Err(ScreenRefusal::Lightmap),
        };
    }
    let mut state = pass_state(&applied.render_states)
        .map_err(ScreenRefusal::State)?
        .device_stencil_only("screen passes");
    if state.depth_write || state.depth_compare != wgpu::CompareFunction::Always {
        return Err(ScreenRefusal::Depth);
    }
    // The depth neither tested nor written: a polygon offset moves
    // nothing the pass draws.
    state.depth_offset = None;
    // A pass that leaves `CULLMODE` to the device draws with the layer's
    // (`0x0001bbf0` runs the layer setup on the first draw after a layer
    // draw: cull CW, front face CW; `fog_gpu::layer_cull`). `pass_state`
    // starts from the D3D default (cull CCW), which culls the hand-pushed
    // strips (top left, bottom left, top right: counter-clockwise on
    // screen), so desaturate's full-screen strip drew nothing.
    if !crate::look::sets_state(&applied.render_states, gfx::state::RenderStateType::CullMode) {
        (state.primitive.cull_mode, state.primitive.front_face) = crate::fog_gpu::layer_cull_primitive();
    }
    // A combiner constant reads a value through its binding; the pixel
    // side's sizes are 1 by 1 and the instance's scalar its own, resolved.
    let pixel = imp
        .scalar_bindings
        .iter()
        .filter(|b| {
            matches!(b.target, VectorTarget::Pixel { .. })
                && SCREEN_SCALARS & 1u64 << (b.source & 63) != 0
        })
        .copied()
        .collect();
    let constants = ScreenConstants {
        pixel,
        vertex: call_vertex_constants(externals, &textures),
    };
    Ok(ScreenLook {
        pass: pass.pass,
        layer_pass,
        implementation,
        vertex_shader,
        textures,
        stage_states: applied.stage_states,
        pixel_shader: imp.pixel_shader,
        vertex_constants: imp.vertex_constants.clone(),
        vertex_defaults: imp.vertex_defaults.clone(),
        constants,
        state,
    })
}

/// A template pass translated ([`compile_screen`]).
#[derive(Clone, Debug)]
pub struct ScreenProgram {
    /// The linked module (`vs_main`, `fs_main`).
    pub wgsl: String,
    pub stages: [ScreenStage; 4],
    pub samplers: [Option<StageStates>; 4],
    pub dims: [Option<TextureDim>; 4],
    pub signed: [[bool; 4]; 4],
    pub vertex: VertexUniforms,
    pub pixel: PixelUniforms,
    pub combiner_inputs: CombinerInputs,
    /// Translation inputs for alpha-test and stipple pipeline variants.
    pub raster_shader: Option<std::sync::Arc<ScreenRasterShader>>,
    /// `v<n>` the program reads (within [`STRIP_INPUTS`]).
    pub inputs: u16,
    /// What the call puts in ([`ScreenConstants::apply`]).
    pub constants: ScreenConstants,
    pub state: PassState,
}

#[derive(Clone, Debug)]
pub struct ScreenRasterShader {
    vertex: shaders::vsh::wgsl::VertexShader,
    def: shaders::PixelShaderDef,
    options: shaders::psh::PixelOptions,
}

impl ScreenRasterShader {
    pub(crate) fn translate(
        &self,
        alpha_test: Option<shaders::psh::AlphaFunc>,
        stipple: bool,
    ) -> Result<String, String> {
        let options = shaders::psh::PixelOptions { alpha_test, stipple, ..self.options };
        let pixel = shaders::psh::translate(&self.def, &options);
        shaders::link(&self.vertex, &pixel).map_err(|error| error.to_string())
    }
}

/// Every bound stage is 2D: the shader's bitmaps and the render targets.
pub fn stage_dim(stage: ScreenStage) -> Option<TextureDim> {
    match stage {
        ScreenStage::Empty => None,
        ScreenStage::Bitmap { .. } | ScreenStage::Engine(_) => Some(TextureDim::D2),
    }
}

/// Inputs that can make inherited fog or vertex-colour raster state observable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CombinerInputs {
    pub colours: bool,
    pub fog: bool,
}

impl CombinerInputs {
    pub fn read(def: &shaders::PixelShaderDef) -> Self {
        use shaders::psh::Reg;
        let c = def.decode();
        let Some(f) = c.final_combiner else {
            // D3D synthesizes the final combiner from live fog and specular state.
            return Self { colours: true, fog: true };
        };
        let mut result = Self::default();
        for input in c.stages
            .iter()
            .flat_map(|s| s.rgb.inputs.iter().chain(&s.alpha.inputs))
            .chain(&[f.a, f.b, f.c, f.d, f.e, f.f, f.g])
        {
            result.colours |= matches!(input.reg, Reg::V0 | Reg::V1 | Reg::V1R0Sum);
            result.fog |= input.reg == Reg::Fog;
        }
        result
    }
}

/// Whether omitted vertex attributes can affect the pixel shader.
pub fn reads_vertex_colours(pixel_shader: &[u8; PSDEF_SIZE]) -> Result<bool, String> {
    let def = shaders::PixelShaderDef::from_bytes(pixel_shader)
        .map_err(|e| format!("pixel shader: {e:?}"))?;
    let inputs = CombinerInputs::read(&def);
    Ok(inputs.colours || inputs.fog)
}

/// Translates `look` with its vertex program `microcode` over the strips'
/// inputs, or says why the effect keeps its D3D draws: a program reading
/// a register past [`STRIP_INPUTS`] and [`LEFT_INPUTS`], or one of the
/// latter with a pixel side that shows it ([`reads_vertex_colours`]).
pub fn compile_screen(look: &ScreenLook, microcode: &[u8]) -> Result<ScreenProgram, String> {
    let mut defaults = look.vertex_defaults.clone();
    if !reads_vertex_colours(&look.pixel_shader)? {
        for index in 0..16u8 {
            if LEFT_INPUTS & 1 << index != 0 && !defaults.iter().any(|r| r.index == index) {
                defaults.push(Register {
                    index,
                    value: VertexUniforms::default().defaults[usize::from(index)],
                    written: 0xf,
                    origin: Origin::Instance,
                });
            }
        }
    }
    let t = translate_pass(&PassParts {
        microcode,
        pixel_shader: &look.pixel_shader,
        dims: look.textures.map(stage_dim),
        biased: look
            .textures
            .map(|s| matches!(s, ScreenStage::Bitmap { .. })),
        stage_states: &look.stage_states,
        vertex_constants: &look.vertex_constants,
        vertex_defaults: &defaults,
        alpha_test: look.state.alpha_test,
        provided_inputs: STRIP_INPUTS,
        input_fetch: [shaders::vsh::InputFetch::Float; 16],
        w_buffer: false,
        shadow: [None; 4],
        sharp_shadow: 0,
        sun_stage: None,
        sun_receive: false,
        view: crate::program::ViewGiven {
            stage: "screen passes",
            mask: crate::program::SCREEN_GIVEN,
        },
    })?;
    Ok(ScreenProgram {
        wgsl: t.wgsl,
        stages: look.textures,
        samplers: t.samplers,
        dims: t.dims,
        signed: t.signed,
        vertex: t.vertex,
        pixel: t.pixel,
        combiner_inputs: CombinerInputs::read(&t.def),
        raster_shader: Some(std::sync::Arc::new(ScreenRasterShader {
            vertex: t.vertex_shader,
            def: t.def,
            options: t.pixel_options,
        })),
        inputs: t.inputs,
        constants: look.constants.clone(),
        state: look.state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfx::state::RenderStateType;
    use gfx::xdk::{HALO2_BUILD, RenderStateTable};
    use tags::material::{
        EngineInputs, ResolvedImplementation, ResolvedLayer, ResolvedPass, StageTexture,
    };
    use tags::shader::RenderStateValue;

    fn texture(source: TextureSource) -> Option<StageTexture> {
        Some(StageTexture {
            source,
            size: None,
            stage_size: None,
        })
    }

    fn state(t: RenderStateType, value: u32) -> RenderStateValue {
        let table = RenderStateTable::for_build(HALO2_BUILD);
        let state = (0..=255u8)
            .find(|&s| RenderStateType::from_guest_index(&table, u32::from(s)) == Some(t))
            .expect("a 5849 slot");
        RenderStateValue { state, value }
    }

    /// A screen effect's states (`effects\screen_effects\desaturate`'s
    /// shape): no blending, the depth buffer off.
    fn screen_states() -> Vec<RenderStateValue> {
        vec![
            state(RenderStateType::AlphaBlendEnable, 0),
            state(RenderStateType::ZEnable, 0),
        ]
    }

    /// A blur's shape: the view's colour (an engine texture) and a bitmap.
    fn implementation(index: usize) -> ResolvedImplementation {
        ResolvedImplementation {
            index,
            vertex_shader: Some(TagId(0xe000_0010 + index as u32)),
            textures: [
                texture(TextureSource::Engine(5)),
                texture(TextureSource::Bitmap {
                    bitmap: TagId(0xe000_0001),
                    image: 0,
                    lod_offset: 0.0,
                }),
                None,
                None,
            ],
            stage_states: Vec::new(),
            render_states: screen_states(),
            restore_states: Vec::new(),
            pixel_shader: [7; PSDEF_SIZE],
            variant: false,
            c0_written: 0,
            c1_written: 0,
            pixel_constants_from_engine: false,
            per_draw_inputs: false,
            input_reads: InputReads::default(),
            vector_bindings: Vec::new(),
            scalar_bindings: Vec::new(),
            vertex_constants: vec![Register {
                index: 18,
                value: [0.5, 0.5, 0.0, 0.0],
                written: 0xf,
                origin: Origin::Instance,
            }],
            vertex_defaults: Vec::new(),
            animated: Vec::new(),
            engine_render_states: Vec::new(),
            engine_stage_states: Vec::new(),
            dimension_bindings: Vec::new(),
            copies_target: false,
        }
    }

    /// `passes` passes in `layer`, pass `n`'s implementations `imps` with
    /// their vertex shaders moved by `0x100 n`.
    fn material(layer: usize, passes: usize, imps: Vec<ResolvedImplementation>) -> Material {
        Material {
            shader: TagId(0xe000_0100),
            template: TagId(0xe000_0101),
            inputs: EngineInputs::default(),
            layers: vec![ResolvedLayer {
                lod: 0,
                layer,
                passes: (0..passes)
                    .map(|i| ResolvedPass {
                        index: i,
                        pass: TagId(0xe000_0200 + i as u32),
                        implementations: imps
                            .iter()
                            .cloned()
                            .map(|mut m| {
                                m.vertex_shader =
                                    m.vertex_shader.map(|v| TagId(v.0 + 0x100 * i as u32));
                                m
                            })
                            .collect(),
                    })
                    .collect(),
            }],
        }
    }

    #[test]
    fn the_template_pass_names_its_stages() {
        let m = material(
            TEMPLATE_LAYER,
            1,
            vec![implementation(0), implementation(1)],
        );
        let look = screen_look(&m, 0, 1, &[]).expect("a look");
        assert_eq!((look.layer_pass, look.implementation), (0, 1));
        assert_eq!(look.vertex_shader, TagId(0xe000_0011));
        assert_eq!(look.textures[0], ScreenStage::Engine(5));
        assert_eq!(
            look.textures[1],
            ScreenStage::Bitmap {
                bitmap: TagId(0xe000_0001),
                image: 0
            }
        );
        assert_eq!(look.engine_textures(), vec![5]);
        assert!(!look.state.depth_write && look.state.blend.is_none());
    }

    /// Whether the rasterizer draws the screen strip (top left, bottom
    /// left, top right, in window pixels; the vertex fixup flips y, so
    /// the triangle is counter-clockwise in clip space) under `state`.
    fn strip_survives(state: &crate::pass_state::PassState) -> bool {
        let (cull, front) = (state.primitive.cull_mode, state.primitive.front_face);
        let front_is_ccw = front == wgpu::FrontFace::Ccw;
        match cull {
            None => true,
            // The strip is counter-clockwise: a front face when CCW is front.
            Some(wgpu::Face::Front) => !front_is_ccw,
            Some(wgpu::Face::Back) => front_is_ccw,
        }
    }

    /// desaturate sets no `CULLMODE`: its draw takes the layer's (CW,
    /// front face CW), which keeps the counter-clockwise strip. The D3D
    /// default (CCW) the state decoder starts from culled it, and the
    /// menu's blue tint was never drawn.
    #[test]
    fn a_pass_with_no_cull_takes_the_layers_and_draws_its_strip() {
        let m = material(TEMPLATE_LAYER, 1, vec![implementation(0)]);
        let look = screen_look(&m, 0, 0, &[]).expect("a look");
        assert_eq!(
            (look.state.primitive.cull_mode, look.state.primitive.front_face),
            (Some(wgpu::Face::Front), wgpu::FrontFace::Cw),
            "CULLMODE CW, FRONTFACE CW"
        );
        assert!(strip_survives(&look.state));
        // What the decoder alone gives is the culled default.
        let bare = crate::pass_state::pass_state(&screen_states()).unwrap();
        assert!(!strip_survives(&bare), "the D3D default culls the strip");
    }

    /// A pass that sets its own `CULLMODE` keeps it.
    #[test]
    fn a_pass_that_sets_its_cull_keeps_it() {
        use gfx::state::CullMode;
        let mut imp = implementation(0);
        imp.render_states.push(state(RenderStateType::CullMode, CullMode::None.xbox_value()));
        let look = screen_look(&material(TEMPLATE_LAYER, 1, vec![imp]), 0, 0, &[]).expect("a look");
        assert_eq!(look.state.primitive.cull_mode, None);
        let mut imp = implementation(0);
        imp.render_states.push(state(RenderStateType::CullMode, CullMode::Cw.xbox_value()));
        let look = screen_look(&material(TEMPLATE_LAYER, 1, vec![imp]), 0, 0, &[]).expect("a look");
        assert_eq!(
            (look.state.primitive.cull_mode, look.state.primitive.front_face),
            (Some(wgpu::Face::Front), wgpu::FrontFace::Cw),
            "its own CW"
        );
        let mut imp = implementation(0);
        imp.render_states.push(state(RenderStateType::CullMode, CullMode::Ccw.xbox_value()));
        let look = screen_look(&material(TEMPLATE_LAYER, 1, vec![imp]), 0, 0, &[]).expect("a look");
        assert_eq!(look.state.primitive.cull_mode, Some(wgpu::Face::Back), "its own CCW, not the layer's");
        assert!(!strip_survives(&look.state));
    }

    /// `effects\screen_effects\blur`'s shape: two passes in layer 15, each
    /// egor pass naming one (`0x00016610`'s third argument).
    #[test]
    fn each_pass_of_the_layer_is_its_own_look() {
        let m = material(TEMPLATE_LAYER, 2, vec![implementation(0)]);
        let first = screen_look(&m, 0, 0, &[]).expect("pass 0");
        let second = screen_look(&m, 1, 0, &[]).expect("pass 1");
        assert_eq!(
            (first.pass, second.pass),
            (TagId(0xe000_0200), TagId(0xe000_0201))
        );
        assert_eq!(
            (first.vertex_shader, second.vertex_shader),
            (TagId(0xe000_0010), TagId(0xe000_0110))
        );
        assert_eq!(
            screen_look(&m, 2, 0, &[]).unwrap_err(),
            ScreenRefusal::NoPass(2)
        );
    }

    #[test]
    fn engine_textures_are_the_resolvers() {
        assert_eq!(engine_texture(5), EngineTexture::View);
        assert_eq!(engine_texture(2), EngineTexture::Target(1));
        assert_eq!(engine_texture(13), EngineTexture::Target(9));
        assert_eq!(engine_texture(24), EngineTexture::Slot(0x0048_5a78));
        assert_eq!(engine_texture(25), EngineTexture::Slot(0x0048_5a7c));
        assert_eq!(engine_texture(1), EngineTexture::Rasterizer(0xc));
        for id in [0, 28, 255] {
            assert_eq!(engine_texture(id), EngineTexture::Invalid, "{id}");
        }
    }

    #[test]
    fn the_null_entries_are_invalid_and_bind_nothing() {
        for id in [7, 11] {
            assert_eq!(engine_texture(id), EngineTexture::Invalid, "{id}");
            assert_eq!(bound(id, &EngineWords::LAYER), Bound::Cleared, "{id}");
        }
    }

    /// Every id of the table, in and out of a light's pass.
    #[test]
    fn every_engine_texture_has_a_binding() {
        use tags::material::{RASTERIZER_ATTENUATION as ATT, RASTERIZER_DEFAULT as DEF};
        let layer = EngineWords::LAYER;
        let light = EngineWords { light_context: true, ..layer };
        let bitmap = |offset, image| Bound::Bitmap { offset, image };
        for id in (1..=27u8).filter(|id| ![7, 11].contains(id)) {
            let _ = bound(id, &layer);
            let _ = bound(id, &light);
        }
        assert_eq!(bound(1, &layer), bitmap(0xc, 0));
        assert_eq!(bound(9, &layer), bitmap(ATT, 0));
        assert_eq!(bound(14, &layer), bitmap(0x14, 0));
        assert_eq!(bound(15, &layer), bitmap(0x14, 1));
        assert_eq!(bound(4, &layer), Bound::Cleared);
        assert_eq!(bound(5, &layer), Bound::View);
        assert_eq!(bound(20, &layer), Bound::Target(0x16));
        assert_eq!(bound(24, &layer), Bound::Slot(0x0048_5a78));
        assert_eq!(bound(25, &layer), Bound::Slot(0x0048_5a7c));
        assert_eq!(bound(16, &layer), Bound::Global);
        assert_eq!(bound(26, &layer), Bound::ShaderBitmap);
        // 10 and 12 are the light's in its passes, the rasterizer's out of
        // them.
        assert_eq!((bound(10, &light), bound(12, &light)), (Bound::Light, Bound::Light));
        assert_eq!(bound(10, &layer), bitmap(DEF, 1));
        assert_eq!(bound(12, &layer), bitmap(ATT, 0));
        // 18: target `0x14` or `0x12` when live and the byte is clear.
        assert_eq!(bound(18, &layer), bitmap(DEF, 0));
        let live = EngineWords { target_18: Some(0x14), ..layer };
        assert_eq!(bound(18, &live), Bound::Target(0x14));
        assert_eq!(bound(18, &EngineWords { flag_485607: true, ..live }), bitmap(DEF, 0));
        // 27: target `0x10` under the fog byte.
        assert_eq!(bound(27, &layer), bitmap(DEF, 0));
        assert_eq!(bound(27, &EngineWords { fog: true, ..layer }), Bound::Target(0x10));
    }

    /// A blend colour whose alpha the engine drives from the instance's
    /// scalar 21 over the pass's own colour; a driven value from a draw's
    /// input keeps the D3D draws.
    #[test]
    fn engine_driven_states_take_the_instances_scalar() {
        let mut imp = implementation(0);
        imp.render_states
            .push(state(RenderStateType::BlendColor, 0x00ff_ffff));
        imp.input_reads.scalars = 1 << 21;
        imp.engine_render_states = vec![tags::shader::ExternalBinding {
            bytes: [0, 1, 0, 21],
        }];
        let mut m = material(TEMPLATE_LAYER, 1, vec![imp.clone()]);
        m.inputs.scalars[21] = 1.0;
        let look = screen_look(&m, 0, 0, &[]).expect("a look");
        assert_eq!(look.state.blend_constant, wgpu::Color::WHITE);
        imp.engine_render_states = vec![tags::shader::ExternalBinding {
            bytes: [0, 1, 0, 3],
        }];
        let m = material(TEMPLATE_LAYER, 1, vec![imp]);
        assert_eq!(
            screen_look(&m, 0, 0, &[]).unwrap_err(),
            ScreenRefusal::EngineStates(EngineStateRefusal::PerDraw {
                state: 0x4b,
                stage: None
            })
        );
    }

    #[test]
    fn what_keeps_the_d3d_draws() {
        let refusal = |imp: ResolvedImplementation| {
            screen_look(&material(TEMPLATE_LAYER, 1, vec![imp]), 0, 0, &[]).unwrap_err()
        };
        assert_eq!(
            screen_look(&material(12, 1, vec![implementation(0)]), 0, 0, &[]).unwrap_err(),
            ScreenRefusal::NoLayer
        );
        let m = material(TEMPLATE_LAYER, 1, vec![implementation(0)]);
        assert_eq!(
            screen_look(&m, 0, 3, &[]).unwrap_err(),
            ScreenRefusal::NoImplementation(3)
        );
        let mut imp = implementation(0);
        imp.input_reads = InputReads {
            scalars: 0,
            vectors: 1 << 5,
            ints: 0,
        };
        assert_eq!(
            refusal(imp),
            ScreenRefusal::Reads(InputReads {
                scalars: 0,
                vectors: 1 << 5,
                ints: 0
            })
        );
        let mut imp = implementation(0);
        imp.textures[2] = texture(TextureSource::Engine(10));
        assert_eq!(
            refusal(imp),
            ScreenRefusal::EngineTexture(10),
            "the light's texture"
        );
        let mut imp = implementation(0);
        imp.textures[2] = texture(TextureSource::Lightmap);
        assert_eq!(refusal(imp), ScreenRefusal::Lightmap);
        let mut imp = implementation(0);
        imp.vertex_constants[0].origin = Origin::Engine;
        assert_eq!(
            refusal(imp),
            ScreenRefusal::EngineVertexConstants,
            "c18 from externals not given"
        );
        let mut imp = implementation(0);
        imp.input_reads = InputReads {
            scalars: 1 << 40,
            vectors: 0,
            ints: 0,
        };
        assert_eq!(
            refusal(imp),
            ScreenRefusal::Reads(InputReads {
                scalars: 1 << 40,
                vectors: 0,
                ints: 0
            })
        );
        let mut imp = implementation(0);
        imp.render_states = vec![
            state(RenderStateType::AlphaBlendEnable, 0),
            state(RenderStateType::ZEnable, 1),
            state(RenderStateType::ZWriteEnable, 0),
        ];
        assert_eq!(refusal(imp), ScreenRefusal::Depth, "a depth test");
    }

    #[test]
    fn a_polygon_offset_without_a_depth_test_draws_as_it_is() {
        let offset = [
            state(RenderStateType::SolidOffsetEnable, 1),
            state(RenderStateType::PolygonOffsetZOffset, (-4.0f32).to_bits()),
            state(RenderStateType::PolygonOffsetZSlopeScale, 1.0f32.to_bits()),
        ];
        let mut imp = implementation(0);
        imp.render_states.extend(offset);
        let look = screen_look(&material(TEMPLATE_LAYER, 1, vec![imp]), 0, 0, &[]).expect("drawn");
        assert_eq!(look.state.depth_offset, None, "nothing to offset");
        let mut imp = implementation(0);
        imp.render_states = vec![
            state(RenderStateType::AlphaBlendEnable, 0),
            state(RenderStateType::ZEnable, 1),
            state(RenderStateType::ZWriteEnable, 0),
        ];
        imp.render_states.extend(offset);
        assert_eq!(
            screen_look(&material(TEMPLATE_LAYER, 1, vec![imp]), 0, 0, &[]).unwrap_err(),
            ScreenRefusal::Depth
        );
    }

    /// `effects\screen_effects\blur`'s second pass (`copy_texaccum_to_fb`'s
    /// shape): `c0.a` the call's first value (scalar 41, mode 3), `c18`..
    /// `c21` its two engine stages' sizes (modes 14 and 15, stages 1 and 2).
    #[test]
    fn the_call_puts_in_its_values_and_its_stages_sizes() {
        let size = |reg, mode, stage| EngineVertexConstant {
            bank: 1,
            reg,
            mode,
            stage,
            source: 0,
        };
        let externals = [
            size(0, 14, 1),
            size(1, 15, 1),
            size(2, 14, 2),
            size(3, 15, 2),
        ];
        let mut imp = implementation(0);
        imp.textures = [
            texture(TextureSource::Engine(24)),
            texture(TextureSource::Engine(3)),
            None,
            None,
        ];
        imp.input_reads = InputReads {
            scalars: 1 << 41,
            vectors: 0,
            ints: 0,
        };
        imp.pixel_constants_from_engine = true;
        let alpha = VectorTarget::Pixel {
            c1: false,
            slot: 0,
            mask: 0xff00_0000,
            half: false,
            transform: 0,
        };
        imp.scalar_bindings = vec![VectorBinding {
            source: 41,
            target: alpha,
        }];
        imp.vertex_constants = (18..22)
            .map(|index| Register {
                index,
                value: [0.0; 4],
                written: 0xf,
                origin: Origin::Engine,
            })
            .collect();
        let m = material(TEMPLATE_LAYER, 1, vec![imp]);
        assert_eq!(
            screen_look(&m, 0, 0, &externals[..3]).unwrap_err(),
            ScreenRefusal::EngineVertexConstants,
            "c21 unnamed"
        );
        let look = screen_look(&m, 0, 0, &externals).expect("the call supplies it");
        assert_eq!(
            look.constants.pixel,
            vec![VectorBinding {
                source: 41,
                target: alpha
            }]
        );
        assert_eq!(
            look.constants.vertex,
            externals.map(|c| (c, 0b1111)).to_vec()
        );
        let mut vertex = VertexUniforms::default();
        let mut pixel = PixelUniforms::default();
        pixel.c0[0] = [0.2, 0.4, 0.6, 1.0];
        let values = [0.5f32.to_bits(), 0, 0, 0];
        look.constants.apply(
            &mut vertex,
            &mut pixel,
            values,
            [(160, 120), (320, 240), (0, 0), (0, 0)],
        );
        let rows: [[f32; 4]; 4] = vertex.constants[18..22].try_into().unwrap();
        assert_eq!(
            rows,
            [
                [160.0, 0.0, 0.0, 0.0],
                [0.0, 120.0, 0.0, 0.0],
                [320.0, 0.0, 0.0, 0.0],
                [0.0, 240.0, 0.0, 0.0]
            ]
        );
        assert_eq!(
            crate::light_look::repack(pixel.c0[0]),
            0x8033_6699,
            "alpha 0.5 of 255, rounded; rgb kept"
        );
    }

    /// A call's constant keeps only what no later binding of its register
    /// writes; a size of stage 0 or of a bitmap's stage, and a scalar the
    /// call does not supply, stay as loaded.
    #[test]
    fn a_calls_constants_are_the_ones_it_changes() {
        let c = |reg, mode, stage, source| EngineVertexConstant {
            bank: 1,
            reg,
            mode,
            stage,
            source,
        };
        let bitmap = ScreenStage::Bitmap {
            bitmap: TagId(1),
            image: 0,
        };
        let stages = [
            ScreenStage::Engine(5),
            bitmap,
            ScreenStage::Empty,
            ScreenStage::Empty,
        ];
        let externals = [
            c(0, 13, 1, 0),
            c(0, 6, 0, 0),
            c(1, 13, 2, 0),
            c(2, 3, 0, 42),
            c(3, 3, 0, 21),
        ];
        assert_eq!(
            call_vertex_constants(&externals, &stages),
            vec![(c(0, 13, 1, 0), 0b1101), (c(2, 3, 0, 42), 0b1000)]
        );
    }

    /// `mov oPos, v0; mov oT0, v1; mov oT1, v<texcoord>`: the strips'
    /// positions are window coordinates, and a screen pass is given no
    /// view constant (`program::SCREEN_GIVEN`).
    fn strip_program(texcoord: u8) -> Vec<u8> {
        strip_program_from(shaders::vsh::encode::Operand::v(0), texcoord)
    }

    /// [`strip_program`] with `oPos` moved from `position`.
    fn strip_program_from(position: shaders::vsh::encode::Operand, texcoord: u8) -> Vec<u8> {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        program(&[
            Inst::mac(MacOp::Mov, Some(position), None, None).to_out(false, OutReg::Pos, 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(texcoord)), None, None).to_out(
                false,
                OutReg::T(1),
                0xf,
            ),
        ])
    }

    /// The look with two 2D stages and a pixel side that programs its
    /// final combiner, reading fog with `fog`.
    fn look(fog: bool) -> ScreenLook {
        use shaders::psh::bits::{TEX_NONE, TEX_PROJECT2D, texture_modes};
        let (final_inputs_abcd, final_inputs_efg) =
            shaders::psh::d3d_default_final_combiner(fog, false);
        let def = shaders::PixelShaderDef {
            texture_modes: texture_modes([TEX_PROJECT2D, TEX_PROJECT2D, TEX_NONE, TEX_NONE]),
            final_inputs_abcd,
            final_inputs_efg,
            ..Default::default()
        };
        let m = material(TEMPLATE_LAYER, 1, vec![implementation(0)]);
        ScreenLook {
            pixel_shader: def.to_bytes(),
            ..screen_look(&m, 0, 0, &[]).unwrap()
        }
    }

    #[test]
    fn the_pass_compiles_over_the_strips_inputs() {
        let p = compile_screen(&look(false), &strip_program(2)).expect("compiles");
        shaders::validate(&p.wgsl).expect("valid WGSL");
        assert!(
            !p.wgsl.contains("frag_depth"),
            "colour-only: no W-buffered depth"
        );
        assert_eq!(
            p.dims,
            [Some(TextureDim::D2), Some(TextureDim::D2), None, None]
        );
        assert_eq!(p.inputs & !STRIP_INPUTS, 0);
        assert_eq!(
            p.vertex.constants[18],
            [0.5, 0.5, 0.0, 0.0],
            "instance constants"
        );
    }

    /// A screen pass is given no view constant: a program reading one
    /// is refused at load with the stage and the register named.
    #[test]
    fn a_screen_program_reading_a_view_constant_is_refused_named() {
        let code = strip_program_from(shaders::vsh::encode::Operand::c(0), 2);
        let why = compile_screen(&look(false), &code).err().expect("refused");
        assert!(why.contains("screen passes: vertex program reads c[0].x, which the view does not give"), "{why}");
    }

    #[test]
    fn live_fragment_raster_links_with_the_screen_vertex_program() {
        use shaders::psh::AlphaFunc;

        let program = compile_screen(&look(false), &strip_program(2)).unwrap();
        let source = program.raster_shader.unwrap()
            .translate(Some(AlphaFunc::GreaterEqual), true).unwrap();
        shaders::validate(&source).expect("valid WGSL");
        assert!(source.contains("xps.alpha_ref.x"));
        assert!(source.contains("let cell ="));
        assert!(!program.wgsl.contains("let cell ="));
    }

    /// `screen_xform_4` moves `v5`..`v7` into the colours and fog, which
    /// the strips leave to earlier draws: fine while nothing reads them.
    #[test]
    fn the_registers_the_strips_leave_count_only_when_seen() {
        assert_eq!(reads_vertex_colours(&look(false).pixel_shader), Ok(false));
        assert_eq!(reads_vertex_colours(&look(true).pixel_shader), Ok(true));
        let p = compile_screen(&look(false), &strip_program(5)).expect("v5 left, not seen");
        shaders::validate(&p.wgsl).expect("valid WGSL");
        let e = compile_screen(&look(true), &strip_program(5)).unwrap_err();
        assert!(e.contains("do not supply"), "{e}");
        let e = compile_screen(&look(false), &strip_program(8)).unwrap_err();
        assert!(e.contains("do not supply"), "v8 is past them: {e}");
        // No final combiner: D3D builds one from the inherited fog state.
        let bare = shaders::PixelShaderDef::default().to_bytes();
        assert_eq!(reads_vertex_colours(&bare), Ok(true));
    }
}
