// The clouds' paint cube's numbers (docs/engine/native-render/post/clouds.md,
// "The painted shape"): one workgroup, each time the cube is drawn, reads
// PAINT_DIRS directions spread evenly over the sky above PAINT_LOW of
// elevation sine at level PAINT_STATS_LEVEL of the cube (the sky's painted
// cloud layers alone over black, premultiplied) and writes what the march
// reads (`clouds.wgsl`, `PaintStats`). A direction holds painted cloud
// where its painted value (the luma) is over PAINT_CLOUDY.
// `clouds::light::paint_stats` holds the same on the CPU, under test.
//
//   v   the mean painted value over the cloudy directions (the painting's
//       typical cloud, which the march's value is taken over); the cloudy
//       share; the peak value; 1 when any direction is cloudy, else 0

struct PaintStats {
    v: vec4f,
};

@group(0) @binding(0) var paint_cube: texture_cube<f32>;
@group(0) @binding(1) var paint_smp: sampler;
@group(0) @binding(2) var<storage, read_write> stats: PaintStats;

const PAINT_DIRS: u32 = 4096u;
const PAINT_STATS_LEVEL: f32 = 2.0;
const PAINT_LOW: f32 = 0.2;
const PAINT_CLOUDY: f32 = 0.02;
const GOLDEN_ANGLE: f32 = 2.39996323;
const LANES: u32 = 256u;

// Each lane's sum of the cloudy values, their count and its peak.
var<workgroup> sums: array<vec3f, 256>;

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

@compute @workgroup_size(256)
fn cs_paint_stats(@builtin(local_invocation_index) lane: u32) {
    var s = vec3f(0.0);
    for (var i = lane; i < PAINT_DIRS; i += LANES) {
        let d = paint_dir(i);
        // The faces are drawn with world z turned.
        let m = luma(textureSampleLevel(paint_cube, paint_smp, vec3f(d.xy, -d.z), PAINT_STATS_LEVEL).rgb);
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
        stats.v = vec4f(t.x / max(t.y, 1.0), t.y / f32(PAINT_DIRS), t.z, select(0.0, 1.0, t.y > 0.0));
    }
}
