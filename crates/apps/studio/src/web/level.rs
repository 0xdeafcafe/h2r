//! The open level in the browser's window: the level itself ([`Level`])
//! and the screens that show it ([`Screens`]), over the browser build's
//! own `app` and `ui` (docs/apps/studio-web/viewport-desk.md, "The
//! shell"). `web/no_level.rs` is the same names without them, for the host
//! tests of the page's logic.

use dear_imgui_rs::Ui;
use h2_web::scenario::Session;
use scenario_edit::{SaveJob, Saved};

use super::shell::Tone;
use crate::app::shell::LinkPage;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::Studio;
use crate::ui::frame::Rect;

pub use crate::viewport::Gpu;

/// The level that is open, and its edits.
pub struct Level {
    app: App,
    /// How much of the level's log the window's has.
    told: u64,
    /// What the disc worker is writing.
    saving: Option<SaveJob>,
}

impl Level {
    pub fn on(session: Session) -> Self {
        let mut app = App::new();
        app.open_level(session);
        Self { app, told: 0, saving: None }
    }

    pub fn session(&self) -> &Session {
        &self.app.session
    }

    /// What a copy named `name` changes, with the tag document's `tags`
    /// (`SaveJob::carried`). [`Self::saved`] once it is written.
    pub fn save(&mut self, name: &str, tags: Vec<(u32, Vec<u8>)>) -> Result<Vec<u8>, String> {
        let session = &mut self.app.session;
        session.set_tag_patches(tags).map_err(|e| e.to_string())?;
        let job = session.file_save(name).map_err(|e| e.to_string())?;
        let changes = job.carried().map_err(|e| e.to_string())?;
        self.saving = Some(job);
        Ok(changes)
    }

    /// The copy was written, `bytes` long.
    pub fn saved(&mut self, bytes: u64) {
        if let Some(job) = self.saving.take() {
            self.app.session.landed(&job, &Saved::File(bytes));
        }
    }

    /// Whether it has edits no copy has.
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
        // It is refused only while no level is open.
        let _ = self.app.open_world();
    }

    /// Bring the list of keys to the front.
    pub fn show_keys(&mut self) {
        self.app.open_tool_page(LinkPage::Shortcuts);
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
