// Two exponential density layers. The provider turns and tints the sun
// for this view before supplying the first two rows.
struct SurfaceAtmosphere {
    rows: array<vec4f, 7>,
}

struct SurfaceScatter {
    extinction: vec3f,
    inscatter: vec3f,
}

fn surface_scatter(a: SurfaceAtmosphere, world: vec3f, eye: vec3f) -> SurfaceScatter {
    let sun = a.rows[0];
    let radiance = a.rows[1];
    if (radiance.w < 0.0) {
        return SurfaceScatter(vec3f(1.0), vec3f(0.0));
    }
    let particles = a.rows[2];
    let molecules = a.rows[3];
    let ray = a.rows[4];
    let aerosol = a.rows[5];
    let to_eye = eye - world;
    let dist = length(to_eye);
    let dir = to_eye / max(dist, 1e-6);
    let h_obj = max(world.z - molecules.w, 0.0);
    let h_cam = max(eye.z - molecules.w, 0.0);
    let d = min(max(sun.w + dist, 0.0), radiance.w);
    let cosv = dot(dir, sun.xyz);
    let scale = vec2f(ray.w, aerosol.w);
    let e_cam = exp2(-h_cam * 1.442695 / scale);
    let dh = h_cam - h_obj;
    var depth = d * e_cam;
    if (dh * dh > 0.001) {
        let e_obj = exp2(-h_obj * 1.442695 / scale);
        depth = scale * (e_obj - e_cam) * d / dh;
    }
    let tau = depth.x * molecules.rgb + depth.y * particles.rgb;
    let extinction = exp2(-tau);
    let rayleigh = 1.0 + cosv * cosv;
    let mie = exp2(-1.5 * log2(max(abs(cosv * a.rows[6].x + particles.w), 1e-30)));
    let inscatter = radiance.rgb * (rayleigh * ray.rgb + mie * aerosol.rgb) * (vec3f(1.0) - extinction);
    return SurfaceScatter(extinction, inscatter);
}

// An opaque part from a different material family arrives in screen space.
// Leave it bit-for-bit intact where the view has no participating medium.
fn surface_display(rgb: vec3f, extinction: vec3f, inscatter: vec3f) -> vec3f {
    if (all(extinction == vec3f(1.0)) && all(inscatter == vec3f(0.0))) {
        return rgb;
    }
    return surface_encode(decode(rgb) * extinction + inscatter);
}
