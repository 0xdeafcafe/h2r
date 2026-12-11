//! Create a package-authored tag using the context of the opening editor.
use crate::theme;
use dear_imgui_rs::{Key, Ui, WindowFlags};

use crate::app::assets::{CreateAsset, NewTagDraft, NewTagScope, new_tag_path};
use crate::app::{Action, App, kinds};

use super::controls;

pub(super) const POPUP: &str = "New tag###create-tag";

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
    });
}

pub(super) fn modal(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if app.edits.new_tag.is_none() {
        return;
    }
    let destination = app.edit_target();
    let draft = app.edits.new_tag.as_mut().expect("the new tag dialog is open");
    let opening = !ui.is_popup_open(POPUP);
    if opening {
        ui.open_popup(POPUP);
    }
    let Some(_popup) = ui.begin_modal_popup_config(POPUP)
        .flags(WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS)
        .begin()
    else {
        return;
    };
    let scope: &str = match &draft.scope {
        NewTagScope::Repository => "All scenarios",
        NewTagScope::Map(map) | NewTagScope::Hud(map) => map,
        NewTagScope::Screens => "Main menu",
    };
    ui.text_disabled(format!("Applies to {scope}"));
    if let Some(package) = destination {
        ui.text_disabled(format!("Package {package}"));
    } else {
        ui.text_disabled("Choose a package after Create");
    }
    let width = (ui.main_viewport().work_size()[0] * 0.8).min(360.0);
    if let Some(_groups) = theme::combo(ui, "##create-tag-group", &group_label(draft.group), width) {
        let mut groups: Vec<_> = draft.scope.groups().map(|g| (group_label(g), g)).collect();
        groups.sort_by(|a, b| a.0.cmp(&b.0));
        for (label, group) in groups {
            if ui.selectable_config(label).selected(group == draft.group).build() {
                draft.group = group;
            }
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
    let create = controls::action_off(ui, "Create", "create-tag-submit", path.as_ref().err().map(String::as_str));
    ui.same_line();
    let cancel = controls::action(ui, "Cancel", "create-tag-cancel") || ui.is_key_pressed(Key::Escape);
    if cancel {
        ui.close_current_popup();
        app.edits.new_tag = None;
    } else if (create || enter) && let Ok(path) = path {
        actions.push(Action::CreateAsset(CreateAsset::Tag { group: draft.group, path, maps: draft.scope.maps() }));
        ui.close_current_popup();
        app.edits.new_tag = None;
    }
}

fn group_label(group: map::FourCC) -> String {
    let name = kinds::extension(group).replace('_', " ");
    format!("{} ({})", name, kinds::group_id(group))
}
