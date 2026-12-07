// Lighting Dynamic's live light (docs/engine/native-render/lighting/live-bounce.md,
// "The live sun's bounce", and dynamic-live-gi.md, "Bright Dynamic"; the
// CPU reference is level_packs::live_bounce::Solver).
//
//   cs_relight      every surfel: R = rho * (D + I) + M, D the sun through
//                   the map (live: plus the sky's o * C and the placed
//                   lights' footprints), M the glow; R.w = ln(lum(D + I))
//   cs_bounce       one slice of the surfels: I = sum of w * R[sender]
//   cs_keep         every surfel: R_ref = R (the reference's end)
//   cs_meter        each 256 surfels: the sum of their R.w
//   cs_meter_final  one group: the mean, and auto = exp(meter_ref - mean)
//   cs_receive      one page: each bundle texel of its crop, as rgb9e5,
//                   blending the four grid texels about it; mode 0 the bundle's ambient + (E - E_ref) over its
//                   gather, 1 the live bounce E alone, 2 the bundle's
//                   ambient, 3 (live) max(floor, key * auto * (E_sky + E +
//                   E_lamps + F + E_water)) or one term alone (gi.view)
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
    live3: vec4f,   // x: gi.water (0 when the file has none, and in the reference's passes)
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
@group(0) @binding(3) var<storage, read_write> radiance: array<vec4f>;
// The live solve's light at each surfel, then each surfel's radiance at
// the reference.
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

var<workgroup> part: array<f32, 256>;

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

fn luminance(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// level_packs::live_bounce::openness
fn openness(word: u32) -> f32 {
    return f32(word >> 24u) / 255.0;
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
    }
    var rho = s.rho.rgb;
    var emit = vec3f(0.0);
    if params.counts.w == MODE_LIVE {
        let sky = cluster_light(bitcast<u32>(s.rho.w)).rgb;
        d += params.live.x * openness(bitcast<u32>(s.normal.w)) * sky;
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
    radiance[i] = vec4f(rho * (e + water_in(i)) + emit, log(max(luminance(e), METER_FLOOR)));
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
        sum += radiance[word & SURFEL_MASK].rgb * w;
    }
    indirect[i] = vec4f(sum, 0.0);
}

@compute @workgroup_size(64)
fn cs_keep(@builtin(global_invocation_id) id: vec3u) {
    let n = params.counts.x;
    if id.x >= n {
        return;
    }
    indirect[n + id.x] = radiance[id.x];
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
        v = radiance[id.x].w;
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
    let sky = params.live.x * o * cl.rgb;
    var lamps = vec3f(0.0);
    let a = extra[params.extra_at.y + g];
    let b = extra[params.extra_at.y + g + 1u];
    for (var t = a; t < b; t++) {
        lamps += lamp_light(extra[params.extra_at.z + t]);
    }
    lamps *= params.live.y;
    let fill = rgb9e5_unpack(extra[info + 2u]) * params.live.w * (1.0 + (params.live.x - 1.0) * o);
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
// bundle's ambient there.
fn texel_light(g: u32, base: vec3f) -> vec3f {
    let n = params.counts.x;
    let a = gathers[g];
    let b = gathers[g + 1u];
    var live = vec3f(0.0);
    var reference = vec3f(0.0);
    for (var k = a; k < b; k++) {
        let word = gathers[page.at.w + k];
        let w = f32(word >> 20u) / 4095.0;
        let s = word & SURFEL_MASK;
        live += radiance[s].rgb * w;
        reference += indirect[n + s].rgb * w;
    }
    let water = water_in(n + g);
    if params.counts.w == 0u {
        return max(base + live - reference + water, vec3f(0.0));
    }
    if params.counts.w == 1u {
        return live;
    }
    if params.counts.w == MODE_LIVE {
        return live_texel(g, live, water);
    }
    return base;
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
