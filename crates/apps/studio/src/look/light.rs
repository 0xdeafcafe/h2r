//! The key painting's light, the look flow's Lighting slice
//! (docs/apps/studio/concepts.md, "Lighting"): the sun's and the fill's
//! colours and their ratio, measured from the sides of one role the key
//! shows facing the sun and facing away, and the sky's tint from the top of
//! the painting. The values are proposed as `look.yaml`'s `sun` and `fill`
//! rows and written into `blockout.yaml`'s `mood` by the look's Accept.
//!
//! The light model is the stage's day bay (`content_kit::stage::light`):
//! a face takes `fill * up + sun.color * power * max(n . s, 0)`, `up` being
//! `0.5 + 0.5 n.z`. Over one material of albedo `a` (a grey: the painting's
//! colour is the light's), a side facing away from the sun shows
//! `a * fill * up_s` and a side facing it `a * (fill * up_l + sun * d)`, `d`
//! its mean `n . s`. So, per channel:
//!
//! ```text
//! a * sun  = (lit - shade * up_l / up_s) / d
//! a * fill = shade / up_s
//! ```
//!
//! `a` is unknown: the colours are each scaled to a brightest channel of 1,
//! the sun keeps its intensity, and the fill's intensity is the sun's over
//! the measured ratio. The sun's direction and intensity are kept (the
//! lit and shaded sides are told apart by the current sun).
//!
//! | Step | Rule ([`VERSION`]) |
//! |---|---|
//! | Samples | pixels of a qualified region (`look::region`) of the key whose 5 by 5 neighbourhood is all of the same face (the frame's edge allowed); the painting box-sampled to the passes' size |
//! | Sides | lit at `n . s` of [`LIT_MIN`] or more, shaded at [`SHADE_MAX`] or less, under the document's current sun |
//! | Role | the role with the most samples on its fewer side; ties go to `floor`, `wall`, `ceiling`, `trim` in that order. Each side needs [`MIN_SAMPLES`] |
//! | Abstain | too few samples a side; a channel whose direct light is under [`DIRECT_MIN`] (the painting is lit from elsewhere); a black shade |
//! | Sky tint | the mean colour of the background pixels in the top quarter of the passes, [`MIN_SAMPLES`] of them; reported, never written |

use blockout_build::Built;
use blockout_build::mood::{Fill, INTENSITY_MAX, Sun};
use content_kit::stage::Lights;
use serde_json::{Value, json};

use super::colour::{encode, hex, linear, round3};
use super::{Inputs, Measured};
use crate::concepts::passes::{BACKGROUND, ROLES};

pub const VERSION: &str = "look-light/1";
/// The least `n . s` of a lit sample.
pub const LIT_MIN: f32 = 0.25;
/// The most `n . s` of a shaded sample.
pub const SHADE_MAX: f32 = 0.05;
/// Samples a side needs, and the sky's top quarter.
pub const MIN_SAMPLES: usize = 24;
/// The least direct light, linear, a channel of the lit side must show
/// over its shade.
pub const DIRECT_MIN: f32 = 0.01;
/// How far a sample's neighbours must be of its own face.
const ERODE: i64 = 2;

/// The light a face of normal `n` takes from `lights` in [`measure`]'s
/// model: the sun and the fill, no shadow and no light from the ground,
/// linear RGB.
pub fn light_at(n: [f32; 3], lights: &Lights) -> [f32; 3] {
    let s = lights.sun.direction();
    let ndl = (n[0] * s[0] + n[1] * s[1] + n[2] * s[2]).max(0.0);
    let up = 0.5 + 0.5 * n[2];
    [0, 1, 2].map(|c| lights.fill[c] * up + lights.sun.color[c] * lights.sun.power * ndl)
}

/// One side's samples.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Side {
    pub pixels: usize,
    /// The mean linear colour.
    pub mean: [f32; 3],
    /// The mean `n . s` and `up`.
    pub ndl: f32,
    pub up: f32,
}

impl Side {
    fn json(&self) -> Value {
        json!({
            "pixels": self.pixels,
            "colour": hex(self.mean.map(encode)),
            "linear": self.mean.map(round3),
            "ndl": round3(self.ndl),
            "up": round3(self.up),
        })
    }
}

#[derive(Default)]
struct Acc {
    n: usize,
    sum: [f64; 3],
    ndl: f64,
    up: f64,
}

impl Acc {
    fn add(&mut self, rgb: [u8; 3], ndl: f32, up: f32) {
        self.n += 1;
        for c in 0..3 {
            self.sum[c] += f64::from(linear(rgb[c]));
        }
        self.ndl += f64::from(ndl);
        self.up += f64::from(up);
    }

    fn side(&self) -> Side {
        let n = self.n.max(1) as f64;
        Side {
            pixels: self.n,
            mean: self.sum.map(|v| (v / n) as f32),
            ndl: (self.ndl / n) as f32,
            up: (self.up / n) as f32,
        }
    }
}

/// What the key's light measured to.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub role: &'static str,
    /// The qualified regions sampled, `brush/role`.
    pub from: Vec<String>,
    pub lit: Side,
    pub shade: Side,
    /// The sun's brightest channel over the fill's (`a` cancels).
    pub ratio: f32,
    pub sun: Sun,
    pub fill: Fill,
}

/// The light, or why it abstains, and the sky's tint.
#[derive(Clone, Debug, PartialEq)]
pub struct LightReport {
    pub light: Result<Light, String>,
    pub sky_tint: Option<[u8; 3]>,
}

impl LightReport {
    pub fn json(&self) -> Value {
        let mut v = match &self.light {
            Ok(l) => json!({
                "role": l.role,
                "from": l.from,
                "lit": l.lit.json(),
                "shade": l.shade.json(),
                "ratio": round3(l.ratio),
                "sun": l.sun.json(),
                "fill": l.fill.json(),
                "kept": ["sun.azimuth", "sun.elevation", "sun.intensity"],
                "abstained": Value::Null,
            }),
            Err(why) => json!({"abstained": why}),
        };
        v["version"] = json!(VERSION);
        v["sky_tint"] = json!(self.sky_tint.map(hex));
        v["sky"] = json!(
            "a tint only: the sky is a key of the base's skies (blockout.yaml mood.sky), set by hand"
        );
        v
    }

    pub fn measured(&self) -> Option<&Light> {
        self.light.as_ref().ok()
    }
}

/// The painting at the passes' size.
fn painting_rgb(inp: &Inputs<'_>) -> Vec<[u8; 3]> {
    let (w, h) = (inp.passes.width, inp.passes.height);
    if (inp.pw, inp.ph) == (w, h) {
        return inp.painting.chunks(4).map(|p| [p[0], p[1], p[2]]).collect();
    }
    super::region::resample_rgb(inp.painting, inp.pw, inp.ph, w, h)
}

fn normal(built: &Built, face: u32) -> Option<[f32; 3]> {
    built
        .brushed
        .mesh
        .faces
        .get(face as usize - 1)
        .map(|f| f.normal)
}

/// Measures the key's light under `lights`, the document's current ones
/// (module docs).
pub fn measure(inp: &Inputs<'_>, m: &Measured, lights: &Lights) -> LightReport {
    if !m.registered() {
        let why = m
            .frame
            .why
            .clone()
            .unwrap_or_else(|| "not registered".into());
        return LightReport {
            light: Err(format!(
                "the painting is not registered ({why}): its light is read by eye"
            )),
            sky_tint: None,
        };
    }
    let p = inp.passes;
    let (w, h) = (p.width as i64, p.height as i64);
    let rgb = painting_rgb(inp);
    let s = lights.sun.direction();
    let qualified: std::collections::BTreeMap<u32, String> = m
        .regions
        .iter()
        .filter(|r| r.qualified())
        .map(|r| (r.id, r.slot()))
        .collect();
    let mut lit: [Acc; 4] = Default::default();
    let mut shade: [Acc; 4] = Default::default();
    let mut from: [std::collections::BTreeSet<String>; 4] = Default::default();
    let mut sky = Acc::default();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let id = p.ids[i];
            if id == BACKGROUND {
                if y < h / 4 {
                    sky.add(rgb[i], 0.0, 0.0);
                }
                continue;
            }
            let Some(slot) = qualified.get(&id) else {
                continue;
            };
            let f = p.faces[i];
            if f == 0 {
                continue;
            }
            let interior = (-ERODE..=ERODE).all(|dy| {
                (-ERODE..=ERODE).all(|dx| {
                    let (nx, ny) = (x + dx, y + dy);
                    nx < 0 || ny < 0 || nx >= w || ny >= h || p.faces[(ny * w + nx) as usize] == f
                })
            });
            if !interior {
                continue;
            }
            let Some(n) = normal(inp.built, f) else {
                continue;
            };
            let ndl = n[0] * s[0] + n[1] * s[1] + n[2] * s[2];
            let up = 0.5 + 0.5 * n[2];
            let r = ((id - 1) % 4) as usize;
            if ndl >= LIT_MIN {
                lit[r].add(rgb[i], ndl, up);
                from[r].insert(slot.clone());
            } else if ndl <= SHADE_MAX {
                shade[r].add(rgb[i], ndl, up);
                from[r].insert(slot.clone());
            }
        }
    }
    let sky_tint = (sky.n >= MIN_SAMPLES).then(|| sky.side().mean.map(encode));
    // The role with the most samples on its fewer side.
    let best = (0..4).max_by(|&a, &b| {
        let (ka, kb) = (lit[a].n.min(shade[a].n), lit[b].n.min(shade[b].n));
        ka.cmp(&kb).then(b.cmp(&a))
    });
    let Some(r) = best.filter(|&r| lit[r].n.min(shade[r].n) >= MIN_SAMPLES) else {
        let (r, n) = (0..4)
            .map(|r| (r, lit[r].n.min(shade[r].n)))
            .max_by_key(|x| x.1)
            .unwrap_or((0, 0));
        return LightReport {
            light: Err(format!(
                "no role of the key shows {MIN_SAMPLES} qualified samples both on a side facing the sun and on one facing away (best: {}, {} lit, {} shaded, {n} usable); the sun and fill are kept",
                ROLES[r], lit[r].n, shade[r].n
            )),
            sky_tint,
        };
    };
    let (l, d) = (lit[r].side(), shade[r].side());
    let lift = l.up / d.up.max(1e-6);
    let direct = [0, 1, 2].map(|c| l.mean[c] - d.mean[c] * lift);
    if direct.iter().any(|v| *v < DIRECT_MIN) {
        return LightReport {
            light: Err(format!(
                "the {} sides facing the sun are not brighter than their shade in every channel: the painting is lit from elsewhere; the sun and fill are kept",
                ROLES[r]
            )),
            sky_tint,
        };
    }
    let a_fill = d.mean.map(|v| v / d.up.max(1e-6));
    let a_sun = direct.map(|v| v / l.ndl.max(1e-6));
    let (ms, mf) = (
        a_sun.iter().copied().fold(0.0f32, f32::max),
        a_fill.iter().copied().fold(0.0f32, f32::max),
    );
    if mf < 1e-3 {
        return LightReport {
            light: Err(format!(
                "the {} shade is black: no fill to measure",
                ROLES[r]
            )),
            sky_tint,
        };
    }
    let sun = Sun {
        azimuth: lights.sun.azimuth,
        elevation: lights.sun.elevation,
        color: a_sun.map(|v| round3(v / ms)),
        intensity: lights.sun.power,
    };
    let fill = Fill {
        color: a_fill.map(|v| round3(v / mf)),
        intensity: round3((lights.sun.power * mf / ms).min(INTENSITY_MAX)),
    };
    LightReport {
        light: Ok(Light {
            role: ROLES[r],
            from: from[r].iter().cloned().collect(),
            lit: l,
            shade: d,
            ratio: ms / mf,
            sun,
            fill,
        }),
        sky_tint,
    }
}
