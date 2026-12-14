// riverworld_cliff_blend static_per_pixel, slots 44–77 and 105–146.
// One lobe for the mixed normal. Only power and Fresnel steepness
// normalize over specular layers. The two strengths already include
// specular_coefficient, and diffuse-only coverage dilutes both.
fn h3_terrain_specular(w: vec4f, albedo: vec3f, mask: f32, n: vec3f, eye: vec3f, r: vec3f,
                       s0: vec4f, s1: vec4f, s2: vec4f, s3: vec4f, sun: H3SunSample) -> vec3f {
    let zero = vec3f(0.0);
    let area = dot(w, batch.glow_p);
    let analytical = dot(w, batch.glow_q);
    if (mask <= 0.0 || (area <= 0.0 && analytical <= 0.0)) { return zero; }

    let sw = w * batch.glow_b;
    let inverse = 1.0 / (0.001 + dot(sw, vec4f(1.0)));
    let power = (0.001 + dot(sw, batch.glow_c)) * inverse;
    let steepness = (0.005 + dot(sw, vec4f(batch.env_k[0].y, batch.env_k[1].y,
                                            batch.env_k[2].y, batch.env_k[3].y))) * inverse;
    let blend = vec4f(batch.env_s[0].w, batch.env_s[1].w, batch.env_s[2].w, batch.env_s[3].w);
    let tw = sw * (vec4f(1.0) - blend);
    let f0 = batch.env_s[0].rgb * tw.x + batch.env_s[1].rgb * tw.y
           + batch.env_s[2].rgb * tw.z + batch.env_s[3].rgb * tw.w + dot(sw, blend) * albedo;
    let nv = clamp(dot(n, eye), 0.0, 1.0);
    let fresnel = mix(f0, vec3f(1.0), pow(max(1e-30, 1.0 - nv), steepness));

    // The area term uses the unmodified RGB SH projection. Exchange
    // the sun in that same basis before taking irradiance along R.
    let dc = (s0.rgb - 0.282095 * sun.removed) * sun.ambient + 0.282095 * sun.radiance;
    let band = -r.x * s3.rgb - r.y * s1.rgb + r.z * s2.rgb;
    let first = (band - 0.488602 * dot(r, sun.baked_direction) * sun.removed) * sun.ambient
              + 0.488602 * dot(r, sun.direction) * sun.radiance;
    let irradiance = max(zero, (0.886227 * dc + 1.023328 * first) * 0.318310);

    var direct = zero;
    if (analytical > 0.0 && nv > 0.0) {
        let lum = vec3f(0.212656, 0.715158, 0.0721856);
        let raw = vec3f(-dot(s3.rgb, lum), -dot(s1.rgb, lum), dot(s2.rgb, lum));
        let d = raw * inverseSqrt(max(dot(raw, raw), 1e-20));
        if (dot(d, n) > 0.0 && dot(d, r) > 0.0) {
            let dominant = vec3f(s0.w, s1.w, s2.w);
            direct = (dominant - sun.removed) * sun.ambient * pow(dot(d, r), power);
        }
        if (dot(sun.direction, n) > 0.0 && dot(sun.direction, r) > 0.0) {
            direct += sun.radiance * pow(dot(sun.direction, r), power);
        }
        direct *= (power + 1.0) * 0.159155;
    }
    return mask * fresnel * (analytical * direct + area * irradiance);
}
