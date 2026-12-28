//! A recipe that changes a picture's colours and nothing else
//! (docs/tools/bitmap-edit/picture-document.md, "Recolouring"): a turn of
//! the hue, more or less richness, more or less light, more or less contrast,
//! a tint and a gradient laid from the dark pixels to the light ones, in that order.
//!
//! Each colour goes to one other colour wherever it is, so a stored picture
//! can be recoloured in place: every size and side of it the same way.

use serde::{Deserialize, Serialize};

use crate::color::{to_linear, to_srgb};

/// The most colours a gradient has.
pub const MAX_STOPS: usize = 16;
/// How many times lighter or darker the ends of `light` are, in the darks.
const LIGHTER: f32 = 4.0;
/// How many times richer a weak colour is at the end of `richness`.
const RICHER: f32 = 4.0;
/// How many times further from the middle the ends of `contrast` are.
const STARKER: f32 = 4.0;
/// Colours remembered while a picture is worked through.
const REMEMBERED: usize = 4096;

/// What is done to every colour of a picture. The default changes nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Recolour {
    /// Degrees round the wheel.
    #[serde(skip_serializing_if = "none")]
    pub hue: f32,
    /// -1 is grey, 1 as rich as it goes. A grey stays one.
    #[serde(skip_serializing_if = "none")]
    pub richness: f32,
    /// -1 is a quarter as light; 1 lifts the darks four times and leaves
    /// white white.
    #[serde(skip_serializing_if = "none")]
    pub light: f32,
    /// How far the darks and the lights are from the middle: -1 is all one
    /// grey level, 1 four times as far.
    #[serde(skip_serializing_if = "none")]
    pub contrast: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<Tint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gradient: Option<Ramp>,
}

/// A colour everything is pulled towards.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tint {
    /// sRGB, 0 to 1.
    pub colour: [f32; 3],
    /// 0 is not at all, 1 all the way.
    pub how_far: f32,
    /// A pixel stays as bright as it was and only takes the colour.
    /// Otherwise the picture is seen through it, as through glass.
    #[serde(default)]
    pub keep_brightness: bool,
}

/// Colours laid by how bright a pixel is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ramp {
    /// How bright (0 black, 1 white), and the sRGB colour there, the
    /// darkest first.
    pub stops: Vec<(f32, [f32; 3])>,
    /// 0 is not at all, 1 all the way.
    pub how_far: f32,
}

fn none(v: &f32) -> bool {
    *v == 0.0
}

fn share(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn lit(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn unlit(l: f32) -> f32 {
    if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

/// How much light a colour gives, 0 to 1.
fn luminance(c: [f32; 3]) -> f32 {
    let [r, g, b] = c.map(lit);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let v = r.max(g).max(b);
    let d = v - r.min(g).min(b);
    if d <= 0.0 {
        return [0.0, 0.0, v];
    }
    let h = if v == r {
        (g - b) / d
    } else if v == g {
        2.0 + (b - r) / d
    } else {
        4.0 + (r - g) / d
    };
    [(h / 6.0).rem_euclid(1.0), d / v, v]
}

fn rgb([h, s, v]: [f32; 3]) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    [5.0f32, 3.0, 1.0].map(|n| {
        let k = (n + h) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}

impl Tint {
    fn of(&self, c: [f32; 3]) -> [f32; 3] {
        let colour = self.colour.map(share);
        let to = if self.keep_brightness {
            let (want, have) = (luminance(c), luminance(colour));
            let lights = if have > 0.0 {
                colour.map(|v| lit(v) * want / have)
            } else {
                [want; 3]
            };
            let most = lights[0].max(lights[1]).max(lights[2]);
            // Too bright for the colour: towards white, which has room.
            let lights = if most > 1.0 {
                let k = (1.0 - want) / (most - want).max(1e-6);
                lights.map(|l| want + (l - want) * k)
            } else {
                lights
            };
            lights.map(unlit)
        } else {
            [0, 1, 2].map(|i| c[i] * colour[i])
        };
        mix(c, to, share(self.how_far))
    }
}

impl Ramp {
    /// The colour laid where a pixel is `bright`.
    pub fn at(&self, bright: f32) -> Option<[f32; 3]> {
        let after = self.stops.iter().position(|(p, _)| *p > bright);
        let (a, b) = match after {
            Some(0) => return self.stops.first().map(|s| s.1),
            None => return self.stops.last().map(|s| s.1),
            Some(k) => (&self.stops[k - 1], &self.stops[k]),
        };
        Some(mix(a.1, b.1, share((bright - a.0) / (b.0 - a.0).max(1e-6))))
    }

    fn of(&self, c: [f32; 3]) -> [f32; 3] {
        match self.at(unlit(luminance(c))) {
            Some(to) => mix(c, to.map(share), share(self.how_far)),
            None => c,
        }
    }
}

impl Recolour {
    /// Whether it changes no colour at all.
    pub fn is_nothing(&self) -> bool {
        let turn = self.hue.rem_euclid(360.0);
        turn == 0.0
            && self.richness == 0.0
            && self.light == 0.0
            && self.contrast == 0.0
            && self.tint.is_none_or(|t| share(t.how_far) == 0.0)
            && self
                .gradient
                .as_ref()
                .is_none_or(|g| share(g.how_far) == 0.0 || g.stops.is_empty())
    }

    /// Why the recipe cannot be followed, for a person.
    pub fn check(&self) -> Result<(), String> {
        let within = |what: &str, v: f32, least: f32, most: f32| {
            if (least..=most).contains(&v) {
                Ok(())
            } else {
                Err(format!("{what} is {v}: it goes from {least} to {most}"))
            }
        };
        within("the hue", self.hue, -360.0, 360.0)?;
        within("the richness", self.richness, -1.0, 1.0)?;
        within("the light", self.light, -1.0, 1.0)?;
        within("the contrast", self.contrast, -1.0, 1.0)?;
        let colour =
            |what: &str, c: [f32; 3]| c.into_iter().try_for_each(|v| within(what, v, 0.0, 1.0));
        if let Some(t) = &self.tint {
            colour("a part of the tint", t.colour)?;
            within("how far the tint goes", t.how_far, 0.0, 1.0)?;
        }
        if let Some(g) = &self.gradient {
            within("how far the gradient goes", g.how_far, 0.0, 1.0)?;
            if g.stops.is_empty() || g.stops.len() > MAX_STOPS {
                return Err(format!(
                    "the gradient has {} colours: it takes 1 to {MAX_STOPS}",
                    g.stops.len()
                ));
            }
            for (at, c) in &g.stops {
                within("the place of a gradient's colour", *at, 0.0, 1.0)?;
                colour("a part of a gradient's colour", *c)?;
            }
            if g.stops.windows(2).any(|w| w[1].0 < w[0].0) {
                return Err(
                    "the gradient's colours go from the darkest place to the lightest".into(),
                );
            }
        }
        Ok(())
    }

    /// What the colour `c` becomes, both sRGB from 0 to 1.
    pub fn of(&self, c: [f32; 3]) -> [f32; 3] {
        if self.is_nothing() {
            return c;
        }
        let mut c = c.map(share);
        if self.hue != 0.0 || self.richness != 0.0 {
            let [h, s, v] = hsv(c);
            let k = self.richness.clamp(-1.0, 1.0);
            let s = if k < 0.0 {
                s * (1.0 + k)
            } else {
                // A weak colour a few times stronger, and none past full:
                // what is almost grey does not turn to blotches.
                1.0 - (1.0 - s).powf(1.0 + (RICHER - 1.0) * k)
            };
            c = rgb([h + self.hue / 360.0, s, v]);
        }
        if self.light != 0.0 {
            let [h, s, v] = hsv(c);
            let by = LIGHTER.powf(self.light.clamp(-1.0, 1.0));
            let v = if by < 1.0 {
                v * by
            } else {
                1.0 - (1.0 - v).powf(by)
            };
            c = rgb([h, s, v]);
        }
        if self.contrast != 0.0 {
            let k = self.contrast.clamp(-1.0, 1.0);
            let by = if k < 0.0 { 1.0 + k } else { 1.0 + (STARKER - 1.0) * k };
            c = c.map(|v| share(0.5 + (v - 0.5) * by));
        }
        if let Some(t) = &self.tint {
            c = t.of(c);
        }
        if let Some(g) = &self.gradient {
            c = g.of(c);
        }
        c.map(share)
    }

    /// What the bytes `c` become.
    pub fn bytes(&self, c: [u8; 3]) -> [u8; 3] {
        if self.is_nothing() {
            return c;
        }
        self.of(c.map(|v| f32::from(v) / 255.0))
            .map(|v| (v * 255.0 + 0.5) as u8)
    }

    /// Recolours the RGBA pixels `rgba` where they are. How see-through each
    /// is stays as it was.
    pub fn picture(&self, rgba: &mut [u8]) {
        if self.is_nothing() {
            return;
        }
        let mut known = Known::new(self);
        for px in rgba.chunks_exact_mut(4) {
            let to = known.bytes([px[0], px[1], px[2]]);
            px[..3].copy_from_slice(&to);
        }
    }
}

/// A recipe with the colours it was asked last: pictures ask for the same
/// ones again and again.
pub struct Known<'a> {
    how: &'a Recolour,
    seen: Vec<Option<([u8; 3], [u8; 3])>>,
}

impl<'a> Known<'a> {
    pub fn new(how: &'a Recolour) -> Self {
        Known {
            how,
            seen: vec![None; REMEMBERED],
        }
    }

    /// [`Recolour::bytes`].
    pub fn bytes(&mut self, c: [u8; 3]) -> [u8; 3] {
        let n = u32::from_le_bytes([c[0], c[1], c[2], 0]);
        let slot = &mut self.seen[(n.wrapping_mul(0x9e37_79b1) >> 20) as usize % REMEMBERED];
        if let Some((from, to)) = slot
            && *from == c
        {
            return *to;
        }
        let to = self.how.bytes(c);
        *slot = Some((c, to));
        to
    }
}

/// The colour a picture has the most light of, for a swatch beside it: the
/// mean of its pixels in linear light, by how solid each is. `None` with
/// nothing to see.
pub fn mean_colour(rgba: &[u8]) -> Option<[u8; 3]> {
    let (mut sum, mut all) = ([0.0f64; 3], 0.0f64);
    for px in rgba.chunks_exact(4) {
        let a = f64::from(px[3]) / 255.0;
        for (s, v) in sum.iter_mut().zip(&px[..3]) {
            *s += f64::from(to_linear(*v)) * a;
        }
        all += a;
    }
    (all > 0.0).then(|| sum.map(|s| to_srgb((s / all) as f32)))
}

#[cfg(test)]
#[path = "recolour_tests.rs"]
mod tests;
