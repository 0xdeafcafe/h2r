// The placeholder look every Halo 1 group draws with until its family is
// built: the base map times the lightmap page (or the vertex light), under
// the group's own blend (docs/engine/native-render/h1-shaders.md,
// "Rules and limits"). Preceded by common.wgsl and view.wgsl.

struct Batch {
    // x: 1 when the batch has a lightmap page; y: the blend code
    // (`h1::blend::Blend::code`); z: the alpha-test reference in 0..1, or -1
    // for no test; w: 1 when the look draws as a transparent.
    flags: vec4<f32>,
};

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

// An object part's palette (`h1::objects`): three rows `(m0, m1, m2,
// shift)` per node. Only the object vertex stage reads it.
@group(2) @binding(0) var<storage, read> object_palette: array<vec4<f32>>;

fn h1_object_row(node: u32, k: u32) -> vec4<f32> {
    let at = 3u * node + k;
    return select(vec4<f32>(0.0), object_palette[at], at < arrayLength(&object_palette));
}

// The object layout (`h1::object::ObjectVertex`), skinned by the two-node
// blend as the plasma's vertex stage does; no lightmap, so the fragment
// draws it unlit.
struct ObjectVertex {
    @location(0) position: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) nodes: vec2<u32>,
    @location(4) weight: f32,
}

@vertex
fn vs_object(input: ObjectVertex) -> V {
    return h1_skin(input);
}

fn h1_skin(input: ObjectVertex) -> V {
    let weight = input.weight;
    let nodes = input.nodes;
    var world = vec3<f32>(0.0);
    for (var k = 0u; k < 3u; k = k + 1u) {
        let m = weight * h1_object_row(nodes.x, k) + (1.0 - weight) * h1_object_row(nodes.y, k);
        world[k] = dot(m.xyz, input.position) + m.w;
    }
    var out: V;
    out.position = h1_position(world);
    out.uv = input.uv;
    out.lightmap_uv = vec2<f32>(0.0);
    out.world = world;
    return out;
}

@fragment
fn fs_main(v: V) -> Out {
    return h1_shade(v);
}

fn h1_shade(v: V) -> Out {
    let depth = h1_w_depth(v.position);
    let base = textureSample(base_map, linear, v.uv);
    if (batch.flags.z >= 0.0 && base.a < batch.flags.z) {
        discard;
    }
    var light = vec3<f32>(1.0);
    if (batch.flags.x > 0.5) {
        light = textureSample(lightmap, linear, v.lightmap_uv).rgb * (1.0 + frame.fog_colour.w);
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
