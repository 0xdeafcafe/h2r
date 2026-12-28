// How light in the air is shown: the mist (`mist.wgsl`) and what falls
// (`falling.wgsl`), which put this ahead of themselves
// (docs/engine/native-render/post/weather.md, "How bright it is").
// `air_shown.rs` holds the same, under test.

// The curve all of it is stored by: `1 - e^(-k x)`.
const AIR_EXPOSURE: f32 = 0.9;
// The curve a sky of the level's own and the ground under it are drawn by, and
// the display value over which it bends, so that light past white is no flat
// patch.
const AIR_GAMMA: f32 = 2.2;
const AIR_KNEE: f32 = 0.8;

fn air_shown(light: vec3f) -> vec3f {
    return 1.0 - exp(-AIR_EXPOSURE * light);
}

// Light as the level's own sky shows it, a display value under 1.
fn air_as_sky(light: vec3f) -> vec3f {
    let whole = pow(max(light, vec3f(1.0e-7)), vec3f(1.0 / AIR_GAMMA));
    let over = max(whole - AIR_KNEE, vec3f(0.0)) / (1.0 - AIR_KNEE);
    return min(whole, vec3f(AIR_KNEE)) + (1.0 - AIR_KNEE) * (1.0 - exp(-over));
}

// The sky's and the sun's light on a thing in the air, so that `air_shown`
// makes of the share `day` of it what `air_as_sky` does. Other light (a lamp,
// a strike) is added after, and shows as it does with no such sky.
fn air_by_day(light: vec3f, day: f32) -> vec3f {
    if day <= 0.0 {
        return light;
    }
    let open = -log(max(1.0 - air_as_sky(light), vec3f(1.0e-3))) / AIR_EXPOSURE;
    return mix(light, open, day);
}
