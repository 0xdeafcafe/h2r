// Him, lit. Space is (right, up, towards the person), in halves of him.
struct Look {
    // Where his model's axes point.
    forward: vec4<f32>,
    left: vec4<f32>,
    up: vec4<f32>,
    middle: vec4<f32>,      // his model's middle; w is 1 / HALF
    eye: vec4<f32>,         // his eye in his own axes (forward, left, up); w is REACH
    mood: vec4<f32>,        // glow, open, red, AWAY
    place: vec4<f32>,       // shift of his middle in the picture (right, up)
    facing: vec4<f32>,      // the mirror's tint straight on; w its strength
    grazing: vec4<f32>,     // and at the edge
};
@group(0) @binding(0) var<uniform> look: Look;
@group(0) @binding(1) var smooth_: sampler;
@group(0) @binding(2) var base_map: texture_2d<f32>;
@group(0) @binding(3) var sorts_map: texture_2d<f32>;
@group(0) @binding(4) var room_map: texture_cube<f32>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) own: vec3<f32>,
};

fn turned(p: vec3<f32>) -> vec3<f32> {
    return look.forward.xyz * p.x + look.left.xyz * p.y + look.up.xyz * p.z;
}

@vertex
fn vs(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) uv: vec2<f32>) -> Out {
    var out: Out;
    out.own = (position - look.middle.xyz) * look.middle.w;
    out.at = turned(out.own);
    out.normal = turned(normal);
    out.uv = uv;
    let away = look.mood.w;
    let w = away - out.at.z;
    let xy = out.at.xy * away / look.eye.w + look.place.xy * w;
    // From 2 to 6 halves away.
    out.clip = vec4<f32>(xy, (w - 2.0) * 1.5, w);
    return out;
}

fn linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

// Over the left shoulder of the person, and from behind him at the right.
const KEY: vec3<f32> = vec3<f32>(-0.52, 0.68, 0.52);
const RIM: vec3<f32> = vec3<f32>(0.70, -0.10, -0.70);

// When something is wrong he keeps his own shape and wears 2401 Penitent
// Tangent's colours (docs/apps/studio/spark.md, "How he looks"): that
// monitor's red, a third of it round him, and rust on duller metal.
const TANGENT: vec3<f32> = vec3<f32>(1.0, 0.087, 0.087);
const TANGENT_PLAIN: vec3<f32> = vec3<f32>(0.80, 0.72, 0.62);
const TANGENT_RUST: vec3<f32> = vec3<f32>(0.40, 0.20, 0.073);

fn chance(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Soft patches, 0 to 1.
fn patches(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let t = p - i;
    let s = t * t * (3.0 - 2.0 * t);
    let e = vec2<f32>(0.0, 1.0);
    let low = mix(mix(chance(i), chance(i + e.yxx), s.x), mix(chance(i + e.xyx), chance(i + e.yyx), s.x), s.y);
    let high = mix(mix(chance(i + e.xxy), chance(i + e.yxy), s.x), mix(chance(i + e.xyy), chance(i + e.yyy), s.x), s.y);
    return mix(low, high, s.z);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let base = linear(textureSample(base_map, smooth_, in.uv).rgb);
    let sorts = textureSample(sorts_map, smooth_, in.uv);
    let view = normalize(vec3<f32>(0.0, 0.0, look.mood.w) - in.at);
    var n = normalize(in.normal);
    // The inside of him faces in.
    if dot(n, view) < 0.0 { n = -n; }
    let key = normalize(KEY);
    let rim = normalize(RIM);

    let grey = vec3<f32>(dot(base, vec3<f32>(0.3, 0.5, 0.2)));
    let red = look.mood.z;
    let speck = patches(in.own * 4.5 + 7.0) * 0.6 + patches(in.own * 13.0 + 31.0) * 0.4;
    let rust = smoothstep(0.42, 0.66, speck);
    let worn = mix(TANGENT_PLAIN, TANGENT_RUST, rust);
    let metal = mix(base, grey, 0.35) * mix(vec3<f32>(1.0), worn, red);

    // Deep parts get little of the light: they lie inside him, or face in.
    let deep = length(in.own);
    let out_ = dot(n, normalize(in.at));
    let open_air = smoothstep(0.50, 0.92, deep) * smoothstep(-0.10, 0.55, out_);
    let air = mix(0.05, 1.0, open_air);

    let lit = max(dot(n, key), 0.0);
    let sky = 0.5 + 0.5 * n.y;
    var light = vec3<f32>(1.0, 0.97, 0.92) * 5.2 * lit * lit * lit;
    light += mix(vec3<f32>(0.010, 0.013, 0.022), vec3<f32>(0.20, 0.23, 0.29), sky * sky * sky);
    var c = metal * light * air;

    // Metal: his own mirror map, a soft window up at the left, a hard glint.
    let fresnel = pow(1.0 - max(dot(n, view), 0.0), 4.0);
    let r = reflect(-view, n);
    let room = linear(textureSample(room_map, smooth_, r).rgb);
    let tint = mix(look.facing.rgb * look.facing.w, look.grazing.rgb * look.grazing.w, fresnel);
    let window = smoothstep(0.74, 0.96, dot(r, normalize(vec3<f32>(-0.45, 0.80, 0.40))));
    let glint = pow(max(dot(n, normalize(key + view)), 0.0), 90.0);
    let shine = sorts.r * air * mix(1.0, mix(0.55, 0.15, rust), red);
    c += shine * (room * tint * 0.9 + vec3<f32>(0.95, 0.98, 1.0) * (window * 0.75 + glint * 2.4));

    // The cold edge on the side away from the light.
    let edge = pow(1.0 - max(dot(n, view), 0.0), 2.4);
    let from_behind = smoothstep(-0.15, 0.75, dot(n, rim));
    let shell = smoothstep(0.55, 0.9, deep);
    c += mix(vec3<f32>(0.16, 0.48, 1.0), TANGENT * 0.45, red) * edge * from_behind * 2.6 * shell;
    c += mix(vec3<f32>(0.55, 0.72, 1.0), vec3<f32>(0.70, 0.52, 0.42), red) * edge * 0.16 * shell;

    // What glows by itself.
    let glow = look.mood.x;
    let ink = mix(vec3<f32>(0.05, 0.36, 1.0), TANGENT, red);
    let hot = mix(vec3<f32>(0.62, 0.90, 1.0), vec3<f32>(1.0, 0.60, 0.55), red);
    // His body glows a third as bright as his eye.
    let body = mix(1.0, 0.36, red);
    let shines = smoothstep(0.08, 0.70, sorts.g);
    let strength = max(base.b, max(base.g, base.r));
    let off_eye = (in.own - look.eye.xyz).yz;
    let from_eye = length(off_eye);
    let in_lens = smoothstep(0.55, 0.70, in.own.x) * (1.0 - smoothstep(0.27, 0.31, from_eye));
    c = mix(c, ink * (0.02 + 1.5 * body * strength * strength) * (0.25 + 0.75 * glow), shines * (1.0 - in_lens));

    // The lens: black glass, a crisp ring and a small hot core. As he
    // thinks it closes to a slit.
    let lid = max(look.mood.y, 0.10);
    let core = length(vec2<f32>(off_eye.x, off_eye.y / lid));
    let open = 1.0 - smoothstep(0.235, 0.265, abs(off_eye.y) / lid);
    let ring = smoothstep(0.182, 0.198, from_eye) * (1.0 - smoothstep(0.214, 0.232, from_eye));
    var lens = ink * 0.02 + ink * 0.60 * exp(-pow(core / 0.105, 2.0)) * glow;
    lens += ink * strength * 0.12 * open * glow;
    lens += ink * 1.10 * exp(-pow(core / 0.19, 2.0)) * open * glow;
    lens += hot * 5.0 * (1.0 - smoothstep(0.045, 0.080, core)) * glow;
    lens += mix(ink, hot, 0.45) * ring * 1.9 * (0.35 + 0.65 * open) * glow;
    lens += vec3<f32>(0.9, 0.95, 1.0) * window * 0.16;
    c = mix(c, lens, in_lens);
    // It lights the socket round it and the metal by it.
    let near_eye = exp(-pow(length(in.own - look.eye.xyz) / 0.46, 2.0)) * (1.0 - in_lens);
    c += ink * near_eye * 0.85 * glow * (0.25 + metal * 2.0);
    // And there is light in him: it shows through every opening.
    let within = (1.0 - open_air) * (1.0 - smoothstep(0.45, 1.0, deep)) * (1.0 - in_lens);
    c += ink * within * 0.40 * body * glow * (0.45 + metal * 1.6);

    // Bright parts roll off, dark ones stay dark.
    c = max(c, vec3<f32>(0.0));
    c = c * (1.0 + c * 0.16) / (1.0 + c * 0.78);
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
