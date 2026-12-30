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
    // The paint-in (`bodies::Formation::reveal`): x the front's distance
    // from the join, y the span of the arrival keys, z the front's speed
    // (units a second), w the noise seed. y zero: every piece drawn whole.
    reveal: vec4<f32>,
    // Its shape: x how far the wire leads the fill (negative seconds
    // for the opening survey), y the light panels'
    // width, z the noise on the front, w the projection clock in seconds.
    reveal_shape: vec4<f32>,
    lamp_origin: vec4f, // world origin, cutoff distance (zero disables)
    lamp_axis: vec4f,   // forward, slope of the cone
    lamp_colour: vec4f, // scaled RGB, distance where fading starts
    fixtures: array<vec4f, 4>,
    eye: vec4f, // world camera, w selects the live glazing pass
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
@group(2) @binding(2) var layer_1: texture_2d<f32>;
@group(2) @binding(3) var layer_2: texture_2d<f32>;
@group(2) @binding(4) var layer_3: texture_2d<f32>;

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
    // x the surface channel (`light.b`'s low four bits), y 1 for a
    // vertex of the paint-in (`bodies::REVEAL_TAG`).
    @location(6) @interpolate(flat) tags: vec2<u32>,
    // The paint-in: xyz the face's outline functions (zero on an edge of
    // its polygon, `reveal_corner`), w the arrival key's root, 0 to 1.
    @location(7) reveal: vec4<f32>,
    @location(8) layers: vec4<f32>,
};

// A paint-in vertex's arrival key from its alpha (`bodies::RevealKeys`):
// the low seven bits, the square root of its share of the span.
fn sqrt_key(alpha: f32) -> f32 {
    return f32(u32(round(alpha * 255.0)) & 127u) / 127.0;
}

// A corner class's outline functions. Over a face's fan (first corner,
// second, any between, last) every edge of the polygon has one function
// zero at both its ends, no diagonal does, and no function is zero on a
// whole triangle, so `min` of the three is zero on the outline only.
fn reveal_corner(corner: u32) -> vec3<f32> {
    var e = vec3<f32>(1.0, 1.0, 0.0);
    if (corner == 0u) {
        e = vec3<f32>(0.0, 0.0, 1.0);
    } else if (corner == 1u) {
        e = vec3<f32>(0.0, 1.0, 0.0);
    } else if (corner == 2u) {
        e = vec3<f32>(1.0, 0.0, 0.0);
    }
    return e;
}

// The opening's clock runs up to zero as the survey settles, then the
// regular panels radiate from the landing pad. A shared world-space
// channel keeps the waterline in register across adjacent patch edges.
fn survey_water(p: vec2f, phase: f32) -> f32 {
    let bend = 9.0 * sin(p.x * 0.079 + phase * 0.53)
        + 4.0 * sin(p.x * 0.164 - phase * 0.81);
    let lake = length((p - vec2f(42.0 + 8.0 * sin(phase), 3.0)) * vec2f(0.61, 1.0));
    return min(abs(p.y - bend) - 2.4, lake - 9.5);
}

fn survey_height(p: vec3f) -> f32 {
    let t = frame.reveal.x / frame.reveal.z;
    let phase = t + frame.reveal.w * 0.001;
    let bank = survey_water(p.xy, phase);
    let ridge = 1.0 - abs(sin(0.081 * p.x + 0.036 * p.y + phase));
    let fold = sin(p.y * 0.132 + sin(0.16 * p.x - phase)) * 0.5 + 0.5;
    let meadow = 0.7 + 4.2 * fold + 2.1 * sin(phase * 1.4 + 0.1 * p.x);
    let peak = 9.0 + ridge * (15.0 + 18.0 * fold) + 6.0 * sin(phase + 0.22 * p.y);
    let relief = mix(meadow, peak, smoothstep(13.0, 52.0, bank));
    let z = mix(-0.65, relief, smoothstep(0.0, 9.0, bank));
    // Keep the playable foreground on the installed surface even if the
    // driver moves during the preview. Settle before the first panel.
    let distant = smoothstep(10.0, 24.0, distance(p.xy, frame.eye.xy));
    return mix(p.z, z, distant * (1.0 - smoothstep(-1.85, -0.1, t)));
}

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
    // A heightfield has one rigid identity node. Its four weights carry
    // the local surface mixture, independent of the vertex light and reveal.
    let skin = select(weight, vec4f(1.0, 0.0, 0.0, 0.0), frame.ambient.w > 0.0);
    var p = vec3<f32>(0.0);
    var n = vec3<f32>(0.0);
    for (var k = 0u; k < 4u; k = k + 1u) {
        let w = skin[k];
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
    // The stream's blue byte: the surface channel low, the paint-in's tag
    // and corner class high (`bodies::Formation::tagged`).
    let blue = u32(round(light.b * 255.0));
    let tagged = (blue & 16u) != 0u;
    let key = sqrt_key(light.a);
    var out: V;
    out.tags = vec2<u32>(blue & 15u, u32(tagged));
    if (tagged && frame.depth.w < 0.5 && frame.ambient.w > 0.0 &&
        frame.reveal_shape.x < 0.0 && frame.reveal.x < 0.0) {
        p.z = survey_height(p);
    }
    // The projected schematic stands upright above its physical lens.
    // Turn the envelope around Z so the foot remains fixed to the emitter.
    if (frame.eye.w > 0.5 && (out.tags.x == 13u || out.tags.x == 14u)) {
        let centre = p - vec3f(0.48 * uv.x, 0.0, 0.0);
        let delta = frame.eye.xy - centre.xy;
        let right = vec2f(-delta.y, delta.x) / max(length(delta), 0.00001);
        p = centre + vec3f(right * (0.48 * uv.x), 0.0);
    }
    out.reveal = vec4<f32>(reveal_corner((blue >> 5u) & 3u), select(1.0, key, tagged));
    out.position = frame.view_proj * vec4<f32>(p, 1.0);
    // A rising patch moves its body, so the height coordinate must be
    // relative to the mesh like its XY coordinates.
    out.uv = vec3<f32>(uv, -position.z * frame.ambient.w);
    out.normal = n;
    out.highlight = unpack4x8unorm(inst.highlight);
    out.light = light;
    out.layers = weight;
    out.world = p;
    let corner = vertex % 3u;
    out.bary = vec3<f32>(f32(corner == 0u), f32(corner == 1u), f32(corner == 2u));
    return out;
}

struct Out {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn w_depth(position: vec4<f32>, seabed: bool) -> f32 {
    let w = 1.0 / position.w;
    // The polygon offset, as the structure's programs add theirs: units
    // plus slope times the fragment's slope, to the W depth.
    let slope = max(abs(dpdx(w)), abs(dpdy(w)));
    // At a grazing angle a pixel of slope can pull a whole sandbar
    // through the ocean. Only coplanar overlays need that offset.
    let biased = w + frame.offset.x + frame.offset.y * slope;
    let z = select(biased, w, seabed) * frame.depth.x * frame.depth.y;
    let q = select(z, floor(z), frame.depth.z != 0.0);
    return clamp(q / frame.depth.x, 0.0, 1.0);
}

// The debug modes (docs/apps/studio/inspect.md, "Views"); `mode` >= 1.
fn debug_color(mode: f32, v: V, lit: vec3<f32>) -> vec3<f32> {
    if (mode < 1.5) {
        let d = fwidth(at_corners);
        let a = smoothstep(vec3<f32>(0.0), d * 1.5, at_corners);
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
fn live_sun(w: f32, at: vec3<f32>, n: vec3<f32>, baked: f32) -> vec4<f32> {
    return vec4f(vec3f(1.0), baked);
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

// The paint-in's noise: a hash and smooth value noise in -1..1, fixed by
// the position and the seed alone, so a replay draws the same front.
fn reveal_hash(c: vec3<i32>, seed: u32) -> f32 {
    var h = (bitcast<u32>(c.x) * 0x8da6b343u) ^ (bitcast<u32>(c.y) * 0xd8163841u)
          ^ (bitcast<u32>(c.z) * 0xcb1ab31fu) ^ (seed * 0x9e3779b9u);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) / 16777215.0;
}

fn reveal_noise(p: vec3f, seed: u32) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(reveal_hash(i, seed), reveal_hash(i + vec3<i32>(1, 0, 0), seed), u.x);
    let b = mix(reveal_hash(i + vec3<i32>(0, 1, 0), seed), reveal_hash(i + vec3<i32>(1, 1, 0), seed), u.x);
    let c = mix(reveal_hash(i + vec3<i32>(0, 0, 1), seed), reveal_hash(i + vec3<i32>(1, 0, 1), seed), u.x);
    let d = mix(reveal_hash(i + vec3<i32>(0, 1, 1), seed), reveal_hash(i + vec3<i32>(1, 1, 1), seed), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z) * 2.0 - 1.0;
}

// The paint-in (docs/engine/native-render/objects/native-objects-programs.md,
// "Incursion passage formation"). `lead` is how far the fill has passed
// the fragment, in world units, noise included. Far ahead: terrain only. Ahead:
// a faint wire on the face outlines, flickering in. At the fill: a bright
// band of faceted hard-light panels, screen-door translucent, with a
// rising scan line and glowing seams. Behind: the panels cool into the
// material and an edge trace fades. Alpha 0 discards. `widths` are the
// outline functions' and the ground lattice's screen derivatives, taken
// in uniform control flow.
fn reveal_paint(c: vec3f, v: V, n: vec3f, terrain: bool, outline_width: vec3f, lattice_width: vec2f) -> vec4f {
    let r = frame.reveal;
    let s = frame.reveal_shape;
    let seed = u32(r.w);
    let speed = max(r.z, 1e-3);
    let t = r.x / speed;
    let survey = s.x < 0.0;
    let arrival = select(v.reveal.w * v.reveal.w * r.y, length(v.world.xy), survey);
    let q = v.world * 0.21;
    let wobble = 0.65 * reveal_noise(q, seed) + 0.35 * reveal_noise(q * 2.9 + vec3f(17.0), seed);
    let lead = r.x - arrival + s.z * wobble;
    // On an open pass the next ridge is already the skyline. Keep its
    // depth and the collision-height road continuous under the wire.
    let under = vec4f(c, select(0.0, 1.0, terrain));
    if (!survey && lead < -s.x) { return under; }
    // Pixels to the nearest outline: the face's polygon, or on ground a
    // two-unit lattice that follows the heightfield.
    var edge: f32;
    if (terrain) {
        let g = v.world.xy * 0.5;
        let d = (0.5 - abs(fract(g) - 0.5)) / max(lattice_width, vec2f(1e-5));
        edge = min(d.x, d.y);
    } else {
        let d = v.reveal.xyz / max(outline_width, vec3f(1e-5));
        edge = min(d.x, min(d.y, d.z));
    }
    let wire = 1.0 - smoothstep(0.5, 1.75, edge);
    // A fixed pattern a screen pixel (interleaved gradient noise): the
    // panels' translucency is a steady screen door, not a shimmer.
    let px = floor(v.position.xy);
    let door = fract(52.9829189 * fract(0.06711056 * px.x + 0.00583715 * px.y));
    let ice = vec3f(0.42, 0.88, 1.0);
    let white = vec3f(0.86, 0.98, 1.0);
    if (lead < 0.0) {
        if (survey) {
            // Thin out the receding lattice before its cells become
            // smaller than a pixel. Both axes keep their own footprint.
            if (terrain) {
                let grid = abs(fract(0.5 * v.world.xy + 0.5) - 0.5);
                let px_dist = grid / max(lattice_width, vec2f(1e-5));
                let lines = (1.0 - smoothstep(vec2f(0.25), vec2f(1.25), px_dist))
                    * (1.0 - smoothstep(vec2f(0.14), vec2f(0.55), lattice_width));
                let scan = exp(-0.027 * abs(arrival - (t - s.x) * 36.0));
                let high = smoothstep(1.0, 32.0, v.world.z);
                let ink = mix(vec3f(0.012, 0.038, 0.079), vec3f(0.052, 0.18, 0.26), high);
                let bank = survey_water(v.world.xy, t + r.w * 0.001);
                let water = (1.0 - smoothstep(-0.25, 0.5, bank))
                    * (1.0 - smoothstep(-1.85, -0.1, t))
                    * smoothstep(10.0, 24.0, distance(v.world.xy, frame.eye.xy));
                let blue = vec3f(0.01, 0.38, 0.68) * (1.0 + exp(-abs(bank) * 2.0));
                return vec4f(ink + blue * water + ice * (0.32 + 0.6 * scan + 0.2 * high)
                    * max(lines.x, lines.y), 1.0);
            }
            // Sparse outlines leave the evolving horizon visible through
            // the launch hall. Keep nearby physical obstacles legible.
            if (wire < 0.3 && distance(v.world.xy, frame.eye.xy) > 9.0) {
                return under;
            }
            return vec4f(vec3f(0.018, 0.053, 0.088) + ice * (0.7 * wire), 1.0);
        }
        let near = 1.0 + lead / max(s.x, 1e-3);
        // Each stretch of wire lights at its own moment and flickers
        // until the fill reaches it.
        let flick = reveal_hash(vec3<i32>(i32(floor(arrival * 0.5)), i32(floor(t * 20.0)), 3), seed);
        let on = select(0.25, 1.0, flick < near * 1.4);
        if (wire * on < 0.3) {
            return under;
        }
        return vec4f(ice * (0.25 + 1.6 * near * near) * on, 1.0);
    }
    let band = max(s.y, 1e-3);
    if (lead < band) {
        let k = lead / band;
        // The facets catch a fixed key light; the scan line sweeps up.
        let facet = 0.45 + 0.55 * abs(dot(n, vec3f(0.36, -0.48, 0.80)));
        let scan = pow(0.5 + 0.5 * sin(v.world.z * 4.0 - t * 12.0), 12.0);
        let panel = ice * facet * (0.7 + 1.8 * scan);
        // Translucent at the fill, solid by the back of the band.
        if (wire < 0.5 && door > 0.3 + 0.7 * smoothstep(0.0, 0.7, k)) {
            return under;
        }
        let hot = 1.0 - smoothstep(0.0, 0.2, k);
        let body = mix(panel, c, smoothstep(0.35, 1.0, k));
        return vec4f(body + white * (2.4 * hot + wire * (2.2 - 1.4 * k)), 1.0);
    }
    // Behind the band: the material, its edge trace and glow cooling off.
    let age = (lead - band) / speed;
    return vec4f(c + ice * (wire * 1.6 * exp(-age * 2.2) + 0.2 * exp(-age * 4.0)), 1.0);
}

// Each lattice point owns a view of the same installed bitmap. Transform
// the pixel footprint with it, so a change of cell cannot bias the mip.
fn ground_tile(image: texture_2d<f32>, key: vec2f, uv: vec2f, dx: vec2f, dy: vec2f, wall: bool) -> vec4f {
    let h = fract(key.xyx * vec3f(0.1031, 0.1030, 0.0973));
    let r = h + vec3f(dot(h, h.yzx + vec3f(33.33)));
    let seed = fract((r.xxy + r.yzz) * r.zyx);
    // Keep bedding roughly horizontal across the cliff. Full turns make
    // the same strata look like a patchwork of small interlocking rocks.
    let angle = select(6.2831853 * seed.z, 0.42 * (seed.z - 0.5), wall);
    let axis = vec2f(cos(angle), sin(angle)) * mix(0.62, 1.0, seed.x);
    let turn = mat2x2f(axis, vec2f(-axis.y, axis.x));
    return textureSampleGrad(image, linear, turn * uv + seed.xy, turn * dx, turn * dy);
}

fn ground_sample(image: texture_2d<f32>, coord: vec2f, gx: vec2f, gy: vec2f, varied: bool, wall: bool) -> vec4f {
    if (!varied) {
        return textureSampleGrad(image, linear, coord, gx, gy);
    }
    let scale = select(1.0, 0.43, wall);
    let uv = coord * scale;
    let dx = gx * scale;
    let dy = gy * scale;
    // Equilateral triangles in mesh space. Along an edge the opposite
    // weight goes to zero and the adjacent triangles share both samples.
    let p = vec2f(uv.x - 0.57735027 * uv.y, 1.15470054 * uv.y) * 0.8;
    let f = fract(p);
    let upper = f.x + f.y > 1.0;
    let corner = select(vec2f(0.0), vec2f(1.0), upper);
    let key = floor(p) + corner;
    let d = select(1.0, -1.0, upper);
    let v = abs(f - corner);
    let w = vec3f(max(0.0, 1.0 - v.x - v.y), v);
    let k = w * w / dot(w, w);
    return k.x * ground_tile(image, key, uv, dx, dy, wall)
         + k.y * ground_tile(image, key + vec2f(d, 0.0), uv, dx, dy, wall)
         + k.z * ground_tile(image, key + vec2f(0.0, d), uv, dx, dy, wall);
}

// Bend the broad strata before choosing the triangles so the two rock
// layers do not repeat on a common grid. Use the same change of basis
// for the pixel footprint. The maximum row sum of the displacement
// derivative is below 0.38, so neither axis can fold back on itself.
fn ground_wall(image: texture_2d<f32>, flags: u32, uv: vec2f, dx: vec2f, dy: vec2f) -> vec4f {
    if ((flags & 0x1100u) == 0u) {
        return ground_sample(image, uv, dx, dy, (flags & 1u) != 0u, true);
    }
    let offset = select(vec2f(0.0), vec2f(13.71, -8.37), (flags & 0x1000u) != 0u);
    let p = (uv + offset) * 0.43;
    let basis = mat2x2f(vec2f(0.37, 0.59), vec2f(0.62, -0.28));
    let phase = basis * p;
    let amplitude = vec2f(0.32, 0.43);
    let slope = amplitude * cos(phase);
    return ground_sample(image, uv + offset + amplitude * sin(phase) / 0.43,
        dx + slope * (basis * dx), dy + slope * (basis * dy), true, true);
}

// Mesh-space projections (+X,-Y), (+Y,-Z) and (+X,-Z) stay attached
// during reveal. Skip inactive axes and layers using explicit gradients.
fn ground_layer(image: texture_2d<f32>, flags: u32, fine: f32, axis: vec3f,
                uv: vec3f, dx: vec3f, dy: vec3f) -> vec4f {
    let varied = (flags & 1u) != 0u;
    var colour = vec4f(0.0);
    if (axis.z > 0.0) {
        var top = ground_sample(image, uv.xy, dx.xy, dy.xy, varied, false);
        if ((flags & 16u) != 0u && fine > 0.0) {
            // Sand already uses the level's tinted detail as its base.
            // Blend a finer copy to keep that tint and the wet edge intact.
            let rate = vec2f(6.7, 7.3);
            let grains = textureSampleGrad(image, linear, uv.xy * rate, dx.xy * rate, dy.xy * rate);
            top = vec4f(mix(top.rgb, grains.rgb, fine), top.a);
        }
        colour += axis.z * top;
    }
    if (axis.x > 0.0) {
        colour += axis.x * ground_wall(image, flags, vec2f(-uv.y, uv.z),
            vec2f(-dx.y, dx.z), vec2f(-dy.y, dy.z));
    }
    if (axis.y > 0.0) {
        colour += axis.y * ground_wall(image, flags, uv.xz, dx.xz, dy.xz);
    }
    return colour;
}

fn sand_detail(world: vec3f) -> f32 {
    return 0.57 * (1.0 - smoothstep(2.5, 12.0, distance(frame.eye.xyz, world)));
}

// Keep the film continuous across the joint between painted terrain
// and the submerged sand shelf. Grain breaks up its upper edge.
fn wet_sand(colour: vec4f, above: f32, weight: f32) -> vec4f {
    let grain = clamp(colour.g - 0.4, -0.2, 0.2);
    let wet = (1.0 - smoothstep(0.01, 0.27, above + grain * 0.34))
        * smoothstep(-0.4, -0.04, above) * weight;
    return vec4f(colour.rgb * mix(vec3f(1.0), vec3f(0.58, 0.62, 0.65), wet), colour.a);
}

// Irregular material edges. Paint is one set of weights per half-unit
// cell, so a linear blend of the vertex weights draws every transition
// as a soft ramp stair-stepped along the 0.5 wu grid. Halo 2's blends
// break along the textures' own relief instead. Inside a transition each
// layer bids its weight plus world-space value noise (two octaves, its
// own per layer), its texture's brightness as relief, and on sloping
// ground a lift for the two rock layers. The bids within EDGE_WIDTH of
// the highest share the fragment. Fully painted ground is untouched, and
// every input (vertex weights, world position, shared normal, world UV)
// agrees on both sides of a patch seam. `model_gpu::ground_edges` is the
// CPU copy the tests read.
const EDGE_NOISE: f32 = 0.45;
const EDGE_RELIEF: f32 = 0.2;
const EDGE_SLOPE: f32 = 0.25;
const EDGE_WIDTH: f32 = 0.1;

fn edge_bid(weight: f32, relief: f32, world: vec2f, layer: f32, rock: f32) -> f32 {
    if (weight <= 0.0) {
        return -1000.0;
    }
    let coarse = reveal_noise(vec3f(world * 0.5, layer * 17.0), 0x51u);
    let close = reveal_noise(vec3f(world * 1.9, layer * 17.0 + 5.0), 0x52u);
    return weight + EDGE_NOISE * (0.65 * coarse + 0.35 * close)
        + EDGE_RELIEF * (relief - 0.5) + EDGE_SLOPE * rock;
}

fn ground_edges(w: vec4f, relief: vec4f, world: vec2f, up: f32) -> vec4f {
    if (max(max(w.x, w.y), max(w.z, w.w)) >= 0.999) {
        return w;
    }
    let steep = 1.0 - clamp(up, 0.0, 1.0);
    let bid = vec4f(
        edge_bid(w.x, relief.x, world, 0.0, 0.0),
        edge_bid(w.y, relief.y, world, 1.0, steep),
        edge_bid(w.z, relief.z, world, 2.0, steep),
        edge_bid(w.w, relief.w, world, 3.0, 0.0));
    let top = max(max(bid.x, bid.y), max(bid.z, bid.w));
    let share = max(bid - vec4f(top - EDGE_WIDTH), vec4f(0.0));
    return share / dot(share, vec4f(1.0));
}

fn relief_of(c: vec4f) -> f32 {
    return dot(c.rgb, vec3f(0.299, 0.587, 0.114));
}

fn ground_blend(v: V, n: vec3f, dx: vec3f, dy: vec3f) -> vec4f {
    var axis = vec3f(0.0, 0.0, 1.0);
    if (abs(n.z) < 0.95) {
        let a = max(n * n - vec3f(0.1), vec3f(0.0));
        axis = a * a / dot(a, a);
    }
    // Low four bits vary the broad patches. High four add close grain.
    let mask = u32(round(v.highlight.r * 255.0)) | (u32(round(v.highlight.b * 255.0)) << 8u);
    let fine = sand_detail(v.world);
    let painted = max(v.layers, vec4f(0.0));
    let total = dot(painted, vec4f(1.0));
    if (total <= 0.0) {
        return ground_layer(base_map, mask, fine, axis, v.uv, dx, dy);
    }
    var c0 = vec4f(0.0);
    var c1 = vec4f(0.0);
    var c2 = vec4f(0.0);
    var c3 = vec4f(0.0);
    if (painted.x > 0.0) {
        c0 = ground_layer(base_map, mask, fine, axis, v.uv, dx, dy);
    }
    if (painted.y > 0.0) {
        c1 = ground_layer(layer_1, mask >> 1u, fine, axis, v.uv, dx, dy);
    }
    if (painted.z > 0.0) {
        c2 = ground_layer(layer_2, mask >> 2u, fine, axis, v.uv, dx, dy);
    }
    if (painted.w > 0.0) {
        c3 = ground_layer(layer_3, mask >> 3u, fine, axis, v.uv, dx, dy);
    }
    let relief = vec4f(relief_of(c0), relief_of(c1), relief_of(c2), relief_of(c3));
    let w = ground_edges(painted / total, relief, v.world.xy, n.z);
    let colour = w.x * c0 + w.y * c1 + w.z * c2 + w.w * c3;
    // Sand holds a film above the waterline. Use the actual blend weight
    // and the mesh elevation, so dry rock and a rising reveal stay stable.
    let level = round(v.highlight.g * 255.0);
    if (level > 0.0 && (mask & 240u) != 0u) {
        let sand = vec4f((vec4u(mask) >> vec4u(4u, 5u, 6u, 7u)) & vec4u(1u));
        let above = -v.uv.z / frame.ambient.w - (level - 128.0) * 0.125;
        return wet_sand(colour, above, dot(sand, w));
    }
    return colour;
}

fn filament(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let d = b - a;
    return length(p - a - d * clamp(dot(p - a, d) / max(dot(d, d), 0.00001), 0.0, 1.0));
}

// Studio brief 9348a871adef. Rotate at eight degrees per second, with
// a faint two-Hz pulse and a brighter sweep when the player approaches.
fn schematic(v: V, pixel: vec2f) -> vec4f {
    let t = frame.reveal_shape.w;
    let phase = t * 0.13962634;
    let p = v.uv.xy;
    let lens = vec2f(0.0, -0.88);
    let ring = abs(length((p - lens) * vec2f(1.0, 3.0)) - 0.16);
    let axis = vec2f(0.68 * cos(phase), 0.23 * sin(phase));
    let side = vec2f(-0.2 * sin(phase), 0.08 * cos(phase));
    var lines = ring;
    var fill = 0.0;
    var rays = 1.0;
    if (v.tags.x == 13u) {
        // Two rails and a pair of flared pylons spanning the drive.
        let q = p - vec2f(0.0, 0.14);
        for (var i = 0; i < 2; i++) {
            let signum = select(-1.0, 1.0, i == 1);
            let rail = side * signum;
            let end = axis * signum;
            lines = min(lines, filament(q, rail - axis, rail + axis));
            lines = min(lines, filament(q, end - side, end + side));
            let foot = end * 0.83 - vec2f(0.0, 0.39);
            let peak = end * 0.54 + vec2f(0.0, 0.4);
            lines = min(lines, filament(q, foot, peak));
            lines = min(lines, filament(q, peak, end));
            rays = min(rays, filament(q, lens - vec2f(0.0, 0.14), foot));
        }
        fill = 1.0 - smoothstep(0.05, 0.10, filament(q, -axis, axis));
    } else {
        // The crypt's split diamond, floating around a white core.
        let q = vec2f(abs(p.x), abs(p.y - 0.14));
        let apex = vec2f(0.0, 0.63);
        let waist = vec2f(0.4 + 0.16 * cos(phase), 0.0);
        lines = min(lines, filament(q, apex, waist));
        lines = min(lines, filament(q, apex * 0.69, waist * 0.57));
        lines = min(lines, abs(length(q) - 0.105));
        fill = 1.0 - smoothstep(0.9, 1.0, q.x / waist.x + q.y / apex.y);
        rays = filament(p, lens, vec2f(0.0, -0.49));
    }
    let width = clamp(max(pixel.x, pixel.y), 0.008, 0.07);
    let wire = 1.0 - smoothstep(0.006, 0.012 + width, lines);
    let glow = 1.0 - smoothstep(0.0, 0.08, min(lines, rays));
    let near_eye = 1.0 - smoothstep(3.0, 16.0, distance(frame.eye.xyz, v.world));
    let sweep = 1.0 - smoothstep(0.0, 0.16, abs(length(p - lens) - fract(t * 0.5) * 2.0));
    let bright = sweep * near_eye + 0.65 * (1.0 - smoothstep(0.0, 0.09, ring));
    let cyan = mix(vec3f(0.118, 0.478, 0.588), vec3f(0.322, 0.839, 0.957), max(wire, glow));
    let alpha = max(0.18 * fill, 0.54 * wire + 0.16 * glow);
    return vec4f(mix(cyan, vec3f(0.847, 0.965, 1.0), min(bright, 1.0)),
                 alpha * (0.83 + 0.17 * near_eye + 0.04 * sin(t * 12.56637)));
}

// The pixel's place in its triangle, one share for each corner (see
// world.wgsl).
var<private> at_corners: vec3<f32>;

@fragment
fn fs_main(v: V, @builtin(front_facing) front: bool) -> Out {
    at_corners = v.bary;
    let channel = v.tags.x;
    let dx = dpdx(v.uv);
    let dy = dpdy(v.uv);
    let pixel = fwidth(v.uv.xy);
    let outline_width = fwidth(v.reveal.xyz);
    let lattice_width = fwidth(v.world.xy * 0.5);
    var hole = false;
    let len = length(v.normal);
    var n = vec3<f32>(0.0, 0.0, 1.0);
    var facing = 0.0;
    if (len > 1e-6) {
        n = v.normal / len;
        facing = max(dot(n, frame.light.xyz), 0.0);
    }
    var base: vec4f;
    if (frame.ambient.w > 0.0) {
        base = ground_blend(v, n, dx, dy);
    } else if (channel == 15u && n.z > 0.95 && v.world.z < 0.0) {
        // The ocean shelf shares the beach's XY projection and sea level
        // zero. Use the same varied sand layer (bits 0 and 4) at the join.
        let sand = ground_layer(base_map, 0x11u, sand_detail(v.world), vec3f(0.0, 0.0, 1.0), v.uv, dx, dy);
        base = wet_sand(sand, v.world.z, 1.0);
    } else if (channel == 9u) {
        base = vec4f(canvas(v.uv.xy, pixel, n.z), 1.0);
    } else if (channel == 10u) {
        base = shade_mesh(v.uv.xy, pixel);
        // A thin convex roof has two skins. Keep one optical layer so
        // the far skin cannot fill the gaps at an oblique angle.
        hole = !front || base.a == 0.0;
    } else {
        // A rock face keeps its broad bedding. Modulate only the close
        // view with the shader's fine grain. A missing layer is 1x1 white.
        base = ground_sample(base_map, v.uv.xy, dx.xy, dy.xy, channel == 11u || channel == 15u, true);
        if (channel == 11u && textureDimensions(layer_1, 0).x > 1u) {
            let near = 1.0 - smoothstep(5.0, 22.0, distance(frame.eye.xyz, v.world));
            if (near > 0.0) {
                let frequency = 0.43 * 12.0;
                let grain = textureSampleGrad(layer_1, linear, v.uv.xy * frequency,
                                              dx.xy * frequency, dy.xy * frequency);
                base = vec4f(base.rgb * mix(vec3f(1.0), 2.0 * grain.rgb, near), base.a);
            }
        }
    }
    var lit = frame.ambient.rgb + frame.light.w * facing;
    if (v.light.a > 0.5 && frame.sun.w > 0.5) {
        // Built ground (`model_gpu::lit`): the open sky by the normal and
        // the vertex's sky share, the sun by its facing and the vertex's
        // sun share, as the cluster stage lights the level. Where the
        // moving sun map covers the fragment the maps shadow it in the
        // baked share's place.
        let w = 1.0 / v.position.w;
        let live = live_sun(w, v.world, n, v.light.g);
        var e = mix(frame.sky_down.rgb, frame.sky_up.rgb, 0.5 + 0.5 * n.z);
        e = e + frame.bounce.rgb * max(0.5 - 0.5 * n.z, 0.0);
        e = e * v.light.r + frame.sun.rgb * live.rgb * facing * live.a;
        lit = live_expose(e) * 2.0;
    }
    if (frame.lamp_origin.w > 0.0) {
        let ray = v.world - frame.lamp_origin.xyz;
        let axis = normalize(frame.lamp_axis.xyz);
        let axial = dot(ray, axis);
        if (axial > 0.0 && axial < frame.lamp_origin.w) {
            let radius = 0.05 + axial * frame.lamp_axis.w;
            let spot = 1.0 - smoothstep(0.65 * radius, radius, length(ray - axial * axis));
            let fade = 1.0 - smoothstep(frame.lamp_colour.w, frame.lamp_origin.w, axial);
            lit += frame.lamp_colour.rgb * (spot * fade * max(0.0, dot(n, -normalize(ray))));
        }
    }
    // A recessed strip throws a broad pool below the hood. Restrict its
    // reach to the room and fade laterally, including on vertical returns.
    for (var i = 0u; i < 4u; i++) {
        let source = frame.fixtures[i];
        if (source.w <= 0.0) { break; }
        let delta = source.xyz - v.world;
        let d2 = dot(delta, delta);
        if (delta.z > 0.0 && d2 < source.w * source.w) {
            let toward = delta * inverseSqrt(max(0.01, d2));
            let pool = smoothstep(0.22, 0.85, toward.z) * max(dot(n, toward), 0.0);
            let fade = 1.0 - d2 / (source.w * source.w);
            lit += vec3f(0.46, 0.77, 0.98) * (pool * fade * fade);
        }
    }
    // The recessed Incursion fixtures keep their source texture in shade.
    // Apply before selection, debug views and the wire-to-solid transition.
    if (channel == 12u) {
        lit = max(lit, vec3f(0.82, 0.96, 1.0));
    }
    var c = mix(base.rgb * lit, v.highlight.rgb, v.highlight.a);
    var coverage = 1.0;
    if (frame.eye.w > 0.5 && (channel == 13u || channel == 14u)) {
        let projection = schematic(v, pixel);
        c = projection.rgb;
        coverage = projection.a;
        hole = coverage < 0.003;
    } else if (frame.eye.w > 0.5) {
        // Studio brief f71a6b8f5188 (lighting and materials, articles only).
        // A closed pane has two skins. Transmit the scene once, using
        // the exterior face from either side. The source bitmap supplies
        // the etched variation. The sky brightens at grazing angles.
        hole = hole || !front;
        let incident = normalize(v.world - frame.eye.xyz);
        let reflected = reflect(incident, n);
        let rim = pow(1.0 - clamp(abs(dot(n, incident)), 0.0, 1.0), 4.0);
        let sky = select(frame.ambient.xyz,
            mix(frame.sky_down.rgb, frame.sky_up.rgb, reflected.z * 0.5 + 0.5), frame.sun.w > 0.5);
        let tint = vec3f(0.52, 0.76, 0.84) * (vec3f(0.55) + 0.45 * base.rgb);
        c = tint * (0.42 * lit + 0.58 * sky);
        coverage = 0.16 + 0.12 * base.a + 0.49 * rim;
    }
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
    if (mode < 0.5 && v.tags.y == 1u && frame.reveal.y > 0.0) {
        let painted = reveal_paint(c, v, n, frame.ambient.w > 0.0, outline_width, lattice_width);
        c = painted.rgb;
        hole = hole || painted.a == 0.0;
    }
    let depth = w_depth(v.position, channel == 15u);
    if (hole) {
        discard;
    }
    return Out(vec4<f32>(c, coverage), depth);
}
