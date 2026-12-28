//! New tag (docs/apps/studio/new-asset.md, "New tag"): the one dialog every
//! entry point opens, prefilled from where it was opened
//! ([`crate::app::assets::NewTagContext`]). It creates a package-authored
//! tag and opens it through `App::go`.
use crate::theme;
use crate::ui::kit::tips;
use dear_imgui_rs::{Key, Ui};

use crate::app::assets::{CopyRefusal, NewTagContext, NewTagDraft, NewTagScope, NewTagWritten, new_tag_path};
use crate::app::new_asset::keep_words;
use crate::app::{Action, App, kinds};


pub(super) const POPUP: &str = "New tag###create-tag";
const GROUP_POPUP: &str = "Tag type###create-tag-type";

/// Open New tag for `scope` with the page in front's context: the package
/// it writes to, and the folder and type of the tag it shows. A header's
/// New button opens it here.
pub(in crate::ui) fn open(app: &mut App, scope: NewTagScope) {
    let context = app.new_tag_context();
    open_with(app, scope, context);
}

/// Open New tag for `scope` with an entry point's own `context` (the Tags
/// home's selected tag), the package in front filling what it leaves out.
pub(in crate::ui) fn open_with(app: &mut App, scope: NewTagScope, mut context: NewTagContext) {
    if context.package.is_none() {
        context.package = app.new_tag_context().package;
    }
    app.open_new_tag(scope, context);
}

pub(super) fn modal(ui: &Ui, app: &mut App, _actions: &mut Vec<Action>) {
    if app.edits.new_tag.is_none() {
        return;
    }
    let opening = !ui.is_popup_open(POPUP);
    if opening {
        ui.open_popup(POPUP);
    }
    let mut shown = true;
    let Some(_popup) = crate::ui::kit::dialog::auto_dialog(ui, POPUP, Some(&mut shown)) else {
        if !shown {
            app.cancel_new_tag();
        }
        return;
    };
    let mut draft = app.edits.new_tag.take().expect("the new tag dialog is open");
    let width = crate::ui::kit::dialog::dialog_width(ui, 360.0);
    // Created, then it did not open: say where it is, and offer to open it
    // again instead of a second Create the package would refuse.
    if let Some(written) = draft.written.clone() {
        if written_view(ui, app, &mut draft, &written) {
            ui.close_current_popup();
            app.cancel_new_tag();
        } else {
            app.edits.new_tag = Some(draft);
        }
        return;
    }
    applies_to(ui, app, &mut draft);
    theme::section(ui, "Tag type and path");
    // The tag types are many: a button that opens a searchable list.
    if crate::ui::kit::button::picker(ui, &group_label(draft.group), "create-tag-group") {
        draft.query.clear();
        ui.open_popup(GROUP_POPUP);
    }
    tips::says(ui, "The kind of tag to create");
    let choosing = ui.is_popup_open(GROUP_POPUP);
    let mut show_group = true;
    if let Some(_list) = crate::ui::kit::dialog::auto_dialog(ui, GROUP_POPUP, Some(&mut show_group)) {
        crate::ui::kit::field::Search::new("create-tag-group-search", "Search the tag types", width).show(ui, &mut draft.query, &mut false).0;
        let words: Vec<String> = draft.query.split_whitespace().map(str::to_lowercase).collect();
        let mut groups: Vec<_> = draft.scope.groups().map(|g| (group_label(g), g)).collect();
        groups.sort_by(|a, b| a.0.cmp(&b.0));
        groups.retain(|(label, _)| words.iter().all(|w| label.to_lowercase().contains(w.as_str())));
        let mut picked = false;
        let row_height = theme::row_h();
        theme::bounded_list(ui, "##create-tag-groups", width, row_height, groups.len(), 12, || {
            for (label, group) in &groups {
                if crate::ui::kit::row::list_row(ui, &format!("{label}##g-{}", kinds::group_id(*group)), *group == draft.group) {
                    draft.group = *group;
                    picked = true;
                }
            }
        });
        if groups.is_empty() {
            crate::ui::kit::words::muted(ui, "Nothing matches");
        }
        if picked {
            ui.close_current_popup();
        }
        if tips::told(ui, crate::ui::kit::button::action(ui, "Cancel", "create-tag-group-cancel"), "Closes this without making a tag") || ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        }
    }
    if opening {
        ui.set_keyboard_focus_here();
    }
    // The prefilled folder stays: the caret goes after it, so the first
    // key starts the name rather than replacing the folder.
    let enter = crate::ui::kit::field::TextField::new("create-tag-path", crate::ui::kit::tips::Tip::new("Tag path", "The folders and name of the new tag, with \\ between them"), "Tag path", width).on_return().show_at_end(ui, &mut draft.path, &mut draft.caret_end);
    draft.destination.draw(ui, app, width, &mut draft.package);
    let path = new_tag_path(&draft.path, draft.group);
    let blocked = draft.destination.blocked(&draft.package);
    // The disk check follows the current inputs, including a selection made
    // this frame. The write rechecks them in case another editor got there
    // first. A refusal of the inputs turns Create off; a failure of the
    // disk or the package does not, and Retry checks again.
    let asked = format!("{} {} {} {}", draft.scope.choice_label(), draft.package, draft.group, draft.path);
    if blocked.is_some() || path.is_err() {
        draft.checked = None;
        draft.failure = None;
    } else if draft.checked.as_ref().is_none_or(|(last, _)| *last != asked) {
        draft.failure = None;
        let result = app.new_tag_ready(&draft.scope, &draft.package, draft.group, &draft.path).map(|_| ());
        settle(&mut draft, asked.clone(), result);
    }
    let refusal = draft.checked.as_ref().and_then(|(_, why)| why.as_deref());
    let off = path.as_ref().err().map(String::as_str).or(blocked).or(refusal);
    if let Some(why) = draft.failure.as_deref() {
        crate::ui::states::failed(ui, "ick could not write the tag", why);
        crate::ui::kit::words::note(ui, "Your inputs are kept. Retry checks again and creates it.", None);
    } else if let Some(why) = refusal {
        crate::ui::kit::words::note(ui, why, Some(theme::ERROR));
    } else if let Err(why) = &path {
        // A path with no name yet is guidance; a wrong one is a warning.
        let unfinished = draft.path.trim().is_empty() || draft.path.trim_end().ends_with(['\\', '/']);
        crate::ui::kit::words::note(ui, why, (!unfinished).then_some(theme::WARN));
    } else if let Some(reason) = blocked {
        crate::ui::kit::words::note(ui, reason, None);
    } else if let Ok(path) = &path {
        crate::ui::kit::words::note(ui, &format!("Creates {path}. It opens with its default values."), None);
    }
    let submit = if draft.failure.is_some() { "Retry" } else { "Create tag" };
    let (cancel, create) = crate::ui::kit::bar::action_group(ui, |row| {
        (tips::told(row.ui(), row.action_off("Cancel", "create-tag-cancel", None), "Closes this without making a tag"),
         tips::told(row.ui(), row.primary_action_off(submit, "create-tag-submit", off), "Writes the tag to the package and opens it"))
    });
    if cancel || (!choosing && ui.is_key_pressed(Key::Escape)) {
        ui.close_current_popup();
        app.cancel_new_tag();
        return;
    }
    if (create || enter) && off.is_none() {
        // Create and Retry both check afresh before they write.
        match app.submit_new_tag(&draft.scope, &draft.package, draft.group, &draft.path) {
            Ok(made) => match made.written(&draft.package) {
                // Written and open: the dialog's work is done.
                None => {
                    ui.close_current_popup();
                    app.cancel_new_tag();
                    return;
                }
                // Written, not open: the dialog says where it is.
                Some(written) => draft.written = Some(written),
            },
            Err(error) => settle(&mut draft, asked, Err(error)),
        }
    }
    app.edits.new_tag = Some(draft);
}

/// Records a check or a write of `asked`: a refusal of the inputs as
/// `checked`, a failure of the disk or the package as `failure`.
fn settle(draft: &mut NewTagDraft, asked: String, result: Result<(), CopyRefusal>) {
    match result {
        Ok(()) => {
            draft.checked = Some((asked, None));
            draft.failure = None;
        }
        Err(CopyRefusal::Failed(why)) => {
            draft.checked = Some((asked, None));
            draft.failure = Some(why);
        }
        Err(refusal) => {
            draft.checked = Some((asked, Some(keep_words(&refusal))));
            draft.failure = None;
        }
    }
}

/// **Applies to**: where the tag's edits reach. A choice when the scope
/// it opened on has another valid one (every scenario, or one map), else
/// a line.
fn applies_to(ui: &Ui, app: &App, draft: &mut NewTagDraft) {
    let choices = draft.scope.choices(app.loaded_map());
    if choices.len() < 2 {
        crate::ui::kit::words::note(ui, &format!("Applies to {}", draft.scope.label()), None);
        return;
    }
    crate::ui::kit::words::muted(ui, "Applies to");
    let labels: Vec<String> = choices.iter().map(NewTagScope::choice_label).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let at = choices.iter().position(|c| *c == draft.scope).unwrap_or(0);
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &labels, &["Which maps the tag is put in when the package is built"], "create-tag-scope", at) {
        // The next frame's check runs on the new scope before Create.
        draft.scope = choices[i].clone();
    }

}

/// A tag Create wrote that did not open: its package and file, why, then
/// **Open again**, **Reveal in package** and **Close**. Whether to close.
fn written_view(ui: &Ui, app: &mut App, draft: &mut NewTagDraft, written: &NewTagWritten) -> bool {
    theme::section(ui, "Created, not opened");
    crate::ui::kit::words::readout(ui, &format!("{} is in {}", written.tag, written.package), Some(theme::OK));
    crate::ui::kit::words::note(ui, &written.file.display().to_string(), None);
    crate::ui::states::failed(ui, "It did not open", &written.why);
    let (open, reveal, close) = crate::ui::kit::bar::action_group(ui, |row| {
        (
            tips::told(row.ui(), row.primary_action_off("Open again", "create-tag-open-again", None), "Tries to open the tag once more"),
            tips::told(row.ui(), row.action_off("Reveal in package", "create-tag-reveal", None), "Shows the tag's file in the package"),
            tips::told(row.ui(), row.action_off("Close", "create-tag-close", None), "Closes this. The tag stays in the package"),
        )
    });
    if reveal {
        app.new_tag_reveal(written);
    }
    if open {
        match app.new_tag_open_again(written) {
            Ok(()) => return true,
            Err(why) => {
                if let Some(w) = draft.written.as_mut() {
                    w.why = why;
                }
            }
        }
    }
    close || ui.is_key_pressed(Key::Escape)
}

fn group_label(group: map::FourCC) -> String {
    let name = kinds::extension(group).replace('_', " ");
    format!("{} ({})", name, kinds::group_id(group))
}

#[cfg(test)]
mod tests {
    use crate::app::assets::{NewTagContext, NewTagScope, new_tag_path};
    use crate::headless::Headless;
    use crate::script::Step;

    /// New screen tag keeps its folder: the first key starts the name
    /// after it, and until there is one the dialog asks for it.
    #[test]
    fn a_new_screen_tag_types_its_name_after_the_folder() {
        let wgit = map::FourCC(*b"wgit");
        assert_eq!(new_tag_path("ui\\screens\\", wgit), Err("Enter a name after ui\\screens\\.".to_owned()));
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 900.0], 1.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("new-screen-caret");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.open_new_tag(NewTagScope::Screens, NewTagContext::default());
        h.capture(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Type("Test".into())).unwrap();
        let draft = app.edits.new_tag.as_ref().expect("New tag is open");
        assert_eq!(draft.path, "ui\\screens\\Test");
        assert!(!draft.caret_end, "the caret moved once");
    }
}
