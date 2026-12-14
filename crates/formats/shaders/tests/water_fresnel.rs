//! The water's mirror weighed by the angle it is seen at
//! (`PixelOptions::water_fresnel`, docs/engine/native-render/post/graphics-options.md,
//! "The ocean's Fresnel"): the module of an ocean-style pass with and
//! without the bit, and a GPU run of the weight and the blend against
//! the CPU's.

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

/// Retail and Planar compile the pass without the bit: the module it
/// always was, with no trace of the weight. A bit on a stage with no
/// texture is no bit, and zero is left out of persisted keys.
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

/// Full's program keeps the mirror's bumped fetch as it was, records it
/// and the bump's texel, and blends the mirror over the combiners' colour
/// last.
#[test]
fn with_the_bit_the_mirror_is_blended_over_the_combiners_colour() {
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
    assert!(m.contains("    xps_mirror_refl = t1;\n    xps_mirror_bump = t0.rg;\n"), "{m}");
    assert!(m.contains("return XpsResult(xps_mirror_blend(color, xps_frag.xy), kill);"), "{m}");
    assert!(m.contains("xps_frag = v.position;"), "{m}");
    // A plain projective mirror (no bump) keeps the flat normal.
    let flat_def = PixelShaderDef { texture_modes: texture_modes([TEX_PROJECT2D, TEX_NONE, TEX_NONE, TEX_NONE]), ..ocean_def() };
    let flat = psh::translate(&flat_def, &PixelOptions { texture_dims: [Some(TextureDim::D2), None, None, None], water_fresnel: 1, ..Default::default() }).module();
    common::check(&flat);
    assert!(flat.contains("xps_mirror_uv(xps_frag.xy, vec2f(0.0)"));
    assert!(flat.contains("    xps_mirror_refl = t0;\n") && !flat.contains("xps_mirror_bump = "), "{flat}");
}

/// The shader's weight and blend, run on the GPU, are the CPU's
/// (`Block::weight`): F0 straight on, nearly 1 at grazing, lower where the
/// bump tilts the normal toward the ray; the blend takes the retail colour
/// to the mirror by the weight and keeps the retail alpha; a block that is
/// off returns the retail colour bit for bit.
#[test]
fn the_shaders_weight_and_blend_are_the_cpus() {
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
    let b = vec2f(input[4u * i + 2u], input[4u * i + 3u]);
    xps_mirror_bump = b;
    xps_mirror_refl = vec4f(1.0, 0.5, 0.25, 0.75);
    let c = xps_mirror_blend(vec4f(0.2, 0.3, 0.4, 0.5), p);
    output[5u * i] = xps_mirror_weight(p, b);
    output[5u * i + 1u] = c.r;
    output[5u * i + 2u] = c.g;
    output[5u * i + 3u] = c.b;
    output[5u * i + 4u] = c.a;
}
"#
    );
    common::check(&source);
    // The eye ray through pixel (x, y) is (x, 1, -y): forward +y, the
    // water's normal z; x along the water, y down it.
    let on = Block::water(Some([[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]]));
    let cases: [[f32; 4]; 6] = [
        [0.0, 1000.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.5, 0.2, 0.0, 0.0],
        [0.0, 0.05, 0.0, 0.0],
        [0.0, 0.05, 0.0, 1.0],
        [3.0, 0.01, -0.4, 0.2],
    ];
    let input: Vec<f32> = cases.iter().flatten().copied().collect();
    let n = cases.len();
    let run = |block: &Block| gpu.run(&source, "main", water_fresnel::BINDING, &block.to_bytes(), &input, 5 * n, n as u32);
    let got = run(&on);
    let mut weights = Vec::new();
    for (k, c) in cases.iter().enumerate() {
        let want = on.weight([c[0], c[1]], [c[2], c[3]]);
        let row = &got[5 * k..5 * k + 5];
        assert!(common::close(row[0], want, 1e-4), "case {c:?}: {} against {want}", row[0]);
        let mix = |a: f32, b: f32| a + (b - a) * want;
        for (j, (a, b)) in [(0.2, 1.0), (0.3, 0.5), (0.4, 0.25)].into_iter().enumerate() {
            assert!(common::close(row[1 + j], mix(a, b), 1e-4), "case {c:?} channel {j}: {row:?}");
        }
        assert_eq!(row[4], 0.5, "the retail alpha");
        weights.push(row[0]);
    }
    assert!(common::close(weights[0], water_fresnel::WATER_F0, 1e-4), "straight down: F0, {}", weights[0]);
    assert!(weights[3] > 0.7, "grazing nearly mirrors: {}", weights[3]);
    assert!(weights[4] < weights[3], "the bump tilts the normal toward the ray");

    let got = run(&Block::water(None));
    for k in 0..n {
        assert_eq!(&got[5 * k + 1..5 * k + 5], &[0.2, 0.3, 0.4, 0.5], "off: the retail colour");
    }
}
