// The stage's own floor: the neon grid, or a plain colour that turns into a
// wall far off. Lit by the film's lights, with their shadows.

struct Lamp {
    at: vec4<f32>,      // w: how much of a turn its edge is, or 0 for a round one's
    way: vec4<f32>,     // where it shines; w: its reach, 0 for a spot
    colour: vec4<f32>,  // w: how big the lamp is
    see: mat4x4<f32>,   // the stage as its shadow map has it
    map: vec4<f32>,     // x: its layer, -1 for none; y: a texel's width at one away
}

struct Stage {
    eye: vec4<f32>,
    ahead: vec4<f32>,   // w: the depth's far end
    left: vec4<f32>,    // as long as half the picture is wide at one away
    up: vec4<f32>,      // and half as high
    colour: vec4<f32>,  // w: 1 for the grid
    ambient: vec4<f32>, // w: how many lamps
    under: mat4x4<f32>, // the stage as seen from under the floor
    size: vec4<f32>,    // the picture's; z: taps of a shadow; w: layer of `under`, -1 for none
    lamps: array<Lamp, 8>,
}

@group(0) @binding(0) var<uniform> stage: Stage;
@group(0) @binding(1) var maps: texture_2d_array<f32>;

const GOLDEN: f32 = 2.39996323;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn seen(layer: i32, uv: vec2<f32>) -> f32 {
    let size = vec2<f32>(textureDimensions(maps));
    let at = vec2<i32>(clamp(uv, vec2<f32>(0.0), vec2<f32>(0.9999)) * size);
    return textureLoad(maps, at, layer, 0).r;
}

fn on_map(see: mat4x4<f32>, p: vec3<f32>) -> vec3<f32> {
    let c = see * vec4<f32>(p, 1.0);
    return vec3<f32>(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5, c.w);
}

// How much of a lamp a place of the floor sees. The further what is between
// stands from the floor, the softer its edge.
fn lit(lamp: Lamp, p: vec3<f32>, turn: f32) -> f32 {
    let layer = i32(lamp.map.x);
    if layer < 0 { return 1.0; }
    let at = on_map(lamp.see, p);
    if at.z <= 0.0 || any(at.xy < vec2<f32>(0.0)) || any(at.xy > vec2<f32>(1.0)) { return 1.0; }
    let far = distance(p, lamp.at.xyz);
    let away = far - 0.012 - far * 0.004;
    let taps = i32(stage.size.z);
    let wide = lamp.map.y / at.z;
    var between = 0.0;
    var met = 0.0;
    let search = max(lamp.colour.w * wide * 0.5, 0.002);
    for (var i = 0; i < taps; i++) {
        let r = sqrt((f32(i) + 0.5) / f32(taps)) * search;
        let a = f32(i) * GOLDEN + turn;
        let d = seen(layer, at.xy + vec2<f32>(cos(a), sin(a)) * r);
        if d < away { between += d; met += 1.0; }
    }
    if met < 0.5 { return 1.0; }
    let gap = clamp((far - between / met) / max(between / met, 0.05), 0.0, 1.0);
    let soft = max(lamp.colour.w * gap * wide, 0.0012);
    var sum = 0.0;
    for (var i = 0; i < taps; i++) {
        let r = sqrt((f32(i) + 0.5) / f32(taps)) * soft;
        let a = f32(i) * GOLDEN + turn;
        sum += select(0.0, 1.0, seen(layer, at.xy + vec2<f32>(cos(a), sin(a)) * r) >= away);
    }
    return sum / f32(taps);
}

// How dark it is where something stands on the floor or close over it.
fn close_over(p: vec3<f32>, turn: f32) -> f32 {
    let layer = i32(stage.size.w);
    if layer < 0 { return 0.0; }
    let at = on_map(stage.under, p);
    if any(at.xy < vec2<f32>(0.0)) || any(at.xy > vec2<f32>(1.0)) { return 0.0; }
    let taps = i32(stage.size.z);
    var sum = 0.0;
    for (var i = 0; i < taps; i++) {
        let r = sqrt((f32(i) + 0.5) / f32(taps)) * 0.016;
        let a = f32(i) * GOLDEN + turn;
        let high = max(seen(layer, at.xy + vec2<f32>(cos(a), sin(a)) * r), 0.0);
        sum += exp(-high * 14.0);
    }
    return sum / f32(taps);
}

fn lines(p: vec2<f32>, apart: f32, wide: f32) -> f32 {
    let at = p / apart;
    let blur = max(fwidth(at), vec2<f32>(1e-5));
    let off = abs(fract(at - 0.5) - 0.5);
    let on = 1.0 - smoothstep(vec2<f32>(wide), vec2<f32>(wide) + blur * 1.5, off);
    // Lines closer than a pixel are an even glow.
    return max(on.x * min(1.0, 0.5 / blur.x), on.y * min(1.0, 0.5 / blur.y));
}

struct Out {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs(@builtin(position) pixel: vec4<f32>) -> Out {
    let at = pixel.xy / stage.size.xy;
    let ray = stage.ahead.xyz + stage.left.xyz * (1.0 - at.x * 2.0) + stage.up.xyz * (1.0 - at.y * 2.0);
    let down = min(ray.z, -1e-5);
    let along = max(-stage.eye.z / down, 0.0);
    let ground_here = ray.z < -1e-5 && stage.eye.z > 0.0;
    let p = vec3<f32>(stage.eye.xy + ray.xy * along, 0.0);
    let off = length(p.xy);
    let turn = fract(52.9829189 * fract(dot(pixel.xy, vec2<f32>(0.06711056, 0.00583715)))) * 6.2831853;
    let shade = close_over(p, turn);
    var light = stage.ambient.rgb;
    let count = i32(stage.ambient.w);
    for (var i = 0; i < count; i++) {
        let lamp = stage.lamps[i];
        let to = lamp.at.xyz - p;
        let far = max(length(to), 1e-3);
        var left = 0.0;
        if lamp.way.w > 0.0 {
            left = smoothstep(0.0, 1.0, (lamp.way.w - far) / (lamp.way.w * 0.5));
        } else {
            let edge = lamp.at.w;
            left = smoothstep(0.0, 1.0, (edge - acos(clamp(dot(lamp.way.xyz, -to / far), -1.0, 1.0))) / (edge / 3.0));
        }
        left *= max(to.z / far, 0.0);
        if left > 0.0 { light += lamp.colour.rgb * left * lit(lamp, p, turn); }
    }
    light *= 1.0 - shade * 0.75;
    let high = clamp(normalize(ray).z, -1.0, 1.0);
    var colour: vec3<f32>;
    let thin = lines(p.xy, 0.5, 0.012);
    let thick = lines(p.xy, 2.5, 0.006);
    if stage.colour.w > 0.5 {
        let black = vec3<f32>(0.010, 0.016, 0.030);
        let fade = exp(-off * 0.10);
        let glow = (thin * vec3<f32>(0.05, 0.22, 0.45) + thick * vec3<f32>(0.10, 0.50, 0.90)) * fade;
        let ground = black + light * vec3<f32>(0.10, 0.12, 0.16) * fade + glow * (1.0 - shade * 0.6);
        let sky = mix(vec3<f32>(0.018, 0.034, 0.066), black * 0.5, clamp(high * 2.0, 0.0, 1.0));
        colour = select(sky, mix(ground, sky, smoothstep(8.0, 30.0, off)), ground_here);
    } else {
        let wall = stage.colour.rgb * (0.92 - 0.35 * clamp(high + 0.1, 0.0, 1.0));
        colour = select(wall, mix(stage.colour.rgb * min(light, vec3<f32>(1.6)), wall, smoothstep(3.0, 9.0, off)), ground_here);
    }
    var out: Out;
    out.colour = vec4<f32>(colour, 1.0);
    out.depth = select(1.0, min(along / stage.ahead.w, 1.0), ground_here);
    return out;
}
