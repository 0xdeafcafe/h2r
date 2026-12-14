// Glamour (docs/engine/native-render/post/glamour.md): bloom on bright
// highlights, a sun glare, a soft highlight shoulder and a mild
// contrast / saturation grade, over the scene's colour before the HUD.
//
// One bind layout serves every pass:
//   0 params (four vec4f, see `Params`)   1 linear clamp sampler
//   2 tex_a  bright pass: scene copy; blur and down passes: their source;
//            composite: scene copy
//   3 tex_b  composite: the 1/4 bloom level
//   4 tex_c  composite: the 1/16 bloom level
//   5 depth  the scene's W-buffer (view depth over far); the bright pass
//            reads it for the cavity
//
// The 1/4 level's alpha carries the cavity (glamour.md, "Depth and
// contact"): the bright pass works it out per 1/4 texel, the level's blurs
// smooth it, and the composite multiplies the scene's colour by it.
// Smoke uses the same term in an earlier pass on the opaque scene.

struct Params {
    bloom: vec4f,  // threshold, knee, level 0 gain, level 1 gain
    grade: vec4f,  // shoulder start, contrast, saturation, glare gain
    sun: vec4f,    // sun uv, 1 when the sun is ahead of the eye, width / height
    glare: vec4f,  // sun tint rgb, glare radius (of the height)
    cavity: vec4f, // crease, ridge, tap radius (world units), reach (radii)
    lens: vec4f,   // far, pixels per world unit at depth 1, 1 when drawn, sharpen strength
};
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var tex_a: texture_2d<f32>;
@group(0) @binding(3) var tex_b: texture_2d<f32>;
@group(0) @binding(4) var tex_c: texture_2d<f32>;
@group(0) @binding(5) var depth: texture_depth_2d;

@vertex fn vs(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    let v = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return vec4f(v[vertex], 0., 1.);
}

fn uv_of(pos: vec4f, tex: texture_2d<f32>) -> vec2f {
    return pos.xy / vec2f(textureDimensions(tex));
}

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// The highlights: what is above the threshold, softened by a knee, so a
// bright sky or a specular glint blooms and a mid grey does not.
fn bright(c: vec3f) -> vec3f {
    let l = luma(c);
    let t = p.bloom.x;
    let k = max(p.bloom.y, 1e-4);
    let soft = clamp(l - t + k, 0., 2. * k);
    let w = max(soft * soft / (4. * k), l - t) / max(l, 1e-4);
    return c * max(w, 0.);
}

// The uv of a texel of a target a quarter the size of `tex_a` (rounded up).
fn quarter_uv(pos: vec4f) -> vec2f {
    return pos.xy / ceil(vec2f(textureDimensions(tex_a)) / 4.);
}

// The stored depth at a scene pixel, clamped to the target.
fn stored(q: vec2i) -> f32 {
    let size = vec2i(textureDimensions(depth));
    return textureLoad(depth, clamp(q, vec2i(0), size - vec2i(1)), 0);
}

// One depth sample per quarter-resolution texel, shared by the
// bright pass, both blurs and the upsample. A normalized UV round
// trip can round a centre across a one-pixel depth discontinuity.
fn cavity_centre(texel: vec2i) -> vec2i {
    let last = vec2i(textureDimensions(depth)) - vec2i(1);
    return clamp(texel * 4 + vec2i(2), vec2i(0), last);
}

// What the colour is multiplied by at scene pixel `q`: 1 less the crease,
// plus the ridge (`glamour::cavity`, `cavity_tap` and `cavity_shade` are
// the same maths, tested). Four pairs of taps a world radius apart on the
// screen; a plane's 1/w is linear across the screen, so its depth at the
// centre is the harmonic mean of a pair's, and the surface's gap from it
// is the bend. A pair stepping past the reach crosses a silhouette and is
// dropped, and so is a pair whose own taps differ by more than
// `PAIR_STEP` radii (two taps on either side of a break are no plane).
// Sky, and taps too short to see, are left alone.
const PAIR_STEP: f32 = 2.;
// How far, relative to the centre's depth, a neighbour's may differ and
// still be smoothed with it (`glamour::EDGE_TOLERANCE`).
const EDGE_TOLERANCE: f32 = 0.03;

// The weight of a neighbour whose stored depth is `other` for a centre at
// `centre` (`glamour::depth_weight`): 1 at the same depth, 0 at a break.
fn depth_weight(centre: f32, other: f32) -> f32 {
    return max(1. - abs(other - centre) / (max(centre, 1e-4) * EDGE_TOLERANCE), 0.);
}

fn cavity(q: vec2i) -> f32 {
    if p.lens.z < 0.5 {
        return 1.;
    }
    let raw = stored(q);
    if raw >= 1. {
        return 1.;
    }
    let w = max(raw * p.lens.x, 1e-4);
    let px = p.cavity.z * p.lens.y / w;
    let t = clamp((px - 1.5) / 1.5, 0., 1.);
    let shown = t * t * (3. - 2. * t);
    if shown <= 0. {
        return 1.;
    }
    let r = min(px, 64.);
    let world = r * w / p.lens.y;
    let reach = world * p.cavity.w;
    var dirs = array(vec2f(1., 0.), vec2f(0., 1.), vec2f(0.7071, 0.7071), vec2f(0.7071, -0.7071));
    var concave = 0.;
    var convex = 0.;
    var kept = 0.;
    for (var i = 0; i < 4; i++) {
        let o = vec2i(round(dirs[i] * r));
        let a = stored(q + o) * p.lens.x;
        let b = stored(q - o) * p.lens.x;
        if abs(a - w) > reach || abs(b - w) > reach || abs(a - b) > PAIR_STEP * world || a <= 0. || b <= 0. {
            continue;
        }
        let plane = 2. / (1. / a + 1. / b);
        let gap = (w - plane) / world;
        concave += clamp(gap - 0.05, 0., 1.);
        convex += clamp(-gap - 0.05, 0., 1.);
        kept += 1.;
    }
    if kept == 0. {
        return 1.;
    }
    return 1. - p.cavity.x * shown * concave / kept + p.cavity.y * shown * convex / kept;
}

// Depth only, before smoke. The same sample and blurs as fs_bright.
@fragment fn fs_contact(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let centre = cavity_centre(vec2i(pos.xy));
    return vec4f(0., 0., 0., cavity(centre));
}

// Four bilinear taps over a 4 by 4 footprint of the source: the scene
// down to the 1/4 level, thresholded; the alpha is the cavity at the
// footprint's centre.
@fragment fn fs_bright(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let t = quarter_uv(pos);
    let d = 1. / vec2f(textureDimensions(tex_a));
    let a = textureSampleLevel(tex_a, smp, t + vec2f(-d.x, -d.y), 0.).rgb;
    let b = textureSampleLevel(tex_a, smp, t + vec2f(d.x, -d.y), 0.).rgb;
    let c = textureSampleLevel(tex_a, smp, t + vec2f(-d.x, d.y), 0.).rgb;
    let e = textureSampleLevel(tex_a, smp, t + vec2f(d.x, d.y), 0.).rgb;
    // Average after the threshold, so one hot texel does not flicker.
    let centre = cavity_centre(vec2i(pos.xy));
    return vec4f(0.25 * (bright(a) + bright(b) + bright(c) + bright(e)), cavity(centre));
}

// Four bilinear taps: the 1/4 level down to the 1/16 one.
@fragment fn fs_down(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let t = quarter_uv(pos);
    let d = 1. / vec2f(textureDimensions(tex_a));
    let s = 0.25 * (
        textureSampleLevel(tex_a, smp, t + vec2f(-d.x, -d.y), 0.).rgb +
        textureSampleLevel(tex_a, smp, t + vec2f(d.x, -d.y), 0.).rgb +
        textureSampleLevel(tex_a, smp, t + vec2f(-d.x, d.y), 0.).rgb +
        textureSampleLevel(tex_a, smp, t + vec2f(d.x, d.y), 0.).rgb);
    return vec4f(s, 1.);
}

// The stored depth under a uv of the (smaller) level being read.
fn stored_at(uv: vec2f) -> f32 {
    return stored(vec2i(uv * vec2f(textureDimensions(depth))));
}

// A nine tap gaussian in five bilinear taps. The cavity in alpha is
// smoothed depth-aware: a tap whose depth is across a break from the
// centre's does not contribute, so a crease's dark does not smear onto the
// surface in front of or behind it (`depth_weight`).
fn blur(pos: vec4f, axis: vec2f) -> vec4f {
    let uv = uv_of(pos, tex_a);
    let d = axis / vec2f(textureDimensions(tex_a));
    var offsets = array(0., 1.3846153846, -1.3846153846, 3.2307692308, -3.2307692308);
    var weights = array(0.2270270270, 0.3162162162, 0.3162162162, 0.0702702703, 0.0702702703);
    // The centre belongs to its own surface unconditionally. Even if
    // all four neighbours are rejected the normalized term is its alpha.
    let texel = clamp(vec2i(pos.xy), vec2i(0), vec2i(textureDimensions(tex_a)) - vec2i(1));
    let middle = textureLoad(tex_a, texel, 0);
    var s = middle * weights[0];
    var cavity_sum = middle.a * weights[0];
    var cavity_weight = weights[0];
    let aware = p.lens.z > 0.5;
    var centre = 0.;
    if aware {
        centre = stored(cavity_centre(texel));
    }
    for (var i = 1; i < 5; i++) {
        let at = uv + d * offsets[i];
        let tap = textureSampleLevel(tex_a, smp, at, 0.);
        s += tap * weights[i];
        if !aware {
            continue;
        }
        let k = depth_weight(centre, stored_at(at));
        cavity_sum += tap.a * weights[i] * k;
        cavity_weight += weights[i] * k;
    }
    return vec4f(s.rgb, cavity_sum / cavity_weight);
}
@fragment fn fs_blur_h(@builtin(position) pos: vec4f) -> @location(0) vec4f { return blur(pos, vec2f(1., 0.)); }
@fragment fn fs_blur_v(@builtin(position) pos: vec4f) -> @location(0) vec4f { return blur(pos, vec2f(0., 1.)); }

// The 1/4 level's cavity at a full-size pixel: the four nearest texels,
// bilinear weighted and each also weighted by how near its depth is to the
// pixel's (`depth_weight`), so a pixel does not read the cavity of a
// surface across a depth break. `plain` (the bilinear read) when no texel
// is at the pixel's depth.
fn cavity_at(pos: vec4f, uv: vec2f, plain: f32) -> f32 {
    let size = vec2f(textureDimensions(tex_b));
    let grid = uv * size - 0.5;
    let base = floor(grid);
    let f = grid - base;
    let own = stored(vec2i(floor(pos.xy)));
    var sum = 0.;
    var total = 0.;
    for (var i = 0; i < 4; i++) {
        let o = vec2f(f32(i & 1), f32(i >> 1));
        let t = clamp(vec2i(base + o), vec2i(0), vec2i(size) - vec2i(1));
        let k = select(1. - f.x, f.x, (i & 1) == 1) * select(1. - f.y, f.y, (i >> 1) == 1);
        // The depth the texel's cavity was worked out at (`fs_bright`).
        let w = k * depth_weight(own, stored(cavity_centre(t)));
        sum += w * textureLoad(tex_b, t, 0).a;
        total += w;
    }
    if total <= 1e-3 {
        return plain;
    }
    return sum / total;
}

// The scene target is unorm. Split a factor in [0, 2] into two
// in-range components so a lifted ridge survives source clamping.
// The RGB-only blend is src.rgb * dst.rgb + dst.rgb * src.a.
@fragment fn fs_apply_contact(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = pos.xy / vec2f(textureDimensions(depth));
    let plain = textureSampleLevel(tex_b, smp, uv, 0.).a;
    let shape = clamp(cavity_at(pos, uv, plain), 0., 2.);
    return vec4f(vec3f(max(0., shape - 1.)), min(1., shape));
}

@fragment fn fs_composite(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = uv_of(pos, tex_a);
    let scene = textureSampleLevel(tex_a, smp, uv, 0.);
    let near = textureSampleLevel(tex_b, smp, uv, 0.);
    let tight = near.rgb;
    let wide = textureSampleLevel(tex_c, smp, uv, 0.).rgb;
    // The cavity shapes the scene's own colour, not the light bloom adds.
    var shape = 1.;
    if p.lens.z > 0.5 {
        shape = clamp(cavity_at(pos, uv, near.a), 0., 2.);
    }
    var c = scene.rgb * shape + tight * p.bloom.z + wide * p.bloom.w;

    // The sun's glare: a warm halo and a tighter core around the sun's
    // place on screen, as strong as the sun is bright there (the wide
    // bloom at the sun is the sky's, and is dark where a wall covers it).
    if p.sun.z > 0.5 {
        let at = clamp(p.sun.xy, vec2f(0.), vec2f(1.));
        let seen = luma(textureSampleLevel(tex_c, smp, at, 0.).rgb);
        let shown = smoothstep(0.05, 0.35, seen);
        let d = (uv - p.sun.xy) * vec2f(p.sun.w, 1.);
        let r = length(d) / max(p.glare.w, 1e-3);
        let halo = exp(-r * r * 2.) * 0.55 + 0.45 / (1. + 18. * r * r);
        c += p.glare.rgb * (halo * shown * p.grade.w);
    }

    // The highlight shoulder: unchanged below `start`, rolled off above it
    // so the added light never clips to a flat white.
    let start = p.grade.x;
    let above = max(c - vec3f(start), vec3f(0.));
    c = min(c, vec3f(start)) + (1. - start) * (vec3f(1.) - exp(-above / (1. - start)));
    c = clamp(c, vec3f(0.), vec3f(1.));

    // Contrast: a blend towards the smoothstep S-curve; saturation about luma.
    let s = c * c * (vec3f(3.) - 2. * c);
    c = mix(c, s, p.grade.y);
    c = mix(vec3f(luma(c)), c, p.grade.z);

    // Sharpen, on luma only: the pixel's luma less its four neighbours'
    // mean, clamped so a hard edge does not ring, added to every channel
    // (the colour's chroma is not touched). The sharpened luma stays within
    // the neighbourhood's own darkest and brightest, so an edge pixel that
    // is already the darkest (a rock's rim against the sky) is not pushed
    // darker, and the sharpen draws no line.
    if p.lens.w > 0. {
        let d = 1. / vec2f(textureDimensions(tex_a));
        let l0 = luma(scene.rgb);
        let n0 = luma(textureSampleLevel(tex_a, smp, uv + vec2f(d.x, 0.), 0.).rgb);
        let n1 = luma(textureSampleLevel(tex_a, smp, uv - vec2f(d.x, 0.), 0.).rgb);
        let n2 = luma(textureSampleLevel(tex_a, smp, uv + vec2f(0., d.y), 0.).rgb);
        let n3 = luma(textureSampleLevel(tex_a, smp, uv - vec2f(0., d.y), 0.).rgb);
        let around = 0.25 * (n0 + n1 + n2 + n3);
        let lo = min(min(min(n0, n1), min(n2, n3)), l0);
        let hi = max(max(max(n0, n1), max(n2, n3)), l0);
        let detail = clamp(l0 - around, -0.12, 0.12);
        let sharpened = clamp(l0 + detail * p.lens.w, lo, hi);
        c += vec3f(sharpened - l0);
    }
    return vec4f(clamp(c, vec3f(0.), vec3f(1.)), scene.a);
}
