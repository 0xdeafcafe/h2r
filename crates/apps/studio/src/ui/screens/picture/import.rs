//! Inspect a file in Make or New picture. Only Keep writes the pixels.
use dear_imgui_rs::Key;

use super::bring::{self, For};
use super::staged::Preview;
use crate::app::App;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::screens::model::free;
use crate::ui::screens::parts::{button, fact, says, words_in};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(in crate::ui::screens) struct Import {
    preview: Preview,
    why: Option<String>,
    revision: Option<u64>,
}

impl Import {
    pub(in crate::ui::screens) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.preview.tools(cx);
    }

    fn keep(&mut self, app: &mut App) -> bool {
        self.why = app.keep_staged_picture().err();
        self.why.is_none()
    }

    fn key(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        let ui = cx.ui;
        let io = ui.io();
        cx.focused && free(ui) && !ui.is_any_item_active()
            && !io.key_super() && !io.key_ctrl() && !io.key_shift() && !io.key_alt()
            && ui.is_key_pressed_with_repeat(Key::K, false)
            && cx.app.staged_target().is_ok() && self.keep(cx.app)
    }

    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        if self.key(cx) {
            return true;
        }
        if self.preview.draw(cx) && cx.studio.dialogs
            && let Some(path) = bring::ask(cx.app, For::New)
        {
            self.why = cx.app.stage_picture(&path).err();
        }
        false
    }

    pub(in crate::ui::screens) fn rows(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        if self.key(cx) {
            return true;
        }
        let (ui, app) = (cx.ui, &mut *cx.app);
        let revision = app.new_asset.staged.as_ref().map(|file| file.revision);
        if self.revision != revision {
            self.why = None;
            self.revision = revision;
        }
        if let Some(why) = &self.why {
            says(ui, Level::Error, why);
        }
        if let Some(file) = &app.new_asset.staged {
            let alpha = if file.alpha { "Transparent pixels" } else { "Opaque" };
            fact(ui, "staged-alpha", "Alpha", "Whether the file has any transparency", alpha);
        }
        super::start::fields(ui, app);
        let target = app.staged_target();
        match &target {
            Err(why) if revision.is_some() => says(ui, Level::Warning, why),
            Ok(tag) => {
                words_in(ui, tag);
                says(ui, Level::Done, "Name available. The package can take this picture.");
            }
            _ => {}
        }
        let keep = Button::new("staged-keep", "Keep and open", "Save this picture in the package and open it for painting (K)")
            .tone(Tone::Primary)
            .off(target.as_ref().err().map(String::as_str));
        button(ui, keep) && self.keep(app)
    }
}
