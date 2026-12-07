// The light bake's closest-hit tracer (gpu-lightmaps.md, slice 1): one
// ray an invocation through the flattened BVH (crate::flat), Möller–Trumbore
// on both faces, the materials' coverage masks as the alpha test. The
// same walk and arithmetic as flat::Scene::closest and bvh::Bvh::closest:
// the nearest covered hit in (after, limit], ties to the lower input index.
// `after` is 0 for a ray from its origin; the transport sets it to a hit
// the CPU's cutout let through, to go on past it (flat::Ray::after).

struct Params {
    count: u32,
    groups_x: u32,
    nodes: u32,
    materials: u32,
}

struct Node {
    lo: vec3<f32>,
    a: u32,
    hi: vec3<f32>,
    b: u32,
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
@group(0) @binding(1) var<storage, read> nodes: array<Node>;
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
fn slab(n: u32, o: vec3<f32>, d: vec3<f32>, inv: vec3<f32>, far: f32) -> f32 {
    let lo = nodes[n].lo;
    let hi = nodes[n].hi;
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

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = (wg.y * params.groups_x + wg.x) * 64u + li;
    if (i >= params.count) {
        return;
    }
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
    var sp = 0u;
    if (params.nodes > 0u) {
        stack[0] = 0u;
        sp = 1u;
    }
    while (sp > 0u) {
        sp = sp - 1u;
        let n = nodes[stack[sp]];
        if (slab(stack[sp], o, d, inv, far) < 0.0) {
            continue;
        }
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
            }
        } else {
            let ta = slab(n.a, o, d, inv, far);
            let tb = slab(n.b, o, d, inv, far);
            // The farther goes on first, so the nearer is walked first.
            if (ta >= 0.0 && tb >= 0.0) {
                if (ta <= tb) {
                    stack[sp] = n.b;
                    stack[sp + 1u] = n.a;
                } else {
                    stack[sp] = n.a;
                    stack[sp + 1u] = n.b;
                }
                sp = sp + 2u;
            } else if (ta >= 0.0) {
                stack[sp] = n.a;
                sp = sp + 1u;
            } else if (tb >= 0.0) {
                stack[sp] = n.b;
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
