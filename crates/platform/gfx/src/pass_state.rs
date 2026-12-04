//! Validate the retail state words of an authored pass. The viewport and
//! the native renderer use the same blend, depth and stencil rules.

use crate::state::{DepthBufferMode, RenderState, RenderStateType};
use crate::xdk::{HALO2_BUILD, RenderStateTable};

/// A pass's polygon offset (`SOLIDOFFSETENABLE`, `POLYGONOFFSETZOFFSET`,
/// `POLYGONOFFSETZSLOPESCALE`), in the depth buffer's units, as the NV2A
/// adds it to the stored depth: `units` plus `slope` times the fragment's
/// depth slope. The native programs write W depth themselves
/// (`PixelOptions::w_buffer`), so the offset is the fragment's
/// (`PixelUniforms::depth` y and z), not the pipeline's depth bias.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DepthOffset {
    pub units: f32,
    pub slope: f32,
}

impl DepthOffset {
    /// `pixel` with this offset: the frame's depth scale is
    /// `program::frame_pixel`'s, which keeps the offset set here.
    pub fn apply(offset: Option<Self>, pixel: &mut shaders::psh::PixelUniforms) {
        let o = offset.unwrap_or(DepthOffset {
            units: 0.0,
            slope: 0.0,
        });
        pixel.depth[1] = o.units;
        pixel.depth[2] = o.slope;
    }
}

/// Why a pass implementation cannot supply its own pipeline state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateRefusal {
    /// A state the pass depends on is not set by the implementation (it
    /// would inherit whatever the previous draw left).
    Unset(&'static str),
    /// A value `gfx` does not decode.
    Invalid { state: u8, value: u32 },
    /// A polygon offset ([`Decoded::depth_offset`]) where the native
    /// pass that would draw it does not, or one that is not finite.
    DepthBias,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A standalone material implementation.
    Implementation,
    /// Structure geometry can use a depth/stencil-only pass.
    Geometry,
    /// An object obtains blend, depth and stencil from its live device.
    LiveObject,
}

/// The guest state and the optional settings that a pass fully supplies.
pub struct Decoded {
    pub render: RenderState,
    pub stencil: Option<crate::state::StencilState>,
    pub depth_offset: Option<DepthOffset>,
}

/// Decode the pass's (guest state, value) words in application order.
pub fn decode(
    states: impl IntoIterator<Item = (u8, u32)>,
    source: Source,
) -> Result<Decoded, StateRefusal> {
    let table = RenderStateTable::for_build(HALO2_BUILD);
    let mut rs = RenderState::default();
    let states = states.into_iter();
    let mut set = Vec::with_capacity(states.size_hint().0);
    for (state, value) in states {
        let slot = u32::from(state);
        rs.set_guest(&table, slot, value)
            .map_err(|_| StateRefusal::Invalid { state, value })?;
        if let Some(t) = RenderStateType::from_guest_index(&table, slot) {
            set.push(t);
        }
    }
    let has = |t: RenderStateType| set.contains(&t);
    let live_object_state = source == Source::LiveObject;
    let masked = source == Source::Geometry
        && has(RenderStateType::ColorWriteEnable)
        && rs.color_write.xbox_value() == 0;
    if masked {
        rs.blend_enable = false;
    }
    if !live_object_state && !masked && !has(RenderStateType::AlphaBlendEnable) {
        return Err(StateRefusal::Unset("ALPHABLENDENABLE"));
    }
    if !live_object_state && rs.blend_enable && !has(RenderStateType::SrcBlend) {
        return Err(StateRefusal::Unset("SRCBLEND"));
    }
    if !live_object_state && rs.blend_enable && !has(RenderStateType::DestBlend) {
        return Err(StateRefusal::Unset("DESTBLEND"));
    }
    // A pass that turns the depth buffer off (`ZENABLE` 0, the screen
    // effects') neither tests nor writes it, whatever ZWRITEENABLE holds.
    let depth_off = has(RenderStateType::ZEnable) && rs.depth_mode == DepthBufferMode::Disabled;
    if !live_object_state && !has(RenderStateType::ZWriteEnable) && !depth_off {
        return Err(StateRefusal::Unset("ZWRITEENABLE"));
    }
    // The fog words (`FOGENABLE` and the fog unit's, `fog_gpu::FogWords`)
    // are not the pipeline's: the NV2A applies fog only where a combiner
    // reads the fog register, and every native builder programs its own
    // final combiner. A builder that draws a fog read feeds the register
    // per view (the world layers' `FogWords`, the screen passes'
    // `PostRaster::fog`); the others refuse the read
    // (`program::pixel_parity_with`).
    let stencil = if live_object_state {
        None
    } else {
        own_stencil(&rs, &has)?
    };
    let depth_offset = depth_offset(&rs, &has)?;
    if live_object_state && depth_offset.is_some() {
        // An object's offset is resolved at issue (`object_state`), which
        // draws none.
        return Err(StateRefusal::DepthBias);
    }
    Ok(Decoded {
        render: rs,
        stencil,
        depth_offset,
    })
}

/// The polygon offset of the fill mode in effect, when the implementation
/// turns it on with a non-zero offset. Both values must then be set by the
/// pass itself (`Unset`), or it would draw with the previous draw's.
fn depth_offset(
    rs: &RenderState,
    has: &dyn Fn(RenderStateType) -> bool,
) -> Result<Option<DepthOffset>, StateRefusal> {
    use crate::state::FillMode;
    use RenderStateType as R;
    let enabled = match rs.fill_mode {
        FillMode::Point => rs.point_offset_enable,
        FillMode::Wireframe => rs.wireframe_offset_enable,
        FillMode::Solid => rs.solid_offset_enable,
    };
    if !enabled {
        return Ok(None);
    }
    if !has(R::PolygonOffsetZOffset) {
        return Err(StateRefusal::Unset("POLYGONOFFSETZOFFSET"));
    }
    if !has(R::PolygonOffsetZSlopeScale) {
        return Err(StateRefusal::Unset("POLYGONOFFSETZSLOPESCALE"));
    }
    if !rs.depth_bias.is_finite() || !rs.depth_bias_slope_scale.is_finite() {
        return Err(StateRefusal::DepthBias);
    }
    Ok(
        (rs.depth_bias != 0.0 || rs.depth_bias_slope_scale != 0.0).then_some(DepthOffset {
            units: rs.depth_bias,
            slope: rs.depth_bias_slope_scale,
        }),
    )
}

/// The stencil words of an implementation that sets any: `STENCILENABLE`
/// 0 turns the test off whatever the device holds; 1 takes the test whole
/// from the pass, so every word it reads must be set there, or the pass
/// would inherit the previous draw's (`Unset`). A word set without
/// `STENCILENABLE` is refused too: the device's enable decides whether it
/// is read.
fn own_stencil(
    rs: &RenderState,
    has: &dyn Fn(RenderStateType) -> bool,
) -> Result<Option<crate::state::StencilState>, StateRefusal> {
    use RenderStateType as R;
    const WORDS: [(RenderStateType, &str); 7] = [
        (R::StencilFunc, "STENCILFUNC"),
        (R::StencilRef, "STENCILREF"),
        (R::StencilMask, "STENCILMASK"),
        (R::StencilWriteMask, "STENCILWRITEMASK"),
        (R::StencilFail, "STENCILFAIL"),
        (R::StencilZFail, "STENCILZFAIL"),
        (R::StencilPass, "STENCILPASS"),
    ];
    if !has(R::StencilEnable) {
        return match WORDS.iter().any(|&(t, _)| has(t)) {
            true => Err(StateRefusal::Unset("STENCILENABLE")),
            false => Ok(None),
        };
    }
    if !rs.stencil.enable {
        return Ok(Some(crate::state::StencilState {
            enable: false,
            ..Default::default()
        }));
    }
    if let Some(&(_, name)) = WORDS.iter().find(|&&(t, _)| !has(t)) {
        return Err(StateRefusal::Unset(name));
    }
    Ok(Some(rs.stencil))
}
