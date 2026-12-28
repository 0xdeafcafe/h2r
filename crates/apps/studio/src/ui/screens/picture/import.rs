//! Inspect a file in Make or New picture. Only Keep writes the pixels.
use std::collections::BTreeSet;

use dear_imgui_rs::Key;

use super::bring::{self, For};
use super::staged::{Preview, ZOOM_FIELD};
use crate::app::App;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, feedback, pane, words};
use crate::ui::screens::model::free;
use crate::ui::screens::parts::facts::{band, fact};
use crate::ui::screens::parts::{button, says};
use crate::ui::shell::Cx;

/// Zoom out, percentage, zoom in and fit, with a gap between controls.
pub(in crate::ui::screens) const ZOOM_WIDTH: f32 = ZOOM_FIELD + 3.0 * (size::TOOL + bar::NEXT);

#[derive(Default)]
pub(in crate::ui::screens) struct Import {
    preview: Preview,
    folded: BTreeSet<&'static str>,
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
        let details = band(ui, &mut self.folded, "staged-details", "New picture", "");
        if details {
            super::start::fields(ui, app);
        }
        let Some(file) = &app.new_asset.staged else { return false };
        let target = app.staged_target();
        if details && let Ok(tag) = &target {
            fact(ui, "staged-tag", "Tag", "Where the picture will be saved", tag);
        }
        if band(ui, &mut self.folded, "staged-source", "Source", "") {
            let [w, h] = [file.width, file.height].map(|n| words::thousands(n as usize));
            fact(ui, "staged-file", "File", "The source file opened for this preview", &file.file);
            fact(ui, "staged-size", "Size", "Width and height in pixels", &format!("{w} by {h}"));
            fact(ui, "staged-format", "Format", "What kind of picture file it is", file.format);
            let alpha = if file.alpha { "Has transparency" } else { "Opaque" };
            fact(ui, "staged-alpha", "Background", "Whether any pixels are transparent", alpha);
        }
        if band(ui, &mut self.folded, "staged-checks", "Before you keep it", "") {
            let packages = app.local_packages();
            let package = app.staged_package();
            let local = packages.iter().find(|(id, _)| *id == package);
            let name = local.map_or_else(|| crate::app::patch_store::package_label(&package), |(_, name)| name.as_str());
            let w = ui.content_region_avail()[0];
            feedback::message(ui, Level::Done, &format!("{} opened", file.format), w);
            match &target {
                Err(why) => says(ui, Level::Warning, why),
                Ok(_) => {
                    feedback::message(ui, Level::Done, &format!("Name available in {name}"), w);
                    if local.is_some() {
                        feedback::message(ui, Level::Done, "Local package ready", w);
                    }
                }
            }
        }
        let keep = Button::new("staged-keep", "Keep and open", "Save this picture in the package and open it for painting (K)")
            .icon(Icon::Save).tone(Tone::Primary).big()
            .off(target.as_ref().err().map(String::as_str));
        let asked = button(ui, keep);
        pane::inset(ui, ui.content_region_avail()[0], |width| {
            words::paragraph(ui, "Opens the new picture in Picture.", crate::ui::kit::tokens::DIM, width);
        });
        asked && self.keep(app)
    }
}
