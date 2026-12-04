//! A peek of a two-layer target (`PixelOptions::layered`, docs/rewrites/native-render/stereo-single-pass.md,
//! "Texture peeks"): the stage is a `texture_2d_array<f32>` sampled at the
//! layer of the eye the fragment is drawn for (`xps_eye`, which
//! `fs_stereo` sets from `@builtin(view_index)`), and every program without
//! the option is what it was.

mod common;

use shaders::psh::bits::*;
use shaders::psh::{self, PixelOptions, PixelShaderDef, TextureDim};

/// Stage 0 a projective 2D fetch straight to the output.
fn def(mode: u32) -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([mode, TEX_NONE, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T0),
        final_inputs_efg: final_efg(0, 0, REG_T0 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn options(layered: u8) -> PixelOptions {
    PixelOptions { texture_dims: [Some(TextureDim::D2), None, None, None], layered, ..Default::default() }
}

/// The module with `fs_main` made a plain function under a `fs_main` and an
/// `fs_stereo` entry, as `native_render::program::stereo_fragment` makes
/// them for a linked program.
fn with_stereo_entry(module: &str) -> String {
    const HEAD: &str = "@fragment\nfn fs_main(v: XboxVaryings, @builtin(front_facing) front: bool) -> @location(0) vec4f {";
    assert!(module.contains(HEAD), "{module}");
    let mono = module.replacen(HEAD, "fn xps_fragment(v: XboxVaryings, front: bool) -> vec4f {", 1);
    let entry = |name: &str, view: &str, set: &str| {
        format!(
            "\n@fragment\nfn {name}(v: XboxVaryings, @builtin(front_facing) front: bool{view}) -> @location(0) vec4f {{\n{set}    return xps_fragment(v, front);\n}}\n"
        )
    };
    format!("{mono}{}{}", entry("fs_main", "", ""), entry("fs_stereo", ", @builtin(view_index) view: u32", "    xps_eye = view;\n"))
}

#[test]
fn a_layered_stage_is_an_array_sampled_at_the_eyes_layer() {
    for mode in [TEX_PROJECT2D, TEX_PROJECT3D] {
        let ps = psh::translate(&def(mode), &options(1));
        assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
        assert!(ps.body.contains("var xps_tex0: texture_2d_array<f32>;"), "{}", ps.body);
        assert!(ps.body.contains("var<private> xps_eye: u32 = 0u;"));
        assert!(ps.body.contains("xps_samp0, "), "{}", ps.body);
        assert!(ps.body.contains(", xps_eye, "), "the fetch takes the layer: {}", ps.body);
        // The texture the program is bound with is still a plain 2D stage.
        assert_eq!(ps.textures, [Some(TextureDim::D2), None, None, None]);
    }
}

/// The stereo module validates under naga's `MULTIVIEW` and lowers to MSL,
/// with the pipeline constants resolved as wgpu does at pipeline creation;
/// both the sampled and the explicit-LOD fetch.
#[test]
fn a_layered_peek_validates_in_a_stereo_module_and_lowers_to_msl() {
    for explicit_lod in [false, true] {
        let ps = psh::translate(&def(TEX_PROJECT2D), &PixelOptions { explicit_lod, ..options(1) });
        assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
        let stereo = with_stereo_entry(&ps.module());
        let parsed = naga::front::wgsl::parse_str(&stereo)
            .unwrap_or_else(|e| panic!("{}\n{stereo}", e.emit_to_string(&stereo)));
        let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::MULTIVIEW)
            .validate(&parsed)
            .unwrap_or_else(|e| panic!("{}\n{stereo}", e.emit_to_string(&stereo)));
        let names: Vec<_> = parsed.entry_points.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"fs_main") && names.contains(&"fs_stereo"), "{names:?}");
        let options = naga::back::msl::Options { lang_version: (2, 3), ..Default::default() };
        let (resolved, resolved_info) =
            naga::back::pipeline_constants::process_overrides(&parsed, &info, None, &Default::default())
                .unwrap_or_else(|e| panic!("overrides: {e:?}"));
        naga::back::msl::write_string(&resolved, &resolved_info, &options, &naga::back::msl::PipelineOptions::default())
            .unwrap_or_else(|e| panic!("MSL: {e:?}\n{stereo}"));
    }
}

#[test]
fn a_stage_that_is_not_a_plain_2d_fetch_cannot_be_layered() {
    let cube = psh::translate(
        &def(TEX_CUBEMAP),
        &PixelOptions { texture_dims: [Some(TextureDim::Cube), None, None, None], layered: 1, ..Default::default() },
    );
    assert!(cube.warnings.iter().any(|w| w.contains("cannot be layered")), "{:?}", cube.warnings);
    // Stage 1 has no texture: a bit for it layers nothing.
    let none = psh::translate(&def(TEX_PROJECT2D), &options(2));
    assert!(none.warnings.is_empty() && !none.body.contains("texture_2d_array"));
}

#[test]
fn no_layered_stage_is_the_plain_program_byte_for_byte() {
    let plain = psh::translate(&def(TEX_PROJECT2D), &options(0));
    assert!(plain.body.contains("var xps_tex0: texture_2d<f32>;"));
    assert!(!plain.body.contains("xps_eye") && !plain.body.contains("texture_2d_array"));
    let json = serde_json::to_string(&options(0)).unwrap();
    assert!(!json.contains("layered"), "{json}");
    assert!(serde_json::to_string(&options(1)).unwrap().contains("layered"));
}
