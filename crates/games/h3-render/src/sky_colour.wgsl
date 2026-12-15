// The vertex_color_lighting path for sky parts selected by
// objects::colour_sky. Their interpolated colour replaces all SH,
// local lights and specular terms. Keep the standard albedo, exposure,
// atmosphere, blend and W-depth. Other parts use fs_main.
@fragment
fn fs_sky_colour(v: V) -> Out {
    let depth = h1_w_depth(v.position);
    let option = batch.albedo_option.x;
    let mode = batch.albedo_option.z;
    var albedo = batch.albedo_color;
    if (option != 1.0 || mode > 0.5) {
        let b = textureSample(base_0, wrap, h3_xform(v.uv, batch.xforms[0]));
        let d = textureSample(detail_0, wrap, h3_xform(v.uv, h3_scroll_xform(batch.xforms[1], 0u)));
        let base = vec4f(h3_degamma(b.rgb, batch.base_curve.x), b.a);
        let detail = vec4f(h3_degamma(d.rgb, batch.detail_curve.x), d.a);
        albedo.a = b.a * d.a * batch.albedo_color.a;
        if (option == 0.0) {
            albedo = vec4f(base.rgb * detail.rgb * H3_DETAIL_MULTIPLIER * batch.albedo_color.rgb, albedo.a);
        } else if (option >= 5.0) {
            let s = textureSample(base_2, wrap, h3_xform(v.uv, h3_scroll_xform(batch.xforms[6], 1u)));
            let second = vec4f(h3_degamma(s.rgb, batch.base_curve.z), s.a);
            var third = vec4f(0.0);
            if (option == 6.0 || option == 8.0) {
                let t = textureSample(bump_1, wrap, h3_xform(v.uv, h3_scroll_xform(batch.xforms[5], 2u)));
                third = vec4f(h3_degamma(t.rgb, batch.base_curve.w), t.a);
            }
            albedo = h3_detail_albedo(option, base, detail, second, third);
        }
    }
    var lit = albedo.rgb * v.colour.rgb;
    if (batch.illum.z > 0.5) {
        let a = textureSample(base_1, wrap, h3_xform(v.uv, h3_illum_xform(batch.xforms[3], 0u)));
        let d = textureSample(detail_1, wrap, h3_xform(v.uv, h3_illum_xform(batch.xforms[4], 1u)));
        let maps = h3_degamma(a.rgb, batch.base_curve.y) * h3_degamma(d.rgb, batch.detail_curve.y);
        lit += maps * batch.illum.y * batch.illum_color.rgb * h3_intensity() * h3_camera.y;
    }
    lit = h3_surface_radiance(lit, vec3f(0.0), h3_camera.x, v.extinction, v.inscatter, mode == 1.0);
    let alpha = select(1.0, albedo.a, mode > 0.5);
    if (mode == 5.0) {
        lit *= alpha;
    }
    var colour = h3_to_screen(lit * h3_camera.x);
    if (mode == 0.0 && depth < frame.fog_colour.w) {
        colour *= frame.fog_colour.rgb;
    }
    return Out(vec4f(colour, alpha), depth);
}
