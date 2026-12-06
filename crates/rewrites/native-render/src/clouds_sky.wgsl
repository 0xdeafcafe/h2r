// The clouds' sky cube's numbers (docs/rewrites/native-render/post/clouds.md,
// "The sky cube"): one invocation, once each time the cube is drawn, reads
// SKY_DIRS directions spread evenly over the sphere at level SKY_LEVEL of
// the cube (the painted sky blurred over about 11 degrees) and writes what
// the march reads (`clouds.wgsl`, `SkyStats`). `clouds::light::sky_stats`
// holds the same on the CPU, under test.
//
//   ambient   the upper hemisphere's light, cosine-weighted (linear: the
//             display value squared); the peak luma (a display value)
//             of the sky above LOBE_FLOOR
//   bounce    the horizon ring's mean light (|z| under RING); 1 when the
//             peak luma reaches MIN_PEAK (the cube holds a sky), else 0
//   sun       the brightest lobe: the luma-weighted mean direction of the
//             directions above LOBE_FLOOR within LOBE of the peak, at
//             least SUN_LOW high; its luma
//   sun_hue   the lobe's mean light scaled to luma 1; the mean luma

struct SkyStats {
    ambient: vec4f,
    bounce: vec4f,
    sun: vec4f,
    sun_hue: vec4f,
};

@group(0) @binding(0) var sky_cube: texture_cube<f32>;
@group(0) @binding(1) var sky_smp: sampler;
@group(0) @binding(2) var<storage, read_write> stats: SkyStats;

const SKY_DIRS: u32 = 512u;
const SKY_LEVEL: f32 = 2.0;
const RING: f32 = 0.15;
const LOBE: f32 = 0.9;
const LOBE_FLOOR: f32 = -0.05;
const SUN_LOW: f32 = 0.02;
const MIN_PEAK: f32 = 0.02;
const GOLDEN_ANGLE: f32 = 2.39996323;

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// Direction `i` of SKY_DIRS, a Fibonacci sphere: even steps of z, each
// turned the golden angle on from the last.
fn sky_dir(i: u32) -> vec3f {
    let z = 1.0 - (2.0 * f32(i) + 1.0) / f32(SKY_DIRS);
    let r = sqrt(max(1.0 - z * z, 0.0));
    let a = f32(i) * GOLDEN_ANGLE;
    return vec3f(r * cos(a), r * sin(a), z);
}

// The painted sky along world direction `dir` (a display value); the faces
// are drawn with world z turned.
fn sky_at(dir: vec3f) -> vec3f {
    return textureSampleLevel(sky_cube, sky_smp, vec3f(dir.xy, -dir.z), SKY_LEVEL).rgb;
}

@compute @workgroup_size(1)
fn cs_sky_stats() {
    var up = vec3f(0.0);
    var up_w = 0.0;
    var ring = vec3f(0.0);
    var ring_n = 0.0;
    var peak = 0.0;
    var mean = 0.0;
    for (var i = 0u; i < SKY_DIRS; i++) {
        let d = sky_dir(i);
        let c = sky_at(d);
        let l = luma(c);
        mean += l;
        if d.z > 0.0 {
            up += c * c * d.z;
            up_w += d.z;
        }
        if abs(d.z) < RING {
            ring += c * c;
            ring_n += 1.0;
        }
        if d.z > LOBE_FLOOR {
            peak = max(peak, l);
        }
    }
    var lobe = vec3f(0.0);
    var hue = vec3f(0.0);
    var lobe_w = 0.0;
    for (var i = 0u; i < SKY_DIRS; i++) {
        let d = sky_dir(i);
        let c = sky_at(d);
        let l = luma(c);
        if d.z > LOBE_FLOOR && l >= LOBE * peak {
            lobe += d * l;
            hue += c * c * l;
            lobe_w += l;
        }
    }
    var sun = vec3f(0.0, 0.0, 1.0);
    if length(lobe) > 1e-5 {
        sun = normalize(lobe);
    }
    // Never below the horizon: a lobe there would light the clouds from
    // underneath.
    if sun.z < SUN_LOW {
        let flat = max(length(sun.xy), 1e-5);
        sun = normalize(vec3f(sun.xy / flat * sqrt(1.0 - SUN_LOW * SUN_LOW), SUN_LOW));
    }
    hue = hue / max(lobe_w, 1e-5);
    hue = hue / max(luma(hue), 1e-5);
    stats.ambient = vec4f(up / max(up_w, 1e-5), peak);
    stats.bounce = vec4f(ring / max(ring_n, 1.0), select(0.0, 1.0, peak >= MIN_PEAK));
    stats.sun = vec4f(sun, peak);
    stats.sun_hue = vec4f(hue, mean / f32(SKY_DIRS));
}
