//! A sound's previews in the browser: the words that stand where the native
//! build's (`ui/tag_preview/sound.rs`) play it.

use dear_imgui_rs::Ui;
use map::TagId;

use crate::App;

/// Why a page plays none.
pub(crate) const NO_SOUND: &str = "Not in the browser: a sound plays in h2studio";

#[derive(Default)]
pub(crate) struct Sound;

impl Sound {
    pub(crate) fn playing(_: &App) -> bool {
        false
    }

    pub(crate) fn stop(_: &mut App) {}

    pub(crate) fn is_cold(&self, _: &App, _: TagId) -> bool {
        false
    }

    pub(crate) fn toggle(&mut self, app: &mut App) {
        app.error(NO_SOUND);
    }

    pub(in crate::ui) fn load(&mut self, _: &mut App, _: TagId, _: bool) {}

    pub(super) fn still(&self, ui: &Ui, _: TagId, _: &App, _: f32, _: bool, _: (&str, [f32; 4])) {
        ui.text_disabled(NO_SOUND);
    }
}
