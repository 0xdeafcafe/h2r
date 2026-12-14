
// `h3::lights::SUN_SHARE`.
const H3_SUN_SHARE_LOW: f32 = 0.80;
const H3_SUN_SHARE_HIGH: f32 = 0.95;

// The view's lights at `world` on the shading normal `n`; `geo` is the
// geometric normal the shadow lookups are offset along. Under Dynamic a
// light with a shadow record is shaded by its map.
fn h3_dynamic_lights(world: vec3<f32>, n: vec3<f32>, geo: vec3<f32>) -> vec3<f32> {
    let count = min(h3_lights.head.x, arrayLength(&h3_lights.lights));
    let live = h3_lights.head.y != 0u;
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < count; i = i + 1u) {
        let l = h3_lights.lights[i];
        var e = h3_light(l, world, n);
        if (live && l.shadow.x > 0.5 && any(e > vec3<f32>(0.0))) {
            e = e * xps_local_lit(u32(l.shadow.x - 0.5), world, geo);
        }
        sum = sum + e;
    }
    return sum;
}

// The sun maps' lit fraction at `world` (the fragment `p`'s), offset along
// the geometric normal `geo`: `xps_sun_lit`'s lookup with the world
// position the pass interpolates instead of one rebuilt from the view's
// rows.
fn h3_cascade_lit(p: vec4<f32>, world: vec3<f32>, geo: vec3<f32>) -> f32 {
    return xps_sun_shadow_at(1.0 / p.w, world, geo, 1.5, 0.0);
}

// Take one visibility sample per receiver for all lobes. A weak sky
// source cannot account for an arbitrarily bright, aligned local light.
// The upper bound is independent of the current clock and visibility.
fn h3_sun_sample(sh0: vec4f, sh1: vec4f, sh2: vec4f, sh3: vec4f, p: vec4f, world: vec3f, geo: vec3f, receive: bool) -> H3SunSample {
    if (h3_lights.head.y == 0u || xps_sun.off.w == 0.0 || h3_lights.direct.w == 0.0) {
        return h3_no_sun();
    }
    let day = h3_day_on();
    let authored = select(xps_sun.light.xyz, h3_lights.day_from.xyz, day);
    let ambient = select(vec3f(1.0), h3_lights.day_tint.rgb, day);
    let lum = vec3f(0.212656, 0.715158, 0.0721856);
    let raw = vec3f(-dot(sh3.rgb, lum), -dot(sh1.rgb, lum), dot(sh2.rgb, lum));
    let d = raw * inverseSqrt(max(dot(raw, raw), 1e-20));
    let share = smoothstep(H3_SUN_SHARE_LOW, H3_SUN_SHARE_HIGH, dot(d, authored));
    let source = max(h3_lights.direct.rgb, vec3f(0.0)) / H3_RAY_IRRADIANCE;
    let removed = min(source, share * vec3f(sh0.w, sh1.w, sh2.w));
    let strength = 1.0 + xps_sun.split.w;
    var live = vec3f(0.0);
    if (receive && strength > 0.0) {
        let colour = vec3f(1.0 + xps_sun.info[1].z, 1.0 + xps_sun.info[1].w, 1.0 + xps_sun.info[2].z);
        live = source * colour * (strength * h3_cascade_lit(p, world, geo));
    }
    return H3SunSample(d, removed, xps_sun.light.xyz, live, ambient);
}

// The simple lights and the baked/probe response travel the same path
// to the eye. The scene list's display-referred lamps enter HDR once.
// A source added over an already fogged destination contributes no air.
fn h3_surface_radiance(base: vec3f, lamps: vec3f, exposure: f32, extinction: vec3f, inscatter: vec3f, emission_only: bool) -> vec3f {
    let lit = base + lamps / max(exposure, 1e-6);
    return lit * extinction + select(inscatter, vec3f(0.0), emission_only);
}
