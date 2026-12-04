// The receivers' raster (gpu-lightmaps.md, "The bake", step 2): a page's
// triangles drawn at their lightmap UVs, one texel a pixel. Pass A writes
// the position and the triangle and chart; pass B the flat normal and the
// tangent. The id target holds the triangle plus one, so a cleared texel
// (zero) is uncovered.

struct VIn {
    @location(0) pos: vec3<f32>,
    @location(1) tri: u32,
    @location(2) normal: vec3<f32>,
    @location(3) chart: u32,
    @location(4) tangent: vec4<f32>,
    @location(5) uv: vec2<f32>,
}

struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos: vec3<f32>,
    @location(1) tangent: vec4<f32>,
    @location(2) @interpolate(flat) normal: vec3<f32>,
    @location(3) @interpolate(flat) ids: vec2<u32>,
}

@vertex
fn vs(v: VIn) -> VOut {
    var o: VOut;
    // Row 0 of the page is the top of the target: v grows downwards.
    o.clip = vec4<f32>(v.uv.x * 2.0 - 1.0, 1.0 - v.uv.y * 2.0, 0.0, 1.0);
    o.pos = v.pos;
    o.tangent = v.tangent;
    o.normal = v.normal;
    o.ids = vec2<u32>(v.tri + 1u, v.chart);
    return o;
}

struct OutA {
    @location(0) pos: vec4<f32>,
    @location(1) ids: vec2<u32>,
}

@fragment
fn fs_a(i: VOut) -> OutA {
    var o: OutA;
    o.pos = vec4<f32>(i.pos, 1.0);
    o.ids = i.ids;
    return o;
}

struct OutB {
    @location(0) normal: vec4<f32>,
    @location(1) tangent: vec4<f32>,
}

@fragment
fn fs_b(i: VOut) -> OutB {
    var o: OutB;
    o.normal = vec4<f32>(i.normal, 0.0);
    o.tangent = i.tangent;
    return o;
}
