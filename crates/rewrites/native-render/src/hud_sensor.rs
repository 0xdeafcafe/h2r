//! The motion sensor's draw as overlay items (docs/rewrites/native-render/ui/native-hud-overlay.md,
//! "The motion sensor in Rust"): the setup `0x00254200`, the blips
//! `0x00254490` and the composite `0x002548f0` as one HUD list. The guest's
//! target `0x1d` is an offscreen of the list ([`TARGET`]), cleared to zero
//! and drawn with every pass writing colour only (`0x10101`): the blips
//! added (ONE, ONE), the filter pass of the interface's `+0x3c` bitmap in
//! the HUD colour (ONE, SRCALPHA) and the mask pass of its `+0x44` bitmap
//! (ZERO, SRCALPHA). The final pass samples the target over the HUD about
//! the sensor's centre (ONE, INVSRCALPHA), scaled by the HUD value. Each
//! pass is the PSDEF `0x00015180` is given, translated as every HUD
//! shader's (`ui_gpu::hud_shader`). Pure: `render_bridge::native_hud::sensor`
//! reads the corners and values from the guest.

use frame_scene::{
    ClipRect, Overlay, OverlayBlend, OverlayError, OverlayItem, OverlayMaterial, OverlayTexture, OverlayVertex, Program,
    Sampler,
};

/// The setup's target (`0x00014bc0(0x1d)`), as the list's offscreen id.
pub const TARGET: u32 = 0x1d;
/// The target's texels: the extent of the composite's fans over it (the
/// `64.0` immediates at `0x00254d8a`..`0x00254ece`).
pub const TARGET_SIZE: [u32; 2] = [64, 64];
/// The UI's guest frame the composite lands in, as the HUD's quads.
pub const FRAME: [u32; 2] = [640, 480];
/// The PSDEF block (`0x00484f68`): 60 words.
pub const PSDEF_WORDS: usize = 60;

/// D3D's ZERO, ONE, SRCALPHA and INVSRCALPHA, and ADD.
const ZERO: u32 = 0;
const ONE: u32 = 1;
const SRC_ALPHA: u32 = 0x302;
const INV_SRC_ALPHA: u32 = 0x303;
const ADD: u32 = 0x8006;

/// The block zeroed, `set`'s words written, one combiner stage over one
/// projected texture (`[0x0048503c]`, `[0x00485040]`).
fn psdef(set: &[(usize, u32)]) -> [u32; PSDEF_WORDS] {
    let mut w = [0u32; PSDEF_WORDS];
    for &(i, v) in set {
        w[i] = v;
    }
    w[53] = 1;
    w[54] = 1;
    w
}

/// The blips' words (`0x00254455`..`0x00254485`): the final combiner
/// `t0 * v0`, no alpha.
pub fn blip_words() -> [u32; PSDEF_WORDS] {
    psdef(&[(8, 0x0804_0000)])
}

/// The filter pass's words (`0x00254b1b`..`0x00254b71`): stage 0 `t0 * v0`
/// in colour and alpha (`0x18140000`) into `r0`, the final combiner `r0`.
pub fn filter_words() -> [u32; PSDEF_WORDS] {
    psdef(&[(34, 0x0804_0000), (45, 0xc0), (0, 0x1814_0000), (26, 0xc0), (8, 0xc), (9, 0x1c00)])
}

/// The mask pass's words (`0x00254de9`..`0x00254e1c`): the final combiner
/// `t0`.
pub fn mask_words() -> [u32; PSDEF_WORDS] {
    psdef(&[(8, 0x8), (9, 0x1800)])
}

/// The final pass's words (`0x00254fde`..`0x00255058`): stage 0 `t0 * c0`
/// in colour and alpha (`0x18110000`) into `t0`, `c0` the HUD value's byte
/// `alpha` in all four channels, the final combiner `t0`.
pub fn composite_words(alpha: u8) -> [u32; PSDEF_WORDS] {
    psdef(&[
        (10, u32::from_le_bytes([alpha; 4])),
        (34, 0x0801_0000),
        (45, 0x80),
        (0, 0x1811_0000),
        (26, 0x80),
        (43, 0xff00_ff00),
        (8, 0x8),
        (9, 0x1800),
    ])
}

/// One pass: its texture and its four corners, in target pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub texture: OverlayTexture,
    pub corners: [OverlayVertex; 4],
}

/// The sensor's passes, as the guest's calls make them.
#[derive(Clone, Debug, PartialEq)]
pub struct Sensor {
    /// Each blip: its bitmap's first image and its quad, in target pixels.
    pub blips: Vec<Pass>,
    /// The filter pass (the wash), in the HUD colour.
    pub filter: Pass,
    /// The mask pass (the tint).
    pub mask: Pass,
    /// The final pass's corners, in the UI frame's pixels; its texture is
    /// the target.
    pub composite: [OverlayVertex; 4],
    /// The HUD value as a byte (`0x001392a9` times `[0x0045dc38]`).
    pub alpha: u8,
}

/// `pass` into `list` by `words`, blended `(source, dest)` and added,
/// colour channels written.
fn push(list: &mut Overlay, pass: &Pass, words: [u32; PSDEF_WORDS], blend: (u32, u32)) -> Result<(), OverlayError> {
    let material = OverlayMaterial {
        program: Program::Shader { tag: 0 },
        texture: pass.texture,
        // Linear, clamped. The filter pass's stage addresses the border
        // (`[0x00404dd0]` 4, colour `0x46000000`), which its corners
        // reach only for a value past 1, and the mask pass clears the
        // target's edge.
        sampler: Sampler { wrap: false, point: false },
        blend: OverlayBlend::On { source: blend.0, dest: blend.1, equation: ADD },
    };
    let n = list.push_quad(material, ClipRect::full(list.size), pass.corners)?;
    let item = &mut list.items[n as usize];
    item.shader_words = Some(Box::new(words));
    item.shader_stages = [Some(pass.texture), None, None, None];
    item.color_write = OverlayItem::RGB_WRITE;
    Ok(())
}

/// The sensor as the HUD's list over the UI frame: the target, then the
/// final pass sampling it.
pub fn list(sensor: &Sensor) -> Result<Overlay, OverlayError> {
    let mut target = Overlay::new(TARGET_SIZE);
    for blip in &sensor.blips {
        push(&mut target, blip, blip_words(), (ONE, ONE))?;
    }
    push(&mut target, &sensor.filter, filter_words(), (ONE, SRC_ALPHA))?;
    push(&mut target, &sensor.mask, mask_words(), (ZERO, SRC_ALPHA))?;
    let mut list = Overlay::new(FRAME);
    list.push_offscreen(TARGET, [0.0; 4], target)?;
    let composite = Pass { texture: OverlayTexture::Offscreen { target: TARGET }, corners: sensor.composite };
    push(&mut list, &composite, composite_words(sensor.alpha), (ONE, INV_SRC_ALPHA))?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::{NoGlyphs, OverlayPlan};
    use frame_scene::OverlayKind;

    pub(crate) fn quad(x0: f32, y0: f32, x1: f32, y1: f32, color: [f32; 4]) -> [OverlayVertex; 4] {
        let c = |x, y, u, v| OverlayVertex { position: [x, y], uv: [u, v], color };
        [c(x0, y0, 0.0, 0.0), c(x1, y0, 1.0, 0.0), c(x1, y1, 1.0, 1.0), c(x0, y1, 0.0, 1.0)]
    }

    fn sensor() -> Sensor {
        let bitmap = |tag| OverlayTexture::Bitmap { tag, image: 0 };
        Sensor {
            blips: vec![
                Pass { texture: bitmap(0xe001_0002), corners: quad(8.0, 8.0, 12.0, 12.0, [1.0, 0.5, 0.0, 1.0]) },
                Pass { texture: bitmap(0xe002_0003), corners: quad(30.0, 30.0, 34.0, 34.0, [0.0, 0.5, 1.0, 1.0]) },
            ],
            filter: Pass { texture: bitmap(0xe003_0004), corners: quad(0.0, 0.0, 64.0, 64.0, [0.4, 0.6, 1.0, 1.0]) },
            mask: Pass { texture: bitmap(0xe004_0005), corners: quad(0.0, 0.0, 64.0, 64.0, [0.4, 0.8, 0.4, 1.0]) },
            composite: quad(40.0, 380.0, 104.0, 444.0, [0.4, 0.8, 0.4, 1.0]),
            alpha: 0x80,
        }
    }

    #[test]
    fn the_words_are_the_blocks_the_guest_writes() {
        // Every pass: one stage, stage 0 projected.
        for w in [blip_words(), filter_words(), mask_words(), composite_words(7)] {
            assert_eq!((w[53], w[54]), (1, 1));
        }
        let w = blip_words();
        assert_eq!((w[8], w[9], w[0], w[34]), (0x0804_0000, 0, 0, 0));
        let w = filter_words();
        assert_eq!([w[0], w[8], w[9], w[26], w[34], w[45]], [0x1814_0000, 0xc, 0x1c00, 0xc0, 0x0804_0000, 0xc0]);
        let w = composite_words(0x5a);
        assert_eq!([w[0], w[10], w[26], w[34], w[43], w[45]], [0x1811_0000, 0x5a5a_5a5a, 0x80, 0x0801_0000, 0xff00_ff00, 0x80]);
        // The definition the HUD shader path reads them as.
        #[cfg(feature = "gpu")]
        {
            let def = shaders::psh::PixelShaderDef::from_words(&composite_words(0x5a));
            assert_eq!((def.constant0[0], def.final_inputs_abcd, def.final_inputs_efg), (0x5a5a_5a5a, 8, 0x1800));
            assert_eq!((def.rgb_inputs[0], def.alpha_inputs[0], def.rgb_outputs[0]), (0x0801_0000, 0x1811_0000, 0x80));
        }
    }

    #[test]
    fn the_list_is_the_target_then_its_composite() {
        let list = list(&sensor()).unwrap();
        assert_eq!(list.check(), Ok(()));
        assert_eq!(list.items.iter().map(|i| i.kind).collect::<Vec<_>>(), [OverlayKind::Offscreen, OverlayKind::Quad]);
        let off = list.offscreen_of(&list.items[0]).unwrap();
        assert_eq!((off.target, off.clear, off.items.size), (TARGET, Some([0.0; 4]), TARGET_SIZE));
        let blends: Vec<_> = off.items.items.iter().map(|i| i.material.blend).collect();
        let on = |source, dest| OverlayBlend::On { source, dest, equation: ADD };
        assert_eq!(blends, [on(1, 1), on(1, 1), on(1, 0x302), on(0, 0x302)]);
        assert!(off.items.items.iter().all(|i| i.color_write == OverlayItem::RGB_WRITE));
        let composite = &list.items[1];
        assert_eq!(composite.material.texture, OverlayTexture::Offscreen { target: TARGET });
        assert_eq!(composite.shader_stages[0], Some(OverlayTexture::Offscreen { target: TARGET }));
        assert_eq!(composite.material.blend, on(1, 0x303));
        assert_eq!(composite.shader_words.as_deref(), Some(&composite_words(0x80)[..]));
    }

    /// The whole list planned as the HUD's pass plans it: the target's
    /// four passes at its own 64 texels (two blips joining one batch
    /// would differ in texture, so four batches), the composite one batch
    /// on the window's target.
    #[test]
    fn the_plan_draws_the_target_at_its_own_size_before_the_composite() {
        let list = list(&sensor()).unwrap();
        let plan = OverlayPlan::new(&list, [1280, 960], &NoGlyphs);
        assert_eq!(plan.offscreens.len(), 1);
        let off = &plan.offscreens[0];
        assert_eq!((off.target, off.plan.target), (TARGET, TARGET_SIZE));
        assert_eq!(off.plan.batches.len(), 4);
        assert_eq!(off.plan.stats.refused_material, 0);
        // The target's pixels map to its own clip space.
        assert_eq!(off.plan.vertices[8].position, [-1.0, 1.0], "the filter pass's corner at (0, 0)");
        assert_eq!(off.plan.vertices[10].position, [1.0, -1.0], "and at (64, 64)");
        let s = off.plan.batches[0].scissor;
        assert_eq!([s.x, s.y, s.width, s.height], [0, 0, 64, 64]);
        // The composite: one batch, scaled to the window.
        assert_eq!(plan.batches.len(), 1);
        let s = plan.batches[0].scissor;
        assert_eq!([s.x, s.y, s.width, s.height], [0, 0, 1280, 960]);
        assert_eq!(plan.stats.items, 2);
        assert_eq!(plan.stats.drawn(), 2);
    }
}
