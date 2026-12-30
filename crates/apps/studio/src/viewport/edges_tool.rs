//! The edges a slice left open, on the picture (docs/apps/studio/
//! whole-levels.md, "Open edges"): a gold line along each of what is
//! selected, and what would bridge or fill one while that is tried. Return
//! keeps it, Escape puts it back and Tab tries the next.

use dear_imgui_rs::{Key, Ui};
use scenario_edit::geometry::{Vec3, add, cross, dot, normalize, scale, sub};

use super::desk::Desk;
use super::stage::Stage;
use super::world_marks::Marks;
use super::{Over, ViewportView};
use crate::app::standing::edges::{Joining, Opening};
use crate::ui::kit::key_strip::{self, StripKey};

/// An open edge, and the one that is tried or under the pointer in the pane.
pub(crate) const EDGE: [f32; 4] = [0.94, 0.78, 0.38, 1.0];
const HOT: [f32; 4] = [0.96, 0.64, 0.25, 1.0];
/// A new face, by how much light is on it.
const FACE: [f32; 3] = [0.34, 0.6, 0.88];
const FACE_ALPHA: f32 = 0.8;
const LIGHT: Vec3 = [0.36, 0.48, 0.8];
/// How far a line is before the faces it runs along.
const LIFT: f32 = 0.03;

/// What a key asks of what is tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    Keep,
    Back,
    Next,
}

#[derive(Debug, Default)]
pub(crate) struct EdgesInput {
    /// The pane's own choice: the lines are not in the picture.
    pub(crate) hidden: bool,
    /// The edge whose row the pointer is on.
    pub(crate) hot: Option<usize>,
    trying: bool,
    ask: Option<Ask>,
}

impl EdgesInput {
    /// Something is tried, which Escape puts back.
    pub(crate) fn is_trying(&self) -> bool {
        self.trying
    }

    pub(crate) fn asked(&mut self) -> Option<Ask> {
        self.ask.take()
    }

    pub(super) fn world(&self, desk: &Desk<'_>, marks: &mut Marks) {
        let Some(s) = desk.session.selected_stood() else { return };
        let eye = desk.session.camera().eye();
        let nearer = |p: Vec3| add(p, scale(normalize(sub(eye, p)), LIFT));
        let joining = desk.standing.joining();
        let openings = desk.standing.openings(s.id).unwrap_or_default();
        for o in openings.iter().filter(|o| !self.hidden || is_tried(o, joining)) {
            let hot = self.hot == Some(o.line) || is_tried(o, joining);
            let (ink, wide) = if hot { (HOT, 4.0) } else { (EDGE, 2.5) };
            for [a, b] in o.at.segments() {
                marks.line(nearer(a), nearer(b), ink, wide);
            }
        }
        ghost(marks, joining.iter().flat_map(|j| &j.faces).map(|face| face.points()));
    }
}

/// Faces that are shown before they are kept.
pub(super) fn ghost(marks: &mut Marks, faces: impl Iterator<Item = [Vec3; 3]>) {
    for [a, b, c] in faces {
        let up = normalize(cross(sub(b, a), sub(c, a)));
        let lit = 0.55 + 0.45 * dot(up, LIGHT).abs();
        let [r, g, blue] = FACE.map(|v| v * lit);
        marks.tri(a, b, c, [r, g, blue, FACE_ALPHA]);
    }
}

fn is_tried(o: &Opening, joining: Option<&Joining>) -> bool {
    joining.is_some_and(|j| j.from.1 == o.line)
}

impl ViewportView {
    /// The keys of what is tried, and what they are along the picture's foot.
    pub(super) fn edges_run(&mut self, ui: &Ui, stage: &dyn Stage, over: &Over<'_>) {
        let edges = &mut self.tools.edges;
        let desk = stage.desk();
        let Some(joining) = desk.standing.joining() else {
            edges.trying = false;
            return;
        };
        let title = joining.name();
        // The press that began it is not for it.
        let is_new = !std::mem::replace(&mut edges.trying, true);
        let key = |cap: &'static str, word: &'static str| StripKey { cap, word, lit: false, colour: None };
        let groups = [vec![key("enter", "Keep it"), key("esc", "Put it back")], vec![key("tab", "Next edge")]];
        key_strip::draw(ui, over.origin, over.size, Some(title), &groups);
        if is_new || ui.io().want_text_input() || ui.is_any_item_active() {
            return;
        }
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        // A button of the pane has Return while it has the keys.
        let own = !ui.is_any_item_focused() || ui.is_window_focused();
        edges.ask = if pressed(Key::Escape) {
            Some(Ask::Back)
        } else if own && (pressed(Key::Enter) || pressed(Key::KeypadEnter)) {
            Some(Ask::Keep)
        } else if pressed(Key::Tab) {
            Some(Ask::Next)
        } else {
            edges.ask
        };
    }
}
