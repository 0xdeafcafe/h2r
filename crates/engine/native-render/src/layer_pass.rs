//! A layer draw planned from the scene alone (docs/engine/frame-scene/frame-scene.md,
//! slice 4): for each item of a [`frame_scene::LayerPass`] of layers 1, 5,
//! 7, 8 and 20 (the scene's and the first person's), of layer 2
//! ([`OVERLAY_LAYER`], the scene's and the first person's) and of the
//! scene's layer 17 ([`BLOOM_LAYER`]), the material passes
//! the layer draws for it, the implementation of each, the engine inputs
//! the item's draw evaluates and the values of the material's animated
//! properties, from the pass's [`LayerInputs`], the item's owner and
//! lighting and the resolved material. Nothing here reads guest memory
//! or a resolved D3D draw: it is what a stage drawing the layer without
//! the guest's draws under the layer call takes per item.
//!
//! Research points (Code, `h2 disasm`):
//!
//! - `0x00016610` walks the template's pass list for the layer and draws
//!   each implementation with a vertex shader (`+0x100 != -1`); a pass
//!   whose implementation has none draws nothing. The implementation of
//!   a pass with more than one is the item's (`ItemKey::implementation`,
//!   the build's choice, S for layers other than 3).
//! - Before each draw `0x0001ae70` evaluates the implementation's input
//!   masks: the view's inputs ([`LayerInputs`]), the lighting's
//!   ([`crate::object_lighting`]; a structure item draws with no lighting,
//!   `[0x00485a58]` 0), and the shader's own (integers 4 and 5, scalar 21,
//!   copied by `0x0001bbf0`). The material is resolved again with them
//!   ([`Materials::material`]): the resolver bakes engine-driven constants
//!   from its [`EngineInputs`], so the planned implementation's registers
//!   are the ones the draw uploads.
//! - `0x00017550` evaluates an animated property through `0x0001b230`: a
//!   game-time one (`+0` zero) at the render time over its period (`+8`,
//!   an `f32`), wrapped into `[0, 1)` (`fmod` by 1.0, the double at
//!   `0x0045dcc0`) unless its function is periodic (type 3); the range
//!   input is 0 without a lighting record, else the record's callback's,
//!   read only by a ranged function (an object item's draw takes it from
//!   its lighting's function values, `object_program::animated_blocks`;
//!   a plan here without them refuses). The
//!   function `0x0013b390` ([`tags::effects::function::Function::evaluate`]), then, unless the
//!   function's flags have a bit of `0xf0`, the result clamped to 0..1
//!   and mapped onto the function's range. A property driven by an object
//!   function calls the lighting record's callbacks and refuses.
//!
//! The stage applies the values of pixel- and vertex-constant animations,
//! and a structure item's bitmap frames ([`LayerDraw::frames`], the image
//! the layer set binds); an object item's bitmap frame that reaches a
//! stage, and a render-state or stage-state animation, refuses
//! ([`LayerRefusal::Animation`]). A bitmap slot no stage binds has no
//! frame to read, so its frame samples unbound. Only the particle
//! material sets stage states ([`sample_with_frames_and_states`],
//! `0x00018560`).

pub use crate::layer_items::{WORLD_LAYERS, world_slot};

mod animation;
mod pixel;
mod texture_transform;

pub use animation::{
    FRAME_COMPONENT, ObjectInputs, PassAnimation, StageFrames, frame_counts, frame_image, property_value, render_time, sample_constants, sample_with_frames, sample_with_frames_and_states, StageWrites,
    sample_with_inputs, sample_with_inputs_and_frames,
};

use std::ops::Range;
use std::sync::Arc;

use frame_scene::{FrameScene, LayerInputs, LayerItem, LayerOwner, LayerPass, Lighting};
use tags_material::{AnimationKind, EngineInputs, InputReads, Material, ResolvedImplementation};
use tags::shader::AnimatedProperty;

use crate::object_lighting::{LIGHTING_SCALARS, LIGHTING_VECTORS, ShaderValues, scalar_input, vector_input};

/// The layers the stage plans: the scene's 1, 5, 7, 8 and 20 and the
/// first person's 1, 7, 8 and 20.
pub const LAYERS: [u8; 5] = [1, 5, 7, 8, 20];

/// The scene's layer 17 (S: bloom), drawn late in `render_scene_passes`
/// (the layer draw at `0x0002c306`, returning `0x0002c30b`) when the
/// caller's colour byte is set, the colour byte of `render_screen_effects`
/// (docs/engine/native-render/post/native-post-hud.md). Its begin (`0x00044370`) draws it
/// when `[0x004ba024]` is set and the scene list's mask has it, binds the
/// view's target (the descriptor at `0x0043fa1c` gives -1), clears the
/// channels of the descriptor's flags `0x10` first unless `[0x00485a75]`
/// or `[0x00485a76]` is set, sets the byte `[0x00485a74]` the colour
/// pass's combiners read (`engine::glow::COMBINER_BYTE`), and stencil mode
/// 0. Planned like [`LAYERS`]: the scene's caller only.
pub const BLOOM_LAYER: u8 = 17;

/// Layer 2, the late overlay: the scene draws it after the dynamic lights
/// and the decals of mode 1 (the layer draw at `0x0002c05b`, returning
/// `0x0002c060`), the first person after its layer 7 when its begin says
/// so (`0x00040284`, returning `0x00040289`). The alternate view draws it at `0x0002bda3`. All three take their setup from
/// the general layer begin `0x00044370`, as layers 5, 7, 8 and 20 do; its
/// items draw under the device's stencil. Its passes
/// multiply the destination (S: the materials' blend, not the layer's).
/// Planned like [`LAYERS`].
pub const OVERLAY_LAYER: u8 = 2;

/// The layers planned besides [`LAYERS`]: [`OVERLAY_LAYER`] and
/// [`BLOOM_LAYER`].
pub const OTHER_LAYERS: [u8; 2] = [OVERLAY_LAYER, BLOOM_LAYER];

/// Every layer the stage plans, [`LAYERS`] then [`OTHER_LAYERS`]: the
/// layers the world's load compiles (`layers_load`).
pub fn planned_layers() -> impl Iterator<Item = u8> {
    LAYERS.into_iter().chain(OTHER_LAYERS)
}

/// Whether the stage plans `layer`: one of [`LAYERS`] or [`OTHER_LAYERS`].
pub fn planned(layer: u8) -> bool {
    LAYERS.contains(&layer) || OTHER_LAYERS.contains(&layer)
}

/// The scalar input the shader instance gives (`shad +0x44`).
const SHADER_SCALARS: u64 = 1 << 21;
/// The integer inputs the shader instance gives (`shad +0x3e`, `+0x40`).
const SHADER_INTS: u32 = 1 << 4 | 1 << 5;

/// What the stage reads of a shader: its material, resolved, and its
/// instance's animated properties and input scales. The glue's tag
/// library answers; tests give synthetic ones.
pub trait Materials {
    /// The shader's material resolved with `inputs` (`None`: the
    /// instance's own, `EngineInputs::for_shader`).
    fn material(&mut self, shader: u32, inputs: Option<&EngineInputs>) -> Result<Arc<Material>, String>;
    /// The instance's animated properties (`shad +0x3c`) and its two input
    /// scales (`+0x44`, `+0x48`).
    fn instance(&mut self, shader: u32) -> Result<Arc<Instance>, String>;
}

/// A shader instance's values the stage reads beyond its material.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instance {
    pub properties: Vec<AnimatedProperty>,
    pub values: ShaderValues,
}

/// A shader instance's animated properties (`shad +0x3c`, its first
/// postprocess block's): what its passes' animated constants read. Empty
/// when the instance does not read or animates nothing.
pub fn instance_properties(lib: &tags_material::ShaderLibrary, shader: map::TagId) -> Vec<AnimatedProperty> {
    lib.shader(shader)
        .ok()
        .and_then(|instance| instance.postprocess.into_iter().next())
        .map(|p| p.properties)
        .unwrap_or_default()
}

/// One pass of an item's draw: the shader level it is of, its index in
/// the level's layer and the implementation drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassDraw {
    pub level: usize,
    pub pass: usize,
    pub implementation: usize,
}

/// One item's draw, planned.
#[derive(Clone, Debug)]
pub struct LayerDraw {
    /// The item's place in the layer's list.
    pub slot: u32,
    pub owner: LayerOwner,
    pub section: u16,
    /// The part in its section: a world part's index, or an object
    /// part's byte widened.
    pub part: u32,
    pub shader: u32,
    pub layer: u8,
    /// The baseline resolved with [`Self::inputs`]. Use [`Self::implementation`] for the draw.
    pub material: Arc<Material>,
    pub passes: Vec<PassDraw>,
    pub inputs: EngineInputs,
    /// Only passes with animated constants need a private register image,
    /// with each stage's animated bitmap frame (a structure item's: the
    /// layer set binds the image it selects; an object item's refuses).
    sampled: Vec<(PassDraw, ResolvedImplementation, StageFrames)>,
    /// An object item's palette rows (into [`FrameScene::rows`]).
    pub rows: Range<u32>,
}

impl LayerDraw {
    /// The implementation drawn for `pass`.
    pub fn implementation(&self, pass: &PassDraw) -> Option<&ResolvedImplementation> {
        self.sampled.iter().find(|(p, ..)| p == pass).map(|(_, imp, _)| imp)
            .or_else(|| implementation(&self.material, self.layer, pass))
    }

    /// Each stage's animated bitmap frame for `pass` at the draw's clock,
    /// `None` where none reaches the stage.
    pub fn frames(&self, pass: &PassDraw) -> StageFrames {
        self.sampled.iter().find(|(p, ..)| p == pass).map_or([None; 4], |&(_, _, frames)| frames)
    }
}

/// Which input an item's pass reads that the scene does not give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Scalar(u32),
    Vector(u32),
    Integer(u32),
}

/// Why an item stays out of the stage: a named cause, counted per layer.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerRefusal {
    /// The layer is not one the stage plans.
    Layer(u8),
    /// The material does not resolve.
    Material(String),
    /// The shader's instance does not read.
    Instance(String),
    /// The material draws nothing in the layer at the item's level, or
    /// the item's pass has no vertex shader.
    NoPass,
    /// The item names a pass past the layer's at its level.
    Pass { pass: usize, count: usize },
    /// The item's implementation is not one of the pass's.
    Implementation { pass: usize, count: usize, wanted: usize },
    /// A pass reads an input the scene does not give.
    Input { pass: usize, input: Input },
    /// A binding cannot be applied, e.g. an animated frame or pipeline state.
    Animation { pass: usize, kind: AnimationKind },
    /// A vertex binding needs texture-slot fields the pass does not supply.
    TextureTransform { pass: usize, slot: u8, mode: u8 },
    /// An animated bitmap frame of `slot` reaches `stage`, whose size an
    /// engine vertex constant reads: the binding's size refresh
    /// (`0x00018b31`) takes the animated frame, so the size would follow
    /// the clock.
    FrameSize { pass: usize, slot: u8, stage: u8 },
    /// An animated property is driven by an object function, or is ranged
    /// on an object item: its inputs are the lighting record's callbacks.
    ObjectAnimation { property: usize },
    /// An animated target names a property the instance does not have, or
    /// a function that does not parse.
    Property { property: usize },
    /// A periodic curve needs a wave table unavailable to the native evaluator.
    Wave { property: usize, wave: u8 },
    /// A later object can inherit a structure pass's c[18] upload.
    MaterialConstant18,
    /// The render time did not read.
    NoTime,
}

impl LayerRefusal {
    /// Whether the cause is the sampling of an animated constant: what
    /// `native_shader_animation_*_refused` counts.
    pub fn is_animation(&self) -> bool {
        matches!(
            self,
            LayerRefusal::Animation { .. }
                | LayerRefusal::TextureTransform { .. }
                | LayerRefusal::FrameSize { .. }
                | LayerRefusal::ObjectAnimation { .. }
                | LayerRefusal::Property { .. }
                | LayerRefusal::Wave { .. }
                | LayerRefusal::NoTime
        )
    }

    /// The cause's name, as `render.scene` counts it.
    pub fn name(&self) -> &'static str {
        match self {
            LayerRefusal::Layer(_) => "layer",
            LayerRefusal::Material(_) => "material",
            LayerRefusal::Instance(_) => "instance",
            LayerRefusal::NoPass => "no_pass",
            LayerRefusal::Pass { .. } => "pass",
            LayerRefusal::Implementation { .. } => "implementation",
            LayerRefusal::Input { .. } => "input",
            LayerRefusal::Animation { .. } => "animation",
            LayerRefusal::ObjectAnimation { .. } => "object_animation",
            LayerRefusal::Property { .. } => "property",
            LayerRefusal::TextureTransform { .. } => "texture_transform",
            LayerRefusal::FrameSize { .. } => "frame_size",
            LayerRefusal::Wave { .. } => "wave",
            LayerRefusal::MaterialConstant18 => "material_c18",
            LayerRefusal::NoTime => "time",
        }
    }
}

/// A layer draw's plan: the items the stage draws, in the list's order,
/// and the ones it leaves, each with its cause.
#[derive(Clone, Debug, Default)]
pub struct LayerPlan {
    pub draws: Vec<LayerDraw>,
    pub refused: Vec<(u32, LayerRefusal)>,
}

/// Plans `pass` of `scene`: every item's draw, or why not.
pub fn plan(scene: &FrameScene, pass: &LayerPass, materials: &mut dyn Materials) -> LayerPlan {
    let mut out = LayerPlan::default();
    let mut last_inheritor = None;
    for item in scene.items_of(pass) {
        let result = plan_item(pass, item, materials);
        // An unresolved object, or a selected pass without its own row,
        // can depend on an earlier material's upload.
        if matches!(pass.layer, 1 | BLOOM_LAYER) && matches!(item.owner, LayerOwner::Object(_))
            && !result.as_ref().is_ok_and(|d| d.passes.iter().all(|p| d.implementation(p).is_some_and(writes_material_c18)))
        {
            last_inheritor = Some(item.slot);
        }
        match result {
            Ok(draw) => out.draws.push(draw),
            Err(r) => out.refused.push((item.slot, r)),
        }
    }
    if let Some(last) = last_inheritor {
        out.draws.retain(|draw| {
            if draw.slot < last && !matches!(draw.owner, LayerOwner::Object(_))
                && draw.passes.iter().any(|p| draw.implementation(p).is_some_and(writes_material_c18))
            {
                out.refused.push((draw.slot, LayerRefusal::MaterialConstant18));
                return false;
            }
            true
        });
    }
    out
}

pub(crate) fn writes_material_c18(imp: &ResolvedImplementation) -> bool {
    imp.vertex_constants.iter().any(|r| r.index == 18 && r.written != 0)
}

/// One item's draw.
pub fn plan_item(pass: &LayerPass, item: &LayerItem, materials: &mut dyn Materials) -> Result<LayerDraw, LayerRefusal> {
    if !planned(pass.layer) && pass.layer != crate::layers_load::TRANSPARENT_LAYER {
        return Err(LayerRefusal::Layer(pass.layer));
    }
    let shader = item.key.shader;
    let own = materials.material(shader, None).map_err(LayerRefusal::Material)?;
    let instance = materials.instance(shader).map_err(LayerRefusal::Instance)?;
    let selected = item_pass(item);
    let passes = passes_of(&own, pass.layer, selected, item.key.implementation)?;
    let lighting = match item.owner {
        LayerOwner::Object(_) => item.lighting.as_ref(),
        LayerOwner::Cluster(_) | LayerOwner::Placement(_) => None,
    };
    let object = matches!(item.owner, LayerOwner::Object(_));
    // Every pass reads its own masks; the draw's inputs are their union.
    let mut inputs = own.inputs.clone();
    let mut per_draw = false;
    for p in &passes {
        let imp = implementation(&own, pass.layer, p).expect("planned from this material");
        per_draw |= imp.per_draw_inputs;
        give(&mut inputs, imp.input_reads, &pass.inputs, lighting, instance.values)
            .map_err(|input| LayerRefusal::Input { pass: p.pass, input })?;
    }
    let material = if per_draw { materials.material(shader, Some(&inputs)).map_err(LayerRefusal::Material)? } else { own };
    let passes = passes_of(&material, pass.layer, selected, item.key.implementation)?;
    let mut sampled = Vec::new();
    for p in &passes {
        let imp = implementation(&material, pass.layer, p).expect("planned from this material");
        if !imp.animated.is_empty() {
            // A structure item's layer set binds the image an animated
            // frame selects (`fog_gpu::FogSet`'s frame groups); an object
            // item's draw refuses one here.
            let at = if object {
                sample_constants(imp, &instance.properties, pass.inputs.time, object, p.pass).map(|at| (at, [None; 4]))
            } else {
                sample_with_frames(imp, &instance.properties, pass.inputs.time, object, p.pass)
            };
            match at {
                Ok((at_time, frames)) => sampled.push((*p, at_time, frames)),
                Err(r) => {
                    if !object {
                        timeline::native::ShaderAnimation::LayersRefused.count(1);
                    }
                    return Err(r);
                }
            }
        }
    }
    // An object's item draws through the object passes, which count it.
    if !object && !sampled.is_empty() {
        timeline::native::ShaderAnimation::LayersDrawn.count(sampled.len() as u64);
    }
    Ok(LayerDraw {
        slot: item.slot,
        owner: item.owner,
        section: item.key.section,
        part: u32::from(item.key.part),
        shader,
        layer: pass.layer,
        material,
        passes,
        inputs,
        sampled,
        rows: item.rows.clone(),
    })
}

/// Which passes an item's draw plans: an object item's own pass at its
/// level (its `+0x14` and `+0x15`, `frame_scene::LayerItem::pass`,
/// `level`), as the shader begin `0x00016b90` selects it and the object
/// passes draw it; `None` for a structure item, whose layer set draws
/// every pass of the first level for the part (`fog_gpu::FogSet::draw`).
pub fn item_pass(item: &LayerItem) -> Option<(u8, u8)> {
    matches!(item.owner, LayerOwner::Object(_)).then_some((item.level, item.pass))
}

/// The passes an item draws for `material` in `layer`, each with its
/// implementation: the only one, or the item's. With `selected` (level,
/// pass), that one pass at that level: the guest's list holds one object
/// item per pass. Without, every pass of the first level with a vertex
/// shader. A pass whose implementation has no vertex shader draws
/// nothing ([`LayerRefusal::NoPass`] when nothing is left).
pub fn passes_of(
    material: &Material, layer: u8, selected: Option<(u8, u8)>, item_implementation: usize,
) -> Result<Vec<PassDraw>, LayerRefusal> {
    let level = selected.map_or(0, |(level, _)| usize::from(level));
    let layer = material
        .layers
        .iter()
        .find(|l| l.lod == level && l.layer == usize::from(layer))
        .filter(|l| !l.passes.is_empty())
        .ok_or(LayerRefusal::NoPass)?;
    let wanted: Vec<usize> = match selected {
        Some((_, pass)) => {
            let n = usize::from(pass);
            if n >= layer.passes.len() {
                return Err(LayerRefusal::Pass { pass: n, count: layer.passes.len() });
            }
            vec![n]
        }
        None => (0..layer.passes.len()).collect(),
    };
    let mut out = Vec::with_capacity(wanted.len());
    for n in wanted {
        let p = &layer.passes[n];
        let count = p.implementations.len();
        let implementation = if count == 1 { 0 } else { item_implementation };
        let Some(imp) = p.implementations.get(implementation) else {
            return Err(LayerRefusal::Implementation { pass: n, count, wanted: implementation });
        };
        if imp.vertex_shader.is_some() {
            out.push(PassDraw { level, pass: n, implementation });
        }
    }
    if out.is_empty() {
        return Err(LayerRefusal::NoPass);
    }
    Ok(out)
}

fn implementation<'a>(material: &'a Material, layer: u8, p: &PassDraw) -> Option<&'a ResolvedImplementation> {
    material
        .layers
        .iter()
        .find(|l| l.lod == p.level && l.layer == usize::from(layer))?
        .passes
        .get(p.pass)?
        .implementations
        .get(p.implementation)
}

/// Puts into `inputs` every input `reads` names: the lighting's from the
/// item's lighting (`None` for the structure's), the view's from
/// `view`; the shader's own stay as resolved. The first input given by
/// neither, as the cause.
pub fn give(
    inputs: &mut EngineInputs,
    reads: InputReads,
    view: &LayerInputs,
    lighting: Option<&Lighting>,
    shader: ShaderValues,
) -> Result<(), Input> {
    for n in bits(reads.scalars) {
        if SHADER_SCALARS >> n & 1 != 0 {
            continue;
        }
        let value = if LIGHTING_SCALARS >> n & 1 != 0 {
            scalar_input(n, lighting).map(f32::from_bits)
        } else {
            view.scalar(n as usize)
        };
        inputs.scalars[n as usize] = value.ok_or(Input::Scalar(n))?;
    }
    for n in bits(reads.vectors) {
        let value = if LIGHTING_VECTORS >> n & 1 != 0 {
            let defaults = view.defaults.ok_or(Input::Vector(n))?;
            vector_input(n, lighting, &defaults, shader).map(|v| v.map(f32::from_bits))
        } else {
            view.vector(n as usize)
        };
        inputs.vectors[n as usize] = value.ok_or(Input::Vector(n))?;
    }
    for n in bits(u64::from(reads.ints)) {
        if SHADER_INTS >> n & 1 != 0 {
            continue;
        }
        if n as usize >= inputs.ints.len() {
            return Err(Input::Integer(n));
        }
        inputs.ints[n as usize] = view.int(n as usize).ok_or(Input::Integer(n))?;
    }
    Ok(())
}

/// The values of `inputs` that `reads` names, as bits: draws of a shader
/// with the same key resolve to the same material. The key a host keeps
/// a per-draw resolution by ([`DrawnCache`]; the HUD's quads, the
/// structure's layer parts).
pub fn input_key(reads: InputReads, inputs: &EngineInputs) -> Vec<u32> {
    let mut key = Vec::new();
    key.extend(bits(reads.scalars).map(|n| inputs.scalars[n as usize].to_bits()));
    key.extend(bits(reads.vectors).flat_map(|n| inputs.vectors[n as usize].map(f32::to_bits)));
    key.extend(bits(u64::from(reads.ints)).filter_map(|n| inputs.ints.get(n as usize)).map(|&v| v as u32));
    key
}

/// Every engine input any implementation of `material` reads: a key over
/// them ([`input_key`]) tells apart every resolution a draw of it can ask
/// for, whichever layer it draws.
pub fn material_reads(material: &Material) -> InputReads {
    let all = material.layers.iter().flat_map(|l| &l.passes).flat_map(|p| &p.implementations);
    all.fold(InputReads::default(), |r, imp| InputReads {
        scalars: r.scalars | imp.input_reads.scalars,
        vectors: r.vectors | imp.input_reads.vectors,
        ints: r.ints | imp.input_reads.ints,
    })
}

/// The resolutions of shaders whose engine inputs change per draw, by
/// shader and [`input_key`]: the resolver runs once per distinct set of
/// inputs, not once per draw. Past [`DrawnCache::CAP`] the cache starts
/// again (the inputs take few values a map: an emblem's colours, a
/// view's fade).
pub struct DrawnCache<V> {
    resolved: std::collections::HashMap<(u32, Vec<u32>), V>,
}

impl<V> Default for DrawnCache<V> {
    fn default() -> Self {
        Self { resolved: std::collections::HashMap::new() }
    }
}

impl<V: Clone> DrawnCache<V> {
    /// The resolutions kept before the cache starts again.
    pub const CAP: usize = 256;

    /// The resolution kept for `key`: a shader and its draw's
    /// [`input_key`].
    pub fn get(&self, key: &(u32, Vec<u32>)) -> Option<V> {
        self.resolved.get(key).cloned()
    }

    /// Keeps `resolved` for `key`.
    pub fn insert(&mut self, key: (u32, Vec<u32>), resolved: V) {
        if self.resolved.len() >= Self::CAP {
            self.resolved.clear();
        }
        self.resolved.insert(key, resolved);
    }

    pub fn len(&self) -> usize {
        self.resolved.len()
    }

    pub fn is_empty(&self) -> bool {
        self.resolved.is_empty()
    }
}

fn bits(mut mask: u64) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let n = mask.trailing_zeros();
        mask &= mask - 1;
        Some(n)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use frame_scene::{
        Defaults, InstanceKey, ItemKey, LIGHTING_WORDS, RenderCamera, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind,
    };
    use map::TagId;
    use std::collections::HashMap;
    use tags_material::{AnimatedTarget, Origin, Register, ResolvedLayer, ResolvedPass};
    use tags::shader::{AnimationBinding, PropertyRef};

    const SHADER: u32 = 0xe000_0040;

    pub(crate) fn implementation(index: usize, reads: InputReads, animated: Vec<AnimatedTarget>) -> ResolvedImplementation {
        ResolvedImplementation {
            index,
            vertex_shader: Some(TagId(0xe000_0002)),
            textures: [None; 4],
            stage_states: Vec::new(),
            render_states: Vec::new(),
            restore_states: Vec::new(),
            pixel_shader: shaders::PixelShaderDef::default().to_bytes(),
            variant: false,
            c0_written: 0,
            c1_written: 0,
            pixel_constants_from_engine: false,
            per_draw_inputs: reads != InputReads::default(),
            input_reads: reads,
            vector_bindings: Vec::new(),
            scalar_bindings: Vec::new(),
            vertex_constants: vec![Register { index: 18, value: [0.0; 4], written: 0xf, origin: Origin::Engine }],
            vertex_defaults: Vec::new(),
            animated,
            engine_render_states: Vec::new(),
            engine_stage_states: Vec::new(),
            dimension_bindings: Vec::new(),
            copies_target: false,
        }
    }

    pub(crate) fn material(layer: usize, passes: Vec<Vec<ResolvedImplementation>>, inputs: EngineInputs) -> Material {
        Material {
            shader: TagId(SHADER),
            template: TagId(0xe000_0041),
            inputs,
            layers: vec![ResolvedLayer {
                lod: 0,
                layer,
                passes: passes
                    .into_iter()
                    .enumerate()
                    .map(|(index, implementations)| ResolvedPass { index, pass: TagId(0xe000_0200), implementations })
                    .collect(),
            }],
        }
    }

    /// A library of one shader: it resolves with whatever inputs it is
    /// given (recorded, and put in the material's `inputs`, as the
    /// resolver keeps them).
    struct Library {
        material: Material,
        instance: Instance,
        asked: Vec<Option<EngineInputs>>,
    }

    impl Materials for Library {
        fn material(&mut self, shader: u32, inputs: Option<&EngineInputs>) -> Result<Arc<Material>, String> {
            if shader != SHADER {
                return Err("no such shader".into());
            }
            self.asked.push(inputs.cloned());
            let mut m = self.material.clone();
            if let Some(i) = inputs {
                m.inputs = i.clone();
            }
            Ok(Arc::new(m))
        }
        fn instance(&mut self, _shader: u32) -> Result<Arc<Instance>, String> {
            Ok(Arc::new(self.instance.clone()))
        }
    }

    fn library(material: Material) -> Library {
        Library { material, instance: Instance::default(), asked: Vec::new() }
    }

    pub(crate) fn own_inputs() -> EngineInputs {
        let mut i = EngineInputs::default();
        i.ints[4] = 2;
        i.scalars[21] = 0.5;
        i
    }

    fn view_inputs() -> LayerInputs {
        let mut v = LayerInputs {
            time: Some(10.0),
            defaults: Some(Defaults { vector: [0.25f32.to_bits(); 3], colour: [0.75f32.to_bits(); 3] }),
            ..LayerInputs::default()
        };
        v.set_scalar(12, 1.0f32.to_bits());
        v.set_vector(0, [1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits()]);
        v.set_int(0, 3);
        v
    }

    fn lighting() -> Lighting {
        let mut words = [0u32; LIGHTING_WORDS];
        for (k, w) in words.iter_mut().enumerate() {
            *w = (k as f32 * 0.01).to_bits();
        }
        words[0x74 / 4] = 0; // no colour slot in use
        Lighting { words, root: Some(0.5f32.to_bits()), functions: Default::default() }
    }

    fn key(implementation: usize) -> ItemKey {
        ItemKey { record: 1, shader: SHADER, section: 3, part: 2, implementation }
    }

    fn pass(layer: u8, inputs: LayerInputs) -> LayerPass {
        LayerPass { layer, stencil_off: false, texaccum: false, items: 0..0, remainder: 0, inputs }
    }

    fn item(owner: LayerOwner, implementation: usize, lighting: Option<Lighting>) -> LayerItem {
        LayerItem {
            slot: 4, key: key(implementation), level: 0, pass: 0, owner, model: u32::MAX, rows: 0..0, lighting,
            flags: frame_scene::PartFlags::NONE, subparts: None, refusal: None, prt: None,
        }
    }

    #[test]
    fn a_static_material_plans_each_pass_with_its_own_inputs() {
        let m = material(5, vec![vec![implementation(0, InputReads::default(), Vec::new())]], own_inputs());
        let mut lib = library(m);
        let d = plan_item(&pass(5, view_inputs()), &item(LayerOwner::Cluster(3), 0, None), &mut lib).unwrap();
        assert_eq!(d.passes, [PassDraw { level: 0, pass: 0, implementation: 0 }]);
        assert_eq!((d.section, d.part, d.slot), (3, 2, 4));
        assert_eq!(d.inputs, own_inputs());
        assert_eq!(lib.asked, [None], "resolved once, with the instance's own inputs");
        assert!(d.implementation(&d.passes[0]).is_some());
    }

    #[test]
    fn the_items_implementation_picks_among_several_and_one_without_a_vertex_shader_draws_nothing() {
        let mut silent = implementation(1, InputReads::default(), Vec::new());
        silent.vertex_shader = None;
        let several = vec![implementation(0, InputReads::default(), Vec::new()), silent];
        let one = vec![implementation(0, InputReads::default(), Vec::new())];
        let m = material(7, vec![several, one], own_inputs());
        let draw = |pass, implementation| PassDraw { level: 0, pass, implementation };
        // A structure item: every pass of the first level, as its set draws them.
        assert_eq!(passes_of(&m, 7, None, 0).unwrap(), [draw(0, 0), draw(1, 0)]);
        assert_eq!(passes_of(&m, 7, None, 1).unwrap(), [draw(1, 0)], "pass 0's implementation 1 draws nothing");
        assert_eq!(passes_of(&m, 7, None, 2).unwrap_err(), LayerRefusal::Implementation { pass: 0, count: 2, wanted: 2 });
        // An object item: its own pass alone.
        assert_eq!(passes_of(&m, 7, Some((0, 0)), 0).unwrap(), [draw(0, 0)], "pass 0 alone: the list's next item draws pass 1");
        assert_eq!(passes_of(&m, 7, Some((0, 1)), 0).unwrap(), [draw(1, 0)]);
        assert_eq!(passes_of(&m, 7, Some((0, 1)), 1).unwrap(), [draw(1, 0)], "pass 1's only implementation");
        assert_eq!(passes_of(&m, 7, Some((0, 0)), 1).unwrap_err(), LayerRefusal::NoPass, "pass 0's implementation 1 draws nothing");
        assert_eq!(passes_of(&m, 7, Some((0, 0)), 2).unwrap_err(), LayerRefusal::Implementation { pass: 0, count: 2, wanted: 2 });
        assert_eq!(passes_of(&m, 7, Some((0, 2)), 0).unwrap_err(), LayerRefusal::Pass { pass: 2, count: 2 });
        assert_eq!(passes_of(&m, 7, Some((1, 0)), 0).unwrap_err(), LayerRefusal::NoPass, "no level 1");
        assert_eq!(passes_of(&m, 8, None, 0).unwrap_err(), LayerRefusal::NoPass);
    }

    /// The guest's list holds one object item per pass, at the level the
    /// item names (`+0x14`, `+0x15`): each object item plans that one pass
    /// of that level, so a pass-0 item does not draw the later passes the
    /// list's own items draw again. A structure item plans every pass of
    /// the first level, which its layer set draws for the part.
    #[test]
    fn an_object_item_draws_only_its_own_pass_at_its_own_level() {
        let one = || vec![implementation(0, InputReads::default(), Vec::new())];
        let mut m = material(5, vec![one(), one()], own_inputs());
        let mut far = m.layers[0].clone();
        far.lod = 1;
        far.passes.truncate(1);
        far.passes[0].pass = TagId(0xe000_0300);
        m.layers.push(far);
        let mut lib = library(m);
        let five = pass(5, view_inputs());
        let planned = |lib: &mut Library, level, n| {
            plan_item(&five, &LayerItem { level, pass: n, ..item(LayerOwner::Object(InstanceKey(9)), 0, Some(lighting())) }, lib)
        };
        let zero = planned(&mut lib, 0, 0).unwrap();
        assert_eq!(zero.passes, [PassDraw { level: 0, pass: 0, implementation: 0 }], "pass 0 only, not pass 1 again");
        let first = planned(&mut lib, 0, 1).unwrap();
        assert_eq!(first.passes, [PassDraw { level: 0, pass: 1, implementation: 0 }]);
        let far = planned(&mut lib, 1, 0).unwrap();
        assert_eq!(far.passes, [PassDraw { level: 1, pass: 0, implementation: 0 }]);
        assert!(far.implementation(&far.passes[0]).is_some(), "level 1's pass resolves");
        assert_eq!(planned(&mut lib, 1, 1).unwrap_err(), LayerRefusal::Pass { pass: 1, count: 1 }, "level 1 has one pass");
        let structure = LayerItem { level: 1, pass: 1, ..item(LayerOwner::Cluster(3), 0, None) };
        let d = plan_item(&five, &structure, &mut lib).unwrap();
        assert_eq!(d.passes.iter().map(|p| (p.level, p.pass)).collect::<Vec<_>>(), [(0, 0), (0, 1)], "a structure item: the set's passes");
    }

    #[test]
    fn view_and_lighting_inputs_are_given_and_the_material_is_resolved_with_them() {
        let reads = InputReads { scalars: 1 << 12 | 1 << 21 | 1 << 23, vectors: 1 << 0 | 1 << 15 | 1 << 3, ints: 1 << 0 | 1 << 4 };
        let m = material(1, vec![vec![implementation(0, reads, Vec::new())]], own_inputs());
        let mut lib = library(m);
        let l = lighting();
        let d = plan_item(&pass(1, view_inputs()), &item(LayerOwner::Object(InstanceKey(9)), 0, Some(l)), &mut lib).unwrap();
        assert_eq!(d.inputs.scalars[12], 1.0, "the view's");
        assert_eq!(d.inputs.scalars[21], 0.5, "the shader's own stays");
        assert_eq!(d.inputs.scalars[23], f32::from_bits(scalar_input(23, Some(&l)).unwrap()), "the lighting's");
        assert_eq!(d.inputs.vectors[0], [1.0, 2.0, 3.0]);
        assert_eq!(d.inputs.vectors[15], l.vector(0x30).map(f32::from_bits));
        assert_eq!(d.inputs.vectors[3], [0.75; 3], "no colour slot in use: the default colour");
        assert_eq!((d.inputs.ints[0], d.inputs.ints[4]), (3, 2));
        assert_eq!(lib.asked.len(), 2, "resolved again with the draw's inputs");
        assert_eq!(lib.asked[1].as_ref(), Some(&d.inputs));
        assert_eq!(d.material.inputs, d.inputs);
    }

    #[test]
    fn a_structure_item_draws_with_no_lighting_and_an_input_nothing_gives_is_named() {
        let reads = InputReads { scalars: 1 << 23, vectors: 1 << 14, ints: 0 };
        let m = material(5, vec![vec![implementation(0, reads, Vec::new())]], own_inputs());
        let d = plan_item(&pass(5, view_inputs()), &item(LayerOwner::Placement(1), 0, Some(lighting())), &mut library(m)).unwrap();
        assert_eq!(d.inputs.scalars[23], 1.0, "1 without a lighting");
        assert_eq!(d.inputs.vectors[14], [0.25; 3], "the default vector");
        let reads = InputReads { scalars: 1 << 17, ..Default::default() };
        let m = material(5, vec![vec![implementation(0, reads, Vec::new())]], own_inputs());
        let r = plan_item(&pass(5, view_inputs()), &item(LayerOwner::Cluster(1), 0, None), &mut library(m)).unwrap_err();
        assert_eq!(r, LayerRefusal::Input { pass: 0, input: Input::Scalar(17) });
        let reads = InputReads { scalars: 1 << 37, ..Default::default() };
        let m = material(5, vec![vec![implementation(0, reads, Vec::new())]], own_inputs());
        let r = plan_item(&pass(5, view_inputs()), &item(LayerOwner::Cluster(1), 0, None), &mut library(m)).unwrap_err();
        assert_eq!(r, LayerRefusal::Input { pass: 0, input: Input::Scalar(37) }, "the root value needs a lighting");
    }

    pub(crate) fn identity(range: [f32; 2], flags: u8) -> Vec<u8> {
        let mut b = vec![0u8, flags, 0, 0];
        b.extend(range[0].to_le_bytes());
        b.extend(range[1].to_le_bytes());
        b.extend([0u8; 8]);
        b
    }

    pub(crate) fn timed(period: f32, function: Vec<u8>) -> AnimatedProperty {
        AnimatedProperty { input: 0, input_a: 0, input_b: period.to_bits(), function }
    }

    #[test]
    fn a_game_time_property_wraps_its_time_over_its_period_and_maps_onto_its_range() {
        let p = timed(4.0, identity([10.0, 20.0], 0));
        // 10 s over 4 s is 2.5: wrapped to 0.5, mapped onto 10..20.
        assert_eq!(property_value(&p, 0, Some(10.0), false), Ok(15.0));
        let raw = timed(4.0, identity([10.0, 20.0], 0x10));
        assert_eq!(property_value(&raw, 0, Some(10.0), false), Ok(0.5), "a raw output is not mapped");
        assert_eq!(property_value(&p, 0, None, false), Err(LayerRefusal::NoTime));
        let object = AnimatedProperty { input: 1, ..p.clone() };
        assert_eq!(property_value(&object, 3, Some(10.0), false), Err(LayerRefusal::ObjectAnimation { property: 3 }));
        let ranged = timed(4.0, identity([0.0, 1.0], 1));
        assert!(property_value(&ranged, 0, Some(10.0), false).is_ok(), "no lighting record: range input 0");
        assert_eq!(property_value(&ranged, 0, Some(10.0), true), Err(LayerRefusal::ObjectAnimation { property: 0 }));
        let bad = timed(4.0, vec![0u8; 3]);
        assert_eq!(property_value(&bad, 2, Some(10.0), false), Err(LayerRefusal::Property { property: 2 }));
    }

    /// Waves 9 and 10 take adjacent bytes of their own tables through
    /// 0x0017c900's ordinary interpolation branch at 0x0017c9e9.
    #[test]
    fn an_engine_wave_samples_once_the_game_installs_its_tables() {
        use tags::effects::function::{TABLE_LEN, Tables};
        let property = |wave| {
            let mut f = vec![3u8, 0, wave, 0];
            f.extend(0.0f32.to_le_bytes());
            f.extend(1.0f32.to_le_bytes());
            f.extend([0u8; 8]);
            for w in [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0] {
                f.extend(w.to_le_bytes());
            }
            timed(1.0, f)
        };
        // At period 1, the engine's 1024/28 scale selects index 0,
        // a quarter of the way to index 1.
        let time = Some(7.0 / 1024.0);
        for wave in [9, 10] {
            assert_eq!(property_value(&property(wave), 1, time, false), Err(LayerRefusal::Wave { property: 1, wave }));
        }
        let mut slab = Tables::procedural_slab();
        slab[9 * TABLE_LEN] = 255;
        slab[10 * TABLE_LEN + 1] = 255;
        Tables::install_engine_slab(&slab).unwrap();
        assert_eq!(property_value(&property(9), 1, time, false), Ok(0.75));
        assert_eq!(property_value(&property(10), 1, time, false), Ok(0.25));
    }

    pub(crate) fn animated(kind: AnimationKind, refs: &[(i16, i16)]) -> AnimatedTarget {
        AnimatedTarget {
            kind,
            pixel_register: (kind == AnimationKind::PixelConstant).then_some((false, 0)),
            binding: AnimationBinding { target: 0, b1: 0, b2: 0, properties: 0 },
            properties: refs.iter().map(|&(property, component)| PropertyRef { property, component }).collect(),
            stages: Vec::new(),
        }
    }

    #[test]
    fn constant_animations_take_their_values_and_other_kinds_are_named() {
        // Only the first reference feeds a direct constant. The register and
        // component come entirely from the target word (c[18].z here).
        let mut a = animated(AnimationKind::VertexConstant, &[(0, 3), (99, 2)]);
        a.binding.target = 0x50;
        a.binding.b2 = 0xff;
        let m = material(8, vec![vec![implementation(0, InputReads::default(), vec![a])]], own_inputs());
        let mut lib = library(m);
        lib.instance.properties = vec![timed(4.0, identity([0.0, 2.0], 0))];
        let item0 = item(LayerOwner::Cluster(1), 0, None);
        for (seconds, expected) in [(10., 1.), (11., 1.5), (8., 0.)] {
            let mut pass = pass(8, view_inputs());
            pass.inputs.time = Some(seconds);
            let d = plan_item(&pass, &item0, &mut lib).unwrap();
            assert_eq!(d.implementation(&d.passes[0]).unwrap().vertex_constants[0].value, [0., 0., expected, 0.]);
            assert_eq!(d.material.layers[0].passes[0].implementations[0].vertex_constants[0].value, [0.; 4]);
        }
        let b = frame_target(&[(1, 4)], &[(0, 0)]);
        let m = material(8, vec![vec![implementation(0, InputReads::default(), vec![b])]], own_inputs());
        let mut lib = library(m);
        lib.instance.properties = vec![timed(4.0, identity([0.0, 8.0], 0))];
        // A structure item's frame is the draw's, for the layer set to bind.
        let mut timed_pass = pass(8, view_inputs());
        timed_pass.inputs.time = Some(1.0);
        let d = plan_item(&timed_pass, &item(LayerOwner::Cluster(1), 0, None), &mut lib).unwrap();
        assert_eq!(d.frames(&d.passes[0]), [None, Some(2.0), None, None], "1 s over 4 s: a quarter of 0..8");
        let sampled = crate::fog_gpu::sampled_constants(&d).unwrap();
        assert_eq!(sampled[0].as_ref().unwrap().frames(), [None, Some(2.0), None, None]);
        // An object item's draw binds one image per stage: refused.
        let r = plan_item(&timed_pass, &item(LayerOwner::Object(frame_scene::InstanceKey(1)), 0, None), &mut lib).unwrap_err();
        assert_eq!(r, LayerRefusal::Animation { pass: 0, kind: AnimationKind::Bitmap });
        let c = animated(AnimationKind::PixelConstant, &[(5, 0)]);
        let m = material(8, vec![vec![implementation(0, InputReads::default(), vec![c])]], own_inputs());
        let r = plan_item(&pass(8, view_inputs()), &item(LayerOwner::Cluster(1), 0, None), &mut library(m)).unwrap_err();
        assert_eq!(r, LayerRefusal::Property { property: 5 }, "the instance has no property 5");
    }

    /// `c[18].z` over 0..2 on a 4 s period.
    pub(crate) fn animated_z() -> (AnimatedTarget, Vec<AnimatedProperty>) {
        let mut a = animated(AnimationKind::VertexConstant, &[(0, 0)]);
        a.binding.target = 0x50;
        (a, vec![timed(4.0, identity([0.0, 2.0], 0))])
    }

    #[test]
    fn a_pass_animation_compiles_at_clock_zero_and_samples_each_draws_clock() {
        let still = implementation(0, InputReads::default(), Vec::new());
        let (base, none) = PassAnimation::baseline(&still, &[], false, 0).unwrap();
        assert!(none.is_none(), "nothing animates");
        assert_eq!(base, still);

        let (target, props) = animated_z();
        let imp = implementation(0, InputReads::default(), vec![target]);
        let (base, animation) = PassAnimation::baseline(&imp, &props, false, 0).unwrap();
        assert!(base.animated.is_empty(), "compiled without its targets");
        assert_eq!(base.vertex_constants[0].value, [0.0; 4], "clock 0");
        let animation = animation.unwrap();
        let at = animation.sample(Some(11.0)).unwrap();
        let v = at.vertex(&shaders::vsh::VertexUniforms::default());
        assert_eq!(v.constants[18][2], 1.5, "11 s over 4 s wraps to 0.75 of 0..2");
        assert_eq!(animation.sample(None).unwrap_err(), LayerRefusal::NoTime);
        assert!(LayerRefusal::NoTime.is_animation() && !LayerRefusal::NoPass.is_animation());

        // Without the instance's property the pass does not compile.
        let r = PassAnimation::baseline(&imp, &[], false, 0).unwrap_err();
        assert_eq!(r, LayerRefusal::Property { property: 0 });
        // A ranged curve reads an object's function values: the pass
        // compiles from a zero baseline, and a draw gives it the object's
        // (`sample_with_inputs`) or refuses (`sample`).
        let mut ranged = props.clone();
        ranged[0].function[1] = 1;
        assert!(PassAnimation::baseline(&imp, &ranged, false, 0).is_ok());
        let (_, animation) = PassAnimation::baseline(&imp, &ranged, true, 0).unwrap();
        let animation = animation.unwrap();
        assert_eq!(animation.sample(Some(11.0)).unwrap_err(), LayerRefusal::ObjectAnimation { property: 0 });
        assert!(animation.sample_with_inputs(Some(11.0), &|_| Some(0.5)).is_ok());
        assert_eq!(
            animation.sample_with_inputs(Some(11.0), &|_| None).unwrap_err(),
            LayerRefusal::ObjectAnimation { property: 0 }
        );
    }

    /// `0x0001b230` asks the provider for the range input whatever the
    /// function, but only a ranged function reads it: an unranged
    /// game-time property samples from the clock with a provider that
    /// gives no name at all, and a ranged one takes the provider's value
    /// of its range input (name 0 here) as `y`.
    #[test]
    fn only_a_ranged_function_asks_the_provider_for_its_range_input() {
        let (target, props) = animated_z();
        let imp = implementation(0, InputReads::default(), vec![target]);
        let (_, animation) = PassAnimation::baseline(&imp, &props, true, 0).unwrap();
        let animation = animation.unwrap();
        let (at, _) = animation.sample_with_inputs(Some(11.0), &|_| None).unwrap();
        assert_eq!(at.vertex(&shaders::vsh::VertexUniforms::default()).constants[18][2], 1.5, "the clock's 0.75 of 0..2");

        let mut ranged = props.clone();
        ranged[0].function[1] = 1;
        let (_, animation) = PassAnimation::baseline(&imp, &ranged, true, 0).unwrap();
        let animation = animation.unwrap();
        assert_eq!(
            animation.sample_with_inputs(Some(11.0), &|_| None).unwrap_err(),
            LayerRefusal::ObjectAnimation { property: 0 },
            "a ranged curve needs its range input's value"
        );
        let asked = std::cell::RefCell::new(Vec::new());
        animation.sample_with_inputs(Some(11.0), &|name| {
            asked.borrow_mut().push(name);
            Some(0.0)
        }).unwrap();
        assert_eq!(*asked.borrow(), [0], "the range input, name 0, and nothing for the clock's x");
    }

    #[test]
    fn colour_and_scalar_bindings_share_a_default_and_preserve_each_others_lanes() {
        let mut rgb = animated(AnimationKind::VertexConstant, &[(0, 99)]);
        rgb.binding.target = (4 << 5) | 9;
        let mut alpha = animated(AnimationKind::VertexConstant, &[(1, 99)]);
        alpha.binding.target = (3 << 5) | 9;
        let imp = implementation(0, InputReads::default(), vec![alpha, rgb]);
        let mut palette = identity([f32::from_bits(0xff00_8000), 0.], 0x20);
        palette[16..20].copy_from_slice(&0xff80_0080u32.to_le_bytes());
        let props = [timed(2., palette), timed(2., identity([2., 8.], 0))];
        let out = sample_constants(&imp, &props, Some(1.), false, 0).unwrap();
        let reg = out.vertex_defaults[0];
        assert_eq!((reg.index, reg.written), (9, 15));
        assert_eq!(reg.value, [64.0 / 255.0, 64.0 / 255.0, 64.0 / 255.0, 5.0]);
    }

    #[test]
    fn transform_binding_uses_the_bitmap_slots_fields_without_sampling_its_own_property() {
        let mut slot = animated(AnimationKind::Bitmap, &[(0, 3), (1, 6)]);
        slot.binding.target = 3;
        let mut vertex = animated(AnimationKind::VertexConstant, &[(9, 0)]);
        let word: u16 = 4 | 16 | (20 << 5) | (3 << 10);
        [vertex.binding.target, vertex.binding.b1] = word.to_le_bytes();
        let props = [timed(2., identity([3., 5.], 0)), timed(2., identity([8., 12.], 0))];
        let imp = implementation(0, InputReads::default(), vec![slot, vertex]);
        let out = sample_constants(&imp, &props, Some(1.), false, 0).unwrap();
        let reg = out.vertex_constants.iter().find(|r| r.index == 22).unwrap();
        assert_eq!(reg.value, [0., 0., 4., 10.]);
        assert_eq!(reg.written, 15);
    }

    /// `0x0001b0a0`'s frame to image: below 1e-4 image 0, else the floor of
    /// the remainder over the image count; a negative remainder, a
    /// non-finite frame or no images bind the rasterizer default texture
    /// (`None`).
    #[test]
    fn a_frame_selects_the_floor_of_its_remainder_over_the_image_count() {
        assert_eq!(frame_image(0.0, 4), Some(0));
        assert_eq!(frame_image(5e-5, 4), Some(0), "too small to wrap");
        assert_eq!(frame_image(-5e-5, 4), Some(0));
        assert_eq!(frame_image(-0.001, 4), None, "past 1e-4 a negative remainder");
        assert_eq!(frame_image(2.75, 4), Some(2));
        assert_eq!(frame_image(5.5, 4), Some(1), "wraps");
        assert_eq!(frame_image(4.0, 4), Some(0));
        assert_eq!(frame_image(3.0, 1), Some(0), "a one-image bitmap always binds image 0");
        assert_eq!(frame_image(0.9, 1), Some(0));
        assert_eq!(frame_image(-1.5, 4), None, "fmod keeps the sign: the default texture");
        assert_eq!(frame_image(2.0, 0), None, "no images");
        assert_eq!(frame_image(f32::NAN, 4), None);
        assert_eq!(frame_image(f32::INFINITY, 4), None);
        assert_eq!(frame_image(f32::from_bits(4.0f32.to_bits() - 1), 4), Some(3), "just below the count");
        assert_eq!(frame_image(1e-5, 0), None, "no images: even image 0 is the default texture");
    }

    fn frame_target(stages: &[(u8, u32)], refs: &[(i16, i16)]) -> AnimatedTarget {
        let mut t = animated(AnimationKind::Bitmap, refs);
        t.binding.target = 5;
        t.stages = stages.iter().map(|&(stage, images)| tags_material::FrameStage { stage, images }).collect();
        t
    }

    #[test]
    fn a_constant_frame_below_the_small_frame_binds_image_zero_where_frames_are_not_bound() {
        let constant = |lo: f32| {
            let mut f = identity([lo, lo], 0);
            f[0] = 1;
            f.extend([0u8; 8]);
            f
        };
        let target = frame_target(&[(1, 4)], &[(0, 0), (1, 1)]);
        let imp = implementation(0, InputReads::default(), vec![target]);
        let held = [timed(4.0, constant(0.0)), timed(4.0, identity([0.0, 1.0], 0))];
        let r = sample_constants(&imp, &held, Some(3.0), false, 0);
        assert!(r.is_ok(), "image 0 at every clock: {:?}", r.err());
        let moving = [timed(4.0, identity([0.0, 8.0], 0)), held[1].clone()];
        assert!(matches!(
            sample_constants(&imp, &moving, Some(3.0), false, 0),
            Err(LayerRefusal::Animation { kind: AnimationKind::Bitmap, .. })
        ));
        let off = [timed(4.0, constant(2.0)), held[1].clone()];
        assert!(sample_constants(&imp, &off, Some(3.0), false, 0).is_err(), "a held frame past image 0");
    }

    /// A bitmap animation's component 0 is each of its stages' frame;
    /// components 1..7 stay the slot's transform; 8 and 9 (slot `+0x38`,
    /// `+0x3c`, never read) are taken without effect, even where frames
    /// are not bound.
    #[test]
    fn a_bitmap_animation_mixes_frame_transform_and_unread_components() {
        let props = [
            timed(4.0, identity([0.0, 8.0], 0)),
            timed(2.0, identity([3.0, 5.0], 0)),
            // Never sampled: a function that does not parse.
            timed(2.0, vec![0xff; 2]),
        ];
        let target = frame_target(&[(0, 6), (2, 6)], &[(0, 0), (1, 1), (2, 8), (2, 9)]);
        let imp = implementation(0, InputReads::default(), vec![target]);
        let (_, frames) = sample_with_frames(&imp, &props, Some(2.0), false, 0).unwrap();
        assert_eq!(frames, [Some(4.0), None, Some(4.0), None], "2 s over 4 s: half of 0..8");
        // Without frames bound, component 0 refuses as before.
        assert_eq!(
            sample_constants(&imp, &props, Some(2.0), false, 0).unwrap_err(),
            LayerRefusal::Animation { pass: 0, kind: AnimationKind::Bitmap }
        );
        // Only the unread components: nothing to bind, nothing refused.
        let unread = frame_target(&[(0, 6)], &[(2, 8), (2, 9)]);
        let imp = implementation(0, InputReads::default(), vec![unread]);
        assert!(sample_constants(&imp, &props, Some(2.0), false, 0).is_ok());
        let (_, frames) = sample_with_frames(&imp, &props, Some(2.0), false, 0).unwrap();
        assert_eq!(frames, [None; 4]);
    }

    /// A pass made for frames samples them per draw and names each frame
    /// stage's image count; one made without them refuses the frame.
    #[test]
    fn a_frame_pass_animation_samples_frames_and_counts_images() {
        let props = [timed(4.0, identity([0.0, 8.0], 0))];
        let imp = implementation(0, InputReads::default(), vec![frame_target(&[(1, 3)], &[(0, 0)])]);
        let (_, animation) = PassAnimation::baseline_with_frames(&imp, &props, true, 0).unwrap();
        let animation = animation.unwrap();
        assert_eq!(animation.frame_counts(), [None, Some(3), None, None]);
        let (_, frames) = animation.sample_with_frames(Some(3.0)).unwrap();
        assert_eq!(frames[1], Some(6.0));
        assert_eq!(frame_image(6.0, 3), Some(0));
        assert_eq!(
            PassAnimation::baseline(&imp, &props, true, 0).unwrap_err(),
            LayerRefusal::Animation { pass: 0, kind: AnimationKind::Bitmap }
        );
    }

    /// A bitmap slot no stage of the pass binds (`stages` empty) has no
    /// draw that reads its frame, so a moving frame on it samples
    /// without frames bound: the Halo rings' shaders in a lit pass
    /// (`halo_inner_ring`, layers 12 and 13).
    #[test]
    fn a_moving_frame_on_a_slot_no_stage_binds_is_not_refused() {
        let props = [timed(4.0, identity([0.0, 8.0], 0))];
        let imp = implementation(0, InputReads::default(), vec![frame_target(&[], &[(0, 0)])]);
        assert!(sample_constants(&imp, &props, Some(3.0), false, 0).is_ok());
        let (base, animation) = PassAnimation::baseline(&imp, &props, false, 0).unwrap();
        assert!(base.animated.is_empty() && animation.is_some());
        assert!(animation.unwrap().sample(Some(3.0)).is_ok());
    }

    /// `0x00018560`: a stage-state binding `[stage, table index, 1, property]`
    /// samples its property and sets the state `ANIMATED_STAGE_STATES` names
    /// for the table index: the bump-environment matrix words as floats
    /// (the distortion particles' `BUMPENVMAT*`, `distortion_ripple` stage 1
    /// indices 4, 5 and 6), the colour states over their held low 24 bits.
    /// A caller that sets no stage states refuses.
    #[test]
    fn a_stage_state_animation_sets_its_state_words() {
        let bump = |index: u8, property: u8| {
            let mut t = animated(AnimationKind::StageState, &[(i16::from(property), 0)]);
            t.binding = AnimationBinding { target: 1, b1: index, b2: 1, properties: property };
            t
        };
        let mut border = animated(AnimationKind::StageState, &[(0, 0)]);
        border.binding = AnimationBinding { target: 1, b1: 2, b2: 1, properties: 0 };
        let mut imp = implementation(0, InputReads::default(), vec![bump(4, 0), bump(5, 1), bump(6, 1), border]);
        imp.stage_states = crate::engine_states::tests::implementation(Vec::new(), 2).stage_states;
        imp.stage_states[1].border_color = 0x4412_3456;
        let props = [timed(4.0, identity([0.0, 2.0], 0)), timed(4.0, identity([-1.0, 1.0], 0))];
        let (out, _, writes) = sample_with_frames_and_states(&imp, &props, Some(1.0), true, 0).unwrap();
        // 1 s over 4 s: a quarter of each range; index 6 is state 0x19.
        assert_eq!(
            writes,
            [
                (1, 0x16, 0.5f32.to_bits()),
                (1, 0x17, (-0.5f32).to_bits()),
                (1, 0x19, (-0.5f32).to_bits()),
                // Index 2 is BORDERCOLOR, a colour: 0.5 * 255 rounds to 128
                // (ties to even) into the alpha byte over the held colour.
                (1, 0x1d, 0x8012_3456),
            ]
        );
        assert_eq!(out.stage_states[1].border_color, 0x8012_3456, "the record follows");
        assert_eq!(out.stage_states[0], imp.stage_states[0]);
        assert_eq!(
            sample_with_frames(&imp, &props, Some(1.0), true, 0).unwrap_err(),
            LayerRefusal::Animation { pass: 0, kind: AnimationKind::StageState }
        );
        // A stage past the pass's records is refused.
        let mut past = imp.clone();
        past.stage_states.truncate(1);
        assert_eq!(
            sample_with_frames_and_states(&past, &props, Some(1.0), true, 0).unwrap_err(),
            LayerRefusal::Animation { pass: 0, kind: AnimationKind::StageState }
        );
    }

    /// The binding's size refresh reads the animated frame, so a stage
    /// size an engine constant reads would follow the clock: refused.
    #[test]
    fn an_animated_frame_under_a_size_constant_is_refused() {
        let props = [timed(4.0, identity([0.0, 8.0], 0))];
        let mut imp = implementation(0, InputReads::default(), vec![frame_target(&[(1, 3)], &[(0, 0)])]);
        imp.dimension_bindings.push(tags_material::EngineVertexConstant { bank: 1, reg: 2, mode: 9, stage: 2, source: 0 });
        assert_eq!(
            sample_with_frames(&imp, &props, Some(1.0), false, 3).unwrap_err(),
            LayerRefusal::FrameSize { pass: 3, slot: 5, stage: 1 }
        );
        imp.dimension_bindings[0].stage = 1; // stage 0's size: not the frame's
        assert!(sample_with_frames(&imp, &props, Some(1.0), false, 3).is_ok());
    }

    #[test]
    fn world_layers_draw_in_their_slots() {
        use frame_scene::ViewSlot;
        for layer in [1, 3, 5, 8, 20] {
            assert_eq!(world_slot(layer), Some(ViewSlot::OpaqueBase), "layer {layer}");
        }
        assert_eq!(world_slot(7), Some(ViewSlot::ShadowsAndLayer7), "after the object shadows");
        assert_eq!(world_slot(2), Some(ViewSlot::Layer2));
        assert_eq!(world_slot(17), Some(ViewSlot::Layer17), "after the flare query, before the post");
        assert!(world_slot(7) > world_slot(1) && world_slot(2) > world_slot(7) && world_slot(17) > world_slot(2));
        for layer in [4, 6, 10, 15, 16, 18] {
            assert_eq!(world_slot(layer), None, "layer {layer} is not a world layer");
        }
        assert!(WORLD_LAYERS.iter().all(|&l| world_slot(l).is_some()));
    }

    #[test]
    fn a_world_write_before_an_inheriting_object_keeps_its_material_upload() {
        for layer in [1, 17] {
            let writer = implementation(0, InputReads::default(), vec![]);
            let mut reader = implementation(1, InputReads::default(), vec![]);
            reader.vertex_constants.clear();
            let mut lib = library(material(layer as usize, vec![vec![writer, reader]], own_inputs()));
            let mut object = item(LayerOwner::Object(InstanceKey(1)), 1, None);
            object.slot = 5;
            let world = item(LayerOwner::Cluster(2), 0, None);
            let after = LayerItem { slot: 6, ..world.clone() };
            let pass = LayerPass { items: 0..3, ..pass(layer, view_inputs()) };
            let mut scene = FrameScene { layer_items: vec![world, object, after], ..Default::default() };
            let got = plan(&scene, &pass, &mut lib);
            assert_eq!(got.refused, [(4, LayerRefusal::MaterialConstant18)]);
            assert_eq!(got.draws.iter().map(|d| d.slot).collect::<Vec<_>>(), [5, 6]);
            scene.layer_items[1].key.implementation = 0;
            assert!(plan(&scene, &pass, &mut lib).refused.is_empty());
            scene.layer_items[1].key.shader ^= 1;
            assert!(plan(&scene, &pass, &mut lib).refused.contains(&(4, LayerRefusal::MaterialConstant18)));
        }
    }

    #[test]
    fn a_scene_layer_plans_its_items_in_order_and_names_the_rest() {
        let m = material(20, vec![vec![implementation(0, InputReads::default(), Vec::new())]], own_inputs());
        let mut lib = library(m);
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        };
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        b.push_layer(pass(20, view_inputs())).unwrap();
        b.push_layer_item(item(LayerOwner::Cluster(1), 0, None), &[]).unwrap();
        let other = LayerItem { slot: 6, key: ItemKey { shader: 0xe000_0099, ..key(0) }, ..item(LayerOwner::Cluster(2), 0, None) };
        b.push_layer_item(other, &[]).unwrap();
        let s = b.seal(Stamp::default()).unwrap();
        let p = &s.layers_of(&s.views[0])[0];
        let got = plan(&s, p, &mut lib);
        assert_eq!(got.draws.iter().map(|d| d.slot).collect::<Vec<_>>(), [4]);
        assert_eq!(got.refused.len(), 1);
        assert_eq!((got.refused[0].0, got.refused[0].1.name()), (6, "material"));
        let mut by_cause: HashMap<&str, u32> = HashMap::new();
        for (_, r) in &got.refused {
            *by_cause.entry(r.name()).or_default() += 1;
        }
        assert_eq!(by_cause["material"], 1);
        let three = pass(3, view_inputs());
        assert_eq!(plan_item(&three, &item(LayerOwner::Cluster(1), 0, None), &mut lib).unwrap_err(), LayerRefusal::Layer(3));
        assert!(planned(BLOOM_LAYER) && !planned(16) && !planned(3), "layer 17 is planned; 3 and 16 are other stages'");
        assert!(planned(OVERLAY_LAYER), "layer 2 is planned");
    }

    #[test]
    fn every_planned_layer_is_loaded_once_and_layer_3_and_the_late_passes_are_not() {
        let all: Vec<u8> = planned_layers().collect();
        assert_eq!(all, [1, 5, 7, 8, 20, 2, 17]);
        assert!(all.iter().all(|&l| planned(l)));
        for other in [3, 6, 15, 16, 18, 19, 21] {
            assert!(!planned(other), "layer {other} is another stage's");
        }
    }

    #[test]
    fn overlay_uses_the_current_views_inputs_for_each_layer_call() {
        let reads = InputReads { scalars: 1 << 12, ..Default::default() };
        let mut lib = library(material(2, vec![vec![implementation(0, reads, Vec::new())]], own_inputs()));
        let placement = item(LayerOwner::Placement(1), 0, None);
        for value in [0.25_f32, 0.75] {
            let mut inputs = view_inputs();
            inputs.set_scalar(12, value.to_bits());
            let draw = plan_item(&pass(OVERLAY_LAYER, inputs), &placement, &mut lib).unwrap();
            assert_eq!(draw.inputs.scalars[12], value);
        }
    }

    #[test]
    fn a_layer_2_item_plans_as_the_other_scene_layers() {
        let m = material(2, vec![vec![implementation(0, InputReads::default(), Vec::new())]], own_inputs());
        let mut lib = library(m);
        let d = plan_item(&pass(OVERLAY_LAYER, view_inputs()), &item(LayerOwner::Cluster(3), 0, None), &mut lib).unwrap();
        assert_eq!(d.layer, OVERLAY_LAYER);
        assert_eq!(d.passes, [PassDraw { level: 0, pass: 0, implementation: 0 }]);
        assert_eq!(d.inputs, own_inputs());
        let other = plan_item(&pass(OVERLAY_LAYER, view_inputs()), &LayerItem { key: ItemKey { shader: 0xe000_0099, ..key(0) }, ..item(LayerOwner::Cluster(3), 0, None) }, &mut lib);
        assert_eq!(other.unwrap_err().name(), "material", "a shader that does not resolve is named");
    }

    /// A shader whose pass puts the draw's scalar 12 in its engine
    /// attribute default `v[10]` (as Beaver Creek's `bc_carve`, layer 2's
    /// `shaders\shader_passes\overlay\overlay`, puts an engine input).
    struct PerDraw(Material);

    impl Materials for PerDraw {
        fn material(&mut self, _shader: u32, inputs: Option<&EngineInputs>) -> Result<Arc<Material>, String> {
            let mut m = self.0.clone();
            let value = inputs.map_or(0.0, |i| i.scalars[12]);
            m.layers[0].passes[0].implementations[0].vertex_defaults[0].value = [value; 4];
            Ok(Arc::new(m))
        }
        fn instance(&mut self, _shader: u32) -> Result<Arc<Instance>, String> {
            Ok(Arc::new(Instance::default()))
        }
    }

    /// A structure part whose pass reads an engine input per draw draws
    /// with the registers of its material resolved with the draw's inputs
    /// (the view's, no lighting): the sample over the load's program.
    #[test]
    fn a_structure_pass_reading_a_per_draw_input_is_sampled_from_its_draws_resolution() {
        let reads = InputReads { scalars: 1 << 12, ..Default::default() };
        let mut imp = implementation(0, reads, Vec::new());
        imp.vertex_defaults = vec![Register { index: 10, value: [0.0; 4], written: 0xf, origin: Origin::Engine }];
        let mut lib = PerDraw(material(usize::from(OVERLAY_LAYER), vec![vec![imp]], own_inputs()));
        let mut view = view_inputs();
        view.set_scalar(12, 0.75f32.to_bits());
        let d = plan_item(&pass(OVERLAY_LAYER, view), &item(LayerOwner::Cluster(3), 0, None), &mut lib).unwrap();
        let sampled = crate::fog_gpu::sampled_constants(&d).expect("a per-draw pass is sampled");
        let [Some(sample)] = sampled.as_slice() else { panic!("one sampled pass") };
        let uniforms = sample.vertex(&shaders::vsh::VertexUniforms::default());
        assert_eq!(uniforms.defaults[10], [0.75; 4], "the draw's scalar 12");
        // A pass reading nothing per draw keeps the program's own registers.
        let still = material(5, vec![vec![implementation(0, InputReads::default(), Vec::new())]], own_inputs());
        let d = plan_item(&pass(5, view_inputs()), &item(LayerOwner::Cluster(3), 0, None), &mut library(still)).unwrap();
        assert!(crate::fog_gpu::sampled_constants(&d).is_none());
    }

    /// The input key names the values of the inputs read, so the hosts'
    /// caches resolve once per distinct set; it starts again past its cap.
    #[test]
    fn a_per_draw_resolution_is_kept_by_the_values_of_the_inputs_read() {
        let reads = InputReads { scalars: 1 << 12, vectors: 1 << 0, ints: 1 << 4 };
        let m = material(2, vec![vec![implementation(0, reads, Vec::new())], vec![implementation(0, InputReads::default(), Vec::new())]], own_inputs());
        assert_eq!(material_reads(&m), reads, "the union over every implementation");
        let mut inputs = own_inputs();
        inputs.scalars[12] = 0.5;
        let key = input_key(reads, &inputs);
        assert_eq!(key.len(), 1 + 3 + 1);
        inputs.scalars[13] = 9.0;
        assert_eq!(input_key(reads, &inputs), key, "an input not read");
        inputs.scalars[12] = 0.25;
        assert_ne!(input_key(reads, &inputs), key);
        let mut cache = DrawnCache::<u32>::default();
        cache.insert((SHADER, key.clone()), 7);
        assert_eq!(cache.get(&(SHADER, key.clone())), Some(7));
        assert_eq!(cache.get(&(SHADER + 1, key.clone())), None, "another shader");
        let cap = DrawnCache::<u32>::CAP as u32;
        for n in 1..cap {
            cache.insert((n, Vec::new()), n);
        }
        assert_eq!(cache.len(), DrawnCache::<u32>::CAP);
        cache.insert((cap, Vec::new()), cap);
        assert_eq!(cache.len(), 1, "full: the cache starts again");
        assert_eq!(cache.get(&(SHADER, key)), None);
    }
}
