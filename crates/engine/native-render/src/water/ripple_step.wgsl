// The ripple step pass (docs/engine/native-render/water.md, "Ripples"): a
// full-screen pass turning the stamped height buffer into the buffer the
// water reads: the biased height, the two slopes by one-texel differences
// and the window weight, all faded to neutral at the edge. The CPU copy
// is `ripple::step_texel`; Halo 3's pass is
// docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md, "The step".

@group(0) @binding(0) var ripple_height: texture_2d<f32>;

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(corners[index], 0.0, 1.0);
}

@fragment
fn fs_step(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(ripple_height));
    let at = vec2<i32>(frag.xy);
    let here = textureLoad(ripple_height, at, 0);
    let right = textureLoad(ripple_height, min(at + vec2<i32>(1, 0), size - vec2<i32>(1, 1)), 0).x;
    let down = textureLoad(ripple_height, min(at + vec2<i32>(0, 1), size - vec2<i32>(1, 1)), 0).x;
    let uv = (vec2<f32>(at) + vec2<f32>(0.5, 0.5)) / vec2<f32>(size);
    let edge = clamp(100.0 * (0.497 - abs(uv - vec2<f32>(0.5, 0.5))), vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
    let border = min(edge.x, edge.y);
    let h = here.x;
    let height = (clamp(0.5 * (1.0 + h), 0.0, 1.0) - 0.5) * border + 0.5;
    let slope_u = (clamp(0.5 * (right - h) + 0.5, 0.0, 1.0) - 0.5) * border + 0.5;
    let slope_v = (clamp(0.5 * (down - h) + 0.5, 0.0, 1.0) - 0.5) * border + 0.5;
    // The stamps sum additively, so overlapping particles push the weight past 1;
    // the weight is a 0 to 1 foam amount (retail writes a unorm target).
    return vec4<f32>(height, slope_u, slope_v, border * clamp(here.y, 0.0, 1.0));
}
