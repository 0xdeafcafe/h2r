// The ripple stamp pass (docs/engine/native-render/water.md, "Ripples"):
// each live particle drawn as a quad into the height buffer, summed by
// additive blend. Preceded by `ripple::WARP_WGSL` (`ripple_uv`). The CPU copy
// of the maths is `ripple::stamp_texel`; Halo 3's pass is
// docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md, "The stamp".

// x, y the eye; z 1 over the window radius; w 1 while ripples are live.
@group(0) @binding(0) var<uniform> ripple_window: vec4<f32>;
@group(0) @binding(1) var ripple_pattern: texture_2d_array<f32>;
@group(0) @binding(2) var ripple_pattern_sampler: sampler;

struct Particle {
    // x, y the centre; z the radius now; w the amplitude.
    @location(0) a: vec4<f32>,
    // x the phase (below -0.01: no ring); y the ring frequency; z the fade;
    // w the window's outer radius, in quad units.
    @location(1) b: vec4<f32>,
    // x the pattern slice; y the window's falloff width.
    @location(2) c: vec4<f32>,
};

struct Stamp {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) amplitude: f32,
    @location(2) ring: vec3<f32>,
    @location(3) win: vec3<f32>,
    @location(4) slice: f32,
};

@vertex
fn vs_stamp(@builtin(vertex_index) index: u32, p: Particle) -> Stamp {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[index];
    let world = p.a.xy + corner * p.a.z;
    let at = ripple_uv(world, ripple_window);
    var out: Stamp;
    out.position = vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0);
    out.uv = corner * 0.5 + vec2<f32>(0.5, 0.5);
    out.amplitude = p.a.w;
    out.ring = p.b.xyz;
    out.win = vec3<f32>(p.b.w, p.c.y, 0.0);
    out.slice = p.c.x;
    return out;
}

@fragment
fn fs_stamp(s: Stamp) -> @location(0) vec4<f32> {
    let pat = textureSampleLevel(ripple_pattern, ripple_pattern_sampler, s.uv, i32(s.slice + 0.5), 0.0);
    let d = length(s.uv * 2.0 - vec2<f32>(1.0, 1.0));
    var x = (pat.r - 0.5) * s.amplitude;
    if (s.ring.x > -0.01) {
        let t = (s.ring.x - d * s.ring.y) / 6.28318531 + 0.5;
        x = x * cos(fract(t) * 6.28318531 - 3.14159265);
    }
    var y = 0.0;
    if (s.ring.z > 0.01) {
        y = min(max(s.win.x - d, 0.0) / max(s.win.y, 0.001), 1.0) * s.ring.z * pat.a;
    }
    return vec4<f32>(x, y, 0.0, 0.0);
}
