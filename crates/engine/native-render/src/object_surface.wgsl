// Object vertex programs return guest window xy and clip w. Undo the
// viewport before the 1/16-pixel snap in xvs_fixup. Solve the same three
// view rows as the sun's fragment reconstruction without requiring its
// depth maps or the same eye. Matrix columns are cofactors here.
fn object_scatter(a: SurfaceAtmosphere, p: vec4f) -> SurfaceScatter {
    // The first-person surface uses the sky change without world fog.
    if (a.rows[1].w == -2.0) {
        return SurfaceScatter(a.rows[0].rgb, vec3f(0.0));
    }
    let sky = vec3f(1.0) + a.rows[6].yzw;
    if (a.rows[1].w < 0.0) {
        return SurfaceScatter(sky, vec3f(0.0));
    }
    let x = object_view_row(0);
    let y = object_view_row(1);
    let w = object_view_row(3);
    let scale = object_view_row(10).xy;
    let offset = object_view_row(11).xy;
    let adj = mat3x3f(cross(y.xyz, w.xyz), cross(w.xyz, x.xyz), cross(x.xyz, y.xyz));
    let det = dot(x.xyz, adj[0]);
    if (det == 0.0 || any(scale == vec2f(0.0))) {
        return SurfaceScatter(sky, vec3f(0.0));
    }
    let eye = adj * -vec3f(x.w, y.w, w.w) / det;
    let clip = vec3f((p.xy - offset) / scale, 1.0) * p.w;
    let air = surface_scatter(a, eye + adj * clip / det, eye);
    return SurfaceScatter(air.extinction * sky, air.inscatter);
}

// Keep the survey lattice on the hull while it moves. Fade each axis
// independently when it is constant on a face or smaller than a pixel.
fn object_form(surface: vec3f, p: vec3f, progress: f32) -> vec3f {
    if (progress < 0.0) {
        return surface;
    }
    let cell = p * 2.5;
    let width = fwidth(cell);
    let d = abs(fract(cell + 0.5) - 0.5) / max(width, vec3f(0.00001));
    let line = (vec3f(1.0) - smoothstep(vec3f(0.4), vec3f(1.45), d))
        * smoothstep(vec3f(0.00001), vec3f(0.001), width)
        * (vec3f(1.0) - smoothstep(vec3f(0.24), vec3f(0.6), width));
    let ice = vec3f(0.42, 0.88, 1.0);
    let wire = max(line.x, max(line.y, line.z));
    let survey = vec3f(0.018, 0.053, 0.088) + ice * (0.12 + 0.87 * wire);
    // A soft scan advances down the long axis. Keep the nose and tail
    // inside the sweep even on a model with an offset origin.
    let front = 0.66 - 0.25 * clamp(p.x / 5.0, -1.0, 1.0);
    let age = progress - front;
    let edge = 1.0 - smoothstep(0.0, 0.075, abs(age));
    return mix(survey, surface, smoothstep(-0.09, 0.09, age)) + edge * ice * 0.55;
}
