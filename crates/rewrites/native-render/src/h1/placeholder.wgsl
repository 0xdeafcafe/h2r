// The placeholder look every Halo 1 group draws with until its family is
// built: the base map times the lightmap page (or the vertex light), under
// the group's own blend (docs/rewrites/native-render/h1-shaders.md,
// "Rules and limits"). Preceded by common.wgsl.

struct Frame {
    view_proj: mat4x4<f32>,
    // The view's fog ramps (`c[12]`, `c[16]`) and the fog colour.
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
    @location(2) normal: vec3<f32>,
    @location(3) world: vec3<f32>,
};

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lightmap_uv: vec2<f32>,
    @location(3) normal_word: u32,
) -> V {
    var out: V;
    out.position = frame.view_proj * vec4<f32>(position, 1.0);
    out.uv = uv;
    out.lightmap_uv = lightmap_uv;
    out.normal = h1_unpack_normpacked3(normal_word);
    out.world = position;
    return out;
}

@fragment
fn fs_main(v: V) -> @location(0) vec4<f32> {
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
        return vec4<f32>(colour, base.a);
    }
    return vec4<f32>(colour, 1.0);
}
