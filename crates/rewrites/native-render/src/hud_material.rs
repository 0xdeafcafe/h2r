//! A HUD widget's shader as the overlay draws it, resolved from the tags
//! with no guest shader setup (docs/graphics/retire-d3d.md, slice R6;
//! docs/graphics/native-hud-overlay.md, "The material in Rust").
//!
//! The HUD shader quad `0x0022a664` sets the HUD's input provider
//! (`0x0001bd50` with `0x005021d0`: context, callback `0x0022ace7`) and
//! begins the widget's shader (`0x0001bbf0`), whose setup evaluates the
//! shader's animated properties through that provider (`0x0001b230`).
//! [`HudShader`] is the same material read from the map: the one pass
//! implementation the shader draws, its texture stages, its entry render
//! and stage states, and its combiner words with each draw's animated
//! constants and frames ([`HudShader::sample`]). A shader whose engine
//! inputs change per draw is resolved again with the draw's
//! ([`HudShader::draw_inputs`], [`HudShader::resolve_with`]), as the layer
//! planner resolves an item's. A shader whose setup reads anything else
//! (a texture the engine supplies other than the widget's bitmap or the
//! text stage, an animated render or stage state, an engine-driven state)
//! is refused by name.

use frame_scene::{OverlayBlend, OverlayTexture, Sampler};
use gfx::state::{RenderState, RenderStateType, TextureAddress, TextureFilter};
use gfx::xdk::{HALO2_BUILD, RenderStateTable};
use map::TagId;
use scene_extract::GuestRead;
use scene_extract::layout::layer_inputs;
use tags::material::{AnimationKind, EngineInputs, ResolvedImplementation, ShaderLibrary, TextureSource};
use tags::shader::AnimatedProperty;

use crate::layer_pass::{
    FRAME_COMPONENT, Input, LayerRefusal, ObjectInputs, frame_image, give, sample_with_inputs_and_frames,
};
use crate::object_lighting::{Lighting, LightingRead, ShaderValues};

/// The lighting record the HUD shader quad makes current (`0x0001bd50`
/// with `0x005021d0`, after clearing it with 0): the HUD's input provider,
/// whose colour slots (`+0x64`, four packed `0x00RRGGBB` words, count
/// `+0x74`) the emblem draws fill (`0x001392f8` packs the four emblem
/// colours through `0x00131ed0` and sets the count to 4). Vector inputs
/// 3, 4, 21 and 22 read those slots (`crate::object_lighting`).
pub const HUD_LIGHTING: u32 = 0x0050_21d0;

/// The engine texture `0x00019530` binds from the HUD's bitmap
/// (`[0x004e6978]` datum, `[0x004e697c]` image; jump-table entry 15,
/// `0x00019817`), which the quad sets before the shader begins.
pub const WIDGET_BITMAP_SOURCE: u8 = 16;

/// The engine texture a HUD text shader's stage 0 names (`text_flash`,
/// `dim_text_flash`: `h2 shader <map> 'ui\hud\shaders\text_flash'`).
/// `0x00019530` binds `[[0x00485a80] + 0x14]` for it (entry 14,
/// `0x000197fb`); the string draw's batch then binds the glyph cache to
/// stage 0 in its place (`0x00035b90`) and keeps the shader's combiner
/// (`+0x97`), so the stage samples the glyphs.
pub const TEXT_STAGE_SOURCE: u8 = 15;

/// Why a HUD shader stays on the guest's setup.
#[derive(Clone, Debug, PartialEq)]
pub enum HudRefusal {
    /// The material does not resolve from the map.
    Material(String),
    /// Not exactly one pass implementation across the template's layers:
    /// which one the quad's `0x0001bbf0` call selects is not read.
    Implementations(usize),
    /// The draw does not give an engine input the implementation reads
    /// (`layer_pass::give`: the view's from the render context, the
    /// lighting's from [`HUD_LIGHTING`]).
    EngineInputs(Input),
    /// An engine-driven render or stage state (`0x0001a170`, `0x0001ab50`).
    EngineStates,
    /// An animated render or stage state.
    AnimatedState(AnimationKind),
    /// A stage whose texture is neither the widget's bitmap, an instance
    /// bitmap nor none, or whose animated frame binds no image of its
    /// bitmap.
    Texture { stage: usize },
    /// A render state the overlay needs is not set by the implementation,
    /// or a value `gfx` does not decode.
    State(&'static str),
    /// An animated constant did not sample (the provider's value of an
    /// input did not read, a curve that did not parse).
    Animation(&'static str),
}

impl HudRefusal {
    pub fn name(&self) -> &'static str {
        match self {
            HudRefusal::Material(_) => "material",
            HudRefusal::Implementations(_) => "implementations",
            HudRefusal::EngineInputs(_) => "engine_inputs",
            HudRefusal::EngineStates => "engine_states",
            HudRefusal::AnimatedState(_) => "animated_state",
            HudRefusal::Texture { .. } => "texture",
            HudRefusal::State(_) => "state",
            HudRefusal::Animation(_) => "animation",
        }
    }
}

/// The overlay state an implementation's entry render states give: what
/// the capture reads from the device at the draw (`game::hud_overlay`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudState {
    pub blend: OverlayBlend,
    /// RGBA, 0 to 1, for a blend that names the constant; zero otherwise.
    pub blend_constant: [f32; 4],
    /// Alpha compare and reference when the test is on.
    pub alpha_test: Option<(u32, u8)>,
    /// The Xbox per-channel write mask.
    pub color_write: u32,
}

/// One HUD shader, resolved once per map.
#[derive(Clone, Debug)]
pub struct HudShader {
    pub shader: TagId,
    implementation: ResolvedImplementation,
    properties: Vec<AnimatedProperty>,
    /// Each stage's texture, the widget's bitmap as [`StageTexture::Widget`].
    pub stages: [StageTexture; 4],
    /// Each stage's sampler, for the stages with a texture.
    pub samplers: [Sampler; 4],
    /// Stages discarding samples whose alpha is zero (stage state bit 2).
    pub alpha_kill: u8,
    pub state: HudState,
    /// The image count of each stage an animated frame reaches
    /// (`tags::material::FrameStage::images`), `None` for the others.
    frame_counts: [Option<u32>; 4],
    /// The instance's own engine inputs (integers 4 and 5, scalar 21) and
    /// its two input scales (`shad +0x44`, `+0x48`): what a draw's inputs
    /// start from ([`HudShader::draw_inputs`]).
    own: EngineInputs,
    values: ShaderValues,
}

/// One draw's sampled material: the combiner words and each stage's
/// texture, an animated frame's image put in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudSample {
    pub words: [u32; 60],
    pub stages: [StageTexture; 4],
}

/// What a stage samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StageTexture {
    #[default]
    None,
    /// The quad's own bitmap and image (engine source [`WIDGET_BITMAP_SOURCE`]).
    Widget,
    /// An instance bitmap.
    Bitmap { tag: u32, image: u16 },
    /// The text stage (engine source [`TEXT_STAGE_SOURCE`]): the glyphs
    /// of the string drawn. No widget quad samples it.
    Glyphs,
}

impl StageTexture {
    /// The overlay texture this stage binds for a quad of `bitmap`'s `image`.
    pub fn overlay(self, bitmap: u32, image: u16) -> Option<OverlayTexture> {
        match self {
            StageTexture::None | StageTexture::Glyphs => None,
            StageTexture::Widget => Some(OverlayTexture::Bitmap { tag: bitmap, image }),
            StageTexture::Bitmap { tag, image } => Some(OverlayTexture::Bitmap { tag, image }),
        }
    }
}

impl HudShader {
    /// Resolves `shader` from the map's library with the instance's own
    /// inputs.
    pub fn resolve(lib: &mut ShaderLibrary, shader: TagId) -> Result<HudShader, HudRefusal> {
        Self::resolve_with(lib, shader, None)
    }

    /// Resolves `shader` with `inputs` (`None`: the instance's own), as
    /// the layer planner resolves an item's material with its draw's
    /// inputs: the resolver bakes the engine-driven constants (`0x00019ca0`,
    /// `0x00019be0`) and selects the variant from them, so the words are
    /// the ones the draw uploads.
    pub fn resolve_with(
        lib: &mut ShaderLibrary,
        shader: TagId,
        inputs: Option<EngineInputs>,
    ) -> Result<HudShader, HudRefusal> {
        let material = lib.material(shader, inputs).map_err(|e| HudRefusal::Material(e.to_string()))?;
        let mut all = material.layers.iter().flat_map(|l| &l.passes).flat_map(|p| &p.implementations);
        let count = all.clone().count();
        let (Some(imp), 1) = (all.next(), count) else {
            return Err(HudRefusal::Implementations(count));
        };
        let instance = lib.shader(shader).map_err(|e| HudRefusal::Material(e.to_string()))?;
        let properties = crate::layer_pass::instance_properties(lib, shader);
        let mut hud = Self::from_implementation(shader, imp.clone(), properties)?;
        hud.own = EngineInputs::for_shader(&instance);
        hud.values = ShaderValues { scalar_21: instance.scalar_input.to_bits(), vector_24: instance.vector_input.to_bits() };
        Ok(hud)
    }

    /// [`Self::resolve`]'s checks over an implementation already resolved.
    pub fn from_implementation(
        shader: TagId,
        implementation: ResolvedImplementation,
        properties: Vec<AnimatedProperty>,
    ) -> Result<HudShader, HudRefusal> {
        let mut implementation = implementation;
        // The overlay draws each stage at the quad's own coordinates: the
        // vertex constants (the stencil program's coordinate rows, which
        // an emblem's texture transforms animate) reach nothing it draws.
        implementation.animated.retain(|a| a.kind != AnimationKind::VertexConstant);
        let imp = &implementation;
        if !imp.engine_render_states.is_empty() || !imp.engine_stage_states.is_empty() {
            return Err(HudRefusal::EngineStates);
        }
        let state_animation = |a: &&tags::material::AnimatedTarget| {
            matches!(a.kind, AnimationKind::RenderState | AnimationKind::StageState)
        };
        if let Some(a) = imp.animated.iter().find(state_animation) {
            return Err(HudRefusal::AnimatedState(a.kind));
        }
        let mut frame_counts = [None; 4];
        for target in &imp.animated {
            if target.kind != AnimationKind::Bitmap || !target.properties.iter().any(|r| r.component == FRAME_COMPONENT) {
                continue;
            }
            for s in &target.stages {
                if let Some(count) = frame_counts.get_mut(usize::from(s.stage)) {
                    *count = Some(s.images);
                }
            }
        }
        let mut stages = [StageTexture::None; 4];
        let mut samplers = [Sampler::default(); 4];
        let mut alpha_kill = 0;
        for (n, texture) in imp.textures.iter().enumerate() {
            stages[n] = match texture.map(|t| t.source) {
                None | Some(TextureSource::None) => StageTexture::None,
                Some(TextureSource::Engine(WIDGET_BITMAP_SOURCE)) => StageTexture::Widget,
                Some(TextureSource::Engine(TEXT_STAGE_SOURCE)) => StageTexture::Glyphs,
                Some(TextureSource::Bitmap { bitmap, image, .. }) => StageTexture::Bitmap {
                    tag: bitmap.0,
                    image: u16::try_from(image).map_err(|_| HudRefusal::Texture { stage: n })?,
                },
                Some(_) => return Err(HudRefusal::Texture { stage: n }),
            };
            if stages[n] == StageTexture::None {
                continue;
            }
            let s = imp.stage_states.get(n).ok_or(HudRefusal::Texture { stage: n })?;
            samplers[n] = Sampler {
                wrap: u32::from(s.address_u) == TextureAddress::Wrap.xbox_value(),
                point: u32::from(s.min_filter) == TextureFilter::Point.xbox_value(),
            };
            if s.alpha_kill & 4 != 0 {
                alpha_kill |= 1u8 << n;
            }
        }
        let state = hud_state(imp)?;
        Ok(HudShader {
            shader,
            implementation,
            properties,
            stages,
            samplers,
            alpha_kill,
            state,
            frame_counts,
            own: EngineInputs::default(),
            values: ShaderValues::default(),
        })
    }

    /// Whether the implementation reads an engine input that changes per
    /// draw (`ResolvedImplementation::per_draw_inputs`): its words are then
    /// those of [`Self::resolve_with`] the draw's [`Self::draw_inputs`].
    pub fn per_draw(&self) -> bool {
        self.implementation.per_draw_inputs
    }

    /// The engine inputs the draw's `0x0001ae70` evaluates for the
    /// implementation's masks, read from `mem` at the quad: the view's
    /// from the render context (`layer_inputs::read`: the HUD's vectors
    /// 33 to 39 at `0x004e6950`, the view's scalar 40), the lighting's
    /// from [`HUD_LIGHTING`], the instance's own as resolved.
    pub fn draw_inputs(&self, mem: &dyn GuestRead) -> Result<EngineInputs, HudRefusal> {
        let view = layer_inputs::read(mem);
        let lighting = <Lighting as LightingRead>::read(mem, HUD_LIGHTING);
        self.inputs_with(&view, lighting.as_ref())
    }

    /// [`Self::draw_inputs`] over inputs already read.
    pub fn inputs_with(
        &self,
        view: &frame_scene::LayerInputs,
        lighting: Option<&Lighting>,
    ) -> Result<EngineInputs, HudRefusal> {
        let mut inputs = self.own.clone();
        give(&mut inputs, self.implementation.input_reads, view, lighting, self.values)
            .map_err(HudRefusal::EngineInputs)?;
        Ok(inputs)
    }

    /// The values of `inputs` the implementation reads, as bits: draws
    /// with the same key resolve to the same material.
    pub fn input_key(&self, inputs: &EngineInputs) -> Vec<u32> {
        let reads = self.implementation.input_reads;
        let set = |mask: u64| (0..64usize).filter(move |&n| mask >> n & 1 != 0);
        let mut key = Vec::new();
        key.extend(set(reads.scalars).map(|n| inputs.scalars[n].to_bits()));
        key.extend(set(reads.vectors).flat_map(|n| inputs.vectors[n].map(f32::to_bits)));
        key.extend(set(u64::from(reads.ints)).filter_map(|n| inputs.ints.get(n)).map(|&v| v as u32));
        key
    }

    /// The combiner words this draw binds: the implementation's pixel
    /// shader definition with its animated constants sampled at `time`
    /// (the render clock) through the HUD's provider `inputs`, and the
    /// D3D default final combiner where the definition programs none
    /// (`gfx::guest_program::overlay_shader_words` reads them).
    pub fn words(&self, time: Option<f64>, inputs: ObjectInputs<'_>) -> Result<[u32; 60], HudRefusal> {
        self.sample(time, inputs).map(|s| s.words)
    }

    /// [`Self::words`] and each stage's texture: a stage an animated
    /// frame reaches binds the image `0x0001b0a0` selects for it
    /// ([`frame_image`] over its bitmap's image count). A frame that binds
    /// none (the rasterizer default texture), or one that reaches a stage
    /// without an instance bitmap, refuses ([`HudRefusal::Texture`]).
    pub fn sample(&self, time: Option<f64>, inputs: ObjectInputs<'_>) -> Result<HudSample, HudRefusal> {
        if self.implementation.animated.is_empty() {
            return Ok(HudSample { words: definition_words(&self.implementation.pixel_shader), stages: self.stages });
        }
        let (imp, frames) = sample_with_inputs_and_frames(&self.implementation, &self.properties, time, inputs, 0)
            .map_err(|r: LayerRefusal| HudRefusal::Animation(r.name()))?;
        let mut stages = self.stages;
        for (n, frame) in frames.iter().enumerate() {
            let Some(frame) = *frame else { continue };
            let (StageTexture::Bitmap { tag, .. }, Some(count)) = (stages[n], self.frame_counts[n]) else {
                return Err(HudRefusal::Texture { stage: n });
            };
            let image = frame_image(frame, count)
                .and_then(|i| u16::try_from(i).ok())
                .ok_or(HudRefusal::Texture { stage: n })?;
            stages[n] = StageTexture::Bitmap { tag, image };
        }
        Ok(HudSample { words: definition_words(&imp.pixel_shader), stages })
    }

    /// Whether any constant animates: a draw's words then depend on its
    /// inputs and the clock, not on the shader alone.
    pub fn animates(&self) -> bool {
        !self.implementation.animated.is_empty()
    }
}

/// A pixel shader definition's 60 words, with the D3D default final
/// combiner where both final-combiner words are zero.
pub fn definition_words(def: &[u8]) -> [u32; 60] {
    let mut words = [0u32; 60];
    for (w, b) in words.iter_mut().zip(def.chunks_exact(4)) {
        *w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    }
    if words[8] == 0 && words[9] == 0 {
        (words[8], words[9]) = shaders::psh::d3d_default_final_combiner(false, false);
    }
    words
}

/// The overlay state of an implementation's entry render states. The
/// blend must be set by the implementation itself: what an earlier draw
/// left is not modelled.
pub fn hud_state(imp: &ResolvedImplementation) -> Result<HudState, HudRefusal> {
    let table = RenderStateTable::for_build(HALO2_BUILD);
    let mut rs = RenderState::default();
    let mut set = Vec::with_capacity(imp.render_states.len());
    for s in &imp.render_states {
        let slot = u32::from(s.state);
        rs.set_guest(&table, slot, s.value).map_err(|_| HudRefusal::State("value"))?;
        if let Some(t) = RenderStateType::from_guest_index(&table, slot) {
            set.push(t);
        }
    }
    let has = |t| set.contains(&t);
    if !has(RenderStateType::AlphaBlendEnable) {
        return Err(HudRefusal::State("ALPHABLENDENABLE"));
    }
    if rs.blend_enable && !(has(RenderStateType::SrcBlend) && has(RenderStateType::DestBlend)) {
        return Err(HudRefusal::State("SRCBLEND/DESTBLEND"));
    }
    let blend = if rs.blend_enable {
        OverlayBlend::On {
            source: rs.src_blend.xbox_value(),
            dest: rs.dst_blend.xbox_value(),
            equation: rs.blend_op.xbox_value(),
        }
    } else {
        OverlayBlend::Off
    };
    let constant = |f: gfx::state::BlendFactor| {
        use gfx::state::BlendFactor as B;
        matches!(f, B::ConstantColor | B::InvConstantColor | B::ConstantAlpha | B::InvConstantAlpha)
    };
    let blend_constant = if rs.blend_enable && (constant(rs.src_blend) || constant(rs.dst_blend)) {
        let c = gfx::translate::blend_constant(&rs);
        [c.r, c.g, c.b, c.a].map(|v| v as f32)
    } else {
        [0.0; 4]
    };
    let alpha_test = rs.alpha_test_enable.then_some((rs.alpha_func.xbox_value(), rs.alpha_ref));
    Ok(HudState { blend, blend_constant, alpha_test, color_write: rs.color_write.xbox_value() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer_pass::tests::{animated, identity, implementation};
    use gfx::state::{BlendFactor, RenderStateType as R};
    use tags::material::{InputReads, StageTexture as TagStage};
    use tags::shader::{RenderStateValue, StageStates};

    fn slot(t: R) -> u8 {
        let table = RenderStateTable::for_build(HALO2_BUILD);
        (0..=255u8)
            .find(|&s| RenderStateType::from_guest_index(&table, u32::from(s)) == Some(t))
            .expect("a 5849 slot")
    }

    fn blended() -> Vec<RenderStateValue> {
        vec![
            RenderStateValue { state: slot(R::AlphaBlendEnable), value: 1 },
            RenderStateValue { state: slot(R::SrcBlend), value: BlendFactor::SrcAlpha.xbox_value() },
            RenderStateValue { state: slot(R::DestBlend), value: BlendFactor::InvSrcAlpha.xbox_value() },
        ]
    }

    fn widget() -> ResolvedImplementation {
        let mut imp = implementation(0, InputReads::default(), Vec::new());
        imp.render_states = blended();
        imp.textures[0] = Some(TagStage {
            source: TextureSource::Engine(WIDGET_BITMAP_SOURCE),
            size: None,
            stage_size: None,
        });
        imp.stage_states = vec![StageStates {
            address_u: 3,
            address_v: 3,
            address_w: 3,
            mag_filter: 2,
            min_filter: 2,
            mip_filter: 0,
            mip_lod_bias: 0,
            max_mip_level: 0,
            max_anisotropy: 1,
            color_key_op: 0,
            color_sign: 0,
            alpha_kill: 0,
            border_color: 0,
            color_key_color: 0,
            unread: [0; 2],
        }];
        imp
    }

    /// A widget's quad samples its own bitmap through stage 0, blended as
    /// its implementation sets, and draws with its definition's words.
    #[test]
    fn a_still_widget_shader_binds_its_quads_bitmap_and_its_own_blend() {
        let hud = HudShader::from_implementation(TagId(7), widget(), Vec::new()).unwrap();
        assert_eq!(hud.stages[0], StageTexture::Widget);
        assert_eq!(hud.stages[0].overlay(0x40, 3), Some(OverlayTexture::Bitmap { tag: 0x40, image: 3 }));
        assert_eq!(hud.stages[1].overlay(0x40, 3), None);
        assert_eq!(hud.samplers[0], Sampler { wrap: false, point: false }, "clamped, linear");
        assert_eq!(
            hud.state.blend,
            OverlayBlend::On {
                source: BlendFactor::SrcAlpha.xbox_value(),
                dest: BlendFactor::InvSrcAlpha.xbox_value(),
                equation: gfx::state::RenderState::default().blend_op.xbox_value(),
            }
        );
        assert!(!hud.animates());
        let words = hud.words(None, &|_| None).unwrap();
        assert_eq!(words, definition_words(&widget().pixel_shader));
        assert_ne!((words[8], words[9]), (0, 0), "the default final combiner");
    }

    /// What the guest's setup would read and the material does not model
    /// keeps the shader on the guest's setup, by name.
    #[test]
    fn what_the_setup_reads_and_the_material_does_not_model_refuses_by_name() {
        let mut imp = widget();
        imp.render_states.clear();
        assert_eq!(
            HudShader::from_implementation(TagId(7), imp, Vec::new()).unwrap_err(),
            HudRefusal::State("ALPHABLENDENABLE")
        );
        let mut imp = widget();
        imp.textures[1] = Some(TagStage { source: TextureSource::Lightmap, size: None, stage_size: None });
        assert_eq!(
            HudShader::from_implementation(TagId(7), imp, Vec::new()).unwrap_err(),
            HudRefusal::Texture { stage: 1 }
        );
        let mut imp = widget();
        imp.animated = vec![animated(AnimationKind::RenderState, &[(0, 0)])];
        assert_eq!(
            HudShader::from_implementation(TagId(7), imp, Vec::new()).unwrap_err(),
            HudRefusal::AnimatedState(AnimationKind::RenderState)
        );
        let mut imp = widget();
        imp.animated = vec![animated(AnimationKind::StageState, &[(0, 0)])];
        assert_eq!(
            HudShader::from_implementation(TagId(7), imp, Vec::new()).unwrap_err(),
            HudRefusal::AnimatedState(AnimationKind::StageState)
        );
    }

    /// The waypoint emblem's pass (`shaders\shader_passes\hud\waypoint_emblem`)
    /// reads vector inputs 3 and 4 (and 21, 22): the colour slots of the
    /// lighting the quad makes current, [`HUD_LIGHTING`]. The HUD's other
    /// passes read the view's scalar 40 (`widget_simple_flash`,
    /// `text_flash`, `widget_legacy_meter`, ...). A quad of such a shader
    /// resolves, and takes each input from its draw.
    fn per_draw() -> ResolvedImplementation {
        let reads = InputReads { scalars: 1 << 40, vectors: 1 << 3 | 1 << 4, ints: 0 };
        let mut imp = widget();
        imp.input_reads = reads;
        imp.per_draw_inputs = true;
        imp
    }

    fn view(scalar_40: f32) -> frame_scene::LayerInputs {
        let mut view = frame_scene::LayerInputs {
            defaults: Some(frame_scene::Defaults { vector: [0; 3], colour: [0.5f32.to_bits(); 3] }),
            ..Default::default()
        };
        view.set_scalar(40, scalar_40.to_bits());
        view
    }

    fn lighting(slot_0: u32) -> Lighting {
        let mut words = [0u32; frame_scene::LIGHTING_WORDS];
        words[0x64 / 4] = slot_0;
        words[0x74 / 4] = 1;
        Lighting { words, root: None }
    }

    #[test]
    fn a_per_draw_input_quad_takes_its_inputs_from_the_draw() {
        let hud = HudShader::from_implementation(TagId(7), per_draw(), Vec::new()).unwrap();
        assert!(hud.per_draw());
        let inputs = hud.inputs_with(&view(0.75), Some(&lighting(0x00ff_8000))).unwrap();
        assert_eq!(inputs.scalars[40], 0.75, "the view's scalar 40");
        let unpacked = crate::object_lighting::unpack_colour(0x00ff_8000).map(f32::from_bits);
        assert_eq!(inputs.vectors[3], unpacked, "colour slot 0, packed 0x00RRGGBB over 255");
        assert_eq!(inputs.vectors[4], [0.5; 3], "past the slot count: the default colour");
        // Another colour is another material; the same inputs are the same.
        let again = hud.inputs_with(&view(0.75), Some(&lighting(0x00ff_8000))).unwrap();
        let other = hud.inputs_with(&view(0.75), Some(&lighting(0x0000_00ff))).unwrap();
        assert_eq!(hud.input_key(&inputs), hud.input_key(&again));
        assert_ne!(hud.input_key(&inputs), hud.input_key(&other));
        assert_eq!(hud.input_key(&inputs).len(), 1 + 2 * 3, "scalar 40, vectors 3 and 4");
    }

    /// An input the draw does not give is named, as the layer planner
    /// names an item's.
    #[test]
    fn a_per_draw_input_the_draw_does_not_give_refuses_by_name() {
        let hud = HudShader::from_implementation(TagId(7), per_draw(), Vec::new()).unwrap();
        let no_scalar = frame_scene::LayerInputs { defaults: view(0.0).defaults, ..Default::default() };
        assert_eq!(
            hud.inputs_with(&no_scalar, Some(&lighting(0))).unwrap_err(),
            HudRefusal::EngineInputs(Input::Scalar(40))
        );
        let no_defaults = frame_scene::LayerInputs { defaults: None, ..view(0.0) };
        assert_eq!(
            hud.inputs_with(&no_defaults, Some(&lighting(0))).unwrap_err(),
            HudRefusal::EngineInputs(Input::Vector(3))
        );
        assert_eq!(HudRefusal::EngineInputs(Input::Vector(3)).name(), "engine_inputs");
    }

    /// An emblem's bitmap frame follows a provider input: its stage binds
    /// the image `0x0001b0a0` selects from its bitmap's images; its vertex
    /// constants (the coordinate rows) are not sampled.
    #[test]
    fn an_animated_frame_binds_its_image_of_the_stages_bitmap() {
        const HUD_INPUT_1: u32 = 0x0a00_05cf;
        let mut imp = widget();
        imp.textures[1] = Some(TagStage {
            source: TextureSource::Bitmap { bitmap: TagId(0xe100_0050), image: 0, lod_offset: 0.0 },
            size: None,
            stage_size: None,
        });
        imp.stage_states.push(imp.stage_states[0]);
        let mut frame = animated(AnimationKind::Bitmap, &[(0, FRAME_COMPONENT)]);
        frame.stages = vec![tags::material::FrameStage { stage: 1, images: 4 }];
        let mut rows = animated(AnimationKind::VertexConstant, &[]);
        rows.binding.target = 0xb0;
        rows.binding.b1 = 0x01;
        imp.animated = vec![frame, rows];
        let property = AnimatedProperty { input: HUD_INPUT_1, input_a: 0, input_b: 1f32.to_bits(), function: identity([0.0, 8.0], 0) };
        let hud = HudShader::from_implementation(TagId(7), imp, vec![property]).unwrap();
        let at = |x: f32| hud.sample(Some(1.0), &move |name| Some(if name == HUD_INPUT_1 { x } else { 1.0 }));
        assert_eq!(at(0.25).unwrap().stages[1], StageTexture::Bitmap { tag: 0xe100_0050, image: 2 });
        assert_eq!(at(0.625).unwrap().stages[1], StageTexture::Bitmap { tag: 0xe100_0050, image: 1 }, "5 wraps by 4 images");
        assert_eq!(at(0.25).unwrap().stages[0], StageTexture::Widget);
        // A frame reaching the widget's stage binds no image of a bitmap.
        let mut imp = widget();
        let mut frame = animated(AnimationKind::Bitmap, &[(0, FRAME_COMPONENT)]);
        frame.stages = vec![tags::material::FrameStage { stage: 0, images: 0 }];
        imp.animated = vec![frame];
        let property = AnimatedProperty { input: HUD_INPUT_1, input_a: 0, input_b: 1f32.to_bits(), function: identity([0.0, 8.0], 0) };
        let hud = HudShader::from_implementation(TagId(7), imp, vec![property]).unwrap();
        assert_eq!(hud.sample(Some(1.0), &|_| Some(0.25)).unwrap_err(), HudRefusal::Texture { stage: 0 });
    }

    /// A text shader's stage 0 is the engine's text stage, which the
    /// string draw binds the glyphs to: the shader resolves, and a widget
    /// quad, which has no glyphs, has no texture for it.
    #[test]
    fn a_text_shaders_stage_is_the_glyphs_and_no_widget_quads() {
        let mut imp = widget();
        imp.textures[0] = Some(TagStage { source: TextureSource::Engine(TEXT_STAGE_SOURCE), size: None, stage_size: None });
        let hud = HudShader::from_implementation(TagId(7), imp, Vec::new()).unwrap();
        assert_eq!(hud.stages[0], StageTexture::Glyphs);
        assert_eq!(hud.stages[0].overlay(0x40, 3), None);
        let mut imp = widget();
        imp.textures[0] = Some(TagStage { source: TextureSource::Engine(14), size: None, stage_size: None });
        assert_eq!(
            HudShader::from_implementation(TagId(7), imp, Vec::new()).unwrap_err(),
            HudRefusal::Texture { stage: 0 },
            "another engine texture"
        );
    }

    /// A meter's constant follows the provider's `hud_input1`: the
    /// property names it (`input`), and the guest's `0x0001b230` takes the
    /// provider's value as the curve's input.
    #[test]
    fn an_animated_constant_follows_the_providers_input() {
        const HUD_INPUT_1: u32 = 0x0a00_05cf;
        let mut imp = widget();
        imp.animated = vec![animated(AnimationKind::PixelConstant, &[(0, 0)])];
        let property = AnimatedProperty { input: HUD_INPUT_1, input_a: 0, input_b: 1f32.to_bits(), function: identity([0.0, 1.0], 0) };
        let hud = HudShader::from_implementation(TagId(7), imp, vec![property]).unwrap();
        assert!(hud.animates());
        let at = |fill: f32| {
            hud.words(Some(3.0), &move |name| Some(if name == HUD_INPUT_1 { fill } else { 1.0 })).unwrap()
        };
        assert_ne!(at(0.25), at(0.75), "the fill reaches the constant");
        assert_eq!(at(0.5), at(0.5));
        assert_eq!(
            hud.words(Some(3.0), &|_| None).unwrap_err(),
            HudRefusal::Animation("object_animation"),
            "an input the provider does not read"
        );
    }
}
