//! What is drawn over a picture while the mesh in it is worked on: its
//! edges, what is picked of it, the box being dragged, the arms and rings
//! that move, turn and size, a brush, and a measure.

use dear_imgui_rs::Ui;

use super::{LINE, Over, off_line};
use crate::theme;
use crate::ui::kit::flat;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::hair;

const DOT: f32 = 1.5;
const PICKED_DOT: f32 = 3.5;
/// The head of an arrow: how long, and how wide to a side. The square end of
/// an arm that sizes is as wide.
const HEAD: [f32; 2] = [11.0, 4.5];
/// How near the pointer takes an arm or a ring.
const ARM_HIT: f32 = 7.0;
/// The middle all three arms start from.
const HUB: f32 = 4.0;
const AXIS_LENGTH: f32 = 100.0;
const AXIS_MIN: f32 = 24.0;

/// A line of a mesh in the picture.
pub(crate) type Edge = [[f32; 2]; 2];

/// A face of a mesh in the picture.
pub(crate) type Corners = [[f32; 2]; 3];

/// The mesh that is worked on.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mesh<'a> {
    /// What stands round it, fainter.
    pub around: &'a [Edge],
    pub edges: &'a [Edge],
    /// Its corners, while they are what is picked.
    pub points: &'a [[f32; 2]],
    /// What is picked. A face is by its corners, in order round it.
    pub picked_faces: &'a [Vec<[f32; 2]>],
    pub picked_edges: &'a [Edge],
    pub picked_points: &'a [[f32; 2]],
    /// The edge under the pointer.
    pub near: Option<Edge>,
}

/// Three arms from a middle, each along an axis and in its colour.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Arms {
    pub at: [f32; 2],
    /// Where each ends. `None` for one behind the camera.
    pub ends: [Option<[f32; 2]>; 3],
    /// They end in squares, and size; else in arrows, and move.
    pub square: bool,
}

impl Arms {
    /// Axis directions in screen points, at a projected centre.
    pub(crate) fn projected(at: [f32; 2], size: [f32; 2], directions: [[f32; 2]; 3]) -> Self {
        let mut offsets = [0, 1, 2].map(|k| {
            let d = directions[k];
            let len = d[0].hypot(d[1]);
            // End-on, give the axis a short diagonal handle of its own.
            if len < 0.05 {
                [AXIS_MIN, if k == 1 { -AXIS_MIN } else { AXIS_MIN }]
            } else {
                d.map(|p| p * (AXIS_LENGTH * len).max(AXIS_MIN) / len)
            }
        });
        for k in 1..offsets.len() {
            let [x, y] = offsets[k];
            if offsets[..k].iter().any(|&[a, b]| (x - a).hypot(y - b) < 2.0 * ARM_HIT) {
                // Looking flat at a corner can put two axis tips on the
                // same point. Stagger them so both can still be clicked.
                let scale = if x.hypot(y) < 2.0 * AXIS_MIN { 1.65 } else { 0.65 };
                offsets[k] = [x * scale, y * scale];
            }
        }
        let ends = offsets.map(|offset| {
            Some([0, 1].map(|i| at[i] + offset[i] / size[i].max(1.0)))
        });
        Self { at, ends, square: false }
    }
}

/// A head at `to` of a line from `from`, in points.
fn head(from: [f32; 2], to: [f32; 2]) -> [[f32; 2]; 3] {
    let d = [to[0] - from[0], to[1] - from[1]];
    let long = d[0].hypot(d[1]).max(0.01);
    let along = d.map(|v| v / long);
    let back = [to[0] - along[0] * HEAD[0], to[1] - along[1] * HEAD[0]];
    let out = [-along[1] * HEAD[1], along[0] * HEAD[1]];
    [to, [back[0] + out[0], back[1] + out[1]], [back[0] - out[0], back[1] - out[1]]]
}

fn axis_ink(k: usize, hot: Option<usize>) -> [f32; 4] {
    if hot == Some(k) { t::KEYFRAME } else { theme::AXES[k.min(2)] }
}

impl Over {
    /// A mesh's edges, faint, and what is picked of it.
    pub(crate) fn mesh(&self, ui: &Ui, mesh: &Mesh<'_>) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for [a, b] in mesh.around {
            dl.add_line(self.at(*a), self.at(*b), theme::ink(t::MESH_AROUND)).thickness(hair(ui)).build();
        }
        for [a, b] in mesh.edges {
            dl.add_line(self.at(*a), self.at(*b), theme::ink(t::MESH_EDGE)).thickness(hair(ui)).build();
        }
        for face in mesh.picked_faces.iter().filter(|f| f.len() > 2) {
            let points: Vec<_> = face.iter().map(|p| self.at(*p)).collect();
            // A face may be hollow; its corners from the first one are not.
            for k in 1..points.len() - 1 {
                dl.add_poly(&[points[0], points[k], points[k + 1]], theme::ink(t::MESH_FACE));
            }
        }
        if let Some([a, b]) = mesh.near {
            dl.add_line(self.at(a), self.at(b), theme::ink(t::LINK)).thickness(LINE).build();
        }
        for [a, b] in mesh.picked_edges {
            dl.add_line(self.at(*a), self.at(*b), theme::ink(t::ACCENT)).thickness(LINE).build();
        }
        for p in mesh.points {
            dl.add_circle(self.at(*p), DOT, theme::ink(t::LABEL)).filled(true).build();
        }
        for p in mesh.picked_points {
            dl.add_circle(self.at(*p), PICKED_DOT, theme::ink(t::ACCENT)).filled(true).build();
        }
    }

    /// Faces filled so that the picture shows through.
    pub(crate) fn wash(&self, faces: &[Corners], ink: [f32; 4]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for face in faces {
            dl.add_poly(&face.map(|p| self.at(p)), theme::ink(ink));
        }
    }

    /// Lines in one colour: the shapes something bumps into.
    pub(crate) fn lines(&self, lines: &[Edge], ink: [f32; 4], picked: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for [a, b] in lines {
            dl.add_line(self.at(*a), self.at(*b), theme::ink(ink)).thickness(if picked { LINE } else { 1.0 }).build();
        }
    }

    /// Points that are picked, in one colour.
    pub(crate) fn dots(&self, points: &[[f32; 2]], ink: [f32; 4]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for p in points {
            dl.add_circle(self.at(*p), PICKED_DOT + 1.0, theme::ink(t::MARK_EDGE)).filled(true).build();
            dl.add_circle(self.at(*p), PICKED_DOT, theme::ink(ink)).filled(true).build();
        }
    }

    /// The lines round something else that lies where what is picked does.
    pub(crate) fn dashed(&self, lines: &[Edge], ink: [f32; 4]) {
        const DASH: f32 = 4.0;
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for [a, b] in lines {
            let (a, b) = (self.at(*a), self.at(*b));
            let long = (b[0] - a[0]).hypot(b[1] - a[1]).max(1.0);
            let along = |d: f32| [0, 1].map(|i| a[i] + (b[i] - a[i]) * (d / long).min(1.0));
            // A side is longer than this on no screen.
            for n in 0..((long / (2.0 * DASH)).ceil() as usize).min(1000) {
                let from = n as f32 * 2.0 * DASH;
                dl.add_line(along(from), along(from + DASH), theme::ink(ink)).thickness(LINE).build();
            }
        }
    }

    /// How many points the nearest of `lines` is from `p`, where that is on
    /// the screen. Something far away for none.
    pub(crate) fn off_lines(&self, lines: &[Edge], p: [f32; 2]) -> f32 {
        lines.iter().map(|[a, b]| off_line(p, self.at(*a), self.at(*b))).fold(f32::INFINITY, f32::min)
    }

    /// The box a drag goes round, by two of its corners.
    pub(crate) fn boxed(&self, a: [f32; 2], b: [f32; 2]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let (a, b) = (self.at(a), self.at(b));
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
        dl.add_rect(lo, hi, theme::ink(t::MESH_FACE)).filled(true).build();
        dl.add_rect(lo, hi, theme::ink(t::ACCENT)).build();
    }

    /// The arms, the one `hot` in gold.
    pub(crate) fn arms(&self, arms: &Arms, hot: Option<usize>) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let at = self.at(arms.at);
        for (k, end) in arms.ends.iter().enumerate() {
            let Some(end) = end.map(|e| self.at(e)) else { continue };
            let ink = theme::ink(axis_ink(k, hot));
            dl.add_line(at, end, ink).thickness(LINE).build();
            if arms.square {
                let s = HEAD[1];
                dl.add_rect([end[0] - s, end[1] - s], [end[0] + s, end[1] + s], ink).filled(true).build();
            } else {
                dl.add_poly(&head(at, end), ink);
            }
        }
        dl.add_circle(at, HUB, theme::ink(t::ON_SELECTED)).filled(true).build();
    }

    /// The arm at `p`, in points: the nearest.
    pub(crate) fn arm_at(&self, arms: &Arms, p: [f32; 2]) -> Option<usize> {
        let at = self.at(arms.at);
        // A tip wins over a shaft when two axes line up in the picture.
        let tip = arms.ends.iter().enumerate().filter_map(|(k, end)| {
            let [x, y] = self.at((*end)?);
            let d = (p[0] - x).hypot(p[1] - y);
            (d <= ARM_HIT).then_some((k, d))
        }).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((k, _)) = tip {
            return Some(k);
        }
        let far = |(k, end): (usize, &Option<[f32; 2]>)| Some((k, off_line(p, at, self.at((*end)?))));
        // On the middle they are all as near.
        let apart = |(k, d): (usize, f32)| ((p[0] - at[0]).hypot(p[1] - at[1]) > HUB && d <= ARM_HIT).then_some((k, d));
        arms.ends.iter().enumerate().filter_map(far).filter_map(apart).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(k, _)| k)
    }

    /// Arrows for choosing a direction, with a shortcut for each.
    pub(crate) fn axis_arrows(&self, ui: &Ui, arms: &Arms, value: Option<(usize, &str)>, over: Option<usize>) {
        self.arms(arms, over);
        let keys = ["X", "Y", "Z"];
        if super::super::keys::labels() {
            for (end, key) in arms.ends.into_iter().zip(keys) {
                if let Some(end) = end {
                    let [x, y] = self.at(end);
                    super::super::keys::label(key.to_owned(), [x - HEAD[1], y - HEAD[1]], [x + HEAD[1], y + HEAD[1]], true);
                }
            }
        }
        if let Some(k) = over {
            let tip = Tip::new(keys[k], "Keeps the pull to this axis. Press again to pull straight out.")
                .key(Bound::Own(keys[k]));
            tips::over_mark(ui, keys[k], tip);
        }
        if let Some((k, words)) = value
            && let Some(end) = arms.ends[k]
        {
            let [x, y] = self.at(end);
            let direction = if x < self.at(arms.at)[0] - HEAD[1] { -1.0 } else { 1.0 };
            let centre = [x + direction * (ui.calc_text_size(words)[0] * 0.5 + 2.0 * space::WORD), y];
            super::super::overlay::glass_callout(ui, centre, self.min, self.max, words);
        }
    }

    /// Three rings that turn, each round an axis and in its colour.
    pub(crate) fn rings(&self, rings: &[Vec<[f32; 2]>; 3], hot: Option<usize>) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for (k, ring) in rings.iter().enumerate().filter(|(_, r)| r.len() > 1) {
            let points = ring.iter().map(|p| self.at(*p)).collect();
            dl.add_polyline(points, theme::ink(axis_ink(k, hot))).thickness(LINE).build();
        }
    }

    /// The ring at `p`, in points: the nearest.
    pub(crate) fn ring_at(&self, rings: &[Vec<[f32; 2]>; 3], p: [f32; 2]) -> Option<usize> {
        let far = |ring: &Vec<[f32; 2]>| ring.windows(2).map(|w| off_line(p, self.at(w[0]), self.at(w[1]))).min_by(f32::total_cmp);
        let near = rings.iter().enumerate().filter_map(|(k, ring)| Some((k, far(ring)?))).filter(|(_, d)| *d <= ARM_HIT);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(k, _)| k)
    }

    /// The edge of a brush as it lies on what it is over.
    pub(crate) fn brush(&self, round: &[[f32; 2]]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        if round.len() > 2 {
            dl.add_polyline(round.iter().map(|p| self.at(*p)).collect(), theme::ink(t::LINK)).thickness(LINE).build();
        }
    }

    /// How far it is from `a` to `b`: a line, and beside the middle of what
    /// shows of it the plates a flat picture's distances have, one for each
    /// line of `words`. Nothing for one that is all off the picture.
    pub(crate) fn measure(&self, ui: &Ui, a: [f32; 2], b: [f32; 2], words: &str) {
        let Some([a, b]) = within(a, b) else { return };
        let (from, to) = (self.at(a), self.at(b));
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        dl.add_line(from, to, theme::ink(t::KEYFRAME)).thickness(LINE).build();
        for p in [from, to] {
            dl.add_circle(p, PICKED_DOT, theme::ink(t::KEYFRAME)).filled(true).build();
        }
        let plates: Vec<(&str, f32)> = words.lines().map(|w| (w, flat::plate_width(ui, w))).collect();
        let wide = plates.iter().map(|p| p.1).fold(0.0, f32::max);
        let tall = plates.len() as f32 * flat::PLATE;
        let mid = [(from[0] + to[0]) * 0.5 + space::WORD, (from[1] + to[1]) * 0.5 - tall - space::ICON];
        let room = [self.max[0] - wide, self.max[1] - tall];
        let at = [0, 1].map(|i| mid[i].min(room[i]).max(self.min[i]).round());
        for (n, (words, wide)) in plates.into_iter().enumerate() {
            flat::distance_plate(ui, &dl, [at[0], at[1] + n as f32 * flat::PLATE], wide, words);
        }
    }
}

/// The part of the line from `a` to `b` that is on the picture.
fn within(a: [f32; 2], b: [f32; 2]) -> Option<[[f32; 2]; 2]> {
    let (mut near, mut far) = (0.0_f32, 1.0_f32);
    for i in 0..2 {
        let d = b[i] - a[i];
        if d == 0.0 {
            if !(0.0..=1.0).contains(&a[i]) {
                return None;
            }
            continue;
        }
        let (p, q) = (-a[i] / d, (1.0 - a[i]) / d);
        near = near.max(p.min(q));
        far = far.min(p.max(q));
    }
    (near <= far).then(|| [near, far].map(|t| [0, 1].map(|i| a[i] + (b[i] - a[i]) * t)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over() -> Over {
        Over::new([0.0, 0.0], [100.0, 100.0])
    }

    #[test]
    fn the_nearest_arm_is_taken_and_the_middle_is_none_of_them() {
        let arms = Arms { at: [0.2, 0.5], ends: [Some([0.8, 0.5]), Some([0.2, 0.1]), None], square: false };
        assert_eq!(over().arm_at(&arms, [60.0, 53.0]), Some(0));
        assert_eq!(over().arm_at(&arms, [22.0, 20.0]), Some(1));
        assert_eq!(over().arm_at(&arms, [21.0, 50.0]), None, "on the middle");
        assert_eq!(over().arm_at(&arms, [60.0, 70.0]), None, "beside them");
    }

    #[test]
    fn two_projected_axes_that_line_up_both_keep_a_tip_to_click() {
        let size = [300.0, 200.0];
        let over = Over::new([0.0, 0.0], size);
        let arms = Arms::projected([0.5; 2], size, [[0.7, 0.0], [0.7, 0.0], [0.0, -1.0]]);
        for (axis, tip) in arms.ends.into_iter().enumerate() {
            assert_eq!(over.arm_at(&arms, over.at(tip.unwrap())), Some(axis));
        }
    }

    #[test]
    fn a_measure_is_what_shows_of_it() {
        let near = |got: Option<[[f32; 2]; 2]>, want: [[f32; 2]; 2]| got.is_some_and(|got| (0..2).all(|k| (0..2).all(|i| (got[k][i] - want[k][i]).abs() < 1e-5)));
        assert!(near(within([0.2, 0.2], [0.6, 0.4]), [[0.2, 0.2], [0.6, 0.4]]));
        assert!(near(within([-1.0, 0.5], [2.0, 0.5]), [[0.0, 0.5], [1.0, 0.5]]));
        assert!(near(within([0.5, 0.5], [0.5, 3.0]), [[0.5, 0.5], [0.5, 1.0]]));
        assert_eq!(within([-1.0, 0.5], [0.5, 3.0]), None, "past a corner");
        assert_eq!(within([0.2, 1.5], [0.8, 1.5]), None);
    }

    #[test]
    fn lines_say_how_near_they_are() {
        let lines = [[[0.0, 0.5], [1.0, 0.5]], [[0.2, 0.0], [0.2, 0.2]]];
        let off = |p, far: f32| (over().off_lines(&lines, p) - far).abs() < 0.001;
        assert!(off([50.0, 44.0], 6.0) && off([22.0, 10.0], 2.0));
        assert_eq!(over().off_lines(&[], [22.0, 10.0]), f32::INFINITY);
    }

    #[test]
    fn a_ring_is_taken_on_its_line() {
        let square = vec![[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8], [0.2, 0.2]];
        let rings = [square, Vec::new(), vec![[0.0, 0.5], [1.0, 0.5]]];
        assert_eq!(over().ring_at(&rings, [50.0, 22.0]), Some(0));
        assert_eq!(over().ring_at(&rings, [50.0, 48.0]), Some(2));
        assert_eq!(over().ring_at(&rings, [50.0, 35.0]), None);
    }

    #[test]
    fn an_arrow_ends_where_it_points() {
        let [tip, left, right] = head([0.0, 0.0], [100.0, 0.0]);
        assert_eq!(tip, [100.0, 0.0]);
        assert_eq!((left, right), ([100.0 - HEAD[0], HEAD[1]], [100.0 - HEAD[0], -HEAD[1]]));
    }
}
