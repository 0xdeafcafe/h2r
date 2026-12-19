// Water (docs/engine/native-render/water.md, "The shader"): Halo 3's
// water shader (`rmw `, static_per_pixel) ported from its vertex and
// pixel microcode (docs/games/h3/notes/2026-12-06-water-shader-evidence.md),
// with the frame's reflections under the Reflections row. Preceded by
// family/view.wgsl (the view block, `h1_position`,
// `h1_w_depth`), the adapter's `water_light`, and the reflections'
// declarations (`shaders::psh::ssr::wgsl_water`), which read `xps_frag` and
// `xps.depth`. The adapter's WGSL also defines `water_dynamic` and
// `water_fog` (`water::Light`). The CPU copy of the maths is
// `water::reference`.

struct Look {
    // xy: array slope range. z: two flat normal maps instead of arrays.
    slope: vec4<f32>,
    // wave_displacement_array's transform: the main wave's coordinates.
    displ_xform: vec4<f32>,
    // wave_slope_array's transform, its offset scrolled: the aux wave's.
    slope_xform: vec4<f32>,
    // detail_slope_scale_x, _y, _z; detail_slope_steepness.
    detail: vec4<f32>,
    // displacement_range_x, _y, _z; wave_visual_damping_distance.
    displ_range: vec4<f32>,
    // wave_height, wave_height_aux, globalshape_infuence_depth,
    // minimal_wave_disturbance.
    waves: vec4<f32>,
    // choppiness_forward, _backward, _side; the main wave's slice (0..1).
    chop: vec4<f32>,
    // watercolor_coefficient, reflection_coefficient, sunspot_cut,
    // shadow_intensity_mark.
    colour: vec4<f32>,
    // refraction_texcoord_shift, water_murkiness,
    // refraction_extinct_distance, refraction_depth_dominant_ratio.
    refraction: vec4<f32>,
    // bankalpha_infuence_depth, fresnel_coefficient, the Fresnel
    // exponent; the aux wave's slice (0..1).
    bank: vec4<f32>,
    // water_diffuse; w the global shape (0 none, 1 painted, 2 depth).
    diffuse: vec4<f32>,
    foam_xform: vec4<f32>,
    foam_detail_xform: vec4<f32>,
    // foam_height, foam_pow; z the foam (0 none, 1 auto, 2 paint, 3
    // both); w the bank alpha (0 none, 1 depth, 2 painted: the colour map's alpha).
    foam: vec4<f32>,
    // x the exposure; y the reflections (0 retail, 1 planar, 2 full);
    // z refraction on; w reflection on.
    modes: vec4<f32>,
    // water_color_pure; w 1 when the colour map draws (on a painted
    // reflection: the mask's colour multiplies the scene behind).
    pure: vec4<f32>,
    // The camera's world position.
    eye: vec4<f32>,
    // x the colour map's curve, y the foam maps' (0 linear, 1 gamma 2,
    // 2 sRGB); z 1 when the eye is under water (`water::under`); w 1 when
    // the look takes no dynamic lights (`no_dynamic_lights`).
    curves: vec4<f32>,
    // The underwater fog colour (linear, unexposed); w its murkiness.
    under: vec4<f32>,
    // The slope layers' weights (`water_pack::param::LAYER`), then each
    // layer's transform, its offset scrolled.
    layer_w: vec4<f32>,
    layers: array<vec4<f32>, 4>,
    // x 1 for cube or live probe instead of a scheduled mirror.
    // y is the slope map mip bias, z enables continuous river reflections.
    // w 1 and 2 enable local reflections. Only 2 has surf.
    // 3 continues the open sea behind all occupied depth.
    reflect: vec4<f32>,
    facing: vec4<f32>,
    grazing: vec4<f32>,
    // The live atmosphere's multipliers for baked data only.
    ambient: vec4<f32>,
    horizon: vec4<f32>,
    direct: vec4<f32>,
};

@group(1) @binding(0) var<uniform> look: Look;
@group(1) @binding(1) var displacement_array: texture_2d_array<f32>;
@group(1) @binding(2) var slope_array: texture_2d_array<f32>;
@group(1) @binding(3) var shape_map: texture_2d<f32>;
@group(1) @binding(4) var watercolor_map: texture_2d<f32>;
@group(1) @binding(5) var environment: texture_cube<f32>;
@group(1) @binding(6) var foam_map: texture_2d<f32>;
@group(1) @binding(7) var foam_detail_map: texture_2d<f32>;
@group(1) @binding(8) var wrap: sampler;
@group(1) @binding(9) var clamped_map: sampler;
@group(3) @binding(0) var scene_colour: texture_2d<f32>;
@group(3) @binding(1) var scene_depth: texture_depth_2d;

// The ripples (`water::ripple`, docs/engine/native-render/water.md,
// "Ripples"): the window block (eye x, y, 1 over the radius, 1 while a ripple
// is live) and the buffer the step pass makes (height, slope along u,
// slope along v, window weight, each biased 0.5). Every read is behind
// `ripple_on`: with none live the water is as it was without them.
@group(0) @binding(2) var<uniform> ripple_window: vec4<f32>;
@group(0) @binding(3) var ripple_slope: texture_2d<f32>;
@group(0) @binding(4) var ripple_sampler: sampler;
// `ripple::SLOPE_GAIN` and `ripple::DISPLACEMENT`.
const RIPPLE_SLOPE_GAIN: f32 = 6.0;
const RIPPLE_DISPLACEMENT: f32 = 0.1;

fn ripple_on() -> bool {
    return ripple_window.w > 0.5;
}

// The reflections' reads (`shaders::psh::ssr`): the fragment's position and
// the view block's depth scale.
struct XpsShim {
    depth: vec4<f32>,
};
var<private> xps_frag: vec4<f32>;
var<private> xps: XpsShim;

const WATER_PI: f32 = 3.14159265;
// How far from a lake mirror's height a fragment reads it
// (`water::MIRROR_REACH`).
const WATER_MIRROR_REACH: f32 = 0.5;
// The art-directed Fresnel of Halo 3's water under Reflections Full
// (`shaders::psh::water_fresnel::{WATER_F0, WATER_K}`). Halo 2's pass keeps
// its ramp under every Reflections value.
const WATER_FULL_F0: f32 = 0.04;
const WATER_FULL_K: f32 = 2.0;
// Halo 2's pass (`refraction` option 2): the Fresnel ramp's alpha weighs
// the reflection, 0 looking straight down and 0.72 at grazing
// (docs/engine/native-render/post/graphics-options.md, pool stages); the
// ramp's shape between is linear in `1 - n.v` (**S**).
const WATER_H2_FRESNEL_MAX: f32 = 0.72;

// The atmosphere between the eye and a point, as the adapter's `water_fog`
// returns it: the colour is multiplied by the extinction, then the
// inscatter (unexposed) is added.
struct WaterFog {
    extinction: vec3<f32>,
    inscatter: vec3<f32>,
};

struct WaterLight {
    diffuse: vec3f,
    glint: vec3f,
    glint_ray: vec3f,
}

fn water_glint(light: vec3f, scale: vec3f) -> vec3f {
    let light_level = dot(light, vec3f(0.212656, 0.715158, 0.0721856));
    return pow(clamp(light_level - look.colour.w, 0.0, 1.0), 2.0) * scale;
}

fn water_baked(baked: vec3f, r: vec3f) -> WaterLight {
    return WaterLight(baked * look.ambient.rgb, water_glint(baked, look.direct.rgb), r);
}

struct VIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) tangent: vec3<f32>,
    @location(4) binormal: vec3<f32>,
    @location(5) lightmap: vec2<f32>,
    // The wave amplitude, the depth, the global shape's coordinates.
    @location(6) water: vec4<f32>,
};

struct V {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) lightmap: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) tangent: vec3<f32>,
    // The side axis: minus the binormal (the microcode's B').
    @location(4) side: vec3<f32>,
    @location(5) world: vec3<f32>,
    // sqrt(shape * wave_height), sqrt(shape * wave_height_aux), the
    // level of detail, the depth (o7).
    @location(6) shape: vec4<f32>,
    // The shape's coordinates, the rise times 10, the most it rises
    // times 10 (o8).
    @location(7) foam: vec4<f32>,
    // The atmosphere at the vertex (`water_fog`).
    @location(8) fog_extinction: vec3<f32>,
    @location(9) fog_inscatter: vec3<f32>,
    // Undisplaced coordinates. Apply the non-linear window after interpolation.
    @location(10) ripple_world: vec2<f32>,
    @location(11) visibility: f32,
};

struct Out {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn water_xform(uv: vec2<f32>, t: vec4<f32>) -> vec2<f32> {
    return uv * t.xy + t.zw;
}

// An array read at slice position `z` (0..1 through its slices, wrapping),
// the two nearest slices mixed (**S**: Xenos' filter across slices is not
// traced).
fn water_array(a: texture_2d_array<f32>, uv: vec2<f32>, z: f32, level: f32) -> vec4<f32> {
    let n = f32(textureNumLayers(a));
    let s = fract(z) * n;
    let lo = i32(floor(s)) % i32(n);
    let hi = (lo + 1) % i32(n);
    let f = fract(s);
    return mix(textureSampleLevel(a, wrap, uv, lo, level), textureSampleLevel(a, wrap, uv, hi, level), f);
}

// [`water_array`] in the fragment stage: filtered by the fragment's own
// footprint across the mips.
fn water_array_fs(a: texture_2d_array<f32>, uv: vec2<f32>, z: f32) -> vec4<f32> {
    let n = f32(textureNumLayers(a));
    let s = fract(z) * n;
    let lo = i32(floor(s)) % i32(n);
    let hi = (lo + 1) % i32(n);
    let bias = look.reflect.y;
    return mix(textureSampleBias(a, wrap, uv, lo, bias), textureSampleBias(a, wrap, uv, hi, bias), fract(s));
}

// A displacement fetch's three values (`reference::displacement_texel`).
fn water_displacement(uv: vec2<f32>, z: f32) -> vec3<f32> {
    let t = water_array(displacement_array, uv, z, 0.0).xyz;
    let r = look.displ_range.xyz;
    return vec3<f32>(t.y * r.y - 0.5 * r.y, t.x * r.x - 0.5 * r.x, t.z * r.z - 0.5 * r.z);
}

// The vertex stage uses the height factor and choppiness independently
// of the pixel stage's painted foam.
fn water_shape(uv: vec2<f32>, depth: f32) -> vec2<f32> {
    if (look.diffuse.w > 1.5) {
        return vec2<f32>(clamp(depth / max(look.waves.z, 1e-6), 0.0, 1.0), 1.0);
    }
    if (look.diffuse.w > 0.5) {
        return textureSampleLevel(shape_map, clamped_map, uv, 0.0).xy;
    }
    return vec2<f32>(1.0);
}

@vertex
fn vs_main(i: VIn) -> V {
    var out: V;
    let t = normalize(i.tangent);
    let side = -normalize(i.binormal);
    let n = normalize(cross(t, side));
    let shape = water_shape(i.water.zw, i.water.y);
    var d = vec3<f32>(0.0);
    var top = 0.0;
    let area = abs(look.displ_xform.x * look.displ_xform.y);
    if (look.slope.z == 0.0 && area > 0.0) {
        let main = water_displacement(water_xform(i.uv, look.displ_xform), look.chop.w);
        let aux = water_displacement(water_xform(i.uv, look.slope_xform), look.bank.w);
        let k = i.water.x / sqrt(area);
        d = (main * look.waves.x + aux * look.waves.y) * k;
        // o8.w is the crest bound before the bank damps the actual rise.
        top = 0.5 * k * look.displ_range.z * (look.waves.x + look.waves.y);
    }
    var forward = d.x * select(look.chop.x, look.chop.y, d.x >= 0.0) * shape.y;
    var across = d.y * look.chop.z * shape.y;
    let up = d.z * shape.x;
    var p = i.position + n * up + side * across + t * forward;
    // A live ripple lifts the surface along its normal, less on the bank,
    // and calms the chop (`ripple::DISPLACEMENT`).
    if (ripple_on()) {
        let r = textureSampleLevel(ripple_slope, ripple_sampler, ripple_uv(i.position.xy, ripple_window), 0.0);
        let h = 2.0 * r.x - 1.0;
        let calm = 1.0 / (1.0 + 3.0 * abs(h));
        forward = forward * calm;
        across = across * calm;
        let bank = clamp(i.water.y / max(look.bank.x, 1e-6), 0.0, 1.0);
        p = i.position + n * (up + RIPPLE_DISPLACEMENT * h * min(10.0 * bank + 0.1, 1.0)) + side * across + t * forward;
    }
    let distance = length(i.position - look.eye.xyz);
    out.position = h1_position(p);
    out.visibility = water_vertex_shadow(out.position.w, p, n);
    out.uv = i.uv;
    out.lightmap = i.lightmap;
    out.normal = n;
    out.tangent = t;
    out.side = side;
    out.world = p;
    out.shape = vec4<f32>(
        sqrt(max(shape.x * look.waves.x, 0.0)),
        sqrt(max(shape.x * look.waves.y, 0.0)),
        max(distance / max(look.displ_range.w, 1e-6), 1.0),
        i.water.y,
    );
    out.foam = vec4<f32>(i.water.zw, up * 10.0, top * 10.0);
    let fog = water_fog(p, look.eye.xyz);
    out.fog_extinction = fog.extinction;
    out.fog_inscatter = fog.inscatter;
    out.ripple_world = i.position.xy;
    if (look.reflect.w > 2.5) {
        // A ray to the sea one eye-height away projects identically at
        // every altitude. Keep the 4096:1 rim within a pixel of the
        // horizon and retain the true sea intersection for light and UVs.
        let height = look.eye.z - i.position.z;
        let ray = vec3f(i.position.xy, -1.0);
        out.position = h1_position(look.eye.xyz + ray);
        out.position.z = 0.5 * out.position.w;
        if (height <= 0.0 || frame.clip.x < 0.0) {
            out.position = vec4f(0.0, 0.0, -1.0, 1.0);
        }
        out.world = look.eye.xyz + height * ray;
        out.ripple_world = out.world.xy;
        out.uv = 0.5 * vec2f(out.world.x, out.world.y + 0.15 * out.world.x);
        out.shape.z = 1.0;
    }
    return out;
}

// A slope fetch: the biased texel back to 0..1 (`level_packs::water_pack::map::SLOPE`),
// then to the signed slope by the ranges.
fn water_slope(uv: vec2<f32>, z: f32) -> vec2<f32> {
    let b = water_array_fs(slope_array, uv, z).xy;
    let s = (b * 255.0 - 128.0) / 127.0;
    return s * look.slope.xy - 0.5 * look.slope.xy;
}

// Both XY normals are limited to the unit disk independently. Only the
// base supplies Z. Reconstruct the tangent slope before ripple interaction.
fn paired_slope(uv: vec2<f32>) -> vec2<f32> {
    let base = textureSample(displacement_array, wrap, water_xform(uv, look.displ_xform), 0).xy * 2.0 - vec2<f32>(1.0);
    let detail = textureSample(slope_array, wrap, water_xform(uv, look.slope_xform), 0).xy * 2.0 - vec2<f32>(1.0);
    let b2 = dot(base, base);
    let z = sqrt(1.0 - min(1.0, b2));
    let xy = base * inverseSqrt(max(1.0, b2)) + detail * inverseSqrt(max(1.0, dot(detail, detail)));
    return xy / max(z, 0.01);
}

fn water_degamma(c: vec3<f32>, curve: f32) -> vec3<f32> {
    if (curve > 1.5) {
        return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
    }
    if (curve > 0.5) {
        return c * c;
    }
    return c;
}

// The screen's value back to the exposed one (`reference::from_screen`).
fn water_from_screen(s: vec3<f32>) -> vec3<f32> {
    let c = clamp(s * s, vec3<f32>(0.0), vec3<f32>(1.0));
    return 2.0 * cos(acos(-c) / 3.0 - 2.0 * WATER_PI / 3.0);
}

// To the screen as Halo 3's level families take it (`h3_to_screen`):
// clamped, the tone curve, gamma 2.
fn water_to_screen(x: vec3<f32>) -> vec3<f32> {
    let c = clamp(x, vec3<f32>(0.0), vec3<f32>(1.0));
    return sqrt(c * (1.5 - 0.5 * c * c));
}

// The scene's depth under pixel `p` over the fragment's: past 1 the scene
// is behind the water along the ray.
fn water_depth_ratio(p: vec2<f32>, frag_w: f32) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_depth, 0));
    let at = clamp(vec2<i32>(floor(p)), vec2<i32>(0), size - 1);
    return textureLoad(scene_depth, at, 0) * frame.depth.x / max(frag_w, 1e-6);
}

// Unlike the frame's optional SSR targets, the refraction copies contain
// everything drawn up to this water pass even with retail reflections.
// Project one world unit of the reflected ray into homogeneous pixels
// using the same view as h1_position. Advance in world units so near-bank
// detail gets the first samples even at a grazing angle.
fn water_scene_hit(r: vec3f, size: vec2f, w: f32) -> vec4f {
    let miss = vec4f(0.0);
    if (r.z <= 0.0) { return miss; }
    let scale = size / frame.viewport.xy;
    let centre = (frame.c11.xy - vec2f(frame.viewport.w, frame.clip.w)) * scale;
    let half_view = frame.c10.xy * scale;
    let lower = max(vec2f(0.0), centre - abs(half_view));
    let upper = min(size, centre + abs(half_view));
    let dw = dot(frame.c3.xyz, r);
    let xy = vec2f(dot(frame.c0.xyz, r), dot(frame.c1.xyz, r));
    let delta = vec3f(xy * half_view + centre * dw, dw);
    let origin = vec3f(xps_frag.xy * w, w);
    var lo = 0.0;
    var hi = 0.16;
    for (var i = 0; i < 12; i++) {
        let p = origin + hi * delta;
        if (p.z <= max(frame.clip.x, 0.0) || p.z >= frame.clip.y) { return miss; }
        let pixel = p.xy / p.z;
        if (any(pixel < lower) || any(pixel >= upper)) { return miss; }
        let z = textureLoad(scene_depth, vec2i(pixel), 0) * frame.depth.x;
        if (p.z > z) {
            // Refine the first crossing. A large remaining gap means the
            // ray went behind a foreground silhouette, not into that object.
            var hit = pixel;
            var gap = p.z - z;
            for (var j = 0; j < 4; j++) {
                let t = (lo + hi) * 0.5;
                let q = origin + t * delta;
                let sample_at = q.xy / q.z;
                let behind = q.z - textureLoad(scene_depth, vec2i(sample_at), 0) * frame.depth.x;
                if (behind > 0.0) {
                    hi = t;
                    hit = sample_at;
                    gap = behind;
                } else {
                    lo = t;
                }
            }
            let tolerance = (0.08 + 0.04 * hi) * length(frame.c3.xyz);
            let edge = min(hit - lower, upper - hit);
            let confidence = (1.0 - smoothstep(0.5, 1.0, gap / max(tolerance, 1e-6)))
                * smoothstep(0.0, 0.04, min(edge.x, edge.y) / min(size.x, size.y))
                * (1.0 - smoothstep(28.0, 39.0, hi)) * smoothstep(0.0, 0.06, r.z);
            return vec4f(textureLoad(scene_colour, vec2i(hit), 0).rgb, confidence);
        }
        lo = hi;
        hi *= 1.65;
    }
    return miss;
}

// Fade to the river's own reflection before leaving the mirror's
// scissored extent. If two heights overlap, fade out at their midpoint
// too, where xps_ssr_water_mirror changes its nearest target.
fn river_mirror_weight(z: f32, lake: vec4f) -> f32 {
    if (lake.z < 0.5) { return 0.0; }
    let a = abs(z - lake.x);
    let b = select(WATER_MIRROR_REACH, abs(z - lake.y), lake.z > 1.5);
    let reach = min(WATER_MIRROR_REACH, max(a, b));
    return 1.0 - smoothstep(0.0, max(reach, 1e-6), min(a, b));
}

fn river_reflection(z: f32, r: vec3f, view: vec3f, size: vec2f, distance: f32,
                    sky: vec3f, sun: vec3f, probe: vec3f) -> vec3f {
    let weight = river_mirror_weight(z, xps_ssr.lake);
    var colour = vec3f(0.0);
    if (weight < 1.0) {
        // The static sky and sun already include the reflection coefficient.
        // Live samples enter the same linear space before the blend.
        colour = select(sky, water_from_screen(probe) * look.colour.y, xps_ssr.eye.w > 0.5) + sun;
        if (look.modes.y > 1.5) {
            let hit = xps_ssr_trace(r);
            colour = mix(colour, water_from_screen(hit.rgb) * look.colour.y, hit.a);
        }
    }
    if (weight > 0.0) {
        // Retain the filtered mirror's tap spread but cancel its extra
        // distant lean. The original, distance-damped ripples still move.
        let flat_ray = reflect(-view, vec3f(0.0, 0.0, 1.0));
        let rough = smoothstep(6.0, 36.0, distance);
        let ray = mix(flat_ray, r, 0.5 / (0.5 + 0.35 * rough));
        let mirror = xps_ssr_water_mirror(ray, size, distance);
        colour = mix(colour, water_from_screen(mirror) * look.colour.y, weight);
    }
    return colour;
}

@fragment
fn fs_main(v: V) -> Out {
    xps_frag = v.position;
    xps.depth = frame.depth;
    // Water draws with LessEqual against the game's forward W-buffer.
    // The continuation may only fill still-clear pixels, including after
    // the real ocean has already written its own depth in this pass.
    let backdrop = look.reflect.w > 2.5;
    let depth = select(h1_w_depth(v.position), 1.0, backdrop);
    // The ripples' slope and weight (neutral: none live).
    var rip = vec4<f32>(0.5, 0.5, 0.5, 0.0);
    let ripple_live = ripple_on() && !backdrop;
    if (ripple_live) {
        let contact_uv = ripple_uv(v.ripple_world, ripple_window);
        rip = textureSampleLevel(ripple_slope, ripple_sampler, contact_uv, 0.0);
    }
    // The buffer's v slope is the frame's x, its u slope the frame's y.
    let rip_slope = vec2<f32>((rip.z - 0.5) * RIPPLE_SLOPE_GAIN, (rip.y - 0.5) * RIPPLE_SLOPE_GAIN);
    let coast = look.reflect.w > 1.5;
    let to_eye = look.eye.xyz - v.world;
    let distance = length(to_eye);
    let view = to_eye / max(distance, 1e-6);
    var slope: vec2<f32>;
    var bent: vec2<f32>;
    if (look.slope.z != 0.0) {
        let xy = paired_slope(v.uv);
        // Distance attenuates only the normal used for lighting. The
        // refraction offset takes the full slope and the ripple gain.
        slope = xy / max(v.shape.z, 1.0) + rip_slope;
        bent = (xy + rip_slope) * clamp(1.0 + rip_slope.x + rip_slope.y, 0.3, 2.1);
    } else {
        var lod = max(v.shape.z, 1.0);
        if (ripple_live) {
            // The divisor's floor of 1 becomes 1 + sx + sy, 0.3 to 2.1.
            let floor_k = clamp(1.0 + rip_slope.x + rip_slope.y, 0.3, 2.1);
            lod = max(distance / max(look.displ_range.w, 1e-6), floor_k);
        }
        // The three slopes: the main wave, the aux, the detail (the main's
        // coordinates and slice scaled).
        let main = water_slope(water_xform(v.uv, look.displ_xform), look.chop.w);
        // The last ocean triangles span hundreds of metres. Interpolated
        // UVs alone turn the horizon into straight columns of highlights.
        // Bend the two wind fields independently on both sides of the seam.
        var wind = v.uv;
        var crosswind = v.uv;
        if (coast) {
            let p = v.ripple_world;
            let drift = sin(vec2f(dot(p, vec2f(0.137, 0.213)), dot(p, vec2f(-0.174, 0.092))));
            wind += drift * vec2f(0.52, 0.61);
            crosswind = vec2f(dot(v.uv, vec2f(0.8, 0.6)), dot(v.uv, vec2f(-0.6, 0.8))) - drift.yx * 0.39;
            // Use the fragment distance on those large triangles. Preserve
            // the independent, local contact slopes under the wheels.
            lod = max(lod, distance / 30.0);
        }
        let aux = water_slope(water_xform(wind, look.slope_xform), look.bank.w);
        let detail_xform = vec4<f32>(look.displ_xform.xy * look.detail.xy, look.displ_xform.zw);
        let detail = water_slope(water_xform(v.uv, detail_xform), look.chop.w * look.detail.z);
        let hk = v.shape.x;
        let hak = v.shape.y;
        // The slope layers, each only where it has weight.
        var layered = vec2<f32>(0.0);
        if (look.layer_w.x != 0.0) {
            var layer = water_slope(water_xform(crosswind, look.layers[0]), look.bank.w);
            if (coast) {
                layer = vec2f(0.8 * layer.x - 0.6 * layer.y, 0.6 * layer.x + 0.8 * layer.y);
            }
            layered = layered + layer * look.layer_w.x;
        }
        if (look.layer_w.y != 0.0) {
            layered = layered + water_slope(water_xform(v.uv, look.layers[1]), look.bank.w) * look.layer_w.y;
        }
        if (look.layer_w.z != 0.0) {
            layered = layered + water_slope(water_xform(v.uv, look.layers[2]), look.bank.w) * look.layer_w.z;
        }
        if (look.layer_w.w != 0.0) {
            layered = layered + water_slope(water_xform(v.uv, look.layers[3]), look.bank.w) * look.layer_w.w;
        }
        let rest = aux * hak + detail * look.detail.w + layered;
        var waves = (rest + main * hk) / lod;
        if (coast) {
            // At grazing angles even a small change in wind slope flips
            // the reflected ray across the bright horizon. Soften only
            // that slope, before adding footsteps, impacts and wakes.
            waves *= mix(0.55, 1.0, smoothstep(0.04, 0.38, abs(view.z)));
        }
        slope = waves + rip_slope;
        bent = (rest + main * max(hk, look.waves.w)) / lod + rip_slope;
    }
    let nt = normalize(vec3<f32>(slope, 1.0));
    let n = normalize(nt.z * normalize(v.normal) + nt.y * normalize(v.side) + nt.x * normalize(v.tangent));
    let exposure = look.modes.x;
    let r = reflect(-view, n);
    let lighting = water_light(v, n, r);
    let light = lighting.diffuse;

    // The scene behind, bent by the slope.
    let frag_w = 1.0 / v.position.w;
    let ratio0 = water_depth_ratio(v.position.xy, frag_w);
    let thick0 = distance * max(ratio0 - 1.0, 0.0);
    let size = vec2<f32>(textureDimensions(scene_colour, 0));
    // Option 2 is Halo 2's `texbem`: the bump's offset as it is, with no
    // thickness or distance term. Option 1 scales it as Halo 3's does.
    let refr_on = look.modes.z > 0.5;
    let refr_fixed = look.modes.z > 1.5;
    var shift_scale = clamp(thick0 * 3.0, 0.0, 1.0) * clamp(2.0 / max(distance, 1e-6), 0.0, 1.0);
    if (refr_fixed) {
        shift_scale = 1.0;
    }
    let painted_reflection = max(look.facing.a, look.grazing.a) > 0.0;
    let shift = look.refraction.x * bent * shift_scale * select(0.0, 1.0, refr_on);
    var at = v.position.xy + vec2<f32>(shift.x, -shift.y) * size;
    var ratio = water_depth_ratio(at, frag_w);
    if (ratio < 1.0) {
        at = v.position.xy;
        ratio = ratio0;
    }
    let size_i = vec2<i32>(size);
    let scene_at = textureLoad(scene_colour, clamp(vec2<i32>(floor(at)), vec2<i32>(0), size_i - 1), 0).rgb;
    let scene_here = textureLoad(scene_colour, clamp(vec2<i32>(floor(v.position.xy)), vec2<i32>(0), size_i - 1), 0).rgb;
    let scene = water_from_screen(scene_at);
    let behind = water_from_screen(scene_here);
    let ray = distance * max(ratio - 1.0, 0.0);
    let dz = abs(to_eye.z) * max(ratio - 1.0, 0.0);
    var clear = exp(-look.refraction.y * mix(ray, dz, look.refraction.w)) * clamp(1.0 - distance / max(look.refraction.z, 1e-6), 0.0, 1.0);
    if (refr_fixed) {
        // Halo 2's pass shows the scene behind whole: no extinction.
        clear = 1.0;
    }
    if (backdrop) {
        clear = 0.0;
    } else if (coast) {
        // The ocean mesh carries sand visibility in its first colour
        // coordinate. Preserve near-field refraction around feet and wheels.
        clear *= mix(1.0, v.foam.x, smoothstep(8.0, 40.0, distance));
    }
    var colour = look.pure.rgb;
    if (look.pure.w > 0.5) {
        colour = water_degamma(textureSample(watercolor_map, clamped_map, v.foam.xy).rgb, look.curves.x);
    }
    let water_body = colour * look.colour.x * light * exposure;
    let refraction = mix(water_body, scene, clear * select(0.0, 1.0, refr_on));

    // The reflection: the cube, its alpha's sun spot where the surface is
    // lit; under Planar and Full the frame's own reflection in place of
    // the cube's sky.
    let cube = textureSampleLevel(environment, clamped_map, r, 0.0);
    let cube_rgb = water_degamma(cube.rgb, 1.0) * look.colour.y * exposure;
    let sky = cube_rgb * min(cube.a, look.colour.z) * look.horizon.rgb;
    var spot = cube;
    var spot_rgb = cube_rgb;
    if (any(lighting.glint > vec3f(0.0)) && any(lighting.glint_ray != r)) {
        // Rotate only the alpha sun spot. The environment stays in place.
        spot = textureSampleLevel(environment, clamped_map, lighting.glint_ray, 0.0);
        spot_rgb = water_degamma(spot.rgb, 1.0) * look.colour.y * exposure;
    }
    let sun = spot_rgb * clamp(spot.a - look.colour.z, 0.0, 1.0) * lighting.glint;
    let local_scene = look.reflect.w > 0.5;
    // On generated sheets the depth ray below supplies nearby geometry.
    // The probe supplies distant scenery, so always use its sky direction
    // (cube faces invert Z). Projecting onto the room sphere would read
    // the bed just inside its radius, then jump to sky just outside.
    var probe_dir = vec3f(r.xy, -r.z);
    if (!local_scene) {
        probe_dir = xps_ssr_probe_dir(r);
    }
    // At driver height the next wave hides the horizon on back-facing
    // slopes. Fade through that narrow band into the lit water body.
    // Clamping every submerged ray to the sky alone produces white sheets.
    var sky_visibility = 1.0;
    var probe_lod = 0.0;
    if (coast && view.z > 0.0) {
        // Beyond the local depth march the damped waves resolve a whole
        // cliff in just a few rows of the 128-square probe. Widen the
        // reflection gradually over the crossing. By the time the filter
        // includes mip 2, stay half a texel above its horizon (1/32).
        probe_lod = 1.65 * smoothstep(40.0, 160.0, distance);
        let horizon = mix(0.015, 0.032, min(1.0, probe_lod));
        probe_dir.z = -max(horizon, r.z);
        sky_visibility = smoothstep(-0.075, 0.115, r.z);
    }
    let probe = textureSampleLevel(xps_ssr_probe, xps_ssr_probe_samp, probe_dir, probe_lod);
    var reflection = sky + sun;
    let river = look.reflect.z > 0.5 || local_scene;
    if (local_scene) {
        let live = look.modes.y > 0.5 && xps_ssr.eye.w > 0.5;
        reflection = select(sky, water_from_screen(probe.rgb) * look.colour.y, live) + sun;
        reflection = mix(water_body, reflection, sky_visibility);
        if (ratio0 >= 1.0 && view.z > 0.0 && !backdrop) {
            let hit = water_scene_hit(r, size, frag_w);
            reflection = mix(reflection, water_from_screen(hit.rgb) * look.colour.y, hit.a);
        }
    } else if (river && look.modes.y > 0.5) {
        reflection = river_reflection(v.world.z, r, view, size, distance, sky, sun, probe.rgb);
    } else if (look.modes.y > 0.5) {
        var base = water_to_screen(sky);
        if (xps_ssr.eye.w > 0.5) {
            base = probe.rgb;
        }
        let lake = xps_ssr.lake;
        let cube_only = look.reflect.x > 0.5;
        let near = !cube_only && ((lake.z > 0.5 && abs(v.world.z - lake.x) < WATER_MIRROR_REACH) || (lake.z > 1.5 && abs(v.world.z - lake.y) < WATER_MIRROR_REACH));
        var got = vec3<f32>(0.0);
        // The cube's sun spot is the sun's own glint on a surface that
        // shows only the cube; a fetch that read the frame (the mirror, a
        // march's hit) already holds the lit scene, and adding the spot
        // to it counts the sun twice.
        var sun_gain = 1.0;
        if (near) {
            // Map the scene pixel into the mirror and read it
            // filtered, with no march (whose binary hit outlines follow its
            // step count) and no glass boost (`psh::ssr::WGSL_WATER_MIRROR`).
            got = xps_ssr_water_mirror(r, size, distance);
            sun_gain = 0.0;
        } else if (cube_only) {
            // The cube, or the live probe where the frame has one.
            got = base;
        } else {
            let h = xps_ssr_trace(r);
            got = mix(base, h.rgb, h.a);
            sun_gain = 1.0 - h.a;
        }
        reflection = water_from_screen(got) + sun * sun_gain;
    }
    reflection = reflection * look.modes.w;

    // On fixed-offset pools and rivers, ripples deflect the image while
    // the surface's own normal controls the amount reflected.
    let fresnel_normal = select(n, normalize(v.normal), refr_fixed || river);
    let nv_fresnel = clamp(dot(fresnel_normal, view), 0.0, 1.0);
    var fresnel = look.bank.y + (1.0 - look.bank.y) * pow(1.0 - nv_fresnel, look.bank.z);
    if (refr_fixed) {
        fresnel = WATER_H2_FRESNEL_MAX * (1.0 - nv_fresnel);
    } else if (look.modes.y > 1.5 && !river) {
        fresnel = WATER_FULL_F0 + (1.0 - WATER_FULL_F0) * pow(1.0 - nv_fresnel, WATER_FULL_K);
    }
    let diffuse = clamp(n.z, 0.0, 1.0) * look.diffuse.rgb * light * exposure;
    var bank = 1.0;
    // A painted reflection's mask: its colour for the scene behind, its
    // alpha the coverage.
    var mask = vec4<f32>(1.0);
    if (look.foam.w > 1.5) {
        let mask_uv = select(v.foam.xy, v.uv, painted_reflection);
        mask = textureSample(watercolor_map, clamped_map, mask_uv);
        bank = mask.a;
    } else if (look.foam.w > 0.5) {
        bank = clamp(v.shape.w / max(look.bank.x, 1e-6), 0.0, 1.0);
    }

    // Foam: by wave height, painted, or the larger.
    let foam_t = textureSample(foam_map, wrap, water_xform(v.uv, look.foam_xform));
    let foam_d = textureSample(foam_detail_map, wrap, water_xform(v.uv, look.foam_detail_xform));
    // Saturate before taking the reciprocal. A negative range would
    // invert the ramp and cover shallow triangles with foam at rest.
    let span = clamp(v.foam.w - look.foam.x, 0.0, 1.0);
    var height_foam = 0.0;
    if (span > 0.0 && (look.foam.z == 1.0 || look.foam.z == 3.0)) {
        height_foam = pow(clamp((v.foam.z - look.foam.x) / span, 0.0, 1.0), look.foam.y);
    }
    let painted = textureSample(shape_map, clamped_map, v.foam.xy).b;
    var amount = 0.0;
    if (look.foam.z > 2.5) {
        amount = max(height_foam, painted);
    } else if (look.foam.z > 1.5) {
        amount = painted;
    } else if (look.foam.z > 0.5) {
        amount = height_foam;
    }
    // A ripple's window weight raises the foam.
    var froth = rip.w;
    if (local_scene && ripple_live) {
        // A generated sheet has no painted foam. Let the moving crests
        // break through its envelope instead of painting a solid disc.
        let crest = smoothstep(0.50, 0.545, rip.x);
        froth *= 0.08 + 0.57 * crest;
    }
    // Measure the film above the bed at the unbent pixel. A grazing ray
    // may hit a distant bank, so restore the usual reflection there.
    let depth_here = select(thick0 * max(view.z, 0.0), 1.0, backdrop);
    // At a distance the W-buffer can place the top of the driveable
    // shelf in the thin film band. Only the terrain reaches that band.
    // The second colour coordinate measures distance inside the beaches.
    let shore = select(1.0, smoothstep(0.0, 1.5, v.foam.y), coast);
    let visible = shore * smoothstep(0.035, 0.16, view.z);
    if (local_scene) {
        let film = smoothstep(0.0, select(0.065, 0.045, coast), depth_here);
        bank *= mix(1.0, film, visible);
    }
    if (coast) {
        // Break the line with the two live wave layers. Ignore the wake
        // slope and stop short of the entire 0.125-unit drive shelf.
        let swell = dot(bent - rip_slope, vec2f(0.65, 0.76));
        let wash = smoothstep(0.012, 0.04, depth_here) * (1.0 - smoothstep(0.04, 0.105, depth_here));
        let crest = smoothstep(-0.02, 0.065, swell);
        amount = max(amount, 0.21 * visible * wash * crest);
    }
    amount = clamp(max(amount, froth), 0.0, 1.0);
    amount = clamp(amount * foam_t.a * foam_d.a, 0.0, 1.0);
    let foam = water_degamma(foam_t.rgb, look.curves.y) * water_degamma(foam_d.rgb, look.curves.y) * light * exposure;

    // A painted reflection is Halo 1's masked `swat` (`reference::painted`,
    // docs/engine/native-render/water.md, "Painted reflection"): the mask's
    // colour multiplies the undistorted scene behind where the look says
    // so, then the reflection is added to it, weighed by the ramp's
    // opacity and the mask's alpha (`DESTALPHA`, `ONE`): never drawn over
    // it. The tint mixes the reflection between its eighth power and
    // itself. The surface normal drives the ramp while the ripples bend
    // the cube; all of it in the original screen colour space.
    if (painted_reflection) {
        let facing = clamp(dot(normalize(v.normal), view), 0.0, 1.0);
        let ramp = mix(look.grazing, look.facing, facing);
        // Cube texels and the live probe are already display colours.
        // Applying the HDR tone curve again bleaches the horizon.
        let live = look.modes.y > 0.5 && xps_ssr.eye.w > 0.5;
        let seen = clamp(select(cube.rgb * look.horizon.rgb, probe.rgb, live), vec3<f32>(0.0), vec3<f32>(1.0));
        let seen2 = seen * seen;
        let seen4 = seen2 * seen2;
        let reflected = mix(seen4 * seen4, seen, ramp.rgb);
        let coverage = clamp(bank * ramp.a * look.modes.w, 0.0, 1.0);
        var beneath = scene_here;
        if (look.pure.w > 0.5) {
            beneath = scene_here * mask.rgb;
        }
        // The Xbox's blend saturates at 1; a brighter scene keeps its own.
        let over = min(beneath + reflected * coverage, max(beneath, vec3<f32>(1.0)));
        return Out(vec4<f32>(mix(over, water_to_screen(foam), amount), 1.0), depth);
    }
    let water = mix(refraction, reflection, fresnel) + diffuse;
    let banked = mix(behind, water, bank);
    let lit = mix(banked, foam, amount);
    // The atmosphere last (`reference::fogged`), then the dynamic lights on
    // the water's own colour where it is the surface drawn
    // (`reference::lit_by`, `reference::with_lamps`).
    var lamps = vec3<f32>(0.0);
    if (look.curves.w < 0.5) {
        lamps = colour * look.colour.x * water_dynamic(v.world, n);
    }
    var fogged = lit * v.fog_extinction + v.fog_inscatter * exposure + lamps * (bank * (1.0 - amount));
    if (backdrop) {
        // Start the haze at the actual far cut in view depth. The last
        // ordinary sea row and the first distant one share the same light.
        let w = dot(v.world - look.eye.xyz, frame.c3.xyz);
        let haze = 1.0 - smoothstep(0.0, 1.0, frame.clip.y / max(w, 1e-6));
        fogged = mix(fogged, look.horizon.rgb * exposure, haze);
    }
    // The surface seen from below (`b103`, `water::under::fogged`): the
    // underwater fog, half the colour left at no distance.
    if (look.curves.z > 0.5) {
        let under_fog = look.under.rgb * exposure;
        fogged = under_fog + 0.5 * exp(-look.under.w * distance) * (fogged - under_fog);
    }
    return Out(vec4<f32>(water_to_screen(fogged), 1.0), depth);
}
