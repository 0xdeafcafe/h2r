// Dynamic lights and the live sun on Halo 3 surfaces
// (docs/games/h3/dynamic-lighting.md; `h3::lights`). Preceded by the sun's
// lookup (`shaders::psh::SUN_WGSL`, `xps_sun` at group 0 binding 5) and
// the local lights' (`xps_local_lit`, bindings 8 to 11).

// One light as retail's dynamic_light reads it (`simple_lights`,
// c18..c21; `h3::lights::GpuLight`).
struct H3Light {
    // xyz the position; w c18.w, added to the squared distance.
    position: vec4<f32>,
    // xyz the unit axis; w c19.w, added to the cone term.
    forward: vec4<f32>,
    // rgb the colour; w c20.w, the cone exponent.
    colour: vec4<f32>,
    // c21: x the distance scale, y the cone scale, z the distance bias,
    // w the cone bias.
    falloff: vec4<f32>,
    // x: the light's local shadow record plus one (0: none).
    shadow: vec4<f32>,
};

struct H3Lights {
    // x: the lights; y: 1 when the cascades and the local shadows are
    // this view's (Lighting Dynamic).
    head: vec4<u32>,
    // The day (`h3::day::Day::words`): xyz the tag's sun, w 1 when the day
    // is live (Lighting Dynamic with a live light); the true sun now; the
    // baked sky light's and the inscatter's tint.
    day_from: vec4<f32>,
    day_to: vec4<f32>,
    day_tint: vec4<f32>,
    lights: array<H3Light>,
};
@group(0) @binding(4) var<storage, read> h3_lights: H3Lights;

// `h3::lights::SUN_SHARE`.
const H3_SUN_SHARE_LOW: f32 = 0.80;
const H3_SUN_SHARE_HIGH: f32 = 0.95;

// One light's diffuse irradiance at `world` on unit `n`, before the albedo
// and the diffuse coefficient (`h3::lights::Light::diffuse`): the rmsh
// dynamic_light pixel shader's diffuse arm (slots 17 to 54),
//   A = max(c21.x / (d^2 + c18.w) + c21.z, 0)
//     * (max((l . c19.xyz) c21.y + c21.w, 0)^c20.w + c19.w)
//   c20.rgb * A * (n . l), clamped at zero.
fn h3_light(l: H3Light, world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let to = l.position.xyz - world;
    let d2 = dot(to, to);
    if (d2 <= 1e-12) {
        return vec3<f32>(0.0);
    }
    let dir = to * inverseSqrt(d2);
    let reach = max(l.falloff.x / (d2 + l.position.w) + l.falloff.z, 0.0);
    let c = max(dot(dir, l.forward.xyz) * l.falloff.y + l.falloff.w, 0.0);
    var cone = l.forward.w;
    if (c > 0.0) {
        cone = cone + exp2(l.colour.w * log2(c));
    }
    return max(l.colour.rgb * (reach * cone * dot(n, dir)), vec3<f32>(0.0));
}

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

// The cascades' lit fraction at `world` (the fragment `p`'s), offset along
// the geometric normal `geo`: `xps_sun_lit` with the world position the
// pass interpolates instead of one rebuilt from the view's rows.
fn h3_cascade_lit(p: vec4<f32>, world: vec3<f32>, geo: vec3<f32>) -> f32 {
    let w = 1.0 / p.w;
    var k = 0;
    if (w > xps_sun.split.x) { k = 1; }
    if (w > xps_sun.split.y) { k = 2; }
    if (w > xps_sun.split.z) { return 1.0; }
    let l = xps_sun.light.xyz;
    var unit = vec3<f32>(0.0);
    let nl = length(geo);
    if (nl > 1e-12) {
        unit = geo / nl;
        if (dot(unit, l) < 0.0) { unit = -unit; }
    }
    let q = vec4<f32>(world + unit * (1.5 * xps_sun.info[k].x), 1.0);
    let x = dot(xps_sun.cascade[4 * k], q);
    let y = dot(xps_sun.cascade[4 * k + 1], q);
    let z = dot(xps_sun.cascade[4 * k + 2], q);
    let uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 1.0;
    }
    return textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv, k, clamp(z - xps_sun.info[k].y, 0.0, 1.0));
}

// `d` turned by the rotation taking unit `a` to unit `b` (`h3::day::turn`):
// Rodrigues, `d` itself when `a` is `b`; mirrored through the plane
// normal to `a` where they are opposite.
fn h3_turn(d: vec3<f32>, a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let c = dot(a, b);
    if (c < -0.9999) {
        return d - 2.0 * dot(d, a) * a;
    }
    let v = cross(a, b);
    let vd = cross(v, d);
    return d + vd + cross(v, vd) / (1.0 + c);
}

// Whether the day is live for this draw (`h3::day`).
fn h3_day_on() -> bool {
    return h3_lights.day_from.w > 0.5;
}

// What Dynamic changes in a texel's irradiance `e_retail` on unit `n`
// (`h3::lights::sun_live`; with the day on, `h3::day::lit`): its dominant
// light's clamped cosine (as `xps_lightmap_halo3` adds it) times the share
// of it that is the tag's sun, taken out and cast again live: turned with
// the sun (the day's), at the cascades' lit fraction, the light's strength
// and colour (the sun block's tint words). With the day on the rest of
// the texel takes the day's tint. Zero under any other Lighting value.
fn h3_sun_live(e_retail: vec3<f32>, sh0: vec4<f32>, sh1: vec4<f32>, sh2: vec4<f32>, sh3: vec4<f32>, n: vec3<f32>, p: vec4<f32>, world: vec3<f32>, geo: vec3<f32>) -> vec3<f32> {
    if (h3_lights.head.y == 0u || xps_sun.off.w == 0.0) {
        return vec3<f32>(0.0);
    }
    let day = h3_day_on();
    let from = select(xps_sun.light.xyz, h3_lights.day_from.xyz, day);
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
    let share = smoothstep(H3_SUN_SHARE_LOW, H3_SUN_SHARE_HIGH, dot(d, from));
    let cosine = max(0.0, dot(n, d));
    var live_d = d;
    if (day) {
        live_d = h3_turn(d, from, xps_sun.light.xyz);
    }
    let live_cos = max(0.0, dot(n, live_d));
    if (share <= 0.0 || (cosine <= 0.0 && live_cos <= 0.0)) {
        return rest;
    }
    let strength = (1.0 + xps_sun.light.w) * (1.0 + xps_sun.split.w);
    let colour = vec3<f32>(1.0 + xps_sun.info[1].z, 1.0 + xps_sun.info[1].w, 1.0 + xps_sun.info[2].z);
    let lit = h3_cascade_lit(p, world, geo);
    let k = (3.14159265 * 0.281) * share * vec3<f32>(sh0.w, sh1.w, sh2.w);
    // The baked sun's part comes out of the sky's dimming: it goes whole.
    return rest - k * cosine * ambient + k * live_cos * lit * strength * colour;
}
