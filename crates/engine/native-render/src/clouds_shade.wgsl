// The clouds' shadow on the level (docs/engine/native-render/post/clouds.md,
// "The shadow"). Appended to `clouds.wgsl`, whose cloud it reads, the sun's
// shadow chunk and `clouds_over.wgsl`.
//
//   fs_shade_map  from above: what the clouds let through on the way to the
//                 sun from each place on their base
//   fs_shade      over the scene, before the clouds: a surface the sun
//                 reaches under a cloud has the sky's light and not the
//                 sun's. The blend is scene * colour

@group(2) @binding(0) var shade_tex: texture_2d<f32>;

// `clouds::shade::SIDE`.
const SHADE_SIDE: f32 = 256.0;
const SHADE_STEPS: i32 = 10;
// A thick cloud still lets light through by scattering it on: what comes out
// under an optical depth `d` is 1 / (1 + SHADE_THICK d).
const SHADE_THICK: f32 = 0.15;
// What a sunlit surface keeps in full shadow, in display values: the sky's
// light alone, and so bluer.
const SHADE_LEFT: vec3f = vec3f(0.5, 0.55, 0.62);

@fragment
fn fs_shade_map(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let base = cp.shade.xy + (pos.xy / SHADE_SIDE - 0.5) * cp.shade.z;
    let deep = cp.layer.y - cp.layer.x;
    let up = deep / f32(SHADE_STEPS);
    let foot = cp.shade.z / SHADE_SIDE;
    var od = 0.0;
    for (var i = 0; i < SHADE_STEPS; i++) {
        let h = (f32(i) + 0.5) * up;
        let w = vec3f(base + cp.shade_way.xy * h, cp.layer.x + h);
        let wc = weather_at(w, foot);
        if wc.c.x > 0.0 {
            od += cloud_in(w, wc, large_at(w, foot), SHADE, foot, 0.0).x;
        }
    }
    od *= up * length(vec3f(cp.shade_way.xy, 1.0)) * cp.layer.w;
    return vec4f(1.0 / (1.0 + SHADE_THICK * od), 0.0, 0.0, 1.0);
}

@fragment
fn fs_shade(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(scene_depth, vec2i(floor(pos.xy)), 0);
    let t = stored * cp.depth.x;
    let w = cp.eye.xyz + ray_at(pos.xy) * t;
    // For the sun map's bias alone, taken before any return.
    let n = cross(dpdx(w), dpdy(w));
    if stored >= cp.depth.y {
        return vec4f(1.0);
    }
    let at = clouds_over_at(cp.shade, cp.shade_way, w);
    let through = textureSampleLevel(shade_tex, edge_smp, at, 0.0).r;
    let lost = clouds_over_lost(cp.shade, cp.shade_way, w, at, through);
    if lost <= 0.0 {
        return vec4f(1.0);
    }
    // In the shade of the level itself there is no sun to take.
    let lit = xps_sun_shadow_at(t, w, n, 1.5, 0.0);
    return vec4f(mix(vec3f(1.0), SHADE_LEFT, lost * lit), 1.0);
}
