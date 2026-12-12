//! The live sun's lightmap fetch (docs/engine/native-render/lighting/dynamic-lighting.md, "The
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
    assert!(text.contains("xps_sun_boost("), "the Glamour boost scales the direct page");
    // The live sun's strength is its own word, not part of the warmth term.
    assert!(text.contains("let k = 1.0 + xps_sun.split.w;"), "the strength scalar multiplies the page");
    assert!(text.contains("direct.rgb * (1.0 + g) * k * vec3f(1.0, 1.0 - 0.10 * g, 1.0 - 0.30 * g)"), "the warmth follows g alone");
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

fn receiving() -> PixelOptions {
    PixelOptions { texture_dims: [Some(TextureDim::D2), None, None, None], sun_receive: true, ..Default::default() }
}

/// Slice 5: an object's lit pass scales its vertex-lit diffuse by the
/// cascades' lit fraction over the object's direct share, with the sun's
/// resources in group 3 and the share in `xps.eye.w`.
#[test]
fn a_receiving_pass_scales_the_diffuse_by_the_shadow_in_group_three() {
    let ps = psh::translate(&def(), &receiving());
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    // Naga validates the module, derivatives and uniformity included.
    common::check(&ps.module());
    let text = &ps.body;
    for (n, binding) in psh::SUN_RECEIVE_BINDINGS.into_iter().enumerate() {
        assert!(text.contains(&format!("@group({}) @binding({binding})", psh::SUN_RECEIVE_GROUP)), "binding {n}");
    }
    assert!(!text.contains("@group(1) @binding(9)"), "the world's bindings are not declared");
    assert!(text.contains("v0 = vec4f(v0.rgb * xps_sun_receive(xps_frag, xps.eye.w), v0.a);"));
    assert!(text.contains("xps_frag = v.position;"));
    // The lightmap's fetch is the plain one: only the world's stage swaps it.
    assert!(!text.contains("indirect.rgb + direct.rgb * lit"));
    assert!(psh::sun_receive_wgsl().contains("fn xps_sun_receive("));
}

/// An object's receive is the world's `I + D * S`: the direct share is
/// scaled by the lit fraction and the sun's strength together, so a
/// strength of 0 leaves only the indirect share however much is lit.
#[test]
fn the_receive_scales_the_direct_share_by_the_lit_fraction_and_strength() {
    let text = psh::sun_receive_wgsl();
    assert!(text.contains("return (1.0 - s) + s * lit * strength;"), "{text}");
    assert!(!text.contains("1.0 - s * (1.0 - lit)"), "the strength must not ride beside the shadow factor");
}

#[test]
fn a_pass_that_does_not_receive_is_retails_program_byte_for_byte() {
    let plain = PixelOptions { texture_dims: [Some(TextureDim::D2), None, None, None], ..Default::default() };
    let retail = psh::translate(&def(), &plain);
    assert!(!retail.body.contains("xps_sun"));
    assert!(!retail.body.contains("xps_frag"));
    let json = serde_json::to_string(&plain).unwrap();
    assert!(!json.contains("sun_receive"), "{json}");
    assert!(serde_json::to_string(&receiving()).unwrap().contains("sun_receive"));
    // A world sun stage and the receive option together declare the lookup once.
    let both = psh::translate(&def(), &PixelOptions { sun_stage: Some(0), ..receiving() });
    common::check(&both.module());
    assert!(!both.body.contains("xps_sun_receive"));
}

#[test]
fn the_local_light_lookup_validates_in_the_group_it_is_given() {
    // A fragment that calls the lookup, so naga checks its types and the
    // storage buffers, depth array and comparison sampler together.
    let source = format!(
        "{}\n@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {{\n    let l = xps_local_lit(0u, p.xyz, vec3f(0.0, 0.0, 1.0));\n    return vec4f(l);\n}}\n",
        psh::local_shadow_wgsl(2)
    );
    common::check(&source);
    for binding in psh::LOCAL_SHADOW_BINDINGS {
        assert!(source.contains(&format!("@group(2) @binding({binding})")), "binding {binding}");
    }
    assert!(!source.contains("LOCAL_GROUP"));
    assert!(!source.contains("LOCAL_B"));
}

fn local_receiving() -> PixelOptions {
    let mut shadow = [None; 4];
    shadow[0] = Some(psh::shadow::Shadow {
        format: psh::shadow::DepthFormat::D24,
        func: psh::AlphaFunc::Greater,
        linear: true,
        address: [psh::shadow::ShadowAddress::Clamp; 2],
    });
    PixelOptions { texture_dims: [Some(TextureDim::D2), None, None, None], shadow, local_shadow: true, ..Default::default() }
}

/// Slice 6: a light's receiver in Dynamic takes the local lookup's lit
/// fraction where the depth-map compare was, with the sun's block and the
/// lookup's resources in group 1.
#[test]
fn a_local_receiver_takes_the_local_lookup_in_place_of_the_map_compare() {
    let ps = psh::translate(&def(), &local_receiving());
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    let text = &ps.body;
    for binding in psh::LOCAL_RECEIVE_BINDINGS {
        assert!(text.contains(&format!("@group(1) @binding({binding})")), "binding {binding}");
    }
    assert!(text.contains("@group(1) @binding(9) var<uniform> xps_sun"), "the view's rows rebuild the world position");
    assert!(text.contains("t0 = vec4f(xps_local_receive(xps_frag, xps.eye.w));"));
    assert!(!text.contains("xps_shadow_d24(textureLoad"), "no map compare");
    assert!(text.contains("xps_frag = v.position;"));
    // Off, a receiver is the retail compare, byte for byte, and the key is unchanged.
    let off = PixelOptions { local_shadow: false, ..local_receiving() };
    let retail = psh::translate(&def(), &off);
    assert!(retail.body.contains("xps_shadow_d24"));
    assert!(!retail.body.contains("xps_local"));
    assert!(!serde_json::to_string(&off).unwrap().contains("local_shadow"));
    assert!(serde_json::to_string(&local_receiving()).unwrap().contains("local_shadow"));
}

/// With the lightmap filter bicubic, the split pages are both smoothed: the
/// indirect page and the direct page read through `xps_bicubic` under the
/// row's branch, and the plain fetch otherwise.
#[test]
fn a_bicubic_sun_stage_smooths_both_pages() {
    let smooth = PixelOptions { bicubic: 1, ..options(Some(0)) };
    let ps = psh::translate(&def(), &smooth);
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    assert!(ps.body.contains("indirect = xps_bicubic(xps_tex0, xps_samp0, suv);"));
    assert!(ps.body.contains("direct_page = xps_bicubic(xps_sun_d, xps_samp0, suv);"));
    assert!(ps.body.contains("xps_sun_boost(direct_page)"));
    assert!(ps.body.contains("indirect.rgb + direct.rgb * lit"));
    let plain = psh::translate(&def(), &options(Some(0)));
    assert!(!plain.body.contains("xps_bicubic(xps_sun_d"), "no bicubic row: the plain fetch");
}

/// The soft shadow's filter (docs/engine/native-render/lighting/dynamic-lighting.md,
/// "Soft shadows"): a blocker touching the receiver gives the floor (a
/// crisp contact edge), a far one the sun disc's penumbra, growing with the
/// gap up to the widest; in world units, so a cascade of coarser texels
/// filters the same caster as wide.
#[test]
fn the_filter_widens_with_the_gap_to_the_blockers() {
    use psh::{SUN_DISC_TAN, SUN_MAX_RADIUS, sun_filter_radius};
    let close = 1e-4;
    // Contact: the floor, a texel.
    assert_eq!(sun_filter_radius(0.0, 0.01, 1.0), 0.01);
    assert!((sun_filter_radius(-3.0, 0.01, 1.5) - 0.015).abs() < 1e-7);
    // 40 units off: the half-degree disc's penumbra.
    assert!((sun_filter_radius(40.0, 0.01, 1.0) - 40.0 * SUN_DISC_TAN).abs() < close);
    assert!((SUN_DISC_TAN - 0.25f32.to_radians().tan()).abs() < 1e-6, "a 0.5 degree disc");
    // Twice the gap, twice the radius, until the widest.
    let (a, b) = (sun_filter_radius(30.0, 0.01, 1.0), sun_filter_radius(60.0, 0.01, 1.0));
    assert!((b - 2.0 * a).abs() < close);
    assert_eq!(sun_filter_radius(10_000.0, 0.01, 1.0), SUN_MAX_RADIUS);
    // The same gap is as wide in a cascade three times coarser.
    assert_eq!(sun_filter_radius(60.0, 0.01, 1.0), sun_filter_radius(60.0, 0.03, 1.0));
    // A floor wider than the widest wins.
    assert_eq!(sun_filter_radius(10_000.0, 1.0, 1.0), 1.0);
}

/// The lookup's constants are the crate's: the program and
/// `sun_filter_radius` agree.
#[test]
fn the_programs_constants_are_the_crates() {
    for (name, value) in [
        ("XPS_SUN_DISC_TAN", psh::SUN_DISC_TAN),
        ("XPS_SUN_MAX_RADIUS", psh::SUN_MAX_RADIUS),
        ("XPS_SUN_BLEND", psh::SUN_BLEND),
        ("XPS_SUN_TERMINATOR", psh::SUN_TERMINATOR),
    ] {
        let line = format!("const {name}: f32 = {value:?};");
        assert!(psh::SUN_WGSL.contains(&line), "{line}");
    }
    let ps = psh::translate(&def(), &options(Some(0)));
    common::check(&ps.module());
    assert!(ps.body.contains("textureLoad(xps_sun_map"), "the blocker search reads the depths");
}

/// Parse the `vec2f(x, y)` entries of the WGSL table `name`.
fn disc_table(name: &str) -> Vec<(f32, f32)> {
    let at = psh::SUN_WGSL.find(&format!("var<private> {name} = array<vec2f, ")).expect(name);
    let body = &psh::SUN_WGSL[at..];
    let body = &body[..body.find(");").unwrap()];
    body.split("vec2f(")
        .skip(1)
        .map(|e| {
            let e = e.split(')').next().unwrap();
            let (x, y) = e.split_once(',').unwrap();
            (x.trim().parse().unwrap(), y.trim().parse().unwrap())
        })
        .collect()
}

/// The disc tables the lookup rotates are the Vogel disc of
/// `xps_sun_disc` at turn 0, so the turned taps equal the per-tap
/// sin/cos form (to rounding), the rotation taking one cosine and sine
/// per lookup.
#[test]
fn the_disc_tables_are_the_vogel_disc_and_rotate_by_one_sincos() {
    for (name, n) in [("XPS_SUN_SEARCH_DISC", 8usize), ("XPS_SUN_FILTER_DISC", 12)] {
        let t = disc_table(name);
        assert_eq!(t.len(), n, "{name}");
        for (i, (x, y)) in t.iter().enumerate() {
            let r = ((i as f32 + 0.5) / n as f32).sqrt();
            let a = i as f32 * 2.3999632;
            assert!((x - r * a.cos()).abs() < 2e-6 && (y - r * a.sin()).abs() < 2e-6, "{name}[{i}]");
            let turn = 1.7f32;
            let (c, s) = (turn.cos(), turn.sin());
            let (rx, ry) = (x * c - y * s, x * s + y * c);
            assert!((rx - r * (a + turn).cos()).abs() < 1e-5 && (ry - r * (a + turn).sin()).abs() < 1e-5);
        }
    }
    let w = psh::SUN_WGSL;
    assert!(w.contains("xps_sun_rot(XPS_SUN_SEARCH_DISC[i], rot_search)"));
    assert!(w.contains("xps_sun_rot(XPS_SUN_FILTER_DISC[i], rot_filter)"));
    assert!(!w.contains("xps_sun_disc(i, XPS_SUN_SEARCH_TAPS"), "no per-tap trig in the search");
    assert!(!w.contains("xps_sun_disc(i, XPS_SUN_FILTER_TAPS"), "no per-tap trig in the filter");
}

/// Early-outs: no blocker in the search is fully lit and a search that
/// finds every texel a blocker is fully shadowed, both before the 12-tap
/// filter; the receiver plane's normalizes are skipped for a zero normal
/// (its gradient is 0 there anyway); the local lookup returns before the
/// cube face for a point past the light's radius.
#[test]
fn the_lookup_leaves_early_when_the_search_decides_it() {
    let w = psh::SUN_WGSL;
    let search = w.find("for (var i = -1; i < XPS_SUN_SEARCH_TAPS").unwrap();
    let filter = w.find("for (var i = 0; i < XPS_SUN_FILTER_TAPS").unwrap();
    let lit = w[search..].find("if found == 0 {\n        return 1.0;").unwrap() + search;
    let dark = w[search..].find("found == XPS_SUN_SEARCH_TAPS + 1 && r <= search").unwrap() + search;
    assert!(search < lit && lit < filter && dark < filter);
    let plane = w.find("let has_normal = dot(n, n) > 0.0;").unwrap();
    let norm = w.find("normalize(xps_sun.cascade[4 * k + 2].xyz)").unwrap();
    assert!(plane < norm, "the plane's normalizes sit under the has-normal test");
    let l = psh::LOCAL_SHADOW_WGSL;
    assert!(l.find("dist >= light.pos_radius.w").unwrap() < l.find("xps_local_cube_face(to_point)").unwrap());
}
