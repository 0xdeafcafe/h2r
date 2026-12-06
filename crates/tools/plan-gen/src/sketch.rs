//! A sketch under the plan (docs/apps/studio/concepts.md, "Flow 1: sketch
//! to block-out"): the owner's picture, calibrated to world units, and the
//! record `sources/<map>/sketch.yaml` keeps of it.
//!
//! Pure: no file and no decoder. Studio decodes and stages the picture
//! (`app/plan_draft.rs`); this says where its pixels are in the world.
//!
//! Pixels are addressed `[column, row]`, row 0 at the top, and a pixel's
//! centre is `+0.5` on each. Two distinct pixel centres inside the picture
//! and the length between them in world units give the scale. The lower-left
//! pixel's centre sits on `origin`; image Y is flipped so rows run north;
//! then the picture turns `turn` quarter turns anticlockwise about `origin`.

use serde::{Deserialize, Serialize};

use crate::{Refusal, Result};

/// The longest side a sketch may have, pixels.
pub const MAX_SIDE: u32 = 4096;

/// The scale: from one pixel's centre to another's is `is` world units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scale {
    pub from: [u32; 2],
    pub to: [u32; 2],
    pub is: f64,
}

/// How a picture lies on the plan: what the owner (or an agent) gives.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calibration {
    pub scale: Scale,
    /// Where the lower-left pixel's centre is, world units.
    pub origin: [f64; 2],
    /// Quarter turns anticlockwise about `origin`, 0 to 3.
    #[serde(default)]
    pub turn: u8,
}

/// A checked calibration of a picture of `size` pixels: pixels to world
/// units and back.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// The picture's `[width, height]`, pixels.
    pub size: [u32; 2],
    pub units_per_pixel: f64,
    pub origin: [f64; 2],
    pub turn: u8,
}

/// A side of a picture: at least one pixel, at most [`MAX_SIDE`].
pub fn check_size(size: [u32; 2]) -> Result<()> {
    if size.contains(&0) {
        return Err(Refusal::new("image", "the picture has no pixels"));
    }
    if size.iter().any(|s| *s > MAX_SIDE) {
        return Err(Refusal::new(
            "image",
            format!("{} x {} pixels: at most {MAX_SIDE} on a side", size[0], size[1]),
        ));
    }
    Ok(())
}

impl Calibration {
    /// The calibration over a picture of `size` pixels, checked: both pixels
    /// inside it and distinct, a positive finite length, a finite origin and
    /// a quarter turn.
    pub fn transform(&self, size: [u32; 2]) -> Result<Transform> {
        check_size(size)?;
        let s = &self.scale;
        for (name, p) in [("scale.from", s.from), ("scale.to", s.to)] {
            if p[0] >= size[0] || p[1] >= size[1] {
                return Err(Refusal::new(
                    name,
                    format!("pixel {p:?} is outside the {} x {} picture", size[0], size[1]),
                ));
            }
        }
        if s.from == s.to {
            return Err(Refusal::new("scale", "from and to are the same pixel: give two"));
        }
        if !(s.is.is_finite() && s.is > 0.0) {
            return Err(Refusal::new("scale.is", format!("{}: a positive length in world units", s.is)));
        }
        if !self.origin.iter().all(|v| v.is_finite()) {
            return Err(Refusal::new("origin", "a finite point in world units"));
        }
        if self.turn > 3 {
            return Err(Refusal::new("turn", format!("{}: quarter turns, 0 to 3", self.turn)));
        }
        let d = [f64::from(s.to[0]) - f64::from(s.from[0]), f64::from(s.to[1]) - f64::from(s.from[1])];
        let pixels = (d[0] * d[0] + d[1] * d[1]).sqrt();
        Ok(Transform { size, units_per_pixel: s.is / pixels, origin: self.origin, turn: self.turn })
    }
}

/// `v` turned `turn` quarter turns anticlockwise.
fn turned(v: [f64; 2], turn: u8) -> [f64; 2] {
    match turn % 4 {
        0 => v,
        1 => [-v[1], v[0]],
        2 => [-v[0], -v[1]],
        _ => [v[1], -v[0]],
    }
}

impl Transform {
    /// A point of the picture (`[x, y]` in pixels, y down, a pixel's centre
    /// at `+0.5`) in world units.
    pub fn to_world(&self, p: [f64; 2]) -> [f64; 2] {
        let s = self.units_per_pixel;
        let h = f64::from(self.size[1]);
        let local = [(p[0] - 0.5) * s, (h - 0.5 - p[1]) * s];
        let r = turned(local, self.turn);
        [self.origin[0] + r[0], self.origin[1] + r[1]]
    }

    /// A world point back on the picture, pixels.
    pub fn to_pixel(&self, w: [f64; 2]) -> [f64; 2] {
        let s = self.units_per_pixel;
        let h = f64::from(self.size[1]);
        let local = turned([w[0] - self.origin[0], w[1] - self.origin[1]], (4 - self.turn % 4) % 4);
        [local[0] / s + 0.5, h - 0.5 - local[1] / s]
    }

    /// Pixel `[column, row]`'s centre in world units, on the plan's
    /// hundredths: what a mark drawn on that pixel says.
    pub fn centre(&self, pixel: [u32; 2]) -> [f64; 2] {
        let w = self.to_world([f64::from(pixel[0]) + 0.5, f64::from(pixel[1]) + 0.5]);
        w.map(|v| (v * 100.0).round() / 100.0)
    }

    /// The picture's four corners in world units: top-left, top-right,
    /// bottom-right, bottom-left of the image.
    pub fn corners(&self) -> [[f64; 2]; 4] {
        let [w, h] = self.size.map(f64::from);
        [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|p| self.to_world(p))
    }
}

/// `sources/<map>/sketch.yaml`: the sketch beside its plan, as Accept
/// writes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// The picture's file beside this one, `sketch.png`.
    pub image: String,
    /// SHA-256 of the picture's bytes, hex.
    pub image_digest: String,
    pub calibration: Calibration,
    pub transform: Transform,
    /// The draft's digest when the read was approved (sketch, transform and
    /// plan together).
    pub read_digest: String,
    /// `agent` for a read the owner approved, `hand` for marks drawn in the
    /// window.
    pub lineage: String,
    /// The review that approved the read; none for a hand-drawn draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<u64>,
}

impl Record {
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    pub fn parse(yaml: &str) -> Result<Record> {
        serde_yaml_ng::from_str(yaml).map_err(|e| Refusal::new("sketch", e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calibration(turn: u8) -> Calibration {
        Calibration { scale: Scale { from: [0, 129], to: [199, 129], is: 19.9 }, origin: [-10.0, -6.5], turn }
    }

    #[test]
    fn pixel_centres_round_trip_at_each_turn() {
        for turn in 0..4 {
            let t = calibration(turn).transform([200, 130]).unwrap();
            assert!((t.units_per_pixel - 0.1).abs() < 1e-12);
            // The lower-left centre is the origin, whatever the turn.
            assert_eq!(t.centre([0, 129]), [-10.0, -6.5], "turn {turn}");
            for px in [[0u32, 0u32], [0, 129], [199, 0], [199, 129], [57, 13], [130, 58]] {
                let c = [f64::from(px[0]) + 0.5, f64::from(px[1]) + 0.5];
                let back = t.to_pixel(t.to_world(c));
                assert!((back[0] - c[0]).abs() < 1e-9 && (back[1] - c[1]).abs() < 1e-9, "turn {turn} {px:?}: {back:?}");
            }
            // One column east on the picture is one pixel's length along
            // the turned x axis.
            let a = t.to_world([0.5, 129.5]);
            let b = t.to_world([1.5, 129.5]);
            let want = turned([0.1, 0.0], turn);
            assert!((b[0] - a[0] - want[0]).abs() < 1e-12 && (b[1] - a[1] - want[1]).abs() < 1e-12, "turn {turn}");
            // One row up the picture is north before the turn.
            let c = t.to_world([0.5, 128.5]);
            let want = turned([0.0, 0.1], turn);
            assert!((c[0] - a[0] - want[0]).abs() < 1e-12 && (c[1] - a[1] - want[1]).abs() < 1e-12, "turn {turn}");
        }
    }

    #[test]
    fn unturned_pixels_land_on_the_hand_measured_world_points() {
        let t = calibration(0).transform([200, 130]).unwrap();
        // The Boarding Lock east crate's corners, measured on the sheet.
        assert_eq!(t.centre([130, 58]), [3.0, 0.6]);
        assert_eq!(t.centre([152, 48]), [5.2, 1.6]);
        let c = t.corners();
        assert_eq!(c[3].map(|v| (v * 100.0).round() / 100.0), [-10.05, -6.55]);
        assert_eq!(c[1].map(|v| (v * 100.0).round() / 100.0), [9.95, 6.45]);
    }

    #[test]
    fn a_bad_calibration_names_its_field() {
        let size = [200, 130];
        let at = |c: Calibration| c.transform(size).unwrap_err().at;
        let mut zero = calibration(0);
        zero.scale.is = 0.0;
        assert_eq!(at(zero), "scale.is");
        let mut nan = calibration(0);
        nan.scale.is = f64::NAN;
        assert_eq!(at(nan), "scale.is");
        let mut same = calibration(0);
        same.scale.to = same.scale.from;
        assert_eq!(at(same), "scale");
        let mut outside = calibration(0);
        outside.scale.to = [200, 129];
        assert_eq!(at(outside), "scale.to");
        assert_eq!(at(calibration(4)), "turn");
        let mut origin = calibration(0);
        origin.origin[1] = f64::INFINITY;
        assert_eq!(at(origin), "origin");
        assert_eq!(calibration(0).transform([0, 130]).unwrap_err().at, "image");
        assert_eq!(calibration(0).transform([MAX_SIDE + 1, 130]).unwrap_err().at, "image");
        assert!(calibration(0).transform([MAX_SIDE, 130]).is_ok());
    }
}
