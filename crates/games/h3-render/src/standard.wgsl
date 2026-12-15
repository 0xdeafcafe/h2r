// Halo 3's level families, standard (`rmsh`) and terrain (`rmtr`): the
// albedo pass and the diffuse arm of static_per_pixel fused into one
// forward pass (docs/games/h3/materials.md, "The standard family" and
// "The terrain family"). A material is up to four layers of base, detail
// and bump; the standard family has one, the terrain mixes its layers by
// the blend map. Preceded by h1/common.wgsl, h1/view.wgsl (the view block
// and epilogue), the lightmap evaluator (`shaders::psh::LIGHTMAP_WGSL`)
// and the lights (`h3::lights::wgsl`: the view group's bindings 4 to 11).
// The CPU reference is `h3::reference::shade`; a blended material's
// colour and alpha, `h3::reference::blended`. The same body draws the
// halogram (`rmhg`): its glow faded at its edges.

struct Batch {
    albedo_color: vec4<f32>,
    // x: 1 for lit terrain with highlights; y: 1 when
    // the batch reads its lightmap page, 2 when it is lit per vertex (the
    // SH layers are the stream atlas), 3 for an object part lit by its
    // probe (`h3::objects`, `h3_probe_irradiance`), else 0 (the fallback texel at the
    // page's centre); z: 1 for the terrain's blend; w: the drawn layers,
    // bit l layer l.
    params: vec4<f32>,
    // Scale x, y, offset x, y of the blend map, then of layer l's map k
    // at 3 l + k (base, detail, bump) for layers 0 to 2; layer 3's are
    // `xforms_3`.
    blend_xform: vec4<f32>,
    xforms: array<vec4<f32>, 9>,
    // Per layer (x, y, z, w for layers 0 to 3): diffuse_coefficient, the
    // bump (1 base, 2 base + terrain detail), base and detail curves (0
    // linear, 1 gamma 2, 2 sRGB).
    diffuse: vec4<f32>,
    bump: vec4<f32>,
    base_curve: vec4<f32>,
    detail_curve: vec4<f32>,
    // A standard material's self-illumination (its maps in layer 1's
    // slots, `h3::world::batch_uniform`): self_illum_color; x the
    // intensity, y the detail multiplier (1 for `simple`), z 1 when it
    // draws (2 for self_illum_times_diffuse, 3 plasma, 4
    // 3_channel_self_illum, 5 multilayer_additive, 6 simple_with_alpha_mask, 7
    // meter, 8 from_diffuse, 9 scope_blur), w
    // self_illum_times_diffuse's primary_change_color_blend. A plasma's
    // noise maps are layer 1's base and detail maps and its alpha mask map
    // the third map; a multilayer's and a 3-channel's map is layer 1's base
    // map.
    illum_color: vec4<f32>,
    illum: vec4<f32>,
    // The standard family's albedo option (its second map in layer 2's
    // base slot, the alpha test map in layer 2's detail slot, its third
    // map in layer 1's bump slot with its curve in base_curve.w):
    // albedo_color2, albedo_color3, neutral_gray; x the option (0
    // default, 1 constant_color, 2 two_detail, 3 color_mask, 4
    // two_change_color, 5 detail_blend, 6 two_detail_overlay, 7
    // two_detail_black_point, 8 three_detail_blend, 9
    // four_change_color, 10 a decal's change_color, 11 a decal's
    // tinting=fully_modulated with its intensity in mask_color2.x), y 1 when
    // alpha tested.
    mask_color2: vec4<f32>,
    mask_color3: vec4<f32>,
    neutral_gray: vec4<f32>,
    // z: the blend mode (`postprocess.blend_mode`, 0 opaque); w: 1 for the
    // halogram (`rmhg`).
    albedo_option: vec4<f32>,
    // material_model=glass's alpha arm: fresnel_coefficient,
    // fresnel_curve_steepness, fresnel_curve_bias; w 1 when drawn.
    glass: vec4<f32>,
    // The halogram's edge fade: edge_fade_edge_tint, w edge_fade_power;
    // edge_fade_center_tint, w 1 when drawn.
    edge_tint: vec4<f32>,
    center_tint: vec4<f32>,
    // Layer 3's base, detail and bump transforms (a terrain's
    // `material_3`).
    xforms_3: array<vec4<f32>, 3>,
    // The object's change colours, primary to quaternary
    // (`h3::world::put_change_colours`; white for a structure part).
    change_colors: array<vec4<f32>, 4>,
    // A scenario decal (`h3::world::batch_uniform`): x 1, y and z the
    // `decs` fade range's start and end (docs/games/h3/decals.md).
    decal: vec4<f32>,
    // The atmosphere the batch's surfaces draw under
    // (`h3::world::surface_atmosphere`): the material's own on a level
    // that takes Halo 3's, none (`c234.w` -1) on one that takes Halo 2's
    // authored fog. The object stage reads its draw's instead
    // (object.wgsl).
    atmosphere: H3Atmosphere,
    // The self-illumination's extra colours and scalars
    // (`h3::world::batch_uniform`, floats 160 to 175): glow_b and glow_c a
    // plasma's color_wide and color_sharp (illum_color its color_medium) or
    // a 3-channel's channel_b and channel_c (illum_color channel_a); glow_p
    // and glow_q the scalars: a plasma's thinness_medium, thinness_wide,
    // thinness_sharp; a multilayer's layer_depth, layer_contrast,
    // layers_of_4, texcoord_aspect_ratio (glow_p) and depth_darken
    // (glow_q.x).
    // On terrain these are the specular mask, power, coefficient times
    // area contribution and coefficient times analytical contribution.
    glow_b: vec4<f32>,
    glow_c: vec4<f32>,
    glow_p: vec4<f32>,
    glow_q: vec4<f32>,
    // The self-illumination's animated parameters (`SelfIllum::animation`,
    // floats 176 to 195), each (from, to, period, 0): the first map's
    // translation x and y, the second map's, and the intensity. A period
    // of 0 is still. The clock is `h3_camera.z`.
    anim: array<vec4<f32>, 5>,
    // bump_mapping=detail and parallax (`h3::world::batch_uniform`, floats
    // 196 to 207): x 1 when the detail bump map is drawn (a one-layer
    // material's layer 3 bump slot), y the parallax mode (0 off, 1 simple,
    // 2 interpolated; the height map is layer 3's base slot), z
    // `height_scale`, w terrain detail triplet (1..4, zero off). Then
    // the detail bump map's transform and the height
    // map's.
    ext: vec4<f32>,
    xforms_ext: array<vec4<f32>, 2>,
    // A terrain's environment map (`h3::world::batch_uniform`, floats 208
    // to 243): `env` the tint, w 1 when the cube is drawn; `env_k` per
    // layer (environment_specular_contribution, fresnel_curve_steepness);
    // `env_s` per layer the specular tint and its albedo blend. Standard objects instead use
    // env_k[0] for environment tint and roughness scale, env_k[1].xy
    // for the two cube curves and env_k[1].z to enable the pair.
    env: vec4<f32>,
    env_k: array<vec4<f32>, 4>,
    env_s: array<vec4<f32>, 4>,
    // A foliage material's wind (`h3::world::SWAY`, floats 244 to 247): x
    // `animation_amplitude_horizontal`, y 1 when drawn.
    sway: vec4<f32>,
    // A halogram's overlay (`h3::world::OVERLAY`, floats 248 to 255): x the
    // kind (0 none, 1 additive_detail, 2 multiply_and_additive_detail, 3
    // multiply, 4 additive), y
    // overlay_intensity, w the multiply map's curve; overlay_tint. Its maps
    // are the second map (overlay_map), the alpha test map slot
    // (overlay_detail_map) and the multiply map slot (overlay_multiply_map),
    // their transforms those slots'.
    overlay: vec4<f32>,
    overlay_tint: vec4<f32>,
    // A halogram's warp (`h3::world::WARP`, floats 256 to 259): x 1 when
    // drawn, y warp_amount_x, z warp_amount_y; the warp map is layer 3's
    // base map and `xforms_3[0]` its transform.
    warp: vec4<f32>,
    // A waterfall's scrolling layers (`h3::world::SCROLL`, floats 260 to
    // 283), each (from, to, period, 0): the translation x and y of
    // `waterfall_layer0` (the detail map slot), `waterfall_layer1` (the
    // second map) and `waterfall_layer2` (the third map). A period of 0 is
    // still. The clock is `h3_camera.z`.
    scroll: array<vec4<f32>, 6>,
    // Two-lobe structure highlights and object static_sh, respectively.
    phong: H3Phong,
    cook: H3Cook,
};

// The eye's block after the view block (`h3::world::eye_of`): the camera
// position. Negative w selects the live cube for eligible world panels.
// Zero marks a world replay into a planar mirror or a cube face.
struct H3Eye {
    eye: vec4<f32>,
};
@group(0) @binding(3) var<uniform> h3_eye: H3Eye;

// The alpha test's reference (`h3::reference::ALPHA_REFERENCE`).
const H3_ALPHA_REFERENCE: f32 = 0.5;

@group(1) @binding(0) var<uniform> batch: Batch;
@group(1) @binding(1) var base_0: texture_2d<f32>;
@group(1) @binding(2) var detail_0: texture_2d<f32>;
@group(1) @binding(3) var bump_0: texture_2d<f32>;
@group(1) @binding(4) var base_1: texture_2d<f32>;
@group(1) @binding(5) var detail_1: texture_2d<f32>;
@group(1) @binding(6) var bump_1: texture_2d<f32>;
@group(1) @binding(7) var base_2: texture_2d<f32>;
@group(1) @binding(8) var detail_2: texture_2d<f32>;
@group(1) @binding(9) var bump_2: texture_2d<f32>;
@group(1) @binding(10) var base_3: texture_2d<f32>;
@group(1) @binding(11) var detail_3: texture_2d<f32>;
@group(1) @binding(12) var bump_3: texture_2d<f32>;
@group(1) @binding(13) var blend_map: texture_2d<f32>;
// The four SH layers (L00, L1-1, L10, L11) as array layers 0 to 3
// (`h3::world::sh_texture`), as retail's `lightprobe_texture_array`.
@group(1) @binding(14) var sh: texture_2d_array<f32>;
// A terrain's environment cube (`h3::world::cube_texture`).
@group(1) @binding(15) var env_cube: texture_cube<f32>;
@group(1) @binding(17) var env_cube_second: texture_cube<f32>;
// The maps' sampler, in the view group: its anisotropy follows the
// Texture Filtering row (`h3::world::wrap_sampler`).
@group(0) @binding(1) var wrap: sampler;
// The camera block (`h3::world::Camera::bytes`), each frame the luminance
// feedback's (`h3::exposure`): x g_exposure.x, y g_alt_exposure.x.
@group(0) @binding(2) var<uniform> h3_camera: vec4<f32>;
@group(1) @binding(16) var clamped: sampler;

// A decal's depth stands this many W-buffer units, plus this many times
// the pixel's depth slope, in front of the surface it was projected onto,
// as a polygon offset (docs/games/h3/decals.md, "Drawing").
const H3_DECAL_OFFSET: f32 = 16.0;
const H3_DECAL_SLOPE: f32 = 2.0;

// The albedo entry point's `c255.z`: the detail map's multiplier
// (`h3::reference::DETAIL_MULTIPLIER`).
const H3_DETAIL_MULTIPLIER: f32 = 4.59479;

// A vertex lit per vertex carries its stream atlas texel in its lightmap
// coordinates, in units of 1 / 32767 (`level_packs::lightmap_bundle::ATLAS_UNIT`).
const H3_ATLAS_UNIT: f32 = 32767.0;

struct V {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) lightmap_uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) binormal: vec3<f32>,
    @location(4) tangent: vec3<f32>,
    // A part lit per vertex: its vertex's SH texel, interpolated across the
    // triangle as static_per_vertex's o5..o8 are (zero otherwise).
    @location(5) sh0: vec4<f32>,
    @location(6) sh1: vec4<f32>,
    @location(7) sh2: vec4<f32>,
    @location(8) sh3: vec4<f32>,
    // The world position, for the view direction.
    @location(9) world: vec3<f32>,
    // An object part's vertex colour (`h3::objects::ObjectVertex::colour`):
    // alpha 1 lights the pixel by it (`vertex_color_lighting`), alpha 0
    // by the batch's light (zero for the structure).
    @location(10) colour: vec4<f32>,
    // The atmosphere's two interpolators (the vertex shader's o6, o7):
    // the lit colour is `lit * extinction + inscatter` before the
    // exposure. 1 and 0 where no atmosphere is drawn.
    @location(11) extinction: vec3<f32>,
    @location(12) inscatter: vec3<f32>,
};

struct Out {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

// Foliage's wind sway: `shaders\foliage_shared_vertex_shaders` (the world,
// rigid and skinned static_sh shaders 2, 10 and 18, microcode in
// docs/games/h3/notes/2026-12-11-foliage-sway-evidence.md) adds, to each
// vertex after its node transform and before the view projection, an offset
// from the integer parts of the vertex's uv (the tree's per-vertex phase) and
// the fraction of u (its weight, the branch tip's), by the clock (`c250`,
// `g_tree_animation_coeff`) and `animation_amplitude_horizontal` (`c251`).
// The lighting and the atmosphere read the vertex where it stood.
const H3_SWAY_TIME: f32 = 1.0; // c250 per second (S: the engine's tree_animation_timer)

// sin of the triangle wave `pi * (0.5 - 2 |fract(x) - 0.5|)`.
fn h3_sway_wave(x: f32) -> f32 {
    return sin(3.14159274 * (0.5 - 2.0 * abs(fract(x) - 0.5)));
}

fn h3_sway(world: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    if (batch.sway.y < 0.5) {
        return world;
    }
    let fx = floor(uv.x);
    let fy = floor(uv.y);
    let s = 7.0 * fy + fx + 3.0;
    let t = h3_camera.z * H3_SWAY_TIME;
    let wave_z = h3_sway_wave(0.895015 * s + t);
    let wave_xy = h3_sway_wave(1.88679 * (fx + 3.0) + t);
    let offset = vec3<f32>(
        (fract(1.37552 * s) - 0.5) * wave_xy,
        (fract(2.69542 * s) - 0.5) * wave_xy,
        0.3 * wave_z,
    );
    return world + offset * fract(uv.x) * batch.sway.x;
}

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lightmap_uv: vec2<f32>,
    @location(3) normal: vec3<f32>,
    @location(4) binormal: vec3<f32>,
    @location(5) tangent: vec3<f32>,
) -> V {
    var out: V;
    out.position = h1_position(h3_sway(position, uv));
    out.uv = uv;
    out.world = position;
    out.lightmap_uv = lightmap_uv;
    out.normal = normal;
    out.binormal = binormal;
    out.tangent = tangent;
    out.sh0 = vec4<f32>(0.0);
    out.sh1 = vec4<f32>(0.0);
    out.sh2 = vec4<f32>(0.0);
    out.sh3 = vec4<f32>(0.0);
    out.colour = vec4<f32>(0.0);
    // The structure's atmosphere, from the world vertex type's
    // static_per_pixel vertex shader (glvs compiled shader 1, slots 15 to
    // 60; docs/games/h3/materials.md, "The atmosphere").
    let fog = h3_scatter(batch.atmosphere, position, h3_eye.eye.xyz);
    out.extinction = fog.extinction;
    out.inscatter = fog.inscatter;
    if (batch.params.y > 1.5) {
        let t = vec2<i32>(round(lightmap_uv * H3_ATLAS_UNIT));
        out.sh0 = textureLoad(sh, t, 0, 0);
        out.sh1 = textureLoad(sh, t, 1, 0);
        out.sh2 = textureLoad(sh, t, 2, 0);
        out.sh3 = textureLoad(sh, t, 3, 0);
    }
    return out;
}

// `x^y` as the microcode takes it, `exp(y * log|x|)`: 0 at `x = 0`.
fn h3_pow(x: f32, y: f32) -> f32 {
    return exp2(y * log2(max(abs(x), 1e-30)));
}

fn h3_xform(uv: vec2<f32>, t: vec4<f32>) -> vec2<f32> {
    return uv * t.xy + t.zw;
}

// An animated parameter at the camera block's clock: `from` to `to`
// over its period, looping (`h3::reference::ramp`).
fn h3_ramp(a: vec4<f32>) -> f32 {
    return mix(a.x, a.y, fract(h3_camera.z / max(a.z, 1e-6)));
}

// The self-illumination map `k`'s (0 or 1) transform with its animated
// translations added to the offset.
fn h3_illum_xform(t: vec4<f32>, k: u32) -> vec4<f32> {
    var o = t;
    if (batch.anim[2u * k].z > 0.0) {
        o.z = o.z + h3_ramp(batch.anim[2u * k]);
    }
    if (batch.anim[2u * k + 1u].z > 0.0) {
        o.w = o.w + h3_ramp(batch.anim[2u * k + 1u]);
    }
    return o;
}

// A detail layer `k`'s (0 to 2) transform with its animated
// translations added to the offset.
fn h3_scroll_xform(t: vec4<f32>, k: u32) -> vec4<f32> {
    var o = t;
    if (batch.scroll[2u * k].z > 0.0) {
        o.z = o.z + h3_ramp(batch.scroll[2u * k]);
    }
    if (batch.scroll[2u * k + 1u].z > 0.0) {
        o.w = o.w + h3_ramp(batch.scroll[2u * k + 1u]);
    }
    return o;
}

// self_illum_intensity, its animation when it moves.
fn h3_intensity() -> f32 {
    return select(batch.illum.x, h3_ramp(batch.anim[4]), batch.anim[4].z > 0.0);
}

// The texture fetch's curve: a stored colour to linear
// (`h3::reference::degamma`).
fn h3_degamma(c: vec3<f32>, curve: f32) -> vec3<f32> {
    if (curve > 1.5) {
        let lo = c / 12.92;
        let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
        return select(hi, lo, c <= vec3<f32>(0.04045));
    }
    if (curve > 0.5) {
        return c * c;
    }
    return c;
}

// The normalized, gamma-2 curve at TONE_WHITE. Other object families
// use its inverse to fog their already shaded colour in linear light.
fn h3_to_screen(exposed: vec3<f32>) -> vec3<f32> {
    return surface_encode(exposed);
}

// The irradiance an object's light probe gives unit `n`, times pi as the
// bundle's evaluator returns it (`h3::reference::probe_irradiance`):
// bands 0 and 1 as stored, band 2 made from the dominant light
// (`I Y2m(d)`, summed by the addition theorem), no dominant cosine.
fn h3_probe_irradiance(sh0: vec4<f32>, sh1: vec4<f32>, sh2: vec4<f32>, sh3: vec4<f32>, n: vec3<f32>) -> vec3<f32> {
    let lum = vec3<f32>(0.212656, 0.715158, 0.0721856);
    let raw = vec3<f32>(-dot(sh3.rgb, lum), -dot(sh1.rgb, lum), dot(sh2.rgb, lum));
    let len2 = dot(raw, raw);
    var d = vec3<f32>(0.0);
    var dom = vec3<f32>(0.0);
    if (len2 > 0.0) {
        d = raw * inverseSqrt(len2);
        dom = vec3<f32>(sh0.w, sh1.w, sh2.w);
    }
    let c = dot(n, d);
    let p2 = 0.5 * (3.0 * c * c - 1.0);
    let band1 = -n.x * sh3.rgb - n.y * sh1.rgb + n.z * sh2.rgb;
    return 0.886227 * sh0.rgb + 1.023328 * band1 + 0.3125 * p2 * dom;
}

struct H3Layer {
    albedo: vec3<f32>,
    alpha: f32,
    // Tangent space: x along the tangent, y the binormal, z the normal.
    normal: vec3<f32>,
};

// self_illumination=plasma (static_per_pixel of a plasma set,
// docs/games/h3/materials.md, "Self-illumination options"): the red of the
// two noise maps, `d = 1 - |a - b|`, three bands `d^thinness` (wide, medium,
// sharp) weighing their colours (each rgb times its alpha), masked by the
// alpha mask map's alpha, times self_illum_intensity. `illum_color` is
// color_medium, `glow_b` color_wide, `glow_c` color_sharp; `glow_p.xyz` the
// thinness of medium, wide and sharp.
fn h3_plasma(noise_a: f32, noise_b: f32, mask: f32) -> vec3<f32> {
    let d = 1.0 - abs(noise_a - noise_b);
    let medium = h3_pow(d, batch.glow_p.x);
    let wide = h3_pow(d, batch.glow_p.y);
    let sharp = h3_pow(d, batch.glow_p.z);
    let c_medium = batch.illum_color.rgb * batch.illum_color.a;
    let c_wide = batch.glow_b.rgb * batch.glow_b.a;
    let c_sharp = batch.glow_c.rgb * batch.glow_c.a;
    return (c_wide * (wide - medium) + c_sharp * sharp + c_medium * (medium - sharp)) * mask * h3_intensity();
}

// self_illumination=scope_blur (the halogram's static_per_pixel,
// docs/games/h3/notes/2026-12-11-halogram-options-evidence.md): the map's
// red and green taken at four taps half a texel off the coordinate (`tfetch
// offset_x/y = +-0.5`), their means `r` and `g`; the glow is `r * color + g *
// (1 - r) * heat_color` times self_illum_intensity. `illum_color` is
// self_illum_color, `glow_b` self_illum_heat_color.
fn h3_scope_blur(uv: vec2<f32>) -> vec3<f32> {
    let half_texel = 0.5 / vec2<f32>(textureDimensions(base_1));
    let curve = batch.base_curve.y;
    var sum = vec2<f32>(0.0);
    for (var k = 0; k < 4; k = k + 1) {
        let sx = select(-1.0, 1.0, (k & 1) != 0);
        let sy = select(-1.0, 1.0, (k & 2) != 0);
        let t = h3_degamma(textureSample(base_1, wrap, uv + half_texel * vec2<f32>(sx, sy)).rgb, curve);
        sum = sum + t.xy;
    }
    let mean = 0.25 * sum;
    return (mean.x * batch.illum_color.rgb + mean.y * (1.0 - mean.x) * batch.glow_b.rgb) * h3_intensity();
}

// self_illumination=3_channel_self_illum: the map's red, green and blue
// each weigh a colour (its rgb times its alpha), times
// self_illum_intensity. `illum_color` is channel_a, `glow_b` channel_b,
// `glow_c` channel_c.
fn h3_three_channel(map: vec3<f32>) -> vec3<f32> {
    let a = map.x * batch.illum_color.a * batch.illum_color.rgb;
    let b = map.y * batch.glow_b.a * batch.glow_b.rgb;
    let c = map.z * batch.glow_c.a * batch.glow_c.rgb;
    return (a + b + c) * h3_intensity();
}

// self_illumination=multilayer_additive (the halogram's static_per_pixel):
// 4 `layers_of_4` samples of the map along the view's offset in the map's
// space, each `depth_darken` times the one before, summed, over the
// layer count, to the power layer_contrast, times self_illum_color and
// self_illum_intensity. The offset per layer is
// (aspect * xs * V.T, ys * V.B) * layer_depth / layers; the map's
// transform `(xs, ys)` and the tangent and binormal are the interpolators
// the shader names r3 and r2.
fn h3_multilayer(v: V) -> vec3<f32> {
    let xf = h3_illum_xform(batch.xforms[3], 0u);
    // warp=from_texture: the coordinates move by the warp map's red and
    // green times the amounts, before the map's transform
    // (`mad r0.zw, uv, c98` for the warp map, then `uv + amount * warp`).
    var warped = v.uv;
    if (batch.warp.x > 0.5) {
        let w = textureSample(base_3, wrap, h3_xform(v.uv, batch.xforms_3[0])).xy;
        warped = v.uv + vec2<f32>(batch.warp.y * w.x, batch.warp.z * w.y);
    }
    let depth = batch.glow_p.x;
    let contrast = batch.glow_p.y;
    let groups = batch.glow_p.z;
    let aspect = batch.glow_p.w;
    let darken = batch.glow_q.x;
    let total = max(4.0 * groups, 1.0);
    let to_eye = normalize(h3_eye.eye.xyz - v.world);
    let shift = vec2<f32>(aspect * xf.x * dot(to_eye, v.tangent), xf.y * dot(to_eye, v.binormal)) * depth / total;
    var uv = h3_xform(warped, xf);
    var weight = 1.0;
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < i32(groups + 0.5); i = i + 1) {
        for (var k = 0; k < 4; k = k + 1) {
            let t = h3_degamma(textureSample(base_1, wrap, uv).rgb, batch.base_curve.y);
            sum = sum + t * weight;
            weight = weight * darken;
            uv = uv - shift;
        }
    }
    let mean = sum / total;
    let layered = vec3<f32>(h3_pow(mean.x, contrast), h3_pow(mean.y, contrast), h3_pow(mean.z, contrast));
    return layered * batch.illum_color.rgb * h3_intensity();
}

// The height map's sample at `p` (already in the height map's space): its
// green channel, `tfetch2D r0._y__, r0.xy, tf4` of the albedo entry point
// (docs/games/h3/materials.md, "Detail bump and parallax").
fn h3_height(p: vec2<f32>) -> f32 {
    return textureSample(base_3, wrap, p).g;
}

// parallax=simple and interpolated: the texture coordinates the albedo
// entry point reads its maps at (`h3::reference::parallax_uv`). With
// `S`, `O` the height map's transform, `k` height_scale and `V` the unit
// vector to the eye, `VT`, `VB`, `VN` its parts along the tangent, binormal
// and normal:
//   p0 = uv * S + O,  s0 = k (h(p0) - 0.5),  offs = s0 (VT, VB)
//   simple:       uv + offs / S
//   interpolated: p1 = p0 + offs,  s1 = k (h(p1) - 0.5)
//                 A = s0 (1 - VN),  B = s1 - s0 VN
//                 same sign: p = p1 + B (VT, VB)
//                 else:      p = p0 + s0 / (s0 + s0 VN - s1) offs
//                 (p - O) / S
fn h3_parallax_uv(v: V) -> vec2<f32> {
    let mode = batch.ext.y;
    if (mode < 0.5) {
        return v.uv;
    }
    let xf = batch.xforms_ext[1];
    let to_eye = normalize(h3_eye.eye.xyz - v.world);
    let vt = dot(to_eye, v.tangent);
    let vb = dot(to_eye, v.binormal);
    let p0 = h3_xform(v.uv, xf);
    let s0 = batch.ext.z * (h3_height(p0) - 0.5);
    let offs = s0 * vec2<f32>(vt, vb);
    if (mode < 1.5) {
        return v.uv + offs / xf.xy;
    }
    let p1 = p0 + offs;
    let s1 = batch.ext.z * (h3_height(p1) - 0.5);
    let vn = dot(to_eye, normalize(v.normal));
    let a = s0 - s0 * vn;
    let b = s1 - s0 * vn;
    var p = p1 + b * vec2<f32>(vt, vb);
    if (sign(a) != sign(b)) {
        let den = s0 * vn - s1 + s0;
        p = p0 + (s0 / den) * offs;
    }
    return (p - xf.zw) / xf.xy;
}

// bump_mapping=detail's tangent-space normal (`h3::reference::
// detail_bump_normal`): the bump and detail bump taps as signed xy, each
// scaled by `rsq(max(|xy|^2, 1))`, the bump's z `sqrt(1 - min(|xy|^2, 1))`
// times its scale, the xys added and the three normalised (the albedo
// entry point's `dp2add`, `min`, `rsq`, `sqrt`, `mad`).
fn h3_detail_normal(bump: vec4<f32>, detail: vec4<f32>) -> vec3<f32> {
    let b = bump.xy * 2.0 - vec2<f32>(1.0);
    let d = detail.xy * 2.0 - vec2<f32>(1.0);
    let bb = dot(b, b);
    let dd = dot(d, d);
    let sb = inverseSqrt(max(bb, 1.0));
    let sd = inverseSqrt(max(dd, 1.0));
    let z = sqrt(1.0 - min(bb, 1.0)) * sb;
    return normalize(vec3<f32>(b * sb + d * sd, z));
}

// One layer's albedo (base times detail, linear) and tangent-space
// normal. The draw mask can skip a layer. The blend texel cannot:
// samples under a per-fragment condition have no implicit derivatives.
fn h3_layer(l: u32, base: vec4<f32>, detail: vec4<f32>, bump: vec4<f32>, extra: vec2<f32>) -> H3Layer {
    var out: H3Layer;
    out.albedo = h3_degamma(base.rgb, batch.base_curve[l]) * h3_degamma(detail.rgb, batch.detail_curve[l]);
    out.alpha = base.a * detail.a;
    out.normal = vec3<f32>(0.0, 0.0, 1.0);
    if (batch.bump[l] > 0.5) {
        var t = bump.xy * 2.0 - vec2<f32>(1.0);
        if (batch.bump[l] > 1.5) {
            // rmtr albedo adds signed XY before dp2add_sat and sqrt.
            t += extra * 2.0 - vec2<f32>(1.0);
        }
        out.normal = vec3<f32>(t, sqrt(clamp(1.0 - dot(t, t), 0.0, 1.0)));
    }
    return out;
}

// The layers' weights (`h3::reference::weights`): the standard family's
// one layer whole; the terrain's blend map's red, green, blue and alpha
// over their sum across the drawn layers, all 0 where that sum is 0.
fn h3_weights(uv: vec2<f32>, mask: u32) -> vec4<f32> {
    if (batch.params.z < 0.5) {
        return vec4<f32>(1.0, 0.0, 0.0, 0.0);
    }
    let b = textureSample(blend_map, wrap, h3_xform(uv, batch.blend_xform));
    let drawn = select(vec4<f32>(0.0), vec4<f32>(1.0), (vec4<u32>(mask) & vec4<u32>(1u, 2u, 4u, 8u)) != vec4<u32>(0u));
    let w = b * drawn;
    let sum = w.x + w.y + w.z + w.w;
    return select(vec4<f32>(0.0), w / sum, sum > 0.0);
}

// The albedo and alpha of the options that mix their detail maps, option
// 5 to 8 (`h3::reference::detail_albedo`; their albedo entry points,
// docs/games/h3/materials.md, "Albedo options and alpha test"); `b` the
// base map, `d1`, `d2`, `d3` the detail maps (the third the overlay or
// detail_map3), colours linear, alphas as stored.
fn h3_detail_albedo(option: f32, b: vec4<f32>, d1: vec4<f32>, d2: vec4<f32>, d3: vec4<f32>) -> vec4<f32> {
    let k = H3_DETAIL_MULTIPLIER;
    let mixed = mix(d1, d2, b.a);
    if (option > 7.5) {
        // three_detail_blend: the base's alpha picks d1 to d2 over its
        // lower half and on to d3 over its upper.
        let lo = mix(d1.rgb, d2.rgb, clamp(2.0 * b.a, 0.0, 1.0));
        return vec4<f32>(b.rgb * k * mix(lo, d3.rgb, clamp(2.0 * b.a - 1.0, 0.0, 1.0)), 1.0);
    }
    if (option > 6.5) {
        // two_detail_black_point: the base's alpha is the black point of
        // the details' alphas' product.
        let a = d1.a * d2.a;
        let half_up = 0.5 * (1.0 + b.a);
        let ramp = clamp((a - b.a) / max(0.5 * (1.0 - b.a), 1e-6), 0.0, 1.0);
        let alpha = half_up * ramp + clamp(a - half_up, 0.0, 1.0);
        return vec4<f32>(b.rgb * k * k * d1.rgb * d2.rgb, alpha);
    }
    if (option > 5.5) {
        // two_detail_overlay: times the overlay and the multiplier again.
        return vec4<f32>(b.rgb * k * k * mixed.rgb * d3.rgb, mixed.a * d3.a);
    }
    // detail_blend.
    return vec4<f32>(b.rgb * k * mixed.rgb, mixed.a);
}

// The source of irradiance is fixed for the entire batch. Object probes
// use static_sh, while the other sources use the lightmap evaluator.
fn h3_irradiance(s0: vec4<f32>, s1: vec4<f32>, s2: vec4<f32>, s3: vec4<f32>, n: vec3<f32>) -> vec3<f32> {
    if (batch.params.y > 2.5) {
        return h3_probe_irradiance(s0, s1, s2, s3, n);
    }
    return xps_lightmap_halo3(s0, s1, s2, s3, n);
}

struct H3Surface {
    normal: vec3f,
    lit: vec3f,
    lamps: vec3f,
    diffuse: vec3f,
};

// Independent of texture gradients so a simple cutout can reject the
// transparent part of a leaf before evaluating any illumination.
struct H3Diffuse {
    sun: H3SunSample,
    colour: vec3f,
    lamps: vec3f,
};

fn h3_diffuse(v: V, albedo: vec3f, coefficient: f32, n: vec3f, geo: vec3f,
              s0: vec4f, s1: vec4f, s2: vec4f, s3: vec4f) -> H3Diffuse {
    let e_retail = h3_irradiance(s0, s1, s2, s3, n);
    let probe = batch.params.y > 2.5;
    // A reflected lobe can face the light even where the diffuse cosine
    // vanishes. Share both live shadow maps across all surface responses.
    let receive = dot(n, xps_sun.light.xyz) > 0.0 || batch.env.w > 0.5 || batch.phong.strength.x > 0.0;
    let sun = h3_sun_sample(s0, s1, s2, s3, v.position, v.world, geo, receive);
    let e = max(h3_sun_irradiance(e_retail, sun, n, probe), vec3f(0.0));
    // The view's dynamic lights (`h3_dynamic_lights`, lights.wgsl): retail's
    // dynamic_light, albedo times the light times the diffuse coefficient.
    let light_add = albedo * coefficient * h3_dynamic_lights(v.world, n, geo);
    let diffuse = albedo * (e / 3.14159265) * coefficient;
    return H3Diffuse(sun, diffuse, light_add);
}

// The generic pass and the opaque BSP entry points share lighting. Literal
// model flags let the latter shed the unused lobes and their cube reads.
fn h3_light_surface(v: V, albedo: vec3f, albedo_alpha: f32, mixed: vec3f,
                    coefficient: f32, w: vec4f, emit: vec3f,
                    environment: bool, phong: bool, cook: bool) -> H3Surface {
    let t = select(vec3<f32>(0.0, 0.0, 1.0), mixed, any(mixed != vec3<f32>(0.0)));
    let n = normalize(t.x * v.tangent + t.y * v.binormal + t.z * normalize(v.normal));
    // Vertex-lit surfaces and probes already carry the four SH rows.
    // For a page or a mean texel, read each layer once with its normal sampler.
    var s0 = v.sh0;
    var s1 = v.sh1;
    var s2 = v.sh2;
    var s3 = v.sh3;
    if (batch.params.y < 1.5) {
        let at = select(vec2<f32>(0.5), v.lightmap_uv, batch.params.y > 0.5);
        s0 = textureSample(sh, clamped, at, 0);
        s1 = textureSample(sh, clamped, at, 1);
        s2 = textureSample(sh, clamped, at, 2);
        s3 = textureSample(sh, clamped, at, 3);
    }
    let geo = normalize(v.normal);
    let probe = batch.params.y > 2.5;
    let lighting = h3_diffuse(v, albedo, coefficient, n, geo, s0, s1, s2, s3);
    let sun = lighting.sun;
    let diffuse = lighting.colour;
    let light_add = lighting.lamps;
    // A terrain's environment map: the SH irradiance along the reflection
    // times the cube (rgb tinted, its alpha a strength), weighted by the
    // layers' environment_specular_contribution and Schlick's Fresnel of
    // the weighted steepness and specular tint
    // (`h3::reference::terrain_environment`). The cube is sampled in
    // uniform control flow.
    let to_eye = normalize(h3_eye.eye.xyz - v.world);
    let refl = reflect(-to_eye, n);
    var env_add = vec3<f32>(0.0);
    if (environment && batch.env.w > 0.5) {
        let cube = textureSample(env_cube, wrap, refl);
        let env_irr = h3_sun_irradiance(h3_irradiance(s0, s1, s2, s3, refl), sun, refl, probe);
        let contribution = dot(w, vec4<f32>(batch.env_k[0].x, batch.env_k[1].x, batch.env_k[2].x, batch.env_k[3].x));
        let steepness = dot(w, vec4<f32>(batch.env_k[0].y, batch.env_k[1].y, batch.env_k[2].y, batch.env_k[3].y));
        let f0 = batch.env_s[0].rgb * w.x + batch.env_s[1].rgb * w.y + batch.env_s[2].rgb * w.z + batch.env_s[3].rgb * w.w;
        let schlick = f0 + (vec3<f32>(1.0) - f0) * h3_pow(1.0 - max(dot(n, to_eye), 0.0), steepness);
        env_add = max(env_irr, vec3<f32>(0.0)) / 3.14159265 * cube.rgb * batch.env.rgb * cube.a * contribution * schlick;
    }
    var lit = diffuse + emit + env_add;
    if (environment && batch.params.x > 0.5) {
        lit += h3_terrain_specular(w, albedo, albedo_alpha, n, to_eye, refl, s0, s1, s2, s3, sun);
    }
    if (phong && batch.phong.strength.x > 0.0 && batch.params.y < 2.5) {
        lit += h3_phong(batch.phong, albedo, albedo_alpha, n, geo, to_eye, s0, s1, s2, s3, v.world, sun);
    }
    if (cook && batch.cook.strength.x > 0.0) {
        lit += h3_cook(batch.cook, albedo, albedo_alpha, n, geo, to_eye, v.sh0, v.sh1, v.sh2, v.sh3, sun);
        if (batch.env_k[1].z > 0.5) {
            // static_sh flips the reflection's Y before the two cube fetches.
            let direction = refl * vec3<f32>(1.0, -1.0, 1.0);
            let lod = 4.0 * batch.cook.strength.y * batch.env_k[0].w;
            let raw_a = textureSampleLevel(env_cube, clamped, direction, lod);
            let raw_b = textureSampleLevel(env_cube_second, clamped, direction, lod);
            let a = vec4<f32>(h3_degamma(raw_a.rgb, batch.env_k[1].x), raw_a.a);
            let b = vec4<f32>(h3_degamma(raw_b.rgb, batch.env_k[1].y), raw_b.a);
            lit += h3_cook_environment(batch.cook, albedo, albedo_alpha, dot(n, to_eye),
                batch.env_k[0].rgb, a, b, v.sh3.w, sun);
        }
    }
    return H3Surface(n, lit, light_add, diffuse);
}

@fragment
fn fs_main(v: V) -> Out {
    let depth = h1_w_depth(v.position);
    // A decal's offset depth (`h1_w_depth`, nearer by the polygon offset);
    // the slope's derivatives taken in uniform control flow.
    let zw = 1.0 / v.position.w;
    let slope = max(abs(dpdx(zw)), abs(dpdy(zw)));
    let decal_zw = floor(clamp(zw - H3_DECAL_OFFSET - H3_DECAL_SLOPE * slope, frame.depth.y, frame.depth.z));
    let decal_depth = clamp(decal_zw / frame.depth.x, 0.0, 1.0);
    let decal = batch.decal.x > 0.5;
    // The albedo maps' coordinates: the surface's, or parallax's offset.
    let uv = h3_parallax_uv(v);
    let base0 = textureSample(base_0, wrap, h3_xform(uv, batch.xforms[0]));
    let detail0 = textureSample(detail_0, wrap, h3_xform(uv, h3_scroll_xform(batch.xforms[1], 0u)));
    let option = batch.albedo_option.x;
    let terrain_mask = select(0u, u32(batch.params.w + 0.5), batch.params.z > 0.5);
    let layer1 = (terrain_mask & 2u) != 0u;
    let layer2 = (terrain_mask & 4u) != 0u;
    let layer3 = (terrain_mask & 8u) != 0u;
    // ext.w names the undrawn triplet that supplies the other layers'
    // detail normals. Keep all three reads for that triplet, including
    // its bump slot even though the triplet itself has no base bump.
    let spare = u32(batch.ext.w);
    var bump0 = vec4<f32>(0.0);
    if (spare == 1u || batch.bump.x > 0.5) {
        bump0 = textureSample(bump_0, wrap, h3_xform(uv, batch.xforms[2]));
    }
    // A standard material reuses the terrain slots for other options.
    // Branch on Batch alone so all implicit derivatives remain available.
    var third = vec4<f32>(0.0);
    // Plasma, two_detail_overlay, three_detail_blend and waterfall.
    let third_detail = option == 6.0 || option == 8.0 || option == 12.0;
    if (spare == 2u || (layer1 && batch.bump.y > 0.5) || batch.illum.z == 3.0 || third_detail) {
        third = textureSample(bump_1, wrap, h3_xform(uv, h3_scroll_xform(batch.xforms[5], 2u)));
    }
    var base1 = vec4<f32>(0.0);
    var detail1 = vec4<f32>(0.0);
    if (spare == 2u || layer1 || batch.illum.z > 0.5) {
        base1 = textureSample(base_1, wrap, h3_xform(v.uv, h3_illum_xform(batch.xforms[3], 0u)));
        detail1 = textureSample(detail_1, wrap, h3_xform(v.uv, h3_illum_xform(batch.xforms[4], 1u)));
    }
    var second = vec4<f32>(0.0);
    if (spare == 3u || layer2 || option > 1.5 || batch.overlay.x > 0.5) {
        second = textureSample(base_2, wrap, h3_xform(uv, h3_scroll_xform(batch.xforms[6], 1u)));
    }
    var alpha_test = vec4<f32>(1.0);
    let overlay_detail = batch.overlay.x > 0.5 && batch.overlay.x < 2.5;
    if (spare == 3u || layer2 || batch.albedo_option.y > 0.5 || overlay_detail) {
        alpha_test = textureSample(detail_2, wrap, h3_xform(uv, batch.xforms[7]));
    }
    // The terrain bump, alpha-test multiplier and overlay use one slot.
    var multiply = vec4<f32>(1.0);
    if (spare == 3u || (layer2 && batch.bump.z > 0.5) || batch.albedo_option.y > 0.5 || batch.overlay.x == 2.0) {
        multiply = textureSample(bump_2, wrap, h3_xform(uv, batch.xforms[8]));
    }

    var base3 = vec4<f32>(0.0);
    var detail3 = vec4<f32>(0.0);
    var bump3 = vec4<f32>(0.0);
    if (spare == 4u || layer3) {
        base3 = textureSample(base_3, wrap, h3_xform(uv, batch.xforms_3[0]));
        detail3 = textureSample(detail_3, wrap, h3_xform(uv, batch.xforms_3[1]));
        if (spare == 4u || batch.bump.w > 0.5) {
            bump3 = textureSample(bump_3, wrap, h3_xform(uv, batch.xforms_3[2]));
        }
    }
    // Map the spare triplet's XY pairs in channel order, skipping itself.
    var extra: mat4x2<f32>;
    let zero = vec2<f32>(0.0);
    switch spare {
        case 1u: { extra = mat4x2<f32>(zero, base0.xy, detail0.xy, bump0.xy); }
        case 2u: { extra = mat4x2<f32>(base1.xy, zero, detail1.xy, third.xy); }
        case 3u: { extra = mat4x2<f32>(second.xy, alpha_test.xy, zero, multiply.xy); }
        case 4u: { extra = mat4x2<f32>(base3.xy, detail3.xy, bump3.xy, zero); }
        default: {}
    }
    var l0 = h3_layer(0u, base0, detail0, bump0, extra[0]);
    if (batch.ext.x > 0.5 && batch.bump[0] > 0.5) {
        l0.normal = h3_detail_normal(bump0, textureSample(bump_3, wrap, h3_xform(uv, batch.xforms_ext[0])));
    }
    var l1: H3Layer;
    if (layer1 || batch.illum.z > 0.5) {
        l1 = h3_layer(1u, base1, detail1, third, extra[1]);
    }
    var l2: H3Layer;
    if (layer2) {
        l2 = h3_layer(2u, second, alpha_test, multiply, extra[2]);
    }
    var l3: H3Layer;
    if (layer3) {
        l3 = h3_layer(3u, base3, detail3, bump3, extra[3]);
    }
    let w = h3_weights(uv, terrain_mask);
    let mixed_albedo = l0.albedo * w.x + l1.albedo * w.y + l2.albedo * w.z + l3.albedo * w.w;
    // The albedo options (`h3::reference::albedo`).
    let second_linear = h3_degamma(second.rgb, batch.base_curve[2]);
    let k = second_linear;
    let tint = (k.x * batch.albedo_color.rgb / batch.neutral_gray.rgb + vec3<f32>(1.0 - k.x))
        * (k.y * batch.mask_color2.rgb / batch.neutral_gray.rgb + vec3<f32>(1.0 - k.y))
        * (k.z * batch.mask_color3.rgb / batch.neutral_gray.rgb + vec3<f32>(1.0 - k.z));
    var albedo = mixed_albedo * H3_DETAIL_MULTIPLIER * batch.albedo_color.rgb;
    // The detail-mixing options (`h3::reference::detail_albedo`): base,
    // detail, detail_map2 and the third map, linear, alphas as stored.
    let base_lin = vec4<f32>(h3_degamma(base0.rgb, batch.base_curve[0]), base0.a);
    let d1_lin = vec4<f32>(h3_degamma(detail0.rgb, batch.detail_curve[0]), detail0.a);
    let d2_lin = vec4<f32>(second_linear, second.a);
    let d3_lin = vec4<f32>(h3_degamma(third.rgb, batch.base_curve.w), third.a);
    var detailed = vec4<f32>(0.0);
    // The change colour options' terms: the map's red, green, blue
    // (through its curve) and alpha (linear) mixing in the primary to
    // quaternary colours (`h3::reference::albedo`).
    let cc = batch.change_colors;
    let primary = k.x * cc[0].rgb + vec3<f32>(1.0 - k.x);
    let secondary = k.y * cc[1].rgb + vec3<f32>(1.0 - k.y);
    if (option > 11.5) {
        // albedo=waterfall: the mask, the three layers' product, no
        // albedo_color or detail multiplier (`h3::reference::waterfall`).
        albedo = base_lin.rgb * d1_lin.rgb * d2_lin.rgb * d3_lin.rgb;
    } else if (option > 8.5) {
        let tertiary = k.z * cc[2].rgb + vec3<f32>(1.0 - k.z);
        let quaternary = second.a * cc[3].rgb + vec3<f32>(1.0 - second.a);
        albedo = l0.albedo * H3_DETAIL_MULTIPLIER * primary * secondary * tertiary * quaternary;
    } else if (option > 4.5) {
        detailed = h3_detail_albedo(option, base_lin, d1_lin, d2_lin, d3_lin);
        albedo = detailed.rgb;
    } else if (option > 3.5) {
        albedo = l0.albedo * H3_DETAIL_MULTIPLIER * primary * secondary;
    } else if (option > 2.5) {
        albedo = l0.albedo * H3_DETAIL_MULTIPLIER * tint;
    } else if (option > 1.5) {
        albedo = l0.albedo * second_linear * H3_DETAIL_MULTIPLIER * H3_DETAIL_MULTIPLIER;
    } else if (option > 0.5) {
        albedo = batch.albedo_color.rgb;
    }
    // A decal's albedo (`h3::reference::decal_albedo`): `diffuse_only`'s
    // base map, linear, times the tint, no detail map; 10 change_color's
    // three change colours mixed in by the change colour map (the second
    // map); 11 tinting=fully_modulated's tint, lerped toward white by the
    // base's length over sqrt 3, times the intensity (mask_color2.x).
    if (decal) {
        if (option > 10.5) {
            let len = length(base_lin.rgb) * 0.57735026;
            albedo = base_lin.rgb * mix(batch.albedo_color.rgb, vec3<f32>(1.0), len) * batch.mask_color2.x;
        } else if (option > 9.5) {
            let tertiary = k.z * cc[2].rgb + vec3<f32>(1.0 - k.z);
            albedo = primary * secondary * tertiary;
        } else {
            albedo = base_lin.rgb * batch.albedo_color.rgb;
        }
    }
    let coefficient = dot(w, batch.diffuse);
    let mixed = l0.normal * w.x + l1.normal * w.y + l2.normal * w.z + l3.normal * w.w;
    // static_per_pixel's self-illumination, added before the exposure
    // (`h3::reference::self_illumination`); layer 1's samples are its maps.
    var emit = l1.albedo * batch.illum.y * batch.illum_color.rgb * h3_intensity() * h3_camera.y * min(batch.illum.z, 1.0);
    if (batch.illum.z > 1.5 && batch.illum.z < 2.5) {
        // self_illum_times_diffuse: the map times the albedo where its
        // green is under 0.9, the colour mixed toward the primary.
        let si = h3_degamma(base1.rgb, batch.base_curve[1]);
        let over = max(10.0 * si.g - 9.0, 0.0);
        let glow_tint = mix(batch.illum_color.rgb, cc[0].rgb, batch.illum.w);
        emit = si * mix(albedo, vec3<f32>(1.0), over) * glow_tint * h3_intensity() * h3_camera.y;
    }
    if (batch.illum.z > 2.5 && batch.illum.z < 5.5) {
        // The options with maths of their own (h3_plasma, h3_three_channel,
        // h3_multilayer), added as the glow is, times the exposure.
        var glow = vec3<f32>(0.0);
        if (batch.illum.z < 3.5) {
            let noise_a = h3_degamma(base1.rgb, batch.base_curve.y).x;
            let noise_b = h3_degamma(detail1.rgb, batch.detail_curve.y).x;
            // A packed Y8/R8 mask has opaque alpha. Its coverage is in red.
            let mask = select(third.a, third.r, batch.glow_p.w > 0.5);
            glow = h3_plasma(noise_a, noise_b, mask);
        } else if (batch.illum.z < 4.5) {
            glow = h3_three_channel(h3_degamma(base1.rgb, batch.base_curve.y));
        } else {
            glow = h3_multilayer(v);
        }
        emit = glow * h3_camera.y;
    }
    if (batch.illum.z > 5.5 && batch.illum.z < 6.5) {
        // simple_with_alpha_mask: the map's colour times its alpha and the
        // colour's alpha (`mul r1, tex, c235`, `mulsc c99.x, r1.w`).
        emit = emit * base1.a * batch.illum_color.a;
    }
    if (batch.illum.z > 6.5 && batch.illum.z < 7.5) {
        // meter: the map's red at 0.5 or more draws the colour on where
        // meter_value reaches the alpha, the colour off elsewhere
        // (`sge r0.w, tex.x, 0.5`, `sge r0.x, meter_value, tex.w`, `cndgt`).
        let shape = select(0.0, 1.0, base1.r >= 0.5);
        let on = batch.glow_p.x >= base1.a;
        let tint = select(batch.glow_b.rgb, batch.illum_color.rgb, on);
        emit = tint * shape * h3_camera.y;
    }
    if (batch.illum.z > 8.5) {
        // self_illumination=scope_blur, times g_alt_exposure.
        emit = h3_scope_blur(h3_xform(v.uv, h3_illum_xform(batch.xforms[3], 0u))) * h3_camera.y;
    }
    if (batch.illum.z > 7.5 && batch.illum.z < 8.5) {
        // self_illumination=from_diffuse: the albedo entry point's colour
        // times self_illum_color and self_illum_intensity
        // (`h3::reference::from_diffuse`).
        emit = albedo * batch.illum_color.rgb * h3_intensity() * h3_camera.y;
    }
    if (batch.overlay.x > 0.5) {
        // The single-map options use the tinted overlay directly. The
        // detail multiplier belongs only to the two detail options.
        let overlay = h3_degamma(second.rgb, batch.base_curve[2]) * batch.overlay_tint.rgb * batch.overlay.y;
        if (batch.overlay.x > 3.5) {
            // editor_gizmo, static_per_pixel 17, 21, 25: add after the
            // glow's alternate exposure and before edge fade.
            emit += overlay;
        } else if (batch.overlay.x > 2.5) {
            emit *= overlay;
        } else {
            if (batch.overlay.x > 1.5) {
                emit *= h3_degamma(multiply.rgb, batch.overlay.w);
            }
            emit += overlay * h3_degamma(alpha_test.rgb, batch.detail_curve[2]) * H3_DETAIL_MULTIPLIER;
        }
    }
    // The blended arms (`h3::reference::blended`): the albedo entry
    // point's alpha (base.a * detail.a * albedo_color.a), glass's alpha
    // and the halogram's edge fade.
    let mode = batch.albedo_option.z;
    // A decal's change_color takes the change colour map's alpha.
    let coverage = select(l0.alpha * batch.albedo_color.a,
        dot(w, vec4f(l0.alpha, l1.alpha, l2.alpha, l3.alpha)), batch.params.z > 0.5);
    let own_alpha = select(coverage, second.a, decal && option > 9.5 && option < 10.5);
    // albedo=waterfall's alpha: the layers' alphas times the frothy
    // weight, the mask's alpha times the base weight, and the bias, in
    // mask_color2.xyz.
    let waterfall_alpha = clamp((d1_lin.a + d2_lin.a + d3_lin.a) * batch.mask_color2.x + base0.a * batch.mask_color2.y + batch.mask_color2.z, 0.0, 1.0);
    let albedo_alpha = select(select(own_alpha, detailed.a, option > 4.5 && option < 8.5), waterfall_alpha, option > 11.5);
    let to_eye = normalize(h3_eye.eye.xyz - v.world);
    let surface = h3_light_surface(v, albedo, albedo_alpha, mixed, coefficient, w, emit, true, true, true);
    var lit = surface.lit;
    var light_add = surface.lamps;
    let diffuse = surface.diffuse;
    if (batch.illum.z > 6.5 && batch.illum.z < 7.5) {
        // The meter is unlit (material_model=none): its glow alone.
        lit = emit;
        light_add = vec3<f32>(0.0);
    }
    // vertex_color_lighting (a part with a colour stream, the sky's):
    // the albedo times the vertex colour, no 1/pi and no diffuse
    // coefficient, plus the self-illumination
    // (`h3::reference::vertex_colour_lit`).
    if (v.colour.a > 0.5) {
        lit = albedo * v.colour.rgb + emit;
        light_add = vec3<f32>(0.0);
    }
    var alpha = select(1.0, albedo_alpha, mode > 0.5);
    if (batch.glass.w > 0.5) {
        // static_per_pixel: the diffuse times the albedo's alpha; alpha
        // saturate(albedo.a + bias + coef + (1 - coef) (1 - N.V)^steepness).
        let f = batch.glass.x + (1.0 - batch.glass.x) * h3_pow(1.0 - max(dot(surface.normal, to_eye), 0.0), batch.glass.y);
        alpha = clamp(albedo_alpha + batch.glass.z + f, 0.0, 1.0);
        lit = diffuse * albedo_alpha;
        light_add = light_add * albedo_alpha;
    }
    if (batch.albedo_option.w > 0.5) {
        // The halogram's static_per_pixel: the glow alone, times
        // lerp(edge tint, centre tint, |N.V|^power). Alpha blending
        // needs coverage from the albedo, including its animated detail.
        let nv = abs(dot(normalize(v.normal), to_eye));
        let fade = mix(batch.edge_tint.rgb, batch.center_tint.rgb, h3_pow(nv, batch.edge_tint.w));
        lit = emit * select(vec3<f32>(1.0), fade, batch.center_tint.w > 0.5);
        alpha = select(0.0, albedo_alpha, mode == 3.0);
        light_add = vec3<f32>(0.0);
    }
    // The atmosphere: `lit * extinction + inscatter`, before the exposure
    // (`mad r0.xyz, r0, r6, r7`; `h3::reference::fogged`); the halogram's
    // static_per_pixel multiplies by the extinction alone (`r6`).
    // An additive material (blend mode 1) takes the extinction alone, as
    // the halogram does: its blend adds the colour whatever the texel's
    // alpha, so an added inscatter would light the whole card, its clear
    // texels too, as a pale rectangle
    // (`h3::reference::fogged_for`, docs/games/h3/materials.md, "The atmosphere").
    let additive = mode > 0.5 && mode < 1.5;
    let halogram_blended = batch.albedo_option.w > 0.5 && mode > 0.5;
    // The forward simple lights join static_sh and static_per_pixel
    // before their common fog mad (docs/games/h3/dynamic-lighting.md).
    lit = h3_surface_radiance(lit, light_add, h3_camera.x, v.extinction, v.inscatter, halogram_blended || additive);
    // pre_multiplied_alpha scales the colour by its alpha before the
    // exposure.
    if (mode > 4.5 && mode < 5.5) {
        lit = lit * alpha;
    }
    var colour = h3_to_screen(lit * h3_camera.x);
    // Additive world plasma adds RGB directly, including its diffuse
    // base. Fade the complete contribution. Object probes use params.y=3.
    if (additive && batch.illum.z == 3.0 && batch.params.y < 2.5) {
        colour *= h3_plasma_visibility(h3_eye.eye.xyz - v.world, v.normal);
    }
    // alpha_test=simple: the map's alpha against the state's reference,
    // after every sample (derivatives stay uniform).
    if (batch.albedo_option.y > 0.5 && alpha_test.a * multiply.a < H3_ALPHA_REFERENCE) {
        discard;
    }
    if (decal) {
        // Faded out over the decs' distance range; multiply and
        // double_multiply blend the frame by the albedo itself, taken to
        // the frame's gamma 2 (docs/games/h3/decals.md, "Drawing").
        let fade = clamp((batch.decal.z - length(h3_eye.eye.xyz - v.world)) / max(batch.decal.z - batch.decal.y, 1e-4), 0.0, 1.0);
        alpha = alpha * fade;
        if (mode > 1.5 && mode < 2.5) {
            colour = mix(vec3<f32>(1.0), sqrt(clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0))), fade);
        } else if (mode > 3.5 && mode < 4.5) {
            colour = 0.5 * mix(vec3<f32>(1.0), sqrt(clamp(2.0 * albedo, vec3<f32>(0.0), vec3<f32>(2.0))), fade);
        } else if (mode < 2.5 || (mode > 4.5 && mode < 5.5)) {
            // additive and pre_multiplied_alpha add the colour itself.
            colour = colour * fade;
        }
        return Out(vec4<f32>(colour, alpha), decal_depth);
    }
    // The sky model includes solid horizons. They write real depth and
    // miss the fullscreen sky tint below SKY_DEPTH. Apply the low sky's
    // multiplier to their exposed colour, including the baked inscatter.
    // A blended card keeps the depth behind it. The dome receives its
    // directional tint later. All non-sky views have a zero cutoff.
    if (mode == 0.0 && depth < frame.fog_colour.w) {
        colour *= frame.fog_colour.rgb;
    }
    return Out(vec4<f32>(colour, alpha), depth);
}
