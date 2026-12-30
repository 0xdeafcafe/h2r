// The native world's lightmap pass (docs/engine/native-render/native-renderer.md):
// base map times the lightmap page, depth written the way the game's
// W-buffer stores it. `GpuWorld` appends the casters' alpha test
// (`sun_tiles_gpu::CUT_TEST_WGSL`: `Cut`, `alpha`, `passes`).

struct Frame {
    view_proj: mat4x4<f32>,
    // x: the depth format's full scale, y: 1 / far, z: 1 to floor to the
    // format's step, w: the debug mode (`debug_mode::DebugMode::code`):
    // 0 lit, 1 wireframe, 2 normals, 3 depth, 4 overdraw, 5 lightmap,
    // 6 lightmap density, 7 flat (the base colour, unlit).
    depth: vec4<f32>,
    // x: seconds, for the materialising look.
    clock: vec4<f32>,
    // A world plane whose non-negative side draws (a mirror's water
    // plane); zero draws everything.
    clip: vec4<f32>,
};

struct Batch {
    // x: 1 when the batch has a lightmap page; y: 1 when its base map is not
    // resident and it draws the materialising look.
    flags: vec4<f32>,
    // rgb: the surface's colour for the materialising look.
    tint: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> batch: Batch;
@group(1) @binding(1) var base_map: texture_2d<f32>;
@group(1) @binding(2) var lightmap: texture_2d<f32>;
@group(1) @binding(3) var linear: sampler;
// The batch material's alpha test (`sun_casters::Cutout`), or one whose
// comparison is Always (7) for a material with none.
@group(1) @binding(4) var<uniform> cut: Cut;
@group(1) @binding(5) var<storage, read> texels: array<u32>;

struct V {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) lightmap_uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) world: vec3<f32>,
    // One corner of the triangle by its index: exact only where triangles
    // share no vertices, and read only on a GPU that does not say where in
    // its triangle a pixel is (debug_mode.rs, `exact_edges`).
    @location(4) bary: vec3<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vertex: u32,
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lightmap_uv: vec2<f32>,
    @location(3) normal: vec3<f32>,
) -> V {
    var out: V;
    out.position = frame.view_proj * vec4<f32>(position, 1.0);
    out.uv = uv;
    out.lightmap_uv = lightmap_uv;
    out.normal = normal;
    out.world = position;
    let corner = vertex % 3u;
    out.bary = vec3<f32>(f32(corner == 0u), f32(corner == 1u), f32(corner == 2u));
    return out;
}

struct Out {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

// position.w is 1/w interpolated linearly in screen space; its reciprocal
// is the perspective-correct view depth (as `xps_w_depth`).
fn w_depth(position: vec4<f32>) -> f32 {
    let w = 1.0 / position.w;
    let z = w * frame.depth.x * frame.depth.y;
    let q = select(z, floor(z), frame.depth.z != 0.0);
    return clamp(q / frame.depth.x, 0.0, 1.0);
}

// The pixel's place in its triangle, one share for each corner.
var<private> at_corners: vec3<f32>;

// The debug modes (docs/apps/studio/inspect.md, "Views"): colour for mode
// `mode` (>= 1), or the lit colour `lit`.
fn debug_color(mode: f32, v: V, lit: vec3<f32>, has_lightmap: bool) -> vec3<f32> {
    if (mode < 1.5) {
        // Wireframe: the edges by barycentric distance, over a dimmed frame.
        let d = fwidth(at_corners);
        let a = smoothstep(vec3<f32>(0.0), d * 1.5, at_corners);
        let edge = 1.0 - min(min(a.x, a.y), a.z);
        return mix(lit * 0.25, vec3<f32>(0.3, 0.9, 1.0), edge);
    }
    if (mode < 2.5) {
        return normalize(v.normal) * 0.5 + vec3<f32>(0.5);
    }
    if (mode < 3.5) {
        let d = clamp((1.0 / v.position.w) * frame.depth.y, 0.0, 1.0);
        return vec3<f32>(1.0 - pow(d, 0.25));
    }
    if (mode < 4.5) {
        // Overdraw: one step of 16/255 in red a write, added by the blend.
        return vec3<f32>(16.0 / 255.0, 0.0, 0.0);
    }
    if (mode < 5.5) {
        return select(vec3<f32>(1.0, 0.0, 1.0), textureSample(lightmap, linear, v.lightmap_uv).rgb, has_lightmap);
    }
    if (!has_lightmap) {
        return vec3<f32>(1.0, 0.0, 1.0);
    }
    // Lightmap density: texels a world unit, from the page's size and the
    // screen derivatives of the lightmap UV and the world position.
    let tex = vec2<f32>(textureDimensions(lightmap));
    let ux = dpdx(v.lightmap_uv * tex);
    let uy = dpdy(v.lightmap_uv * tex);
    let texel_area = abs(ux.x * uy.y - ux.y * uy.x);
    let world_area = length(cross(dpdx(v.world), dpdy(v.world)));
    let density = sqrt(texel_area / max(world_area, 1e-9));
    let t = clamp((log2(max(density, 1e-6)) + 2.0) / 6.0, 0.0, 1.0);
    var c = vec3<f32>(clamp(2.0 * t - 1.0, 0.0, 1.0), 1.0 - abs(2.0 * t - 1.0), clamp(1.0 - 2.0 * t, 0.0, 1.0));
    // The texel grid, near the camera.
    let g = abs(fract(v.lightmap_uv * tex) - vec2<f32>(0.5));
    if ((1.0 / v.position.w) < 24.0 && max(g.x, g.y) > 0.47) {
        c = c * 0.5;
    }
    return c;
}

// The materialising look of a surface whose base map is not resident
// (docs/engine/native-render/native-renderer.md, "Residency and the
// materialising look"): the surface's colour under a soft Forerunner scanline
// that drifts upward, over a faint grid. Never a flat colour.
fn materialise(v: V, tint: vec3<f32>) -> vec3<f32> {
    let t = frame.clock.x;
    let scan = 0.5 + 0.5 * sin(v.world.z * 14.0 - t * 2.4);
    let grid = abs(fract(v.world.xy * 0.5) - vec2<f32>(0.5));
    let line = smoothstep(0.46, 0.5, max(grid.x, grid.y));
    return tint * (0.22 + 0.30 * scan) + vec3<f32>(0.12, 0.30, 0.38) * line * 0.6;
}

@fragment
fn fs_main(v: V) -> Out {
    at_corners = v.bary;
    let base = textureSample(base_map, linear, v.uv);
    if (dot(frame.clip, vec4<f32>(v.world, 1.0)) < 0.0) {
        discard;
    }
    // A cut-out material (leaves, grates) keeps its holes, as its program
    // and its sun shadow do.
    if (cut.test.x != 7u && !passes(alpha(v.uv))) {
        discard;
    }
    var light = vec3<f32>(1.0);
    let has_lightmap = batch.flags.x != 0.0;
    if (has_lightmap) {
        light = textureSample(lightmap, linear, v.lightmap_uv).rgb;
    }
    var color = base.rgb * light;
    if (batch.flags.y != 0.0) {
        color = materialise(v, batch.tint.rgb);
    }
    let mode = frame.depth.w;
    if (mode > 6.5) {
        color = base.rgb;
    } else if (mode > 0.5) {
        color = debug_color(mode, v, color, has_lightmap);
    }
    return Out(vec4<f32>(color, 1.0), w_depth(v.position));
}
