//! New tag (docs/apps/studio/new-asset.md, "New tag"): the one dialog every
//! entry point opens, prefilled from where it was opened
//! ([`crate::app::assets::NewTagContext`]). It creates a package-authored
//! tag and opens it through `App::go`.
use crate::theme;
use dear_imgui_rs::{Key, Ui};

use crate::app::assets::{NewTagContext, NewTagScope, new_tag_path};
use crate::app::new_asset::keep_words;
use crate::app::{Action, App, kinds};

use super::controls;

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
    let Some(_popup) = controls::auto_dialog(ui, POPUP, Some(&mut shown)) else {
        if !shown {
            app.cancel_new_tag();
        }
        return;
    };
    let mut draft = app.edits.new_tag.take().expect("the new tag dialog is open");
    let width = controls::dialog_width(ui, 360.0);
    controls::note(ui, &format!("Applies to {}", draft.scope.label()), None);
    theme::section(ui, "Tag type and path");
    // The tag types are many: a button that opens a searchable list.
    if controls::picker(ui, &group_label(draft.group), "create-tag-group") {
        draft.query.clear();
        ui.open_popup(GROUP_POPUP);
    }
    ui.set_item_tooltip("The kind of tag to create");
    let choosing = ui.is_popup_open(GROUP_POPUP);
    let mut show_group = true;
    if let Some(_list) = controls::auto_dialog(ui, GROUP_POPUP, Some(&mut show_group)) {
        theme::search(ui, "create-tag-group-search", "Search the tag types", &mut draft.query, width);
        let words: Vec<String> = draft.query.split_whitespace().map(str::to_lowercase).collect();
        let mut groups: Vec<_> = draft.scope.groups().map(|g| (group_label(g), g)).collect();
        groups.sort_by(|a, b| a.0.cmp(&b.0));
        groups.retain(|(label, _)| words.iter().all(|w| label.to_lowercase().contains(w.as_str())));
        let mut picked = false;
        let row_height = theme::row_h();
        theme::bounded_list(ui, "##create-tag-groups", width, row_height, groups.len(), 12, || {
            for (label, group) in &groups {
                if controls::list_row(ui, &format!("{label}##g-{}", kinds::group_id(*group)), *group == draft.group) {
                    draft.group = *group;
                    picked = true;
                }
            }
        });
        if groups.is_empty() {
            ui.text_disabled("Nothing matches");
        }
        if picked {
            ui.close_current_popup();
        }
        if controls::action(ui, "Cancel", "create-tag-group-cancel") || ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        }
    }
    if opening {
        ui.set_keyboard_focus_here();
    }
    ui.set_next_item_width(width);
    let enter = ui.input_text("##create-tag-path", &mut draft.path)
        .hint("Tag path")
        .enter_returns_true(true)
        .build();
    draft.destination.draw(ui, app, width, &mut draft.package);
    let path = new_tag_path(&draft.path);
    let blocked = draft.destination.blocked(&draft.package);
    // The disk check follows the current inputs, including a selection made
    // this frame. The write rechecks them in case another editor got there first.
    let asked = format!("{} {} {}", draft.package, draft.group, draft.path);
    if blocked.is_some() || path.is_err() {
        draft.checked = None;
    } else if draft.checked.as_ref().is_none_or(|(last, _)| *last != asked) {
        let why = app.new_tag_ready(&draft.scope, &draft.package, draft.group, &draft.path).err().map(|e| keep_words(&e));
        draft.checked = Some((asked.clone(), why));
    }
    let refusal = draft.checked.as_ref().and_then(|(_, why)| why.as_deref());
    let off = path.as_ref().err().map(String::as_str).or(blocked).or(refusal);
    if let Some(why) = refusal {
        controls::note(ui, why, Some(theme::ERROR));
    } else if let Err(why) = &path
        && !draft.path.trim().is_empty() && !draft.path.ends_with('\\')
    {
        controls::note(ui, why, Some(theme::WARN));
    } else if let Some(reason) = blocked {
        controls::note(ui, reason, None);
    } else {
        controls::note(ui, "The new tag opens with its default values.", None);
    }
    let (cancel, create) = controls::action_group(ui, |row| {
        (row.action_off("Cancel", "create-tag-cancel", None),
         row.primary_action_off("Create tag", "create-tag-submit", off))
    });
    if cancel || (!choosing && ui.is_key_pressed(Key::Escape)) {
        ui.close_current_popup();
        app.cancel_new_tag();
        return;
    }
    if (create || enter) && off.is_none() {
        match app.submit_new_tag(&draft.scope, &draft.package, draft.group, &draft.path) {
            // Written: the dialog closes, opened or not. A tag that did not
            // open is in its package, and the log says why.
            Ok(_) => {
                ui.close_current_popup();
                return;
            }
            Err(error) => draft.checked = Some((asked, Some(keep_words(&error)))),
        }
    }
    app.edits.new_tag = Some(draft);
}

fn group_label(group: map::FourCC) -> String {
    let name = kinds::extension(group).replace('_', " ");
    format!("{} ({})", name, kinds::group_id(group))
}
