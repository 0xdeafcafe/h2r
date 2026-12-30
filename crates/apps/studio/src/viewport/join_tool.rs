//! The Join tool on the picture (docs/apps/studio/whole-levels.md, "Join"):
//! the box that is dragged over each side, the two sides in their colours,
//! what would go along as points, and what is made before it is kept.
//!
//! ```text
//!  a drag ─► Ask::Drag ─► the hand (ui/screens/world/join.rs) ─► Scene ─► drawn here
//!  [ ] Return Escape ─► Ask::{Step, Keep, Back}
//! ```
//!
//! Nothing of the map changes here.

use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::geometry::{Vec3, add, normalize, scale, sub};

use super::Over;
use super::desk::Desk;
use super::edges_tool::{EDGE, FACE, ghost};
use super::slice_tool::SIDES;
use super::world_marks::Marks;
use super::ViewportView;
use crate::app::join::pick::Drag;
use crate::app::join::work::Way;
use crate::theme;
use crate::ui::kit::key_strip::{self, StripKey};
use crate::ui::kit::marks;
use crate::ui::kit::tokens as t;

/// How far a line or a tint is before the face it is on.
const LIFT: f32 = 0.03;
const TINT: f32 = 0.5;
/// What was made from words, as solid as the level it stands in.
const MADE: [f32; 4] = [0.66, 0.68, 0.7, 1.0];
/// A point that would go along, in world units.
const POINT: f32 = 0.035;
/// A drag shorter than this, in points, is a click.
const CLICK: f32 = 3.0;

/// What the hand is to do.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Ask {
    Drag(Drag, Way),
    /// The next option, or the one before.
    Step(i32),
    Keep,
    /// One step back: what is shown, or a side.
    Back,
    /// All of it goes.
    Leave,
}

/// One side in the picture.
#[derive(Clone, Debug, Default)]
pub(crate) struct Side {
    pub cells: Arc<Vec<[Vec3; 4]>>,
    /// The edge that was found there.
    pub edge: Vec<[Vec3; 2]>,
    pub at: Vec3,
    pub name: String,
}

/// Words that stand at a place of the level.
#[derive(Clone, Debug)]
pub(crate) struct Said {
    pub at: Vec3,
    pub words: String,
    pub warns: bool,
}

/// What the keys along the picture's foot say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Keys {
    /// A side is still to be dragged over. Whether there is one to add to.
    #[default]
    Picking,
    Added,
    /// Four are being made.
    Making,
    /// Something is there to keep: which of how many, when there are more.
    Shown(Option<[usize; 2]>),
}

/// What the picture shows of the tool, as the hand had it last.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scene {
    /// Edges that a slice left open: the likely places.
    pub open: Arc<Vec<[Vec3; 2]>>,
    pub sides: [Option<Side>; 2],
    /// What would go along.
    pub points: Arc<Vec<Vec3>>,
    /// What is made, before it is kept.
    pub ghost: Arc<Vec<[Vec3; 3]>>,
    /// It is a thing of its own, and not a stretch of the two floors.
    pub solid: bool,
    pub said: Vec<Said>,
    pub keys: Keys,
}

/// What the tool keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct JoinInput {
    /// The tool is in hand: its hand says so each frame.
    pub(crate) on: bool,
    /// Escape has something of its to go back from.
    pub(crate) holds: bool,
    pub(crate) scene: Scene,
    /// Where the drag began, 0 to 1 of the picture.
    from: Option<[f32; 2]>,
    ask: Option<Ask>,
}

impl JoinInput {
    pub(crate) fn put_away(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn asks(&mut self, ask: Ask) {
        self.ask = Some(ask);
    }

    pub(crate) fn asked(&mut self) -> Option<Ask> {
        self.ask.take()
    }

    /// Escape is its own: a drag, what is shown, or a side.
    pub(crate) fn takes_escape(&self) -> bool {
        self.on && (self.from.is_some() || self.holds)
    }

    /// Return and the brackets are its own: something is shown to keep.
    pub(crate) fn has_keys(&self) -> bool {
        self.on && (self.from.is_some() || matches!(self.scene.keys, Keys::Shown(_)))
    }

    pub(super) fn dragging(&self) -> bool {
        self.from.is_some()
    }

    pub(super) fn world(&self, desk: &Desk<'_>, marks: &mut Marks) {
        if !self.on {
            return;
        }
        let eye = desk.session.camera().eye();
        let nearer = |p: Vec3| add(p, scale(normalize(sub(eye, p)), LIFT));
        for [a, b] in self.scene.open.iter() {
            marks.line(nearer(*a), nearer(*b), EDGE, 2.0);
        }
        for (side, ink) in self.scene.sides.iter().zip(SIDES) {
            let Some(side) = side else { continue };
            let [r, g, blue, _] = ink;
            for cell in side.cells.iter() {
                let [a, b, c, d] = cell.map(nearer);
                marks.tri(a, b, c, [r, g, blue, TINT]);
                marks.tri(a, c, d, [r, g, blue, TINT]);
            }
            for [a, b] in &side.edge {
                marks.line(nearer(*a), nearer(*b), ink, 3.5);
            }
        }
        for p in self.scene.points.iter() {
            marks.dot(nearer(*p), POINT, t::MARK);
        }
        ghost(marks, self.scene.ghost.iter().copied(), if self.scene.solid { MADE } else { FACE });
    }

    /// The drag. Whether one goes on.
    fn drags(&mut self, ui: &Ui, over: &Over<'_>, free: bool) -> bool {
        let mouse = ui.io().mouse_pos();
        let at = [0, 1].map(|i| ((mouse[i] - over.origin[i]) / over.size[i].max(1.0)).clamp(0.0, 1.0));
        let Some(from) = self.from else {
            let picks = matches!(self.scene.keys, Keys::Picking | Keys::Added);
            if picks && free && !ui.io().key_alt() && ui.is_mouse_clicked(MouseButton::Left) {
                self.from = Some(at);
                return true;
            }
            return false;
        };
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            self.from = None;
            return true;
        }
        if ui.is_mouse_down(MouseButton::Left) {
            crate::perf::keep_drawing("a box over a side");
            return true;
        }
        self.from = None;
        self.asks(Ask::Drag(Drag::new(*over.camera, over.size[0] / over.size[1].max(1.0), [from, at]), self.way(ui)));
        true
    }

    /// Shift adds to the side picked last and Control takes away.
    fn way(&self, ui: &Ui) -> Way {
        let io = ui.io();
        if io.key_ctrl() || io.key_super() {
            Way::Away
        } else if io.key_shift() {
            Way::Add
        } else {
            Way::Fresh
        }
    }

    /// Return, the brackets and Escape, while they are not a field's or a
    /// button's.
    fn keys(&mut self, ui: &Ui, free: bool) {
        if ui.io().want_text_input() || ui.is_any_item_active() {
            return;
        }
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        if self.holds && pressed(Key::Escape) {
            return self.asks(Ask::Back);
        }
        let Keys::Shown(which) = self.scene.keys else { return };
        let own = ui.is_window_focused() || free && !ui.is_any_item_focused();
        if own && (pressed(Key::Enter) || pressed(Key::KeypadEnter)) {
            return self.asks(Ask::Keep);
        }
        if which.is_none() {
            return;
        }
        for (key, by) in [(Key::LeftBracket, -1), (Key::RightBracket, 1)] {
            if pressed(key) {
                self.asks(Ask::Step(by));
            }
        }
    }

    /// The side the box that is being drawn is for.
    fn next(&self) -> usize {
        self.scene.sides.iter().position(Option::is_none).unwrap_or(0)
    }

    fn draw(&self, ui: &Ui, over: &Over<'_>) {
        let aspect = over.size[0] / over.size[1].max(1.0);
        let place = |p: Vec3| {
            let at = over.camera.project(p, aspect)?;
            Some([0, 1].map(|i| over.origin[i] + at[i] * over.size[i]))
        };
        let marks = marks::Over::new(over.origin, over.size);
        for (side, ink) in self.scene.sides.iter().zip(SIDES) {
            if let Some(side) = side && let Some([x, y]) = place(side.at) {
                marks.keyed(ui, [x, y - 30.0], &side.name, ink);
            }
        }
        for said in &self.scene.said {
            if let Some([x, y]) = place(said.at) {
                marks.chip(ui, [x + 12.0, y - 12.0], &said.words, if said.warns { theme::WARN } else { t::TEXT });
            }
        }
        if let Some(from) = self.from {
            self.draw_box(ui, over, from);
        }
        self.draw_keys(ui, over);
    }

    fn draw_box(&self, ui: &Ui, over: &Over<'_>, from: [f32; 2]) {
        let a = [0, 1].map(|i| over.origin[i] + from[i] * over.size[i]);
        let b = ui.io().mouse_pos();
        let (low, high) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
        if high[0] - low[0] < CLICK && high[1] - low[1] < CLICK {
            return;
        }
        let ink = match self.way(ui) {
            Way::Away => t::TEXT,
            Way::Fresh | Way::Add => SIDES[self.next()],
        };
        let [r, g, blue, _] = ink;
        let paint = theme::paint();
        let _clip = paint.clip(over.origin, [over.origin[0] + over.size[0], over.origin[1] + over.size[1]]);
        paint.add_rect(low, high, theme::ink([r, g, blue, 0.12])).filled(true).build();
        paint.add_rect(low, high, theme::ink(ink)).thickness(1.5).build();
    }

    fn draw_keys(&self, ui: &Ui, over: &Over<'_>) {
        let key = |cap: &'static str, word: &'static str| StripKey { cap, word, lit: false, colour: None };
        let which = match self.scene.keys {
            Keys::Shown(Some([n, all])) => format!("{n} of {all}"),
            _ => String::new(),
        };
        let groups = match self.scene.keys {
            Keys::Picking => vec![vec![StripKey { cap: "Drag", word: "Roughly over each side", lit: false, colour: Some(SIDES[self.next()]) }]],
            Keys::Added => vec![vec![key("Shift", "Add"), key("Control", "Take away")], vec![key("esc", "Let go")]],
            Keys::Making => vec![vec![key("esc", "Stop")]],
            Keys::Shown(None) => vec![vec![key("enter", "Keep it"), key("esc", "Leave it")]],
            Keys::Shown(Some(_)) => vec![vec![key("[", "Previous"), key("]", "Next")], vec![key("enter", "Keep it"), key("esc", "Go back")]],
        };
        key_strip::draw(ui, over.origin, over.size, (!which.is_empty()).then_some(which.as_str()), &groups);
    }
}

impl ViewportView {
    /// The Join tool's frame. Whether the pointer is its own, which it is on
    /// all of the picture, and whether a box is drawn.
    pub(super) fn join_run(&mut self, ui: &Ui, over: &Over<'_>, free: bool) -> (bool, bool) {
        let join = &mut self.tools.join;
        if !join.on {
            return (false, false);
        }
        let dragging = join.drags(ui, over, free);
        if !dragging {
            join.keys(ui, free);
        }
        join.draw(ui, over);
        (free || dragging, dragging)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_and_return_are_its_own_only_while_they_do_something() {
        let mut join = JoinInput { on: true, ..JoinInput::default() };
        assert!(!join.takes_escape() && !join.has_keys());
        join.holds = true;
        assert!(join.takes_escape() && !join.has_keys(), "a side is there, and nothing to keep");
        join.scene.keys = Keys::Shown(None);
        assert!(join.has_keys());
        join.on = false;
        assert!(!join.takes_escape() && !join.has_keys());
        join.put_away();
        join.on = true;
        join.from = Some([0.5; 2]);
        assert!(join.takes_escape() && join.dragging(), "a box is let go of first");
    }
}
