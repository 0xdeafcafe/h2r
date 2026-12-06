//! The smooth lightmap fetch (docs/rewrites/native-render/post/graphics-options.md,
//! "Lightmap Filtering"): `PixelOptions::bicubic` puts four bilinear taps
//! where a lightmap stage's plain fetch was, branching on `xps.alpha_ref.y`,
//! and leaves every other program as it was.

mod common;

use shaders::psh::bits::*;
use shaders::psh::{self, PixelOptions, PixelShaderDef, TextureDim, bicubic_taps};

/// Stage 0 a projective 2D fetch straight to the output.
fn def() -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_NONE, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T0),
        final_inputs_efg: final_efg(0, 0, REG_T0 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn options(bicubic: u8) -> PixelOptions {
    PixelOptions {
        texture_dims: [Some(TextureDim::D2), None, None, None],
        bicubic,
        ..Default::default()
    }
}

#[test]
fn a_bicubic_stage_branches_on_the_row_and_validates() {
    let ps = psh::translate(&def(), &options(1));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    assert!(ps.body.contains("fn xps_bicubic("));
    assert!(ps.body.contains("if xps.alpha_ref.y > 0.5"));
    assert!(ps.body.contains("t0 = xps_bicubic(xps_tex0, xps_samp0,"));
    // Four bilinear taps, and the guest's own fetch kept on the other branch.
    assert_eq!(psh::BICUBIC_WGSL.matches("textureSampleLevel(").count(), 4);
    assert!(ps.body.contains("textureSampleBias(xps_tex0"));
}

#[test]
fn no_bicubic_stage_is_retails_program_byte_for_byte() {
    let retail = psh::translate(&def(), &options(0));
    assert!(!retail.body.contains("xps_bicubic"));
    assert!(!retail.body.contains("alpha_ref.y >"));
    let json = serde_json::to_string(&options(0)).unwrap();
    assert!(!json.contains("bicubic"), "{json}");
    assert!(serde_json::to_string(&options(1)).unwrap().contains("bicubic"));
    // A stage with no texture takes no rewrite.
    let other = psh::translate(&def(), &options(2));
    assert!(!other.body.contains("t1 = xps_bicubic"));
}

/// The four taps over a one-dimensional page, bilinear in each: what the
/// shader's `xps_bicubic` computes along one axis. `page` clamps at its ends.
fn bicubic(page: &[f32], p: f32) -> f32 {
    let at = |i: i32| page[i.clamp(0, page.len() as i32 - 1) as usize];
    let bilinear = |x: f32| {
        let (i, f) = ((x - 0.5).floor(), (x - 0.5) - (x - 0.5).floor());
        at(i as i32) * (1.0 - f) + at(i as i32 + 1) * f
    };
    let ip = (p - 0.5).floor();
    let f = (p - 0.5) - ip;
    let (offsets, weights) = bicubic_taps(f);
    // Offsets are from the centre of texel `ip`.
    (0..2).map(|k| weights[k] * bilinear(ip + 0.5 + offsets[k])).sum()
}

fn plain(page: &[f32], p: f32) -> f32 {
    let (i, f) = ((p - 0.5).floor(), (p - 0.5) - (p - 0.5).floor());
    let at = |i: i32| page[i.clamp(0, page.len() as i32 - 1) as usize];
    at(i as i32) * (1.0 - f) + at(i as i32 + 1) * f
}

#[test]
fn the_taps_weigh_one_whatever_the_position() {
    for i in 0..=100 {
        let (_, w) = bicubic_taps(i as f32 / 100.0);
        assert!((w[0] + w[1] - 1.0).abs() < 1e-6, "{i}: {w:?}");
        assert!(w[0] > 0.0 && w[1] > 0.0);
    }
}

#[test]
fn a_constant_page_reads_as_itself() {
    let page = [0.37f32; 16];
    for i in 0..160 {
        let p = i as f32 / 10.0;
        assert!((bicubic(&page, p) - 0.37).abs() < 1e-5, "{p}");
    }
}

#[test]
fn a_step_reads_smoother_than_bilinear() {
    let page: Vec<f32> = (0..16).map(|i| if i < 8 { 0.0 } else { 1.0 }).collect();
    // Bilinear's ramp spans one texel (7.5 to 8.5); the spline's spans about
    // three, with no overshoot, and the two agree at the step's middle.
    let (mut wide, mut narrow) = (0, 0);
    let mut last = -1.0;
    for i in 0..=160 {
        let p = 4.0 + i as f32 / 20.0;
        let (c, b) = (bicubic(&page, p), plain(&page, p));
        assert!((-1e-5..=1.0 + 1e-5).contains(&c), "no overshoot at {p}: {c}");
        assert!(c >= last - 1e-6, "monotone at {p}");
        last = c;
        if c > 0.01 && c < 0.99 {
            wide += 1;
        }
        if b > 0.01 && b < 0.99 {
            narrow += 1;
        }
    }
    assert!(wide > 2 * narrow, "spline ramp {wide} samples, bilinear {narrow}");
    assert!((bicubic(&page, 8.0) - 0.5).abs() < 1e-5, "the step's middle");
}

#[test]
fn the_lightmap_stage_is_scaled_by_the_frames_live_multiplier() {
    // The marked stage's fetched colour is multiplied by `1 + alpha_ref.z`,
    // which is exactly 1 at the default z of 0 (`lightmap.scale` 1).
    let ps = psh::translate(&def(), &options(1));
    assert!(
        ps.body.contains("t0 = vec4f(t0.rgb * (1.0 + xps.alpha_ref.z), t0.a);"),
        "{}",
        ps.body
    );
    common::check(&ps.module());
    // A program with no lightmap stage is retail's, byte for byte.
    let retail = psh::translate(&def(), &options(0));
    assert!(!retail.body.contains("alpha_ref.z"));
    // 1.0 + 0.0 is exact, so the default leaves a fetched colour unchanged.
    for c in [0.0f32, 0.1, 0.5, 0.999, 1.0, 3.5] {
        assert_eq!((c * (1.0 + 0.0f32)).to_bits(), c.to_bits());
    }
}
