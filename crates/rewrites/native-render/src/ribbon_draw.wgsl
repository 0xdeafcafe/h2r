// The contrail and effect-quad draw (docs/graphics/native-particles.md,
// "Contrails and effect quads"): world-space vertices of a strip, the
// bitmap times the vertex colour, combined as the setup's blend mode
// builds the combiner (contrail_material.rs `material`), and the depth
// tested the guest's W-buffer value (particle_draw.wgsl `w_stored`).

struct View {
    clip_from_world: mat4x4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    w_row: vec4<f32>,
    // (full scale, clip min, clip max, flags: 1 floor, 2 clamp).
    depth: vec4<f32>,
}

struct Draw {
    // x: the blend mode; y: 1 for the three-stage combiner.
    mode: vec4<u32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<uniform> draw: Draw;
@group(0) @binding(2) var bitmap: texture_2d<f32>;
@group(0) @binding(3) var bitmap_sampler: sampler;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) colour: vec4<f32>,
    // The W-buffer value.
    @location(2) w: f32,
}

fn place(position: vec3<f32>, uv: vec2<f32>, colour: vec4<f32>) -> Out {
    var out: Out;
    out.clip = view.clip_from_world * vec4<f32>(position, 1.0);
    out.uv = uv;
    out.colour = colour;
    out.w = dot(view.w_row, vec4<f32>(position, 1.0));
    return out;
}

// A contrail's vertex: position, texture coordinates, a D3DCOLOR.
@vertex
fn vs(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) colour: vec4<f32>,
) -> Out {
    return place(position, uv, colour);
}

// An effect quad's vertex: position and texture coordinates; the colour
// is white.
@vertex
fn vs_plain(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>) -> Out {
    return place(position, uv, vec4<f32>(1.0));
}

// The combiner the blend mode builds. Stage 0 is the bitmap times the
// vertex colour for rgb, and the bitmap's alpha for alpha. The mode adds
// a stage: 0 and 7 times the vertex alpha into alpha; 1, 5 fade the rgb
// to white by the vertex alpha, 2 to grey; 3, 4, 6 and 7 times it into
// rgb. The others (8 to 11) add an empty stage.
fn combined(in: Out) -> vec4<f32> {
    let t = textureSample(bitmap, bitmap_sampler, in.uv);
    let c = t * in.colour;
    let mode = draw.mode.x;
    var rgb = c.rgb;
    if (draw.mode.y != 0u) {
        // Three stages (material block flag bit 1): the bitmap squared,
        // squared again, then blended to the bitmap by the vertex colour:
        // (1 - v) * t^4 + v * t.
        let t2 = t.rgb * t.rgb;
        rgb = (vec3<f32>(1.0) - in.colour.rgb) * (t2 * t2) + in.colour.rgb * t.rgb;
    }
    var alpha = t.a;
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

struct Stored {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// The depth the guest's programs store: W held to the clip range (out of
// it culled, or clamped), floored for an integer format, over the full
// scale. `colour` is sampled first, in uniform control flow.
@fragment
fn fs_w(in: Out) -> Stored {
    let colour = combined(in);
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
