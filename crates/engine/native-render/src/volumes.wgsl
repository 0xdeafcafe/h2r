// Lighting Dynamic's volumetrics (docs/engine/native-render/lighting/dynamic-live-gi.md,
// "Haze and shafts"; the CPU side is native_render::volumes): one froxel
// grid a view over the grid camera's frustum, slices in Unreal's mixed
// spacing (exponential far out, near linear by the eye).
//
//   cs_tiles      every grid column of a flat view: the farthest view depth
//                 of the scene's pixels under it (a sky pixel: no limit).
//   cs_froxels    every grid column, front to back, slice by slice up to
//                 the farthest depth of it and its eight neighbours
//                 (Wronski 2014's early out):
//                   the medium at a point jittered over the whole froxel by
//                   the spatiotemporal blue noise: density (the haze's height
//                   falloff, the level's planar fog), the sun's and the
//                   sky's visibility (cascades, the whole-level sun map, the
//                   cloud map; the roof map), blended with last frame's
//                   visibility volume reprojected (RDR2: history on the
//                   shadow term only), four samples where last frame has
//                   none;
//                   the light fresh every frame: the sun and the column's
//                   binned lamps through one phase, the sky's fill times its
//                   visibility;
//                   integrated as it goes (Hillaire 2015's energy-conserving
//                   step) into the integrated volume.
//   vs / fs_apply every pixel of the view, after its last opaque op: the
//                 grid at the pixel's world position, through the grid
//                 camera, then the aerial-perspective LUT. Blend: scene * T
//                 + L, with a triangular blue-noise dither of 2 LSB. A sky
//                 pixel takes the far slice's light and keeps its colour.
//
// The grid camera: view depth z along `forward`; a froxel's ray at unit
// depth is forward + right * (ndc.x + dx) / xs + up * (ndc.y + dy) / ys,
// ndc.y up, the grid's row 0 at the top. Slice coordinate t (0..1) to
// depth: z = (exp2(t * e) - o) / b, with b = (1 - o) / near
// (volumes::slice_depth).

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
    eye: vec4f,          // xyz: the grid camera's eye; w: the first slice's depth (near)
    right: vec4f,        // xyz: unit right; w: the last slice's depth (far)
    up: vec4f,           // xyz: unit up; w: e, the slices' exponent a unit of t
    forward: vec4f,      // xyz: unit forward; w: o, the spacing's offset
    proj: vec4f,         // xs, ys, dx, dy of the grid camera's projection
    size: vec4u,         // froxels x, y, z; w: lights
    jitter: vec4f,       // x: the build count (the noise's frame); w: the visibility history's weight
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
    haze: vec4f,         // x: the haze's floor z; y: 1 / its height scale (0: even); z: the planar fog's density; w: 0
    planar: vec4f,       // the planar fog's plane over its depth: dot(xyz, p) + w is 1 at full depth
    roof_u: vec4f,       // the roof map's rows (a top-down depth map of the static world)
    roof_v: vec4f,
    roof_w: vec4f,
    roof_info: vec4f,    // x: its depth bias; y: 1 when bound; z: the taps' radius, world units
    tiles: vec4u,        // x: 1 when the tiles hold this view's farthest depths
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
    // The painted sky's tint (atmosphere::SkyTint, volumes.rs ApplyBlock::sky):
    sky_zenith: vec4f,             // rgb the zenith's
    sky_toward: array<vec4f, 3>,   // rgb the horizon's rows towards the sun, at TINT_Z
    sky_away: array<vec4f, 3>,     // rgb the same away from it
    sky_glow: vec4f,               // rgb round the sun
    sky_floor: vec4f,              // rgb the night's floor; w 1 when the tint is drawn
    sky_sun: vec4f,                // xyz towards the sun; w the repaint's share
    sky_disc: vec4f,               // rgb the sun's disc at its core; w its radius, radians
    // The 3D sky's bodies (sky_bodies::rows): [0] rgb the sun's light on
    // them (above the air), w the count; [1] rgb the sun's light through the
    // air at the eye; [2] the fog the screen quad laid over the sky,
    // premultiplied rgb and alpha (sky_bodies::fog_over_sky); then nine a
    // body: centre+radius, axis+half-width (0 a sphere), colour+flags (1 a
    // ring, 2 painted), a sphere's paint right (now)+its authored distance
    // (the ring's: its painted part's centre+radius), its paint up
    // (now)+its map's reach (the ring's: its painted part's
    // axis+half-width), the sun its paint was painted under (turned with
    // it)+where its map starts, its part's tint, a sphere's painted part's
    // right+gnomonic half-extent and up. Megametres about the eye, to scale.
    bodies: array<vec4f, 30>,
}

@group(0) @binding(0) var<uniform> grid: Grid;
@group(0) @binding(1) var history: texture_3d<f32>;
@group(0) @binding(2) var visibility_out: texture_storage_3d<rgba8unorm, write>;
@group(0) @binding(3) var linear_smp: sampler;
@group(0) @binding(4) var<uniform> sun: VolSun;
@group(0) @binding(5) var cascades: texture_depth_2d_array;
@group(0) @binding(6) var shadow_cmp: sampler_comparison;
@group(0) @binding(7) var far_map: texture_depth_2d;
@group(0) @binding(8) var cloud_map: texture_2d<f32>;
@group(0) @binding(10) var integrated_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(11) var<uniform> apply: Apply;
@group(0) @binding(12) var scene_depth: texture_depth_2d;
@group(0) @binding(13) var integrated: texture_3d<f32>;
@group(0) @binding(14) var aerial_lut: texture_3d<f32>;
@group(0) @binding(15) var roof_map: texture_depth_2d;
@group(0) @binding(16) var<storage, read> noise: array<u32>;
@group(0) @binding(17) var<storage, read> tile_far: array<f32>;
@group(0) @binding(18) var<storage, read_write> tile_far_out: array<f32>;
// The 3D sky's bodies' paint (sky_paint.rs, volumes_gpu.rs Paint): every
// worn part's triangles, four vec4f each (the corners in xyz, their base
// map coordinates in the first three's w and the fourth's xyz), each
// part's map from a place on its body to the triangle there (the global
// triangle plus one, 0 none), and body i's part's picture at 22 + i,
// sampled as the part's own picture stage samples it.
@group(0) @binding(19) var<storage, read> paint_tris: array<vec4f>;
@group(0) @binding(20) var paint_smp: sampler;
@group(0) @binding(21) var<storage, read> paint_maps: array<u32>;
@group(0) @binding(22) var paint_pic0: texture_2d<f32>;
@group(0) @binding(23) var paint_pic1: texture_2d<f32>;
@group(0) @binding(24) var paint_pic2: texture_2d<f32>;

// The local lights' shadows (shaders::psh::LOCAL_SHADOW_WGSL) and the
// lamps' window (live_bounce::attached::WINDOW_WGSL) are appended by
// native_render::volumes_gpu::source.

const PI: f32 = 3.14159265;
const INV_4PI: f32 = 0.0795774715;
// The phase's even floor: a tenth of the light scatters evenly, so a cone
// still shows from behind (RDR2's back-scatter floor). **Guess**.
const PHASE_FLOOR: f32 = 0.1;
// The blue noise's tile: 64 x 64 texels, 16 frames (volumes::NOISE).
const NOISE_EDGE: u32 = 64u;
const NOISE_FRAMES: u32 = 16u;
// A tile with a sky pixel: no limit.
const OPEN: f32 = 3.0e38;

// ------------------------------------------------------------------ noise

// The spatiotemporal blue noise at texel `xy` of frame `t`, 0..1.
fn stbn(xy: vec2u, t: u32) -> f32 {
    let i = ((t % NOISE_FRAMES) * NOISE_EDGE + xy.y % NOISE_EDGE) * NOISE_EDGE + xy.x % NOISE_EDGE;
    let byte = (noise[i >> 2u] >> ((i & 3u) * 8u)) & 255u;
    return (f32(byte) + 0.5) / 256.0;
}

// A froxel's offset inside itself (each 0..1) for sample `k` of the frame:
// three reads of the mask a quarter tile apart, each slice shifted along
// the R2 sequence so neighbouring slices do not repeat.
fn froxel_offset(f: vec3u, k: u32) -> vec3f {
    let s = vec2u(f.z * 47u, f.z * 37u);
    let t = u32(grid.jitter.x) + 4u * k;
    let xy = f.xy + s;
    return vec3f(stbn(xy, t), stbn(xy + vec2u(32u, 16u), t), stbn(xy + vec2u(16u, 48u), t));
}

// ------------------------------------------------------------------ froxels

// The mixed spacing's depth at slice coordinate t, and its inverse.
fn slice_depth(t: f32) -> f32 {
    let o = grid.forward.w;
    let b = (1.0 - o) / grid.eye.w;
    return (exp2(t * grid.up.w) - o) / b;
}

fn depth_slice(z: f32) -> f32 {
    let o = grid.forward.w;
    let b = (1.0 - o) / grid.eye.w;
    return log2(max(z * b + o, 1e-6)) / grid.up.w;
}

fn prev_depth_slice(z: f32) -> f32 {
    let o = grid.prev_forward.w;
    let b = (1.0 - o) / grid.prev_eye.w;
    return log2(max(z * b + o, 1e-6)) / grid.prev_up.w;
}

// The ray at unit depth through grid column (x, y)'s point `at` (0..1 across).
fn grid_ray(at: vec2f) -> vec3f {
    let ndc = vec2f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0);
    return grid.forward.xyz
        + grid.right.xyz * ((ndc.x + grid.proj.z) / grid.proj.x)
        + grid.up.xyz * ((ndc.y + grid.proj.w) / grid.proj.y);
}

// The world point of froxel `f` at offset `o` (0..1 inside it).
fn froxel_world(f: vec3u, o: vec3f) -> vec3f {
    let at = (vec3f(f) + o) / vec3f(grid.size.xyz);
    return grid.eye.xyz + grid_ray(at.xy) * slice_depth(at.z);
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
    let uvw = vec3f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, prev_depth_slice(z));
    if any(uvw < vec3f(0.0)) || any(uvw > vec3f(1.0)) {
        return vec3f(-1.0);
    }
    return uvw;
}

// Henyey-Greenstein, for the cosine between where the light travels and
// where it leaves towards the eye.
fn hg(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    let d = max(1.0 + g2 - 2.0 * g * c, 1e-4);
    return (1.0 - g2) * INV_4PI / (d * sqrt(d));
}

// The medium's one phase, for the sun and every lamp alike: two HG octaves
// (g, then g / 2 at half weight) over an even floor (RDR2). Integrates to 1.
fn phase(c: f32) -> f32 {
    let g = grid.medium.y;
    let lobes = (hg(c, g) + 0.5 * hg(c, 0.5 * g)) / 1.5;
    return mix(lobes, INV_4PI, PHASE_FLOOR);
}

// The air's extinction a world unit at p: the haze, thinning with height
// over the level's floor, and the level's planar fog under its plane.
fn density(p: vec3f) -> f32 {
    var s = grid.medium.x;
    if grid.haze.y > 0.0 {
        s *= exp(-max(p.z - grid.haze.x, 0.0) * grid.haze.y);
    }
    if grid.haze.z > 0.0 {
        s += grid.haze.z * clamp(dot(grid.planar.xyz, p) + grid.planar.w, 0.0, 1.0);
    }
    return s;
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
    if grid.sun.w < 0.5 {
        return 0.0;
    }
    var lit = -1.0;
    if grid.flags.x != 0u {
        lit = cascade_lit(p);
    }
    if lit < 0.0 {
        lit = select(1.0, far_lit(p), grid.sun_colour.w > 0.5);
    }
    return lit * cloud_through(p);
}

// ------------------------------------------------------------------- sky

// Whether p is under the static world's roof: 1 open to the sky above, 0
// under a roof (the roof map: the static world's depth seen from straight
// above). Open outside the map.
fn roof_open(p: vec3f) -> f32 {
    let q = vec4f(p, 1.0);
    let x = dot(grid.roof_u, q);
    let y = dot(grid.roof_v, q);
    let z = dot(grid.roof_w, q);
    if abs(x) > 1.0 || abs(y) > 1.0 || z <= 0.0 {
        return 1.0;
    }
    let uv = vec2f(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return textureSampleCompareLevel(roof_map, shadow_cmp, uv, clamp(z - grid.roof_info.x, 0.0, 1.0));
}

// The sky's share at p: four roof taps on a cross turned by `spin` (0..1),
// `roof_info.z` units out, so the haze by a window or under an eave sees
// some sky. 1 with no roof map.
fn sky_open(p: vec3f, spin: f32) -> f32 {
    if grid.roof_info.y < 0.5 {
        return 1.0;
    }
    let a = spin * 0.5 * PI;
    let d = vec3f(cos(a), sin(a), 0.0) * grid.roof_info.z;
    let e = vec3f(-d.y, d.x, 0.0);
    return 0.25 * (roof_open(p + d) + roof_open(p - d) + roof_open(p + e) + roof_open(p - e));
}

// ----------------------------------------------------------------- lights

// The light a chosen light gives the air at p, seen along `v` (eye to p):
// the irradiance the surface light passes give a wall there (its colour
// through the lamp's window, live_bounce::attached::WINDOW_WGSL; its local
// shadow where it has one), through the medium's phase.
fn lamp(l: VolLight, p: vec3f, v: vec3f) -> vec3f {
    let d = p - l.pos_radius.xyz;
    let dist = length(d);
    let reach = l.pos_radius.w;
    if dist >= reach || dist < 1e-4 {
        return vec3f(0.0);
    }
    var shape = 0.0;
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
        shape = lamp_cone_window(edge, depth / far);
    } else {
        shape = lamp_sphere_window(dist / reach);
    }
    // No shadow, no light in the air: nothing else here tells the air
    // behind a wall from the air in front of it (volumes::light_of leaves
    // such a lamp out; this holds if the binding is missing).
    let record = u32(l.info.y);
    if record == 0u || grid.flags.y == 0u {
        return vec3f(0.0);
    }
    let lit = xps_local_lit(record - 1u, p, vec3f(0.0));
    return l.colour_kind.rgb * shape * lit * phase(dot(d / dist, -v));
}

// -------------------------------------------------------------------- tiles

// Under each grid column, the farthest view depth of the scene's pixels
// (OPEN where one is sky). Flat views only: the grid's lens is the view's.
@compute @workgroup_size(8, 8, 1)
fn cs_tiles(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= grid.size.x || id.y >= grid.size.y {
        return;
    }
    let cell = apply.rect.zw / vec2f(grid.size.xy);
    let dims = vec2i(textureDimensions(scene_depth));
    let lo = clamp(vec2i(floor(apply.rect.xy + vec2f(id.xy) * cell)), vec2i(0), dims);
    let hi = clamp(vec2i(ceil(apply.rect.xy + vec2f(id.xy + 1u) * cell)), vec2i(0), dims);
    var far = 0.0;
    for (var y = lo.y; y < hi.y; y++) {
        for (var x = lo.x; x < hi.x; x++) {
            far = max(far, textureLoad(scene_depth, vec2i(x, y), 0));
        }
    }
    tile_far_out[id.y * grid.size.x + id.x] = select(far * apply.depth.x, OPEN, far >= apply.depth.y);
}

// The farthest depth a column must reach: its own and its eight
// neighbours' tiles (the apply's trilinear read reaches one column over),
// or the whole grid.
fn column_reach(c: vec2u) -> f32 {
    if grid.tiles.x == 0u {
        return OPEN;
    }
    var far = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let q = clamp(vec2i(c) + vec2i(dx, dy), vec2i(0), vec2i(grid.size.xy) - 1);
            far = max(far, tile_far[u32(q.y) * grid.size.x + u32(q.x)]);
        }
    }
    return far;
}

// ------------------------------------------------------------------ froxels

// One sample of a froxel: its density, its sun and sky visibility.
struct Medium {
    sigma: f32,
    vis: vec2f,
    lamps: vec3f,
}

// `seen` is the column's own farthest scene depth (OPEN with no tiles):
// a lamp lights no sample past it. Air behind every surface the column
// shows cannot reach the eye, and a slice that straddles a wall would
// otherwise carry the lit air inside a base onto the wall's outer face.
fn sample_at(f: vec3u, k: u32, mask: u32, seen: f32) -> Medium {
    let o = froxel_offset(f, k);
    let p = froxel_world(f, o);
    let v = normalize(p - grid.eye.xyz);
    var m: Medium;
    m.sigma = density(p);
    m.vis = vec2f(sun_lit(p), sky_open(p, o.x + o.y));
    var lamps = vec3f(0.0);
    let behind = slice_depth((f32(f.z) + o.z) / f32(grid.size.z)) > seen;
    var bits = select(mask, 0u, behind);
    while bits != 0u {
        let i = firstTrailingBit(bits);
        bits &= bits - 1u;
        lamps += lamp(grid.lights[i], p, v);
    }
    m.lamps = lamps;
    return m;
}

@compute @workgroup_size(8, 8, 1)
fn cs_froxels(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= grid.size.x || id.y >= grid.size.y {
        return;
    }
    let n = grid.size.z;
    let reach = min(column_reach(id.xy), grid.right.w);
    // The slices the column marches: through the one holding its reach,
    // and one more for the apply's trilinear read.
    let last = min(u32(clamp(depth_slice(reach), 0.0, 1.0) * f32(n)) + 2u, n);
    // The column's own farthest depth: lamps light no air behind it.
    var seen = OPEN;
    if grid.tiles.x != 0u {
        seen = tile_far[id.y * grid.size.x + id.x];
    }

    // The column's lamps: each light whose sphere meets the column's
    // cone, and the slices it spans (binned once a column, not a froxel).
    let ray = grid_ray((vec2f(id.xy) + 0.5) / vec2f(grid.size.xy));
    let stretch = length(ray);
    let dir = ray / stretch;
    let widen = length(vec2f(1.0 / (f32(grid.size.x) * grid.proj.x), 1.0 / (f32(grid.size.y) * grid.proj.y))) / stretch;
    var mask = 0u;
    var lo: array<u32, 16>;
    var hi: array<u32, 16>;
    for (var i = 0u; i < min(grid.size.w, 16u); i++) {
        let l = grid.lights[i];
        let rel = l.pos_radius.xyz - grid.eye.xyz;
        let s = dot(rel, dir);
        let r = l.pos_radius.w;
        let off = sqrt(max(dot(rel, rel) - s * s, 0.0));
        if s + r <= 0.0 || off > r + max(s, 0.0) * widen * 1.5 {
            continue;
        }
        mask |= 1u << i;
        lo[i] = u32(clamp(depth_slice(max((s - r) / stretch, grid.eye.w)), 0.0, 1.0) * f32(n));
        hi[i] = u32(clamp(depth_slice((s + r) / stretch), 0.0, 1.0) * f32(n)) + 1u;
    }

    let held_weight = select(0.0, grid.jitter.w, grid.flags.w != 0u);
    var l = vec3f(0.0);
    var t = 1.0;
    for (var k = 0u; k < last; k++) {
        let f = vec3u(id.xy, k);
        var here = 0u;
        var bits = mask;
        while bits != 0u {
            let i = firstTrailingBit(bits);
            bits &= bits - 1u;
            if k + 1u >= lo[i] && k <= hi[i] {
                here |= 1u << i;
            }
        }
        // Last frame's visibility here, where it held this point.
        var held = vec4f(0.0);
        if held_weight > 0.0 {
            let uvw = previous_uvw(froxel_world(f, vec3f(0.5)));
            if uvw.x >= 0.0 {
                held = textureSampleLevel(history, linear_smp, uvw, 0.0);
            }
        }
        // A miss (b, the held flag, under 1 anywhere in the filter): four
        // samples (Unreal's HistoryMissSupersampleCount).
        let miss = held.b < 0.99;
        let samples = select(1u, 4u, miss);
        var m = sample_at(f, 0u, here, seen);
        for (var j = 1u; j < samples; j++) {
            let more = sample_at(f, j, here, seen);
            m.sigma += more.sigma;
            m.vis += more.vis;
            m.lamps += more.lamps;
        }
        let share = 1.0 / f32(samples);
        let sigma = m.sigma * share;
        var vis = m.vis * share;
        if !miss {
            vis = mix(vis, held.rg, held_weight);
        }
        // An 8-bit texel: dithered so the blend does not stall a step short.
        let d = (stbn(id.xy + vec2u(k * 13u, k * 7u), u32(grid.jitter.x) + 8u) - 0.5) / 255.0;
        textureStore(visibility_out, f, vec4f(clamp(vis + vec2f(d), vec2f(0.0), vec2f(1.0)), 1.0, 0.0));

        // The light, fresh: the sun through its visibility, the sky's fill
        // over the open upper hemisphere (isotropic: L / 2), the lamps.
        let p = froxel_world(f, vec3f(0.5));
        let v = normalize(p - grid.eye.xyz);
        var light = grid.sky.rgb * (0.5 * grid.medium.w * vis.y);
        light += grid.sun_colour.rgb * (grid.medium.z * phase(dot(grid.sun.xyz, v)) * vis.x * grid.sun.w);
        light += m.lamps * (share * grid.sky.w);

        let z0 = slice_depth(f32(k) / f32(n));
        let z1 = slice_depth(f32(k + 1u) / f32(n));
        let st = max(sigma, 1e-7);
        let tr = exp(-st * (z1 - z0) * stretch);
        l += t * light * (1.0 - tr) * (sigma / st);
        t *= tr;
        textureStore(integrated_out, f, vec4f(l, t));
    }
    // Past the column's reach: nothing is drawn there; the history is
    // marked missing and the integrated volume holds the last value.
    for (var k = last; k < n; k++) {
        textureStore(visibility_out, vec3u(id.xy, k), vec4f(0.0));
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
    return vec3f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, depth_slice(z) - 0.5 / n);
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

// A triangular-PDF value in -1..1 from a uniform u in 0..1 (Gjøl 2016:
// the error no longer depends on the signal).
fn triangular(u: f32) -> f32 {
    return select(1.0 - sqrt(2.0 - 2.0 * u), sqrt(2.0 * u) - 1.0, u < 0.5);
}

fn sky_lum(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// atmosphere::tint_row: a horizon row at elevation sine `z` (TINT_Z and
// GLOW_G come from atmosphere::tint_wgsl).
fn tint_row(r0: vec3f, r1: vec3f, r2: vec3f, z: f32) -> vec3f {
    if z <= TINT_Z.x {
        return r0;
    }
    if z >= TINT_Z.z {
        return r2;
    }
    if z < TINT_Z.y {
        return mix(r0, r1, (z - TINT_Z.x) / (TINT_Z.y - TINT_Z.x));
    }
    return mix(r1, r2, (z - TINT_Z.y) / (TINT_Z.z - TINT_Z.y));
}

// atmosphere::glow_lobe: the Mie phase's shape over its peak.
fn glow_lobe(c: f32) -> f32 {
    let g = GLOW_G;
    return pow((1.0 - g) * (1.0 - g) / max(1.0 + g * g - 2.0 * g * clamp(c, -1.0, 1.0), 1e-6), 1.5);
}

// atmosphere::SkyTint::at: each side's horizon row by the elevation, from
// away to towards the sun by the level direction, to the zenith's over the
// top row by the square root of the elevation's sine, to the glow by the
// lobe round the sun; its brightness whole, its colour at the repaint's
// share, over the night's floor.
fn sky_tint(d: vec3f) -> vec3f {
    let s = apply.sky_sun.xyz;
    let sl = length(s.xy);
    var level = vec2f(1.0, 0.0);
    if sl > 1e-4 {
        level = s.xy / sl;
    }
    let h = length(d.xy);
    var side = 0.5;
    if h > 1e-4 {
        side = dot(d.xy / h, level) * 0.5 + 0.5;
    }
    let z = clamp(d.z, -1.0, 1.0);
    let toward = tint_row(apply.sky_toward[0].rgb, apply.sky_toward[1].rgb, apply.sky_toward[2].rgb, z);
    let away = tint_row(apply.sky_away[0].rgb, apply.sky_away[1].rgb, apply.sky_away[2].rgb, z);
    let top = sqrt(TINT_Z.z);
    let up = clamp((sqrt(max(z, 0.0)) - top) / (1.0 - top), 0.0, 1.0);
    let base = mix(mix(away, toward, side), apply.sky_zenith.rgb, up);
    let t = mix(base, apply.sky_glow.rgb, glow_lobe(dot(d, s)));
    let l = sky_lum(t);
    var colour = vec3f(1.0);
    if l > 1e-6 {
        colour = t / l;
    }
    let k = clamp(apply.sky_sun.w, 0.0, 1.0);
    return max(mix(vec3f(1.0), colour, k) * l, apply.sky_floor.rgb);
}

// The painted sky follows the live sun (dynamic-live-gi.md, "Day and
// night"): a sky pixel's colour times its direction's tint (blend: dst *
// src), every other pixel times 1. Drawn ahead of fs_apply.
@fragment
fn fs_sky_tint(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(scene_depth, vec2i(frag.xy), 0);
    if stored < apply.depth.y || apply.sky_floor.w < 0.5 {
        return vec4f(1.0);
    }
    let ndc = vec2f(
        2.0 * (frag.x - apply.rect.x) / apply.rect.z - 1.0,
        1.0 - 2.0 * (frag.y - apply.rect.y) / apply.rect.w,
    );
    let ray = apply.forward.xyz
        + apply.right.xyz * ((ndc.x + apply.proj.z) / apply.proj.x)
        + apply.up.xyz * ((ndc.y + apply.proj.w) / apply.proj.y);
    return vec4f(sky_tint(normalize(ray)), 1.0);
}

// The sun's disc over the sky (atmosphere::sun_disc): the sun's light
// through the air, limb-darkened, soft at the edge and cut at the level
// horizon. Added to the colour; only sky pixels, so ground, the sea and
// anything nearer cover it.
@fragment
fn fs_sun_disc(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(scene_depth, vec2i(frag.xy), 0);
    if stored < apply.depth.y || apply.sky_floor.w < 0.5 {
        return vec4f(0.0);
    }
    let ndc = vec2f(
        2.0 * (frag.x - apply.rect.x) / apply.rect.z - 1.0,
        1.0 - 2.0 * (frag.y - apply.rect.y) / apply.rect.w,
    );
    let ray = apply.forward.xyz
        + apply.right.xyz * ((ndc.x + apply.proj.z) / apply.proj.x)
        + apply.up.xyz * ((ndc.y + apply.proj.w) / apply.proj.y);
    let d = normalize(ray);
    let radius = apply.sky_disc.w;
    let x2 = 2.0 * (1.0 - dot(d, apply.sky_sun.xyz)) / (radius * radius);
    if x2 >= 1.0 {
        return vec4f(0.0);
    }
    // Behind a body of the 3D sky: the ring, the planet or the moon.
    if body_first(vec3f(0.0), d, 99u).x >= 0.0 {
        return vec4f(0.0);
    }
    let limb = 1.0 - 0.6 * (1.0 - sqrt(max(1.0 - x2, 0.0)));
    let edge = 1.0 - smoothstep(0.9, 1.0, sqrt(x2));
    let cut = smoothstep(-0.0005, 0.0015, d.z);
    return vec4f(apply.sky_disc.rgb * (limb * edge * cut), 0.0);
}

// The 3D sky's bodies (sky_bodies.rs, docs/engine/native-render/notes/
// 2026-12-07-3d-sky.md): the level's ring, planet and moon to scale about
// the eye, megametres, where the day has turned them. Traced on the sky's
// pixels in closed form, not rasterised: no near or far plane clips them
// and their depth is their true distance. A sphere is a ray-sphere test;
// the ring is the inside of a cylinder band the eye stands on. Both are
// solved about the ray's closest approach, so a shadow ray from half a
// million km off keeps its precision.
fn body_count() -> u32 {
    return min(u32(apply.bodies[0].w + 0.5), 3u);
}

// Body i's row k (sky_bodies::rows, BODY_ROWS a body).
fn body_row(i: u32, k: u32) -> vec4f {
    return apply.bodies[3u + 9u * i + k];
}

// Body i's flags (sky_bodies::rows): 1 a ring, 2 painted.
fn body_flags(i: u32) -> u32 {
    return u32(body_row(i, 2u).w + 0.5);
}

fn body_ring(i: u32) -> bool {
    return (body_flags(i) & 1u) != 0u;
}

// Body i's surface normal at x, seen along d (a ring's band faces the eye).
fn body_normal(i: u32, x: vec3f, d: vec3f) -> vec3f {
    let cr = body_row(i, 0u);
    let a = body_row(i, 1u).xyz;
    let q = x - cr.xyz;
    if body_ring(i) {
        let out_n = (q - a * dot(q, a)) / max(cr.w, 1e-6);
        return select(-out_n, out_n, dot(out_n, d) < 0.0);
    }
    return normalize(q);
}

// Body i's cosine to the sun towards s at x (normal n), 0 in another
// body's shadow or, for the ring's band, its own.
fn body_lit(i: u32, x: vec3f, n: vec3f, s: vec3f) -> f32 {
    let lambert = max(dot(n, s), 0.0);
    let skip = select(i, 99u, body_ring(i));
    let r = body_row(i, 0u).w;
    if lambert > 0.0 && body_first(x + n * (1e-3 * r), s, skip).x >= 0.0 {
        return 0.0;
    }
    return lambert;
}

// sky_paint::RING_MARGIN, SPHERE_MAP and RING_MAP: the ring's paint
// reaches this many half-widths from the band's middle, so the painted
// soft sides past the band draw too (a sphere's reach is its own, row 4's
// w: sky_paint::Part::margin); the maps' sizes.
const PAINT_RING_MARGIN: f32 = 1.25;
const PAINT_SPHERE_MAP: u32 = 256u;
const PAINT_RING_MAP: vec2u = vec2u(2048u, 32u);

// Where a ray from the eye meets a painted body's paint.
struct PaintPlace {
    ok: bool,
    // The distance, the point and the body's normal there (past a
    // sphere's limb, the closest approach's offset in radii).
    t: f32,
    x: vec3f,
    n: vec3f,
    // On the body itself (not past the limb or the band's side).
    on: bool,
    // Its map coordinate (sky_paint::Frame::uv).
    map: vec2f,
}

// Where unit d meets painted body i's paint: the ring at the cylinder's
// far root (the eye stands on it), its map coordinate its place round and
// across; a sphere at its near side, or past the limb at the closest
// approach out to its map's reach (row 4's w, its card's farthest corner),
// its map coordinate the gnomonic point of its authored view
// (sky_paint::sphere_uv).
fn paint_place(i: u32, d: vec3f) -> PaintPlace {
    var p: PaintPlace;
    p.ok = false;
    let cr = body_row(i, 0u);
    let ah = body_row(i, 1u);
    if body_ring(i) {
        let a = ah.xyz;
        let dp = d - a * dot(d, a);
        let dd = dot(dp, dp);
        if dd < 1e-9 {
            return p;
        }
        let t = 2.0 * dot(dp, cr.xyz) / dd;
        if t <= 0.0 {
            return p;
        }
        let x = d * t;
        let q = x - cr.xyz;
        let across = dot(q, a) / max(ah.w, 1e-9);
        if abs(across) > PAINT_RING_MARGIN {
            return p;
        }
        let e1 = normalize(cr.xyz);
        let e2 = cross(a, e1);
        let theta = atan2(dot(q, e2), dot(q, e1));
        p.map = vec2f(theta / (2.0 * PI) + 0.5, 0.5 + 0.5 * across / PAINT_RING_MARGIN);
        p.t = t;
        p.x = x;
        p.n = body_normal(i, x, d);
        p.on = abs(across) < 1.0;
        p.ok = true;
        return p;
    }
    let c = cr.xyz;
    let r = cr.w;
    let tc = dot(d, c);
    if tc <= 0.0 {
        return p;
    }
    let s = (d * tc - c) / r;
    let s2 = dot(s, s);
    let reach = body_row(i, 4u).w;
    if s2 > reach * reach {
        return p;
    }
    var n = s;
    var t = tc;
    if s2 < 1.0 {
        t = tc - r * sqrt(1.0 - s2);
        n = (d * t - c) / r;
    }
    let u = body_row(i, 3u);
    let v = body_row(i, 4u);
    let dist = u.w;
    let z = dist + r * dot(n, cross(u.xyz, v.xyz));
    let extent = r / sqrt(max(dist * dist - r * r, 1e-12)) * reach;
    p.map = vec2f(0.5) + 0.5 * vec2f(r * dot(n, u.xyz), r * dot(n, v.xyz)) / (z * extent);
    if any(p.map < vec2f(0.0)) || any(p.map >= vec2f(1.0)) {
        return p;
    }
    p.t = t;
    p.x = d * t;
    p.n = n;
    p.on = s2 < 1.0;
    p.ok = true;
    return p;
}

// The ray from the eye the original sky drew body i's map coordinate
// `map` along: on the painted ring at that place round and across (rows 3
// and 4 its part's; sky_paint::ring_direction), or the painted part's
// gnomonic point (rows 7 and 8; sky_paint::Frame::direction).
fn paint_seen(i: u32, map: vec2f) -> vec3f {
    if body_ring(i) {
        let pc = body_row(i, 3u);
        let pa = body_row(i, 4u);
        let p1 = normalize(pc.xyz);
        let p2 = cross(pa.xyz, p1);
        let theta = (map.x - 0.5) * 2.0 * PI;
        let across = (map.y * 2.0 - 1.0) * PAINT_RING_MARGIN;
        return normalize(pc.xyz + (p1 * cos(theta) + p2 * sin(theta)) * pc.w + pa.xyz * (across * pa.w));
    }
    let pu = body_row(i, 7u);
    let pv = body_row(i, 8u);
    let g = map * 2.0 - 1.0;
    return normalize(cross(pu.xyz, pv.xyz) + (pu.xyz * g.x + pv.xyz * g.y) * pu.w);
}

// Where the parts' triangle k's plane meets ray `seen` from the eye: the
// weights of its second and third corners (xy), z 1 inside the triangle
// and -1 not (sky_paint::through).
fn paint_bary(k: u32, seen: vec3f) -> vec3f {
    let a = paint_tris[4u * k].xyz;
    let e1 = paint_tris[4u * k + 1u].xyz - a;
    let e2 = paint_tris[4u * k + 2u].xyz - a;
    let pv = cross(seen, e2);
    let det = dot(e1, pv);
    if abs(det) < 1e-12 {
        return vec3f(0.0, 0.0, -1.0);
    }
    let sv = -a;
    let u = dot(sv, pv) / det;
    let qv = cross(sv, e1);
    let v = dot(seen, qv) / det;
    let t = dot(e2, qv) / det;
    let eps = 1e-4;
    let inside = u >= -eps && v >= -eps && u + v <= 1.0 + eps && t > 0.0;
    return vec3f(u, v, select(-1.0, 1.0, inside));
}

// The base map coordinate at weights b of the parts' triangle k.
fn paint_st(k: u32, b: vec2f) -> vec2f {
    let r0 = paint_tris[4u * k];
    let r1 = paint_tris[4u * k + 1u];
    let r2 = paint_tris[4u * k + 2u];
    let r3 = paint_tris[4u * k + 3u];
    return vec2f(r0.w, r1.w) * (1.0 - b.x - b.y) + vec2f(r2.w, r3.x) * b.x + r3.yz * b.y;
}

// The triangle of body i's part that ray `seen` passes through, found by
// the map at `map` and its four neighbours: (triangle, weights), or w -1
// for none (the original sky drew nothing there).
fn paint_triangle(i: u32, map: vec2f, seen: vec3f) -> vec4f {
    let ring = body_ring(i);
    let size = select(vec2u(PAINT_SPHERE_MAP), PAINT_RING_MAP, ring);
    let base = u32(body_row(i, 5u).w + 0.5);
    let xy = vec2i(floor(map * vec2f(size)));
    var near = array<vec2i, 5>(vec2i(0, 0), vec2i(1, 0), vec2i(-1, 0), vec2i(0, 1), vec2i(0, -1));
    for (var j = 0u; j < 5u; j++) {
        var at = xy + near[j];
        if ring {
            at.x = ((at.x % i32(size.x)) + i32(size.x)) % i32(size.x);
        }
        if any(at < vec2i(0)) || any(at >= vec2i(size)) {
            continue;
        }
        let tri = paint_maps[base + u32(at.y) * size.x + u32(at.x)];
        if tri == 0u {
            continue;
        }
        let b = paint_bary(tri - 1u, seen);
        if b.z > 0.0 {
            return vec4f(f32(tri - 1u), b.x, b.y, 1.0);
        }
    }
    return vec4f(0.0, 0.0, 0.0, -1.0);
}

// Body i's part's picture at st, its footprint (dx, dy) as the
// neighbouring pixels' rays give it.
fn paint_sample(i: u32, st: vec2f, dx: vec2f, dy: vec2f) -> vec4f {
    switch i {
        case 0u: {
            return textureSampleGrad(paint_pic0, paint_smp, st, dx, dy);
        }
        case 1u: {
            return textureSampleGrad(paint_pic1, paint_smp, st, dx, dy);
        }
        default: {
            return textureSampleGrad(paint_pic2, paint_smp, st, dx, dy);
        }
    }
}

// Body i's part's art where the original sky drew map coordinate `map`
// (the next pixels' at map_x and map_y, for the footprint): the part's
// own picture at that ray's base map coordinate on the part's own
// triangle, through its combiner's tint (sky_paint::Part::read); straight
// rgba, 0 where nothing was drawn.
fn paint_read(i: u32, map: vec2f, map_x: vec2f, map_y: vec2f) -> vec4f {
    let found = paint_triangle(i, map, paint_seen(i, map));
    if found.w < 0.0 {
        return vec4f(0.0);
    }
    let k = u32(found.x + 0.5);
    let st = paint_st(k, found.yz);
    let st_x = paint_st(k, paint_bary(k, paint_seen(i, map_x)).xy);
    let st_y = paint_st(k, paint_bary(k, paint_seen(i, map_y)).xy);
    return clamp(paint_sample(i, st, st_x - st, st_y - st) * body_row(i, 6u), vec4f(0.0), vec4f(1.0));
}

// Where a ring reads its art round its map at u, its solid run `run`
// (row 7; sky_paint::ring_around): u within the run, elsewhere the run
// repeated round the ring, mirrored at each end.
fn paint_around(u: f32, run: vec2f) -> f32 {
    if u >= run.x && u <= run.y {
        return u;
    }
    let l = max(run.y - run.x, 1e-6);
    let w = (u - run.x) / l;
    return run.x + l * (1.0 - abs(2.0 * fract(w * 0.5) - 1.0));
}

// Where a sphere turned off its authored view reads its solid art under
// map coordinate `map`, its solid radius `solid` (row 8) on a map reaching
// `reach` radii (row 4; sky_paint::sphere_fill).
fn paint_fill(map: vec2f, solid: f32, reach: f32) -> vec2f {
    return vec2f(0.5) + (map - 0.5) * (solid * reach / 0.5);
}

// `top` (straight) over `under` (straight), premultiplied.
fn paint_over(top: vec4f, under: vec4f) -> vec4f {
    return vec4f(top.rgb * top.a + (1.0 - top.a) * under.rgb * under.a, top.a + (1.0 - top.a) * under.a);
}

// One body along a pixel's ray: its distance (-1 none) and what it draws
// there, premultiplied.
struct BodyLayer {
    t: f32,
    colour: vec4f,
}

// Painted body i along d (d_x and d_y the next pixels' rays across and
// down): its part's art where the original sky drew each place, through
// the part's own combiner and blend (sky_paint::Look: t3 = picture *
// tint; colour t3.rgb * t3.a, cover t3.a), and art all over where it
// never painted (sky_paint::worn_at): a ring's band over its solid run
// repeated round the ring; a sphere's back the disc mirrored through the
// limb (the authored view's gnomonic point), and, turned off its authored
// view, the solid disc under its face. Lit by the live sun against the
// sun it was painted under: (lit now + K) / (lit then + K), held to
// 0.2..1.5, so at the authored hour it is exactly as painted. Into the
// horizon's haze.
fn paint_layer(i: u32, d: vec3f, d_x: vec3f, d_y: vec3f) -> BodyLayer {
    var out = BodyLayer(-1.0, vec4f(0.0));
    let p = paint_place(i, d);
    if !p.ok {
        return out;
    }
    let px = paint_place(i, d_x);
    let py = paint_place(i, d_y);
    let map_x = select(p.map, px.map, px.ok);
    let map_y = select(p.map, py.map, py.ok);
    let exact = paint_read(i, p.map, map_x, map_y);
    var under = vec4f(0.0);
    if body_ring(i) {
        let run = body_row(i, 7u).xy;
        if p.map.x < run.x || p.map.x > run.y {
            under = paint_read(
                i,
                vec2f(paint_around(p.map.x, run), p.map.y),
                vec2f(paint_around(map_x.x, run), map_x.y),
                vec2f(paint_around(map_y.x, run), map_y.y),
            );
        }
    } else if p.on {
        // How far the body has turned off the view it was painted from:
        // its paint's centre now against the way to it.
        let u = body_row(i, 3u).xyz;
        let v = body_row(i, 4u).xyz;
        let off = 1.0 - dot(normalize(body_row(i, 0u).xyz), cross(u, v));
        let turned = smoothstep(1e-4, 1e-3, off);
        if turned > 0.0 {
            let solid = body_row(i, 8u).w;
            let reach = body_row(i, 4u).w;
            under = paint_read(i, paint_fill(p.map, solid, reach), paint_fill(map_x, solid, reach), paint_fill(map_y, solid, reach));
            under.a *= turned;
        }
    }
    let art = paint_over(exact, under);
    if art.a <= 0.0 {
        return out;
    }
    let n = normalize(p.n);
    let now = body_lit(i, p.x, n, apply.sky_sun.xyz);
    let then = body_lit(i, p.x, n, body_row(i, 5u).xyz);
    let f = clamp((now + 0.25) / (then + 0.25), 0.2, 1.5);
    let haze = smoothstep(-0.002, 0.04, d.z);
    out.t = p.t;
    out.colour = vec4f(art.rgb * f * haze, art.a * haze);
    return out;
}

// How far along unit d from o body i is met; -1 when it is not.
fn body_hit(i: u32, o: vec3f, d: vec3f) -> f32 {
    let cr = body_row(i, 0u);
    let ah = body_row(i, 1u);
    let q = o - cr.xyz;
    if !body_ring(i) {
        let tc = -dot(q, d);
        let near = q + d * tc;
        let h2 = cr.w * cr.w - dot(near, near);
        if h2 < 0.0 {
            return -1.0;
        }
        let t = tc - sqrt(h2);
        return select(-1.0, t, t > 0.0);
    }
    let a = ah.xyz;
    let dp = d - a * dot(d, a);
    let qp = q - a * dot(q, a);
    let aa = dot(dp, dp);
    if aa < 1e-9 {
        return -1.0;
    }
    let s = sqrt(aa);
    let u = dp / s;
    let tc = -dot(qp, u);
    let near = qp + u * tc;
    let h2 = cr.w * cr.w - dot(near, near);
    if h2 < 0.0 {
        return -1.0;
    }
    let h = sqrt(h2);
    let eps = 1e-4 * cr.w;
    let t0 = (tc - h) / s;
    let t1 = (tc + h) / s;
    let qa = dot(q, a);
    let da = dot(d, a);
    if t0 > eps && abs(qa + t0 * da) < ah.w {
        return t0;
    }
    if t1 > eps && abs(qa + t1 * da) < ah.w {
        return t1;
    }
    return -1.0;
}

// The nearest body along d from o but `skip`: (index, distance), or
// (-1, -1) for none.
fn body_first(o: vec3f, d: vec3f, skip: u32) -> vec2f {
    var best = vec2f(-1.0, 1e30);
    for (var i = 0u; i < body_count(); i++) {
        if i == skip {
            continue;
        }
        let t = body_hit(i, o, d);
        if t > 0.0 && t < best.y {
            best = vec2f(f32(i), t);
        }
    }
    if best.x < 0.0 {
        return vec2f(-1.0);
    }
    return best;
}

// A body with no paint (one added in Studio, or whose part had none: a
// named gap) along d, met at t: lit n.l by the sun above the air, a ring's
// floor with darker walls at its edges, a sphere with faint bands and a lit
// limb; premultiplied.
fn plain_layer(i: u32, d: vec3f, t: f32) -> vec4f {
    let cr = body_row(i, 0u);
    let ah = body_row(i, 1u);
    let look = body_row(i, 2u);
    let ring = body_ring(i);
    let x = d * t;
    let q = x - cr.xyz;
    let to_sun = apply.sky_sun.xyz;
    let n = body_normal(i, x, d);
    let light = apply.bodies[0].rgb;
    let eye_light = apply.bodies[1].rgb;
    var albedo = look.rgb;
    var rim = 0.0;
    if ring {
        // Across the band: the walls at its edges are darker; along it,
        // land and sea vary.
        let out_n = (q - ah.xyz * dot(q, ah.xyz)) / max(cr.w, 1e-6);
        let across = abs(dot(q, ah.xyz)) / max(ah.w, 1e-6);
        let along = atan2(dot(cross(ah.xyz, out_n), vec3f(0.0, 0.0, 1.0)), out_n.z);
        let mottle = fract(sin(floor(along * 240.0) * 12.9898) * 43758.5453);
        albedo = albedo * mix(0.45, 1.0, 1.0 - smoothstep(0.85, 0.98, across)) * (0.85 + 0.3 * mottle);
    } else {
        let lat = dot(n, ah.xyz);
        albedo = albedo * (1.0 + 0.08 * sin(lat * 18.0));
        rim = pow(1.0 - max(dot(n, -d), 0.0), 3.0);
    }
    let lambert = body_lit(i, x, n, to_sun);
    // The sky in front: as bright as the sun through the air at the eye.
    let day = clamp(dot(eye_light, vec3f(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    let ambient = apply.sky_floor.rgb + eye_light * 0.03;
    let lit = albedo * (light * lambert + ambient)
        + light * rim * 0.35 * smoothstep(-0.3, 0.3, dot(n, to_sun));
    // Into the horizon's haze; in a bright sky the air in front shows
    // through a dark side.
    // A ring's band is thousands of km off: its near foot (low in the sky)
    // fades into the sky's colour over about 17 degrees of elevation, as
    // distant air does, instead of standing crisp as a wall behind the
    // cliffs. A sphere keeps the short fade at the horizon.
    let haze = select(smoothstep(-0.002, 0.04, d.z), smoothstep(-0.002, 0.30, d.z), ring);
    let cover = haze * mix(1.0, 0.55, day * (1.0 - lambert));
    return vec4f(lit * haze, cover);
}

// The view's unit ray through the pixel at `frag`.
fn sky_ray(frag: vec2f) -> vec3f {
    let ndc = vec2f(
        2.0 * (frag.x - apply.rect.x) / apply.rect.z - 1.0,
        1.0 - 2.0 * (frag.y - apply.rect.y) / apply.rect.w,
    );
    return normalize(apply.forward.xyz
        + apply.right.xyz * ((ndc.x + apply.proj.z) / apply.proj.x)
        + apply.up.xyz * ((ndc.y + apply.proj.w) / apply.proj.y));
}

// The 3D sky's bodies over the sky, premultiplied, in place of the painted
// parts the sky draw leaves out (sky_bodies::hidden_parts), nearest first
// over the rest: a painted body as its part draws (paint_layer), so a soft
// painted edge and a see-through face show what is behind as the original
// did, another's shadow darkens it (the ring's band across the planet, the
// planet's round shadow on the arch, the near floor's on the far arch) and
// the arch overhead lit at night brightens; a body with no paint as
// plain_layer. The CPU mirrors are sky_bodies::seen and
// sky_bodies::paint_light.
@fragment
fn fs_sky_bodies(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(scene_depth, vec2i(frag.xy), 0);
    if stored < apply.depth.y || apply.sky_floor.w < 0.5 || body_count() == 0u {
        return vec4f(0.0);
    }
    let d = sky_ray(frag.xy);
    let d_x = sky_ray(frag.xy + vec2f(1.0, 0.0));
    let d_y = sky_ray(frag.xy + vec2f(0.0, 1.0));
    var layers: array<BodyLayer, 3>;
    var count = 0u;
    for (var i = 0u; i < body_count(); i++) {
        var layer = BodyLayer(-1.0, vec4f(0.0));
        if (body_flags(i) & 2u) != 0u {
            layer = paint_layer(i, d, d_x, d_y);
        } else {
            let t = body_hit(i, vec3f(0.0), d);
            if t > 0.0 {
                layer = BodyLayer(t, plain_layer(i, d, t));
            }
        }
        if layer.t > 0.0 {
            // Kept nearest first.
            var j = count;
            while j > 0u && layers[j - 1u].t > layer.t {
                layers[j] = layers[j - 1u];
                j--;
            }
            layers[j] = layer;
            count++;
        }
    }
    var out = vec4f(0.0);
    for (var j = 0u; j < count; j++) {
        out += (1.0 - out.a) * layers[j].colour;
    }
    // Under the fog the screen quad laid over the sky (row 2: premultiplied
    // colour, alpha), as the painted parts were: the quad left the sky
    // behind fogged, so the bodies over it are what the quad would have
    // made of them, their colour times one less the fog's alpha plus the
    // fog's colour where they cover.
    let fog = apply.bodies[2];
    return vec4f(out.rgb * (1.0 - fog.a) + fog.rgb * out.a, out.a);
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
    // A triangular blue-noise dither over two 8-bit steps: no bands and no
    // pattern in a faint haze.
    let dither = triangular(stbn(vec2u(q), u32(apply.depth.w)));
    return vec4f(max(r.rgb + dither / 255.0, vec3f(0.0)), r.a);
}
