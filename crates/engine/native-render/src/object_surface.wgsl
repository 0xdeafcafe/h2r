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
