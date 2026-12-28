// From the renderer's frame to the picture: the lens's focus, the outline
// round the picked thing, the marks of the lights, the fade and the bars.
//
//   frame ─> near ─> gather ─> smooth ─┐
//     └───────────────────────> finish ┴─> the picture

struct Finish {
    // The picture's width and height, how far the depth goes, the seconds.
    size: vec4<f32>,
    // How far it is sharp (0: all over), the widest blur as a share of the
    // picture's height, taps, and the outline's width in pixels (0: none).
    lens: vec4<f32>,
    fade: vec4<f32>,
    // The first and the last row between the bars, and how many marks.
    bars: vec4<f32>,
    // Each mark's place, 0 to 1, and its colour.
    marks: array<vec4<f32>, 8>,
    tints: array<vec4<f32>, 8>,
}

@group(0) @binding(0) var<uniform> f: Finish;
@group(0) @binding(1) var smooth_: sampler;
@group(0) @binding(2) var frame: texture_2d<f32>;
@group(0) @binding(3) var depths: texture_depth_2d;
@group(0) @binding(4) var soft: texture_2d<f32>;
@group(0) @binding(5) var picked: texture_2d<f32>;

const GOLDEN: f32 = 2.39996323;

struct Held {
    @builtin(position) pixel: vec4<f32>,
    @location(0) at: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Held {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: Held;
    out.pixel = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    out.at = vec2<f32>(p.x, 1.0 - p.y);
    return out;
}

// How soft the lens makes a place, -1 (before what is sharp) to 1 (behind).
fn off(at: vec2<f32>) -> f32 {
    if f.lens.x <= 0.0 { return 0.0; }
    let size = vec2<f32>(textureDimensions(depths));
    let d = textureLoad(depths, vec2<i32>(clamp(at, vec2<f32>(0.0), vec2<f32>(0.99999)) * size), 0);
    let far = max(d * f.size.z, 0.02);
    return clamp(1.0 - f.lens.x / far, -1.0, 1.0);
}

fn light(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)); }
fn dark(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)); }

// The frame at half its size: light, and how soft each place is.
@fragment
fn fs_near(in: Held) -> @location(0) vec4<f32> {
    let step = 0.5 / f.size.xy;
    var sum = vec3<f32>(0.0);
    var most = 0.0;
    for (var i = 0; i < 4; i++) {
        let at = in.at + step * vec2<f32>(f32(i & 1) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0);
        let c = light(textureSampleLevel(frame, smooth_, at, 0.0).rgb);
        // Small bright things turn to discs and not to one hard dot.
        sum += c * (1.0 + 2.0 * max(c.r, max(c.g, c.b)));
        let o = off(at);
        if i == 0 || o < most { most = o; }
    }
    return vec4<f32>(sum * 0.25, most);
}

@fragment
fn fs_gather(in: Held) -> @location(0) vec4<f32> {
    let here = textureSampleLevel(soft, smooth_, in.at, 0.0);
    let wide = vec2<f32>(f.lens.y * f.size.y / f.size.x, f.lens.y);
    let turn = fract(52.9829189 * fract(dot(in.pixel.xy, vec2<f32>(0.06711056, 0.00583715)))) * 6.2831853;
    let taps = i32(f.lens.z);
    var sum = here.rgb;
    var all = 1.0;
    var before = 0.0;
    for (var i = 0; i < taps; i++) {
        let r = sqrt((f32(i) + 0.5) / f32(taps));
        let a = f32(i) * GOLDEN + turn;
        let c = textureSampleLevel(soft, smooth_, in.at + vec2<f32>(cos(a), sin(a)) * r * wide, 0.0);
        // A place gives its light as far as its own disc goes. What is
        // behind this one is held to this one's, so that a sharp edge
        // keeps its sharpness.
        let reach = select(abs(c.a), min(abs(c.a), abs(here.a)), c.a > here.a);
        let gives = smoothstep(r - 0.12, r + 0.02, reach);
        sum += c.rgb * gives;
        all += gives;
        if c.a < 0.0 { before += gives * smoothstep(0.02, 0.15, -c.a); }
    }
    let covered = clamp(before / f32(taps) * 2.0, 0.0, 1.0);
    return vec4<f32>(sum / all, max(smoothstep(0.01, 0.09, abs(here.a)), covered));
}

// Takes the grain of the turned taps away.
@fragment
fn fs_smooth(in: Held) -> @location(0) vec4<f32> {
    let step = 1.0 / vec2<f32>(textureDimensions(soft));
    var sum = vec4<f32>(0.0);
    var all = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let w = f32((2 - abs(x)) * (2 - abs(y)));
            sum += textureSampleLevel(soft, smooth_, in.at + vec2<f32>(f32(x), f32(y)) * step, 0.0) * w;
            all += w;
        }
    }
    return sum / all;
}

// Undoes the weight `fs_near` gave to what is bright.
fn plain(c: vec3<f32>) -> vec3<f32> {
    let m = max(c.r, max(c.g, c.b));
    if m < 1e-5 { return c; }
    let was = (sqrt(1.0 + 8.0 * m) - 1.0) * 0.25;
    return c * was / m;
}

@fragment
fn fs_finish(in: Held) -> @location(0) vec4<f32> {
    var colour = textureSampleLevel(frame, smooth_, in.at, 0.0).rgb;
    let from_soft = textureSampleLevel(soft, smooth_, in.at, 0.0);
    if f.lens.x > 0.0 && f.lens.y > 0.0 {
        colour = dark(mix(light(colour), plain(from_soft.rgb), from_soft.a));
    }
    let blue = vec3<f32>(0.23, 0.62, 1.0);
    let short = min(f.size.x, f.size.y);
    for (var i = 0; i < i32(f.bars.z); i++) {
        let away = length((in.at - f.marks[i].xy) * f.size.xy) / short;
        let px = 1.0 / short;
        let ring = 1.0 - smoothstep(0.0015, 0.0015 + px * 1.5, abs(away - 0.016));
        let dot_ = 1.0 - smoothstep(0.007, 0.007 + px * 1.5, away);
        colour = mix(colour, f.tints[i].rgb, dot_);
        colour = mix(colour, select(vec3<f32>(1.0), blue, f.tints[i].w > 0.5), ring);
    }
    if f.lens.w > 0.0 {
        let inside = textureSampleLevel(picked, smooth_, in.at, 0.0).r;
        var near = 0.0;
        for (var i = 0; i < 16; i++) {
            let a = f32(i) * 0.39269908;
            let to = vec2<f32>(cos(a), sin(a)) * f.lens.w / f.size.xy;
            near = max(near, textureSampleLevel(picked, smooth_, in.at + to, 0.0).r);
            near = max(near, textureSampleLevel(picked, smooth_, in.at + to * 0.5, 0.0).r);
        }
        colour = mix(colour, blue, clamp(near - inside, 0.0, 1.0));
    }
    colour = mix(colour, f.fade.rgb, clamp(f.fade.a, 0.0, 1.0));
    if in.at.y < f.bars.x || in.at.y > f.bars.y { colour = vec3<f32>(0.0); }
    return vec4<f32>(colour, 1.0);
}
