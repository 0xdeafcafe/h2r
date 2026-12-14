// Convert a stored dominant coefficient to peak page irradiance. Use the
// same basis for subtraction, both specular models and the reflected SH.
const H3_RAY_IRRADIANCE: f32 = 3.14159265 * 0.281;

struct H3SunSample {
    baked_direction: vec3f,
    removed: vec3f,
    direction: vec3f,
    radiance: vec3f,
    ambient: vec3f,
}

fn h3_no_sun() -> H3SunSample {
    return H3SunSample(vec3f(0.0), vec3f(0.0), vec3f(0.0), vec3f(0.0), vec3f(1.0));
}

// The lightmap stores a cosine. A probe projects the same ray into
// three bands, including its back lobe. Replace only the captured ray.
fn h3_sun_irradiance(e: vec3f, sun: H3SunSample, n: vec3f, probe: bool) -> vec3f {
    let c = dot(n, sun.baked_direction);
    let sh = 0.886227 * 0.2820948 + 1.023328 * 0.4886025 * c + 0.3125 * (0.5 * (3.0 * c * c - 1.0));
    let response = select(H3_RAY_IRRADIANCE * max(0.0, c), sh, probe);
    let live = H3_RAY_IRRADIANCE * max(0.0, dot(n, sun.direction));
    return (e - response * sun.removed) * sun.ambient + live * sun.radiance;
}

// Phong uses the red DC value across RGB and the first band along
// reflection r. Exchange the two projected rays before applying either
// the area weight or the environment map's material weight.
fn h3_phong_bands(sun: H3SunSample, r: vec3f, dc: f32, first: vec3f) -> vec3f {
    let l0 = (dc - 0.2820948 * sun.removed.r) * sun.ambient.r + 0.2820948 * sun.radiance.r;
    let l1 = (first - 0.4886025 * dot(r, sun.baked_direction) * sun.removed) * sun.ambient
        + 0.4886025 * dot(r, sun.direction) * sun.radiance;
    return vec3f(0.423142 * l0) + 0.380524 * l1;
}
