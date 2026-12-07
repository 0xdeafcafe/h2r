// The light bake's closest-hit tracer (gpu-lightmaps.md, slice 1): one
// ray an invocation through the flattened BVH (crate::flat), Möller–Trumbore
// on both faces, the materials' coverage masks as the alpha test. The
// same walk and arithmetic as flat::Scene::closest and bvh::Bvh::closest:
// the nearest covered hit in (after, limit], ties to the lower input index.
// `after` is 0 for a ray from its origin; the transport sets it to a hit
// the CPU's cutout let through, to go on past it (flat::Ray::after).
//
// Each node holds its two children's boxes (gpu::wide_nodes), so a visit
// reads one node; the stack keeps each pushed child's entry distance, and
// a child is passed over when it is popped beyond the nearest hit so far.
// That is the test flat::Scene::closest makes on the child's own box at
// the pop (its entry does not depend on the far end), so the walk visits
// the same nodes in the same order and finds the same hit.
//
// `first_hit` (gpu::Tracer::record_any) stops at the first covered hit: for
// shadow rays, which read only whether the ray met anything. It meets
// one exactly when `main` does.

struct Params {
    count: u32,
    groups_x: u32,
    nodes: u32,
    materials: u32,
}

// An inner node: its children `a` and `b` and their boxes. A leaf: `a`
// its first triangle, `b` the count with LEAF set. The entry past the last
// node holds the root's box in `alo`, `ahi`.
struct Wide {
    alo: vec3<f32>,
    a: u32,
    ahi: vec3<f32>,
    b: u32,
    blo: vec3<f32>,
    pad0: u32,
    bhi: vec3<f32>,
    pad1: u32,
}

struct Triangle {
    a: vec3<f32>,
    index: u32,
    e: vec3<f32>,
    material: u32,
    f: vec3<f32>,
    pad: u32,
}

struct Uvs {
    a: vec2<f32>,
    b: vec2<f32>,
    c: vec2<f32>,
}

struct Ray {
    origin: vec3<f32>,
    limit: f32,
    dir: vec3<f32>,
    after: f32,
}

struct Hit {
    tri: u32,
    t: f32,
    uv: vec2<f32>,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> nodes: array<Wide>;
@group(0) @binding(2) var<storage, read> tris: array<Triangle>;
@group(0) @binding(3) var<storage, read> uvs: array<Uvs>;
@group(0) @binding(4) var<storage, read> materials: array<vec4<u32>>;
@group(0) @binding(5) var<storage, read> words: array<u32>;
@group(0) @binding(6) var<storage, read> rays: array<Ray>;
@group(0) @binding(7) var<storage, read_write> hits: array<Hit>;

const LEAF: u32 = 0x80000000u;
const FRONT: u32 = 0x80000000u;
const MISS: u32 = 0xffffffffu;
const SOLID: u32 = 0u;
const MASK: u32 = 2u;
// The build keeps every leaf within 52 levels of the root (bvh.rs,
// MAX_DEPTH: SAH splits to 24 deep, median splits below); the walk holds
// at most one node a level and one more.
const STACK: u32 = 64u;

// One axis of the slab test on the span (near, far); a missed box comes
// back with near > far. A ray parallel to the axis keeps the box only when
// its origin is within it.
fn axis(o: f32, d: f32, inv: f32, lo: f32, hi: f32, span: vec2<f32>) -> vec2<f32> {
    if (d == 0.0) {
        if (o < lo || o > hi) {
            return vec2<f32>(1.0, 0.0);
        }
        return span;
    }
    let t0 = (lo - o) * inv;
    let t1 = (hi - o) * inv;
    return vec2<f32>(max(span.x, min(t0, t1)), min(span.y, max(t0, t1)));
}

// The box's entry distance, or -1 when it is missed or beyond `far`.
fn slab(lo: vec3<f32>, hi: vec3<f32>, o: vec3<f32>, d: vec3<f32>, inv: vec3<f32>, far: f32) -> f32 {
    var span = vec2<f32>(0.0, far);
    span = axis(o.x, d.x, inv.x, lo.x, hi.x, span);
    span = axis(o.y, d.y, inv.y, lo.y, hi.y, span);
    span = axis(o.z, d.z, inv.z, lo.z, hi.z, span);
    if (span.x > span.y) {
        return -1.0;
    }
    return span.x;
}

fn texel(c: f32, size: u32) -> u32 {
    return min(u32((c - floor(c)) * f32(size)), size - 1u);
}

fn covers(material: u32, uv: vec2<f32>) -> bool {
    if (material >= params.materials) {
        return false;
    }
    let m = materials[material];
    if (m.x == SOLID) {
        return true;
    }
    if (m.x != MASK) {
        return false;
    }
    let bit = m.y + texel(uv.y, m.w) * m.z + texel(uv.x, m.z);
    return (words[bit >> 5u] & (1u << (bit & 31u))) != 0u;
}

fn walk(i: u32, stop_at_first: bool) {
    let ray = rays[i];
    let o = ray.origin;
    let d = ray.dir;
    // Unused on an axis where d is 0 (axis keeps the box by the origin).
    let inv = vec3<f32>(1.0) / select(d, vec3<f32>(1.0), d == vec3<f32>(0.0));
    var best = MISS;
    var far = ray.limit;
    // 0.0 has the bits of the 0u a ray from its origin carries.
    let after = max(ray.after, 0.0);
    var best_uv = vec2<f32>(0.0);
    var front = false;
    var stack: array<u32, STACK>;
    var near: array<f32, STACK>;
    var sp = 0u;
    if (params.nodes > 0u) {
        let root = nodes[params.nodes];
        let e = slab(root.alo, root.ahi, o, d, inv, far);
        if (e >= 0.0) {
            stack[0] = 0u;
            near[0] = e;
            sp = 1u;
        }
    }
    var found = false;
    while (sp > 0u && !found) {
        sp = sp - 1u;
        // Its box starts past the nearest hit: the miss the pop's slab
        // test gives it.
        if (near[sp] > far) {
            continue;
        }
        let n = nodes[stack[sp]];
        if ((n.b & LEAF) != 0u) {
            let end = n.a + (n.b & ~LEAF);
            for (var k = n.a; k < end; k = k + 1u) {
                let tri = tris[k];
                let p = cross(d, tri.f);
                let det = dot(tri.e, p);
                if (abs(det) < 1e-12) {
                    continue;
                }
                let r = 1.0 / det;
                let s = o - tri.a;
                let u = dot(s, p) * r;
                if (u < 0.0 || u > 1.0) {
                    continue;
                }
                let q = cross(s, tri.e);
                let v = dot(d, q) * r;
                if (v < 0.0 || u + v > 1.0) {
                    continue;
                }
                let t = dot(tri.f, q) * r;
                if (t <= after || t > far) {
                    continue;
                }
                // `best` is MISS, above every index, until a hit.
                if (!(t < far || tri.index < best)) {
                    continue;
                }
                let w = 1.0 - u - v;
                let corners = uvs[k];
                let at = corners.a * w + corners.b * u + corners.c * v;
                if (!covers(tri.material, at)) {
                    continue;
                }
                far = t;
                best = tri.index;
                best_uv = vec2<f32>(u, v);
                front = det > 0.0;
                if (stop_at_first) {
                    found = true;
                    break;
                }
            }
        } else {
            let ta = slab(n.alo, n.ahi, o, d, inv, far);
            let tb = slab(n.blo, n.bhi, o, d, inv, far);
            // The farther goes on first, so the nearer is walked first.
            if (ta >= 0.0 && tb >= 0.0) {
                if (ta <= tb) {
                    stack[sp] = n.b;
                    near[sp] = tb;
                    stack[sp + 1u] = n.a;
                    near[sp + 1u] = ta;
                } else {
                    stack[sp] = n.a;
                    near[sp] = ta;
                    stack[sp + 1u] = n.b;
                    near[sp + 1u] = tb;
                }
                sp = sp + 2u;
            } else if (ta >= 0.0) {
                stack[sp] = n.a;
                near[sp] = ta;
                sp = sp + 1u;
            } else if (tb >= 0.0) {
                stack[sp] = n.b;
                near[sp] = tb;
                sp = sp + 1u;
            }
        }
    }
    var out: Hit;
    out.tri = MISS;
    out.t = 0.0;
    out.uv = vec2<f32>(0.0);
    if (best != MISS) {
        out.tri = best | select(0u, FRONT, front);
        out.t = far;
        out.uv = best_uv;
    }
    hits[i] = out;
}

fn ray_index(wg: vec3<u32>, li: u32) -> u32 {
    return (wg.y * params.groups_x + wg.x) * 64u + li;
}

// The nearest covered hit.
@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = ray_index(wg, li);
    if (i >= params.count) {
        return;
    }
    walk(i, false);
}

// The first covered hit met: whether the ray meets anything.
@compute @workgroup_size(64)
fn first_hit(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = ray_index(wg, li);
    if (i >= params.count) {
        return;
    }
    walk(i, true);
}
