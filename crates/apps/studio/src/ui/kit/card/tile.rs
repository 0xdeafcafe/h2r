//! A level while the disc is being read: its picture and its name, dark
//! until it is read, with how far it is at its foot.

use dear_imgui_rs::Ui;

use super::{Shown, THUMB, picture};
use crate::theme;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::kit::touch::{cut_to, fill, label, line, text, tight, touch};
use crate::ui::kit::words;

/// Whether a [`LevelTile`]'s level is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LevelState {
    Read,
    /// Being read: how far, when that is known.
    Now(Option<f32>),
    Waiting,
}

impl LevelState {
    pub(crate) fn says(self) -> &'static str {
        match self {
            Self::Read => "Opens it",
            Self::Now(_) => "Being read. It opens when that is done",
            Self::Waiting => "Not read yet",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LevelTile<'a> {
    pub id: &'a str,
    pub name: &'a str,
    /// As it is to be shown in this state. None is a plain dark tile.
    pub picture: Option<Shown>,
    pub state: LevelState,
    /// The arrow keys are on it.
    pub picked: bool,
}

/// Between the picture and the edge, for the tick and for the bar.
const TICK_IN: f32 = 3.0;
const BAR_IN: f32 = 4.0;
const BAR: f32 = 4.0;
const NOW_EDGE: f32 = 2.0;
/// The words start this far under the picture.
const NAME_GAP: f32 = 3.0;

impl LevelTile<'_> {
    pub(crate) const SIZE: [f32; 2] = [size::READY_PICTURE[0], size::READY_PICTURE[1] + NAME_GAP + size::CAPTION_LINE];

    /// Draw it. Whether it was pressed, which only a level that is read
    /// can be.
    pub(crate) fn show(&self, ui: &Ui) -> bool {
        let read = self.state == LevelState::Read;
        let tip = Tip::new(self.name, self.state.says());
        let tip = if read { tip.key(Bound::Own("Return")) } else { tip.only_says() };
        let on = tight(ui, || touch(ui, &label(self.name, self.id), Self::SIZE, &tip));
        let dl = theme::paint();
        let (a, b) = (on.min, [on.max[0], on.min[1] + size::READY_PICTURE[1]]);
        fill(&dl, a, b, THUMB);
        if let Some(shown) = self.picture {
            picture::cover_on(&dl, shown, a, b, [0.5; 2]);
        }
        let lit = read && on.hovered;
        line(&dl, a, b, if lit { t::BUTTON_LINE } else { t::LINE });
        match self.state {
            LevelState::Read => {
                let side = size::READY_TICK;
                icon::draw_at(ui, Icon::Done, [b[0] - TICK_IN - side, b[1] - TICK_IN - side], side, 1.0);
            }
            LevelState::Now(part) => {
                for n in 0..NOW_EDGE as usize {
                    let out = n as f32;
                    line(&dl, [a[0] - out, a[1] - out], [b[0] + out, b[1] + out], t::ACCENT);
                }
                let foot = b[1] - BAR_IN;
                crate::ui::kit::feedback::progress_at(ui, [a[0] + BAR_IN, foot - BAR], [b[0] - BAR_IN, foot], part);
            }
            LevelState::Waiting => {}
        }
        if self.picked {
            line(&dl, [a[0] - NOW_EDGE, a[1] - NOW_EDGE], [b[0] + NOW_EDGE, b[1] + NOW_EDGE], t::LINK);
        }
        let room = Self::SIZE[0];
        let top = b[1] + NAME_GAP;
        let (ink, bold) = match self.state {
            LevelState::Read if on.hovered => (t::LINK, false),
            LevelState::Read => (t::TEXT, false),
            LevelState::Now(_) => (t::TEXT, true),
            LevelState::Waiting => (t::DIM, false),
        };
        let _face = if bold { words::push_bold(ui) } else { words::push_caption(ui) };
        let _size = ui.push_font_with_size(None, theme::CAPTION_SIZE);
        let shown = words::fit(ui, self.name, room);
        cut_to(self.name, &shown);
        let w = text(ui, &dl, a[0], top, size::CAPTION_LINE, room, ink, &shown);
        if lit {
            let under = top + size::CAPTION_LINE - 1.0;
            fill(&dl, [a[0], under], [a[0] + w, under + 1.0], t::LINK);
        }
        on.ring(ui, &dl, false);
        read && on.clicked
    }
}

/// `rgba` with its colour gone and most of its light: a level that is not
/// read yet.
pub(crate) fn unlit(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|p| {
            let grey = 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
            let dark = (grey * 0.34) as u8;
            [dark, dark, dark, p[3]]
        })
        .collect()
}

#[test]
fn a_picture_not_read_yet_is_grey_and_dark() {
    assert_eq!(unlit(&[255, 255, 255, 255, 200, 0, 0, 128]), [86, 86, 86, 255, 20, 20, 20, 128]);
}
