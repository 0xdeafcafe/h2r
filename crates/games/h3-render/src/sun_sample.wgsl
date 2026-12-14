// `h3::lights::SUN_SHARE`.
const H3_SUN_SHARE_LOW: f32 = 0.80;
const H3_SUN_SHARE_HIGH: f32 = 0.95;

fn h3_sun_active() -> bool {
    return h3_lights.head.y != 0u && xps_sun.off.w != 0.0 && h3_lights.direct.w != 0.0;
}

// Vertex receivers supply clip w, fragments supply 1 / position.w.
// Both use the displaced world position and the geometric normal.
fn h3_sun_visibility(w: f32, world: vec3f, geo: vec3f) -> f32 {
    if (!h3_sun_active() || xps_sun.split.w <= -1.0) { return 0.0; }
    return xps_sun_shadow_at(w, world, geo, 1.5, 0.0);
}

fn h3_sun_gain(visibility: f32) -> vec3f {
    let colour = vec3f(1.0 + xps_sun.info[1].z, 1.0 + xps_sun.info[1].w, 1.0 + xps_sun.info[2].z);
    return colour * (max(0.0, 1.0 + xps_sun.split.w) * visibility);
}

fn h3_sun_sample(sh0: vec4f, sh1: vec4f, sh2: vec4f, sh3: vec4f, p: vec4f, world: vec3f, geo: vec3f, receive: bool) -> H3SunSample {
    var visibility = 0.0;
    if (receive) { visibility = h3_sun_visibility(1.0 / p.w, world, geo); }
    return h3_sun_at_visibility(sh0, sh1, sh2, sh3, visibility);
}

// A weak sky source cannot account for an arbitrarily bright, aligned
// local light. Bound the extracted ray independently of visibility.
fn h3_sun_at_visibility(sh0: vec4f, sh1: vec4f, sh2: vec4f, sh3: vec4f, visibility: f32) -> H3SunSample {
    if (!h3_sun_active()) { return h3_no_sun(); }
    let day = h3_day_on();
    let authored = select(xps_sun.light.xyz, h3_lights.day_from.xyz, day);
    let ambient = select(vec3f(1.0), h3_lights.day_tint.rgb, day);
    let lum = vec3f(0.212656, 0.715158, 0.0721856);
    let raw = vec3f(-dot(sh3.rgb, lum), -dot(sh1.rgb, lum), dot(sh2.rgb, lum));
    let d = raw * inverseSqrt(max(dot(raw, raw), 1e-20));
    let share = smoothstep(H3_SUN_SHARE_LOW, H3_SUN_SHARE_HIGH, dot(d, authored));
    let source = max(h3_lights.direct.rgb, vec3f(0.0)) / H3_RAY_IRRADIANCE;
    let removed = min(source, share * vec3f(sh0.w, sh1.w, sh2.w));
    return H3SunSample(d, removed, xps_sun.light.xyz, source * h3_sun_gain(visibility), ambient);
}
