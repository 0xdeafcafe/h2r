//! The pixel translator's rules over the guest's shader inputs.
//!
//! The combiner words a draw's definition and live registers make, the fog
//! unit's parameters D3D derives, and the alpha comparison: pure rules over
//! `shaders::psh` types, kept here so `gfx` (the retail data, pass state and
//! pipelines) does not depend on the `shaders` crate. The inputs they read
//! ([`gfx::guest_program::ShaderInputs`]) stay in `gfx`.

use gfx::guest_program::ShaderInputs;
use gfx::state::CompareFunc;
use shaders::psh::{self, AlphaFunc, PixelShaderDef, argb};

/// The pixel translator's comparison for the device alpha-test state.
pub fn alpha_func(f: CompareFunc) -> AlphaFunc {
    match f {
        CompareFunc::Never => AlphaFunc::Never,
        CompareFunc::Less => AlphaFunc::Less,
        CompareFunc::Equal => AlphaFunc::Equal,
        CompareFunc::LessEqual => AlphaFunc::LessEqual,
        CompareFunc::Greater => AlphaFunc::Greater,
        CompareFunc::NotEqual => AlphaFunc::NotEqual,
        CompareFunc::GreaterEqual => AlphaFunc::GreaterEqual,
        CompareFunc::Always => AlphaFunc::Always,
    }
}

/// The guest's combiner program: render-state slots 0..57, texture modes
/// from slot 136, the last three dwords from the definition.
///
/// Whether there is a final combiner comes from the definition itself, as
/// D3D latches it at `SetPixelShader` (`0x3fa452`, device `+0x788`) and the
/// lazy commit reads the latch, not the definition: `final_latch` is that
/// value ([`ShaderInputs::final_combiner_latch`]). A definition bound with
/// a final combiner keeps it even when zero is later pushed to both
/// final-combiner methods ([`PixelShaderDef::explicit_final`]), and editing
/// the definition's buffer without rebinding changes neither way.
///
/// [`ShaderInputs::final_combiner_latch`]: gfx::guest_program::ShaderInputs::final_combiner_latch
pub fn guest_def(
    psdef: &[u32; 60],
    combiner_state: &[u32; 57],
    texture_modes: u32,
    final_latch: bool,
) -> PixelShaderDef {
    let words = combiner_words(psdef, combiner_state, texture_modes);
    let mut def = PixelShaderDef::from_words(&words);
    def.explicit_final = final_latch;
    def
}

pub fn combiner_words(psdef: &[u32; 60], states: &[u32; 57], modes: u32) -> [u32; 60] {
    let mut words = *psdef;
    words[..57].copy_from_slice(states);
    words[54] = modes;
    words
}

/// The exp fog scale per unit density, `−1/(16 ln 2)`, so that
/// `2^(16·scale·d)` is `e^(−density·d)`. D3D multiplies by its own
/// constant (`0x45E378`), which differs from this by about 4e-6 relative;
/// the ignored `tests/fog_xbe.rs` reads it from `$H2_XBE` and checks the
/// tolerance.
pub fn exp_fog_scale() -> f32 {
    (-1.0 / (16.0 * std::f64::consts::LN_2)) as f32
}

/// The exp2 fog scale per unit density, `−1/√(32 ln 2)`, so that
/// `2^(−32·(scale·d)²)` is `e^(−(density·d)²)`. D3D's own constant
/// (`0x45E374`) differs from this by a similar few parts per million.
pub fn exp2_fog_scale() -> f32 {
    (-1.0 / (32.0 * std::f64::consts::LN_2).sqrt()) as f32
}

/// `NV097_SET_FOG_GEN_MODE` values D3D pushes.
pub mod fog_gen {
    /// `FOGGEN_SPEC_ALPHA`: the specular alpha (no fog table).
    pub const SPEC_ALPHA: u32 = 0;
    /// `FOGGEN_RADIAL`: the eye-space distance (`D3DRS_RANGEFOGENABLE`).
    pub const RADIAL: u32 = 1;
    /// `FOGGEN_PLANAR`: the eye-space depth.
    pub const PLANAR: u32 = 2;
}

/// The fog state D3D's lazy commit pushes (`0x00400000`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct D3dFog {
    /// `NV097_SET_FOG_GEN_MODE` ([`fog_gen`]). It selects the coordinate
    /// of the fixed-function transform only: vertex programs, D3D's
    /// pass-through programs among them, supply the coordinate in `oFog`, so no
    /// draw this provider translates reads it.
    pub gen_mode: u32,
    /// `NV097_SET_FOG_ENABLE`, `NV097_SET_FOG_MODE` and the bias and scale
    /// of `NV097_SET_FOG_PARAMS`.
    pub fog: psh::fog::Fog,
}

/// D3D's fog commit (`0x00400000`), from `D3DRS_FOGENABLE`,
/// `D3DRS_FOGTABLEMODE`, `D3DRS_FOGSTART`, `D3DRS_FOGEND`,
/// `D3DRS_FOGDENSITY` (the float states as their raw words) and
/// `D3DRS_RANGEFOGENABLE`:
///
/// * fog off: only `SET_FOG_ENABLE` 0 is pushed. The other registers keep
///   their old values, which no longer matter (the factor reads 1); this
///   returns [`psh::fog::Fog::OFF`] and `SPEC_ALPHA`;
/// * `D3DFOG_NONE`: `LINEAR` with bias 1 and scale 1, so the factor is the
///   vertex's `oFog.x`, and generation mode `SPEC_ALPHA`;
/// * `D3DFOG_LINEAR` (3): scale `−1/(end − start)` and bias
///   `1 + end/(end − start)`, or scale `−8192` (`0x45DFF4`) when start and
///   end compare equal (the x87 compare is unordered for NaN, which
///   divides);
/// * `D3DFOG_EXP` (1): bias 1.5 and scale `density ·` [`exp_fog_scale`];
///   any other mode, `D3DFOG_EXP2` (2) included: bias 1.5 and scale
///   `density ·` [`exp2_fog_scale`] (D3D's own constants differ from these
///   closed forms by about 4e-6 relative);
/// * with a table mode the generation mode is `RADIAL` when
///   `D3DRS_RANGEFOGENABLE` is set and `PLANAR` otherwise.
///
/// The x87 code keeps intermediates in extended precision and rounds when
/// it stores each parameter; here intermediates are `f64`.
pub fn d3d_fog(
    enable: bool,
    table_mode: u32,
    start: u32,
    end: u32,
    density: u32,
    range_fog: bool,
) -> D3dFog {
    use psh::fog::{Fog, FogMode};
    let f = |w: u32| f32::from_bits(w) as f64;
    let table_gen = if range_fog {
        fog_gen::RADIAL
    } else {
        fog_gen::PLANAR
    };
    let (gen_mode, fog) = match table_mode {
        _ if !enable => (fog_gen::SPEC_ALPHA, Fog::OFF),
        0 => (fog_gen::SPEC_ALPHA, Fog::FROM_VERTEX),
        3 => {
            let (start, end) = (f(start), f(end));
            let k = if start == end {
                8192.0
            } else {
                1.0 / (end - start)
            };
            let fog = Fog {
                enable: true,
                mode: FogMode::Linear,
                bias: (end * k + 1.0) as f32,
                scale: -k as f32,
            };
            (table_gen, fog)
        }
        m => {
            let (mode, k) = if m == 1 {
                (FogMode::Exp, exp_fog_scale())
            } else {
                (FogMode::Exp2, exp2_fog_scale())
            };
            let fog = Fog {
                enable: true,
                mode,
                bias: 1.5,
                scale: (f(density) * k as f64) as f32,
            };
            (table_gen, fog)
        }
    };
    D3dFog { gen_mode, fog }
}

/// The fog uniform and `FOGCOLOR` a draw's combiners read, from the draw's
/// own render-state words: [`d3d_fog`] for `enable`, the table mode, the
/// start, end and density words (the float states as their raw words) and
/// `range_fog`, and [`argb`] for `fog_color`.
pub fn draw_fog(
    enable: bool,
    table_mode: u32,
    start: u32,
    end: u32,
    density: u32,
    range_fog: bool,
    fog_color: u32,
) -> ([f32; 4], [f32; 4]) {
    (
        d3d_fog(enable, table_mode, start, end, density, range_fog).fog.uniform(),
        argb(fog_color),
    )
}

/// The register combiners and their constants at a draw, suitable for
/// carrying in a scene overlay: `pixel_shader` is the bound definition,
/// `combiner_state` the render-state words 0..57, `texture_modes` the
/// `PS_TEXTURE_MODES` word, `final_latch` the bound definition's final
/// combiner latch ([`ShaderInputs::final_combiner_latch`]), `fog` and
/// `specular` the render states, `stippled` whether the draw is stippled
/// (nothing is carried then). `None` when no definition is bound, the draw
/// is stippled, or a programmed zero final combiner cannot be told from an
/// absent one.
pub fn overlay_shader_words(
    pixel_shader: Option<&[u32; 60]>,
    combiner_state: &[u32; 57],
    texture_modes: u32,
    final_latch: bool,
    fog: bool,
    specular: bool,
    stippled: bool,
) -> Option<[u32; 60]> {
    if stippled {
        return None;
    }
    let mut words = combiner_words(pixel_shader?, combiner_state, texture_modes);
    if words[8] == 0 && words[9] == 0 {
        if final_latch {
            return None;
        }
        (words[8], words[9]) = psh::d3d_default_final_combiner(fog, specular);
    }
    Some(words)
}

#[cfg(test)]
mod tests {
    #[test]
    fn overlay_reads_live_registers_and_keeps_definition_mappings() {
        let stored: [u32; 60] = std::array::from_fn(|i| 2000 + i as u32);
        let live: [u32; 57] = std::array::from_fn(|i| 5000 + i as u32);
        let words = super::combiner_words(&stored, &live, 73);
        assert_eq!(words[..54], live[..54]);
        assert_eq!(words[54], 73);
        assert_eq!(words[55..57], live[55..]);
        assert_eq!(words[57..], stored[57..]);
        assert_eq!(super::overlay_shader_words(Some(&stored), &live, 73, true, false, false, false), Some(words));
        assert!(super::overlay_shader_words(Some(&stored), &live, 73, true, false, false, true).is_none());
        assert!(super::overlay_shader_words(None, &live, 73, true, false, false, false).is_none());
    }

    #[test]
    fn overlay_final_observes_the_bind_time_latch() {
        let (stored, live) = ([0u32; 60], [0u32; 57]);
        assert!(super::overlay_shader_words(Some(&stored), &live, 0, true, false, false, false).is_none());
        let defaulted = super::overlay_shader_words(Some(&stored), &live, 0, false, false, false, false).unwrap();
        assert_eq!((defaulted[8], defaulted[9]), shaders::psh::d3d_default_final_combiner(false, false));
    }
}
