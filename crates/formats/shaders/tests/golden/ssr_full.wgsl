// ---- cubemap
struct XboxVaryings {
    @builtin(position) @invariant position: vec4f,
    @location(0) d0: vec4f,
    @location(1) d1: vec4f,
    @location(2) b0: vec4f,
    @location(3) b1: vec4f,
    @location(4) t0: vec4f,
    @location(5) t1: vec4f,
    @location(6) t2: vec4f,
    @location(7) t3: vec4f,
    @location(8) fog: f32,
}

struct XpsUniforms {
    // Combiner constants per stage; index 8 is the final combiner's.
    c0: array<vec4f, 9>,
    c1: array<vec4f, 9>,
    fog_color: vec4f,
    // The NV2A fog unit (psh::fog): x: 0 = off, 1 linear, 2 exp, 3 exp2,
    // 4..6 the same on |coordinate|; y: bias, z: scale (SET_FOG_PARAMS).
    fog: vec4f,
    // D3DTSS_BUMPENVMAT00, 01, 10, 11 per stage.
    bump_mat: array<vec4f, 4>,
    // x: D3DTSS_BUMPENVLSCALE, y: D3DTSS_BUMPENVLOFFSET per stage.
    bump_lum: array<vec4f, 4>,
    // xy multiplies 2D coordinates (texel-addressed linear textures).
    tex_scale: array<vec4f, 4>,
    // Eye vector for DOT_RFLCT_SPEC_CONST.
    eye: vec4f,
    // x: alpha reference, 0..255. y: 1 where the lightmap fetch is bicubic
    // (PixelOptions::bicubic).
    alpha_ref: vec4f,
    // The texture unit's border value per stage (PixelOptions::border).
    border: array<vec4f, 4>,
    lod_bias: vec4f,
    stipple: array<vec4u, 8>,
    // W-buffering (PixelOptions::w_buffer): x the depth full scale, y the
    // polygon offset in depth units, z its slope factor, w 1 for an
    // integer depth format (the stored w is truncated, as the NV2A does).
    depth: vec4f,
    // x, y: the range the stored w is clamped to (CLIP_MIN, CLIP_MAX).
    depth_range: vec2f,
    stipple_scale: vec2u,
}
@group(0) @binding(1) var<uniform> xps: XpsUniforms;

struct XpsInputs {
    d0: vec4f, d1: vec4f, b0: vec4f, b1: vec4f,
    t0: vec4f, t1: vec4f, t2: vec4f, t3: vec4f,
    fog: f32,
    front: bool,
}
struct XpsResult { color: vec4f, kill: bool, }

// Dot-product input mappings, for unsigned 8-bit texture data.
fn xps_sign_d3d(x: vec3f) -> vec3f { return (x * 255.0 - 128.0) / 127.0; }
fn xps_sign_gl(x: vec3f) -> vec3f {
    let b = x * 255.0;
    return select((b + 0.5) / 127.5, (b - 255.5) / 127.5, b >= vec3f(128.0));
}
fn xps_sign_nv(x: vec3f) -> vec3f {
    let b = x * 255.0;
    return select(b / 127.0, (b - 256.0) / 127.0, b >= vec3f(128.0));
}
// COLORSIGN channels: the host texture holds the signed byte s as s + 128
// (so filtering is linear in s); the texture unit delivers 2s/255.
fn xps_signed(v: vec4f, m: vec4<bool>) -> vec4f {
    return select(v, max(2.0 * v - 256.0 / 255.0, vec4f(-1.0)), m);
}
// Outside [0, 1] on one of the axes in m (PixelOptions::border).
fn xps_outside(c: vec3f, m: vec3<bool>) -> bool {
    return any(m & ((c < vec3f(0.0)) | (c > vec3f(1.0))));
}
fn xps_mux_lsb(a: f32) -> bool { return (u32(a * 255.0) & 1u) == 1u; }

fn xps_fog_special(code: u32) -> f32 {
    return select(1.0, 0.0, code == 3u || code == 5u || code == 6u);
}
fn xps_fog_factor(coord: f32) -> f32 {
    let code = u32(xps.fog.x);
    let bias = xps.fog.y;
    let scale = xps.fog.z;
    if (code == 0u) { return 1.0; }
    if ((bitcast<u32>(coord) & 0x7fffffffu) == 0x7f800000u) { return xps_fog_special(code); }
    let d = select(coord, abs(coord), code >= 4u);
    var f = 1.0;
    if (code == 1u || code == 4u) { f = bias + scale * d - 1.0; }
    if (code == 2u || code == 5u) { f = bias + exp2(16.0 * scale * d) - 1.5; }
    if (code == 3u || code == 6u) { let s = scale * d; f = bias + exp2(-32.0 * s * s) - 1.5; }
    if ((bitcast<u32>(f) & 0x7fffffffu) > 0x7f800000u) { return xps_fog_special(code); }
    return clamp(f, 0.0, 1.0);
}

fn xps_hilo(c: vec4f) -> vec2f {
    let b = round(clamp(c, vec4f(0.0), vec4f(1.0)) * 255.0);
    return vec2f(b.a * 256.0 + b.r, b.g * 256.0 + b.b);
}
fn xps_hilo_twos(h: vec2f) -> vec2f { return select(h, h - 65536.0, h >= vec2f(32768.0)); }
fn xps_hemisphere(v: vec2f) -> vec3f { return vec3f(v, sqrt(max(1.0 - dot(v, v), 0.0))); }
fn xps_hilo_1(c: vec4f) -> vec3f { return vec3f(xps_hilo(c) / 65535.0, 1.0); }
fn xps_hilo_hemi_d3d(c: vec4f) -> vec3f { return xps_hemisphere((xps_hilo(c) - 32768.0) / 32767.0); }
fn xps_hilo_hemi_gl(c: vec4f) -> vec3f { return xps_hemisphere((2.0 * xps_hilo_twos(xps_hilo(c)) + 1.0) / 65535.0); }
fn xps_hilo_hemi_nv(c: vec4f) -> vec3f { return xps_hemisphere(xps_hilo_twos(xps_hilo(c)) / 32767.0); }
@group(1) @binding(0) var xps_tex0: texture_cube<f32>;
@group(1) @binding(1) var xps_samp0: sampler;

struct XpsSsr {
    basis: array<vec4f, 3>,
    proj: vec4f,
    rect: vec4f,
    march: vec4f,
    reach: vec4f,
    centre: vec4f,
}
@group(2) @binding(0) var xps_ssr_colour: texture_2d<f32>;
@group(2) @binding(1) var xps_ssr_depth: texture_depth_2d;
@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;

fn xps_ssr_pixel(p: vec3f) -> vec2f {
    let ndc = vec2f(p.x / (p.z * xps_ssr.proj.x), p.y / (p.z * xps_ssr.proj.y)) - xps_ssr.centre.xy;
    return vec2f(
        xps_ssr.rect.x + (ndc.x * 0.5 + 0.5) * xps_ssr.rect.z,
        xps_ssr.rect.y + (0.5 - ndc.y * 0.5) * xps_ssr.rect.w);
}

// The view-space depth the copy holds under pixel `s`; a far texel is far.
fn xps_ssr_scene(s: vec2f) -> f32 {
    let size = vec2i(textureDimensions(xps_ssr_depth, 0));
    let at = clamp(vec2i(floor(s)), vec2i(0), size - 1);
    return textureLoad(xps_ssr_depth, at, 0) * xps_ssr.proj.z;
}

// The fragment's view-space depth, in the units of the depth copy's
// texels times `proj.z`. The clip w of a W-buffered pass is the depth in
// W-buffer units (depth * zs / far, `zs` the depth full scale
// `xps.depth.x`), `@builtin(position).w` its reciprocal; the copy holds
// w / zs, so the depth is w / zs * far, as `xps_ssr_scene` reads it.
fn xps_ssr_frag_depth() -> f32 {
    let w = 1.0 / xps_frag.w;
    let zs = xps.depth.x;
    return select(w, w / zs * xps_ssr.proj.z, zs > 0.0);
}

// The ray `r` marched through the copies: rgb the colour where it meets a
// surface, a the weight of the hit (0 on a miss).
fn xps_ssr_trace(r: vec3f) -> vec4f {
    if (xps_ssr.march.x < 1.0) { return vec4f(0.0); }
    let rect = xps_ssr.rect;
    let w0 = xps_ssr_frag_depth();
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let c = ndc + xps_ssr.centre.xy;
    let p0 = vec3f(c.x * xps_ssr.proj.x * w0, c.y * xps_ssr.proj.y * w0, w0);
    var d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
    let len = length(d);
    if (len < 1e-5 || w0 <= xps_ssr.proj.w) { return vec4f(0.0); }
    d = d / len;
    var reach = xps_ssr.reach.x;
    if (d.z < 0.0) { reach = min(reach, (p0.z - xps_ssr.proj.w) / -d.z); }
    if (reach <= 0.0) { return vec4f(0.0); }
    let p1 = p0 + d * reach;
    let s0 = xps_frag.xy;
    let s1 = xps_ssr_pixel(p1);
    let k0 = 1.0 / p0.z;
    let k1 = 1.0 / p1.z;
    let span = s1 - s0;
    let stride = xps_ssr.march.z;
    // The part of the ray the viewport holds, as a fraction of the segment.
    let far_edge = select(rect.xy, rect.xy + rect.zw, span >= vec2f(0.0));
    let leave = (far_edge - s0) / select(span, vec2f(1.0), abs(span) < vec2f(1e-6));
    let tmax = min(1.0, min(select(leave.x, 1.0, abs(span.x) < 1e-6), select(leave.y, 1.0, abs(span.y) < 1e-6)));
    let count = clamp(ceil(max(abs(span.x), abs(span.y)) * tmax / stride), 1.0, xps_ssr.march.x);
    let thickness = xps_ssr.march.w;
    // What the steps share, once: the depth copy's last texel, the
    // viewport's far edges, the `1/z` slope and the depth full scale.
    let px_max = vec2i(textureDimensions(xps_ssr_depth, 0)) - 1;
    let rect_hi = rect.xy + rect.zw;
    let dk = k1 - k0;
    let depth_k = xps_ssr.proj.z;
    var lo = 0.0;
    var front = true;
    var z_prev = p0.z;
    // The walk is pipelined: the copy's texel under the next step is
    // loaded before this step's test reads the one in hand, so a step's
    // test does not wait on its own load. Every step's `t`, `s`, `z` and
    // texel are the ones the unpipelined walk computed; a load past the
    // viewport is clamped to the copy and unread, the walk returns first.
    var t = tmax * 1.0 / count;
    var s = s0 + span * t;
    var seen = textureLoad(xps_ssr_depth, clamp(vec2i(floor(s)), vec2i(0), px_max), 0) * depth_k;
    for (var i = 1.0; i <= count; i += 1.0) {
        if (s.x < rect.x || s.y < rect.y || s.x >= rect_hi.x || s.y >= rect_hi.y) {
            return vec4f(0.0);
        }
        let t_next = tmax * (i + 1.0) / count;
        let s_next = s0 + span * t_next;
        let seen_next = textureLoad(xps_ssr_depth, clamp(vec2i(floor(select(s_next, s, i >= count))), vec2i(0), px_max), 0) * depth_k;
        let z = 1.0 / (k0 + dk * t);
        let behind = z - seen;
        // A ray that was in front of the surface and is now behind it
        // crossed it within the step; one already behind it hits only a
        // surface it is close to.
        let reach_behind = select(thickness, max(thickness, abs(z - z_prev)), front);
        if (behind > 0.01 + 0.001 * z && behind < reach_behind) {
            var a = lo;
            var b = t;
            for (var j = 0.0; j < xps_ssr.march.y; j += 1.0) {
                let m = 0.5 * (a + b);
                let zm = 1.0 / (k0 + dk * m);
                if (zm - xps_ssr_scene(s0 + span * m) > 0.0) { b = m; } else { a = m; }
            }
            let hit = s0 + span * b;
            let edge = min(min(hit.x - rect.x, rect.x + rect.z - hit.x), min(hit.y - rect.y, rect.y + rect.w - hit.y));
            let size = vec2i(textureDimensions(xps_ssr_colour, 0));
            let c = textureLoad(xps_ssr_colour, clamp(vec2i(floor(hit)), vec2i(0), size - 1), 0);
            return vec4f(c.rgb, clamp(edge / max(xps_ssr.reach.y, 1.0), 0.0, 1.0));
        }
        front = behind <= 0.0;
        if (front) { lo = t; }
        z_prev = z;
        t = t_next;
        s = s_next;
        seen = seen_next;
    }
    return vec4f(0.0);
}

// The Fresnel term (Schlick, F0 a quarter, for a boost that reads from the
// front too) of the surface the reflection `r` came off. The surface's
// normal lies along `i - R` (`i` the unit view ray, `R` the unit
// reflection, both in view space), so cos(angle to the eye) is
// sqrt((1 - R.i) / 2) and no normal is needed.
fn xps_ssr_fresnel(r: vec3f) -> f32 {
    let rect = xps_ssr.rect;
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let c = ndc + xps_ssr.centre.xy;
    let i = normalize(vec3f(c.x * xps_ssr.proj.x, c.y * xps_ssr.proj.y, 1.0));
    let d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
    let rr = d / max(length(d), 1e-5);
    let cos_t = sqrt(clamp((1.0 - dot(rr, i)) * 0.5, 0.0, 1.0));
    let m = 1.0 - cos_t;
    let m2 = m * m;
    return 0.25 + 0.75 * m2 * m2 * m;
}

// The cube's colour, or the march's where it hit: the fetch's result.
// Glamour's glass boost (`reach.z`, 0 is retail) scales it by its Fresnel.
fn xps_ssr_fetch(cube: vec4f, r: vec3f) -> vec4f {
    let h = xps_ssr_trace(r);
    var c = mix(cube.rgb, h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, cube.a);
}
var<private> xps_frag: vec4f;

fn xps_program(i: XpsInputs) -> XpsResult {
    var kill = false;
    var v0 = clamp(i.d0, vec4f(0.0), vec4f(1.0));
    var v1 = clamp(i.d1, vec4f(0.0), vec4f(1.0));
    let fogr = vec4f(xps.fog_color.rgb, xps_fog_factor(i.fog));
    var t0 = vec4f(0.0, 0.0, 0.0, 1.0);
    var t1 = t0;
    var t2 = t0;
    var t3 = t0;
    var dot1 = 0.0;
    var dot2 = 0.0;
    var dot3 = 0.0;
    // texture stage 0: cubemap
    t0 = xps_ssr_fetch(textureSampleBias(xps_tex0, xps_samp0, i.t0.xyz, clamp(xps.lod_bias[0], -16.0, 15.99)), i.t0.xyz);
    // texture stage 1: none
    // texture stage 2: none
    // texture stage 3: none
    var r0 = vec4f(0.0, 0.0, 0.0, t0.a);
    var r1 = vec4f(0.0);
    // final combiner
    var color: vec4f;
    {
        let fc_sum = vec4f(clamp(v1.rgb, vec3f(0.0), vec3f(1.0)) + clamp(r0.rgb, vec3f(0.0), vec3f(1.0)), 0.0);
        let fc_prod = vec4f(max(vec4f(0.0).rgb, vec3f(0.0)) * max(vec4f(0.0).rgb, vec3f(0.0)), 0.0);
        let a = max(vec4f(0.0).rgb, vec3f(0.0));
        let b = max(vec4f(0.0).rgb, vec3f(0.0));
        let c = max(vec4f(0.0).rgb, vec3f(0.0));
        let d = max(t0.rgb, vec3f(0.0));
        color = vec4f(clamp(a * b + (1.0 - a) * c + d, vec3f(0.0), vec3f(1.0)), clamp(max(t0.a, f32(0.0)), 0.0, 1.0));
    }
    return XpsResult(color, kill);
}

@fragment
fn fs_main(v: XboxVaryings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    xps_frag = v.position;
    let r = xps_program(XpsInputs(v.d0, v.d1, v.b0, v.b1, v.t0, v.t1, v.t2, v.t3, v.fog, front));
    return r.color;
}

// ---- project3d on a cube
struct XboxVaryings {
    @builtin(position) @invariant position: vec4f,
    @location(0) d0: vec4f,
    @location(1) d1: vec4f,
    @location(2) b0: vec4f,
    @location(3) b1: vec4f,
    @location(4) t0: vec4f,
    @location(5) t1: vec4f,
    @location(6) t2: vec4f,
    @location(7) t3: vec4f,
    @location(8) fog: f32,
}

struct XpsUniforms {
    // Combiner constants per stage; index 8 is the final combiner's.
    c0: array<vec4f, 9>,
    c1: array<vec4f, 9>,
    fog_color: vec4f,
    // The NV2A fog unit (psh::fog): x: 0 = off, 1 linear, 2 exp, 3 exp2,
    // 4..6 the same on |coordinate|; y: bias, z: scale (SET_FOG_PARAMS).
    fog: vec4f,
    // D3DTSS_BUMPENVMAT00, 01, 10, 11 per stage.
    bump_mat: array<vec4f, 4>,
    // x: D3DTSS_BUMPENVLSCALE, y: D3DTSS_BUMPENVLOFFSET per stage.
    bump_lum: array<vec4f, 4>,
    // xy multiplies 2D coordinates (texel-addressed linear textures).
    tex_scale: array<vec4f, 4>,
    // Eye vector for DOT_RFLCT_SPEC_CONST.
    eye: vec4f,
    // x: alpha reference, 0..255. y: 1 where the lightmap fetch is bicubic
    // (PixelOptions::bicubic).
    alpha_ref: vec4f,
    // The texture unit's border value per stage (PixelOptions::border).
    border: array<vec4f, 4>,
    lod_bias: vec4f,
    stipple: array<vec4u, 8>,
    // W-buffering (PixelOptions::w_buffer): x the depth full scale, y the
    // polygon offset in depth units, z its slope factor, w 1 for an
    // integer depth format (the stored w is truncated, as the NV2A does).
    depth: vec4f,
    // x, y: the range the stored w is clamped to (CLIP_MIN, CLIP_MAX).
    depth_range: vec2f,
    stipple_scale: vec2u,
}
@group(0) @binding(1) var<uniform> xps: XpsUniforms;

struct XpsInputs {
    d0: vec4f, d1: vec4f, b0: vec4f, b1: vec4f,
    t0: vec4f, t1: vec4f, t2: vec4f, t3: vec4f,
    fog: f32,
    front: bool,
}
struct XpsResult { color: vec4f, kill: bool, }

// Dot-product input mappings, for unsigned 8-bit texture data.
fn xps_sign_d3d(x: vec3f) -> vec3f { return (x * 255.0 - 128.0) / 127.0; }
fn xps_sign_gl(x: vec3f) -> vec3f {
    let b = x * 255.0;
    return select((b + 0.5) / 127.5, (b - 255.5) / 127.5, b >= vec3f(128.0));
}
fn xps_sign_nv(x: vec3f) -> vec3f {
    let b = x * 255.0;
    return select(b / 127.0, (b - 256.0) / 127.0, b >= vec3f(128.0));
}
// COLORSIGN channels: the host texture holds the signed byte s as s + 128
// (so filtering is linear in s); the texture unit delivers 2s/255.
fn xps_signed(v: vec4f, m: vec4<bool>) -> vec4f {
    return select(v, max(2.0 * v - 256.0 / 255.0, vec4f(-1.0)), m);
}
// Outside [0, 1] on one of the axes in m (PixelOptions::border).
fn xps_outside(c: vec3f, m: vec3<bool>) -> bool {
    return any(m & ((c < vec3f(0.0)) | (c > vec3f(1.0))));
}
fn xps_mux_lsb(a: f32) -> bool { return (u32(a * 255.0) & 1u) == 1u; }

fn xps_fog_special(code: u32) -> f32 {
    return select(1.0, 0.0, code == 3u || code == 5u || code == 6u);
}
fn xps_fog_factor(coord: f32) -> f32 {
    let code = u32(xps.fog.x);
    let bias = xps.fog.y;
    let scale = xps.fog.z;
    if (code == 0u) { return 1.0; }
    if ((bitcast<u32>(coord) & 0x7fffffffu) == 0x7f800000u) { return xps_fog_special(code); }
    let d = select(coord, abs(coord), code >= 4u);
    var f = 1.0;
    if (code == 1u || code == 4u) { f = bias + scale * d - 1.0; }
    if (code == 2u || code == 5u) { f = bias + exp2(16.0 * scale * d) - 1.5; }
    if (code == 3u || code == 6u) { let s = scale * d; f = bias + exp2(-32.0 * s * s) - 1.5; }
    if ((bitcast<u32>(f) & 0x7fffffffu) > 0x7f800000u) { return xps_fog_special(code); }
    return clamp(f, 0.0, 1.0);
}

fn xps_hilo(c: vec4f) -> vec2f {
    let b = round(clamp(c, vec4f(0.0), vec4f(1.0)) * 255.0);
    return vec2f(b.a * 256.0 + b.r, b.g * 256.0 + b.b);
}
fn xps_hilo_twos(h: vec2f) -> vec2f { return select(h, h - 65536.0, h >= vec2f(32768.0)); }
fn xps_hemisphere(v: vec2f) -> vec3f { return vec3f(v, sqrt(max(1.0 - dot(v, v), 0.0))); }
fn xps_hilo_1(c: vec4f) -> vec3f { return vec3f(xps_hilo(c) / 65535.0, 1.0); }
fn xps_hilo_hemi_d3d(c: vec4f) -> vec3f { return xps_hemisphere((xps_hilo(c) - 32768.0) / 32767.0); }
fn xps_hilo_hemi_gl(c: vec4f) -> vec3f { return xps_hemisphere((2.0 * xps_hilo_twos(xps_hilo(c)) + 1.0) / 65535.0); }
fn xps_hilo_hemi_nv(c: vec4f) -> vec3f { return xps_hemisphere(xps_hilo_twos(xps_hilo(c)) / 32767.0); }
@group(1) @binding(0) var xps_tex0: texture_cube<f32>;
@group(1) @binding(1) var xps_samp0: sampler;

struct XpsSsr {
    basis: array<vec4f, 3>,
    proj: vec4f,
    rect: vec4f,
    march: vec4f,
    reach: vec4f,
    centre: vec4f,
}
@group(2) @binding(0) var xps_ssr_colour: texture_2d<f32>;
@group(2) @binding(1) var xps_ssr_depth: texture_depth_2d;
@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;

fn xps_ssr_pixel(p: vec3f) -> vec2f {
    let ndc = vec2f(p.x / (p.z * xps_ssr.proj.x), p.y / (p.z * xps_ssr.proj.y)) - xps_ssr.centre.xy;
    return vec2f(
        xps_ssr.rect.x + (ndc.x * 0.5 + 0.5) * xps_ssr.rect.z,
        xps_ssr.rect.y + (0.5 - ndc.y * 0.5) * xps_ssr.rect.w);
}

// The view-space depth the copy holds under pixel `s`; a far texel is far.
fn xps_ssr_scene(s: vec2f) -> f32 {
    let size = vec2i(textureDimensions(xps_ssr_depth, 0));
    let at = clamp(vec2i(floor(s)), vec2i(0), size - 1);
    return textureLoad(xps_ssr_depth, at, 0) * xps_ssr.proj.z;
}

// The fragment's view-space depth, in the units of the depth copy's
// texels times `proj.z`. The clip w of a W-buffered pass is the depth in
// W-buffer units (depth * zs / far, `zs` the depth full scale
// `xps.depth.x`), `@builtin(position).w` its reciprocal; the copy holds
// w / zs, so the depth is w / zs * far, as `xps_ssr_scene` reads it.
fn xps_ssr_frag_depth() -> f32 {
    let w = 1.0 / xps_frag.w;
    let zs = xps.depth.x;
    return select(w, w / zs * xps_ssr.proj.z, zs > 0.0);
}

// The ray `r` marched through the copies: rgb the colour where it meets a
// surface, a the weight of the hit (0 on a miss).
fn xps_ssr_trace(r: vec3f) -> vec4f {
    if (xps_ssr.march.x < 1.0) { return vec4f(0.0); }
    let rect = xps_ssr.rect;
    let w0 = xps_ssr_frag_depth();
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let c = ndc + xps_ssr.centre.xy;
    let p0 = vec3f(c.x * xps_ssr.proj.x * w0, c.y * xps_ssr.proj.y * w0, w0);
    var d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
    let len = length(d);
    if (len < 1e-5 || w0 <= xps_ssr.proj.w) { return vec4f(0.0); }
    d = d / len;
    var reach = xps_ssr.reach.x;
    if (d.z < 0.0) { reach = min(reach, (p0.z - xps_ssr.proj.w) / -d.z); }
    if (reach <= 0.0) { return vec4f(0.0); }
    let p1 = p0 + d * reach;
    let s0 = xps_frag.xy;
    let s1 = xps_ssr_pixel(p1);
    let k0 = 1.0 / p0.z;
    let k1 = 1.0 / p1.z;
    let span = s1 - s0;
    let stride = xps_ssr.march.z;
    // The part of the ray the viewport holds, as a fraction of the segment.
    let far_edge = select(rect.xy, rect.xy + rect.zw, span >= vec2f(0.0));
    let leave = (far_edge - s0) / select(span, vec2f(1.0), abs(span) < vec2f(1e-6));
    let tmax = min(1.0, min(select(leave.x, 1.0, abs(span.x) < 1e-6), select(leave.y, 1.0, abs(span.y) < 1e-6)));
    let count = clamp(ceil(max(abs(span.x), abs(span.y)) * tmax / stride), 1.0, xps_ssr.march.x);
    let thickness = xps_ssr.march.w;
    // What the steps share, once: the depth copy's last texel, the
    // viewport's far edges, the `1/z` slope and the depth full scale.
    let px_max = vec2i(textureDimensions(xps_ssr_depth, 0)) - 1;
    let rect_hi = rect.xy + rect.zw;
    let dk = k1 - k0;
    let depth_k = xps_ssr.proj.z;
    var lo = 0.0;
    var front = true;
    var z_prev = p0.z;
    // The walk is pipelined: the copy's texel under the next step is
    // loaded before this step's test reads the one in hand, so a step's
    // test does not wait on its own load. Every step's `t`, `s`, `z` and
    // texel are the ones the unpipelined walk computed; a load past the
    // viewport is clamped to the copy and unread, the walk returns first.
    var t = tmax * 1.0 / count;
    var s = s0 + span * t;
    var seen = textureLoad(xps_ssr_depth, clamp(vec2i(floor(s)), vec2i(0), px_max), 0) * depth_k;
    for (var i = 1.0; i <= count; i += 1.0) {
        if (s.x < rect.x || s.y < rect.y || s.x >= rect_hi.x || s.y >= rect_hi.y) {
            return vec4f(0.0);
        }
        let t_next = tmax * (i + 1.0) / count;
        let s_next = s0 + span * t_next;
        let seen_next = textureLoad(xps_ssr_depth, clamp(vec2i(floor(select(s_next, s, i >= count))), vec2i(0), px_max), 0) * depth_k;
        let z = 1.0 / (k0 + dk * t);
        let behind = z - seen;
        // A ray that was in front of the surface and is now behind it
        // crossed it within the step; one already behind it hits only a
        // surface it is close to.
        let reach_behind = select(thickness, max(thickness, abs(z - z_prev)), front);
        if (behind > 0.01 + 0.001 * z && behind < reach_behind) {
            var a = lo;
            var b = t;
            for (var j = 0.0; j < xps_ssr.march.y; j += 1.0) {
                let m = 0.5 * (a + b);
                let zm = 1.0 / (k0 + dk * m);
                if (zm - xps_ssr_scene(s0 + span * m) > 0.0) { b = m; } else { a = m; }
            }
            let hit = s0 + span * b;
            let edge = min(min(hit.x - rect.x, rect.x + rect.z - hit.x), min(hit.y - rect.y, rect.y + rect.w - hit.y));
            let size = vec2i(textureDimensions(xps_ssr_colour, 0));
            let c = textureLoad(xps_ssr_colour, clamp(vec2i(floor(hit)), vec2i(0), size - 1), 0);
            return vec4f(c.rgb, clamp(edge / max(xps_ssr.reach.y, 1.0), 0.0, 1.0));
        }
        front = behind <= 0.0;
        if (front) { lo = t; }
        z_prev = z;
        t = t_next;
        s = s_next;
        seen = seen_next;
    }
    return vec4f(0.0);
}

// The Fresnel term (Schlick, F0 a quarter, for a boost that reads from the
// front too) of the surface the reflection `r` came off. The surface's
// normal lies along `i - R` (`i` the unit view ray, `R` the unit
// reflection, both in view space), so cos(angle to the eye) is
// sqrt((1 - R.i) / 2) and no normal is needed.
fn xps_ssr_fresnel(r: vec3f) -> f32 {
    let rect = xps_ssr.rect;
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let c = ndc + xps_ssr.centre.xy;
    let i = normalize(vec3f(c.x * xps_ssr.proj.x, c.y * xps_ssr.proj.y, 1.0));
    let d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
    let rr = d / max(length(d), 1e-5);
    let cos_t = sqrt(clamp((1.0 - dot(rr, i)) * 0.5, 0.0, 1.0));
    let m = 1.0 - cos_t;
    let m2 = m * m;
    return 0.25 + 0.75 * m2 * m2 * m;
}

// The cube's colour, or the march's where it hit: the fetch's result.
// Glamour's glass boost (`reach.z`, 0 is retail) scales it by its Fresnel.
fn xps_ssr_fetch(cube: vec4f, r: vec3f) -> vec4f {
    let h = xps_ssr_trace(r);
    var c = mix(cube.rgb, h.rgb, h.a);
    if (xps_ssr.reach.z > 0.0) { c = c * (1.0 + xps_ssr.reach.z * xps_ssr_fresnel(r)); }
    return vec4f(c, cube.a);
}
var<private> xps_frag: vec4f;

fn xps_program(i: XpsInputs) -> XpsResult {
    var kill = false;
    var v0 = clamp(i.d0, vec4f(0.0), vec4f(1.0));
    var v1 = clamp(i.d1, vec4f(0.0), vec4f(1.0));
    let fogr = vec4f(xps.fog_color.rgb, xps_fog_factor(i.fog));
    var t0 = vec4f(0.0, 0.0, 0.0, 1.0);
    var t1 = t0;
    var t2 = t0;
    var t3 = t0;
    var dot1 = 0.0;
    var dot2 = 0.0;
    var dot3 = 0.0;
    // texture stage 0: project3d
    t0 = xps_ssr_fetch(textureSampleBias(xps_tex0, xps_samp0, i.t0.xyz, clamp(xps.lod_bias[0], -16.0, 15.99)), i.t0.xyz);
    // texture stage 1: none
    // texture stage 2: none
    // texture stage 3: none
    var r0 = vec4f(0.0, 0.0, 0.0, t0.a);
    var r1 = vec4f(0.0);
    // final combiner
    var color: vec4f;
    {
        let fc_sum = vec4f(clamp(v1.rgb, vec3f(0.0), vec3f(1.0)) + clamp(r0.rgb, vec3f(0.0), vec3f(1.0)), 0.0);
        let fc_prod = vec4f(max(vec4f(0.0).rgb, vec3f(0.0)) * max(vec4f(0.0).rgb, vec3f(0.0)), 0.0);
        let a = max(vec4f(0.0).rgb, vec3f(0.0));
        let b = max(vec4f(0.0).rgb, vec3f(0.0));
        let c = max(vec4f(0.0).rgb, vec3f(0.0));
        let d = max(t0.rgb, vec3f(0.0));
        color = vec4f(clamp(a * b + (1.0 - a) * c + d, vec3f(0.0), vec3f(1.0)), clamp(max(t0.a, f32(0.0)), 0.0, 1.0));
    }
    return XpsResult(color, kill);
}

@fragment
fn fs_main(v: XboxVaryings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    xps_frag = v.position;
    let r = xps_program(XpsInputs(v.d0, v.d1, v.b0, v.b1, v.t0, v.t1, v.t2, v.t3, v.fog, front));
    return r.color;
}

