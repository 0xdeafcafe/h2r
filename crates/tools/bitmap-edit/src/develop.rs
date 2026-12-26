//! Developing a picture: a screenshot or a photograph given its light and
//! colour by settings that are kept beside it, as Lightroom does.
//!
//! A [`Photo`] is the source and is never written: nothing here takes one
//! mutably. A [`Develop`] is every setting, a value that can be stored,
//! copied to another picture ([`Develop::paste`]) or named ([`Preset`]).
//! [`Photo::develop`] makes the picture the settings describe, each time
//! from the source, so no change ever adds to the harm of the one before.
//!
//! # The order
//!
//! 1. The crop and the straightening.
//! 2. In linear light, with values over white still whole: temperature and
//!    tint, exposure, then highlights, shadows, whites, blacks and contrast
//!    on the brightness, and the vignette. So a sky that is over white
//!    comes back when the highlights are pulled down.
//! 3. What is over white is cut off, and the rest works on the values as a
//!    screen has them: curves, the colour mixer, vibrance and saturation,
//!    the split tone, sharpening and grain.
//!
//! Alpha goes through as it is. The settings of a new [`Develop`] leave
//! every pixel as it was.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::adjustment::{Adjustment, Curve, Prepared};
use crate::blend::{bytes, luma, scatter};
use crate::canvas::{Canvas, check_size};
use crate::color::{hsl_to_rgb, rgb_to_hsl, to_linear};
use crate::error::Error;

/// Linear light as the sRGB curve encodes it, going on past 1.
fn encode(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v.max(0.0) * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// The other way.
fn decode(v: f32) -> f32 {
    if v <= 0.040_45 {
        v.max(0.0) / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// How much light a linear colour is.
fn light(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

// ---- the settings -------------------------------------------------------------

/// The hues the colour mixer has a band for, in order.
pub const BANDS: [(&str, f32); 8] = [
    ("red", 0.0),
    ("orange", 30.0),
    ("yellow", 60.0),
    ("green", 120.0),
    ("aqua", 180.0),
    ("blue", 240.0),
    ("purple", 270.0),
    ("magenta", 300.0),
];

/// What the mixer does to the colours round one hue; each -1 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Band {
    /// Towards the bands before or after it, up to 30 degrees.
    pub hue: f32,
    pub saturation: f32,
    pub luminance: f32,
}

/// A curve for all three channels, then one for each.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curves {
    pub master: Curve,
    pub red: Curve,
    pub green: Curve,
    pub blue: Curve,
}

/// A colour for the shadows and one for the highlights: each a hue in
/// degrees and how much of it, 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SplitTone {
    pub shadow_hue: f32,
    pub shadow_amount: f32,
    pub highlight_hue: f32,
    pub highlight_amount: f32,
    /// -1 gives more of the picture to the shadows' colour, 1 to the
    /// highlights'.
    pub balance: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sharpen {
    /// 0 to 3.
    pub amount: f32,
    /// How wide an edge it looks for, in pixels, 0.3 to 5.
    pub radius: f32,
    /// 0 sharpens everything; up to 1 leaves what is nearly flat alone, so
    /// noise is not sharpened with the edges.
    pub masking: f32,
}

impl Default for Sharpen {
    fn default() -> Self {
        Sharpen {
            amount: 0.0,
            radius: 1.0,
            masking: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vignette {
    /// -1 darkens the corners by two stops, 1 lightens them as much.
    pub amount: f32,
    /// How far out it begins: 0 at the middle, 1 at the corners.
    pub midpoint: f32,
    /// How softly it comes in, 0 to 1.
    pub feather: f32,
}

impl Default for Vignette {
    fn default() -> Self {
        Vignette {
            amount: 0.0,
            midpoint: 0.5,
            feather: 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grain {
    /// 0 to 1.
    pub amount: f32,
    /// How large a grain is, in pixels, 1 to 8.
    pub size: f32,
    /// Another number is another grain; one number is always the same.
    pub seed: u32,
}

impl Default for Grain {
    fn default() -> Self {
        Grain {
            amount: 0.0,
            size: 1.0,
            seed: 0,
        }
    }
}

/// The part of the picture that is kept, as shares of its width and height:
/// left, top, width and height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Crop(pub [f32; 4]);

/// Every setting of a developed picture. Settings with no unit named go
/// from -1 to 1, and 0 leaves the picture as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Develop {
    /// Cooler to warmer.
    pub temperature: f32,
    /// Greener to more magenta.
    pub tint: f32,
    /// In stops, -8 to 8: each doubles the light.
    pub exposure: f32,
    pub contrast: f32,
    /// Under 0 brings back what is near white and over it.
    pub highlights: f32,
    pub shadows: f32,
    /// Where white is.
    pub whites: f32,
    /// Where black is.
    pub blacks: f32,
    pub curves: Curves,
    /// By [`BANDS`].
    pub mixer: [Band; 8],
    /// Saturation, for the dull colours first.
    pub vibrance: f32,
    pub saturation: f32,
    pub split_tone: SplitTone,
    pub sharpen: Sharpen,
    pub vignette: Vignette,
    pub grain: Grain,
    /// Turns the picture clockwise, in degrees, -45 to 45.
    pub straighten: f32,
    /// Without one, the whole picture, or when it is straightened the
    /// largest part of its shape with no empty corner.
    pub crop: Option<Crop>,
}

/// A group of settings, for copying some of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Temperature and tint.
    WhiteBalance,
    /// Exposure, contrast, highlights, shadows, whites and blacks.
    Light,
    Curves,
    /// The mixer, vibrance and saturation.
    Colour,
    SplitTone,
    Sharpen,
    /// The vignette and the grain.
    Effects,
    /// The crop and the straightening.
    Crop,
}

impl Part {
    pub const ALL: [Part; 8] = [
        Part::WhiteBalance,
        Part::Light,
        Part::Curves,
        Part::Colour,
        Part::SplitTone,
        Part::Sharpen,
        Part::Effects,
        Part::Crop,
    ];

    /// What a paste takes when nobody says: all but the crop, which is about
    /// the one picture.
    pub const LOOK: [Part; 7] = [
        Part::WhiteBalance,
        Part::Light,
        Part::Curves,
        Part::Colour,
        Part::SplitTone,
        Part::Sharpen,
        Part::Effects,
    ];
}

impl Develop {
    /// Checks every setting is a number in its range.
    pub fn validate(&self) -> Result<(), Error> {
        let within = |what: &str, v: f32, lo: f32, hi: f32| {
            if v >= lo && v <= hi {
                Ok(())
            } else {
                Err(Error::Params(format!("{what} {v} is not in {lo} to {hi}")))
            }
        };
        for (what, v) in [
            ("temperature", self.temperature),
            ("tint", self.tint),
            ("contrast", self.contrast),
            ("highlights", self.highlights),
            ("shadows", self.shadows),
            ("whites", self.whites),
            ("blacks", self.blacks),
            ("vibrance", self.vibrance),
            ("saturation", self.saturation),
            ("the split tone's balance", self.split_tone.balance),
            ("the vignette's amount", self.vignette.amount),
        ] {
            within(what, v, -1.0, 1.0)?;
        }
        for ((name, _), b) in BANDS.iter().zip(&self.mixer) {
            for v in [b.hue, b.saturation, b.luminance] {
                within(&format!("the mixer's {name}"), v, -1.0, 1.0)?;
            }
        }
        for c in [
            &self.curves.master,
            &self.curves.red,
            &self.curves.green,
            &self.curves.blue,
        ] {
            c.validate()?;
        }
        within("exposure", self.exposure, -8.0, 8.0)?;
        within("the shadows' hue", self.split_tone.shadow_hue, 0.0, 360.0)?;
        within(
            "the highlights' hue",
            self.split_tone.highlight_hue,
            0.0,
            360.0,
        )?;
        for (what, v) in [
            ("the shadows' colour", self.split_tone.shadow_amount),
            ("the highlights' colour", self.split_tone.highlight_amount),
            ("the sharpening's masking", self.sharpen.masking),
            ("the vignette's midpoint", self.vignette.midpoint),
            ("the vignette's feather", self.vignette.feather),
            ("the grain", self.grain.amount),
        ] {
            within(what, v, 0.0, 1.0)?;
        }
        within("the sharpening", self.sharpen.amount, 0.0, 3.0)?;
        within("the sharpening's radius", self.sharpen.radius, 0.3, 5.0)?;
        within("the grain's size", self.grain.size, 1.0, 8.0)?;
        within("straighten", self.straighten, -45.0, 45.0)?;
        if let Some(Crop([x, y, w, h])) = self.crop {
            within("the crop's left", x, 0.0, 1.0)?;
            within("the crop's top", y, 0.0, 1.0)?;
            within("the crop's width", w, 0.0, 1.0)?;
            within("the crop's height", h, 0.0, 1.0)?;
            // A whisker over the edge is rounding in who dragged it.
            if w <= 0.0 || h <= 0.0 || x + w > 1.0001 || y + h > 1.0001 {
                return Err(Error::Params(
                    "the crop is not a part of the picture".to_owned(),
                ));
            }
        }
        Ok(())
    }

    /// Takes the settings of `parts` from another picture's.
    pub fn paste(&mut self, from: &Develop, parts: &[Part]) {
        for part in parts {
            match part {
                Part::WhiteBalance => {
                    self.temperature = from.temperature;
                    self.tint = from.tint;
                }
                Part::Light => {
                    self.exposure = from.exposure;
                    self.contrast = from.contrast;
                    self.highlights = from.highlights;
                    self.shadows = from.shadows;
                    self.whites = from.whites;
                    self.blacks = from.blacks;
                }
                Part::Curves => self.curves = from.curves.clone(),
                Part::Colour => {
                    self.mixer = from.mixer;
                    self.vibrance = from.vibrance;
                    self.saturation = from.saturation;
                }
                Part::SplitTone => self.split_tone = from.split_tone,
                Part::Sharpen => self.sharpen = from.sharpen,
                Part::Effects => {
                    self.vignette = from.vignette;
                    self.grain = from.grain;
                }
                Part::Crop => {
                    self.straighten = from.straighten;
                    self.crop = from.crop;
                }
            }
        }
    }

    /// The crop and the straightening alone: what "before" is shown with, so
    /// that the two pictures lie on each other.
    pub fn framing(&self) -> Develop {
        let mut out = Develop::default();
        out.paste(self, &[Part::Crop]);
        out
    }
}

/// Settings with a name, for other pictures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    /// What it sets; it leaves the rest of a picture's settings alone.
    pub parts: Vec<Part>,
    pub settings: Develop,
}

impl Preset {
    /// `settings` with the preset's put on them.
    pub fn on(&self, settings: &Develop) -> Develop {
        let mut out = settings.clone();
        out.paste(&self.settings, &self.parts);
        out
    }
}

// ---- the picture --------------------------------------------------------------

/// A picture to develop: linear light with straight alpha, where 1 is white
/// and a value may be over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    width: u32,
    height: u32,
    px: Arc<[[f32; 4]]>,
}

impl Photo {
    /// From RGBA8 as a screen shows it.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Photo, Error> {
        check_size(width, height)?;
        let need = width as usize * height as usize * 4;
        if rgba.len() != need {
            return Err(Error::Rect(format!(
                "{width}x{height} needs {need} bytes, got {}",
                rgba.len()
            )));
        }
        let px = rgba
            .chunks_exact(4)
            .map(|p| {
                [
                    to_linear(p[0]),
                    to_linear(p[1]),
                    to_linear(p[2]),
                    f32::from(p[3]) / 255.0,
                ]
            })
            .collect();
        Ok(Photo { width, height, px })
    }

    pub fn from_canvas(c: &Canvas) -> Result<Photo, Error> {
        Photo::from_rgba(c.width(), c.height(), &c.to_rgba())
    }

    /// From linear light, as a renderer has it before its picture is made to
    /// fit a screen.
    pub fn from_linear(width: u32, height: u32, px: Vec<[f32; 4]>) -> Result<Photo, Error> {
        check_size(width, height)?;
        if px.len() != width as usize * height as usize {
            return Err(Error::Rect(format!(
                "{width}x{height} needs {} pixels, got {}",
                width as usize * height as usize,
                px.len()
            )));
        }
        if px.iter().flatten().any(|v| !v.is_finite()) {
            return Err(Error::Params("a pixel's light is not a number".to_owned()));
        }
        Ok(Photo {
            width,
            height,
            px: px.into(),
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The size the picture has with these settings.
    pub fn size_with(&self, d: &Develop) -> Result<(u32, u32), Error> {
        d.validate()?;
        let [_, _, w, h] = self.frame(d);
        Ok((w, h))
    }

    /// The picture the settings make.
    pub fn develop(&self, d: &Develop) -> Result<Canvas, Error> {
        d.validate()?;
        let (w, h, px) = self.framed(d);
        let look = Look::new(d);
        let mut out: Vec<[f32; 4]> = px
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let at = (i as u32 % w, i as u32 / w);
                let fall = vignette(&d.vignette, at, w, h);
                let c = look.colour([p[0], p[1], p[2]], fall);
                [c[0], c[1], c[2], p[3]]
            })
            .collect();
        sharpen(&d.sharpen, w as usize, h as usize, &mut out);
        grain(&d.grain, w, &mut out);
        let rgba: Vec<u8> = out.into_iter().flat_map(bytes).collect();
        Canvas::from_rgba(w, h, &rgba)
    }

    /// The source with the settings' crop and nothing else done to it.
    pub fn before(&self, d: &Develop) -> Result<Canvas, Error> {
        self.develop(&d.framing())
    }

    /// Before and after in one picture, meeting `at` of the way across
    /// (or, with `down`, of the way down): before is on the left or on top.
    pub fn compare(&self, d: &Develop, at: f32, down: bool) -> Result<Canvas, Error> {
        if !(0.0..=1.0).contains(&at) {
            return Err(Error::Params(format!("{at} of the way is not in 0 to 1")));
        }
        let (before, mut out) = (self.before(d)?, self.develop(d)?);
        let mut part = out.bounds();
        if down {
            part.h = (part.h as f32 * at).round() as u32;
        } else {
            part.w = (part.w as f32 * at).round() as u32;
        }
        if !part.is_empty() {
            out.write_rect(part, &before.read_rect(part).1)?;
        }
        Ok(out)
    }

    /// What is kept, in whole pixels: left, top, width and height, about the
    /// straightened picture.
    fn frame(&self, d: &Develop) -> [u32; 4] {
        let Some(Crop([x, y, cw, ch])) = d.crop else {
            let k = whole_share(self.width as f32, self.height as f32, d.straighten);
            // Inwards to whole pixels, so that no corner is part empty.
            let side = |n: u32| {
                let off = ((n as f32 * (1.0 - k) * 0.5).ceil() as u32).min((n - 1) / 2);
                (off, n - 2 * off)
            };
            let ((x, w), (y, h)) = (side(self.width), side(self.height));
            return [x, y, w, h];
        };
        let side = |from: f32, long: f32, n: u32| {
            let a = ((from * n as f32).round() as u32).min(n - 1);
            let b = (((from + long) * n as f32).round() as u32).clamp(a + 1, n);
            (a, b - a)
        };
        let ((x, w), (y, h)) = (side(x, cw, self.width), side(y, ch, self.height));
        [x, y, w, h]
    }

    /// The kept part, straightened. What is turned in from past the
    /// picture's edge is clear.
    fn framed(&self, d: &Develop) -> (u32, u32, Vec<[f32; 4]>) {
        let [x0, y0, w, h] = self.frame(d);
        let mut out = Vec::with_capacity(w as usize * h as usize);
        if d.straighten == 0.0 {
            for y in y0..y0 + h {
                let row = y as usize * self.width as usize;
                out.extend_from_slice(&self.px[row + x0 as usize..][..w as usize]);
            }
            return (w, h, out);
        }
        let (sin, cos) = d.straighten.to_radians().sin_cos();
        let (mx, my) = (self.width as f32 * 0.5, self.height as f32 * 0.5);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let (dx, dy) = (x as f32 + 0.5 - mx, y as f32 + 0.5 - my);
                // Back to where the pixel was before the turn.
                out.push(self.between(mx + dx * cos + dy * sin, my - dx * sin + dy * cos));
            }
        }
        (w, h, out)
    }

    /// The picture between its pixels. Within half a pixel of the edge it is
    /// the edge's own; past that, clear.
    fn between(&self, x: f32, y: f32) -> [f32; 4] {
        let (w, h) = (self.width as f32, self.height as f32);
        // A whisker past the edge is rounding.
        if !(x >= -0.01 && y >= -0.01 && x <= w + 0.01 && y <= h + 0.01) {
            return [0.0; 4];
        }
        let (x, y) = ((x - 0.5).clamp(0.0, w - 1.0), (y - 0.5).clamp(0.0, h - 1.0));
        let (s, t) = (x.fract(), y.fract());
        let (i, j) = (x as usize, y as usize);
        let (i2, j2) = (
            (i + 1).min(self.width as usize - 1),
            (j + 1).min(self.height as usize - 1),
        );
        let mut sum = [0.0f32; 4];
        for (i, j, k) in [
            (i, j, (1.0 - s) * (1.0 - t)),
            (i2, j, s * (1.0 - t)),
            (i, j2, (1.0 - s) * t),
            (i2, j2, s * t),
        ] {
            let p = self.px[j * self.width as usize + i];
            for c in 0..3 {
                sum[c] += p[c] * p[3] * k;
            }
            sum[3] += p[3] * k;
        }
        if sum[3] <= 0.0 {
            return [0.0; 4];
        }
        [sum[0] / sum[3], sum[1] / sum[3], sum[2] / sum[3], sum[3]]
    }
}

/// How large a part of a `w` by `h` picture's own shape, about its middle,
/// has no empty corner once the picture is turned.
fn whole_share(w: f32, h: f32, degrees: f32) -> f32 {
    if degrees == 0.0 {
        return 1.0;
    }
    let (sin, cos) = degrees.abs().to_radians().sin_cos();
    (w / (w * cos + h * sin)).min(h / (w * sin + h * cos))
}

/// Each picture with the same settings, in order, one at a time: a batch
/// holds no more than the picture it is on.
pub fn develop_all<'a>(
    photos: impl IntoIterator<Item = &'a Photo>,
    d: &Develop,
) -> impl Iterator<Item = Result<Canvas, Error>> {
    photos.into_iter().map(move |p| p.develop(d))
}

// ---- light and colour ---------------------------------------------------------

/// The settings with what does not depend on the pixel worked out.
struct Look<'a> {
    d: &'a Develop,
    /// Temperature, tint and exposure, on each channel's light.
    gain: [f32; 3],
    /// Whether anything is done to the brightness.
    toned: bool,
    curves: Option<Prepared>,
    mixed: bool,
    /// The split tone's two colours, as what they add to a grey.
    tones: Option<[[f32; 3]; 2]>,
}

impl<'a> Look<'a> {
    fn new(d: &'a Develop) -> Look<'a> {
        let (warm, tint) = (d.temperature * 0.5, d.tint * 0.5);
        let gain = [
            (warm + tint * 0.5).exp2(),
            (-tint).exp2(),
            (tint * 0.5 - warm).exp2(),
        ];
        // White keeps its brightness whatever colour it takes.
        let k = d.exposure.exp2() / light(gain);
        let gain = if d.temperature == 0.0 && d.tint == 0.0 {
            [d.exposure.exp2(); 3]
        } else {
            gain.map(|v| v * k)
        };
        let toned = [d.contrast, d.highlights, d.shadows, d.whites, d.blacks]
            .iter()
            .any(|v| *v != 0.0);
        let s = &d.split_tone;
        let colour = |hue: f32, amount: f32| {
            let c = hsl_to_rgb([hue, 1.0, 0.5]);
            let l = luma(c);
            c.map(|v| (v - l) * amount * 0.35)
        };
        Look {
            d,
            gain,
            toned,
            curves: (d.curves != Curves::default()).then(|| {
                Adjustment::Curves {
                    master: d.curves.master.clone(),
                    red: d.curves.red.clone(),
                    green: d.curves.green.clone(),
                    blue: d.curves.blue.clone(),
                }
                .prepare()
            }),
            mixed: d.mixer != [Band::default(); 8],
            tones: (s.shadow_amount > 0.0 || s.highlight_amount > 0.0).then(|| {
                [
                    colour(s.shadow_hue, s.shadow_amount),
                    colour(s.highlight_hue, s.highlight_amount),
                ]
            }),
        }
    }

    /// A linear colour as the settings show it, encoded, 0 to 1. `fall` is
    /// what the vignette leaves of its light.
    fn colour(&self, c: [f32; 3], fall: f32) -> [f32; 3] {
        let mut c = [0, 1, 2].map(|i| c[i].max(0.0) * self.gain[i]);
        if self.toned {
            c = self.tone(c);
        }
        let mut c = c.map(|v| encode(v * fall).min(1.0));
        if let Some(curves) = &self.curves {
            c = curves.apply(c);
        }
        if self.mixed {
            c = mix(&self.d.mixer, c);
        }
        if self.d.vibrance != 0.0 || self.d.saturation != 0.0 {
            let l = luma(c);
            let dull = 1.0 - (c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]));
            let k = (1.0 + self.d.saturation) * (1.0 + self.d.vibrance * dull * dull);
            c = c.map(|v| (l + (v - l) * k).clamp(0.0, 1.0));
        }
        if let Some([shadow, highlight]) = &self.tones {
            let l = luma(c);
            // Black and white have no colour to give.
            let room = 4.0 * l * (1.0 - l);
            let k = (l + 0.5 * self.d.split_tone.balance).clamp(0.0, 1.0);
            c = [0, 1, 2].map(|i| {
                let add = shadow[i] * (1.0 - k) + highlight[i] * k;
                (c[i] + add * room).clamp(0.0, 1.0)
            });
        }
        c
    }

    /// The brightness moved by the five tone settings, and the colour with
    /// it: its channels keep their shares of the light.
    fn tone(&self, c: [f32; 3]) -> [f32; 3] {
        let was = light(c);
        let now = decode(self.level(encode(was)));
        if was > 1e-6 {
            c.map(|v| v * now / was)
        } else {
            [now; 3]
        }
    }

    /// An encoded brightness, over 1 for what is over white, through the
    /// five tone settings. It never turns two brightnesses round.
    fn level(&self, e: f32) -> f32 {
        let d = self.d;
        let mut e = e;
        if d.highlights < 0.0 && e > 0.5 {
            // A shoulder: at the full setting an encoded 2, near five times
            // white's light, comes down to white.
            let over = e - 0.5;
            e = 0.5 + over / (1.0 - d.highlights * over * 4.0 / 3.0);
        } else if d.highlights > 0.0 && e < 1.0 {
            e += 0.9 * d.highlights * e * e * e * (1.0 - e);
        }
        if d.shadows != 0.0 && e < 1.0 {
            let k = if d.shadows > 0.0 { 2.0 } else { 0.9 };
            let left = 1.0 - e;
            e += k * d.shadows * e * left * left * left;
        }
        if d.whites != 0.0 {
            let near = e.min(1.0);
            e *= 1.0 + 0.25 * d.whites * near * near;
        }
        if d.blacks != 0.0 && e < 1.0 {
            let left = 1.0 - e;
            e = (e + 0.15 * d.blacks * left * left * left).max(0.0);
        }
        if d.contrast != 0.0 && e < 1.0 {
            let k = if d.contrast > 0.0 { 1.8 } else { 3.2 };
            e += k * d.contrast * (e - 0.5) * e * (1.0 - e);
        }
        e.max(0.0)
    }
}

/// The colour mixer: each colour takes from the two bands its hue is
/// between, and a grey from none.
fn mix(bands: &[Band; 8], c: [f32; 3]) -> [f32; 3] {
    let [h, s, l] = rgb_to_hsl(c);
    if s <= 0.0 {
        return c;
    }
    let h = h.rem_euclid(360.0);
    let i = BANDS.iter().rposition(|b| b.1 <= h).unwrap_or(0);
    let next = (i + 1) % BANDS.len();
    let end = if next == 0 { 360.0 } else { BANDS[next].1 };
    let t = (h - BANDS[i].1) / (end - BANDS[i].1);
    let of = |f: fn(&Band) -> f32| f(&bands[i]) * (1.0 - t) + f(&bands[next]) * t;
    let (hue, saturation, luminance) = (of(|b| b.hue), of(|b| b.saturation), of(|b| b.luminance));
    // A colour that is nearly grey is moved little: its hue is mostly noise.
    let chroma = c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
    let sure = (chroma * 4.0).min(1.0);
    hsl_to_rgb([
        h + 30.0 * hue,
        (s * (1.0 + saturation)).clamp(0.0, 1.0),
        (l + luminance * sure * l * (1.0 - l)).clamp(0.0, 1.0),
    ])
}

/// How much of its light a pixel keeps.
fn vignette(v: &Vignette, at: (u32, u32), w: u32, h: u32) -> f32 {
    if v.amount == 0.0 {
        return 1.0;
    }
    let from = |n: u32, long: u32| (n as f32 + 0.5) / long as f32 * 2.0 - 1.0;
    let (x, y) = (from(at.0, w), from(at.1, h));
    // 0 in the middle, 1 in a corner.
    let far = ((x * x + y * y) * 0.5).sqrt();
    let wide = (0.05 + 0.95 * v.feather) * 0.5;
    let t = ((far - v.midpoint + wide) / (2.0 * wide)).clamp(0.0, 1.0);
    (2.0 * v.amount * t * t * (3.0 - 2.0 * t)).exp2()
}

/// Adds to each pixel how much brighter it is than what is round it.
fn sharpen(s: &Sharpen, w: usize, h: usize, px: &mut [[f32; 4]]) {
    if s.amount == 0.0 {
        return;
    }
    let l: Vec<f32> = px.iter().map(|p| luma([p[0], p[1], p[2]])).collect();
    let soft = blurred(&l, w, h, s.radius);
    let least = s.masking * 0.1;
    for (p, (l, soft)) in px.iter_mut().zip(l.iter().zip(&soft)) {
        let edge = l - soft;
        let sure = if least > 0.0 {
            let t = (edge.abs() / least).min(1.0);
            t * t * (3.0 - 2.0 * t)
        } else {
            1.0
        };
        for v in &mut p[..3] {
            *v = (*v + edge * s.amount * sure).clamp(0.0, 1.0);
        }
    }
}

/// A bell-shaped blur `radius` pixels wide, the picture's edge going on for
/// ever.
fn blurred(v: &[f32], w: usize, h: usize, radius: f32) -> Vec<f32> {
    let reach = (radius * 3.0).ceil() as usize;
    let mut bell: Vec<f32> = (0..=reach)
        .map(|i| (-((i * i) as f32) / (2.0 * radius * radius)).exp())
        .collect();
    let whole = bell[0] + 2.0 * bell[1..].iter().sum::<f32>();
    for k in &mut bell {
        *k /= whole;
    }
    let pass = |v: &[f32], n: usize, step: usize, at: &dyn Fn(usize) -> (usize, usize)| {
        (0..v.len())
            .map(|o| {
                // The line's first value, and how far along it this one is.
                let (first, i) = at(o);
                let mut sum = v[o] * bell[0];
                for (r, k) in bell.iter().enumerate().skip(1) {
                    let (a, b) = (i.saturating_sub(r), (i + r).min(n - 1));
                    sum += k * (v[first + a * step] + v[first + b * step]);
                }
                sum
            })
            .collect::<Vec<f32>>()
    };
    let across = pass(v, w, 1, &|o| (o - o % w, o % w));
    pass(&across, h, w, &|o| (o % w, o / w))
}

/// Film's grain: most in the middle tones, none in black and white.
fn grain(g: &Grain, w: u32, px: &mut [[f32; 4]]) {
    if g.amount == 0.0 {
        return;
    }
    let by = g.seed.wrapping_mul(0x9e37_79b9);
    let at = |x: u32, y: u32| scatter(x.wrapping_add(by), y ^ by) - 0.5;
    for (i, p) in px.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        let (x, y) = (x / g.size, y / g.size);
        let (s, t) = (x.fract(), y.fract());
        let (i, j) = (x as u32, y as u32);
        let top = at(i, j) * (1.0 - s) + at(i + 1, j) * s;
        let low = at(i, j + 1) * (1.0 - s) + at(i + 1, j + 1) * s;
        let n = top * (1.0 - t) + low * t;
        let l = luma([p[0], p[1], p[2]]);
        let add = n * g.amount * 0.35 * 4.0 * l * (1.0 - l);
        for v in &mut p[..3] {
            *v = (*v + add).clamp(0.0, 1.0);
        }
    }
}

// ---- working on one -----------------------------------------------------------

/// Most steps back a [`Developing`] keeps; the settings are small.
pub const DEVELOP_HISTORY: usize = 256;

/// A picture being developed: the source, the settings as they are, and the
/// ones before them.
#[derive(Clone, Debug)]
pub struct Developing {
    photo: Photo,
    now: Develop,
    undo: Vec<Develop>,
    redo: Vec<Develop>,
}

impl Developing {
    /// Starts on `photo` with settings it was kept with, or new ones.
    pub fn new(photo: Photo, settings: Develop) -> Result<Developing, Error> {
        settings.validate()?;
        Ok(Developing {
            photo,
            now: settings,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    pub fn photo(&self) -> &Photo {
        &self.photo
    }

    /// The settings now: what copying takes and what is kept in a file.
    pub fn settings(&self) -> &Develop {
        &self.now
    }

    /// Makes `to` the settings, as one step. Answers whether they were any
    /// different.
    pub fn set(&mut self, to: Develop) -> Result<bool, Error> {
        to.validate()?;
        if to == self.now {
            return Ok(false);
        }
        self.redo.clear();
        self.undo.push(std::mem::replace(&mut self.now, to));
        if self.undo.len() > DEVELOP_HISTORY {
            self.undo.remove(0);
        }
        Ok(true)
    }

    /// Takes the settings of `parts` from another picture's.
    pub fn paste(&mut self, from: &Develop, parts: &[Part]) -> Result<bool, Error> {
        let mut to = self.now.clone();
        to.paste(from, parts);
        self.set(to)
    }

    /// Back to the source, as a step that can be undone.
    pub fn reset(&mut self) -> Result<bool, Error> {
        self.set(Develop::default())
    }

    /// Answers whether there was a step to go back.
    pub fn undo(&mut self) -> bool {
        let Some(to) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.now, to));
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(to) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.now, to));
        true
    }

    pub fn before(&self) -> Result<Canvas, Error> {
        self.photo.before(&self.now)
    }

    pub fn after(&self) -> Result<Canvas, Error> {
        self.photo.develop(&self.now)
    }

    /// As [`Photo::compare`].
    pub fn compare(&self, at: f32, down: bool) -> Result<Canvas, Error> {
        self.photo.compare(&self.now, at, down)
    }
}

#[cfg(test)]
#[path = "develop_tests.rs"]
mod tests;
