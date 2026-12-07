// The clouds' paint cube's numbers (docs/engine/native-render/post/clouds.md,
// "The painted shape"): one workgroup, each time a face of the cube is
// drawn, reads PAINT_DIRS directions spread evenly over the sky above
// PAINT_LOW of elevation sine of the cube (the sky's painted cloud layers
// alone over black, premultiplied) and writes what the march reads
// (`clouds.wgsl`, `PaintStats`). A direction holds painted cloud where its
// painted value (the luma) is over PAINT_CLOUDY.
// `clouds::light::paint_stats` and `clouds::light::paint_cdf` hold the same
// on the CPU, under test.
//
//   v    the mean painted value over the cloudy directions at level
//        PAINT_STATS_LEVEL (the painting's typical cloud, which the march's
//        value is taken over); the cloudy share; the peak value; 1 when any
//        direction is cloudy, else 0
//   cdf  the painting's own histogram: the share of the cloudy directions
//        whose full-resolution value (level PAINT_HIST_LEVEL) over the
//        typical cloud is under the top of bin i (PAINT_BINS bins over 0 to
//        PAINT_BIN_TOP; bin i is `cdf[i / 4][i % 4]`). The march ranks a
//        painted value through it, so its opacity curve holds for any
//        painting (`paint_rank`, `paint_opacity`).

const PAINT_BINS: u32 = 32u;

struct PaintStats {
    v: vec4f,
    cdf: array<vec4f, 8>,
};

@group(0) @binding(0) var paint_cube: texture_cube<f32>;
@group(0) @binding(1) var paint_smp: sampler;
@group(0) @binding(2) var<storage, read_write> stats: PaintStats;

const PAINT_DIRS: u32 = 4096u;
const PAINT_STATS_LEVEL: f32 = 2.0;
const PAINT_HIST_LEVEL: f32 = 0.0;
const PAINT_BIN_TOP: f32 = 3.0;
const PAINT_LOW: f32 = 0.2;
const PAINT_CLOUDY: f32 = 0.02;
const GOLDEN_ANGLE: f32 = 2.39996323;
const LANES: u32 = 256u;

// Each lane's sum of the cloudy values, their count and its peak.
var<workgroup> sums: array<vec3f, 256>;
// The histogram's counts, and the typical cloud once summed.
var<workgroup> bins: array<atomic<u32>, 32>;
var<workgroup> typical: f32;

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// Direction `i` of PAINT_DIRS: even steps of z from 1 down to PAINT_LOW
// (even steps of area), each turned the golden angle on from the last.
fn paint_dir(i: u32) -> vec3f {
    let z = 1.0 - (1.0 - PAINT_LOW) * (f32(i) + 0.5) / f32(PAINT_DIRS);
    let r = sqrt(max(1.0 - z * z, 0.0));
    let a = f32(i) * GOLDEN_ANGLE;
    return vec3f(r * cos(a), r * sin(a), z);
}

// The painted value along direction `d` at `level` (the faces are drawn
// with world z turned).
fn paint_value_at(d: vec3f, level: f32) -> f32 {
    return luma(textureSampleLevel(paint_cube, paint_smp, vec3f(d.xy, -d.z), level).rgb);
}

// The bin of a value `r` over the typical cloud: PAINT_BINS even bins over
// 0 to PAINT_BIN_TOP, the last taking all above.
fn bin_of(r: f32) -> u32 {
    return min(u32(max(r, 0.0) * f32(PAINT_BINS) / PAINT_BIN_TOP), PAINT_BINS - 1u);
}

@compute @workgroup_size(256)
fn cs_paint_stats(@builtin(local_invocation_index) lane: u32) {
    if lane < PAINT_BINS {
        atomicStore(&bins[lane], 0u);
    }
    var s = vec3f(0.0);
    for (var i = lane; i < PAINT_DIRS; i += LANES) {
        let m = paint_value_at(paint_dir(i), PAINT_STATS_LEVEL);
        if m > PAINT_CLOUDY {
            s.x += m;
            s.y += 1.0;
        }
        s.z = max(s.z, m);
    }
    sums[lane] = s;
    workgroupBarrier();
    for (var stride = LANES / 2u; stride > 0u; stride = stride / 2u) {
        if lane < stride {
            let o = sums[lane + stride];
            let a = sums[lane];
            sums[lane] = vec3f(a.x + o.x, a.y + o.y, max(a.z, o.z));
        }
        workgroupBarrier();
    }
    if lane == 0u {
        let t = sums[0];
        typical = t.x / max(t.y, 1.0);
        stats.v = vec4f(typical, t.y / f32(PAINT_DIRS), t.z, select(0.0, 1.0, t.y > 0.0));
    }
    workgroupBarrier();
    // The histogram of the full-resolution values over the typical cloud.
    let mean = max(workgroupUniformLoad(&typical), 1e-3);
    for (var i = lane; i < PAINT_DIRS; i += LANES) {
        let m = paint_value_at(paint_dir(i), PAINT_HIST_LEVEL);
        if m > PAINT_CLOUDY {
            atomicAdd(&bins[bin_of(m / mean)], 1u);
        }
    }
    workgroupBarrier();
    if lane == 0u {
        var total = 0u;
        for (var b = 0u; b < PAINT_BINS; b++) {
            total += atomicLoad(&bins[b]);
        }
        var run = 0u;
        for (var b = 0u; b < PAINT_BINS; b++) {
            run += atomicLoad(&bins[b]);
            // No cloud: an even ramp, so a rank is its value's share.
            let share = select(f32(b + 1u) / f32(PAINT_BINS), f32(run) / f32(total), total > 0u);
            stats.cdf[b / 4u][b % 4u] = share;
        }
    }
}
