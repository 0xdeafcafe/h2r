//! How a picture lies on what wears it, drawn over the picture: the lines
//! round its faces, the face that is picked, and how far each stretches it
//! (docs/apps/studio/component-kit.md, "What a picture lies on"). The
//! reading is `bitmap_edit::unwrap`'s; the page gives this part the lines,
//! in the picture's pixels, puts [`Unwrapped::marks`] on its
//! [`super::easel::Easel`], and keeps the [`Ways`] the row of [`tools`]
//! switches.

use bitmap_edit::unwrap::{Line, Look};
use dear_imgui_rs::{TextureId, Ui};

use super::bar;
use super::button::Tool;
use super::easel::{Corners, Mark, Tinted};
use super::icon::Icon;
use super::tips::Bound;
use super::tokens as t;
use crate::theme;

/// What is shown of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ways {
    pub look: Look,
    /// The lines are drawn, round every face or round each piece.
    pub lines: bool,
    pub every: bool,
    /// A press picks a face, and the whole piece it is in with `whole`.
    pub picks: bool,
    pub whole: bool,
}

impl Default for Ways {
    fn default() -> Self {
        Self { look: Look::Own, lines: true, every: false, picks: false, whole: false }
    }
}

/// How a picture lies, with every place in its pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Unwrapped<'a> {
    pub size: [u32; 2],
    /// The lines round every face, and round each piece.
    pub faces: &'a [Line],
    pub pieces: &'a [Line],
    /// Each face in the colour of how far it stretches the picture.
    pub stretched: &'a [Tinted],
    /// The squares, for [`Look::Checker`].
    pub checker: Option<TextureId>,
    /// The lines round what is picked, and round what the pointer is on
    /// here or on the model.
    pub picked: &'a [Line],
    pub lit: &'a [Line],
    /// The same as faces, each with a tint.
    pub picked_faces: &'a [Corners],
    pub lit_faces: &'a [Corners],
    /// What else lies where the picked faces do, and the lines round it.
    pub shares: &'a [Corners],
    pub shares_round: &'a [Line],
}

impl<'a> Unwrapped<'a> {
    /// What goes over the picture, what is picked last.
    pub(crate) fn marks(&self, ways: &Ways) -> Vec<Mark<'a>> {
        let mut out = Vec::new();
        match ways.look {
            Look::Own => {}
            Look::Checker => {
                let [w, h] = self.size.map(|v| v as f32);
                let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
                out.extend(self.checker.map(|picture| Mark::Face { picture, corners, ink: theme::IMAGE }));
            }
            Look::Stretch => out.push(Mark::Tints(self.stretched)),
        }
        let half = theme::faded(t::MESH_FACE, 0.5);
        for (faces, ink) in [(self.shares, half), (self.picked_faces, t::MESH_FACE), (self.lit_faces, t::MESH_UNDER)] {
            if !faces.is_empty() {
                out.push(Mark::Wash { faces, ink });
            }
        }
        if ways.lines {
            let lines = if ways.every { self.faces } else { self.pieces };
            out.push(Mark::Wires { lines, ink: t::MESH_EDGE });
        }
        for (lines, ink, dashed) in [(self.shares_round, t::MARK, true), (self.picked, t::MARK, false), (self.lit, t::KEYFRAME, false)] {
            if !lines.is_empty() {
                out.push(Mark::Rim { lines, ink, dashed });
            }
        }
        out
    }
}

fn tool(ui: &Ui, id: &str, icon: Icon, name: &str, does: &str, on: bool, off: Option<&str>) -> bool {
    Tool::new(id, icon, name, does).key(Bound::None).switch(on).off(off).show(ui)
}

/// The switches of what is seen of it, on a bar. What comes next goes after
/// a gap.
pub(crate) fn tools(ui: &Ui, ways: &mut Ways, off: Option<&str>) {
    let tool = |id, icon, name, does, on| tool(ui, id, icon, name, does, on, off);
    if tool("lies-lines", Icon::Mesh, "Outline", "The lines of its faces, over the picture", ways.lines) {
        ways.lines ^= true;
    }
    bar::next(ui);
    if tool("lies-every", Icon::Face, "Every face", "A line round every face. Off, round each piece that hangs together", ways.every) {
        ways.every ^= true;
        ways.lines |= ways.every;
    }
    bar::gap(ui);
    for (id, icon, name, does, look) in [
        ("lies-checker", Icon::Grid, "Squares", "Squares in the picture's place. Where they are not square it is pulled out of shape", Look::Checker),
        ("lies-stretch", Icon::Scale, "Stretch", "Colours each face: red has wider pixels than usual here, blue has narrower ones", Look::Stretch),
    ] {
        if tool(id, icon, name, does, ways.look == look) {
            ways.look = if ways.look == look { Look::Own } else { look };
        }
        if look == Look::Checker {
            bar::next(ui);
        }
    }
}

/// The switches of what a press does, beside [`tools`]. Not for a page where
/// a press picks a face anyway.
pub(crate) fn pick_tools(ui: &Ui, ways: &mut Ways, off: Option<&str>) {
    let tool = |id, icon, name, does, on| tool(ui, id, icon, name, does, on, off);
    if tool("lies-pick", Icon::Select, "Pick faces", "A press on the picture or on the model picks the face there, and shows it on both. Again goes to the next one there", ways.picks) {
        ways.picks ^= true;
    }
    bar::next(ui);
    if tool("lies-whole", Icon::Volume, "The whole piece", "Shows everything that hangs together with the face", ways.whole) {
        ways.whole ^= true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static FACES: [Line; 3] = [[[0.0, 0.0], [8.0, 0.0]], [[8.0, 0.0], [8.0, 8.0]], [[8.0, 8.0], [0.0, 0.0]]];

    fn laid(checker: Option<TextureId>) -> Unwrapped<'static> {
        Unwrapped { size: [8, 4], faces: &FACES, pieces: &FACES[..2], stretched: &[([[0.0; 2]; 3], [200, 0, 0])], checker, picked: &FACES[..1], lit: &FACES[1..2], ..Unwrapped::default() }
    }

    #[test]
    fn what_is_picked_is_over_the_lines_and_the_lines_over_the_look() {
        let marks = laid(None).marks(&Ways::default());
        assert!(matches!(marks[0], Mark::Wires { lines, .. } if lines.len() == 2));
        assert_eq!(marks[1..], [Mark::Rim { lines: &FACES[..1], ink: t::MARK, dashed: false }, Mark::Rim { lines: &FACES[1..2], ink: t::KEYFRAME, dashed: false }]);

        let every = Ways { every: true, look: Look::Stretch, ..Ways::default() };
        let marks = laid(None).marks(&every);
        assert!(matches!(marks[..2], [Mark::Tints(_), Mark::Wires { lines, .. }] if lines.len() == 3));

        let bare = Ways { lines: false, look: Look::Checker, ..Ways::default() };
        assert_eq!(laid(None).marks(&bare).len(), 2, "squares that are not there yet are not drawn");
        let marks = laid(Some(TextureId::new(3))).marks(&bare);
        assert!(matches!(marks[0], Mark::Face { corners, .. } if corners[2] == [8.0, 4.0]));
    }
}
