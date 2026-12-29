//! The flat cut the Slice tool holds, in numbers
//! (docs/apps/studio/whole-levels.md, "The Slice tool"), and what it leaves
//! on each side.
//!
//! ```text
//!   turn ─ which way it faces over the ground      up
//!   tilt ─ how far that leans up                    │  /  the cut
//!   moved ─ how far it is from the middle           │ /──> normal, the front
//!                                                   │/
//! ```

use scenario_edit::geometry::{Bounds, Vec3, add, cross, dot, scale, sub};
use starter_map::placed::Plane;

use super::*;

/// A cut goes no further than this towards lying down.
pub(crate) const FLAT: f32 = 90.0;
/// How near the cut a corner is on it.
const ON: f32 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Blade {
    /// Degrees from +x towards +y that its front faces, from 0 up to 360.
    pub turn: f32,
    /// Degrees its front leans up.
    pub tilt: f32,
    /// How far it is from the middle, along its front.
    pub moved: f32,
    /// The top handle is not there to be dragged by accident.
    pub upright: bool,
    /// All that is selected is cut, not only the last one picked.
    pub everything: bool,
}

impl Default for Blade {
    fn default() -> Self {
        Self { turn: 0.0, tilt: 0.0, moved: 0.0, upright: true, everything: true }
    }
}

impl Blade {
    /// Across the longer side of `bounds`, through its middle.
    pub(crate) fn across(self, bounds: &Bounds) -> Self {
        let size = sub(bounds.max, bounds.min);
        self.across_axis(usize::from(size[1] > size[0]))
    }

    /// Across X (0) or Y (1), standing straight.
    pub(crate) fn across_axis(self, axis: usize) -> Self {
        Self { turn: 90.0 * axis.min(1) as f32, tilt: 0.0, moved: 0.0, ..self }
    }

    /// The way it faces over the ground.
    pub(crate) fn heading(&self) -> Vec3 {
        let (s, c) = self.turn.to_radians().sin_cos();
        [c, s, 0.0]
    }

    pub(crate) fn normal(&self) -> Vec3 {
        let (s, c) = self.tilt.to_radians().sin_cos();
        add(scale(self.heading(), c), [0.0, 0.0, s])
    }

    /// The two ways across it: over the ground, and up.
    pub(crate) fn sides(&self) -> [Vec3; 2] {
        let [x, y, _] = self.heading();
        let along = [-y, x, 0.0];
        [along, cross(self.normal(), along)]
    }

    pub(crate) fn middle(&self, bounds: &Bounds) -> Vec3 {
        add(bounds.center(), scale(self.normal(), self.moved))
    }

    pub(crate) fn plane(&self, bounds: &Bounds) -> Plane {
        Plane { at: self.middle(bounds), normal: self.normal() }
    }

    /// Turned to `turn` degrees, once round.
    pub(crate) fn turned(self, turn: f32) -> Self {
        Self { turn: turn.rem_euclid(360.0) + 0.0, ..self }
    }

    pub(crate) fn tilted(self, tilt: f32) -> Self {
        let tilt = tilt.clamp(-FLAT, FLAT) + 0.0;
        Self { tilt, upright: self.upright && tilt == 0.0, ..self }
    }

    /// Kept upright from here on, or free to be tilted.
    pub(crate) fn upright(self, on: bool) -> Self {
        Self { upright: on, tilt: if on { 0.0 } else { self.tilt }, ..self }
    }

    /// The degrees an end of it is turned to when it is dragged to `at` over
    /// the ground. `from` is the end's own side: 1 or -1 along the cut.
    pub(crate) fn turn_to(&self, bounds: &Bounds, at: Vec3, side: f32) -> Option<f32> {
        let [x, y, _] = sub(at, self.middle(bounds));
        let long = x.hypot(y);
        // The cut's line goes a quarter turn before its front does.
        (long > 0.1).then(|| (side * y).atan2(side * x).to_degrees() - 90.0)
    }

    /// The degrees it leans when its top is dragged to `at`, a place square
    /// to its line.
    pub(crate) fn tilt_to(&self, bounds: &Bounds, at: Vec3) -> Option<f32> {
        let off = sub(at, self.middle(bounds));
        let out = -dot(off, self.heading());
        (out.hypot(off[2]) > 0.1).then(|| out.atan2(off[2]).to_degrees().clamp(-FLAT, FLAT))
    }

    /// How far it reaches over `corners` both ways from its middle: over the
    /// ground, and up.
    pub(crate) fn reach(&self, bounds: &Bounds, corners: &[Vec3]) -> [[f32; 2]; 2] {
        let middle = self.middle(bounds);
        self.sides().map(|side| ends(corners.iter().map(|p| dot(sub(*p, middle), side))))
    }
}

/// The least and the most of `along`, and none of nothing.
fn ends(along: impl Iterator<Item = f32>) -> [f32; 2] {
    let [low, high] = along.fold([f32::INFINITY, f32::NEG_INFINITY], |[low, high], x| [low.min(x), high.max(x)]);
    if low > high { [0.0; 2] } else { [low, high] }
}

/// One of the two parts a cut would make.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Half {
    pub solids: usize,
    /// How wide it is, square to the cut.
    pub wide: f32,
    /// Its middle in the map, to say this at.
    pub at: Vec3,
}

/// What a cut would do, for the picture and the pane.
#[derive(Clone, Debug, Default)]
pub(crate) struct Halves {
    /// The front one first.
    pub sides: [Half; 2],
    /// Where the cut meets the faces.
    pub lines: Vec<[Vec3; 2]>,
    /// The largest faces, by side, to tint.
    pub tints: [Vec<[Vec3; 3]>; 2],
}

impl Halves {
    /// The cut goes through something.
    pub(crate) fn is_cut(&self) -> bool {
        self.sides.iter().all(|s| s.solids > 0 && s.wide > 0.0) || !self.lines.is_empty()
    }
}

/// `face` in two along `off`, how far each corner is before the cut.
fn split(face: [Vec3; 3], off: [f32; 3]) -> [Vec<[Vec3; 3]>; 2] {
    let one = |sign: f32| {
        let mut ring: Vec<Vec3> = Vec::new();
        for k in 0..3 {
            let next = (k + 1) % 3;
            let (a, b) = (sign * off[k], sign * off[next]);
            if a >= 0.0 {
                ring.push(face[k]);
            }
            if a * b < 0.0 {
                ring.push(add(face[k], scale(sub(face[next], face[k]), a / (a - b))));
            }
        }
        (1..ring.len().saturating_sub(1)).map(|k| [ring[0], ring[k], ring[k + 1]]).collect()
    };
    [one(1.0), one(-1.0)]
}

/// Where a face with its corners `off` before the cut crosses it.
fn crossed(face: &[Vec3; 3], off: [f32; 3]) -> Option<[Vec3; 2]> {
    if off.iter().all(|d| *d >= -ON) || off.iter().all(|d| *d <= ON) {
        return None;
    }
    let mut at = Vec::new();
    for k in 0..3 {
        let next = (k + 1) % 3;
        if off[k] * off[next] < 0.0 {
            at.push(add(face[k], scale(sub(face[next], face[k]), off[k] / (off[k] - off[next]))));
        } else if off[k] == 0.0 {
            at.push(face[k]);
        }
    }
    (at.len() == 2).then(|| [at[0], at[1]])
}

/// What `plane` makes of things that stand in the map.
pub(crate) fn halves<'a>(plane: &Plane, of: impl Iterator<Item = (Stand, &'a Shape)>) -> Halves {
    let mut out = Halves::default();
    let mut far = [0.0f32; 2];
    let mut sums = [([0.0; 3], 0usize); 2];
    for (stand, shape) in of {
        let (normal, at) = (stand.vector_back(plane.normal), stand.point_back(plane.at));
        let off = |p: Vec3| dot(sub(p, at), normal);
        for ring in shape.solids.iter() {
            let is_behind = ring.iter().any(|p| off(*p) < -ON);
            out.sides[0].solids += usize::from(!is_behind || ring.iter().any(|p| off(*p) > ON));
            out.sides[1].solids += usize::from(is_behind);
        }
        for face in shape.faces.iter() {
            let d = face.map(off);
            for (side, sign) in [(0, 1.0), (1, -1.0)] {
                for (p, d) in face.iter().zip(d).filter(|(_, d)| sign * d > 0.0) {
                    far[side] = far[side].max(sign * d);
                    sums[side].0 = add(sums[side].0, stand.point(*p));
                    sums[side].1 += 1;
                }
            }
            out.lines.extend(crossed(face, d).map(|line| line.map(|p| stand.point(p))));
        }
        for face in &shape.large {
            for (tint, part) in out.tints.iter_mut().zip(split(*face, face.map(off))) {
                tint.extend(part.into_iter().map(|t| t.map(|p| stand.point(p))));
            }
        }
    }
    for side in 0..2 {
        let (sum, n) = sums[side];
        out.sides[side].wide = far[side];
        out.sides[side].at = if n > 0 { scale(sum, 1.0 / n as f32) } else { plane.at };
    }
    out
}

impl Standing {
    /// All of `ids` that is read, in one box in the map.
    pub(crate) fn box_of(&self, stood: &[Stood], ids: &[u32]) -> Option<Bounds> {
        let mut all = Bounds::EMPTY;
        let picked = stood.iter().filter(|s| ids.contains(&s.id) && !s.bounds.is_empty());
        picked.flat_map(|s| s.corners()).for_each(|p| all.add(p));
        (!all.is_empty()).then_some(all)
    }

    /// The largest faces of everything that stands but `ids`.
    pub(crate) fn others(&self, ids: &[u32]) -> Vec<[Vec3; 3]> {
        let of = self.now.placed.iter().filter(|p| !ids.contains(&p.id));
        let faces = of.filter_map(|p| Some((p.stand(), self.shape_of(p)?)));
        faces.flat_map(|(stand, shape)| shape.large.iter().map(move |face| face.map(|p| stand.point(p)))).collect()
    }

    /// What `plane` makes of numbers `ids` where they stand now.
    pub(crate) fn halves(&self, ids: &[u32], plane: &Plane) -> Halves {
        let of = ids.iter().filter_map(|id| self.get(*id));
        halves(plane, of.filter_map(|p| Some((p.stand(), self.shape_of(p)?.as_ref()))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4)
    }

    /// Four wide, ten long, three high, on the ground.
    fn hall() -> Bounds {
        Bounds { min: [0.0; 3], max: [4.0, 10.0, 3.0] }
    }

    /// Its long walls, each of `n` stretches of two faces and one solid.
    fn shape(n: usize) -> Shape {
        let mut faces = Vec::new();
        let mut solids = Vec::new();
        for i in 0..n {
            let (a, b) = (10.0 * i as f32 / n as f32, 10.0 * (i + 1) as f32 / n as f32);
            for x in [0.0, 4.0] {
                let ring = [[x, a, 0.0], [x, b, 0.0], [x, b, 3.0], [x, a, 3.0]];
                faces.extend([[ring[0], ring[1], ring[2]], [ring[0], ring[2], ring[3]]]);
                solids.push(ring.to_vec());
            }
        }
        Shape { solids: Arc::new(solids), ..Sketch::new(faces).into() }
    }

    #[test]
    fn it_stands_across_the_longer_side_and_faces_where_its_numbers_say() {
        let cut = Blade::default().across(&hall());
        assert_eq!((cut.turn, cut.tilt), (90.0, 0.0));
        assert!(near(cut.normal(), [0.0, 1.0, 0.0]));
        let [along, up] = cut.sides();
        assert!(near(along, [-1.0, 0.0, 0.0]) && near(up, [0.0, 0.0, 1.0]));
        let cut = Blade { moved: 2.0, ..cut };
        assert!(near(cut.middle(&hall()), [2.0, 7.0, 1.5]));
        assert_eq!(cut.across_axis(0), Blade::default());
        assert_eq!(cut.turned(-15.0).turn, 345.0);
        let leans = cut.tilted(120.0);
        assert_eq!((leans.tilt, leans.upright), (90.0, false));
        assert_eq!(leans.upright(true).tilt, 0.0);
    }

    #[test]
    fn a_handle_goes_where_it_is_dragged() {
        for turn in [0.0, 30.0, 200.0] {
            let cut = Blade { moved: 1.0, ..Blade::default() }.turned(turn);
            let [along, _] = cut.sides();
            for side in [1.0, -1.0] {
                let end = add(cut.middle(&hall()), scale(along, 5.0 * side));
                let to = cut.turn_to(&hall(), end, side).unwrap();
                assert!((to - turn).rem_euclid(360.0).min((turn - to).rem_euclid(360.0)) < 1e-3, "{turn} {side}: {to}");
            }
            for tilt in [0.0, 25.0, -40.0] {
                let leans = cut.tilted(tilt);
                let top = add(leans.middle(&hall()), scale(leans.sides()[1], 4.0));
                assert!((leans.tilt_to(&hall(), top).unwrap() - tilt).abs() < 1e-3, "{turn} {tilt}");
            }
        }
        assert_eq!(Blade::default().turn_to(&hall(), hall().center(), 1.0), None, "no way to tell");
    }

    #[test]
    fn each_side_has_its_faces_its_width_and_its_colour() {
        let stand = Stand { at: [20.0, 0.0, 0.0], turn: 90.0 };
        let shape = shape(10);
        // Its own y goes along the map's -x there.
        let plane = Plane { at: [16.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0] };
        let got = halves(&plane, [(stand, &shape)].into_iter());
        assert_eq!(got.sides.map(|s| s.solids), [8, 12]);
        assert!((got.sides[0].wide - 4.0).abs() < 1e-3 && (got.sides[1].wide - 6.0).abs() < 1e-3, "{:?}", got.sides);
        assert!(got.is_cut() && got.lines.is_empty(), "it runs along edges there");

        let plane = Plane { at: [15.5, 0.0, 0.0], ..plane };
        let got = halves(&plane, [(stand, &shape)].into_iter());
        assert_eq!(got.sides.map(|s| s.solids), [10, 12], "one that is crossed is on both");
        assert_eq!(got.lines.len(), 4);
        assert!(got.lines.iter().flatten().all(|p| (p[0] - 15.5).abs() < 1e-3));
        let ahead = |sign: f32, tint: &[[Vec3; 3]]| tint.iter().flatten().all(|p| sign * (p[0] - 15.5) > -1e-3);
        assert!(ahead(1.0, &got.tints[0]) && ahead(-1.0, &got.tints[1]));

        let away = halves(&Plane { at: [90.0, 0.0, 0.0], ..plane }, [(stand, &shape)].into_iter());
        assert!(!away.is_cut());
        assert_eq!(away.sides[0], Half { at: [90.0, 0.0, 0.0], ..Half::default() });
    }
}
