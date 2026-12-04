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

struct Params {
    bloom: vec4f,  // threshold, knee, level 0 gain, level 1 gain
    grade: vec4f,  // shoulder start, contrast, saturation, glare gain
    sun: vec4f,    // sun uv, 1 when the sun is ahead of the eye, width / height
    glare: vec4f,  // sun tint rgb, glare radius (of the height)
};
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var tex_a: texture_2d<f32>;
@group(0) @binding(3) var tex_b: texture_2d<f32>;
@group(0) @binding(4) var tex_c: texture_2d<f32>;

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

// Four bilinear taps over a 4 by 4 footprint of the source: the scene
// down to the 1/4 level, thresholded.
@fragment fn fs_bright(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let t = quarter_uv(pos);
    let d = 1. / vec2f(textureDimensions(tex_a));
    let a = textureSampleLevel(tex_a, smp, t + vec2f(-d.x, -d.y), 0.).rgb;
    let b = textureSampleLevel(tex_a, smp, t + vec2f(d.x, -d.y), 0.).rgb;
    let c = textureSampleLevel(tex_a, smp, t + vec2f(-d.x, d.y), 0.).rgb;
    let e = textureSampleLevel(tex_a, smp, t + vec2f(d.x, d.y), 0.).rgb;
    // Average after the threshold, so one hot texel does not flicker.
    return vec4f(0.25 * (bright(a) + bright(b) + bright(c) + bright(e)), 1.);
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

// A nine tap gaussian in five bilinear taps.
fn blur(pos: vec4f, axis: vec2f) -> vec4f {
    let uv = uv_of(pos, tex_a);
    let d = axis / vec2f(textureDimensions(tex_a));
    var s = textureSampleLevel(tex_a, smp, uv, 0.).rgb * 0.2270270270;
    s += textureSampleLevel(tex_a, smp, uv + d * 1.3846153846, 0.).rgb * 0.3162162162;
    s += textureSampleLevel(tex_a, smp, uv - d * 1.3846153846, 0.).rgb * 0.3162162162;
    s += textureSampleLevel(tex_a, smp, uv + d * 3.2307692308, 0.).rgb * 0.0702702703;
    s += textureSampleLevel(tex_a, smp, uv - d * 3.2307692308, 0.).rgb * 0.0702702703;
    return vec4f(s, 1.);
}
@fragment fn fs_blur_h(@builtin(position) pos: vec4f) -> @location(0) vec4f { return blur(pos, vec2f(1., 0.)); }
@fragment fn fs_blur_v(@builtin(position) pos: vec4f) -> @location(0) vec4f { return blur(pos, vec2f(0., 1.)); }

@fragment fn fs_composite(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = uv_of(pos, tex_a);
    let scene = textureSampleLevel(tex_a, smp, uv, 0.);
    let tight = textureSampleLevel(tex_b, smp, uv, 0.).rgb;
    let wide = textureSampleLevel(tex_c, smp, uv, 0.).rgb;
    var c = scene.rgb + tight * p.bloom.z + wide * p.bloom.w;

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
    return vec4f(clamp(c, vec3f(0.), vec3f(1.)), scene.a);
}
