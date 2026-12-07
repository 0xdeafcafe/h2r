//! Adjustments of a rectangle: levels, hue/saturation/value, invert,
//! brightness and contrast, tint, blur and sharpen. Each is a pure
//! function of the pixels, so the window's live preview
//! ([`crate::Bitmap::preview`]) and the applied edit are the same bytes.

use serde::{Deserialize, Serialize};

use crate::canvas::Canvas;
use crate::color::Channels;
use crate::error::Error;
use crate::rect::Rect;

/// One adjustment, applied to a rectangle and some channels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Adjust {
    /// `255 - v` on the enabled channels.
    Invert,
    /// Black point, white point and gamma, on the enabled channels'
    /// encoded values: `((v - black) / (white - black)) ^ (1 / gamma)`.
    Levels {
        #[serde(default)]
        black: f32,
        #[serde(default = "one")]
        white: f32,
        #[serde(default = "one")]
        gamma: f32,
    },
    /// Hue turned by `hue` degrees; saturation and value multiplied.
    /// Needs colour channels; alpha is left as it is.
    Hsv {
        #[serde(default)]
        hue: f32,
        #[serde(default = "one")]
        saturation: f32,
        #[serde(default = "one")]
        value: f32,
    },
    /// `brightness` (-1 to 1) added and `contrast` (-1 to under 1) about
    /// the middle grey, on the enabled channels' encoded values:
    /// `(v - 0.5) * tan((contrast + 1) * pi / 4) + 0.5 + brightness`. 0 and
    /// 0 keep every pixel; contrast -1 is flat grey.
    BrightnessContrast {
        #[serde(default)]
        brightness: f32,
        #[serde(default)]
        contrast: f32,
    },
    /// The picture's grey (Rec. 601 luma) times `color`, mixed in by
    /// `amount` (0 to 1): white at 1 makes it grey, a colour at 1
    /// colourises it. Colour channels only; alpha is left as it is.
    Tint {
        color: [u8; 3],
        #[serde(default = "one")]
        amount: f32,
    },
    /// The mean of the `(2 * radius + 1)` square around each pixel (1 to
    /// 64), colour weighted by alpha so transparent pixels do not bleed
    /// their colour. Pixels past the layer's edge are the edge's
    /// (`wrap` false) or the opposite side's (`wrap` true, for a tiling
    /// texture). Pixels outside the rectangle are read, not written.
    Blur {
        radius: u32,
        #[serde(default)]
        wrap: bool,
    },
    /// Unsharp mask: `v + amount * (v - blur(v))`, the blur as
    /// [`Adjust::Blur`]'s of `radius`; `amount` 0 to 10.
    Sharpen {
        #[serde(default = "one")]
        amount: f32,
        #[serde(default = "one_u32")]
        radius: u32,
        #[serde(default)]
        wrap: bool,
    },
}

fn one_u32() -> u32 {
    1
}

/// Largest blur or sharpen radius.
pub const MAX_RADIUS: u32 = 64;

impl Adjust {
    /// The name `bitmap.adjust` takes it by.
    pub fn name(&self) -> &'static str {
        match self {
            Adjust::Invert => "invert",
            Adjust::Levels { .. } => "levels",
            Adjust::Hsv { .. } => "hsv",
            Adjust::BrightnessContrast { .. } => "brightness_contrast",
            Adjust::Tint { .. } => "tint",
            Adjust::Blur { .. } => "blur",
            Adjust::Sharpen { .. } => "sharpen",
        }
    }
}

fn one() -> f32 {
    1.0
}

impl Adjust {
    pub fn validate(&self) -> Result<(), Error> {
        let finite = |what: &str, v: f32| {
            if v.is_finite() {
                Ok(())
            } else {
                Err(Error::Params(format!("{what} is not a number")))
            }
        };
        match *self {
            Adjust::Invert => Ok(()),
            Adjust::Levels {
                black,
                white,
                gamma,
            } => {
                finite("black", black)?;
                finite("white", white)?;
                finite("gamma", gamma)?;
                if !(0.0..1.0).contains(&black) || white <= black || white > 1.0 {
                    return Err(Error::Params(
                        "levels need 0 <= black < white <= 1".to_owned(),
                    ));
                }
                if gamma <= 0.0 || gamma > 10.0 {
                    return Err(Error::Params(format!("gamma {gamma} is not in (0, 10]")));
                }
                Ok(())
            }
            Adjust::Hsv {
                hue,
                saturation,
                value,
            } => {
                finite("hue", hue)?;
                finite("saturation", saturation)?;
                finite("value", value)?;
                if saturation < 0.0 || value < 0.0 {
                    return Err(Error::Params(
                        "saturation and value are multipliers of 0 or more".to_owned(),
                    ));
                }
                Ok(())
            }
            Adjust::BrightnessContrast {
                brightness,
                contrast,
            } => {
                finite("brightness", brightness)?;
                finite("contrast", contrast)?;
                if !(-1.0..=1.0).contains(&brightness) {
                    return Err(Error::Params(format!(
                        "brightness {brightness} is not in [-1, 1]"
                    )));
                }
                if !(-1.0..1.0).contains(&contrast) {
                    return Err(Error::Params(format!(
                        "contrast {contrast} is not in [-1, 1)"
                    )));
                }
                Ok(())
            }
            Adjust::Tint { amount, .. } => {
                finite("amount", amount)?;
                if !(0.0..=1.0).contains(&amount) {
                    return Err(Error::Params(format!("amount {amount} is not in [0, 1]")));
                }
                Ok(())
            }
            Adjust::Blur { radius, .. } => radius_ok(radius),
            Adjust::Sharpen { amount, radius, .. } => {
                finite("amount", amount)?;
                if !(0.0..=10.0).contains(&amount) {
                    return Err(Error::Params(format!("amount {amount} is not in [0, 10]")));
                }
                radius_ok(radius)
            }
        }
    }
}

fn radius_ok(radius: u32) -> Result<(), Error> {
    if !(1..=MAX_RADIUS).contains(&radius) {
        return Err(Error::Params(format!(
            "radius {radius} is not in 1 to {MAX_RADIUS}"
        )));
    }
    Ok(())
}

/// Encoded value `i` (0 to 255) after brightness and contrast.
fn brightness_contrast(i: u8, brightness: f32, contrast: f32) -> u8 {
    let slope = ((contrast + 1.0) * std::f32::consts::FRAC_PI_4).tan();
    let v = (f32::from(i) / 255.0 - 0.5) * slope + 0.5 + brightness;
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// The box blur of `r` of `canvas` (each pixel the mean of the square of
/// side `2 * radius + 1` around it; colour weighted by alpha), as straight
/// RGBA in 0 to 255, row-major over `r`. Pixels past the canvas are the
/// edge's, or the opposite side's when `wrap`. The sums are of whole
/// numbers in `f64`, so sliding the window never drifts.
pub fn box_blur(canvas: &Canvas, r: Rect, radius: u32, wrap: bool) -> Vec<[f32; 4]> {
    let (w, h) = (i64::from(canvas.width()), i64::from(canvas.height()));
    let at = |v: i64, n: i64| if wrap { v.rem_euclid(n) } else { v.clamp(0, n - 1) };
    let rad = i64::from(radius);
    let n = (2 * rad + 1) as f64;
    let (rw, rh) = (r.w as usize, r.h as usize);
    let rows = rh + 2 * radius as usize;
    // Horizontal pass over the rows the vertical pass reads: premultiplied
    // sums (colour times alpha, alpha).
    let mut across = vec![[0f64; 4]; rows * rw];
    for row in 0..rows {
        let y = at(i64::from(r.y) + row as i64 - rad, h) as u32;
        let px = |x: i64| {
            let p = canvas.pixel(at(x, w) as u32, y);
            let a = f64::from(p[3]);
            [
                f64::from(p[0]) * a,
                f64::from(p[1]) * a,
                f64::from(p[2]) * a,
                a,
            ]
        };
        let x0 = i64::from(r.x);
        let mut sum = [0f64; 4];
        for x in x0 - rad..=x0 + rad {
            let p = px(x);
            for c in 0..4 {
                sum[c] += p[c];
            }
        }
        for col in 0..rw {
            across[row * rw + col] = sum;
            let x = x0 + col as i64;
            let (add, sub) = (px(x + rad + 1), px(x - rad));
            for c in 0..4 {
                sum[c] += add[c] - sub[c];
            }
        }
    }
    let mut out = vec![[0f32; 4]; rw * rh];
    for col in 0..rw {
        let mut sum = [0f64; 4];
        for row in 0..(2 * radius as usize + 1) {
            let p = across[row * rw + col];
            for c in 0..4 {
                sum[c] += p[c];
            }
        }
        for row in 0..rh {
            let a = sum[3];
            out[row * rw + col] = if a > 0.0 {
                [sum[0] / a, sum[1] / a, sum[2] / a, a / n / n].map(|v| v as f32)
            } else {
                [0.0; 4]
            };
            if row + 1 < rh {
                let add = across[(row + 2 * radius as usize + 1) * rw + col];
                let sub = across[row * rw + col];
                for c in 0..4 {
                    sum[c] += add[c] - sub[c];
                }
            }
        }
    }
    out
}

/// Applies `adjust` to `r` (clipped) on `channels`. Returns the clipped
/// rectangle.
pub fn apply(
    canvas: &mut Canvas,
    adjust: &Adjust,
    r: Rect,
    channels: Channels,
) -> Result<Rect, Error> {
    adjust.validate()?;
    let r = r.intersect(canvas.bounds());
    if r.is_empty() {
        return Ok(r);
    }
    let (_, mut data) = canvas.read_rect(r);
    match *adjust {
        Adjust::Invert => {
            for px in data.chunks_exact_mut(4) {
                for (c, v) in px.iter_mut().enumerate() {
                    if channels.get(c) {
                        *v = 255 - *v;
                    }
                }
            }
        }
        Adjust::Levels {
            black,
            white,
            gamma,
        } => {
            let mut lut = [0u8; 256];
            for (i, o) in lut.iter_mut().enumerate() {
                let t = ((i as f32 / 255.0 - black) / (white - black)).clamp(0.0, 1.0);
                *o = (t.powf(1.0 / gamma) * 255.0 + 0.5) as u8;
            }
            for px in data.chunks_exact_mut(4) {
                for (c, v) in px.iter_mut().enumerate() {
                    if channels.get(c) {
                        *v = lut[*v as usize];
                    }
                }
            }
        }
        Adjust::Hsv {
            hue,
            saturation,
            value,
        } => {
            if channels.r || channels.g || channels.b {
                for px in data.chunks_exact_mut(4) {
                    let (h, s, v) = rgb_to_hsv(px[0], px[1], px[2]);
                    let h = (h + hue).rem_euclid(360.0);
                    let out = hsv_to_rgb(h, (s * saturation).clamp(0.0, 1.0), (v * value).clamp(0.0, 1.0));
                    for (c, o) in out.into_iter().enumerate() {
                        if channels.get(c) {
                            px[c] = o;
                        }
                    }
                }
            }
        }
        Adjust::BrightnessContrast {
            brightness,
            contrast,
        } => {
            let mut lut = [0u8; 256];
            for (i, o) in lut.iter_mut().enumerate() {
                *o = brightness_contrast(i as u8, brightness, contrast);
            }
            for px in data.chunks_exact_mut(4) {
                for (c, v) in px.iter_mut().enumerate() {
                    if channels.get(c) {
                        *v = lut[*v as usize];
                    }
                }
            }
        }
        Adjust::Tint { color, amount } => {
            for px in data.chunks_exact_mut(4) {
                let luma = 0.299 * f32::from(px[0]) + 0.587 * f32::from(px[1]) + 0.114 * f32::from(px[2]);
                for c in 0..3 {
                    if channels.get(c) {
                        let to = luma * f32::from(color[c]) / 255.0;
                        let v = f32::from(px[c]);
                        px[c] = (v + (to - v) * amount).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        Adjust::Blur { radius, wrap } => {
            let blurred = box_blur(canvas, r, radius, wrap);
            for (px, b) in data.chunks_exact_mut(4).zip(&blurred) {
                for c in 0..4 {
                    if channels.get(c) {
                        px[c] = b[c].round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        Adjust::Sharpen {
            amount,
            radius,
            wrap,
        } => {
            let blurred = box_blur(canvas, r, radius, wrap);
            for (px, b) in data.chunks_exact_mut(4).zip(&blurred) {
                for c in 0..4 {
                    // A fully transparent neighbourhood has no colour to
                    // sharpen against.
                    if channels.get(c) && b[3] > 0.0 {
                        let v = f32::from(px[c]);
                        px[c] = (v + amount * (v - b[c])).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    canvas.write_rect(r, &data)?;
    Ok(r)
}

fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |f: f32| ((f + m) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    [byte(r), byte(g), byte(b)]
}
