// World-only entry points. world::Fragment selects these from the stored
// material. All retain the shared W buffer, SH lighting, atmosphere,
// local lights, sun and shadow receivers. A sky horizon can also use
// a structure material, so preserve fs_main's depth-dependent tint.
fn h3_opaque_out(v: V, surface: H3Surface) -> Out {
    let lit = h3_surface_radiance(surface.lit, surface.lamps, h3_camera.x, v.extinction, v.inscatter, false);
    var colour = h3_to_screen(lit * h3_camera.x);
    let depth = h1_w_depth(v.position);
    if (depth < frame.fog_colour.w) {
        colour *= frame.fog_colour.rgb;
    }
    return Out(vec4f(colour, 1.0), depth);
}

fn h3_opaque_standard(v: V, panel: bool) -> Out {
    let uv = h3_parallax_uv(v);
    let base = textureSample(base_0, wrap, h3_xform(uv, batch.xforms[0]));
    let detail = textureSample(detail_0, wrap, h3_xform(uv, batch.xforms[1]));
    var bump = vec4f(0.0);
    if (batch.bump.x > 0.5) {
        bump = textureSample(bump_0, wrap, h3_xform(uv, batch.xforms[2]));
    }
    var layer = h3_layer(0u, base, detail, bump, vec2f(0.0));
    if (batch.ext.x > 0.5 && batch.bump.x > 0.5) {
        layer.normal = h3_detail_normal(bump, textureSample(bump_3, wrap, h3_xform(uv, batch.xforms_ext[0])));
    }
    let albedo = layer.albedo * H3_DETAIL_MULTIPLIER * batch.albedo_color.rgb;
    let coverage = base.a * detail.a * batch.albedo_color.a;
    let surface = h3_light_surface(v, albedo, coverage, layer.normal, batch.diffuse.x,
        vec4f(1.0, 0.0, 0.0, 0.0), vec3f(0.0), false, panel, false);
    return h3_opaque_out(v, surface);
}

@fragment
fn fs_solid(v: V) -> Out {
    return h3_opaque_standard(v, false);
}

@fragment
fn fs_panel(v: V) -> Out {
    return h3_opaque_standard(v, true);
}

// Foliage cards can overlap many times. Take the derivatives across the
// whole quad, then shade only surviving fragments, even at leaf edges.
@fragment
fn fs_cutout(v: V) -> Out {
    let alpha = textureSample(detail_2, wrap, h3_xform(v.uv, batch.xforms[7])).a;
    let b = h3_xform(v.uv, batch.xforms[0]);
    let d = h3_xform(v.uv, batch.xforms[1]);
    let at = select(vec2f(0.5), v.lightmap_uv, batch.params.y > 0.5);
    let bu = dpdx(b);
    let bv = dpdy(b);
    let du = dpdx(d);
    let dv = dpdy(d);
    let su = dpdx(at);
    let sv = dpdy(at);
    if (alpha < H3_ALPHA_REFERENCE) {
        discard;
    }
    let base = textureSampleGrad(base_0, wrap, b, bu, bv);
    let detail = textureSampleGrad(detail_0, wrap, d, du, dv);
    let albedo = h3_degamma(base.rgb, batch.base_curve.x) * h3_degamma(detail.rgb, batch.detail_curve.x)
        * H3_DETAIL_MULTIPLIER * batch.albedo_color.rgb;
    var s0 = v.sh0;
    var s1 = v.sh1;
    var s2 = v.sh2;
    var s3 = v.sh3;
    if (batch.params.y < 1.5) {
        s0 = textureSampleGrad(sh, clamped, at, 0, su, sv);
        s1 = textureSampleGrad(sh, clamped, at, 1, su, sv);
        s2 = textureSampleGrad(sh, clamped, at, 2, su, sv);
        s3 = textureSampleGrad(sh, clamped, at, 3, su, sv);
    }
    let geo = normalize(v.normal);
    let n = normalize(geo);
    let lit = h3_diffuse(v, albedo, batch.diffuse.x, n, geo, s0, s1, s2, s3);
    return h3_opaque_out(v, H3Surface(n, lit.colour, lit.lamps, lit.colour));
}

// Compute gradients before testing the blend texel. This keeps the same
// anisotropic footprint across layer boundaries while skipping each
// unweighted layer's base, detail, bump and colour conversion.
fn h3_ground_layer(i: u32, weight: f32, relief: f32, uv: vec2f, extra: vec2f,
                   base: texture_2d<f32>, detail: texture_2d<f32>, bump: texture_2d<f32>,
                   bx: vec4f, dx: vec4f, nx: vec4f) -> H3Layer {
    let b = h3_xform(uv, bx);
    let d = h3_xform(uv, dx);
    let n = h3_xform(uv, nx);
    let bu = dpdx(b);
    let bv = dpdy(b);
    let du = dpdx(d);
    let dv = dpdy(d);
    let nu = dpdx(n);
    let nv = dpdy(n);
    if (weight == 0.0) {
        return H3Layer(vec3f(0.0), 0.0, vec3f(0.0));
    }
    let colour = textureSampleGrad(base, wrap, b, bu, bv);
    let grain = textureSampleGrad(detail, wrap, d, du, dv);
    if (relief == 0.0) {
        let albedo = h3_degamma(colour.rgb, batch.base_curve[i]) * h3_degamma(grain.rgb, batch.detail_curve[i]);
        return H3Layer(albedo, colour.a * grain.a, vec3f(0.0, 0.0, 1.0));
    }
    var normal = vec4f(0.0);
    if (batch.bump[i] > 0.5) {
        normal = textureSampleGrad(bump, wrap, n, nu, nv);
    }
    return h3_layer(i, colour, grain, normal, extra);
}

// A spare triplet's maps hold detail normals for the OTHER three
// channels, in order. Each read belongs to its recipient's blend weight.
fn h3_ground_extra(tex: texture_2d<f32>, at: vec2f, needed: bool) -> vec2f {
    let u = dpdx(at);
    let v = dpdy(at);
    if (needed) {
        return textureSampleGrad(tex, wrap, at, u, v).xy;
    }
    return vec2f(0.0);
}

@fragment
fn fs_ground(v: V) -> Out {
    let uv = v.uv;
    let w = h3_weights(uv, u32(batch.params.w + 0.5));
    // Water already softens the distant image. Fade fine relief to the
    // mesh normal, avoiding all bump reads past the end of the fade.
    var relief = 1.0;
    if (h3_eye.eye.w == 0.0) {
        relief = 1.0 - smoothstep(12.0, 36.0, distance(h3_eye.eye.xyz, v.world));
    }
    let use_extra = select(vec4f(0.0), w * relief, batch.bump > vec4f(1.5)) != vec4f(0.0);
    var extra: mat4x2<f32>;
    switch u32(batch.ext.w) {
        case 1u: {
            extra[1] = h3_ground_extra(base_0, h3_xform(uv, batch.xforms[0]), use_extra.y);
            extra[2] = h3_ground_extra(detail_0, h3_xform(uv, batch.xforms[1]), use_extra.z);
            extra[3] = h3_ground_extra(bump_0, h3_xform(uv, batch.xforms[2]), use_extra.w);
        }
        case 2u: {
            extra[0] = h3_ground_extra(base_1, h3_xform(uv, batch.xforms[3]), use_extra.x);
            extra[2] = h3_ground_extra(detail_1, h3_xform(uv, batch.xforms[4]), use_extra.z);
            extra[3] = h3_ground_extra(bump_1, h3_xform(uv, batch.xforms[5]), use_extra.w);
        }
        case 3u: {
            extra[0] = h3_ground_extra(base_2, h3_xform(uv, batch.xforms[6]), use_extra.x);
            extra[1] = h3_ground_extra(detail_2, h3_xform(uv, batch.xforms[7]), use_extra.y);
            extra[3] = h3_ground_extra(bump_2, h3_xform(uv, batch.xforms[8]), use_extra.w);
        }
        case 4u: {
            extra[0] = h3_ground_extra(base_3, h3_xform(uv, batch.xforms_3[0]), use_extra.x);
            extra[1] = h3_ground_extra(detail_3, h3_xform(uv, batch.xforms_3[1]), use_extra.y);
            extra[2] = h3_ground_extra(bump_3, h3_xform(uv, batch.xforms_3[2]), use_extra.z);
        }
        default: {}
    }
    let a = h3_ground_layer(0u, w.x, relief, uv, extra[0], base_0, detail_0, bump_0,
        batch.xforms[0], batch.xforms[1], batch.xforms[2]);
    let b = h3_ground_layer(1u, w.y, relief, uv, extra[1], base_1, detail_1, bump_1,
        batch.xforms[3], batch.xforms[4], batch.xforms[5]);
    let c = h3_ground_layer(2u, w.z, relief, uv, extra[2], base_2, detail_2, bump_2,
        batch.xforms[6], batch.xforms[7], batch.xforms[8]);
    let d = h3_ground_layer(3u, w.w, relief, uv, extra[3], base_3, detail_3, bump_3,
        batch.xforms_3[0], batch.xforms_3[1], batch.xforms_3[2]);
    let base = a.albedo * w.x + b.albedo * w.y + c.albedo * w.z + d.albedo * w.w;
    let mapped = a.normal * w.x + b.normal * w.y + c.normal * w.z + d.normal * w.w;
    let normal = select(mix(vec3f(0.0, 0.0, 1.0), mapped, relief), mapped, relief == 1.0);
    let albedo = base * H3_DETAIL_MULTIPLIER * batch.albedo_color.rgb;
    let mask = dot(w, vec4f(a.alpha, b.alpha, c.alpha, d.alpha));
    let surface = h3_light_surface(v, albedo, mask, normal, dot(w, batch.diffuse), w,
        vec3f(0.0), true, false, false);
    return h3_opaque_out(v, surface);
}
