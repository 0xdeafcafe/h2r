// Ambient Occlusion: Contact (docs/engine/native-render/post/graphics-options.md, "Ambient
// Occlusion"). Two passes over the scene's W-buffer depth:
//
//   fs_occlusion  half resolution, one texel per 2x2 of the scene. A texel
//                 is lit only where its surface lies within two radii of an
//                 object's bounding sphere (the mask); there eight taps
//                 around it, in a disc whose screen size is a fixed world
//                 radius, each add the shade of what stands above the
//                 surface's tangent plane. Writes 1.0 (no shade) everywhere
//                 else.
//   fs_apply      full resolution. Takes the four nearest half-resolution
//                 texels, weighted by how near their view depth is to the
//                 pixel's (so a silhouette does not bleed), and multiplies
//                 the scene colour by the result (the blend state).
//
// View space: x right, y up, the camera looks down -z; the stored depth is
// the view depth over `far` (the game's W-buffer). Positions come back from
// the projection's own terms (xs, ys, dx, dy of `RenderCamera::projection`).

struct Params {
    // xs, ys, dx, dy of the projection.
    proj: vec4f,
    // far, strength, the world radius of a tap's disc as a share of the
    // sphere's, unused.
    depth: vec4f,
    // The view's rectangle in the scene's texels: x, y, width, height.
    rect: vec4f,
    // The sphere count, the half-resolution target's width and height.
    counts: vec4f,
    // View-space centre and radius of each object's bounding sphere.
    spheres: array<vec4f, 64>,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var scene_depth: texture_depth_2d;
@group(0) @binding(2) var half_occlusion: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

fn view_depth(q: vec2i) -> f32 {
    return textureLoad(scene_depth, q, 0) * params.depth.x;
}

fn in_view(q: vec2i) -> bool {
    let f = vec2f(q);
    return f.x >= params.rect.x && f.y >= params.rect.y
        && f.x < params.rect.x + params.rect.z && f.y < params.rect.y + params.rect.w;
}

// The view-space position of the surface at scene texel `q`.
fn view_pos(q: vec2i) -> vec3f {
    let w = view_depth(q);
    let ndc = vec2f(
        2.0 * (f32(q.x) + 0.5 - params.rect.x) / params.rect.z - 1.0,
        1.0 - 2.0 * (f32(q.y) + 0.5 - params.rect.y) / params.rect.w,
    );
    let ax = (ndc.x + params.proj.z) / params.proj.x;
    let ay = (ndc.y + params.proj.w) / params.proj.y;
    return vec3f(w * ax, w * ay, -w);
}

@fragment
fn fs_occlusion(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let q = vec2i(frag.xy) * 2;
    if (!in_view(q) || textureLoad(scene_depth, q, 0) >= 1.0) {
        return vec4f(1.0);
    }
    let p = view_pos(q);

    // The mask: how near the surface is to an object, and that object's size.
    var mask = 0.0;
    var size = 0.0;
    let n = u32(params.counts.x);
    for (var i = 0u; i < n; i = i + 1u) {
        let s = params.spheres[i];
        // Past two radii the mask is 0 and cannot beat `mask`: skip the root.
        let to = p - s.xyz;
        if (dot(to, to) >= 4.0 * s.w * s.w) {
            continue;
        }
        let m = 1.0 - smoothstep(s.w, 2.0 * s.w, length(to));
        if (m > mask) {
            mask = m;
            size = s.w;
        }
    }
    if (mask <= 0.0) {
        return vec4f(1.0);
    }

    // The normal from the depth's own derivatives: the smaller step on each axis.
    let px = view_pos(q + vec2i(1, 0));
    let nx = view_pos(q - vec2i(1, 0));
    let py = view_pos(q + vec2i(0, 1));
    let ny = view_pos(q - vec2i(0, 1));
    var dx = p - nx;
    if (abs(px.z - p.z) < abs(p.z - nx.z)) {
        dx = px - p;
    }
    var dy = p - ny;
    if (abs(py.z - p.z) < abs(p.z - ny.z)) {
        dy = py - p;
    }
    var nrm = cross(dx, dy);
    if (dot(nrm, nrm) < 1e-12) {
        return vec4f(1.0);
    }
    nrm = normalize(nrm);
    if (dot(nrm, p) > 0.0) {
        nrm = -nrm;
    }

    // Eight taps on a golden-angle spiral, turned by a 4x4 ordered pattern.
    let radius = clamp(size * params.depth.z, 0.1, 1.5);
    let reach = clamp(radius * params.proj.y * 0.5 * params.rect.w / max(-p.z, 1e-3), 2.0, 96.0);
    let turn = f32((u32(frag.x) * 7u + u32(frag.y) * 13u) & 15u) / 16.0;
    var shade = 0.0;
    for (var i = 0u; i < 8u; i = i + 1u) {
        let a = (f32(i) + turn) * 2.399963;
        let r = sqrt((f32(i) + 0.5) / 8.0);
        let t = q + vec2i(round(vec2f(cos(a), sin(a)) * r * reach));
        if (!in_view(t) || textureLoad(scene_depth, t, 0) >= 1.0) {
            continue;
        }
        let v = view_pos(t) - p;
        let d = length(v);
        if (d < 1e-4) {
            continue;
        }
        let above = max(dot(nrm, v) / d - 0.15, 0.0);
        shade = shade + above * (1.0 - smoothstep(radius, 2.0 * radius, d));
    }
    let factor = 1.0 - clamp(shade / 8.0 * params.depth.y, 0.0, 1.0) * mask;
    return vec4f(factor, factor, factor, 1.0);
}

@fragment
fn fs_apply(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let q = vec2i(frag.xy);
    let size = vec2i(params.counts.yz);
    // The four half-resolution texels around the pixel's centre; a texel's
    // sample is the scene pixel at twice its coordinates.
    let h = frag.xy * 0.5 - 0.25;
    let base = vec2i(floor(h));
    let f = h - floor(h);
    let t00 = clamp(base, vec2i(0), size - vec2i(1));
    let t10 = clamp(base + vec2i(1, 0), vec2i(0), size - vec2i(1));
    let t01 = clamp(base + vec2i(0, 1), vec2i(0), size - vec2i(1));
    let t11 = clamp(base + vec2i(1, 1), vec2i(0), size - vec2i(1));
    let o00 = textureLoad(half_occlusion, t00, 0).r;
    let o10 = textureLoad(half_occlusion, t10, 0).r;
    let o01 = textureLoad(half_occlusion, t01, 0).r;
    let o11 = textureLoad(half_occlusion, t11, 0).r;
    // Every tap unshaded: the multiply is by 1 whatever the weights are, so
    // leave the colour untouched (no depth reads, no blend read-back).
    if (min(min(o00, o10), min(o01, o11)) >= 1.0) {
        discard;
    }
    let d = textureLoad(scene_depth, q, 0);
    if (d >= 1.0) {
        discard;
    }
    let w0 = d * params.depth.x;
    let w00 = view_depth(t00 * 2);
    let w10 = view_depth(t10 * 2);
    let w01 = view_depth(t01 * 2);
    let w11 = view_depth(t11 * 2);
    let den = 0.03 * w0 + 0.01;
    let b = vec4f(
        (1.0 - f.x) * (1.0 - f.y),
        f.x * (1.0 - f.y),
        (1.0 - f.x) * f.y,
        f.x * f.y,
    );
    let wt = vec4f(w00, w10, w01, w11);
    let weight = b * (exp(-abs(wt - vec4f(w0)) / den) + vec4f(1e-4));
    let total = weight.x + weight.y + weight.z + weight.w;
    let sum = dot(weight, vec4f(o00, o10, o01, o11));
    let a = select(1.0, sum / total, total > 0.0);
    return vec4f(a, a, a, 1.0);
}
