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
    aerial: vec4f,   // x: 1 when the sky passes lay the 3D sky's own air; z: 1 when a LUT is bound; w: its share (fog.aerial)
    // The painted sky's tint (atmosphere::SkyTint, volumes.rs ApplyBlock::sky):
    sky_zenith: vec4f,             // rgb the zenith's
    sky_toward: array<vec4f, 3>,   // rgb the horizon's rows towards the sun, at TINT_Z; [0].w 1 when the sky has a stars part, [1].w the star cut (0 with none)
    sky_away: array<vec4f, 3>,     // rgb the same away from it
    sky_glow: vec4f,               // rgb round the sun
    sky_floor: vec4f,              // rgb the night's floor; w 1 when the tint is drawn
    sky_sun: vec4f,                // xyz towards the sun; w the repaint's share
    sky_disc: vec4f,               // rgb the sun's disc at its core; w its radius, radians
    // The 3D sky's bodies (sky_bodies::rows): [0] w the count (x the noon
    // residual, 1 at the authored hour and 0 two hours off); [1] w 1 when the
    // bodies cut the sun (rgb the sun's light through the air at the eye);
    // then nine a body: centre+radius, axis+half-width (0 a sphere), flags (1
    // a ring, 2 painted, 4 the sky's tint comes after the bodies, so they
    // draw divided by it, 8 a ring with a band, 16 a moon with a painted
    // phase), a sphere's paint right now+its scale against its part's, its
    // paint up now, the sun its paint was painted under (turned with
    // it)+the part's first triangle, its part's tint, the part's right (a
    // ring's: its centre's direction)+its triangle count, the part's up (a
    // ring's: its axis)+its reach. Megametres about the eye, to scale.
    bodies: array<vec4f, 29>,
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
// map coordinates in the first three's w and the fourth's xyz), and body
// i's part's picture at 22 + i, sampled as the part's own picture stage
// samples it.
@group(0) @binding(19) var<storage, read> paint_tris: array<vec4f>;
@group(0) @binding(20) var paint_smp: sampler;
@group(0) @binding(22) var paint_pic0: texture_2d<f32>;
@group(0) @binding(23) var paint_pic1: texture_2d<f32>;
@group(0) @binding(24) var paint_pic2: texture_2d<f32>;
// The ring's band (sky_ring.rs): its part's art unrolled into a strip
// (u = arc, v = across), the tile cut from the strip's solid run, and per
// half degree round the arch (phi 0..2 pi) the band's width in half-widths
// and the strip's weight over the tile.
@group(0) @binding(25) var ring_strip: texture_2d<f32>;
@group(0) @binding(26) var ring_tile: texture_2d<f32>;
@group(0) @binding(27) var<storage, read> ring_table: array<vec4f>;
// The albedo of a body (a planet or a moon) painted with a phase
// (sky_phase.rs), in the picture's own coordinates: body 0's at 28, 1's at 31,
// 2's at 32.
@group(0) @binding(28) var paint_alb: texture_2d<f32>;
@group(0) @binding(31) var paint_alb1: texture_2d<f32>;
@group(0) @binding(32) var paint_alb2: texture_2d<f32>;
// The atmosphere's LUTs, the ones the lighting has (atmosphere.wgsl): the
// sky-view's radiance by world direction (192 x 108, u azimuth over 2 pi, v
// (1 - cos zenith) / 2) and the transmittance to the top of the air (256 x 64,
// u (mu + 1) / 2, v sqrt(h / H)). AIR_*, STAR_GAIN, NIGHT_AIR, K_MIN and
// FOOT_Z come from sky_compose::wgsl.
@group(0) @binding(29) var sky_view_lut: texture_2d<f32>;
@group(0) @binding(30) var trans_lut: texture_2d<f32>;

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

// atmosphere.wgsl's unit_to_uv: texel i at x = i / (n - 1).
fn unit_to_uv(x: vec2f, n: vec2u) -> vec2f {
    let size = vec2f(n);
    return 0.5 / size + x * (1.0 - 1.0 / size);
}

// The transmittance from the eye along elevation sine `z` to the top of the
// air (sky_compose::t_view).
fn trans_view(z: f32) -> vec3f {
    let x = vec2f((clamp(z, -1.0, 1.0) + 1.0) * 0.5, sqrt(clamp(AIR_EYE / AIR_SPAN, 0.0, 1.0)));
    return textureSampleLevel(trans_lut, paint_smp, unit_to_uv(x, textureDimensions(trans_lut)), 0.0).rgb;
}

// The light the air scatters in along the view ray d, from the live sun.
fn inscatter(d: vec3f) -> vec3f {
    let size = vec2f(textureDimensions(sky_view_lut));
    let u = fract(atan2(d.y, d.x) / TAU);
    let v = clamp((1.0 - clamp(d.z, -1.0, 1.0)) * 0.5, 0.5 / size.y, 1.0 - 0.5 / size.y);
    return textureSampleLevel(sky_view_lut, paint_smp, vec2f(u, v), 0.0).rgb;
}

// The ring's foot (sky_compose::foot): none on the horizon, whole from five
// degrees.
fn ring_foot(z: f32) -> f32 {
    return smoothstep(0.0, FOOT_Z, z);
}

// A body's through-air factor (sky_compose::body_through): its paint has the
// day's air by day, T_view as the dome gives way (apply.sky_zenith.w its
// share); the ring's is T_view squared and has no foot at any hour.
fn body_through(i: u32, z: f32) -> vec3f {
    let w = apply.sky_zenith.w;
    let t = trans_view(z);
    if body_ring(i) {
        return ring_foot(z) * (vec3f(w) + (1.0 - w) * t * t);
    }
    return vec3f(w) + (1.0 - w) * t;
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

// The painted dome's multiplier (sky_compose::dome_k): the tint by day and
// under the original sky (the dome's share 1), the dome's own texels at the
// star gain through the air as the 3D sky's night comes, never under K_MIN
// (a body drawn divided by it stays in range).
// sky_compose::star_phase, twinkle_strength and twinkle: a star's brightness
// by the game clock (apply.sky_glow.w, seconds), per sky direction cell, with
// the air's depth along the view (none in space).
fn star_cell(c: vec3i, strength: f32, sec: f32) -> vec3f {
    let u = vec3u(c);
    var h = (u.x * 73856093u) ^ (u.y * 19349663u) ^ (u.z * 83492791u);
    h = h ^ (h >> 13u);
    h = h * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    let phase = f32(h) / 4294967296.0 * TAU;
    var out = vec3f(1.0);
    for (var k = 0; k < 3; k++) {
        let p = phase + 0.6 * f32(k);
        out[k] = 1.0 + strength * 0.5 * (sin(TAU * sec / TWINKLE_P0 + p) + sin(TAU * sec / TWINKLE_P1 + 1.7 * p));
    }
    return out;
}

// sky_compose::twinkle_smooth: the eight lattice cells round the direction
// blended by the smoothstep of the position in the cell, so no cell edge is
// a step (a cell alone lit the sky in squares a few pixels across).
fn star_twinkle(d: vec3f, tv: vec3f) -> vec3f {
    let mean = clamp((tv.x + tv.y + tv.z) / 3.0, 1e-4, 1.0);
    let s = TWINKLE_AMP * clamp(-log(mean) * 3.0, 0.0, 1.0);
    if s <= 0.0 {
        return vec3f(1.0);
    }
    let sec = apply.sky_glow.w;
    let p = d * 256.0;
    let b = floor(p);
    let f = p - b;
    let t = f * f * (3.0 - 2.0 * f);
    let c = vec3i(b);
    let x00 = mix(star_cell(c, s, sec), star_cell(c + vec3i(1, 0, 0), s, sec), t.x);
    let x10 = mix(star_cell(c + vec3i(0, 1, 0), s, sec), star_cell(c + vec3i(1, 1, 0), s, sec), t.x);
    let x01 = mix(star_cell(c + vec3i(0, 0, 1), s, sec), star_cell(c + vec3i(1, 0, 1), s, sec), t.x);
    let x11 = mix(star_cell(c + vec3i(0, 1, 1), s, sec), star_cell(c + vec3i(1, 1, 1), s, sec), t.x);
    return mix(mix(x00, x10, t.y), mix(x01, x11, t.y), t.z);
}

fn sky_k(d: vec3f) -> vec3f {
    let w = apply.sky_zenith.w;
    if w >= 1.0 {
        return sky_tint(d);
    }
    let tv = trans_view(d.z);
    // apply.sky_toward[0].w 1: the sky has a stars part (sky_compose::night_gain).
    var night = vec3f(DOME_GAIN) * tv;
    if apply.sky_toward[0].w > 0.5 {
        // The stars' gain over what the cut pass leaves of a full star
        // (sky_compose::night_gain).
        night = vec3f(STAR_GAIN / (1.0 - clamp(apply.sky_toward[1].w, 0.0, 0.9))) * tv * star_twinkle(d, tv);
    }
    return max(mix(night, sky_tint(d), w), vec3f(K_MIN));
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
    return vec4f(sky_k(normalize(ray)), 1.0);
}

// The night's star cut (sky_compose::star_cut), drawn just before the tint
// on sky pixels: the stars part's texels lose (1 - w) * cut (a reverse
// subtract; the unorm target stops at 0), so the bitmap's faint background
// goes black and the bright points stay. Alpha is kept (the night bodies'
// visibility). Nothing by day, or with no stars part.
@fragment
fn fs_sky_star_cut(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(scene_depth, vec2i(frag.xy), 0);
    let w = apply.sky_zenith.w;
    if stored < apply.depth.y || apply.sky_floor.w < 0.5 || w >= 1.0 || apply.sky_toward[0].w < 0.5 {
        return vec4f(0.0);
    }
    return vec4f(vec3f((1.0 - w) * clamp(apply.sky_toward[1].w, 0.0, 0.9)), 0.0);
}

// The air laid over the whole sky, bodies included (sky_compose::air_add):
// the in-scatter of the live sun and the night's floor, by the share the
// dome gave up. Added to the colour; none by day.
@fragment
fn fs_sky_air(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(scene_depth, vec2i(frag.xy), 0);
    let w = apply.sky_zenith.w;
    if stored < apply.depth.y || apply.sky_floor.w < 0.5 || w >= 1.0 {
        return vec4f(0.0);
    }
    let d = sky_ray(frag.xy);
    return vec4f((1.0 - w) * (inscatter(d) + NIGHT_AIR * apply.sky_floor.rgb), 0.0);
}

// The night sky's floor (sky_compose::night_floor): the night's floor
// colour at NIGHT_FLOOR's luminance, by the share the dome gave up, laid as
// a max after the air, so a sky already brighter (stars, ringshine, a lit
// dome) is left as it is and the darkest map's night still reads
// blue-black. Alpha 0: the max keeps the scene's.
@fragment
fn fs_sky_floor(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(scene_depth, vec2i(frag.xy), 0);
    let w = apply.sky_zenith.w;
    if stored < apply.depth.y || apply.sky_floor.w < 0.5 || w >= 1.0 {
        return vec4f(0.0);
    }
    let f = apply.sky_floor.rgb;
    let l = dot(f, vec3f(0.2126, 0.7152, 0.0722));
    var hue = vec3f(0.86, 1.03, 1.39);
    if l > 1e-6 {
        hue = f / l;
    }
    return vec4f((1.0 - w) * NIGHT_FLOOR * hue, 0.0);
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
    // Behind a body of the 3D sky: the ring, the planet or the moon, while a
    // clock turns them (header row 1's w; with none the sun is the sky's
    // as painted and no body hides it).
    if apply.bodies[1].w > 0.5 && body_first(vec3f(0.0), d, 99u).x >= 0.0 {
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
    return apply.bodies[2u + 9u * i + k];
}

// Body i's flags (sky_bodies::rows): 1 a ring, 2 painted, 4 the sky's tint
// is laid after the bodies (a sky cut into runs), so they take its inverse.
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

// The light on bodies (sky_bodies::light_at, `soft_lit`, `sun_through`).
// The terminator is soft: a body's share of the sun is 0 at cosine -0.1 and
// 1 from 0.25. The sun's light is the star's through space, white.
const SOFT_LOW: f32 = -0.2;
const SOFT_SPAN: f32 = 0.65;
const SHINE_FLOOR: f32 = 0.03;
const SHINE_PLANET: f32 = 1.8;
const L_MIN: f32 = 0.15;
// sky_bodies::EARTHSHINE: a phased body's dark-side light floor.
const EARTHSHINE: f32 = 0.06;
// sky_bodies::EARTHSHINE_FALLOFF, BAND_FULL.
const EARTHSHINE_FALLOFF: f32 = 0.75;
const BAND_FULL: f32 = 0.08;

// sky_bodies::earthshine: the dark side's light by the surface's cosine to
// the eye, darkest at the limb.
fn earthshine(facing: f32) -> f32 {
    return EARTHSHINE * pow(clamp(facing, 0.0, 1.0), EARTHSHINE_FALLOFF);
}

// sky_bodies::terminator_band: the reddened glow lies on the lit side only.
fn terminator_band(ndl: f32) -> f32 {
    let t = clamp(ndl / BAND_FULL, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn soft_lit(ndl: f32) -> f32 {
    let t = clamp((ndl - SOFT_LOW) / SOFT_SPAN, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// The sun's light on a body: through space, white at the body's authored
// brightness, never reddened or scaled by our air or the dome's share.
fn sun_through(ndl: f32) -> vec3f {
    let t = soft_lit(ndl);
    let rim = 4.0 * t * (1.0 - t) * terminator_band(ndl);
    return vec3f(1.0, 1.0 - 0.35 * rim, 1.0 - 0.6 * rim);
}

// The planet: the largest sphere, 99 with none.
fn planet_index() -> u32 {
    var best = 99u;
    var radius = 0.0;
    for (var j = 0u; j < body_count(); j++) {
        let r = body_row(j, 0u).w;
        if !body_ring(j) && r > radius {
            radius = r;
            best = j;
        }
    }
    return best;
}

// The light on body i at x (normal n) with the sun towards s: the sun's
// colour times its soft share (0 in another body's shadow: the planet's on
// the ring, the ring's band on the planet, the near floor's on the far arch;
// the ring's band may shade itself, a sphere never does), plus the floor and
// the planet's shine on the ring and the moon (the planet's lit share seen
// from x, by the cosine of its face to the planet).
fn body_light(i: u32, x: vec3f, n: vec3f, s: vec3f) -> vec3f {
    let ndl = dot(n, s);
    var sun = vec3f(0.0);
    if ndl > SOFT_LOW {
        let skip = select(i, 99u, body_ring(i));
        let r = body_row(i, 0u).w;
        if body_first(x + n * (1e-3 * r), s, skip).x < 0.0 {
            sun = sun_through(ndl) * soft_lit(ndl);
        }
    }
    var shine = SHINE_FLOOR;
    let p = planet_index();
    if p != 99u && p != i {
        let cp = body_row(p, 0u);
        let v = cp.xyz - x;
        let dist = max(length(v), 1e-3);
        let phase = 0.5 * (1.0 + dot(s, normalize(x - cp.xyz)));
        let facing = max(dot(n, v / dist), 0.0);
        shine += SHINE_PLANET * (cp.w / dist) * (cp.w / dist) * phase * facing;
    }
    return sun + vec3f(shine);
}

// Where a ray from the eye meets body i's surface in closed form: the
// ring at the cylinder's far root (the eye stands on it), a sphere at its
// near side or, past the limb, at the closest approach (n then the offset
// from the centre in radii). The light and the order of the bodies use it;
// the picture is read from the part's own triangles (paint_layer).
struct Surface {
    ok: bool,
    t: f32,
    n: vec3f,
}

fn body_surface(i: u32, d: vec3f) -> Surface {
    var s: Surface;
    s.ok = false;
    let cr = body_row(i, 0u);
    if body_ring(i) {
        let a = body_row(i, 1u).xyz;
        let dp = d - a * dot(d, a);
        let dd = dot(dp, dp);
        if dd < 1e-9 {
            return s;
        }
        let t = 2.0 * dot(dp, cr.xyz) / dd;
        if t <= 0.0 {
            return s;
        }
        s.t = t;
        s.n = body_normal(i, d * t, d);
        s.ok = true;
        return s;
    }
    let tc = dot(d, cr.xyz);
    if tc <= 0.0 {
        return s;
    }
    let q = (d * tc - cr.xyz) / cr.w;
    let q2 = dot(q, q);
    s.t = tc;
    s.n = q;
    if q2 < 1.0 {
        s.t = tc - cr.w * sqrt(1.0 - q2);
        s.n = (d * s.t - cr.xyz) / cr.w;
    }
    s.ok = true;
    return s;
}

// The ray the part was painted along that lands where unit d is seen on
// body i (sky_paint::authored_ray): the part's triangles are the sky
// model's, about the eye, and always face it. A ring turns by the rotation
// from the painted ring's frame (rows 7 and 8: its centre's direction and
// axis) to its own (rows 0 and 1). A sphere's card is carried on its
// gnomonic plane: d's point on the plane of its right and up now (rows 3
// and 4, the scale k in row 3's w), taken to the part's own right and up
// (rows 7 and 8) over k, so a moved, resized or orbiting body carries the
// card with it. w is -1 for none (behind a sphere's plane).
fn paint_ray(i: u32, d: vec3f) -> vec4f {
    let pa = body_row(i, 7u).xyz;
    let pb = body_row(i, 8u).xyz;
    if body_ring(i) {
        let e1 = normalize(body_row(i, 0u).xyz);
        let a = body_row(i, 1u).xyz;
        let e2 = cross(a, e1);
        let p2 = cross(pb, pa);
        return vec4f(normalize(pa * dot(d, e1) + pb * dot(d, a) + p2 * dot(d, e2)), 1.0);
    }
    let u = body_row(i, 3u);
    let v = body_row(i, 4u).xyz;
    let z = dot(d, cross(u.xyz, v));
    if z <= 1e-4 {
        return vec4f(0.0, 0.0, 0.0, -1.0);
    }
    let g = vec2f(dot(d, u.xyz), dot(d, v)) / (z * u.w);
    return vec4f(normalize(cross(pa, pb) + pa * g.x + pb * g.y), 1.0);
}

// Whether painted ray r is within the part's reach (sky_paint::in_reach),
// so most of the sky skips its triangles: a ring's within row 8's w
// (its band's half-width times the part's farthest triangle, over its
// radius) either side of the painted ring's middle; a sphere's within row
// 8's w of its centre on the gnomonic plane (the card's farthest corner).
fn paint_reach(i: u32, r: vec3f) -> bool {
    let pa = body_row(i, 7u).xyz;
    let pb = body_row(i, 8u);
    if body_ring(i) {
        let dp = r - pb.xyz * dot(r, pb.xyz);
        let dd = dot(dp, dp);
        if dd < 1e-9 {
            return false;
        }
        let t = 2.0 * dot(dp, pa) / dd;
        if t <= 0.0 {
            return false;
        }
        return abs(dot(r * t - pa, pb.xyz)) <= pb.w;
    }
    let z = dot(r, cross(pa, pb.xyz));
    if z <= 1e-4 {
        return false;
    }
    return length(vec2f(dot(r, pa), dot(r, pb.xyz))) / z <= pb.w;
}

// Where the parts' triangle k's plane meets ray r from the eye: the
// weights of its second and third corners (xy), z 1 inside the triangle
// and -1 not (sky_paint::through).
fn paint_weights(k: u32, r: vec3f) -> vec3f {
    let a = paint_tris[4u * k].xyz;
    let e1 = paint_tris[4u * k + 1u].xyz - a;
    let e2 = paint_tris[4u * k + 2u].xyz - a;
    let pv = cross(r, e2);
    let det = dot(e1, pv);
    if abs(det) < 1e-12 {
        return vec3f(0.0, 0.0, -1.0);
    }
    let sv = -a;
    let u = dot(sv, pv) / det;
    let qv = cross(sv, e1);
    let v = dot(r, qv) / det;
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

// Body i's part's picture at st, its footprint (dx, dy) as the
// neighbouring pixels' rays give it.
fn albedo_sample(i: u32, st: vec2f, dx: vec2f, dy: vec2f) -> vec4f {
    switch i {
        case 0u: {
            return textureSampleGrad(paint_alb, paint_smp, st, dx, dy);
        }
        case 1u: {
            return textureSampleGrad(paint_alb1, paint_smp, st, dx, dy);
        }
        default: {
            return textureSampleGrad(paint_alb2, paint_smp, st, dx, dy);
        }
    }
}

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

// One body along a pixel's ray: its distance (-1 none) and what it draws
// there, premultiplied.
struct BodyLayer {
    t: f32,
    colour: vec4f,
}

// The retail triangles of body i's part along d (d_x and d_y the next
// pixels' rays across and down): its own triangles, in the order the sky
// drew them, each with its own texture coordinates, picture, combiner tint
// (sky_paint::Look: t3 = picture * tint; colour t3.rgb * t3.a, cover t3.a)
// and blend (one, one minus source alpha), so the part draws exactly as the
// retail sky drew it and ends where its triangles end. Premultiplied; 0
// outside the part's reach.
// Whether triangles a and b of the paint share an edge: two corners the same
// to a millionth of their distance (sky_compose::shares_edge).
fn paint_shares_edge(a: u32, b: u32) -> bool {
    var same = 0u;
    for (var m = 0u; m < 3u; m++) {
        let pa = paint_tris[4u * a + m].xyz;
        for (var n = 0u; n < 3u; n++) {
            let dq = pa - paint_tris[4u * b + n].xyz;
            if dot(dq, dq) <= 1e-10 * (1.0 + dot(pa, pa)) {
                same++;
            }
        }
    }
    return same >= 2u;
}

fn paint_art(i: u32, d: vec3f, d_x: vec3f, d_y: vec3f, albedo: bool) -> vec4f {
    let ray = paint_ray(i, d);
    if ray.w < 0.0 || !paint_reach(i, ray.xyz) {
        return vec4f(0.0);
    }
    let ray_x = paint_ray(i, d_x);
    let ray_y = paint_ray(i, d_y);
    let first = u32(body_row(i, 5u).w + 0.5);
    let count = u32(body_row(i, 7u).w + 0.5);
    let tint = body_row(i, 6u);
    var art = vec4f(0.0);
    // A ray on the edge two of the part's triangles share is accepted by both
    // (their tolerance): the second is the same edge, not another layer
    // (sky_compose::edge_blends_with). A triangle that shares no edge with
    // the last one blended on an edge is a layer of its own.
    var has_edge = false;
    var last_edge = 0u;
    for (var j = 0u; j < count; j++) {
        let k = first + j;
        let w = paint_weights(k, ray.xyz);
        if w.z < 0.0 {
            continue;
        }
        let edge = min(min(w.x, w.y), 1.0 - w.x - w.y) < EDGE_BAND;
        if edge && has_edge && paint_shares_edge(last_edge, k) {
            continue;
        }
        if edge {
            has_edge = true;
            last_edge = k;
        }
        let st = paint_st(k, w.xy);
        var st_x = st;
        var st_y = st;
        if ray_x.w > 0.0 {
            st_x = paint_st(k, paint_weights(k, ray_x.xyz).xy);
        }
        if ray_y.w > 0.0 {
            st_y = paint_st(k, paint_weights(k, ray_y.xyz).xy);
        }
        var picture = vec4f(0.0);
        if albedo {
            picture = albedo_sample(i, st, st_x - st, st_y - st);
        } else {
            picture = paint_sample(i, st, st_x - st, st_y - st);
        }
        let t3 = clamp(picture * tint, vec4f(0.0), vec4f(1.0));
        art = vec4f(t3.rgb * t3.a, t3.a) + (1.0 - t3.a) * art;
    }
    return art;
}

const TAU: f32 = 6.28318531;

// Ring i's band coordinates of point x from the eye (sky_ring::coords): phi,
// the angle about the axis from the eye, 0..2 pi (pi overhead), and z, the
// distance across along the axis.
fn ring_coords(i: u32, x: vec3f) -> vec2f {
    let cr = body_row(i, 0u);
    let a = body_row(i, 1u).xyz;
    let p0 = -normalize(cr.xyz);
    let p1 = cross(a, p0);
    let q = x - cr.xyz;
    var phi = atan2(dot(q, p1), dot(q, p0));
    if phi < 0.0 {
        phi += TAU;
    }
    return vec2f(phi, dot(q, a));
}

// The band's width ratio (x) and strip weight (y) at phi, between bins.
fn ring_row(phi: f32) -> vec2f {
    let f = phi / TAU * 720.0 - 0.5;
    let b = floor(f);
    let i0 = u32(i32(b) + 720) % 720u;
    let i1 = u32(i32(b) + 721) % 720u;
    return mix(ring_table[i0].xy, ring_table[i1].xy, f - b);
}

// The large slow mask that mixes the tile's two offsets (sky_ring::slow_mask).
fn ring_mask(phi: f32, period: f32) -> f32 {
    let x = phi / max(period, 1e-6);
    let m = 0.5 + 0.25 * sin(TAU * x / 7.3 + 0.7) + 0.25 * sin(TAU * x / 12.1 + 2.1);
    let t = clamp((m - 0.1) / 0.8, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// The band's own colour at (phi, v), v the distance across in half-widths of
// the body: under the painted span the strip, handed over to the tile at its
// ends (the strip's weight q), and everywhere else the tile laid at two
// offsets mixed by the slow mask. The neighbouring pixels' (phi, v) give the
// footprint.
fn ring_art(i: u32, c: vec2f, c_x: vec2f, c_y: vec2f, hw: f32) -> vec3f {
    let strip = body_row(i, 3u);
    let rows = body_row(i, 4u).x;
    let q = ring_row(c.x).y;
    let y = c.y / hw / (2.0 * rows) + 0.5;
    let y_x = c_x.y / hw / (2.0 * rows) + 0.5 - y;
    let y_y = c_y.y / hw / (2.0 * rows) + 0.5 - y;
    // The tile, at two offsets.
    let tx = (c.x - strip.w) / strip.z;
    let dx = (c_x.x - c.x) / strip.z;
    let dy = (c_y.x - c.x) / strip.z;
    let a = textureSampleGrad(ring_tile, paint_smp, vec2f(tx, y), vec2f(dx, y_x), vec2f(dy, y_y)).rgb;
    let b = textureSampleGrad(ring_tile, paint_smp, vec2f(tx + 0.6618, y), vec2f(dx, y_x), vec2f(dy, y_y)).rgb;
    var colour = mix(a, b, ring_mask(c.x, strip.z));
    if q > 0.0 {
        // Past the strip's ends (the handoff beyond the painted span,
        // sky_ring::table_of) the end columns, which hold the art's end
        // colour; clamped off the edge texels so the repeating sampler does
        // not blend them with the far end.
        let sx = clamp((c.x - strip.x) / strip.y, 0.002, 0.998);
        let s = textureSampleGrad(ring_strip, paint_smp, vec2f(sx, y), vec2f((c_x.x - c.x) / strip.y, y_x), vec2f((c_y.x - c.x) / strip.y, y_y)).rgb;
        colour = mix(colour, s, q);
    }
    return colour;
}

// Painted body i along d (d_x and d_y the next pixels' rays across and
// down), premultiplied, at the part's own pixels as the retail sky drew
// them (paint_art). A ring is a band all round the arch beneath them,
// opaque, holding the same art unrolled (ring_art), so a painted end that
// fades hands over to identical art; its edges are the law's width blended
// into the art's (sky_ring::ratio_at), smooth to a pixel. Lit by the live
// sun (body_light) against the sun it was painted under, with the noon
// residual so that at the authored hour it is exactly as painted. Into the
// horizon's haze.
fn paint_layer(i: u32, d: vec3f, d_x: vec3f, d_y: vec3f) -> BodyLayer {
    var out = BodyLayer(-1.0, vec4f(0.0));
    var art = paint_art(i, d, d_x, d_y, false);
    let s = body_surface(i, d);
    if !s.ok {
        return out;
    }
    if body_ring(i) && (body_flags(i) & 8u) != 0u {
        let hw = body_row(i, 1u).w;
        let x = d * s.t;
        let c = ring_coords(i, x);
        let sx = body_surface(i, d_x);
        let sy = body_surface(i, d_y);
        var c_x = c;
        var c_y = c;
        if sx.ok {
            c_x = ring_coords(i, d_x * sx.t);
        }
        if sy.ok {
            c_y = ring_coords(i, d_y * sy.t);
        }
        let half = ring_row(c.x).x * hw;
        let foot = max(abs(c_x.y - c.y), abs(c_y.y - c.y));
        let cover = clamp((half - abs(c.y)) / max(foot, 1e-6) * 0.5 + 0.5, 0.0, 1.0);
        // The retail triangles end where the band does: they are laid across
        // the band's own width (not scaled with an edited one), and past the
        // profile they would be a second edge.
        // The art over the band's opaque fill first, the edge's coverage
        // applied once to the two (sky_ring::edge_composite): opaque art at
        // half coverage is half, not three quarters.
        if cover > 0.0 {
            let band = ring_art(i, c, c_x, c_y, hw);
            art = (art + (1.0 - art.a) * vec4f(band, 1.0)) * cover;
        } else {
            art = vec4f(0.0);
        }
    }
    // A moon painted with a phase: its albedo, whole, lit live.
    var albedo = vec4f(0.0);
    let phased = (body_flags(i) & 16u) != 0u;
    if phased {
        albedo = paint_art(i, d, d_x, d_y, true);
    }
    if art.a <= 0.0 && albedo.a <= 0.0 {
        return out;
    }
    let x = d * s.t;
    let n = normalize(s.n);
    // The model against the paint: out = model(now) + w (paint - model(authored)),
    // w the noon residual (1 at the authored hour, 0 two hours off), the paint
    // taken as the albedo lit by the sun it was painted under; exactly the
    // paint at the authored hour (sky_bodies::gain).
    let l_now = body_light(i, x, n, apply.sky_sun.xyz);
    let l_then = body_light(i, x, n, body_row(i, 5u).xyz);
    let w = apply.bodies[0].x;
    var rgb = vec3f(0.0);
    var alpha = art.a;
    if phased {
        // Earthshine: the light never falls under the floor, so the dark side
        // reads as a dim full disc (the same floor at the painter's sun keeps
        // the authored hour exact).
        // The floor falls off toward the limb (sky_bodies::earthshine), so the
        // dark half shades as a sphere.
        let e = earthshine(dot(n, -d));
        let e_now = max(l_now, vec3f(e));
        let e_then = max(l_then, vec3f(e));
        rgb = albedo.rgb * e_now + w * (art.rgb - albedo.rgb * e_then);
        alpha = albedo.a + w * (art.a - albedo.a);
    } else {
        let denom = max(l_then, vec3f(L_MIN));
        // Never brighter than the art's own lit side (sky_bodies::GAIN_MAX).
        // (sky_bodies::gain: the sum too is held to the art's own lit side.)
        rgb = art.rgb * min(min(l_now / denom, vec3f(1.0)) + w * (vec3f(1.0) - l_then / denom), vec3f(1.0));
        // A solid sphere is opaque at night (sky_compose::night_solid): the
        // day paint's veil is the day's air, and a star behind a half-alpha
        // interior would show through it.
        if !body_ring(i) && art.a > 1e-4 {
            let a2 = night_solid(art.a, apply.sky_zenith.w);
            rgb = rgb * (a2 / art.a);
            alpha = a2;
        }
    }
    // Through the air to the eye, the ring's foot gone into the haze.
    let through = body_through(i, d.z);
    out.t = s.t;
    out.colour = vec4f(max(rgb, vec3f(0.0)) * through, alpha * select(1.0, ring_foot(d.z), body_ring(i)));
    return out;
}

// sky_compose::night_solid.
fn night_solid(a: f32, dome: f32) -> f32 {
    let solid = smoothstep(SOLID_LOW, SOLID_FULL, a);
    return a + (1.0 - clamp(dome, 0.0, 1.0)) * (solid - a);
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
    if t0 > eps && abs(qa + t0 * da) < ring_half(i, o + d * t0) {
        return t0;
    }
    if t1 > eps && abs(qa + t1 * da) < ring_half(i, o + d * t1) {
        return t1;
    }
    return -1.0;
}

// Ring i's half-width at the point x (from the eye): the band's own profile
// (sky_bodies::ring_ratio over the table the paint publishes) times the
// body's half-width, so the visible edges, the painted triangles, the sun's
// disc, the shadows and the eclipse (sky_bodies::Placed::hit_with) are cut by
// one outline. Flag 32 a ring with a band; 64 a ring worn with none (its
// triangles alone, no cylinder); neither: the constant band.
fn ring_half(i: u32, x: vec3f) -> f32 {
    let hw = body_row(i, 1u).w;
    let f = body_flags(i);
    if (f & 32u) != 0u {
        return hw * ring_row(ring_coords(i, x).x).x;
    }
    if (f & 64u) != 0u {
        return 0.0;
    }
    return hw;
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
// the arch overhead lit at night brightens. A body with no paint (a part
// that did not load, or one added in Studio) draws nothing: the bodies come
// only from the level's own sky model. The CPU mirrors are
// sky_bodies::seen and sky_bodies::light_at.
fn sky_bodies_color(frag: vec4f, hole_only: bool) -> vec4f {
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
        // The night's hole pass draws only the bodies of its stage (row 2's
        // x, set by volumes_gpu::encode_sky).
        let wanted = !hole_only || body_row(i, 2u).x > 0.5;
        if wanted && (body_flags(i) & 2u) != 0u {
            layer = paint_layer(i, d, d_x, d_y);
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
    if (body_flags(0u) & 4u) != 0u {
        // The tint comes after every run and body, as it came after the
        // unsplit sky; the bodies were never under it.
        out = vec4f(out.rgb / max(sky_k(d), vec3f(K_MIN)), out.a);
    }
    return out;
}

@fragment
fn fs_sky_bodies(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    return sky_bodies_color(frag, false);
}

// The night's bodies (sky_compose::night_body): laid once after the tint, with
// the target's alpha the share of each body the clouds drawn since its stage
// left (fs_sky_hole). Unpremultiplied, blended (DstAlpha, One), so the colour
// added is body * cover * (1 - cloud alpha): never divided by the tint's small
// multiplier.
@fragment
fn fs_sky_bodies_night(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let b = sky_bodies_color(frag, false);
    if b.a <= 0.0 {
        return vec4f(0.0);
    }
    return vec4f(min(b.rgb / b.a, vec3f(1.0)), b.a);
}

// The night's hole at a body's own stage: rgb 0 with the body's cover as alpha,
// blended (SrcAlpha, OneMinusSrcAlpha) so what the sky drew so far is cut away
// where the body stands, and the alpha channel records how much of the body is
// visible (sky_compose::hole). A pixel that is not sky is left whole.
@fragment
fn fs_sky_hole(@builtin(position) frag: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(scene_depth, vec2i(frag.xy), 0);
    if stored < apply.depth.y || apply.sky_floor.w < 0.5 {
        discard;
    }
    return vec4f(0.0, 0.0, 0.0, sky_bodies_color(frag, true).a);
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
    // Under the 3D sky the sky passes laid its own air over a sky pixel
    // (apply.aerial.x 1: sky_compose::sky_aerial_share), so the slice takes
    // only the dome's share of it: the air is applied once.
    var share = apply.aerial.w;
    if sky && apply.aerial.x > 0.5 {
        share = share * clamp(apply.sky_zenith.w, 0.0, 1.0);
    }
    if apply.aerial.z > 0.5 && share > 0.0 {
        let uv = (frag.xy - apply.rect.xy) / max(apply.rect.zw, vec2f(1.0));
        let a = aerial_at(uv, select(w, apply.depth.z, sky));
        let ta = mix(1.0, clamp(a.a, 0.0, 1.0), share);
        r = vec4f(r.rgb * ta + a.rgb * share, r.a * ta);
    }
    // A triangular blue-noise dither over two 8-bit steps: no bands and no
    // pattern in a faint haze.
    let dither = triangular(stbn(vec2u(q), u32(apply.depth.w)));
    return vec4f(max(r.rgb + dither / 255.0, vec3f(0.0)), r.a);
}
