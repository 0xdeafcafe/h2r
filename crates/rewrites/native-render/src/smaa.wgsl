// SMAA 1x, a port of SMAA.hlsl (https://github.com/iryoku/smaa, MIT; the
// licence is data/smaa/LICENSE.txt): luma edge detection, blend weight
// calculation and neighbourhood blending at the "high" preset (threshold
// 0.1, 16 search steps, corner rounding 25, local contrast factor 2). The
// diagonal pattern search is not ported. docs/rewrites/native-render/post/graphics-options.md,
// "How it works".
//
// One bind layout serves the three passes:
//   0 metrics (1/w, 1/h, w, h)   1 linear clamp sampler
//   2 tex_a   edges pass: scene colour; weights pass: edges; blend pass: scene colour copy
//   3 tex_b   weights pass: area table; blend pass: blend weights
//   4 tex_c   weights pass: search table

struct Metrics {
    rt: vec4f,
};
@group(0) @binding(0) var<uniform> m: Metrics;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var tex_a: texture_2d<f32>;
@group(0) @binding(3) var tex_b: texture_2d<f32>;
@group(0) @binding(4) var tex_c: texture_2d<f32>;

const THRESHOLD: f32 = 0.1;
const MAX_STEPS: f32 = 16.0;
const CORNER_ROUNDING: f32 = 0.25;
const LOCAL_CONTRAST: f32 = 2.0;

@vertex fn vs(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return vec4f(p[vertex], 0., 1.);
}

fn lod(t: texture_2d<f32>, uv: vec2f) -> vec4f {
    return textureSampleLevel(t, smp, uv, 0.0);
}

fn lod_off(t: texture_2d<f32>, uv: vec2f, o: vec2f) -> vec4f {
    return textureSampleLevel(t, smp, uv + o * m.rt.xy, 0.0);
}

// Pass 1: the edges to the left of and above each pixel, in RG.
@fragment fn fs_edges(@builtin(position) pos: vec4f) -> @location(0) vec2f {
    let uv = pos.xy * m.rt.xy;
    let o0 = uv.xyxy + m.rt.xyxy * vec4f(-1.0, 0.0, 0.0, -1.0);
    let o1 = uv.xyxy + m.rt.xyxy * vec4f(1.0, 0.0, 0.0, 1.0);
    let o2 = uv.xyxy + m.rt.xyxy * vec4f(-2.0, 0.0, 0.0, -2.0);
    let w = vec3f(0.2126, 0.7152, 0.0722);
    let l = dot(lod(tex_a, uv).rgb, w);
    let l_left = dot(lod(tex_a, o0.xy).rgb, w);
    let l_top = dot(lod(tex_a, o0.zw).rgb, w);
    var delta: vec4f;
    delta.x = abs(l - l_left);
    delta.y = abs(l - l_top);
    var edges = step(vec2f(THRESHOLD), delta.xy);
    if edges.x + edges.y == 0.0 {
        return vec2f(0.0);
    }
    let l_right = dot(lod(tex_a, o1.xy).rgb, w);
    let l_bottom = dot(lod(tex_a, o1.zw).rgb, w);
    delta.z = abs(l - l_right);
    delta.w = abs(l - l_bottom);
    var max_delta = max(delta.xy, delta.zw);
    let l_leftleft = dot(lod(tex_a, o2.xy).rgb, w);
    let l_toptop = dot(lod(tex_a, o2.zw).rgb, w);
    let d_second = abs(vec2f(l_left, l_top) - vec2f(l_leftleft, l_toptop));
    max_delta = max(max_delta, d_second);
    let final_delta = max(max_delta.x, max_delta.y);
    edges *= step(vec2f(final_delta), LOCAL_CONTRAST * delta.xy);
    return edges;
}

fn search_length(e: vec2f, offset: f32) -> f32 {
    let table = vec2f(66.0, 33.0);
    let packed_size = vec2f(64.0, 16.0);
    var scale = table * vec2f(0.5, -1.0);
    var bias = table * vec2f(offset, 1.0);
    scale += vec2f(-1.0, 1.0);
    bias += vec2f(0.5, -0.5);
    scale *= 1.0 / packed_size;
    bias *= 1.0 / packed_size;
    return lod(tex_c, scale * e + bias).r;
}

fn search_x_left(start: vec2f, end: f32) -> f32 {
    var tc = start;
    var e = vec2f(0.0, 1.0);
    while tc.x > end && e.y > 0.8281 && e.x == 0.0 {
        e = lod(tex_a, tc).rg;
        tc = tc - vec2f(2.0, 0.0) * m.rt.xy;
    }
    let offset = -(255.0 / 127.0) * search_length(e, 0.0) + 3.25;
    return m.rt.x * offset + tc.x;
}

fn search_x_right(start: vec2f, end: f32) -> f32 {
    var tc = start;
    var e = vec2f(0.0, 1.0);
    while tc.x < end && e.y > 0.8281 && e.x == 0.0 {
        e = lod(tex_a, tc).rg;
        tc = tc + vec2f(2.0, 0.0) * m.rt.xy;
    }
    let offset = -(255.0 / 127.0) * search_length(e, 0.5) + 3.25;
    return -m.rt.x * offset + tc.x;
}

fn search_y_up(start: vec2f, end: f32) -> f32 {
    var tc = start;
    var e = vec2f(1.0, 0.0);
    while tc.y > end && e.x > 0.8281 && e.y == 0.0 {
        e = lod(tex_a, tc).rg;
        tc = tc - vec2f(0.0, 2.0) * m.rt.xy;
    }
    let offset = -(255.0 / 127.0) * search_length(e.gr, 0.0) + 3.25;
    return m.rt.y * offset + tc.y;
}

fn search_y_down(start: vec2f, end: f32) -> f32 {
    var tc = start;
    var e = vec2f(1.0, 0.0);
    while tc.y < end && e.x > 0.8281 && e.y == 0.0 {
        e = lod(tex_a, tc).rg;
        tc = tc + vec2f(0.0, 2.0) * m.rt.xy;
    }
    let offset = -(255.0 / 127.0) * search_length(e.gr, 0.5) + 3.25;
    return -m.rt.y * offset + tc.y;
}

fn area(dist: vec2f, e1: f32, e2: f32, offset: f32) -> vec2f {
    let pixel = 1.0 / vec2f(160.0, 560.0);
    var tc = 16.0 * round(4.0 * vec2f(e1, e2)) + dist;
    tc = pixel * tc + 0.5 * pixel;
    tc.y = tc.y + (1.0 / 7.0) * offset;
    return lod(tex_b, tc).rg;
}

fn horizontal_corners(weights: vec2f, tc: vec4f, d: vec2f) -> vec2f {
    let left_right = step(d.xy, d.yx);
    var rounding = (1.0 - CORNER_ROUNDING) * left_right;
    rounding = rounding / (left_right.x + left_right.y);
    var factor = vec2f(1.0);
    factor.x -= rounding.x * lod_off(tex_a, tc.xy, vec2f(0.0, 1.0)).r;
    factor.x -= rounding.y * lod_off(tex_a, tc.zw, vec2f(1.0, 1.0)).r;
    factor.y -= rounding.x * lod_off(tex_a, tc.xy, vec2f(0.0, -2.0)).r;
    factor.y -= rounding.y * lod_off(tex_a, tc.zw, vec2f(1.0, -2.0)).r;
    return weights * saturate(factor);
}

fn vertical_corners(weights: vec2f, tc: vec4f, d: vec2f) -> vec2f {
    let left_right = step(d.xy, d.yx);
    var rounding = (1.0 - CORNER_ROUNDING) * left_right;
    rounding = rounding / (left_right.x + left_right.y);
    var factor = vec2f(1.0);
    factor.x -= rounding.x * lod_off(tex_a, tc.xy, vec2f(1.0, 0.0)).g;
    factor.x -= rounding.y * lod_off(tex_a, tc.zw, vec2f(1.0, 1.0)).g;
    factor.y -= rounding.x * lod_off(tex_a, tc.xy, vec2f(-2.0, 0.0)).g;
    factor.y -= rounding.y * lod_off(tex_a, tc.zw, vec2f(-2.0, 1.0)).g;
    return weights * saturate(factor);
}

// Pass 2: how much of each neighbour to blend in, from the edges' shapes.
@fragment fn fs_weights(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = pos.xy * m.rt.xy;
    let pix = pos.xy;
    let o0 = uv.xyxy + m.rt.xyxy * vec4f(-0.25, -0.125, 1.25, -0.125);
    let o1 = uv.xyxy + m.rt.xyxy * vec4f(-0.125, -0.25, -0.125, 1.25);
    let o2 = vec4f(o0.x, o0.z, o1.y, o1.w) + vec4f(-2.0, 2.0, -2.0, 2.0) * m.rt.xxyy * MAX_STEPS;
    var weights = vec4f(0.0);
    let e = lod(tex_a, uv).rg;
    if e.g > 0.0 {
        var coords: vec3f;
        coords.x = search_x_left(o0.xy, o2.x);
        coords.y = o1.y;
        let d_left = coords.x;
        let e1 = lod(tex_a, coords.xy).r;
        coords.z = search_x_right(o0.zw, o2.y);
        let d_right = coords.z;
        let d = abs(round(m.rt.zz * vec2f(d_left, d_right) - pix.xx));
        let e2 = lod_off(tex_a, coords.zy, vec2f(1.0, 0.0)).r;
        var w = area(sqrt(d), e1, e2, 0.0);
        coords.y = uv.y;
        w = horizontal_corners(w, vec4f(coords.x, coords.y, coords.z, coords.y), d);
        weights.r = w.x;
        weights.g = w.y;
    }
    if e.r > 0.0 {
        var coords: vec3f;
        coords.y = search_y_up(o1.xy, o2.z);
        coords.x = o0.x;
        let d_up = coords.y;
        let e1 = lod(tex_a, coords.xy).g;
        coords.z = search_y_down(o1.zw, o2.w);
        let d_down = coords.z;
        let d = abs(round(m.rt.ww * vec2f(d_up, d_down) - pix.yy));
        let e2 = lod_off(tex_a, coords.xz, vec2f(0.0, 1.0)).g;
        var w = area(sqrt(d), e1, e2, 0.0);
        coords.x = uv.x;
        w = vertical_corners(w, vec4f(coords.x, coords.y, coords.x, coords.z), d);
        weights.b = w.x;
        weights.a = w.y;
    }
    return weights;
}

// Pass 3: the scene's colour blended along the edges by those weights.
@fragment fn fs_blend(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = pos.xy * m.rt.xy;
    let off = uv.xyxy + m.rt.xyxy * vec4f(1.0, 0.0, 0.0, 1.0);
    let centre = lod(tex_b, uv);
    let a = vec4f(lod(tex_b, off.xy).a, lod(tex_b, off.zw).g, centre.z, centre.x);
    if dot(a, vec4f(1.0)) < 1e-5 {
        return lod(tex_a, uv);
    }
    let h = max(a.x, a.z) > max(a.y, a.w);
    var blend_offset = vec4f(0.0, a.y, 0.0, a.w);
    var blend_weight = a.yw;
    if h {
        blend_offset = vec4f(a.x, 0.0, a.z, 0.0);
        blend_weight = a.xz;
    }
    blend_weight = blend_weight / (blend_weight.x + blend_weight.y);
    let coord = blend_offset * vec4f(m.rt.xy, -m.rt.xy) + uv.xyxy;
    return blend_weight.x * lod(tex_a, coord.xy) + blend_weight.y * lod(tex_a, coord.zw);
}
