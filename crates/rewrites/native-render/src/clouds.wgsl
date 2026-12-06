// Clouds (docs/rewrites/native-render/post/clouds.md): a raymarched layer
// of volumetric cloud over the scene's colour, appended to
// `clouds_noise.wgsl`. Three passes:
//
//   fs_march      quarter of the pixels (half width, half height): each
//                 texel marches the view ray through the layer's slab, to
//                 the farthest surface of its 2x2 footprint, and writes
//                 the light scattered towards the eye (rgb) with the
//                 transmittance left (a), and the view depth of the cloud's
//                 front (a second target).
//   fs_resolve    the same size: the march blended with last frame's
//                 result reprojected through its camera, clamped to the
//                 march's 3x3 neighbourhood. Writes the history.
//   fs_composite  full size, over the scene: the history upsampled, and
//                 zero where the pixel's surface is in front of the cloud.
//                 The blend state does scene * a + rgb.
//
// Lengths are world units; `t` along a ray is view depth (the ray's
// direction has a unit component along the camera's forward), so it
// compares with the W-buffer's depth * far directly.

struct Params {
    eye: vec4f,       // camera position; the detail's curl
    ray0: vec4f,      // the ray through ndc (0, 0), unit along forward; the stretch along the wind
    ray_x: vec4f,     // the ray's change per ndc x; the wind's direction, radians
    ray_y: vec4f,     // the ray's change per ndc y; the style, 0 cumulus to 1 wispy
    rect: vec4f,      // the view in scene texels: x, y, width, height
    sizes: vec4f,     // march target width, height; scene width, height
    depth: vec4f,     // far, sky depth, max distance, frame
    layer: vec4f,     // base z, top z, coverage, extinction per unit
    scale: vec4f,     // 1 / shape size, 1 / detail size, 1 / weather size, detail
    wind: vec4f,      // wind offset x, y; history weight, history valid
    sun: vec4f,       // to-sun unit vector; sine of the horizon fade's elevation
    sun_light: vec4f, // the sun's light on the clouds; the layer's cloud type
    ambient: vec4f,   // the sky's light on the clouds; its share at a cloud's base
    march: vec4f,     // scene texels a march texel spans a side (1 or 2), transmittance floor, longest fine step
    prev: mat4x4f,    // last frame's world-to-clip for this eye
};

@group(0) @binding(0) var<uniform> cp: Params;
@group(0) @binding(1) var tile_smp: sampler;
@group(0) @binding(2) var edge_smp: sampler;
@group(0) @binding(3) var shape_tex: texture_3d<f32>;
@group(0) @binding(4) var detail_tex: texture_3d<f32>;
@group(0) @binding(5) var weather_tex: texture_2d<f32>;
@group(0) @binding(6) var scene_depth: texture_depth_2d;
// The resolve and the composite only.
@group(1) @binding(0) var tex_a: texture_2d<f32>;
@group(1) @binding(1) var tex_b: texture_2d<f32>;
@group(1) @binding(2) var dist_tex: texture_2d<f32>;

// Fine steps across the march's span; an empty-space step is COARSE of
// them; at most MAX_STEPS samples a ray; a fine step is also at most
// `cp.march.z` world units (a thin layer gets several across it), unless
// that would need more than MAX_STEPS over the span; EMPTY_RUN fine steps
// without cloud go back to coarse ones.
const STEPS: i32 = 64;
const COARSE: f32 = 3.0;
const MAX_STEPS: i32 = 160;
const EMPTY_RUN: i32 = 6;
const LIGHT_STEPS: i32 = 5;
// The share of the extinction the sun's light march counts: light scattered
// forward inside a cloud keeps going, so a cloud's sunlit side stays bright.
const LIGHT_DENSITY: f32 = 0.35;
const PI: f32 = 3.14159265;
const FAR: f32 = 1e30;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let v = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(v[i], 0.0, 1.0);
}

// ---------------------------------------------------------------- lighting
// `clouds::light` holds the same on the CPU, under test.

fn beer(d: f32) -> f32 {
    return exp(-d);
}

fn powder(d: f32) -> f32 {
    return 1.0 - exp(-2.0 * d);
}

// The sun's light reaching a point under optical depth `d`: Beer's law
// with a floor for multiple scattering, times a light powder term, which
// takes at most 35% off a thin edge and only with the sun behind the eye.
fn beer_powder(d: f32, cos_sun: f32) -> f32 {
    let scattered = max(beer(d), 0.7 * beer(0.25 * d));
    return scattered * mix(1.0, powder(d), 0.35 * (0.5 - 0.5 * cos_sun));
}

fn henyey_greenstein(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * c, 1e-6), 1.5));
}

// Two lobes over the isotropic phase (1 everywhere for isotropic
// scattering): a narrow forward one, the silver lining round a cloud in
// front of the sun, and a broad back one that lights the sunlit side.
fn phase(c: f32) -> f32 {
    return 4.0 * PI * mix(henyey_greenstein(c, 0.75), henyey_greenstein(c, -0.3), 0.6);
}

// How much of the sun's light reaching a point it scatters on to the eye,
// 0 to 1: low in a cloud's thin outer parts and at its base, so a thick
// cumulus has a dark, flat underside and bright rounded tops (Horizon Zero
// Dawn's depth and height probabilities). `c` is the cloud, `hn` the
// point's height in its own cloud (0 base, 1 top).
fn in_scatter(c: f32, hn: f32) -> f32 {
    let depth = 0.05 + pow(max(c, 1e-4), clamp(remap(hn, 0.3, 0.85, 0.5, 2.0), 0.5, 2.0));
    let rise = pow(clamp(remap(hn, 0.07, 0.14, 0.1, 1.0), 0.1, 1.0), 0.8);
    return clamp(depth * rise, 0.0, 1.0);
}

// The top of a cloud as a share of the layer's thickness, from its type
// `kind` (0 stratus, 0.5 cumulus, 1 cumulonimbus) and the weather map's
// height `height`.
fn cloud_top(kind: f32, height: f32) -> f32 {
    return clamp(mix(0.5, 1.0, kind) * mix(0.7, 1.0, height), 0.1, 1.0);
}

// The cloud type at a point: the layer's, varied by the weather map's.
fn cloud_kind(layer: f32, weather: f32) -> f32 {
    return clamp(layer + (weather - 0.5) * 0.5, 0.0, 1.0);
}

// The profile at layer height `h` (0 base, 1 top) under a cloud whose top
// is `top`, by `style`: cumulus (0) is full within 4% of the layer above
// the base (a flat base), wispy (1) fades in over the lower 40% of its own
// cloud (a soft base, no cut edge underneath); then `1 - hn²`, narrowing to
// nothing at the top, so above the middle only the shape's billows reach.
fn height_gradient(h: f32, top: f32, style: f32) -> f32 {
    let hn = h / max(top, 1e-3);
    return smoothstep(0.0, mix(0.04, 0.4 * top, style), h) * clamp(1.0 - hn * hn, 0.0, 1.0);
}

// The shape's low-frequency Perlin-Worley remapped by its Worley octaves,
// then stretched from its usual 0.65..0.95 to 0..1, so the billows (the
// Worley balls) stand out rather than a smooth blob.
fn base_shape(s: vec4f) -> f32 {
    let low = s.g * 0.625 + s.b * 0.25 + s.a * 0.125;
    let raw = clamp(remap(s.r, low - 1.0, 1.0, 0.0, 1.0), 0.0, 1.0);
    return clamp(remap(raw, 0.65, 0.95, 0.0, 1.0), 0.0, 1.0);
}

// The cloud at a point from its shape texel: the coverage times the
// profile is the share of the shape kept, so the cut rises towards the top
// and only a cloud's cores reach it (rounded tops), and where the coverage
// is 0 there is none.
fn shape_cloud(s: vec4f, cover: f32, top: f32, h: f32, style: f32) -> f32 {
    let kept = cover * height_gradient(h, top, style);
    return clamp(remap(base_shape(s), 1.0 - kept, 1.0, 0.0, 1.0), 0.0, 1.0) * kept;
}

// The detail noise eroding a cloud `c` by `strength`, by the item's
// `style`: cumulus (0) loses `strength · (1 - c)`, its edges only, wispy at
// the base and billowy above (`hn`, the height in its own cloud); wispy (1)
// loses `strength` across all of it, frayed into strands, thin parts first.
fn erode(c: f32, d: vec4f, hn: f32, strength: f32, style: f32) -> f32 {
    let f = d.r * 0.5 + d.g * 0.25 + d.b * 0.15 + d.a * 0.1;
    let m = mix(mix(f, 1.0 - f, clamp(hn * 4.0, 0.0, 1.0)), f, style);
    return clamp(remap(c, m * strength * mix(1.0 - c, 1.0, style), 1.0, 0.0, 1.0), 0.0, 1.0);
}

// A wisp's edge made crisp: the faintest parts of an eroded cloud (under
// 0.2) fall away faster, by `style`, so strands end in a fine edge rather
// than a blur. Never denser than `c`.
fn sharpen(c: f32, style: f32) -> f32 {
    return c * mix(1.0, smoothstep(0.0, 0.2, c), style);
}

// World `xy` in the wind's frame (along, across), squeezed along the wind
// by `by`, so the noise is drawn out `by` times along it.
fn along_wind(xy: vec2f, by: f32) -> vec2f {
    let a = vec2f(cos(cp.ray_x.w), sin(cp.ray_x.w));
    return vec2f(dot(xy, a) / by, a.x * xy.y - a.y * xy.x);
}

// The coverage at a point, 0 to 1: the weather map's coverage above a
// threshold the layer's `coverage` sets, so the sky between clouds is
// clear (0) and about that share of it is cloud.
fn coverage(layer: f32, weather: f32) -> f32 {
    let lo = 1.0 - layer * 1.15;
    return smoothstep(lo, lo + 0.3, weather);
}

// ---------------------------------------------------------------- march

fn height_of(z: f32) -> f32 {
    return (z - cp.layer.x) / max(cp.layer.y - cp.layer.x, 1e-3);
}

// The cloud at world point `w` (x) and the point's height in its own cloud
// (y, 0 base, 1 top); `fine` adds the detail erosion. Zero outside the
// layer and in clear sky.
fn cloud_at(w: vec3f, fine: bool) -> vec2f {
    let h = height_of(w.z);
    if h <= 0.0 || h >= 1.0 {
        return vec2f(0.0);
    }
    let stretch = cp.ray0.w;
    let weather = textureSampleLevel(weather_tex, tile_smp, along_wind(w.xy + cp.wind.xy, stretch) * cp.scale.z, 0.0);
    let cover = coverage(cp.layer.z, weather.r);
    let top = cloud_top(cloud_kind(cp.sun_light.w, weather.g), weather.b);
    if cover <= 0.0 || h >= top {
        return vec2f(0.0);
    }
    let hn = h / top;
    let s = textureSampleLevel(shape_tex, tile_smp, vec3f(along_wind(w.xy + cp.wind.xy, stretch), w.z) * cp.scale.x, 0.0);
    var c = shape_cloud(s, cover, top, h, cp.ray_y.w);
    if fine && c > 0.0 {
        // The detail, drawn out by the square root of the stretch and curled by the shape's
        // Worley octaves, so the frayed edges swirl into strands.
        let curl = vec3f(s.g - 0.5, s.b - 0.5, 0.0) * cp.eye.w;
        let pd = vec3f(along_wind(w.xy + cp.wind.xy * 1.5, sqrt(stretch)), w.z) * cp.scale.y + curl;
        let d = textureSampleLevel(detail_tex, tile_smp, pd, 0.0);
        c = sharpen(erode(c, d, hn, cp.scale.w, cp.ray_y.w), cp.ray_y.w);
    }
    return vec2f(c, hn);
}

// The optical depth from `w` towards the sun: LIGHT_STEPS coarse samples,
// each further than the last.
fn light_depth(w: vec3f) -> f32 {
    let stride = (cp.layer.y - cp.layer.x) * 0.06;
    var od = 0.0;
    var at = 0.0;
    for (var i = 0; i < LIGHT_STEPS; i++) {
        let len = stride * (1.0 + f32(i) * 0.5);
        at += len;
        od += cloud_at(w + cp.sun.xyz * (at - 0.5 * len), false).x * cp.layer.w * LIGHT_DENSITY * len;
    }
    return od;
}

// The ray (unit along forward) through scene texel position `px`.
fn ray_at(px: vec2f) -> vec3f {
    let ndc = vec2f(2.0 * (px.x - cp.rect.x) / cp.rect.z - 1.0, 1.0 - 2.0 * (px.y - cp.rect.y) / cp.rect.w);
    return cp.ray0.xyz + ndc.x * cp.ray_x.xyz + ndc.y * cp.ray_y.xyz;
}

// The view depth of the surface a stored depth holds; sky is unbounded.
fn surface_t(stored: f32) -> f32 {
    if stored >= cp.depth.y {
        return FAR;
    }
    return stored * cp.depth.x;
}

// The `t` range of the ray from `z` with slope `dz` inside the slab
// between `bottom` and `top`; empty (x >= y) when it misses.
fn slab(z: f32, dz: f32, bottom: f32, top: f32) -> vec2f {
    if abs(dz) < 1e-6 {
        if z >= bottom && z <= top {
            return vec2f(0.0, FAR);
        }
        return vec2f(1.0, 0.0);
    }
    let a = (bottom - z) / dz;
    let b = (top - z) / dz;
    return vec2f(max(min(a, b), 0.0), max(a, b));
}

// A dither in 0..1 from the ray's world direction and the frame: both eyes
// see one cloud point along almost one direction, so they get one dither.
fn dither(dir: vec3f) -> f32 {
    let cell = vec3i(floor(dir * 512.0));
    return fract(unit(hash3(bitcast<vec3u>(cell), 7u)) + cp.depth.w * 0.61803398875);
}

struct Marched {
    @location(0) colour: vec4f,
    @location(1) front: f32,
};

fn nothing() -> Marched {
    return Marched(vec4f(0.0, 0.0, 0.0, 1.0), FAR);
}

fn march(px: vec2f, stored: f32) -> Marched {
    let d = ray_at(px);
    let len = length(d);
    let dir = d / len;
    var r = slab(cp.eye.z, d.z, cp.layer.x, cp.layer.y);
    r.y = min(r.y, min(surface_t(stored), cp.depth.z / len));
    if r.x >= r.y {
        return nothing();
    }
    // Fine steps where there is cloud, COARSE times longer in clear sky:
    // a coarse step that lands in cloud backs up one and goes on fine, and
    // EMPTY_RUN fine steps without cloud go back to coarse.
    let span = r.y - r.x;
    let dt = clamp(cp.march.z / len, span / f32(MAX_STEPS), span / f32(STEPS));
    let big = dt * COARSE;
    let step_len = dt * len;
    let cos_sun = dot(dir, cp.sun.xyz);
    let ph = phase(cos_sun);
    var t = r.x + big * dither(dir);
    var coarse = true;
    var empty = 0;
    var trans = 1.0;
    var light = vec3f(0.0);
    var front = 0.0;
    for (var i = 0; i < MAX_STEPS; i++) {
        if trans <= cp.march.y * 1.001 || t >= r.y {
            break;
        }
        let w = cp.eye.xyz + d * t;
        if coarse {
            if cloud_at(w, false).x > 0.0 {
                coarse = false;
                empty = 0;
                t = max(t - big, r.x);
            } else {
                t += big;
            }
            continue;
        }
        let c = cloud_at(w, true);
        if c.x > 0.0 {
            empty = 0;
            let sigma = c.x * cp.layer.w;
            // The in-scatter darkening eases towards the sun, so a thin
            // edge in front of it keeps its silver lining.
            let dim = mix(mix(0.75, 1.0, in_scatter(c.x, c.y)), 1.0, max(cos_sun, 0.0));
            let sun = beer_powder(light_depth(w), cos_sun) * dim;
            // The sky's light, darker towards a cloud's base.
            let ambient = cp.ambient.rgb * mix(cp.ambient.w, 1.0, c.y);
            let s = cp.sun_light.rgb * (sun * ph) + ambient;
            // Never below the floor: a wisp stays see-through.
            let tr = max(exp(-sigma * step_len), cp.march.y / trans);
            // Energy-conserving: what one step scatters, as the step's
            // own extinction lets it (albedo 1).
            light += trans * s * (1.0 - tr);
            front += t * trans * (1.0 - tr);
            trans *= tr;
        } else {
            empty += 1;
            if empty >= EMPTY_RUN {
                coarse = true;
            }
        }
        t += dt;
    }
    if trans >= 1.0 {
        return nothing();
    }
    let front_t = front / max(1.0 - trans, 1e-4);
    // Into the sky behind: the cloud fades over the far half of the
    // march's reach, and near the horizon, below the fade's elevation.
    let far = 1.0 - smoothstep(0.5 * cp.depth.z, cp.depth.z, front_t * len);
    let fade = far * smoothstep(0.0, max(cp.sun.w, 1e-3), abs(dir.z));
    let alpha = (1.0 - trans) * fade;
    if alpha <= 1e-4 {
        return nothing();
    }
    return Marched(vec4f(light * fade, 1.0 - alpha), front_t);
}

@fragment
fn fs_march(@builtin(position) pos: vec4f) -> Marched {
    let k = i32(cp.march.x);
    let origin = vec2i(floor(pos.xy)) * k;
    let centre = vec2f(origin) + 0.5 * cp.march.x;
    if centre.x < cp.rect.x || centre.y < cp.rect.y || centre.x > cp.rect.x + cp.rect.z || centre.y > cp.rect.y + cp.rect.w {
        return nothing();
    }
    // The farthest surface of the footprint: a tower's edge does not cut
    // the cloud behind it short; the composite hides it per pixel.
    let last = vec2i(textureDimensions(scene_depth)) - 1;
    var stored = 0.0;
    for (var j = 0; j < k; j++) {
        for (var i = 0; i < k; i++) {
            stored = max(stored, textureLoad(scene_depth, min(origin + vec2i(i, j), last), 0));
        }
    }
    return march(centre, stored);
}

// ---------------------------------------------------------------- resolve

@fragment
fn fs_resolve(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let q = vec2i(floor(pos.xy));
    let current = textureLoad(tex_a, q, 0);
    if cp.wind.w < 0.5 {
        return current;
    }
    let last = vec2i(textureDimensions(tex_a)) - 1;
    var lo = current;
    var hi = current;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let s = textureLoad(tex_a, clamp(q + vec2i(i, j), vec2i(0), last), 0);
            lo = min(lo, s);
            hi = max(hi, s);
        }
    }
    // Where this texel's cloud (or, with none, the march's far end) was on
    // last frame's screen.
    let d = ray_at(vec2f(q * i32(cp.march.x)) + 0.5 * cp.march.x);
    let reach = cp.depth.z / length(d);
    let world = cp.eye.xyz + d * min(textureLoad(dist_tex, q, 0).r, reach);
    let clip = cp.prev * vec4f(world, 1.0);
    if clip.w <= 1e-4 {
        return current;
    }
    let ndc = clip.xy / clip.w;
    let px = vec2f(cp.rect.x + (ndc.x * 0.5 + 0.5) * cp.rect.z, cp.rect.y + (0.5 - ndc.y * 0.5) * cp.rect.w);
    let uv = px / (cp.march.x * cp.sizes.xy);
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) {
        return current;
    }
    let previous = clamp(textureSampleLevel(tex_b, edge_smp, uv, 0.0), lo, hi);
    return mix(previous, current, cp.wind.z);
}

// ---------------------------------------------------------------- composite

@fragment
fn fs_composite(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let c = textureSampleLevel(tex_a, edge_smp, pos.xy / (cp.march.x * cp.sizes.xy), 0.0);
    let q = min(vec2i(floor(pos.xy / cp.march.x)), vec2i(cp.sizes.xy) - 1);
    let front = textureLoad(dist_tex, q, 0).r;
    let surface = surface_t(textureLoad(scene_depth, vec2i(floor(pos.xy)), 0));
    // 0 where the pixel's surface stands in front of the cloud.
    let shown = smoothstep(front * 0.9, front, surface);
    return vec4f(c.rgb * shown, mix(1.0, c.a, shown));
}
