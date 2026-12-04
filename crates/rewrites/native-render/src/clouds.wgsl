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
    eye: vec4f,       // camera position, unused
    ray0: vec4f,      // the ray through ndc (0, 0), unit along forward
    ray_x: vec4f,     // the ray's change per ndc x
    ray_y: vec4f,     // the ray's change per ndc y
    rect: vec4f,      // the view in scene texels: x, y, width, height
    sizes: vec4f,     // march target width, height; scene width, height
    depth: vec4f,     // far, sky depth, max distance, frame
    layer: vec4f,     // base z, top z, coverage, extinction per unit
    scale: vec4f,     // 1 / shape size, 1 / detail size, 1 / weather size, detail
    wind: vec4f,      // wind offset x, y; history weight, history valid
    sun: vec4f,       // to-sun unit vector, unused
    sun_light: vec4f, // the sun's light on the clouds, unused
    ambient: vec4f,   // the sky's light on the clouds, unused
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

const STEPS: i32 = 48;
const LIGHT_STEPS: i32 = 5;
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
// with a floor for multiple scattering, times the powder term, which
// darkens thin edges only when the eye looks away from the sun.
fn beer_powder(d: f32, cos_sun: f32) -> f32 {
    let scattered = max(beer(d), 0.7 * beer(0.25 * d));
    return scattered * mix(powder(d), 1.0, 0.5 + 0.5 * cos_sun);
}

fn henyey_greenstein(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * c, 1e-6), 1.5));
}

// Two lobes, forward and back, over the isotropic phase (1 everywhere for
// isotropic scattering).
fn phase(c: f32) -> f32 {
    return 4.0 * PI * mix(henyey_greenstein(c, 0.6), henyey_greenstein(c, -0.3), 0.3);
}

// How dense the layer is at height `h` (0 base, 1 top) for cloud type
// `kind`: 0 stratus, 0.5 cumulus, 1 cumulonimbus.
fn height_gradient(h: f32, kind: f32) -> f32 {
    let stratus = smoothstep(0.0, 0.1, h) * (1.0 - smoothstep(0.2, 0.35, h));
    let cumulus = smoothstep(0.0, 0.2, h) * (1.0 - smoothstep(0.45, 0.8, h));
    let nimbus = smoothstep(0.0, 0.1, h) * (1.0 - smoothstep(0.7, 1.0, h));
    let a = mix(stratus, cumulus, clamp(kind * 2.0, 0.0, 1.0));
    return mix(a, nimbus, clamp(kind * 2.0 - 1.0, 0.0, 1.0));
}

// The cloud at a point from its noise: the shape's Perlin-Worley shaped by
// its own Worley octaves, the height gradient, then the coverage.
fn shape_cloud(s: vec4f, cover: f32, kind: f32, h: f32) -> f32 {
    let low = s.g * 0.625 + s.b * 0.25 + s.a * 0.125;
    let base = clamp(remap(s.r, low - 1.0, 1.0, 0.0, 1.0), 0.0, 1.0) * height_gradient(h, kind);
    return clamp(remap(base, 1.0 - cover, 1.0, 0.0, 1.0), 0.0, 1.0) * cover;
}

// The detail noise eroding a cloud's edge: wispy at the base, billowy above.
fn erode(c: f32, d: vec4f, h: f32, strength: f32) -> f32 {
    let f = d.r * 0.625 + d.g * 0.25 + d.b * 0.125;
    let m = mix(f, 1.0 - f, clamp(h * 10.0, 0.0, 1.0));
    return clamp(remap(c, m * strength, 1.0, 0.0, 1.0), 0.0, 1.0);
}

// The coverage at a point: the layer's, varied by the weather map.
fn coverage(layer: f32, weather: f32) -> f32 {
    return clamp(layer * (0.6 + 0.8 * weather), 0.0, 1.0);
}

// ---------------------------------------------------------------- march

fn height_of(z: f32) -> f32 {
    return clamp((z - cp.layer.x) / max(cp.layer.y - cp.layer.x, 1e-3), 0.0, 1.0);
}

// The cloud at world point `w`; `fine` adds the detail erosion.
fn cloud_at(w: vec3f, fine: bool) -> f32 {
    let h = height_of(w.z);
    let drift = vec3f(cp.wind.xy, 0.0);
    let weather = textureSampleLevel(weather_tex, tile_smp, (w.xy + cp.wind.xy) * cp.scale.z, 0.0);
    let cover = coverage(cp.layer.z, weather.r);
    if cover <= 0.0 {
        return 0.0;
    }
    let s = textureSampleLevel(shape_tex, tile_smp, (w + drift) * cp.scale.x, 0.0);
    var c = shape_cloud(s, cover, weather.g, h);
    if fine && c > 0.0 {
        let d = textureSampleLevel(detail_tex, tile_smp, (w + drift * 1.5) * cp.scale.y, 0.0);
        c = erode(c, d, h, cp.scale.w);
    }
    return c;
}

// The optical depth from `w` towards the sun: LIGHT_STEPS coarse samples,
// each further than the last.
fn light_depth(w: vec3f) -> f32 {
    let stride = (cp.layer.y - cp.layer.x) * 0.12;
    var od = 0.0;
    var at = 0.0;
    for (var i = 0; i < LIGHT_STEPS; i++) {
        let len = stride * (1.0 + f32(i) * 0.5);
        at += len;
        od += cloud_at(w + cp.sun.xyz * (at - 0.5 * len), false) * cp.layer.w * len;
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
    let dt = (r.y - r.x) / f32(STEPS);
    let step_len = dt * len;
    let cos_sun = dot(dir, cp.sun.xyz);
    let ph = phase(cos_sun);
    var t = r.x + dt * dither(dir);
    var trans = 1.0;
    var light = vec3f(0.0);
    var front = 0.0;
    for (var i = 0; i < STEPS; i++) {
        if trans < 0.01 {
            break;
        }
        let w = cp.eye.xyz + d * t;
        let c = cloud_at(w, true);
        if c > 0.0 {
            let sigma = c * cp.layer.w;
            let energy = beer_powder(light_depth(w), cos_sun);
            let ambient = cp.ambient.rgb * mix(0.5, 1.0, height_of(w.z));
            let s = cp.sun_light.rgb * (energy * ph) + ambient;
            let tr = exp(-sigma * step_len);
            // Energy-conserving: what one step scatters, as the step's
            // own extinction lets it (albedo 1).
            light += trans * s * (1.0 - tr);
            front += t * trans * (1.0 - tr);
            trans *= tr;
        }
        t += dt;
    }
    // The layer fades over the last third of the march's reach.
    let fade = 1.0 - smoothstep(0.66 * cp.depth.z, cp.depth.z, r.x * len);
    let alpha = (1.0 - trans) * fade;
    if alpha <= 1e-4 {
        return nothing();
    }
    return Marched(vec4f(light * fade, 1.0 - alpha), front / max(1.0 - trans, 1e-4));
}

@fragment
fn fs_march(@builtin(position) pos: vec4f) -> Marched {
    let origin = vec2i(floor(pos.xy)) * 2;
    let centre = vec2f(origin) + 1.0;
    if centre.x < cp.rect.x || centre.y < cp.rect.y || centre.x > cp.rect.x + cp.rect.z || centre.y > cp.rect.y + cp.rect.w {
        return nothing();
    }
    // The farthest surface of the footprint: a tower's edge does not cut
    // the cloud behind it short; the composite hides it per pixel.
    let last = vec2i(textureDimensions(scene_depth)) - 1;
    var stored = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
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
    let d = ray_at(vec2f(q * 2) + 1.0);
    let reach = cp.depth.z / length(d);
    let world = cp.eye.xyz + d * min(textureLoad(dist_tex, q, 0).r, reach);
    let clip = cp.prev * vec4f(world, 1.0);
    if clip.w <= 1e-4 {
        return current;
    }
    let ndc = clip.xy / clip.w;
    let px = vec2f(cp.rect.x + (ndc.x * 0.5 + 0.5) * cp.rect.z, cp.rect.y + (0.5 - ndc.y * 0.5) * cp.rect.w);
    let uv = px / (2.0 * cp.sizes.xy);
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) {
        return current;
    }
    let previous = clamp(textureSampleLevel(tex_b, edge_smp, uv, 0.0), lo, hi);
    return mix(previous, current, cp.wind.z);
}

// ---------------------------------------------------------------- composite

@fragment
fn fs_composite(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let c = textureSampleLevel(tex_a, edge_smp, pos.xy / (2.0 * cp.sizes.xy), 0.0);
    let q = min(vec2i(floor(pos.xy * 0.5)), vec2i(cp.sizes.xy) - 1);
    let front = textureLoad(dist_tex, q, 0).r;
    let surface = surface_t(textureLoad(scene_depth, vec2i(floor(pos.xy)), 0));
    // 0 where the pixel's surface stands in front of the cloud.
    let shown = smoothstep(front * 0.9, front, surface);
    return vec4f(c.rgb * shown, mix(1.0, c.a, shown));
}
