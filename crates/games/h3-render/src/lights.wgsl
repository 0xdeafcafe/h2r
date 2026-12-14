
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

// Strip the SH sun from the indirect term. The page stores a clamped
// cosine, while the probe reconstructs the three SH bands of a ray.
// Use its projected coefficients for subtraction, including its back lobe.
fn h3_stored_sun(sh0: vec4f, sh1: vec4f, sh2: vec4f, sh3: vec4f, n: vec3f, authored: vec3f, probe: bool) -> vec3f {
    let lum = vec3f(0.212656, 0.715158, 0.0721856);
    let raw = vec3f(-dot(sh3.rgb, lum), -dot(sh1.rgb, lum), dot(sh2.rgb, lum));
    let len2 = dot(raw, raw);
    if (len2 <= 0.0) { return vec3f(0.0); }
    let d = raw * inverseSqrt(len2);
    let share = smoothstep(H3_SUN_SHARE_LOW, H3_SUN_SHARE_HIGH, dot(d, authored));
    let c = dot(n, d);
    let sh = 0.886227 * 0.2820948 + 1.023328 * 0.4886025 * c + 0.3125 * (0.5 * (3.0 * c * c - 1.0));
    let response = select(3.14159265 * 0.281 * max(0.0, c), sh, probe);
    return response * share * vec3f(sh0.w, sh1.w, sh2.w);
}

// The sky names the unoccluded source, independently of which surfaces
// saw it at import. A surface in the original shade can move into light.
// Both shadow layers always take part, even at the authored sun angle.
fn h3_sun_live(e_retail: vec3f, sh0: vec4f, sh1: vec4f, sh2: vec4f, sh3: vec4f, n: vec3f, p: vec4f, world: vec3f, geo: vec3f, probe: bool) -> vec3f {
    if (h3_lights.head.y == 0u || xps_sun.off.w == 0.0 || h3_lights.direct.w == 0.0) {
        return vec3f(0.0);
    }
    let day = h3_day_on();
    let authored = select(xps_sun.light.xyz, h3_lights.day_from.xyz, day);
    let ambient = select(vec3f(1.0), h3_lights.day_tint.rgb, day);
    let stored = h3_stored_sun(sh0, sh1, sh2, sh3, n, authored, probe);
    let indirect = (e_retail - stored) * ambient;
    // HDR sky intensity includes the solid angle. light.w is a boost
    // for translated direct pages. split.w carries the live scale.
    let strength = 1.0 + xps_sun.split.w;
    let cosine = max(0.0, dot(n, xps_sun.light.xyz));
    var direct = vec3f(0.0);
    if (cosine > 0.0 && strength > 0.0) {
        let colour = vec3f(1.0 + xps_sun.info[1].z, 1.0 + xps_sun.info[1].w, 1.0 + xps_sun.info[2].z);
        direct = h3_lights.direct.rgb * colour * (strength * cosine * h3_cascade_lit(p, world, geo));
    }
    return indirect + direct - e_retail;
}

// The simple lights and the baked/probe response travel the same path
// to the eye. The scene list's display-referred lamps enter HDR once.
// A source added over an already fogged destination contributes no air.
fn h3_surface_radiance(base: vec3f, lamps: vec3f, exposure: f32, extinction: vec3f, inscatter: vec3f, emission_only: bool) -> vec3f {
    let lit = base + lamps / max(exposure, 1e-6);
    return lit * extinction + select(inscatter, vec3f(0.0), emission_only);
}
