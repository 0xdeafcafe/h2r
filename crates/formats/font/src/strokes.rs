//! Each skull's glyph, the mark pressed into the model picture's forehead
//! (docs/extensions/game/skulls.md, "The model picture"), and the HUD's skull gauges
//! ([`crate::skulls`]): our own line art, a simple
//! geometric sign for what the skull does, one per skull in the game's
//! skull list order (`game::skulls::ABOUT`). None copies a Halo
//! game's skull symbols. They are vector data, sampled at run time into a
//! signed distance field ([`distance_field`]) that the renderer projects
//! onto the forehead and cuts as a groove, its edge resolved at the
//! picture's own resolution whatever the field's size.
//!
//! A glyph lives in a box from -1 to 1 on both axes, y up. Every stroke,
//! with its width, stays inside [`BOX`], so the field's outer texels are
//! always outside every stroke and the decal has no hard edge.

/// How many skulls have a glyph: `game::skulls::TOTAL` (a test there holds
/// the two equal).
pub const TOTAL: usize = 21;

/// Half a line's width, in glyph units.
pub const HALF_WIDTH: f32 = 0.07;
/// How far from the centre any stroke may reach, its width included.
pub const BOX: f32 = 0.9;
/// The distance field's size in texels (square): a stroke is 18 texels
/// wide, so its ends and joins keep their shape.
pub const FIELD: u32 = 256;

/// One stroke of a glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stroke {
    /// A line from `a` to `b`, [`HALF_WIDTH`] either side.
    Line { a: [f32; 2], b: [f32; 2] },
    /// An arc of the circle at `centre` with `radius`, counter-clockwise
    /// from `from` to `to` degrees (0 is +x; `to` may pass 360), drawn as
    /// a line.
    Arc {
        centre: [f32; 2],
        radius: f32,
        from: f32,
        to: f32,
    },
    /// A filled disc.
    Dot { centre: [f32; 2], radius: f32 },
}

use Stroke::{Arc, Dot, Line};

pub const fn l(ax: f32, ay: f32, bx: f32, by: f32) -> Stroke {
    Line {
        a: [ax, ay],
        b: [bx, by],
    }
}
pub const fn arc(cx: f32, cy: f32, radius: f32, from: f32, to: f32) -> Stroke {
    Arc {
        centre: [cx, cy],
        radius,
        from,
        to,
    }
}
pub const fn ring(cx: f32, cy: f32, radius: f32) -> Stroke {
    arc(cx, cy, radius, 0.0, 360.0)
}
pub const fn dot(cx: f32, cy: f32, radius: f32) -> Stroke {
    Dot {
        centre: [cx, cy],
        radius,
    }
}

/// Envy (active camouflage): a head and shoulders whose right half has
/// faded to dots.
const ENVY: &[Stroke] = &[
    arc(0.0, 0.46, 0.3, 80.0, 280.0),
    arc(0.0, -0.74, 0.62, 88.0, 180.0),
    l(-0.62, -0.74, 0.0, -0.74),
    dot(0.28, 0.62, 0.08),
    dot(0.3, 0.32, 0.08),
    dot(0.31, -0.2, 0.08),
    dot(0.54, -0.43, 0.08),
    dot(0.62, -0.74, 0.08),
    dot(0.31, -0.74, 0.08),
];

/// Grunt Birthday Party (confetti): a party popper going off.
const GRUNT_BIRTHDAY_PARTY: &[Stroke] = &[
    l(-0.74, -0.74, -0.42, 0.14),
    l(-0.74, -0.74, 0.14, -0.42),
    l(-0.42, 0.14, 0.14, -0.42),
    l(0.1, 0.1, 0.48, 0.48),
    l(-0.12, 0.34, -0.02, 0.72),
    l(0.34, -0.12, 0.72, -0.02),
    dot(0.3, 0.78, 0.08),
    dot(0.78, 0.3, 0.08),
];

/// Assassins (enemies cloaked): a dagger, point down.
const ASSASSINS: &[Stroke] = &[
    l(-0.17, 0.24, -0.17, -0.42),
    l(-0.17, -0.42, 0.0, -0.78),
    l(0.17, 0.24, 0.17, -0.42),
    l(0.17, -0.42, 0.0, -0.78),
    l(-0.46, 0.24, 0.46, 0.24),
    l(0.0, 0.24, 0.0, 0.66),
    dot(0.0, 0.72, 0.12),
];

/// Thunderstorm (enemies promoted): a cloud and its lightning.
const THUNDERSTORM: &[Stroke] = &[
    arc(-0.44, 0.2, 0.26, 90.0, 270.0),
    arc(0.0, 0.36, 0.4, 15.0, 165.0),
    arc(0.44, 0.2, 0.26, 270.0, 450.0),
    l(-0.44, -0.06, -0.3, -0.06),
    l(0.44, -0.06, 0.36, -0.06),
    l(0.12, 0.12, -0.16, -0.3),
    l(-0.16, -0.3, 0.16, -0.3),
    l(0.16, -0.3, -0.12, -0.78),
];

/// Famine (dropped weapons half empty): a curved magazine with two rounds
/// left in the bottom of it.
const FAMINE: &[Stroke] = &[
    arc(-1.4, 0.55, 1.3, -38.0, 8.0),
    arc(-1.4, 0.55, 1.92, -38.0, 8.0),
    l(-0.113, 0.731, 0.501, 0.817),
    l(-0.454, -0.189, 0.192, -0.694),
    l(-0.155, -0.169, 0.079, -0.305),
    l(0.013, 0.09, 0.27, 0.007),
];

/// I Would Have Been Your Daddy (rare lines): a speech ring with three dots
/// and a tail.
const IWHBYD: &[Stroke] = &[
    arc(0.0, 0.1, 0.62, 265.0, 585.0),
    l(-0.262, -0.462, -0.45, -0.75),
    dot(-0.25, 0.1, 0.08),
    dot(0.0, 0.1, 0.08),
    dot(0.25, 0.1, 0.08),
];

/// Blind (no HUD): an eye struck through.
const BLIND: &[Stroke] = &[
    arc(0.0, -0.5, 0.9, 34.0, 146.0),
    arc(0.0, 0.5, 0.9, 214.0, 326.0),
    l(-0.55, -0.55, 0.55, 0.55),
];

/// Ghost (no flinching): a ghost.
const GHOST: &[Stroke] = &[
    arc(0.0, 0.22, 0.54, 0.0, 180.0),
    l(-0.54, 0.22, -0.54, -0.72),
    l(0.54, 0.22, 0.54, -0.72),
    l(-0.54, -0.72, -0.27, -0.5),
    l(-0.27, -0.5, 0.0, -0.72),
    l(0.0, -0.72, 0.27, -0.5),
    l(0.27, -0.5, 0.54, -0.72),
    dot(-0.2, 0.2, 0.1),
    dot(0.2, 0.2, 0.1),
];

/// Black Eye (melee recharges the shield): a fist.
const BLACK_EYE: &[Stroke] = &[
    arc(-0.48, 0.38, 0.16, 0.0, 180.0),
    arc(-0.16, 0.46, 0.16, 0.0, 180.0),
    arc(0.16, 0.46, 0.16, 0.0, 180.0),
    arc(0.48, 0.38, 0.16, 0.0, 180.0),
    l(-0.32, 0.42, -0.32, 0.06),
    l(0.0, 0.46, 0.0, 0.06),
    l(0.32, 0.42, 0.32, 0.06),
    l(-0.64, 0.38, -0.64, -0.24),
    l(0.64, 0.38, 0.64, -0.24),
    l(-0.64, -0.24, -0.38, -0.5),
    l(0.64, -0.24, 0.38, -0.5),
    l(-0.38, -0.5, -0.38, -0.78),
    l(0.38, -0.5, 0.38, -0.78),
    l(-0.32, -0.22, 0.24, -0.22),
];

/// Catch (more grenades thrown): a grenade on its way through the air.
const CATCH: &[Stroke] = &[
    ring(0.3, -0.2, 0.36),
    l(0.18, 0.14, 0.08, 0.44),
    l(-0.06, 0.4, 0.34, 0.54),
    l(0.34, 0.54, 0.66, 0.28),
    dot(-0.3, -0.06, 0.1),
    dot(-0.55, -0.27, 0.09),
    dot(-0.73, -0.56, 0.08),
];

/// Sputnik (things fly far): a body with an orbit and its satellite.
const SPUTNIK: &[Stroke] = &[
    dot(-0.15, -0.15, 0.2),
    arc(0.0, 0.0, 0.68, 60.0, 330.0),
    dot(0.657, 0.176, 0.1),
];

/// Iron (co-op restarts on a death): an anvil.
const IRON: &[Stroke] = &[
    l(-0.76, 0.46, 0.7, 0.46),
    l(0.7, 0.46, 0.7, 0.2),
    l(0.7, 0.2, 0.26, -0.02),
    l(0.26, -0.02, 0.26, -0.26),
    l(0.26, -0.26, 0.54, -0.56),
    l(0.54, -0.56, -0.5, -0.56),
    l(-0.5, -0.56, -0.22, -0.26),
    l(-0.22, -0.26, -0.22, -0.02),
    l(-0.22, -0.02, -0.52, 0.12),
    l(-0.52, 0.12, -0.76, 0.46),
];

/// Mythic (enemies tougher): a horned helm.
const MYTHIC: &[Stroke] = &[
    arc(0.0, 0.1, 0.42, 0.0, 180.0),
    l(-0.42, 0.1, -0.42, -0.42),
    l(0.42, 0.1, 0.42, -0.42),
    l(-0.42, -0.42, -0.16, -0.78),
    l(0.42, -0.42, 0.16, -0.78),
    l(-0.16, -0.78, 0.16, -0.78),
    l(-0.12, 0.04, 0.12, 0.04),
    l(0.0, 0.04, 0.0, -0.4),
    arc(-0.36, 0.72, 0.42, 180.0, 262.0),
    arc(0.36, 0.72, 0.42, 278.0, 360.0),
];

/// Angry (enemies fire faster): a flame with a scowl.
const ANGRY: &[Stroke] = &[
    arc(0.0, -0.22, 0.56, 180.0, 360.0),
    l(-0.56, -0.22, -0.46, 0.4),
    l(-0.46, 0.4, -0.2, 0.18),
    l(-0.2, 0.18, 0.06, 0.8),
    l(0.06, 0.8, 0.46, 0.26),
    l(0.46, 0.26, 0.56, -0.22),
    l(-0.3, -0.16, -0.13, -0.27),
    l(0.3, -0.16, 0.13, -0.27),
];

/// Bandana (endless ammunition): a face under a knotted headband.
const BANDANA: &[Stroke] = &[
    ring(-0.22, 0.0, 0.58),
    l(-0.73, 0.28, 0.29, 0.28),
    l(-0.79, -0.04, 0.35, -0.04),
    l(0.34, 0.12, 0.8, 0.4),
    l(0.34, 0.12, 0.78, -0.14),
    dot(-0.4, -0.27, 0.08),
    dot(-0.04, -0.27, 0.08),
];

/// Acrophobia (flight): a pair of wings and the way up.
const ACROPHOBIA: &[Stroke] = &[
    l(-0.17, 0.0, -0.8, 0.4),
    l(-0.8, 0.4, -0.72, 0.0),
    l(-0.72, 0.0, -0.5, -0.04),
    l(-0.5, -0.04, -0.44, -0.34),
    l(-0.44, -0.34, -0.17, -0.44),
    l(-0.17, 0.0, -0.17, -0.44),
    l(0.17, 0.0, 0.8, 0.4),
    l(0.8, 0.4, 0.72, 0.0),
    l(0.72, 0.0, 0.5, -0.04),
    l(0.5, -0.04, 0.44, -0.34),
    l(0.44, -0.34, 0.17, -0.44),
    l(0.17, 0.0, 0.17, -0.44),
    l(0.0, 0.62, -0.24, 0.36),
    l(0.0, 0.62, 0.24, 0.36),
];

/// Low Gravity: a boot, and the lift under it.
const LOW_GRAVITY: &[Stroke] = &[
    l(-0.4, 0.78, 0.08, 0.78),
    l(-0.4, 0.78, -0.4, 0.04),
    l(0.08, 0.78, 0.08, 0.44),
    l(0.08, 0.44, 0.36, 0.36),
    arc(0.36, 0.2, 0.16, -90.0, 90.0),
    l(-0.4, 0.04, 0.36, 0.04),
    l(0.0, -0.26, 0.0, -0.78),
    l(0.0, -0.26, -0.24, -0.5),
    l(0.0, -0.26, 0.24, -0.5),
];

/// Fall Damage: an arrow striking the ground and cracking it.
const FALL_DAMAGE: &[Stroke] = &[
    l(0.0, 0.7, 0.0, -0.3),
    l(0.0, -0.3, -0.25, -0.05),
    l(0.0, -0.3, 0.25, -0.05),
    l(-0.7, -0.55, 0.7, -0.55),
    l(-0.15, -0.55, -0.35, -0.78),
    l(0.15, -0.55, 0.35, -0.78),
];

/// Unlimited Ammo: three rounds standing on a line.
const UNLIMITED_AMMO: &[Stroke] = &[
    l(-0.4, -0.4, -0.4, 0.3),
    dot(-0.4, 0.5, 0.1),
    l(0.0, -0.4, 0.0, 0.3),
    dot(0.0, 0.5, 0.1),
    l(0.4, -0.4, 0.4, 0.3),
    dot(0.4, 0.5, 0.1),
    l(-0.65, -0.62, 0.65, -0.62),
];

/// Unlimited Grenades: a grenade, in a loop that comes back to its start.
const UNLIMITED_GRENADES: &[Stroke] = &[
    arc(0.0, 0.0, 0.72, 50.0, 360.0),
    l(0.72, 0.08, 0.5, -0.14),
    l(0.72, 0.08, 0.82, -0.2),
    ring(-0.04, -0.14, 0.25),
    l(-0.04, 0.11, -0.04, 0.34),
    l(-0.12, 0.34, 0.16, 0.34),
    l(0.16, 0.34, 0.3, 0.16),
];

/// Invincible: a shield with a spine.
const INVINCIBLE: &[Stroke] = &[
    l(-0.6, 0.65, 0.6, 0.65),
    l(-0.6, 0.65, -0.6, 0.05),
    l(0.6, 0.65, 0.6, 0.05),
    l(-0.6, 0.05, 0.0, -0.7),
    l(0.6, 0.05, 0.0, -0.7),
    l(0.0, 0.45, 0.0, -0.35),
];

/// Every skull's glyph, by skull index (`skulls::ABOUT`'s order).
pub static GLYPHS: [&[Stroke]; TOTAL] = [
    ENVY,
    GRUNT_BIRTHDAY_PARTY,
    ASSASSINS,
    THUNDERSTORM,
    FAMINE,
    IWHBYD,
    BLIND,
    GHOST,
    BLACK_EYE,
    CATCH,
    SPUTNIK,
    IRON,
    MYTHIC,
    ANGRY,
    BANDANA,
    ACROPHOBIA,
    LOW_GRAVITY,
    FALL_DAMAGE,
    UNLIMITED_AMMO,
    UNLIMITED_GRENADES,
    INVINCIBLE,
];

/// Skull `index`'s glyph.
pub fn glyph(index: usize) -> Option<&'static [Stroke]> {
    GLYPHS.get(index).copied()
}

fn length(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    length([ap[0] - t * ab[0], ap[1] - t * ab[1]])
}

fn on_circle(centre: [f32; 2], radius: f32, degrees: f32) -> [f32; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    [centre[0] + radius * c, centre[1] + radius * s]
}

impl Stroke {
    /// The distance from `p` to the stroke's filled shape: negative
    /// inside.
    pub fn signed_distance(&self, p: [f32; 2]) -> f32 {
        match *self {
            Line { a, b } => segment_distance(p, a, b) - HALF_WIDTH,
            Dot { centre, radius } => length([p[0] - centre[0], p[1] - centre[1]]) - radius,
            Arc {
                centre,
                radius,
                from,
                to,
            } => {
                let d = [p[0] - centre[0], p[1] - centre[1]];
                let sweep = (to - from).clamp(0.0, 360.0);
                let angle = d[1].atan2(d[0]).to_degrees();
                let along = (angle - from).rem_euclid(360.0);
                let distance = if along <= sweep {
                    (length(d) - radius).abs()
                } else {
                    let ends = [
                        on_circle(centre, radius, from),
                        on_circle(centre, radius, to),
                    ];
                    ends.map(|e| length([p[0] - e[0], p[1] - e[1]]))
                        .into_iter()
                        .fold(f32::INFINITY, f32::min)
                };
                distance - HALF_WIDTH
            }
        }
    }

    /// How far the stroke reaches from the centre on either axis, its
    /// width included (an arc measured at every degree).
    pub fn reach(&self) -> f32 {
        let far = |p: [f32; 2], pad: f32| p[0].abs().max(p[1].abs()) + pad;
        match *self {
            Line { a, b } => far(a, HALF_WIDTH).max(far(b, HALF_WIDTH)),
            Dot { centre, radius } => far(centre, radius),
            Arc {
                centre,
                radius,
                from,
                to,
            } => {
                let sweep = (to - from).clamp(0.0, 360.0);
                (0..=sweep as u32)
                    .map(|k| far(on_circle(centre, radius, from + k as f32), HALF_WIDTH))
                    .chain([far(on_circle(centre, radius, to), HALF_WIDTH)])
                    .fold(0.0, f32::max)
            }
        }
    }
}

/// The distance from `p` to the nearest of `strokes`' filled shapes, in
/// glyph units: negative inside one.
pub fn signed_distance(strokes: &[Stroke], p: [f32; 2]) -> f32 {
    strokes
        .iter()
        .map(|s| s.signed_distance(p))
        .fold(f32::INFINITY, f32::min)
}

/// `strokes` as a `size` by `size` signed distance field: each texel the
/// distance from its centre to the strokes ([`signed_distance`]), row 0 at
/// the top (+y). The box's edges are the field's edges. Deterministic.
pub fn distance_field(strokes: &[Stroke], size: u32) -> Vec<f32> {
    let texel = 2.0 / size.max(1) as f32;
    let mut out = Vec::with_capacity((size as usize) * (size as usize));
    for row in 0..size {
        let y = 1.0 - (row as f32 + 0.5) * texel;
        for col in 0..size {
            let x = -1.0 + (col as f32 + 0.5) * texel;
            out.push(signed_distance(strokes, [x, y]));
        }
    }
    out
}

/// Rasterises `strokes` to a `size` by `size` coverage mask, a byte a
/// texel (255 inside a stroke, 0 outside, the edge anti-aliased over one
/// texel), row 0 at the top (+y). Deterministic: the same strokes give the
/// same bytes.
pub fn rasterise(strokes: &[Stroke], size: u32) -> Vec<u8> {
    let texel = 2.0 / size.max(1) as f32;
    let mut out = Vec::with_capacity((size * size) as usize);
    for row in 0..size {
        let y = 1.0 - (row as f32 + 0.5) * texel;
        for col in 0..size {
            let x = -1.0 + (col as f32 + 0.5) * texel;
            let d = signed_distance(strokes, [x, y]);
            let coverage = (0.5 - d / texel).clamp(0.0, 1.0);
            out.push((coverage * 255.0).round() as u8);
        }
    }
    out
}
