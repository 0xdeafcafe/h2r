//! Notices from the game, placed over the viewport by the feedback part.

use std::time::Instant;

use dear_imgui_rs::Ui;

use crate::play::Play;
use crate::ui::kit::feedback::{self, Level};

pub(super) fn draw(ui: &Ui, play: &Play, rect: [f32; 4]) {
    feedback::picture_toasts(
        ui,
        rect,
        play.toasts(Instant::now())
            .map(|(words, problem)| (words, if problem { Level::Error } else { Level::Done })),
    );
}
