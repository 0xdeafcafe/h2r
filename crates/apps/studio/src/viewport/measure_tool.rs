//! The Measure tool on the picture (docs/apps/studio/design/world.md,
//! "Measure"): one press sets where to measure from and the next one to
//! where. Each line stays, with its length, how much higher one end is than
//! the other, and what that is beside a player's jump and a doorway, until
//! Escape or its button clears them. The look is the kit's
//! (`kit::marks::Over::measure`), as a model's and a menu's distances have it.

use dear_imgui_rs::Ui;
use scenario_edit::geometry::{Camera, Vec3, add, dot, scale, sub};
use scenario_edit::layers::LayerId;

use super::stage::Stage;
use super::tools::{Pointer, Press};
use super::{Over, ViewportView, placing};
use crate::ui::kit::marks;

/// Halo 2's standard gravity, world units a second squared (the float at
/// `0x4455d8`; docs/engine/sim-objects/object-update-bodies-units.md).
pub(crate) const GRAVITY: f32 = 4.171_259_4;
/// How wide and how high the smallest doorways of the game's own levels are,
/// in world units
/// (docs/apps/studio-director/notes/2026-12-20-retail-interiors.md).
pub(crate) const DOORWAY: f32 = 1.0;
/// Two ends whose heights differ by less are level.
const LEVEL: f32 = 0.05;
/// Two presses nearer than this are one place.
const SAME: f32 = 0.01;
/// How far before the eye a line that goes behind it is cut.
const NEAR: f32 = 0.05;

/// A line from one place of the level to another.
pub(crate) type Line = [Vec3; 2];

/// How high a player gets who leaves the ground at `velocity`.
pub(crate) fn jump_height(velocity: f32) -> f32 {
    velocity * velocity / (2.0 * GRAVITY)
}

/// How far a line goes, in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Length {
    pub long: f32,
    /// Over the ground, whatever the heights are.
    pub across: f32,
    /// How much higher the second end is. Less than none for a lower one.
    pub up: f32,
}

/// `n` of a thing, in words: `0.6 of a doorway`, `a doorway`, `2.4 doorways`.
fn times(n: f32, thing: &str) -> String {
    match (n * 10.0).round() / 10.0 {
        n if n < 1.0 => format!("{n:.1} of a {thing}"),
        n if n > 1.0 => format!("{n:.1} {thing}s"),
        _ => format!("a {thing}"),
    }
}

impl Length {
    pub(crate) fn of([a, b]: Line) -> Self {
        let d = sub(b, a);
        Self { long: dot(d, d).sqrt(), across: d[0].hypot(d[1]), up: d[2] }
    }

    fn is_level(self) -> bool {
        self.up.abs() < LEVEL
    }

    /// `0.62 up`, `0.62 down` or `level`.
    pub(crate) fn height(self) -> String {
        match self.up {
            _ if self.is_level() => "level".to_owned(),
            up if up > 0.0 => format!("{up:.2} up"),
            up => format!("{:.2} down", -up),
        }
    }

    /// What its height is beside a jump and a doorway, or its width beside a
    /// doorway where it is level. `jump` is none while it is not known.
    pub(crate) fn beside(self, jump: Option<f32>) -> String {
        if self.is_level() {
            return format!("{} wide", times(self.across / DOORWAY, "doorway"));
        }
        let high = self.up.abs();
        let door = times(high / DOORWAY, "doorway");
        match jump.filter(|j| *j > 0.0) {
            Some(jump) if high <= jump => format!("a jump reaches it, {door} high"),
            Some(jump) => format!("{:.1} jumps, {door} high", high / jump),
            None => format!("{door} high"),
        }
    }

    /// The two plates beside its line.
    fn plates(self, jump: Option<f32>) -> String {
        format!("{:.2} units, {}\n{}", self.long, self.height(), self.beside(jump))
    }
}

/// What the tool keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct MeasureInput {
    /// The tool is in hand: its hand says so.
    pub(crate) on: bool,
    /// The World is what is shown ([`Self::show`]).
    shown: bool,
    /// How high a player jumps, when it is known.
    pub(crate) jump: Option<f32>,
    /// It was drawn in the last frame.
    drawn: bool,
    /// The level the lines are of.
    of: Option<String>,
    from: Option<Vec3>,
    /// Where the pointer meets the level, with one end set.
    over: Option<Vec3>,
    lines: Vec<Line>,
}

impl MeasureInput {
    /// The World says each frame that it is what is shown: another page's
    /// picture of the level has no lines on it. With no picture under them
    /// there are none to clear either.
    pub(crate) fn show(&mut self) {
        self.drawn &= !std::mem::replace(&mut self.shown, true);
    }

    /// Put away: the lines stay, one that is half done does not.
    pub(crate) fn put_away(&mut self) {
        (self.on, self.from, self.over) = (false, None, None);
    }

    /// Escape is its own: there is something to clear.
    pub(super) fn holds(&self) -> bool {
        self.on && self.drawn && !self.is_empty()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.from.is_none() && self.lines.is_empty()
    }

    /// One end is set.
    pub(crate) fn begun(&self) -> bool {
        self.from.is_some()
    }

    pub(crate) fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub(crate) fn clear(&mut self) {
        (self.from, self.over) = (None, None);
        self.lines.clear();
    }

    /// The line being drawn, else the last one.
    pub(crate) fn newest(&self) -> Option<Line> {
        self.half().or_else(|| self.lines.last().copied())
    }

    fn half(&self) -> Option<Line> {
        Some([self.from?, self.over?])
    }

    /// The one half done goes first, then all.
    fn escape(&mut self) {
        if self.from.take().is_none() {
            self.lines.clear();
        }
        self.over = None;
    }

    fn press(&mut self, at: Vec3) {
        match self.from {
            None => self.from = Some(at),
            Some(from) if Length::of([from, at]).long < SAME => {}
            Some(from) => {
                self.lines.push([from, at]);
                (self.from, self.over) = (None, None);
            }
        }
    }

    /// The lines of another level go with it.
    fn follow(&mut self, map: Option<&str>) {
        if self.of.as_deref() != map {
            self.clear();
            self.of = map.map(str::to_owned);
        }
    }
}

/// Where the ends of `line` are on the picture, 0 to 1, with what is behind
/// the eye cut off. None for one that is all behind it.
pub(super) fn ends(camera: &Camera, aspect: f32, [a, b]: Line) -> Option<[[f32; 2]; 2]> {
    let (mut a, mut b) = (a, b);
    if camera.ortho.is_none() {
        let far = |p: Vec3| dot(sub(p, camera.eye()), camera.forward());
        let (da, db) = (far(a), far(b));
        let cut = add(a, scale(sub(b, a), (NEAR - da) / (db - da)));
        match (da < NEAR, db < NEAR) {
            (true, true) => return None,
            (true, false) => a = cut,
            (false, true) => b = cut,
            (false, false) => {}
        }
    }
    Some([camera.project(a, aspect)?, camera.project(b, aspect)?])
}

impl ViewportView {
    /// The lines over the picture, in every tool of the World.
    pub(super) fn measured(&mut self, ui: &Ui, stage: &dyn Stage, over: &Over<'_>) {
        let measure = &mut self.tools.measure;
        measure.drawn = std::mem::take(&mut measure.shown);
        if !measure.drawn {
            return;
        }
        measure.follow(stage.desk().session.map_name());
        let picture = marks::Over::new(over.origin, over.size);
        let aspect = over.size[0] / over.size[1].max(1.0);
        for line in measure.lines.iter().copied().chain(measure.half()) {
            if let Some([a, b]) = ends(over.camera, aspect, line) {
                picture.measure(ui, a, b, &Length::of(line).plates(measure.jump));
            }
        }
        // One end alone, before the pointer is on the level.
        if let Some(from) = measure.from.filter(|_| measure.over.is_none())
            && let Some(at) = over.camera.project(from, aspect)
        {
            picture.dots(&[at], crate::ui::kit::tokens::KEYFRAME);
        }
    }

    /// Its frame. `free` is a pointer on the picture and off every handle.
    pub(super) fn measure_input(&mut self, stage: &mut dyn Stage, pointer: &Pointer, press: Press, free: bool) -> bool {
        if !self.tools.measure.on || self.tool_armed() {
            return false;
        }
        if press.cancel && !self.tools.measure.is_empty() {
            self.tools.measure.escape();
            return true;
        }
        if !free || !(press.pressed || self.tools.measure.begun()) {
            return false;
        }
        // Where the surface is, and not the nearest step of the grid.
        let desk = stage.desk();
        let at = desk.layers.visible(LayerId::Structure).then(|| placing::surface_hit(desk.session.world().0, &pointer.ray)).flatten().map(|h| h.point);
        self.tools.measure.over = at;
        if press.pressed {
            match at {
                Some(at) => self.tools.measure.press(at),
                None => stage.desk_mut().error("Click on the level: nothing is under the pointer"),
            }
        }
        press.pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(b: Vec3) -> Length {
        Length::of([[1.0, 1.0, 1.0], add([1.0; 3], b)])
    }

    #[test]
    fn a_line_says_its_length_its_height_and_what_that_is_beside() {
        let step = line([3.0, 4.0, 0.62]);
        assert_eq!(step.plates(Some(0.75)), "5.04 units, 0.62 up\na jump reaches it, 0.6 of a doorway high");
        let wall = line([0.0, 0.0, -2.4]);
        assert_eq!(wall.plates(Some(0.75)), "2.40 units, 2.40 down\n3.2 jumps, 2.4 doorways high");
        assert_eq!(wall.beside(None), "2.4 doorways high", "the jump is left out while it is not known");
        assert_eq!(line([0.0, 1.0, 0.01]).plates(Some(0.75)), "1.00 units, level\na doorway wide");
    }

    #[test]
    fn a_jump_goes_as_high_as_gravity_lets_it() {
        assert!((jump_height(2.5) - 0.749).abs() < 0.001);
        assert_eq!(jump_height(0.0), 0.0);
    }

    #[test]
    fn two_presses_are_a_line_and_escape_clears_them() {
        let mut m = MeasureInput { on: true, drawn: true, ..MeasureInput::default() };
        assert!(!m.holds(), "Escape is the World's while there is nothing");
        m.press([0.0; 3]);
        assert!(m.begun() && m.holds());
        m.press([0.0, 0.0, 0.001]);
        assert!(m.begun() && m.lines().is_empty(), "the second press of a double click");
        m.press([1.0, 0.0, 0.0]);
        m.press([5.0, 0.0, 0.0]);
        m.press([5.0, 3.0, 0.0]);
        assert_eq!((m.lines().len(), m.newest()), (2, Some([[5.0, 0.0, 0.0], [5.0, 3.0, 0.0]])));
        m.press([9.0; 3]);
        m.escape();
        assert_eq!((m.begun(), m.lines().len()), (false, 2), "the one half done first");
        m.escape();
        assert!(m.is_empty() && !m.holds());
    }

    #[test]
    fn the_lines_stay_with_another_tool_and_go_with_the_level() {
        let mut m = MeasureInput { on: true, drawn: true, ..MeasureInput::default() };
        m.follow(Some("arena"));
        m.press([0.0; 3]);
        m.press([1.0; 3]);
        m.press([2.0; 3]);
        m.put_away();
        assert_eq!((m.lines().len(), m.begun(), m.holds()), (1, false, false));
        m.follow(Some("arena"));
        assert_eq!(m.lines().len(), 1);
        m.follow(Some("yard"));
        assert!(m.is_empty());
    }

    #[test]
    fn a_line_that_goes_behind_the_eye_is_cut_there() {
        let camera = Camera::default();
        let (eye, to) = (camera.eye(), camera.forward());
        let on = |far: f32| add(eye, add(scale(to, far), [0.0, 0.0, 0.3]));
        let [_, b] = ends(&camera, 1.0, [on(-4.0), on(4.0)]).expect("half of it is before the eye");
        assert_eq!(Some(b), camera.project(on(4.0), 1.0));
        assert!(ends(&camera, 1.0, [on(-4.0), on(-1.0)]).is_none());
    }
}
