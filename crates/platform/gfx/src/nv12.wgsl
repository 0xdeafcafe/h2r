// RGBA8 (full range, sRGB-encoded values used as they are) to NV12:
// BT.709 matrix, limited range (Y 16..235, UV 16..240), chroma from the
// mean of each 2x2 block. One invocation: a block 4 pixels wide and 2
// high, writing two words of luma (one per row) and one word of
// interleaved chroma (two U,V pairs). Mirrors `nv12.rs`'s `reference`.
//
// Each output pixel is read through the foveation warp (`foveation.rs`,
// `Warp`): the encoded frame is two eyes of `eye` pixels side by side,
// the source two eyes of `src` pixels, and the pixel's source position is
// each axis's inverse curve, sampled bilinearly within its eye. The
// identity warp at equal sizes reads every pixel where it is. With an
// inset (`inset_w` above 0) both frames carry a column right of the eyes
// holding the two insets, left on top, copied one to one; what no eye
// covers is black.
//
// With `ten` set the output is P010: every sample a u16 holding its
// 10-bit code (Y 64..940, UV 64..960) shifted left six, two to a word, so
// a row is `out_w / 2` words and the thread writes two words of luma a
// row and two of chroma. Mirrors `nv12.rs`'s `reference_at` at `Depth::Ten`.
struct Params {
    out_w: u32,
    out_h: u32,
    eye_w: u32,
    eye_h: u32,
    src_w: u32,
    src_h: u32,
    inset_w: u32,
    inset_h: u32,
    ten: u32,
    // The row pitch in words when set (the zero-copy copy pitch); 0: tight rows.
    row_pitch: u32,
    pad1: u32,
    pad2: u32,
    // scale, centre, edge slope, ramp width
    ax: vec4f,
    ay: vec4f,
};
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> out: array<u32>;
@group(0) @binding(2) var<uniform> p: Params;

const KR: f32 = 0.2126;
const KB: f32 = 0.0722;

fn luma(c: vec3f) -> f32 {
    return KR * c.x + (1.0 - KR - KB) * c.y + KB * c.z;
}

fn code(v: f32, lo: f32, hi: f32) -> u32 {
    return u32(clamp(floor(v + 0.5), lo, hi));
}

// Encoded coordinate (-1..1) to drawn: `Axis::inverse`.
fn inverse(y: f32, a: vec4f) -> f32 {
    let s = a.x;
    let c = a.y;
    let e = a.z;
    let t = a.w;
    let ay = abs(y);
    let y0 = s * c;
    let y1 = y0 + t * (s + e) * 0.5;
    var x: f32;
    if ay <= y0 {
        x = ay / s;
    } else if ay <= y1 {
        let k = (s - e) / t;
        let dy = ay - y0;
        x = c + 2.0 * dy / (s + sqrt(max(s * s - 2.0 * k * dy, 0.0)));
    } else {
        x = c + t + (ay - y1) / e;
    }
    return select(x, -x, y < 0.0);
}

// `Axis::source`: the drawn texel position encoded texel `o` samples.
fn source(o: u32, n_out: u32, n_src: u32, a: vec4f) -> f32 {
    let y = 2.0 * (f32(o) + 0.5) / f32(n_out) - 1.0;
    return (inverse(y, a) + 1.0) * 0.5 * f32(n_src) - 0.5;
}

// `Warp::sample`: output pixel (ox, oy), bilinear within its eye.
fn fetch(ox: u32, oy: u32) -> vec3f {
    let periphery_w = 2u * p.eye_w;
    if ox >= periphery_w {
        let ix = ox - periphery_w;
        if ix < p.inset_w && oy < 2u * p.inset_h {
            return textureLoad(src, vec2u(2u * p.src_w + ix, oy), 0).rgb;
        }
        return vec3f(0.0);
    }
    if oy >= p.eye_h {
        return vec3f(0.0);
    }
    let eye = ox / p.eye_w;
    let lx = ox - eye * p.eye_w;
    let fx = clamp(source(lx, p.eye_w, p.src_w, p.ax), 0.0, f32(p.src_w - 1u));
    let fy = clamp(source(oy, p.eye_h, p.src_h, p.ay), 0.0, f32(p.src_h - 1u));
    let x0f = floor(fx);
    let y0f = floor(fy);
    let wx = fx - x0f;
    let wy = fy - y0f;
    let x0 = u32(x0f);
    let y0 = u32(y0f);
    let x1 = min(x0 + 1u, p.src_w - 1u);
    let y1 = min(y0 + 1u, p.src_h - 1u);
    let base = eye * p.src_w;
    let p00 = textureLoad(src, vec2u(base + x0, y0), 0).rgb;
    let p10 = textureLoad(src, vec2u(base + x1, y0), 0).rgb;
    let p01 = textureLoad(src, vec2u(base + x0, y1), 0).rgb;
    let p11 = textureLoad(src, vec2u(base + x1, y1), 0).rgb;
    let top = p00 * (1.0 - wx) + p10 * wx;
    let bottom = p01 * (1.0 - wx) + p11 * wx;
    return top * (1.0 - wy) + bottom * wy;
}

@compute @workgroup_size(16, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let words = p.out_w / 4u;
    if id.x >= words || id.y >= p.out_h / 2u {
        return;
    }
    let ten = p.ten != 0u;
    // The code scale: the 10-bit ranges are the 8-bit ones times four.
    let k = select(1.0, 4.0, ten);
    let row_words = select(select(words, p.out_w / 2u, ten), p.row_pitch, p.row_pitch != 0u);
    let x0 = id.x * 4u;
    let y0 = id.y * 2u;
    var px: array<vec3f, 8>;
    for (var r = 0u; r < 2u; r++) {
        var ys: array<u32, 4>;
        for (var c = 0u; c < 4u; c++) {
            let rgb = fetch(x0 + c, y0 + r);
            px[r * 4u + c] = rgb;
            ys[c] = code(k * (16.0 + 219.0 * luma(rgb)), 16.0 * k, 235.0 * k);
        }
        let at = (y0 + r) * row_words;
        if ten {
            out[at + id.x * 2u] = (ys[0] << 6u) | (ys[1] << 22u);
            out[at + id.x * 2u + 1u] = (ys[2] << 6u) | (ys[3] << 22u);
        } else {
            out[at + id.x] = ys[0] | (ys[1] << 8u) | (ys[2] << 16u) | (ys[3] << 24u);
        }
    }
    var uv: array<u32, 2>;
    for (var pair = 0u; pair < 2u; pair++) {
        let c = pair * 2u;
        let mean = (px[c] + px[c + 1u] + px[4u + c] + px[4u + c + 1u]) * 0.25;
        let y = luma(mean);
        let u = code(k * (128.0 + 224.0 * (mean.z - y) / (2.0 * (1.0 - KB))), 16.0 * k, 240.0 * k);
        let v = code(k * (128.0 + 224.0 * (mean.x - y) / (2.0 * (1.0 - KR))), 16.0 * k, 240.0 * k);
        uv[pair] = select(u | (v << 8u), (u << 6u) | (v << 22u), ten);
    }
    if ten {
        out[p.out_h * row_words + id.y * row_words + id.x * 2u] = uv[0];
        out[p.out_h * row_words + id.y * row_words + id.x * 2u + 1u] = uv[1];
    } else {
        out[p.out_h * row_words + id.y * row_words + id.x] = uv[0] | (uv[1] << 16u);
    }
}
