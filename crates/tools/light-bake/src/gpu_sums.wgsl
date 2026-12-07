// The GPU paths' sums and denoiser (gpu-lightmaps.md, "The bake", steps 6
// and 6b), for a fixed sample count: the samples never leave the device.
//
// `accumulate` adds a chunk's samples to their texels' sums in pass order,
// as `accumulate::add_to` does, keeping the luminance's running mean and
// squared deviations (Welford) for the variance. `prepare` turns the sums
// into records (`denoise::records`), `atrous` at spread 0 is
// `denoise::prefilter` and at spread 1, 2, 4, 8 one pass of
// `denoise::pass`, and `output` writes each texel's layers
// (`Accumulator::finish`, `denoise::store`) for one read back.
//
// A row is a covered texel of the group, page after page, as
// `gpu_paths::PathTracer::accumulate` lists them. `prepare`, `atrous` and
// `output` take rows `first..first + count`: all of them at once, or a
// piece at a time under a paced share (`pace.rs`).

struct SumParams {
    first: u32,
    count: u32,
    groups_x: u32,
    spread: i32,
};

struct Sample {
    dir: vec3<f32>,
    buried: u32,
    radiance: vec3<f32>,
    pad: u32,
};

@group(0) @binding(0) var<uniform> sp: SumParams;
@group(0) @binding(1) var<storage, read> samples: array<Sample>;
// 19 floats a row (SUMS_ROW, as `accumulate::Sums`): n, back, radiance (3),
// each channel's fit gradient (3 x 3, `PROJ` rows 1 to 3 of `sh9` over
// `max(w.z, FLOOR)`), the luminance's c0, c20, c2yz, c2xz, and m2. The
// projector `PROJ` is prepended from `accumulate::projector`.
@group(0) @binding(2) var<storage, read_write> sums: array<f32>;
// 8 words a row: position (3), chart, smooth normal (3), page.
@group(0) @binding(3) var<storage, read> guide: array<u32>;
// x | y << 16, a row.
@group(0) @binding(4) var<storage, read> coord: array<u32>;
// Per page texel, page after page: its row, or NONE.
@group(0) @binding(5) var<storage, read> texel_rows: array<u32>;
// Per page: its first texel in `texel_rows`, width, height, spacing's bits.
@group(0) @binding(6) var<storage, read> pages: array<vec4<u32>>;
// 16 floats a row: ambient (3), gradients (9), variance, have, 2 spare.
@group(0) @binding(7) var<storage, read> src: array<f32>;
@group(0) @binding(8) var<storage, read_write> dst: array<f32>;

const SUMS_ROW: u32 = 19u;
const GRAD_AT: u32 = 5u;
const LUM_AT: u32 = 14u;
const M2_AT: u32 = 18u;
const NONE: u32 = 0xffffffffu;
const PI: f32 = 3.14159265358979;
// accumulate::COSINE_FLOOR, accumulate::SH_SCALE, finish::BURIED.
const COSINE_FLOOR: f32 = 0.1;
const SH_SCALE: f32 = 4.0;
const BURIED_SHARE: f32 = 0.5;
// denoise::NORMAL_POWER, PLANE_SIGMA, STRETCH, LUMINANCE_SIGMA.
const NORMAL_POWER: i32 = 16;
const PLANE_SIGMA: f32 = 1.0;
const STRETCH: f32 = 2.0;
const LUMINANCE_SIGMA: f32 = 4.0;

fn row_of(wg: vec3<u32>, li: u32) -> u32 {
    return (wg.y * sp.groups_x + wg.x) * 64u + li;
}

fn luminance(c: vec3<f32>) -> f32 {
    return 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
}

fn sh9(d: vec3<f32>) -> array<f32, 9> {
    return array<f32, 9>(
        0.2820948,
        0.4886025 * d.y,
        0.4886025 * d.z,
        0.4886025 * d.x,
        1.0925484 * d.x * d.y,
        1.0925484 * d.y * d.z,
        0.31539157 * (3.0 * d.z * d.z - 1.0),
        1.0925484 * d.x * d.z,
        0.5462742 * (d.x * d.x - d.y * d.y));
}

@compute @workgroup_size(64)
fn accumulate(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let j = row_of(wg, li);
    if (j >= sp.count) {
        return;
    }
    let s = samples[j];
    let o = (sp.first + j) * SUMS_ROW;
    sums[o] = sums[o] + 1.0;
    if (s.buried != 0u) {
        sums[o + 1u] = sums[o + 1u] + 1.0;
        return;
    }
    let r = s.radiance;
    sums[o + 2u] = sums[o + 2u] + r.x;
    sums[o + 3u] = sums[o + 3u] + r.y;
    sums[o + 4u] = sums[o + 4u] + r.z;
    var y = sh9(s.dir);
    let inv = 1.0 / max(s.dir.z, COSINE_FLOOR);
    var q = vec3<f32>(0.0);
    for (var a = 0u; a < 3u; a = a + 1u) {
        var sum = 0.0;
        for (var k = 0u; k < 9u; k = k + 1u) {
            sum = sum + PROJ[(a + 1u) * 9u + k] * y[k];
        }
        q[a] = sum * inv;
    }
    for (var c = 0u; c < 3u; c = c + 1u) {
        for (var a = 0u; a < 3u; a = a + 1u) {
            let at = o + GRAD_AT + 3u * c + a;
            sums[at] = sums[at] + r[c] * q[a];
        }
    }
    let l = luminance(r) * inv;
    sums[o + LUM_AT] = sums[o + LUM_AT] + l * y[0];
    sums[o + LUM_AT + 1u] = sums[o + LUM_AT + 1u] + l * y[6];
    sums[o + LUM_AT + 2u] = sums[o + LUM_AT + 2u] + l * y[5];
    sums[o + LUM_AT + 3u] = sums[o + LUM_AT + 3u] + l * y[7];
    // Welford on the irradiance's luminance, its mean from the radiance sums.
    let valid = sums[o] - sums[o + 1u];
    let rad = vec3<f32>(sums[o + 2u], sums[o + 3u], sums[o + 4u]);
    let e = PI * luminance(r);
    var before = 0.0;
    if (valid > 1.0) {
        before = PI * luminance(rad - r) / (valid - 1.0);
    }
    let after = PI * luminance(rad) / valid;
    sums[o + M2_AT] = sums[o + M2_AT] + (e - before) * (e - after);
}

// accumulate::fit: [e0, g] of the 9 coefficients with bands 1 and 2 scaled.
fn fit_ch(cs: array<f32, 9>, w1: f32, w2: f32) -> vec4<f32> {
    var out = vec4<f32>(0.0);
    var q = cs;
    for (var a = 0u; a < 4u; a = a + 1u) {
        var sum = 0.0;
        for (var k = 0u; k < 9u; k = k + 1u) {
            var w = 1.0;
            if (k >= 4u) {
                w = w2;
            } else if (k >= 1u) {
                w = w1;
            }
            sum = sum + PROJ[a * 9u + k] * w * q[k];
        }
        out[a] = sum;
    }
    return out;
}

// accumulate::hemisphere_min.
fn hemisphere_min(f: vec4<f32>) -> f32 {
    if (f.w < 0.0) {
        return f.x - length(f.yzw);
    }
    return f.x - length(f.yz);
}

// accumulate::sloan, with q = l (l + 1).
fn sloan(lambda: f32, q: f32) -> f32 {
    return 1.0 / (1.0 + lambda * q * q);
}

fn window_ok(cs: array<f32, 9>, lambda: f32) -> bool {
    let f = fit_ch(cs, sloan(lambda, 2.0), sloan(lambda, 6.0));
    return hemisphere_min(f) >= -1e-5 * max(abs(f.x), 1e-12);
}

// accumulate::window.
fn window_of(cs: array<f32, 9>) -> f32 {
    if (window_ok(cs, 0.0)) {
        return 0.0;
    }
    var lo = 0.0;
    var hi = 1.0;
    for (var i = 0; i < 12; i = i + 1) {
        if (window_ok(cs, hi) || hi >= 1e7) {
            break;
        }
        lo = hi;
        hi = hi * 4.0;
    }
    for (var i = 0; i < 24; i = i + 1) {
        let mid = 0.5 * (lo + hi);
        if (window_ok(cs, mid)) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    return hi;
}

@compute @workgroup_size(64)
fn prepare(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let j = row_of(wg, li);
    if (j >= sp.count) {
        return;
    }
    let i = sp.first + j;
    let o = i * 16u;
    let so = i * SUMS_ROW;
    let n = sums[so];
    let back = sums[so + 1u];
    let valid = n - back;
    var a = vec3<f32>(0.0);
    if (valid > 0.0) {
        a = vec3<f32>(sums[so + 2u], sums[so + 3u], sums[so + 4u]) * (PI / valid);
    }
    for (var k = 0u; k < 16u; k = k + 1u) {
        dst[o + k] = 0.0;
    }
    dst[o] = a.x;
    dst[o + 1u] = a.y;
    dst[o + 2u] = a.z;
    let lw = vec3<f32>(0.2126, 0.7152, 0.0722);
    let alum = dot(lw, a);
    if (valid > 0.0 && alum > 1e-6) {
        let k = PI / valid;
        var g: array<vec3<f32>, 3>;
        for (var c = 0u; c < 3u; c = c + 1u) {
            g[c] = vec3<f32>(sums[so + GRAD_AT + 3u * c], sums[so + GRAD_AT + 3u * c + 1u], sums[so + GRAD_AT + 3u * c + 2u]) * k;
        }
        // accumulate::window_and_anchor: the luminance's coefficients from
        // its gradient and four sums, one window and one anchor.
        let gl = vec3<f32>(
            dot(lw, vec3<f32>(g[0].x, g[1].x, g[2].x)),
            dot(lw, vec3<f32>(g[0].y, g[1].y, g[2].y)),
            dot(lw, vec3<f32>(g[0].z, g[1].z, g[2].z)));
        let c0 = sums[so + LUM_AT] * k;
        let c20 = sums[so + LUM_AT + 1u] * k;
        let c2yz = sums[so + LUM_AT + 2u] * k;
        let c2xz = sums[so + LUM_AT + 3u] * k;
        var cl = array<f32, 9>(c0, 0.0, 0.0, 0.0, 0.0, c2yz, c20, c2xz, 0.0);
        cl[1] = (gl.y - PROJ[2u * 9u + 5u] * c2yz) / PROJ[2u * 9u + 1u];
        cl[2] = (gl.z - PROJ[3u * 9u + 6u] * c20) / PROJ[3u * 9u + 2u];
        cl[3] = (gl.x - PROJ[1u * 9u + 7u] * c2xz) / PROJ[1u * 9u + 3u];
        let lambda = window_of(cl);
        let f = fit_ch(cl, sloan(lambda, 2.0), sloan(lambda, 6.0));
        let flat = f.x + f.w;
        if (flat > 1e-6) {
            let plain = length(gl);
            var t = 1.0;
            if (plain > 1e-12) {
                t = min(length(f.yzw) / plain, 1.0);
            }
            let rho = alum / flat;
            for (var c = 0u; c < 3u; c = c + 1u) {
                if (a[c] > 1e-6) {
                    let v = clamp(g[c] * (t * rho / (a[c] * SH_SCALE)), vec3<f32>(-1.0), vec3<f32>(1.0));
                    dst[o + 3u + 3u * c] = a[c] * v.x;
                    dst[o + 4u + 3u * c] = a[c] * v.y;
                    dst[o + 5u + 3u * c] = a[c] * v.z;
                }
            }
        }
    }
    var variance = -1.0;
    if (valid >= 2.0) {
        variance = max(sums[so + M2_AT] / (valid - 1.0), 0.0) / valid;
    }
    dst[o + 12u] = variance;
    let buried = n > 0.0 && back / n > BURIED_SHARE;
    dst[o + 13u] = select(0.0, 1.0, n > 0.0 && !buried);
}

fn position(r: u32) -> vec3<f32> {
    return bitcast<vec3<f32>>(vec3<u32>(guide[r * 8u], guide[r * 8u + 1u], guide[r * 8u + 2u]));
}

fn normal(r: u32) -> vec3<f32> {
    return bitcast<vec3<f32>>(vec3<u32>(guide[r * 8u + 4u], guide[r * 8u + 5u], guide[r * 8u + 6u]));
}

fn chart(r: u32) -> u32 {
    return guide[r * 8u + 3u];
}

// denoise::KERNEL.
fn kernel(k: i32) -> f32 {
    var w = 3.0 / 8.0;
    if (k == 0 || k == 4) {
        w = 1.0 / 16.0;
    } else if (k == 1 || k == 3) {
        w = 1.0 / 4.0;
    }
    return w;
}

@compute @workgroup_size(64)
fn atrous(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let j = row_of(wg, li);
    if (j >= sp.count) {
        return;
    }
    let i = sp.first + j;
    let o = i * 16u;
    for (var k = 0u; k < 16u; k = k + 1u) {
        dst[o + k] = src[o + k];
    }
    if (src[o + 13u] == 0.0) {
        return;
    }
    let page = pages[guide[i * 8u + 7u]];
    let w = i32(page.y);
    let h = i32(page.z);
    let spacing = bitcast<f32>(page.w);
    let x = i32(coord[i] & 0xffffu);
    let y = i32(coord[i] >> 16u);
    let ci = chart(i);
    // Spread 0 is `denoise::prefilter`: the variance averaged over the 3
    // by 3 taking neighbours of the chart, unknown where any is.
    if (sp.spread == 0) {
        var sum = 0.0;
        var weights = 0.0;
        var missing = false;
        for (var ky = -1; ky <= 1; ky = ky + 1) {
            for (var kx = -1; kx <= 1; kx = kx + 1) {
                let xx = x + kx;
                let yy = y + ky;
                if (xx < 0 || yy < 0 || xx >= w || yy >= h) {
                    continue;
                }
                let j = texel_rows[page.x + u32(yy * w + xx)];
                if (j == NONE) {
                    continue;
                }
                let q = j * 16u;
                if (src[q + 13u] == 0.0 || chart(j) != ci) {
                    continue;
                }
                let k = select(0.5, 0.25, kx != 0) * select(0.5, 0.25, ky != 0);
                missing = missing || src[q + 12u] < 0.0;
                sum = sum + k * src[q + 12u];
                weights = weights + k;
            }
        }
        dst[o + 12u] = select(sum / weights, -1.0, missing);
        return;
    }
    let pi = position(i);
    let ni = normal(i);
    let lum_i = luminance(vec3<f32>(src[o], src[o + 1u], src[o + 2u]));
    let var_i = src[o + 12u];
    var acc: array<f32, 12>;
    for (var k = 0u; k < 12u; k = k + 1u) {
        acc[k] = 0.0;
    }
    var total = 0.0;
    var variance = 0.0;
    var unknown = false;
    for (var ky = 0; ky < 5; ky = ky + 1) {
        for (var kx = 0; kx < 5; kx = kx + 1) {
            let dx = (kx - 2) * sp.spread;
            let dy = (ky - 2) * sp.spread;
            let xx = x + dx;
            let yy = y + dy;
            if (xx < 0 || yy < 0 || xx >= w || yy >= h) {
                continue;
            }
            let j = texel_rows[page.x + u32(yy * w + xx)];
            if (j == NONE) {
                continue;
            }
            let q = j * 16u;
            if (src[q + 13u] == 0.0 || chart(j) != ci) {
                continue;
            }
            let lj = luminance(vec3<f32>(src[q], src[q + 1u], src[q + 2u]));
            let taps = max(sqrt(f32(dx * dx + dy * dy)), 1.0);
            // denoise::stop.
            let nj = normal(j);
            let cosine = max(dot(ni, nj), 0.0);
            var wn = 1.0;
            for (var p = 0; p < NORMAL_POWER; p = p + 1) {
                wn = wn * cosine;
            }
            let d = position(j) - pi;
            let wp = exp(-abs(dot(ni, d)) / (PLANE_SIGMA * spacing));
            let wd = exp(-max(length(d) / (spacing * taps) - STRETCH, 0.0));
            // Symmetric: the larger variance of the two.
            let var_j = src[q + 12u];
            var wl = 1.0;
            if (var_i >= 0.0 && var_j >= 0.0) {
                let eps = 1e-4 * (lum_i + lj) + 1e-8;
                wl = exp(-abs(lum_i - lj) / (LUMINANCE_SIGMA * sqrt(max(var_i, var_j)) + eps));
            }
            let weight = kernel(kx) * kernel(ky) * wn * wp * wd * wl;
            if (!(weight > 0.0)) {
                continue;
            }
            for (var k = 0u; k < 12u; k = k + 1u) {
                acc[k] = acc[k] + weight * src[q + k];
            }
            total = total + weight;
            if (src[q + 12u] < 0.0) {
                unknown = true;
            }
            variance = variance + weight * weight * src[q + 12u];
        }
    }
    if (!(total > 0.0)) {
        return;
    }
    for (var k = 0u; k < 12u; k = k + 1u) {
        dst[o + k] = acc[k] / total;
    }
    dst[o + 12u] = select(variance / (total * total), -1.0, unknown);
}

// A row's layers: ambient, the buried share, the three vectors (stored
// `/ SH_SCALE`, clamped), the samples taken and the variance.
@compute @workgroup_size(64)
fn output(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let j = row_of(wg, li);
    if (j >= sp.count) {
        return;
    }
    let i = sp.first + j;
    let o = i * 16u;
    let n = sums[i * SUMS_ROW];
    let back = sums[i * SUMS_ROW + 1u];
    dst[o] = src[o];
    dst[o + 1u] = src[o + 1u];
    dst[o + 2u] = src[o + 2u];
    dst[o + 3u] = select(0.0, back / n, n > 0.0);
    for (var c = 0u; c < 3u; c = c + 1u) {
        let a = src[o + c];
        var v = vec3<f32>(0.0);
        if (a > 1e-6) {
            v = clamp(vec3<f32>(src[o + 3u + 3u * c], src[o + 4u + 3u * c], src[o + 5u + 3u * c]) / a, vec3<f32>(-1.0), vec3<f32>(1.0));
        }
        dst[o + 4u + 4u * c] = v.x;
        dst[o + 5u + 4u * c] = v.y;
        dst[o + 6u + 4u * c] = v.z;
    }
    dst[o + 7u] = n;
    dst[o + 11u] = src[o + 12u];
    dst[o + 15u] = 0.0;
}
