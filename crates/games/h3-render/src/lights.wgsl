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

// The simple lights and the baked/probe response travel the same path
// to the eye. The scene list's display-referred lamps enter HDR once.
// A source added over an already fogged destination contributes no air.
fn h3_surface_radiance(base: vec3f, lamps: vec3f, exposure: f32, extinction: vec3f, inscatter: vec3f, emission_only: bool) -> vec3f {
    let lit = base + lamps / max(exposure, 1e-6);
    return lit * extinction + select(inscatter, vec3f(0.0), emission_only);
}
