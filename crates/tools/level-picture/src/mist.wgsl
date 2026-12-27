// The fog and the mist before all that was drawn (air.rs). The same sums as
// `sky_edit::Veils::between`, in linear light; the target holds display
// levels, and the depth is the view depth over the far plane.

const PARTS: u32 = 4u;
const MISTS: u32 = 32u;
const HEIGHTS: u32 = 16u;
const STEPS: u32 = 24u;
// The second reading of the noise: how much finer, and its share.
const FINER: f32 = 2.7;
const SHARE: f32 = 0.4;

// Fog the eye is in.
struct Part {
    // Linear light; w how much each ramp hides at the most.
    near: vec4<f32>,
    beyond: vec4<f32>,
    // Where the near one starts and is full, and the one beyond it.
    ramps: vec4<f32>,
    // Its base and its fall, whether it lies low, and the share of what is
    // seen that is this fog's to hide.
    low: vec4<f32>,
    // The heights the first and the last of `heights` are at, and whether it
    // has any.
    span: vec4<f32>,
    heights: array<vec4<f32>, HEIGHTS>,
};

struct Mist {
    // The box round it: its middle and its size.
    place: vec4<f32>,
    // The cosine and the sine of its turn, its floor and its ceiling.
    stands: vec4<f32>,
    // How thick it is, the most it hides, how much of it thins out at the
    // top, and how torn it is.
    body: vec4<f32>,
    // Linear light; w the layer of its plan.
    colour: vec4<f32>,
    // How far its noise repeats across and up, and where it begins upwards.
    noise: vec4<f32>,
    // Where the two readings of it begin across.
    begun: vec4<f32>,
};

struct View {
    // The eye; w the far plane.
    eye: vec4<f32>,
    // The way at view depth 1 through the picture's middle, and what a step
    // to its right and to its top edge adds.
    middle: vec4<f32>,
    right: vec4<f32>,
    top: vec4<f32>,
    // How many parts and mists there are, whether the air goes by the view
    // depth in place of the distance, and whether it is drawn already.
    counts: vec4<f32>,
    parts: array<Part, PARTS>,
    // The furthest first.
    mists: array<Mist, MISTS>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var plans: texture_2d_array<f32>;
@group(0) @binding(2) var held: sampler;
@group(0) @binding(3) var grain: texture_3d<f32>;
@group(0) @binding(4) var around: sampler;
@group(1) @binding(0) var scene_depth: texture_depth_2d;

struct Full {
    @builtin(position) at: vec4<f32>,
    @location(0) way: vec3<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> Full {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var out: Full;
    out.at = vec4<f32>(p, 1.0, 1.0);
    out.way = view.middle.xyz + p.x * view.right.xyz + p.y * view.top.xyz;
    return out;
}

fn low_at(z: f32, base: f32, fall: f32) -> f32 {
    return exp(-max(z - base, 0.0) / fall);
}

fn low_under(z: f32, base: f32, fall: f32) -> f32 {
    if z <= base {
        return z - base;
    }
    return fall * (1.0 - low_at(z, base, fall));
}

// The mean from one height to another.
fn low_between(a: f32, b: f32, base: f32, fall: f32) -> f32 {
    if abs(a - b) < fall * 0.01 {
        return low_at((a + b) / 2.0, base, fall);
    }
    return clamp((low_under(a, base, fall) - low_under(b, base, fall)) / (a - b), 0.0, 1.0);
}

// The air before a place `far` off at height `z`: its colour times how much
// it hides, and that.
fn air_before(far: f32, z: f32) -> vec4<f32> {
    var out = vec4<f32>(0.0);
    for (var i = 0u; i < u32(view.counts.x); i = i + 1u) {
        let ramps = view.parts[i].ramps;
        let low = view.parts[i].low;
        let span = view.parts[i].span;
        let near = view.parts[i].near;
        let beyond = view.parts[i].beyond;
        var thin = 1.0;
        if low.z > 0.5 {
            thin = low_between(view.eye.z, z, low.x, low.y);
        }
        let a = near.w * thin * clamp((far - ramps.x) / (ramps.y - ramps.x), 0.0, 1.0);
        let b = beyond.w * thin * clamp((far - ramps.z) / (ramps.w - ramps.z), 0.0, 1.0);
        let hid = 1.0 - (1.0 - a) * (1.0 - b);
        var own = near.rgb * a * (1.0 - b) + beyond.rgb * b;
        if span.z > 0.5 {
            let at = clamp((z - span.x) / max(span.y - span.x, 0.001), 0.0, 1.0) * f32(HEIGHTS - 1u);
            let k = u32(at);
            let tint = mix(view.parts[i].heights[k], view.parts[i].heights[min(k + 1u, HEIGHTS - 1u)], fract(at));
            own = mix(own, tint.rgb * hid, tint.a);
        }
        out = out + vec4<f32>(own, hid) * low.w;
    }
    return out;
}

fn thick_at(i: u32, p: vec3<f32>) -> f32 {
    let place = view.mists[i].place;
    let stands = view.mists[i].stands;
    let body = view.mists[i].body;
    let off = p.xy - place.xy;
    let turned = vec2<f32>(dot(off, stands.xy), off.y * stands.x - off.x * stands.y);
    let layer = i32(view.mists[i].colour.w);
    let plan = textureSampleLevel(plans, held, turned / place.zw + 0.5, layer, 0.0).r * 255.0 / 128.0;
    var out = body.x * plan;
    if body.z > 0.0 {
        let up = (p.z - stands.z) / (stands.w - stands.z);
        out = out * (1.0 - smoothstep(0.0, 1.0, (up - 1.0 + body.z) / body.z));
    }
    if body.w > 0.0 && out > 0.0 {
        let noise = view.mists[i].noise;
        let begun = view.mists[i].begun;
        let at = vec3<f32>(p.xy / noise.x, p.z / noise.y);
        let one = textureSampleLevel(grain, around, at + vec3<f32>(begun.xy, noise.z), 0.0).r;
        let two = textureSampleLevel(grain, around, at * FINER + vec3<f32>(begun.zw, noise.z), 0.0).r;
        let patches = 2.0 * smoothstep(0.38, 0.62, mix(one, two, SHARE));
        out = out * mix(1.0, patches, body.w);
    }
    return out;
}

// Where the way to a place goes through a mist's box, as shares of it: none
// when the second is not over the first.
fn crossed(i: u32, to: vec3<f32>) -> vec2<f32> {
    let place = view.mists[i].place;
    let stands = view.mists[i].stands;
    let off = view.eye.xy - place.xy;
    let at = vec3<f32>(dot(off, stands.xy), off.y * stands.x - off.x * stands.y, view.eye.z);
    let way = vec3<f32>(dot(to.xy, stands.xy), to.y * stands.x - to.x * stands.y, to.z);
    let lo = vec3<f32>(-0.5 * place.zw, stands.z);
    let hi = vec3<f32>(0.5 * place.zw, stands.w);
    var out = vec2<f32>(0.0, 1.0);
    for (var a = 0; a < 3; a = a + 1) {
        if abs(way[a]) < 0.000001 {
            if at[a] < lo[a] || at[a] > hi[a] {
                return vec2<f32>(0.0);
            }
            continue;
        }
        let one = (lo[a] - at[a]) / way[a];
        let two = (hi[a] - at[a]) / way[a];
        out = vec2<f32>(max(out.x, min(one, two)), min(out.y, max(one, two)));
    }
    return out;
}

@fragment
fn fs_air(in: Full) -> @location(0) vec4<f32> {
    let d = textureLoad(scene_depth, vec2<i32>(in.at.xy), 0);
    let to = in.way * min(d, 1.0) * view.eye.w;
    let long = length(to);
    // What the air goes by.
    let far = select(long, min(d, 1.0) * view.eye.w, view.counts.z > 0.5);
    var seen = vec4<f32>(0.0);
    // The air does not lie before the sky; a mist does.
    if d < 1.0 && view.counts.w < 0.5 {
        seen = air_before(far, view.eye.z + to.z);
    }
    for (var i = 0u; i < u32(view.counts.y); i = i + 1u) {
        let through = crossed(i, to);
        if through.y <= through.x {
            continue;
        }
        let step = (through.y - through.x) / f32(STEPS);
        var sum = 0.0;
        for (var k = 0u; k < STEPS; k = k + 1u) {
            sum = sum + thick_at(i, view.eye.xyz + to * (through.x + step * (f32(k) + 0.5)));
        }
        let hid = view.mists[i].body.y * (1.0 - exp(-sum * step * long));
        let middle = (through.x + through.y) / 2.0;
        let over = air_before(far * middle, view.eye.z + to.z * middle);
        let own = view.mists[i].colour.rgb * (1.0 - over.a) + over.rgb;
        seen = vec4<f32>(seen.rgb * (1.0 - hid) + own * hid, 1.0 - (1.0 - seen.a) * (1.0 - hid));
    }
    if seen.a <= 0.0 {
        discard;
    }
    let shown = pow(clamp(seen.rgb / seen.a, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(shown, seen.a);
}
