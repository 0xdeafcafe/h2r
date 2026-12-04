//! `spla`, transparent plasma: the reference maths
//! (docs/rewrites/native-render/h1-shaders.md, "`spla`, plasma"). Written
//! from the Xbox draw routine `0x6d4a0` read as the page records it: the
//! vertex program `0x0f`'s arithmetic and the four combiners.
//!
//! One draw has [`Constants`] (what the routine stores for the vertex
//! program), a vertex stage ([`skin`], [`facing`], [`texcoords`],
//! [`vertex_colour`]) and a fragment ([`fragment`]): the noise curve, the
//! glow and the colour.

use h1_contract::shaders::plasma::Params;

pub fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// What an object gives a plasma: its four object functions and its four
/// change colours (the `A` to `D` of the tag's sources `1` to `4`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    pub functions: [f32; 4],
    pub change_colours: [[f32; 3]; 4],
}

/// `x` to the power `e`; a result that is not finite is 0.
fn power(x: f32, e: f32) -> f32 {
    let r = x.powf(e);
    if r.is_finite() { r } else { 0.0 }
}

/// How bright the plasma is: the source object function to the intensity
/// exponent; 1 with no source or no object.
pub fn intensity(p: &Params, object: Option<&Object>) -> f32 {
    match (object, p.intensity_source) {
        (Some(o), s @ 1..=4) => power(o.functions[usize::from(s) - 1], p.intensity_exponent),
        _ => 1.0,
    }
}

/// How far the shell stands off the surface along its normal: the source
/// function to the offset exponent times the offset scale, 0 when it is
/// under 0.0005 (**E** `0x6d726`); 0 with no source or no object.
pub fn offset(p: &Params, object: Option<&Object>) -> f32 {
    let v = match (object, p.offset_source) {
        (Some(o), s @ 1..=4) => power(o.functions[usize::from(s) - 1], p.offset_exponent) * p.offset_scale,
        _ => 0.0,
    };
    if v >= 0.0005 { v } else { 0.0 }
}

/// The object's change colour the plasma multiplies by; white with no
/// source or no object.
pub fn tint(p: &Params, object: Option<&Object>) -> [f32; 3] {
    match (object, p.tint_source) {
        (Some(o), s @ 1..=4) => o.change_colours[usize::from(s) - 1],
        _ => [1.0; 3],
    }
}

/// What the routine stores for the vertex program: `c[13]` and `c[14]`
/// (the colour as `diff + facing * base`), `c[15..20]` (two texture
/// coordinate rows of three, each `(x, y, z, shift)` over the model-space
/// position) and the shell offset (also `c[15].z`, **E** `0x6d7ba`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constants {
    pub colour_diff: [f32; 4],
    pub colour_base: [f32; 4],
    pub texgen: [[f32; 4]; 6],
    pub offset: f32,
}

/// The constants of a draw at animation `time` in seconds.
pub fn constants(p: &Params, object: Option<&Object>, time: f32) -> Constants {
    let intensity = intensity(p, object);
    let offset = offset(p, object);
    let t = tint(p, object);
    let (a, b) = (p.colour_a, p.colour_b);
    // Colours are alpha, red, green, blue; the vertex colour is r, g, b, a.
    let colour_diff = [(a[1] - b[1]) * t[0], (a[2] - b[2]) * t[1], (a[3] - b[3]) * t[2], (a[0] - b[0]) * intensity];
    let colour_base = [b[1] * t[0], b[2] * t[1], b[3] * t[2], b[0] * intensity];
    let phase = |period: f32| if period > 0.0 { time / period } else { 0.0 };
    let (n0, n1) = (p.noise[0], p.noise[1]);
    let (q0, q1) = (phase(n0.period), phase(n1.period));
    let (s0, s1) = (n0.scale, n1.scale);
    let texgen = [
        [s0, 0.0, offset, q0 * n0.velocity[0]],
        [0.0, s0, 0.0, q0 * n0.velocity[1]],
        [0.0, 0.0, s0, q0 * n0.velocity[2]],
        [s1, 0.0, 0.0, q1 * n1.velocity[0]],
        [0.0, s1, 0.0, q1 * n1.velocity[1]],
        [0.0, 0.0, s1, q1 * n1.velocity[2]],
    ];
    Constants { colour_diff, colour_base, texgen, offset }
}

/// A vertex skinned by the two-node blend: `rows` the palette's matrices
/// as three rows each (`x`, `y`, `z` rows of `(m0, m1, m2, shift)`),
/// `nodes` the two palette indices and `weight` the first's weight (the
/// second's is `1 - weight`). The world position and the world normal
/// (blended, unnormalised).
pub fn skin(rows: &[[f32; 4]], nodes: [u32; 2], weight: f32, position: [f32; 3], normal: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let row = |node: u32, k: usize| rows.get(3 * node as usize + k).copied().unwrap_or([0.0; 4]);
    let (w0, w1) = (weight, 1.0 - weight);
    let mut world = [0.0; 3];
    let mut n = [0.0; 3];
    for k in 0..3 {
        let (a, b) = (row(nodes[0], k), row(nodes[1], k));
        let m = [0, 1, 2, 3].map(|i| w0 * a[i] + w1 * b[i]);
        world[k] = m[0] * position[0] + m[1] * position[1] + m[2] * position[2] + m[3];
        n[k] = m[0] * normal[0] + m[1] * normal[1] + m[2] * normal[2];
    }
    (world, n)
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let inv = if l > 0.0 { 1.0 / l } else { 0.0 };
    v.map(|x| x * inv)
}

/// The shell's world position: the skinned position pushed `offset` along
/// the normalised normal.
pub fn shell(world: [f32; 3], normal: [f32; 3], offset: f32) -> [f32; 3] {
    let n = normalize(normal);
    [0, 1, 2].map(|i| world[i] + n[i] * offset)
}

/// The cosine of the angle between the surface normal and the way to the
/// eye (unclamped; negative on a back face).
pub fn facing(eye: [f32; 3], world: [f32; 3], normal: [f32; 3]) -> f32 {
    let v = normalize([0, 1, 2].map(|i| eye[i] - world[i]));
    let n = normalize(normal);
    v[0] * n[0] + v[1] * n[1] + v[2] * n[2]
}

/// The two volume coordinates of a model-space `position`.
pub fn texcoords(c: &Constants, position: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let row = |r: [f32; 4]| r[0] * position[0] + r[1] * position[1] + r[2] * position[2] + r[3];
    (
        [row(c.texgen[0]), row(c.texgen[1]), row(c.texgen[2])],
        [row(c.texgen[3]), row(c.texgen[4]), row(c.texgen[5])],
    )
}

/// The vertex colour (`oD1`): the colour at `facing`, each component
/// saturated.
pub fn vertex_colour(c: &Constants, facing: f32) -> [f32; 4] {
    [0, 1, 2, 3].map(|i| sat(c.colour_diff[i] + facing * c.colour_base[i]))
}

/// The fade (`oD0.w`) that the view's fog gives a vertex: the fog factor
/// `f` taken from the colour's alpha (**S**: the executable's own fade
/// reads constants the shared transparent set-up writes; the family takes
/// Halo 2's fog factor instead, as the page's owner's decisions say).
pub fn fog_fade(f: f32) -> f32 {
    sat(1.0 - f)
}

/// The noise curve over the two volume samples `a` (first map) and `b`
/// (second), each `(r, g, b, a)`: the one of two differences that the
/// first selects, squared and quadrupled.
pub fn noise(a: [f32; 4], b: [f32; 4]) -> f32 {
    let p1 = sat(a[2] + 0.5 - b[2]);
    let p2 = sat(b[3] + 0.5 - a[3]);
    let p = if p1 < 0.5 { p1 } else { p2 };
    sat(4.0 * p * p)
}

/// The glow of a noise value: nothing under one half, then the square of
/// `2p - 1`.
pub fn glow(p: f32) -> f32 {
    if p < 0.5 {
        0.0
    } else {
        let g = 2.0 * p - 1.0;
        sat(g * g)
    }
}

/// The fragment: the two samples, the interpolated vertex colour
/// (`oD1`, r g b a) and the fog fade (`oD0.w`). The colour is
/// `sat(p * colour + g / 2) * p * p`, the alpha the fade times the
/// colour's alpha; the blend adds the colour times that alpha.
pub fn fragment(a: [f32; 4], b: [f32; 4], colour: [f32; 4], fade: f32) -> [f32; 4] {
    let p = noise(a, b);
    let g = glow(p);
    let rgb = [0, 1, 2].map(|i| sat(p * colour[i] + 0.5 * g) * p * p);
    [rgb[0], rgb[1], rgb[2], sat(fade * colour[3])]
}
