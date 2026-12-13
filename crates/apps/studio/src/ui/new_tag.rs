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
        query: String::new(),
        checked: None,
    });
}

pub(super) fn modal(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(draft) = app.edits.new_tag.as_ref() else {
        return;
    };
    let (group, typed) = (draft.group, draft.path.clone());
    let destination = app.edit_target();
    // Checked again only when the question changes: it reads the disk.
    let asked = format!("{destination:?} {group} {typed}");
    if draft.checked.as_ref().is_none_or(|(last, _)| *last != asked) {
        let why = app.new_tag_check(destination.as_deref(), group, &typed).err().map(|e| keep_words(&e));
        if let Some(draft) = app.edits.new_tag.as_mut() {
            draft.checked = Some((asked, why));
        }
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
    let draft = app.edits.new_tag.as_mut().expect("the new tag dialog is open");
    let scope: &str = match &draft.scope {
        NewTagScope::Repository => "All scenarios",
        NewTagScope::Map(map) | NewTagScope::Hud(map) => map,
        NewTagScope::Screens => "Main menu",
    };
    ui.text_disabled(format!("Applies to {scope}"));
    let width = controls::dialog_width(ui, 360.0);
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
    let path = new_tag_path(&draft.path);
    match &destination {
        Some(package) => controls::readout(ui, &format!("Goes to package {package}"), None),
        None => controls::readout(ui, "No package yet: you pick one after Create", None),
    }
    // The answer is for the path as last checked; a fresh key stroke shows
    // next frame, and Create checks again.
    let why = draft.checked.as_ref().and_then(|(_, why)| why.clone());
    match &why {
        Some(why) if !draft.path.trim().is_empty() && !draft.path.ends_with('\\') => {
            crate::ui::states::failed(ui, "It cannot be created", why);
        }
        _ => controls::readout(ui, "Starts with every field at its default, then opens in the editor", Some(theme::FAINT)),
    }
    // Cancel on the left, the primary on the right.
    let cancel = controls::action(ui, "Cancel", "create-tag-cancel") || (!choosing && ui.is_key_pressed(Key::Escape));
    ui.same_line();
    let off = why.as_deref().or(path.as_ref().err().map(String::as_str));
    let create = controls::primary_action_off(ui, "Create", "create-tag-submit", off);
    if cancel {
        ui.close_current_popup();
        app.edits.new_tag = None;
    } else if (create || (enter && why.is_none())) && let Ok(path) = path {
        actions.push(Action::CreateAsset(CreateAsset::Tag { group: draft.group, path, maps: draft.scope.maps() }));
        ui.close_current_popup();
        app.edits.new_tag = None;
    }
}

fn group_label(group: map::FourCC) -> String {
    let name = kinds::extension(group).replace('_', " ");
    format!("{} ({})", name, kinds::group_id(group))
}
