//! What the splash says (`h2studio`'s `splash_window`): the file being
//! opened, then what is under way. It is drawn by the kit.

use dear_imgui_rs::{Condition, Context, FontId, StyleVar, Ui, WindowFlags};

use crate::ui::kit::anchored::Anchor;
use crate::ui::kit::anchored::Host;
use crate::ui::kit::anchored::anchored_window;
use super::kit::art::Art;
use super::kit::splash::Splash;
use super::map_list::MapListUi;
use crate::app::App;
use crate::theme;
use crate::viewport::Gpu;

pub const SIZE: [f32; 2] = super::kit::splash::SIZE;

/// The splash of one window: its context's light face, and its picture on
/// its renderer.
pub struct SplashUi {
    /// The file opened before anything is looked at.
    pub opening: Option<String>,
    light: FontId,
    pictures: MapListUi,
    version: String,
}

impl SplashUi {
    /// Set `ctx` up, the window's own, made current.
    pub fn new(ctx: &mut Context, opening: Option<String>) -> Self {
        crate::game_window_context(ctx);
        Self {
            opening,
            light: theme::load_light_font(ctx),
            pictures: MapListUi::default(),
            version: format!("{}   {}", env!("CARGO_PKG_VERSION"), ::app::BuildInfo::baked().sha),
        }
    }

    /// One frame of it, filling its window.
    pub fn frame(&mut self, ui: &Ui, app: &App, gpu: &mut Gpu<'_>) {
        let picture = Art::Splash.pixels().and_then(|p| Some((self.pictures.picture(gpu, "splash", p)?, [p.width, p.height])));
        let (step, done) = self.step(app);
        let splash = Splash { picture, light: Some(self.light), step: &step, done, version: &self.version };
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
        let _line = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
        let size = ui.io().display_size();
        let flags = WindowFlags::NO_DECORATION | WindowFlags::NO_MOVE | WindowFlags::NO_SAVED_SETTINGS;
        anchored_window(ui, "##splash", Host { pos: [0.0; 2], size }, Anchor::TopLeft, [0.0; 2], flags)
            .size(size, Condition::Always)
            .build(|| splash.show(ui));
    }

    /// What is under way, and how far it is.
    fn step(&self, app: &App) -> (String, Option<f32>) {
        if let Some(file) = &self.opening {
            return (format!("Opening {file}"), None);
        }
        let Some(task) = app.activity().into_iter().next() else {
            return ("Looking in the disc folder".to_owned(), None);
        };
        let far = task.amount.text();
        let step = if far.is_empty() { task.name } else { format!("{}: {far}", task.name) };
        (step, task.amount.share())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_opened_and_then_what_is_looked_at() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut ctx = Context::create();
        let mut splash = SplashUi::new(&mut ctx, Some("halo2.iso".into()));
        let app = App::new();
        assert_eq!(splash.step(&app), ("Opening halo2.iso".to_owned(), None));
        splash.opening = None;
        assert_eq!(splash.step(&app).0, "Looking in the disc folder");
    }
}
