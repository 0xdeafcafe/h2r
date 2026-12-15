//! The layer-3 arm (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "What layer 3 draws"): `PixelOptions::lightmap_arm` puts the bundle's
//! light where the lightmap stage's plain fetch was. On an invented wall
//! with a bump map, half of it under an occluder: the draw is the layers'
//! sum, Dynamic with the cascades' `S` equal to the baked `V` draws what
//! Retail draws away from the shadow's edge (Dynamic's lookup is
//! tent-filtered, so the edge ramps), the arm's block at 0 draws the retail page, and a program
//! without the option is retail's, byte for byte. On a retail-shaped bump
//! pass (the bump dotted with the lighting vector in `v1`, scaling the
//! lightmap), `psh::bump_dot` finds the dot, the arm draws `light(n)` at
//! the bump normal as `level_packs::lightmap_bundle::irradiance` predicts, and
//! the block at 0 draws retail's dot times the page. With a `shade` layer
//! (lighting-tiers.md, "The arm") the sun's shade is the smoothstep of the
//! layer's distance and width over the page's crop, as
//! `Bundle::drawn_shade` computes it; a page with none draws `sun.w`.

mod common;

use level_packs::lightmap_bundle::packed::{RemapTexels, remap_texels};
use level_packs::lightmap_bundle::{
    Bundle, ChartRemap, HALO2_VECTOR_SCALE, Level, Manifest, Page, Sample, Shade, Sun, rgb9e5_pack, rgb9e5_unpack, snorm8_pack,
    snorm8_unpack,
};
use shaders::psh::bits::*;
use shaders::psh::{
    self, ArmDot, LIGHTMAP_ARM_BINDINGS, LIGHTMAP_REMAP_BINDING, SKY_VISIBILITY_BINDINGS, LightmapArm, LightmapArmBlock, PixelOptions, PixelShaderDef,
    PixelUniforms, Reg, SUN_BINDINGS, TextureDim,
};

/// Stage 0 the bump map, stage 1 the lightmap, the lightmap's texel out.
fn def() -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_PROJECT2D, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T1),
        final_inputs_efg: final_efg(0, 0, REG_T1 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn options(arm: Option<LightmapArm>) -> PixelOptions {
    PixelOptions {
        texture_dims: [Some(TextureDim::D2), Some(TextureDim::D2), None, None],
        lightmap_arm: arm,
        ..Default::default()
    }
}

const ARM: LightmapArm = LightmapArm { stage: 1, bump: Some(0), dot: None };

#[test]
fn the_arm_declares_the_layers_and_validates_with_and_without_a_bump() {
    for arm in [ARM, LightmapArm { stage: 1, bump: None, dot: None }] {
        for explicit_lod in [false, true] {
            let o = PixelOptions { explicit_lod, ..options(Some(arm)) };
            let ps = psh::translate(&def(), &o);
            assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
            common::check(&ps.module());
            for binding in LIGHTMAP_ARM_BINDINGS.into_iter().chain(SKY_VISIBILITY_BINDINGS).chain([LIGHTMAP_REMAP_BINDING]).chain(SUN_BINDINGS[1..].iter().copied()) {
                assert!(ps.body.contains(&format!("@group(1) @binding({binding})")), "binding {binding}");
            }
            assert!(!ps.body.contains("var xps_sun_d:") && !ps.body.contains("(xps_sun_d,"), "the arm reads no direct page");
            assert!(!ps.body.contains("xps_cloud_"), "the world has no cloud shadow bindings");
            assert!(ps.body.contains("xps_lightmap_irradiance(XPS_LM_HALO2"));
            assert!(ps.body.contains("xps_sun_lit_soft(xps_frag"), "the native compile's check finds the lookup");
            assert_eq!(ps.body.contains("xps_lm_normal(t0.xyz * 2.0 - 1.0)"), arm.bump.is_some());
            assert_eq!(ps.body.contains("dpdx(wpos)"), !explicit_lod);
        }
    }
}

#[test]
fn the_arm_takes_the_sun_stages_place_and_names_a_bad_bump() {
    let both = psh::translate(&def(), &PixelOptions { sun_stage: Some(1), ..options(Some(ARM)) });
    assert!(!both.body.contains("indirect.rgb + direct.rgb * lit"));
    assert!(both.body.contains("xps_lightmap_irradiance("));
    common::check(&both.module());
    // A bump stage after the lightmap's has no texel yet.
    let late = psh::translate(&def(), &options(Some(LightmapArm { stage: 0, bump: Some(1), dot: None })));
    assert!(late.warnings.iter().any(|w| w.contains("bump stage 1")), "{:?}", late.warnings);
    let out_of_range = psh::translate(&def(), &options(Some(LightmapArm { stage: 7, bump: None, dot: None })));
    assert!(out_of_range.warnings.iter().any(|w| w.contains("not a texture stage")));
}

#[test]
fn no_arm_is_retails_program_byte_for_byte() {
    let retail = psh::translate(&def(), &PixelOptions { texture_dims: options(None).texture_dims, ..Default::default() });
    assert_eq!(retail.body, psh::translate(&def(), &options(None)).body);
    assert!(!retail.body.contains("xps_lm"));
    assert!(!retail.body.contains("xps_sun"));
    assert!(!retail.body.contains("xps_frag"));
    let json = serde_json::to_string(&options(None)).unwrap();
    assert!(!json.contains("lightmap_arm"), "{json}");
    assert!(serde_json::to_string(&options(Some(ARM))).unwrap().contains("lightmap_arm"));
}

#[test]
fn the_blocks_bytes_are_the_wgsl_layout() {
    let b = LightmapArmBlock::bundle([0.5, 0.25, 0.125], 4.0, true).to_bytes();
    assert_eq!(b.len(), LightmapArmBlock::SIZE);
    let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!([f(0), f(1), f(2), f(3), f(4), f(5)], [0.5, 0.25, 0.125, 1.0, 4.0, 1.0]);
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, false).p[1], 0.0);
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, false).p[2], 0.0, "linear unless asked");
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, false).with_gamma(true).p[2], 1.0);
    assert_eq!(LightmapArmBlock::retail().to_bytes(), vec![0; LightmapArmBlock::SIZE]);
    // No shade layer: the arm draws sun.w (h.w 0), whole page, edge 1.
    let none = LightmapArmBlock::bundle([0.5; 3], 4.0, false);
    assert_eq!((none.c, none.h), ([1.0, 1.0, 0.0, 0.0], [1.0, 1.0, 1.0, 0.0]));
    // A page of 8 by 4 texels whose layer covers the crop [2, 1, 4, 2] at
    // density 2: scale and offset take page coordinates into the crop.
    let shaded = none.with_shade([8, 4], [2, 1, 4, 2], [8, 4]).with_edge(0.5);
    assert_eq!(shaded.c, [2.0, 2.0, -0.5, -0.5]);
    assert_eq!(shaded.h, [8.0, 4.0, 0.5, 1.0]);
    let b = shaded.to_bytes();
    assert_eq!(b.len(), LightmapArmBlock::SIZE);
    let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!([f(12), f(13), f(14), f(15), f(16), f(17), f(18), f(19)], [2.0, 2.0, -0.5, -0.5, 8.0, 4.0, 0.5, 1.0]);
    assert_eq!(psh::SHADE_SPREAD, level_packs::lightmap_bundle::SHADE_SPREAD);
    // Retail's look is linear and bilinear; Dynamic's set `s`,
    // the block's last row.
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, false).s, [0.0; 4]);
    let b = LightmapArmBlock::bundle([0.5; 3], 4.0, false).with_look(true, false).to_bytes();
    let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!([f(24), f(25), f(26), f(27)], [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_look(true, true).s, [1.0, 1.0, 0.0, 0.0]);
    // The bake's sun, which Dynamic turns the live sun through.
    let b = LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_baked_sun(Some([0.0, 0.6, 0.8])).to_bytes();
    let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!([f(8), f(9), f(10), f(11)], [0.0, 0.6, 0.8, 1.0]);
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_baked_sun(None).d, [0.0; 4]);
    // The live sky term in the ambient's place: `a.x`, the block's last row.
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, true).a, [0.0; 4], "the ambient layer unless asked");
    let b = LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_sky_ambient(true).to_bytes();
    let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!([f(20), f(21), f(22), f(23)], [1.0, 0.0, 0.0, 0.0]);
    // The no-bake path's sky gain (`a.z`) and the fade's share and sun
    // (`a.y`, `a.w`).
    let b = LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_sky_ambient(true).with_sky_gain(1.25).to_bytes();
    let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!([f(20), f(21), f(22), f(23)], [1.0, 0.0, 1.25, 0.0]);
    let fade = LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_nobake_fade(0.25, 1.5, 0.8);
    assert_eq!(fade.a, [0.0, 0.25, 1.5, 0.8]);
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_nobake_fade(0.0, 1.5, 0.8).a, [0.0; 4], "a finished fade is the bundle's own block");
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_nobake_fade(f32::NAN, 1.5, 0.8).a, [0.0; 4]);
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_nobake_fade(3.0, 1.5, 0.8).a[1], 1.0);
}

/// The no-bake term in the lightmap arm
/// (dynamic-live-gi.md, "No bake"): under Dynamic with `a.y` above 0 the
/// arm's light is mixed with the sky term and the live sun at the no-bake
/// strength; Retail and Evolved never read it.
#[test]
fn dynamic_fades_from_the_nobake_look() {
    let ps = psh::translate(&def(), &options(Some(ARM)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    assert!(ps.body.contains("fn xps_lm_nobake("));
    assert!(ps.body.contains("if live && xps_lm.a.y > 0.0 {"), "only Dynamic fades");
    assert!(ps.body.contains("lm_out = mix(lm_out, xps_lm_expose(xps_lm_nobake(lm_sv * lm_sg, lm_s, lm_k, "));
}

/// Under Dynamic with the block's `a.x`, the ambient is the live sky term
/// (the open sky times the static world's sky visibility at the fragment,
/// dynamic-live-gi.md, "Before the bounce exists"), read in the ambient
/// layer's place: no baked texel lights it. Retail and Evolved (`p.y` 0)
/// keep the layer.
#[test]
fn dynamic_takes_the_sky_term_in_the_ambients_place() {
    let ps = psh::translate(&def(), &options(Some(ARM)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    assert!(ps.body.contains("fn xps_sky_ambient("));
    assert!(ps.body.contains("let lm_sv = xps_sky_ambient(wpos, lm_n, xps_sun_world(xps_frag, 0.0) - wpos);"));
    assert!(ps.body.contains("let lm_sg = select(1.0, xps_lm.a.z, xps_lm.a.z > 0.0);"), "the no-bake dial's gain, 1 where none is set");
    assert!(
        ps.body.contains("let lm_am = select(lm_a, vec4f(lm_sv * select(lm_sg, 1.0, xps_lm.a.y > 0.0), 1.0), live && xps_lm.a.x > 0.5);"),
        "the sky groups' ambient takes the gain; a fading bundle page's own sky term does not"
    );
    assert!(ps.body.contains("xps_lightmap_irradiance(XPS_LM_HALO2, lm_am, "), "the sum lights the chosen ambient");
    assert!(!ps.body.contains("xps_lightmap_irradiance(XPS_LM_HALO2, lm_a, "));
    assert!(ps.body.contains("return 0.0;\n    }\n    let q = p + n * xps_sky.info.w;"), "no field bound: the sky is shut");
}

/// The live sun's strength rides the arm's fitted sun under Dynamic alone
/// (the sun block's `info[2].w`, `native_render::sun_world::live_arm_strength`):
/// the moon lights Coagulation's far cliffs at its share of the sun, not
/// the noon sun's. Retail's `k` stays the block's.
#[test]
fn dynamic_scales_the_fitted_sun_by_the_lights_strength() {
    let ps = psh::translate(&def(), &options(Some(ARM)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    assert!(ps.body.contains("fn xps_lm_live_strength() -> f32 {\n    return 1.0 + xps_sun.info[2].w;"));
    assert!(ps.body.contains("let lm_k = xps_lm.k.rgb * select(vec3f(1.0), xps_lm_sun_tint() * xps_lm_live_strength(), live);"));
}

#[test]
fn dynamic_lights_the_live_sun_and_retail_the_layers() {
    let ps = psh::translate(&def(), &options(Some(ARM)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    assert!(ps.body.contains("fn xps_lm_live_sun("), "the arm carries the live facing");
    assert!(
        ps.body.contains(
            "let lm_s = select(lm_baked, xps_lm_live_sun(lm_baked, lm_sn, lm_n, xps_sun_world(xps_frag, 0.0) - wpos), live);"
        ),
        "Dynamic's sun is the live one, Retail's the layer's"
    );
    assert!(ps.body.contains("let lm_n = cross(dpdx(wpos), dpdy(wpos));"));
}

/// Coagulation's faceted field and cliffs under Dynamic: the live sun's
/// facing is lit on the page's smooth normal (bound in the shade layer's
/// place, `p.w`), its side the geometric normal's, and the shadow is the
/// cascades' soft lookup, lifted where the face turns from the sun but the
/// smooth normal does not, so no triangle takes the sun as a unit.
#[test]
fn dynamic_lights_the_sun_on_the_smooth_normal_through_a_filtered_shadow() {
    let ps = psh::translate(&def(), &options(Some(ARM)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    assert!(ps.body.contains("fn xps_lm_smooth("));
    assert!(ps.body.contains("let lm_sn = xps_lm_smooth(lm_n, textureSampleBias(xps_lm_shade, xps_samp1, luv, "), "the smooth normal at the bundle page's coordinates");
    assert!(ps.body.contains("fn xps_sun_lit_soft("));
    assert!(
        ps.body.contains("lit = xps_sun_lit_soft(xps_frag, lm_n, lm_sn, xps_sun_world(xps_frag, 0.0) - wpos)"),
        "the shadow per pixel, soft, offset on the geometric normal, the terminator on the smooth one"
    );
    assert!(ps.body.contains("lift = XPS_SUN_TERMINATOR"), "a face turned from the sun under a sunward smooth normal is lifted");
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, true).p[3], 0.0, "no normals unless the page has them");
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_live_normal(true).p[3], 1.0);
    let b = LightmapArmBlock::bundle([0.5; 3], 4.0, true).with_live_normal(true).to_bytes();
    assert_eq!(f32::from_le_bytes(b[28..32].try_into().unwrap()), 1.0, "p.w in the block's bytes");
}

const HARNESS: &str = r#"
@group(1) @binding(30) var<storage, read> hin: array<vec4f>;
@group(1) @binding(31) var<storage, read_write> hout: array<vec4f>;
@compute @workgroup_size(1)
fn harness(@builtin(global_invocation_id) id: vec3u) {
    let z = vec4f(0.0);
    let b = 2u * id.x;
    xps_frag = hin[b + 1u];
    let d1 = vec4f(0.62, 0.41, 0.93, 1.0);
    let r = xps_program(XpsInputs(z, d1, z, z, hin[b], hin[b], z, z, 0.0, true));
    hout[id.x] = r.color;
}
"#;

/// The invented wall: four texels in a row, the last two under the
/// occluder (`V` 0), each with its own bump normal and layers.
#[derive(Clone)]
struct Wall {
    bump: Vec<[u8; 4]>,
    page: Vec<[u8; 4]>,
    ambient: Vec<u32>,
    vectors: [Vec<[i8; 4]>; 3],
    sun: Vec<[i8; 4]>,
    k: [f32; 3],
    /// The first sun's `shade` layer, `shade_size` texels in a row: one
    /// black texel where the page has none.
    shade: Vec<[u8; 2]>,
    shade_size: [u32; 2],
    /// The bundle page's chart remap; `None` keeps retail's coordinates.
    remap: Option<RemapTexels>,
}

const TEXELS: usize = 4;

fn wall() -> Wall {
    let mut rng = common::Rng(0x0a11_ba5e);
    let to_sun = {
        let d = [0.35f32, 0.2, 0.9];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        d.map(|v| v / l)
    };
    let mut w = Wall {
        bump: Vec::new(),
        page: Vec::new(),
        ambient: Vec::new(),
        vectors: [Vec::new(), Vec::new(), Vec::new()],
        sun: Vec::new(),
        k: [0.35, 0.3, 0.25],
        shade: vec![[0, 0]],
        shade_size: [1, 1],
        remap: None,
    };
    for x in 0..TEXELS {
        let n = [rng.f(-0.4, 0.4), rng.f(-0.4, 0.4), 1.0];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let byte = |v: f32| ((v / l * 0.5 + 0.5) * 255.0).round() as u8;
        w.bump.push([byte(n[0]), byte(n[1]), byte(n[2]), 255]);
        w.page.push([rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8, 200]);
        w.ambient.push(rgb9e5_pack([rng.f(0.05, 0.3), rng.f(0.05, 0.3), rng.f(0.05, 0.3)]));
        for c in &mut w.vectors {
            c.push([snorm8_pack(rng.f(-0.2, 0.2)), snorm8_pack(rng.f(-0.2, 0.2)), snorm8_pack(rng.f(-0.2, 0.2)), 0]);
        }
        let v = if x < 2 { 1.0 } else { 0.0 };
        w.sun.push([snorm8_pack(to_sun[0]), snorm8_pack(to_sun[1]), snorm8_pack(to_sun[2]), snorm8_pack(v)]);
    }
    w
}

impl Wall {
    /// The bump texel's unit normal as the shader reads it.
    fn normal(&self, x: usize) -> [f32; 3] {
        let n = [0, 1, 2].map(|c| f32::from(self.bump[x][c]) / 255.0 * 2.0 - 1.0);
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|v| v / l)
    }

    /// The layers' sum at texel `x`: the ambient with its vectors on the
    /// bump normal, plus the sun's facing under its baked `V`.
    fn sum(&self, x: usize) -> [f32; 3] {
        self.sum_with(x, snorm8_unpack(self.sun[x][3]))
    }

    /// [`Self::sum`] with the sun's shade `shade` in place of the baked `V`.
    fn sum_with(&self, x: usize, shade: f32) -> [f32; 3] {
        let n = self.normal(x);
        let a = rgb9e5_unpack(self.ambient[x]);
        let mut sun = self.sun[x].map(snorm8_unpack);
        sun[3] = shade;
        let facing = (sun[0] * n[0] + sun[1] * n[1] + sun[2] * n[2]).max(0.0);
        let d = [n[0], n[1], n[2] - 1.0];
        let got = std::array::from_fn(|c| {
            let v = self.vectors[c][x].map(snorm8_unpack);
            let vd = v[0] * d[0] + v[1] * d[1] + v[2] * d[2];
            a[c] * (1.0 + HALO2_VECTOR_SCALE * vd) + self.k[c] * facing * sun[3]
        });
        // The evaluator's CPU reference agrees.
        let sample = Sample::Halo2 {
            ambient: a,
            vectors: [0, 1, 2].map(|c| {
                let v = self.vectors[c][x].map(snorm8_unpack);
                [v[0], v[1], v[2]]
            }),
            suns: vec![sun],
        };
        let reference = sample.irradiance(n, &[self.k]);
        for c in 0..3 {
            assert!(common::close(got[c], reference[c], 1e-5), "texel {x}: {got:?} {reference:?}");
        }
        got
    }
}

/// The sun's block (`XpsSun`, 27 vectors): live or not, with cascade 0
/// mapping world x in -1..1 across the depth row at depth 0.5. Rows of
/// the inverse are the identity and `pix` passes the fragment's x through,
/// so a fragment at (x, 0, 0, 1) is at world (x, 0, 1).
fn sun_block(live: bool) -> Vec<u8> {
    let mut v = [[0.0f32; 4]; 27];
    v[0] = [1.0, 0.0, 0.0, 0.0];
    v[1] = [0.0, 1.0, 0.0, 0.0];
    v[2] = [0.0, 0.0, 1.0, 0.0];
    v[3] = [0.0, 0.0, 0.0, if live { 1.0 } else { 0.0 }];
    v[4] = [1.0, 1.0, 0.0, 0.0];
    // split: the shadow fades out from clip w 100 to 200; the static map is layer 0.
    v[5] = [100.0, 200.0, 0.0, 0.0];
    v[6] = [0.0, 0.0, 1.0, 0.0];
    // info: no normal offset, no bias. cascade 0: x, y = 0, depth 0.5.
    v[10] = [1.0, 0.0, 0.0, 0.0];
    v[12] = [0.0, 0.0, 0.0, 0.5];
    v[13] = [0.0, 0.0, 0.0, 1.0];
    v.iter().flatten().flat_map(|f| f.to_le_bytes()).collect()
}

fn texture(gpu: &common::Gpu, format: wgpu::TextureFormat, layers: u32, bytes: &[u8]) -> wgpu::TextureView {
    texture_sized(gpu, format, TEXELS as u32, layers, bytes)
}

/// [`texture`] `width` texels wide.
fn texture_sized(gpu: &common::Gpu, format: wgpu::TextureFormat, width: u32, layers: u32, bytes: &[u8]) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let t = gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width, height: 1, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytes,
    );
    let dimension = if format == wgpu::TextureFormat::Depth16Unorm {
        wgpu::TextureViewDimension::D2Array
    } else {
        wgpu::TextureViewDimension::D2
    };
    t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(dimension), ..Default::default() })
}

/// Draws the wall's four texels with the arm's block `arm` and the sun's
/// block live or not; the rgba of each.
fn draw(gpu: &common::Gpu, w: &Wall, arm: LightmapArmBlock, live: bool) -> Vec<[f32; 4]> {
    draw_pass(gpu, w, &def(), ARM, arm, live)
}

/// [`draw`] of pass `def` with the arm `lightmap`; the fragments' `v1`
/// is [`D1`].
fn draw_pass(
    gpu: &common::Gpu,
    w: &Wall,
    def: &PixelShaderDef,
    lightmap: LightmapArm,
    arm: LightmapArmBlock,
    live: bool,
) -> Vec<[f32; 4]> {
    draw_pass_view(gpu, w, def, lightmap, arm, live, 0.0)
}

/// [`draw_pass`] with the frame's `lightmap.view` (`xps.alpha_ref.w`) `view`.
fn draw_pass_view(
    gpu: &common::Gpu,
    w: &Wall,
    def: &PixelShaderDef,
    lightmap: LightmapArm,
    arm: LightmapArmBlock,
    live: bool,
    lm_view: f32,
) -> Vec<[f32; 4]> {
    use wgpu::util::DeviceExt;
    let d = &gpu.device;
    let ps = psh::translate(def, &PixelOptions { explicit_lod: true, ..options(Some(lightmap)) });
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    let source = format!("{}{HARNESS}", ps.module());
    common::check(&source);
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("lightmap arm"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let flat = |v: &[[u8; 4]]| v.iter().flatten().copied().collect::<Vec<u8>>();
    let snorm = |v: &[[i8; 4]]| v.iter().flatten().map(|b| *b as u8).collect::<Vec<u8>>();
    use wgpu::TextureFormat as F;
    let bump = texture(gpu, F::Rgba8Unorm, 1, &flat(&w.bump));
    let page = texture(gpu, F::Rgba8Unorm, 1, &flat(&w.page));
    let ambient = texture(gpu, F::Rgb9e5Ufloat, 1, &w.ambient.iter().flat_map(|a| a.to_le_bytes()).collect::<Vec<u8>>());
    let red = texture(gpu, F::Rgba8Snorm, 1, &snorm(&w.vectors[0]));
    let green = texture(gpu, F::Rgba8Snorm, 1, &snorm(&w.vectors[1]));
    let blue = texture(gpu, F::Rgba8Snorm, 1, &snorm(&w.vectors[2]));
    let sun = texture(gpu, F::Rgba8Snorm, 1, &snorm(&w.sun));
    let shade = texture_sized(gpu, F::Rg8Unorm, w.shade_size[0], 1, &w.shade.iter().flatten().copied().collect::<Vec<u8>>());
    // The cascades: the occluder over the last two texels (depth 0.25
    // against the wall's 0.5), open sky over the first two, in every layer.
    let depth: Vec<u8> = (0..3)
        .flat_map(|_| (0..TEXELS).flat_map(|x| if x < 2 { u16::MAX } else { u16::MAX / 4 }.to_le_bytes()))
        .collect();
    let cascades = texture(gpu, F::Depth16Unorm, 3, &depth);
    let nearest = d.create_sampler(&wgpu::SamplerDescriptor::default());
    let compare = d.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    let buffer = |contents: &[u8], usage| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents, usage });
    let pixel = buffer(
        &PixelUniforms { alpha_ref: [0.0, 0.0, 0.0, lm_view], ..Default::default() }.to_bytes(),
        wgpu::BufferUsages::UNIFORM,
    );
    let sun_buf = buffer(&sun_block(live), wgpu::BufferUsages::UNIFORM);
    let arm_buf = buffer(&arm.to_bytes(), wgpu::BufferUsages::UNIFORM);
    // No sky field: one cell and a block with none bound.
    let sky_tops = {
        let t = d.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: F::R32Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[0; 4],
        );
        t.create_view(&wgpu::TextureViewDescriptor::default())
    };
    let sky_buf = buffer(&[0u8; 48], wgpu::BufferUsages::UNIFORM);
    // The chart remap: the wall's, else the identity.
    let remap = {
        let r = w.remap.clone().unwrap_or_else(|| remap_texels(&[], [1, 1], [1, 1]));
        let t = d.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: r.width, height: r.height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: F::R32Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &r.words.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>(),
        );
        t.create_view(&wgpu::TextureViewDescriptor::default())
    };
    // Per fragment: the coordinates of both stages at the texel's centre,
    // then the fragment's position (world x at the same texel).
    let input: Vec<f32> = (0..TEXELS)
        .flat_map(|x| {
            let u = (x as f32 + 0.5) / TEXELS as f32;
            [u, 0.5, 0.0, 1.0, 2.0 * u - 1.0, 0.0, 0.0, 1.0]
        })
        .collect();
    let input = buffer(&input.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>(), wgpu::BufferUsages::STORAGE);
    let size = (TEXELS * 16) as u64;
    let out = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("harness"),
        compilation_options: Default::default(),
        cache: None,
    });
    fn view(binding: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) }
    }
    fn samp(binding: u32, s: &wgpu::Sampler) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::Sampler(s) }
    }
    fn buf(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
    }
    let g0 = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[buf(1, &pixel)],
    });
    let [_, block, map, cmp] = SUN_BINDINGS;
    let [la, lr, lg, lb, ls, lshade, lblock] = LIGHTMAP_ARM_BINDINGS;
    let [smap, sblock] = SKY_VISIBILITY_BINDINGS;
    let g1 = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[
            view(0, &bump),
            samp(1, &nearest),
            view(2, &page),
            samp(3, &nearest),
            buf(block, &sun_buf),
            view(map, &cascades),
            samp(cmp, &compare),
            view(la, &ambient),
            view(lr, &red),
            view(lg, &green),
            view(lb, &blue),
            view(ls, &sun),
            view(lshade, &shade),
            buf(lblock, &arm_buf),
            view(smap, &sky_tops),
            buf(sblock, &sky_buf),
            view(LIGHTMAP_REMAP_BINDING, &remap),
            buf(30, &input),
            buf(31, &out),
        ],
    });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &g0, &[]);
        pass.set_bind_group(1, &g1, &[]);
        pass.dispatch_workgroups(TEXELS as u32, 1, 1);
    }
    enc.copy_buffer_to_buffer(&out, 0, &read, 0, size);
    gpu.queue.submit([enc.finish()]);
    let slice = read.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    d.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = slice.get_mapped_range().expect("mapped range");
    data.as_chunks::<16>()
        .0
        .iter()
        .map(|c| std::array::from_fn(|k| f32::from_le_bytes(c[4 * k..4 * k + 4].try_into().unwrap())))
        .collect()
}

#[test]
fn gpu_the_draw_is_the_layers_sum_and_dynamic_with_s_equal_v_is_retail_off_the_edge() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let w = wall();
    let retail = draw(&gpu, &w, LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false), false);
    let dynamic = draw(&gpu, &w, LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, true), true);
    // A sun block left live by an earlier Dynamic frame does not reach
    // the baked shade.
    let stale = draw(&gpu, &w, LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false), true);
    assert_eq!(stale, retail);
    // A bundle whose fit found a 2.2 transfer draws its light encoded.
    let gamma = draw(&gpu, &w, LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false).with_gamma(true), false);
    for x in 0..TEXELS {
        let want = w.sum(x);
        let alpha = f32::from(w.page[x][3]) / 255.0;
        for c in 0..3 {
            assert!(common::close(retail[x][c], want[c], 1e-4), "texel {x} channel {c}: gpu {} sum {}", retail[x][c], want[c]);
            let encoded = want[c].max(0.0).powf(1.0 / 2.2);
            assert!(common::close(gamma[x][c], encoded, 1e-4), "texel {x} channel {c}: gamma {} want {encoded}", gamma[x][c]);
            // Away from the shadow's edge the filtered cascades agree with
            // V; at the edge's two texels the tent ramps across it, lit
            // side darker and dark side lighter, never past either.
            if x == 0 || x == TEXELS - 1 {
                assert!(
                    common::close(dynamic[x][c], retail[x][c], 1e-5),
                    "texel {x} channel {c}: Dynamic {} Retail {}",
                    dynamic[x][c],
                    retail[x][c]
                );
            } else if x == 1 {
                assert!(dynamic[x][c] <= retail[x][c] + 1e-5, "texel 1 channel {c}: {} over the lit {}", dynamic[x][c], retail[x][c]);
            } else {
                assert!(dynamic[x][c] >= retail[x][c] - 1e-5, "texel 2 channel {c}: {} under the dark {}", dynamic[x][c], retail[x][c]);
            }
        }
        assert!(common::close(retail[x][3], alpha, 1e-4), "the page's alpha stays");
    }
    let soft = (0..3).any(|c| dynamic[1][c] < retail[1][c] - 1e-4 || dynamic[2][c] > retail[2][c] + 1e-4);
    assert!(soft, "the shadow's edge is filtered, not a texel's step: {dynamic:?} {retail:?}");
    // The occluder's texels have no sun term: lighter in the open.
    let sun_term = |x: usize| {
        let n = w.normal(x);
        let s = w.sun[x].map(snorm8_unpack);
        (s[0] * n[0] + s[1] * n[1] + s[2] * n[2]).max(0.0)
    };
    assert!(sun_term(0) > 0.1 && sun_term(3) > 0.1, "the sun faces the wall everywhere");
    // The arm's block at 0: the retail page, as the Lightmaps row's Retail draws it.
    let page = draw(&gpu, &w, LightmapArmBlock::retail(), true);
    for x in 0..TEXELS {
        for c in 0..4 {
            let want = f32::from(w.page[x][c]) / 255.0;
            assert!(common::close(page[x][c], want, 1e-4), "texel {x} channel {c}: {} {want}", page[x][c]);
        }
    }
}

/// The fade's share mixes the arm's light with the no-bake look: with no
/// sky field (the sky shut) and no no-bake sun that look is black, so a
/// share of 1 draws black, a half draws half the arm's light, and 0 draws
/// it unchanged.
#[test]
fn gpu_the_nobake_share_mixes_the_arms_light() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let w = wall();
    let block = LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, true);
    let own = draw(&gpu, &w, block, true);
    let none = draw(&gpu, &w, block.with_nobake_fade(0.0, 1.0, 0.0), true);
    let half = draw(&gpu, &w, block.with_nobake_fade(0.5, 1.0, 0.0), true);
    let all = draw(&gpu, &w, block.with_nobake_fade(1.0, 1.0, 0.0), true);
    assert_eq!(none, own);
    for x in 0..TEXELS {
        for c in 0..3 {
            assert!(common::close(half[x][c], 0.5 * own[x][c], 1e-4), "texel {x} channel {c}: {} {}", half[x][c], own[x][c]);
            assert!(common::close(all[x][c], 0.0, 1e-5), "texel {x} channel {c}: {}", all[x][c]);
        }
        assert!(common::close(all[x][3], own[x][3], 1e-5), "the page's alpha stays");
    }
}

/// `lightmap.view` (`xps.alpha_ref.w`): 0 draws today's light, each other
/// value one term, as `level_packs::lightmap_bundle::irradiance` has it.
#[test]
fn gpu_each_lightmap_view_draws_its_term() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let w = wall();
    let block = LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false);
    let at = |view: f32| draw_pass_view(&gpu, &w, &def(), ARM, block, false, view);
    let today = draw(&gpu, &w, block, false);
    assert_eq!(at(0.0), today, "view 0 is today's draw, bit for bit");
    for view in 1..=5u32 {
        let got = at(view as f32);
        for x in 0..TEXELS {
            let n = w.normal(x);
            let a = rgb9e5_unpack(w.ambient[x]);
            let sun = w.sun[x].map(snorm8_unpack);
            let vectors = [0, 1, 2].map(|c| {
                let v = w.vectors[c][x].map(snorm8_unpack);
                [v[0], v[1], v[2]]
            });
            let ambient_only = |vectors| Sample::Halo2 { ambient: a, vectors, suns: vec![] }.irradiance(n, &[]);
            let want: [f32; 3] = match view {
                1 => ambient_only(vectors),
                2 => {
                    let both = Sample::Halo2 { ambient: a, vectors, suns: vec![sun] }.irradiance(n, &[w.k]);
                    let amb = ambient_only(vectors);
                    std::array::from_fn(|c| both[c] - amb[c])
                }
                3 | 4 => [sun[3]; 3],
                _ => a,
            };
            for c in 0..3 {
                assert!(common::close(got[x][c], want[c], 1e-4), "view {view} texel {x} channel {c}: {} {}", got[x][c], want[c]);
            }
            assert!(common::close(got[x][3], f32::from(w.page[x][3]) / 255.0, 1e-4), "the page's alpha stays");
        }
    }
}

/// The wall's page as a bundle: its layers, and `shade` over `crop` when
/// given, which is [`Wall::shade`] at [`Wall::shade_size`]. The CPU
/// reference of the arm's shade ([`Bundle::drawn_shade`]).
fn bundle_of(w: &Wall, crop: Option<[u32; 4]>) -> Bundle {
    let sh = [0, 1, 2].map(|c| w.vectors[c].clone());
    let level = Level { ambient: w.ambient.clone(), sh, suns: vec![w.sun.clone()] };
    let sun = Sun { sky: 0, light: 0, direction: [0.0, 0.0, 1.0], colour: w.k };
    let manifest = Manifest::new("invented", 0, 0, 0, content_hash::Sha256([0; 32]), "draft", 1, vec![sun]);
    let shade = crop.map(|crop| Shade {
        crop,
        width: w.shade_size[0],
        height: w.shade_size[1],
        mips: vec![vec![w.shade.clone()]],
    });
    let page = Page { index: 0, width: TEXELS as u32, height: 1, mips: vec![level], shade };
    Bundle::halo2(manifest, vec![page])
}

/// The shade layer's texels: edge, penumbra, soft and hard ones.
const SHADE: [[u8; 2]; 4] = [[200, 40], [128, 100], [90, 255], [30, 0]];

/// The page texel `x`'s centre in page coordinates.
fn centre(x: usize) -> [f32; 2] {
    [(x as f32 + 0.5) / TEXELS as f32, 0.5]
}

#[test]
fn gpu_a_page_with_a_shade_layer_draws_the_smoothstep_the_reference_gives() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut w = wall();
    let base = LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false);
    // The layer over the whole page at density 1.
    w.shade = SHADE.to_vec();
    w.shade_size = [4, 1];
    let bundle = bundle_of(&w, Some([0, 0, 4, 1]));
    for edge in [1.0, 0.5] {
        let got = draw(&gpu, &w, base.with_shade([4, 1], [0, 0, 4, 1], [4, 1]).with_edge(edge), false);
        for x in 0..TEXELS {
            let shade = bundle.drawn_shade(0, 0, centre(x), edge, 0.0).expect("a shade");
            let want = w.sum_with(x, shade);
            for c in 0..3 {
                assert!(
                    common::close(got[x][c], want[c], 1e-4),
                    "edge {edge} texel {x} channel {c}: gpu {} cpu {}",
                    got[x][c],
                    want[c]
                );
            }
        }
    }
    // The shade is not the baked V (1, 1, 0, 0): the layer shades.
    let drawn = draw(&gpu, &w, base.with_shade([4, 1], [0, 0, 4, 1], [4, 1]), false);
    let baked = draw(&gpu, &w, base, false);
    assert!((0..TEXELS).any(|x| (drawn[x][0] - baked[x][0]).abs() > 1e-3), "the layer, not sun.w, shades");
    // A crop: the layer covers texels 1 and 2 of the page (two shade
    // texels at density 1); texels beyond it take the edge texels.
    w.shade = vec![SHADE[1], SHADE[2]];
    w.shade_size = [2, 1];
    let bundle = bundle_of(&w, Some([1, 0, 2, 1]));
    let got = draw(&gpu, &w, base.with_shade([4, 1], [1, 0, 2, 1], [2, 1]), false);
    for x in 0..TEXELS {
        let shade = bundle.drawn_shade(0, 0, centre(x), 1.0, 0.0).expect("a shade");
        let want = w.sum_with(x, shade);
        for c in 0..3 {
            assert!(common::close(got[x][c], want[c], 1e-4), "crop: texel {x} channel {c}: gpu {} cpu {}", got[x][c], want[c]);
        }
    }
    // A one-texel layer (a page whose V is one value) is that value.
    let soft = level_packs::lightmap_bundle::irradiance::soft_texel(0.3);
    w.shade = vec![level_packs::lightmap_bundle::irradiance::unorm_pack(soft)];
    w.shade_size = [1, 1];
    let bundle = bundle_of(&w, Some([0, 0, 4, 1]));
    let got = draw(&gpu, &w, base.with_shade([4, 1], [0, 0, 4, 1], [1, 1]), false);
    for x in 0..TEXELS {
        let shade = bundle.drawn_shade(0, 0, centre(x), 1.0, 0.0).expect("a shade");
        assert!((shade - 0.3).abs() < 0.02, "the soft texel returns its V: {shade}");
        let want = w.sum_with(x, shade);
        for c in 0..3 {
            assert!(common::close(got[x][c], want[c], 1e-4), "one texel: texel {x} channel {c}: gpu {} cpu {}", got[x][c], want[c]);
        }
    }
}

#[test]
fn gpu_a_page_without_a_shade_layer_draws_sun_w_whatever_the_bound_texel() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    // The one-texel fallback the bundle binds beside a block with no
    // layer (h.w 0): its texel would read as no light, and sun.w is drawn.
    let mut w = wall();
    w.shade = vec![[0, 0]];
    w.shade_size = [1, 1];
    let bundle = bundle_of(&w, None);
    let got = draw(&gpu, &w, LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false), false);
    for x in 0..TEXELS {
        let shade = bundle.drawn_shade(0, 0, centre(x), 1.0, 0.0).expect("sun.w");
        assert!(common::close(shade, snorm8_unpack(w.sun[x][3]), 1e-6), "the reference reads sun.w of the page texel");
        let want = w.sum_with(x, shade);
        for c in 0..3 {
            assert!(common::close(got[x][c], want[c], 1e-4), "texel {x} channel {c}: gpu {} cpu {}", got[x][c], want[c]);
        }
    }
}

#[test]
fn the_arm_reads_the_shade_in_the_page_stage_and_floors_the_edge_by_the_pixel() {
    let ps = psh::translate(&def(), &options(Some(ARM)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    assert!(ps.body.contains("let luv = xps_lm_packed(suv);"), "the bundle's layers through the chart remap");
    assert!(ps.body.contains("let cuv = luv * xps_lm.c.xy + xps_lm.c.zw;"));
    assert!(ps.body.contains("let lm_fw = fwidth(cuv * xps_lm.h.xy);"), "the floor is the screen pixel's half footprint");
    assert!(ps.body.contains("select(select(lm_baked.w, xps_lm_shade_of(lm_dp, lm_fl), xps_lm.h.w > 0.5), lit, live)"));
    common::check(&ps.module());
    let compute = psh::translate(&def(), &PixelOptions { explicit_lod: true, ..options(Some(ARM)) });
    assert!(!compute.body.contains("fwidth"), "a compute entry has no derivatives");
    assert!(compute.body.contains("let lm_fl = 0.0;"));
}

/// The fragments' `v1` in the harness: the lighting vector, stored
/// unsigned (`0.5 * L + 0.5`) as the interpolant carries it.
const D1: [f32; 3] = [0.62, 0.41, 0.93];

/// A retail-shaped bump pass: stage 0 the bump map, stage 1 the lightmap;
/// combiner 0 dots the bump with the lighting vector in `v1` into `r0`,
/// combiner 1 scales the lightmap by it, and the final combiner's `D` is
/// `r0`.
fn dot_def() -> PixelShaderDef {
    let mut d = PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_PROJECT2D, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_R0),
        final_inputs_efg: final_efg(0, 0, REG_T1 | CHAN_ALPHA, 0),
        combiner_count: 2,
        ..Default::default()
    };
    d.rgb_inputs[0] = inputs(REG_T0 | MAP_EXPAND_NORMAL, REG_V1 | MAP_EXPAND_NORMAL, 0, 0);
    d.rgb_outputs[0] = outputs(REG_R0, 0, 0, OUT_AB_DOT_PRODUCT);
    d.rgb_inputs[1] = inputs(REG_R0, REG_T1, 0, 0);
    d.rgb_outputs[1] = outputs(REG_R0, 0, 0, 0);
    d
}

const DOT_ARM: LightmapArm = LightmapArm { stage: 1, bump: Some(0), dot: Some(ArmDot { combiner: 0, cd: false, offset: false }) };

#[test]
fn the_bump_dot_is_found_where_it_only_scales_the_lightmap() {
    let found = psh::bump_dot(&dot_def(), 1, &[Reg::V1], 0).unwrap();
    assert_eq!((found.bump, found.dot), (0, ArmDot { combiner: 0, cd: false, offset: false }));
    assert_eq!(LightmapArm { bump: Some(found.bump), dot: Some(found.dot), ..ARM }, DOT_ARM);
    let refused = |d: &PixelShaderDef, vector: &[Reg], signed: u8, why: &str| {
        let e = psh::bump_dot(d, 1, vector, signed).unwrap_err();
        assert!(e.contains(why), "{e}: want {why}");
    };
    // `v0` is the view vector here, not the lighting vector.
    refused(&dot_def(), &[Reg::V0], 0, "no dot");
    // A signed bump map is read without the expand.
    refused(&dot_def(), &[Reg::V1], 1, "is read with ExpandNormal");
    // The bump map after the lightmap is no bump of it.
    assert!(psh::bump_dot(&dot_def(), 0, &[Reg::V1], 0).is_err());
    // The dot summed in its own stage.
    let mut d = dot_def();
    d.rgb_outputs[0] = outputs(REG_R0, 0, REG_R1, OUT_AB_DOT_PRODUCT);
    refused(&d, &[Reg::V1], 0, "summed");
    // The dot added to the lightmap instead of scaling it.
    let mut d = dot_def();
    d.rgb_inputs[1] = inputs(REG_R0, ONE, REG_T1, ONE);
    d.rgb_outputs[1] = outputs(0, 0, REG_R0, 0);
    refused(&d, &[Reg::V1], 0, "added");
    // The dot read expanded again.
    let mut d = dot_def();
    d.rgb_inputs[1] = inputs(REG_R0 | MAP_EXPAND_NORMAL, REG_T1, 0, 0);
    refused(&d, &[Reg::V1], 0, "read with");
    // The dot as the final combiner's blend factor.
    let mut d = dot_def();
    d.combiner_count = 1;
    d.final_inputs_abcd = inputs(REG_R0, REG_T1, REG_T1, 0);
    refused(&d, &[Reg::V1], 0, "blend");
    // The dot added to the colour, the lightmap unscaled.
    let mut d = dot_def();
    d.combiner_count = 1;
    refused(&d, &[Reg::V1], 0, "added in the final combiner");
}

#[test]
fn the_arms_dot_is_one_under_the_bundle_and_default_options_are_retail() {
    let ps = psh::translate(&dot_def(), &options(Some(DOT_ARM)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    assert!(ps.body.contains("select(clamp(rgb_ab, vec3f(-1.0), vec3f(1.0)), vec3f(1.0), xps_lm.k.w > 0.5)"), "{}", ps.body);
    assert!(ps.body.contains("xps_lm_normal(t0.xyz * 2.0 - 1.0)"));
    // No arm: retail's program, byte for byte.
    let dims = options(None).texture_dims;
    let retail = psh::translate(&dot_def(), &PixelOptions { texture_dims: dims, ..Default::default() });
    assert_eq!(retail.body, psh::translate(&dot_def(), &options(None)).body);
    assert!(!retail.body.contains("xps_lm"));
    // An arm without a dot leaves every combiner as retail's.
    let flat = psh::translate(&dot_def(), &options(Some(LightmapArm { dot: None, ..DOT_ARM })));
    assert!(!flat.body.contains("vec3f(1.0), xps_lm.k.w"));
    let json = serde_json::to_string(&options(Some(ARM))).unwrap();
    assert!(!json.contains("\"dot\""), "{json}");
    assert!(serde_json::to_string(&options(Some(DOT_ARM))).unwrap().contains("\"dot\""));
    let bad = LightmapArm { dot: Some(ArmDot { combiner: 5, cd: false, offset: false }), ..DOT_ARM };
    let bad = psh::translate(&dot_def(), &options(Some(bad)));
    assert!(bad.warnings.iter().any(|w| w.contains("dot combiner 5")), "{:?}", bad.warnings);
}

#[test]
fn gpu_a_bump_tilted_normal_lights_as_the_irradiance_predicts() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let w = wall();
    let block = LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false);
    let bundle = draw_pass(&gpu, &w, &dot_def(), DOT_ARM, block, false);
    let mut tilted = 0;
    for x in 0..TEXELS {
        // The dot is 1 and the lightmap stage is light(n) at the bump
        // normal: `Sample::irradiance` there ([`Wall::sum`] checks it).
        let want = w.sum(x);
        let sample = Sample::Halo2 {
            ambient: rgb9e5_unpack(w.ambient[x]),
            vectors: [0, 1, 2].map(|c| {
                let v = w.vectors[c][x].map(snorm8_unpack);
                [v[0], v[1], v[2]]
            }),
            suns: vec![w.sun[x].map(snorm8_unpack)],
        };
        let flat = sample.irradiance([0.0, 0.0, 1.0], &[w.k]);
        for c in 0..3 {
            assert!(common::close(bundle[x][c], want[c], 1e-4), "texel {x} channel {c}: gpu {} irradiance {}", bundle[x][c], want[c]);
            if (bundle[x][c] - flat[c]).abs() > 1e-3 {
                tilted += 1;
            }
        }
    }
    assert!(tilted > 0, "the bump normal changes the light");
    // The arm's block at 0: retail's dot times the page.
    let retail = draw_pass(&gpu, &w, &dot_def(), DOT_ARM, LightmapArmBlock::retail(), false);
    let expand = |v: f32| 2.0 * v.max(0.0) - 1.0;
    for x in 0..TEXELS {
        let t0 = [0, 1, 2].map(|c| f32::from(w.bump[x][c]) / 255.0);
        let dot = (0..3).map(|c| expand(t0[c]) * expand(D1[c])).sum::<f32>().clamp(-1.0, 1.0);
        for c in 0..3 {
            let page = f32::from(w.page[x][c]) / 255.0;
            let want = (dot.max(0.0) * page).clamp(0.0, 1.0);
            assert!(common::close(retail[x][c], want, 1e-4), "texel {x} channel {c}: gpu {} retail {want}", retail[x][c]);
        }
    }
}

/// The retail lit passes' bump (`psh::bump_offset`), on the harness's
/// stages: stage 0 the bump map, stage 1 the lightmap; combiner 0 dots the
/// bump with the lighting vector in `v1` into `r0` and puts the flat
/// normal's dot, `v1.b`, in `r0.a`; combiner 1 makes the offset
/// `r1.a = v1.a * r0.b - v1.a * r0.a`; combiner 2 offsets the page,
/// `r0 = t1 + t1 * r1.a`; the final combiner's `D` is `r0`.
fn offset_def() -> PixelShaderDef {
    let mut d = PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_PROJECT2D, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_R0),
        final_inputs_efg: final_efg(0, 0, REG_T1 | CHAN_ALPHA, 0),
        combiner_count: 3,
        ..Default::default()
    };
    d.rgb_inputs[0] = inputs(REG_T0 | MAP_EXPAND_NORMAL, REG_V1 | MAP_EXPAND_NORMAL, 0, 0);
    d.rgb_outputs[0] = outputs(REG_R0, 0, 0, OUT_AB_DOT_PRODUCT);
    d.alpha_inputs[0] = inputs(REG_V1 | CHAN_BLUE | MAP_EXPAND_NORMAL, ONE, 0, 0);
    d.alpha_outputs[0] = outputs(REG_R0, 0, 0, 0);
    d.alpha_inputs[1] = inputs(
        REG_V1 | CHAN_ALPHA,
        REG_R0 | CHAN_BLUE | MAP_SIGNED_IDENTITY,
        REG_V1 | CHAN_ALPHA | MAP_SIGNED_NEGATE,
        REG_R0 | CHAN_ALPHA | MAP_SIGNED_IDENTITY,
    );
    d.alpha_outputs[1] = outputs(0, 0, REG_R1, 0);
    d.rgb_inputs[2] = inputs(REG_T1, ONE, REG_T1, REG_R1 | CHAN_ALPHA | MAP_SIGNED_IDENTITY);
    d.rgb_outputs[2] = outputs(0, 0, REG_R0, 0);
    d
}

const OFFSET_ARM: LightmapArm =
    LightmapArm { stage: 1, bump: Some(0), dot: Some(ArmDot { combiner: 1, cd: false, offset: true }) };

/// 03a's `old_lightmap_tangentspace` implementation 0, the lit pass of
/// `opaque\tex_bump_detail_blend_detail` (`h2 shader 03a_oldmombasa
/// scenarios\shaders\solo\earthcity\beach_sandwet_shallow`), combiner for
/// combiner: stage 0 the texture accumulation target, 1 the normalization
/// cube at the lighting vector, 2 the bump map, 3 the lightmap. With
/// `env`, `lightmap_env`'s (`opaque\tex_bump_env_combined`): the lighting
/// vector in `v1` where the cube was.
fn tangentspace_def(env: bool) -> PixelShaderDef {
    let l = if env { REG_V1 } else { REG_T1 };
    let mut d = PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_CUBEMAP, TEX_PROJECT2D, TEX_PROJECT2D]),
        final_inputs_abcd: inputs(REG_R0, ONE, 0, REG_V1),
        final_inputs_efg: final_efg(0, 0, REG_V0 | CHAN_ALPHA, FINAL_CLAMP_SUM),
        combiner_count: 8 | COUNT_MUX_MSB,
        ..Default::default()
    };
    let x = MAP_EXPAND_NORMAL;
    let s = MAP_SIGNED_IDENTITY;
    let rgb = [
        (inputs(REG_T2 | x, l | x, REG_T2 | x, REG_V0 | x), outputs(REG_R0, REG_T2, 0, OUT_AB_DOT_PRODUCT | OUT_CD_DOT_PRODUCT)),
        (inputs(l | x, REG_V0 | x, 0, 0), outputs(REG_R1, 0, 0, OUT_AB_DOT_PRODUCT)),
        (0, 0),
        (inputs(REG_T3, ONE, REG_T3, REG_V1 | CHAN_ALPHA | s), outputs(0, 0, REG_R0, 0)),
        (inputs(REG_R0, REG_C1 | CHAN_ALPHA, 0, 0), outputs(REG_R1, 0, 0, OUT_AB_DOT_PRODUCT)),
        (inputs(REG_R0, REG_T0, REG_C0, REG_T3), outputs(REG_R0, REG_T3, 0, OUT_SHIFTLEFT_1)),
        (inputs(0, ONE, 0, 0), outputs(REG_V1, 0, 0, 0)),
        (inputs(REG_R1 | CHAN_ALPHA, REG_V1, 0, 0), outputs(REG_V1, 0, 0, OUT_SHIFTLEFT_1)),
    ];
    let alpha = [
        (inputs(l | CHAN_BLUE | x, ONE, REG_V1 | CHAN_ALPHA | x, REG_T0 | CHAN_ALPHA), outputs(REG_R0, REG_T1, 0, 0)),
        (
            inputs(REG_V1 | CHAN_ALPHA, REG_R0 | CHAN_BLUE | s, REG_V1 | CHAN_ALPHA | MAP_SIGNED_NEGATE, REG_R0 | CHAN_ALPHA | s),
            outputs(0, 0, REG_V1, 0),
        ),
        (
            inputs(REG_R0 | CHAN_BLUE | s, REG_T2 | CHAN_BLUE | s, MAP_HALFBIAS_NORMAL, REG_R1 | CHAN_BLUE | s),
            outputs(0, 0, REG_R1, OUT_SHIFTLEFT_1),
        ),
        (0, 0),
        (inputs(REG_R1 | CHAN_ALPHA, REG_R1 | CHAN_ALPHA, REG_C0 | CHAN_ALPHA, REG_T1 | CHAN_ALPHA), outputs(REG_V1, REG_T1, 0, 0)),
        (inputs(REG_V1 | CHAN_ALPHA, REG_V1 | CHAN_ALPHA, 0, 0), outputs(REG_R1, 0, 0, 0)),
        (inputs(0, ONE, 0, 0), outputs(REG_R1, 0, 0, 0)),
        (inputs(REG_R1 | CHAN_BLUE, REG_T0 | CHAN_ALPHA, 0, 0), outputs(REG_V0, 0, 0, OUT_SHIFTLEFT_1)),
    ];
    for n in 0..8 {
        (d.rgb_inputs[n], d.rgb_outputs[n]) = rgb[n];
        (d.alpha_inputs[n], d.alpha_outputs[n]) = alpha[n];
    }
    d
}

#[test]
fn the_retail_bump_offset_is_found_where_the_page_is_offset_by_it() {
    // The dot's blue makes the offset, so it is no factor of the page.
    let e = psh::bump_dot(&offset_def(), 1, &[Reg::V1], 0).unwrap_err();
    assert!(e.contains("read as blue"), "{e}");
    let found = psh::bump_offset(&offset_def(), 1, &[Reg::V1], 0).unwrap();
    assert_eq!(LightmapArm { bump: Some(found.bump), dot: Some(found.dot), ..ARM }, OFFSET_ARM);
    // Both retail families: the normalization cube's stage carries the
    // vector in the one, `v1` in the other.
    let retail = |env: bool, vector: Reg| psh::bump_offset(&tangentspace_def(env), 3, &[vector], 0);
    for (env, vector) in [(false, Reg::T(1)), (true, Reg::V1)] {
        let found = retail(env, vector).unwrap_or_else(|e| panic!("env {env}: {e}"));
        assert_eq!((found.bump, found.dot), (2, ArmDot { combiner: 1, cd: false, offset: true }), "env {env}");
        assert!(psh::bump_dot(&tangentspace_def(env), 3, &[vector], 0).is_err(), "env {env}: no factor of the page");
    }
    // Without the lighting vector there is no bump term.
    assert!(retail(false, Reg::V1).unwrap_err().contains("no dot"));
    let refused = |d: &PixelShaderDef, why: &str| {
        let e = psh::bump_offset(d, 1, &[Reg::V1], 0).unwrap_err();
        assert!(e.contains(why), "{e}: want {why}");
    };
    // The flat normal's dot of another vector.
    let mut d = offset_def();
    d.alpha_inputs[0] = inputs(REG_V0 | CHAN_BLUE | MAP_EXPAND_NORMAL, ONE, 0, 0);
    refused(&d, "no offset");
    // The two products weighed by different registers.
    let mut d = offset_def();
    d.alpha_inputs[1] = inputs(
        REG_V0 | CHAN_ALPHA,
        REG_R0 | CHAN_BLUE | MAP_SIGNED_IDENTITY,
        REG_V1 | CHAN_ALPHA | MAP_SIGNED_NEGATE,
        REG_R0 | CHAN_ALPHA | MAP_SIGNED_IDENTITY,
    );
    refused(&d, "no offset");
    // The offset scaled.
    let mut d = offset_def();
    d.alpha_outputs[1] = outputs(0, 0, REG_R1, OUT_SHIFTLEFT_1);
    refused(&d, "no offset");
    // The dot written again before the offset reads it.
    let mut d = offset_def();
    d.combiner_count = 4;
    for n in (1..3).rev() {
        (d.rgb_inputs[n + 1], d.rgb_outputs[n + 1]) = (d.rgb_inputs[n], d.rgb_outputs[n]);
        (d.alpha_inputs[n + 1], d.alpha_outputs[n + 1]) = (d.alpha_inputs[n], d.alpha_outputs[n]);
    }
    d.rgb_inputs[1] = inputs(REG_T1, ONE, 0, 0);
    d.rgb_outputs[1] = outputs(REG_R0, 0, 0, 0);
    (d.alpha_inputs[1], d.alpha_outputs[1]) = (0, 0);
    refused(&d, "written again");
    // The page not offset.
    let mut d = offset_def();
    d.rgb_inputs[2] = inputs(REG_T1, ONE, 0, 0);
    d.rgb_outputs[2] = outputs(REG_R0, 0, 0, 0);
    refused(&d, "does not scale the lightmap");
    // The page scaled by the offset alone: the offset is no `1 + x`.
    let mut d = offset_def();
    d.rgb_inputs[2] = inputs(REG_T1, REG_R1 | CHAN_ALPHA | MAP_SIGNED_IDENTITY, 0, 0);
    d.rgb_outputs[2] = outputs(REG_R0, 0, 0, 0);
    refused(&d, "read elsewhere");
    // The offset read again, as the colour's alpha.
    let mut d = offset_def();
    d.final_inputs_efg = final_efg(0, 0, REG_R1 | CHAN_ALPHA, 0);
    refused(&d, "read elsewhere");
}

#[test]
fn the_arms_offset_is_zero_under_the_bundle() {
    let ps = psh::translate(&offset_def(), &options(Some(OFFSET_ARM)));
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    common::check(&ps.module());
    assert!(ps.body.contains("select(clamp(al_s, f32(-1.0), f32(1.0)), 0.0, xps_lm.k.w > 0.5)"), "{}", ps.body);
    assert!(ps.body.contains("xps_lm_normal(t0.xyz * 2.0 - 1.0)"));
    assert!(!ps.body.contains("vec3f(1.0), xps_lm.k.w"), "no RGB dot is replaced");
    let json = serde_json::to_string(&options(Some(OFFSET_ARM))).unwrap();
    assert!(json.contains("\"offset\":true"), "{json}");
    assert!(!serde_json::to_string(&options(Some(DOT_ARM))).unwrap().contains("offset"), "a factor's dot keeps its form");
    // The retail family translates with the arm.
    let mut o = options(Some(LightmapArm { stage: 3, bump: Some(2), dot: Some(ArmDot { combiner: 1, cd: false, offset: true }) }));
    o.texture_dims = [Some(TextureDim::D2), Some(TextureDim::Cube), Some(TextureDim::D2), Some(TextureDim::D2)];
    let retail = psh::translate(&tangentspace_def(false), &o);
    assert!(retail.warnings.is_empty(), "{:?}", retail.warnings);
    common::check(&retail.module());
    assert!(retail.body.contains("xps_lm_normal(t2.xyz * 2.0 - 1.0)"));
}

#[test]
fn gpu_the_offset_bump_lights_at_its_normal_and_the_retail_block_draws_the_offset_page() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let w = wall();
    let block = LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false);
    // The offset is 0 and the lightmap stage is light(n) at the bump
    // normal: the same light as the factor form's.
    let bundle = draw_pass(&gpu, &w, &offset_def(), OFFSET_ARM, block, false);
    let factor = draw_pass(&gpu, &w, &dot_def(), DOT_ARM, block, false);
    for x in 0..TEXELS {
        let want = w.sum(x);
        for c in 0..3 {
            assert!(common::close(bundle[x][c], want[c], 1e-4), "texel {x} channel {c}: gpu {} sum {}", bundle[x][c], want[c]);
            assert!(common::close(bundle[x][c], factor[x][c], 1e-5), "texel {x} channel {c}: as the factor form");
        }
    }
    // The block at 0: the page times 1 + k (n.L - z.L), `k` the harness's
    // `v1.a` of 1.
    let retail = draw_pass(&gpu, &w, &offset_def(), OFFSET_ARM, LightmapArmBlock::retail(), false);
    let expand = |v: f32| 2.0 * v.max(0.0) - 1.0;
    let z = expand(D1[2]);
    let mut bumped = 0;
    for x in 0..TEXELS {
        let t0 = [0, 1, 2].map(|c| f32::from(w.bump[x][c]) / 255.0);
        let dot = (0..3).map(|c| expand(t0[c]) * expand(D1[c])).sum::<f32>().clamp(-1.0, 1.0);
        let offset = (dot - z).clamp(-1.0, 1.0);
        if offset.abs() > 1e-3 {
            bumped += 1;
        }
        for c in 0..3 {
            let page = f32::from(w.page[x][c]) / 255.0;
            let want = (page + page * offset).clamp(0.0, 1.0);
            assert!(common::close(retail[x][c], want, 1e-4), "texel {x} channel {c}: gpu {} retail {want}", retail[x][c]);
        }
    }
    assert!(bumped > 0, "the bump offsets the retail page");
}

/// A bundle page whose two charts swap places (retail texels 0..2 drawn
/// at 2..4 and 2..4 at 0..2), with its remap, draws as the page on
/// retail's coordinates: the arm reads every bundle layer through the
/// remap and the stage's own page (its alpha) and the bump where they are.
#[test]
fn gpu_the_arm_reads_the_bundle_layers_through_the_chart_remap() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let w = wall();
    let block = LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false);
    let plain = draw(&gpu, &w, block, false);
    let mut packed = w.clone();
    let half = TEXELS / 2;
    packed.ambient.rotate_left(half);
    for c in &mut packed.vectors {
        c.rotate_left(half);
    }
    packed.sun.rotate_left(half);
    let charts = [
        ChartRemap { page: 0, rect: [0, 0, 2, 1], at: [2, 0], scale: 1.0 },
        ChartRemap { page: 0, rect: [2, 0, 4, 1], at: [0, 0], scale: 1.0 },
    ];
    let size = [TEXELS as u32, 1];
    packed.remap = Some(remap_texels(&charts, size, size));
    assert_eq!(draw(&gpu, &packed, block, false), plain, "the remap puts each texel back");
    packed.remap = None;
    assert_ne!(draw(&gpu, &packed, block, false), plain, "without it the halves draw swapped");
}

fn branch(explicit_lod: bool) -> PixelOptions {
    PixelOptions { explicit_lod, dynamic_branch: true, ..options(Some(ARM)) }
}

#[test]
fn the_branch_program_holds_both_arms_and_validates() {
    for explicit_lod in [false, true] {
        let ps = psh::translate(&def(), &branch(explicit_lod));
        assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
        common::check(&ps.module());
        assert!(ps.body.contains("if xps_dl.c.w > 0.5 {"), "the branch");
        assert!(ps.body.contains("xps_lightmap_irradiance(XPS_LM_HALO2"), "the bundle's arm stays");
        assert!(ps.body.contains("@group(1) @binding(29) var<uniform> xps_dl"));
        assert!(ps.body.contains("@group(1) @binding(28) var<storage, read> xps_dl_clusters"));
        assert!(ps.body.contains("@group(1) @binding(22) var<uniform> xps_lm"), "the arm block keeps its binding");
        assert!(ps.body.contains("var xps_tex1:"));
        let sample = if explicit_lod { "textureSampleLevel" } else { "textureSampleBias" };
        assert!(ps.body.contains(&format!("let dl_page = {sample}(xps_tex1,")));
        assert!(ps.body.contains("max(mix(dl_live, dl_mix.rgb, dl_detail), dl_em), dl_page.a"), "the probes' emissive survives the page");
        assert_eq!(ps.body.contains("xps_dl_bump(dl_n, wpos, (i.t0.xy / i.t0.w)"), !explicit_lod, "the bump stage turns the normal");
    }
}

#[test]
fn gpu_daylight_preserves_detail_and_only_adds_moving_shade() {
    let Some(gpu) = common::gpu() else { return };
    // Run the branch's functions against the production record layout.
    // The test point supplies the two shadow maps' visibility directly.
    let ps = psh::translate(&def(), &branch(true));
    let mut source = ps.body[ps.body.find("struct XpsSun {").unwrap()..ps.body.find("struct XpsLmArm {").unwrap()]
        .replace("@group(1) @binding(9) var<uniform> xps_sun:", "var<private> xps_sun:")
        .replace("@group(1) @binding(29) var<uniform> xps_dl:", "@group(0) @binding(0) var<uniform> xps_dl:")
        .replace("@group(1) @binding(28)", "@group(1) @binding(8)");
    let maps = source.find("fn xps_sun_map_lit(").unwrap()..source.find("fn xps_sun_shadow_at(").unwrap();
    source.replace_range(maps, r#"
fn xps_sun_map_lit(k: i32, layer: i32, at: vec3f, n: vec3f, slope: f32, offset: f32, lift: f32) -> f32 {
    return select(at.x, at.y, k == 1);
}
"#);
    source.push_str(r#"
@group(1) @binding(9) var<storage, read_write> result: array<vec4f>;
@compute @workgroup_size(1)
fn test_page() {
    let n = vec3f(0.0, 0.0, 1.0);
    xps_sun.light = vec4f(n, 0.0);
    xps_sun.off.w = 1.0;
    xps_sun.split = vec4f(2.0, 3.0, 0.0, 0.0);
    let fixed = xps_sun_pair(1.0, vec3f(0.0, 1.0, 0.0), n, 0.0, 0.0);
    let moving = xps_sun_pair(1.0, vec3f(1.0, 0.0, 0.0), n, 0.0, 0.0);
    let page = vec3f(0.125, 0.25, 0.75);
    result[0] = xps_dl_daylight(page, n, fixed.y);
    result[1] = xps_dl_daylight(page, n, moving.y);
    result[2] = xps_dl_daylight(vec3f(0.5), n, fixed.y);
}

@compute @workgroup_size(1)
fn test_bounce() {
    // The face sees only the ground hemisphere and ground bounce.
    let n = vec3f(0.0, 0.0, -1.0);
    let p = vec3f(0.0);
    result[0] = vec4f(xps_dl_light(0u, p, n, 0.0), 1.0);
    xps_sun.info[2].w = -1.0;
    result[1] = vec4f(xps_dl_light(0u, p, n, 0.0), 1.0);
}

@compute @workgroup_size(1)
fn test_emissive() {
    result[0] = vec4f(xps_dl_emissive(0u, vec3f(0.0), vec3f(0.0, 0.0, 1.0)), 1.0);
}
"#);
    common::check(&source);
    let stride = psh::DYNAMIC_CLUSTER_STRIDE / 4;
    let header = psh::DYNAMIC_GI_HEADER * stride;
    let mut records = vec![0.0; header + stride];
    records[0..4].fill(1.0); // white hemisphere, open to sky
    records[12..15].fill(1.0); // equally bright sun
    records[header + 8..header + 11].fill(1.0);
    records[header + 13] = 1.0;
    let run = |data: &[f32], missing: f32| {
        let mut draw = [0u8; 16];
        draw[8..12].copy_from_slice(&missing.to_le_bytes());
        gpu.run(&source, "test_page", 0, &draw, data, 12, 1)
    };
    assert_eq!(run(&records, 0.0), [0.125, 0.25, 0.75, 1.0, 0.0625, 0.125, 0.375, 1.0, 0.5, 0.5, 0.5, 1.0]);
    assert_eq!(run(&records, 1.0), [0.0; 12], "white stand-in has no influence");
    records[header + 12] = 1.0;
    assert_eq!(run(&records, 0.0)[3], 0.0, "turned sun relights open ground");
    records[3] = 0.0;
    records[header + 8..header + 11].fill(0.03);
    let room = run(&records, 0.0);
    assert_eq!(room[..4], [0.125, 0.25, 0.75, 1.0], "indoor spill survives night");
    assert!(common::close(room[8], 0.403, 1e-5), "a white lamp still lights a closed room");
    records[3] = 0.15;
    let doorway = run(&records, 0.0);
    assert!(doorway[8] < room[8] && doorway[8] > 0.015, "the opening admits some sky");
    records[3] = 0.4;
    assert!(common::close(run(&records, 0.0)[8], 0.015, 1e-5), "outside the sky controls neutral light");

    let dim = wgpu::TextureViewDimension::D3;
    let view = gpu.texture(dim, [1, 1, 1], &[[0; 4]]);
    let atlas = common::GpuTexture { binding: psh::DYNAMIC_GI_BINDINGS[0], view, dim };
    records[4..7].fill(0.125); // ambient
    records[8..11].copy_from_slice(&[0.5, 0.25, 0.125]); // warm bounce
    let got = gpu.run_with_textures(&source, "test_bounce", 0, &[0; 16], &records, 8, 1, &[atlas]);
    assert_eq!(got, [0.625, 0.375, 0.25, 1.0, 0.125, 0.125, 0.125, 1.0],
        "sunset removes the warm bounce without removing the ground hemisphere");

    // One probe whose emissive slot (5) holds a constant: the emissive
    // term is that times the SH constant and the header's gain, and zero
    // with no grid or with `dynamic.gi` off.
    let mut texels = [[0u8; 4]; 9];
    texels[5] = [255, 51, 0, 255];
    let mut records = vec![0.0; header + stride];
    records[48..52].copy_from_slice(&[0.0, 0.0, 0.0, 1.0]); // the grid at 0, spacing 1
    records[52..56].copy_from_slice(&[1.0, 1.0, 1.0, 0.0]); // one probe, slice 0
    records[header..header + 4].copy_from_slice(&[1.0, 1.0, 1.0, 1.0]); // atlas, baked
    records[header + 4..header + 8].copy_from_slice(&[0.0, 2.0, 0.0, 1.0]); // emissive gain 2, gi on
    let emissive = |records: &[f32]| {
        let atlas = common::GpuTexture { binding: psh::DYNAMIC_GI_BINDINGS[0], view: gpu.texture(dim, [9, 1, 1], &texels), dim };
        gpu.run_with_textures(&source, "test_emissive", 0, &[0; 16], records, 4, 1, &[atlas])
    };
    let got = emissive(&records);
    for (c, want) in got[..3].iter().zip([2.0 * 0.2820948, 2.0 * 0.2 * 0.2820948, 0.0]) {
        assert!(common::close(*c, want, 1e-3), "{got:?}");
    }
    records[header + 7] = 0.0;
    assert_eq!(emissive(&records)[..3], [0.0; 3], "dynamic.gi off");
    records[header + 7] = 1.0;
    records[52] = 0.0;
    assert_eq!(emissive(&records)[..3], [0.0; 3], "no grid");
}

#[test]
fn the_dynamic_stage_lights_the_bumped_normal_only_with_a_bump_stage() {
    let with = psh::translate(&def(), &dynamic(false));
    assert!(with.body.contains("xps_dl_bump("));
    let flat = psh::translate(&def(), &PixelOptions { dynamic_light: true, ..options(Some(LightmapArm { stage: 1, bump: None, dot: None })) });
    assert!(!flat.body.contains("xps_dl_bump(dl_n"), "no bump stage, the geometric normal");
    common::check(&flat.module());
}

/// Dynamic shades with the vertex's smooth world normal (the varying `n`),
/// so a low-poly cliff is not lit facet by facet, and its sun shadow takes
/// the soft terminator; the face's normal stays the fallback.
#[test]
fn the_dynamic_stage_shades_with_the_smooth_normal() {
    for options in [dynamic(false), branch(false)] {
        let ps = psh::translate(&def(), &options);
        assert!(ps.world_normal);
        common::check(&ps.module());
        assert!(ps.module().contains("@location(9) n: vec3f"));
        assert!(ps.body.contains("xps_n = v.n;"));
        assert!(ps.body.contains("let dl_n = xps_dl_smooth(dl_g, xps_n, dl_eye);"));
        if options.dynamic_branch {
            assert!(ps.body.contains("xps_sun_lift(dl_g, dl_n, dl_eye)"));
        } else {
            assert!(ps.body.contains("xps_sun_lit_soft(xps_frag, dl_g, dl_n, dl_eye)"));
        }
    }
    let retail = psh::translate(&def(), &options(Some(ARM)));
    assert!(!retail.world_normal && !retail.module().contains("@location(9)"));
}

// Lighting Dynamic's own lightmap stage (`PixelOptions::dynamic_light`):
// no page, remap, layer, roof field or blocker.

fn dynamic(explicit_lod: bool) -> PixelOptions {
    PixelOptions { explicit_lod, dynamic_light: true, ..options(Some(ARM)) }
}

#[test]
fn the_dynamic_variant_validates_in_both_entries() {
    for explicit_lod in [false, true] {
        let ps = psh::translate(&def(), &dynamic(explicit_lod));
        assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
        common::check(&ps.module());
        assert!(ps.body.contains("xps_dl_stage("));
        assert!(ps.body.contains("xps_sun_lit(xps_frag"), "the one shadow call");
        // Both entries declare the bump helper. Only the fragment entry
        // may call it or take derivatives to build the geometric normal.
        assert_eq!(ps.body.contains("let dl_g = cross(dpdx(wpos), dpdy(wpos))"), !explicit_lod);
        assert_eq!(ps.body.contains("let dl_b = xps_dl_bump("), !explicit_lod);
    }
}

/// The probe volume's texture and sampler are in both Dynamic variants, off
/// the arm's and the cluster record's bindings, and the stage reads them
/// through one filtered fetch a slot (`smooth` is a reserved WGSL word, so
/// no name here uses it).
#[test]
fn the_dynamic_stage_reads_the_probe_volume_in_both_variants() {
    for options in [dynamic(false), dynamic(true), branch(false), branch(true)] {
        let ps = psh::translate(&def(), &options);
        assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
        common::check(&ps.module());
        let [tex, smp] = psh::DYNAMIC_GI_BINDINGS;
        assert!(ps.body.contains(&format!("@group(1) @binding({tex}) var xps_gi: texture_3d<f32>")), "{}", ps.body);
        assert!(ps.body.contains(&format!("@group(1) @binding({smp}) var xps_gi_smp: sampler")));
        assert!(ps.body.contains("fn xps_gi_slot(") && ps.body.contains("textureSampleLevel(xps_gi, xps_gi_smp"));
        assert!(ps.body.contains("xps_dl_clusters[512u]"), "the header record");
        assert!(ps.body.contains("k.box1.x > 0.5") && ps.body.contains("k.box0.xyz"), "the cluster's own grid");
        assert!(ps.body.contains("box0: vec4f") && ps.body.contains("box1: vec4f"));
        for taken in psh::LIGHTMAP_ARM_BINDINGS.into_iter().chain(psh::SKY_VISIBILITY_BINDINGS).chain(psh::DYNAMIC_LIGHT_BINDINGS).chain(psh::DYNAMIC_BRANCH_BINDINGS).chain([psh::LIGHTMAP_REMAP_BINDING]) {
            assert!(!psh::DYNAMIC_GI_BINDINGS.contains(&taken), "binding {taken} is taken");
        }
    }
    assert_eq!(psh::DYNAMIC_GI_HEADER, 512, "after the outdoor record");
}

#[test]
fn the_dynamic_variant_binds_no_lightmap_page() {
    let ps = psh::translate(&def(), &dynamic(false));
    // The lightmap stage's texture (stage 1, binding 2) is not declared or
    // read; its sampler and the bump stage's texture are.
    assert!(!ps.body.contains("var xps_tex1:") && !ps.body.contains("xps_tex1,"), "{}", ps.body);
    assert!(ps.body.contains("var xps_tex0:") && ps.body.contains("var xps_samp1: sampler"));
    for binding in LIGHTMAP_ARM_BINDINGS.into_iter().chain(SKY_VISIBILITY_BINDINGS).chain([LIGHTMAP_REMAP_BINDING]) {
        if psh::DYNAMIC_LIGHT_BINDINGS.contains(&binding) {
            assert!(ps.body.contains(&format!("@group(1) @binding({binding})")), "binding {binding}");
        } else {
            assert!(!ps.body.contains(&format!("@group(1) @binding({binding})")), "binding {binding} is a page's");
        }
    }
    for name in ["xps_lm_", "xps_lightmap_", "xps_bicubic(", "xps_sky_", "xps_cloud_", "xps_sun_d"] {
        assert!(!ps.body.contains(name), "{name}");
    }
    assert!(ps.body.contains("@group(1) @binding(28) var<storage, read> xps_dl_clusters"));
    assert_eq!(psh::DYNAMIC_CLUSTER_STRIDE, 14 * 16);
}

#[test]
fn the_dynamic_option_is_off_by_default_and_unpersisted() {
    let off = serde_json::to_string(&options(Some(ARM))).unwrap();
    assert!(!off.contains("dynamic_light") && !off.contains("dynamic_branch"));
    assert!(serde_json::to_string(&dynamic(false)).unwrap().contains("dynamic_light"));
    let retail = psh::translate(&def(), &options(Some(ARM)));
    assert!(retail.body.contains("xps_lightmap_irradiance(") && !retail.body.contains("xps_dl_"));
}
