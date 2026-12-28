//! A picture that is looked round: a material on a ball, an effect in a
//! room. A drag turns it and the wheel goes nearer; with the keyboard on it
//! the arrows turn, and + and - go nearer and further. A controller flies it
//! ([`super::pad`]). The screen that shows one keeps where it is looked at
//! from and draws the picture again; the stage says what was asked
//! ([`StageHit`]).

use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui, sys};

use super::feedback;
use super::icon::{self, Icon};
use super::pad::{self, Does};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, label, line, text, touch};
use crate::theme;

/// How far a press goes before it is a drag, in points.
const SLOP: f32 = 3.0;
/// A turn for each point of a drag, and for each press of an arrow.
const TURN: f32 = 0.01;
const ARROW: f32 = 0.1;
/// How much nearer a step of the wheel, or a key, goes.
const STEP: f32 = 1.12;
/// What a controller's stick does in a second, full over: goes so many times
/// nearer (as a power of e), and slides by this share of the picture's
/// height.
const AHEAD: f32 = 1.5;
const SLIDE: f32 = 0.8;
/// The strip a build under way sweeps along the foot.
const WORK_H: f32 = feedback::PROGRESS_HEIGHT;

/// Something drawn over the picture. Places are 0 to 1 from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Over {
    Line { from: [f32; 2], to: [f32; 2], ink: [f32; 4] },
    /// A picture on a flat face, by its corners from the top left round.
    Face { picture: TextureId, corners: [[f32; 2]; 4], ink: [f32; 4] },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Stage<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// The picture, or while there is none the icon and [`Stage::words`].
    pub picture: Option<TextureId>,
    pub icon: Icon,
    /// Why there is no picture, or what is being made; over a picture, a
    /// line at its foot.
    pub words: &'a str,
    /// Work is under way on the next picture.
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct StageHit {
    /// Turned by this much, round and up, in radians.
    pub turn: [f32; 2],
    /// The part of [`StageHit::turn`] a controller asked for, for a screen
    /// that takes the drag itself.
    pub flown: [f32; 2],
    /// Slid by this much, as a drag of so many points would.
    pub slid: [f32; 2],
    /// A controller asked for what [`Does::picked`] says.
    pub picked: bool,
    /// How much nearer: over 1 is nearer, 1 is as it was.
    pub nearer: f32,
    /// Where it was clicked, 0 to 1 from the top left.
    pub at: Option<[f32; 2]>,
    pub touch: Touch,
}

impl StageHit {
    /// It is looked at from somewhere else.
    pub(crate) fn moved(&self) -> bool {
        self.turn != [0.0; 2] || self.slid != [0.0; 2] || self.nearer != 1.0
    }
}

/// What a controller alone asks of the picture `id` between `min` and `max`:
/// for one whose mouse and keys a handle over it has.
pub(crate) fn flown(ui: &Ui, id: &str, [min, max]: [[f32; 2]; 2], does: Does) -> StageHit {
    let fly = pad::fly(ui, id, [min, max], does);
    // The eye goes right: what it sees goes left.
    let slide = if does.slides { fly.step * SLIDE * (max[1] - min[1]) } else { 0.0 };
    StageHit {
        turn: fly.look,
        flown: fly.look,
        slid: [-fly.go[0] * slide, fly.go[1] * slide],
        nearer: (fly.go[2] * fly.step * AHEAD).exp(),
        picked: fly.picked,
        ..StageHit::default()
    }
}

fn paint_over(ui: &Ui, on: &Touch, over: &[Over]) {
    if over.is_empty() {
        return;
    }
    let dl = theme::paint();
    let _in = dl.clip(on.min, on.max);
    let at = |p: [f32; 2]| [0, 1].map(|i| on.min[i] + p[i] * (on.max[i] - on.min[i]));
    for part in over {
        match part {
            Over::Line { from, to, ink } => dl.add_line(at(*from), at(*to), theme::value_ink(*ink)).build(),
            Over::Face { picture, corners, ink } => {
                let [a, b, c, d] = corners.map(at);
                ui.get_window_draw_list().add_image_quad(*picture, a, b, c, d, [0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], theme::value_ink(*ink));
            }
        }
    }
}

impl Stage<'_> {
    pub(crate) fn show(&self, ui: &Ui, size: [f32; 2]) -> StageHit {
        self.show_with(ui, size, &[])
    }

    /// The same, with `over` drawn over the picture.
    pub(crate) fn show_with(&self, ui: &Ui, size: [f32; 2], over: &[Over]) -> StageHit {
        self.show_as(ui, size, over, Some(Does { slides: false, picked: Some("Shows it whole") }))
    }

    /// The same, with what a controller does to it; `None` for a picture it
    /// has nothing to do with. A screen that says it slides answers
    /// [`StageHit::slid`], and each answers [`StageHit::picked`].
    pub(crate) fn show_as(&self, ui: &Ui, size: [f32; 2], over: &[Over], does: Option<Does>) -> StageHit {
        self.paint(ui, size, over, [[0.0; 2], [1.0; 2]], does)
    }

    /// One part of the picture, by its corners: one eye of two that stand
    /// side by side. A controller has nothing to do with it.
    pub(crate) fn show_part(&self, ui: &Ui, size: [f32; 2], over: &[Over], part: [[f32; 2]; 2]) -> StageHit {
        self.paint(ui, size, over, part, None)
    }

    fn paint(&self, ui: &Ui, size: [f32; 2], over: &[Over], [from, to]: [[f32; 2]; 2], does: Option<Does>) -> StageHit {
        let on = touch(ui, &label("", self.id), size, &self.tip);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if self.picture.is_some() { theme::STAGE } else { t::WELL });
        match self.picture {
            Some(tex) => ui.get_window_draw_list().add_image(tex, on.min, on.max, from, to, theme::value_ink(theme::IMAGE)),
            None => self.nothing(ui, &on),
        }
        paint_over(ui, &on, over);
        if self.picture.is_some() && !self.words.is_empty() && size[1] >= size::CHIP {
            let a = [on.min[0], on.max[1] - size::CHIP];
            super::touch::plate(&dl, a, on.max);
            text(ui, &dl, a[0] + space::EDGE, a[1], size::CHIP, size[0] - 2.0 * space::EDGE, t::TEXT, self.words);
        }
        if self.busy {
            ui.set_cursor_screen_pos([on.min[0], on.max[1] - WORK_H]);
            feedback::progress(ui, size[0], None);
            ui.set_cursor_screen_pos([on.min[0], on.max[1]]);
        }
        line(&dl, on.min, on.max, t::LINE);
        on.ring(ui, &dl, false);
        let hit = self.answer(ui, on);
        let Some(does) = does else { return hit };
        let pad = flown(ui, self.id, [on.min, on.max], does);
        StageHit { turn: [0, 1].map(|i| hit.turn[i] + pad.turn[i]), nearer: hit.nearer * pad.nearer, at: hit.at, touch: hit.touch, ..pad }
    }

    fn nothing(&self, ui: &Ui, on: &Touch) {
        const SIDE: f32 = 24.0;
        let dl = theme::paint();
        let room = on.max[0] - on.min[0] - 2.0 * space::EDGE;
        let words = crate::ui::kit::words::fit(ui, self.words, room);
        let mid = [0, 1].map(|i| (on.min[i] + on.max[i]) * 0.5);
        icon::draw_at(ui, self.icon, [(mid[0] - SIDE * 0.5).floor(), (mid[1] - SIDE).floor()], SIDE, 0.6);
        let x = (mid[0] - ui.calc_text_size(&words)[0] * 0.5).floor();
        text(ui, &dl, x, mid[1] + space::ICON, size::ROW, room, t::DIM, &words);
    }

    fn answer(&self, ui: &Ui, on: Touch) -> StageHit {
        let mut hit = StageHit { nearer: 1.0, touch: on, ..StageHit::default() };
        if crate::ui::kit::touch::posed().is_some() {
            return hit;
        }
        if on.held && ui.is_mouse_dragging_with_threshold(MouseButton::Left, SLOP) {
            hit.turn = ui.io().mouse_delta().map(|d| d * TURN);
            ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
        }
        if on.clicked && on.hovered && ui.is_mouse_released(MouseButton::Left) {
            // SAFETY: reads the UI thread's own input state.
            let far = unsafe { (*sys::igGetIO_Nil()).MouseDragMaxDistanceSqr[MouseButton::Left as usize] };
            if far < SLOP * SLOP {
                let p = ui.io().mouse_pos();
                hit.at = Some([0, 1].map(|i| (p[i] - on.min[i]) / (on.max[i] - on.min[i]).max(1.0)));
            }
        }
        if on.hovered {
            // SAFETY: names the wheel's owner on the UI thread's context, so
            // the pane round the stage does not scroll as well.
            unsafe { sys::igSetKeyOwner(sys::ImGuiKey_MouseWheelY as sys::ImGuiKey, on.id, 0) };
            hit.nearer = STEP.powf(ui.io().mouse_wheel());
        }
        for (key, by) in [(Key::LeftArrow, [-ARROW, 0.0]), (Key::RightArrow, [ARROW, 0.0]), (Key::UpArrow, [0.0, -ARROW]), (Key::DownArrow, [0.0, ARROW])] {
            if on.key(ui, key) {
                hit.turn = by;
            }
        }
        for (keys, by) in [([Key::Equal, Key::KeypadAdd], STEP), ([Key::Minus, Key::KeypadSubtract], STEP.recip())] {
            if keys.iter().any(|k| on.key(ui, *k)) {
                hit.nearer = by;
            }
        }
        hit
    }
}
