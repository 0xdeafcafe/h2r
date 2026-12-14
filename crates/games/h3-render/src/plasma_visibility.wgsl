// A glowing sheet can intersect the eye while most of the sheet remains
// beyond the near clip. Fade by perpendicular distance so the entire sheet
// disappears together instead of leaving a line along the horizon.
fn h3_plasma_visibility(to_eye: vec3f, normal: vec3f) -> f32 {
    let d = abs(dot(to_eye, normal)) * inverseSqrt(max(dot(normal, normal), 1e-12));
    return smoothstep(0.02, 0.12, d);
}
