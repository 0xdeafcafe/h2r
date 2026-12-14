// The view block and the game's view epilogue every family program draws
// through (docs/engine/native-render/h1-shaders.md, "Where the family
// plugs in"). A family puts it (`native_render::family::VIEW`) ahead of its
// body, after any pieces of its own; the body owns bind groups 1 and up.

// The view block, laid out as the translated passes' view constants
// (`program::ViewInputs`): the clip rows `c[0..3]`, the viewport scale and
// offset `c[10]`, `c[11]`, the target's size and depth scale, the W-buffer
// clip range, the depth range and the fog ramps `c[12]`, `c[16]` with the
// fog colour. `family::frame_bytes` writes it.
struct Frame {
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    c3: vec4<f32>,
    c10: vec4<f32>,
    c11: vec4<f32>,
    // x, y: target size in guest pixels; z: depth full scale; w: x shift.
    viewport: vec4<f32>,
    // x, y: the W-buffer clip range; z: 1 cull, 2 clamp; w: y shift.
    clip: vec4<f32>,
    // x: depth scale; y, z: the stored depth range.
    depth: vec4<f32>,
    fog_near: vec4<f32>,
    fog_far: vec4<f32>,
    fog_colour: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;

fn h1_clamp_away(t: f32) -> f32 {
    let r = clamp(abs(t), 0x1p-64f, 0x1p64f);
    return select(r, -r, t < 0.0);
}

// The game's view epilogue and the viewport fixup of the translated vertex
// stage (`xvs_fixup`): window pixels on the 1/16 grid, W-buffered clip z.
fn h1_position(p: vec3<f32>) -> vec4<f32> {
    let v = vec4<f32>(p, 1.0);
    let r = vec4<f32>(dot(frame.c0, v), dot(frame.c1, v), dot(frame.c2, v), dot(frame.c3, v));
    let inv = 1.0 / h1_clamp_away(r.w);
    let window = r.xy * inv * frame.c10.xy + frame.c11.xy;
    let shift = vec2<f32>(frame.viewport.w, frame.clip.w);
    let t = select(trunc(window * 16.0) / 16.0, window, shift > vec2<f32>(0.0));
    let xy = t - shift;
    let w = h1_clamp_away(r.w);
    let n = vec2<f32>(2.0 * xy.x / frame.viewport.x - 1.0, 1.0 - 2.0 * xy.y / frame.viewport.y);
    let lo = frame.clip.x;
    // mirror::inputs uses a negative range start to mark an oblique
    // near plane. Like xvs_fixup, let the rasterizer clip at that plane.
    // Here c2 is still homogeneous, before the viewport transform. W
    // remains the stored depth. Clamped sky draws keep their own rule.
    if (lo < 0.0 && frame.clip.z == 1.0) {
        return vec4<f32>(n * w, r.z, w);
    }
    let hi = frame.clip.y;
    let z = select(hi / (hi - lo) * (w - lo), 0.5 * w, frame.clip.z == 2.0);
    return vec4<f32>(n * w, z, w);
}

// The W-buffer's stored depth (`xps_w_depth`): the view depth, floored.
fn h1_w_depth(position: vec4<f32>) -> f32 {
    let w = 1.0 / position.w;
    let q = floor(clamp(w, frame.depth.y, frame.depth.z));
    return clamp(q / frame.depth.x, 0.0, 1.0);
}
