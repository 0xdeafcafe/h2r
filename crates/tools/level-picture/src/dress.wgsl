// What a map wears over its own picture (dress.rs): its sky where nothing
// stands before it, its one fog, and its water. The target holds display
// levels, and the depth is the view depth over the far plane.

struct View {
    clip: mat4x4<f32>,
    // The eye; w the far plane.
    eye: vec4<f32>,
    // The way at view depth 1 through the picture's middle, and what a step
    // to its right and to its top edge adds.
    middle: vec4<f32>,
    right: vec4<f32>,
    top: vec4<f32>,
    // The depth's full scale, 1 with a sky.
    depth: vec4<f32>,
    // Display levels; w how much it hides at the most.
    fog: vec4<f32>,
    // The view depth it starts at and is full at.
    ramp: vec4<f32>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var sky: texture_2d<f32>;
@group(0) @binding(2) var around: sampler;
@group(1) @binding(0) var scene_depth: texture_depth_2d;

const PI: f32 = 3.14159265;

struct Full {
    @builtin(position) at: vec4<f32>,
    @location(0) way: vec3<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> Full {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var out: Full;
    // At the far plane: only what nothing was drawn on passes.
    out.at = vec4<f32>(p, 1.0, 1.0);
    out.way = view.middle.xyz + p.x * view.right.xyz + p.y * view.top.xyz;
    return out;
}

// A panorama: north in the middle column, west to its left, up at the top.
fn sky_at(way: vec3<f32>) -> vec3<f32> {
    let to = normalize(way);
    let u = 0.5 - atan2(to.y, to.x) / (2.0 * PI);
    let v = acos(clamp(to.z, -1.0, 1.0)) / PI;
    return textureSampleLevel(sky, around, vec2<f32>(u, v), 0.0).rgb;
}

@fragment
fn fs_sky(in: Full) -> @location(0) vec4<f32> {
    return vec4<f32>(sky_at(in.way), 1.0);
}

fn hidden(far: f32) -> f32 {
    return view.fog.w * clamp((far - view.ramp.x) / max(view.ramp.y - view.ramp.x, 0.001), 0.0, 1.0);
}

@fragment
fn fs_fog(in: Full) -> @location(0) vec4<f32> {
    let d = textureLoad(scene_depth, vec2<i32>(in.at.xy), 0);
    if d >= 1.0 {
        discard;
    }
    return vec4<f32>(view.fog.rgb, hidden(d * view.eye.w));
}

struct Water {
    @builtin(position) at: vec4<f32>,
    @location(0) place: vec3<f32>,
    // The depth under it and how much foam lies there.
    @location(1) wet: vec2<f32>,
    // Its colour in linear light and how far down one sees.
    @location(2) @interpolate(flat) body: vec4<f32>,
    // How strong its ripples are, how much it mirrors looked straight down on.
    @location(3) @interpolate(flat) face: vec2<f32>,
    @location(4) far: f32,
};

@vertex
fn vs_water(
    @location(0) place: vec3<f32>,
    @location(1) wet: vec2<f32>,
    @location(2) body: vec4<f32>,
    @location(3) face: vec2<f32>,
) -> Water {
    var out: Water;
    out.at = view.clip * vec4<f32>(place, 1.0);
    out.place = place;
    out.wet = wet;
    out.body = body;
    out.face = face;
    out.far = out.at.w;
    return out;
}

struct Drawn {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn ripple(p: vec2<f32>, way: vec2<f32>, length: f32) -> vec2<f32> {
    return way * cos(dot(p, way) * 2.0 * PI / length);
}

@fragment
fn fs_water(in: Water) -> Drawn {
    let to = normalize(in.place - view.eye.xyz);
    let p = in.place.xy;
    var tilt = ripple(p, vec2<f32>(0.8, 0.6), 1.7) + ripple(p, vec2<f32>(-0.45, 0.89), 1.1);
    tilt = tilt + ripple(p, vec2<f32>(0.28, -0.96), 0.7) + ripple(p, vec2<f32>(-0.97, -0.24), 2.9);
    // Ripples smaller than a pixel would only shimmer.
    let calm = in.face.x * 0.03 / (1.0 + in.far * 0.02);
    let up = normalize(vec3<f32>(tilt * calm, 1.0));
    let square = clamp(abs(dot(to, up)), 0.0, 1.0);
    let mirrors = in.face.y + (1.0 - in.face.y) * pow(1.0 - square, 5.0);
    var back = reflect(to, up);
    back.z = abs(back.z);
    var mirrored = in.body.rgb * 2.0;
    if view.depth.y > 0.5 {
        mirrored = pow(sky_at(back), vec3<f32>(2.2));
    }
    let seen = exp(-3.0 * max(in.wet.x, 0.0) / in.body.w / max(square, 0.2));
    let foam = clamp(in.wet.y, 0.0, 1.0);
    let hides = mix(1.0 - (1.0 - mirrors) * seen, 1.0, foam);
    var lit = in.body.rgb * (1.0 - mirrors) * (1.0 - seen) + mirrored * mirrors;
    lit = lit / max(1.0 - (1.0 - mirrors) * seen, 0.001);
    lit = mix(lit, vec3<f32>(0.6), foam);
    let shown = pow(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    var out: Drawn;
    out.colour = vec4<f32>(mix(shown, view.fog.rgb, hidden(in.far)), hides);
    out.depth = clamp(floor(in.far * view.depth.x / view.eye.w) / view.depth.x, 0.0, 1.0);
    return out;
}
