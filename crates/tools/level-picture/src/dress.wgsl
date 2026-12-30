// What a map wears over its own picture (dress.rs): its sky where nothing
// stands before it, and its water. The target holds display levels, and the
// depth is the view depth over the far plane.

struct View {
    clip: mat4x4<f32>,
    // The eye; w the far plane.
    eye: vec4<f32>,
    // The way at view depth 1 through the picture's middle, and what a step
    // to its right and to its top edge adds.
    middle: vec4<f32>,
    right: vec4<f32>,
    top: vec4<f32>,
    // The depth's full scale, 1 with a sky.
    depth: vec4<f32>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var sky: texture_2d<f32>;
@group(0) @binding(2) var around: sampler;
// What stands behind the water.
@group(1) @binding(0) var behind: texture_depth_2d;

const PI: f32 = 3.14159265;

struct Full {
    @builtin(position) at: vec4<f32>,
    @location(0) way: vec3<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> Full {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var out: Full;
    // At the far plane: only what nothing was drawn on passes.
    out.at = vec4<f32>(p, 1.0, 1.0);
    out.way = view.middle.xyz + p.x * view.right.xyz + p.y * view.top.xyz;
    return out;
}

// A panorama: north in the middle column, west to its left, up at the top.
fn sky_at(way: vec3<f32>) -> vec3<f32> {
    let to = normalize(way);
    let u = 0.5 - atan2(to.y, to.x) / (2.0 * PI);
    let v = acos(clamp(to.z, -1.0, 1.0)) / PI;
    return textureSampleLevel(sky, around, vec2<f32>(u, v), 0.0).rgb;
}

@fragment
fn fs_sky(in: Full) -> @location(0) vec4<f32> {
    return vec4<f32>(sky_at(in.way), 1.0);
}



struct Water {
    @builtin(position) at: vec4<f32>,
    @location(0) place: vec3<f32>,
    // The depth under it and how far the shore is, or UNKNOWN.
    @location(1) wet: vec2<f32>,
    // Its colour in linear light and how far down one sees.
    @location(2) @interpolate(flat) body: vec4<f32>,
    // How strong its ripples are, how much it mirrors looked straight down on.
    @location(3) @interpolate(flat) face: vec2<f32>,
    @location(4) far: f32,
    // How high its waves are and how far apart; how far out foam lies and how
    // much.
    @location(5) @interpolate(flat) seas: vec4<f32>,
    // The light on it, linear: 1 leaves its body and its foam as they are.
    @location(6) light: vec3<f32>,
};

@vertex
fn vs_water(
    @location(0) place: vec3<f32>,
    @location(1) wet: vec2<f32>,
    @location(2) body: vec4<f32>,
    @location(3) face: vec2<f32>,
    @location(4) seas: vec4<f32>,
    @location(5) light: vec3<f32>,
) -> Water {
    var out: Water;
    out.at = view.clip * vec4<f32>(place, 1.0);
    out.place = place;
    out.wet = wet;
    out.body = body;
    out.face = face;
    out.far = out.at.w;
    out.seas = seas;
    out.light = light;
    return out;
}

// As the world's programs write it, for what is drawn over the water.
fn depth_at(far: f32) -> f32 {
    return clamp(floor(far * view.depth.x / view.eye.w) / view.depth.x, 0.0, 1.0);
}

fn ripple(p: vec2<f32>, way: vec2<f32>, length: f32) -> vec2<f32> {
    return way * cos(dot(p, way) * 2.0 * PI / length);
}

// How the waves lean: three trains of them, the steepest `height` high and
// `length` apart.
fn waves(p: vec2<f32>, height: f32, length: f32) -> vec2<f32> {
    if height <= 0.0 || length <= 0.0 {
        return vec2<f32>(0.0);
    }
    var lean = ripple(p, vec2<f32>(0.94, 0.34), length) * 0.6 + ripple(p, vec2<f32>(0.53, -0.85), length * 0.62) * 0.45;
    lean = lean + ripple(p, vec2<f32>(-0.2, 0.98), length * 1.7) * 0.35;
    return lean * PI * height / length;
}

// How foam lies along a shore, as Halo 3's water has it in a game
// (water_shore::lies and its numbers, which dress_tests.rs holds these to).
const UNKNOWN: f32 = -1000000.0;
const BANK: f32 = 0.15;
const FADE: f32 = 0.7;
const THIN: f32 = 0.55;
const SHALLOW: f32 = 0.8;
const LINE: f32 = 0.35;
const LINE_SHARE: f32 = 0.75;
const RUNS_OUT: f32 = 0.7;

// How much of the water shows this deep, from nothing at its bank.
fn clear_at(depth: f32) -> f32 {
    return THIN * smoothstep(0.0, BANK, depth) + (1.0 - THIN) * smoothstep(0.0, FADE, depth);
}

fn foam_lies(depth: f32, away: f32, reach: f32, amount: f32) -> f32 {
    if reach <= 0.0 {
        return 0.0;
    }
    let beach = (1.0 - smoothstep(0.0, reach, away)) * (1.0 - smoothstep(0.0, SHALLOW, depth));
    let line = (1.0 - smoothstep(0.0, min(LINE, reach), away)) * LINE_SHARE;
    let on_sand = (1.0 - smoothstep(0.0, 1.0, 4.0 * away / reach)) * (1.0 - clear_at(depth));
    return max(beach, line) * (1.0 - on_sand * RUNS_OUT) * amount;
}

// The foam's own picture, which this module has none of: what a game draws
// foam by is a picture's alpha times that of the same one laid smaller. Both
// are made here as h3_water::stand_in makes it, with the mean and the spread
// of Halo 3's.
const FOAM_MEAN: f32 = 0.655;
const FOAM_SPREAD: f32 = 1.15;
// World units a tile of the picture covers, and a tile of the smaller one.
const FOAM_TILE: f32 = 3.8115;
const FOAM_TILE_SMALL: f32 = 1.9058;
const FOAM_COLOUR: vec3<f32> = vec3<f32>(0.585, 0.562, 0.542);

fn hash_at(p: vec2<i32>) -> f32 {
    var h = (bitcast<u32>(p.x) * 0x8da6b343u) ^ (bitcast<u32>(p.y) * 0xd8163841u);
    h = h ^ (h >> 13u);
    h = h * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

fn noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let part = p - cell;
    let s = part * part * (3.0 - 2.0 * part);
    let i = vec2<i32>(cell);
    let south = mix(hash_at(i), hash_at(i + vec2<i32>(1, 0)), s.x);
    let north = mix(hash_at(i + vec2<i32>(0, 1)), hash_at(i + vec2<i32>(1, 1)), s.x);
    return mix(south, north, s.y);
}

// `p` in tiles of the picture; 8 cells of its streaks go across one.
fn foam_alpha(p: vec2<f32>) -> f32 {
    let lace = (noise(p * 8.0) + 0.5 * noise(p * 16.0 + 7.3) + 0.25 * noise(p * 32.0 + 3.1)) / 1.75;
    return clamp(FOAM_MEAN + (lace - 0.5) * FOAM_SPREAD, 0.0, 1.0);
}

fn foam_picture(p: vec2<f32>, far: f32) -> f32 {
    let near = foam_alpha(p / FOAM_TILE) * foam_alpha(p / FOAM_TILE_SMALL);
    // Streaks smaller than a pixel would only shimmer.
    return mix(near, FOAM_MEAN * FOAM_MEAN, smoothstep(40.0, 160.0, far));
}

// What the water mirrors: the map's own sky, else a plain day's.
fn mirrored_at(back: vec3<f32>, body: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
    if view.depth.y > 0.5 {
        return pow(sky_at(back), vec3<f32>(2.2));
    }
    // The day's sky is not seen where its light does not come.
    return body + min(light, vec3<f32>(1.0)) * mix(vec3<f32>(0.36, 0.40, 0.44), vec3<f32>(0.05, 0.09, 0.15), sqrt(clamp(back.z, 0.0, 1.0)));
}

@fragment
fn fs_water(in: Water) -> @location(0) vec4<f32> {
    let ray = in.place - view.eye.xyz;
    let to = normalize(ray);
    let p = in.place.xy;
    // The bed is what the picture has behind the water. With nothing there
    // it is as deep as the document says.
    let scene = textureLoad(behind, vec2<i32>(in.at.xy), 0);
    // The scene's depth is the view depth over the far plane, which the
    // pipeline's own test, by clip z, cannot be held against.
    if depth_at(in.far) > scene {
        discard;
    }
    let bed = view.eye.xyz + ray * (scene * view.eye.w / max(in.far, 0.001));
    let open = scene > 0.9999;
    let above = view.eye.z >= in.place.z;
    let deep = max(select(in.place.z - bed.z, in.wet.x, open), 0.0);

    var tilt = ripple(p, vec2<f32>(0.8, 0.6), 1.7) + ripple(p, vec2<f32>(-0.45, 0.89), 1.1);
    tilt = tilt + ripple(p, vec2<f32>(0.28, -0.96), 0.7) + ripple(p, vec2<f32>(-0.97, -0.24), 2.9);
    // Ripples smaller than a pixel would only shimmer.
    tilt = tilt * in.face.x * 0.03 / (1.0 + in.far * 0.02);
    let body = in.body.rgb * in.light;
    // Waves go down as the water gets shallow.
    let height = in.seas.x * clamp(deep / max(in.seas.x, 0.001), 0.0, 1.0);
    tilt = tilt + waves(p, height, in.seas.y) / (1.0 + in.far * 0.02 / max(in.seas.y, 0.1));
    let up = normalize(vec3<f32>(tilt, 1.0));
    let square = clamp(abs(dot(to, up)), 0.0, 1.0);

    if !above {
        // From under it, the water between the eye and its top is what hides.
        let hidden = 1.0 - exp(-3.0 * length(ray) / in.body.w);
        let glint = 0.35 * clamp(length(tilt) * 2.0, 0.0, 1.0);
        let shown = pow(clamp(body * (1.0 + glint), vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
        return vec4<f32>(shown, clamp(max(hidden, 0.25 + glint), 0.0, 1.0));
    }

    let mirrors = in.face.y + (1.0 - in.face.y) * pow(1.0 - square, 5.0);
    var back = reflect(to, up);
    back.z = abs(back.z);
    let mirrored = mirrored_at(back, body, in.light);
    let seen = exp(-3.0 * deep / in.body.w / max(square, 0.2));
    // Where nobody measured the shore, the bank under the edge goes up about
    // one in three.
    let known = in.wet.y > 0.5 * UNKNOWN;
    let away = max(select(deep * 3.0, in.wet.y, known), 0.0);
    var foam = 0.0;
    if known || !open {
        foam = foam_lies(deep, away, in.seas.z, in.seas.w);
    }
    if foam > 0.0 {
        foam = clamp(foam * foam_picture(p, in.far), 0.0, 1.0);
    }
    // Over its first shallows water fades in, foam and mirror and all.
    let bank = select(1.0, clear_at(deep), !open && in.seas.z > 0.0);
    let shows = (1.0 - (1.0 - mirrors) * seen) * bank;
    let hides = mix(shows, 1.0, foam);
    var lit = body * (1.0 - mirrors) * (1.0 - seen) + mirrored * mirrors;
    lit = lit / max(1.0 - (1.0 - mirrors) * seen, 0.001);
    // The colour the blend puts over what is behind: the water's share of it
    // and the foam's, over all that is hidden.
    lit = mix(lit, FOAM_COLOUR * in.light, foam / max(hides, 0.001));
    let shown = pow(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(shown, hides);
}

@fragment
fn fs_water_depth(in: Water) -> @builtin(frag_depth) f32 {
    return depth_at(in.far);
}
