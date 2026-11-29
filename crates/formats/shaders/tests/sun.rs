//! The live sun's lightmap fetch (docs/graphics/dynamic-lighting.md, "The
//! frame"): `PixelOptions::sun_stage` puts `I + D * S` where the lightmap
//! stage's plain fetch was, and leaves every other program as it was.

mod common;

use shaders::psh::bits::*;
use shaders::psh::{self, PixelOptions, PixelShaderDef, SUN_BINDINGS, TextureDim};

/// Stage 0 a projective 2D fetch straight to the output.
fn def() -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_NONE, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T0),
        final_inputs_efg: final_efg(0, 0, REG_T0 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn options(sun_stage: Option<u8>) -> PixelOptions {
    PixelOptions {
        texture_dims: [Some(TextureDim::D2), None, None, None],
        sun_stage,
        ..Default::default()
    }
}

#[test]
fn a_sun_stage_adds_the_direct_page_and_the_cascade_lookup() {
    let ps = psh::translate(&def(), &options(Some(0)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    // Naga validates the whole module: bindings, the uniform block's
    // layout and the lookup's types.
    common::check(&ps.module());
    let text = &ps.body;
    for binding in SUN_BINDINGS {
        assert!(text.contains(&format!("@group(1) @binding({binding})")), "binding {binding}");
    }
    assert!(text.contains("xps_frag = v.position;"));
    assert!(text.contains("indirect.rgb + direct.rgb * lit"));
    assert_eq!(ps.textures, [Some(TextureDim::D2), None, None, None]);
}

#[test]
fn no_sun_stage_is_retails_program_byte_for_byte() {
    let retail = psh::translate(&def(), &options(None));
    assert!(!retail.body.contains("xps_sun"));
    assert!(!retail.body.contains("xps_frag"));
    assert!(!retail.body.contains("SUN_FRAG"));
    // Left out of persisted keys, so existing caches still match.
    let json = serde_json::to_string(&options(None)).unwrap();
    assert!(!json.contains("sun_stage"), "{json}");
    assert!(serde_json::to_string(&options(Some(0))).unwrap().contains("sun_stage"));
}

#[test]
fn a_sun_stage_that_samples_nothing_fetches_nothing_through_the_helper() {
    // Stage 1 has no texture, so no fetch is rewritten.
    let ps = psh::translate(&def(), &options(Some(1)));
    assert!(!ps.body.contains("indirect.rgb + direct.rgb * lit"));
    let out_of_range = psh::translate(&def(), &options(Some(9)));
    assert!(out_of_range.warnings.iter().any(|w| w.contains("not a texture stage")));
}

#[test]
fn the_explicit_lod_form_takes_no_derivatives() {
    let mut o = options(Some(0));
    o.explicit_lod = true;
    let ps = psh::translate(&def(), &o);
    common::check(&ps.module());
    assert!(ps.body.contains("textureSampleLevel(xps_sun_d"));
    assert!(!ps.body.contains("dpdx(wpos)"));
}
