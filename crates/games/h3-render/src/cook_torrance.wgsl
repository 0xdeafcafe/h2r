// Standard object static_sh, constant material branch. See the CPU evaluator
// in reference.rs and docs/games/h3/materials.md, "Object lighting".
struct H3Cook {
    strength: vec4<f32>, // coefficient, roughness, area, analytical
    tint: vec4<f32>,     // specular tint, albedo blend
    fresnel: vec4<f32>,  // reflectance, environment contribution
};

// Unpolarized dielectric Fresnel, using the index implied by F0.
fn h3_cook_fresnel(f0: vec3<f32>, cosine: f32) -> vec3<f32> {
    let root = sqrt(f0);
    let eta = (vec3<f32>(1.0) + root) / (vec3<f32>(1.0) - root);
    let g = sqrt(max(eta * eta - vec3<f32>(1.0 - cosine * cosine), vec3<f32>(0.0)));
    let p = g + vec3<f32>(cosine);
    let m = g - vec3<f32>(cosine);
    let a2 = m * m / (p * p + vec3<f32>(1e-5));
    let b = (cosine * p - vec3<f32>(1.0)) / (cosine * m + vec3<f32>(1.0));
    return 0.5 * a2 * (vec3<f32>(1.0) + b * b);
}

// static_sh, battle_rifle_metal 261-293. The two linear RGB samples
// each carry their own HDR multiplier in alpha. Use the same analytical
// dielectric Fresnel as the area approximation in place of the area LUT.
// These cubes were captured at the map's authored sky. Their radiance
// follows the same sky change as the area term, never the direct shadow.
fn h3_cook_environment(cook: H3Cook, albedo: vec3<f32>, mask: f32, nv: f32, tint: vec3<f32>,
                       a: vec4<f32>, b: vec4<f32>, weight: f32, sun: H3SunSample) -> vec3<f32> {
    if (nv <= 0.0 || mask <= 0.0) {
        return vec3<f32>(0.0);
    }
    let hdr = 256.0 * mix(b.rgb * b.a, a.rgb * a.a, clamp(weight, 0.0, 1.0));
    let f0 = clamp(mix(cook.fresnel.rgb, albedo, cook.tint.w), vec3<f32>(0.0), vec3<f32>(0.999));
    let response = max(vec3<f32>(0.001), cook.tint.rgb * h3_cook_fresnel(f0, min(nv, 1.0)));
    return hdr * sun.ambient * tint * response * (cook.fresnel.w * cook.strength.x * mask);
}

// The dominant light uses Beckmann's distribution with Cook–Torrance
// masking and shadowing. static_sh uses pi*N.V and caps the result
// against the unperturbed normal (efp_arms_rubber, ALU 97-138).
fn h3_cook_ray(f0: vec3f, m2: f32, nv: f32, n: vec3f, geometric: vec3f, eye: vec3f, d: vec3f, power: vec3f) -> vec3f {
    var direct = vec3<f32>(0.0);
    let nl = dot(n, d);
    if (nl > 0.0) {
        let h = normalize(eye + d);
        let nh = clamp(dot(n, h), 1e-5, 1.0);
        let vh = clamp(dot(eye, h), 1e-5, 1.0);
        let q = m2 * nh * nh;
        let distribution = exp((nh * nh - 1.0) / q) / (q * nh * nh + 1e-5);
        let visibility = min(1.0, 2.0 * nh * min(nv, nl) / vh);
        let brdf = h3_cook_fresnel(f0, vh) * (distribution * visibility / (3.14159265 * nv + 1e-5));
        direct = power * min(brdf, vec3<f32>(1.0 + clamp(dot(geometric, d), -1.0, 1.0)));
    }
    return direct;
}

fn h3_cook(cook: H3Cook, albedo: vec3<f32>, mask: f32, n: vec3<f32>, geometric: vec3<f32>, eye: vec3<f32>,
           sh0: vec4<f32>, sh1: vec4<f32>, sh2: vec4<f32>, sh3: vec4<f32>, sun: H3SunSample) -> vec3<f32> {
    let nv = min(dot(n, eye), 1.0);
    if (nv <= 0.0 || mask <= 0.0 || cook.strength.x <= 0.0) {
        return vec3<f32>(0.0);
    }
    let lum = vec3<f32>(0.212656, 0.715158, 0.0721856);
    let raw = vec3<f32>(-dot(sh3.rgb, lum), -dot(sh1.rgb, lum), dot(sh2.rgb, lum));
    let len2 = dot(raw, raw);
    let d = raw * inverseSqrt(max(len2, 1e-20));
    let dominant = select(vec3<f32>(0.0), vec3<f32>(sh0.w, sh1.w, sh2.w), len2 > 1e-20);
    let f0 = clamp(mix(cook.fresnel.rgb, albedo, cook.tint.w), vec3<f32>(0.0), vec3<f32>(0.999));
    let slope = max(cook.strength.y, 0.05);
    let m2 = slope * slope;

    // Keep a non-solar key at its original angle. The sun uses the
    // current direction and shadow visibility, even on a dark probe.
    var direct = vec3f(0.0);
    if (cook.strength.w > 0.0) {
        direct = h3_cook_ray(f0, m2, nv, n, geometric, eye, d, (dominant - sun.removed) * sun.ambient);
        if (any(sun.radiance > vec3f(0.0))) {
            direct += h3_cook_ray(f0, m2, nv, n, geometric, eye, sun.direction, sun.radiance);
        }
    }

    // Approximate the area LUT with the residual probe's radiance at the
    // reflection. Remove the dominant light from both bands first. Band
    // two comes entirely from that light. Widen the lobe with roughness.
    let r = reflect(-eye, n);
    let l0 = 0.282095 * (sh0.rgb - 0.282095 * dominant);
    let first = -r.x * sh3.rgb - r.y * sh1.rgb + r.z * sh2.rgb;
    let l1 = 0.488603 * (first - (0.488603 * dot(r, d)) * dominant);
    let area = max(l0 + max(0.0, (1.0 - m2) / (1.0 + m2)) * l1, vec3<f32>(0.0));
    let spec = cook.strength.z * (area * sun.ambient) * h3_cook_fresnel(f0, nv) + cook.strength.w * direct;
    return spec * cook.tint.rgb * (cook.strength.x * mask);
}
