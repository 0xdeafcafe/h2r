//! Adjustment layers: a change of colour that holds no pixels, applied to
//! what is under it in the stack ([`crate::Content::Adjustment`]) or, once,
//! to a layer's own pixels ([`crate::Document::adjust`]).
//!
//! [`crate::Adjust`] is the Textures tool's set of one-shot edits of bytes;
//! these work on encoded values from 0 to 1, keep alpha, and are read again
//! at every composite, so a value can be changed later.

use serde::{Deserialize, Serialize};

use crate::blend::{luma, with_luma};
use crate::color::{hsl_to_rgb, rgb_to_hsl};
use crate::error::Error;

/// One range of the levels: what becomes black and white, the grey between
/// them, and what black and white are written as.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Level {
    pub black: f32,
    pub white: f32,
    pub gamma: f32,
    pub out_black: f32,
    pub out_white: f32,
}

impl Default for Level {
    fn default() -> Self {
        Level {
            black: 0.0,
            white: 1.0,
            gamma: 1.0,
            out_black: 0.0,
            out_white: 1.0,
        }
    }
}

impl Level {
    fn apply(&self, v: f32) -> f32 {
        let t = ((v - self.black) / (self.white - self.black)).clamp(0.0, 1.0);
        let t = if self.gamma == 1.0 {
            t
        } else {
            t.powf(1.0 / self.gamma)
        };
        self.out_black + (self.out_white - self.out_black) * t
    }

    fn validate(&self) -> Result<(), Error> {
        unit("black", self.black)?;
        unit("white", self.white)?;
        unit("out_black", self.out_black)?;
        unit("out_white", self.out_white)?;
        if self.white <= self.black {
            return Err(Error::Params("levels need black under white".to_owned()));
        }
        within("gamma", self.gamma, 0.01, 10.0)
    }
}

/// A tone curve through points (`[in, out]`, 0 to 1, `in` rising): a
/// natural cubic spline, flat before the first point and after the last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Curve(pub Vec<[f32; 2]>);

impl Default for Curve {
    fn default() -> Self {
        Curve(vec![[0.0, 0.0], [1.0, 1.0]])
    }
}

/// Most points a [`Curve`] takes.
pub const MAX_CURVE_POINTS: usize = 32;

impl Curve {
    pub fn validate(&self) -> Result<(), Error> {
        if !(2..=MAX_CURVE_POINTS).contains(&self.0.len()) {
            return Err(Error::Params(format!(
                "a curve has 2 to {MAX_CURVE_POINTS} points, not {}",
                self.0.len()
            )));
        }
        for p in &self.0 {
            unit("a curve point", p[0])?;
            unit("a curve point", p[1])?;
        }
        if self.0.windows(2).any(|w| w[1][0] - w[0][0] < 1e-4) {
            return Err(Error::Params(
                "a curve's points go from left to right".to_owned(),
            ));
        }
        Ok(())
    }

    /// Whether it leaves every value as it is.
    pub fn is_straight(&self) -> bool {
        *self == Curve::default()
    }

    /// The curve ready to be read at many values.
    pub fn spline(&self) -> Spline {
        Spline::new(&self.0)
    }
}

/// A [`Curve`] with its second derivatives worked out.
#[derive(Clone, Debug)]
pub struct Spline {
    p: Vec<[f32; 2]>,
    d2: Vec<f32>,
}

impl Spline {
    fn new(p: &[[f32; 2]]) -> Spline {
        let n = p.len();
        let mut d2 = vec![0.0f32; n];
        let mut u = vec![0.0f32; n];
        // The tridiagonal system of a natural spline, forwards then back.
        for i in 1..n.saturating_sub(1) {
            let (a, b, c) = (p[i - 1], p[i], p[i + 1]);
            let sig = (b[0] - a[0]) / (c[0] - a[0]);
            let q = sig * d2[i - 1] + 2.0;
            d2[i] = (sig - 1.0) / q;
            let bend = (c[1] - b[1]) / (c[0] - b[0]) - (b[1] - a[1]) / (b[0] - a[0]);
            u[i] = (6.0 * bend / (c[0] - a[0]) - sig * u[i - 1]) / q;
        }
        if n > 0 {
            d2[n - 1] = 0.0;
        }
        for k in (0..n.saturating_sub(1)).rev() {
            d2[k] = d2[k] * d2[k + 1] + u[k];
        }
        Spline { p: p.to_vec(), d2 }
    }

    /// The curve's height at `x`, 0 to 1.
    pub fn at(&self, x: f32) -> f32 {
        let (Some(first), Some(last)) = (self.p.first(), self.p.last()) else {
            return x;
        };
        if !(x > first[0]) {
            return first[1];
        }
        if x >= last[0] {
            return last[1];
        }
        let k = self.p.iter().rposition(|p| p[0] <= x).unwrap_or(0);
        let (a, b) = (self.p[k], self.p[k + 1]);
        let h = b[0] - a[0];
        let (s, t) = ((b[0] - x) / h, (x - a[0]) / h);
        let bend = (s * s * s - s) * self.d2[k] + (t * t * t - t) * self.d2[k + 1];
        (s * a[1] + t * b[1] + bend * h * h / 6.0).clamp(0.0, 1.0)
    }
}

/// What an adjustment layer does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Adjustment {
    /// `1 - v`.
    Invert,
    /// Each channel's own levels, then the master's on all three.
    Levels {
        #[serde(default)]
        master: Level,
        #[serde(default)]
        red: Level,
        #[serde(default)]
        green: Level,
        #[serde(default)]
        blue: Level,
    },
    /// Each channel's own curve, then the master's on all three.
    Curves {
        #[serde(default)]
        master: Curve,
        #[serde(default)]
        red: Curve,
        #[serde(default)]
        green: Curve,
        #[serde(default)]
        blue: Curve,
    },
    /// `hue` in degrees (-180 to 180), `saturation` and `lightness` from -1
    /// to 1. With `colourise` every pixel takes the hue `hue` (0 to 360)
    /// and the saturation `saturation` (0 to 1) and keeps its lightness.
    HueSaturation {
        #[serde(default)]
        hue: f32,
        #[serde(default)]
        saturation: f32,
        #[serde(default)]
        lightness: f32,
        #[serde(default)]
        colourise: bool,
    },
    /// As [`crate::Adjust::BrightnessContrast`].
    BrightnessContrast {
        #[serde(default)]
        brightness: f32,
        #[serde(default)]
        contrast: f32,
    },
    /// Each of cyan to red, magenta to green and yellow to blue from -1 to
    /// 1, for the shadows, the midtones and the highlights apart.
    ColourBalance {
        #[serde(default)]
        shadows: [f32; 3],
        #[serde(default)]
        midtones: [f32; 3],
        #[serde(default)]
        highlights: [f32; 3],
        /// Keeps each pixel's luma as it was.
        #[serde(default = "yes")]
        keep_luminosity: bool,
    },
}

fn yes() -> bool {
    true
}

fn within(what: &str, v: f32, lo: f32, hi: f32) -> Result<(), Error> {
    if v.is_finite() && v >= lo && v <= hi {
        Ok(())
    } else {
        Err(Error::Params(format!("{what} {v} is not in {lo} to {hi}")))
    }
}

fn unit(what: &str, v: f32) -> Result<(), Error> {
    within(what, v, 0.0, 1.0)
}

impl Adjustment {
    /// Its name in JSON.
    pub fn name(&self) -> &'static str {
        match self {
            Adjustment::Invert => "invert",
            Adjustment::Levels { .. } => "levels",
            Adjustment::Curves { .. } => "curves",
            Adjustment::HueSaturation { .. } => "hue_saturation",
            Adjustment::BrightnessContrast { .. } => "brightness_contrast",
            Adjustment::ColourBalance { .. } => "colour_balance",
        }
    }

    pub fn validate(&self) -> Result<(), Error> {
        match self {
            Adjustment::Invert => Ok(()),
            Adjustment::Levels {
                master,
                red,
                green,
                blue,
            } => [master, red, green, blue]
                .into_iter()
                .try_for_each(Level::validate),
            Adjustment::Curves {
                master,
                red,
                green,
                blue,
            } => [master, red, green, blue]
                .into_iter()
                .try_for_each(Curve::validate),
            Adjustment::HueSaturation {
                hue,
                saturation,
                lightness,
                colourise,
            } => {
                let (lo, hi) = if *colourise {
                    (0.0, 360.0)
                } else {
                    (-180.0, 180.0)
                };
                within("hue", *hue, lo, hi)?;
                within(
                    "saturation",
                    *saturation,
                    if *colourise { 0.0 } else { -1.0 },
                    1.0,
                )?;
                within("lightness", *lightness, -1.0, 1.0)
            }
            Adjustment::BrightnessContrast {
                brightness,
                contrast,
            } => {
                within("brightness", *brightness, -1.0, 1.0)?;
                within("contrast", *contrast, -1.0, 1.0)?;
                if *contrast >= 1.0 {
                    return Err(Error::Params("contrast is under 1".to_owned()));
                }
                Ok(())
            }
            Adjustment::ColourBalance {
                shadows,
                midtones,
                highlights,
                ..
            } => [shadows, midtones, highlights]
                .into_iter()
                .flatten()
                .try_for_each(|v| within("a balance", *v, -1.0, 1.0)),
        }
    }

    /// The adjustment ready to be applied to many pixels.
    pub fn prepare(&self) -> Prepared {
        Prepared(match self {
            Adjustment::Invert => Kind::Invert,
            Adjustment::Levels {
                master,
                red,
                green,
                blue,
            } => Kind::Levels {
                each: [*red, *green, *blue],
                master: *master,
            },
            Adjustment::Curves {
                master,
                red,
                green,
                blue,
            } => Kind::Curves {
                each: [red, green, blue].map(Curve::spline),
                master: master.spline(),
            },
            Adjustment::HueSaturation {
                hue,
                saturation,
                lightness,
                colourise,
            } => Kind::HueSaturation {
                hue: *hue,
                saturation: *saturation,
                lightness: *lightness,
                colourise: *colourise,
            },
            Adjustment::BrightnessContrast {
                brightness,
                contrast,
            } => Kind::Line {
                slope: if *contrast == 0.0 {
                    1.0
                } else {
                    ((contrast + 1.0) * std::f32::consts::FRAC_PI_4).tan()
                },
                add: *brightness,
            },
            Adjustment::ColourBalance {
                shadows,
                midtones,
                highlights,
                keep_luminosity,
            } => Kind::Balance {
                shadows: *shadows,
                midtones: *midtones,
                highlights: *highlights,
                keep: *keep_luminosity,
            },
        })
    }
}

/// An [`Adjustment`] with what does not depend on the pixel worked out.
#[derive(Clone, Debug)]
pub struct Prepared(Kind);

#[derive(Clone, Debug)]
enum Kind {
    Invert,
    Levels {
        each: [Level; 3],
        master: Level,
    },
    Curves {
        each: [Spline; 3],
        master: Spline,
    },
    HueSaturation {
        hue: f32,
        saturation: f32,
        lightness: f32,
        colourise: bool,
    },
    Line {
        slope: f32,
        add: f32,
    },
    Balance {
        shadows: [f32; 3],
        midtones: [f32; 3],
        highlights: [f32; 3],
        keep: bool,
    },
}

/// `l` towards white by `by`, or towards black when it is negative.
fn lighten(l: f32, by: f32) -> f32 {
    if by >= 0.0 {
        l + (1.0 - l) * by
    } else {
        l * (1.0 + by)
    }
}

impl Prepared {
    /// The adjusted colour of `c`; encoded values from 0 to 1.
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        match &self.0 {
            Kind::Invert => c.map(|v| 1.0 - v),
            Kind::Levels { each, master } => [0, 1, 2].map(|i| master.apply(each[i].apply(c[i]))),
            Kind::Curves { each, master } => [0, 1, 2].map(|i| master.at(each[i].at(c[i]))),
            Kind::HueSaturation {
                hue,
                saturation,
                lightness,
                colourise,
            } => {
                let [h, s, l] = rgb_to_hsl(c);
                if *colourise {
                    return hsl_to_rgb([*hue, *saturation, lighten(l, *lightness)]);
                }
                let s = if *saturation <= 0.0 {
                    s * (1.0 + saturation)
                } else if *saturation >= 1.0 {
                    if s > 0.0 { 1.0 } else { 0.0 }
                } else {
                    (s / (1.0 - saturation)).min(1.0)
                };
                hsl_to_rgb([h + hue, s, l]).map(|v| lighten(v, *lightness))
            }
            Kind::Line { slope, add } => c.map(|v| ((v - 0.5) * slope + 0.5 + add).clamp(0.0, 1.0)),
            Kind::Balance {
                shadows,
                midtones,
                highlights,
                keep,
            } => {
                // The three ranges overlap over a quarter of the scale about
                // a third and two thirds of it.
                let l = rgb_to_hsl(c)[2];
                let rise = |d: f32| (d / 0.25 + 0.5).clamp(0.0, 1.0);
                let third = 1.0 / 3.0;
                let ws = rise(third - l) * 0.7;
                let wm = rise(l - third) * rise(1.0 - third - l) * 0.7;
                let wh = rise(l - (1.0 - third)) * 0.7;
                let out = [0, 1, 2].map(|i| {
                    (c[i] + shadows[i] * ws + midtones[i] * wm + highlights[i] * wh).clamp(0.0, 1.0)
                });
                if *keep { with_luma(out, luma(c)) } else { out }
            }
        }
    }
}
