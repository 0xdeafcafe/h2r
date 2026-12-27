//! `web/level.rs` where the browser build's `app` and `ui` are not
//! compiled: the native build has its own by those names, and a test of
//! the web build alone has neither. The level is read and kept, and no
//! frame draws it.

use std::marker::PhantomData;

use dear_imgui_rs::Ui;
use h2_web::scenario::Session;
use scenario_edit::{SaveJob, Saved};

use super::shell::Tone;

/// The GPU, which nothing here uses.
pub struct Gpu<'a>(PhantomData<&'a ()>);

/// The level that is open.
pub struct Level {
    session: Session,
    saving: Option<SaveJob>,
}

impl Level {
    pub fn on(session: Session) -> Self {
        Self { session, saving: None }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn save(&mut self, name: &str, tags: Vec<(u32, Vec<u8>)>) -> Result<Vec<u8>, String> {
        self.session.set_tag_patches(tags).map_err(|e| e.to_string())?;
        let job = self.session.file_save(name).map_err(|e| e.to_string())?;
        let changes = job.carried().map_err(|e| e.to_string())?;
        self.saving = Some(job);
        Ok(changes)
    }

    pub fn saved(&mut self, bytes: u64) {
        if let Some(job) = self.saving.take() {
            self.session.landed(&job, &Saved::File(bytes));
        }
    }

    pub fn edited(&self) -> bool {
        self.session.is_dirty()
    }

    pub fn can_undo(&self) -> bool {
        self.session.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.session.can_redo()
    }

    pub fn undo(&mut self) {
        self.session.undo();
    }

    pub fn redo(&mut self) {
        self.session.redo();
    }

    pub fn show(&mut self) {}

    pub fn show_keys(&mut self) {}

    pub fn news(&mut self) -> Vec<(Tone, String)> {
        Vec::new()
    }
}

/// The screens of a level: none.
pub struct Screens;

impl Screens {
    pub fn new() -> Self {
        Self
    }

    pub fn frame(&mut self, _ui: &Ui, _gpu: &mut Gpu<'_>, _level: &mut Level, _pos: [f32; 2], _size: [f32; 2]) {}

    pub fn window_menu(&mut self, _ui: &Ui, _level: &mut Level) {}

    pub fn close(&mut self, _gpu: &mut Gpu<'_>) {}
}
