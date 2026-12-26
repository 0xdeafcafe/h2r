//! The open level in the browser's window: the level itself ([`Level`])
//! and the screens that show it ([`Screens`]), over the browser build's
//! own `app` and `ui` (docs/apps/studio-web/viewport-desk.md, "The
//! shell"). `web/no_level.rs` is the same names without them, for the host
//! tests of the page's logic.

use dear_imgui_rs::Ui;
use h2_web::scenario::Session;

use super::shell::Tone;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::Studio;
use crate::ui::frame::Rect;

pub use crate::viewport::Gpu;

/// The level that is open, and its edits. They stay in the page: the saved
/// copy has the tag document's patches only.
pub struct Level {
    app: App,
    /// How much of the level's log the window's has.
    told: u64,
}

impl Level {
    pub fn on(session: Session) -> Self {
        Self { app: App::on(session), told: 0 }
    }

    pub fn session(&self) -> &Session {
        &self.app.session
    }

    /// Whether it has edits the browser cannot save.
    pub fn edited(&self) -> bool {
        self.app.session.is_dirty()
    }

    pub fn can_undo(&self) -> bool {
        self.app.session.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.app.session.can_redo()
    }

    pub fn undo(&mut self) {
        self.app.dispatch(Action::Undo);
    }

    pub fn redo(&mut self) {
        self.app.dispatch(Action::Redo);
    }

    /// Bring the level's own page to the front.
    pub fn show(&mut self) {
        self.app.show_page(Page::World);
    }

    /// Bring the list of keys to the front.
    pub fn show_keys(&mut self) {
        self.app.show_page(Page::Link(LinkPage::Shortcuts));
    }

    /// What was logged since it was last asked, for the window's log.
    pub fn news(&mut self) -> Vec<(Tone, String)> {
        let (now, lines) = self.app.log_since(self.told);
        let news = lines
            .iter()
            .filter(|l| !l.debug)
            .map(|l| (if l.status.is_error() { Tone::Bad } else { Tone::Info }, l.status.text().to_owned()))
            .collect();
        self.told = now;
        news
    }
}

/// The screens of a level: the viewport with its camera's and tools'
/// state, which outlives a level.
pub struct Screens {
    studio: Studio,
}

impl Screens {
    pub fn new() -> Self {
        Self { studio: Studio::new() }
    }

    /// One frame of `level` over the window from `pos`, `size` big.
    pub fn frame(&mut self, ui: &Ui, gpu: &mut Gpu<'_>, level: &mut Level, pos: [f32; 2], size: [f32; 2]) {
        self.studio.frame(ui, &mut level.app, gpu, Rect::new(pos[0], pos[1], size[0], size[1]));
    }

    /// The rows of the Window menu: the panes round `level`, ticked while
    /// they show, and all of them back where they start.
    pub fn window_menu(&mut self, ui: &Ui, level: &mut Level) {
        for (id, words, shown) in self.studio.panes(&level.app) {
            if theme::MenuEntry::new(words).checked(shown).show(ui) {
                self.studio.pick_pane(id);
            }
        }
        ui.separator();
        if theme::MenuEntry::new("Reset the panes").show(ui) {
            level.app.frame.panes.reset();
        }
    }

    /// No level is open: what its picture held goes.
    pub fn close(&mut self, gpu: &mut Gpu<'_>) {
        self.studio.picture.close(gpu);
    }
}
