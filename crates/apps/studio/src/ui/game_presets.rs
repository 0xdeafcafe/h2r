//! The game type page's Presets lens (docs/apps/studio/game-setup.md,
//! "Presets lens"): the open `.rules` file's presets, a list at the left,
//! and the selected one's form beside it. Every change of the form is
//! written into the script's text as one step; Save saves the file, rules
//! and presets together.
//!
//! ```text
//! [Save] Unsaved changes                      │ Pro                 [▶ Playtest] [Export…] [⋯]
//! ─────────────────────────────────────────── │ Name  [Pro      ]  About [Fifty kills.     ]
//! PRESETS                                     │ ── Scoring ──
//! ▌Pro                         3 values       │ Score limit        [50]   0 to 255
//!  Team Pro                    5 values       │ ── Script options ──
//! [+ New preset] [Import…]                    │ Overtime           On
//! ```
use std::collections::BTreeMap;

use dear_imgui_rs::{Key, Ui};
use variants::panel::OptionKind;
use variants::record::SettingId;

use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_type::Lens;
use crate::app::game_setup::presets::{self, PresetEdit};
use crate::app::{Action, App};
use crate::theme::{self, ButtonKind, icon};
use crate::ui::controls;
use crate::ui::states;

/// Where the form's fields start, after their labels.
const LABEL_W: f32 = 220.0;

const DELETE_POPUP: &str = "Delete preset###preset-delete";
const MORE_MENU: &str = "##preset-more-menu";

/// The lens's own state between frames: the text of the Name and About
/// fields while they are typed in, and the script options' typed numbers.
#[derive(Default)]
pub struct PresetsUi {
    name: Option<Held>,
    about: Option<Held>,
    options: BTreeMap<usize, String>,
    delete: bool,
}

/// A field's text, and the value it was opened from: the value changed
/// under it (another preset, an undo), the text starts again from it.
struct Held {
    from: String,
    text: String,
}

fn edit(actions: &mut Vec<Action>, e: PresetEdit) {
    actions.push(Action::GameSetup(SetupAction::Preset(e)));
}

/// A text field that commits on Enter, Tab or a click elsewhere; Escape
/// puts back `now`. The text to commit, once.
fn commit_field(ui: &Ui, id: &str, width: f32, held: &mut Option<Held>, now: &str) -> Option<String> {
    let h = held.get_or_insert_with(|| Held { from: now.to_owned(), text: now.to_owned() });
    if h.from != now {
        *h = Held { from: now.to_owned(), text: now.to_owned() };
    }
    ui.set_next_item_width(width);
    ui.input_text(id, &mut h.text).build();
    if ui.is_item_deactivated() && ui.is_key_pressed(Key::Escape) {
        h.text = now.to_owned();
        return None;
    }
    (ui.is_item_deactivated_after_edit() && h.text != now).then(|| h.text.clone())
}

/// The lens: why the presets can't be read, or the list and the form.
pub fn lens(ui: &Ui, app: &mut App, st: &mut PresetsUi, dialogs: bool, actions: &mut Vec<Action>) {
    app.presets_sync();
    save_row(ui, app);
    if let Some(why) = app.presets_parsed().problem.clone() {
        let failure = crate::app::panel_state::Failure::new("The script does not build, so its presets can't be read", why);
        if states::error_action(ui, &failure, "Open Rules") {
            actions.push(Action::GameSetup(SetupAction::Lens(Lens::Rules)));
        }
        return;
    }
    let listed = app.presets_listed();
    let avail = ui.content_region_avail();
    let list_w = (avail[0] * 0.28).clamp(200.0, 300.0);
    theme::inset_pane(ui, "##presets-list", [list_w, 0.0], || list(ui, app, &listed, dialogs, actions));
    ui.same_line();
    theme::inset_pane(ui, "##presets-form", [0.0, 0.0], || {
        if listed.is_empty() {
            // The list's New preset is the one way to make one.
            states::empty(ui, "No presets yet: a preset is a named set of this game type's values, played and exported as a game variant. New preset makes one");
        } else {
            form(ui, app, st, dialogs, actions);
        }
    });
    delete_dialog(ui, app, st, actions);
}

/// Save, with the file's state beside it: the lens saves the whole file.
fn save_row(ui: &Ui, app: &mut App) {
    let dirty = app.rules.dirty() || !app.game_setup.presets.drafts.is_empty();
    let why = app.game_type_save_refusal(Lens::Presets);
    controls::action_group(ui, |row| {
        if row.primary_action_off(&format!("{} Save", icon::SAVE), "presets-save", why.as_deref()) {
            app.dispatch(Action::SaveRules);
        }
        if why.is_none() {
            row.ui().set_item_tooltip("Save the game type's file: its rules and its presets together");
        }
        let (ink, text) = if dirty { (theme::WARN, "Unsaved changes") } else { (theme::DIM, "Saved") };
        let w = row.ui().calc_text_size(text)[0];
        row.item(w, |ui| {
            ui.align_text_to_frame_padding();
            ui.text_colored(ink, text);
        });
    });
}

fn import_button(ui: &Ui, dialogs: bool, id: &str, actions: &mut Vec<Action>) {
    let off = (!dialogs).then_some("File pickers open in the window only: game_type.preset.import takes a path");
    if controls::action_off(ui, "Import .h2variant\u{2026}", id, off) {
        if let Some(path) = rfd::FileDialog::new().add_filter("Game variant", &[variants::portable::EXTENSION]).pick_file() {
            edit(actions, PresetEdit::Import(path));
        }
    }
    if off.is_none() {
        ui.set_item_tooltip("Make a preset of this game type from a .h2variant file");
    }
}

/// The presets, a row each with how many values it sets; New and Import
/// under them.
fn list(ui: &Ui, app: &App, listed: &[presets::Listed], dialogs: bool, actions: &mut Vec<Action>) {
    let width = ui.content_region_avail()[0];
    theme::section(ui, &format!("Presets ({})", listed.len()));
    let selected = app.game_setup.presets.selected.clone();
    if listed.is_empty() {
        ui.text_disabled("None yet");
    }
    for p in listed {
        let item = controls::MenuItem::new((), format!("preset-{}", p.name), icon::SLIDERS, p.name.clone(), p.values_text())
            .current(selected.as_deref() == Some(p.name.as_str()));
        if controls::rich_row(ui, &item, width) && selected.as_deref() != Some(p.name.as_str()) {
            edit(actions, PresetEdit::Select(p.name.clone()));
        }
        if let Some(about) = &p.about
            && ui.is_item_hovered()
        {
            ui.set_item_tooltip(controls::tooltip(about));
        }
    }
    ui.spacing();
    let full = listed.len() >= rules::preset::MAX_PRESETS;
    let off = full.then(|| format!("A game type holds at most {} presets", rules::preset::MAX_PRESETS));
    if controls::action_off(ui, &format!("{} New preset", icon::PLUS), "preset-new", off.as_deref()) {
        edit(actions, PresetEdit::New);
    }
    import_button(ui, dialogs, "preset-import", actions);
}

/// The selected preset: its head and commands, Name and About, then its
/// settings by page and the script's options.
fn form(ui: &Ui, app: &mut App, st: &mut PresetsUi, dialogs: bool, actions: &mut Vec<Action>) {
    let Some(p) = app.preset_selected() else {
        states::empty(ui, "Select a preset to edit its values");
        return;
    };
    head(ui, app, &p, dialogs, st, actions);
    let label_w = LABEL_W;
    let field_w = (ui.content_region_avail()[0] - label_w).clamp(120.0, 360.0);
    ui.align_text_to_frame_padding();
    ui.text("Name");
    ui.same_line_with_pos(label_w);
    if let Some(name) = commit_field(ui, "##preset-name", field_w, &mut st.name, &p.name) {
        edit(actions, PresetEdit::Rename(name));
    }
    ui.set_item_tooltip("Rename: type the name, then Enter");
    ui.align_text_to_frame_padding();
    ui.text("About");
    ui.same_line_with_pos(label_w);
    let about = p.about.clone().unwrap_or_default();
    if let Some(text) = commit_field(ui, "##preset-about", field_w, &mut st.about, &about) {
        edit(actions, PresetEdit::About(text));
    }
    ui.set_item_tooltip("One line about it: what Custom Games and playlists show under its name");
    if let Some(why) = app.game_setup.presets.refused.clone() {
        states::failed(ui, "This preset's values make no game variant", why);
        return;
    }
    if let Some(note) = app.game_setup.presets.note {
        states::stale_line(ui, note);
    }
    settings(ui, app, actions);
    options(ui, app, st, actions);
}

/// The preset's name and value count, then Playtest, Export and the menu
/// of Duplicate and Delete.
fn head(ui: &Ui, app: &App, p: &rules::preset::Preset, dialogs: bool, st: &mut PresetsUi, actions: &mut Vec<Action>) {
    let no_level = (!app.session.is_open()).then_some("Open a level first: the game plays it there");
    let no_picker = (!dialogs).then_some("File pickers open in the window only: game_type.preset.export takes a path");
    let size = theme::control_h();
    controls::action_group(ui, |row| {
        let title = p.name.clone();
        let w = {
            let _title = theme::push_title(row.ui());
            row.ui().calc_text_size(&title)[0].min(320.0)
        };
        row.item(w, |ui| {
            let _title = theme::push_title(ui);
            ui.align_text_to_frame_padding();
            let shown = controls::fit_text(ui, &title, w);
            ui.text(&shown);
        });
        let count = presets::values_text(p.len());
        let w = row.ui().calc_text_size(&count)[0];
        row.item(w, |ui| {
            ui.align_text_to_frame_padding();
            ui.text_colored(theme::DIM, &count);
        });
        if row.action_off(&format!("{} Playtest", icon::PLAY), "preset-playtest", no_level) {
            edit(actions, PresetEdit::Playtest);
        }
        if no_level.is_none() {
            row.ui().set_item_tooltip("Play this preset on the open level, as Launch would");
        }
        if row.action_off("Export .h2variant\u{2026}", "preset-export", no_picker)
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Game variant", &[variants::portable::EXTENSION])
                .set_file_name(format!("{}.{}", p.name, variants::portable::EXTENSION))
                .save_file()
        {
            edit(actions, PresetEdit::Export(path));
        }
        if no_picker.is_none() {
            row.ui().set_item_tooltip("Write it as a .h2variant file for a playlist or Live, the script with it");
        }
        if row.item(size, |ui| theme::more_button(ui, "preset-more", "Duplicate or delete", size)) {
            controls::open_popup_below(ui, MORE_MENU);
        }
    });
    if let Some(_menu) = controls::begin_popup_below(ui, MORE_MENU) {
        if ui.selectable("Duplicate##preset-duplicate") {
            edit(actions, PresetEdit::Duplicate);
        }
        if ui.selectable("Delete\u{2026}##preset-delete") {
            st.delete = true;
        }
    }
    ui.spacing();
}

/// Asks before the selected preset is taken out of the file.
fn delete_dialog(ui: &Ui, app: &App, st: &mut PresetsUi, actions: &mut Vec<Action>) {
    let mut want = st.delete;
    if !want && !ui.is_popup_open(DELETE_POPUP) {
        return;
    }
    let name = app.game_setup.presets.selected.clone().unwrap_or_default();
    let mut answer = None;
    controls::dialog(ui, DELETE_POPUP, &mut want, [360.0, 140.0], [520.0, 260.0], || {
        ui.text_wrapped(format!("Delete the preset {name}? Undo brings it back until the file is closed."));
        ui.spacing();
        controls::action_group(ui, |row| {
            if row.button("Delete###preset-delete-yes", ButtonKind::Danger) {
                answer = Some(true);
            }
            if row.button("Cancel###preset-delete-no", ButtonKind::Secondary) {
                answer = Some(false);
            }
        });
        answer.is_some()
    });
    if answer == Some(true) {
        edit(actions, PresetEdit::Delete);
    }
    st.delete = want && answer.is_none();
}

/// The two values of a setting that is an on and an off, as (off, on): the
/// choices are Off and On, No and Yes, or Disabled and Enabled.
fn switch_values(choices: &[(i32, String)]) -> Option<(i32, i32)> {
    let [a, b] = choices else { return None };
    let (la, lb) = (a.1.trim().to_lowercase(), b.1.trim().to_lowercase());
    [("off", "on"), ("no", "yes"), ("disabled", "enabled")].into_iter().find_map(|(off, on)| {
        if la == off && lb == on {
            Some((a.0, b.0))
        } else if la == on && lb == off {
            Some((b.0, a.0))
        } else {
            None
        }
    })
}

/// What one frame of the settings typed: a number kept as typed, a commit,
/// or Escape on a field.
#[derive(Default)]
struct Typed {
    text: Option<(SettingId, String)>,
    commit: bool,
    escaped: Option<SettingId>,
}

/// The record's settings by page, each a control of its own kind; the
/// ones no source names under Advanced.
fn settings(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let drafts = app.game_setup.presets.drafts.clone();
    let mut typed = Typed::default();
    {
        let Some(e) = app.game_setup.presets.editor() else { return };
        let Some(v) = e.current() else { return };
        let label_w = LABEL_W;
        let mut unnamed = Vec::new();
        for page in e.schema().pages_for(v.game_type()) {
            let shown: Vec<_> = page
                .settings
                .iter()
                .filter(|id| {
                    let named = e.schema().settings.get(*id).is_some_and(|d| !presets::unidentified(**id, &d.title));
                    if !named {
                        unnamed.push(**id);
                    }
                    named
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            theme::section(ui, &page.title);
            for id in shown {
                setting(ui, e, v, *id, label_w, &drafts, &mut typed, actions);
            }
        }
        unnamed.retain(|id| v.get(*id).is_some());
        if !unnamed.is_empty() {
            theme::section(ui, "Advanced");
            if theme::fold_count(ui, "Unidentified settings##preset-unnamed", unnamed.len(), false) {
                ui.text_wrapped(
                    "No source names these yet: the record stores them, so they are kept as numbers. \
                     Each field says the values it holds; a name needs the disc's setting definitions.",
                );
                for id in unnamed {
                    setting(ui, e, v, id, label_w, &drafts, &mut typed, actions);
                }
            }
        }
    }
    // A number being typed is kept as typed, one per setting, and
    // committed on Enter, Tab or a click elsewhere; Save, Export and
    // Playtest commit them first. Text the setting cannot take stays at
    // its field until corrected, or Escape puts back the value.
    let page = &mut app.game_setup.presets;
    if let Some((id, text)) = typed.text {
        page.drafts.insert(id, text);
    }
    if let Some(id) = typed.escaped {
        page.drafts.remove(&id);
    }
    if typed.commit {
        edit(actions, PresetEdit::Commit);
    }
}

/// One setting's row: its title, then a switch, a menu of the values the
/// game offers, or a number field that keeps its typed text and says the
/// values it holds and, while the text is not one of them, why.
#[allow(clippy::too_many_arguments)]
fn setting(
    ui: &Ui,
    e: &variants::VariantEditor,
    v: &variants::GameVariant,
    id: SettingId,
    label_w: f32,
    drafts: &BTreeMap<SettingId, String>,
    typed: &mut Typed,
    actions: &mut Vec<Action>,
) {
    let (Some(def), Some(value)) = (e.schema().settings.get(&id), v.get(id)) else { return };
    ui.align_text_to_frame_padding();
    ui.text(&def.title);
    ui.same_line_with_pos(label_w);
    let key = format!("preset-set-{}", id.0);
    let choices: Vec<(i32, String)> = def.choices.iter().map(|c| (c.value, c.label.to_string())).collect();
    if choices.is_empty() {
        let held = drafts.get(&id).map(String::as_str);
        let mut text = held.map_or_else(|| value.to_string(), str::to_owned);
        ui.set_next_item_width(120.0);
        if ui.input_text(format!("##{key}"), &mut text).build() {
            typed.text = Some((id, text.clone()));
        }
        if ui.is_item_deactivated() && ui.is_key_pressed(Key::Escape) {
            typed.escaped = Some(id);
        } else if ui.is_item_deactivated_after_edit() {
            typed.commit = true;
        }
        if !def.help.is_empty() {
            ui.set_item_tooltip(controls::tooltip(&def.help));
        }
        ui.same_line();
        match held.and_then(|t| presets::draft_problem(id, t)) {
            Some(why) => ui.text_colored(theme::ERROR, format!("{why}: Save waits for a correction, Escape puts back {value}")),
            None => ui.text_disabled(presets::bounds_text(id)),
        }
    } else if let Some((off, on)) = switch_values(&choices) {
        let now = value == on;
        if controls::switch(ui, if now { "On" } else { "Off" }, &key, now) {
            edit(actions, PresetEdit::Set { id, value: if now { off } else { on } });
        }
        if !def.help.is_empty() {
            ui.set_item_tooltip(controls::tooltip(&def.help));
        }
    } else if let Some(_list) = controls::field_menu(ui, &e.value_text(id, value), &key, &def.help) {
        for c in &def.choices {
            if controls::option_row(ui, format!("{}##{key}-{}", c.label, c.value), c.value == value) {
                edit(actions, PresetEdit::Set { id, value: c.value });
            }
        }
    }
}

/// The script's own options, in its terms: a switch, a menu of its
/// values, or a number committed on Enter.
fn options(ui: &Ui, app: &mut App, st: &mut PresetsUi, actions: &mut Vec<Action>) {
    let Some(ir) = app.presets_parsed().ir.clone() else { return };
    let Some(view) = app.game_setup.presets.editor().and_then(|e| e.current()).map(|v| variants::panel::script_view(&ir, v)) else {
        return;
    };
    if view.options.is_empty() {
        return;
    }
    theme::section(ui, "Script options");
    let label_w = LABEL_W;
    for o in &view.options {
        ui.align_text_to_frame_padding();
        ui.text(if o.label.is_empty() { &o.name } else { &o.label });
        ui.same_line_with_pos(label_w);
        let key = format!("preset-option-{}", o.index);
        match &o.kind {
            OptionKind::Bool => {
                let now = o.value != 0;
                if controls::switch(ui, if now { "On" } else { "Off" }, &key, now) {
                    edit(actions, PresetEdit::Option { index: o.index, value: i32::from(!now) });
                }
            }
            OptionKind::Enum { lo, values } => {
                if let Some(_list) = controls::field_menu(ui, &o.text(o.value), &key, &o.description) {
                    for (i, name) in values.iter().enumerate() {
                        let value = lo + i as i32;
                        if controls::option_row(ui, format!("{name}##{key}-{i}"), value == o.value) {
                            edit(actions, PresetEdit::Option { index: o.index, value });
                        }
                    }
                }
            }
            OptionKind::Int { lo, hi } => {
                let mut text = st.options.get(&o.index).cloned().unwrap_or_else(|| o.value.to_string());
                ui.set_next_item_width(120.0);
                if ui.input_text(format!("##{key}"), &mut text).build() {
                    st.options.insert(o.index, text.clone());
                }
                let escaped = ui.is_item_deactivated() && ui.is_key_pressed(Key::Escape);
                if escaped {
                    st.options.remove(&o.index);
                } else if ui.is_item_deactivated_after_edit()
                    && let Some(typed) = st.options.remove(&o.index)
                {
                    match typed.trim().parse::<i32>() {
                        Ok(value) if (*lo..=*hi).contains(&value) => edit(actions, PresetEdit::Option { index: o.index, value }),
                        _ => app.error(format!("{} takes a whole number from {lo} to {hi}", o.name)),
                    }
                }
                ui.same_line();
                ui.text_disabled(format!("{lo} to {hi}"));
            }
        }
        if !o.description.is_empty() && ui.is_item_hovered() {
            ui.set_item_tooltip(controls::tooltip(&o.description));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::switch_values;

    #[test]
    fn an_on_and_an_off_is_a_switch_in_either_order() {
        assert_eq!(switch_values(&[(0, "Off".into()), (1, "On".into())]), Some((0, 1)));
        assert_eq!(switch_values(&[(1, "Yes".into()), (0, "No".into())]), Some((0, 1)));
        assert_eq!(switch_values(&[(0, "Low".into()), (1, "High".into())]), None);
    }
}
