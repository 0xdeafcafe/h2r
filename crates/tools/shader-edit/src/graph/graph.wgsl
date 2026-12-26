// What every node shader shares (crates/tools/shader-edit/src/graph;
// docs/tools/shader-edit/shader-documents.md, "The program"). The host goes
// ahead of it, with bind group 0 and `graph_clip`, `graph_depth` and
// `graph_fog`; the shader's own pictures and `graph_surface` follow it.
// Every shader has the same groups, so one pipeline layout does for all.

struct GraphMaterial {
    // One input's value each (`Program::values`).
    values: array<vec4<f32>, 128>,
};

struct GraphObject {
    // xyz: the camera; w: seconds.
    eye: vec4<f32>,
    // The light but for the main one: its mean, then along x, y and z.
    light: array<vec4<f32>, 4>,
    key_direction: vec4<f32>,
    key_colour: vec4<f32>,
    // Primary to quaternary.
    colours: array<vec4<f32>, 4>,
    // x: health; y: shield.
    state: vec4<f32>,
    functions: array<vec4<f32>, 2>,
};

@group(1) @binding(0) var<uniform> graph_material: GraphMaterial;
// Three rows (m0, m1, m2, shift) a node.
@group(2) @binding(0) var<storage, read> graph_palette: array<vec4<f32>>;
@group(2) @binding(1) var<uniform> graph_object: GraphObject;
@group(2) @binding(2) var graph_cube: texture_cube<f32>;
@group(2) @binding(3) var graph_cube_sampler: sampler;

struct GraphVertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) binormal: vec3<f32>,
    @location(3) tangent: vec3<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) nodes: vec4<u32>,
    @location(6) weights: vec4<f32>,
    @location(7) colour: vec4<f32>,
};

struct GraphPixel {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) binormal: vec3<f32>,
    @location(4) tangent: vec3<f32>,
};

struct GraphOut {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

struct GraphSurface {
    colour: vec3<f32>,
    normal: vec3<f32>,
    shine: vec3<f32>,
    gloss: f32,
    reflection: vec3<f32>,
    glow: vec3<f32>,
    opacity: f32,
};

fn graph_row(node: u32, k: u32) -> vec4<f32> {
    let at = 3u * node + k;
    return select(vec4<f32>(0.0), graph_palette[at], at < arrayLength(&graph_palette));
}

@vertex
fn vs_object(v: GraphVertex) -> GraphPixel {
    var world = vec3<f32>(0.0);
    var normal = vec3<f32>(0.0);
    var binormal = vec3<f32>(0.0);
    var tangent = vec3<f32>(0.0);
    for (var k = 0u; k < 3u; k = k + 1u) {
        let m = v.weights.x * graph_row(v.nodes.x, k) + v.weights.y * graph_row(v.nodes.y, k)
            + v.weights.z * graph_row(v.nodes.z, k) + v.weights.w * graph_row(v.nodes.w, k);
        world[k] = dot(m.xyz, v.position) + m.w;
        normal[k] = dot(m.xyz, v.normal);
        binormal[k] = dot(m.xyz, v.binormal);
        tangent[k] = dot(m.xyz, v.tangent);
    }
    var out: GraphPixel;
    out.clip = graph_clip(world);
    out.uv = v.uv;
    out.world = world;
    out.normal = normal;
    out.binormal = binormal;
    out.tangent = tangent;
    return out;
}

fn graph_seconds() -> f32 {
    return graph_object.eye.w;
}

// `v` one unit long, or up where it has no length.
fn graph_unit(v: vec3<f32>) -> vec3<f32> {
    let d = dot(v, v);
    return select(vec3<f32>(0.0, 0.0, 1.0), v / sqrt(max(d, 1e-12)), d > 1e-12);
}

// A bump map's texel as a direction in the world.
fn graph_bump(texel: vec3<f32>, strength: f32, px: GraphPixel, face: vec3<f32>) -> vec3<f32> {
    let t = texel * 2.0 - 1.0;
    let across = graph_unit(px.tangent) * t.x + graph_unit(px.binormal) * t.y;
    return graph_unit(across * strength + face * max(t.z, 0.05));
}

fn graph_range(v: f32, low: f32, high: f32) -> f32 {
    let span = high - low;
    let t = clamp((v - low) / select(span, 1e-5, abs(span) < 1e-5), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn graph_wave_smooth(t: f32) -> f32 {
    return 0.5 - 0.5 * cos(6.2831853 * fract(t));
}

fn graph_wave_triangle(t: f32) -> f32 {
    return 1.0 - abs(2.0 * fract(t) - 1.0);
}

fn graph_wave_saw(t: f32) -> f32 {
    return fract(t);
}

fn graph_wave_blink(t: f32) -> f32 {
    return select(0.0, 1.0, fract(t) < 0.5);
}

// The same number from 0 to 1 at a corner on every GPU: whole-number
// arithmetic, with no sine to differ.
fn graph_corner(p: vec3<i32>) -> f32 {
    var h = bitcast<u32>(p.x) * 0x8da6b343u + bitcast<u32>(p.y) * 0xd8163841u + bitcast<u32>(p.z) * 0xcb1ab31fu;
    h = (h ^ (h >> 13u)) * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffffu) / 16777215.0;
}

fn graph_noise_once(p: vec3<f32>) -> f32 {
    let cell = floor(p);
    let c = vec3<i32>(cell);
    let f = p - cell;
    let s = f * f * (3.0 - 2.0 * f);
    let low = mix(
        mix(graph_corner(c), graph_corner(c + vec3<i32>(1, 0, 0)), s.x),
        mix(graph_corner(c + vec3<i32>(0, 1, 0)), graph_corner(c + vec3<i32>(1, 1, 0)), s.x),
        s.y,
    );
    let high = mix(
        mix(graph_corner(c + vec3<i32>(0, 0, 1)), graph_corner(c + vec3<i32>(1, 0, 1)), s.x),
        mix(graph_corner(c + vec3<i32>(0, 1, 1)), graph_corner(c + vec3<i32>(1, 1, 1)), s.x),
        s.y,
    );
    return mix(low, high, s.z);
}

// Three sizes of cloud, 0 to 1.
fn graph_noise(p: vec2<f32>, churn: f32) -> f32 {
    let a = graph_noise_once(vec3<f32>(p, churn));
    let b = graph_noise_once(vec3<f32>(p * 2.0 + 17.0, churn * 1.5));
    let c = graph_noise_once(vec3<f32>(p * 4.0 + 43.0, churn * 2.0));
    return (a * 4.0 + b * 2.0 + c) / 7.0;
}

// Lines up the world, `width` of each one lit, with soft edges.
fn graph_lines(height: f32, spacing: f32, speed: f32, width: f32) -> f32 {
    let t = fract(height / max(abs(spacing), 1e-4) - graph_seconds() * speed);
    let from_middle = abs(2.0 * t - 1.0);
    return 1.0 - graph_range(from_middle, width - 0.1, width + 0.1);
}

fn graph_fresnel(normal: vec3<f32>, eye_way: vec3<f32>, power: f32, centre: f32, edge: f32) -> f32 {
    let away = clamp(1.0 - dot(normal, eye_way), 0.0, 1.0);
    return mix(centre, edge, pow(max(away, 1e-5), max(power, 0.01)));
}

// The surface under the object's light, before fog.
fn graph_lit(s: GraphSurface, eye_way: vec3<f32>) -> vec3<f32> {
    let n = s.normal;
    let around = graph_object.light[0].rgb + graph_object.light[1].rgb * n.x
        + graph_object.light[2].rgb * n.y + graph_object.light[3].rgb * n.z;
    let to_key = graph_object.key_direction.xyz;
    let facing = max(dot(n, to_key), 0.0);
    let light = max(around, vec3<f32>(0.0)) + graph_object.key_colour.rgb * facing;
    let power = exp2(1.0 + 9.0 * clamp(s.gloss, 0.0, 1.0));
    let half_way = graph_unit(to_key + eye_way);
    let spot = pow(max(dot(n, half_way), 1e-5), power) * (power + 8.0) / 25.132741;
    let shine = s.shine * graph_object.key_colour.rgb * spot * facing;
    return s.colour * light + shine + s.reflection + s.glow;
}
