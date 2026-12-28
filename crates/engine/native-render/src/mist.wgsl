// Mist (docs/engine/native-render/post/mist.md): a level's height fog and
// its placed and painted mists (`content::fog_doc::FogVolume`) as one
// volume in front of the camera. Appended to `clouds_noise.wgsl`, the sun's
// shadow chunk (`xps_sun`, `xps_sun_map`, `xps_sun_cmp`), the clouds' shadow
// (`clouds_over.wgsl`) and the curve of what is in the air (`air_shown.wgsl`).
//
//   cs_shade    a cell's share of the sun: the cascades and what the clouds
//               let through, jittered along the ray and blended with last
//               frame's, reprojected. Only this has a history, so a moving
//               lamp or mist leaves no trail.
//   cs_light    a cell's light: every mist there, lit by the sun or moon
//               through that share, by the level's lamps, the sky, and its
//               own glow. rgb the light a world unit gives, a what it takes.
//   cs_gather   front to back: rgb the light up to a cell's far side, a
//               what is left of the scene behind it.
//   fs_mist     over the scene: the volume at the pixel's depth; the blend
//               is scene * a + rgb.
//
// Depth is view depth, as the clouds' `t` and the W-buffer's stored * far.

const MISTS: u32 = 33u;
const LAMPS: u32 = 16u;
// The cells' depths: `reach (e^(MIST_CURVE u) - 1) / (e^MIST_CURVE - 1)`
// at share `u` of the slices, thin near the eye.
const MIST_CURVE: f32 = 4.5;
// How much of last frame's sun share a cell keeps.
const MIST_KEPT: f32 = 0.9;
// The mist's scattering of a lamp's light, nearly even. The sun's is each
// mist's own (`Mist.more.x`).
const MIST_LAMP: f32 = 0.2;
const MIST_PI: f32 = 3.14159265;
// A mist's colour is how it looks in its level's light, dark under a moon. Its
// droplets are not dark: a lamp in it shows as in a mist this bright, with as
// much of the lamp's own colour, and never more than so many times the mist's.
const LAMP_PALE: f32 = 0.5;
const LAMP_WHITE: f32 = 0.5;
const LAMP_GAIN: f32 = 5.0;
// A lamp in mist is a glow round it and a beam that dies along its way, and
// not a lit wall. At the lamp it is so many times its colour, half of that at
// this share of its reach, and falls by the square of the distance from there.
// The mist on the way takes this share of what it takes of a view through it:
// most of what is scattered goes on near the way it went.
const LAMP_NEAR: f32 = 2.5;
const LAMP_CORE: f32 = 0.2;
const LAMP_LOST: f32 = 0.5;
// The most light all the lamps at a place come to, so lamps that cross or
// stand at the eye do not white a dark level out.
const LAMP_MOST: f32 = 1.5;

struct Mist {
    place: vec4f,   // the box's middle x, y; 1 / its size x, y
    turn: vec4f,    // cosine, sine; the plan's layer, -1 for the whole level; the ground's lowest z, 0 with no ground
    height: vec4f,  // floor, ceiling, soft, thick
    colour: vec4f,  // the share given back, linear; 1 when shafts show in it
    gives: vec4f,   // its own light where it is opaque, linear; torn
    patches: vec4f, // how far the patches have blown x, y; 1 / their size; the seed's turn of the tile
    more: vec4f,    // how much brighter it is towards the sun (the phase's g); 1 when it keeps the others out; unused
}

struct Lamp {
    at: vec4f,     // world place; 1 / its radius
    colour: vec4f, // linear light; the cosine its cone is gone at, -1 for all round
    along: vec4f,  // the way it points; the cosine its cone is whole at
}

struct MistParams {
    eye: vec4f,     // the camera; its far depth
    ray0: vec4f,    // the ray through ndc (0, 0), unit along forward; the volume's reach
    ray_x: vec4f,   // its change per ndc x; the frame
    ray_y: vec4f,   // its change per ndc y; 1 when last frame's sun share holds
    rect: vec4f,    // the view in scene texels: x, y, width, height
    sun: vec4f,     // towards the sun or moon; the stored depth that is sky
    light: vec4f,   // its light, linear; how many mists
    sky: vec4f,     // the sky's mean light from above; how many lamps
    ground: vec4f,  // the light from below; 1 when the sun has cascades
    flash: vec4f,   // a strike's light from all round, linear; how much `air_by_day` takes of the rest
    prev: mat4x4f,  // last frame's world-to-clip
    shade: vec4f,   // the clouds' shadow (`clouds_over.wgsl`)
    shade_way: vec4f,
    mists: array<Mist, MISTS>,
    lamps: array<Lamp, LAMPS>,
}

@group(0) @binding(0) var<uniform> mp: MistParams;
@group(0) @binding(1) var mist_edge: sampler;
@group(0) @binding(2) var mist_tile: sampler;
// The placed mists' plans, a layer each: r how much (1 is all of it), g the
// ground's height over the mist's lowest.
@group(0) @binding(3) var plans: texture_2d_array<f32>;
// The clouds' shape volume: the noise that tears a mist into patches.
@group(0) @binding(4) var tears: texture_3d<f32>;
@group(0) @binding(5) var mist_depth: texture_depth_2d;
// What a pass reads of the last: the old sun share, the sun share, the
// lit cells or the gathered ones.
@group(0) @binding(6) var held: texture_3d<f32>;
@group(0) @binding(7) var into: texture_storage_3d<rgba16float, write>;
// What the clouds let through (`clouds::Clouds::shade`).
@group(0) @binding(8) var clouds_let: texture_2d<f32>;

// ---------------------------------------------------------------- the cells

fn cell_depth(u: f32) -> f32 {
    return mp.ray0.w * (exp(MIST_CURVE * u) - 1.0) / (exp(MIST_CURVE) - 1.0);
}

fn cell_share(depth: f32) -> f32 {
    return log(1.0 + max(depth, 0.0) / mp.ray0.w * (exp(MIST_CURVE) - 1.0)) / MIST_CURVE;
}

// The ray, unit along forward, through share `uv` of the view, y down.
fn mist_ray(uv: vec2f) -> vec3f {
    return mp.ray0.xyz + (2.0 * uv.x - 1.0) * mp.ray_x.xyz + (1.0 - 2.0 * uv.y) * mp.ray_y.xyz;
}

fn mist_phase(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * MIST_PI * pow(max(1.0 + g2 - 2.0 * g * c, 1e-6), 1.5));
}

// ---------------------------------------------------------------- the mists

// `FogVolume::thick_at`: what a world unit of mist `m` takes at `w`, torn
// by its patches. The plan stands still; the patches blow through it.
fn thick_at(m: Mist, w: vec3f, foot: f32) -> f32 {
    var over = 1.0;
    var up = w.z;
    if m.turn.z >= 0.0 {
        let d = w.xy - m.place.xy;
        let share = vec2f(d.x * m.turn.x + d.y * m.turn.y, d.y * m.turn.x - d.x * m.turn.y) * m.place.zw + 0.5;
        if any(share < vec2f(0.0)) || any(share > vec2f(1.0)) {
            return 0.0;
        }
        let plan = textureSampleLevel(plans, mist_edge, share, i32(m.turn.z), 0.0);
        over = plan.r;
        up -= m.turn.w + plan.g;
    }
    if over <= 0.0 || up < m.height.x || up >= m.height.y {
        return 0.0;
    }
    var top = 1.0;
    if m.height.z > 0.0 {
        top = min((m.height.y - up) / m.height.z, 1.0);
    }
    var left = 1.0;
    let torn = m.gives.w;
    if torn > 0.0 {
        // Two sizes of the billows, the small moved on by the large so they
        // do not slide as one sheet; flatter than wide, as mist lies.
        let q = vec3f(w.xy - m.patches.xy, 1.7 * w.z) * m.patches.z * 0.25 + m.patches.w;
        let lod = max(log2(max(foot * m.patches.z * 0.25 * f32(textureDimensions(tears).x), 1e-4)), 0.0);
        let broad = textureSampleLevel(tears, mist_tile, q, lod);
        let fine = textureSampleLevel(tears, mist_tile, q * 2.7 + vec3f(broad.g, broad.b, 0.0) * 0.15, lod + 1.4);
        let body = broad.r * 0.7 + fine.g * 0.3;
        left = mix(1.0, smoothstep(0.42, 0.78, body), torn);
    }
    return m.height.w * over * top * left;
}

// ---------------------------------------------------------------- the sun

fn cascade_lit(k: i32, layer: i32, at: vec4f, scale: f32) -> f32 {
    let xy = vec2f(dot(xps_sun.cascade[4 * k], at), dot(xps_sun.cascade[4 * k + 1], at));
    let z = dot(xps_sun.cascade[4 * k + 2], at);
    let edge = max(abs(xy.x), abs(xy.y));
    if edge >= 1.0 || z <= 0.0 || z >= 1.0 {
        return 1.0;
    }
    let uv = (xy * vec2f(0.5, -0.5) + 0.5) * scale;
    let lit = textureSampleCompareLevel(xps_sun_map, xps_sun_cmp, uv, layer, z);
    return mix(lit, 1.0, smoothstep(0.85, 1.0, edge));
}

fn sun_share(w: vec3f) -> f32 {
    if mp.ground.w < 0.5 || xps_sun.off.w == 0.0 {
        return 1.0;
    }
    let at = vec4f(w, 1.0);
    return min(cascade_lit(0, i32(xps_sun.split.z), at, 1.0), cascade_lit(1, 2, at, XPS_SUN_MOVING_SCALE));
}

fn clouds_share(w: vec3f) -> f32 {
    if mp.shade.w <= 0.0 {
        return 1.0;
    }
    let at = clouds_over_at(mp.shade, mp.shade_way, w);
    return 1.0 - clouds_over_lost(mp.shade, mp.shade_way, w, at, textureSampleLevel(clouds_let, mist_edge, at, 0.0).r);
}

@compute @workgroup_size(4, 4, 4)
fn cs_shade(@builtin(global_invocation_id) id: vec3u) {
    let n = textureDimensions(into);
    if any(id >= n) {
        return;
    }
    let uv = (vec2f(id.xy) + 0.5) / vec2f(n.xy);
    let ray = mist_ray(uv);
    let turn = fract(unit(hash3(vec3u(id.xy, 0u), 17u)) + mp.ray_x.w * 0.61803398875);
    let there = mp.eye.xyz + ray * cell_depth((f32(id.z) + turn) / f32(n.z));
    let now = sun_share(there) * clouds_share(there);
    var share = now;
    if mp.ray_y.w > 0.5 {
        let w = mp.eye.xyz + ray * cell_depth((f32(id.z) + 0.5) / f32(n.z));
        let clip = mp.prev * vec4f(w, 1.0);
        if clip.w > 1e-4 {
            let was = vec3f(0.5 + 0.5 * clip.x / clip.w, 0.5 - 0.5 * clip.y / clip.w, cell_share(clip.w));
            if all(was >= vec3f(0.0)) && all(was <= vec3f(1.0)) {
                share = mix(now, textureSampleLevel(held, mist_edge, was, 0.0).r, MIST_KEPT);
            }
        }
    }
    textureStore(into, id, vec4f(share, 0.0, 0.0, 1.0));
}

// ---------------------------------------------------------------- the light

// A lamp's light left at the share `far` of its reach, `through` the optical
// depth of the mist it came through.
fn lamp_left(far: f32, through: f32) -> f32 {
    let edge = max(1.0 - far * far, 0.0);
    let off = far / LAMP_CORE;
    return LAMP_NEAR * edge * edge / (1.0 + off * off) * exp(-LAMP_LOST * through);
}

// The light `x` of all the lamps, its hue kept and its brightest under
// `LAMP_MOST`.
fn lamps_held(x: vec3f) -> vec3f {
    return x / (1.0 + max(x.r, max(x.g, x.b)) / LAMP_MOST);
}

// `thick` is what a world unit of the mist there takes.
fn lamp_light(l: Lamp, w: vec3f, dir: vec3f, thick: f32) -> vec3f {
    let to = l.at.xyz - w;
    let dist = length(to);
    let left = lamp_left(dist * l.at.w, dist * thick);
    if left <= 0.0 {
        return vec3f(0.0);
    }
    let away = to / max(dist, 1e-4);
    let cone = select(smoothstep(l.colour.w, max(l.along.w, l.colour.w + 1e-3), dot(-away, l.along.xyz)), 1.0, l.colour.w <= -1.0);
    return l.colour.rgb * left * cone * 4.0 * MIST_PI * mist_phase(dot(dir, away), MIST_LAMP);
}

@compute @workgroup_size(4, 4, 4)
fn cs_light(@builtin(global_invocation_id) id: vec3u) {
    let n = textureDimensions(into);
    if any(id >= n) {
        return;
    }
    let ray = mist_ray((vec2f(id.xy) + 0.5) / vec2f(n.xy));
    let len = length(ray);
    let dir = ray / len;
    let near = cell_depth(f32(id.z) / f32(n.z));
    let far = cell_depth(f32(id.z + 1u) / f32(n.z));
    let w = mp.eye.xyz + ray * cell_depth((f32(id.z) + 0.5) / f32(n.z));
    let foot = (far - near) * len;
    var takes = 0.0;
    var gives = vec3f(0.0);
    // What a unit gives back of the light about it, and of the sun's: in
    // the mists the shafts show in, and in the ones they do not.
    var back = vec3f(0.0);
    var lamplit = vec3f(0.0);
    var shafted = vec3f(0.0);
    var even = vec3f(0.0);
    // The share the mists that keep others out leave of them.
    var kept = 1.0;
    let to_sun = dot(dir, mp.sun.xyz);
    for (var i = 0u; i < min(u32(mp.light.w), MISTS); i++) {
        let m = mp.mists[i];
        let t = thick_at(m, w, foot);
        if t <= 0.0 {
            continue;
        }
        if m.more.y > 0.5 {
            kept *= 1.0 - clamp(t, 0.0, 1.0);
            continue;
        }
        let some = m.colour.rgb * t;
        let sunward = some * 4.0 * MIST_PI * mist_phase(to_sun, m.more.x);
        takes += t;
        gives += m.gives.rgb * t;
        back += some;
        let bright = max(m.colour.r, max(m.colour.g, m.colour.b));
        lamplit += mix(some, vec3f(bright * t), LAMP_WHITE) * clamp(LAMP_PALE / max(bright, 1e-4), 1.0, LAMP_GAIN);
        shafted += sunward * m.colour.w;
        even += sunward * (1.0 - m.colour.w);
    }
    // What a unit takes with none kept out: over 0 where it takes any.
    let whole = takes;
    takes *= kept;
    if takes <= 0.0 {
        textureStore(into, id, vec4f(0.0));
        return;
    }
    let share = textureLoad(held, id, 0).r;
    // The sky from above and the ground's light from below, each half.
    let around = 0.5 * (mp.sky.rgb + mp.ground.rgb);
    var lamps = vec3f(0.0);
    for (var i = 0u; i < min(u32(mp.sky.w), LAMPS); i++) {
        lamps += lamp_light(mp.lamps[i], w, dir, takes);
    }
    lamps = lamps_held(lamps);
    // `air_by_day` is of mist one cannot see through.
    var day = back * around + mp.light.rgb * (shafted * share + even);
    if mp.flash.w > 0.0 {
        day = whole * air_by_day(day / whole, mp.flash.w);
    }
    let light = kept * (gives + day + back * mp.flash.rgb + lamplit * lamps);
    textureStore(into, id, vec4f(light, takes));
}

@compute @workgroup_size(8, 8, 1)
fn cs_gather(@builtin(global_invocation_id) id: vec3u) {
    let n = textureDimensions(into);
    if any(id.xy >= n.xy) {
        return;
    }
    let len = length(mist_ray((vec2f(id.xy) + 0.5) / vec2f(n.xy)));
    var light = vec3f(0.0);
    var left = 1.0;
    var near = 0.0;
    for (var z = 0u; z < n.z; z++) {
        let far = cell_depth(f32(z + 1u) / f32(n.z));
        let cell = textureLoad(held, vec3u(id.xy, z), 0);
        let through = exp(-cell.a * (far - near) * len);
        // What the cell gives, less what it takes of its own light.
        light += left * cell.rgb / max(cell.a, 1e-6) * (1.0 - through);
        left *= through;
        textureStore(into, vec3u(id.xy, z), vec4f(light, left));
        near = far;
    }
}

// ---------------------------------------------------------------- the scene

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let v = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(v[i], 0.0, 1.0);
}

@fragment
fn fs_mist(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let stored = textureLoad(mist_depth, vec2i(floor(pos.xy)), 0);
    let uv = (pos.xy - mp.rect.xy) / mp.rect.zw;
    // The sky is behind the whole volume.
    let depth = select(stored * mp.eye.w, mp.ray0.w, stored >= mp.sun.w);
    let n = f32(textureDimensions(held).z);
    let u = min(cell_share(depth), 1.0);
    // A texel holds the light up to its cell's far side: half a cell on.
    // In the first cell it comes up from nothing.
    let first = clamp(u * n, 0.0, 1.0);
    let got = textureSampleLevel(held, mist_edge, vec3f(uv, u - 0.5 / n), 0.0);
    let left = mix(1.0, got.a, first);
    let cover = 1.0 - left;
    if cover <= 1e-4 {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    // The mist's own light through the air's curve, then over the scene by its
    // cover: both are display values, as the game's fog is.
    let shown = air_shown(got.rgb / max(1.0 - got.a, 1e-4));
    // Up to a display step of noise either way, two throws to a channel: a
    // wide, faint glow shows no bands or rings.
    let at = vec2u(pos.xy);
    let one = vec3f(unit(hash3(vec3u(at, 0u), 29u)), unit(hash3(vec3u(at, 1u), 29u)), unit(hash3(vec3u(at, 2u), 29u)));
    let two = vec3f(unit(hash3(vec3u(at, 3u), 29u)), unit(hash3(vec3u(at, 4u), 29u)), unit(hash3(vec3u(at, 5u), 29u)));
    let grain = (one - two) / 255.0;
    return vec4f(shown * cover + grain, left);
}
