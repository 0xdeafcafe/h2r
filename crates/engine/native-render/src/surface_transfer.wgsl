// Normalized cubic tone curve with a white point at 1, gamma 2.
// Recover exposed linear light before compositing atmospheric radiance.
// This inverse is also the luminance reducer's texel decode.
fn decode(v: vec3<f32>) -> vec3<f32> {
    return 2.0 * sin(asin(clamp(v * v, vec3<f32>(0.0), vec3<f32>(1.0))) / 3.0);
}

fn surface_encode(exposed: vec3f) -> vec3f {
    let x = min(max(exposed, vec3f(0.0)), vec3f(1.0));
    return sqrt(x * (vec3f(1.5) - 0.5 * x * x));
}
