// Lighting Dynamic's volumetrics (docs/engine/native-render/lighting/dynamic-live-gi.md,
// "Haze and shafts"; the CPU side is native_render::volumes): one froxel
// grid a view over the grid camera's frustum, slices exponential in depth.
//
//   cs_inject     every froxel, at a point jittered inside it: the light the
//                 air there scatters towards the eye (the sun through the
//                 cascades, the whole-level sun map and the cloud shadow
//                 map; the sky's fill; the chosen lights, a light's local
//                 shadow where it has one), times the density; alpha the
//                 extinction. Blended with last frame's grid where the
//                 froxel was in it (history weight `jitter.w`).
//   cs_integrate  every column, front to back: in-scatter and transmittance
//                 from the eye to each slice's far side (Hillaire 2015's
//                 energy-conserving step).
//   vs / fs_apply every pixel of the view, after its last opaque op: the
//                 grid at the pixel's world position, through the grid
//                 camera, then the aerial-perspective LUT (slice 2's seam,
//                 neutral when absent). Blend: scene * T + L. A sky pixel
//                 takes the far slice's light and keeps its colour.
//
// The grid camera: view depth z along `forward`; a froxel's ray at unit
// depth is forward + right * (ndc.x + dx) / xs + up * (ndc.y + dy) / ys,
// ndc.y up, the grid's row 0 at the top.

struct VolLight {
    // xyz: the light's position (a cone's apex); w: its reach.
    pos_radius: vec4f,
    // rgb: colour times strength; w: 0 a sphere, 1 a cone.
    colour_kind: vec4f,
    // A cone's axis; w its near depth.
    axis_near: vec4f,
    // A cone's x across; w its slope (half width a unit of depth).
    right_slope: vec4f,
    // A cone's y across; w its slope.
    up_slope: vec4f,
    // x: a cone's far depth; y: the light's local shadow record plus 1 (0 none).
    info: vec4f,
}

struct Grid {
    eye: vec4f,          // xyz: the grid camera's eye; w: the first slice's depth
    right: vec4f,        // xyz: unit right; w: the last slice's depth
    up: vec4f,           // xyz: unit up; w: ln(far / near)
    forward: vec4f,      // xyz: unit forward
    proj: vec4f,         // xs, ys, dx, dy of the grid camera's projection
    size: vec4u,         // froxels x, y, z; w: lights
    jitter: vec4f,       // xyz: this frame's step of the jitter sequence (0..1); w: the history's weight
    medium: vec4f,       // x: density a world unit; y: g; z: the sun's scale; w: the sky fill's scale
    sun: vec4f,          // xyz: towards the sun; w: 1 when the sun lights the air
    sun_colour: vec4f,   // rgb: the sun's light; w: 1 when the whole-level sun map holds this sun
    sky: vec4f,          // rgb: the sky fill's radiance; w: the lamps' scale
    flags: vec4u,        // x: cascades live; y: local shadows bound; z: a cloud shadow map bound; w: the history holds
    far_u: vec4f,        // the whole-level sun map's rows: x and y in -1..1, depth 0..1
    far_v: vec4f,
    far_w: vec4f,
    far_info: vec4f,     // x: its depth bias
    cloud_u: vec4f,      // the cloud shadow map's rows: world to u, v
    cloud_v: vec4f,
    cloud_info: vec4f,   // x: optical depth's scale
    prev_eye: vec4f,     // last frame's grid camera, as above
    prev_right: vec4f,
    prev_up: vec4f,
    prev_forward: vec4f,
    prev_proj: vec4f,
    lights: array<VolLight, 16>,
}

// sun_world::SunBlock, as shaders::psh::SUN_WGSL's XpsSun reads it.
struct VolSun {
    inv: array<vec4f, 3>,
    off: vec4f,
    pix: vec4f,
    split: vec4f,
    light: vec4f,
    info: array<vec4f, 3>,
    cascade: array<vec4f, 12>,
    inv_r: array<vec4f, 3>,
    off_r: vec4f,
    pix_r: vec4f,
}

struct Apply {
    eye: vec4f,      // the view's camera: xyz eye
    right: vec4f,
    up: vec4f,
    forward: vec4f,
    proj: vec4f,     // xs, ys, dx, dy
    rect: vec4f,     // the view's rectangle in the scene's texels: x, y, w, h
    depth: vec4f,    // x: far (the W-buffer's scale); y: a stored depth from which a pixel is sky; z: the aerial LUT's reach; w: the frame (dither)
    aerial: vec4f,   // z: 1 when a LUT is bound; w: its share (fog.aerial)
}

@group(0) @binding(0) var<uniform> grid: Grid;
@group(0) @binding(1) var history: texture_3d<f32>;
@group(0) @binding(2) var scatter_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(3) var linear_smp: sampler;
@group(0) @binding(4) var<uniform> sun: VolSun;
@group(0) @binding(5) var cascades: texture_depth_2d_array;
@group(0) @binding(6) var shadow_cmp: sampler_comparison;
@group(0) @binding(7) var far_map: texture_depth_2d;
@group(0) @binding(8) var cloud_map: texture_2d<f32>;
@group(0) @binding(9) var scatter_in: texture_3d<f32>;
@group(0) @binding(10) var integrated_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(11) var<uniform> apply: Apply;
@group(0) @binding(12) var scene_depth: texture_depth_2d;
@group(0) @binding(13) var integrated: texture_3d<f32>;
@group(0) @binding(14) var aerial_lut: texture_3d<f32>;

// The local lights' shadows (shaders::psh::LOCAL_SHADOW_WGSL) are appended
// in group 1 by native_render::volumes_gpu::source.

const PI: f32 = 3.14159265;
const INV_4PI: f32 = 0.0795774715;

// ------------------------------------------------------------------ froxels

fn slice_depth(t: f32) -> f32 {
    return grid.eye.w * exp(t * grid.up.w);
}

// The world point of froxel `f` at offset `o` (0..1 inside it).
fn froxel_world(f: vec3u, o: vec3f) -> vec3f {
    let size = vec3f(grid.size.xyz);
    let at = (vec3f(f) + o) / size;
    let ndc = vec2f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
    let z = slice_depth(at.z);
    let ray = grid.forward.xyz
        + grid.right.xyz * ((ndc.x + grid.proj.z) / grid.proj.x)
        + grid.up.xyz * ((ndc.y + grid.proj.w) / grid.proj.y);
    return grid.eye.xyz + ray * z;
}

// A world point in last frame's grid, 0..1 each way; negative outside.
fn previous_uvw(p: vec3f) -> vec3f {
    let rel = p - grid.prev_eye.xyz;
    let z = dot(rel, grid.prev_forward.xyz);
    if z <= grid.prev_eye.w {
        return vec3f(-1.0);
    }
    let ndc = vec2f(
        dot(rel, grid.prev_right.xyz) / z * grid.prev_proj.x - grid.prev_proj.z,
        dot(rel, grid.prev_up.xyz) / z * grid.prev_proj.y - grid.prev_proj.w,
    );
    let w = log(z / grid.prev_eye.w) / grid.prev_up.w;
    let uvw = vec3f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, w);
    if any(uvw < vec3f(0.0)) || any(uvw > vec3f(1.0)) {
        return vec3f(-1.0);
    }
    return uvw;
}

// A fixed hash of a froxel, 0..1 (Jimenez's interleaved gradient noise
// across the slice, offset by the slice).
fn froxel_hash(f: vec3u) -> f32 {
    let p = vec2f(f.xy) + vec2f(f32(f.z) * 5.588238);
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}

// Henyey-Greenstein, for the cosine between where the light travels and
// where it leaves towards the eye.
fn hg(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    let d = max(1.0 + g2 - 2.0 * g * c, 1e-4);
    return (1.0 - g2) * INV_4PI / (d * sqrt(d));
}

// -------------------------------------------------------------------- sun

// The cascades' lit fraction at p; -1 where no cascade holds it.
fn cascade_lit(p: vec3f) -> f32 {
    let q = vec4f(p, 1.0);
    for (var k = 0; k < 3; k++) {
        let x = dot(sun.cascade[4 * k], q);
        let y = dot(sun.cascade[4 * k + 1], q);
        let z = dot(sun.cascade[4 * k + 2], q);
        if abs(x) < 0.98 && abs(y) < 0.98 && z >= 0.0 && z <= 1.0 {
            let uv = vec2f(x * 0.5 + 0.5, 0.5 - y * 0.5);
            return textureSampleCompareLevel(cascades, shadow_cmp, uv, k, clamp(z - sun.info[k].y, 0.0, 1.0));
        }
    }
    return -1.0;
}

// The whole level's sun map (the live solve's, static world only) at p;
// lit outside it.
fn far_lit(p: vec3f) -> f32 {
    let q = vec4f(p, 1.0);
    let x = dot(grid.far_u, q);
    let y = dot(grid.far_v, q);
    let z = dot(grid.far_w, q);
    if abs(x) > 1.0 || abs(y) > 1.0 || z < 0.0 || z > 1.0 {
        return 1.0;
    }
    let uv = vec2f(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return textureSampleCompareLevel(far_map, shadow_cmp, uv, clamp(z - grid.far_info.x, 0.0, 1.0));
}

// The share of the sun's light the clouds let through to p: exp of the
// cloud shadow map's optical depth (cloud_shadow::CloudShadowMap, slice 2).
fn cloud_through(p: vec3f) -> f32 {
    if grid.flags.z == 0u {
        return 1.0;
    }
    let q = vec4f(p, 1.0);
    let uv = clamp(vec2f(dot(grid.cloud_u, q), dot(grid.cloud_v, q)), vec2f(0.0), vec2f(1.0));
    let tau = textureSampleLevel(cloud_map, linear_smp, uv, 0.0).r;
    return exp(-max(tau, 0.0) * grid.cloud_info.x);
}

fn sun_lit(p: vec3f) -> f32 {
    var lit = -1.0;
    if grid.flags.x != 0u {
        lit = cascade_lit(p);
    }
    if lit < 0.0 {
        lit = select(1.0, far_lit(p), grid.sun_colour.w > 0.5);
    }
    return lit * cloud_through(p);
}

// ----------------------------------------------------------------- lights

// The light a chosen light gives the air at p, seen along `v` (eye to p).
fn lamp(l: VolLight, p: vec3f, v: vec3f) -> vec3f {
    let d = p - l.pos_radius.xyz;
    let dist = length(d);
    let reach = l.pos_radius.w;
    if dist >= reach || dist < 1e-4 {
        return vec3f(0.0);
    }
    var shape = 1.0;
    if l.colour_kind.w > 0.5 {
        let depth = dot(d, l.axis_near.xyz);
        let far = l.info.x;
        if depth <= l.axis_near.w || depth >= far {
            return vec3f(0.0);
        }
        let ax = abs(dot(d, l.right_slope.xyz)) / (l.right_slope.w * depth);
        let ay = abs(dot(d, l.up_slope.xyz)) / (l.up_slope.w * depth);
        let edge = max(ax, ay);
        if edge >= 1.0 {
            return vec3f(0.0);
        }
        let t = depth / far;
        shape = (1.0 - smoothstep(0.75, 1.0, edge)) * (1.0 - t) * (1.0 - t);
    } else {
        let t = dist / reach;
        shape = (1.0 - t * t) * (1.0 - t * t);
    }
    var lit = 1.0;
    let record = u32(l.info.y);
    if record > 0u && grid.flags.y != 0u {
        lit = xps_local_lit(record - 1u, p, vec3f(0.0));
    }
    // Lamps scatter more evenly than the sun's haze: a third of g, so a
    // flashlight's cone shows from behind it.
    let phase = hg(dot(d / dist, -v), grid.medium.y * 0.33);
    return l.colour_kind.rgb * shape * lit * phase;
}

// ------------------------------------------------------------------ inject

@compute @workgroup_size(8, 8, 1)
fn cs_inject(@builtin(global_invocation_id) id: vec3u) {
    if any(id >= grid.size.xyz) {
        return;
    }
    // A fixed hash a froxel, stepped by the frame's golden-ratio sequence:
    // the sample walks the froxel's depth over frames, and with no history
    // it is still a fixed dither, never a band.
    let h = froxel_hash(id);
    let o = vec3f(
        fract(0.5 + grid.jitter.x + 0.37 * h) * 0.5 + 0.25,
        fract(0.5 + grid.jitter.y + 0.71 * h) * 0.5 + 0.25,
        fract(h + grid.jitter.z),
    );
    let p = froxel_world(id, o);
    let v = normalize(p - grid.eye.xyz);
    let sigma = grid.medium.x;
    var light = grid.sky.rgb * grid.medium.w;
    if grid.sun.w > 0.5 {
        let phase = hg(dot(grid.sun.xyz, v), grid.medium.y);
        light += grid.sun_colour.rgb * grid.medium.z * phase * sun_lit(p);
    }
    var lamps = vec3f(0.0);
    for (var i = 0u; i < min(grid.size.w, 16u); i++) {
        lamps += lamp(grid.lights[i], p, v);
    }
    light += lamps * grid.sky.w;
    var s = vec4f(light * sigma, sigma);
    if grid.flags.w != 0u && grid.jitter.w > 0.0 {
        let uvw = previous_uvw(froxel_world(id, vec3f(0.5)));
        if uvw.x >= 0.0 {
            let held = textureSampleLevel(history, linear_smp, uvw, 0.0);
            s = mix(s, held, grid.jitter.w);
        }
    }
    textureStore(scatter_out, id, s);
}

// --------------------------------------------------------------- integrate

@compute @workgroup_size(8, 8, 1)
fn cs_integrate(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= grid.size.x || id.y >= grid.size.y {
        return;
    }
    // The column's ray length a unit of depth.
    let at = (vec2f(id.xy) + 0.5) / vec2f(grid.size.xy);
    let ndc = vec2f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
    let stretch = length(vec3f(1.0, (ndc.x + grid.proj.z) / grid.proj.x, (ndc.y + grid.proj.w) / grid.proj.y));
    let n = grid.size.z;
    var l = vec3f(0.0);
    var t = 1.0;
    for (var k = 0u; k < n; k++) {
        let s = textureLoad(scatter_in, vec3u(id.xy, k), 0);
        let z0 = slice_depth(f32(k) / f32(n));
        let z1 = slice_depth(f32(k + 1u) / f32(n));
        let dz = (z1 - z0) * stretch;
        let st = max(s.a, 1e-7);
        let tr = exp(-st * dz);
        l += t * (s.rgb - s.rgb * tr) / st;
        t *= tr;
        textureStore(integrated_out, vec3u(id.xy, k), vec4f(l, t));
    }
}

// ------------------------------------------------------------------- apply

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

// Where a world point is in the grid: u, v across, w the slice coordinate
// of the integrated texel whose far side is at its depth.
fn grid_uvw(p: vec3f) -> vec3f {
    let rel = p - grid.eye.xyz;
    let z = max(dot(rel, grid.forward.xyz), grid.eye.w);
    let ndc = vec2f(
        dot(rel, grid.right.xyz) / z * grid.proj.x - grid.proj.z,
        dot(rel, grid.up.xyz) / z * grid.proj.y - grid.proj.w,
    );
    let n = f32(grid.size.z);
    let t = log(z / grid.eye.w) / grid.up.w;
    return vec3f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, t - 0.5 / n);
}

// The aerial LUT at the view's pixel `uv` (0..1, y down) and view depth
// `t` (atmosphere::AerialLut's contract, atmosphere::aerial_wgsl's
// `atmo_aerial`, volumes.rs `AerialBinding`): rgb the in-scattered light,
// a the transmittance; before the first slice the haze fades in from none.
fn aerial_at(uv: vec2f, t: f32) -> vec4f {
    if t <= 0.0 {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    let slices = f32(textureDimensions(aerial_lut).z);
    let s = clamp(t / max(apply.depth.z, 1e-3) * slices, 0.0, slices);
    let v = textureSampleLevel(aerial_lut, linear_smp, vec3f(clamp(uv, vec2f(0.0), vec2f(1.0)), max(s - 0.5, 0.5) / slices), 0.0);
    return mix(vec4f(0.0, 0.0, 0.0, 1.0), v, clamp(s, 0.0, 1.0));
}

@fragment
fn fs_apply(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let q = vec2i(frag.xy);
    let stored = textureLoad(scene_depth, q, 0);
    let sky = stored >= apply.depth.y;
    let ndc = vec2f(
        2.0 * (frag.x - apply.rect.x) / apply.rect.z - 1.0,
        1.0 - 2.0 * (frag.y - apply.rect.y) / apply.rect.w,
    );
    let ray = apply.forward.xyz
        + apply.right.xyz * ((ndc.x + apply.proj.z) / apply.proj.x)
        + apply.up.xyz * ((ndc.y + apply.proj.w) / apply.proj.y);
    var w = stored * apply.depth.x;
    if sky {
        w = grid.right.w;
    }
    let p = apply.eye.xyz + ray * w;
    let uvw = grid_uvw(p);
    var r = textureSampleLevel(integrated, linear_smp, clamp(uvw, vec3f(0.0), vec3f(1.0)), 0.0);
    // Nearer than the first slice's far side: towards the eye's (0, 1).
    let first = uvw.z * f32(grid.size.z);
    if first < 0.5 {
        r = mix(vec4f(0.0, 0.0, 0.0, 1.0), r, clamp(first + 0.5, 0.0, 1.0));
    }
    // A sky pixel takes the beams in front of it and keeps its colour.
    if sky {
        r.a = 1.0;
    }
    // Slice 2's aerial perspective outside the grid's, at its share
    // (fog.aerial): neutral where no LUT is bound.
    if apply.aerial.z > 0.5 && apply.aerial.w > 0.0 {
        let uv = (frag.xy - apply.rect.xy) / max(apply.rect.zw, vec2f(1.0));
        let a = aerial_at(uv, select(w, apply.depth.z, sky));
        let share = apply.aerial.w;
        let ta = mix(1.0, clamp(a.a, 0.0, 1.0), share);
        r = vec4f(r.rgb * ta + a.rgb * share, r.a * ta);
    }
    // An ordered dither of half an 8-bit step: no steps in a faint haze.
    let dither = fract(52.9829189 * fract(dot(frag.xy + apply.depth.w * 5.588238, vec2f(0.06711056, 0.00583715)))) - 0.5;
    return vec4f(max(r.rgb + dither / 255.0, vec3f(0.0)), r.a);
}
