//! The layer blend modes of Photoshop CS4 and the one formula that puts a
//! blended pixel over another.
//!
//! Layers blend in the picture's encoded values, as CS4 does by default, in
//! `f32` from 0 to 1 with straight alpha. Where the backdrop is transparent
//! the source shows unblended; where it is opaque the mode decides. Every
//! mode is additions, multiplications, divisions and a square root, which
//! IEEE 754 rounds the same everywhere, so a composite is the same bytes on
//! every machine.

use serde::{Deserialize, Serialize};

/// How a layer's colour meets what is under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    /// Whole pixels, scattered: the more opaque, the more of them.
    Dissolve,
    Darken,
    Multiply,
    ColourBurn,
    LinearBurn,
    DarkerColour,
    Lighten,
    Screen,
    ColourDodge,
    /// Linear dodge (add).
    LinearDodge,
    LighterColour,
    Overlay,
    SoftLight,
    HardLight,
    VividLight,
    LinearLight,
    PinLight,
    HardMix,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Colour,
    Luminosity,
}

impl BlendMode {
    /// Every mode, in the order CS4's menu lists them.
    pub const ALL: [BlendMode; 25] = [
        BlendMode::Normal,
        BlendMode::Dissolve,
        BlendMode::Darken,
        BlendMode::Multiply,
        BlendMode::ColourBurn,
        BlendMode::LinearBurn,
        BlendMode::DarkerColour,
        BlendMode::Lighten,
        BlendMode::Screen,
        BlendMode::ColourDodge,
        BlendMode::LinearDodge,
        BlendMode::LighterColour,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::HardLight,
        BlendMode::VividLight,
        BlendMode::LinearLight,
        BlendMode::PinLight,
        BlendMode::HardMix,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Colour,
        BlendMode::Luminosity,
    ];

    /// Its name in JSON, as [`BlendMode::parse`] reads it.
    pub fn name(self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Dissolve => "dissolve",
            BlendMode::Darken => "darken",
            BlendMode::Multiply => "multiply",
            BlendMode::ColourBurn => "colour_burn",
            BlendMode::LinearBurn => "linear_burn",
            BlendMode::DarkerColour => "darker_colour",
            BlendMode::Lighten => "lighten",
            BlendMode::Screen => "screen",
            BlendMode::ColourDodge => "colour_dodge",
            BlendMode::LinearDodge => "linear_dodge",
            BlendMode::LighterColour => "lighter_colour",
            BlendMode::Overlay => "overlay",
            BlendMode::SoftLight => "soft_light",
            BlendMode::HardLight => "hard_light",
            BlendMode::VividLight => "vivid_light",
            BlendMode::LinearLight => "linear_light",
            BlendMode::PinLight => "pin_light",
            BlendMode::HardMix => "hard_mix",
            BlendMode::Difference => "difference",
            BlendMode::Exclusion => "exclusion",
            BlendMode::Hue => "hue",
            BlendMode::Saturation => "saturation",
            BlendMode::Colour => "colour",
            BlendMode::Luminosity => "luminosity",
        }
    }

    pub fn parse(s: &str) -> Option<BlendMode> {
        BlendMode::ALL.into_iter().find(|m| m.name() == s)
    }

    /// The source colour `s` blended with an opaque backdrop `b`, each 0 to
    /// 1; the answer is too.
    pub fn mix(self, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
        let each = |f: fn(f32, f32) -> f32| [f(b[0], s[0]), f(b[1], s[1]), f(b[2], s[2])];
        match self {
            BlendMode::Normal | BlendMode::Dissolve => s,
            BlendMode::Darken => each(f32::min),
            BlendMode::Multiply => each(|b, s| b * s),
            BlendMode::ColourBurn => each(burn),
            BlendMode::LinearBurn => each(|b, s| (b + s - 1.0).max(0.0)),
            BlendMode::DarkerColour => {
                if luma(s) < luma(b) {
                    s
                } else {
                    b
                }
            }
            BlendMode::Lighten => each(f32::max),
            BlendMode::Screen => each(|b, s| b + s - b * s),
            BlendMode::ColourDodge => each(dodge),
            BlendMode::LinearDodge => each(|b, s| (b + s).min(1.0)),
            BlendMode::LighterColour => {
                if luma(s) > luma(b) {
                    s
                } else {
                    b
                }
            }
            BlendMode::Overlay => each(|b, s| hard_light(s, b)),
            BlendMode::SoftLight => each(soft_light),
            BlendMode::HardLight => each(hard_light),
            BlendMode::VividLight => each(|b, s| {
                if s <= 0.5 {
                    burn(b, 2.0 * s)
                } else {
                    dodge(b, 2.0 * s - 1.0)
                }
            }),
            BlendMode::LinearLight => each(|b, s| (b + 2.0 * s - 1.0).clamp(0.0, 1.0)),
            BlendMode::PinLight => each(|b, s| {
                if s <= 0.5 {
                    b.min(2.0 * s)
                } else {
                    b.max(2.0 * s - 1.0)
                }
            }),
            // Two bytes that sum to 255 are 1 whatever their thirds round to.
            BlendMode::HardMix => each(|b, s| if b + s >= 1.0 - 1e-6 { 1.0 } else { 0.0 }),
            BlendMode::Difference => each(|b, s| (b - s).abs()),
            BlendMode::Exclusion => each(|b, s| b + s - 2.0 * b * s),
            BlendMode::Hue => with_luma(with_saturation(s, saturation(b)), luma(b)),
            BlendMode::Saturation => with_luma(with_saturation(b, saturation(s)), luma(b)),
            BlendMode::Colour => with_luma(s, luma(b)),
            BlendMode::Luminosity => with_luma(b, luma(s)),
        }
    }
}

fn burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 {
        1.0
    } else if s <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - b) / s).min(1.0)
    }
}

fn dodge(b: f32, s: f32) -> f32 {
    if b <= 0.0 {
        0.0
    } else if s >= 1.0 {
        1.0
    } else {
        (b / (1.0 - s)).min(1.0)
    }
}

fn hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        2.0 * b * s
    } else {
        1.0 - 2.0 * (1.0 - b) * (1.0 - s)
    }
}

/// Photoshop's own soft light, which darkens by a square and lightens by a
/// square root.
fn soft_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        2.0 * b * s + b * b * (1.0 - 2.0 * s)
    } else {
        2.0 * b * (1.0 - s) + b.max(0.0).sqrt() * (2.0 * s - 1.0)
    }
}

/// The weight of a colour to the eye, as the four colour modes measure it.
pub(crate) fn luma(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn saturation(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// `c` moved to the luma `l`, then pulled towards that grey as far as it
/// takes to be in range.
pub(crate) fn with_luma(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - luma(c);
    let mut c = c.map(|v| v + d);
    let l = luma(c);
    let lo = c[0].min(c[1]).min(c[2]);
    if lo < 0.0 && l > lo {
        c = c.map(|v| l + (v - l) * l / (l - lo));
    }
    let hi = c[0].max(c[1]).max(c[2]);
    if hi > 1.0 && hi > l {
        c = c.map(|v| l + (v - l) * (1.0 - l) / (hi - l));
    }
    c.map(|v| v.clamp(0.0, 1.0))
}

/// `c` with its channels spread to the saturation `s`, the least of them
/// at 0.
fn with_saturation(c: [f32; 3], s: f32) -> [f32; 3] {
    let lo = c[0].min(c[1]).min(c[2]);
    let d = saturation(c);
    if d <= 0.0 {
        return [0.0; 3];
    }
    c.map(|v| (v - lo) * s / d)
}

/// A number from 0 to under 1 that depends on the pixel alone: dissolve's
/// scatter and the dither, the same in every run.
pub(crate) fn scatter(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// `src` put over `dst` by `mode`, its alpha scaled by `cover` (0 to 1).
/// Straight alpha, every value 0 to 1; `at` is the pixel, which dissolve
/// scatters by.
pub fn composite(
    mode: BlendMode,
    dst: [f32; 4],
    src: [f32; 4],
    cover: f32,
    at: (u32, u32),
) -> [f32; 4] {
    let mut sa = (src[3] * cover).clamp(0.0, 1.0);
    if mode == BlendMode::Dissolve {
        sa = if scatter(at.0, at.1) < sa { 1.0 } else { 0.0 };
    }
    if !(sa > 0.0) {
        return dst;
    }
    let da = dst[3];
    let oa = sa + da * (1.0 - sa);
    let s = [src[0], src[1], src[2]];
    let shown = match mode {
        BlendMode::Normal | BlendMode::Dissolve => s,
        _ => {
            let m = mode.mix([dst[0], dst[1], dst[2]], s);
            [
                s[0] * (1.0 - da) + m[0] * da,
                s[1] * (1.0 - da) + m[1] * da,
                s[2] * (1.0 - da) + m[2] * da,
            ]
        }
    };
    let mut out = [0.0, 0.0, 0.0, oa];
    for c in 0..3 {
        out[c] = (shown[c] * sa + dst[c] * da * (1.0 - sa)) / oa;
    }
    out
}

/// An RGBA8 pixel as fractions.
pub(crate) fn fractions(p: [u8; 4]) -> [f32; 4] {
    p.map(|v| f32::from(v) / 255.0)
}

/// Fractions as an RGBA8 pixel, rounded.
pub(crate) fn bytes(p: [f32; 4]) -> [u8; 4] {
    p.map(|v| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8)
}
