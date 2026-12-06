// Halo 3 object parts (docs/tools/h3/objects.md, "Render models";
// docs/tools/h3/materials.md, "Object materials"): the standard family's
// fragment stage (standard.wgsl) over an object part's vertices, skinned
// by the record's palette, lit by the object's light probe. Follows
// standard.wgsl, which it shares its batch group, varyings and fs_main
// with: the batch's `params.y` is 3, so fs_main lights the probe's SH
// (`h3_probe_irradiance`), which the vertex stage hands it as a part lit
// per vertex hands its texel.

// The draw's palette: three rows `(m0, m1, m2, shift)` per node, as
// Halo 1's object parts take them (`h1::objects`).
@group(2) @binding(0) var<storage, read> h3_palette: array<vec4<f32>>;

// The object's light probe: the four SH layers of a bundle texel
// (`h3::probe::Probe`), L00, L1-1, L10, L11 in rgb, the dominant light's
// intensity in w of the first three.
struct H3Probe {
    sh0: vec4<f32>,
    sh1: vec4<f32>,
    sh2: vec4<f32>,
    sh3: vec4<f32>,
};
@group(2) @binding(1) var<uniform> h3_probe: H3Probe;

// The draw's atmosphere (`h3::objects::Atmosphere`): Halo 3's vertex
// constants v_atmosphere_constant_0..5 (c233..c238) and
// v_atmosphere_constant_extra (c15). `c234.w < 0` draws none.
struct H3Atmosphere {
    c233: vec4<f32>,
    c234: vec4<f32>,
    c235: vec4<f32>,
    c236: vec4<f32>,
    c237: vec4<f32>,
    c238: vec4<f32>,
    c15: vec4<f32>,
};
@group(2) @binding(2) var<uniform> h3_atmosphere: H3Atmosphere;

struct H3Fog {
    extinction: vec3<f32>,
    inscatter: vec3<f32>,
};

const H3_LOG2_E: f32 = 1.442695;

// Halo 3's atmosphere at `world` seen from `eye` (the shared vertex
// shader's, glvs rigid vertex_color_lighting, slots 45 to 85;
// `h3::reference::atmosphere`): the optical depth of two exponential
// layers along the path, scale heights c237.w and c238.w above c236.w,
// over the distance biased by c233.w and capped at c234.w; extinction
// exp2(-tau); inscatter the sun's colour times two phase terms times
// (1 - extinction).
fn h3_fog(world: vec3<f32>, eye: vec3<f32>) -> H3Fog {
    var f: H3Fog;
    f.extinction = vec3<f32>(1.0);
    f.inscatter = vec3<f32>(0.0);
    let a = h3_atmosphere;
    if (a.c234.w < 0.0) {
        return f;
    }
    let to_eye = eye - world;
    let dist = length(to_eye);
    let dir = to_eye / max(dist, 1e-6);
    let h_obj = max(world.z - a.c236.w, 0.0);
    let h_cam = max(eye.z - a.c236.w, 0.0);
    let d = min(max(a.c233.w + dist, 0.0), a.c234.w);
    let cosv = dot(dir, a.c233.xyz);
    // x: the c237.w layer (with c236.rgb), y: the c238.w layer (c235.rgb).
    let scale = vec2<f32>(a.c237.w, a.c238.w);
    let e_cam = exp2(-h_cam * H3_LOG2_E / scale);
    let dh = h_cam - h_obj;
    var depth = d * e_cam;
    if (dh * dh > 0.001) {
        let e_obj = exp2(-h_obj * H3_LOG2_E / scale);
        depth = scale * (e_obj - e_cam) * d / dh;
    }
    let tau = depth.x * a.c236.rgb + depth.y * a.c235.rgb;
    f.extinction = exp2(-tau);
    let rayleigh = 1.0 + cosv * cosv;
    let mie = exp2(-1.5 * log2(max(abs(cosv * a.c15.x + a.c235.w), 1e-30)));
    f.inscatter = a.c234.rgb * (rayleigh * a.c237.rgb + mie * a.c238.rgb) * (vec3<f32>(1.0) - f.extinction);
    return f;
}

fn h3_row(node: u32, k: u32) -> vec4<f32> {
    let at = 3u * node + k;
    return select(vec4<f32>(0.0), h3_palette[at], at < arrayLength(&h3_palette));
}

// The object layout (`h3::objects::ObjectVertex`): up to four nodes a
// vertex, their weights summing to 1; a rigid part's vertices name node 0
// at weight 1. The tangent frame turns with the blended rows.
@vertex
fn vs_object(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) binormal: vec3<f32>,
    @location(3) tangent: vec3<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) nodes: vec4<u32>,
    @location(6) weights: vec4<f32>,
    @location(7) colour: vec4<f32>,
) -> V {
    var world = vec3<f32>(0.0);
    var n = vec3<f32>(0.0);
    var b = vec3<f32>(0.0);
    var t = vec3<f32>(0.0);
    for (var k = 0u; k < 3u; k = k + 1u) {
        let m = weights.x * h3_row(nodes.x, k) + weights.y * h3_row(nodes.y, k)
            + weights.z * h3_row(nodes.z, k) + weights.w * h3_row(nodes.w, k);
        world[k] = dot(m.xyz, position) + m.w;
        n[k] = dot(m.xyz, normal);
        b[k] = dot(m.xyz, binormal);
        t[k] = dot(m.xyz, tangent);
    }
    var out: V;
    out.position = h1_position(world);
    out.uv = uv;
    out.lightmap_uv = vec2<f32>(0.0);
    out.normal = n;
    out.binormal = b;
    out.tangent = t;
    out.sh0 = h3_probe.sh0;
    out.sh1 = h3_probe.sh1;
    out.sh2 = h3_probe.sh2;
    out.sh3 = h3_probe.sh3;
    out.world = world;
    out.colour = colour;
    let fog = h3_fog(world, h3_eye.eye.xyz);
    out.extinction = fog.extinction;
    out.inscatter = fog.inscatter;
    return out;
}
