// Glamour (docs/rewrites/native-render/post/glamour.md): bloom on bright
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

// What the colour is multiplied by at scene pixel `q`: 1 less the crease,
// plus the ridge (`glamour::cavity`, `cavity_tap` and `cavity_shade` are
// the same maths, tested). Four pairs of taps a world radius apart on the
// screen; a plane's 1/w is linear across the screen, so its depth at the
// centre is the harmonic mean of a pair's, and the surface's gap from it
// is the bend. A pair stepping past the reach crosses a silhouette and is
// dropped. Sky, and taps too short to see, are left alone.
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
        if abs(a - w) > reach || abs(b - w) > reach || a <= 0. || b <= 0. {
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
    let centre = vec2i(floor(pos.xy)) * 4 + vec2i(2);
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

// A nine tap gaussian in five bilinear taps, the cavity in alpha with it.
fn blur(pos: vec4f, axis: vec2f) -> vec4f {
    let uv = uv_of(pos, tex_a);
    let d = axis / vec2f(textureDimensions(tex_a));
    var s = textureSampleLevel(tex_a, smp, uv, 0.) * 0.2270270270;
    s += textureSampleLevel(tex_a, smp, uv + d * 1.3846153846, 0.) * 0.3162162162;
    s += textureSampleLevel(tex_a, smp, uv - d * 1.3846153846, 0.) * 0.3162162162;
    s += textureSampleLevel(tex_a, smp, uv + d * 3.2307692308, 0.) * 0.0702702703;
    s += textureSampleLevel(tex_a, smp, uv - d * 3.2307692308, 0.) * 0.0702702703;
    return s;
}
@fragment fn fs_blur_h(@builtin(position) pos: vec4f) -> @location(0) vec4f { return blur(pos, vec2f(1., 0.)); }
@fragment fn fs_blur_v(@builtin(position) pos: vec4f) -> @location(0) vec4f { return blur(pos, vec2f(0., 1.)); }

@fragment fn fs_composite(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = uv_of(pos, tex_a);
    let scene = textureSampleLevel(tex_a, smp, uv, 0.);
    let near = textureSampleLevel(tex_b, smp, uv, 0.);
    let tight = near.rgb;
    let wide = textureSampleLevel(tex_c, smp, uv, 0.).rgb;
    // The cavity shapes the scene's own colour, not the light bloom adds.
    let shape = select(1., clamp(near.a, 0., 2.), p.lens.z > 0.5);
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
    // (the colour's chroma is not touched).
    if p.lens.w > 0. {
        let d = 1. / vec2f(textureDimensions(tex_a));
        let around = 0.25 * (
            luma(textureSampleLevel(tex_a, smp, uv + vec2f(d.x, 0.), 0.).rgb) +
            luma(textureSampleLevel(tex_a, smp, uv - vec2f(d.x, 0.), 0.).rgb) +
            luma(textureSampleLevel(tex_a, smp, uv + vec2f(0., d.y), 0.).rgb) +
            luma(textureSampleLevel(tex_a, smp, uv - vec2f(0., d.y), 0.).rgb));
        let detail = clamp(luma(scene.rgb) - around, -0.12, 0.12);
        c += vec3f(detail * p.lens.w);
    }
    return vec4f(clamp(c, vec3f(0.), vec3f(1.)), scene.a);
}
