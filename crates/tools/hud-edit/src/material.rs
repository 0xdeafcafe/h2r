//! The game's HUD material on the editor's CPU canvas. See
//! docs/engine/native-render/ui/native-hud-overlay.md, "The material in Rust".
//! The sprite picker has already sampled the widget bitmap. Run the
//! shader's combiners once per distinct sample, then blend at each pixel.

use std::collections::HashMap;
use std::io::{Read, Seek};

use frame_scene::{LayerInputs, OverlayBlend};
use gfx::state::{BlendFactor, BlendOp, ColorWriteMask, CompareFunc};
use hud_kit_core::walk;
use map::{Map, TagId};
use native_render::hud_material::{HudRefusal, HudShader, HudState as PassState, StageTexture};
use shaders::psh::{self, PixelOptions, PixelShaderDef, interp};
use tags_material::ShaderLibrary;

use crate::layout::SPECIAL_SHIELD;
use crate::model::{Widget, WidgetKind};
use crate::state::HudState;

#[derive(Default)]
pub(crate) struct Materials {
    library: Option<Result<ShaderLibrary, String>>,
    // The steady shield layers and the two player palettes give different
    // constants for the same shader. Fill and clock are sampled at draw.
    shaders: HashMap<(TagId, bool, usize), Result<HudShader, HudRefusal>>,
}

/// The view inputs given by a still picture. The view is fully visible.
/// At rest the delayed and actual shield levels agree, so the damage
/// flash (vector 36) is zero. The other colours are the walk's B and C.
fn view(elite: bool, layer: usize) -> LayerInputs {
    let mut view = LayerInputs::default();
    view.set_scalar(40, 1.0f32.to_bits());
    let (b, c) = if layer == 0 {
        walk::shield_layer_colours(elite)
    } else {
        // walk::bitmap_widget, special type 5, layers above the first.
        let colour = [0xff0000, 0x00ff00, 0xffff00, 0x7f00ff][layer - 1];
        (colour, colour)
    };
    for (n, rgb) in [(36, 0), (37, b), (38, c)] {
        let [r, g, b, _] = psh::argb(rgb);
        view.set_vector(n, [r, g, b].map(f32::to_bits));
    }
    view
}

fn resolve(lib: &mut ShaderLibrary, id: TagId, elite: bool, layer: usize) -> Result<HudShader, HudRefusal> {
    let shader = HudShader::resolve(lib, id)?;
    if !shader.per_draw() {
        return Ok(shader);
    }
    let inputs = shader.inputs_with(&view(elite, layer), None)?;
    HudShader::resolve_with(lib, id, Some(inputs))
}

impl Materials {
    fn sample(
        &mut self,
        map: &mut Map<impl Read + Seek>,
        w: &Widget,
        st: &HudState,
        fill: Option<f32>,
        layer: usize,
    ) -> Result<Pass, String> {
        let id = w.shader().ok_or("no material")?;
        let elite = st.words[0] & 0x2000 != 0;
        let lib = self.library.get_or_insert_with(|| ShaderLibrary::read(map).map_err(|e| e.to_string()))
            .as_mut().map_err(|e| e.clone())?;
        let shader = self.shaders.entry((id, elite, layer)).or_insert_with(|| resolve(lib, id, elite, layer))
            .as_ref().map_err(|e| e.name().to_owned())?;
        let mut values = w.inputs().map(|n| st.input(n).0);
        if w.key.kind == WidgetKind::Bitmap && w.special() == SPECIAL_SHIELD {
            let level = (st.shield - layer as f32).clamp(0.0, 1.0);
            values[0] = level;
            values[1] = level;
        }
        if let Some(fill) = fill {
            values[0] = fill;
        }
        // render_bridge::native_hud::hud_inputs::function_input. The
        // provider returns one for names outside its switch.
        let provider = |name: u32| Some(match name {
            0x0a00_05cf..=0x0a00_05d2 => values[(name - 0x0a00_05cf) as usize],
            0x0900_05ce => if elite { 1.0 } else { 0.0 },
            _ => 1.0,
        });
        let sample = shader.sample(Some(f64::from(st.input(2).0)), &provider).map_err(|e| e.name())?;
        if !native_render::ui_gpu::hud_shader_supported(&sample.words) {
            return Err("unsupported pixel program".into());
        }
        for (i, stage) in sample.stages.iter().enumerate() {
            if (sample.words[54] >> (5 * i)) & 31 == 0 {
                continue;
            }
            if *stage != StageTexture::Widget && !(w.key.kind == WidgetKind::Text && *stage == StageTexture::Glyphs) {
                return Err("needs a separate texture".into());
            }
        }
        Ok(Pass::new(&sample.words, shader.state, shader.alpha_kill))
    }

    /// The walk emits no shield layer at zero. Its frame is a separate
    /// widget with a separate material. No threshold remapping here:
    /// shield_test applies its own curves to both inputs.
    pub(crate) fn bitmap(
        &mut self,
        map: &mut Map<impl Read + Seek>,
        w: &Widget,
        st: &HudState,
        fill: Option<f32>,
    ) -> Result<Vec<Pass>, String> {
        let layers = if w.special() == SPECIAL_SHIELD { st.shield.ceil().clamp(0.0, 5.0) as usize } else { 1 };
        (0..layers).map(|layer| self.sample(map, w, st, fill, layer)).collect()
    }

    pub(crate) fn text(
        &mut self,
        map: &mut Map<impl Read + Seek>,
        w: &Widget,
        st: &HudState,
    ) -> Result<[u8; 4], String> {
        let mut pass = self.sample(map, w, st, None, 0)?;
        Ok(pass.shade([255; 4]).unwrap_or([0; 4]))
    }
}

struct Texel([u8; 4]);

impl interp::Sampler for Texel {
    fn sample(&self, _: usize, _: psh::TextureDim, _: [f32; 3]) -> [f32; 4] {
        self.0.map(|v| f32::from(v) / 255.0)
    }
}

pub(crate) struct Pass {
    def: PixelShaderDef,
    options: PixelOptions,
    uniforms: interp::Uniforms,
    state: PassState,
    colours: HashMap<[u8; 4], Option<[u8; 4]>>,
}

impl Pass {
    fn new(words: &[u32; 60], state: PassState, kill: u8) -> Self {
        let def = PixelShaderDef::from_words(words);
        let (c0, c1) = def.embedded_constants();
        let options = PixelOptions {
            alpha_test: state.alpha_test.and_then(|(f, _)| CompareFunc::from_xbox(f)).map(native_render::guest_shader::alpha_func),
            alpha_kill: std::array::from_fn(|i| kill & (1 << i) != 0),
            ..Default::default()
        };
        let alpha_ref = [state.alpha_test.map_or(0.0, |(_, a)| f32::from(a)); 4];
        let uniforms = interp::Uniforms { c0, c1, alpha_ref, ..Default::default() };
        Self { def, options, uniforms, state, colours: HashMap::new() }
    }

    pub(crate) fn shade(&mut self, texel: [u8; 4]) -> Option<[u8; 4]> {
        *self.colours.entry(texel).or_insert_with(|| {
            let inputs = interp::Inputs { d0: [1.0; 4], t: [[0.0, 0.0, 0.0, 1.0]; 4], ..Default::default() };
            interp::run(&self.def, &self.options, &inputs, &self.uniforms, &Texel(texel))
                .map(|rgba| rgba.map(|v| (v * 255.0).round() as u8))
        })
    }

    /// Blend the program's output as the overlay does. In particular,
    /// ONE / INVSRCALPHA already includes the source alpha in RGB.
    /// The preview canvas has an opaque backdrop.
    pub(crate) fn blend(&self, dst: &mut [u8], pixel: [u8; 4]) {
        let s = pixel.map(|v| f32::from(v) / 255.0);
        let mask = ColorWriteMask::from_xbox(self.state.color_write);
        for (i, written) in [mask.red, mask.green, mask.blue].into_iter().enumerate() {
            if !written {
                continue;
            }
            let OverlayBlend::On { source, dest, equation } = self.state.blend else {
                dst[i] = pixel[i];
                continue;
            };
            let d = f32::from(dst[i]) / 255.0;
            let k = self.state.blend_constant;
            let factor = |f| match BlendFactor::from_xbox(f) {
                Some(BlendFactor::One | BlendFactor::DestAlpha) => 1.0,
                Some(BlendFactor::SrcColor) => s[i],
                Some(BlendFactor::InvSrcColor) => 1.0 - s[i],
                Some(BlendFactor::SrcAlpha) => s[3],
                Some(BlendFactor::InvSrcAlpha) => 1.0 - s[3],
                Some(BlendFactor::DestColor) => d,
                Some(BlendFactor::InvDestColor) => 1.0 - d,
                Some(BlendFactor::ConstantColor) => k[i],
                Some(BlendFactor::InvConstantColor) => 1.0 - k[i],
                Some(BlendFactor::ConstantAlpha) => k[3],
                Some(BlendFactor::InvConstantAlpha) => 1.0 - k[3],
                _ => 0.0,
            };
            let (a, b) = (s[i] * factor(source), d * factor(dest));
            let out = match BlendOp::from_xbox(equation) {
                Some(BlendOp::Min) => s[i].min(d),
                Some(BlendOp::Max) => s[i].max(d),
                Some(BlendOp::Subtract) => a - b,
                Some(BlendOp::ReverseSubtract | BlendOp::ReverseSubtractSigned) => b - a,
                _ => a + b,
            };
            dst[i] = (out * 255.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shaders::psh::bits::*;

    #[test]
    fn the_material_colours_the_mask_and_tests_its_alpha_before_blending() {
        let mut words = [0; 60];
        words[54] = texture_modes([TEX_PROJECT2D, 0, 0, 0]);
        words[8] = inputs(0, 0, 0, REG_C0);
        words[9] = final_efg(0, 0, REG_T0 | CHAN_ALPHA, 0);
        words[43] = 0xff00_78f0;
        let state = PassState {
            blend: OverlayBlend::ALPHA,
            blend_constant: [0.; 4],
            alpha_test: None,
            color_write: 0x10101,
        };
        let mut pass = Pass::new(&words, state, 1);
        assert_eq!(pass.shade([0, 255, 0, 0]), None);
        let pixel = pass.shade([0, 255, 0, 128]).unwrap();
        assert_eq!(pixel, [0, 120, 240, 128]);
        let mut dst = [0, 0, 0, 255];
        pass.blend(&mut dst, pixel);
        assert_eq!(dst, [0, 60, 120, 255]);
        pass.state.blend = OverlayBlend::On { source: 1, dest: 0x303, equation: 0x8006 };
        pass.state.color_write = 1;
        pass.blend(&mut dst, [20, 40, 100, 128]);
        assert_eq!(dst, [0, 60, 160, 255]);
    }

    #[test]
    fn steady_shields_use_the_players_palette_and_overshield_layers() {
        let chief = view(false, 0);
        let rgb = |v: [f32; 3]| v.map(|c| (c * 255.).round() as u8);
        assert_eq!(chief.scalar(40), Some(1.0));
        assert_eq!(chief.vector(36), Some([0.; 3]));
        assert_eq!(rgb(chief.vector(37).unwrap()), [0, 85, 170]);
        assert_eq!(rgb(chief.vector(38).unwrap()), [0, 120, 240]);
        assert_eq!(rgb(view(true, 0).vector(38).unwrap()), [156, 70, 193]);
        assert_eq!(rgb(view(false, 1).vector(38).unwrap()), [255, 0, 0]);
    }
}
