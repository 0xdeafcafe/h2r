// The underwater view (docs/engine/native-render/water.md, "Underwater"):
// Halo 3's full-screen fog, `water_ripple` entry 11
// (docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md). Preceded
// by family/view.wgsl (the view block, group 0). Every pixel of the scene's
// colour copy becomes `fog + 0.5 T (scene - fog)`, `T = exp(-murkiness *
// distance)`, the distance from the eye to the point the depth copy holds.
// The CPU copy of the maths is `water::under`.

struct Under {
    // The fog colour (linear, unexposed); w the murkiness.
    fog: vec4<f32>,
    // The camera's world position; w the exposure.
    eye: vec4<f32>,
};

@group(1) @binding(0) var<uniform> uw: Under;
@group(1) @binding(1) var scene_colour: texture_2d<f32>;
@group(1) @binding(2) var scene_depth: texture_depth_2d;

// The retail weight on the scene (`c255.x` of the pixel shader).
const UNDER_DARKEN: f32 = 0.5;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// To the screen as Halo 3's level families take it: clamped, the tone
// curve, gamma 2.
fn under_to_screen(x: vec3<f32>) -> vec3<f32> {
    let c = clamp(x, vec3<f32>(0.0), vec3<f32>(1.0));
    return sqrt(c * (1.5 - 0.5 * c * c));
}

// The world point under window pixel `frag` whose view depth is `w`: the
// inverse of the view's epilogue (`h1_position`). With q the clip x and y
// over w, the clip rows give three planes through the point:
// (c0 - q.x c3) . P = 0, (c1 - q.y c3) . P = 0, c3 . P = w (the rows' w
// parts moved across), solved by cross products.
fn under_world(frag: vec2<f32>, size: vec2<f32>, w: f32) -> vec3<f32> {
    let n = vec2<f32>(2.0 * frag.x / size.x - 1.0, 1.0 - 2.0 * frag.y / size.y);
    let window = vec2<f32>(
        (n.x + 1.0) * 0.5 * frame.viewport.x + frame.viewport.w,
        (1.0 - n.y) * 0.5 * frame.viewport.y + frame.clip.w,
    );
    let q = (window - frame.c11.xy) / frame.c10.xy;
    let a0 = frame.c0.xyz - q.x * frame.c3.xyz;
    let a1 = frame.c1.xyz - q.y * frame.c3.xyz;
    let a2 = frame.c3.xyz;
    let b = vec3<f32>(-(frame.c0.w - q.x * frame.c3.w), -(frame.c1.w - q.y * frame.c3.w), w - frame.c3.w);
    let det = dot(a0, cross(a1, a2));
    return (b.x * cross(a1, a2) + b.y * cross(a2, a0) + b.z * cross(a0, a1)) / det;
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene_colour, 0));
    let at = clamp(vec2<i32>(floor(frag.xy)), vec2<i32>(0), vec2<i32>(size) - 1);
    let scene = textureLoad(scene_colour, at, 0);
    let w = textureLoad(scene_depth, at, 0) * frame.depth.x;
    let world = under_world(frag.xy, size, w);
    let distance = length(world - uw.eye.xyz);
    let fog = under_to_screen(uw.fog.rgb * uw.eye.w);
    let t = exp(-uw.fog.w * distance);
    return vec4<f32>(fog + UNDER_DARKEN * t * (scene.rgb - fog), scene.a);
}
