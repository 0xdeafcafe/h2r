// Lighting Dynamic's live light (docs/engine/native-render/lighting/live-bounce.md,
// "The live sun's bounce", and dynamic-live-gi.md, "Bright Dynamic"; the
// CPU reference is level_packs::live_bounce::Solver).
//
//   cs_relight      every surfel: R = rho * (D + I) + M, D the sun through
//                   the map (live: through the cloud shadow map too, plus
//                   the sky's o * C * sky_scale and the placed lights'
//                   footprints), M the glow; R.w = ln(lum(D + I))
//   cs_bounce       one slice of the surfels: I = sum of w * R[sender]
//   cs_keep         every surfel: R_ref = R (the reference's end)
//   cs_meter        each 256 surfels: the sum of their R.w
//   cs_meter_final  one group: the mean, and auto = exp(meter_ref - mean)
//   cs_receive      one page: each bundle texel of its crop, as rgb9e5:
//                   mode 0 the bundle's ambient + (E - E_ref) over its
//                   gather, 1 the live bounce E alone, 2 the bundle's
//                   ambient, 3 (live) max(floor, key * auto * (E_sky + E +
//                   E_lamps + F)) or one term alone (gi.view)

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
// cluster, fill (rgb9e5).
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
    let o = openness(word);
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
    if params.counts.w == MODE_LIVE {
        let sky = cluster_light(bitcast<u32>(s.rho.w)).rgb;
        let word = bitcast<u32>(s.normal.w);
        d += params.live.x * openness(word) * sky * sky_scale(word);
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
    radiance[i] = vec4f(rho * e + emit, log(max(luminance(e), METER_FLOOR)));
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
fn live_texel(g: u32, bounce: vec3f) -> vec3f {
    let least = params.live2.x * params.tint.rgb;
    if g == NO_GATHER {
        return least;
    }
    let info = params.extra_at.w + 3u * g;
    let o = openness(extra[info]);
    let cl = cluster_light(extra[info + 1u]);
    let sky = params.live.x * o * cl.rgb * sky_scale(extra[info]);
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
    return max(least, (sky + bounce + lamps + fill) * x);
}

@compute @workgroup_size(8, 8)
fn cs_receive(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= page.bundle.z || id.y >= page.bundle.w {
        return;
    }
    let n = params.counts.x;
    let bx = page.bundle.x + id.x;
    let by = page.bundle.y + id.y;
    let base = textureLoad(baked, vec2u(bx, by), 0).rgb;
    let gx = bx * page.size.z / max(page.size.x, 1u);
    let gy = by * page.size.w / max(page.size.y, 1u);
    let c = page.crop;
    var live = vec3f(0.0);
    var reference = vec3f(0.0);
    var g = NO_GATHER;
    if gx >= c.x && gy >= c.y && gx < c.x + c.z && gy < c.y + c.w {
        g = gathers[page.at.x + (gy - c.y) * c.z + (gx - c.x)];
        if g != NO_GATHER {
            let a = gathers[g];
            let b = gathers[g + 1u];
            for (var k = a; k < b; k++) {
                let word = gathers[page.at.w + k];
                let w = f32(word >> 20u) / 4095.0;
                let s = word & SURFEL_MASK;
                live += radiance[s].rgb * w;
                reference += indirect[n + s].rgb * w;
            }
        }
    }
    var drawn = base;
    if params.counts.w == 0u {
        drawn = max(base + live - reference, vec3f(0.0));
    } else if params.counts.w == 1u {
        drawn = live;
    } else if params.counts.w == MODE_LIVE {
        drawn = live_texel(g, live);
    }
    words[page.at.y + id.y * page.at.z + id.x] = rgb9e5(drawn);
}
