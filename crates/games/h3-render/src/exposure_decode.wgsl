// Halo 3's texel decode for the luminance measure's GPU half
// (`native_render::exposure`, docs/games/h3/materials.md, "Exposure"): a
// texel is what the H3 family wrote (`h3_to_screen`): the exposed colour
// clamped to 0..1, the tone curve 1.5 x - 0.5 x^3, gamma 2. Its exposed
// colour back is 2 sin(asin(v^2) / 3); its luminance retail's
// `intensity_vector` (`h3::exposure::luminance`).

fn decode(v: vec3<f32>) -> vec3<f32> {
    return 2.0 * sin(asin(clamp(v * v, vec3<f32>(0.0), vec3<f32>(1.0))) / 3.0);
}
