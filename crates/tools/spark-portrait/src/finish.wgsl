// His finished picture: the large one made small, over his shadow, with the
// glow of his eye on top. Straight alpha, and sRGB kept as numbers, as ick's
// interface takes pictures.
struct Finish {
    eye: vec4<f32>,      // his eye, in halves of him from the picture's middle; z how much it shines, w red
    shade: vec4<f32>,    // the middle of his shadow; z how much light there is in him
    size: vec4<f32>,     // pixels a side, REACH, how many times larger the large one is
};
@group(0) @binding(0) var<uniform> f: Finish;
@group(0) @binding(1) var large: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32((i << 1u) & 2u) * 2.0 - 1.0, f32(i & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

fn encoded(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let times = i32(f.size.z);
    let first = vec2<i32>(at.xy) * times;
    var him = vec4<f32>(0.0);
    for (var y = 0; y < times; y++) {
        for (var x = 0; x < times; x++) {
            him += textureLoad(large, first + vec2<i32>(x, y), 0);
        }
    }
    him /= f32(times * times);

    let p = (at.xy / f.size.x * 2.0 - 1.0) * vec2<f32>(1.0, -1.0) * f.size.y;
    // A soft dark round behind him, and a denser patch under him.
    let round = length(p - f.shade.xy);
    let under = length((p - f.shade.xy - vec2<f32>(0.0, -0.82)) * vec2<f32>(1.0, 1.9));
    let fades = 1.0 - smoothstep(1.35, 1.72, max(abs(p.x), abs(p.y)));
    let shadow = (0.46 * (1.0 - smoothstep(0.86, 1.30, round)) + 0.34 * exp(-pow(under / 0.62, 2.0))) * fades;

    let off = length(p - f.eye.xy);
    let ink = mix(vec3<f32>(0.05, 0.36, 1.0), vec3<f32>(1.0, 0.087, 0.087), f.eye.w);
    // Tight round the eye, and thin over the rest of his face.
    let glow = (0.46 * exp(-pow(off / 0.17, 2.0)) + 0.09 * exp(-pow(off / 0.50, 2.0))) * f.eye.z;
    // The blue air he hangs in: strongest at his shell, gone before the
    // picture ends. In Penitent Tangent's colours there is a third of it.
    let from_him = max(length(p - f.shade.xy - vec2<f32>(0.0, 0.08)) - 0.70, 0.0);
    let aura = mix(0.56, 0.20, f.eye.w) * exp(-from_him / 0.27) * f.shade.z * f.shade.z * fades * (1.0 - him.a);

    let dark = him.a + shadow * (1.0 - him.a) * (1.0 - aura);
    let a = clamp(max(dark + aura * (1.0 - dark), glow), 0.0, 1.0);
    if a < 0.002 { return vec4<f32>(0.0); }
    let c = him.rgb + ink * (glow + aura);
    return vec4<f32>(encoded(clamp(c / a, vec3<f32>(0.0), vec3<f32>(1.0))), a);
}
