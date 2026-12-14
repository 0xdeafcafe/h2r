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

// Halo 3's atmosphere `a` at `world` seen from `eye`, the routine every
// shared vertex shader runs (glvs world static_per_pixel slots 15 to 60,
// rigid vertex_color_lighting slots 45 to 85; `h3::reference::atmosphere`):
// the optical depth of two exponential layers along the path, scale
// heights c237.w and c238.w above c236.w, over the distance biased by
// c233.w and capped at c234.w; extinction exp2(-tau); inscatter the sun's
// colour times two phase terms times (1 - extinction).
fn h3_scatter(a: H3Atmosphere, world: vec3<f32>, eye: vec3<f32>) -> SurfaceScatter {
    // Under the day (`h3::day`, lights.wgsl) the setting's sun turns with
    // the true sun and its colour takes the sky's tint.
    var sun_dir = a.c233.xyz;
    var sun_colour = a.c234.rgb;
    if (h3_day_on()) {
        sun_dir = h3_turn(sun_dir, h3_lights.day_from.xyz, h3_lights.day_to.xyz);
        sun_colour = sun_colour * h3_lights.day_tint.rgb;
    }
    let rows = array<vec4f, 7>(
        vec4f(sun_dir, a.c233.w), vec4f(sun_colour, a.c234.w),
        a.c235, a.c236, a.c237, a.c238, a.c15,
    );
    return surface_scatter(SurfaceAtmosphere(rows), world, eye);
}
