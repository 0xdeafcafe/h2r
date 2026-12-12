// Lighting Dynamic's live light (docs/engine/native-render/lighting/live-bounce.md,
// "The live sun's bounce", and dynamic-live-gi.md, "Bright Dynamic"; the
// CPU reference is level_packs::live_bounce::Solver).
//
//   cs_relight      every surfel: R = rho * (D + I + A) + M, D the sun through
//                   the map (live: through the cloud shadow map too, plus
//                   the sky's o * C * sky_scale and the placed lights'
//                   footprints), A (live) the attached lights through their
//                   cubes, M the glow; R.w = ln(lum(D + I))
//   cs_bounce       one slice of the surfels: I = sum of w * R[sender]
//   cs_keep         every surfel: R_ref = R (the reference's end)
//   cs_keep_gathers every gather: E_ref, its gather over R_ref
//   cs_meter        each 256 surfels: the sum of their R.w
//   cs_meter_final  one group: the mean, and auto = exp(meter_ref - mean)
//   cs_gather       the received pages' gathers: each one's light in the mode, for the
//                   texels about it to blend: mode 0 E - E_ref + E_water,
//                   1 the live bounce E alone, 3 (live) max(floor, key *
//                   auto * (E_sky + E + E_lamps + F + E_water)) or one
//                   term alone (gi.view)
//   cs_receive      one page: each bundle texel of its crop, as rgb9e5,
//                   blending the four grid texels' gathers about it; mode 0
//                   the bundle's ambient + the gather's change, 2 the
//                   bundle's ambient, else the gather's light
//
// Water (docs/engine/native-render/lighting/live-bounce.md, "Water"): every
// surfel's and every gather's water taps name a patch of water surface and
// a direction; `patch_light` gives what the patch sends along it, from the
// live sun through the sun map and, under Dynamic, the sky.

struct Params {
    to_sun: vec4f,  // xyz towards the sun
    k: vec4f,       // rgb: the sun's k times the live strength
    u: vec4f,       // the sun map's rows: x and y in -1..1, depth in 0..1
    v: vec4f,
    w: vec4f,
    map: vec4f,     // x: edge in texels, y: normal offset (world), z: depth bias
    counts: vec4u,  // x: surfels, y: the bounce's stride, z: its slice, w: mode
    live: vec4f,    // gi.sky, gi.lamps, gi.glow, gi.fill
    live2: vec4f,   // x: gi.floor, y: gi.bounce.gain, z: the bake's meter, w: gi.view
    tint: vec4f,    // rgb: the floor's tint; w: 1 with auto exposure on
    table_at: vec4u,// x: meter partials, y: first lamp strength, z: first cluster, w: clusters
    extra_at: vec4u,// x: first lamp word, y: first tap row, z: first tap word, w: first texel info
    water_at: vec4u,// x: first water row, y: first water word, z: first water direction, w: first patch
    live3: vec4f,   // x: gi.water (0 when the file has none, and in the reference's passes); y: the gathers;
                    // z: the received pages' gathers' list in `gathers` (NO_GATHER: every gather), w: its length (bitcast)
    // The live sky (level_packs::live_bounce::SkyShape): its SH (rgb) a
    // coefficient; the authored open-floor mean (rgb) and w 1 with the
    // shape on; x: sky.cloud * cover, y: the open sky's change (the fill's).
    sky_sh: array<vec4f, 9>,
    sky_ref: vec4f,
    sky_more: vec4f,
}

struct Surfel {
    position: vec4f,  // w: 1 where the first sun lights it
    normal: vec4f,    // w: the sky word (bitcast)
    rho: vec4f,       // w: the cluster (bitcast)
    glow: vec4f,      // rgb: what it emits
}

struct Page {
    bundle: vec4u,  // the bundle texels written: x, y, w, h
    size: vec4u,    // the bundle page's w, h; the grid's w, h
    crop: vec4u,    // the gathers' rectangle in grid texels: x, y, w, h
    at: vec4u,      // x: first texel in `gathers`, y: first word out,
                    // z: words a row, w: first gather word in `gathers`
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> surfels: array<Surfel>;
// Surfel i's links are graph[n + 1 + graph[i]] .. graph[n + 1 + graph[i + 1]].
@group(0) @binding(2) var<storage, read> graph: array<u32>;
// Each surfel's radiance as halves: (r, g), (b, 0). The links and the
// gathers read it at random, so it is kept small (8 bytes a surfel).
@group(0) @binding(3) var<storage, read_write> radiance: array<vec2u>;
// The live solve's light at each surfel (n; w: ln(lum(D + I)) at the last
// relight, the meter's), each surfel's radiance at
// the reference (n), each gather's light this frame (G: cs_gather), then
// each gather's E_ref (G: cs_keep_gathers).
@group(0) @binding(4) var<storage, read_write> indirect: array<vec4f>;
// The gathers' rows (count + 1 offsets), their words, then every page's
// texels, each a gather's index or NO_GATHER.
@group(0) @binding(5) var<storage, read> gathers: array<u32>;
@group(0) @binding(6) var<storage, read_write> words: array<u32>;
@group(0) @binding(7) var sun_map: texture_depth_2d;
// [0]: x the meter, y auto exposure; then the meter's partial sums, each
// placed light's strength (rgb) and each cluster's flat sky (rgb) and key (w).
@group(0) @binding(8) var<storage, read_write> table: array<vec4f>;
// The surfels' lamp rows (n + 1), their lamp words, the gathers' tap rows
// (count + 1), their tap words, then three words a gather: sky word,
// cluster, fill (rgb9e5); then the water rows (n + count + 1: the surfels',
// then the gathers'), words and directions, and the patches, eight words
// each: position, cluster, normal, lit.
@group(0) @binding(9) var<storage, read> extra: array<u32>;
// The attached lights (live_bounce::attached): [0] x the lights lit, y
// gi.attached; then a slot each: position and reach; first layer, faces
// (0 none), edge, far; colour. Then from ATTACHED_FACES_AT each layer's
// four rows and info (x the larger slope).
@group(0) @binding(10) var<storage, read> attached: array<vec4f>;
@group(0) @binding(11) var attached_map: texture_depth_2d_array;
@group(0) @binding(12) var attached_cmp: sampler_comparison;

@group(1) @binding(0) var<uniform> page: Page;
@group(1) @binding(1) var baked: texture_2d<f32>;

const SURFEL_MASK: u32 = 0xfffffu;
const NO_GATHER: u32 = 0xffffffffu;
const MODE_LIVE: u32 = 3u;
// level_packs::live_bounce::{MAX_RHO, METER_FLOOR, AUTO_RANGE}
const MAX_RHO: f32 = 0.95;
const METER_FLOOR: f32 = 0.001;
const AUTO_LO: f32 = 0.7;
const AUTO_HI: f32 = 2.5;
const METER_GROUP: u32 = 256u;
// level_packs::live_bounce::{WATER_F0, WATER_SHARPNESS}
const WATER_F0: f32 = 0.02;
const WATER_SHARPNESS: f32 = 48.0;
// live_bounce::attached::{MAX, FACES_AT}
const ATTACHED_MAX: u32 = 4u;
const ATTACHED_FACES_AT: u32 = 13u;

var<workgroup> part: array<f32, 256>;

// local_shadows::cube_face's order: +x, -x, +y, -y, +z, -z.
fn cube_face(d: vec3f) -> u32 {
    let a = abs(d);
    if a.x >= a.y && a.x >= a.z {
        return select(1u, 0u, d.x >= 0.0);
    }
    if a.y >= a.z {
        return select(3u, 2u, d.y >= 0.0);
    }
    return select(5u, 4u, d.z >= 0.0);
}

// The attached lights' direct light at a surfel at p facing n: each
// light's colour, n.l, a window over its reach (a cone's frustum, soft at
// its sides, falling off to its far depth: live_bounce::attached::WINDOW_WGSL),
// and its cube's visibility.
fn attached_light(p: vec3f, n: vec3f) -> vec3f {
    let scale = attached[0].y;
    if attached[0].x < 0.5 || scale <= 0.0 {
        return vec3f(0.0);
    }
    var sum = vec3f(0.0);
    for (var l = 0u; l < ATTACHED_MAX; l++) {
        let pr = attached[1u + 3u * l];
        let info = attached[2u + 3u * l];
        let faces = u32(info.y);
        if faces == 0u {
            continue;
        }
        let d = pr.xyz - p;
        let dist = length(d);
        if dist >= pr.w || dist < 1e-3 {
            continue;
        }
        let nl = dot(n, d / dist);
        if nl <= 0.0 {
            continue;
        }
        var face = 0u;
        if faces > 1u {
            face = cube_face(-d);
        }
        let layer = u32(info.x) + face;
        let at = ATTACHED_FACES_AT + 5u * layer;
        let r0 = attached[at];
        let r1 = attached[at + 1u];
        let r2 = attached[at + 2u];
        let r3 = attached[at + 3u];
        // Half a texel's normal offset at the surfel's depth from the light.
        let depth = dot(r3, vec4f(p, 1.0));
        let texel = 2.0 * attached[at + 4u].x * max(depth, 0.0) / info.z;
        let q = vec4f(p + n * (1.5 * texel), 1.0);
        let w = dot(r3, q);
        if w <= 0.0 {
            continue;
        }
        let x = dot(r0, q) / w;
        let y = dot(r1, q) / w;
        let z = dot(r2, q) / w;
        var shape = 1.0;
        if faces == 1u {
            let edge = max(abs(x), abs(y));
            if edge >= 1.0 || z < 0.0 || z > 1.0 {
                continue;
            }
            shape = lamp_cone_window(edge, clamp(w / info.w, 0.0, 1.0));
        } else {
            shape = lamp_sphere_window(dist / pr.w);
        }
        let uv = clamp(vec2f(x * 0.5 + 0.5, 0.5 - y * 0.5), vec2f(0.0), vec2f(1.0));
        let seen = textureSampleCompareLevel(attached_map, attached_cmp, uv, i32(layer), clamp(z, 0.0, 1.0));
        sum += attached[3u + 3u * l].rgb * nl * shape * seen;
    }
    return sum * scale;
}

// The share of a 3 by 3 block of the sun map that sees the sun from p;
// outside the map, lit.
fn lit(p: vec3f) -> f32 {
    let q = vec4f(p, 1.0);
    let x = dot(params.u, q);
    let y = dot(params.v, q);
    let z = dot(params.w, q);
    if abs(x) > 1.0 || abs(y) > 1.0 || z < 0.0 || z > 1.0 {
        return 1.0;
    }
    let e = i32(params.map.x);
    let c = vec2i(floor(vec2f(x * 0.5 + 0.5, 0.5 - y * 0.5) * params.map.x));
    var sum = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let at = clamp(c + vec2i(dx, dy), vec2i(0), vec2i(e - 1));
            sum += select(0.0, 1.0, z <= textureLoad(sun_map, at, 0) + params.map.z);
        }
    }
    return sum / 9.0;
}

// A half's bits of x >= 0, rounded to nearest: under the half's least
// normal (6.1e-5) is 0, past its largest finite value its largest. By
// hand: pack2x16float needs a capability naga's default validation and
// some backends lack.
fn half_bits(x: f32) -> u32 {
    let b = bitcast<u32>(max(x, 0.0));
    let e = i32((b >> 23u) & 0xffu) - 112;
    if e <= 0 {
        return 0u;
    }
    if e >= 31 {
        return 0x7bffu;
    }
    let m = b & 0x7fffffu;
    return min((u32(e) << 10u) + (m >> 13u) + ((m >> 12u) & 1u), 0x7bffu);
}

fn half_of(h: u32) -> f32 {
    let e = (h >> 10u) & 0x1fu;
    if e == 0u {
        return 0.0;
    }
    return bitcast<f32>(((e + 112u) << 23u) | ((h & 0x3ffu) << 13u));
}

fn radiance_of(s: u32) -> vec3f {
    let h = radiance[s];
    return vec3f(half_of(h.x & 0xffffu), half_of(h.x >> 16u), half_of(h.y));
}

fn put_radiance(s: u32, c: vec3f) {
    radiance[s] = vec2u(half_bits(c.r) | (half_bits(c.g) << 16u), half_bits(c.b));
}

fn luminance(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// level_packs::live_bounce::openness
fn openness(word: u32) -> f32 {
    return f32(word >> 24u) / 255.0;
}

// level_packs::live_bounce::sky_open: the sky term's openness, held at
// SKY_OCCLUDED (level_packs::live_bounce::SKY_OCCLUDED).
const SKY_OCCLUDED: f32 = 0.25;
fn sky_open(word: u32) -> f32 {
    return max(openness(word), SKY_OCCLUDED);
}

// level_packs::lightmap_bundle::snorm8_unpack of a word's byte at `shift`.
fn snorm8(word: u32, shift: u32) -> f32 {
    let b = bitcast<i32>(((word >> shift) & 0xffu) << 24u) >> 24u;
    return max(f32(b) / 127.0, -1.0);
}

// level_packs::live_bounce::sky_scale: the live sky's mean through the
// bent cone of a sky word over the authored open-floor mean, dimmed and
// greyed by the clouds; 1 with the shape off.
fn sky_scale(word: u32) -> vec3f {
    if params.sky_ref.w < 0.5 {
        return vec3f(1.0);
    }
    let o = sky_open(word);
    let b = vec3f(snorm8(word, 0u), snorm8(word, 8u), snorm8(word, 16u));
    let len = length(b);
    var d = vec3f(0.0, 0.0, 1.0);
    if len > 1e-3 {
        d = b / len;
    }
    let c = min(sqrt(1.0 - clamp(o, 0.0, 1.0)), 0.999);
    let pi = 3.14159265;
    let b0 = 2.0 * pi * (1.0 - c);
    let b1 = pi * (1.0 - c * c);
    let b2 = pi * c * (1.0 - c * c);
    let sh = params.sky_sh;
    var v = b0 * 0.2820948 * sh[0].rgb;
    v += b1 * 0.4886025 * (d.y * sh[1].rgb + d.z * sh[2].rgb + d.x * sh[3].rgb);
    v += b2 * (1.0925484 * d.x * d.y * sh[4].rgb
        + 1.0925484 * d.y * d.z * sh[5].rgb
        + 0.31539157 * (3.0 * d.z * d.z - 1.0) * sh[6].rgb
        + 1.0925484 * d.x * d.z * sh[7].rgb
        + 0.5462742 * (d.x * d.x - d.y * d.y) * sh[8].rgb);
    let mean = max(v / max(b0, 1e-6), vec3f(0.0));
    let r = select(vec3f(0.0), mean / max(params.sky_ref.rgb, vec3f(1e-6)), params.sky_ref.rgb > vec3f(1e-6));
    let w = clamp(params.sky_more.x, 0.0, 1.0);
    let grey = luminance(r);
    return (r + (vec3f(grey) - r) * w) * (1.0 - w);
}

// A cluster's flat sky (rgb) and key (w); none for no cluster.
fn cluster_light(c: u32) -> vec4f {
    if c >= params.table_at.w {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    return table[params.table_at.z + c];
}

// level_packs::live_bounce::lamp_of and lamp_share, times the light's strength.
fn lamp_light(word: u32) -> vec3f {
    let share = f32(word >> 16u) / 65535.0;
    return table[params.table_at.y + (word & 0xffffu)].rgb * share;
}

// level_packs::lightmap_bundle::rgb9e5_unpack
fn rgb9e5_unpack(w: u32) -> vec3f {
    let d = exp2(f32(i32(w >> 27u) - 24));
    return vec3f(f32(w & 0x1ffu), f32((w >> 9u) & 0x1ffu), f32((w >> 18u) & 0x1ffu)) * d;
}

// level_packs::live_bounce::water_fresnel
fn water_fresnel(c: f32) -> f32 {
    let m = 1.0 - clamp(c, 0.0, 1.0);
    return WATER_F0 + (1.0 - WATER_F0) * m * m * m * m * m;
}

// level_packs::live_bounce::water_radiance: what patch `p` sends along the
// unit direction v (patch to receiver), as an exitance: the sun's glint, a
// lobe about the mirror direction of the sun with Fresnel at the sun's
// angle, and, live, the sky's mirror image with Fresnel at the view's.
fn patch_light(p: u32, v: vec3f) -> vec3f {
    let b = params.water_at.w + 8u * p;
    let pos = vec3f(bitcast<f32>(extra[b]), bitcast<f32>(extra[b + 1u]), bitcast<f32>(extra[b + 2u]));
    let nrm = vec3f(bitcast<f32>(extra[b + 4u]), bitcast<f32>(extra[b + 5u]), bitcast<f32>(extra[b + 6u]));
    let f = dot(nrm, params.to_sun.xyz);
    var out = vec3f(0.0);
    if extra[b + 7u] != 0u && f > 0.0 {
        let r = 2.0 * f * nrm - params.to_sun.xyz;
        let t = max(dot(r, v), 0.0);
        // Past 0.5 the lobe is under 1e-14: not worth the sun map's nine reads.
        if t > 0.5 {
            let glint = water_fresnel(f) * f * (WATER_SHARPNESS + 1.0) * 0.5 * pow(t, WATER_SHARPNESS);
            out += params.k.rgb * (glint * lit(pos + nrm * params.map.y));
        }
    }
    if params.counts.w == MODE_LIVE {
        out += water_fresnel(max(dot(nrm, v), 0.0)) * params.live.x * cluster_light(extra[b + 3u]).rgb;
    }
    return out;
}

// The light water sends row `row` (a surfel's, or a gather's after the
// surfels): level_packs::live_bounce::water_in.
fn water_in(row: u32) -> vec3f {
    let g = params.live3.x;
    if g <= 0.0 {
        return vec3f(0.0);
    }
    let a = extra[params.water_at.x + row];
    let b = extra[params.water_at.x + row + 1u];
    var sum = vec3f(0.0);
    for (var t = a; t < b; t++) {
        let word = extra[params.water_at.y + t];
        let d = unpack4x8snorm(extra[params.water_at.z + t]).xyz;
        let share = f32(word >> 16u) / 65535.0;
        sum += share * patch_light(word & 0xffffu, d / max(length(d), 1e-6));
    }
    return sum * g;
}

@compute @workgroup_size(64)
fn cs_relight(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= params.counts.x {
        return;
    }
    let s = surfels[i];
    var d = vec3f(0.0);
    let f = dot(s.normal.xyz, params.to_sun.xyz);
    if s.position.w > 0.5 && f > 0.0 {
        d = params.k.rgb * f * lit(s.position.xyz + s.normal.xyz * params.map.y);
        if params.counts.w == MODE_LIVE {
            d *= xps_cloud_lit(s.position.xyz);
        }
    }
    var rho = s.rho.rgb;
    var emit = vec3f(0.0);
    // The attached lights' light, which the meter leaves out.
    var moving = vec3f(0.0);
    if params.counts.w == MODE_LIVE {
        moving = attached_light(s.position.xyz, s.normal.xyz);
        let sky = cluster_light(bitcast<u32>(s.rho.w)).rgb;
        let word = bitcast<u32>(s.normal.w);
        d += params.live.x * sky_open(word) * sky * sky_scale(word);
        let a = extra[i];
        let b = extra[i + 1u];
        var lamps = vec3f(0.0);
        for (var l = a; l < b; l++) {
            lamps += lamp_light(extra[params.extra_at.x + l]);
        }
        d += params.live.y * lamps;
        rho = clamp(rho * params.live2.y, vec3f(0.0), vec3f(MAX_RHO));
        emit = params.live.z * s.glow.rgb;
    }
    let e = d + indirect[i].rgb;
    // The meter reads D + I; the light water sends joins the radiance only.
    put_radiance(i, rho * (e + moving + water_in(i)) + emit);
    indirect[i].w = log(max(luminance(e), METER_FLOOR));
}

@compute @workgroup_size(64)
fn cs_bounce(@builtin(global_invocation_id) id: vec3u) {
    let n = params.counts.x;
    let i = id.x * params.counts.y + params.counts.z;
    if i >= n {
        return;
    }
    let a = graph[i];
    let b = graph[i + 1u];
    var sum = vec3f(0.0);
    for (var l = a; l < b; l++) {
        let word = graph[n + 1u + l];
        let w = f32(((word >> 20u) & 0xffu) + 1u) / 256.0;
        sum += radiance_of(word & SURFEL_MASK) * w;
    }
    indirect[i] = vec4f(sum, 0.0);
}

@compute @workgroup_size(64)
fn cs_keep(@builtin(global_invocation_id) id: vec3u) {
    let n = params.counts.x;
    if id.x >= n {
        return;
    }
    indirect[n + id.x] = vec4f(radiance_of(id.x), 0.0);
}

// The gathers: params.live3.y's bits.
fn gather_count() -> u32 {
    return bitcast<u32>(params.live3.y);
}

// Gather `g`'s sum over the surfels' live radiance, or their radiance at
// the reference.
fn gathered(g: u32, reference: bool) -> vec3f {
    let n = params.counts.x;
    // The rows (count + 1), then the words.
    let words = gather_count() + 1u;
    let a = gathers[g];
    let b = gathers[g + 1u];
    var sum = vec3f(0.0);
    for (var k = a; k < b; k++) {
        let word = gathers[words + k];
        let w = f32(word >> 20u) / 4095.0;
        let s = word & SURFEL_MASK;
        if reference {
            sum += indirect[n + s].rgb * w;
        } else {
            sum += radiance_of(s) * w;
        }
    }
    return sum;
}

@compute @workgroup_size(64)
fn cs_keep_gathers(@builtin(global_invocation_id) id: vec3u) {
    let count = gather_count();
    if id.x < count {
        indirect[2u * params.counts.x + count + id.x] = vec4f(gathered(id.x, true), 0.0);
    }
}

// Each gather of this frame's received pages (live3.zw): its light in the
// mode, which cs_receive's texels blend: what the texel over it draws
// (mode 1, 3), or what it adds to the bundle's ambient there (mode 0).
@compute @workgroup_size(64)
fn cs_gather(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= bitcast<u32>(params.live3.w) {
        return;
    }
    let list = bitcast<u32>(params.live3.z);
    var g = id.x;
    if list != NO_GATHER {
        g = gathers[list + id.x];
    }
    let n = params.counts.x;
    let live = gathered(g, false);
    var out = live;
    if params.counts.w == 0u {
        out = live - indirect[2u * n + gather_count() + g].rgb + water_in(n + g);
    } else if params.counts.w == MODE_LIVE {
        out = live_texel(g, live, water_in(n + g));
    }
    indirect[2u * n + g] = vec4f(out, 0.0);
}

// Sums `part` over the workgroup into part[0].
fn sum_part(li: u32) {
    for (var s = METER_GROUP / 2u; s > 0u; s = s / 2u) {
        if li < s {
            part[li] += part[li + s];
        }
        workgroupBarrier();
    }
}

@compute @workgroup_size(256)
fn cs_meter(@builtin(global_invocation_id) id: vec3u, @builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wg: vec3u) {
    var v = 0.0;
    if id.x < params.counts.x {
        v = indirect[id.x].w;
    }
    part[li] = v;
    workgroupBarrier();
    sum_part(li);
    if li == 0u {
        table[1u + wg.x] = vec4f(part[0], 0.0, 0.0, 0.0);
    }
}

@compute @workgroup_size(256)
fn cs_meter_final(@builtin(local_invocation_index) li: u32) {
    var v = 0.0;
    for (var k = li; k < params.table_at.x; k += METER_GROUP) {
        v += table[1u + k].x;
    }
    part[li] = v;
    workgroupBarrier();
    sum_part(li);
    if li == 0u {
        let mean = part[0] / f32(max(params.counts.x, 1u));
        var exposure = 1.0;
        if params.tint.w > 0.5 {
            exposure = clamp(exp(params.live2.z - mean), AUTO_LO, AUTO_HI);
        }
        table[0] = vec4f(mean, exposure, 0.0, 0.0);
    }
}

// content::lightmap_bundle::rgb9e5_pack: shared exponent, red in the low
// bits, rounded to nearest.
fn rgb9e5(value: vec3f) -> u32 {
    let c = clamp(value, vec3f(0.0), vec3f(65408.0));
    let m = max(c.r, max(c.g, c.b));
    var lg = -16;
    if m > 0.0 {
        lg = max(i32((bitcast<u32>(m) >> 23u) & 0xffu) - 127, -16);
    }
    var e = lg + 16;
    if floor(m / exp2(f32(e - 24)) + 0.5) == 512.0 {
        e += 1;
    }
    e = clamp(e, 0, 31);
    let d = exp2(f32(e - 24));
    let q = min(vec3u(floor(c / d + 0.5)), vec3u(511u));
    return q.r | (q.g << 9u) | (q.b << 18u) | (u32(e) << 27u);
}

// Bright Dynamic's texel (level_packs::live_bounce::live_texel): gather
// `g` (or NO_GATHER) whose surfels' gather is `bounce`.
fn live_texel(g: u32, bounce: vec3f, water: vec3f) -> vec3f {
    let least = params.live2.x * params.tint.rgb;
    if g == NO_GATHER {
        return least;
    }
    let info = params.extra_at.w + 3u * g;
    let o = openness(extra[info]);
    let cl = cluster_light(extra[info + 1u]);
    let sky = params.live.x * sky_open(extra[info]) * cl.rgb * sky_scale(extra[info]);
    var lamps = vec3f(0.0);
    let a = extra[params.extra_at.y + g];
    let b = extra[params.extra_at.y + g + 1u];
    for (var t = a; t < b; t++) {
        lamps += lamp_light(extra[params.extra_at.z + t]);
    }
    lamps *= params.live.y;
    let fill = rgb9e5_unpack(extra[info + 2u]) * params.live.w * (1.0 + (params.live.x * params.sky_more.y - 1.0) * o);
    let x = cl.w * table[0].y;
    let term = u32(params.live2.w + 0.5);
    if term == 1u { return sky * x; }
    if term == 2u { return bounce * x; }
    if term == 3u { return lamps * x; }
    if term == 4u { return fill * x; }
    if term == 5u { return vec3f(0.25 * x); }
    return max(least, (sky + bounce + lamps + fill + water) * x);
}

// Grid texel (x, y)'s gather, or NO_GATHER outside the page's crop.
fn gather_at(x: i32, y: i32) -> u32 {
    let c = vec4i(page.crop);
    if x < c.x || y < c.y || x >= c.x + c.z || y >= c.y + c.w {
        return NO_GATHER;
    }
    return gathers[page.at.x + u32(y - c.y) * page.crop.z + u32(x - c.x)];
}

// What a bundle texel over gather `g` draws in the page's mode, `base` the
// bundle's ambient there: the gather's light from cs_gather.
fn texel_light(g: u32, base: vec3f) -> vec3f {
    if params.counts.w == 2u {
        return base;
    }
    let light = indirect[2u * params.counts.x + g].rgb;
    if params.counts.w == 0u {
        return max(base + light, vec3f(0.0));
    }
    return light;
}

// Each bundle texel of the page's crop blends the gathers of the four grid
// texels about its centre (level_packs::live_bounce::Page::grid_taps): on a
// grid the page's size that is its own grid texel alone, on a level-1 grid
// a smooth ramp rather than 2 by 2 steps. Taps with no gather drop out.
@compute @workgroup_size(8, 8)
fn cs_receive(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= page.bundle.z || id.y >= page.bundle.w {
        return;
    }
    let bx = page.bundle.x + id.x;
    let by = page.bundle.y + id.y;
    let base = textureLoad(baked, vec2u(bx, by), 0).rgb;
    let f = (vec2f(f32(bx), f32(by)) + 0.5) * vec2f(page.size.zw) / vec2f(max(page.size.xy, vec2u(1u))) - 0.5;
    let f0 = floor(f);
    let t = f - f0;
    let x0 = i32(f0.x);
    let y0 = i32(f0.y);
    var sum = vec3f(0.0);
    var weight = 0.0;
    for (var dy = 0; dy <= 1; dy++) {
        for (var dx = 0; dx <= 1; dx++) {
            let w = select(1.0 - t.x, t.x, dx == 1) * select(1.0 - t.y, t.y, dy == 1);
            if w <= 0.0 {
                continue;
            }
            let g = gather_at(x0 + dx, y0 + dy);
            if g == NO_GATHER {
                continue;
            }
            sum += w * texel_light(g, base);
            weight += w;
        }
    }
    var drawn = base;
    if weight > 0.0 {
        drawn = sum / weight;
    } else if params.counts.w == 1u {
        drawn = vec3f(0.0);
    } else if params.counts.w == MODE_LIVE {
        drawn = live_texel(NO_GATHER, vec3f(0.0), vec3f(0.0));
    } else if params.counts.w == 0u {
        drawn = max(base, vec3f(0.0));
    }
    words[page.at.y + id.y * page.at.z + id.x] = rgb9e5(drawn);
}
