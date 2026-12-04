// `spla`, transparent plasma: the vertex program `0x0f` and the four
// combiners of the Xbox draw routine `0x6d4a0`, hand-written
// (docs/rewrites/native-render/h1-shaders.md, "`spla`, plasma"; the Rust
// twin is `h1/reference/plasma.rs`). Preceded by common.wgsl and view.wgsl.

struct Draw {
    // `c[13]`, `c[14]`: the vertex colour is `colour_diff + facing * colour_base`.
    colour_diff: vec4<f32>,
    colour_base: vec4<f32>,
    // `c[15..20]`: two volume coordinate rows of three, over the model-space position.
    texgen: array<vec4<f32>, 6>,
    // xyz: the eye in world space; w: the shell offset along the normal.
    eye: vec4<f32>,
};

@group(1) @binding(0) var noise_a: texture_3d<f32>;
@group(1) @binding(1) var noise_b: texture_3d<f32>;
@group(1) @binding(2) var noise_sampler: sampler;

@group(2) @binding(0) var<uniform> draw: Draw;
// The part's palette: three rows `(m0, m1, m2, shift)` per node.
@group(2) @binding(1) var<storage, read> palette: array<vec4<f32>>;

struct V {
    @builtin(position) position: vec4<f32>,
    @location(0) t0: vec3<f32>,
    @location(1) t1: vec3<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) world: vec3<f32>,
};

struct Out {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn plasma_unit(v: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    return select(vec3<f32>(0.0), v / l, l > 0.0);
}

fn plasma_row(node: u32, k: u32) -> vec4<f32> {
    let at = 3u * node + k;
    return select(vec4<f32>(0.0), palette[at], at < arrayLength(&palette));
}

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(3) nodes: vec2<u32>,
    @location(4) weight: f32,
) -> V {
    // The two-node blend: the first's weight, the second's its complement.
    var world = vec3<f32>(0.0);
    var n = vec3<f32>(0.0);
    for (var k = 0u; k < 3u; k = k + 1u) {
        let m = weight * plasma_row(nodes.x, k) + (1.0 - weight) * plasma_row(nodes.y, k);
        world[k] = dot(m.xyz, position) + m.w;
        n[k] = dot(m.xyz, normal);
    }
    let unit = plasma_unit(n);
    let facing = dot(plasma_unit(draw.eye.xyz - world), unit);
    let shell = world + unit * draw.eye.w;
    var out: V;
    out.position = h1_position(shell);
    out.t0 = vec3<f32>(
        dot(draw.texgen[0].xyz, position) + draw.texgen[0].w,
        dot(draw.texgen[1].xyz, position) + draw.texgen[1].w,
        dot(draw.texgen[2].xyz, position) + draw.texgen[2].w,
    );
    out.t1 = vec3<f32>(
        dot(draw.texgen[3].xyz, position) + draw.texgen[3].w,
        dot(draw.texgen[4].xyz, position) + draw.texgen[4].w,
        dot(draw.texgen[5].xyz, position) + draw.texgen[5].w,
    );
    out.colour = clamp(draw.colour_diff + facing * draw.colour_base, vec4<f32>(0.0), vec4<f32>(1.0));
    out.world = shell;
    return out;
}

// The noise curve over the two samples: the one of two differences the
// first selects, squared and quadrupled.
fn plasma_noise(a: vec4<f32>, b: vec4<f32>) -> f32 {
    let p1 = clamp(a.b + 0.5 - b.b, 0.0, 1.0);
    let p2 = clamp(b.a + 0.5 - a.a, 0.0, 1.0);
    let p = select(p2, p1, p1 < 0.5);
    return clamp(4.0 * p * p, 0.0, 1.0);
}

fn plasma_glow(p: f32) -> f32 {
    let g = 2.0 * p - 1.0;
    return select(clamp(g * g, 0.0, 1.0), 0.0, p < 0.5);
}

fn plasma_fragment(a: vec4<f32>, b: vec4<f32>, colour: vec4<f32>, fade: f32) -> vec4<f32> {
    let p = plasma_noise(a, b);
    let g = plasma_glow(p);
    let rgb = clamp(p * colour.rgb + vec3<f32>(0.5 * g), vec3<f32>(0.0), vec3<f32>(1.0)) * p * p;
    return vec4<f32>(rgb, clamp(fade * colour.a, 0.0, 1.0));
}

@fragment
fn fs_main(v: V) -> Out {
    let depth = h1_w_depth(v.position);
    let a = textureSample(noise_a, noise_sampler, v.t0);
    let b = textureSample(noise_b, noise_sampler, v.t1);
    let fog = max(h1_ramp(frame.fog_near, v.world), h1_ramp(frame.fog_far, v.world));
    return Out(plasma_fragment(a, b, v.colour, clamp(1.0 - fog, 0.0, 1.0)), depth);
}
