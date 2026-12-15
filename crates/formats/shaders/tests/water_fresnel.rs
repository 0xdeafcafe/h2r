//! The ocean's projected mirror (`PixelOptions::water_fresnel`,
//! docs/engine/native-render/post/graphics-options.md, "The ocean's
//! mirror"): the module of an ocean-style pass with and without the bit,
//! and a GPU run of the projection against the CPU's.

mod common;

use shaders::psh::bits::*;
use shaders::psh::water_fresnel::{self, Block};
use shaders::psh::{self, PixelOptions, PixelShaderDef, TextureDim};

/// The ocean's reflection as `water_ocean` has it: stage 0 the bump map,
/// stage 1 the mirror (target `0x15`) read through the bump, the output a
/// quarter of the mirror over the bump's colour, as retail mixes in only
/// a little.
fn ocean_def() -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_BUMPENVMAP, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T1),
        final_inputs_efg: final_efg(0, 0, REG_T1 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn ocean_options(water_fresnel: u8) -> PixelOptions {
    PixelOptions { texture_dims: [Some(TextureDim::D2), Some(TextureDim::D2), None, None], water_fresnel, ..Default::default() }
}

/// Retail compiles the pass without the bit: the module it always was,
/// with no trace of the mirror. A bit on a stage with no texture is no
/// bit, and zero is left out of persisted keys.
#[test]
fn without_the_bit_the_pass_is_retails_byte_for_byte() {
    let retail = psh::translate(&ocean_def(), &ocean_options(0));
    assert_eq!(retail.module(), psh::translate(&ocean_def(), &PixelOptions { texture_dims: ocean_options(0).texture_dims, ..Default::default() }).module());
    for word in ["xps_mirror", "xps_frag", "@group(0) @binding(3)"] {
        assert!(!retail.module().contains(word), "{word} in a retail module");
    }
    assert_eq!(psh::translate(&ocean_def(), &ocean_options(0b0100)).module(), retail.module(), "stage 2 has no texture");
    assert!(!serde_json::to_string(&ocean_options(0)).unwrap().contains("water_fresnel"));
    assert!(serde_json::to_string(&ocean_options(0b10)).unwrap().contains("water_fresnel"));
}

/// Planar's and Full's program moves the mirror's fetch onto the view's
/// mirror (the fragment's pixel plus the bump's offset) and changes
/// nothing else: the combiners weigh it and the final combiner fogs it as
/// retail's do, with no blend after them.
#[test]
fn with_the_bit_the_mirror_is_read_at_the_pixel_and_weighed_by_the_combiners() {
    let retail = psh::translate(&ocean_def(), &ocean_options(0)).module();
    let ps = psh::translate(&ocean_def(), &ocean_options(0b10));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    let m = ps.module();
    common::check(&m);
    assert_ne!(m, retail);
    assert!(m.contains("@group(0) @binding(3) var<uniform> xps_mirror: XpsMirror;"), "{m}");
    // Keep the bump but project the base coordinate from the drawn view.
    assert!(m.contains("xps_mirror_uv(xps_frag.xy, (uv - i.t1.xy) * xps.tex_scale[1].xy"), "{m}");
    let fetch = "let uv = i.t1.xy + vec2f(m.x * d.x + m.z * d.y, m.y * d.x + m.w * d.y);";
    assert!(retail.contains(fetch) && m.contains(fetch), "{m}");
    assert!(m.contains("xps_frag = v.position;"), "{m}");
    // The combiners' colour is the pass's colour: no weight or blend after.
    assert!(m.contains("    return XpsResult(color, kill);\n}"), "{m}");
    for word in ["xps_mirror_blend", "xps_mirror_weight", "xps_mirror_refl"] {
        assert!(!m.contains(word), "{word}: {m}");
    }
    // A plain projective mirror (no bump) has no offset.
    let flat_def = PixelShaderDef { texture_modes: texture_modes([TEX_PROJECT2D, TEX_NONE, TEX_NONE, TEX_NONE]), ..ocean_def() };
    let flat = psh::translate(&flat_def, &PixelOptions { texture_dims: [Some(TextureDim::D2), None, None, None], water_fresnel: 1, ..Default::default() }).module();
    common::check(&flat);
    assert!(flat.contains("xps_mirror_uv(xps_frag.xy, vec2f(0.0)"));
}

/// The shader's projection, run on the GPU, is the block's: the pixel
/// scaled and offset, plus the shift, clamped to the mirror; a block with
/// no window returns the stage's own coordinates.
#[test]
fn the_shaders_projection_is_the_blocks() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let source = format!(
        "{}{}",
        water_fresnel::WGSL,
        r#"
@group(1) @binding(8) var<storage, read> input: array<f32>;
@group(1) @binding(9) var<storage, read_write> output: array<f32>;

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    let p = vec2f(input[4u * i], input[4u * i + 1u]);
    let shift = vec2f(input[4u * i + 2u], input[4u * i + 3u]);
    let uv = xps_mirror_uv(p, shift, vec2f(0.25, 0.75));
    output[2u * i] = uv.x;
    output[2u * i + 1u] = uv.y;
}
"#
    );
    common::check(&source);
    let on = Block { uv: [1.0 / 1280.0, 1.0 / 960.0, 0.0, 0.0] };
    let cases: [[f32; 4]; 4] = [[640.0, 480.0, 0.0, 0.0], [640.0, 480.0, 0.01, -0.02], [0.0, 0.0, -0.5, 0.0], [1280.0, 960.0, 0.5, 0.5]];
    let input: Vec<f32> = cases.iter().flatten().copied().collect();
    let n = cases.len();
    let run = |block: &Block| gpu.run(&source, "main", water_fresnel::BINDING, &block.to_bytes(), &input, 2 * n, n as u32);
    let got = run(&on);
    for (k, c) in cases.iter().enumerate() {
        let want = [(c[0] * on.uv[0] + c[2]).clamp(0.0, 1.0), (c[1] * on.uv[1] + c[3]).clamp(0.0, 1.0)];
        assert!(common::close(got[2 * k], want[0], 1e-6) && common::close(got[2 * k + 1], want[1], 1e-6), "case {c:?}: {:?} against {want:?}", &got[2 * k..2 * k + 2]);
    }
    let got = run(&Block::default());
    for k in 0..n {
        assert_eq!(&got[2 * k..2 * k + 2], &[0.25, 0.75], "no window: the stage's own coordinates");
    }
}
