//! "New from this" and "Bring into" in the tag's Bench head
//! (docs/tools/workspace/tag-workspace.md, "New from this and Bring into"):
//! two buttons that never change size. Each opens a popover with the text
//! it needs, **Count** (what the write adds and what blocks it) and
//! **Write**, offered only when nothing blocks it. The count reads as one
//! status line, its details on hover; a write's result is a status-bar
//! line. The counting and the write are `app::patch_store::bring`.
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::patch_store::bring::BringOpen;
use crate::theme;

const POPOVER: &str = "##bring-popover";

/// The head's two asks for the tag `tag` (`<group>:<path>`), and the
/// popover of the one asked.
pub(super) fn strip(ui: &Ui, app: &mut App, tag: &str) {
    if super::controls::action(ui, "New from this", "bring-copy") {
        let path = tag.split_once(':').map_or(tag, |(_, p)| p);
        app.patch_state.bring = Some(BringOpen::new(tag, true, format!("{path}_copy")));
        crate::ui::controls::open_popup_below(ui, POPOVER);
    }
    ui.set_item_tooltip("Copy this tag to a new path in the write target…");
    ui.same_line();
    if super::controls::action(ui, "Bring into", "bring-take") {
        app.patch_state.bring = Some(BringOpen::new(tag, false, String::new()));
        crate::ui::controls::open_popup_below(ui, POPOVER);
    }
    ui.set_item_tooltip("Bring this tag into the open scenario from a map that has it…");
    let open = app.patch_state.bring.clone().filter(|b| b.tag == tag);
    let Some(_popover) = crate::ui::controls::begin_popup_below(ui, POPOVER) else {
        // Closed by a click outside or Escape: nothing is left asking.
        if open.is_some() {
            app.patch_state.bring = None;
        }
        return;
    };
    let Some(b) = open else {
        ui.close_current_popup();
        return;
    };
    body(ui, app, b);
}

/// The dialog of the head's **New from this…** and **Bring into…** (Tag
/// actions, `frame::tag_header`): its title, and its ID after `###`.
const DIALOG: &str = "Copy a tag###bring-dialog";

/// Ask for tag `tag` (`<group>:<path>`): a copy to a new path (`copy`), or
/// bringing it into the open scenario. The dialog opens on the next
/// [`dialog`].
pub(super) fn open(app: &mut App, tag: &str, copy: bool) {
    let path = tag.split_once(':').map_or(tag, |(_, p)| p);
    let text = if copy { format!("{path}_copy") } else { String::new() };
    app.patch_state.bring = Some(BringOpen::new(tag, copy, text));
    WANT.with(|o| o.set(true));
}

thread_local! {
    /// The dialog is up (`controls::dialog`'s `want`).
    static WANT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The centred dialog [`open`] asked for, while it is open.
pub(super) fn dialog(ui: &Ui, app: &mut App) {
    if !WANT.with(std::cell::Cell::get) {
        return;
    }
    let mut want = app.patch_state.bring.is_some();
    super::controls::dialog(ui, DIALOG, &mut want, [380.0, 0.0], [480.0, 400.0], || {
        let Some(b) = app.patch_state.bring.clone() else { return true };
        theme::section(ui, if b.copy { "New from this" } else { "Bring into" });
        body(ui, app, b)
    });
    if !want {
        WANT.with(|o| o.set(false));
        app.patch_state.bring = None;
    }
}

/// The popover's or the dialog's rows for `b`. Whether it is done: cancelled,
/// or written.
fn body(ui: &Ui, app: &mut App, mut b: BringOpen) -> bool {
    ui.text(if b.copy { "New tag path" } else { "Bring into map from" });
    ui.set_next_item_width(320.0);
    let hint = if b.copy { "" } else { "the first map that has it" };
    if ui.input_text("##bring-text", &mut b.text).hint(hint).build() {
        b.preview = None;
    }
    let count = super::controls::action(ui, "Count", "bring-count");
    ui.set_item_tooltip("List what the write adds and what blocks it, before writing");
    let ready = matches!(&b.preview, Some(Ok(p)) if p.ok());
    let mut write = false;
    if ready {
        ui.same_line();
        write = super::controls::action(ui, "Write", "bring-write");
    }
    ui.same_line();
    let cancel = super::controls::action(ui, "Cancel", "bring-cancel");
    // One status line; the whole count on hover.
    let (line, tone, details) = match &b.preview {
        Some(Ok(p)) => {
            let problems = p.problems();
            let text = p.text();
            match problems.first() {
                Some(first) => (format!("Blocked: {first}"), theme::ERROR, text),
                None => ("Ready to write".to_owned(), theme::DIM, text),
            }
        }
        Some(Err(e)) => (e.clone(), theme::ERROR, e.clone()),
        None => ("Count first to see what the write adds".to_owned(), theme::DIM, String::new()),
    };
    let shown = super::controls::fit_text(ui, &line, 320.0);
    ui.text_colored(tone, &shown);
    if !details.is_empty() {
        ui.set_item_tooltip(&details);
    }
    let tag_name = b.tag.clone();
    app.patch_state.bring = Some(b);
    if cancel {
        app.patch_state.bring = None;
        ui.close_current_popup();
        return true;
    } else if count {
        app.bring_count();
    } else if write {
        match app.bring_finish() {
            Ok(()) => {
                app.info(format!("Wrote {tag_name} to {}", app.patch_package(None)));
                ui.close_current_popup();
                return true;
            }
            Err(e) => app.error(e),
        }
    }
    false
}
