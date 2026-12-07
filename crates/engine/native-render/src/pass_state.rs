//! A pass implementation's render states (`ResolvedImplementation::render_states`,
//! applied on entry by `0x00018900`) as the native pass's pipeline state:
//! blend, colour writes, depth test and write, cull and alpha test.
//! The values are the Xbox's (NV2A) and the slots build 5849's,
//! decoded by `gfx` as the D3D path decodes them.
//!
//! What a draw inherits from the draws before it is not modelled: the
//! states not set here take `gfx::RenderState`'s defaults, so the states a
//! transparent pass depends on (blend enable, its factors, depth write)
//! must be set by the implementation itself, or it stays on the D3D path
//! (S: that an implementation's restore states bring the device back to
//! those defaults between draws is not traced).

pub use gfx::pass_state::{DepthOffset, StateRefusal};
use gfx::pass_state::Source;
use gfx::state::{CompareFunc, DepthBufferMode};
use tags::shader::RenderStateValue;

/// The native pipeline state of one pass implementation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassState {
    /// `None`: no blending (the colour is replaced).
    pub blend: Option<wgpu::BlendState>,
    /// The render pass's blend constant, for the constant factors.
    pub blend_constant: wgpu::Color,
    pub color_writes: wgpu::ColorWrites,
    pub depth_write: bool,
    pub depth_compare: wgpu::CompareFunction,
    pub primitive: wgpu::PrimitiveState,
    /// Alpha test: discard unless `alpha <func> reference / 255`.
    pub alpha_test: Option<(wgpu::CompareFunction, u8)>,
    /// The stencil the implementation sets itself, whole ([`own_stencil`]):
    /// its pipeline and reference replace the device's at the layer call
    /// ([`PassState::stencil_under`]). `None`: the pass draws under the
    /// device's (`fog_gpu::layer_stencil`).
    pub stencil: Option<gfx::state::StencilState>,
    /// The polygon offset the implementation sets ([`DepthOffset`]):
    /// `None` when it sets none, or sets it to zero. A builder that draws
    /// it adds it to the fragment's W depth ([`DepthOffset::apply`]); one
    /// that does not refuses it ([`PassState::no_depth_offset`]).
    pub depth_offset: Option<DepthOffset>,
}

impl PassState {
    /// The state for a native pass that does not draw a polygon offset:
    /// a pass that sets one is refused ([`StateRefusal::DepthBias`]), not
    /// drawn without it.
    pub fn no_depth_offset(self) -> Result<Self, StateRefusal> {
        match self.depth_offset {
            Some(_) => Err(StateRefusal::DepthBias),
            None => Ok(self),
        }
    }

    /// The stencil the pass draws with where the device holds `device`:
    /// its own when it sets one, else the device's.
    pub fn stencil_under(&self, device: &gfx::state::StencilState) -> gfx::state::StencilState {
        self.stencil.unwrap_or(*device)
    }

    /// The stencil reference the pass's draws set over the device's: its
    /// own stencil's when it turns the test on. `None`: the device's (a
    /// pass with the test off reads none).
    pub fn own_stencil_reference(&self) -> Option<u32> {
        self.stencil.filter(|s| s.enable).map(|s| u32::from(s.reference))
    }

    /// Whether the pass writes depth, or the stencil it sets itself
    /// (`fog_gpu::stencil_writes`).
    pub fn writes_depth_stencil(&self) -> bool {
        self.depth_write || self.stencil.is_some_and(|s| crate::fog_gpu::stencil_writes(&s))
    }

    /// Whether a live draw's stencil is the one this pass draws with where
    /// the layer's own is off (stencil mode 0, the lights' layers): the
    /// pass's own, or the test off.
    pub fn stencil_matches_off_layer(&self, live: &gfx::state::StencilState) -> bool {
        match self.stencil {
            Some(own) if own.enable => own == *live,
            _ => !live.enable,
        }
    }

    /// The state for a native pass that draws only under the device's
    /// stencil. No pass of any `shad` on the disc sets its own
    /// (docs/engine/native-render/lighting/vibey-lighting.md, "Stencil: every use, named"); one
    /// that does is logged once under `area` and drawn under the device's
    /// stencil only.
    pub fn device_stencil_only(mut self, area: &str) -> Self {
        if self.stencil.take().is_some() {
            logging::error_once!(target: "native_render", "{area}: a pass that sets its own stencil; it draws under the device's stencil only");
        }
        self
    }
}

/// The pipeline state of an implementation with `states` applied on entry.
pub fn pass_state(states: &[RenderStateValue]) -> Result<PassState, StateRefusal> {
    decode_states(states, Source::Implementation)
}

/// Geometry with an explicit empty colour mask only updates depth and stencil.
pub(crate) fn geometry_pass_state(states: &[RenderStateValue]) -> Result<PassState, StateRefusal> {
    decode_states(states, Source::Geometry)
}

/// An object program compiles its alpha test at load. At issue the object
/// planner resolves its blend, depth and stencil from the live device.
pub(crate) fn object_program_state(states: &[RenderStateValue]) -> Result<PassState, StateRefusal> {
    decode_states(states, Source::LiveObject)
}

fn decode_states(states: &[RenderStateValue], source: Source) -> Result<PassState, StateRefusal> {
    let gfx::pass_state::Decoded { render: rs, stencil, depth_offset } =
        gfx::pass_state::decode(states.iter().map(|s| (s.state, s.value)), source)?;
    let (depth_write, depth_compare) = match rs.depth_mode {
        DepthBufferMode::Disabled => (false, wgpu::CompareFunction::Always),
        DepthBufferMode::Z | DepthBufferMode::W => (rs.depth_write, gfx::translate::compare_function(rs.depth_func)),
    };
    let alpha_test = (rs.alpha_test_enable && rs.alpha_func != CompareFunc::Always)
        .then(|| (gfx::translate::compare_function(rs.alpha_func), rs.alpha_ref));
    Ok(PassState {
        blend: gfx::translate::blend_state(&rs),
        blend_constant: gfx::translate::blend_constant(&rs),
        color_writes: gfx::translate::color_writes(rs.color_write),
        depth_write,
        depth_compare,
        primitive: gfx::translate::primitive_state(
            &rs,
            wgpu::PrimitiveTopology::TriangleList,
            gfx::translate::Capabilities::from_features(wgpu::Features::empty()),
        ),
        alpha_test,
        stencil,
        depth_offset,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfx::state::{BlendFactor, BlendOp, CullMode, RenderStateType};
    use gfx::xdk::{HALO2_BUILD, RenderStateTable};

    fn slot(t: RenderStateType) -> u8 {
        let table = RenderStateTable::for_build(HALO2_BUILD);
        (0..=255u8)
            .find(|&s| RenderStateType::from_guest_index(&table, u32::from(s)) == Some(t))
            .expect("a 5849 slot")
    }

    fn v(t: RenderStateType, value: u32) -> RenderStateValue {
        RenderStateValue { state: slot(t), value }
    }

    #[test]
    fn an_alpha_blended_pass_without_depth_writes() {
        let s = pass_state(&[
            v(RenderStateType::AlphaBlendEnable, 1),
            v(RenderStateType::SrcBlend, BlendFactor::SrcAlpha.xbox_value()),
            v(RenderStateType::DestBlend, BlendFactor::InvSrcAlpha.xbox_value()),
            v(RenderStateType::ZWriteEnable, 0),
            v(RenderStateType::CullMode, CullMode::None.xbox_value()),
        ])
        .unwrap();
        // D3D8 blends alpha with the colour's factors.
        let c = s.blend.unwrap();
        assert_eq!(c.color, wgpu::BlendState::ALPHA_BLENDING.color);
        assert_eq!(c.alpha, c.color);
        assert!(!s.depth_write);
        assert_eq!(s.depth_compare, wgpu::CompareFunction::LessEqual);
        assert_eq!(s.primitive.cull_mode, None);
        assert_eq!(s.alpha_test, None);
        assert_eq!(s.color_writes, wgpu::ColorWrites::ALL);
    }

    #[test]
    fn geometry_without_colour_writes_can_inherit_blending() {
        use RenderStateType as R;
        let mut states = vec![v(R::ColorWriteEnable, 0), v(R::ZWriteEnable, 1)];
        for enable in [None, Some(1)] {
            if let Some(value) = enable { states.push(v(R::AlphaBlendEnable, value)); }
            let state = geometry_pass_state(&states).unwrap();
            assert!(state.color_writes.is_empty() && state.depth_write);
            assert_eq!(state.blend, None);
        }
        states.push(v(R::ColorWriteEnable, 1));
        assert_eq!(geometry_pass_state(&states), Err(StateRefusal::Unset("SRCBLEND")));
    }

    #[test]
    fn an_additive_pass_and_its_op() {
        let s = pass_state(&[
            v(RenderStateType::AlphaBlendEnable, 1),
            v(RenderStateType::SrcBlend, BlendFactor::One.xbox_value()),
            v(RenderStateType::DestBlend, BlendFactor::One.xbox_value()),
            v(RenderStateType::BlendOp, BlendOp::ReverseSubtract.xbox_value()),
            v(RenderStateType::ZWriteEnable, 0),
        ])
        .unwrap();
        let c = s.blend.unwrap().color;
        assert_eq!(
            (c.src_factor, c.dst_factor, c.operation),
            (wgpu::BlendFactor::One, wgpu::BlendFactor::One, wgpu::BlendOperation::ReverseSubtract)
        );
    }

    #[test]
    fn an_opaque_alpha_tested_pass_writes_depth() {
        let s = pass_state(&[
            v(RenderStateType::AlphaBlendEnable, 0),
            v(RenderStateType::ZWriteEnable, 1),
            v(RenderStateType::AlphaTestEnable, 1),
            v(RenderStateType::AlphaFunc, CompareFunc::Greater.xbox_value()),
            v(RenderStateType::AlphaRef, 0x7f),
        ])
        .unwrap();
        assert_eq!(s.blend, None);
        assert!(s.depth_write);
        assert_eq!(s.alpha_test, Some((wgpu::CompareFunction::Greater, 0x7f)));
    }

    #[test]
    fn a_pass_that_sets_its_own_stencil_draws_it_whole() {
        use gfx::state::{StencilOp, StencilState};
        use RenderStateType as R;
        let base = [v(R::AlphaBlendEnable, 0), v(R::ZWriteEnable, 0)];
        assert_eq!(pass_state(&base).unwrap().stencil, None, "no stencil word: the device's");
        let device = StencilState { enable: true, reference: 9, ..Default::default() };
        assert_eq!(pass_state(&base).unwrap().stencil_under(&device), device);

        let mut off = base.to_vec();
        off.push(v(R::StencilEnable, 0));
        let off = pass_state(&off).unwrap();
        assert_eq!(off.stencil, Some(StencilState { enable: false, ..Default::default() }));
        assert!(!off.stencil_under(&device).enable, "the pass's 0 turns the device's test off");

        let mut own = base.to_vec();
        own.extend([
            v(R::StencilEnable, 1),
            v(R::StencilFunc, CompareFunc::Equal.xbox_value()),
            v(R::StencilRef, 0x80),
            v(R::StencilMask, 0xf0),
            v(R::StencilWriteMask, 0),
            v(R::StencilFail, StencilOp::Keep.xbox_value()),
            v(R::StencilZFail, StencilOp::Keep.xbox_value()),
            v(R::StencilPass, StencilOp::Keep.xbox_value()),
        ]);
        let s = pass_state(&own).unwrap();
        let want = StencilState {
            enable: true,
            func: CompareFunc::Equal,
            reference: 0x80,
            read_mask: 0xf0,
            write_mask: 0,
            fail: StencilOp::Keep,
            depth_fail: StencilOp::Keep,
            pass: StencilOp::Keep,
        };
        assert_eq!(s.stencil, Some(want));
        assert_eq!(s.stencil_under(&device), want, "the pass's own over the device's");
        assert_eq!(s.own_stencil_reference(), Some(0x80));
        assert_eq!(off.own_stencil_reference(), None, "the test off reads no reference");
        assert_eq!(pass_state(&base).unwrap().own_stencil_reference(), None, "the device's");
        for n in 1..own.len() - base.len() {
            let mut missing = own.clone();
            missing.remove(base.len() + n);
            assert!(matches!(pass_state(&missing), Err(StateRefusal::Unset(_))), "word {n} unset");
        }
        assert_eq!(object_program_state(&own).unwrap().stencil, None, "an object resolves it at issue");
    }

    #[test]
    fn a_polygon_offset_is_the_pass_state_and_set_whole() {
        use RenderStateType as R;
        let base = [v(R::AlphaBlendEnable, 0), v(R::ZWriteEnable, 0)];
        let with = |extra: &[RenderStateValue]| {
            let mut s = base.to_vec();
            s.extend_from_slice(extra);
            pass_state(&s)
        };
        let on = v(R::SolidOffsetEnable, 1);
        let units = v(R::PolygonOffsetZOffset, (-4.0f32).to_bits());
        let slope = v(R::PolygonOffsetZSlopeScale, 2.0f32.to_bits());
        let s = with(&[on, units, slope]).unwrap();
        assert_eq!(s.depth_offset, Some(DepthOffset { units: -4.0, slope: 2.0 }));
        assert_eq!(s.no_depth_offset(), Err(StateRefusal::DepthBias), "a builder that does not draw it says so");
        let mut pixel = shaders::psh::PixelUniforms::default();
        DepthOffset::apply(s.depth_offset, &mut pixel.depth);
        assert_eq!((pixel.depth[1], pixel.depth[2]), (-4.0, 2.0));

        assert_eq!(with(&[units, slope]).unwrap().depth_offset, None, "the enable off: no offset");
        let zero = v(R::PolygonOffsetZOffset, 0);
        let flat = v(R::PolygonOffsetZSlopeScale, 0);
        assert_eq!(with(&[on, zero, flat]).unwrap().depth_offset, None, "a zero offset is none");
        assert_eq!(with(&[on, slope]), Err(StateRefusal::Unset("POLYGONOFFSETZOFFSET")));
        assert_eq!(with(&[on, units]), Err(StateRefusal::Unset("POLYGONOFFSETZSLOPESCALE")));
        let nan = v(R::PolygonOffsetZOffset, f32::NAN.to_bits());
        assert_eq!(with(&[on, nan, slope]), Err(StateRefusal::DepthBias));
        assert_eq!(
            object_program_state(&[on, units, slope]),
            Err(StateRefusal::DepthBias),
            "an object's offset is the live device's"
        );
    }

    #[test]
    fn a_device_stencil_builder_drops_a_pass_stencil() {
        let base = [v(RenderStateType::AlphaBlendEnable, 0), v(RenderStateType::ZWriteEnable, 0)];
        assert_eq!(pass_state(&base).unwrap().device_stencil_only("screen passes").stencil, None);
        let mut own = base.to_vec();
        own.push(v(RenderStateType::StencilEnable, 0));
        assert_eq!(pass_state(&own).unwrap().device_stencil_only("screen passes").stencil, None);
    }

    #[test]
    fn states_left_to_the_previous_draw_or_outside_the_pass_say_why() {
        assert_eq!(pass_state(&[]), Err(StateRefusal::Unset("ALPHABLENDENABLE")));
        assert_eq!(
            pass_state(&[v(RenderStateType::AlphaBlendEnable, 1), v(RenderStateType::ZWriteEnable, 0)]),
            Err(StateRefusal::Unset("SRCBLEND"))
        );
        assert_eq!(
            pass_state(&[v(RenderStateType::AlphaBlendEnable, 0)]),
            Err(StateRefusal::Unset("ZWRITEENABLE"))
        );
        let base = [v(RenderStateType::AlphaBlendEnable, 0), v(RenderStateType::ZWriteEnable, 0)];
        let with = |extra: RenderStateValue| {
            let mut s = base.to_vec();
            s.push(extra);
            pass_state(&s)
        };
        // A screen effect's: the depth buffer off, its write never set.
        let screen = pass_state(&[v(RenderStateType::AlphaBlendEnable, 0), v(RenderStateType::ZEnable, 0)]).unwrap();
        assert_eq!((screen.depth_write, screen.depth_compare), (false, wgpu::CompareFunction::Always));
        assert_eq!(
            pass_state(&[v(RenderStateType::AlphaBlendEnable, 0), v(RenderStateType::ZEnable, 1)]),
            Err(StateRefusal::Unset("ZWRITEENABLE")),
            "the depth buffer on"
        );
        let fog = with(v(RenderStateType::FogEnable, 1)).expect("fog is the combiner's, not the pipeline's");
        assert_eq!(fog, pass_state(&base).unwrap(), "the fog words change no pipeline state");
        assert_eq!(with(v(RenderStateType::StencilEnable, 1)), Err(StateRefusal::Unset("STENCILFUNC")));
        assert_eq!(with(v(RenderStateType::StencilRef, 3)), Err(StateRefusal::Unset("STENCILENABLE")));
        let bad = v(RenderStateType::SrcBlend, 0x1234);
        assert_eq!(with(bad), Err(StateRefusal::Invalid { state: bad.state, value: 0x1234 }));
    }
}
