//! A level's mood (docs/apps/studio/blockout.md, "The data", "Mood"): the
//! sun, the sky fill and the sky of `blockout.yaml`'s `mood` block.
//!
//! The template's `lights` block (`content_kit::stage::layout::Lights`) is
//! where they start. A mood changes only what it names, so a document with
//! no `mood` lights exactly as the template does, and the template's
//! `flat` and `dark` greys are never touched.
//!
//! | Field | Is | Takes |
//! |---|---|---|
//! | `sun.azimuth` | degrees counter-clockwise from +x of the sun's side of the sky | finite, -360 to 360 |
//! | `sun.elevation` | degrees above the horizon | over 0, up to 90 |
//! | `sun.color` | linear RGB | each 0 to 1, not all 0 |
//! | `sun.intensity` | `lights.sun.power` | over 0, up to [`INTENSITY_MAX`] |
//! | `fill.color` | linear RGB of the sky fill | each 0 to 1, not all 0 |
//! | `fill.intensity` | `lights.fill` is `color * intensity` | 0 to [`INTENSITY_MAX`] |
//! | `sky` | `stage` (the stage's dome) or `sky:<tag path>`, a `sky ` tag the base holds | |
//!
//! A value out of range is refused naming its field (`mood.sun.elevation`).

use content_kit::stage::Lights;
use serde::{Deserialize, Serialize};

/// The most a sun or fill intensity may be.
pub const INTENSITY_MAX: f32 = 4.0;
/// The stage's own dome, the sky a level has with no `sky`.
pub const STAGE_SKY: &str = "stage";
/// A base's sky by tag path: `sky:<path>`.
pub const SKY_PREFIX: &str = "sky:";

/// The sun.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sun {
    pub azimuth: f32,
    pub elevation: f32,
    pub color: [f32; 3],
    pub intensity: f32,
}

/// The sky fill.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    pub color: [f32; 3],
    pub intensity: f32,
}

/// The `mood` block.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mood {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun: Option<Sun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky: Option<String>,
}

/// One refused field: its path and why.
pub type Problem = (String, String);

fn colour(at: &str, c: &[f32; 3], out: &mut Vec<Problem>) {
    if c.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v)) {
        out.push((
            format!("{at}.color"),
            format!("{c:?}: each channel is a linear level from 0 to 1"),
        ));
    } else if c.iter().all(|v| *v == 0.0) {
        out.push((
            format!("{at}.color"),
            "black: give the light a colour, or a lower intensity".into(),
        ));
    }
}

/// A value's JSON text, each number as its `f32` reads (`0.95`, not the
/// `f64` it widens to): the same value is the same text.
fn text<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// A value as JSON with the numbers of [`text`].
fn json_of<T: Serialize>(v: &T) -> serde_json::Value {
    serde_json::from_str(&text(v)).unwrap_or(serde_json::Value::Null)
}

impl Sun {
    /// Its JSON text, the same value the same text.
    pub fn text(&self) -> String {
        text(self)
    }

    /// As JSON, numbers as written.
    pub fn json(&self) -> serde_json::Value {
        json_of(self)
    }

    /// Every field out of range, under `at` (`mood.sun`).
    pub fn problems(&self, at: &str) -> Vec<Problem> {
        let mut out = Vec::new();
        if !self.azimuth.is_finite() || self.azimuth.abs() > 360.0 {
            out.push((
                format!("{at}.azimuth"),
                format!("{}: degrees from -360 to 360", self.azimuth),
            ));
        }
        if !(self.elevation.is_finite() && self.elevation > 0.0 && self.elevation <= 90.0) {
            out.push((
                format!("{at}.elevation"),
                format!("{} degrees is not over 0 and up to 90", self.elevation),
            ));
        }
        colour(at, &self.color, &mut out);
        if !(self.intensity.is_finite() && self.intensity > 0.0 && self.intensity <= INTENSITY_MAX)
        {
            out.push((
                format!("{at}.intensity"),
                format!("{} is not over 0 and up to {INTENSITY_MAX}", self.intensity),
            ));
        }
        out
    }

    /// The unit vector from the ground towards the sun.
    pub fn direction(&self) -> [f32; 3] {
        let (az, el) = (self.azimuth.to_radians(), self.elevation.to_radians());
        [el.cos() * az.cos(), el.cos() * az.sin(), el.sin()]
    }

    /// The template's sun as a mood's.
    pub fn of(lights: &Lights) -> Sun {
        let s = &lights.sun;
        Sun {
            azimuth: s.azimuth,
            elevation: s.elevation,
            color: s.color,
            intensity: s.power,
        }
    }
}

impl Fill {
    pub fn text(&self) -> String {
        text(self)
    }

    pub fn json(&self) -> serde_json::Value {
        json_of(self)
    }

    pub fn problems(&self, at: &str) -> Vec<Problem> {
        let mut out = Vec::new();
        colour(at, &self.color, &mut out);
        if !(self.intensity.is_finite() && (0.0..=INTENSITY_MAX).contains(&self.intensity)) {
            out.push((
                format!("{at}.intensity"),
                format!("{} is not from 0 to {INTENSITY_MAX}", self.intensity),
            ));
        }
        out
    }

    /// The template's fill as a mood's: its brightest channel the
    /// intensity, the colour scaled to it.
    pub fn of(lights: &Lights) -> Fill {
        let max = lights.fill.iter().copied().fold(0.0f32, f32::max);
        if max <= 0.0 {
            return Fill {
                color: [1.0; 3],
                intensity: 0.0,
            };
        }
        Fill {
            color: lights.fill.map(|c| c / max),
            intensity: max,
        }
    }
}

/// Why `sky` is not a sky key, if it is not.
pub fn sky_problem(sky: &str) -> Option<String> {
    if sky == STAGE_SKY {
        return None;
    }
    let Some(path) = sky.strip_prefix(SKY_PREFIX) else {
        return Some(format!(
            "{sky:?}: `{STAGE_SKY}` or `{SKY_PREFIX}<tag path>` of a sky the base holds"
        ));
    };
    if path.is_empty() || path.len() >= 256 || path.contains('/') || !path.is_ascii() {
        return Some(format!(
            "{sky:?}: the tag path is 1 to 255 ASCII characters, backslashes between folders"
        ));
    }
    None
}

impl Mood {
    /// Every field out of range (module docs).
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        if let Some(s) = &self.sun {
            out.extend(s.problems("mood.sun"));
        }
        if let Some(f) = &self.fill {
            out.extend(f.problems("mood.fill"));
        }
        if let Some(why) = self.sky.as_deref().and_then(sky_problem) {
            out.push(("mood.sky".into(), why));
        }
        out
    }

    /// `lights` with this mood's sun and fill in place of the template's;
    /// `flat` and `dark` stay.
    pub fn apply(&self, lights: &mut Lights) {
        if let Some(s) = &self.sun {
            lights.sun.azimuth = s.azimuth;
            lights.sun.elevation = s.elevation;
            lights.sun.color = s.color;
            lights.sun.power = s.intensity;
        }
        if let Some(f) = &self.fill {
            lights.fill = f.color.map(|c| c * f.intensity);
        }
    }

    /// The base's sky this mood names: its tag path, `None` for the
    /// stage's dome.
    pub fn sky_path(&self) -> Option<&str> {
        self.sky.as_deref().and_then(|s| s.strip_prefix(SKY_PREFIX))
    }

    pub fn is_empty(&self) -> bool {
        self.sun.is_none() && self.fill.is_none() && self.sky.is_none()
    }
}

/// The lights a document lights with: `template`'s, with `mood` applied.
pub fn lights(template: Lights, mood: Option<&Mood>) -> Lights {
    let mut l = template;
    if let Some(m) = mood {
        m.apply(&mut l);
    }
    l
}
