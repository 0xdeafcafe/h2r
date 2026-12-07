// The live sun's bounce (docs/engine/native-render/lighting/live-bounce.md,
// "The live sun's bounce"; the CPU reference is level_packs::live_bounce::Solver).
//
//   cs_relight  every surfel: R = rho * (D + I), D the sun through the map
//   cs_bounce   one slice of the surfels: I = sum of w * R[sender]
//   cs_keep     every surfel: R_ref = R (the reference's end)
//   cs_receive  one page: each bundle texel of its crop, as rgb9e5, the
//               bundle's ambient + (E - E_ref) over its gather (mode 0),
//               E = sum of w * R[surfel]; the live bounce E alone (1) or
//               the bundle's ambient (2)

struct Params {
    to_sun: vec4f,  // xyz towards the sun
    k: vec4f,       // rgb: the sun's k times the live strength
    u: vec4f,       // the sun map's rows: x and y in -1..1, depth in 0..1
    v: vec4f,
    w: vec4f,
    map: vec4f,     // x: edge in texels, y: normal offset (world), z: depth bias
    counts: vec4u,  // x: surfels, y: the bounce's stride, z: its slice, w: mode
}

struct Surfel {
    position: vec4f,  // w: 1 where the first sun lights it
    normal: vec4f,
    rho: vec4f,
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

@group(1) @binding(0) var<uniform> page: Page;
@group(1) @binding(1) var baked: texture_2d<f32>;

const SURFEL_MASK: u32 = 0xfffffu;
const NO_GATHER: u32 = 0xffffffffu;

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
    radiance[i] = vec4f(s.rho.rgb * (d + indirect[i].rgb), 0.0);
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
    if gx >= c.x && gy >= c.y && gx < c.x + c.z && gy < c.y + c.w {
        let g = gathers[page.at.x + (gy - c.y) * c.z + (gx - c.x)];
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
    }
    words[page.at.y + id.y * page.at.z + id.x] = rgb9e5(drawn);
}
