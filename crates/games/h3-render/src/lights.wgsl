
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
fn h3_cascade_lit(p: vec4<f32>, world: vec3<f32>, geo: vec3<f32>, baked: bool) -> f32 {
    // The BSP's SH includes the static shadow at the authored sun. Probes
    // move, and the moon casts from a different direction. Both need the
    // whole lookup. The moving-caster map applies in all three cases.
    let sun = h3_day_on() && all(h3_lights.day_to.xyz == xps_sun.light.xyz);
    let weight = select(1.0, h3_lights.day_to.w, baked && sun);
    return xps_sun_shadow_at(1.0 / p.w, world, geo, 1.5, 0.0, weight);
}

// What Dynamic changes in a texel's irradiance `e_retail` on unit `n`
// (`h3::lights::sun_live`; with the day on, `h3::day::lit`): its dominant
// light's clamped cosine (as `xps_lightmap_halo3` adds it) times the share
// of it that is the tag's sun, taken out and cast again live: turned with
// the sun (the day's), at the cascades' lit fraction, the light's strength
// and colour (the sun block's tint words). With the day on the rest of
// the texel takes the day's tint. Zero under any other Lighting value.
fn h3_sun_live(e_retail: vec3<f32>, sh0: vec4<f32>, sh1: vec4<f32>, sh2: vec4<f32>, sh3: vec4<f32>, n: vec3<f32>, p: vec4<f32>, world: vec3<f32>, geo: vec3<f32>, baked: bool) -> vec3<f32> {
    if (h3_lights.head.y == 0u || xps_sun.off.w == 0.0) {
        return vec3<f32>(0.0);
    }
    let day = h3_day_on();
    let sun_from = select(xps_sun.light.xyz, h3_lights.day_from.xyz, day);
    let ambient = select(vec3<f32>(1.0), h3_lights.day_tint.rgb, day);
    // The sky's and the bounce's part, dimmed with the sky.
    let rest = select(vec3<f32>(0.0), e_retail * (ambient - vec3<f32>(1.0)), day);
    let lum = vec3<f32>(0.212656, 0.715158, 0.0721856);
    let raw = vec3<f32>(-dot(sh3.rgb, lum), -dot(sh1.rgb, lum), dot(sh2.rgb, lum));
    let len2 = dot(raw, raw);
    if (len2 <= 0.0) {
        return rest;
    }
    let d = raw * inverseSqrt(len2);
    let share = smoothstep(H3_SUN_SHARE_LOW, H3_SUN_SHARE_HIGH, dot(d, sun_from));
    let cosine = max(0.0, dot(n, d));
    var live_d = d;
    if (day) {
        live_d = h3_turn(d, sun_from, xps_sun.light.xyz);
    }
    let live_cos = max(0.0, dot(n, live_d));
    if (share <= 0.0 || (cosine <= 0.0 && live_cos <= 0.0)) {
        return rest;
    }
    // The dominant intensity is in the native HDR bake's units. Only
    // apply the live scale and weight. light.w boosts translated direct
    // pages and would change the authored radiance even at scale 1.
    let strength = 1.0 + xps_sun.split.w;
    let colour = vec3<f32>(1.0 + xps_sun.info[1].z, 1.0 + xps_sun.info[1].w, 1.0 + xps_sun.info[2].z);
    let lit = h3_cascade_lit(p, world, geo, baked);
    let k = (3.14159265 * 0.281) * share * vec3<f32>(sh0.w, sh1.w, sh2.w);
    // The baked sun's part comes out of the sky's dimming: it goes whole.
    return rest - k * cosine * ambient + k * live_cos * lit * strength * colour;
}
