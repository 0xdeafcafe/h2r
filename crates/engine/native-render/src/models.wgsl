// The native objects' pass (docs/engine/native-render/objects/native-objects.md, stage 2):
// GPU skinning from the game's node matrices, base map times a fixed
// ambient plus directional term, depth written the way the game's W-buffer
// stores it.

struct Frame {
    view_proj: mat4x4<f32>,
    // x: the depth format's full scale, y: 1 / far, z: 1 to floor to the
    // format's step, w: the debug mode (`debug_mode::DebugMode::code`):
    // 0 lit, 1 wireframe, 2 normals, 3 depth, 4 overdraw, 5 and up the
    // lightmap modes (objects have none: drawn flat grey).
    depth: vec4<f32>,
    // rgb ambient.
    ambient: vec4<f32>,
    // xyz towards the light (world, unit), w the diffuse strength.
    light: vec4<f32>,
    // x: the depth offset's units, y its slope's scale, in world units
    // (view distance); negative draws nearer.
    offset: vec4<f32>,
};

struct Instance {
    node_base: u32,
    node_count: u32,
    // RGBA8, red in the low byte: the colour the lit colour mixes
    // towards, by alpha (0: as lit).
    highlight: u32,
    pad1: u32,
};

@group(0) @binding(0) var<uniform> frame: Frame;
// Node matrices, 13 floats each (scale, forward, left, up, position).
@group(0) @binding(1) var<storage, read> nodes: array<f32>;
@group(0) @binding(2) var<storage, read> instances: array<Instance>;
// The model's inverse rest frames, same layout.
@group(1) @binding(0) var<storage, read> inverses: array<f32>;
@group(2) @binding(0) var base_map: texture_2d<f32>;
@group(2) @binding(1) var linear: sampler;

struct M {
    s: f32,
    f: vec3<f32>,
    l: vec3<f32>,
    u: vec3<f32>,
    p: vec3<f32>,
};

fn node_frame(i: u32) -> M {
    let o = 13u * i;
    return M(
        nodes[o],
        vec3<f32>(nodes[o + 1u], nodes[o + 2u], nodes[o + 3u]),
        vec3<f32>(nodes[o + 4u], nodes[o + 5u], nodes[o + 6u]),
        vec3<f32>(nodes[o + 7u], nodes[o + 8u], nodes[o + 9u]),
        vec3<f32>(nodes[o + 10u], nodes[o + 11u], nodes[o + 12u]),
    );
}

fn inverse_frame(i: u32) -> M {
    let o = 13u * i;
    return M(
        inverses[o],
        vec3<f32>(inverses[o + 1u], inverses[o + 2u], inverses[o + 3u]),
        vec3<f32>(inverses[o + 4u], inverses[o + 5u], inverses[o + 6u]),
        vec3<f32>(inverses[o + 7u], inverses[o + 8u], inverses[o + 9u]),
        vec3<f32>(inverses[o + 10u], inverses[o + 11u], inverses[o + 12u]),
    );
}

fn apply_point(m: M, v: vec3<f32>) -> vec3<f32> {
    return m.p + m.s * (v.x * m.f + v.y * m.l + v.z * m.u);
}

fn apply_vector(m: M, v: vec3<f32>) -> vec3<f32> {
    return v.x * m.f + v.y * m.l + v.z * m.u;
}

struct V {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) highlight: vec4<f32>,
    // One corner of the triangle by its index (see world.wgsl).
    @location(3) bary: vec3<f32>,
    // The vertex's own light: rgb at half range, a 1 where it has one
    // (`GpuModels::set_vertex_light`), 0 where the frame's light lights it.
    @location(4) light: vec4<f32>,
};

@vertex
fn vs_main(
    @builtin(instance_index) instance: u32,
    @builtin(vertex_index) vertex: u32,
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) node_index: vec4<u32>,
    @location(4) weight: vec4<f32>,
    @location(5) light: vec4<f32>,
) -> V {
    let inst = instances[instance];
    var p = vec3<f32>(0.0);
    var n = vec3<f32>(0.0);
    for (var k = 0u; k < 4u; k = k + 1u) {
        let w = weight[k];
        if (w <= 0.0) {
            continue;
        }
        var i = node_index[k];
        if (i >= inst.node_count) {
            i = 0u;
        }
        let world = node_frame(inst.node_base + i);
        let inv = inverse_frame(i);
        p = p + w * apply_point(world, apply_point(inv, position));
        n = n + w * apply_vector(world, apply_vector(inv, normal));
    }
    var out: V;
    out.position = frame.view_proj * vec4<f32>(p, 1.0);
    out.uv = uv;
    out.normal = n;
    out.highlight = unpack4x8unorm(inst.highlight);
    out.light = light;
    let corner = vertex % 3u;
    out.bary = vec3<f32>(f32(corner == 0u), f32(corner == 1u), f32(corner == 2u));
    return out;
}

struct Out {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn w_depth(position: vec4<f32>) -> f32 {
    let w = 1.0 / position.w;
    // The polygon offset, as the structure's programs add theirs: units
    // plus slope times the fragment's slope, to the W depth.
    let slope = max(abs(dpdx(w)), abs(dpdy(w)));
    let z = (w + frame.offset.x + frame.offset.y * slope) * frame.depth.x * frame.depth.y;
    let q = select(z, floor(z), frame.depth.z != 0.0);
    return clamp(q / frame.depth.x, 0.0, 1.0);
}

// The debug modes (docs/apps/studio/inspect.md, "Views"); `mode` >= 1.
fn debug_color(mode: f32, v: V, lit: vec3<f32>) -> vec3<f32> {
    if (mode < 1.5) {
        let d = fwidth(v.bary);
        let a = smoothstep(vec3<f32>(0.0), d * 1.5, v.bary);
        let edge = 1.0 - min(min(a.x, a.y), a.z);
        return mix(lit * 0.25, vec3<f32>(1.0, 0.8, 0.2), edge);
    }
    if (mode < 2.5) {
        let len = length(v.normal);
        return select(vec3<f32>(0.5), v.normal / max(len, 1e-6) * 0.5 + vec3<f32>(0.5), len > 1e-6);
    }
    if (mode < 3.5) {
        let d = clamp((1.0 / v.position.w) * frame.depth.y, 0.0, 1.0);
        return vec3<f32>(1.0 - pow(d, 0.25));
    }
    if (mode < 4.5) {
        return vec3<f32>(16.0 / 255.0, 0.0, 0.0);
    }
    return vec3<f32>(0.5);
}

@fragment
fn fs_main(v: V) -> Out {
    let base = textureSample(base_map, linear, v.uv);
    let len = length(v.normal);
    var lit = frame.ambient.rgb;
    if (len > 1e-6) {
        let facing = max(dot(v.normal / len, frame.light.xyz), 0.0);
        // A vertex with its own light (a terrain patch's, the level's
        // lightmap under it) takes the facing term relative to level ground
        // under the same light, so level ground draws its light whole
        // (`model_gpu::lit`).
        let relative = min(facing / max(frame.light.z, 0.25), 2.0);
        lit = lit + frame.light.w * mix(facing, relative, v.light.a);
    }
    lit = lit * mix(vec3<f32>(1.0), v.light.rgb * 2.0, v.light.a);
    var c = mix(base.rgb * lit, v.highlight.rgb, v.highlight.a);
    let mode = frame.depth.w;
    if (mode > 6.5) {
        // Flat: the base colour, unlit, the highlight kept.
        c = mix(base.rgb, v.highlight.rgb, v.highlight.a);
    } else if (mode > 0.5) {
        c = debug_color(mode, v, c);
    }
    return Out(vec4<f32>(c, 1.0), w_depth(v.position));
}
