//! "New from this" and "Bring into" (docs/tools/workspace/tag-workspace.md,
//! "New from this and Bring into"): one dialog with the text the ask needs,
//! **Count** (what the write adds and what blocks it), then **Write**,
//! offered only when nothing blocks it. The Tag screen's whole-tag menu, the
//! Library's right-click menu and the old head ask with [`open`]. The
//! counting and the write are `app::patch_store::bring`.
use dear_imgui_rs::Ui;

use super::kit::feedback::{self, Level};
use super::kit::field::TextField;
use super::kit::menu;
use super::kit::tips::Tip;
use super::kit::tokens::{self as t, size, space};
use super::kit::touch::{end_at, text};
use crate::app::App;
use crate::app::patch_store::bring::BringOpen;
use crate::theme;
use crate::ui::kit::tips;

/// The dialog's ID; its title says which of the two was asked.
const DIALOG: &str = "###bring-dialog";
/// The lines of a count that show; the rest are named by their number.
const LINES: usize = 8;

/// The old head's two asks for the tag `tag` (`<group>:<path>`).
pub(super) fn strip(ui: &Ui, app: &mut App, tag: &str) {
    if crate::ui::kit::button::action(ui, "New from this", "bring-copy") {
        open(app, tag, true);
    }
    tips::says(ui, "Copy this tag to a new path in the write target…");
    ui.same_line();
    if crate::ui::kit::button::action(ui, "Bring into", "bring-take") {
        open(app, tag, false);
    }
    tips::says(ui, "Bring this tag into the open scenario from a map that has it…");
}

/// Ask for tag `tag` (`<group>:<path>`): a copy to a new path (`copy`), or
/// bringing it into the open scenario. The dialog opens on the next
/// [`dialog`].
pub(super) fn open(app: &mut App, tag: &str, copy: bool) {
    let path = tag.split_once(':').map_or(tag, |(_, p)| p);
    let text = if copy { format!("{path}_copy") } else { String::new() };
    app.patch_state.bring = Some(BringOpen::new(tag, copy, text));
    WANT.with(|o| o.set(true));
}

/// Ask where a new camera track goes ([`App::ask_camera_track`]).
#[cfg(not(feature = "native"))]
pub(crate) fn camera_track(app: &mut App) {
    app.ask_camera_track();
    WANT.with(|o| o.set(true));
}

thread_local! {
    /// The dialog is up (`crate::ui::kit::dialog::dialog`'s `want`).
    static WANT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The centred dialog [`open`] asked for, while it is open. Drawn once a
/// frame, over whatever page asked.
pub(super) fn dialog(ui: &Ui, app: &mut App) {
    if !WANT.with(std::cell::Cell::get) {
        return;
    }
    let ask = app.patch_state.bring.clone();
    let mut want = ask.is_some();
    let title = match &ask {
        #[cfg(not(feature = "native"))]
        Some(b) if b.track => format!("New camera track{DIALOG}"),
        Some(b) if !b.copy => format!("Bring into {}{DIALOG}", app.loaded_map().unwrap_or("the open level")),
        _ => format!("New from this{DIALOG}"),
    };
    crate::ui::kit::dialog::dialog(ui, &title, &mut want, [440.0, 0.0], [560.0, 400.0], || match ask {
        Some(b) => body(ui, app, b),
        None => true,
    });
    if !want {
        WANT.with(|o| o.set(false));
        app.patch_state.bring = None;
    }
}

/// The dialog's rows for `b`. Whether it is done: cancelled, or written.
fn body(ui: &Ui, app: &mut App, mut b: BringOpen) -> bool {
    let width = ui.content_region_avail()[0];
    let gap = |ui: &Ui| {
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::WORD]);
    };
    let (name, does, hint) = if b.copy {
        ("New tag path", "Where the copy goes, in the package saves go to", "")
    } else {
        ("Take it from", "The level its data is copied from", "The first level that has it")
    };
    line(ui, name);
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    if TextField::new("bring-text", Tip::new(name, does), hint, width).show(ui, &mut b.text) {
        b.preview = None;
    }
    gap(ui);
    let ready = matches!(&b.preview, Some(Ok(p)) if p.ok());
    match &b.preview {
        Some(Ok(p)) => {
            let problems = p.problems();
            if problems.is_empty() {
                feedback::message(ui, Level::Done, "Ready to write", width);
                lines(ui, p.text().lines().map(str::trim));
            }
            for why in problems.iter().take(LINES) {
                feedback::message(ui, Level::Error, why, width);
            }
        }
        Some(Err(why)) => feedback::message(ui, Level::Error, why, width),
        None => line(ui, "Count first: it says what the write adds and what stops it"),
    }
    gap(ui);
    let tag = b.tag.clone();
    let off = (b.copy && b.text.trim().is_empty()).then_some("Type a path first");
    app.patch_state.bring = Some(b);
    match menu::dialog_foot(ui, "bring", if ready { "Write" } else { "Count" }, false, off) {
        Some(false) => {
            app.patch_state.bring = None;
            true
        }
        Some(true) if ready => match app.bring_finish() {
            Ok(()) => {
                app.info(wrote(app, &tag));
                true
            }
            Err(why) => {
                app.error(why);
                false
            }
        },
        Some(true) => {
            app.bring_count();
            false
        }
        None => false,
    }
}

/// What is said of `tag` once it is written.
#[cfg(feature = "native")]
fn wrote(app: &App, tag: &str) -> String {
    format!("Wrote {tag} to {}", app.patch_package(None))
}

/// The tag asked about is the one it starts from, so the page names the
/// package alone.
#[cfg(not(feature = "native"))]
fn wrote(app: &App, _tag: &str) -> String {
    format!("Wrote it to {}", app.package_name(&app.patch_package(None)))
}

/// A dim line of its own.
fn line(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    text(ui, &theme::paint(), x, y, size::ROW, ui.content_region_avail()[0], t::DIM, words);
    end_at(ui, [x, y + size::ROW]);
}

/// The first lines of a count, dim, and how many more there are.
fn lines<'a>(ui: &Ui, words: impl Iterator<Item = &'a str>) {
    let all: Vec<&str> = words.filter(|line| !line.is_empty()).collect();
    for words in all.iter().take(LINES) {
        line(ui, words);
    }
    if all.len() > LINES {
        line(ui, &format!("and {} more", all.len() - LINES));
    }
}
