// What falls through a level's air (docs/engine/native-render/post/weather.md):
// rain, snow and ash, and its lightning. Appended to `clouds_noise.wgsl` for
// its hash and `air_shown.wgsl` for its curve. All of it is one pass over the
// scene's colour, in this order.
//
//   fs_flash    a strike on what one sees of the level: times what is there.
//   fs_glow     and in the sky about it: added.
//   bolt        the bolt of a near one, a strip to each piece.
//   fs_sheets   what falls past the boxes: a few upright sheets that stand
//               still in the world, each a pattern that the air carries.
//   thing       the drops, flakes and ashes of the two boxes round the eye, a
//               quad each. Where one is comes from its number and the clock.
//
// Depth is view depth, as the mist's: the W-buffer's stored * far. Nothing
// writes depth, so each shader tests against the scene's itself.

const LAMPS: u32 = 8u;
// The mist's cells (`mist.wgsl`).
const MIST_CURVE: f32 = 4.5;
const PI: f32 = 3.14159265;

const RAIN: u32 = 0u;
const SNOW: u32 = 1u;
const ASH: u32 = 2u;

// How thick a drop is drawn, in world units: about a centimetre.
const DROP: f32 = 0.0035;
// The first sheet stands at least so far off over the ground, and the next
// ones so far behind each other.
const SHEET_FIRST: f32 = 10.0;
const SHEET_STEP: f32 = 14.0;
// A sheet is not drawn past this.
const SHEET_FURTHEST: f32 = 180.0;
// The pieces of a bolt, its branches and the pieces of one.
const BOLT_PIECES: u32 = 24u;
const BRANCH_PIECES: u32 = 8u;

struct Kind {
    carried: array<vec4f, 8>, // how far the air has carried it, in boxes; its pace. Four of the near box, four of the wide one
    goes: vec4f,              // the way it goes, units a second; its size
    colour: vec4f,            // the share of light given back, linear; how much of it hides what is behind it
    sheet: vec4f,             // how far a sheet's pattern is carried; unused
    cell: vec4f,              // a sheet's cell across and up; the amount; the share that are embers
}

struct Lamp {
    at: vec4f,     // world place; 1 / its reach
    colour: vec4f, // linear
}

struct Params {
    clip: mat4x4f,  // world to clip; w is view depth
    eye: vec4f,     // the camera; its far depth
    ray0: vec4f,    // the ray through ndc (0, 0), unit along forward; how deep the mist's cells go, 0 with none
    ray_x: vec4f,   // its change per ndc x; how many sheets
    ray_y: vec4f,   // its change per ndc y; how wide a texel is a unit off
    rect: vec4f,    // the view in scene texels: x, y, width, height
    right: vec4f,   // the camera's right; seconds
    up: vec4f,      // its up; how much `air_by_day` takes of the light
    sun: vec4f,     // towards the sun or moon; the stored depth that is sky
    light: vec4f,   // its light, linear; how many lamps
    sky: vec4f,     // the sky's light from above
    ground: vec4f,  // the light from below
    flash: vec4f,   // a strike's light in the air, linear; how much it brightens the level
    strike: vec4f,  // where the brightest strikes, x and y; how far off; how bright
    bolt: vec4f,    // its shape, as bits; unused
    tint: vec4f,    // the colour of an ember, linear; unused
    haze: vec4f,    // where the fog starts and is full, and how much it hides there
    roof: vec4f,    // the roofs' lowest corner; 1 / a cell; 1 when there are any
    corners: array<vec4f, 2>, // each box's lowest corner; its width
    kinds: array<Kind, 3>,
    lamps: array<Lamp, LAMPS>,
}

@group(0) @binding(0) var<uniform> fp: Params;
@group(0) @binding(1) var scene_stored: texture_depth_2d;
// The highest thing over each cell of the level (`falling::Roofs`).
@group(0) @binding(2) var roofs: texture_2d<f32>;
// What the mist gathered in this view: a is what is left of what is behind.
@group(0) @binding(3) var misted: texture_3d<f32>;
@group(0) @binding(4) var mist_edge: sampler;

// ------------------------------------------------------------- what is there

fn view_ray(uv: vec2f) -> vec3f {
    return fp.ray0.xyz + (2.0 * uv.x - 1.0) * fp.ray_x.xyz + (1.0 - 2.0 * uv.y) * fp.ray_y.xyz;
}

// The view depth of what the scene has at a texel; far past everything for sky.
fn scene_depth(at: vec2f) -> f32 {
    let stored = textureLoad(scene_stored, vec2i(floor(at)), 0);
    return select(stored * fp.eye.w, 1.0e9, stored >= fp.sun.w);
}

fn roof_over(cell: vec2i) -> f32 {
    let n = vec2i(textureDimensions(roofs));
    if any(cell < vec2i(0)) || any(cell >= n) {
        return -1.0e6;
    }
    return textureLoad(roofs, cell, 0).r;
}

// Whether the weather comes to a place (`Roofs::open`).
fn open_at(w: vec3f) -> bool {
    if fp.roof.w < 0.5 {
        return true;
    }
    return w.z >= roof_over(vec2i(floor((w.xy - fp.roof.xy) * fp.roof.z))) - 0.1;
}

// The same with a soft edge a cell wide.
fn open_share(w: vec3f) -> f32 {
    if fp.roof.w < 0.5 {
        return 1.0;
    }
    let at = (w.xy - fp.roof.xy) * fp.roof.z - 0.5;
    let base = floor(at);
    let f = at - base;
    let c = vec2i(base);
    let z = w.z + 0.1;
    let a = select(0.0, 1.0, z >= roof_over(c));
    let b = select(0.0, 1.0, z >= roof_over(c + vec2i(1, 0)));
    let d = select(0.0, 1.0, z >= roof_over(c + vec2i(0, 1)));
    let e = select(0.0, 1.0, z >= roof_over(c + vec2i(1, 1)));
    return mix(mix(a, b, f.x), mix(d, e, f.x), f.y);
}

// How much of what is `depth` off at `uv` is seen through the mist and the fog.
fn through(depth: f32, uv: vec2f) -> f32 {
    var left = 1.0;
    if fp.ray0.w > 0.0 {
        let n = f32(textureDimensions(misted).z);
        let u = min(log(1.0 + max(depth, 0.0) / fp.ray0.w * (exp(MIST_CURVE) - 1.0)) / MIST_CURVE, 1.0);
        let got = textureSampleLevel(misted, mist_edge, vec3f(uv, u - 0.5 / n), 0.0).a;
        left = mix(1.0, got, clamp(u * n, 0.0, 1.0));
    }
    let over = max(fp.haze.y - fp.haze.x, 1.0e-3);
    return left * (1.0 - fp.haze.z * clamp((depth - fp.haze.x) / over, 0.0, 1.0));
}

// The light of the day on something small in the air that is seen along `dir`:
// the sky's and the ground's halves, and the sun's, most of it on through
// towards the eye.
fn air_light(dir: vec3f) -> vec3f {
    let towards = pow(max(dot(dir, fp.sun.xyz), 0.0), 8.0);
    return 0.5 * (fp.sky.rgb + fp.ground.rgb) + fp.light.rgb * (0.3 + 1.5 * towards);
}

fn lamp_light(w: vec3f) -> vec3f {
    var sum = vec3f(0.0);
    for (var i = 0u; i < u32(fp.light.w); i++) {
        let far = distance(w, fp.lamps[i].at.xyz) * fp.lamps[i].at.w;
        if far < 1.0 {
            let edge = 1.0 - far * far;
            sum += fp.lamps[i].colour.rgb * edge * edge / (1.0 + 25.0 * far * far);
        }
    }
    return sum;
}

// `smoothstep` the other way: 0 where `x` is `gone` or past it, 1 at `whole`.
fn fades(x: f32, gone: f32, whole: f32) -> f32 {
    let t = clamp((x - gone) / (whole - gone), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// What a thing that gives back `colour` shows, a display value: `day` is the
// light of `air_light`, `other` the lamps' and a strike's.
fn shown(colour: vec3f, day: vec3f, other: vec3f) -> vec3f {
    return air_shown(air_by_day(colour * day, fp.up.w) + colour * other);
}

// ------------------------------------------------------------ drops and flakes

struct Thing {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) colour: vec4f, // display, times how much it hides; that
    @location(2) depth: f32,
    @location(3) @interpolate(flat) kind: u32,
}

@vertex
fn vs_thing(@builtin(vertex_index) v: u32, @builtin(instance_index) number: u32) -> Thing {
    let which = (number >> 20u) & 3u;
    let wide = (number >> 19u) & 1u;
    let i = number & 0x7ffffu;
    var out: Thing;
    // Past the far plane: not drawn.
    out.pos = vec4f(0.0, 0.0, 2.0, 1.0);
    out.kind = which;

    let h0 = hash_u32(number ^ 0x5bd1e995u);
    let h1 = hash_u32(h0 ^ 0x9e3779b9u);
    let h2 = hash_u32(h1 ^ 0x7f4a7c15u);
    let h3 = hash_u32(h2 ^ 0x94d049bbu);
    let some = unit(h3);
    let turn = 2.0 * PI * unit(hash_u32(h3));
    let carried = fp.kinds[which].carried[wide * 4u + (i & 3u)];
    let goes = fp.kinds[which].goes;
    let colour = fp.kinds[which].colour;
    let corner = fp.corners[wide];
    let share = fract(vec3f(unit(h0), unit(h1), unit(h2)) + carried.xyz);
    var w = corner.xyz + corner.w * share;
    let seconds = fp.right.w;
    if which != RAIN {
        let sway = select(0.05, 0.1, which == ASH);
        let pace = 0.6 + 0.8 * some;
        w += sway * vec3f(sin(seconds * pace + turn), cos(seconds * pace * 0.83 + 2.0 * turn), 0.4 * sin(seconds * pace * 1.7 + turn));
    }
    let seen = fp.clip * vec4f(w, 1.0);
    let depth = seen.w;
    if depth < 0.15 || !open_at(w) {
        return out;
    }
    // It goes out at the box's sides, where it comes in at the other, and
    // right before the eye.
    let inside = min(share, 1.0 - share);
    var alpha = smoothstep(0.0, 0.12, min(inside.x, min(inside.y, inside.z))) * smoothstep(0.15, 0.6, depth);

    let texel = fp.ray_y.w * depth;
    let across = f32(v & 1u) * 2.0 - 1.0;
    let along = f32(v >> 1u) * 2.0 - 1.0;
    let to = w - fp.eye.xyz;
    var place = w;
    if which == RAIN {
        // A streak as long as its size, never thinner than a texel: one that
        // is thinner is fainter instead.
        let way = normalize(goes.xyz + vec3f(0.0, 0.0, -1.0e-3));
        let aside = normalize(cross(way, to) + 1.0e-4 * fp.right.xyz);
        let half = max(DROP, 0.75 * texel);
        alpha *= DROP / half;
        place += aside * half * across + way * 0.5 * goes.w * (0.7 + 0.6 * some) * along;
    } else {
        let own = 0.5 * goes.w * (0.7 + 0.6 * some);
        let half = max(own, 0.9 * texel);
        alpha *= (own / half) * (own / half);
        if which == SNOW {
            place += half * (fp.right.xyz * across + fp.up.xyz * along);
        } else {
            // An ash turns in the view and over itself.
            let spin = seconds * (0.8 + 1.6 * some) + turn;
            let tumble = 0.25 + 0.75 * abs(cos(seconds * (1.1 + some) + 3.0 * turn));
            let u = fp.right.xyz * cos(spin) + fp.up.xyz * sin(spin);
            let t = fp.up.xyz * cos(spin) - fp.right.xyz * sin(spin);
            place += half * (u * across + t * along * tumble);
        }
    }

    let uv = vec2f(0.5 + 0.5 * seen.x / depth, 0.5 - 0.5 * seen.y / depth);
    var hides = alpha * colour.w;
    var given = shown(colour.rgb, air_light(normalize(to)), lamp_light(w) + fp.flash.rgb) * hides;
    if unit(hash_u32(h3 ^ 0x2545f491u)) < fp.kinds[which].cell.w {
        // An ember gives its own light and hides little.
        let flicker = 0.65 + 0.35 * sin(seconds * (7.0 + 6.0 * some) + 5.0 * turn);
        given = air_shown(3.0 * flicker * fp.tint.rgb) * alpha;
        hides = 0.2 * alpha;
    }
    let left = through(depth, clamp(uv, vec2f(0.0), vec2f(1.0)));
    out.colour = vec4f(given, hides) * left;
    out.uv = vec2f(across, along);
    let pos = fp.clip * vec4f(place, 1.0);
    out.depth = pos.w;
    // Between the planes: depth is tested in the fragment.
    out.pos = vec4f(pos.xy, 0.5 * pos.w, pos.w);
    return out;
}

@fragment
fn fs_thing(at: Thing) -> @location(0) vec4f {
    let behind = scene_depth(at.pos.xy) - at.depth;
    var share = 0.0;
    if at.kind == RAIN {
        let x = 1.0 - at.uv.x * at.uv.x;
        share = x * x * fades(abs(at.uv.y), 1.0, 0.4) * smoothstep(0.0, 0.1, behind);
    } else if at.kind == SNOW {
        share = fades(length(at.uv), 1.0, 0.25) * smoothstep(0.0, 0.2, behind);
    } else {
        let edge = max(abs(at.uv.x), abs(at.uv.y));
        share = fades(edge, 1.0, 0.6) * smoothstep(0.0, 0.2, behind);
    }
    return at.colour * share;
}

// ------------------------------------------------------------------ the sheets

@vertex
fn vs_view(@builtin(vertex_index) v: u32) -> @builtin(position) vec4f {
    return vec4f(f32(v & 1u) * 4.0 - 1.0, f32(v >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// How much a sheet's pattern of a kind hides at `q`, a place across and up the
// sheet: a cell has one drop or flake, or none. `wide` is a texel there.
fn pattern(which: u32, q: vec2f, goes: vec2f, carried: vec2f, sheet: u32, wide: f32) -> f32 {
    let cell = fp.kinds[which].cell;
    let at = (q - carried) / cell.xy;
    let id = floor(at);
    let h = hash3(vec3u(vec2u(vec2i(id) & vec2i(255)), sheet), 71u + which);
    if unit(h) >= cell.z {
        return 0.0;
    }
    let h1 = hash_u32(h);
    let middle = 0.3 + 0.4 * vec2f(unit(h1), unit(hash_u32(h1)));
    let off = (at - id - middle) * cell.xy;
    let size = fp.kinds[which].goes.w;
    if which == RAIN {
        let way = normalize(goes + vec2f(0.0, -1.0e-3));
        let long = min(2.0 * size, 0.28 * cell.y);
        let half = max(2.0 * DROP, 0.8 * wide);
        let aside = abs(off.x * way.y - off.y * way.x);
        return 2.0 * DROP / half * fades(aside, half, 0.0) * fades(abs(dot(off, way)), long, 0.3 * long);
    }
    let own = min(size, 0.1);
    let half = max(own, 0.9 * wide);
    return own * own / (half * half) * fades(length(off), half, 0.0);
}

@fragment
fn fs_sheets(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = (pos.xy - fp.rect.xy) / fp.rect.zw;
    let ray = view_ray(uv);
    let len = length(ray);
    let depth = scene_depth(pos.xy);
    let light = air_light(ray / len);
    let sheets = u32(fp.ray_x.w);
    let ends = SHEET_FIRST + SHEET_STEP * f32(sheets);
    let flat_way = abs(ray.xy) / max(abs(ray.x) + abs(ray.y), 1.0e-4);
    var sum = vec4f(0.0);
    for (var i = 0u; i < sheets; i++) {
        for (var axis = 0u; axis < 2u; axis++) {
            // The sheets across x and those across y take over from each other
            // as one looks round.
            let mine = smoothstep(0.35, 0.65, flat_way[axis]);
            if mine <= 0.0 || abs(ray[axis]) < 1.0e-3 {
                continue;
            }
            let way = sign(ray[axis]);
            let first = floor((fp.eye[axis] * way + SHEET_FIRST) / SHEET_STEP) + 1.0;
            let number = (first + f32(i)) * way;
            let off = number * SHEET_STEP * way - fp.eye[axis] * way;
            let t = off / abs(ray[axis]);
            let before = smoothstep(0.0, 1.5, depth - t);
            if before <= 0.0 || t * len > SHEET_FURTHEST {
                continue;
            }
            let w = fp.eye.xyz + ray * t;
            if !open_at(w) {
                continue;
            }
            // One comes in and goes out with how far off it is, so that none is
            // seen to begin.
            let come = smoothstep(SHEET_FIRST, SHEET_FIRST + 0.6 * SHEET_STEP, off) * fades(off, ends, ends - 0.6 * SHEET_STEP);
            let share = mine * before * come * fades(t * len, SHEET_FURTHEST, 0.5 * SHEET_FURTHEST) * through(t, uv);
            if share <= 0.0 {
                continue;
            }
            let other = 1u - axis;
            let id = u32(i32(number) & 1023) * 2u + axis;
            for (var which = 0u; which < 3u; which++) {
                let kind = fp.kinds[which];
                if kind.cell.z <= 0.0 {
                    continue;
                }
                let goes = vec2f(kind.goes[other], kind.goes.z);
                let drops = pattern(which, vec2f(w[other], w.z), goes, vec2f(kind.sheet[other], kind.sheet.z), id, fp.ray_y.w * t);
                // Those too small to tell apart are a thin veil.
                let veil = 0.03 * kind.cell.z;
                let hides = share * min(kind.colour.w * drops + veil, 1.0);
                sum += (1.0 - sum.a) * vec4f(shown(kind.colour.rgb, light, fp.flash.rgb) * hides, hides);
            }
        }
    }
    return sum;
}

// --------------------------------------------------------------- the lightning

// On the level: everything open to the sky, less through the fog. Never on what
// is held before the eye.
@fragment
fn fs_flash(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let uv = (pos.xy - fp.rect.xy) / fp.rect.zw;
    let depth = scene_depth(pos.xy);
    let blue = vec3f(0.92, 1.0, 1.15);
    if depth > 1.0e8 {
        return vec4f(0.8 * fp.flash.w * blue, 0.0);
    }
    let ray = view_ray(uv);
    // A little towards the eye and up, so that a wall and the ground are
    // outside their own cells.
    let w = fp.eye.xyz + ray * depth - 0.3 * normalize(ray) + vec3f(0.0, 0.0, 0.2);
    let gain = fp.flash.w * smoothstep(0.6, 1.2, depth) * open_share(w) * through(depth, uv);
    return vec4f(gain * blue, 0.0);
}

@fragment
fn fs_glow(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    if scene_depth(pos.xy) < 1.0e8 {
        return vec4f(0.0);
    }
    let uv = (pos.xy - fp.rect.xy) / fp.rect.zw;
    let dir = normalize(view_ray(uv));
    let way = (fp.strike.xy - fp.eye.xy) / max(fp.strike.z, 1.0);
    let aside = 1.0 - dot(normalize(dir.xy + vec2f(1.0e-5)), way);
    let near = exp(-5.0 * aside) * exp(-2.5 * abs(dir.z));
    return vec4f(vec3f(0.8, 0.88, 1.0) * fp.flash.w * (0.06 + 0.4 * near), 0.0);
}

// A jagged line, -1 to 1: straight from one throw to the next.
fn jagged(seed: u32, at: f32) -> f32 {
    let base = floor(at);
    let i = u32(base);
    return mix(unit(hash_u32(seed ^ (i * 0x9e3779b9u))), unit(hash_u32(seed ^ ((i + 1u) * 0x9e3779b9u))), at - base) * 2.0 - 1.0;
}

fn bolt_side() -> vec3f {
    let way = (fp.strike.xy - fp.eye.xy) / max(fp.strike.z, 1.0);
    return vec3f(-way.y, way.x, 0.0);
}

// The bolt at `u` of its way down, 0 in the cloud to 1 under the horizon.
fn bolt_at(seed: u32, u: f32) -> vec3f {
    let far = fp.strike.z;
    let high = 0.7 * far;
    let z = fp.eye.z + 0.58 * far - high * u;
    let aside = 0.1 * jagged(seed, 3.0 * u) + 0.045 * jagged(seed ^ 0x51u, 9.0 * u) + 0.016 * jagged(seed ^ 0xa3u, 23.0 * u);
    return vec3f(fp.strike.xy, z) + bolt_side() * aside * high;
}

struct Bolt {
    @builtin(position) pos: vec4f,
    @location(0) across: f32,
    @location(1) depth: f32,
    @location(2) @interpolate(flat) light: f32,
}

@vertex
fn vs_bolt(@builtin(vertex_index) v: u32, @builtin(instance_index) number: u32) -> Bolt {
    let seed = bitcast<u32>(fp.bolt.x);
    var a = vec3f(0.0);
    var b = vec3f(0.0);
    var thick = 1.0;
    if number < BOLT_PIECES {
        a = bolt_at(seed, f32(number) / f32(BOLT_PIECES));
        b = bolt_at(seed, f32(number + 1u) / f32(BOLT_PIECES));
    } else {
        // A branch leaves the bolt, down and to a side.
        let branch = (number - BOLT_PIECES) / BRANCH_PIECES;
        let piece = (number - BOLT_PIECES) % BRANCH_PIECES;
        let h = hash_u32(seed ^ ((branch + 11u) * 0x85ebca6bu));
        let h1 = hash_u32(h);
        let start = bolt_at(seed, 0.12 + 0.6 * unit(h));
        let lean = select(-1.0, 1.0, (h & 1u) == 1u) * (0.5 + 0.6 * unit(h1));
        let long = fp.strike.z * (0.08 + 0.14 * unit(hash_u32(h1)));
        let way = bolt_side() * lean + vec3f(0.0, 0.0, -0.8);
        let u0 = f32(piece) / f32(BRANCH_PIECES);
        let u1 = f32(piece + 1u) / f32(BRANCH_PIECES);
        a = start + long * (way * u0 + bolt_side() * 0.16 * u0 * jagged(h, 7.0 * u0));
        b = start + long * (way * u1 + bolt_side() * 0.16 * u1 * jagged(h, 7.0 * u1));
        thick = 0.5 * (1.0 - 0.7 * u0);
    }
    let side = f32(v & 1u) * 2.0 - 1.0;
    let at = select(a, b, (v >> 1u) == 1u);
    let aside = normalize(cross(b - a, at - fp.eye.xyz) + 1.0e-4 * fp.right.xyz);
    let depth = max((fp.clip * vec4f(at, 1.0)).w, 0.0);
    // Wide enough for the glow round it.
    let half = max(0.006 * fp.strike.z * thick, 3.0 * fp.ray_y.w * depth);
    let pos = fp.clip * vec4f(at + aside * half * side, 1.0);
    var out: Bolt;
    out.pos = vec4f(pos.xy, 0.5 * pos.w, pos.w);
    out.across = side;
    out.depth = pos.w;
    out.light = min(2.5 * fp.strike.w, 1.6) * thick;
    return out;
}

@fragment
fn fs_bolt(at: Bolt) -> @location(0) vec4f {
    if scene_depth(at.pos.xy) < at.depth {
        return vec4f(0.0);
    }
    let x = at.across * at.across;
    let core = exp(-40.0 * x);
    let round = 0.16 * (1.0 - x) * (1.0 - x);
    let uv = (at.pos.xy - fp.rect.xy) / fp.rect.zw;
    // A bolt burns through half of what hides the air about it.
    let left = sqrt(through(at.depth, uv));
    return vec4f((vec3f(1.0) * core + vec3f(0.6, 0.72, 1.0) * round) * at.light * left, 0.0);
}
