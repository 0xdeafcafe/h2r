// RGBA8 (full range, sRGB-encoded values used as they are) to NV12:
// BT.709 matrix, limited range (Y 16..235, UV 16..240), chroma from the
// mean of each 2x2 block. One invocation: a block 4 pixels wide and 2
// high, writing two words of luma (one per row) and one word of
// interleaved chroma (two U,V pairs). Mirrors `nv12.rs`'s `reference`.
struct Size { w: u32, h: u32 };
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> out: array<u32>;
@group(0) @binding(2) var<uniform> size: Size;

const KR: f32 = 0.2126;
const KB: f32 = 0.0722;

fn luma(p: vec3f) -> f32 {
    return KR * p.x + (1.0 - KR - KB) * p.y + KB * p.z;
}

fn code(v: f32, lo: f32, hi: f32) -> u32 {
    return u32(clamp(floor(v + 0.5), lo, hi));
}

@compute @workgroup_size(16, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let words = size.w / 4u;
    if id.x >= words || id.y >= size.h / 2u {
        return;
    }
    let x0 = id.x * 4u;
    let y0 = id.y * 2u;
    var px: array<vec3f, 8>;
    for (var r = 0u; r < 2u; r++) {
        var packed = 0u;
        for (var c = 0u; c < 4u; c++) {
            let p = textureLoad(src, vec2u(x0 + c, y0 + r), 0).rgb;
            px[r * 4u + c] = p;
            packed |= code(16.0 + 219.0 * luma(p), 16.0, 235.0) << (8u * c);
        }
        out[(y0 + r) * words + id.x] = packed;
    }
    var uv = 0u;
    for (var pair = 0u; pair < 2u; pair++) {
        let c = pair * 2u;
        let mean = (px[c] + px[c + 1u] + px[4u + c] + px[4u + c + 1u]) * 0.25;
        let y = luma(mean);
        let u = code(128.0 + 224.0 * (mean.z - y) / (2.0 * (1.0 - KB)), 16.0, 240.0);
        let v = code(128.0 + 224.0 * (mean.x - y) / (2.0 * (1.0 - KR)), 16.0, 240.0);
        uv |= (u | (v << 8u)) << (16u * pair);
    }
    out[size.h * words + id.y * words + id.x] = uv;
}
