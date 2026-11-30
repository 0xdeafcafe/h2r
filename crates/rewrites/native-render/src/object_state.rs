//! The render state an object's layer-3 draw takes, field by field
//! (docs/rewrites/native-render/objects/native-objects.md, "Object programs"): what its
//! implementation sets on entry (`0x00018900`), and for every other field
//! the value the device holds when layer 3 is drawn, read from the guest's
//! render-state array at the layer-3 call ([`EntryStates`]). A field the
//! draw depends on that neither gives (the slot does not read, or holds a
//! value outside its enum) refuses the draw, as does a state the native
//! pass does not reproduce: destination-dependent blending in layer 3, a
//! depth bias, a fill mode other than solid,
//! Z-buffering set by the implementation (the programs write w; the
//! device's own mode, `SET_CONTROL0`, the host checks), or an alpha test
//! other than the one the program was compiled with. Nothing is taken
//! from defaults.
//!
//! S: the layer's earlier draws leave the fields an implementation does
//! not set as they were at the layer-3 call (as the world's inherited
//! cull, `look::WorldPass::inherits_cull`).

use gfx::state::{CompareFunc, DepthBufferMode, FillMode, RenderState, RenderStateType as R, StencilState};
use gfx::xdk::{HALO2_BUILD, RenderStateTable};
use tags::material::{EngineInputs, EngineState, EngineStateSource, InputReads, ResolvedImplementation};
use tags::shader::RenderStateValue;

/// The fields read at the layer-3 call: every one a draw's pipeline, its
/// alpha test or its W clip depends on, and those whose being on refuses
/// it.
pub const FIELDS: [R; 29] = [
    R::ZEnable,
    R::ZFunc,
    R::ZWriteEnable,
    R::AlphaTestEnable,
    R::AlphaFunc,
    R::AlphaRef,
    R::AlphaBlendEnable,
    R::SrcBlend,
    R::DestBlend,
    R::BlendOp,
    R::BlendColor,
    R::ColorWriteEnable,
    R::CullMode,
    R::FrontFace,
    R::FillMode,
    R::BackFillMode,
    R::StencilEnable,
    R::StencilFunc,
    R::StencilRef,
    R::StencilMask,
    R::StencilWriteMask,
    R::StencilFail,
    R::StencilZFail,
    R::StencilPass,
    R::FogEnable,
    R::SolidOffsetEnable,
    R::PolygonOffsetZOffset,
    R::PolygonOffsetZSlopeScale,
    R::DepthClipControl,
];

/// Fields every draw depends on; the rest only when one of these turns
/// them on (alpha function and reference with the alpha test, the
/// offsets with the solid offset, the stencil's function, reference,
/// masks and operations with the stencil test), or not at all because
/// being on refuses the draw (blend). Fog is resolved separately into the shader uniforms.
const REQUIRED: [R; 14] = [
    R::ZEnable,
    R::ZFunc,
    R::ZWriteEnable,
    R::AlphaTestEnable,
    R::AlphaBlendEnable,
    R::ColorWriteEnable,
    R::CullMode,
    R::FrontFace,
    R::FillMode,
    R::BackFillMode,
    R::StencilEnable,
    R::FogEnable,
    R::SolidOffsetEnable,
    R::DepthClipControl,
];

/// The raw values of [`FIELDS`] the device held at the layer-3 call (a
/// field that did not read is absent).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryStates(pub Vec<(R, u32)>);

impl EntryStates {
    /// Reads each of [`FIELDS`] through `read`.
    pub fn read(read: impl Fn(R) -> Option<u32>) -> Self {
        Self(FIELDS.iter().filter_map(|&t| Some((t, read(t)?))).collect())
    }

    pub fn get(&self, t: R) -> Option<u32> {
        self.0.iter().find(|(s, _)| *s == t).map(|&(_, v)| v)
    }
}

/// Xbox BLENDCOLOR in the shader pass render-state lists.
const BLEND_COLOR_SLOT: u8 = 75;

/// Ordered RGB and alpha writes applied by the guest after its static list.
/// Keeping the static colour here lets the skip compare the *final* word
/// to the device, even when the intermediate static write differs.
#[derive(Clone, Debug, Default)]
pub(crate) struct LayerBlendColor {
    base: Option<u32>,
    writes: Vec<EngineState>,
    reads: InputReads,
}

impl LayerBlendColor {
    pub(crate) fn take(imp: &mut ResolvedImplementation) -> Result<Option<Self>, String> {
        let mut blend = Self::default();
        imp.engine_render_states.retain(|&raw| {
            if let Some(binding) = EngineState::render(raw).filter(|s| s.state == BLEND_COLOR_SLOT) {
                blend.writes.push(binding);
                false
            } else {
                true
            }
        });
        if blend.writes.is_empty() {
            return Ok(None);
        }
        for binding in &blend.writes {
            let (n, given, reads) = match binding.source {
                EngineStateSource::Scalar(n) => (n, imp.input_reads.scalars, &mut blend.reads.scalars),
                EngineStateSource::Colour(n) => (n, imp.input_reads.vectors, &mut blend.reads.vectors),
            };
            if n >= 64 || given >> n & 1 == 0 {
                return Err(format!("BLENDCOLOR reads unevaluated input {:?}", binding.source));
            }
            *reads |= 1 << n;
        }
        imp.render_states.retain(|s| {
            if s.state == BLEND_COLOR_SLOT {
                blend.base = Some(s.value);
                false
            } else {
                true
            }
        });
        Ok(Some(blend))
    }

    pub(crate) fn resolve(
        &self, imp: &ResolvedImplementation, entry: &EntryStates, view: &frame_scene::LayerInputs,
        lighting: Option<&frame_scene::Lighting>, shader: crate::object_lighting::ShaderValues,
        state: crate::object_program_gpu::LayerState,
    ) -> Result<RenderStateValue, String> {
        let held = entry.get(R::BlendColor).ok_or("BLENDCOLOR does not read")?;
        let mut value = self.base.unwrap_or(held);
        let mut inputs = EngineInputs::default();
        inputs.scalars[21] = f32::from_bits(shader.scalar_21);
        crate::layer_pass::give(&mut inputs, self.reads, view, lighting, shader)
            .map_err(|input| format!("BLENDCOLOR input {input:?} is unavailable"))?;
        for binding in &self.writes {
            value = binding.value(&inputs, value).ok_or("BLENDCOLOR input is outside the engine slots")?;
        }
        // The prefix skips the guest state change too. The regular skip
        // check verifies that each restore already holds on the device.
        if matches!(state, crate::object_program_gpu::LayerState::GuestPrefix) && value != held && !imp.restore_states.iter().any(|s| s.state == BLEND_COLOR_SLOT && s.value == held) {
            return Err("BLENDCOLOR would leave the device changed".into());
        }
        Ok(RenderStateValue { state: BLEND_COLOR_SLOT, value })
    }
}

/// What one draw is issued with: its pipeline's primitive, depth and
/// colour writes, its W clip's clamp (`D3DRS_DEPTHCLIPCONTROL`), and its
/// alpha test (checked against the program's).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DrawState {
    pub primitive: wgpu::PrimitiveState,
    pub depth_write: bool,
    pub stencil: StencilState,
    pub depth_compare: wgpu::CompareFunction,
    pub color_writes: wgpu::ColorWrites,
    pub w_clamp: bool,
    pub alpha_test: Option<(wgpu::CompareFunction, u8)>,
    /// The draw's blend. Layer 3 requires an opaque result.
    pub blend: Option<wgpu::BlendState>,
    /// The blend constant the packet sets, as `gfx::translate::blend_constant`
    /// derives it (each channel's `f64` bits); zero without a blend.
    pub blend_constant: [u64; 4],
}

impl DrawState {
    /// The blend constant is issued dynamically and is absent from the pipeline descriptor.
    pub(crate) fn pipeline_state(self) -> Self {
        Self { blend_constant: [0; 4], ..self }
    }

    /// [`Self::blend_constant`] as the packet sets it.
    pub fn blend_color(&self) -> wgpu::Color {
        let [r, g, b, a] = self.blend_constant.map(f64::from_bits);
        wgpu::Color { r, g, b, a }
    }
}

/// The reference stencil mode 2 writes: a part whose record marks its
/// pixels (`frame_scene::PartFlags::STENCIL_MARK`).
pub const STENCIL_MARK_REFERENCE: u8 = 0xff;

/// The structure draw's stencil mode with `reference` (`0x00015370`,
/// modes 1 and 2): enabled, `ALWAYS`, masks `0xff`, `KEEP` on fail and
/// depth fail, `REPLACE` on pass. Mode 1 (reference 0) is what layers 1
/// and 3 leave after an item that switches the stencil; mode 2
/// ([`STENCIL_MARK_REFERENCE`]) is what a marked part draws with.
pub fn structure_stencil(reference: u8) -> StencilState {
    StencilState {
        enable: true,
        func: CompareFunc::Always,
        reference,
        pass: gfx::state::StencilOp::Replace,
        ..StencilState::default()
    }
}

/// `state` as a marked part draws it: the same, but the stencil in mode 2,
/// which the part's prologue sets after its implementation's states
/// (`0x0004d640` runs after the pass setup `0x0004d9c0`).
pub fn mark(state: &mut DrawState) {
    state.stencil = structure_stencil(STENCIL_MARK_REFERENCE);
}

/// The state a draw of an implementation setting `own` takes over `entry`,
/// or why it is refused. `compiled`: the alpha test its program was
/// compiled with.
pub fn resolve(own: &[RenderStateValue], entry: &EntryStates, compiled: Option<(wgpu::CompareFunction, u8)>) -> Result<DrawState, String> {
    resolve_states(own, entry, compiled, false, false)
}

/// The third-person scene path supplies fog uniforms. Every caller's
/// packets carry the stencil reference. First-person callers use `resolve`.
pub fn resolve_scene(own: &[RenderStateValue], entry: &EntryStates, compiled: Option<(wgpu::CompareFunction, u8)>) -> Result<DrawState, String> {
    resolve_states(own, entry, compiled, true, false)
}

/// [`resolve_scene`] for an object's draw in a world layer other than 3
/// (`object_program_gpu::OBJECT_LAYERS`; `entry` the device at that layer call): its passes
/// blend, so a blend its implementation sets, or the device's it
/// inherits, is the draw's ([`DrawState::blend`]), every field the blend
/// reads known.
pub fn resolve_layer(own: &[RenderStateValue], entry: &EntryStates, compiled: Option<(wgpu::CompareFunction, u8)>) -> Result<DrawState, String> {
    resolve_states(own, entry, compiled, true, true)
}

fn resolve_states(
    own: &[RenderStateValue], entry: &EntryStates, compiled: Option<(wgpu::CompareFunction, u8)>,
    scene: bool, blends: bool,
) -> Result<DrawState, String> {
    let table = RenderStateTable::for_build(HALO2_BUILD);
    let mut rs = RenderState::default();
    let mut known: Vec<R> = Vec::new();
    let set: Vec<R> = own.iter().filter_map(|s| R::from_guest_index(&table, u32::from(s.state))).collect();
    for &t in &FIELDS {
        if set.contains(&t) {
            continue;
        }
        if let Some(v) = entry.get(t)
            && rs.set_raw(t, v).is_ok()
        {
            known.push(t);
        }
    }
    for s in own {
        rs.set_guest(&table, u32::from(s.state), s.value)
            .map_err(|_| format!("its render state slot {} holds {:#x}, which does not decode", s.state, s.value))?;
    }
    let sets_z = set.contains(&R::ZEnable);
    known.extend(set);
    let need = |t: R| -> Result<(), String> {
        if known.contains(&t) {
            Ok(())
        } else {
            Err(format!("{t:?} is inherited and the device's does not read or decode"))
        }
    };
    // Layer 3 may inherit its colour mask. With all channels disabled its
    // blend cannot affect any attachment, regardless of the blend factors.
    let masked = scene && !blends && known.contains(&R::ColorWriteEnable)
        && gfx::translate::color_writes(rs.color_write).is_empty();
    if masked {
        rs.blend_enable = false;
    }
    for t in REQUIRED {
        if masked && t == R::AlphaBlendEnable {
            continue;
        }
        need(t)?;
    }
    if rs.blend_enable {
        need(R::SrcBlend)?;
        need(R::DestBlend)?;
        need(R::BlendOp)?;
        if !blends && (rs.blend_op != gfx::state::BlendOp::Add
            || gfx::translate::blend_state(&rs) != Some(wgpu::BlendState::REPLACE))
        {
            return Err("it blends (ALPHABLENDENABLE)".into());
        }
        if !blends {
            rs.blend_enable = false;
        } else {
            need(R::BlendColor)?;
        }
    }
    if rs.fog_enable && !scene {
        return Err("fog is on (FOGENABLE)".into());
    }
    if rs.stencil.enable {
        for field in [R::StencilFunc, R::StencilRef, R::StencilMask, R::StencilWriteMask,
            R::StencilFail, R::StencilZFail, R::StencilPass]
        {
            need(field)?;
        }
    }
    if rs.solid_offset_enable {
        need(R::PolygonOffsetZOffset)?;
        need(R::PolygonOffsetZSlopeScale)?;
        if rs.depth_bias != 0.0 || rs.depth_bias_slope_scale != 0.0 {
            return Err("a depth bias (SOLIDOFFSETENABLE)".into());
        }
    }
    if rs.fill_mode != FillMode::Solid || rs.back_fill_mode != FillMode::Solid {
        return Err(format!("fill mode {:?}/{:?}", rs.fill_mode, rs.back_fill_mode));
    }
    let (depth_write, depth_compare) = match rs.depth_mode {
        DepthBufferMode::Disabled => (false, wgpu::CompareFunction::Always),
        // Inherited, W or Z is the device's (`SET_CONTROL0`, which the
        // host checks at the layer-3 call); set by the implementation, Z
        // is Z-buffered.
        DepthBufferMode::Z if sets_z => return Err("Z-buffered (its ZENABLE): the programs write w".into()),
        DepthBufferMode::W | DepthBufferMode::Z => (rs.depth_write, gfx::translate::compare_function(rs.depth_func)),
    };
    let alpha_test = if rs.alpha_test_enable {
        need(R::AlphaFunc)?;
        need(R::AlphaRef)?;
        (rs.alpha_func != CompareFunc::Always).then(|| (gfx::translate::compare_function(rs.alpha_func), rs.alpha_ref))
    } else {
        None
    };
    if alpha_test != compiled {
        return Err(format!("its alpha test {alpha_test:?} is not the one its program was compiled with ({compiled:?})"));
    }
    Ok(DrawState {
        primitive: gfx::translate::primitive_state(
            &rs,
            wgpu::PrimitiveTopology::TriangleList,
            gfx::translate::Capabilities::from_features(wgpu::Features::empty()),
        ),
        depth_write,
        stencil: if rs.stencil.enable { rs.stencil } else { StencilState::default() },
        depth_compare,
        color_writes: gfx::translate::color_writes(rs.color_write),
        w_clamp: rs.depth_clamp,
        alpha_test,
        blend: gfx::translate::blend_state(&rs),
        blend_constant: if rs.blend_enable {
            let c = gfx::translate::blend_constant(&rs);
            [c.r, c.g, c.b, c.a].map(f64::to_bits)
        } else {
            [0; 4]
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfx::state::{CullMode, FrontFace};

    #[test]
    fn a_scene_object_can_mask_colour_with_unread_blend_enable() {
        let mut device = entry();
        device.0.retain(|(t, _)| *t != R::AlphaBlendEnable);
        let masked = own(&[(R::ColorWriteEnable, 0)]);
        let state = resolve_scene(&masked, &device, None).unwrap();
        assert!(state.depth_write && state.color_writes.is_empty());
        assert_eq!(state.blend, None);
        assert!(resolve_scene(&[], &device, None).is_err());
    }

    fn slot(t: R) -> u8 {
        let table = RenderStateTable::for_build(HALO2_BUILD);
        (0..=255u8).find(|&s| R::from_guest_index(&table, u32::from(s)) == Some(t)).expect("a slot")
    }

    fn own(states: &[(R, u32)]) -> Vec<RenderStateValue> {
        states.iter().map(|&(t, value)| RenderStateValue { state: slot(t), value }).collect()
    }

    /// The device at a layer-3 call: W-buffered, depth LessEqual written,
    /// all colour channels, `CULL_CW` with front face `CW`, nothing else on.
    fn entry() -> EntryStates {
        EntryStates::read(|t| {
            Some(match t {
                R::ZEnable => DepthBufferMode::W.xbox_value(),
                R::ZFunc => CompareFunc::LessEqual.xbox_value(),
                R::ZWriteEnable => 1,
                R::ColorWriteEnable => 0x0101_0101,
                R::CullMode => CullMode::Cw.xbox_value(),
                R::FrontFace => FrontFace::Cw.xbox_value(),
                R::FillMode | R::BackFillMode => FillMode::Solid.xbox_value(),
                R::AlphaFunc => CompareFunc::Always.xbox_value(),
                R::StencilFunc => CompareFunc::Always.xbox_value(),
                R::SrcBlend => 1,
                R::DestBlend => 0,
                R::BlendOp => 0x8006,
                R::StencilFail | R::StencilZFail | R::StencilPass => 0x1e00,
                _ => 0,
            })
        })
    }

    #[test]
    fn partial_blend_writes_inherit_the_other_channels_and_apply_in_order() {
        use tags::shader::ExternalBinding;
        let mut imp = crate::engine_states::tests::implementation(vec![], 0);
        imp.input_reads.scalars = 1 << 21 | 1 << 37;
        imp.engine_render_states = vec![
            ExternalBinding { bytes: [0, 1, 0, 21] },
            ExternalBinding { bytes: [0, 1, 0, 37] },
        ];
        let held = 0x1203_4567;
        imp.restore_states = own(&[(R::BlendColor, held)]);
        let writes = LayerBlendColor::take(&mut imp).unwrap().unwrap();
        let entry = EntryStates(vec![(R::BlendColor, held)]);
        let view = frame_scene::LayerInputs::default();
        let lighting = frame_scene::Lighting { words: [0; 30], root: Some(0.25f32.to_bits()), functions: Default::default() };
        let shader = crate::object_lighting::ShaderValues { scalar_21: 0.5f32.to_bits(), ..Default::default() };
        assert_eq!(writes.resolve(&imp, &entry, &view, Some(&lighting), shader, crate::object_program_gpu::LayerState::GuestPrefix).unwrap().value, 0x4003_4567);
        assert!(writes.resolve(&imp, &entry, &view, None, shader, crate::object_program_gpu::LayerState::GuestPrefix).unwrap_err().contains("Scalar(37)"));
        imp.engine_render_states.push(ExternalBinding { bytes: [0, 1, 0, 1] });
        assert!(LayerBlendColor::take(&mut imp).unwrap_err().contains("unevaluated"));
    }

    #[test]
    fn a_marked_part_draws_in_mode_2_whatever_its_implementation_left() {
        use gfx::state::StencilOp;
        let mode1 = structure_stencil(0);
        assert!(mode1.enable && mode1.func == CompareFunc::Always && mode1.reference == 0);
        assert_eq!((mode1.read_mask, mode1.write_mask), (0xff, 0xff));
        assert_eq!((mode1.fail, mode1.depth_fail, mode1.pass), (StencilOp::Keep, StencilOp::Keep, StencilOp::Replace));
        let mut s = resolve_scene(&[], &entry(), None).unwrap();
        assert!(!s.stencil.enable, "the entry's stencil is off");
        let before = s;
        mark(&mut s);
        assert_eq!(s.stencil, StencilState { reference: STENCIL_MARK_REFERENCE, ..mode1 });
        assert_eq!(DrawState { stencil: before.stencil, ..s }, before, "only the stencil changes");
    }

    #[test]
    fn a_field_the_implementation_leaves_is_the_devices_at_the_layer_3_call() {
        // The rebar's shape: depth Equal, no writes; cull, winding, colour
        // mask and Z mode inherited.
        let rebar = own(&[(R::ZFunc, CompareFunc::Equal.xbox_value()), (R::ZWriteEnable, 0), (R::AlphaBlendEnable, 0)]);
        let s = resolve(&rebar, &entry(), None).unwrap();
        assert_eq!((s.depth_compare, s.depth_write), (wgpu::CompareFunction::Equal, false));
        let device = gfx::translate::primitive_state(
            &RenderState { cull_mode: CullMode::Cw, front_face: FrontFace::Cw, ..RenderState::default() },
            wgpu::PrimitiveTopology::TriangleList,
            gfx::translate::Capabilities::from_features(wgpu::Features::empty()),
        );
        assert_eq!((s.primitive.cull_mode, s.primitive.front_face), (device.cull_mode, device.front_face), "the device's cull and winding");
        assert_eq!(s.color_writes, wgpu::ColorWrites::ALL);
        // Its own cull wins, with the device's winding.
        let own_cull = own(&[(R::CullMode, CullMode::None.xbox_value())]);
        assert_eq!(resolve(&own_cull, &entry(), None).unwrap().primitive.cull_mode, None);
        let mut ccw = entry();
        ccw.0.retain(|(t, _)| *t != R::FrontFace);
        ccw.0.push((R::FrontFace, FrontFace::Ccw.xbox_value()));
        let cw_cull = own(&[(R::CullMode, CullMode::Cw.xbox_value())]);
        let culls = |e: &EntryStates| {
            let p = resolve(&cw_cull, e, None).unwrap().primitive;
            (p.cull_mode, p.front_face)
        };
        assert_ne!(culls(&ccw), culls(&entry()), "the winding is inherited, not the default");
    }

    #[test]
    fn a_world_layers_draw_keeps_its_blend_and_inherits_what_it_leaves() {
        use gfx::state::BlendFactor;
        let alpha = own(&[
            (R::AlphaBlendEnable, 1),
            (R::SrcBlend, BlendFactor::SrcAlpha.xbox_value()),
            (R::DestBlend, BlendFactor::InvSrcAlpha.xbox_value()),
        ]);
        assert!(resolve_scene(&alpha, &entry(), None).unwrap_err().contains("blends"), "layer 3's refuse it");
        let s = resolve_layer(&alpha, &entry(), None).unwrap();
        let blend = s.blend.expect("its blend");
        assert_eq!((blend.color.src_factor, blend.color.dst_factor), (wgpu::BlendFactor::SrcAlpha, wgpu::BlendFactor::OneMinusSrcAlpha));
        assert_eq!(blend.color.operation, wgpu::BlendOperation::Add, "the device's op");
        assert_eq!(s.blend_color(), wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }, "the device's colour");
        // Blending inherited from the device, with the device's factors.
        let inherited = resolve_layer(&[], &EntryStates(entry().0.into_iter().map(|(t, v)| (t, if t == R::AlphaBlendEnable { 1 } else { v })).collect()), None).unwrap();
        let blend = inherited.blend.expect("the device's blend");
        assert_eq!((blend.color.src_factor, blend.color.dst_factor), (wgpu::BlendFactor::One, wgpu::BlendFactor::Zero));
        // A factor that does not read refuses it.
        let mut unread = entry();
        unread.0.retain(|(t, _)| *t != R::BlendOp);
        assert!(resolve_layer(&own(&[(R::AlphaBlendEnable, 1)]), &unread, None).unwrap_err().contains("BlendOp"));
        // No blend: none, and no constant.
        let opaque = resolve_layer(&[], &entry(), None).unwrap();
        assert_eq!((opaque.blend, opaque.blend_constant), (None, [0; 4]));
    }

    #[test]
    fn a_field_that_cannot_be_established_refuses_the_draw() {
        let mut e = entry();
        e.0.retain(|(t, _)| *t != R::CullMode);
        let err = resolve(&[], &e, None).unwrap_err();
        assert!(err.contains("CullMode"), "{err}");
        assert!(resolve(&own(&[(R::CullMode, CullMode::None.xbox_value())]), &e, None).is_ok(), "set by the implementation");
        // A value outside its enum reads as unknown.
        let mut bad = entry();
        bad.0.retain(|(t, _)| *t != R::ZFunc);
        bad.0.push((R::ZFunc, 0xdead));
        assert!(resolve(&[], &bad, None).unwrap_err().contains("ZFunc"));
    }

    #[test]
    fn states_the_native_pass_does_not_draw_refuse_it() {
        let with = |t: R, v: u32| {
            let mut e = entry();
            e.0.retain(|(s, _)| *s != t);
            e.0.push((t, v));
            e
        };
        // The stencil test draws, its fields the device's.
        let tested = resolve(&[], &with(R::StencilEnable, 1), None).unwrap();
        assert_eq!(tested.stencil, StencilState { enable: true, read_mask: 0, write_mask: 0, ..StencilState::default() });
        let mut unread = with(R::StencilEnable, 1);
        unread.0.retain(|(t, _)| *t != R::StencilFunc);
        assert!(resolve(&[], &unread, None).unwrap_err().contains("StencilFunc"), "a field it reads that does not");
        assert!(resolve(&[], &with(R::FogEnable, 1), None).is_err());
        assert!(resolve_scene(&[], &with(R::FogEnable, 1), None).is_ok());
        assert_eq!(resolve(&[], &with(R::AlphaBlendEnable, 1), None).unwrap().blend, None);
        let nonzero = own(&[(R::StencilEnable, 1), (R::StencilRef, 17)]);
        assert_eq!(resolve_scene(&nonzero, &entry(), None).unwrap().stencil.reference, 17);
        assert!(resolve(&own(&[(R::ZEnable, DepthBufferMode::Z.xbox_value())]), &entry(), None).unwrap_err().contains("Z-buffered"));
        assert!(resolve(&[], &with(R::ZEnable, DepthBufferMode::Z.xbox_value()), None).is_ok(), "inherited: the device's mode, checked by the host");
        let off = resolve(&[], &with(R::ZEnable, DepthBufferMode::Disabled.xbox_value()), None).unwrap();
        assert_eq!((off.depth_write, off.depth_compare), (false, wgpu::CompareFunction::Always));
        // An inherited alpha test the program was not compiled with.
        let mut tested = with(R::AlphaTestEnable, 1);
        tested.0.retain(|(s, _)| *s != R::AlphaFunc);
        tested.0.push((R::AlphaFunc, CompareFunc::Greater.xbox_value()));
        let err = resolve(&[], &tested, None).unwrap_err();
        assert!(err.contains("alpha test"), "{err}");
        let compiled = Some((wgpu::CompareFunction::Greater, 0));
        assert_eq!(resolve(&[], &tested, compiled).unwrap().alpha_test, compiled);
        // The clamp of the W clip, inherited.
        assert!(resolve(&[], &with(R::DepthClipControl, 0x10), None).unwrap().w_clamp);
    }
}
