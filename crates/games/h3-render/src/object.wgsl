// Halo 3 object parts (docs/games/h3/objects.md, "Render models";
// docs/games/h3/materials.md, "Object materials"): the standard family's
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

// The draw's atmosphere (`h3::objects::atmosphere_of`; standard.wgsl's
// `H3Atmosphere`).
@group(2) @binding(2) var<uniform> h3_atmosphere: H3Atmosphere;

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
    out.position = h1_position(h3_sway(world, uv));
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
    let fog = h3_scatter(h3_atmosphere, world, h3_eye.eye.xyz);
    out.extinction = fog.extinction;
    out.inscatter = fog.inscatter;
    return out;
}
