// Riverworld panel_generic_simple and panel_generic_simple_horiz,
// shader_templates/_0_2_0_1_2_2_0_0_0_0, static_per_pixel (pixl 1).
// Radiance added to the diffuse arm before fog and exposure.
struct H3Phong {
    strength: vec4<f32>, // coefficient, area, analytical, environment
    normal: vec4<f32>,   // normal tint and power
    glancing: vec4<f32>, // glancing tint and power
    options: vec4<f32>,  // Fresnel exponent, albedo blend, anti-shadow, live probe eligible
};

fn h3_phong(phong: H3Phong, albedo: vec3<f32>, mask: f32, n: vec3<f32>, geometric: vec3<f32>,
            eye: vec3<f32>, s0: vec4<f32>, s1: vec4<f32>, s2: vec4<f32>, s3: vec4<f32>,
            world: vec3<f32>, sun: H3SunSample) -> vec3<f32> {
    let zero = vec3<f32>(0.0);
    let n2 = dot(n, n);
    if (phong.strength.x <= 0.0 || mask <= 0.0 || n2 < 0.99) {
        return zero;
    }
    // ALU 46-68. A fused material already has a unit normal. When the
    // normal target is present, its length also attenuates the dominant.
    let unit_n = n * inverseSqrt(n2);
    let lum = vec3<f32>(0.212656, 0.715158, 0.0721856);
    let raw = vec3<f32>(-dot(s3.rgb, lum), -dot(s1.rgb, lum), dot(s2.rgb, lum));
    let len2 = dot(raw, raw);
    let d = raw * inverseSqrt(max(len2, 1e-20));
    let n4 = n2 * n2;
    let n8 = n4 * n4;
    let dominant = vec3<f32>(s0.w, s1.w, s2.w) * (n8 * n8);

    // ALU 60-98. Reflection uses the signed cosine. Only Fresnel clamps it.
    let r = reflect(-eye, unit_n);
    let f = h3_pow(1.0 - clamp(dot(unit_n, eye), 0.0, 1.0), phong.options.x);
    let lobes = mix(phong.normal, phong.glancing, f);
    let tint = mix(lobes.rgb, albedo, phong.options.y);
    let power = lobes.w;
    let rd = dot(r, d);
    var direct = zero;
    if (rd > 0.0 && len2 > 1e-20) {
        let residual_key = (dominant - sun.removed * (n8 * n8)) * sun.ambient;
        direct = residual_key * tint * ((power + 1.0) * 0.159155 * h3_pow(rd, power));
        // ALU 99-109. Compare the energy of the four green SH values
        // before and after removing the dominant as in xps_lightmap_halo3.
        if (phong.options.z > 0.0) {
            let green = vec4<f32>(s0.g, -s3.g, -s1.g, s2.g);
            let residual = green - dominant.g * vec4<f32>(0.282095, 0.488602 * d);
            let energy = dot(green, green);
            let removed = max(0.0, 1.0 - dot(residual, residual) / max(1e-20, energy));
            direct *= h3_pow(removed, 100.0 * phong.options.z);
        }
    }
    // The stored green-band energy test only describes the original
    // dominant. The live ray already has its own visibility.
    let live_rd = dot(r, sun.direction);
    if (live_rd > 0.0 && any(sun.radiance > zero)) {
        direct += sun.radiance * (n8 * n8) * tint * ((power + 1.0) * 0.159155 * h3_pow(live_rd, power));
    }
    let analytical = max(direct, zero);

    // ALU 142-155. Slot 149 broadcasts r1.z (red DC from slot 52)
    // over RGB. Environment uses the response before the area weight.
    let band = -r.x * s3.rgb - r.y * s1.rgb + r.z * s2.rgb;
    let response = tint * h3_phong_bands(sun, r, s0.r, band);
    let area = max(zero, response * phong.strength.y);
    var environment = zero;
    let lod = 4.0 * max(0.01, 1.01 - 0.005 * power) * batch.env_k[0].w;
    if (h3_eye.eye.w < 0.0 && phong.options.w > 0.5) {
        // The frame graph flips world Z for its face cameras. Recover
        // radiance from the displayed scene before applying the panel's
        // tint and mask. The scene already contains the sun and shadows.
        let direction = r * vec3<f32>(1.0, 1.0, -1.0);
        let captured = textureSampleLevel(env_cube, clamped, direction, min(lod, batch.env_k[1].w)).rgb;
        let radiance = decode(captured) / max(h3_camera.x, 1e-6);
        environment = radiance * batch.env_k[0].rgb * tint * phong.strength.w;
    } else if (batch.env_k[1].z > 0.5 && phong.strength.w > 0.0) {
        let direction = r * vec3<f32>(1.0, -1.0, 1.0);
        let a = textureSampleLevel(env_cube, clamped, direction, lod);
        let b = textureSampleLevel(env_cube_second, clamped, direction, lod);
        let hdr_a = h3_degamma(a.rgb, batch.env_k[1].x) * a.a;
        let hdr_b = h3_degamma(b.rgb, batch.env_k[1].y) * b.a;
        let d0 = distance(world, batch.env_k[2].xyz);
        let d1 = distance(world, batch.env_k[3].xyz);
        let weight = d1 / max(d0 + d1, 1e-6);
        let hdr = 256.0 * mix(hdr_b, hdr_a, weight);
        environment = hdr * batch.env_k[0].rgb * max(vec3<f32>(0.001), response) * phong.strength.w;
    }
    return (phong.strength.x * mask) * (analytical * phong.strength.z + area + environment);
}
