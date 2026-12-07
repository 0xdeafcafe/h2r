// The light bake's closest-hit tracer (gpu-lightmaps.md, slice 1): one
// ray an invocation through the 4-wide BVH (crate::wide), Möller–Trumbore
// on both faces, the materials' coverage masks as the alpha test. The
// same arithmetic as flat::Scene::closest and bvh::Bvh::closest: the
// nearest covered hit in (after, limit], ties to the lower input index.
// `after` is 0 for a ray from its origin; the transport sets it to a hit
// the CPU's cutout let through, to go on past it (flat::Ray::after).
//
// A node holds its four children's boxes quantised to 8 bits against its
// own, rounded outward (wide.rs), so one fetch tests four children. The
// hit children go on the stack farthest first, so the nearest is walked
// first, and each entry keeps its entry distance: it is passed over when
// it is popped beyond the nearest hit so far. A looser box only visits
// more nodes, so the walk finds the hit flat::Scene::closest_wide finds.
// The stacks are in workgroup memory, a lane's slice of 64; wide.rs holds
// the walk within STACK entries, and gpu.rs sets the constant to the
// tree's.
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

// Four children: refs (a leaf: LEAF, the count in bits 28 to 30, the first
// triangle in the low 28; a node: its index; EMPTY: none) and their boxes,
// corners in steps of 2^(e - 127) from `lo`, e a byte of `scale` an axis.
struct Node4 {
    lo: vec3<f32>,
    scale: u32,
    child: vec4<u32>,
    qlo: vec4<u32>,
    qhi: vec4<u32>,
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
@group(0) @binding(1) var<storage, read> nodes: array<Node4>;
@group(0) @binding(2) var<storage, read> tris: array<Triangle>;
@group(0) @binding(3) var<storage, read> uvs: array<Uvs>;
@group(0) @binding(4) var<storage, read> materials: array<vec4<u32>>;
@group(0) @binding(5) var<storage, read> words: array<u32>;
@group(0) @binding(6) var<storage, read> rays: array<Ray>;
@group(0) @binding(7) var<storage, read_write> hits: array<Hit>;

const LEAF: u32 = 0x80000000u;
const EMPTY: u32 = 0xffffffffu;
const FRONT: u32 = 0x80000000u;
const MISS: u32 = 0xffffffffu;
const SOLID: u32 = 0u;
const MASK: u32 = 2u;
// Past every distance a ray's entry into a box takes (the limit is under 1e30).
const NONE: f32 = 3.0e38;
// Lanes sharing the stacks, and the entries each holds (gpu.rs sets STACK).
const LANES: u32 = 64u;
const STACK: u32 = 24u;

var<workgroup> wstack: array<u32, LANES * STACK>;
var<workgroup> wnear: array<f32, LANES * STACK>;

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

// A corner in steps, a byte an axis.
fn unpack(q: u32) -> vec3<f32> {
    return vec3<f32>(f32(q & 0xffu), f32((q >> 8u) & 0xffu), f32((q >> 16u) & 0xffu));
}

// A child's entry distance, or -1 when its box is missed or beyond `far`.
// The box is rebuilt as lo + q * step, the arithmetic wide.rs rounded
// outward in (a step is a power of two: the product is exact).
fn child_near(n: Node4, stp: vec3<f32>, qlo: u32, qhi: u32, o: vec3<f32>, d: vec3<f32>, inv: vec3<f32>, far: f32) -> f32 {
    return slab(n.lo + unpack(qlo) * stp, n.lo + unpack(qhi) * stp, o, d, inv, far);
}

// Puts (kb, rb) before (ka, ra) when its key is lower.
fn sort_pair(ka: ptr<function, f32>, ra: ptr<function, u32>, kb: ptr<function, f32>, rb: ptr<function, u32>) {
    if (*kb < *ka) {
        let tk = *ka;
        *ka = *kb;
        *kb = tk;
        let tr = *ra;
        *ra = *rb;
        *rb = tr;
    }
}

fn walk(i: u32, li: u32, stop_at_first: bool) {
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
    let base = (li % LANES) * STACK;
    var sp = 0u;
    if (params.nodes > 0u) {
        wstack[base] = 0u;
        wnear[base] = 0.0;
        sp = 1u;
    }
    var found = false;
    while (sp > 0u && !found) {
        sp = sp - 1u;
        // Its box starts past the nearest hit: the miss the test at its
        // parent would give it now.
        if (wnear[base + sp] > far) {
            continue;
        }
        let r = wstack[base + sp];
        if ((r & LEAF) != 0u) {
            let first = r & 0x0fffffffu;
            let end = first + ((r >> 28u) & 7u);
            for (var k = first; k < end; k = k + 1u) {
                let tri = tris[k];
                let p = cross(d, tri.f);
                let det = dot(tri.e, p);
                if (abs(det) < 1e-12) {
                    continue;
                }
                let rd = 1.0 / det;
                let s = o - tri.a;
                let u = dot(s, p) * rd;
                if (u < 0.0 || u > 1.0) {
                    continue;
                }
                let q = cross(s, tri.e);
                let v = dot(d, q) * rd;
                if (v < 0.0 || u + v > 1.0) {
                    continue;
                }
                let t = dot(tri.f, q) * rd;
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
            let n = nodes[r];
            let e = vec3<u32>(n.scale & 0xffu, (n.scale >> 8u) & 0xffu, (n.scale >> 16u) & 0xffu);
            let stp = bitcast<vec3<f32>>(e << vec3<u32>(23u));
            var k0 = NONE;
            var k1 = NONE;
            var k2 = NONE;
            var k3 = NONE;
            var r0 = EMPTY;
            var r1 = EMPTY;
            var r2 = EMPTY;
            var r3 = EMPTY;
            if (n.child.x != EMPTY) {
                let t = child_near(n, stp, n.qlo.x, n.qhi.x, o, d, inv, far);
                if (t >= 0.0) {
                    k0 = t;
                    r0 = n.child.x;
                }
            }
            if (n.child.y != EMPTY) {
                let t = child_near(n, stp, n.qlo.y, n.qhi.y, o, d, inv, far);
                if (t >= 0.0) {
                    k1 = t;
                    r1 = n.child.y;
                }
            }
            if (n.child.z != EMPTY) {
                let t = child_near(n, stp, n.qlo.z, n.qhi.z, o, d, inv, far);
                if (t >= 0.0) {
                    k2 = t;
                    r2 = n.child.z;
                }
            }
            if (n.child.w != EMPTY) {
                let t = child_near(n, stp, n.qlo.w, n.qhi.w, o, d, inv, far);
                if (t >= 0.0) {
                    k3 = t;
                    r3 = n.child.w;
                }
            }
            // Nearest first (a four-key network); the farthest goes on
            // first, so the nearest is walked first.
            sort_pair(&k0, &r0, &k1, &r1);
            sort_pair(&k2, &r2, &k3, &r3);
            sort_pair(&k0, &r0, &k2, &r2);
            sort_pair(&k1, &r1, &k3, &r3);
            sort_pair(&k1, &r1, &k2, &r2);
            if (k3 != NONE) {
                wstack[base + sp] = r3;
                wnear[base + sp] = k3;
                sp = sp + 1u;
            }
            if (k2 != NONE) {
                wstack[base + sp] = r2;
                wnear[base + sp] = k2;
                sp = sp + 1u;
            }
            if (k1 != NONE) {
                wstack[base + sp] = r1;
                wnear[base + sp] = k1;
                sp = sp + 1u;
            }
            if (k0 != NONE) {
                wstack[base + sp] = r0;
                wnear[base + sp] = k0;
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
    walk(i, li, false);
}

// The first covered hit met: whether the ray meets anything.
@compute @workgroup_size(64)
fn first_hit(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let i = ray_index(wg, li);
    if (i >= params.count) {
        return;
    }
    walk(i, li, true);
}
