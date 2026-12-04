// The placeholder look every Halo 1 group draws with until its family is
// built: the base map times the lightmap page (or the vertex light), under
// the group's own blend (docs/rewrites/native-render/h1-shaders.md,
// "Rules and limits"). Preceded by common.wgsl.

// The view block, laid out as the translated passes' view constants
// (`program::ViewInputs`): the clip rows `c[0..3]`, the viewport scale and
// offset `c[10]`, `c[11]`, the target's size and depth scale, the W-buffer
// clip range, the depth range and the fog ramps `c[12]`, `c[16]` with the
// fog colour. `h1::world::frame_bytes` writes it.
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

struct Batch {
    // x: 1 when the batch has a lightmap page; y: the blend code
    // (`h1::blend::Blend::code`); z: the alpha-test reference in 0..1, or -1
    // for no test; w: 1 when the look draws as a transparent.
    flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> batch: Batch;
@group(1) @binding(1) var base_map: texture_2d<f32>;
@group(1) @binding(2) var lightmap: texture_2d<f32>;
@group(1) @binding(3) var linear: sampler;

struct V {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) lightmap_uv: vec2<f32>,
    @location(2) world: vec3<f32>,
};

struct Out {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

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
    let hi = frame.clip.y;
    let z = select(hi / (hi - lo) * (w - lo), 0.5 * w, frame.clip.z == 2.0);
    return vec4<f32>(n * w, z, w);
}

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lightmap_uv: vec2<f32>,
    @location(3) normal_word: u32,
) -> V {
    var out: V;
    out.position = h1_position(position);
    out.uv = uv;
    out.lightmap_uv = lightmap_uv;
    out.world = position;
    return out;
}

// The W-buffer's stored depth (`xps_w_depth`): the view depth, floored.
fn h1_w_depth(position: vec4<f32>) -> f32 {
    let w = 1.0 / position.w;
    let q = floor(clamp(w, frame.depth.y, frame.depth.z));
    return clamp(q / frame.depth.x, 0.0, 1.0);
}

@fragment
fn fs_main(v: V) -> Out {
    let depth = h1_w_depth(v.position);
    let base = textureSample(base_map, linear, v.uv);
    if (batch.flags.z >= 0.0 && base.a < batch.flags.z) {
        discard;
    }
    var light = vec3<f32>(1.0);
    if (batch.flags.x > 0.5) {
        light = textureSample(lightmap, linear, v.lightmap_uv).rgb;
    }
    let blend = u32(batch.flags.y);
    var colour = base.rgb * light;
    if (batch.flags.w > 0.5) {
        let fog = max(h1_ramp(frame.fog_near, v.world), h1_ramp(frame.fog_far, v.world));
        colour = h1_fog(blend, colour, frame.fog_colour.rgb, fog);
        return Out(vec4<f32>(colour, base.a), depth);
    }
    return Out(vec4<f32>(colour, 1.0), depth);
}
