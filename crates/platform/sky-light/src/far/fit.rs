//! The fit of a far model's silhouette to the painted part it replaces
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Far models and
//! geometry"): a survey-placed item stands where its painted parts' drawn
//! texels are and as big as they; this fits how it is turned about the line
//! of sight, from the painted silhouette's own anchors, and refuses a fit
//! that is not stable.
//!
//! The painted part's drawn directions are projected on the tangent plane at
//! their middle (the plane the far pose stands the model broadside to: its
//! `side` axis along the horizon, `up` up). Their principal axes give the
//! silhouette's angle from the horizon, its half-length along it and its
//! half-width across it ([`Anchors`]). A model seen broadside shows its
//! forward axis along the horizon and its up axis up ([`Silhouette`]); the
//! roll that lays the model's long axis on the painted one is the fit
//! ([`Anchors::fit`]).
//!
//! | Refused | Why |
//! |---|---|
//! | fewer than [`MIN_SAMPLES`] drawn texels | no silhouette to fit |
//! | a texel further than [`MAX_OFF_AXIS_DEGREES`] from the middle | the tangent plane no longer stands for it |
//! | a width under [`MIN_WIDTH`] of the length | a line: its angle is the picture's noise |
//! | one of painted and model round ([`ROUND`]) and the other not | one has no axis to lay on the other's |
//! | the two aspects differ by more than [`MAX_ASPECT_RATIO`] | not the same thing: the painting is not of this model |

use crate::sky3d::SurveyPart;

/// The fewest drawn texels a silhouette is fitted from.
pub const MIN_SAMPLES: usize = 16;

/// The furthest a texel stands from the silhouette's middle for the
/// tangent plane to stand for it.
pub const MAX_OFF_AXIS_DEGREES: f32 = 70.0;

/// The narrowest a silhouette is, as a share of its length.
pub const MIN_WIDTH: f32 = 0.03;

/// An aspect (length over width) under this is round: it has no axis.
pub const ROUND: f32 = 1.2;

/// The most the painted aspect and the model's may differ by, as a ratio.
pub const MAX_ASPECT_RATIO: f32 = 2.0;

/// A painted silhouette's anchors, in the tangent plane at its middle (its
/// axes' units are tangents of the angle from the middle).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchors {
    /// The long axis's angle from the horizon (the `side` axis), radians in
    /// (-pi/2, pi/2], counterclockwise seen from the eye.
    pub angle: f32,
    /// Half its length along the long axis.
    pub length: f32,
    /// Half its width across it.
    pub width: f32,
}

/// The silhouette a model shows broadside: half its extent along its
/// forward axis (along the horizon) and along its up axis (up), in any one
/// unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silhouette {
    pub forward: f32,
    pub up: f32,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(v, v).sqrt();
    (l > 1e-6).then(|| v.map(|c| c / l))
}

/// An angle wrapped into (-pi/2, pi/2]: an axis has no direction.
fn axis_angle(a: f32) -> f32 {
    use std::f32::consts::PI;
    let mut a = a % PI;
    if a > PI / 2.0 {
        a -= PI;
    } else if a <= -PI / 2.0 {
        a += PI;
    }
    a
}

impl Anchors {
    /// The anchors of the drawn texels of `parts`. `Ok(None)` when the
    /// silhouette is not known (a part whose picture was not read has no
    /// drawn texels: the vertices are a card, not the body); `Err` names
    /// why a known one cannot be fitted.
    pub fn of(parts: &[&SurveyPart]) -> Result<Option<Self>, String> {
        let drawn: Vec<[f32; 3]> = parts.iter().flat_map(|p| p.drawn.iter().copied()).collect();
        if drawn.len() < MIN_SAMPLES {
            return Ok(None);
        }
        let middle = unit(drawn.iter().fold([0.0f32; 3], |s, d| [s[0] + d[0], s[1] + d[1], s[2] + d[2]])).ok_or("its drawn texels have no middle")?;
        // The far pose's own axes: `side` along the horizon, then up.
        let side = unit(cross([0.0, 0.0, 1.0], middle)).unwrap_or([1.0, 0.0, 0.0]);
        let up = cross(middle, side);
        let least = MAX_OFF_AXIS_DEGREES.to_radians().cos();
        let mut points = Vec::with_capacity(drawn.len());
        for d in &drawn {
            let z = dot(*d, middle);
            if z < least {
                return Err(format!("it spreads more than {MAX_OFF_AXIS_DEGREES} degrees from its middle, too wide to fit as a flat silhouette"));
            }
            points.push([dot(*d, side) / z, dot(*d, up) / z]);
        }
        let n = points.len() as f32;
        let (mx, my) = (points.iter().map(|p| p[0]).sum::<f32>() / n, points.iter().map(|p| p[1]).sum::<f32>() / n);
        let (mut sxx, mut syy, mut sxy) = (0.0f32, 0.0f32, 0.0f32);
        for p in &points {
            let (x, y) = (p[0] - mx, p[1] - my);
            sxx += x * x;
            syy += y * y;
            sxy += x * y;
        }
        let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let (c, s) = (angle.cos(), angle.sin());
        // The extent of all but the farthest 1 percent: a stray texel of glow
        // does not grow the body.
        let extent = |axis: [f32; 2]| {
            let mut off: Vec<f32> = points.iter().map(|p| ((p[0] - mx) * axis[0] + (p[1] - my) * axis[1]).abs()).collect();
            off.sort_by(f32::total_cmp);
            off[((off.len() - 1) as f32 * 0.99) as usize]
        };
        let (along, across) = (extent([c, s]), extent([-s, c]));
        let (length, width, angle) = if across > along { (across, along, angle + std::f32::consts::FRAC_PI_2) } else { (along, across, angle) };
        if length <= 1e-4 {
            return Err("its drawn texels have no extent".into());
        }
        if width < MIN_WIDTH * length {
            return Err(format!("its silhouette is a line ({:.0} to 1), whose angle is not stable", length / width.max(1e-6)));
        }
        Ok(Some(Self { angle: axis_angle(angle), length, width }))
    }

    /// The painted silhouette's aspect, length over width.
    pub fn aspect(&self) -> f32 {
        self.length / self.width
    }

    /// The roll (radians, about the line of sight) that lays `model`'s long
    /// axis on the painted one, or why the fit is not stable.
    pub fn fit(&self, model: Silhouette) -> Result<f32, String> {
        if !(model.forward.is_finite() && model.up.is_finite() && model.forward > 0.0 && model.up > 0.0) {
            return Err("the model has no extent to fit".into());
        }
        let (long, short) = (model.forward.max(model.up), model.forward.min(model.up));
        let model_aspect = long / short;
        let (painted_round, model_round) = (self.aspect() < ROUND, model_aspect < ROUND);
        if painted_round != model_round {
            return Err(format!(
                "the painted silhouette is {:.1} to 1 and the model {:.1} to 1: one has no long axis to lay on the other's",
                self.aspect(),
                model_aspect
            ));
        }
        if painted_round {
            return Ok(0.0);
        }
        let ratio = self.aspect() / model_aspect;
        if !(1.0 / MAX_ASPECT_RATIO..=MAX_ASPECT_RATIO).contains(&ratio) {
            return Err(format!(
                "the painted silhouette is {:.1} to 1 and the model {:.1} to 1: the painting is not of this model",
                self.aspect(),
                model_aspect
            ));
        }
        let model_angle = if model.forward >= model.up { 0.0 } else { std::f32::consts::FRAC_PI_2 };
        Ok(axis_angle(self.angle - model_angle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part whose drawn texels fill an ellipse of `a` by `b` degrees (half
    /// extents), its long axis turned `tilt` degrees from the horizon, at
    /// (`yaw`, `pitch`).
    fn painted(yaw: f32, pitch: f32, a: f32, b: f32, tilt: f32) -> SurveyPart {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        let middle = [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()];
        let side = unit(cross([0.0, 0.0, 1.0], middle)).unwrap();
        let up = cross(middle, side);
        let (c, s) = (tilt.to_radians().cos(), tilt.to_radians().sin());
        let mut drawn = Vec::new();
        for i in -8..=8 {
            for j in -8..=8 {
                let (u, v) = (i as f32 / 8.0, j as f32 / 8.0);
                if u * u + v * v > 1.0 {
                    continue;
                }
                let (x, yy) = (u * a.to_radians().tan(), v * b.to_radians().tan());
                let (px, py) = (x * c - yy * s, x * s + yy * c);
                let d = [0, 1, 2].map(|k| middle[k] + side[k] * px + up[k] * py);
                drawn.push(unit(d).unwrap());
            }
        }
        SurveyPart { shader: "x".into(), directions: Vec::new(), colour: [0.5; 3], coverage: 0.8, drawn, bitmap: None }
    }

    fn anchors(p: &SurveyPart) -> Result<Option<Anchors>, String> {
        Anchors::of(&[p])
    }

    /// A long painted ship tilted 20 degrees is found at that angle with its
    /// aspect, and a model whose long axis is forward is rolled onto it.
    #[test]
    fn a_tilted_painted_ship_is_fitted_by_its_long_axis() {
        let a = anchors(&painted(120.0, 25.0, 6.0, 2.0, 20.0)).unwrap().unwrap();
        assert!((a.angle.to_degrees() - 20.0).abs() < 2.0 && (a.aspect() - 3.0).abs() < 0.5, "{a:?}");
        let roll = a.fit(Silhouette { forward: 30.0, up: 10.0 }).unwrap();
        assert!((roll.to_degrees() - 20.0).abs() < 2.0, "{roll}");
        // A model whose up axis is its long one is turned a quarter further.
        let tall = a.fit(Silhouette { forward: 10.0, up: 30.0 }).unwrap();
        assert!((tall.to_degrees() - (20.0 - 90.0)).abs() < 2.0, "{tall}");
    }

    /// The same painting at another place and a mirrored tilt: the angle is
    /// the part's own, not a function of where the sky puts it.
    #[test]
    fn the_angle_does_not_depend_on_where_the_part_is() {
        for (yaw, pitch, tilt) in [(0.0, 5.0, -35.0), (200.0, 40.0, 0.0), (310.0, -10.0, 60.0)] {
            let a = anchors(&painted(yaw, pitch, 5.0, 1.5, tilt)).unwrap().unwrap();
            let want = axis_angle(tilt.to_radians()).to_degrees();
            assert!((a.angle.to_degrees() - want).abs() < 3.0, "{yaw} {pitch} {tilt}: {a:?}");
        }
    }

    /// An unstable fit is refused by name.
    #[test]
    fn an_unstable_fit_is_refused_by_name() {
        // Too few drawn texels: nothing known, nothing refused.
        let few = SurveyPart { drawn: vec![[1.0, 0.0, 0.0]; 3], ..Default::default() };
        assert_eq!(anchors(&few), Ok(None));
        // A line.
        let line = painted(0.0, 0.0, 8.0, 0.1, 0.0);
        assert!(anchors(&line).unwrap_err().contains("line"));
        // Too wide for the tangent plane.
        let wide = painted(0.0, 0.0, 80.0, 70.0, 0.0);
        assert!(anchors(&wide).unwrap_err().contains("degrees"));
        // A round painting and a long model: no axis to lay on.
        let round = anchors(&painted(0.0, 10.0, 4.0, 4.0, 0.0)).unwrap().unwrap();
        assert!(round.fit(Silhouette { forward: 30.0, up: 10.0 }).unwrap_err().contains("long axis"));
        assert_eq!(round.fit(Silhouette { forward: 10.0, up: 10.5 }), Ok(0.0));
        // A long painting and a model of another shape.
        let long = anchors(&painted(0.0, 10.0, 8.0, 1.0, 0.0)).unwrap().unwrap();
        assert!(long.fit(Silhouette { forward: 30.0, up: 10.0 }).unwrap_err().contains("not of this model"));
        assert!(long.fit(Silhouette { forward: 0.0, up: 10.0 }).is_err());
    }
}
