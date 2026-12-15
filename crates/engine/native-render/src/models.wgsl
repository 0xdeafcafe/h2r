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
    // rgb ambient. w is terrain texture repeats per unit, zero for ordinary UVs.
    ambient: vec4<f32>,
    // xyz towards the light (world, unit), w the diffuse strength.
    light: vec4<f32>,
    // x: the depth offset's units, y its slope's scale, in world units
    // (view distance); negative draws nearer.
    offset: vec4<f32>,
    // Built ground's light (`model_gpu::BuiltLight`), in the lightmap
    // page's units. rgb: the open sky's upper colour; w: 1 where the pass
    // reads the live sun (`model_gpu::receive_source`).
    sky_up: vec4<f32>,
    // rgb: the open sky's lower colour.
    sky_down: vec4<f32>,
    // rgb: the warm bounce.
    bounce: vec4<f32>,
    // rgb: the sun's colour times power; w: 1 where there is a built light.
    sun: vec4<f32>,
    // Fixed jamb X and remaining lifetime for each opening.
    front: vec4<f32>,
    strength: vec4<f32>,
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
    @location(0) uv: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) highlight: vec4<f32>,
    // One corner of the triangle by its index (see world.wgsl).
    @location(3) bary: vec3<f32>,
    // The vertex's own light (`model_gpu::vertex_light`): r the share of
    // the sky it sees, g the share of the sun, b the surface channel,
    // a 1 where it has one and 0
    // where the frame's light lights it.
    @location(4) light: vec4<f32>,
    // The world position.
    @location(5) world: vec3<f32>,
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
    // A rising patch moves its body, so the height coordinate must be
    // relative to the mesh like its XY coordinates.
    out.uv = vec3<f32>(uv, -position.z * frame.ambient.w);
    out.normal = n;
    out.highlight = unpack4x8unorm(inst.highlight);
    out.light = light;
    out.world = p;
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

// The live sun's stand-ins: a pass that reads the sun's block and maps has
// `model_gpu::LIVE_WGSL` in their place (`model_gpu::receive_source`).
// live-sun-begin
// rgb: the live sun's tint times its strength; a: the maps' lit fraction at
// world point `at` (clip w `w`, unit normal `n`).
fn live_sun(w: f32, at: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(1.0);
}

// How much of `at` the moving sun map covers, 0 to 1.
fn live_cover(w: f32, at: vec3<f32>) -> f32 {
    return 0.0;
}

// The light `e` under the live exposure.
fn live_expose(e: vec3<f32>) -> vec3<f32> {
    return e;
}
// live-sun-end

// Surface dust on a separating stone and the upper corners it uncovers.
// The small clumps fall together, without a changing noise seed or emission.
fn gate_dust(colour: vec3f, lit: vec3f, p: vec3f, jamb: f32, remaining: f32,
             web: bool, facing: f32, footprint: f32) -> vec3f {
    let x = p.x - jamb;
    let contact = select(1.0 - smoothstep(1.12, 1.36, abs(x)), 1.0, web);
    if (contact <= 0.0 || p.z <= 7.0 || p.z >= 14.2) {
        return colour;
    }
    let age = 1.0 - remaining;
    let fall = age * (1.8 + 3.2 * age);
    let sideways = p.y + x * 0.24;
    let across = abs(sideways);
    let height = p.z + fall;
    // Keep the dust in two broken pockets at the shoulder of the arch.
    let shoulder = select(6.75, 4.65, web);
    let distance = abs(across - shoulder + (height - 12.0) * 0.42);
    let pocket = 1.0 - smoothstep(0.35, 2.25, distance);
    let band = 1.0 - smoothstep(0.25, 1.65, abs(height - 12.2 + 0.24 * sin(sideways * 2.4)));
    let fade = smoothstep(0.0, 0.6, remaining) * smoothstep(7.0, 8.0, p.z);
    let amount = pocket * band * contact * fade;
    if (amount <= 0.0) {
        return colour;
    }
    // Uneven, soft-edged grains. Filter away the fine contrast at a distance.
    let uv = vec2f(sideways + height * 0.31, height) * vec2f(2.7, 1.9);
    let cell = floor(uv);
    let seed = fract(dot(cell, vec2f(0.618, 0.382)) + cell.x * cell.y * 0.137);
    let r = length(fract(uv) - vec2f(0.38 + seed * 0.24, 0.5));
    let grain = 1.0 - smoothstep(0.05, 0.18 + 0.19 * seed, r);
    let fleck = mix(grain, 0.12, smoothstep(0.035, 0.18, footprint));
    let occluded = colour * (1.0 - amount * (0.20 + 0.16 * fleck));
    let grazing = 1.0 - smoothstep(0.08, 0.65, abs(facing));
    let dust = vec3f(0.66, 0.60, 0.49) * lit;
    return mix(occluded, dust, amount * (0.08 + 0.36 * fleck) * (0.5 + 0.5 * grazing));
}

// Six widths of stitched olive duck in one 2.56-unit tile. Tension
// wrinkles gather at the lap. Fade the weave before it falls below a pixel.
fn canvas(uv: vec2f, pixel: vec2f, up: f32) -> vec3f {
    let panel = uv.x * 6.0;
    let hem = abs(fract(panel + 0.5) - 0.5);
    let lap = 1.0 - smoothstep(0.018, 0.038, hem);
    let welt = 1.0 - smoothstep(0.002, 0.010, abs(hem - 0.026));
    let grain = sin(uv.x * 1206.37) * sin(uv.y * 1005.31);
    let width = max(pixel.x, pixel.y);
    let ripple = sin(panel * 18.85 + 1.3 * sin(uv.y * 9.0 + panel));
    let tension = ripple * (1.0 - smoothstep(0.0, 0.45, hem));
    let folds = 0.065 * tension * (1.0 - smoothstep(0.01, 0.025, width));
    let seam = (0.25 * lap - 0.19 * welt) * (1.0 - smoothstep(0.002, 0.012, pixel.x));
    let thread = 0.075 * grain * (1.0 - smoothstep(0.001, 0.0025, width));
    return vec3f(0.400, 0.420, 0.267) * (0.92 + 0.14 * max(up, 0.0) + folds - seam + thread);
}

// Coarse interlaced tapes. As a cell approaches four pixels, close the
// apertures and fade the over/under contrast into the distant cloth.
fn shade_mesh(uv: vec2f, pixel: vec2f) -> vec4f {
    let grid = uv * 40.0;
    let d = abs(fract(grid) - 0.5);
    let size = max(pixel.x, pixel.y) * 40.0;
    let resolved = 1.0 - smoothstep(0.09, 0.24, size);
    let edge = max(d.x, d.y);
    let warp = smoothstep(0.30, 0.36, d.x);
    let weft = smoothstep(0.30, 0.36, d.y);
    let over = fract(0.5 * (floor(grid.x + 0.5) + floor(grid.y + 0.5)));
    let tape = mix(warp, weft, over * 2.0);
    let ridge = 0.23 * tape - 0.12 * (1.0 - tape) - 0.15 * (1.0 - smoothstep(0.29, 0.40, edge));
    let colour = vec3f(0.286, 0.318, 0.204) * (1.0 + resolved * ridge);
    return vec4f(colour, select(1.0, 0.0, edge < 0.31 * resolved));
}

@fragment
fn fs_main(v: V, @builtin(front_facing) front: bool) -> Out {
    var base = textureSample(base_map, linear, v.uv.xy);
    let channel = u32(round(v.light.b * 255.0));
    let pixel = fwidth(v.uv.xy);
    var hole = false;
    let len = length(v.normal);
    var n = vec3<f32>(0.0, 0.0, 1.0);
    var facing = 0.0;
    if (len > 1e-6) {
        n = v.normal / len;
        facing = max(dot(n, frame.light.xyz), 0.0);
    }
    if (channel == 9u) {
        base = vec4f(canvas(v.uv.xy, pixel, n.z), 1.0);
    } else if (channel == 10u) {
        base = shade_mesh(v.uv.xy, pixel);
        // A thin convex roof has two skins. Keep one optical layer so
        // the far skin cannot fill the gaps at an oblique angle.
        hole = !front || base.a == 0.0;
    }
    // A heightfield's horizontal axes are (+X, -Y). As it turns up a
    // cliff, blend towards (+Y, -Z) and (+X, -Z), the same projections
    // used on upright wall faces. Low grades keep a single texture read.
    // The model pass binds only level zero, including on the side views.
    if (frame.ambient.w > 0.0 && abs(n.z) < 0.95) {
        let a = max(n * n - vec3<f32>(0.1), vec3<f32>(0.0));
        let weights = a * a;
        let side_x = textureSampleLevel(base_map, linear, vec2<f32>(-v.uv.y, v.uv.z), 0.0);
        let side_y = textureSampleLevel(base_map, linear, v.uv.xz, 0.0);
        base = (side_x * weights.x + side_y * weights.y + base * weights.z)
             / (weights.x + weights.y + weights.z);
    }
    var lit = frame.ambient.rgb + frame.light.w * facing;
    if (v.light.a > 0.5 && frame.sun.w > 0.5) {
        // Built ground (`model_gpu::lit`): the open sky by the normal and
        // the vertex's sky share, the sun by its facing and the vertex's
        // sun share, as the cluster stage lights the level. Where the
        // moving sun map covers the fragment the maps shadow it in the
        // baked share's place.
        let w = 1.0 / v.position.w;
        let live = live_sun(w, v.world, n);
        let seen = mix(v.light.g, 1.0, live_cover(w, v.world)) * live.a;
        var e = mix(frame.sky_down.rgb, frame.sky_up.rgb, 0.5 + 0.5 * n.z);
        e = e + frame.bounce.rgb * max(0.5 - 0.5 * n.z, 0.0);
        e = e * v.light.r + frame.sun.rgb * live.rgb * facing * seen;
        lit = live_expose(e) * 2.0;
    }
    var c = mix(base.rgb * lit, v.highlight.rgb, v.highlight.a);
    let mode = frame.depth.w;
    if (mode > 6.5) {
        // Flat: the base colour, unlit, the highlight kept.
        c = mix(base.rgb, v.highlight.rgb, v.highlight.a);
    } else if (mode > 0.5) {
        c = debug_color(mode, v, c);
    } else if (any(frame.strength > vec4f(0.0))) {
        let footprint = length(fwidth(v.world));
        if (channel >= 1u && channel <= 8u) {
            let i = (channel - 1u) % 4u;
            if (frame.strength[i] > 0.0) {
                c = gate_dust(c, lit, v.world, frame.front[i], frame.strength[i],
                              channel > 4u, dot(n, frame.light.xyz), footprint);
            }
        }
    }
    let depth = w_depth(v.position);
    if (hole) {
        discard;
    }
    return Out(vec4<f32>(c, 1.0), depth);
}
