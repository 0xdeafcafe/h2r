//! **Keep it as it is** (docs/apps/studio/design/tags.md, "Beside the
//! form"): the name a tag is kept under, to come back to
//! (`App::checkpoint_add`). The whole tag's menu and its History pane ask it,
//! and it is drawn once a frame over whatever page asked.

use std::cell::RefCell;

use dear_imgui_rs::Ui;
use map::TagId;

use crate::app::App;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;

const DIALOG: &str = "Keep the tag as it is###tag-checkpoint-dialog";

thread_local! {
    /// The tag asked about, and the name typed.
    static ASKED: RefCell<Option<(TagId, String, Option<String>)>> = const { RefCell::new(None) };
}

/// Ask for the name tag `id` is kept under as it is now.
pub(in crate::ui) fn ask(id: TagId) {
    ASKED.with(|a| *a.borrow_mut() = Some((id, String::new(), None)));
}

/// The rows of the whole tag's menu for the draft of tag `id`, which has
/// `unsaved` changes.
pub(in crate::ui) fn rows(ui: &Ui, app: &mut App, id: TagId, unsaved: usize) {
    menu::group(ui, "Draft");
    let words = format!("Put in {}", app.package_name(&app.write_target_name()));
    if MenuRow::new("tag-act-put", &words).does("Saves this tag's changes there, and no other tag's").icon(Icon::Package).off(app.put_refusal(id)).show(ui) {
        app.put_in_package(id);
    }
    let clean = (unsaved == 0).then_some("There are no changes to keep");
    if MenuRow::new("tag-act-checkpoint", "Keep it as it is\u{2026}").does("Names the tag as it is now, to come back to").icon(Icon::Pin).off(clean).show(ui) {
        ask(id);
    }
    let kept: Vec<String> = app.checkpoints().iter().filter(|c| c.tag == id).map(|c| c.name.clone()).collect();
    if kept.is_empty() {
        MenuRow::new("tag-act-restore", "Back to a kept one").does("Puts the tag back as it was kept").icon(Icon::Undo).off(Some("Nothing is kept yet")).show(ui);
    }
    for (i, name) in kept.iter().enumerate() {
        let (row, words) = (format!("tag-act-restore-{i}"), format!("Back to \u{201c}{name}\u{201d}"));
        if MenuRow::new(&row, &words).does("Puts the tag back as it was kept").icon(Icon::Undo).show(ui)
            && let Err(why) = app.checkpoint_restore(id, name)
        {
            app.error(why);
        }
    }
}

/// The dialog, while it is open.
pub(in crate::ui) fn draw(ui: &Ui, app: &mut App) {
    let Some((id, mut name, mut error)) = ASKED.with(RefCell::take) else { return };
    if app.shown_tags().tag(id).is_none() {
        return;
    }
    let mut want = true;
    crate::ui::kit::dialog::Dialog::new(DIALOG).lead("Keep a named copy of this tag.").show(ui, &mut want, |d| {
        d.body(|| {
            let tip = Tip::new("Name", "What the whole-tag menu lists it by");
            if d.input("Name", "tag-checkpoint-name", tip, "A name for it", &mut name, error.as_deref()) {
                error = None;
            }
        });
        let off = name.trim().is_empty().then_some("Type a name first").or(error.as_deref());
        let foot = d.action("tag-checkpoint", "Keep", false, off);
        if foot == Some(true) && let Err(why) = app.checkpoint_add(id, name.trim()) {
            error = Some(why);
            return false;
        }
        foot.is_some()
    });
    if want {
        ASKED.with(|a| *a.borrow_mut() = Some((id, name, error)));
    }
}
