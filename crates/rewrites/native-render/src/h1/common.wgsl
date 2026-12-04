// Halo 1's shader family, the pieces every family program shares
// (docs/rewrites/native-render/h1-shaders.md, "Where the family plugs in").
// WGSL has no includes: `h1::source` puts this ahead of a family's body.
// The blend codes are `h1::blend::Blend::code`.

const H1_ALPHA_BLEND: u32 = 0u;
const H1_MULTIPLY: u32 = 1u;
const H1_DOUBLE_MULTIPLY: u32 = 2u;
const H1_ADD: u32 = 3u;
const H1_SUBTRACT: u32 = 4u;
const H1_COMPONENT_MIN: u32 = 5u;
const H1_COMPONENT_MAX: u32 = 6u;
const H1_ALPHA_MULTIPLY_ADD: u32 = 7u;

// One `NORMPACKED3` word (signed 11:11:10, x in the low bits) as a vector;
// the unpack the world programs use (`world::pack_normpacked3`), -1 floored.
fn h1_unpack_normpacked3(word: u32) -> vec3<f32> {
    let x = (i32(word << 21u)) >> 21u;
    let y = (i32(word << 10u)) >> 21u;
    let z = (i32(word)) >> 22u;
    return max(vec3<f32>(f32(x) / 1023.0, f32(y) / 1023.0, f32(z) / 511.0), vec3<f32>(-1.0));
}

// A view fog ramp (`frame_scene::view_fog`, `c[12]` near and `c[16]` far):
// 0 at the range's start, 1 at its end, along the view's forward.
fn h1_ramp(c: vec4<f32>, p: vec3<f32>) -> f32 {
    return clamp(dot(c.xyz, p) + c.w, 0.0, 1.0);
}

// The colour a fade moves towards for blend `blend`, or -1 for the blends
// a fade changes through alpha.
fn h1_fade_towards(blend: u32) -> f32 {
    switch blend {
        case H1_ALPHA_BLEND: { return -1.0; }
        case H1_MULTIPLY, H1_COMPONENT_MIN: { return 1.0; }
        case H1_DOUBLE_MULTIPLY: { return 0.5; }
        default: { return 0.0; }
    }
}

// A fragment faded by `f` (1 no fade, 0 full), the way `blend` needs: to
// alpha, or the colour towards white, grey or black.
fn h1_fade(blend: u32, colour: vec3<f32>, alpha: f32, f: f32) -> vec4<f32> {
    let to = h1_fade_towards(blend);
    if (to < 0.0) {
        return vec4<f32>(colour, alpha * f);
    }
    return vec4<f32>(colour * f + vec3<f32>(to) * (1.0 - f), alpha);
}

// Atmospheric fog mixed last: a blend that is not an alpha blend fades the
// colour by the factor towards its own neutral (black for add, white for
// multiply, grey for double multiply), as Halo 1 fogs its transparents.
fn h1_fog(blend: u32, colour: vec3<f32>, fog_colour: vec3<f32>, f: f32) -> vec3<f32> {
    let to = h1_fade_towards(blend);
    if (to < 0.0) {
        return mix(colour, fog_colour, f);
    }
    return mix(colour, vec3<f32>(to), f);
}
