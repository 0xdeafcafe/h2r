//! The game type page's Presets lens (docs/apps/studio/game-setup.md,
//! "Presets lens"): the open `.rules` file's presets, a list at the left,
//! and the selected one's form beside it. Every change of the form is
//! written into the script's text as one step; the page head's Save saves
//! the file, rules and presets together.
//!
//! ```text
//! PRESETS (2)                   │ Pro  1 value        [▶ Playtest] [Export…] [⋯]
//! ▌Pro           1 value        │ Name   [Pro            ]
//!  Team Pro      5 values       │ About  [Fifty kills.   ]
//! [+ New preset]                │ ⌄ Match options 6
//! [Import .h2variant…]          │   Score to win          [50]
//!                               │   Time limit (seconds)  [480]
//!                               │ › Player options 9
//!                               │ ⌄ Weapon options 8
//!                               │   Starting weapon       [Magnum      ⌄]
//!                               │   Grenades on map       (●) On
//!                               │ ⌄ Script options 3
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
/// A menu's width in the form: the longest names (Brute Plasma Rifle) fit.
const MENU_W: f32 = 240.0;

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
    settings(ui, app, &p, actions);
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

/// The control a setting gets.
#[derive(Debug, PartialEq)]
enum Control {
    /// An on and an off, as (off, on).
    Switch(i32, i32),
    /// A menu of named values, `(value, label)` in value order.
    Menu(Vec<(i32, String)>),
    /// A number, typed.
    Number,
}

/// A setting's control. The schema's choices when it has them (a disc's):
/// an on and an off is a switch, else a menu. With none (the built-in
/// model), the rules table's row for it on `carrier` decides: a bool or a
/// setting that holds only 0 and 1 is a switch, a row with named values a
/// menu of them (the value `now` added as "n (unnamed)" when no name is its),
/// anything else a number.
fn control_of(id: SettingId, choices: &[(i32, String)], carrier: u8, now: i32) -> Control {
    if !choices.is_empty() {
        return match switch_values(choices) {
            Some((off, on)) => Control::Switch(off, on),
            None => Control::Menu(choices.to_vec()),
        };
    }
    let row = presets::table_row(id, carrier);
    if row.is_some_and(|r| r.kind == rules::settings::Kind::Bool) || presets::setting_bounds(id) == Some((0, 1)) {
        return Control::Switch(0, 1);
    }
    let names = row.map(|r| r.kind.names()).unwrap_or_default();
    if names.is_empty() {
        return Control::Number;
    }
    let mut menu: Vec<(i32, String)> = names.iter().map(|n| (n.value, n.label.to_owned())).collect();
    if !menu.iter().any(|(v, _)| *v == now) {
        menu.push((now, format!("{now} (unnamed)")));
    }
    menu.sort_by_key(|(v, _)| *v);
    Control::Menu(menu)
}

/// A number setting's label: its title, with the unit when the title
/// leaves it out.
fn number_label(title: &str, row: Option<&rules::settings::Row>) -> String {
    let seconds = row.is_some_and(|r| matches!(r.kind, rules::settings::Kind::Seconds { .. }));
    if seconds && !title.to_lowercase().contains("second") {
        format!("{title} (seconds)")
    } else {
        title.to_owned()
    }
}

/// What one frame of the settings typed: a number kept as typed, a commit,
/// or Escape on a field.
#[derive(Default)]
struct Typed {
    text: Option<(SettingId, String)>,
    commit: bool,
    escaped: Option<SettingId>,
}

/// The record's settings by section, each a fold: the first open, and the
/// ones holding a value the preset sets; a section's settings each a
/// control of its own kind. The ones no source names are under Advanced.
fn settings(ui: &Ui, app: &mut App, p: &rules::preset::Preset, actions: &mut Vec<Action>) {
    let drafts = app.game_setup.presets.drafts.clone();
    let mut typed = Typed::default();
    {
        let Some(e) = app.game_setup.presets.editor() else { return };
        let Some(v) = e.current() else { return };
        let carrier = v.game_type().engine() as u8;
        let set = presets::preset_setting_ids(p, carrier);
        let mut unnamed = Vec::new();
        for (n, page) in e.schema().pages_for(v.game_type()).into_iter().enumerate() {
            let shown: Vec<SettingId> = page
                .settings
                .iter()
                .copied()
                .filter(|id| {
                    let named = e.schema().settings.get(id).is_some_and(|d| !presets::unidentified(*id, &d.title));
                    if !named {
                        unnamed.push(*id);
                    }
                    named && v.get(*id).is_some()
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            let open = n == 0 || shown.iter().any(|id| set.contains(&id.0));
            if theme::fold_count(ui, &format!("{}##preset-page-{}", page.title, page.id), shown.len(), open) {
                for id in shown {
                    setting(ui, e, v, id, carrier, &drafts, &mut typed, actions);
                }
            }
        }
        unnamed.retain(|id| v.get(*id).is_some());
        if !unnamed.is_empty() && theme::fold_count(ui, "Unidentified settings##preset-unnamed", unnamed.len(), false) {
            ui.text_wrapped(
                "No source names these yet: the record stores them, so they are kept as numbers. \
                 A name needs the disc's setting definitions.",
            );
            for id in unnamed {
                setting(ui, e, v, id, carrier, &drafts, &mut typed, actions);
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

/// One setting's row: its label, then a switch, a menu of its named
/// values, or a number field that keeps its typed text and says what it
/// holds only while the text is not one of its values.
#[allow(clippy::too_many_arguments)]
fn setting(
    ui: &Ui,
    e: &variants::VariantEditor,
    v: &variants::GameVariant,
    id: SettingId,
    carrier: u8,
    drafts: &BTreeMap<SettingId, String>,
    typed: &mut Typed,
    actions: &mut Vec<Action>,
) {
    let (Some(def), Some(value)) = (e.schema().settings.get(&id), v.get(id)) else { return };
    let choices: Vec<(i32, String)> = def.choices.iter().map(|c| (c.value, c.label.to_string())).collect();
    let control = control_of(id, &choices, carrier, value);
    let label = match control {
        Control::Number => number_label(&def.title, presets::table_row(id, carrier)),
        _ => def.title.clone(),
    };
    ui.align_text_to_frame_padding();
    ui.text(&label);
    ui.same_line_with_pos(LABEL_W);
    let key = format!("preset-set-{}", id.0);
    match control {
        Control::Number => {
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
            if let Some(why) = held.and_then(|t| presets::draft_problem(id, t)) {
                ui.same_line();
                ui.text_colored(theme::ERROR, format!("{why}: Save waits for a correction, Escape puts back {value}"));
            }
        }
        Control::Switch(off, on) => {
            let now = value == on;
            if controls::switch(ui, "", &key, now) {
                edit(actions, PresetEdit::Set { id, value: if now { off } else { on } });
            }
            if !def.help.is_empty() {
                ui.set_item_tooltip(controls::tooltip(&def.help));
            }
        }
        Control::Menu(menu) => {
            let shown = menu.iter().find(|(v, _)| *v == value).map_or_else(|| value.to_string(), |(_, l)| l.clone());
            if let Some(_list) = controls::field_menu_w(ui, &shown, &key, &def.help, MENU_W) {
                for (v, l) in &menu {
                    if controls::option_row(ui, format!("{l}##{key}-{v}"), *v == value) && *v != value {
                        edit(actions, PresetEdit::Set { id, value: *v });
                    }
                }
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
    if !theme::fold_count(ui, "Script options##preset-options", view.options.len(), true) {
        return;
    }
    let label_w = LABEL_W;
    for o in &view.options {
        ui.align_text_to_frame_padding();
        ui.text(if o.label.is_empty() { &o.name } else { &o.label });
        ui.same_line_with_pos(label_w);
        let key = format!("preset-option-{}", o.index);
        match &o.kind {
            OptionKind::Bool => {
                let now = o.value != 0;
                if controls::switch(ui, "", &key, now) {
                    edit(actions, PresetEdit::Option { index: o.index, value: i32::from(!now) });
                }
            }
            OptionKind::Enum { lo, values } => {
                if let Some(_list) = controls::field_menu_w(ui, &o.text(o.value), &key, &o.description, MENU_W) {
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
            }
        }
        if !o.description.is_empty() && ui.is_item_hovered() {
            ui.set_item_tooltip(controls::tooltip(&o.description));
        }
    }
}

#[cfg(test)]
mod tests {
    use variants::record::SettingId;

    use super::{Control, control_of, number_label, switch_values};

    /// Slayer's engine index.
    const SLAYER: u8 = 2;

    /// With no disc, the rules table decides: a bool and a 0 or 1 setting
    /// are switches, named values a menu (an unnamed value kept as
    /// "n (unnamed)"), a count a number.
    #[test]
    fn the_built_in_model_gives_each_setting_its_control() {
        // Motion sensor (a bool) and setting 12 (a flag bit).
        assert_eq!(control_of(SettingId(20), &[], SLAYER, 1), Control::Switch(0, 1));
        assert_eq!(control_of(SettingId(12), &[], SLAYER, 0), Control::Switch(0, 1));
        // Shields: every value named.
        let Control::Menu(shields) = control_of(SettingId(19), &[], SLAYER, 0) else { panic!("shields is a menu") };
        assert_eq!(shields.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>(), ["Normal", "None", "Overshields"]);
        // Light vehicle 0 has no name: it is listed as itself.
        let Control::Menu(light) = control_of(SettingId(76), &[], SLAYER, 0) else { panic!("a vehicle set is a menu") };
        assert_eq!(light.first(), Some(&(0, "0 (unnamed)".to_owned())));
        assert!(light.iter().any(|(v, l)| *v == 1 && l == "Warthog"));
        // Score to win and the time limit are numbers.
        assert_eq!(control_of(SettingId(2), &[], SLAYER, 25), Control::Number);
        assert_eq!(control_of(SettingId(10), &[], SLAYER, 480), Control::Number);
        // A disc's choices win.
        let disc = [(0, "Off".to_owned()), (1, "On".to_owned())];
        assert_eq!(control_of(SettingId(10), &disc, SLAYER, 0), Control::Switch(0, 1));
    }

    #[test]
    fn a_time_says_its_unit_once() {
        let respawn = crate::app::game_setup::presets::table_row(SettingId(17), SLAYER);
        assert_eq!(number_label("Respawn time", respawn), "Respawn time (seconds)");
        assert_eq!(number_label("Respawn time (seconds)", respawn), "Respawn time (seconds)");
        assert_eq!(number_label("Lives per round", None), "Lives per round");
    }

    #[test]
    fn an_on_and_an_off_is_a_switch_in_either_order() {
        assert_eq!(switch_values(&[(0, "Off".into()), (1, "On".into())]), Some((0, 1)));
        assert_eq!(switch_values(&[(1, "Yes".into()), (0, "No".into())]), Some((0, 1)));
        assert_eq!(switch_values(&[(0, "Low".into()), (1, "High".into())]), None);
    }
}
