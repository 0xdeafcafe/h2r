// Dynamic lights and the live sun on Halo 3 surfaces
// (docs/games/h3/dynamic-lighting.md; `h3::lights`). Preceded by the sun's
// lookup (`shaders::psh::SUN_WGSL`, `xps_sun` at group 0 binding 5) and
// the local lights' (`xps_local_lit`, bindings 8 to 11).

// One light as retail's dynamic_light reads it (`simple_lights`,
// c18..c21; `h3::lights::GpuLight`).
struct H3Light {
    // xyz the position; w c18.w, added to the squared distance.
    position: vec4<f32>,
    // xyz the outward unit axis (-c19.xyz); w c19.w, added to the cone term.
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
    // The sky light's intensity times solid angle. w flags an imported sun.
    direct: vec4<f32>,
    lights: array<H3Light>,
};
@group(0) @binding(4) var<storage, read> h3_lights: H3Lights;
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
    if (reach <= 0.0) {
        return vec3<f32>(0.0);
    }
    let c = max(dot(-dir, l.forward.xyz) * l.falloff.y + l.falloff.w, 0.0);
    var cone = l.forward.w;
    if (c > 0.0) {
        cone = cone + exp2(l.colour.w * log2(c));
    }
    return max(l.colour.rgb * (reach * cone * dot(n, dir)), vec3<f32>(0.0));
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


// The view's lights at `world` on the shading normal `n`, none shadowed
// (`h3_dynamic_lights` without the local shadow lookups): what a surface
// outside the family's view group, with the list at a binding of its own,
// takes (`h3::water`).
fn h3_lights_plain(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let count = min(h3_lights.head.x, arrayLength(&h3_lights.lights));
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < count; i = i + 1u) {
        sum = sum + h3_light(h3_lights.lights[i], world, n);
    }
    return sum;
}
