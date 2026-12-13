//! Create a package-authored tag using the context of the opening editor.
use crate::theme;
use dear_imgui_rs::{Key, Ui};

use crate::app::assets::{CreateAsset, NewTagDraft, NewTagScope, new_tag_path};
use crate::app::new_asset::keep_words;
use crate::app::{Action, App, kinds};

use super::controls;

pub(super) const POPUP: &str = "New tag###create-tag";
const GROUP_POPUP: &str = "Tag type###create-tag-type";

pub(super) fn open(app: &mut App, scope: NewTagScope) {
    let (group, prefix) = match &scope {
        NewTagScope::Repository | NewTagScope::Map(_) => (b"ligh", ""),
        NewTagScope::Screens => (b"wgit", "ui\\screens\\"),
        NewTagScope::Hud(_) => (b"nhdt", "ui\\hud\\"),
    };
    app.edits.new_tag = Some(NewTagDraft {
        scope,
        group: map::FourCC(*group),
        path: prefix.to_owned(),
        package: String::new(),
        destination: Default::default(),
        query: String::new(),
        checked: None,
    });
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
            app.edits.new_tag = None;
        }
        return;
    };
    let mut draft = app.edits.new_tag.take().expect("the new tag dialog is open");
    let scope: &str = match &draft.scope {
        NewTagScope::Repository => "All scenarios",
        NewTagScope::Map(map) | NewTagScope::Hud(map) => map,
        NewTagScope::Screens => "Main menu",
    };
    let width = controls::dialog_width(ui, 360.0);
    controls::note(ui, &format!("Applies to {scope}"), None);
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
        let why = app.new_tag_check(Some(&draft.package), draft.group, &draft.path).err().map(|e| keep_words(&e));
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
        return;
    }
    if (create || enter) && off.is_none() && let Ok(path) = path {
        let request = CreateAsset::Tag { group: draft.group, path, maps: draft.scope.maps() };
        match app.create_asset(request, &draft.package) {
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
