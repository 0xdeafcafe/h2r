// The light bake's paths on the GPU (gpu-lightmaps.md, "The bake", step 5):
// the wavefront around trace.wgsl. `paths::path` is the oracle; every
// draw from a texel's stream is made in its order, so the same seeds give
// the same paths up to the device's float rounding.
//
// One slot a path. A pass is: generate, then three rounds of trace and
// shade, the first two with a round of shadow rays (trace, resolve), then
// emit, which writes each slot's sample for the CPU's accumulator.
//
// Each entry point uses only some of the bindings; the pipelines take
// their layouts from the shader, so each binds at most six storage
// buffers.
//
// Compaction (gpu_paths::PathTracer::trace_compacted): after the first
// round most paths have left the level or ended, and a dead ray still
// holds its SIMD lane while its neighbours walk. `compact` gathers the
// live rays of a round (a limit above 0) to the front of `dense`, keeping
// each workgroup's together, and writes a dead slot's miss (what the walk
// gives a ray with a limit of 0) itself; `settle` pads the last workgroup
// with dead rays and writes the dispatch's workgroups; the tracer walks
// `dense`; `scatter` returns each hit to its slot. A ray's hit does not
// depend on where it sits, so the samples are the ones the full dispatch
// gives.

struct Params {
    count: u32,
    groups_x: u32,
    pass_index: u32,
    stride: u32,
    tris: u32,
    tri_count: u32,
    looks: u32,
    look_count: u32,
    suns: u32,
    sun_count: u32,
    lights: u32,
    light_count: u32,
    sky_dirs: u32,
    bins: u32,
    sky_table: u32,
    sky_entries: u32,
    cluster_sky: u32,
    clusters: u32,
    hash: u32,
    hash_mask: u32,
    surfels: u32,
    surfel_count: u32,
    cell: f32,
    pad: u32,
}

struct Ray {
    origin: vec3<f32>,
    limit: f32,
    dir: vec3<f32>,
    pad: u32,
}

struct Hit {
    tri: u32,
    t: f32,
    uv: vec2<f32>,
}

// A covered texel: its triangle's own normal, its key and sky, and its
// tangent frame about the smooth normal. Its 16 footprint points are in
// `points`, 48 floats a texel.
struct TexelIn {
    flat: vec3<f32>,
    key: u32,
    t: vec3<f32>,
    sky: u32,
    b: vec3<f32>,
    pad0: u32,
    n: vec3<f32>,
    pad1: u32,
}

struct Path {
    o: vec3<f32>,
    key: u32,
    d: vec3<f32>,
    // The numbers drawn from the stream so far.
    drawn: u32,
    through: vec3<f32>,
    depth: u32,
    sum: vec3<f32>,
    flags: u32,
    // The first ray in the texel's tangent frame.
    dir0: vec3<f32>,
    // The sky of the surface the current ray left.
    sky: u32,
}

struct Sample {
    dir: vec3<f32>,
    buried: u32,
    radiance: vec3<f32>,
    pad: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> blob: array<u32>;
@group(0) @binding(2) var<storage, read> texels: array<TexelIn>;
@group(0) @binding(3) var<storage, read> chosen: array<u32>;
@group(0) @binding(4) var<storage, read_write> paths: array<Path>;
@group(0) @binding(5) var<storage, read_write> rays: array<Ray>;
@group(0) @binding(6) var<storage, read> hits: array<Hit>;
@group(0) @binding(7) var<storage, read_write> shadows: array<Ray>;
@group(0) @binding(8) var<storage, read_write> pending: array<vec4<f32>>;
@group(0) @binding(9) var<storage, read> shadow_hits: array<Hit>;
@group(0) @binding(10) var<storage, read_write> samples: array<Sample>;
@group(0) @binding(11) var<storage, read> points: array<f32>;

// The compaction's own: the slots a round's rays fill and their groups
// along x; the round's rays are bound at 5 (paths or shadows).
struct Compact {
    count: u32,
    groups_x: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(12) var<uniform> cparams: Compact;
@group(0) @binding(14) var<storage, read_write> slot_hits: array<Hit>;
@group(0) @binding(15) var<storage, read_write> dense: array<Ray>;
@group(0) @binding(16) var<storage, read_write> order: array<u32>;
@group(0) @binding(17) var<storage, read_write> counter: array<atomic<u32>>;
@group(0) @binding(18) var<storage, read_write> args: array<u32>;
@group(0) @binding(19) var<storage, read> dense_hits: array<Hit>;

var<workgroup> live_count: atomic<u32>;
var<workgroup> live_base: u32;

const MISS: u32 = 0xffffffffu;
const FRONT: u32 = 0x80000000u;
const NONE: u32 = 0xffffffffu;
// paths::LIFT, and transport's lift for the placed lights' rays.
const LIFT: f32 = 2e-3;
const LIGHT_LIFT: f32 = 1e-3;
const FAR: f32 = 1e30;
const PI: f32 = 3.14159265358979;
const TAU: f32 = 6.28318530717959;
const ALIVE: u32 = 1u;
const BURIED: u32 = 2u;

fn slot(wg: vec3<u32>, li: u32) -> u32 {
    return (wg.y * params.groups_x + wg.x) * 64u + li;
}

// transport::hash01.
fn hash01(x0: u32) -> f32 {
    var x = x0;
    x = x ^ (x >> 16u);
    x = x * 0x7feb352du;
    x = x ^ (x >> 15u);
    x = x * 0x846ca68bu;
    x = x ^ (x >> 16u);
    return f32(x >> 8u) / 16777216.0;
}

// paths::Stream::next.
fn next(key: u32, drawn: ptr<function, u32>) -> f32 {
    *drawn = *drawn + 1u;
    return hash01((key + *drawn * 0x9e3779b9u) * 0x85ebca6bu);
}

fn word_f(i: u32) -> f32 {
    return bitcast<f32>(blob[i]);
}

fn word_v3(i: u32) -> vec3<f32> {
    return vec3<f32>(word_f(i), word_f(i + 1u), word_f(i + 2u));
}

// flat::Ray::new.
fn make_ray(o: vec3<f32>, d: vec3<f32>, limit: f32) -> Ray {
    var r: Ray;
    r.origin = o;
    r.limit = min(limit, FAR);
    r.dir = select(d, vec3<f32>(0.0), abs(d) < vec3<f32>(1e-20));
    r.pad = 0u;
    return r;
}

// A ray trace.wgsl misses at once: parallel to every axis, outside every box.
fn dead() -> Ray {
    var r: Ray;
    r.origin = vec3<f32>(FAR);
    r.limit = 0.0;
    r.dir = vec3<f32>(0.0);
    r.pad = 0u;
    return r;
}

// paths::cosine.
fn cosine(u: f32, v: f32) -> vec3<f32> {
    let r = sqrt(u);
    let a = TAU * v;
    return vec3<f32>(r * cos(a), r * sin(a), sqrt(max(1.0 - u, 0.0)));
}

// paths::about then paths::to_world: `d` from the frame about `n`.
fn around(n: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let s = select(1.0, -1.0, (bitcast<u32>(n.z) & 0x80000000u) != 0u);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    let e1 = vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x);
    let e2 = vec3<f32>(b, s + n.y * n.y * a, -n.y);
    return e1 * d.x + e2 * d.y + n * d.z;
}

// cache::sky_radiance: the nearest bin, ties to the lower.
fn sky_radiance(which: u32, d: vec3<f32>) -> vec3<f32> {
    if (which == NONE || params.bins == 0u) {
        return vec3<f32>(0.0);
    }
    var best = 0u;
    var best_dot = dot(d, word_v3(params.sky_dirs));
    for (var b = 1u; b < params.bins; b = b + 1u) {
        let x = dot(d, word_v3(params.sky_dirs + b * 4u));
        if (x > best_dot) {
            best = b;
            best_dot = x;
        }
    }
    let e = which * params.bins + best;
    if (e >= params.sky_entries) {
        return vec3<f32>(0.0);
    }
    return word_v3(params.sky_table + e * 4u);
}

fn sky_of_cluster(c: u32) -> u32 {
    if (c >= params.clusters) {
        return NONE;
    }
    return blob[params.cluster_sky + c];
}

// gpu_paths::cell_hash.
fn cell_hash(cluster: u32, facing: u32, at: vec3<i32>) -> u32 {
    var h = cluster * 0x9e3779b1u;
    h = (h ^ facing) * 0x85ebca6bu;
    h = (h ^ bitcast<u32>(at.x)) * 0xc2b2ae35u;
    h = (h ^ bitcast<u32>(at.y)) * 0x27d4eb2fu;
    h = (h ^ bitcast<u32>(at.z)) * 0x165667b1u;
    return h ^ (h >> 15u);
}

// The surfel of a cell, or NONE: the table is open addressing with linear
// probes and always has an empty entry.
fn find(cluster: u32, facing: u32, at: vec3<i32>) -> u32 {
    var s = cell_hash(cluster, facing, at) & params.hash_mask;
    for (var probe = 0u; probe <= params.hash_mask; probe = probe + 1u) {
        let e = params.hash + s * 8u;
        let index = blob[e + 5u];
        if (index == NONE) {
            return NONE;
        }
        if (blob[e] == cluster && blob[e + 1u] == facing && bitcast<i32>(blob[e + 2u]) == at.x
            && bitcast<i32>(blob[e + 3u]) == at.y && bitcast<i32>(blob[e + 4u]) == at.z) {
            return index;
        }
        s = (s + 1u) & params.hash_mask;
    }
    return NONE;
}

// paths::SolvedTail: the solved radiance of the surfel of the point's cell
// (transport::Cell::of), else of the nearest surfel in the 26 cells about
// it, ties to the lower index; dark with none.
fn tail(cluster: u32, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if (params.surfel_count == 0u) {
        return vec3<f32>(0.0);
    }
    // The normal's major axis, ties to the later (Iterator::max_by).
    let a = abs(n);
    var k = 0u;
    var ak = a.x;
    if (a.y >= ak) {
        k = 1u;
        ak = a.y;
    }
    if (a.z >= ak) {
        k = 2u;
    }
    let nk = select(select(n.x, n.y, k == 1u), n.z, k == 2u);
    let facing = k * 2u + select(0u, 1u, nk < 0.0);
    let at = vec3<i32>(floor(p / params.cell));
    var index = find(cluster, facing, at);
    if (index == NONE) {
        var best_d = 0.0;
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            for (var dy = -1; dy <= 1; dy = dy + 1) {
                for (var dz = -1; dz <= 1; dz = dz + 1) {
                    let i = find(cluster, facing, at + vec3<i32>(dx, dy, dz));
                    if (i == NONE) {
                        continue;
                    }
                    let dd = length(word_v3(params.surfels + i * 8u) - p);
                    if (index == NONE || dd < best_d || (dd == best_d && i < index)) {
                        index = i;
                        best_d = dd;
                    }
                }
            }
        }
    }
    if (index == NONE || index >= params.surfel_count) {
        return vec3<f32>(0.0);
    }
    return word_v3(params.surfels + index * 8u + 4u);
}

// paths::disc_dir, with the sun's frame and the disc's tangent stored.
fn disc(s: u32, u: f32, v: f32) -> vec3<f32> {
    let d = word_v3(s);
    let e1 = word_v3(s + 4u);
    let spread = word_f(s + 7u);
    let e2 = word_v3(s + 8u);
    let r = spread * sqrt(u);
    let a = TAU * v;
    return normalize(d + e1 * (r * cos(a)) + e2 * (r * sin(a)));
}

// crate::Cone::profile without a gel: the share at `offset` (receiver less
// light), or -1 outside the frustum.
fn cone_fade(l: u32, offset: vec3<f32>) -> f32 {
    let axis = word_v3(l + 8u);
    let falloff = word_f(l + 11u);
    let right = word_v3(l + 12u);
    let cutoff = word_f(l + 15u);
    let up = word_v3(l + 16u);
    let slopes = vec2<f32>(word_f(l + 20u), word_f(l + 21u));
    let near = vec2<f32>(word_f(l + 22u), word_f(l + 23u));
    let z = dot(offset, axis);
    if (!(z > 0.0 && z < cutoff)) {
        return -1.0;
    }
    if (!(abs(dot(offset, right)) <= slopes.x * z + near.x)
        || !(abs(dot(offset, up)) <= slopes.y * z + near.y)) {
        return -1.0;
    }
    if (z <= falloff) {
        return 1.0;
    }
    return (cutoff - z) / (cutoff - falloff);
}

// light_bake::offset: the lift along n, and each coordinate moved
// |p| * RELATIVE_BIAS more to n's side.
const RELATIVE_BIAS: f32 = 2e-7;
fn lift_off(p: vec3<f32>, n: vec3<f32>, lift: f32) -> vec3<f32> {
    return p + n * lift + sign(n) * abs(p) * RELATIVE_BIAS;
}

@compute @workgroup_size(64)
fn generate(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = slot(wg, li);
    if (i >= params.count) {
        return;
    }
    let c = chosen[i];
    let tx = texels[c];
    let key = tx.key;
    var drawn = 0u;
    // paths::sample: the R2 sequence shifted by the texel.
    let pass_f = f32(params.pass_index);
    let u = fract(0.5 + pass_f * 0.7548777 + hash01(key ^ 0x1b873593u));
    let v = fract(0.5 + pass_f * 0.5698403 + hash01(key ^ 0x7f4a7c15u));
    let k = u32(next(key, &drawn) * 16.0) % 16u;
    let dir = cosine(u, v);
    let at = c * 48u + k * 3u;
    let start = vec3<f32>(points[at], points[at + 1u], points[at + 2u]);
    let o = lift_off(start, tx.flat, LIFT);
    // paths::above: a direction behind the triangle's own plane is
    // mirrored in front of it.
    var d = tx.t * dir.x + tx.b * dir.y + tx.n * dir.z;
    let behind = dot(d, tx.flat);
    if (behind < 0.0) {
        d = d - tx.flat * (2.0 * behind);
    }
    var p: Path;
    p.o = o;
    p.key = key;
    p.d = d;
    p.drawn = drawn;
    p.through = vec3<f32>(1.0);
    p.depth = 0u;
    p.sum = vec3<f32>(0.0);
    p.flags = ALIVE;
    p.dir0 = dir;
    p.sky = tx.sky;
    paths[i] = p;
    rays[i] = make_ray(o, d, FAR);
}

@compute @workgroup_size(64)
fn shade(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = slot(wg, li);
    if (i >= params.count) {
        return;
    }
    let base = i * params.stride;
    rays[i] = dead();
    for (var s = 0u; s < params.stride; s = s + 1u) {
        shadows[base + s] = dead();
        pending[base + s] = vec4<f32>(0.0);
    }
    var p = paths[i];
    if ((p.flags & ALIVE) == 0u) {
        return;
    }
    let depth = p.depth;
    // Ended unless it bounces.
    p.flags = p.flags & ~ALIVE;
    let h = hits[i];
    if (h.tri == MISS) {
        p.sum = p.sum + p.through * sky_radiance(p.sky, p.d);
        paths[i] = p;
        return;
    }
    let tri = h.tri & ~FRONT;
    let at = params.tris + tri * 8u;
    let front = (h.tri & FRONT) != 0u;
    // A back face is a leak: dark. A card's (word 6, `World::is_card`) is
    // not: it lights and bounces off the side the ray met.
    if (!front && (tri >= params.tri_count || blob[at + 6u] == 0u)) {
        if (depth == 0u) {
            p.flags = p.flags | BURIED;
        }
        paths[i] = p;
        return;
    }
    if (tri >= params.tri_count || blob[at + 5u] == 0u) {
        paths[i] = p;
        return;
    }
    let own = word_v3(at);
    var n = own;
    if (dot(n, p.d) > 0.0) {
        n = -n;
    }
    let material = blob[at + 3u];
    let cluster = blob[at + 4u];
    let pos = p.o + p.d * h.t;
    if (depth == 2u) {
        // A card's one surfel faces its own normal, whichever side.
        p.sum = p.sum + p.through * tail(cluster, pos, select(own, n, front));
        paths[i] = p;
        return;
    }
    var albedo = vec3<f32>(0.0);
    var glow = vec3<f32>(0.0);
    if (material < params.look_count) {
        let l = params.looks + material * 8u;
        albedo = word_v3(l);
        glow = word_v3(l + 4u);
    }
    p.sum = p.sum + p.through * glow;
    // paths::direct: a shadow ray to each sun and to one chosen light,
    // their light held until the ray is traced.
    var drawn = p.drawn;
    let lit = p.through * albedo / PI;
    let o = pos + n * LIFT;
    for (var k = 0u; k < params.sun_count; k = k + 1u) {
        let s = params.suns + k * 16u;
        let u = next(p.key, &drawn);
        let v = next(p.key, &drawn);
        if (blob[s + 3u] == 0u) {
            continue;
        }
        let dir = disc(s, u, v);
        let c = dot(n, dir);
        if (c > 0.0) {
            shadows[base + k] = make_ray(o, dir, FAR);
            pending[base + k] = vec4<f32>(lit * word_v3(s + 12u) * c, 0.0);
        }
    }
    if (params.light_count > 0u) {
        let lights_n = params.light_count;
        let j = min(u32(next(p.key, &drawn) * f32(lights_n)), lights_n - 1u);
        let l = params.lights + j * 24u;
        let lo = pos + n * LIGHT_LIFT;
        let to = word_v3(l) - lo;
        let dist = length(to);
        if (dist > 0.0) {
            let dir = to / dist;
            let facing = dot(n, dir);
            var share = -1.0;
            if (blob[l + 7u] == 0u) {
                let radius = word_f(l + 3u);
                if (dist < radius && facing > 0.0) {
                    share = facing * (1.0 - dist / radius);
                }
            } else {
                let fade = cone_fade(l, -to);
                if (fade >= 0.0 && facing > 0.0) {
                    share = facing * fade;
                }
            }
            if (share >= 0.0) {
                let at_light = base + params.sun_count;
                shadows[at_light] = make_ray(lo, dir, dist);
                pending[at_light] = vec4<f32>(lit * word_v3(l + 4u) * (share * f32(lights_n)), 0.0);
            }
        }
    }
    p.through = p.through * albedo;
    if (all(p.through <= vec3<f32>(0.0))) {
        p.drawn = drawn;
        paths[i] = p;
        return;
    }
    let u = next(p.key, &drawn);
    let v = next(p.key, &drawn);
    p.o = pos + n * LIFT;
    p.d = around(n, cosine(u, v));
    p.drawn = drawn;
    p.depth = depth + 1u;
    p.sky = sky_of_cluster(cluster);
    p.flags = p.flags | ALIVE;
    paths[i] = p;
    rays[i] = make_ray(p.o, p.d, FAR);
}

@compute @workgroup_size(64)
fn resolve(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = slot(wg, li);
    if (i >= params.count) {
        return;
    }
    var sum = paths[i].sum;
    for (var s = 0u; s < params.stride; s = s + 1u) {
        let k = i * params.stride + s;
        if (shadow_hits[k].tri == MISS) {
            sum = sum + pending[k].xyz;
        }
    }
    paths[i].sum = sum;
}

@compute @workgroup_size(64)
fn emit(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = slot(wg, li);
    if (i >= params.count) {
        return;
    }
    let p = paths[i];
    var out: Sample;
    out.dir = p.dir0;
    out.buried = (p.flags & BURIED) >> 1u;
    out.radiance = p.sum;
    out.pad = 0u;
    samples[i] = out;
}

// The round's live rays to the front of `dense`, their slots in `order`;
// a dead slot's hit is the miss. `counter[0]` is cleared before.
@compute @workgroup_size(64)
fn compact(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = (wg.y * cparams.groups_x + wg.x) * 64u + li;
    if (li == 0u) {
        atomicStore(&live_count, 0u);
    }
    workgroupBarrier();
    var live = false;
    var at = 0u;
    if (i < cparams.count) {
        if (rays[i].limit > 0.0) {
            live = true;
            at = atomicAdd(&live_count, 1u);
        } else {
            var h: Hit;
            h.tri = MISS;
            h.t = 0.0;
            h.uv = vec2<f32>(0.0);
            slot_hits[i] = h;
        }
    }
    workgroupBarrier();
    if (li == 0u) {
        live_base = atomicAdd(&counter[0], atomicLoad(&live_count));
    }
    let base = workgroupUniformLoad(&live_base);
    if (live) {
        dense[base + at] = rays[i];
        order[base + at] = i;
    }
}

// Dead rays to the end of the last workgroup of live ones, and that
// many workgroups along x for the trace and the scatter.
@compute @workgroup_size(64)
fn settle(@builtin(local_invocation_index) li: u32) {
    let n = atomicLoad(&counter[0]);
    let groups = (n + 63u) / 64u;
    let k = n + li;
    if (k < groups * 64u) {
        dense[k] = dead();
    }
    if (li == 0u) {
        args[0] = groups;
        args[1] = 1u;
        args[2] = 1u;
    }
}

// Each live ray's hit back to its slot.
@compute @workgroup_size(64)
fn scatter(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let j = wg.x * 64u + li;
    if (j >= atomicLoad(&counter[0])) {
        return;
    }
    slot_hits[order[j]] = dense_hits[j];
}
