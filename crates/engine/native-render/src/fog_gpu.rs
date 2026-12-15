//! Stage 4b's GPU side: the world's layer-16 passes, each compiled with
//! its own programs ([`crate::program::compile_pass`]) and drawn with its
//! own blend, depth and cull state ([`crate::pass_state`]), over the
//! loaded depth (docs/engine/native-render/world/native-water-fog.md, "Stage 4b: planar
//! fog").
//!
//! The look is layer 3's ([`crate::look::implementation_look`]) plus the
//! one thing that made layer 3 refuse a fog pass: the combiner reading
//! the fog register, whose colour is `SET_FOG_COLOR` and whose factor the
//! NV2A fog unit's. Both are device state at the layer, resolved per view
//! ([`FogWords`]) and written into the programs' pixel uniforms
//! ([`FogSet::prepare`]). The vertex side needs nothing new: the pass's
//! own program writes `oFog` as the D3D path's does, and the module is
//! the D3D path's, text for text.
//!
//! A material is drawn natively only when every pass of its layer 16
//! translates and uploads; anything else keeps its D3D draws (the load
//! logs why, most parts first).

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::gpu::Image;
use crate::look::{implementation_look_with_engine, PassLook, Refusal, Stage};
use crate::pass_state::{pass_state, PassState, StateRefusal};
use crate::program::{
    described_pipeline, Cull, Gpu, MaterialProgram, PipelineUse, Rigid, RigidProgram, ViewInputs,
};
use crate::world::{LightmapKey, ModelRows, Owner, World};
use gfx::state::RenderStateType;
use gfx::xdk::{HALO2_BUILD, RenderStateTable};
use shaders::psh::{self, PixelShaderDef, TexMode};
use tags_material::{Material, Register, ResolvedImplementation};
use shaders::vsh::VertexUniforms;
use tags::shader::RenderStateValue;

/// The render-state slots that set the fog a draw takes: `D3DRS_FOGENABLE`
/// (92, `RenderStateType::FogEnable`), the float states `FOGTABLEMODE`,
/// `FOGSTART`, `FOGEND`, `FOGDENSITY`, `RANGEFOGENABLE` (93..97) and
/// `D3DRS_FOGCOLOR` (138, `RenderStateType::FogColor`). The canonical
/// indices are the guest slots below 154 (`gfx::xdk`).
pub const FOG_WORD_SLOTS: [u32; 7] = [92, 93, 94, 95, 96, 97, 138];
const FOG_ENABLE: u32 = 92;
const FOG_TABLE_MODE: u32 = 93;
const FOG_START: u32 = 94;
const FOG_END: u32 = 95;
const FOG_DENSITY: u32 = 96;
const FOG_RANGE: u32 = 97;
const FOG_COLOR: u32 = 138;

/// Shader ids the fog's packets report to the pass they join (for
/// diagnostics; the pipelines are the passes' own).
const FOG_CLUSTER_PROGRAM: gfx::pipeline::ShaderId = gfx::pipeline::ShaderId(u32::MAX - 3);
const FOG_RIGID_PROGRAM: gfx::pipeline::ShaderId = gfx::pipeline::ShaderId(u32::MAX - 4);

/// The fog-state words a pass implementation sets itself, by slot
/// ([`FOG_WORD_SLOTS`]): `None` where it leaves the device's. The words
/// are the raw `D3DRS` values (`f32` bits for the float states, an
/// `A8R8G8B8` colour for `FOGCOLOR`); [`FogWords::resolve`] overlays them
/// on the device's words, and the glue turns the result into the fog
/// unit with `native_render::guest_shader::d3d_fog`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FogWords {
    pub enable: Option<u32>,
    pub table_mode: Option<u32>,
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub density: Option<u32>,
    pub range: Option<u32>,
    pub color: Option<u32>,
}

impl FogWords {
    /// The words an implementation's render states set, `None` where it
    /// leaves the device's.
    pub fn from_states(states: &[RenderStateValue]) -> Self {
        let mut w = FogWords::default();
        for s in states {
            match u32::from(s.state) {
                FOG_ENABLE => w.enable = Some(s.value),
                FOG_TABLE_MODE => w.table_mode = Some(s.value),
                FOG_START => w.start = Some(s.value),
                FOG_END => w.end = Some(s.value),
                FOG_DENSITY => w.density = Some(s.value),
                FOG_RANGE => w.range = Some(s.value),
                FOG_COLOR => w.color = Some(s.value),
                _ => {}
            }
        }
        w
    }

    /// The words this pass's fog state resolves to over the device's:
    /// `device[i]` is the device's word at `FOG_WORD_SLOTS[i]`, read
    /// from the scene view at the layer-16 call (`None`
    /// a slot that does not read; such a view is refused).
    pub fn resolve(&self, device: &[Option<u32>; 7]) -> Option<[u32; 7]> {
        let own = [self.enable, self.table_mode, self.start, self.end, self.density, self.range, self.color];
        let mut out = [0u32; 7];
        for (o, (mine, held)) in out.iter_mut().zip(own.iter().zip(device)) {
            *o = mine.or(*held)?;
        }
        Some(out)
    }
}

/// One pass of a material's layer 16 with its pipeline state and the fog
/// words it sets itself.
#[derive(Clone, Debug, PartialEq)]
pub struct FogPass {
    pub look: PassLook,
    pub state: PassState,
    pub fog: FogWords,
    pub planar: Option<PlanarBindings>,
    /// The image count of each stage an animated bitmap frame reaches
    /// (`layer_pass::PassAnimation::frame_counts`), `None` for the
    /// others: the stage's draws bind the image their sampled frame
    /// selects ([`LayerConstants::frames`], `layer_pass::frame_image`).
    pub frames: [Option<u32>; 4],
    /// The pass leaves `CULLMODE` unset, so it draws with the cull the
    /// draw before it left ([`RunningCull`]); its `state` holds the
    /// layer's start ([`layer_cull`]).
    pub inherits_cull: bool,
}

/// Pixel registers written by the planar implementation's engine externals.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanarBindings {
    vectors: Vec<tags_material::VectorBinding>,
    scalars: Vec<tags_material::VectorBinding>,
}

impl PlanarBindings {
    fn from_implementation(imp: &ResolvedImplementation) -> Option<Self> {
        use tags_material::VectorTarget;
        let reads = imp.input_reads;
        if reads.ints != 0 || reads.vectors & !(1u64 << 31) != 0
            || reads.scalars & !((1u64 << 35) | (1u64 << 36)) != 0
            || imp.variant || !imp.pixel_constants_from_engine
            || !imp.vector_bindings.iter().all(|b| b.source == 31)
            || !imp.scalar_bindings.iter().all(|b| matches!(b.source, 35 | 36))
            || !imp.vector_bindings.iter().chain(&imp.scalar_bindings)
                .all(|b| matches!(b.target, VectorTarget::Pixel { slot: 0..=8, .. }))
        {
            return None;
        }
        Some(Self { vectors: imp.vector_bindings.clone(), scalars: imp.scalar_bindings.clone() })
    }

    pub fn sample(&self, base: &psh::PixelUniforms, inputs: &PlanarInputs) -> LayerConstants {
        use tags_material::{VectorTarget, engine_scalar, pack_engine_colour};
        let mut pixel = *base;
        for (bindings, vector) in [(&self.vectors, true), (&self.scalars, false)] {
            for b in bindings {
                let VectorTarget::Pixel { c1, slot, mask, half, transform } = b.target else { unreachable!() };
                let value = if vector {
                    [inputs.colour[0], inputs.colour[1], inputs.colour[2], 0.0]
                } else {
                    [engine_scalar(inputs.weights[usize::from(b.source - 35)], usize::from(transform)); 4]
                };
                crate::object_program::put_packed(&mut pixel, c1, slot, mask, pack_engine_colour(value, half));
            }
        }
        LayerConstants { vertex: Vec::new(), defaults: Vec::new(), c0: pixel.c0, c1: pixel.c1, frames: [None; 4], bump: [None; 4], rows: [None; 5] }
    }
}

/// The two fade weights and colour in the current view's render context.
pub struct PlanarInputs {
    colour: [f32; 3],
    weights: [f32; 2],
}

impl PlanarInputs {
    pub fn read(mem: &dyn scene_extract::GuestRead) -> Option<Self> {
        use scene_extract::layout::layer_inputs::{scalar, vector};
        Some(Self { colour: vector(mem, 31, None)?, weights: [scalar(mem, 35)?, scalar(mem, 36)?] })
    }
}

/// Why a material's layer stays on the D3D path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FogRefusal {
    /// Its template draws nothing in the layer at the first level of
    /// detail.
    NoPass { layer: usize },
    /// Pass `pass` has `count` implementations and the caller did not
    /// say which the draw binds, or named one it lacks
    /// ([`Selection::implementation`]).
    Implementations { pass: usize, count: usize },
    /// Pass `pass`'s implementation does not fit ([`Refusal`]).
    Look { pass: usize, refusal: Refusal },
    /// Pass `pass`'s render states do not ([`StateRefusal`], as
    /// `pass_state` decodes them; the fog words are not the pipeline's,
    /// and the fog unit is resolved per view here, [`FogWords`]).
    State { pass: usize, refusal: StateRefusal },
    /// Pass `pass`'s definition has no final combiner of its own: D3D
    /// builds one from the fog and specular states, which the native
    /// pass does not model (first slice).
    NoFinalCombiner { pass: usize },
    /// Pass `pass` has a stage whose texture mode reads device state the
    /// native pass does not have (the bump-environment matrices without
    /// the structure's upload, the eye vector of `dot_rflct_spec_const`,
    /// BRDF).
    DeviceState { pass: usize, stage: usize },
    /// Pass `pass`, stage `stage` binds engine texture `id` that no
    /// per-view supply resolves (run-time chosen, the light's, a
    /// rasterizer bitmap, a cleared stage, invalid): the supplied-look
    /// path ([`supplied_layer_passes`]) only takes the view's own target
    /// and the render targets.
    Unsupplied { pass: usize, stage: usize, id: u8 },
    /// Pass `pass`'s translation refused it (`crate::program::compile_pass`:
    /// per-draw engine inputs, a constant the native pass does not set, a
    /// stage with nothing bound, ...).
    Compile { pass: usize, reason: String },
}

impl FogRefusal {
    /// One line for the load's log.
    pub fn describe(&self) -> String {
        match self {
            FogRefusal::NoPass { layer } => format!("no pass in layer {layer}"),
            FogRefusal::Implementations { pass, count } => format!("{count} implementations of pass {pass}"),
            FogRefusal::Look { pass, refusal } => format!("pass {pass}: {refusal:?}"),
            FogRefusal::State { pass, refusal } => format!("pass {pass} state: {refusal:?}"),
            FogRefusal::NoFinalCombiner { pass } => format!("pass {pass} has no final combiner of its own"),
            FogRefusal::DeviceState { pass, stage } => format!("pass {pass} stage {stage} reads device state"),
            FogRefusal::Unsupplied { pass, stage, id } => {
                format!("pass {pass} stage {stage} binds engine texture {id}, which no per-view supply resolves")
            }
            FogRefusal::Compile { pass, reason } => format!("pass {pass}: {reason}"),
        }
    }
}

/// What the caller knows of the draw that the material alone does not
/// say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// The implementation the engine binds for the item, which every pass
    /// with more than one takes (a pass with one takes it, whatever this
    /// says: the layer-draw rule `layer_pass::passes_of` applies). `None`:
    /// a pass with more than one is refused.
    pub implementation: Option<usize>,
    /// The bitmap of the globals' rasterizer data at `+0x14`, which
    /// engine textures 14 and 15 bind (`0x00019530`). `None`: a stage
    /// naming one refuses the material.
    pub rasterizer: Option<map::TagId>,
    /// The globals' vector normalization cube (the rasterizer data's
    /// `+0xc`, `tags_material::RASTERIZER_NORMALIZATION`), which engine
    /// texture 1 binds (`0x00019581`). `None`: a stage naming it refuses
    /// the material.
    pub normalization: Option<map::TagId>,
    /// The rasterizer data's attenuation volume (`+4`,
    /// `tags_material::RASTERIZER_ATTENUATION`): engine texture 9, and 12
    /// outside a light's passes. `None`: a stage naming one refuses.
    pub attenuation: Option<map::TagId>,
    /// The rasterizer data's default texture (`+0x64`,
    /// `tags_material::RASTERIZER_DEFAULT`): engine textures 10, 18 and
    /// 27 when their own source is absent ([`crate::screen_look::bound`]).
    pub default_texture: Option<map::TagId>,
    /// The draw supplies the render-target engine textures
    /// (`EngineTexture::Target`, ids 2, 3, 6, 8, 13, 17, 19..=23) from the
    /// frame graph's targets, and a cleared stage (4) binds nothing: the
    /// stages stay [`Stage::Engine`] for [`FogSet::supply`]. `false`: such
    /// a stage refuses the material.
    pub targets: bool,
    /// The draw supplies the structure's parameter block upload per frame
    /// ([`LayerConstants::with_bump`]): a pass whose pixel shader has bump
    /// stages then compiles, their matrices its sample's. `false`: such a
    /// pass refuses the material ([`FogRefusal::DeviceState`]).
    pub structure: bool,
}

impl Selection {
    /// The rasterizer data's bitmap at `offset` (`tags_material::RASTERIZER_*`),
    /// when this selection carries it.
    pub fn bitmap_at(&self, offset: u32) -> Option<map::TagId> {
        match offset {
            tags_material::RASTERIZER_NORMALIZATION => self.normalization,
            tags_material::RASTERIZER_BITMAP_14 => self.rasterizer,
            tags_material::RASTERIZER_ATTENUATION => self.attenuation,
            tags_material::RASTERIZER_DEFAULT => self.default_texture,
            _ => None,
        }
    }
}

/// The cull a layer's draws start with, and keep until a pass sets
/// another: the shader draw begin `0x0001bbf0` runs the layer setup on the
/// first draw after a layer draw (`[0x004670bc]`, set by the layer draw),
/// which calls `0x003f53d0` with `0x900` (`SET_CULL_FACE_ENABLE`,
/// `0x40308`: `CULLMODE` `CW`) and `0x003f5450` with `0x900`
/// (`SET_FRONT_FACE`, `0x403a0`: `FRONTFACE` `CW`). Nothing restores the
/// cull between the draws, so an unset pass takes the draw before's.
pub fn layer_cull() -> (gfx::state::CullMode, gfx::state::FrontFace) {
    (gfx::state::CullMode::Cw, gfx::state::FrontFace::Cw)
}

/// [`layer_cull`] as the primitive state's cull and winding.
pub(crate) fn layer_cull_primitive() -> (Option<wgpu::Face>, wgpu::FrontFace) {
    let (cull_mode, front_face) = layer_cull();
    let rs = gfx::state::RenderState { cull_mode, front_face, ..Default::default() };
    let p = gfx::translate::primitive_state(
        &rs,
        wgpu::PrimitiveTopology::TriangleList,
        gfx::translate::Capabilities::from_features(wgpu::Features::empty()),
    );
    (p.cull_mode, p.front_face)
}

/// The cull the device holds between a layer's draws: [`layer_cull`] at
/// the layer's start, then what the last drawn pass that sets `CULLMODE`
/// left. A pass that leaves it unset ([`FogPass::inherits_cull`]) draws
/// with it, in the order the layer draws its items and their passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunningCull(Cull);

impl RunningCull {
    /// The device at a layer's start.
    pub fn layer_start() -> Self {
        Self(layer_cull_primitive())
    }

    /// The cull key a pass draws with (`program::WorldPipelines`): the
    /// running cull for a pass that inherits it, `None` (its own state)
    /// for one that sets it, which then becomes the running cull.
    pub fn draw(&mut self, inherits: bool, state: &PassState) -> Option<Cull> {
        if inherits {
            Some(self.0)
        } else {
            self.0 = (state.primitive.cull_mode, state.primitive.front_face);
            None
        }
    }

    /// The cull the device holds now.
    pub fn current(&self) -> Cull {
        self.0
    }
}

/// Every cull a pass of `passes` that inherits it can meet
/// ([`RunningCull`]): the layer's start and each cull a pass that sets it
/// sets, each once. A set makes an inheriting pass's pipelines for each.
pub(crate) fn met_culls<'a>(passes: impl Iterator<Item = (&'a Gpu, &'a PassState)>) -> Vec<Cull> {
    let mut out = vec![RunningCull::layer_start().current()];
    for (g, state) in passes {
        let cull = (state.primitive.cull_mode, state.primitive.front_face);
        if !g.program.inherits_cull && !out.contains(&cull) {
            out.push(cull);
        }
    }
    out
}

/// The cull keys `program`'s pipelines are made for: each of `met` for a
/// pass that inherits the cull, its own (`None`) for one that sets it.
pub(crate) fn pipeline_culls(program: &MaterialProgram, met: &[Cull]) -> Vec<Option<Cull>> {
    if program.inherits_cull { met.iter().copied().map(Some).collect() } else { vec![None] }
}

/// Whether any pass of `material`'s `layer` (first level of detail) has
/// more than one implementation: then which draws depends on the item
/// ([`Selection::implementation`]).
pub fn layer_has_choice(material: &Material, layer: usize) -> bool {
    material
        .layers
        .iter()
        .filter(|l| l.lod == 0 && l.layer == layer)
        .flat_map(|l| &l.passes)
        .any(|p| p.implementations.len() > 1)
}

/// Every pass of `material`'s `layer` (first level of detail), with its
/// look and state, in the order the layer draws them, or why not. All or
/// nothing per material: an item is drawn natively only when every pass
/// is. The compilation itself is the glue's (it owns the `vrtx` tag's
/// microcode, [`crate::program::compile_pass`]). The look refuses engine-texture stages
/// ([`Refusal::EngineTexture`]); [`supplied_layer_passes`] is the same
/// with the per-view supplied ones kept. A pass with more than one
/// implementation refuses here; [`layer_passes_selected`] takes it where
/// the caller knows which. A pass that leaves `CULLMODE` unset draws with
/// the cull the draw before it left ([`FogPass::inherits_cull`]).
pub fn layer_passes(material: &Material, layer: usize) -> Result<Vec<FogPass>, FogRefusal> {
    passes_of(material, layer, false, Selection::default(), None)
}

/// [`layer_passes`] for a draw that binds [`Selection::implementation`].
pub fn layer_passes_selected(material: &Material, layer: usize, selection: Selection) -> Result<Vec<FogPass>, FogRefusal> {
    passes_of(material, layer, false, selection, None)
}

/// The implementation each pass of `material`'s `layer` (LOD 0) binds,
/// in draw order, chosen as [`layer_passes_selected`] chooses with
/// `implementation`: what the guest's draw of an item sets and restores,
/// so a skip of it can be checked against the device
/// (`layer_pass::skip_holds`). `None` when the layer has no pass or a
/// pass's choice is not given.
pub fn layer_implementations(material: &Material, layer: usize, implementation: Option<usize>) -> Option<Vec<ResolvedImplementation>> {
    let layer = material.layers.iter().find(|l| l.lod == 0 && l.layer == layer).filter(|l| !l.passes.is_empty())?;
    layer
        .passes
        .iter()
        .map(|pass| match pass.implementations.as_slice() {
            [imp] => Some(imp.clone()),
            all => implementation.and_then(|i| all.get(i)).cloned(),
        })
        .collect()
}

/// [`layer_passes`] with the engine-texture stages a per-view supply
/// resolves kept as [`Stage::Engine`]: the view's own target (id 5) and
/// the render targets (`crate::screen_look::engine_texture`'s `Target`s),
/// what the water edge blend binds. An id nothing supplies refuses the
/// material ([`FogRefusal::Unsupplied`]).
pub fn supplied_layer_passes(material: &Material, layer: usize, rasterizer: Option<map::TagId>) -> Result<Vec<FogPass>, FogRefusal> {
    passes_of(material, layer, true, Selection { rasterizer, ..Selection::default() }, None)
}

/// Compiles the same pass shape the layer planner samples at draw time.
/// A sample supplies the registers and defaults for vertex input validation.
pub(crate) fn sampled_layer_passes(
    material: &Material, layer: usize, selection: Selection, properties: &[tags::shader::AnimatedProperty],
) -> Result<Vec<FogPass>, FogRefusal> {
    passes_of(material, layer, false, selection, Some(properties))
}

fn passes_of(
    material: &Material, layer: usize, supplied: bool, selection: Selection,
    properties: Option<&[tags::shader::AnimatedProperty]>,
) -> Result<Vec<FogPass>, FogRefusal> {
    let layer = material
        .layers
        .iter()
        .find(|l| l.lod == 0 && l.layer == layer)
        .filter(|l| !l.passes.is_empty())
        .ok_or(FogRefusal::NoPass { layer })?;
    let mut out = Vec::with_capacity(layer.passes.len());
    for (n, pass) in layer.passes.iter().enumerate() {
        let imp = match pass.implementations.as_slice() {
            [imp] => imp,
            all => selection
                .implementation
                .and_then(|i| all.get(i))
                .ok_or(FogRefusal::Implementations { pass: n, count: all.len() })?,
        };
        let sampled;
        let mut frames = [None; 4];
        let imp = if let Some(properties) = properties.filter(|_| !imp.animated.is_empty()) {
            // A structure's draws bind the image an animated frame selects
            // (`FogSet`'s frame groups).
            let (baseline, animation) = crate::layer_pass::PassAnimation::baseline_with_frames(imp, properties, false, n)
                .map_err(|reason| FogRefusal::Compile { pass: n, reason: format!("{}: {reason:?}", reason.name()) })?;
            frames = animation.map_or([None; 4], |a| a.frame_counts());
            sampled = baseline;
            &sampled
        } else {
            imp
        };
        let mut look = if supplied || selection.targets {
            // `implementation_look` with the engine stages kept when a
            // per-view supply resolves them.
            let mut textures = [Stage::Empty; 4];
            for (n_stage, (stage, t)) in textures.iter_mut().zip(&imp.textures).enumerate() {
                *stage = match t.map(|t| t.source) {
                    None | Some(tags_material::TextureSource::None) => Stage::Empty,
                    Some(tags_material::TextureSource::Bitmap { bitmap, image, .. }) => Stage::Bitmap { bitmap, image },
                    Some(tags_material::TextureSource::Lightmap) => Stage::Lightmap,
                    Some(tags_material::TextureSource::Engine(id)) => {
                        use crate::screen_look::Bound as B;
                        let unsupplied = FogRefusal::Unsupplied { pass: n, stage: n_stage, id };
                        // The one supply every stage shares
                        // ([`crate::screen_look::bound`]): a layer pass
                        // draws outside a light's. 18 and 27 take a render
                        // target or the default texture by the frame's
                        // words, so they stay engine stages for the draw
                        // ([`Selection::targets`]).
                        match crate::screen_look::bound(id, &crate::screen_look::EngineWords::LAYER) {
                            _ if selection.targets && matches!(id, 18 | 27) => Stage::Engine(id),
                            B::Bitmap { offset, image } => {
                                let bitmap = selection.bitmap_at(offset).ok_or(unsupplied)?;
                                Stage::Bitmap { bitmap, image }
                            }
                            B::View | B::Target(_) if supplied || selection.targets => Stage::Engine(id),
                            B::Slot(_) if selection.targets => Stage::Engine(id),
                            // The widget's bitmap, read from the guest's
                            // words per frame (16: `0x00019817`).
                            B::Global if selection.targets => Stage::Engine(id),
                            B::Cleared if selection.targets => Stage::Empty,
                            _ => return Err(unsupplied),
                        }
                    }
                    Some(tags_material::TextureSource::Default) => {
                        return Err(FogRefusal::Look { pass: n, refusal: Refusal::DefaultTexture })
                    }
                    Some(tags_material::TextureSource::UnsetSlot(s)) => {
                        return Err(FogRefusal::Look { pass: n, refusal: Refusal::UnsetSlot(s) })
                    }
                };
            }
            PassLook {
                pass: pass.pass,
                implementation: imp.index,
                vertex_shader: imp
                    .vertex_shader
                    .ok_or(FogRefusal::Look { pass: n, refusal: Refusal::NoVertexShader })?,
                textures,
                stage_states: imp.stage_states.clone(),
                pixel_shader: imp.pixel_shader,
                vertex_constants: imp.vertex_constants.clone(),
                vertex_defaults: imp.vertex_defaults.clone(),
                per_draw_inputs: imp.per_draw_inputs,
            }
        } else {
            implementation_look_with_engine(pass.pass, imp, selection.normalization, selection.rasterizer)
                .map_err(|refusal| FogRefusal::Look { pass: n, refusal })?
        };
        if !imp.animated.is_empty() {
            return Err(FogRefusal::Look { pass: n, refusal: Refusal::Animated });
        }
        if let Some(r) = imp.vertex_constants.iter().find(|r| r.origin == tags_material::Origin::Engine) {
            return Err(FogRefusal::Look { pass: n, refusal: Refusal::EngineVertexConstant(r.index) });
        }
        // Engine-driven states over the pass's own, from the instance's
        // inputs (a driven fog colour with the fog on refuses: the fog
        // words are the pass's own, [`FogWords`]).
        let applied = crate::engine_states::apply_static(imp, &material.inputs)
            .map_err(|r| FogRefusal::Look { pass: n, refusal: Refusal::EngineStates(r) })?;
        look.stage_states = applied.stage_states;
        let states = applied.render_states;
        // Input masks also request evaluations whose result is never bound.
        // The states above are resolved. Without a register write or a
        // dynamic fragment selector, the shader itself is view-independent.
        if layer.layer == crate::fog::FOG_LAYER
            && !imp.pixel_constants_from_engine
            && imp.vertex_defaults.iter().all(|r| r.origin != tags_material::Origin::Engine)
            && (!imp.variant || imp.input_reads.ints & !tags_material::INSTANCE_INTS == 0)
        {
            look.per_draw_inputs = false;
        }
        // A world layer's pass the planner resolves again per draw
        // (`sampled_layer_passes`, `layer_pass::plan_item`): its program
        // is the load's when the draw's inputs reach only its constants,
        // which the draw's sample carries ([`sampled_constants`]).
        if properties.is_some() && look.per_draw_inputs && inputs_reach_constants_only(imp) {
            look.per_draw_inputs = false;
        }
        match fog_parity(&look, selection.structure) {
            Ok(()) => {}
            Err(FogParity::NoFinalCombiner) => return Err(FogRefusal::NoFinalCombiner { pass: n }),
            Err(FogParity::DeviceState { stage }) => return Err(FogRefusal::DeviceState { pass: n, stage }),
        }
        // `pass_state`'s rules: a fog pass may turn the fog on itself,
        // and the fog unit is resolved per view ([`FogWords`]). The
        // pipeline state must be the implementation's own (a pass that
        // leaves blend or depth to the previous draw stays on the D3D
        // path, as the transparents').
        let mut state = layer_pass_state(&states, matches!(layer.layer, 1 | 3 | 5 | 6 | 7 | 8 | 15 | 16 | 20)).map_err(|refusal| FogRefusal::State { pass: n, refusal })?;
        let inherits_cull = !sets_cull(&states);
        if inherits_cull {
            // `pass_state` leaves an unset cull at `RenderState`'s default;
            // the pass draws with the cull the draw before it left, the
            // layer's start ([`layer_cull`]) for the layer's first.
            (state.primitive.cull_mode, state.primitive.front_face) = layer_cull_primitive();
        }
        let planar = if layer.layer == crate::fog::FOG_LAYER && look.per_draw_inputs {
            let bindings = PlanarBindings::from_implementation(imp).ok_or_else(|| FogRefusal::Compile {
                pass: n, reason: format!("unsupported planar engine inputs {:?}", imp.input_reads),
            })?;
            look.per_draw_inputs = false;
            Some(bindings)
        } else { None };
        out.push(FogPass { look, state, fog: FogWords::from_states(&states), planar, frames, inherits_cull });
    }
    Ok(out)
}

/// Whether another value of `imp`'s engine inputs changes only its
/// registers: the pixel constants (`0x00019ca0`), the vertex constants and
/// attribute defaults (`0x00019be0`), which a layer draw's sample sets
/// ([`LayerConstants`]). Not when an integer input beyond the instance's 4
/// and 5 selects its fragments (another variant, another program), or an
/// engine input drives a render or stage state (the pipeline's).
pub(crate) fn inputs_reach_constants_only(imp: &ResolvedImplementation) -> bool {
    imp.input_reads.ints & !tags_material::INSTANCE_INTS == 0
        && imp.engine_render_states.is_empty()
        && imp.engine_stage_states.is_empty()
}

/// [`pass_state`] over the implementation's states, the geometry layers'
/// colour-mask rule where `geometry`. The fog words decode to no pipeline
/// state; they are [`FogWords`]'s.
fn layer_pass_state(states: &[RenderStateValue], geometry: bool) -> Result<PassState, StateRefusal> {
    if geometry { crate::pass_state::geometry_pass_state(states) } else { pass_state(states) }
}

/// Whether `states` set `CULLMODE` (build 5849's slots).
fn sets_cull(states: &[RenderStateValue]) -> bool {
    let table = RenderStateTable::for_build(HALO2_BUILD);
    states
        .iter()
        .any(|s| RenderStateType::from_guest_index(&table, u32::from(s.state)) == Some(RenderStateType::CullMode))
}

/// What in a pass's pixel shader definition still refuses it for the fog
/// layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FogParity {
    /// The definition has no final combiner of its own: D3D builds one
    /// from the fog and specular states.
    NoFinalCombiner,
    /// A stage's texture mode reads device state the native pass does not
    /// have.
    DeviceState { stage: usize },
}

/// [`crate::program::world_parity`] for the fog layer: the fog register
/// is the point of the pass and allowed (the state comes per view,
/// [`FogWords`]); what still refuses is a definition without its own
/// final combiner and the texture modes that read other device state.
/// The bump-environment modes' matrices are the structure's parameter
/// block upload (`0x0003c650`, a flagged shader's prologue), which a draw
/// that supplies it (`structure`, [`Selection::structure`]) sets per frame
/// ([`LayerConstants::with_bump`]); `dot_rflct_diff` and `dot_rflct_spec`
/// take their eye from the vertex program's `oT1.w` to `oT3.w`
/// (`PixelShader` translation), no device state. BRDF and
/// `dot_rflct_spec_const` (the eye vector register) stay refused. The
/// vertex-constant and border checks stay with the compile
/// ([`crate::program::compile_pass`]).
fn fog_parity(look: &PassLook, structure: bool) -> Result<(), FogParity> {
    let Ok(def) = PixelShaderDef::from_bytes(&look.pixel_shader) else {
        return Err(FogParity::NoFinalCombiner);
    };
    let c = def.decode();
    if c.final_combiner.is_none() {
        return Err(FogParity::NoFinalCombiner);
    }
    for (n, m) in c.texture_modes.iter().enumerate() {
        let reads_device = match m {
            TexMode::BumpEnvMap | TexMode::BumpEnvMapLum => !structure || !(1..4).contains(&n),
            TexMode::Brdf | TexMode::DotRflctSpecConst => true,
            _ => false,
        };
        if reads_device {
            return Err(FogParity::DeviceState { stage: n });
        }
    }
    Ok(())
}

/// Whether `def` has a bump-environment stage, whose matrix the draw sets
/// ([`LayerConstants::with_bump`]).
pub fn has_bump(def: &PixelShaderDef) -> bool {
    def.decode().texture_modes.iter().any(|m| matches!(m, TexMode::BumpEnvMap | TexMode::BumpEnvMapLum))
}

/// A later layer's parts drawn from the cull's slots
/// (`GpuWorld::culled_layer_draws`): each packet one indirect draw of its
/// part's slot in `early`, and the part's start value written into
/// `start` ([`crate::cull_gpu::OCCLUDABLE`] when every pass's hidden
/// fragments draw nothing, `gpu::hidden_draws_nothing`; else
/// [`crate::cull_gpu::ORDERED`]).
pub(crate) struct LayerSlots<'a> {
    pub early: &'a wgpu::Buffer,
    pub slots: &'a HashMap<(Owner, u8), usize>,
    pub start: &'a mut [u32],
}

/// The stencil a world layer's native draws take: the device's at the
/// layer call, as it is (`0x00015370`'s mode there: 0, the test off, or 1,
/// `ALWAYS` writing reference 0 on pass, which the scene's layers 1 and 3
/// begin in; `object_state::structure_stencil`). A pass that sets one of
/// its own draws that instead (`PassState::stencil`,
/// `program::described_pipeline`), and the structure items a layer's
/// native pass takes come before any object item the guest keeps that
/// switches it (`layer_pass::clear_layer_items`), so every one of them draws under that
/// state. The pipelines' stencil state (the packets set its reference,
/// [`FogSet::draws_stencil`]). A `depth` with no stencil aspect is a
/// guest `D16` surface, which has no stencil on the Xbox either: the test
/// is off there, as the D3D path's pipeline takes it
/// (`gfx::translate::depth_stencil_state`).
pub fn layer_stencil(device: &gfx::state::StencilState, depth: wgpu::TextureFormat) -> wgpu::StencilState {
    if !device.enable || !depth.has_stencil_aspect() {
        return wgpu::StencilState::default();
    }
    let rs = gfx::state::RenderState { stencil: *device, ..Default::default() };
    gfx::translate::depth_stencil_state(&rs, Some(depth), wgpu::PrimitiveTopology::TriangleList)
        .map_or_else(wgpu::StencilState::default, |d| d.stencil)
}

/// Whether drawing under `device`'s stencil changes the stencil buffer:
/// the test on, a write mask, and an operation other than `KEEP`.
pub fn stencil_writes(device: &gfx::state::StencilState) -> bool {
    use gfx::state::StencilOp::Keep;
    device.enable && device.write_mask != 0 && [device.fail, device.depth_fail, device.pass].iter().any(|&op| op != Keep)
}

/// One compiled layer-16 pass of a material.
#[derive(Clone, Debug)]
pub struct FogProgram {
    pub planar: Option<PlanarBindings>,
    pub program: MaterialProgram,
    pub state: PassState,
    /// The fog words the pass's implementation sets itself.
    pub words: FogWords,
    /// The pass with its vertex program's rigid classification, which
    /// draws the material's instanced placements (`compile_pass_rigid`,
    /// their rows in `c[50..52]` per draw as `0x0004d830` uploads them);
    /// `None` leaves them to the D3D path.
    pub rigid: Option<RigidProgram>,
    /// [`FogPass::frames`]: the image count of each stage an animated
    /// frame reaches.
    pub frames: [Option<u32>; 4],
    /// The rows of the structure's parameter block upload the program
    /// reads and its pass does not set (bit `n`: `c[21 + n]`,
    /// [`crate::program::world_constants_read_structure`]); the draw sets
    /// them from the upload ([`LayerConstants::with_structure_rows`]).
    pub structure_reads: u8,
}

impl FogProgram {
    /// Compiles `pass` with its vertex program `microcode` (the
    /// world-space classification, [`crate::look::world_program`]), or
    /// says why it stays on the D3D path: [`crate::program::compile_pass`] plus the
    /// world's constants check ([`world_constants_read`]: every constant
    /// the program reads must be one the native pass sets — the view's
    /// `c[0..18]`, the instance's, the model rows and the decompression
    /// rows; whatever `0x25d50` uploads beyond them shows here).
    pub fn compile(pass: &FogPass, microcode: &[u8]) -> Result<Self, String> {
        Self::compile_rigid_pass(pass, microcode, None)
    }

    /// [`FogProgram::compile`] with the pass's rigid classification
    /// `rigid_microcode` (the `vrtx` tag's classification 1,
    /// [`crate::look::rigid_program`]): the placements' draws take it,
    /// with their rows per draw.
    pub fn compile_rigid_pass(
        pass: &FogPass,
        microcode: &[u8],
        rigid_microcode: Option<&[u8]>,
    ) -> Result<Self, String> {
        Self::compile_with_dims(pass, microcode, rigid_microcode, crate::program::stage_dims(&pass.look))
    }

    /// [`FogProgram::compile_rigid_pass`] with each stage's texture shape
    /// (`dims`, the bound images' own: a cube such as engine texture 1's
    /// normalization map, [`FogSet::with_layered`]), the rigid program
    /// compiled with the same.
    pub fn compile_with_dims(
        pass: &FogPass,
        microcode: &[u8],
        rigid_microcode: Option<&[u8]>,
        dims: [Option<shaders::psh::TextureDim>; 4],
    ) -> Result<Self, String> {
        Self::compile_structure(pass, microcode, rigid_microcode, dims, false)
    }

    /// [`FogProgram::compile_with_dims`] for a pass whose draw makes the
    /// structure's parameter block upload (`structure`): the rows of
    /// `c[21..26]` its program reads are recorded in
    /// [`FogProgram::structure_reads`], not refused.
    pub fn compile_structure(
        pass: &FogPass,
        microcode: &[u8],
        rigid_microcode: Option<&[u8]>,
        dims: [Option<shaders::psh::TextureDim>; 4],
        structure: bool,
    ) -> Result<Self, String> {
        // The pass may draw both eyes in one multiview pass
        // (docs/engine/native-render/stereo-single-pass.md): the fog's,
        // the water's and the layers' passes read the view's registers
        // from the eye block in `vs_stereo`, as the world's sections do;
        // `vs_main` draws as it did.
        let _stereo = crate::program::stereo_scope();
        // A stage on a render target the frame graph hands over samples it
        // as an array at the eye's layer ([`crate::program::layered_scope`]):
        // two layers in a stereo run, the target's one layer otherwise.
        let _layered = crate::program::layered_scope(peeked_stages(&pass.look.textures));
        let structure_reads = crate::program::world_constants_read_structure(&pass.look, microcode, structure)?;
        let mut program = crate::program::compile_pass_dims(&pass.look, microcode, pass.state.alpha_test, dims)?;
        // The pass's polygon offset is its fragments' (`frame_pixel` keeps
        // it under the frame's depth scale).
        crate::pass_state::DepthOffset::apply(pass.state.depth_offset, &mut program.pixel.depth);
        // The set draws it with the running cull ([`RunningCull`]).
        program.inherits_cull = pass.inherits_cull;
        shaders::vsh::Program::parse(microcode).map_err(|e| format!("vertex program: {e:?}"))?;
        let rigid = rigid_microcode
            .map(|code| crate::program::compile_section_rigid(&pass.look, pass.state.alpha_test, code, dims))
            .transpose()?;
        Ok(FogProgram { program, state: pass.state, words: pass.fog, planar: pass.planar.clone(), rigid, frames: pass.frames, structure_reads })
    }
}

/// Constants from one sampled implementation, in hardware register order.
/// View inputs, placement rows and fog still come from the draw.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerConstants {
    vertex: Vec<Register>,
    defaults: Vec<Register>,
    c0: [[f32; 4]; 9],
    c1: [[f32; 4]; 9],
    /// Each stage's animated bitmap frame at the sample, before
    /// `layer_pass::frame_image` wraps it by the stage's image count.
    frames: crate::layer_pass::StageFrames,
    /// Each stage's bump-environment matrix (`00`, `01`, `10`, `11`) where
    /// the draw sets one ([`LayerConstants::with_bump`]).
    bump: [Option<[f32; 4]>; 4],
    /// The structure upload's rows of `c[21..26]` where the draw sets them
    /// ([`LayerConstants::with_structure_rows`]).
    rows: [Option<[f32; 4]>; 5],
}

impl LayerConstants {
    /// The sample of a compiled pass's own constants: what `with_bump`
    /// and the like put over.
    pub fn of_program(program: &MaterialProgram) -> Self {
        Self {
            vertex: Vec::new(),
            defaults: Vec::new(),
            c0: program.pixel.c0,
            c1: program.pixel.c1,
            frames: [None; 4],
            bump: [None; 4],
            rows: [None; 5],
        }
    }

    /// The sample with the rows of `c[21..26]` the structure's parameter
    /// block upload sets (`0x0003d000`, `StructureParameters::constants`)
    /// that the pass reads (`reads`, [`FogProgram::structure_reads`]).
    pub fn with_structure_rows(mut self, upload: &frame_scene::StructureParameters, reads: u8) -> Self {
        for (n, row) in upload.constants.iter().enumerate() {
            if reads >> n & 1 != 0 {
                self.rows[n] = Some(row.map(f32::from_bits));
            }
        }
        self
    }

    /// The sample with the bump-environment matrices of stages 1 to 3 the
    /// structure's parameter block upload sets (`0x0003c650`,
    /// `StructureParameters::bump_matrix`).
    pub fn with_bump(mut self, upload: &frame_scene::StructureParameters) -> Self {
        for stage in 1..4 {
            self.bump[stage] = upload.bump_matrix(stage);
        }
        self
    }

    pub fn from_implementation(imp: &ResolvedImplementation) -> Self {
        let def = PixelShaderDef::from_bytes(&imp.pixel_shader).expect("fixed-size pixel shader definition");
        let (c0, c1) = def.embedded_constants();
        Self { vertex: imp.vertex_constants.clone(), defaults: imp.vertex_defaults.clone(), c0, c1, frames: [None; 4], bump: [None; 4], rows: [None; 5] }
    }

    /// The sample with each stage's animated frame
    /// (`layer_pass::sample_with_frames`).
    pub fn with_frames(mut self, frames: crate::layer_pass::StageFrames) -> Self {
        self.frames = frames;
        self
    }

    /// Each stage's animated frame, `None` where no bitmap animation
    /// reaches it.
    pub fn frames(&self) -> crate::layer_pass::StageFrames {
        self.frames
    }

    /// `base` with the sampled vertex constants and attribute defaults.
    pub fn vertex(&self, base: &VertexUniforms) -> VertexUniforms {
        let mut vertex = base.clone();
        for r in &self.vertex {
            crate::program::put(&mut vertex.constants, r);
        }
        for r in &self.defaults {
            crate::program::put(&mut vertex.defaults, r);
        }
        // The upload's rows go over the pass's own, which it does not set
        // where they are read.
        let first = frame_scene::StructureParameters::FIRST_CONSTANT;
        for (n, row) in self.rows.iter().enumerate() {
            if let Some(row) = row {
                vertex.constants[first + n] = *row;
            }
        }
        vertex
    }

    /// `base` with the sampled combiner constants (C0 and C1, the final
    /// combiner's included); fog and the view's words stay `base`'s.
    pub fn pixel(&self, base: &psh::PixelUniforms) -> psh::PixelUniforms {
        let mut pixel = *base;
        (pixel.c0, pixel.c1) = (self.c0, self.c1);
        for (n, m) in self.bump.iter().enumerate() {
            if let Some(m) = m {
                pixel.bump_mat[n] = *m;
            }
        }
        pixel
    }
}

/// Apply the pass sample first, then the lanes written from target 1's
/// dimensions (0x00019be0). The rigid classification has its own base.
fn layer_vertex<'a>(
    sample: Option<&LayerConstants>, base: &'a VertexUniforms, program: &MaterialProgram,
    texaccum_guest_size: Option<(u32, u32)>,
) -> std::borrow::Cow<'a, VertexUniforms> {
    let mut vertex = match sample {
        Some(s) => std::borrow::Cow::Owned(s.vertex(base)),
        None => std::borrow::Cow::Borrowed(base),
    };
    if let Some(size) = texaccum_guest_size.filter(|_| !program.texaccum_dimensions.is_empty()) {
        program.apply_texaccum_dimensions(vertex.to_mut(), size);
    }
    vertex
}

/// The sampled registers over a compiled pass's uniforms, followed by the fog
/// words for this draw. Vertex classification and per-view state survive.
fn layer_uniforms<'a>(
    sample: Option<&LayerConstants>, base: &'a MaterialProgram, fog: &psh::fog::Fog, color: [f32; 4],
    texaccum_guest_size: Option<(u32, u32)>,
) -> (std::borrow::Cow<'a, VertexUniforms>, psh::PixelUniforms) {
    let vertex = layer_vertex(sample, &base.vertex, base, texaccum_guest_size);
    let mut pixel = sample.map_or(base.pixel, |s| s.pixel(&base.pixel));
    if base.sky_modulated {
        // The frame graph clears the tint under Retail and at the authored
        // sun. The final combiner reads only RGB, preserving source alpha.
        pixel.c0[8][..3].copy_from_slice(&crate::atmosphere::sky_mean_tint());
    }
    if let Some(size) = texaccum_guest_size {
        crate::object_program_gpu::texaccum_scale(&mut pixel, base.texaccum_stages(), size);
    }
    pixel.fog = fog.uniform();
    pixel.fog_color = color;
    (vertex, pixel)
}

/// One layer's time sample, per material and in compiled pass order.
pub type LayerSamples = HashMap<u16, Vec<Option<LayerConstants>>>;

/// The registers a planned draw sets over its compiled passes: a pass
/// with animated constants at the draw's clock, and a pass whose engine
/// inputs change per draw as the planner resolved it with the draw's
/// inputs (`layer_pass::plan_item`; its program is the load's,
/// [`inputs_reach_constants_only`]). `None` when no pass has either.
pub fn sampled_constants(draw: &crate::layer_pass::LayerDraw) -> Option<Vec<Option<LayerConstants>>> {
    let sampled = |i: &ResolvedImplementation| !i.animated.is_empty() || i.per_draw_inputs;
    if !draw.passes.iter().any(|p| draw.implementation(p).is_some_and(sampled)) {
        return None;
    }
    Some(draw.passes.iter().map(|p| {
        let imp = draw.implementation(p)?;
        sampled(imp).then(|| LayerConstants::from_implementation(imp).with_frames(draw.frames(p)))
    }).collect())
}

/// The stages (bit `n` for stage `n`) of a pass that sample a render
/// target the frame graph hands over (`Stage::samples`): the engine
/// textures `screen_look::bound` resolves to a target or to a slot word
/// that names one, and 18 and 27, which
/// the frame's words send to a target or the default texture; and the
/// view's own colour (5), a copy the pass makes (`WaterSet::make_copy`,
/// the layers' `ColourCopy`). Such a stage
/// is a layered peek (`shaders::psh::PixelOptions::layered`,
/// docs/engine/native-render/stereo-single-pass.md): the view the draw
/// supplies is the target's or the copy's `D2Array` one ([`FogSet::supply`],
/// `snapshot_gpu::ColourCopy::layers`).
pub fn peeked_stages(textures: &[Stage; 4]) -> u8 {
    use crate::screen_look::{Bound, EngineWords, bound};
    textures
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            matches!(s, Stage::Engine(id) if matches!(id, 18 | 27) || matches!(bound(*id, &EngineWords::LAYER), Bound::Target(_) | Bound::Slot(_) | Bound::View))
        })
        .fold(0, |mask, (n, _)| mask | 1 << n)
}

/// The engine texture id each stage of `g` samples that a view supplies
/// ([`FogSet::supply`]); `None` for the others.
pub(crate) fn engine_stages(program: &MaterialProgram) -> [Option<u8>; 4] {
    std::array::from_fn(|n| match program.stages[n] {
        Stage::Engine(id) if program.dims[n].is_some() => Some(id),
        _ => None,
    })
}

/// The views one per-view texture group binds: the lightmap page's, each
/// supplied engine stage's (by stage) and each animated frame stage's, and
/// the Texture Filtering clamp their samplers were made for.
type SuppliedBinds = (Option<wgpu::TextureView>, Vec<(usize, wgpu::TextureView)>, [Option<wgpu::TextureView>; 4], Option<u16>);

struct FogMaterial {
    /// The passes in draw order, a placement's draws with the pass's
    /// rigid program when it compiled one.
    passes: Vec<(Gpu, PassState, Option<Rigid>)>,
    /// Per lightmap page the material's parts use: one texture group per
    /// pass.
    /// A pass that samples an engine texture ([`engine_stages`]) has
    /// none: its group is the view's ([`FogMaterial::supplied`]).
    groups: HashMap<Option<LightmapKey>, Vec<Option<wgpu::BindGroup>>>,
    /// The texture group of each pass that samples an engine texture, by
    /// page and pass, made for the view being drawn ([`FogSet::supply`]).
    /// A pass with animated frames too has one per choice of frame images
    /// (the key's last field, as `frame_groups`').
    supplied: HashMap<(Option<LightmapKey>, usize, [Option<u32>; 4]), wgpu::BindGroup>,
    /// What each of `supplied`'s groups binds, by the same key: the group is
    /// kept while the views it was made from are the ones the next
    /// [`FogSet::supply`] is given, and made again when one differs
    /// (docs/engine/native-render/lighting/dynamic-gpu-memory.md).
    supplied_binds: HashMap<(Option<LightmapKey>, usize, [Option<u32>; 4]), SuppliedBinds>,
    /// Per pass, every image of each stage an animated frame reaches
    /// ([`FogProgram::frames`]), in image order; empty for the others.
    frame_views: Vec<[Vec<wgpu::TextureView>; 4]>,
    /// The texture group of every choice of frame images, by page, pass
    /// and each frame stage's image ([`FogSet::frame_group`]).
    frame_groups: HashMap<(Option<LightmapKey>, usize, [Option<u32>; 4]), wgpu::BindGroup>,
}

/// One page's texture groups ([`FogMaterial::bind`]): each pass's, then
/// each frame group by page, pass and choice of frame images.
type PageGroups = (Vec<Option<wgpu::BindGroup>>, Vec<((Option<LightmapKey>, usize, [Option<u32>; 4]), wgpu::BindGroup)>);

impl FogMaterial {
    /// The passes' texture groups for lightmap page `lightmap` with `page`
    /// bound, and the group of every choice of frame images: `None` when
    /// one does not bind. A pass that samples an engine texture has
    /// neither: its groups are made per view ([`FogSet::supply`]).
    fn bind(&self, device: &wgpu::Device, lightmap: Option<LightmapKey>, page: Option<&wgpu::TextureView>) -> Option<PageGroups> {
        let groups = self
            .passes
            .iter()
            .map(|(g, _, _)| {
                // Made per view: [`FogSet::supply`].
                if engine_stages(&g.program).iter().any(Option::is_some) {
                    return Some(None);
                }
                g.textures(device, page).map(Some)
            })
            .collect::<Option<Vec<_>>>()?;
        // Every choice of frame images, for each pass with frames.
        let mut framed = Vec::new();
        for (n, ((g, _, _), views)) in self.passes.iter().zip(&self.frame_views).enumerate() {
            // A pass with engine textures makes its frame groups per
            // view ([`FogSet::supply`]).
            if views.iter().all(Vec::is_empty) || engine_stages(&g.program).iter().any(Option::is_some) {
                continue;
            }
            let counts = views.each_ref().map(|v| (!v.is_empty()).then_some(v.len() as u32));
            for choice in frame_choices(counts).unwrap_or_default() {
                let chosen = std::array::from_fn(|k| choice[k].and_then(|i| views[k].get(i as usize)));
                framed.push(((lightmap, n, choice), g.textures_framed(device, page, chosen)?));
            }
        }
        Some((groups, framed))
    }
}

/// The most texture groups one pass's frame images make (the product of
/// its frame stages' image counts): `object_program_gpu::MAX_FRAME_IMAGES`.
pub const MAX_FRAME_GROUPS: u32 = crate::object_program_gpu::MAX_FRAME_IMAGES;

/// Every choice of one image per frame stage of `counts`
/// ([`FogProgram::frames`]), `None` at the other stages; `None` when a
/// frame stage has no images or the choices pass [`MAX_FRAME_GROUPS`].
pub fn frame_choices(counts: [Option<u32>; 4]) -> Option<Vec<[Option<u32>; 4]>> {
    let mut total: u32 = 1;
    for c in counts.iter().flatten() {
        if *c == 0 {
            return None;
        }
        total = total.checked_mul(*c).filter(|&t| t <= MAX_FRAME_GROUPS)?;
    }
    let mut out = vec![[None; 4]];
    for (n, c) in counts.iter().enumerate() {
        let Some(c) = *c else { continue };
        out = out.into_iter().flat_map(|choice| (0..c).map(move |i| {
            let mut next = choice;
            next[n] = Some(i);
            next
        })).collect();
    }
    Some(out)
}

impl FogMaterial {
    /// Pass `n`'s texture group for a part on page `lightmap`: the page's
    /// group, or for a pass with animated frames the group of the images
    /// `sample`'s frames select (`layer_pass::frame_image` over each frame
    /// stage's image count). Refused when the pass has frames and the
    /// sample gives none, or a frame binds the rasterizer default texture.
    fn textures<'a>(
        &'a self, groups: &'a [Option<wgpu::BindGroup>], lightmap: Option<LightmapKey>, n: usize,
        sample: Option<&LayerConstants>,
    ) -> Result<&'a wgpu::BindGroup, &'static str> {
        let engine = engine_stages(&self.passes[n].0.program).iter().any(Option::is_some);
        let views = &self.frame_views[n];
        if views.iter().all(Vec::is_empty) {
            if engine {
                return self.supplied.get(&(lightmap, n, [None; 4])).ok_or("a layer pass's engine textures were not supplied for the view");
            }
            return groups.get(n).and_then(Option::as_ref).ok_or("a selected layer pass's textures did not bind");
        }
        let frames = sample.ok_or("a layer pass with animated frames has no sample")?.frames();
        let mut choice = [None; 4];
        for (k, v) in views.iter().enumerate() {
            if v.is_empty() {
                continue;
            }
            let frame = frames[k].ok_or("an animated frame stage has no sampled frame")?;
            choice[k] = Some(
                crate::layer_pass::frame_image(frame, v.len() as u32)
                    .ok_or("an animated frame binds the rasterizer default texture")?,
            );
        }
        if engine {
            return self.supplied.get(&(lightmap, n, choice)).ok_or("a layer pass's engine textures were not supplied for the view");
        }
        self.frame_groups.get(&(lightmap, n, choice)).ok_or("an animated frame's texture group did not bind")
    }
}

/// The fog materials the native pass draws, and each part's index range
/// (the glue's parts list, in the world's draw order).
pub struct FogSet {
    /// Whether a direct layer draw includes passes that blend with the destination.
    pub(crate) draw_blended: bool,
    /// The formats whose pipelines an admission check found made, and
    /// whether they were the multiview ones ([`crate::program::multiview_scope`]).
    ready_formats: HashSet<(wgpu::TextureFormat, wgpu::TextureFormat, wgpu::StencilState, bool)>,
    materials: HashMap<u16, FogMaterial>,
    /// Index range, lightmap page and material for each eligible part.
    parts: HashMap<(Owner, u8), (u32, u32, Option<LightmapKey>, u16)>,
    /// The lightmap page textures the groups bind, by page, for a live
    /// edit's rewrite ([`FogSet::page_textures`]).
    pages: HashMap<LightmapKey, wgpu::Texture>,
    /// A view of each page the per-view groups bind, made once per page
    /// texture ([`FogSet::supply`]).
    page_views: HashMap<LightmapKey, (wgpu::Texture, wgpu::TextureView)>,
    /// The rasterizer data's default texture (`Selection::default_texture`,
    /// image 0), which a stage naming engine texture 18 or 27 samples when
    /// the frame's words choose it ([`crate::screen_look::bound`]): the
    /// draw gives no view for the id then ([`FogSet::supply`]).
    default_view: Option<wgpu::TextureView>,
    /// [`FogSet::default_view`] as a one-layer `D2Array` view, for a stage
    /// 18 or 27 that peeks a target when it has one
    /// ([`peeked_stages`]).
    default_layers: Option<wgpu::TextureView>,
    /// Each offered part the set does not draw, with why
    /// ([`FogSet::refusal`]).
    refusals: HashMap<(Owner, u8), &'static str>,
    /// The Texture Filtering row's clamp
    /// ([`crate::options::texture_filtering_clamp`]) the groups' samplers
    /// were made for ([`FogSet::refilter`]).
    filtering: Option<u16>,
}

impl FogSet {
    /// Whether every pass of `material` only adds light
    /// (`crate::surface_depth::adds_light`) or writes no colour: such a
    /// transparent hides nothing behind it, so it is no surface for the
    /// soft particles. `None` for a material the set does not hold.
    pub(crate) fn adds_light(&self, material: u16) -> Option<bool> {
        let m = self.materials.get(&material)?;
        Some(m.passes.iter().all(|(_, s, _)| s.color_writes.is_empty() || crate::surface_depth::adds_light(s.blend)))
    }

    /// Binds each material's page and frame groups again when the Texture
    /// Filtering row's clamp is not the one they were built with, so a
    /// change of the row reaches the layer's stages at the next draw
    /// (docs/engine/native-render/post/graphics-options.md, "Texture
    /// Filtering"). The pipelines stay; the groups bind the kept pages. A
    /// page whose groups do not bind again keeps the ones it had. The
    /// per-view groups ([`FogSet::supply`]) are kept per view, so their
    /// record is dropped and they are made again at the next one.
    /// Returns whether it bound them again.
    pub(crate) fn refilter(&mut self, device: &wgpu::Device) -> bool {
        let clamp = crate::options::texture_filtering_clamp();
        if clamp == self.filtering {
            return false;
        }
        self.filtering = clamp;
        let pages = &self.pages;
        for m in self.materials.values_mut() {
            // The per-view groups' samplers follow the row too.
            m.supplied_binds.clear();
            let lightmaps: Vec<Option<LightmapKey>> = m.groups.keys().copied().collect();
            for lightmap in lightmaps {
                let page = lightmap.and_then(|k| pages.get(&k)).map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
                if let Some((groups, framed)) = m.bind(device, lightmap, page.as_ref()) {
                    m.groups.insert(lightmap, groups);
                    m.frame_groups.extend(framed);
                }
            }
        }
        true
    }

    /// Gives the set the view an engine stage 18 or 27 binds when the
    /// frame's words choose the default texture: the bitmap bound as a
    /// tag bitmap, not a frame-graph target.
    pub fn set_default_texture(&mut self, view: wgpu::TextureView) {
        self.default_layers = Some(view.texture().create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        }));
        self.default_view = Some(view);
    }

    /// Whether the set can bind the default texture at an engine stage.
    pub fn has_default_texture(&self) -> bool {
        self.default_view.is_some()
    }

    /// Every texture the passes' stages sample as image `image` of
    /// `bitmap`, with the stage and its signed channels, each once.
    pub fn held(&self, bitmap: map::TagId, image: u32) -> Vec<crate::gpu::Held> {
        self.held_stage(Stage::Bitmap { bitmap, image })
    }

    /// Every texture the passes' stages sample as `want`, with the stage
    /// and its signed channels, each once: [`FogSet::held`] for a stage
    /// no tag names (the editor's base maps, `HostStage::BaseMap`).
    pub fn held_stage(&self, want: Stage) -> Vec<crate::gpu::Held> {
        let mut materials: Vec<_> = self.materials.iter().collect();
        materials.sort_by_key(|(m, _)| **m);
        let mut out = Vec::new();
        for (_, m) in materials {
            for (g, _, _) in &m.passes {
                g.held(want, &mut out);
            }
        }
        out
    }

    /// The textures that hold lightmap page `key`.
    pub fn page_textures(&self, key: LightmapKey) -> Vec<wgpu::Texture> {
        self.pages.get(&key).cloned().into_iter().collect()
    }

    /// Uploads `programs` (each material's layer-16 passes in order) for
    /// `parts` (the load's parts list: owner and part, index range,
    /// lightmap page and material, in the world's draw order).
    /// `stage_image` decodes a stage's bitmap image, `lightmap` a page. A
    /// material is kept only when every part of it binds: a part whose
    /// lightmap page does not decode keeps the whole material on the D3D
    /// path, as the world's load.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        parts: Vec<((Owner, u8), (u32, u32, Option<LightmapKey>, u16))>,
        programs: HashMap<u16, Vec<FogProgram>>,
        stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
        lightmap_image: &mut dyn FnMut(LightmapKey) -> Option<Image>,
    ) -> Self {
        Self::with_layered(device, queue, world, parts, programs, stage_image, lightmap_image, &HashMap::new())
    }

    /// [`FogSet::new`] with the stage images that are not 2D (a cube such
    /// as engine texture 1's normalization map, a volume) from `layered`,
    /// as `program::ProgramSet::with_layered` binds layer 3's; the
    /// programs were compiled with their shapes
    /// ([`FogProgram::compile_with_dims`]). A pass with animated frames
    /// ([`FogProgram::frames`]) uploads every image of each frame stage
    /// through `stage_image` and a texture group per choice
    /// ([`frame_choices`]); a frame stage that is not 2D, or an image
    /// that does not decode, leaves the material out.
    #[allow(clippy::too_many_arguments)]
    pub fn with_layered(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World,
        parts: Vec<((Owner, u8), (u32, u32, Option<LightmapKey>, u16))>,
        programs: HashMap<u16, Vec<FogProgram>>,
        stage_image: &mut dyn FnMut(Stage) -> Option<Image>,
        lightmap_image: &mut dyn FnMut(LightmapKey) -> Option<Image>,
        layered: &HashMap<(map::TagId, u32), crate::light_gpu::LayeredImage>,
    ) -> Self {
        let mut images = HashMap::new();
        // Layer 3 may have retained a different set of parts. Use the fog
        // parts to select the placement rows from the shared world.
        let mut placements: HashMap<u16, BTreeMap<u32, ModelRows>> = HashMap::new();
        for &((owner, _), (_, _, _, material)) in &parts {
            if let Owner::Instance(i) = owner
                && let Some(rows) = world.rows(i)
            {
                placements.entry(material).or_default().insert(i, *rows);
            }
        }
        let mut materials = HashMap::new();
        // Why a material in `programs` is not in `materials`.
        let mut left_out: HashMap<u16, &'static str> = HashMap::new();
        'material: for (material, passes) in programs {
            if passes.is_empty() {
                left_out.insert(material, "its material has no fog pass");
                continue;
            }
            let words = passes[0].words;
            if passes.iter().any(|p| p.words != words) {
                left_out.insert(material, "its material's passes disagree on the fog words");
                continue; // not drawn
            }
            let mut gpus = Vec::with_capacity(passes.len());
            let mut frame_views = Vec::with_capacity(passes.len());
            for p in passes {
                let mut program = p.program;
                program.rigid = p.rigid.clone().map(Box::new);
                let Some(g) = crate::program::material_gpu(device, queue, program, stage_image, layered, &mut images) else {
                    left_out.insert(material, "its material's stage image did not upload");
                    continue 'material;
                };
                let mut views: [Vec<wgpu::TextureView>; 4] = Default::default();
                for (n, count) in p.frames.iter().enumerate() {
                    // A frame stage the program does not sample binds nothing.
                    let Some(count) = count.filter(|_| g.program.dims[n].is_some()) else { continue };
                    let Stage::Bitmap { bitmap, .. } = g.program.stages[n] else {
                        left_out.insert(material, "its material's frame stage is not a bitmap");
                        continue 'material;
                    };
                    if g.program.dims[n] != Some(shaders::psh::TextureDim::D2) {
                        left_out.insert(material, "its material's frame stage is not 2D");
                        continue 'material; // a layered frame stage
                    }
                    for i in 0..count {
                        let Some(image) = stage_image(Stage::Bitmap { bitmap, image: i }) else {
                            left_out.insert(material, "its material's frame stage image did not upload");
                            continue 'material;
                        };
                        views[n].push(g.frame_view(device, queue, n, image));
                    }
                }
                if frame_choices(p.frames).is_none() {
                    left_out.insert(material, "its material's frame stages have no frame choice");
                    continue 'material;
                }
                frame_views.push(views);
                // A placement's draws take the rigid program, one holder
                // per pass with its own pipeline keys
                // ([`FogMaterial::passes`]).
                let rigid = placements.get(&material).and_then(|slots| {
                    Rigid::with_slots(device, &g, slots.iter().map(|(&i, rows)| (i, *rows)).collect())
                });
                gpus.push((g, p.state, rigid));
            }
            materials.insert(material, FogMaterial { passes: gpus, groups: HashMap::new(), supplied: HashMap::new(), supplied_binds: HashMap::new(), frame_views, frame_groups: HashMap::new() });
        }
        // A placement part draws only when its material compiled a rigid
        // program for every pass; anything else stays on the D3D path (a
        // material with no placement parts needs none).
        let mut parts: Vec<((Owner, u8), (u32, u32, Option<LightmapKey>, u16))> = parts;
        let mut refusals: HashMap<(Owner, u8), &'static str> = HashMap::new();
        parts.retain(|&(key, (_, _, _, material))| {
            let Some(m) = materials.get(&material) else {
                refusals.insert(key, left_out.get(&material).copied().unwrap_or("its material has no fog program built for it"));
                return false;
            };
            let kept = match key.0 {
                Owner::Cluster(_) => true,
                Owner::Instance(i) => m.passes.iter().all(|(_, _, r)| r.as_ref().and_then(|r| r.offset(i)).is_some()),
            };
            if !kept {
                refusals.insert(key, "its placement has no slot in the material's rigid program");
            }
            kept
        });
        let mut pages: HashMap<LightmapKey, Option<wgpu::TextureView>> = HashMap::new();
        let mut out = Vec::new();
        let mut missing: Vec<u16> = Vec::new();
        let filtering = crate::options::texture_filtering_clamp();
        for (key, (first_index, index_count, lightmap, material)) in parts {
            let Some(m) = materials.get_mut(&material) else { continue };
            if !m.groups.contains_key(&lightmap) {
                let page = match lightmap {
                    Some(k) => pages
                        .entry(k)
                        .or_insert_with(|| lightmap_image(k).map(|i| crate::gpu::texture(device, queue, &i, "native fog lightmap")))
                        .clone(),
                    None => None,
                };
                match m.bind(device, lightmap, page.as_ref()) {
                    Some((groups, framed)) => {
                        m.groups.insert(lightmap, groups);
                        m.frame_groups.extend(framed);
                    }
                    None => {
                        missing.push(material); // a part's page does not bind
                        continue;
                    }
                }
            }
            out.push((key, (first_index, index_count, lightmap, material)));
        }
        for material in &missing {
            materials.remove(material);
        }
        out.retain(|&(key, (_, count, _, mat))| {
            let kept = materials.contains_key(&mat);
            if !kept {
                refusals.insert(key, "its lightmap page or stage textures did not bind");
            } else if count == 0 {
                refusals.insert(key, "it has no indices");
            }
            kept
        });
        let pages = crate::gpu::page_textures_of(&pages);
        Self { draw_blended: true, ready_formats: HashSet::new(), materials, parts: out.into_iter().collect(), pages, page_views: HashMap::new(), default_view: None, default_layers: None, refusals, filtering }
    }

    /// How many materials draw natively.
    pub fn len(&self) -> usize {
        self.materials.len()
    }

    pub fn is_empty(&self) -> bool {
        self.materials.is_empty()
    }

    /// Whether the set draws `part` of `owner` (whatever the shader): the
    /// `prepare_copy` check that every selected part will record.
    pub fn draws_part(&self, owner: Owner, part: u8) -> bool {
        self.parts.get(&(owner, part)).is_some_and(|&(_, count, _, _)| count != 0)
    }

    /// Why `part` of `owner` is not drawn, when the set was offered it
    /// and refused it (the first check that failed).
    pub fn refusal(&self, owner: Owner, part: u8) -> Option<&'static str> {
        self.refusals.get(&(owner, part)).copied()
    }

    /// Makes the texture groups of the passes `selected` draws that
    /// sample engine textures ([`engine_stages`]), each stage's view the
    /// frame graph's for the texture's target (`views`, by engine texture
    /// id), for the draws that follow: a group names the view being
    /// drawn, so this runs before each view's [`FogSet::draws_stencil`].
    /// A stage that peeks a target ([`peeked_stages`]) takes the target's
    /// `D2Array` view (`gfx::external::SampledLevel::layers`). An id with no view binds the default texture
    /// ([`FogSet::set_default_texture`]) when it is 16, 18 or 27, the ids the
    /// frame's words may send to it (`screen_look::bound`; the glue gives
    /// no view then). Refused when another stage's id has no view or a
    /// group does not bind.
    pub fn supply(
        &mut self, device: &wgpu::Device, views: &HashMap<u8, wgpu::TextureView>, selected: &[(Owner, u8)],
    ) -> Result<(), &'static str> {
        let Self { materials, parts, pages, page_views, default_view, default_layers, .. } = self;
        let wanted: std::collections::BTreeSet<u16> =
            selected.iter().filter_map(|k| parts.get(k).map(|&(_, _, _, m)| m)).collect();
        for material in wanted {
            let Some(m) = materials.get_mut(&material) else { continue };
            let pages_used: Vec<Option<LightmapKey>> = m.groups.keys().copied().collect();
            for n in 0..m.passes.len() {
                let stages = engine_stages(&m.passes[n].0.program);
                if stages.iter().all(Option::is_none) {
                    continue;
                }
                let mut supplied = HashMap::new();
                let layered = m.passes[n].0.program.pixel_options.layered;
                for (stage, id) in stages.iter().enumerate() {
                    let Some(id) = id else { continue };
                    let view = match views.get(id) {
                        Some(view) => view,
                        // The default texture in the array the stage's
                        // layout declares, when it peeks a target.
                        None if matches!(id, 16 | 18 | 27) => {
                            let default = if layered & (1 << stage) != 0 { &*default_layers } else { &*default_view };
                            default.as_ref().ok_or("the default texture is not uploaded")?
                        }
                        None => return Err("an engine texture has no frame-graph view"),
                    };
                    supplied.insert(stage, view.clone());
                }
                let mut by_stage: Vec<(usize, wgpu::TextureView)> = supplied.iter().map(|(&k, v)| (k, v.clone())).collect();
                by_stage.sort_by_key(|(k, _)| *k);
                // One group per choice of frame images (one with none).
                let counts = m.frame_views[n].each_ref().map(|v| (!v.is_empty()).then_some(v.len() as u32));
                let choices = frame_choices(counts).ok_or("a pass's frame choices pass the limit")?;
                for &lightmap in &pages_used {
                    let page = match lightmap.and_then(|k| pages.get(&k).map(|t| (k, t))) {
                        Some((k, t)) => Some(match page_views.get(&k) {
                            Some((held, view)) if held == t => view.clone(),
                            _ => {
                                let view = t.create_view(&wgpu::TextureViewDescriptor::default());
                                page_views.insert(k, (t.clone(), view.clone()));
                                view
                            }
                        }),
                        None => None,
                    };
                    for choice in &choices {
                        let chosen = std::array::from_fn(|k| choice[k].and_then(|i| m.frame_views[n][k].get(i as usize)));
                        let key = (lightmap, n, *choice);
                        let binds: SuppliedBinds = (page.clone(), by_stage.clone(), chosen.map(|v| v.cloned()), crate::options::texture_filtering_clamp());
                        // The views are the ones the kept group was made
                        // from: the same group, made nothing.
                        if m.supplied.contains_key(&key) && m.supplied_binds.get(&key) == Some(&binds) {
                            continue;
                        }
                        let group = m.passes[n].0.textures_supplied_framed(device, page.as_ref(), &supplied, chosen)
                            .ok_or("a pass's engine texture group did not bind")?;
                        m.supplied.insert(key, group);
                        m.supplied_binds.insert(key, binds);
                    }
                }
            }
        }
        Ok(())
    }

    /// The frame's uniforms for every pass, with each material's fog
    /// resolved over the device's words (`fogs`, material by material:
    /// `FogWords::resolve` through `native_render::guest_shader::d3d_fog` in the glue) and
    /// its colour (`psh::argb` of `FOGCOLOR`), written through the
    /// submission's upload arena.
    pub fn prepare(
        &self,
        uploads: &mut gfx::ring::EncoderUploads<'_>,
        view: &ViewInputs,
        fogs: &HashMap<u16, (psh::fog::Fog, [f32; 4])>,
    ) {
        self.prepare_layer(uploads, view, fogs, &LayerSamples::new(), None);
    }

    pub(crate) fn prepare_layer(
        &self, uploads: &mut gfx::ring::EncoderUploads<'_>, view: &ViewInputs,
        fogs: &HashMap<u16, (psh::fog::Fog, [f32; 4])>, samples: &LayerSamples,
        texaccum_guest_size: Option<(u32, u32)>,
    ) {
        for (&material, m) in &self.materials {
            let Some((fog, color)) = fogs.get(&material) else { continue };
            for (n, (g, _, rigid)) in m.passes.iter().enumerate() {
                let sample = samples.get(&material).and_then(|p| p.get(n)).and_then(Option::as_ref);
                let (vertex, pixel) = layer_uniforms(sample, &g.program, fog, *color, texaccum_guest_size);
                g.prepare_with(uploads, view, &vertex, &pixel);
                if let Some(r) = rigid {
                    match layer_vertex(sample, &r.program.vertex, &g.program, texaccum_guest_size) {
                        std::borrow::Cow::Owned(v) => r.prepare_sampled(uploads, view, &v),
                        std::borrow::Cow::Borrowed(_) => r.prepare(uploads, view),
                    }
                }
            }
        }
    }

    /// [`FogSet::draw`]'s selection as packets for the D3D pass already
    /// open on these attachments, and [`FogSet::prepare`]'s bytes for what
    /// they read as writes ahead of them
    /// (`gfx::external::ExternalDraws::writes`): one packet per selected
    /// part per pass in reservation order, with the pass's pipeline, its
    /// uniform group (a placement's at its slot's dynamic offset), the
    /// part's texture group, the pass's blend constant, the part's index
    /// range and the whole target as viewport and the player view as scissor. The writes are
    /// the selected materials' blocks (and the selected placements'
    /// slots) only: nothing else is read. `cache` holds the described
    /// pipelines ([`crate::gpu::GpuWorld::fog_draws`]); the pipelines
    /// are made ([`FogSet::pipelines`]). Refused when a pass, group or
    /// fog state is missing, as `draw` records nothing then.
    // wgpu compares and hashes pipelines by their stable handle identity.
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn draws(
        &self,
        cache: &mut HashMap<wgpu::RenderPipeline, std::sync::Arc<gfx::compile::PendingPipeline>>,
        vertices: &wgpu::Buffer,
        indices: &wgpu::Buffer,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        target_size: (u32, u32),
        scissor: gfx::ScissorRect,
        selected: &[(Owner, u8)],
        view: &ViewInputs,
        fogs: &HashMap<u16, (psh::fog::Fog, [f32; 4])>,
        samples: &LayerSamples,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        let off = gfx::state::StencilState::default();
        let mut cull = RunningCull::layer_start();
        self.draws_stencil(cache, vertices, indices, color, depth, target_size, scissor, selected, view, fogs, &off, samples, None, &mut cull)
    }

    /// [`FogSet::draws`] under the device's stencil at the layer call
    /// ([`layer_stencil`]): the pipelines made with its state
    /// ([`FogSet::prepare_pipelines_stencil`]), each packet setting its
    /// reference. `cull` is the device's cull before the first packet, and
    /// after the last as the packets leave it ([`RunningCull`]): a layer
    /// drawn in several runs passes the same one to each.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::mutable_key_type)]
    pub(crate) fn draws_stencil(
        &self,
        cache: &mut HashMap<wgpu::RenderPipeline, std::sync::Arc<gfx::compile::PendingPipeline>>,
        vertices: &wgpu::Buffer,
        indices: &wgpu::Buffer,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        target_size: (u32, u32),
        scissor: gfx::ScissorRect,
        selected: &[(Owner, u8)],
        view: &ViewInputs,
        fogs: &HashMap<u16, (psh::fog::Fog, [f32; 4])>,
        device_stencil: &gfx::state::StencilState,
        samples: &LayerSamples,
        mut culled: Option<LayerSlots<'_>>,
        cull: &mut RunningCull,
    ) -> Result<gfx::external::ExternalDraws, &'static str> {
        use gfx::{BoundGroup, RecordedDraw};
        let stencil = layer_stencil(device_stencil, depth);
        let mut packets = Vec::new();
        // The materials the selection reads, and per material the
        // placements it draws.
        let mut used: BTreeMap<u16, std::collections::BTreeSet<u32>> = BTreeMap::new();
        for &(owner, part) in selected {
            let &(first_index, index_count, lightmap, material) =
                self.parts.get(&(owner, part)).ok_or("a selected fog part did not bind")?;
            if index_count == 0 {
                return Err("a selected fog part draws nothing");
            }
            let end = u64::from(first_index) + u64::from(index_count);
            if end * 4 > indices.size() {
                return Err("a selected fog part reaches past the indices");
            }
            let m = self.materials.get(&material).ok_or("a selected fog material did not bind")?;
            let groups = m.groups.get(&lightmap).ok_or("a selected fog part's textures did not bind")?;
            if !fogs.contains_key(&material) {
                return Err("a selected fog material has no resolved fog");
            }
            let slots = used.entry(material).or_default();
            let slot = match &culled {
                Some(c) => Some(*c.slots.get(&(owner, part)).ok_or("a selected layer part has no cull slot")?),
                None => None,
            };
            // Occludable while every pass's hidden fragments draw nothing:
            // a pass with a polygon offset may draw in front of the depth
            // that hides its bounds.
            let mut occludable = true;
            for (n, (g, state, rigid)) in m.passes.iter().enumerate() {
                let sample = samples.get(&material).and_then(|p| p.get(n)).and_then(Option::as_ref);
                let textures = m.textures(groups, lightmap, n, sample)?;
                // The packets set the stencil reference from the render
                // state: the pass's own stencil's, else the device's.
                let render = gfx::state::RenderState { stencil: state.stencil_under(device_stencil), ..Default::default() };
                let pass_cull = cull.draw(g.program.inherits_cull, state);
                let (shader, pipeline, uniforms, offsets) = match owner {
                    Owner::Instance(n) => {
                        let r = rigid.as_ref().ok_or("a fog placement has no rigid program")?;
                        let offset = r.offset(n).ok_or("a fog placement has no slot")?;
                        let pipeline = r.pipelines.get(color, depth, &stencil, pass_cull).ok_or("a fog pipeline is not made")?;
                        slots.insert(n);
                        (FOG_RIGID_PROGRAM, pipeline, r.uniforms.clone(), vec![offset])
                    }
                    Owner::Cluster(_) => {
                        let pipeline = g.pipelines.get(color, depth, &stencil, pass_cull).ok_or("a fog pipeline is not made")?;
                        (FOG_CLUSTER_PROGRAM, pipeline, g.uniforms.clone(), Vec::new())
                    }
                };
                let key = described_pipeline(shader, color, depth, Some(state), pass_cull, stencil.clone());
                occludable &= state.depth_offset.is_none() && crate::gpu::hidden_draws_nothing(&key);
                let pipeline = cache
                    .entry(pipeline.clone())
                    .or_insert_with(|| gfx::compile::Pending::ready(Some(pipeline.clone())))
                    .clone();
                let mut groups = vec![BoundGroup { index: 0, group: uniforms, offsets }, BoundGroup::new(1, textures.clone())];
                groups.extend(crate::frame_graph::reflections::bound(g.march.as_ref()));
                let packet = match (&culled, slot) {
                    // The slot's own range of the whole index buffer.
                    (Some(c), Some(slot)) => RecordedDraw::prepared_indexed(
                        &key, pipeline, vec![(vertices.clone(), 0, vertices.size())], (indices.clone(), 0, indices.size()),
                        0, groups, &render, target_size, scissor,
                    )
                    .with_indirect(c.early.clone(), slot as u64 * crate::cull_gpu::SLOT_SIZE, 1),
                    _ => RecordedDraw::prepared_indexed(
                        &key,
                        pipeline,
                        vec![(vertices.clone(), 0, vertices.size())],
                        (indices.clone(), u64::from(first_index) * 4, u64::from(index_count) * 4),
                        index_count,
                        groups,
                        &render,
                        target_size,
                        scissor,
                    ),
                };
                packets.push(packet.with_blend_constant(state.blend_constant));
            }
            if let (Some(c), Some(slot)) = (culled.as_mut(), slot) {
                let value = if occludable { crate::cull_gpu::OCCLUDABLE } else { crate::cull_gpu::ORDERED };
                // A part in two runs, or under two values: the frustum's alone.
                let at = &mut c.start[slot];
                *at = if *at == 0 || *at == value { value } else { crate::cull_gpu::ORDERED };
            }
        }
        if packets.is_empty() {
            return Err("fog selection draws nothing");
        }
        let mut writes = Vec::new();
        for (material, slots) in &used {
            let m = &self.materials[material];
            let (fog, color) = &fogs[material];
            for (n, (g, _, rigid)) in m.passes.iter().enumerate() {
                let sample = samples.get(material).and_then(|p| p.get(n)).and_then(Option::as_ref);
                let (vertex, pixel) = layer_uniforms(sample, &g.program, fog, *color, None);
                writes.extend(g.prepare_writes(view, &vertex, &pixel));
                if let Some(r) = rigid {
                    let vertex = sample.map(|s| s.vertex(&r.program.vertex));
                    writes.extend(r.prepare_writes(view, slots.iter().copied(), vertex.as_ref()));
                }
            }
        }
        // Conservative: the programs' alpha tests and kill sources discard.
        Ok(gfx::external::ExternalDraws { ranges: selected.len(), packets, discards: true, writes })
    }

    fn met_culls(&self) -> Vec<Cull> {
        met_culls(self.materials.values().flat_map(|m| m.passes.iter().map(|(g, state, _)| (g, state))))
    }

    /// Makes the pipelines for these target formats (before the pass),
    /// the groups bound again first after a change of the Texture
    /// Filtering row ([`FogSet::refilter`]).
    pub fn pipelines(&mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) {
        self.prepare_pipelines(device, color, depth, PipelineUse::Direct);
    }

    pub(crate) fn prepare_pipelines(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat, usage: PipelineUse,
    ) -> bool {
        self.prepare_pipelines_stencil(device, color, depth, &wgpu::StencilState::default(), usage)
    }

    /// [`FogSet::prepare_pipelines`] with `stencil` (a world layer's,
    /// [`layer_stencil`]) in every pipeline.
    pub(crate) fn prepare_pipelines_stencil(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        stencil: &wgpu::StencilState, usage: PipelineUse,
    ) -> bool {
        // Every draw makes its pipelines first: a change of the Texture
        // Filtering row binds the groups again here.
        self.refilter(device);
        let multiview = crate::program::drawing_multiview();
        if self.ready_formats.contains(&(color, depth, stencil.clone(), multiview)) { return true; }
        let stencil = stencil.clone();
        let met = self.met_culls();
        let mut ready = true;
        for m in self.materials.values_mut() {
            for (g, state, rigid) in &mut m.passes {
                // A pass that inherits the cull draws with any the layer
                // can leave ([`RunningCull`]); one that sets it, its own.
                for cull in pipeline_culls(&g.program, &met) {
                    ready &= g.pipelines.prepare(device, color, depth, Some(state), cull, &stencil, usage);
                    if let Some(r) = rigid {
                        ready &= r.pipelines.prepare(device, color, depth, Some(state), cull, &stencil, usage);
                    }
                }
            }
        }
        // Only an admission check observes the frame boundary. Direct rendering
        // can use a pipeline as soon as the compiler finishes.
        if ready && matches!(usage, PipelineUse::Preflight) {
            self.ready_formats.insert((color, depth, stencil, multiview));
        }
        ready
    }

    /// Records the selected items in reservation order, a pass with
    /// animated frames with the images `samples`' frames select, a pass
    /// that leaves `CULLMODE` unset with the cull the pass before it left
    /// ([`RunningCull`], from the layer's start). A part that cannot draw
    /// (not in the set, a missing pass, pipeline or texture group) is
    /// skipped whole, before any of its passes is recorded, and the parts
    /// after it still draw; [`FogSet::refused`] names each skipped part's
    /// cause. Returns how many parts were recorded.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        selected: &[(Owner, u8)],
        samples: &LayerSamples,
    ) -> usize {
        self.draw_stencil(pass, color, depth, selected, samples, &crate::gpu::PassStencil::default())
    }

    /// The direct draw under the view's stencil. Retail switches the
    /// reference per section at 0x0004d6b5 just before emitting its geometry.
    pub(crate) fn draw_stencil(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        selected: &[(Owner, u8)],
        samples: &LayerSamples,
        stencil: &crate::gpu::PassStencil,
    ) -> usize {
        // The layer starts at its setup's cull ([`RunningCull`]).
        let mut cull = RunningCull::layer_start();
        let mut drawn = 0;
        for &(owner, part) in selected {
            let Ok((range, commands)) = self.part_commands(owner, part, color, depth, samples, &mut cull, &stencil.state, self.draw_blended)
            else { continue };
            if commands.is_empty() {
                continue;
            }
            for c in commands {
                pass.set_pipeline(c.pipeline);
                match c.offset {
                    Some(offset) => pass.set_bind_group(0, c.uniforms, &[offset]),
                    None => pass.set_bind_group(0, c.uniforms, &[]),
                }
                pass.set_bind_group(1, c.textures, &[]);
                // A marching program's layout holds the march's group 2:
                // a host's direct draw has no view copies, so it binds the
                // group whose march finds nothing (retail's cube texel).
                if let Some(march) = c.march {
                    pass.set_bind_group(shaders::psh::ssr::GROUP, march, &[]);
                }
                pass.set_blend_constant(c.state.blend_constant);
                pass.set_stencil_reference(c.state.own_stencil_reference().unwrap_or_else(|| stencil.reference_of(owner)));
                pass.draw_indexed(range.clone(), 0, 0..1);
            }
            drawn += 1;
        }
        drawn
    }

    /// The parts of `selected` that [`FogSet::draw`] skips with these
    /// formats and samples, in selection order, each with its material
    /// (`None` when the set does not hold the part) and why: what a host
    /// names in its stats. The pipelines are made first
    /// ([`FogSet::pipelines`]), as `draw` needs them.
    pub fn refused(
        &self,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        selected: &[(Owner, u8)],
        samples: &LayerSamples,
    ) -> Vec<((Owner, u8), Option<u16>, &'static str)> {
        self.refused_stencil(color, depth, selected, samples, &wgpu::StencilState::default())
    }

    pub(crate) fn refused_stencil(
        &self,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        selected: &[(Owner, u8)],
        samples: &LayerSamples,
        stencil: &wgpu::StencilState,
    ) -> Vec<((Owner, u8), Option<u16>, &'static str)> {
        let mut cull = RunningCull::layer_start();
        selected
            .iter()
            // Report the whole uploaded set, also when the view hides its blended passes.
            .filter_map(|&(owner, part)| match self.part_commands(owner, part, color, depth, samples, &mut cull, stencil, true) {
                Ok(_) => None,
                Err((material, why)) => Some(((owner, part), material, why)),
            })
            .collect()
    }

    /// Every pass's commands for one part, or its material and why it
    /// cannot draw. `cull` advances only for a part that draws: a skipped
    /// part records nothing, so it leaves the device's cull as it was.
    #[allow(clippy::type_complexity)]
    fn part_commands(
        &self,
        owner: Owner,
        part: u8,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        samples: &LayerSamples,
        cull: &mut RunningCull,
        stencil: &wgpu::StencilState,
        draw_blended: bool,
    ) -> Result<(std::ops::Range<u32>, Vec<PassCommand<'_>>), (Option<u16>, &'static str)> {
        let &(first_index, index_count, lightmap, material) =
            self.parts.get(&(owner, part)).ok_or((None, "the part is not in the layer's set"))?;
        let refuse = |why| (Some(material), why);
        if index_count == 0 {
            return Err(refuse("the part draws nothing"));
        }
        let m = self.materials.get(&material).ok_or(refuse("the part's material did not bind"))?;
        let groups = m.groups.get(&lightmap).ok_or(refuse("the part's textures did not bind for its lightmap page"))?;
        let mut running = *cull;
        let mut out = Vec::with_capacity(m.passes.len());
        for (n, (g, state, rigid)) in m.passes.iter().enumerate() {
            // A retained cut-out may inherit the cull mode of a hidden pass.
            let pass_cull = running.draw(g.program.inherits_cull, state);
            if !draw_blended
                && state.blend.is_some_and(|blend| blend.color != wgpu::BlendComponent::REPLACE)
            {
                continue;
            }
            let sample = samples.get(&material).and_then(|p| p.get(n)).and_then(Option::as_ref);
            let textures = m.textures(groups, lightmap, n, sample).map_err(refuse)?;
            let (pipeline, uniforms, offset) = match owner {
                Owner::Instance(i) => {
                    let r = rigid.as_ref().ok_or(refuse("a placement's pass has no rigid program"))?;
                    let offset = r.offset(i).ok_or(refuse("a placement has no uniform slot"))?;
                    let pipeline = r.pipelines.get(color, depth, stencil, pass_cull).ok_or(refuse("a pass's pipeline is not made"))?;
                    (pipeline, &r.uniforms, Some(offset))
                }
                Owner::Cluster(_) => {
                    let pipeline = g.pipelines.get(color, depth, stencil, pass_cull).ok_or(refuse("a pass's pipeline is not made"))?;
                    (pipeline, &g.uniforms, None)
                }
            };
            out.push(PassCommand { pipeline, uniforms, offset, textures, march: g.march.as_ref(), state });
        }
        *cull = running;
        Ok((first_index..first_index + index_count, out))
    }
}

/// One pass's draw of a part ([`FogSet::part_commands`]).
struct PassCommand<'a> {
    pipeline: &'a wgpu::RenderPipeline,
    uniforms: &'a wgpu::BindGroup,
    /// A placement's slot in its rigid program's uniforms.
    offset: Option<u32>,
    textures: &'a wgpu::BindGroup,
    /// The march's group for a program that marches
    /// ([`crate::frame_graph::reflections::no_march`]), else `None`.
    march: Option<&'a wgpu::BindGroup>,
    state: &'a PassState,
}

/// Synthetic scenes shared by the packet tests of this stage and the
/// water's ([`crate::water_gpu`]): no game data.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::program::{compile_pass, compile_pass_rigid, MODEL_ROWS};
    use crate::world::{PartInput, Placement, SectionInput, WorldBuilder};
    use shaders::psh::TextureDim;
    use shaders::vsh::encode::{program, Inst, Operand as O};
    use shaders::vsh::{MacOp, OutReg};
    use wgpu::{TextureFormat as F, TextureUsages as U};

    pub(crate) const SIZE: u32 = 32;

    /// A pass of one implementation draws it for any item; a pass of
    /// several draws the chosen one, and without a choice the layer has
    /// none to check.
    #[test]
    fn each_pass_names_the_implementation_its_draw_binds() {
        use crate::layer_pass::tests::{implementation, material};
        let imp = |n| implementation(n, Default::default(), Vec::new());
        let m = material(16, vec![vec![imp(0)], vec![imp(1), imp(2), imp(3)]], Default::default());
        let chosen = layer_implementations(&m, 16, Some(2)).unwrap();
        assert_eq!(chosen.iter().map(|i| i.index).collect::<Vec<_>>(), vec![0, 3]);
        assert_eq!(layer_implementations(&m, 16, None), None);
        assert_eq!(layer_implementations(&m, 6, Some(2)), None, "no layer-6 pass");
    }

    pub(crate) fn player_viewport(split: bool) -> [f32; 4] {
        // A guest boundary at 10 / 19 of the screen falls between physical texels.
        let rect = if split { (10, 0, 9, 19) } else { (0, 0, 19, 19) };
        gfx::external::external_viewport(rect, (19, 19), (SIZE, SIZE))
    }

    pub(crate) fn assert_split_images(images: &[(Vec<u8>, Vec<u8>)]) {
        assert_eq!(images[0], images[1], "full-view packet and direct draws");
        assert_eq!(images[2], images[3], "split-view packet and direct draws");
        let boundary = 17; // round(32 * 10 / 19)
        let mut covered = [false; 2];
        for (i, (full, split)) in images[0].0.chunks_exact(4).zip(images[2].0.chunks_exact(4)).enumerate() {
            let in_view = i % SIZE as usize >= boundary;
            covered[usize::from(in_view)] |= full.iter().any(|&byte| byte != 0);
            assert_eq!(split, if in_view { full } else { &[0; 4] }, "texel {i}");
        }
        assert_eq!(covered, [true, true], "geometry crosses the split");
    }

    pub(crate) fn look(stage0: Stage) -> PassLook {
        PassLook {
            pass: map::TagId(0xe000_0001),
            implementation: 0,
            vertex_shader: map::TagId(0xe000_0002),
            textures: [stage0, Stage::Empty, Stage::Empty, Stage::Empty],
            stage_states: Vec::new(),
            pixel_shader: shaders::PixelShaderDef::default().to_bytes(),
            vertex_constants: Vec::new(),
            vertex_defaults: Vec::new(),
            per_draw_inputs: false,
        }
    }

    /// `dp4 oPos, v0, c[0..3]; mov oT0, v1`.
    pub(crate) fn cluster_code() -> Vec<u8> {
        let row = |c, mask| Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(false, OutReg::Pos, mask);
        program(&[
            row(0, 8),
            row(1, 4),
            row(2, 2),
            row(3, 1),
            Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
        ])
    }

    /// `r10 = v0 · c[170] + c[171]`, `dph r0.xyz, r10, c[50..52]`, then
    /// `dph oPos, r0, c[0..3]`, `mov oT0, v1`: the rigid classification.
    pub(crate) fn rigid_code() -> Vec<u8> {
        let mut code = vec![
            Inst::mac(MacOp::Mul, Some(O::v(0)), Some(O::c(170)), None).to_temp(10, 0xf),
            Inst::mac(MacOp::Add, Some(O::r(10)), None, Some(O::c(171))).to_temp(10, 0xf),
        ];
        for k in 0..3u8 {
            code.push(Inst::mac(MacOp::Dph, Some(O::r(10)), Some(O::c(MODEL_ROWS as u8 + k)), None).to_temp(0, 8 >> k));
        }
        for k in 0..4u8 {
            code.push(Inst::mac(MacOp::Dph, Some(O::r(0)), Some(O::c(k)), None).to_out(false, OutReg::Pos, 8 >> k));
        }
        code.push(Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf));
        program(&code)
    }

    pub(crate) fn state() -> PassState {
        PassState {
            blend: None,
            blend_constant: wgpu::Color { r: 0.25, g: 0.5, b: 0.75, a: 1.0 },
            color_writes: wgpu::ColorWrites::ALL,
            depth_write: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            primitive: wgpu::PrimitiveState::default(),
            alpha_test: None,
            stencil: None,
            depth_offset: None,
        }
    }

    /// A pass sampling `stage0` at stage 0 with both classifications.
    pub(crate) fn pass(stage0: Stage) -> (FogPass, FogProgram) {
        let look = look(stage0);
        let mut program = compile_pass(&look, &cluster_code(), None).expect("compiles");
        if stage0 != Stage::Empty {
            program.dims[0] = Some(TextureDim::D2);
            program.stages[0] = stage0;
            // A stage on a target is a layered peek, its layout the array
            // (the compile sets this only for a stage with its dims then).
            program.pixel_options.layered |= peeked_stages(&look.textures) & 1;
        }
        let rigid = compile_pass_rigid(&look, None, &rigid_code()).expect("rigid compiles");
        let state = state();
        (
            FogPass { look, state, fog: FogWords::default(), planar: None, frames: [None; 4], inherits_cull: false },
            FogProgram { program, state, words: FogWords::default(), planar: None, rigid: Some(rigid), frames: [None; 4], structure_reads: 0 },
        )
    }

    #[test]
    fn a_layer_sample_reaches_both_uniform_blocks_and_keeps_the_placement_rows() {
        let (_, p) = pass(Stage::Empty);
        let mut imp = crate::engine_states::tests::implementation(Vec::new(), 0);
        let reg = Register { index: 21, value: [3.0, 5.0, 7.0, 9.0], written: 0b1010, origin: tags_material::Origin::Instance };
        imp.vertex_constants.push(reg);
        imp.vertex_defaults.push(Register { index: 7, ..reg });
        let mut def = PixelShaderDef::default();
        def.constant0[2] = 0x8060_4020;
        def.final_constant1 = 0x2244_6688;
        imp.pixel_shader = def.to_bytes();
        let sample = LayerConstants::from_implementation(&imp);
        let color = [0.3, 0.5, 0.7, 1.0];
        let (v, psh) = layer_uniforms(Some(&sample), &p.program, &psh::fog::Fog::OFF, color, None);
        assert_eq!(v.constants[21], [0.0, 5.0, 0.0, 9.0]);
        assert_eq!(v.defaults[7], [0.0, 5.0, 0.0, 9.0]);
        assert_eq!(psh.c0[2], shaders::psh::argb(def.constant0[2]));
        assert_eq!(psh.c1[8], shaders::psh::argb(def.final_constant1));
        assert_eq!(psh.fog_color, color);
        let rigid = sample.vertex(&p.rigid.as_ref().unwrap().vertex);
        let rows = [[2.0; 4], [3.0; 4], [4.0; 4]];
        let placed = crate::program::rigid_vertex(&rigid, &view(), &rows);
        assert_eq!(placed.constants[21], v.constants[21]);
        assert_eq!(placed.constants[MODEL_ROWS..MODEL_ROWS + 3], rows);
        assert_eq!(p.program.vertex.constants[21], [0.0; 4]);
    }

    #[test]
    fn layer_3_uses_the_guest_extent_for_texels_and_final_vertex_lanes() {
        let (_, mut p) = pass(Stage::Engine(3));
        p.program.texaccum_dimensions.push((
            tags_material::EngineVertexConstant { bank: 1, reg: 3, mode: 9, stage: 1, source: 0 },
            0b0010,
        ));
        let mut imp = crate::engine_states::tests::implementation(Vec::new(), 0);
        imp.vertex_constants.push(Register {
            index: 21, written: 0xf, value: [1.0, 2.0, 3.0, 4.0], origin: tags_material::Origin::Instance,
        });
        let sample = LayerConstants::from_implementation(&imp);
        for size in [(640, 480), (320, 240)] {
            let (v, pixel) = layer_uniforms(Some(&sample), &p.program, &psh::fog::Fog::OFF, [0.0; 4], Some(size));
            assert_eq!(v.constants[21], [1.0, size.1 as f32, 3.0, 4.0]);
            assert_eq!(pixel.tex_scale[0], [1.0 / size.0 as f32, 1.0 / size.1 as f32, 1.0, 1.0]);
            let rigid = layer_vertex(Some(&sample), &p.rigid.as_ref().unwrap().vertex, &p.program, Some(size));
            assert_eq!(rigid.constants[21], v.constants[21]);
        }
    }

    /// A cluster (material 0) at x = 10 and a placement of the same
    /// material at x = 12 with identity rows, both facing the camera.
    pub(crate) fn world() -> World {
        let wall = |x: f32| SectionInput {
            positions: vec![[x, 2.0, -2.0], [x, -2.0, -2.0], [x, 2.0, 2.0], [x, -2.0, 2.0]],
            uvs: vec![[0.5; 2]; 4],
            normals: vec![[-1.0, 0.0, 0.0]; 4],
            parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
            ..Default::default()
        };
        let mut b = WorldBuilder::new();
        b.add_section(Owner::Cluster(0), &wall(10.0), &Placement::IDENTITY, None);
        b.add_section(Owner::Instance(5), &wall(12.0), &Placement::IDENTITY, None);
        b.place_rows(5, [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
        b.finish()
    }

    pub(crate) type Parts = Vec<((Owner, u8), (u32, u32, Option<LightmapKey>, u16))>;

    pub(crate) fn parts(world: &World) -> Parts {
        world
            .draws
            .iter()
            .map(|d| ((d.owner, d.part), (d.first_index, d.index_count, d.lightmap, d.material)))
            .collect()
    }

    pub(crate) fn selected() -> Vec<(Owner, u8)> {
        vec![(Owner::Cluster(0), 0), (Owner::Instance(5), 0)]
    }

    pub(crate) fn view() -> ViewInputs {
        let mut constants = [[0.0; 4]; crate::program::VIEW_CONSTANTS];
        constants[..4].copy_from_slice(&[[0.0, -2.0, 0.0, 16.0], [0.0, 0.0, -2.0, 16.0], [0.5, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]]);
        ViewInputs { constants, guest_size: (SIZE, SIZE), size: (SIZE, SIZE), z_scale: 16_777_215.0, eye_view: false, w_clip: None }
    }

    pub(crate) fn fogs() -> HashMap<u16, (psh::fog::Fog, [f32; 4])> {
        [(0, (psh::fog::Fog::OFF, [0.2, 0.4, 0.6, 1.0]))].into()
    }

    /// Renders into fresh targets cleared to transparent and depth 1,
    /// `draw` recording after the clear and the arena's front writes
    /// submitted first; returns the colour and depth texels.
    pub(crate) fn render(
        ctx: &gfx::GfxContext,
        draw: impl FnOnce(&mut wgpu::CommandEncoder, &gfx::ring::SubmissionUploads, &gfx::RenderTarget<'_>),
    ) -> (Vec<u8>, Vec<u8>) {
        let texture = |format| ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None, size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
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
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &dv, stencil_ops: None,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
            }),
            timestamp_writes: gfx::timing::pass_stamps("fog gpu").render(), occlusion_query_set: None, multiview_mask: None,
        }));
        draw(&mut enc, &arena, &target);
        let front = arena.upload_commands(&ctx.queue);
        ctx.queue.submit(front.into_iter().chain([enc.finish()]));
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let read = |t, aspect| gfx::readback::read_texture(ctx, t, aspect, 4, (SIZE, SIZE));
        (read(&color, wgpu::TextureAspect::All), read(&depth, wgpu::TextureAspect::DepthOnly))
    }

    /// The fog's packets with their uniforms written at the front of the
    /// submission draw what `encode_fog` draws on its own pass after
    /// `prepare_fog`'s in-order writes, a cluster and a placement (its
    /// slot's dynamic offset) alike, and write the bytes `prepare` does
    /// for what is drawn.
    #[test]
    fn fog_packets_draw_what_the_fog_pass_draws_with_the_uniforms_written_up_front() {
        use crate::gpu::GpuWorld;
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = world();
        let parts = parts(&world);
        let mut gpu = GpuWorld::new(&ctx.device, &ctx.queue, world, &mut |_| None, &mut |_| None);
        let (_, program) = pass(Stage::Bitmap { bitmap: map::TagId(7), image: 1 });
        let set = FogSet::new(
            &ctx.device, &ctx.queue, gpu.world(), parts, [(0, vec![program])].into(),
            &mut |_| Some(Image::solid([200, 100, 50, 255])), &mut |_| None,
        );
        assert_eq!(set.len(), 1);
        gpu.set_fog(set);
        let (selected, view, fogs) = (selected(), view(), fogs());
        let mut images = Vec::new();
        // Packets first: the uniforms they read are only those written ahead.
        for (packets, split) in [(true, false), (false, false), (true, true), (false, true)] {
            images.push(render(&ctx, |enc, arena, target| {
                let draws = gpu.fog_draws(
                    &ctx.device, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), player_viewport(split),
                    &selected, &view, &fogs, &LayerSamples::new(),
                ).unwrap();
                assert_eq!((draws.ranges, draws.packets.len()), (2, 2), "one pass each, cluster and placement");
                assert_eq!(draws.writes.len(), 2 + 2, "the pass's two blocks, the placement's view prefix and tail");
                if packets {
                    for (buffer, offset, bytes) in &draws.writes {
                        arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
                    }
                    gfx::renderer::encode_pass(enc, target, gfx::Clear::NONE, &draws.packets);
                } else {
                    let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, arena, encoder: enc };
                    gpu.prepare_fog(&mut uploads, &view, &fogs, &LayerSamples::new());
                    assert!(draws.writes.iter().all(|(buffer, ..)| arena.wrote_in_order(buffer)));
                    let recorded = gpu.encode_fog(
                        &ctx.device, enc, target.color, F::Rgba8Unorm, target.depth.unwrap(), F::Depth32Float, (SIZE, SIZE), player_viewport(split), &selected,
                    );
                    assert_eq!(recorded, 2);
                }
            }));
        }
        assert!(images[0].0.iter().any(|&b| b != 0), "the fog drew something");
        assert_split_images(&images);
    }

    /// A part the layer's set cannot draw is skipped, not the layer: the
    /// parts after it draw what they draw without it, the draw counts
    /// only those, and [`FogSet::refused`] names the skipped one. A part
    /// of a material that did not bind is skipped the same way.
    #[test]
    fn a_part_that_cannot_draw_is_skipped_and_the_rest_draw() {
        use crate::gpu::GpuWorld;
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = world();
        // The cluster's part keeps material 0; the placement's names
        // material 9, which has no program and so does not bind.
        let mut parts = parts(&world);
        for (key, (_, _, _, material)) in &mut parts {
            if matches!(key.0, Owner::Instance(_)) {
                *material = 9;
            }
        }
        let mut gpu = GpuWorld::new(&ctx.device, &ctx.queue, world, &mut |_| None, &mut |_| None);
        let (_, program) = pass(Stage::Bitmap { bitmap: map::TagId(7), image: 1 });
        let set = FogSet::new(
            &ctx.device, &ctx.queue, gpu.world(), parts, [(0, vec![program])].into(),
            &mut |_| Some(Image::solid([200, 100, 50, 255])), &mut |_| None,
        );
        gpu.set_layer(15, set);
        let (view, fogs) = (view(), fogs());
        let unknown = (Owner::Cluster(9), 0);
        let cluster = (Owner::Cluster(0), 0);
        let placement = (Owner::Instance(5), 0);
        let draw = |gpu: &mut GpuWorld, selected: &[(Owner, u8)]| {
            let mut recorded = 0;
            let image = render(&ctx, |enc, arena, target| {
                let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, arena, encoder: enc };
                gpu.prepare_layer(15, &mut uploads, &view, &fogs, &LayerSamples::new());
                recorded = gpu.encode_layer(
                    15, &ctx.device, enc, target.color, F::Rgba8Unorm, target.depth.unwrap(), F::Depth32Float,
                    (SIZE, SIZE), selected, &LayerSamples::new(),
                );
            });
            (recorded, image)
        };
        let (alone, want) = draw(&mut gpu, &[cluster]);
        assert_eq!(alone, 1);
        assert!(want.0.iter().any(|&b| b != 0), "the cluster drew");
        let (recorded, got) = draw(&mut gpu, &[unknown, placement, cluster]);
        assert_eq!(recorded, 1, "only the cluster records");
        assert_eq!(got, want, "the skipped parts draw nothing and stop nothing");
        let refused = gpu.layer_refused(
            15, &ctx.device, F::Rgba8Unorm, F::Depth32Float, &[unknown, placement, cluster], &LayerSamples::new(),
        );
        // The placement's material did not bind, so the set holds neither
        // it nor its part.
        assert_eq!(
            refused,
            [
                (unknown, None, "the part is not in the layer's set"),
                (placement, None, "the part is not in the layer's set"),
            ],
        );
        assert!(gpu.layer_refused(15, &ctx.device, F::Rgba8Unorm, F::Depth32Float, &[cluster], &LayerSamples::new()).is_empty());
        let none = gpu.layer_refused(3, &ctx.device, F::Rgba8Unorm, F::Depth32Float, &[cluster], &LayerSamples::new());
        assert_eq!(none, [(cluster, None, "the layer has no set")]);
    }

    /// A world layer's draws take the device's stencil at the layer call:
    /// off as it is, the scene's layer-1 mode 1 (`ALWAYS`, `REPLACE` on
    /// pass, masks `0xff`) as its pipeline state, and only a state that is
    /// on needs the depth's stencil aspect.
    #[test]
    fn a_layers_stencil_is_the_devices_and_needs_a_stencil_aspect_only_when_on() {
        use gfx::state::{CompareFunc, StencilOp, StencilState};
        let off = StencilState::default();
        assert_eq!(layer_stencil(&off, F::Depth32Float), wgpu::StencilState::default());
        assert!(!stencil_writes(&off), "the test off writes nothing");
        let mode1 = crate::object_state::structure_stencil(0);
        let state = layer_stencil(&mode1, F::Depth24PlusStencil8);
        assert_eq!((state.read_mask, state.write_mask), (0xff, 0xff));
        for face in [state.front, state.back] {
            assert_eq!(face.compare, wgpu::CompareFunction::Always);
            assert_eq!((face.fail_op, face.depth_fail_op, face.pass_op), (
                wgpu::StencilOperation::Keep, wgpu::StencilOperation::Keep, wgpu::StencilOperation::Replace,
            ));
        }
        assert!(stencil_writes(&mode1), "mode 1 writes its reference on pass");
        assert_eq!(layer_stencil(&mode1, F::Depth32Float), wgpu::StencilState::default(), "no stencil aspect: the test off, as on D3D");
        let test_only = StencilState { enable: true, func: CompareFunc::Equal, reference: 3, ..off };
        assert_eq!(layer_stencil(&test_only, F::Depth24PlusStencil8).front.compare, wgpu::CompareFunction::Equal);
        assert!(!stencil_writes(&test_only), "a test that keeps every value writes nothing");
        assert!(!stencil_writes(&StencilState { write_mask: 0, pass: StencilOp::Replace, ..test_only }), "no write mask");
    }

    /// A layer's packets under a stencil that writes draw the colour they
    /// draw with the stencil off and leave the reference in the stencil
    /// of what they cover, and nothing elsewhere; without a stencil
    /// aspect they are refused.
    #[test]
    fn layer_packets_under_the_devices_stencil_write_its_reference_where_they_draw() {
        use crate::gpu::GpuWorld;
        use gfx::state::StencilState;
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = world();
        let parts = parts(&world);
        let mut gpu = GpuWorld::new(&ctx.device, &ctx.queue, world, &mut |_| None, &mut |_| None);
        let (_, program) = pass(Stage::Bitmap { bitmap: map::TagId(7), image: 1 });
        let set = FogSet::new(
            &ctx.device, &ctx.queue, gpu.world(), parts, [(0, vec![program])].into(),
            &mut |_| Some(Image::solid([200, 100, 50, 255])), &mut |_| None,
        );
        gpu.set_layer(1, set);
        let (selected, view, fogs) = (selected(), view(), fogs());
        let marking = StencilState { reference: 0x80, ..crate::object_state::structure_stencil(0) };
        assert!(
            gpu.layer_draws(1, &ctx.device, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), &selected, &view, &fogs, &marking, &LayerSamples::new()).is_ok(),
            "no stencil aspect: drawn with the test off, as on D3D"
        );
        let depth_format = F::Depth24PlusStencil8;
        let mut out = Vec::new();
        for stencil in [StencilState::default(), marking] {
            let texture = |format| ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: None, size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
                mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
                usage: U::RENDER_ATTACHMENT | U::COPY_SRC, view_formats: &[],
            });
            let (color, depth) = (texture(F::Rgba8Unorm), texture(depth_format));
            let (cv, dv) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
            let target = gfx::RenderTarget {
                color: &cv, color_format: F::Rgba8Unorm, depth: Some(&dv), depth_format: Some(depth_format),
                size: (SIZE, SIZE), samples: 1,
            };
            let draws = gpu
                .layer_draws(1, &ctx.device, F::Rgba8Unorm, depth_format, (SIZE, SIZE), &selected, &view, &fogs, &stencil, &LayerSamples::new())
                .expect("the layer draws under the device's stencil");
            assert_eq!((draws.ranges, draws.packets.len()), (2, 2), "one pass each, cluster and placement");
            let arena = gfx::ring::UploadPool::default().begin();
            let mut enc = ctx.device.create_command_encoder(&Default::default());
            for (buffer, offset, bytes) in &draws.writes {
                arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
            }
            gfx::renderer::encode_pass(&mut enc, &target, gfx::Clear::all([0.0; 4]), &draws.packets);
            let front = arena.upload_commands(&ctx.queue);
            ctx.queue.submit(front.into_iter().chain([enc.finish()]));
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let colour = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
            let marks = gfx::readback::read_texture(&ctx, &depth, wgpu::TextureAspect::StencilOnly, 1, (SIZE, SIZE));
            out.push((colour, marks));
        }
        let [(plain, unmarked), (colour, marks)] = <[_; 2]>::try_from(out).unwrap();
        assert!(plain.iter().any(|&b| b != 0), "the layer drew something");
        assert_eq!(plain, colour, "the stencil changes no colour");
        assert!(unmarked.iter().all(|&s| s == 0), "the test off writes no stencil");
        for (texel, &mark) in marks.iter().enumerate() {
            let drawn = colour[texel * 4..texel * 4 + 4] != [0; 4];
            assert_eq!(mark, if drawn { 0x80 } else { 0 }, "texel {texel}: the reference where drawn, zero elsewhere");
        }
    }

    #[test]
    fn direct_layer_1_writes_the_section_reference_where_the_pass_draws() {
        use crate::gpu::{GpuWorld, PassStencil};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = world();
        let parts = parts(&world);
        let mut gpu = GpuWorld::new(&ctx.device, &ctx.queue, world, &mut |_| None, &mut |_| None);
        let (_, program) = pass(Stage::Bitmap { bitmap: map::TagId(7), image: 1 });
        let set = FogSet::new(
            &ctx.device, &ctx.queue, gpu.world(), parts, [(0, vec![program])].into(),
            &mut |_| Some(Image::solid([200, 100, 50, 255])), &mut |_| None,
        );
        gpu.set_layer(1, set);
        let texture = |format| ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None, size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
            usage: U::RENDER_ATTACHMENT | U::COPY_SRC, view_formats: &[],
        });
        let format = F::Depth24PlusStencil8;
        let (color, depth) = (texture(F::Rgba8Unorm), texture(format));
        let target = gfx::RenderTarget {
            color: &color.create_view(&Default::default()), color_format: F::Rgba8Unorm,
            depth: Some(&depth.create_view(&Default::default())), depth_format: Some(format),
            size: (SIZE, SIZE), samples: 1,
        };
        let mut stencil = PassStencil::from_device(&crate::object_state::structure_stencil(0), format);
        stencil.marked.push(Owner::Instance(5));
        let samples = LayerSamples::new();
        // Clear to a third value so writing zero is distinguishable from keeping it.
        for (owner, reference) in [(Owner::Cluster(0), 0), (Owner::Instance(5), 0xff)] {
            let selected = [(owner, 0)];
            let arena = gfx::ring::UploadPool::default().begin();
            let mut enc = ctx.device.create_command_encoder(&Default::default());
            let clear = gfx::Clear { stencil: Some(0x55), ..gfx::Clear::all([0.0; 4]) };
            gfx::renderer::encode_pass(&mut enc, &target, clear, &[]);
            let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, arena: &arena, encoder: &mut enc };
            gpu.prepare_layer(1, &mut uploads, &view(), &fogs(), &samples);
            assert_eq!(gpu.encode_layer_stencil(1, &ctx.device, &mut enc, target.color, target.color_format,
                target.depth.unwrap(), format, target.size, &selected, &samples, &stencil), 1);
            assert!(gpu.layer_refused_stencil(1, &ctx.device, target.color_format, format, &selected, &samples, &stencil).is_empty());
            let front = arena.upload_commands(&ctx.queue);
            ctx.queue.submit(front.into_iter().chain([enc.finish()]));
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let rgba = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, target.size);
            let marks = gfx::readback::read_texture(&ctx, &depth, wgpu::TextureAspect::StencilOnly, 1, target.size);
            assert!(marks.contains(&reference) && marks.contains(&0x55), "{owner:?} covers part of the target");
            for (pixel, mark) in rgba.chunks_exact(4).zip(marks) {
                assert_eq!(mark, if pixel == [0; 4] { 0x55 } else { reference });
            }
        }
    }

    /// A marching pass (the marched layer's cube reflections, a water
    /// pool's image) has the march's group 2 in its pipeline layout; a
    /// host's direct draw (Studio's level view) binds the group whose
    /// march finds nothing, or wgpu refuses the draw ("expects a
    /// BindGroup to be set at index 2").
    #[test]
    fn a_direct_draw_of_a_marching_pass_binds_the_march_group() {
        use crate::gpu::{GpuWorld, PassStencil};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = world();
        let parts = parts(&world);
        let mut gpu = GpuWorld::new(&ctx.device, &ctx.queue, world, &mut |_| None, &mut |_| None);
        let (_, mut program) = pass(Stage::Bitmap { bitmap: map::TagId(7), image: 1 });
        // The bit alone decides the layout (`reflections::marches`); the
        // program's text need not read the group for the layout to hold it.
        program.program.pixel_options.ssr_pool = 0b10;
        assert!(crate::frame_graph::reflections::marches(&program.program));
        let layer = crate::frame_graph::reflections::LAYER;
        let set = FogSet::new(
            &ctx.device, &ctx.queue, gpu.world(), parts, [(0, vec![program])].into(),
            &mut |_| Some(Image::solid([200, 100, 50, 255])), &mut |_| None,
        );
        gpu.set_layer(layer, set);
        let texture = |format| ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None, size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
            usage: U::RENDER_ATTACHMENT | U::COPY_SRC, view_formats: &[],
        });
        let (color, depth) = (texture(F::Rgba8Unorm), texture(F::Depth24PlusStencil8));
        let (color_view, depth_view) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
        let samples = LayerSamples::new();
        let selected = [(Owner::Cluster(0), 0), (Owner::Instance(5), 0)];
        let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let arena = gfx::ring::UploadPool::default().begin();
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        // The layer's pass loads its targets: clear depth to 1 first, or the
        // zeroed depth fails every draw's test.
        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view, depth_slice: None, resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
            }),
            timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
        }));
        let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, arena: &arena, encoder: &mut enc };
        gpu.prepare_layer(layer, &mut uploads, &view(), &fogs(), &samples);
        assert_eq!(gpu.encode_layer_stencil(layer, &ctx.device, &mut enc, &color_view, F::Rgba8Unorm,
            &depth_view, F::Depth24PlusStencil8, (SIZE, SIZE), &selected, &samples, &PassStencil::default()), 2);
        let front = arena.upload_commands(&ctx.queue);
        ctx.queue.submit(front.into_iter().chain([enc.finish()]));
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let error = pollster::block_on(scope.pop());
        assert!(error.is_none(), "the direct draw validates: {error:?}");
        let rgba = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
        assert!(rgba.chunks_exact(4).any(|p| p != [0; 4]), "the pass drew");
    }

    #[test]
    fn fog_packets_refuse_a_selection_the_pass_would_not_record() {
        use crate::gpu::GpuWorld;
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = world();
        let parts = parts(&world);
        let mut gpu = GpuWorld::new(&ctx.device, &ctx.queue, world, &mut |_| None, &mut |_| None);
        let (_, program) = pass(Stage::Bitmap { bitmap: map::TagId(7), image: 1 });
        let set = FogSet::new(
            &ctx.device, &ctx.queue, gpu.world(), parts, [(0, vec![program])].into(),
            &mut |_| Some(Image::solid([1; 4])), &mut |_| None,
        );
        gpu.set_fog(set);
        let (view, fogs) = (view(), fogs());
        let draws = |gpu: &mut GpuWorld, selected: &[(Owner, u8)], fogs: &HashMap<u16, (psh::fog::Fog, [f32; 4])>| {
            gpu.fog_draws(
                &ctx.device, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), player_viewport(false),
                selected, &view, fogs, &LayerSamples::new(),
            )
        };
        assert!(draws(&mut gpu, &selected(), &fogs).is_ok());
        assert!(draws(&mut gpu, &[(Owner::Cluster(9), 0)], &fogs).is_err(), "a part the set does not hold");
        assert!(draws(&mut gpu, &[], &fogs).is_err(), "nothing to draw");
        assert!(draws(&mut gpu, &selected(), &HashMap::new()).is_err(), "a material with no resolved fog");
    }

    /// A host stage (the editor's base look, `crate::base_look`) binds the
    /// image the host's lookup gives, as a bitmap stage binds its own.
    #[test]
    fn a_host_stage_binds_the_hosts_image() {
        use crate::look::HostStage;
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = world();
        let (_, program) = pass(Stage::Host(HostStage::BaseMap(0)));
        let set = FogSet::new(
            &ctx.device, &ctx.queue, &world, parts(&world), [(0, vec![program.clone()])].into(),
            &mut |s| matches!(s, Stage::Host(HostStage::BaseMap(0))).then(|| Image::solid([9; 4])), &mut |_| None,
        );
        assert_eq!(set.len(), 1, "the host's image binds");
        assert_eq!(set.held_stage(Stage::Host(HostStage::BaseMap(0))).len(), 1);
        let set = FogSet::new(&ctx.device, &ctx.queue, &world, parts(&world), [(0, vec![program])].into(), &mut |_| None, &mut |_| None);
        assert!(set.is_empty(), "without it the material does not bind");
    }

    /// A layer's packets draw an inheriting pass with the cull the pass
    /// before it left: first in the layer the start (CW, the front
    /// culled), then after a pass that sets CCW (the back culled), across
    /// items as within one, and across a layer's runs.
    #[test]
    fn an_inheriting_pass_packet_draws_the_running_cull() {
        use crate::gpu::GpuWorld;
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = world();
        let parts = parts(&world);
        let mut gpu = GpuWorld::new(&ctx.device, &ctx.queue, world, &mut |_| None, &mut |_| None);
        let (_, mut inherits) = pass(Stage::Empty);
        inherits.program.inherits_cull = true;
        (inherits.state.primitive.cull_mode, inherits.state.primitive.front_face) = layer_cull_primitive();
        let (_, mut ccw) = pass(Stage::Empty);
        (ccw.state.primitive.cull_mode, ccw.state.primitive.front_face) = (Some(wgpu::Face::Back), wgpu::FrontFace::Cw);
        let set = FogSet::new(
            &ctx.device, &ctx.queue, gpu.world(), parts, [(0, vec![inherits, ccw])].into(), &mut |_| None, &mut |_| None,
        );
        assert_eq!(set.len(), 1);
        gpu.set_layer(15, set);
        let (selected, view, fogs) = (selected(), view(), fogs());
        let off = gfx::state::StencilState::default();
        let culls = |draws: &gfx::external::ExternalDraws| -> Vec<&'static str> {
            draws.packets.iter().map(|p| {
                let d = p.describe();
                if d.contains("cull_mode: Some(Front)") { "front" } else if d.contains("cull_mode: Some(Back)") { "back" } else { "none" }
            }).collect()
        };
        let draws = gpu
            .layer_draws(15, &ctx.device, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), &selected, &view, &fogs, &off, &LayerSamples::new())
            .expect("every cull an inheriting pass meets has its pipeline");
        assert_eq!(culls(&draws), ["front", "back", "back", "back"], "the start, its own, then CCW's from the item before");
        // A second run of the layer continues from the first's.
        let mut cull = RunningCull::layer_start();
        let first = gpu
            .layer_draws_from(15, &ctx.device, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), &selected[..1], &view, &fogs, &off, &LayerSamples::new(), &HashMap::new(), &mut cull)
            .unwrap();
        assert_eq!(culls(&first), ["front", "back"]);
        let second = gpu
            .layer_draws_from(15, &ctx.device, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE), &selected[1..], &view, &fogs, &off, &LayerSamples::new(), &HashMap::new(), &mut cull)
            .unwrap();
        assert_eq!(culls(&second), ["back", "back"]);
    }
}

/// Which implementation a layer's pass draws and what cull a pass that
/// leaves `CULLMODE` unset takes: synthetic materials, no game data.
#[cfg(test)]
mod selection_tests {
    use super::*;
    use crate::engine_states::tests::implementation;
    use map::TagId;
    use tags_material::{EngineInputs, ResolvedImplementation, ResolvedLayer, ResolvedPass};

    const ALPHA_BLEND_ENABLE: u32 = 59;
    const Z_WRITE_ENABLE: u32 = 64;
    const CULL_MODE: u32 = 147;
    const CW: u32 = 0x900;
    const CCW: u32 = 0x901;

    fn state(canonical: u32, value: u32) -> RenderStateValue {
        let table = RenderStateTable::for_build(HALO2_BUILD);
        RenderStateValue { state: table.canonical_to_guest(canonical).expect("a 5849 slot") as u8, value }
    }

    /// Implementation `index` with its own final combiner, blending and
    /// depth write off, and `extra` states after them.
    fn imp(index: usize, extra: &[RenderStateValue]) -> ResolvedImplementation {
        let mut i = implementation(vec![state(ALPHA_BLEND_ENABLE, 0), state(Z_WRITE_ENABLE, 0)], 0);
        i.index = index;
        i.pixel_shader = PixelShaderDef::default().with_default_final_combiner(false, false).to_bytes();
        i.render_states.extend_from_slice(extra);
        i
    }

    /// A material whose `layer` has one pass per entry, each with the
    /// implementations given.
    fn material(layer: usize, passes: Vec<Vec<ResolvedImplementation>>) -> Material {
        Material {
            shader: TagId(0xe000_0001),
            template: TagId(0xe000_0002),
            inputs: EngineInputs::default(),
            layers: vec![ResolvedLayer {
                lod: 0,
                layer,
                passes: passes
                    .into_iter()
                    .enumerate()
                    .map(|(index, implementations)| ResolvedPass { index, pass: TagId(0xe000_0200 + index as u32), implementations })
                    .collect(),
            }],
        }
    }

    fn four(extra: &[RenderStateValue]) -> Vec<ResolvedImplementation> {
        (0..4).map(|i| imp(i, extra)).collect()
    }

    const FRONT: Option<wgpu::Face> = Some(wgpu::Face::Front);

    #[test]
    fn planar_pass_samples_the_current_views_combiner_constants() {
        use scene_extract::layout::layer_inputs::{FADE, MATERIAL, ONE};
        use scene_extract::testing::Mem;
        use tags_material::{VectorBinding, VectorTarget};

        let mut i = imp(0, &[state(CULL_MODE, CW)]);
        i.per_draw_inputs = true;
        i.pixel_constants_from_engine = true;
        i.input_reads.scalars = (1 << 35) | (1 << 36);
        i.input_reads.vectors = 1 << 31;
        let binding = |source, slot, mask| VectorBinding {
            source, target: VectorTarget::Pixel { c1: false, slot, mask, half: false, transform: 0 },
        };
        i.vector_bindings.push(binding(31, 0, 0x00ff_ffff));
        i.scalar_bindings.extend([binding(35, 0, 0xff00_0000), binding(36, 1, 0xff00_0000)]);
        let mut unsupported = i.clone();
        unsupported.input_reads.ints = 1;
        assert!(layer_passes(&material(16, vec![vec![unsupported]]), 16).is_err());
        let mat = material(16, vec![vec![i]]);
        let pass = layer_passes(&mat, 16).unwrap().remove(0);
        let program = FogProgram::compile(&pass, &super::tests::cluster_code()).unwrap();
        let mut mem = Mem::default();
        mem.f(ONE, 1.0);
        mem.f(FADE, 0.25);
        mem.f(MATERIAL + 0x90, 0.5);
        for (n, value) in [1.0, 0.5, 0.0].into_iter().enumerate() {
            mem.f(MATERIAL + 0x84 + 4 * n as u32, value);
        }
        let sample = |mem: &Mem| program.planar.as_ref().unwrap()
            .sample(&program.program.pixel, &PlanarInputs::read(mem).unwrap());
        assert_eq!(sample(&mem).c0[0], psh::argb(0x60ff_8000));
        assert_eq!(sample(&mem).c0[1][3], psh::argb(0x2000_0000)[3]);
        mem.f(FADE, 1.0);
        assert_eq!(sample(&mem).c0[0], psh::argb(0x00ff_8000));
        mem.0.remove(&ONE);
        assert!(PlanarInputs::read(&mem).is_none());
    }

    #[test]
    fn water_binds_both_images_of_the_supplied_rasterizer_bitmap() {
        use tags_material::{StageTexture, TextureSource};
        let mut pass = imp(0, &[state(CULL_MODE, CW)]);
        for (slot, id) in [14, 15].into_iter().enumerate() {
            pass.textures[slot] = Some(StageTexture { source: TextureSource::Engine(id), size: None, stage_size: None });
        }
        let water = material(6, vec![vec![pass]]);
        let bitmap = TagId(42);
        let passes = crate::water_gpu::water_passes(&water, Some(bitmap)).unwrap();
        assert_eq!(passes[0].look.textures[0], Stage::Bitmap { bitmap, image: 0 });
        assert_eq!(passes[0].look.textures[1], Stage::Bitmap { bitmap, image: 1 });
        assert!(crate::water_gpu::water_passes(&water, None).is_err());
    }

    #[test]
    fn a_layer_pass_draws_its_polygon_offset_in_its_fragments() {
        use gfx::state::RenderStateType as R;
        let table = RenderStateTable::for_build(HALO2_BUILD);
        let slot = |t: R| {
            (0..=255u8).find(|&s| R::from_guest_index(&table, u32::from(s)) == Some(t)).expect("a 5849 slot")
        };
        let word = |t: R, value: u32| RenderStateValue { state: slot(t), value };
        let pass = imp(0, &[
            state(CULL_MODE, CW),
            word(R::SolidOffsetEnable, 1),
            word(R::PolygonOffsetZOffset, (-8.0f32).to_bits()),
            word(R::PolygonOffsetZSlopeScale, 1.0f32.to_bits()),
        ]);
        let pass = layer_passes(&material(16, vec![vec![pass]]), 16).unwrap().remove(0);
        assert_eq!(pass.state.depth_offset, Some(crate::pass_state::DepthOffset { units: -8.0, slope: 1.0 }));
        let program = FogProgram::compile(&pass, &super::tests::cluster_code()).unwrap();
        assert_eq!((program.program.pixel.depth[1], program.program.pixel.depth[2]), (-8.0, 1.0));
        let plain = layer_passes(&material(16, vec![vec![imp(0, &[state(CULL_MODE, CW)])]]), 16).unwrap().remove(0);
        let plain = FogProgram::compile(&plain, &super::tests::cluster_code()).unwrap();
        assert_eq!((plain.program.pixel.depth[1], plain.program.pixel.depth[2]), (0.0, 0.0));
    }

    /// A world layer's pass whose engine inputs reach only its registers
    /// (Beaver Creek's `bc_carve`: layer 2's `overlay` pass, an engine
    /// attribute default `v[10]`) compiles once at the load, as the
    /// planner samples it (`sampled_layer_passes`): each draw's registers
    /// are its sample. One whose integer input selects its fragments, or
    /// whose inputs drive a state, changes its program per draw and is
    /// refused by name.
    #[test]
    fn a_layer_pass_whose_inputs_reach_only_its_registers_compiles_at_the_load() {
        use tags_material::Origin;
        let mut pass = imp(0, &[state(CULL_MODE, CW)]);
        pass.per_draw_inputs = true;
        pass.input_reads.scalars = 1 << 40;
        pass.vertex_defaults.push(Register { index: 10, value: [0.0; 4], written: 0xf, origin: Origin::Engine });
        let sel = Selection::default();
        let sampled = |i: ResolvedImplementation| sampled_layer_passes(&material(2, vec![vec![i]]), 2, sel, &[]).unwrap().remove(0);
        let once = sampled(pass.clone());
        assert!(!once.look.per_draw_inputs);
        FogProgram::compile(&once, &super::tests::cluster_code()).unwrap();
        let unsampled = layer_passes(&material(2, vec![vec![pass.clone()]]), 2).unwrap().remove(0);
        assert!(unsampled.look.per_draw_inputs, "a caller that does not sample per draw keeps the refusal");
        assert!(inputs_reach_constants_only(&pass));
        let mut variant = pass.clone();
        variant.input_reads.ints = 1 << 0;
        assert!(!inputs_reach_constants_only(&variant));
        let refused = sampled(variant);
        assert!(refused.look.per_draw_inputs);
        assert_eq!(FogProgram::compile(&refused, &super::tests::cluster_code()).unwrap_err(), "per-draw engine inputs");
        let mut own = pass.clone();
        own.input_reads.ints = tags_material::INSTANCE_INTS;
        assert!(inputs_reach_constants_only(&own), "the instance's integers 4 and 5 do not change per draw");
        let mut driven = pass;
        driven.engine_stage_states.push(tags::shader::ExternalBinding { bytes: [0; 4] });
        assert!(!inputs_reach_constants_only(&driven));
    }

    #[test]
    fn fog_ignores_an_unbound_input_and_retains_dynamic_bindings() {
        use tags_material::{VectorBinding, VectorTarget};

        let mut pass = imp(0, &[state(CULL_MODE, CW)]);
        pass.per_draw_inputs = true;
        pass.input_reads.vectors = 1;
        let resolve = |i| layer_passes(&material(16, vec![vec![i]]), 16);
        let static_pass = resolve(pass.clone()).unwrap().remove(0);
        assert!(!static_pass.look.per_draw_inputs);
        assert!(static_pass.planar.is_none());

        pass.input_reads.vectors = 1 << 31;
        pass.pixel_constants_from_engine = true;
        pass.vector_bindings.push(VectorBinding {
            source: 31,
            target: VectorTarget::Pixel { c1: false, slot: 0, mask: 0x00ff_ffff, half: false, transform: 0 },
        });
        assert!(resolve(pass.clone()).unwrap()[0].planar.is_some());
        pass.variant = true;
        assert!(resolve(pass).is_err());
    }

    #[test]
    fn a_pass_with_four_implementations_draws_the_one_selected() {
        let m = material(16, vec![four(&[state(CULL_MODE, CW)])]);
        assert_eq!(layer_passes(&m, 16).unwrap_err(), FogRefusal::Implementations { pass: 0, count: 4 });
        for wanted in 0..4 {
            let sel = Selection { implementation: Some(wanted), rasterizer: None, normalization: None, targets: false, ..Selection::default() };
            let passes = layer_passes_selected(&m, 16, sel).expect("the selected implementation fits");
            assert_eq!(passes.len(), 1);
            assert_eq!(passes[0].look.implementation, wanted, "the look is the selected implementation's");
        }
        let past = Selection { implementation: Some(4), rasterizer: None, normalization: None, targets: false, ..Selection::default() };
        assert_eq!(layer_passes_selected(&m, 16, past).unwrap_err(), FogRefusal::Implementations { pass: 0, count: 4 });
        assert!(layer_has_choice(&m, 16));
        assert!(!layer_has_choice(&m, 7), "another layer has no pass");
    }

    #[test]
    fn a_pass_with_one_implementation_ignores_the_selection() {
        let m = material(16, vec![vec![imp(0, &[state(CULL_MODE, CW)])], four(&[state(CULL_MODE, CW)])]);
        let sel = Selection { implementation: Some(2), rasterizer: None, normalization: None, targets: false, ..Selection::default() };
        let passes = layer_passes_selected(&m, 16, sel).unwrap();
        let chosen: Vec<_> = passes.iter().map(|p| p.look.implementation).collect();
        assert_eq!(chosen, vec![0, 2], "the single takes 0, the other the selection");
        let only = material(16, vec![vec![imp(0, &[state(CULL_MODE, CW)])]]);
        assert!(layer_passes(&only, 16).is_ok());
        assert!(!layer_has_choice(&only, 16));
    }

    /// A pass that leaves `CULLMODE` unset is kept, marked as inheriting
    /// it, its own state the layer's start; a pass that sets it keeps its
    /// own.
    #[test]
    fn an_unset_cull_is_kept_and_marked_as_inherited() {
        let m = material(1, vec![vec![imp(0, &[])]]);
        let passes = layer_passes(&m, 1).expect("an unset cull is drawn");
        assert!(passes[0].inherits_cull);
        // `CULLMODE` CW with `FRONTFACE` CW culls the front face of the
        // primitive state (`gfx::translate::primitive_state`), where
        // `RenderState`'s own default (CCW) culls the back.
        assert_eq!(passes[0].state.primitive.cull_mode, FRONT);
        assert_eq!(passes[0].state.primitive.front_face, wgpu::FrontFace::Cw);
        let program = FogProgram::compile(&passes[0], &super::tests::cluster_code()).unwrap();
        assert!(program.program.inherits_cull, "the set draws it with the running cull");
        let own = material(1, vec![vec![imp(0, &[state(CULL_MODE, 0)])]]);
        let kept = layer_passes(&own, 1).unwrap();
        assert!(!kept[0].inherits_cull);
        assert_eq!(kept[0].state.primitive.cull_mode, None);
    }

    /// An inheriting pass after a pass that sets `CULLMODE` CCW draws
    /// CCW (culling the back with `FRONTFACE` CW); first in the layer it
    /// draws the layer's start, CW (culling the front).
    #[test]
    fn an_inheriting_pass_draws_the_cull_the_pass_before_it_left() {
        const BACK: Option<wgpu::Face> = Some(wgpu::Face::Back);
        let m = material(1, vec![vec![imp(0, &[state(CULL_MODE, CCW)])], vec![imp(0, &[])]]);
        let passes = layer_passes(&m, 1).unwrap();
        assert!(!passes[0].inherits_cull && passes[1].inherits_cull);
        assert_eq!((passes[0].state.primitive.cull_mode, passes[0].state.primitive.front_face), (BACK, wgpu::FrontFace::Cw));
        let mut cull = RunningCull::layer_start();
        assert_eq!(cull.current(), (FRONT, wgpu::FrontFace::Cw), "the layer starts CW");
        assert_eq!(cull.draw(false, &passes[0].state), None, "a pass that sets it draws its own");
        assert_eq!(cull.draw(true, &passes[1].state), Some((BACK, wgpu::FrontFace::Cw)), "after CCW: CCW");
        assert_eq!(cull.draw(true, &passes[1].state), Some((BACK, wgpu::FrontFace::Cw)), "and it stays");
        let mut start = RunningCull::layer_start();
        assert_eq!(start.draw(true, &passes[1].state), Some((FRONT, wgpu::FrontFace::Cw)), "at the layer's start: CW");
    }

    #[test]
    fn the_layers_start_is_the_layer_setups() {
        assert_eq!(layer_cull(), (gfx::state::CullMode::Cw, gfx::state::FrontFace::Cw));
        assert_eq!(layer_cull().0.xbox_value(), CW, "the `0x900` the setup passes both calls");
        assert_eq!(layer_cull().1.xbox_value(), CW);
        assert_eq!(layer_cull_primitive(), (FRONT, wgpu::FrontFace::Cw));
    }

    /// A layer-15 implementation sampling engine texture 1 as a cube map
    /// at stage 0, its own final combiner, cull set.
    fn normalization_pass() -> ResolvedImplementation {
        use tags_material::{StageTexture, TextureSource};
        let mut i = imp(0, &[state(CULL_MODE, CW)]);
        i.stage_states = implementation(Vec::new(), 1).stage_states;
        i.textures[0] = Some(StageTexture { source: TextureSource::Engine(1), size: None, stage_size: None });
        let mut def = PixelShaderDef::default().with_default_final_combiner(false, false);
        def.texture_modes = 3; // stage 0: `CUBEMAP`
        i.pixel_shader = def.to_bytes();
        i
    }

    /// Engine texture 1 is the globals' normalization cube: a layer-15
    /// pass naming it samples the cube's image 0 when the selection
    /// carries it, and is refused without; compiled with the image's
    /// shape, the stage is a cube, and the layer set binds it from the
    /// layered images (without them the material does not bind).
    #[test]
    fn a_layer_15_engine_texture_1_stage_compiles_and_binds_the_normalization_cube() {
        use crate::light_gpu::LayeredImage;
        use shaders::psh::TextureDim;
        let m = material(15, vec![vec![normalization_pass()]]);
        let cube = TagId(0xe010_0010);
        let without = Selection::default();
        assert_eq!(
            layer_passes_selected(&m, 15, without).unwrap_err(),
            FogRefusal::Look { pass: 0, refusal: Refusal::EngineTexture(1) }
        );
        let with = Selection { normalization: Some(cube), ..without };
        let pass = layer_passes_selected(&m, 15, with).unwrap().remove(0);
        assert_eq!(pass.look.textures[0], Stage::Bitmap { bitmap: cube, image: 0 });
        let dims = [Some(TextureDim::Cube), None, None, None];
        let program = FogProgram::compile_with_dims(&pass, &super::tests::cluster_code(), None, dims).unwrap();
        assert_eq!(program.program.dims[0], Some(TextureDim::Cube));
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = super::tests::world();
        let parts: super::tests::Parts =
            super::tests::parts(&world).into_iter().filter(|((o, _), _)| matches!(o, Owner::Cluster(_))).collect();
        let faces = (0..6).map(|f| (f, 1, 1, vec![255, 128, 0, 255])).collect();
        let layered = HashMap::from([((cube, 0), LayeredImage::cube(faces).unwrap())]);
        let set = FogSet::with_layered(
            &ctx.device, &ctx.queue, &world, parts.clone(), [(0, vec![program.clone()])].into(),
            &mut |_| None, &mut |_| None, &layered,
        );
        assert_eq!(set.len(), 1, "the cube binds");
        assert!(set.draws_part(Owner::Cluster(0), 0));
        let set = FogSet::new(&ctx.device, &ctx.queue, &world, parts, [(0, vec![program])].into(), &mut |_| None, &mut |_| None);
        assert!(set.is_empty(), "a 2D image source has no cube to bind");
        assert!(!set.draws_part(Owner::Cluster(0), 0));
        assert!(set.refusal(Owner::Cluster(0), 0).is_some_and(|why| why == "its material's stage image did not upload"), "the refusal is named");
    }

    /// A layer-15 implementation sampling engine texture `id` at stage 0.
    fn engine_pass(id: u8) -> ResolvedImplementation {
        use tags_material::{StageTexture, TextureSource};
        let mut i = normalization_pass();
        i.textures[0] = Some(StageTexture { source: TextureSource::Engine(id), size: None, stage_size: None });
        i.pixel_shader = PixelShaderDef::default().with_default_final_combiner(false, false).to_bytes();
        i
    }

    /// A render-target engine texture (20, the refraction target) refuses
    /// the material unless the draw supplies targets; with them the stage
    /// stays an engine stage, and a cleared stage (4) binds nothing.
    #[test]
    fn a_layer_15_render_target_stage_is_kept_for_the_draws_supply() {
        let m = material(15, vec![vec![engine_pass(20)]]);
        assert_eq!(
            layer_passes_selected(&m, 15, Selection::default()).unwrap_err(),
            FogRefusal::Look { pass: 0, refusal: Refusal::EngineTexture(20) }
        );
        let targets = Selection { targets: true, ..Selection::default() };
        let pass = layer_passes_selected(&m, 15, targets).unwrap().remove(0);
        assert_eq!(pass.look.textures[0], Stage::Engine(20));
        // Every render-target id of the table is kept.
        for id in (1..=27u8).filter(|id| ![7, 11].contains(id)).filter(|&id| matches!(crate::screen_look::engine_texture(id), crate::screen_look::EngineTexture::Target(_))) {
            let m = material(15, vec![vec![engine_pass(id)]]);
            assert_eq!(layer_passes_selected(&m, 15, targets).unwrap().remove(0).look.textures[0], Stage::Engine(id), "{id}");
        }
        // The view's own target is kept for its colour copy.
        let view = material(15, vec![vec![engine_pass(5)]]);
        assert_eq!(layer_passes_selected(&view, 15, targets).unwrap().remove(0).look.textures[0], Stage::Engine(5));
        let cleared = material(15, vec![vec![engine_pass(4)]]);
        assert_eq!(layer_passes_selected(&cleared, 15, targets).unwrap().remove(0).look.textures[0], Stage::Empty);
        assert!(layer_passes_selected(&cleared, 15, Selection::default()).is_err());
    }

    /// Every id of the table a layer pass can name is supplied: the
    /// rasterizer's bitmaps resolve at the load (9, and 10 and 12 outside a
    /// light's passes), the targets, the slots and 18 and 27 stay engine
    /// stages for the frame (16 too: the widget's bitmap, or the default texture
    /// when the datum is -1).
    #[test]
    fn every_engine_texture_a_layer_pass_names_is_supplied() {
        let default = TagId(0xe020_0001);
        let attenuation = TagId(0xe020_0002);
        let sel = Selection { targets: true, attenuation: Some(attenuation), default_texture: Some(default), ..Selection::default() };
        let stage = |id: u8, sel: Selection| {
            let m = material(15, vec![vec![engine_pass(id)]]);
            layer_passes_selected(&m, 15, sel).map(|mut p| p.remove(0).look.textures[0])
        };
        assert_eq!(stage(9, sel), Ok(Stage::Bitmap { bitmap: attenuation, image: 0 }));
        assert_eq!(stage(12, sel), Ok(Stage::Bitmap { bitmap: attenuation, image: 0 }));
        assert_eq!(stage(10, sel), Ok(Stage::Bitmap { bitmap: default, image: 1 }));
        for id in [16, 18, 27, 24, 25, 5] {
            assert_eq!(stage(id, sel), Ok(Stage::Engine(id)), "{id}");
        }
        assert_eq!(stage(9, Selection { targets: true, ..Selection::default() }), Err(FogRefusal::Unsupplied { pass: 0, stage: 0, id: 9 }));
        assert!(stage(16, Selection::default()).is_err(), "16 needs a frame supply");
    }

    /// The table's null entries are logged once, not panics.
    #[test]
    fn a_layer_pass_naming_a_null_table_entry_does_not_panic() {
        let m = material(15, vec![vec![engine_pass(11)]]);
        let _ = layer_passes_selected(&m, 15, Selection { targets: true, ..Selection::default() });
    }

    /// A pass sampling engine texture 20 binds the view's supplied target:
    /// the set draws the part only after `supply`, which refuses an id
    /// with no view.
    #[test]
    fn a_layer_15_engine_texture_20_stage_binds_the_supplied_target() {
        let m = material(15, vec![vec![engine_pass(20)]]);
        let targets = Selection { targets: true, ..Selection::default() };
        let pass = layer_passes_selected(&m, 15, targets).unwrap().remove(0);
        let mut program = FogProgram::compile(&pass, &super::tests::cluster_code()).unwrap();
        program.program.dims[0] = Some(shaders::psh::TextureDim::D2);
        assert_eq!(engine_stages(&program.program), [Some(20), None, None, None]);
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = super::tests::world();
        let parts: super::tests::Parts =
            super::tests::parts(&world).into_iter().filter(|((o, _), _)| matches!(o, Owner::Cluster(_))).collect();
        let mut set = FogSet::new(&ctx.device, &ctx.queue, &world, parts, [(0, vec![program])].into(), &mut |_| None, &mut |_| None);
        assert_eq!(set.len(), 1, "the supplied stage needs no image at the load");
        let selected = [(Owner::Cluster(0), 0)];
        assert!(set.draws_part(selected[0].0, selected[0].1));
        assert!(set.supply(&ctx.device, &HashMap::new(), &selected).is_err(), "no view for 20");
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("refraction"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        // Engine texture 20 is a target: a layered peek, bound as the array
        // its stage's layout declares ([`peeked_stages`]).
        let layers = wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() };
        let views = HashMap::from([(20u8, target.create_view(&layers))]);
        set.supply(&ctx.device, &views, &selected).unwrap();
        let m = &set.materials[&0];
        assert!(m.supplied.contains_key(&(None, 0, [None; 4])));
        assert!(m.textures(&m.groups[&None], None, 0, None).is_ok());
        // The same views again keep the group; another view makes a new
        // one, which is then kept in turn.
        let key = (None, 0, [None; 4]);
        let first = set.materials[&0].supplied[&key].clone();
        for _ in 0..4 {
            set.supply(&ctx.device, &views, &selected).unwrap();
            assert!(set.materials[&0].supplied[&key] == first, "the same views made another group");
        }
        let other = HashMap::from([(20u8, target.create_view(&layers))]);
        set.supply(&ctx.device, &other, &selected).unwrap();
        let second = set.materials[&0].supplied[&key].clone();
        assert!(second != first, "another view binds another group");
        set.supply(&ctx.device, &other, &selected).unwrap();
        assert!(set.materials[&0].supplied[&key] == second);
    }

    /// An engine stage 18, 27 or 16 the frame's words send to the default
    /// texture is given no view: the set binds its own bitmap there, and
    /// refuses when it has none or the id is another's.
    #[test]
    fn an_engine_stage_with_no_view_binds_the_default_texture() {
        let targets = Selection { targets: true, ..Selection::default() };
        for id in [16u8, 18, 27] {
            let m = material(15, vec![vec![engine_pass(id)]]);
            let pass = layer_passes_selected(&m, 15, targets).unwrap().remove(0);
            let mut program = FogProgram::compile(&pass, &super::tests::cluster_code()).unwrap();
            program.program.dims[0] = Some(shaders::psh::TextureDim::D2);
            let Ok(ctx) = gfx::GfxContext::headless() else { return };
            let world = super::tests::world();
            let parts: super::tests::Parts =
                super::tests::parts(&world).into_iter().filter(|((o, _), _)| matches!(o, Owner::Cluster(_))).collect();
            let mut set = FogSet::new(&ctx.device, &ctx.queue, &world, parts, [(0, vec![program])].into(), &mut |_| None, &mut |_| None);
            let selected = [(Owner::Cluster(0), 0)];
            assert!(!set.has_default_texture());
            assert!(set.supply(&ctx.device, &HashMap::new(), &selected).is_err(), "{id}: no default uploaded");
            let image = crate::gpu::Image::solid([255; 4]);
            set.set_default_texture(crate::gpu::texture(&ctx.device, &ctx.queue, &image, "default"));
            set.supply(&ctx.device, &HashMap::new(), &selected).unwrap();
            assert!(set.materials[&0].supplied.contains_key(&(None, 0, [None; 4])), "{id}");
        }
        // Another id still needs its own view.
        let m = material(15, vec![vec![engine_pass(20)]]);
        let pass = layer_passes_selected(&m, 15, targets).unwrap().remove(0);
        let mut program = FogProgram::compile(&pass, &super::tests::cluster_code()).unwrap();
        program.program.dims[0] = Some(shaders::psh::TextureDim::D2);
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = super::tests::world();
        let parts: super::tests::Parts =
            super::tests::parts(&world).into_iter().filter(|((o, _), _)| matches!(o, Owner::Cluster(_))).collect();
        let mut set = FogSet::new(&ctx.device, &ctx.queue, &world, parts, [(0, vec![program])].into(), &mut |_| None, &mut |_| None);
        let image = crate::gpu::Image::solid([255; 4]);
        set.set_default_texture(crate::gpu::texture(&ctx.device, &ctx.queue, &image, "default"));
        assert!(set.supply(&ctx.device, &HashMap::new(), &[(Owner::Cluster(0), 0)]).is_err());
    }

    /// Every choice of one image per frame stage, up to the cap.
    #[test]
    fn frame_choices_cover_every_image_of_each_frame_stage() {
        assert_eq!(frame_choices([None; 4]), Some(vec![[None; 4]]));
        let two_by_three = frame_choices([Some(2), None, Some(3), None]).unwrap();
        assert_eq!(two_by_three.len(), 6);
        assert!(two_by_three.contains(&[Some(1), None, Some(2), None]));
        assert_eq!(frame_choices([Some(0), None, None, None]), None, "a slot with no image");
        assert_eq!(frame_choices([Some(MAX_FRAME_GROUPS + 1), None, None, None]), None);
        assert_eq!(
            frame_choices([Some(MAX_FRAME_GROUPS), None, None, None]).map(|c| c.len()),
            Some(MAX_FRAME_GROUPS as usize)
        );
    }

    /// A layer pass whose bitmap frame animates compiles at clock 0 with
    /// its frame stage's image count, where it was refused; the layer set
    /// uploads each image and binds the one a sample's frame selects.
    #[test]
    fn an_animated_bitmap_layer_pass_compiles_and_binds_its_frames_image() {
        use crate::layer_pass::tests::{animated, identity, timed};
        use tags_material::{AnimationKind, FrameStage, StageTexture, TextureSource};
        let bitmap = TagId(0xe011_0011);
        let mut i = imp(0, &[state(CULL_MODE, CW)]);
        i.stage_states = implementation(Vec::new(), 1).stage_states;
        i.textures[0] = Some(StageTexture {
            source: TextureSource::Bitmap { bitmap, image: 0, lod_offset: 0.0 },
            size: None,
            stage_size: None,
        });
        let mut target = animated(AnimationKind::Bitmap, &[(0, 0)]);
        target.stages = vec![FrameStage { stage: 0, images: 3 }];
        i.animated = vec![target];
        let m = material(15, vec![vec![i]]);
        let props = [timed(4.0, identity([0.0, 8.0], 0))];
        let sel = Selection::default();
        assert!(layer_passes_selected(&m, 15, sel).is_err(), "unsampled, the animation refuses");
        let pass = sampled_layer_passes(&m, 15, sel, &props).unwrap().remove(0);
        assert_eq!(pass.frames, [Some(3), None, None, None]);
        let mut program = FogProgram::compile(&pass, &super::tests::cluster_code()).unwrap();
        assert_eq!(program.frames, pass.frames);
        // The default combiner samples nothing: bind stage 0 as a frame stage would.
        program.program.dims[0] = Some(shaders::psh::TextureDim::D2);
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = super::tests::world();
        let parts: super::tests::Parts =
            super::tests::parts(&world).into_iter().filter(|((o, _), _)| matches!(o, Owner::Cluster(_))).collect();
        let set = FogSet::new(
            &ctx.device, &ctx.queue, &world, parts, [(0, vec![program])].into(),
            &mut |s| match s {
                Stage::Bitmap { image, .. } => Some(Image::solid([image as u8 * 80, 0, 0, 255])),
                _ => None,
            },
            &mut |_| None,
        );
        assert_eq!(set.len(), 1);
        let m = &set.materials[&0];
        assert_eq!(m.frame_views[0][0].len(), 3, "every image of the frame stage");
        assert_eq!(m.frame_groups.len(), 3, "a group per image");
        let groups = &m.groups[&None];
        let frame = |f: f32| {
            LayerConstants::from_implementation(&implementation(Vec::new(), 0)).with_frames([Some(f), None, None, None])
        };
        let chosen = m.textures(groups, None, 0, Some(&frame(4.0))).unwrap();
        assert!(
            std::ptr::eq(chosen, &m.frame_groups[&(None, 0, [Some(1), None, None, None])]),
            "frame 4 of 3 images binds image 1"
        );
        assert!(m.textures(groups, None, 0, None).is_err(), "a framed pass needs its sample");
        assert!(m.textures(groups, None, 0, Some(&frame(-1.5))).is_err(), "the default texture is not bound");
    }

    /// A set built at Retail binds its page and frame groups again when the
    /// Texture Filtering row changes, at the draw's pipeline step, and
    /// keeps them while the row stays.
    #[test]
    fn a_change_of_texture_filtering_binds_the_layer_groups_again_at_the_next_draw() {
        use crate::layer_pass::tests::{animated, identity, timed};
        use crate::options::{TextureFiltering, set_texture_filtering};
        use tags_material::{AnimationKind, FrameStage, StageTexture, TextureSource};
        let bitmap = TagId(0xe011_0011);
        let mut i = imp(0, &[state(CULL_MODE, CW)]);
        i.stage_states = implementation(Vec::new(), 1).stage_states;
        i.textures[0] = Some(StageTexture {
            source: TextureSource::Bitmap { bitmap, image: 0, lod_offset: 0.0 },
            size: None,
            stage_size: None,
        });
        let mut target = animated(AnimationKind::Bitmap, &[(0, 0)]);
        target.stages = vec![FrameStage { stage: 0, images: 2 }];
        i.animated = vec![target];
        let m = material(15, vec![vec![i]]);
        let props = [timed(4.0, identity([0.0, 8.0], 0))];
        let pass = sampled_layer_passes(&m, 15, Selection::default(), &props).unwrap().remove(0);
        let mut program = FogProgram::compile(&pass, &super::tests::cluster_code()).unwrap();
        program.program.dims[0] = Some(shaders::psh::TextureDim::D2);
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = super::tests::world();
        let parts: super::tests::Parts =
            super::tests::parts(&world).into_iter().filter(|((o, _), _)| matches!(o, Owner::Cluster(_))).collect();
        set_texture_filtering(TextureFiltering::Retail);
        let mut set = FogSet::new(
            &ctx.device, &ctx.queue, &world, parts, [(0, vec![program])].into(),
            &mut |_| Some(Image::solid([80, 0, 0, 255])),
            &mut |_| None,
        );
        assert_eq!(set.len(), 1);
        let groups = |set: &FogSet| {
            let m = &set.materials[&0];
            let mut framed: Vec<_> = m.frame_groups.iter().map(|(k, g)| (*k, g.clone())).collect();
            framed.sort_by_key(|(k, _)| k.2);
            (m.groups[&None].clone(), framed)
        };
        let (built, built_framed) = groups(&set);
        assert_eq!(built_framed.len(), 2, "a group per image");
        let (color, depth) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth32Float);
        set.pipelines(&ctx.device, color, depth);
        assert_eq!(groups(&set), (built.clone(), built_framed.clone()), "the row the groups were built with keeps them");

        set_texture_filtering(TextureFiltering::X8);
        set.pipelines(&ctx.device, color, depth);
        let (raised, raised_framed) = groups(&set);
        assert_eq!(raised.len(), built.len());
        assert_ne!(raised, built, "the pass binds the raised samplers");
        assert_eq!(raised_framed.len(), 2);
        for ((k, now), (_, then)) in raised_framed.iter().zip(&built_framed) {
            assert_ne!(now, then, "frame group {k:?} binds the raised samplers");
        }
        assert!(set.materials[&0].passes[0].0.raised.lock().unwrap().contains_key(&8));
        assert!(!set.refilter(&ctx.device), "an unchanged row keeps the groups");
        set_texture_filtering(TextureFiltering::Retail);
    }

    /// A pass that samples an animated bitmap frame at one stage and a
    /// per-view engine texture at another (a layer 15 BSP part's material)
    /// has a shader-set entry: `supply` makes a group per frame image with
    /// the view's texture, and the sample's frame picks one.
    #[test]
    fn a_pass_mixing_frame_images_and_engine_textures_has_an_entry() {
        use crate::layer_pass::tests::{animated, identity, timed};
        use tags_material::{AnimationKind, FrameStage, StageTexture, TextureSource};
        let bitmap = TagId(0xe011_0012);
        let mut i = imp(0, &[state(CULL_MODE, CW)]);
        i.stage_states = implementation(Vec::new(), 1).stage_states;
        i.textures[0] = Some(StageTexture {
            source: TextureSource::Bitmap { bitmap, image: 0, lod_offset: 0.0 },
            size: None,
            stage_size: None,
        });
        let mut target = animated(AnimationKind::Bitmap, &[(0, 0)]);
        target.stages = vec![FrameStage { stage: 0, images: 3 }];
        i.animated = vec![target];
        let m = material(15, vec![vec![i]]);
        let props = [timed(4.0, identity([0.0, 8.0], 0))];
        let pass = sampled_layer_passes(&m, 15, Selection::default(), &props).unwrap().remove(0);
        let mut program = FogProgram::compile(&pass, &super::tests::cluster_code()).unwrap();
        program.program.dims[0] = Some(shaders::psh::TextureDim::D2);
        program.program.dims[1] = Some(shaders::psh::TextureDim::D2);
        program.program.stages[1] = Stage::Engine(20);
        // Engine 20 is a target, so the compile would have made stage 1 a
        // layered peek (`peeked_stages`): its layout declares the array view.
        program.program.pixel_options.layered |= 1 << 1;
        assert_eq!(engine_stages(&program.program), [None, Some(20), None, None]);
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let world = super::tests::world();
        let parts: super::tests::Parts =
            super::tests::parts(&world).into_iter().filter(|((o, _), _)| matches!(o, Owner::Cluster(_))).collect();
        let mut set = FogSet::new(
            &ctx.device, &ctx.queue, &world, parts, [(0, vec![program])].into(),
            &mut |s| match s {
                Stage::Bitmap { image, .. } => Some(Image::solid([image as u8 * 80, 0, 0, 255])),
                _ => None,
            },
            &mut |_| None,
        );
        assert_eq!(set.len(), 1, "the mixed material is in the set");
        assert!(set.refusal(Owner::Cluster(0), 0).is_none());
        let selected = [(Owner::Cluster(0), 0)];
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("refraction"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        // Engine texture 20 is a target: a layered peek, bound as the array
        // its stage's layout declares ([`peeked_stages`]).
        let layers = wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() };
        let views = HashMap::from([(20u8, target.create_view(&layers))]);
        set.supply(&ctx.device, &views, &selected).unwrap();
        let m = &set.materials[&0];
        assert_eq!(m.supplied.len(), 3, "a group per frame image");
        let frame = |f: f32| {
            LayerConstants::from_implementation(&implementation(Vec::new(), 0)).with_frames([Some(f), None, None, None])
        };
        let chosen = m.textures(&m.groups[&None], None, 0, Some(&frame(4.0))).unwrap();
        assert!(std::ptr::eq(chosen, &m.supplied[&(None, 0, [Some(1), None, None, None])]));
    }
}

#[cfg(test)]
mod parity_tests {
    use super::*;

    /// A look whose pixel shader has `modes` (five bits a stage: bump
    /// `0x06`, brdf `0x08`, `dot_rflct_diff` `0x0b`, `dot_rflct_spec`
    /// `0x0c`, `dot_rflct_spec_const` `0x12`) and D3D's own final combiner.
    fn look(modes: u32) -> PassLook {
        let mut def = PixelShaderDef::default();
        (def.final_inputs_abcd, def.final_inputs_efg) = psh::d3d_default_final_combiner(false, false);
        def.texture_modes = modes;
        PassLook {
            pass: map::TagId(0xe000_0001),
            implementation: 0,
            vertex_shader: map::TagId(0xe000_0002),
            textures: [Stage::Empty, Stage::Empty, Stage::Empty, Stage::Empty],
            stage_states: Vec::new(),
            pixel_shader: def.to_bytes(),
            vertex_constants: Vec::new(),
            vertex_defaults: Vec::new(),
            per_draw_inputs: false,
        }
    }

    /// Bump stages take the structure's matrices where the draw supplies
    /// the upload; BRDF and the eye vector register never; the reflection
    /// modes read the vertex program's `oT1.w` to `oT3.w` and always draw.
    #[test]
    fn device_state_is_what_the_draw_does_not_supply() {
        let bump = 0x06 << 5;
        assert_eq!(fog_parity(&look(bump), false), Err(FogParity::DeviceState { stage: 1 }));
        assert_eq!(fog_parity(&look(bump), true), Ok(()));
        assert_eq!(fog_parity(&look(0x07 << 10), true), Ok(()), "luminance bump at stage 2");
        assert_eq!(fog_parity(&look(0x06), true), Err(FogParity::DeviceState { stage: 0 }), "the upload sets stages 1 to 3");
        assert_eq!(fog_parity(&look(0x08 << 10), true), Err(FogParity::DeviceState { stage: 2 }));
        assert_eq!(fog_parity(&look(0x12 << 15), true), Err(FogParity::DeviceState { stage: 3 }));
        for modes in [0x0b << 10, 0x0b << 10 | 0x0c << 15] {
            assert_eq!(fog_parity(&look(modes), false), Ok(()), "{modes:#x}");
        }
    }

    #[test]
    fn a_bump_stage_is_found_in_the_definition() {
        let def = |modes: u32| PixelShaderDef::from_bytes(&look(modes).pixel_shader).unwrap();
        assert!(has_bump(&def(0x06 << 5)));
        assert!(has_bump(&def(0x07 << 15)));
        assert!(!has_bump(&def(0x0b << 10)));
        assert!(!has_bump(&def(0)));
    }

    /// The upload's `c[21..26]` rows land in the vertex constants of the rows
    /// the pass reads, and only those.
    #[test]
    fn the_uploads_rows_reach_the_vertex_constants_the_pass_reads() {
        let f = |v: f32| v.to_bits();
        let upload = frame_scene::StructureParameters {
            bump_env: [[0; 4]; 3],
            constants: std::array::from_fn(|n| std::array::from_fn(|i| f((10 * n + i) as f32))),
            fog_colour: 0,
            scratch: [0; 13],
        };
        let imp = crate::engine_states::tests::implementation(Vec::new(), 0);
        let sample = LayerConstants::from_implementation(&imp).with_structure_rows(&upload, 1 << 2);
        let base = VertexUniforms::default();
        let vertex = sample.vertex(&base);
        assert_eq!(vertex.constants[23], [20.0, 21.0, 22.0, 23.0]);
        assert_eq!(vertex.constants[21], base.constants[21]);
        assert_eq!(vertex.constants[24], base.constants[24]);
    }

    /// The upload's matrices land in stages 1 to 3 as the pixel shader
    /// takes them (`00`, `01`, `10`, `11`); stage 0 and a sample without
    /// them keep the base's.
    #[test]
    fn the_uploads_bump_matrices_reach_the_pixel_uniforms() {
        let f = |v: f32| v.to_bits();
        let upload = frame_scene::StructureParameters {
            bump_env: std::array::from_fn(|s| std::array::from_fn(|n| f((10 * s + n) as f32 + 0.5))),
            constants: [[0; 4]; 5],
            fog_colour: 0,
            scratch: [0; 13],
        };
        let imp = crate::engine_states::tests::implementation(Vec::new(), 0);
        let sample = LayerConstants::from_implementation(&imp);
        let mut base = psh::PixelUniforms::default();
        base.bump_mat[0] = [9.0; 4];
        assert_eq!(sample.pixel(&base).bump_mat, base.bump_mat, "nothing set");
        let pixel = sample.with_bump(&upload).pixel(&base);
        assert_eq!(pixel.bump_mat[0], [9.0; 4], "stage 0 takes none");
        assert_eq!(pixel.bump_mat[1], [0.5, 1.5, 3.5, 2.5]);
        assert_eq!(pixel.bump_mat[3], [20.5, 21.5, 23.5, 22.5]);
    }
}
