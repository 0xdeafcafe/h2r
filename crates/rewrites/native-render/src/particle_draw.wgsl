// The particle draw (docs/graphics/native-particles.md, "GPU particle
// systems"): one instance a particle, read straight from the system's
// buffer, six vertices a quad. The instance count is the update's, in the
// indirect arguments; no vertex buffer. The structs are
// particle_common.wgsl's, prepended by particle_compute.rs.
//
// The strip draw below (ribbon_draw.rs) shares the view, the sprite, the
// outputs and the W-buffered depth: contrails, effect quads and
// billboards, each one strip of its own vertices.

struct View {
    clip_from_world: mat4x4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    w_row: vec4<f32>,
    // (full scale, clip min, clip max, flags: 1 floor, 2 clamp).
    depth: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> particles: array<Particle>;
@group(0) @binding(1) var<uniform> view: View;
@group(0) @binding(2) var sprite: texture_2d<f32>;
@group(0) @binding(3) var sprite_sampler: sampler;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) next_uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) blend: f32,
    // The W-buffer value (fs_w).
    @location(4) w: f32,
}

// The D3D diagonal: (0,1,2), (0,2,3).
const CORNERS = array<vec2<f32>, 6>(
    vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
);

@vertex
fn vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Out {
    let p = particles[i];
    var corners = CORNERS;
    let c = corners[v];
    let local = vec2<f32>(mix(p.corners.x, p.corners.z, c.x), mix(p.corners.y, p.corners.w, c.y)) * p.size;
    let s = sin(p.rotation);
    let k = cos(p.rotation);
    let turned = vec2<f32>(local.x * k - local.y * s, local.x * s + local.y * k);
    let world = p.position + view.right.xyz * turned.x + view.up.xyz * turned.y;
    var out: Out;
    out.clip = view.clip_from_world * vec4<f32>(world, 1.0);
    out.uv = p.window.xy + c * p.window.zw;
    out.next_uv = p.next_window.xy + c * p.next_window.zw;
    out.colour = unpack4x8unorm(p.colour);
    out.blend = p.blend;
    out.w = dot(view.w_row, vec4<f32>(world, 1.0));
    return out;
}

fn sprite_colour(in: Out) -> vec4<f32> {
    let a = textureSample(sprite, sprite_sampler, in.uv);
    let b = textureSample(sprite, sprite_sampler, in.next_uv);
    return mix(a, b, in.blend) * in.colour;
}

// The final combiner of each particle pass (particle_compute.rs
// `Program`): 0 the sprite times the colour, 1 its rgb times the colour's
// alpha, 2 its rgb times its own alpha.
fn shaded(in: Out, program: u32) -> vec4<f32> {
    let s = sprite_colour(in);
    if (program == 1u) {
        return vec4<f32>(s.rgb * in.colour.a, s.a);
    }
    if (program == 2u) {
        return vec4<f32>(s.rgb * s.a, s.a);
    }
    return s;
}

// D3D's alpha test as the passes set it: ALPHAFUNC greater, ALPHAREF 1,
// on the 8-bit alpha.
fn alpha_tested(c: vec4<f32>) -> vec4<f32> {
    if (round(clamp(c.a, 0.0, 1.0) * 255.0) <= 1.0) {
        discard;
    }
    return c;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return shaded(in, 0u);
}

@fragment
fn fs_tested(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested(shaded(in, 0u));
}

@fragment
fn fs_colour_alpha_tested(in: Out) -> @location(0) vec4<f32> {
    return alpha_tested(shaded(in, 1u));
}

@fragment
fn fs_own_alpha(in: Out) -> @location(0) vec4<f32> {
    return shaded(in, 2u);
}

struct Stored {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// The W-buffered draw: the depth tested is the guest's W-buffer value, as
// its programs store it (cull_gpu.rs `DepthModel::program`): W held to
// the clip range (out of it culled, or clamped), floored for an integer
// format, over the full scale. `colour` is sampled first, in uniform
// control flow.
fn w_stored(in: Out, colour: vec4<f32>) -> Stored {
    let flags = u32(view.depth.w);
    var w = in.w;
    if (w < view.depth.y || w > view.depth.z) {
        if ((flags & 2u) == 0u) {
            discard;
        }
        w = clamp(w, view.depth.y, view.depth.z);
    }
    if ((flags & 1u) != 0u) {
        w = floor(w);
    }
    var out: Stored;
    out.colour = colour;
    out.depth = clamp(w / view.depth.x, 0.0, 1.0);
    return out;
}

@fragment
fn fs_w(in: Out) -> Stored {
    return w_stored(in, shaded(in, 0u));
}

@fragment
fn fs_w_tested(in: Out) -> Stored {
    return w_stored(in, alpha_tested(shaded(in, 0u)));
}

@fragment
fn fs_w_colour_alpha_tested(in: Out) -> Stored {
    return w_stored(in, alpha_tested(shaded(in, 1u)));
}

@fragment
fn fs_w_own_alpha(in: Out) -> Stored {
    return w_stored(in, shaded(in, 2u));
}

// The strip draw (docs/graphics/native-particles.md, "Contrails and effect
// quads"): world-space vertices of a strip, the bitmap times the vertex
// colour, combined as the setup's blend mode builds the combiner
// (contrail_material.rs `material`) or as the flare pass builds it, and
// the depth tested the guest's W-buffer value (`w_stored`).
struct StripDraw {
    // x: the blend mode; y: 1 for the three-stage combiner; z: 1 for the
    // lens-flare pass's combiner.
    mode: vec4<u32>,
    // x: the flare combiner's register 8 (its V1 alpha).
    values: vec4<f32>,
}

@group(0) @binding(4) var<uniform> strip: StripDraw;

fn strip_out(position: vec3<f32>, uv: vec2<f32>, colour: vec4<f32>) -> Out {
    var out: Out;
    out.clip = view.clip_from_world * vec4<f32>(position, 1.0);
    out.uv = uv;
    out.next_uv = uv;
    out.colour = colour;
    out.blend = 0.0;
    out.w = dot(view.w_row, vec4<f32>(position, 1.0));
    return out;
}

// A contrail's or billboard's vertex: position, texture coordinates, a
// D3DCOLOR.
@vertex
fn vs_strip(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
) -> Out {
    return strip_out(position, uv, colour);
}

// An effect quad's vertex: position and texture coordinates; the colour
// is white.
@vertex
fn vs_strip_plain(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>) -> Out {
    return strip_out(position, uv, vec4<f32>(1.0));
}

// The combiner the blend mode builds. Stage 0 is the bitmap times the
// vertex colour for rgb, and the bitmap's alpha for alpha. The mode adds
// a stage: 0 and 7 times the vertex alpha into alpha; 1, 5 fade the rgb
// to white by the vertex alpha, 2 to grey; 3, 4, 6 and 7 times it into
// rgb. The others (8 to 11) add an empty stage.
fn strip_combined(in: Out) -> vec4<f32> {
    let t = textureSample(sprite, sprite_sampler, in.uv);
    let c = t * in.colour;
    let mode = strip.mode.x;
    var rgb = c.rgb;
    var alpha = t.a;
    if (strip.mode.y != 0u) {
        // Three stages (material block flag bit 1): the bitmap squared,
        // squared again, then blended to the bitmap by the vertex colour:
        // (1 - v) * t^4 + v * t.
        let t2 = t.rgb * t.rgb;
        rgb = (vec3<f32>(1.0) - in.colour.rgb) * (t2 * t2) + in.colour.rgb * t.rgb;
    }
    if (strip.mode.z != 0u) {
        // The flare pass (0x0002e11f..0x0002e15b): V1 = s (1 - v), R0 =
        // t^2, R1 = R0^2, V0 = v t; the final combiner V1 R0 R1 + V0, its
        // alpha the vertex alpha.
        let t2 = t.rgb * t.rgb;
        let v1 = strip.values.x * (vec3<f32>(1.0) - in.colour.rgb);
        rgb = clamp(v1 * (t2 * t2 * t2) + in.colour.rgb * t.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        alpha = in.colour.a;
    }
    if (mode == 0u || mode == 7u) {
        alpha = c.a;
    }
    if (mode == 1u || mode == 5u) {
        rgb = rgb * in.colour.a + (1.0 - in.colour.a);
    }
    if (mode == 2u) {
        rgb = rgb * in.colour.a + 0.5 * (1.0 - in.colour.a);
    }
    if (mode == 3u || mode == 4u || mode == 6u || mode == 7u) {
        rgb = rgb * in.colour.a;
    }
    return vec4<f32>(rgb, alpha);
}

@fragment
fn fs_strip_w(in: Out) -> Stored {
    return w_stored(in, strip_combined(in));
}
