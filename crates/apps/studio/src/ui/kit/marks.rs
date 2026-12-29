//! What is drawn over a picture that is looked round ([`super::stage`]): the
//! line round what is picked, bones, a character's skeleton with the handles
//! that pose it, points, how much of each part's health is left, and the
//! mesh that is worked on ([`mesh`]; docs/apps/studio/component-kit.md,
//! "Over a picture").
//! Places are 0 to 1 from the picture's top left.

mod beside;
mod mesh;

use dear_imgui_rs::Ui;

pub(crate) use self::mesh::{Arms, Corners, Edge, Mesh};
use super::bar::{self, plate};
use super::icon::{self, Icon};
use super::tokens::{self as t, size, space};
use super::touch::{fill, mid, text};
use crate::theme;
use crate::viewport::selection_outline::{Outline, Style};

const LINE: f32 = 2.0;
const BONE: f32 = 1.5;
const JOINT: f32 = 2.5;
const POINT: f32 = 3.5;
/// How near the pointer names a point.
const NEAR: f32 = 8.0;
/// A character's bone: a long diamond, widest this share of the way along
/// it, and never wider than this to a side.
const WIDEST: f32 = 0.14;
const SPREAD: f32 = 4.5;
const EDGE: f32 = 1.25;
/// A joint, and how near the pointer picks one, or a bone.
const KNOB: f32 = 3.5;
const JOINT_HIT: f32 = 10.0;
const BONE_HIT: f32 = 6.0;
/// A handle, and how near the pointer takes it.
const HANDLE: f32 = 5.0;
/// A handle that turns, and the square before a side's words.
const TURNER: f32 = 11.0;
const SWATCH: f32 = 10.0;
const HANDLE_HIT: f32 = 10.0;
/// A square that sizes, to each side, and a dash.
const SQUARE: f32 = 3.5;
/// Half a side of the mark on a box's corner, which is not pulled.
const CORNER: f32 = 2.5;
const DASH: f32 = 5.0;
/// The pieces a dashed bone is made of.
const DASHES: usize = 64;
/// How far a kept part's corner runs along its two edges.
const KEPT_CORNER: f32 = 16.0;
/// A health tag, and the bar in it.
const TAG_H: f32 = 20.0;
const TAG_BAR: [f32; 2] = [40.0, 4.0];

/// How much is left of one part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Health<'a> {
    pub name: &'a str,
    /// Of its own, 0 to 1.
    pub left: f32,
    /// In words, at its right.
    pub points: &'a str,
    /// The middle of the part.
    pub at: [f32; 2],
    pub picked: bool,
}

/// A joint of a character's skeleton. The bone it moves runs from it to
/// each joint that hangs from it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Joint {
    /// `None` behind the camera.
    pub at: Option<[f32; 2]>,
    /// The joint it hangs from.
    pub parent: Option<usize>,
    /// It is not as it stands at rest.
    pub moved: bool,
}

/// The colour of joint `n` and its bone.
fn joint_ink(n: usize, picked: Option<usize>, near: Option<usize>) -> [f32; 4] {
    if picked == Some(n) {
        return t::ACCENT;
    }
    if near == Some(n) { t::STAGE_LINK } else { t::MARK }
}

/// A bone from `a` to `b`, in points: its two ends with a side each between
/// them.
fn diamond(a: [f32; 2], b: [f32; 2]) -> [[f32; 2]; 4] {
    let d = [b[0] - a[0], b[1] - a[1]];
    let long = d[0].hypot(d[1]).max(0.01);
    let wide = (long * 0.08).min(SPREAD);
    let mid = [a[0] + d[0] * WIDEST, a[1] + d[1] * WIDEST];
    let out = [-d[1] / long * wide, d[0] / long * wide];
    [a, [mid[0] + out[0], mid[1] + out[1]], b, [mid[0] - out[0], mid[1] - out[1]]]
}

/// How far `p` is from the line `a` to `b`.
fn off_line(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let long = d[0] * d[0] + d[1] * d[1];
    let along = if long > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - d[0] * along).hypot(p[1] - a[1] - d[1] * along)
}

/// The colour of a bar with `left` of it to go.
fn health_ink(left: f32) -> [f32; 4] {
    if left > 0.5 { t::OK } else { t::GOLD }
}

/// A billboard point has a circular footprint in the picture.
fn point_outline(ui: &Ui, outline: &mut Outline, [x, y]: [f32; 2], style: Style) {
    const SIDE: u32 = 12;
    const SEGMENTS: usize = 16;
    let half = SIDE as f32 * 0.5;
    outline.update(0, [SIDE; 2], |outline| {
        let rim = |n: usize| {
            let (sin, cos) = (std::f32::consts::TAU * n as f32 / SEGMENTS as f32).sin_cos();
            [half + cos * POINT, half + sin * POINT]
        };
        for n in 0..SEGMENTS {
            outline.push_screen([[half; 2], rim(n), rim(n + 1)]);
        }
    });
    outline.draw(ui, [x - half, y - half, SIDE as f32, SIDE as f32], style);
}

/// A picture on the screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Over {
    min: [f32; 2],
    max: [f32; 2],
}

impl Over {
    pub(crate) fn new(min: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            min,
            max: [min[0] + size[0], min[1] + size[1]],
        }
    }

    fn at(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.min[i] + p[i] * (self.max[i] - self.min[i]))
    }

    /// Closed lines round what is picked, or `faint` round what the pointer
    /// is over.
    pub(crate) fn outline(&self, lines: &[Vec<[f32; 2]>], faint: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for line in lines.iter().filter(|l| l.len() > 2) {
            let mut points: Vec<_> = line.iter().map(|p| self.at(*p)).collect();
            points.push(points[0]);
            points.push(points[1]);
            let (ink, wide) = if faint {
                (t::LABEL, 1.0)
            } else {
                (t::ACCENT, LINE)
            };
            dl.add_polyline(points, theme::ink(ink))
                .thickness(wide)
                .build();
        }
    }

    /// A line through `points`: a way something goes, or `dashed` the edge
    /// of what fades. One place that is out of sight breaks it.
    pub(crate) fn trace(&self, points: &[Option<[f32; 2]>], ink: [f32; 4], dashed: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let mut gone = 0.0;
        for pair in points.windows(2) {
            let [Some(a), Some(b)] = [pair[0], pair[1]].map(|p| p.map(|p| self.at(p))) else { continue };
            // A dash is as long as the room after it.
            if !dashed || (gone / DASH) as u32 % 2 == 0 {
                dl.add_line(a, b, theme::ink(ink)).thickness(EDGE).build();
            }
            gone += (b[0] - a[0]).hypot(b[1] - a[1]);
        }
    }

    /// A square to pull a size by.
    pub(crate) fn square(&self, at: [f32; 2], hot: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let [x, y] = self.at(at);
        let r = if hot { SQUARE + 1.0 } else { SQUARE };
        fill(&dl, [x - r, y - r], [x + r, y + r], if hot { t::STAGE_LINK } else { t::MARK });
        dl.add_rect([x - r, y - r], [x + r, y + r], theme::ink(t::MARK_EDGE)).build();
    }

    /// The corners of a box that is picked.
    pub(crate) fn corners(&self, at: &[[f32; 2]]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for at in at {
            let [x, y] = self.at(*at);
            fill(&dl, [x - CORNER, y - CORNER], [x + CORNER, y + CORNER], t::GOLD);
            dl.add_rect([x - CORNER, y - CORNER], [x + CORNER, y + CORNER], theme::ink(t::MARK_EDGE)).build();
        }
    }

    pub(crate) fn bones(&self, bones: &[([f32; 2], [f32; 2])], joints: &[[f32; 2]]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for (a, b) in bones {
            dl.add_line(self.at(*a), self.at(*b), theme::ink(t::BONE))
                .thickness(BONE)
                .build();
        }
        for j in joints {
            dl.add_circle(self.at(*j), JOINT, theme::ink(t::BONE))
                .filled(true)
                .build();
        }
    }

    /// Bones that are a guess: a dashed line each.
    pub(crate) fn guessed_bones(&self, bones: &[([f32; 2], [f32; 2])]) {
        // Many short pieces, for the dashes to be cut from.
        let along = |a: [f32; 2], b: [f32; 2], n: usize| {
            let share = n as f32 / DASHES as f32;
            Some([a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share])
        };
        for (a, b) in bones {
            let points: Vec<_> = (0..=DASHES).map(|n| along(*a, *b, n)).collect();
            self.trace(&points, t::STAGE_GOLD, true);
        }
    }

    /// Joints whose place is a guess: a ring each.
    pub(crate) fn guessed(&self, joints: &[[f32; 2]]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for j in joints {
            dl.add_circle(self.at(*j), 2.0 * JOINT, theme::ink(t::STAGE_GOLD)).thickness(BONE).build();
        }
    }

    /// Points a camera found, joined in their order with a ring round each:
    /// white, or gold with a dashed line while they are a guess. `closed`
    /// joins the last to the first.
    pub(crate) fn landmarks(&self, points: &[[f32; 2]], closed: bool, guess: bool) {
        let ink = if guess { t::STAGE_GOLD } else { t::TEXT };
        let ends = points.iter().chain(points.first().filter(|_| closed && points.len() > 2));
        let line: Vec<_> = ends.map(|p| Some(*p)).collect();
        self.trace(&line, ink, guess);
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for p in points {
            dl.add_circle(self.at(*p), JOINT, theme::ink(t::MARK_EDGE)).filled(true).build();
            dl.add_circle(self.at(*p), JOINT, theme::ink(ink)).thickness(EDGE).build();
        }
    }

    /// A character's bones, each a long diamond with a ring where it turns:
    /// filled when it is `moved`. `picked` is in the accent, and `near`,
    /// which the pointer is by, is bright.
    pub(crate) fn skeleton(&self, joints: &[Joint], picked: Option<usize>, near: Option<usize>) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        // What is picked lies over the rest.
        for last in [false, true] {
            for joint in joints {
                let Some((parent, to)) = joint.parent.zip(joint.at) else { continue };
                let Some(from) = joints.get(parent).and_then(|j| j.at) else { continue };
                if (picked == Some(parent)) != last {
                    continue;
                }
                let mut round = diamond(self.at(from), self.at(to)).to_vec();
                round.extend([round[0], round[1]]);
                dl.add_polyline(round, theme::ink(joint_ink(parent, picked, near))).thickness(if last { LINE } else { EDGE }).build();
            }
        }
        self.joints(joints, picked, near);
    }

    /// The ring at each joint of [`Over::skeleton`], over lines drawn for the
    /// bones already.
    pub(crate) fn joints(&self, joints: &[Joint], picked: Option<usize>, near: Option<usize>) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for (n, joint) in joints.iter().enumerate() {
            let Some(at) = joint.at.map(|p| self.at(p)) else { continue };
            let ink = joint_ink(n, picked, near);
            let knob = if picked == Some(n) { KNOB + 1.0 } else { KNOB };
            let inside = if joint.moved || picked == Some(n) { ink } else { theme::STAGE };
            dl.add_circle(at, knob, theme::ink(inside)).filled(true).build();
            dl.add_circle(at, knob, theme::ink(ink)).filled(false).thickness(EDGE).build();
        }
    }

    /// The bones at `p`, in points, the nearest first. A joint is nearer
    /// than the bone that ends on it.
    pub(crate) fn bones_at(&self, joints: &[Joint], p: [f32; 2]) -> Vec<usize> {
        let far = |j: &Joint| j.at.map(|at| self.at(at)).map(|at| (at[0] - p[0]).hypot(at[1] - p[1]));
        let mut best: Vec<Option<f32>> = joints.iter().map(|j| far(j).filter(|d| *d <= JOINT_HIT)).collect();
        for joint in joints {
            let Some((parent, to)) = joint.parent.zip(joint.at) else { continue };
            let Some(from) = joints.get(parent).and_then(|j| j.at) else { continue };
            let d = off_line(p, self.at(from), self.at(to));
            if d <= BONE_HIT && best[parent].is_none() {
                best[parent] = Some(JOINT_HIT + d);
            }
        }
        let mut hits: Vec<(usize, f32)> = best.iter().enumerate().filter_map(|(n, d)| Some((n, (*d)?))).collect();
        hits.sort_by(|a, b| a.1.total_cmp(&b.1));
        hits.into_iter().map(|(n, _)| n).collect()
    }

    /// A handle at `at` that `from` turns to: a drag of it moves it.
    pub(crate) fn handle(&self, from: [f32; 2], at: [f32; 2], hot: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let (from, at) = (self.at(from), self.at(at));
        let ink = theme::ink(if hot { t::STAGE_LINK } else { t::ACCENT });
        dl.add_line(from, at, ink).build();
        let r = if hot { HANDLE + 1.0 } else { HANDLE };
        let [x, y] = at;
        let round = [[x, y - r], [x + r, y], [x, y + r], [x - r, y], [x, y - r], [x + r, y]];
        dl.add_polyline(round.to_vec(), ink).thickness(LINE).build();
    }

    /// A round handle on a line of the same colour.
    pub(crate) fn knob(&self, at: [f32; 2], ink: [f32; 4], hot: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let (at, r) = (self.at(at), if hot { HANDLE + 1.5 } else { HANDLE });
        dl.add_circle(at, r, theme::ink(if hot { t::MARK } else { ink })).filled(true).build();
        dl.add_circle(at, r, theme::ink(t::MARK_EDGE)).thickness(EDGE).build();
    }

    /// A round handle that turns what it stands on, dark with a ring of
    /// `ink`. `name` stands beside it.
    pub(crate) fn turner(&self, ui: &Ui, at: [f32; 2], name: Option<&str>, ink: [f32; 4], hot: bool) {
        let (at, r) = (self.at(at), if hot { TURNER + 1.0 } else { TURNER });
        {
            let dl = theme::paint();
            let _clip = dl.clip(self.min, self.max);
            dl.add_circle(at, r, theme::ink(t::WINDOW)).filled(true).build();
            dl.add_circle(at, r, theme::ink(if hot { t::MARK } else { ink })).thickness(LINE).build();
        }
        let seen = (0..2).all(|k| at[k] - r >= self.min[k] && at[k] + r <= self.max[k]);
        if !seen {
            return;
        }
        icon::draw(ui, Icon::Rotate, at.map(|v| (v - 0.5 * icon::VIEW).round()));
        if let Some(name) = name {
            self.chip(ui, [at[0] + r + space::ICON, at[1] - 0.5 * size::TOOL], name, t::TEXT);
        }
    }

    /// [`Self::chip`] with a square of `ink` before the words, whose middle
    /// is at `at`.
    pub(crate) fn keyed(&self, ui: &Ui, at: [f32; 2], words: &str, ink: [f32; 4]) {
        let lead = SWATCH + space::ICON;
        let w = lead + ui.calc_text_size(words)[0].ceil() + 2.0 * space::WORD;
        let within = |k: usize, side: f32| {
            let most = self.max[k] - side - space::ICON;
            (at[k] - 0.5 * side).min(most).max(self.min[k] + space::ICON).round()
        };
        let [x, y] = [within(0, w), within(1, size::TOOL)];
        ui.set_cursor_screen_pos([x, y]);
        plate(ui, [w, size::TOOL]);
        let dl = theme::paint();
        let (left, top) = (x + space::WORD, mid(y, size::TOOL, SWATCH));
        fill(&dl, [left, top], [left + SWATCH, top + SWATCH], ink);
        text(ui, &dl, left + lead, y, size::TOOL, w - lead - 2.0 * space::WORD + 1.0, t::TEXT, words);
    }

    /// An arrow whose tip at `at` is dragged.
    pub(crate) fn arrow(&self, from: [f32; 2], at: [f32; 2], ink: [f32; 4], hot: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let (from, tip) = (self.at(from), self.at(at));
        let d = [tip[0] - from[0], tip[1] - from[1]];
        let long = d[0].hypot(d[1]).max(0.01);
        let [x, y] = [d[0] / long, d[1] / long];
        let head = if hot { 2.0 * HANDLE + 2.0 } else { 2.0 * HANDLE };
        let foot = [tip[0] - x * head, tip[1] - y * head];
        let side = [-y * head * 0.5, x * head * 0.5];
        let ink = theme::ink(if hot { t::MARK } else { ink });
        dl.add_line(from, foot, ink).thickness(LINE).build();
        dl.triangle(tip, [foot[0] + side[0], foot[1] + side[1]], [foot[0] - side[0], foot[1] - side[1]], ink);
    }

    /// Where a place 0 to 1 over the picture is, in window points.
    pub(crate) fn place(&self, p: [f32; 2]) -> [f32; 2] {
        self.at(p)
    }

    /// Whether `p`, in points, takes the handle at `at`.
    pub(crate) fn on_handle(&self, at: [f32; 2], p: [f32; 2]) -> bool {
        let at = self.at(at);
        (p[0] - at[0]).abs().max((p[1] - at[1]).abs()) <= HANDLE_HIT
    }

    /// The part of the picture that is kept, left, top, right and bottom:
    /// the rest is dark, and its corners are handles. The corner `hot` and
    /// the edge, when `near`, are bright.
    pub(crate) fn frame(&self, [left, top, right, bottom]: [f32; 4], hot: Option<usize>, near: bool) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let (a, b) = (self.at([left, top]), self.at([right, bottom]));
        for (from, to) in [
            (self.min, [self.max[0], a[1]]),
            ([self.min[0], b[1]], self.max),
            ([self.min[0], a[1]], [a[0], b[1]]),
            ([b[0], a[1]], [self.max[0], b[1]]),
        ] {
            fill(&dl, from, to, t::LABEL_SHADE);
        }
        let ink = theme::ink(if near { t::STAGE_LINK } else { t::ACCENT });
        dl.add_rect(a, b, ink).thickness(EDGE).build();
        // Each corner is an angle that runs along the two edges it is on.
        let long = KEPT_CORNER.min((b[0] - a[0]) * 0.3).min((b[1] - a[1]) * 0.3);
        let turns = [(a, [1.0, 1.0]), ([b[0], a[1]], [-1.0, 1.0]), (b, [-1.0, -1.0]), ([a[0], b[1]], [1.0, -1.0])];
        for (n, ([x, y], [dx, dy])) in turns.into_iter().enumerate() {
            let ink = theme::ink(if hot == Some(n) { t::STAGE_LINK } else { t::ACCENT });
            let wide = if hot == Some(n) { LINE + 2.0 } else { LINE + 1.0 };
            dl.add_polyline(vec![[x + dx * long, y], [x, y], [x, y + dy * long]], ink).thickness(wide).build();
        }
    }

    /// A hand or a foot that stays at `at`.
    pub(crate) fn held(&self, at: [f32; 2]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let [x, y] = self.at(at);
        dl.add_rect([x - HANDLE, y - HANDLE], [x + HANDLE, y + HANDLE], theme::ink(t::STAGE_GOLD)).thickness(EDGE).build();
    }

    /// The nearest visible point in reach of the pointer, in window points.
    pub(crate) fn point_at(&self, points: &[(String, [f32; 2])], mouse: [f32; 2]) -> Option<usize> {
        if !(0..2).all(|axis| (self.min[axis]..self.max[axis]).contains(&mouse[axis])) {
            return None;
        }
        points.iter().enumerate().filter_map(|(n, (_, uv))| {
            let [x, y] = self.at(*uv);
            let far = (x - mouse[0]).hypot(y - mouse[1]);
            (far < NEAR).then_some((n, far))
        }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(n, _)| n)
    }

    /// Named points. The one by the pointer says its name, and so does the
    /// one `picked`.
    pub(crate) fn points(&self, ui: &Ui, points: &[(String, [f32; 2])], picked: Option<&str>) {
        self.named_points(ui, points, picked, self.point_at(points, ui.io().mouse_pos()));
    }

    pub(crate) fn named_points(&self, ui: &Ui, points: &[(String, [f32; 2])], picked: Option<&str>, hovered: Option<usize>) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let mut outline = Outline::default();
        for (n, (name, p)) in points.iter().enumerate() {
            let centre = self.at(*p);
            dl.add_circle(centre, POINT, theme::ink(t::POINT)).filled(true).build();
            let style = if picked == Some(name.as_str()) {
                Style::Selected
            } else if hovered == Some(n) {
                Style::Hovered
            } else {
                continue;
            };
            point_outline(ui, &mut outline, centre, style);
        }
        let said = hovered.or_else(|| points.iter().position(|(name, _)| picked == Some(name.as_str())));
        if let Some((name, p)) = said.and_then(|n| points.get(n)) {
            let p = self.at(*p);
            self.chip(ui, [p[0] + space::WORD, p[1] - size::ROW - space::ICON], name, t::TEXT);
        }
    }

    /// `words` in a glass chip whose top left is at `at`, in points, kept in
    /// the picture.
    pub(crate) fn chip(&self, ui: &Ui, at: [f32; 2], words: &str, ink: [f32; 4]) {
        self.chip_of(ui, at, None, words, ink);
    }

    /// [`Self::chip`] with the icon of what it names before the words.
    pub(crate) fn chip_of(&self, ui: &Ui, at: [f32; 2], icon: Option<Icon>, words: &str, ink: [f32; 4]) {
        let lead = if icon.is_some() { icon::VIEW + space::ICON } else { 0.0 };
        let w = lead + ui.calc_text_size(words)[0].ceil() + 2.0 * space::WORD;
        let x = at[0]
            .min(self.max[0] - w - space::ICON)
            .max(self.min[0] + space::ICON)
            .round();
        let y = at[1]
            .min(self.max[1] - size::TOOL - space::ICON)
            .max(self.min[1] + space::ICON)
            .round();
        ui.set_cursor_screen_pos([x, y]);
        plate(ui, [w, size::TOOL]);
        if let Some(icon) = icon {
            icon::draw(ui, icon, [x + space::WORD, mid(y, size::TOOL, icon::VIEW)]);
        }
        text(
            ui,
            &theme::paint(),
            x + space::WORD + lead,
            y,
            size::TOOL,
            w - lead - 2.0 * space::WORD + 1.0,
            ink,
            words,
        );
    }

    /// A number in a disc of `ink` round `disc`, on a stem that stands at
    /// `foot`. Both in points.
    pub(crate) fn numbered(&self, ui: &Ui, foot: [f32; 2], disc: [f32; 2], words: &str, ink: [f32; 4]) {
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        let r = (size::TOOL * 0.5).floor() - 1.0;
        dl.add_line(foot, disc, theme::ink(t::TEXT)).thickness(BONE).build();
        dl.add_circle(disc, r, theme::ink(ink)).filled(true).build();
        dl.add_circle(disc, r, theme::ink(t::TEXT)).filled(false).thickness(EDGE).build();
        let w = ui.calc_text_size(words)[0];
        text(ui, &dl, (disc[0] - w * 0.5).round(), disc[1] - r, 2.0 * r, w + 1.0, t::TEXT, words);
    }

    /// What a press on the picture does, at its top left.
    pub(crate) fn hint(&self, ui: &Ui, words: &str) {
        self.chip(
            ui,
            [self.min[0] + space::WORD, self.min[1] + space::WORD],
            words,
            t::LABEL,
        );
    }

    /// The chip at its foot on the left: what is picked, and what is said
    /// of it.
    pub(crate) fn facts(&self, ui: &Ui, name: &str, facts: &str) {
        let room = self.max[0] - self.min[0] - 2.0 * space::WORD;
        bar::facts(
            ui,
            [self.min[0] + space::WORD, self.max[1] - space::WORD],
            room,
            name,
            facts,
        );
    }

    /// The chip at its foot on the right: how big it all is.
    pub(crate) fn count(&self, ui: &Ui, words: &str) {
        let width = ui.calc_text_size(words)[0].ceil() + 2.0 * space::WORD;
        self.chip(
            ui,
            [self.max[0] - space::WORD - width, self.max[1] - space::WORD - size::TOOL],
            words,
            t::DIM,
        );
    }

    /// How much is left of each part, over the part. Two that would lie on
    /// each other stand one under the other, the picked one where it is.
    pub(crate) fn health(&self, ui: &Ui, tags: &[Health<'_>]) {
        let mut order: Vec<&Health<'_>> = tags.iter().collect();
        order.sort_by_key(|t| !t.picked);
        let mut placed: Vec<([f32; 2], f32)> = Vec::new();
        for tag in order {
            let name_w = ui.calc_text_size(tag.name)[0].ceil();
            let points_w = ui.calc_text_size(tag.points)[0].ceil();
            let w = name_w + points_w + TAG_BAR[0] + 6.0 * space::ICON;
            let p = self.at(tag.at);
            let x = (p[0] - w * 0.5)
                .clamp(
                    self.min[0] + space::ICON,
                    (self.max[0] - w - space::ICON).max(self.min[0] + space::ICON),
                )
                .round();
            let y = (p[1] - TAG_H * 0.5)
                .clamp(
                    self.min[1] + space::ICON,
                    (self.max[1] - TAG_H - space::ICON).max(self.min[1] + space::ICON),
                )
                .round();
            let y = clear(&placed, x, w, y);
            if y + TAG_H > self.max[1] {
                continue;
            }
            placed.push(([x, y], w));
            ui.set_cursor_screen_pos([x, y]);
            plate(ui, [w, TAG_H]);
            let dl = theme::paint();
            let mut at = x + space::ICON + 2.0;
            text(
                ui,
                &dl,
                at,
                y,
                TAG_H,
                name_w + 1.0,
                if tag.picked { t::LINK } else { t::TEXT },
                tag.name,
            );
            at += name_w + space::ICON;
            let top = mid(y, TAG_H, TAG_BAR[1]);
            fill(&dl, [at, top], [at + TAG_BAR[0], top + TAG_BAR[1]], t::WELL);
            fill(
                &dl,
                [at, top],
                [at + TAG_BAR[0] * tag.left.clamp(0.0, 1.0), top + TAG_BAR[1]],
                health_ink(tag.left),
            );
            at += TAG_BAR[0] + space::ICON;
            text(ui, &dl, at, y, TAG_H, points_w + 1.0, t::DIM, tag.points);
        }
    }
}

/// The first height from `y` down where a tag `w` wide at `x` lies on none
/// of `placed`.
fn clear(placed: &[([f32; 2], f32)], x: f32, w: f32, mut y: f32) -> f32 {
    for _ in 0..=placed.len() {
        let hit = placed.iter().find(|(at, wide)| {
            x < at[0] + wide && at[0] < x + w && y < at[1] + TAG_H && at[1] < y + TAG_H
        });
        match hit {
            Some((at, _)) => y = at[1] + TAG_H + 2.0,
            None => break,
        }
    }
    y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tags_on_one_place_stand_one_under_the_other() {
        let placed = [([100.0, 50.0], 80.0), ([100.0, 72.0], 80.0)];
        assert_eq!(clear(&placed, 120.0, 60.0, 45.0), 94.0, "under both");
        assert_eq!(clear(&placed, 190.0, 60.0, 45.0), 45.0, "beside them");
        assert_eq!(clear(&placed, 120.0, 60.0, 20.0), 20.0);
    }

    #[test]
    fn a_place_is_from_the_pictures_own_corner() {
        let over = Over::new([10.0, 20.0], [200.0, 100.0]);
        assert_eq!(over.at([0.5, 1.0]), [110.0, 120.0]);
    }

    #[test]
    fn a_joint_is_picked_before_the_bone_that_ends_on_it() {
        let over = Over::new([0.0, 0.0], [100.0, 100.0]);
        let joint = |at, parent| Joint { at: Some(at), parent, moved: false };
        let arm = [joint([0.1, 0.5], None), joint([0.5, 0.5], Some(0)), joint([0.9, 0.5], Some(1))];
        assert_eq!(over.bones_at(&arm, [50.0, 52.0]), [1, 0], "the elbow, then the arm over it");
        assert_eq!(over.bones_at(&arm, [70.0, 52.0]), [1], "along the forearm, the elbow turns it");
        assert_eq!(over.bones_at(&arm, [70.0, 80.0]), [0usize; 0]);
        // One behind the camera is neither drawn nor picked.
        let hidden = [Joint { at: None, ..arm[0] }, arm[1], arm[2]];
        assert_eq!(over.bones_at(&hidden, [30.0, 50.0]), [0usize; 0]);
    }

    #[test]
    fn a_bone_is_widest_near_the_joint_that_turns_it() {
        let [from, left, to, right] = diamond([0.0, 0.0], [100.0, 0.0]);
        assert_eq!((from, to), ([0.0, 0.0], [100.0, 0.0]));
        assert_eq!((left, right), ([14.0, SPREAD], [14.0, -SPREAD]));
    }

    #[test]
    fn half_gone_is_gold() {
        assert_eq!(health_ink(1.0), t::OK);
        assert_eq!(health_ink(0.5), t::GOLD);
    }
}
