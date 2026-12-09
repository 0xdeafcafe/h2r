// Halo 3's atmosphere as its vertex stage takes it: the constants and the
// routine every shared vertex shader runs (standard.wgsl, object.wgsl, and
// the water, `h3::water`). Preceded by lights_core.wgsl (the day).

// Halo 3's atmosphere constants, as its vertex stage takes them
// (`h3_tags::shader::Atmosphere`): v_atmosphere_constant_0..5
// (c233..c238) and v_atmosphere_constant_extra (c15). `c234.w < 0` draws
// none.
struct H3Atmosphere {
    c233: vec4<f32>,
    c234: vec4<f32>,
    c235: vec4<f32>,
    c236: vec4<f32>,
    c237: vec4<f32>,
    c238: vec4<f32>,
    c15: vec4<f32>,
};

struct H3Fog {
    extinction: vec3<f32>,
    inscatter: vec3<f32>,
};

const H3_LOG2_E: f32 = 1.442695;

// Halo 3's atmosphere `a` at `world` seen from `eye`, the routine every
// shared vertex shader runs (glvs world static_per_pixel slots 15 to 60,
// rigid vertex_color_lighting slots 45 to 85; `h3::reference::atmosphere`):
// the optical depth of two exponential layers along the path, scale
// heights c237.w and c238.w above c236.w, over the distance biased by
// c233.w and capped at c234.w; extinction exp2(-tau); inscatter the sun's
// colour times two phase terms times (1 - extinction).
fn h3_scatter(a: H3Atmosphere, world: vec3<f32>, eye: vec3<f32>) -> H3Fog {
    var f: H3Fog;
    f.extinction = vec3<f32>(1.0);
    f.inscatter = vec3<f32>(0.0);
    if (a.c234.w < 0.0) {
        return f;
    }
    let to_eye = eye - world;
    let dist = length(to_eye);
    let dir = to_eye / max(dist, 1e-6);
    let h_obj = max(world.z - a.c236.w, 0.0);
    let h_cam = max(eye.z - a.c236.w, 0.0);
    let d = min(max(a.c233.w + dist, 0.0), a.c234.w);
    // Under the day (`h3::day`, lights.wgsl) the setting's sun turns with
    // the true sun and its colour takes the sky's tint.
    var sun_dir = a.c233.xyz;
    var sun_colour = a.c234.rgb;
    if (h3_day_on()) {
        sun_dir = h3_turn(sun_dir, h3_lights.day_from.xyz, h3_lights.day_to.xyz);
        sun_colour = sun_colour * h3_lights.day_tint.rgb;
    }
    let cosv = dot(dir, sun_dir);
    // x: the c237.w layer (with c236.rgb), y: the c238.w layer (c235.rgb).
    let scale = vec2<f32>(a.c237.w, a.c238.w);
    let e_cam = exp2(-h_cam * H3_LOG2_E / scale);
    let dh = h_cam - h_obj;
    var depth = d * e_cam;
    if (dh * dh > 0.001) {
        let e_obj = exp2(-h_obj * H3_LOG2_E / scale);
        depth = scale * (e_obj - e_cam) * d / dh;
    }
    let tau = depth.x * a.c236.rgb + depth.y * a.c235.rgb;
    f.extinction = exp2(-tau);
    let rayleigh = 1.0 + cosv * cosv;
    let mie = exp2(-1.5 * log2(max(abs(cosv * a.c15.x + a.c235.w), 1e-30)));
    f.inscatter = sun_colour * (rayleigh * a.c237.rgb + mie * a.c238.rgb) * (vec3<f32>(1.0) - f.extinction);
    return f;
}

