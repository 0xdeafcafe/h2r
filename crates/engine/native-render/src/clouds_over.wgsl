// The clouds' shadow at a place (`clouds::shade::Shade`), for the level
// (`clouds_shade.wgsl`) and the mist (`mist.wgsl`).
//
//   shade   the map's middle x, y on the clouds' base; its side; the share
//           of the shadow that falls, 0 for none
//   way     how far x, y a ray to the sun goes for each unit up; the
//           clouds' base and their top
//
// The map holds what the clouds let through to each place on their base.
// A place in the level is looked up where its ray to the sun meets it.

fn clouds_over_at(shade: vec4f, way: vec4f, w: vec3f) -> vec2f {
    return (w.xy + way.xy * (way.z - w.z) - shade.xy) / max(shade.z, 1.0) + 0.5;
}

// The share of the sun the clouds take at `w`, whose place in the map is
// `at` and the map's value there `through`: less as `w` goes up through them,
// none over them, and out to none at the map's edge.
fn clouds_over_lost(shade: vec4f, way: vec4f, w: vec3f, at: vec2f, through: f32) -> f32 {
    let off = abs(at - 0.5);
    let inside = 1.0 - smoothstep(0.8, 1.0, 2.0 * max(off.x, off.y));
    let under = clamp((way.w - w.z) / max(way.w - way.z, 1e-3), 0.0, 1.0);
    return clamp((1.0 - through) * shade.w * under * inside, 0.0, 1.0);
}
