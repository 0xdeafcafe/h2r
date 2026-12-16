//! The game type page's Presets lens (docs/apps/studio/game-setup.md,
//! "Presets lens"): the open `.rules` file's presets, a list at the left,
//! and the selected one's form beside it. Every change of the form is
//! written into the script's text as one step; the page head's Save saves
//! the file, rules and presets together.
//!
//! ```text
//! Presets 2 ─────────────       │ Pro  Sets 1 value     [▶ Playtest] [Export…] [⋯]
//! ▌Pro              1 value     │ Name          [Pro            ]
//!  Team Pro         5 values    │ About         [Fifty kills.                       ]
//! [+ New preset] [Import…]      │ ▾ Match options 6
//!                               │ ▌Score to win          [50]  ↺
//!                               │  Time limit (seconds)  [480]
//!                               │ ▾ Weapon options 8
//!                               │  Starting weapon       [Magnum …]
//!                               │  Grenades on map       (●)
//! ```
//!
//! A value the preset sets has the accent bar at its left, a bright label
//! and ↺, which puts back the game type's own value; the rest are the game
//! type's, their labels dim. A choice of more than [`LONG_MENU`] names
//! opens a searchable picker, never a long menu.
use std::collections::BTreeMap;

use dear_imgui_rs::{Key, Ui};
use variants::panel::OptionKind;
use variants::record::SettingId;

use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_type::Lens;
use crate::app::game_setup::presets::{self, PresetEdit};
use crate::app::{Action, App};
use crate::theme::{self, ButtonKind, icon};
use crate::ui::controls::{self, drawer};
use crate::ui::states;

/// A number's field (`sheet::S`).
const NUMBER_W: f32 = 96.0;
/// A choice's or a name's field at most (`sheet::VALUE`).
const VALUE_W: f32 = 280.0;
/// The About line's field at most (`sheet::WIDE`).
const WIDE_W: f32 = 560.0;
/// The most names a choice lists as a menu; past it, a searchable picker.
const LONG_MENU: usize = 10;
/// The gap between a control and its row's ↺.
const RESET_GAP: f32 = 6.0;

const DELETE_POPUP: &str = "Delete preset###preset-delete";
const MORE_MENU: &str = "##preset-more-menu";
const PICK_POPUP: &str = "Choose a value###preset-pick";

/// The lens's own state between frames: the text of the Name and About
/// fields while they are typed in, the script options' typed numbers, and
/// the long choice being picked.
#[derive(Default)]
pub struct PresetsUi {
    name: Option<Held>,
    about: Option<Held>,
    options: BTreeMap<usize, String>,
    delete: bool,
    pick: Option<Pick>,
}

/// A long choice open in the picker: what it sets, its names, the value
/// it holds and the search typed.
struct Pick {
    /// The preset it was opened on: another shown under it closes it.
    preset: Option<String>,
    target: Target,
    title: String,
    menu: Vec<(i32, String)>,
    now: i32,
    query: String,
}

/// What a value picked sets.
#[derive(Clone, Copy)]
enum Target {
    Setting(SettingId),
    Option(usize),
}

impl Target {
    fn edit(self, value: i32) -> PresetEdit {
        match self {
            Self::Setting(id) => PresetEdit::Set { id, value },
            Self::Option(index) => PresetEdit::Option { index, value },
        }
    }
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
        let failure = crate::app::panel_state::Failure::new("This game type's script has an error, so its presets can't be read", why);
        if states::error_action(ui, &failure, "Show in Rules") {
            actions.push(Action::GameSetup(SetupAction::Lens(Lens::Rules)));
        }
        return;
    }
    let listed = app.presets_listed();
    let avail = ui.content_region_avail();
    let list_w = (avail[0] * 0.26).clamp(200.0, 280.0);
    theme::inset_pane(ui, "##presets-list", [list_w, 0.0], || list(ui, app, &listed, dialogs, actions));
    drawer::beside(ui);
    theme::inset_pane(ui, "##presets-form", [0.0, 0.0], || {
        if listed.is_empty() {
            // The list is quiet: this is the page's one question.
            if drawer::empty(
                ui,
                icon::SLIDERS,
                "No presets yet",
                "A preset is a named set of this game type's values. Players pick it like a game variant",
                Some(("New preset", "preset-new-empty")),
            ) {
                edit(actions, PresetEdit::New);
            }
        } else {
            form(ui, app, st, dialogs, actions);
        }
    });
    delete_dialog(ui, app, st, actions);
    pick_dialog(ui, st, app.game_setup.presets.selected.as_deref(), actions);
}

fn import_button(ui: &Ui, row: &mut controls::ActionGroup, dialogs: bool, id: &str, actions: &mut Vec<Action>) {
    let off = (!dialogs).then_some("Open Studio's window to pick a file");
    if row.action_off("Import\u{2026}", id, off) {
        if let Some(path) = rfd::FileDialog::new().add_filter("Game variant", &[variants::portable::EXTENSION]).pick_file() {
            edit(actions, PresetEdit::Import(path));
        }
    }
    if off.is_none() {
        ui.set_item_tooltip("Make a preset from a .h2variant file");
    }
}

/// The presets, a row each with how many values it sets; New and Import
/// under them.
fn list(ui: &Ui, app: &App, listed: &[presets::Listed], dialogs: bool, actions: &mut Vec<Action>) {
    drawer::section(ui, "Presets", Some(listed.len()));
    let selected = app.game_setup.presets.selected.clone();
    for p in listed {
        let on = selected.as_deref() == Some(p.name.as_str());
        let id = format!("{}###preset-{}", p.name, p.name);
        let meta = p.values_text();
        let mut row = drawer::Row::new(&id, &p.name).meta(&meta, theme::FAINT).selected(on);
        if let Some(about) = &p.about {
            row = row.tip(about);
        }
        if row.draw(ui).clicked && !on {
            edit(actions, PresetEdit::Select(p.name.clone()));
        }
    }
    ui.spacing();
    let full = listed.len() >= rules::preset::MAX_PRESETS;
    let off = full.then(|| format!("A game type holds at most {} presets", rules::preset::MAX_PRESETS));
    controls::action_group(ui, |row| {
        if row.action_off(&format!("{} New preset", icon::PLUS), "preset-new", off.as_deref()) {
            edit(actions, PresetEdit::New);
        }
        import_button(row.ui(), row, dialogs, "preset-import", actions);
    });
}

/// Every label the form shows, for its one label column.
fn form_labels(app: &mut App) -> Vec<String> {
    let mut labels = vec!["Name".to_owned(), "About".to_owned()];
    let ir = app.presets_parsed().ir.clone();
    let Some(e) = app.game_setup.presets.editor() else { return labels };
    let Some(v) = e.current() else { return labels };
    let carrier = v.game_type().engine() as u8;
    for page in e.schema().pages_for(v.game_type()) {
        for id in &page.settings {
            if let Some(def) = e.schema().settings.get(id) {
                labels.push(number_label(&def.title, presets::table_row(*id, carrier)));
            }
        }
    }
    if let Some(ir) = ir {
        for o in variants::panel::script_view(&ir, v).options {
            labels.push(if o.label.is_empty() { o.name.clone() } else { o.label.clone() });
        }
    }
    labels
}

/// The selected preset: its head and commands, Name and About, then its
/// settings by page and the script's options, every value on one column.
fn form(ui: &Ui, app: &mut App, st: &mut PresetsUi, dialogs: bool, actions: &mut Vec<Action>) {
    let Some(p) = app.preset_selected() else {
        states::empty(ui, "Select a preset. Its values show here");
        return;
    };
    head(ui, app, &p, dialogs, st, actions);
    let labels = form_labels(app);
    let fields: Vec<(&str, &str)> = labels.iter().map(|l| (l.as_str(), "")).collect();
    let column = controls::section_column(ui, &fields).max(96.0);
    let room = (ui.content_region_avail()[0] - column).max(120.0);
    let left = ui.cursor_pos()[0];
    ui.align_text_to_frame_padding();
    ui.text_colored(theme::DIM, "Name");
    ui.same_line_with_pos(left + column);
    if let Some(name) = commit_field(ui, "##preset-name", room.min(VALUE_W), &mut st.name, &p.name) {
        edit(actions, PresetEdit::Rename(name));
    }
    ui.set_item_tooltip("Type a new name, then Enter");
    ui.align_text_to_frame_padding();
    ui.text_colored(theme::DIM, "About");
    ui.same_line_with_pos(left + column);
    let about = p.about.clone().unwrap_or_default();
    if let Some(text) = commit_field(ui, "##preset-about", room.min(WIDE_W), &mut st.about, &about) {
        edit(actions, PresetEdit::About(text));
    }
    ui.set_item_tooltip("One line players see under its name");
    ui.spacing();
    if let Some(why) = app.game_setup.presets.refused.clone() {
        states::failed(ui, "These values don't make a game variant", why);
        return;
    }
    if let Some(note) = app.game_setup.presets.note {
        let (title, detail) = if note == editor_core::variant_sources::NO_DISC {
            ("Built-in settings", "Open a disc for the game's own names and ranges")
        } else {
            ("Settings", note)
        };
        controls::notice(ui, icon::INFO, title, detail, None);
        ui.spacing();
    }
    settings(ui, app, &p, column, st, actions);
    options(ui, app, &p, column, st, actions);
}

/// The preset's name and what it sets, then Playtest, Export and the menu
/// of Duplicate and Delete.
fn head(ui: &Ui, app: &App, p: &rules::preset::Preset, dialogs: bool, st: &mut PresetsUi, actions: &mut Vec<Action>) {
    let no_level = (!app.session.is_open()).then_some("Open a level first: the game plays it there");
    let no_picker = (!dialogs).then_some("Open Studio's window to pick a file");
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
        let count = match p.len() {
            0 => "Sets nothing yet".to_owned(),
            n => format!("Sets {}", presets::values_text(n)),
        };
        let w = row.ui().calc_text_size(&count)[0];
        row.item(w, |ui| {
            ui.align_text_to_frame_padding();
            ui.text_colored(theme::DIM, &count);
        });
        if row.action_off(&format!("{} Playtest", icon::PLAY), "preset-playtest", no_level) {
            edit(actions, PresetEdit::Playtest);
        }
        if no_level.is_none() {
            row.ui().set_item_tooltip("Play this preset on the open level");
        }
        if row.action_off("Export\u{2026}", "preset-export", no_picker)
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Game variant", &[variants::portable::EXTENSION])
                .set_file_name(format!("{}.{}", p.name, variants::portable::EXTENSION))
                .save_file()
        {
            edit(actions, PresetEdit::Export(path));
        }
        if no_picker.is_none() {
            row.ui().set_item_tooltip("Save it as a .h2variant file for a playlist or Live");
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
            if row.button("Cancel###preset-delete-no", ButtonKind::Secondary) {
                answer = Some(false);
            }
            if row.button("Delete###preset-delete-yes", ButtonKind::Danger) {
                answer = Some(true);
            }
        });
        answer.is_some()
    });
    if answer == Some(true) {
        edit(actions, PresetEdit::Delete);
    }
    st.delete = want && answer.is_none();
}

/// The names that stand for no one choice (the map's own, none, a random
/// one): a long choice lists them first, under General.
fn general(label: &str) -> bool {
    matches!(label.to_ascii_lowercase().as_str(), "map default" | "none" | "random" | "random set" | "default" | "off")
}

/// The picker of a long choice: a search, then General's names and the
/// rest from A to Z, the current one marked. A pick sets it and closes.
fn pick_dialog(ui: &Ui, st: &mut PresetsUi, selected: Option<&str>, actions: &mut Vec<Action>) {
    let Some(pick) = st.pick.as_mut() else { return };
    if !ui.is_popup_open(PICK_POPUP) {
        pick.preset = selected.map(str::to_owned);
        ui.open_popup(PICK_POPUP);
    }
    // Another preset shown under it (an undo, the agent API) closes it:
    // the value picked would land on that one.
    let stale = pick.preset.as_deref() != selected;
    let mut open = true;
    let mut picked = None;
    if let Some(_modal) = controls::auto_dialog(ui, PICK_POPUP, Some(&mut open)) {
        if stale {
            ui.close_current_popup();
            st.pick = None;
            return;
        }
        controls::readout(ui, &pick.title, None);
        let width = controls::dialog_width(ui, 320.0);
        ui.set_next_item_width(width);
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        ui.input_text("##preset-pick-search", &mut pick.query).hint("Search").build();
        let words: Vec<String> = pick.query.split_whitespace().map(str::to_lowercase).collect();
        let matches = |l: &str| words.iter().all(|w| l.to_lowercase().contains(w.as_str()));
        let mut rest: Vec<&(i32, String)> = pick.menu.iter().filter(|(_, l)| !general(l) && matches(l)).collect();
        rest.sort_by_key(|(_, l)| l.to_lowercase());
        let first: Vec<&(i32, String)> = pick.menu.iter().filter(|(_, l)| general(l) && matches(l)).collect();
        let rows = first.len() + rest.len() + 2;
        theme::bounded_list(ui, "##preset-pick-list", width, theme::row_h(), rows, 14, || {
            for (title, group) in [("General", &first), ("A to Z", &rest)] {
                if group.is_empty() {
                    continue;
                }
                drawer::section(ui, title, Some(group.len()));
                for (v, l) in group.iter() {
                    if controls::option_row(ui, format!("{l}##preset-pick-{v}"), *v == pick.now) {
                        picked = Some(*v);
                    }
                }
            }
            if first.is_empty() && rest.is_empty() {
                controls::readout(ui, "Nothing matches", Some(theme::FAINT));
            }
        });
        if picked.is_some() || ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        }
    }
    if let Some(v) = picked
        && v != pick.now
    {
        edit(actions, pick.target.edit(v));
    }
    if picked.is_some() || !open || !ui.is_popup_open(PICK_POPUP) {
        st.pick = None;
    }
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

/// A row's start: the change bar in the gutter left of it while the
/// preset sets the value, then its label, bright when set and dim when the
/// value is the game type's own, cut to `column` (whole on hover). Leaves
/// the cursor at the value's column.
fn row_label(ui: &Ui, label: &str, set: bool, column: f32) {
    let left = ui.cursor_pos()[0];
    ui.align_text_to_frame_padding();
    let [x, y] = ui.cursor_screen_pos();
    if set {
        let h = theme::control_h();
        theme::paint().add_rect([x - 6.0, y], [x - 4.0, y + h], theme::ACCENT).filled(true).build();
    }
    let room = (column - 8.0).max(24.0);
    let shown = controls::fit_text(ui, label, room);
    ui.text_colored(if set { theme::TEXT } else { theme::DIM }, &shown);
    if shown != label && ui.is_item_hovered() {
        ui.set_item_tooltip(label);
    }
    ui.same_line_with_pos(left + column);
}

/// ↺ after a value the preset sets: a click puts back the game type's own
/// value `was` (said in its tip), which takes the line out of the preset.
fn reset_button(ui: &Ui, key: &str, was: &str) -> bool {
    ui.same_line_with_spacing(0.0, RESET_GAP);
    let size = theme::control_h();
    theme::icon_button_sized(ui, icon::UNDO, &format!("{key}-reset"), &format!("Use the game type's own value: {was}"), false, size)
}

/// A choice's control: a menu of its names, or past [`LONG_MENU`] names a
/// picker field that opens the searchable picker.
#[allow(clippy::too_many_arguments)]
fn choice_field(ui: &Ui, st: &mut PresetsUi, target: Target, title: &str, menu: &[(i32, String)], now: i32, key: &str, help: &str, width: f32, actions: &mut Vec<Action>) {
    let shown = menu.iter().find(|(v, _)| *v == now).map_or_else(|| now.to_string(), |(_, l)| l.clone());
    if menu.len() > LONG_MENU {
        if theme::field_button(ui, key, &shown, theme::Trail::Ellipsis, width) {
            st.pick = Some(Pick { preset: None, target, title: title.to_owned(), menu: menu.to_vec(), now, query: String::new() });
        }
        if !help.is_empty() {
            ui.set_item_tooltip(controls::tooltip(help));
        }
        return;
    }
    if let Some(_list) = controls::field_menu_w(ui, title, &shown, key, help, width) {
        for (v, l) in menu {
            if controls::option_row(ui, format!("{l}##{key}-{v}"), *v == now) && *v != now {
                edit(actions, target.edit(*v));
            }
        }
    }
}

/// The record's settings by section, each a fold: the first open, and the
/// ones holding a value the preset sets; a section's settings each a
/// control of its own kind. A setting no source names (`Setting <n>`) is
/// not shown: the form leaves its value as the preset has it, and the Rules
/// lens shows any line that sets one.
fn settings(ui: &Ui, app: &mut App, p: &rules::preset::Preset, column: f32, st: &mut PresetsUi, actions: &mut Vec<Action>) {
    let drafts = app.game_setup.presets.drafts.clone();
    let defaults = app.preset_defaults().cloned();
    let mut typed = Typed::default();
    {
        let Some(e) = app.game_setup.presets.editor() else { return };
        let Some(v) = e.current() else { return };
        let carrier = v.game_type().engine() as u8;
        let set = presets::preset_setting_ids(p, carrier);
        for (n, page) in e.schema().pages_for(v.game_type()).into_iter().enumerate() {
            let shown: Vec<SettingId> = page
                .settings
                .iter()
                .copied()
                .filter(|id| {
                    let named = e.schema().settings.get(id).is_some_and(|d| !presets::unidentified(*id, &d.title));
                    named && v.get(*id).is_some()
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            let sets = shown.iter().filter(|id| set.contains(&id.0)).count();
            let open = n == 0 || sets > 0;
            if theme::fold_count(ui, &format!("{}##preset-page-{}", page.title, page.id), shown.len(), open) {
                for id in shown {
                    let row = Row { id, carrier, set: set.contains(&id.0), was: defaults.as_ref().and_then(|d| d.get(id)), column };
                    setting(ui, e, v, &row, &drafts, &mut typed, st, actions);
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

/// One setting's place in the form: what it is, whether the preset sets
/// it, the game type's own value, and the label column.
struct Row {
    id: SettingId,
    carrier: u8,
    set: bool,
    was: Option<i32>,
    column: f32,
}

/// One setting's row: its label, then a switch, its named values, or a
/// number field that keeps its typed text and says under it what it holds
/// only while the text is not one of its values; ↺ when the preset sets it.
#[allow(clippy::too_many_arguments)]
fn setting(
    ui: &Ui,
    e: &variants::VariantEditor,
    v: &variants::GameVariant,
    row: &Row,
    drafts: &BTreeMap<SettingId, String>,
    typed: &mut Typed,
    st: &mut PresetsUi,
    actions: &mut Vec<Action>,
) {
    let id = row.id;
    let (Some(def), Some(value)) = (e.schema().settings.get(&id), v.get(id)) else { return };
    let choices: Vec<(i32, String)> = def.choices.iter().map(|c| (c.value, c.label.to_string())).collect();
    let control = control_of(id, &choices, row.carrier, value);
    let label = match control {
        Control::Number => number_label(&def.title, presets::table_row(id, row.carrier)),
        _ => def.title.clone(),
    };
    row_label(ui, &label, row.set, row.column);
    let room = (ui.content_region_avail()[0] - theme::control_h() - RESET_GAP).max(NUMBER_W);
    let key = format!("preset-set-{}", id.0);
    let mut problem = None;
    match &control {
        Control::Number => {
            let held = drafts.get(&id).map(String::as_str);
            let mut text = held.map_or_else(|| value.to_string(), str::to_owned);
            ui.set_next_item_width(NUMBER_W);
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
            problem = held.and_then(|t| presets::draft_problem(id, t));
        }
        Control::Switch(off, on) => {
            let now = value == *on;
            if controls::switch(ui, "", &key, now) {
                edit(actions, PresetEdit::Set { id, value: if now { *off } else { *on } });
            }
            if !def.help.is_empty() {
                ui.set_item_tooltip(controls::tooltip(&def.help));
            }
        }
        Control::Menu(menu) => {
            choice_field(ui, st, Target::Setting(id), &label, menu, value, &key, &def.help, room.min(VALUE_W), actions);
        }
    }
    if row.set
        && let Some(was) = row.was
        && was != value
    {
        let text = match &control {
            Control::Switch(_, on) => if was == *on { "On" } else { "Off" }.to_owned(),
            Control::Menu(menu) => menu.iter().find(|(v, _)| *v == was).map_or_else(|| was.to_string(), |(_, l)| l.clone()),
            Control::Number => was.to_string(),
        };
        if reset_button(ui, &key, &text) {
            edit(actions, PresetEdit::Set { id, value: was });
        }
    }
    if let Some(why) = problem {
        controls::field_note(ui, &format!("{why}. Esc puts back {value}"), row.column, Some(theme::ERROR));
    }
}

/// The script's own options, in its terms: a switch, its named values, or
/// a number committed on Enter; ↺ when the preset sets one.
fn options(ui: &Ui, app: &mut App, p: &rules::preset::Preset, column: f32, st: &mut PresetsUi, actions: &mut Vec<Action>) {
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
    for o in &view.options {
        let label = if o.label.is_empty() { o.name.clone() } else { o.label.clone() };
        let set = p.options.iter().any(|(n, _)| *n == o.name);
        row_label(ui, &label, set, column);
        let room = (ui.content_region_avail()[0] - theme::control_h() - RESET_GAP).max(NUMBER_W);
        let key = format!("preset-option-{}", o.index);
        let mut problem = None;
        match &o.kind {
            OptionKind::Bool => {
                let now = o.value != 0;
                if controls::switch(ui, "", &key, now) {
                    edit(actions, PresetEdit::Option { index: o.index, value: i32::from(!now) });
                }
            }
            OptionKind::Enum { lo, values } => {
                let menu: Vec<(i32, String)> = values.iter().enumerate().map(|(i, n)| (lo + i as i32, n.clone())).collect();
                choice_field(ui, st, Target::Option(o.index), &label, &menu, o.value, &key, &o.description, room.min(VALUE_W), actions);
            }
            OptionKind::Int { lo, hi } => {
                let mut text = st.options.get(&o.index).cloned().unwrap_or_else(|| o.value.to_string());
                ui.set_next_item_width(NUMBER_W);
                if ui.input_text(format!("##{key}"), &mut text).build() {
                    st.options.insert(o.index, text.clone());
                }
                let escaped = ui.is_item_deactivated() && ui.is_key_pressed(Key::Escape);
                if escaped {
                    st.options.remove(&o.index);
                } else if ui.is_item_deactivated_after_edit()
                    && let Some(typed) = st.options.get(&o.index).cloned()
                {
                    match typed.trim().parse::<i32>() {
                        Ok(value) if (*lo..=*hi).contains(&value) => {
                            st.options.remove(&o.index);
                            edit(actions, PresetEdit::Option { index: o.index, value });
                        }
                        _ => {}
                    }
                }
                if let Some(typed) = st.options.get(&o.index)
                    && !typed.trim().parse::<i32>().is_ok_and(|n| (*lo..=*hi).contains(&n))
                {
                    problem = Some(format!("A whole number from {lo} to {hi}. Esc puts back {}", o.value));
                }
            }
        }
        if !o.description.is_empty() && ui.is_item_hovered() {
            ui.set_item_tooltip(controls::tooltip(&o.description));
        }
        if set && o.default != o.value && reset_button(ui, &key, &o.text(o.default)) {
            edit(actions, PresetEdit::Option { index: o.index, value: o.default });
        }
        if let Some(why) = problem {
            controls::field_note(ui, &why, column, Some(theme::ERROR));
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
        // Light vehicle 0 is the map's own; a value the table does not
        // name (4) is listed as itself.
        let Control::Menu(light) = control_of(SettingId(76), &[], SLAYER, 0) else { panic!("a vehicle set is a menu") };
        assert_eq!(light.first(), Some(&(0, "Map Default".to_owned())));
        assert!(light.iter().any(|(v, l)| *v == 1 && l == "Warthog"));
        let Control::Menu(odd) = control_of(SettingId(76), &[], SLAYER, 4) else { panic!("a vehicle set is a menu") };
        assert!(odd.contains(&(4, "4 (unnamed)".to_owned())), "{odd:?}");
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
