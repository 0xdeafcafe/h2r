// Halo 3's `shader` (rmsh) standard family: Halo 3's albedo pass and the
// diffuse arm of its static_per_pixel lighting pass fused into one forward
// pass (docs/tools/h3/materials.md, "The standard family"). Preceded by
// h1/common.wgsl, h1/view.wgsl (the view block and epilogue) and the
// lightmap evaluator (`shaders::psh::LIGHTMAP_WGSL`). The CPU reference is
// `h3::reference::shade`.

struct Batch {
    albedo_color: vec4<f32>,
    // Scale x, y, offset x, y of the base, detail and bump maps.
    base_xform: vec4<f32>,
    detail_xform: vec4<f32>,
    bump_xform: vec4<f32>,
    // x: diffuse_coefficient; y: exposure; z: 1 when the bump map is
    // drawn; w: 1 when the batch reads its lightmap page (else the
    // fallback texel at the page's centre).
    params: vec4<f32>,
    // x, y: the base and detail maps' curves (0 linear, 1 gamma 2,
    // 2 sRGB); z, w unused.
    curves: vec4<f32>,
};

@group(1) @binding(0) var<uniform> batch: Batch;
@group(1) @binding(1) var base_map: texture_2d<f32>;
@group(1) @binding(2) var detail_map: texture_2d<f32>;
@group(1) @binding(3) var bump_map: texture_2d<f32>;
@group(1) @binding(4) var sh0: texture_2d<f32>;
@group(1) @binding(5) var sh1: texture_2d<f32>;
@group(1) @binding(6) var sh2: texture_2d<f32>;
@group(1) @binding(7) var sh3: texture_2d<f32>;
@group(1) @binding(8) var wrap: sampler;
@group(1) @binding(9) var clamped: sampler;

// The detail map's neutral grey after the degamma: 0.5 stored is 1
// (`h3::reference::DETAIL_MULTIPLIER`).
const H3_DETAIL_MULTIPLIER: f32 = 4.59479;

struct V {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) lightmap_uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) binormal: vec3<f32>,
    @location(4) tangent: vec3<f32>,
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
    @location(3) normal: vec3<f32>,
    @location(4) binormal: vec3<f32>,
    @location(5) tangent: vec3<f32>,
) -> V {
    var out: V;
    out.position = h1_position(position);
    out.uv = uv;
    out.lightmap_uv = lightmap_uv;
    out.normal = normal;
    out.binormal = binormal;
    out.tangent = tangent;
    return out;
}

fn h3_xform(uv: vec2<f32>, t: vec4<f32>) -> vec2<f32> {
    return uv * t.xy + t.zw;
}

// The texture fetch's curve: a stored colour to linear
// (`h3::reference::degamma`).
fn h3_degamma(c: vec3<f32>, curve: f32) -> vec3<f32> {
    if (curve > 1.5) {
        let lo = c / 12.92;
        let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
        return select(hi, lo, c <= vec3<f32>(0.04045));
    }
    if (curve > 0.5) {
        return c * c;
    }
    return c;
}

@fragment
fn fs_main(v: V) -> Out {
    let depth = h1_w_depth(v.position);
    let base = textureSample(base_map, wrap, h3_xform(v.uv, batch.base_xform));
    let detail = textureSample(detail_map, wrap, h3_xform(v.uv, batch.detail_xform));
    let albedo = h3_degamma(base.rgb, batch.curves.x) * h3_degamma(detail.rgb, batch.curves.y) * H3_DETAIL_MULTIPLIER * batch.albedo_color.rgb;
    var n = normalize(v.normal);
    let bump = textureSample(bump_map, wrap, h3_xform(v.uv, batch.bump_xform));
    if (batch.params.z > 0.5) {
        let t = bump.xy * 2.0 - vec2<f32>(1.0);
        let z = sqrt(clamp(1.0 - dot(t, t), 0.0, 1.0));
        n = normalize(t.x * v.tangent + t.y * v.binormal + z * v.normal);
    }
    let at = select(vec2<f32>(0.5), v.lightmap_uv, batch.params.w > 0.5);
    let e = xps_lightmap_halo3(
        textureSample(sh0, clamped, at),
        textureSample(sh1, clamped, at),
        textureSample(sh2, clamped, at),
        textureSample(sh3, clamped, at),
        n,
    );
    let diffuse = albedo * (e / 3.14159265) * batch.params.x;
    let colour = sqrt(max(diffuse * batch.params.y, vec3<f32>(0.0)));
    return Out(vec4<f32>(colour, 1.0), depth);
}
