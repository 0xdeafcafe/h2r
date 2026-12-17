//! The game type page's Presets lens (docs/apps/studio/game-setup.md,
//! "Presets lens"): the open `.rules` file's presets, a list at the left,
//! and the selected one's form beside it. Every change of the form is
//! written into the script's text as one step; the page head's Save saves
//! the file, rules and presets together.
//!
//! ```text
//! Presets 2 ─────────────       │ Long rush  [All 30|Changed 5]   [▶ Playtest] [Export…] [⋯]
//! ▌Pro              1 value     │ First to 50 · Overshields · Magnum · Motion sensor off · Ghost
//!  Long rush        5 values    │ Name          [Long rush      ]
//! [+ New preset] [Start from…]  │ About         [                                   ]
//!                               │ ▾ Match options 5
//!                               │  Rounds                [1 round      ▾]
//!                               │ ▌Score to win          [50]                  ↺ Default 25
//!                               │  Time limit (seconds)  [480]  8 minutes
//!                               │ ▾ Player options 9
//!                               │  Lives per round       [0]    Unlimited
//! ```
//!
//! A value the preset sets has the accent bar at its left, a bright label,
//! and in one column after the controls ↺, which puts back the game type's
//! own value, and that value, dim; the rest are the game type's, their
//! labels dim. Changed shows only the values the preset sets. A number
//! whose value means more than itself says so beside it. A choice of more
//! than [`LONG_MENU`] names opens a searchable picker, never a long menu.
use std::collections::BTreeMap;

use dear_imgui_rs::{InputTextMultilineFlags, Key, Ui};
use variants::panel::OptionKind;
use variants::record::SettingId;

use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_type::Lens;
use crate::app::game_setup::presets::{self, PresetEdit};
use crate::app::panel_state::Fix;
use crate::app::{Action, App};
use crate::theme::{self, ButtonKind, Fonts, icon};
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
/// The gap between the values' column and the ↺ column.
const RESET_GAP: f32 = 12.0;
/// The lines of the script shown above an error's.
const EXCERPT_BEFORE: u32 = 2;

const DELETE_POPUP: &str = "Delete preset###preset-delete";
const MORE_MENU: &str = "##preset-more-menu";
const START_MENU: &str = "##preset-start-menu";
const PICK_POPUP: &str = "Choose a value###preset-pick";

/// The lens's own state between frames: the text of the Name and About
/// fields while they are typed in, the script options' typed numbers, the
/// long choice being picked, and whether only the changed values show.
#[derive(Default)]
pub struct PresetsUi {
    name: Option<Held>,
    about: Option<Held>,
    options: BTreeMap<usize, String>,
    delete: bool,
    pick: Option<Pick>,
    /// Changed: only the values the preset sets.
    changed_only: bool,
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

/// About's editor: two lines tall, its words wrapped, so a sentence reads
/// whole as it is typed. Enter commits it (one line: a new line is never
/// typed), Escape puts back what it was. The text to commit, as
/// [`commit_field`].
fn commit_about(ui: &Ui, width: f32, held: &mut Option<Held>, now: &str) -> Option<String> {
    let h = held.get_or_insert_with(|| Held { from: now.to_owned(), text: now.to_owned() });
    if h.from != now {
        *h = Held { from: now.to_owned(), text: now.to_owned() };
    }
    let pad = ui.clone_style().frame_padding()[1];
    let height = 2.0 * ui.text_line_height() + 2.0 * pad;
    ui.input_text_multiline("##preset-about", &mut h.text, [width, height])
        .flags(InputTextMultilineFlags::WORD_WRAP | InputTextMultilineFlags::CTRL_ENTER_FOR_NEW_LINE)
        .build();
    if ui.is_item_deactivated() && ui.is_key_pressed(Key::Escape) {
        h.text = now.to_owned();
        return None;
    }
    let text = h.text.replace(['\r', '\n'], " ");
    (ui.is_item_deactivated_after_edit() && text != now).then_some(text)
}

/// The lens: the script's error first when it has one, else the list and
/// the form.
pub fn lens(ui: &Ui, app: &mut App, fonts: &Fonts, st: &mut PresetsUi, dialogs: bool, actions: &mut Vec<Action>) {
    app.presets_sync();
    if let Some((message, at)) = app.presets_parsed().error.clone() {
        script_error(ui, app, fonts, &message, at, actions);
        return;
    }
    let listed = app.presets_listed();
    let all = app.presets_parsed().presets.clone();
    let counts = shown_values(app, &all);
    let avail = ui.content_region_avail();
    let list_w = (avail[0] * 0.26).clamp(200.0, 280.0);
    theme::inset_pane(ui, "##presets-list", [list_w, 0.0], || list(ui, app, &listed, counts.as_deref(), dialogs, actions));
    drawer::beside(ui);
    theme::inset_pane(ui, "##presets-form", [0.0, 0.0], || {
        if listed.is_empty() {
            // The page's one question: New preset, or where to start one.
            let labels = ["New preset###preset-new-empty", "Start from\u{2026}###preset-start-empty"];
            let hint = "A preset is a named set of this game type's values. Players pick it like a game variant";
            let centre = Some(ui.content_region_avail()[1]);
            match theme::empty_state_actions(ui, icon::SLIDERS, "No presets yet", hint, &labels, centre) {
                Some(0) => edit(actions, PresetEdit::New),
                Some(_) => controls::open_popup_below(ui, START_MENU),
                None => {}
            }
            start_menu(ui, &listed, dialogs, actions);
        } else {
            form(ui, app, st, dialogs, actions);
        }
    });
    delete_dialog(ui, app, st, actions);
    pick_dialog(ui, st, app.game_setup.presets.selected.as_deref(), actions);
}

/// The widest the error view goes: the message, Go to line at its right
/// and the lines under it read as one block, not spread over the lens,
/// while a long line has the room it can get.
const ERROR_W: f32 = 1200.0;
/// The excerpt's code size: larger than the log's, so the line and its
/// caret read at a glance.
const EXCERPT_SIZE: f32 = 15.0;

thread_local! {
    /// Where the excerpt last put the caret in sight: the error's line
    /// and column and the well's width. Another diagnostic or a resize
    /// scrolls it back into sight; a scroll of the reader's own stays.
    static EXCERPT_AT: std::cell::Cell<Option<(u32, u32, i32)>> = const { std::cell::Cell::new(None) };
}

/// The script's first error, before anything else: what it is and where,
/// the lines it is on, and Go to line, which shows it in the Rules lens.
/// One column at most [`ERROR_W`] wide holds them.
fn script_error(ui: &Ui, app: &mut App, fonts: &Fonts, message: &str, at: Option<(u32, u32)>, actions: &mut Vec<Action>) {
    let title = match at {
        Some((line, _)) => format!("Line {line}: {message}"),
        None => message.to_owned(),
    };
    let detail = "The presets can't be read until the script builds. Fix it in Rules";
    let action = match at {
        Some((line, _)) => (format!("Go to line {line}"), "presets-error-goto"),
        None => ("Show in Rules".to_owned(), "presets-error-rules"),
    };
    let mut go = false;
    let text = &app.rules.text;
    controls::page_column(ui, "##presets-error", ERROR_W, || {
        go = controls::view_state(ui, controls::ViewState::Failed, &title, detail, Some((&action.0, action.1)));
        if let Some((line, col)) = at {
            ui.spacing();
            excerpt(ui, fonts, text, line, col);
        }
    });
    if go {
        if let Some((line, col)) = at {
            app.rules.jump(byte_at(&app.rules.text, line, col));
        }
        actions.push(Action::GameSetup(SetupAction::Lens(Lens::Rules)));
    }
}

/// The byte of `text` at `line` and `col` (from 1; a column counts
/// characters), or the end of the text past it.
fn byte_at(text: &str, line: u32, col: u32) -> usize {
    let mut start = 0;
    for (n, l) in text.split_inclusive('\n').enumerate() {
        if n + 1 == line as usize {
            let into = l.char_indices().nth(col.saturating_sub(1) as usize).map_or(l.trim_end_matches('\n').len(), |(i, _)| i);
            return start + into;
        }
        start += l.len();
    }
    text.len()
}

/// The script's lines up to `line`, numbered, in the code font: the
/// error's own bright with a caret under `col`, the ones before it dim.
/// The well is the column's width; a line longer than it scrolls
/// sideways in it, with the caret brought into sight when it opens, when
/// the error moves and when the width changes ([`EXCERPT_AT`]).
fn excerpt(ui: &Ui, fonts: &Fonts, text: &str, line: u32, col: u32) {
    let lines: Vec<&str> = text.split('\n').collect();
    let last = (line as usize).min(lines.len()).max(1);
    let first = last.saturating_sub(EXCERPT_BEFORE as usize).max(1);
    let _font = ui.push_font_with_size(Some(fonts.code), EXCERPT_SIZE);
    let number_w = ui.calc_text_size(format!("{last}"))[0] + 16.0;
    let widest = (first..=last).map(|n| ui.calc_text_size(lines.get(n - 1).copied().unwrap_or(""))[0]).fold(0.0, f32::max);
    let w = ui.content_region_avail()[0];
    let pad = 12.0;
    let bar = if pad * 2.0 + number_w + widest > w { ui.clone_style().scrollbar_size() } else { 0.0 };
    let rows = (last - first + 2) as f32;
    let h = rows * ui.text_line_height_with_spacing() + pad + bar;
    // A well behind the lines, as the Rules lens's text sits in.
    let [x, y] = ui.cursor_screen_pos();
    theme::paint().add_rect([x, y], [x + w, y + h], theme::INPUT).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
    theme::code_pane(ui, "##presets-error-lines", h, || {
        ui.set_cursor_pos([ui.cursor_pos()[0], ui.cursor_pos()[1] + pad * 0.5]);
        let left = ui.cursor_pos()[0] + pad;
        for n in first..=last {
            let body = lines.get(n - 1).copied().unwrap_or("").trim_end_matches('\r');
            let here = n == line as usize;
            ui.set_cursor_pos([left, ui.cursor_pos()[1]]);
            ui.text_colored(if here { theme::ERROR } else { theme::FAINT }, format!("{n:>width$}", width = format!("{last}").len()));
            ui.same_line_with_pos(left + number_w);
            ui.text_colored(if here { theme::TEXT } else { theme::DIM }, if body.is_empty() { " " } else { body });
            if here {
                // The caret under the column the error is at.
                let before: String = body.chars().take(col.saturating_sub(1) as usize).collect();
                let at = left + number_w + ui.calc_text_size(&before)[0];
                ui.set_cursor_pos([at, ui.cursor_pos()[1]]);
                ui.text_colored(theme::ERROR, "^");
                let key = (line, col, w.round() as i32);
                if ui.is_window_appearing() || EXCERPT_AT.with(std::cell::Cell::get) != Some(key) {
                    EXCERPT_AT.with(|c| c.set(Some(key)));
                    // The caret mid-well, the text before and after it in sight.
                    ui.set_scroll_x(if at + pad > w { (at - w * 0.5).max(0.0) } else { 0.0 });
                }
            }
        }
        // The lines' right edge, so the pane scrolls to their end.
        ui.same_line_with_pos(left + number_w + widest + pad);
        ui.dummy([1.0, 1.0]);
    });
}

/// Start from…'s menu: the game type's own values (a new preset), a copy
/// of one of the file's presets, or a `.h2variant` file.
fn start_menu(ui: &Ui, listed: &[presets::Listed], dialogs: bool, actions: &mut Vec<Action>) {
    let Some(_menu) = controls::begin_popup_below(ui, START_MENU) else { return };
    if ui.selectable("The game type's own values##preset-start-own") {
        edit(actions, PresetEdit::New);
    }
    for p in listed {
        if ui.selectable(format!("A copy of {}##preset-start-copy-{}", p.name, p.name)) {
            edit(actions, PresetEdit::Select(p.name.clone()));
            edit(actions, PresetEdit::Duplicate);
        }
    }
    let off = (!dialogs).then_some("Open Studio's window to pick a file");
    let picked = {
        let _off = theme::off(ui, off);
        ui.selectable("A .h2variant file\u{2026}##preset-start-import")
    };
    if picked
        && off.is_none()
        && let Some(path) = crate::ui::file_dialog::FileDialog::new().add_filter("Game variant", &[variants::portable::EXTENSION]).pick_file()
    {
        edit(actions, PresetEdit::Import(path));
    }
}

/// The presets, a row each with how many values it changes, counted as the
/// form's Changed counts them (`counts`; while the form has no record, the
/// values its text sets); New and Start from under them while there is one
/// (with none, the form's empty state holds them).
fn list(ui: &Ui, app: &App, listed: &[presets::Listed], counts: Option<&[Shown]>, dialogs: bool, actions: &mut Vec<Action>) {
    drawer::section(ui, "Presets", Some(listed.len()));
    if listed.is_empty() {
        controls::readout(ui, "None yet", Some(theme::FAINT));
        return;
    }
    let selected = app.game_setup.presets.selected.clone();
    for (i, p) in listed.iter().enumerate() {
        let on = selected.as_deref() == Some(p.name.as_str());
        let id = format!("{}###preset-{}", p.name, p.name);
        let shown = counts.and_then(|c| c.get(i)).copied();
        let meta = shown.map_or_else(|| p.values_text(), changed_text);
        // Its about, then the values only the Rules lens shows.
        let hidden = shown.filter(|s| s.unshown > 0).map(|s| match s.unshown {
            1 => "1 more value is set by a line the form has no name for".to_owned(),
            n => format!("{n} more values are set by lines the form has no name for"),
        });
        let tip = [p.about.clone(), hidden].into_iter().flatten().collect::<Vec<_>>().join("\n");
        let mut row = drawer::Row::new(&id, &p.name).meta(&meta, theme::FAINT).selected(on);
        if !tip.is_empty() {
            row = row.tip(&tip);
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
        if off.is_none() {
            row.ui().set_item_tooltip("A preset with the game type's own values");
        }
        if row.action_off("Start from\u{2026}", "preset-start", off.as_deref()) {
            controls::open_popup_below(row.ui(), START_MENU);
        }
    });
    start_menu(ui, listed, dialogs, actions);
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

/// Where a form's values go: the label column, the values' column's width,
/// and the ↺ column after it, from the form's left.
#[derive(Clone, Copy)]
struct Columns {
    label: f32,
    value: f32,
    reset: f32,
}

/// The selected preset: its head and commands, what it changes in a line,
/// Name and About, then its settings by page and the script's options,
/// every value on one column and every ↺ on the next.
fn form(ui: &Ui, app: &mut App, st: &mut PresetsUi, dialogs: bool, actions: &mut Vec<Action>) {
    let Some(p) = app.preset_selected() else {
        states::empty(ui, "Select a preset. Its values show here");
        return;
    };
    let shown = shown_values(app, std::slice::from_ref(&p)).map_or_else(Shown::default, |s| s[0]);
    head(ui, app, &p, shown, dialogs, st, actions);
    let labels = form_labels(app);
    let fields: Vec<(&str, &str)> = labels.iter().map(|l| (l.as_str(), "")).collect();
    let label = controls::section_column(ui, &fields).max(96.0);
    let avail = ui.content_region_avail()[0];
    // The ↺ column wants its button and the game type's value after it.
    let value = (avail - label - RESET_GAP - 150.0).clamp(NUMBER_W + 90.0, VALUE_W);
    let cols = Columns { label, value, reset: label + value + RESET_GAP };
    let left = ui.cursor_pos()[0];
    ui.align_text_to_frame_padding();
    ui.text_colored(theme::DIM, "Name");
    ui.same_line_with_pos(left + label);
    if let Some(name) = commit_field(ui, "##preset-name", (avail - label).min(VALUE_W), &mut st.name, &p.name) {
        edit(actions, PresetEdit::Rename(name));
    }
    ui.set_item_tooltip("Type a new name, then Enter");
    ui.align_text_to_frame_padding();
    ui.text_colored(theme::DIM, "About");
    ui.same_line_with_pos(left + label);
    let about = p.about.clone().unwrap_or_default();
    let about_w = (avail - label).min(WIDE_W);
    if let Some(text) = commit_about(ui, about_w, &mut st.about, &about) {
        edit(actions, PresetEdit::About(text));
    }
    ui.set_item_tooltip("One line players see under its name: it wraps here, Enter keeps it");
    ui.spacing();
    if let Some(why) = app.game_setup.presets.refused.clone() {
        states::failed(ui, "These values don't make a game variant", why);
        return;
    }
    if let Some(note) = app.game_setup.presets.note {
        // One line, so the settings stay in sight on a short window.
        let (text, action) = if note == editor_core::variant_sources::NO_DISC {
            ("Built-in settings: a disc gives the game's own names and ranges", Some("Open disc or map\u{2026}###preset-open-disc"))
        } else {
            (note, None)
        };
        let text = format!("{} {text}", icon::INFO);
        let gap = ui.clone_style().item_spacing()[0];
        let button_w = action.map_or(0.0, |a| theme::action_width(ui, a, ButtonKind::Ghost) + gap);
        let shown = theme::fit(ui, &text, (ui.content_region_avail()[0] - button_w).max(8.0));
        ui.align_text_to_frame_padding();
        ui.text_colored(theme::INFO, &shown);
        if shown != text && ui.is_item_hovered() {
            ui.set_item_tooltip(controls::tooltip(&text));
        }
        if let Some(a) = action {
            ui.same_line();
            if theme::button(ui, a, ButtonKind::Ghost) {
                states::press_fix(Fix::OpenSource);
            }
        }
        ui.spacing();
    }
    // Values the form has no row for are said, so Changed's count and
    // what it lists agree.
    if st.changed_only && shown.unshown > 0 {
        let what = if shown.unshown == 1 { "1 more value is" } else { "more values are" };
        let text = if shown.unshown == 1 { format!("{what} set by a line the form has no name for: Rules shows it") } else { format!("{} {what} set by lines the form has no name for: Rules shows them", shown.unshown) };
        controls::note(ui, &text, None);
    }
    if st.changed_only && shown.changed == 0 {
        let what = if shown.unshown > 0 {
            "Every value this preset sets is one the form has no name for: the Rules lens shows them"
        } else {
            "This preset changes nothing here yet. Every value shown is the game type's own"
        };
        if states::empty_action(ui, what, "Show all values") {
            st.changed_only = false;
        }
        return;
    }
    settings(ui, app, &p, cols, st, actions);
    options(ui, app, &p, cols, st, actions);
}

/// How many values the form shows for each of `presets`: with All (the
/// named settings of the record and the script's options), and with
/// Changed (those the preset sets). A value the preset sets that no source
/// names is in neither: `p.len()` less the Changed count. The list's rows
/// and the form's Changed say the same count. None while the form has no
/// record to count against.
fn shown_values(app: &mut App, presets: &[rules::preset::Preset]) -> Option<Vec<Shown>> {
    let ir = app.presets_parsed().ir.clone();
    let e = app.game_setup.presets.editor()?;
    let v = e.current()?;
    let engine = v.game_type().engine() as u8;
    let named: Vec<u32> = e
        .schema()
        .pages_for(v.game_type())
        .into_iter()
        .flat_map(|page| page.settings)
        .filter(|id| e.schema().settings.get(id).is_some_and(|d| !presets::unidentified(*id, &d.title)) && v.get(*id).is_some())
        .map(|id| id.0)
        .collect();
    let options: Vec<String> = ir.map(|ir| variants::panel::script_view(&ir, v).options.into_iter().map(|o| o.name).collect()).unwrap_or_default();
    Some(
        presets
            .iter()
            .map(|p| {
                let set = presets::preset_setting_ids(p, engine);
                let changed = named.iter().filter(|id| set.contains(id)).count() + options.iter().filter(|o| p.options.iter().any(|(n, _)| n == *o)).count();
                Shown { all: named.len() + options.len(), changed, unshown: p.len().saturating_sub(changed) }
            })
            .collect(),
    )
}

/// A list row's count, as the form's Changed counts it, then the values
/// only the Rules lens shows (the row's tooltip says which): **3 changed**,
/// **3 changed +2**, **Rules sets 2**, and **No changes** only for a
/// preset that sets nothing at all.
fn changed_text(s: Shown) -> String {
    match (s.changed, s.unshown) {
        (0, 0) => "No changes".to_owned(),
        (c, 0) => format!("{c} changed"),
        (0, u) => format!("Rules sets {u}"),
        (c, u) => format!("{c} changed +{u}"),
    }
}

/// The form's counts: [`shown_values`].
#[derive(Clone, Copy, Default)]
struct Shown {
    all: usize,
    changed: usize,
    /// Values the preset sets that the form does not show.
    unshown: usize,
}

/// The preset's name, All and Changed, then Playtest, Export and the menu
/// of Duplicate and Delete; under them what it changes, in a line.
#[allow(clippy::too_many_arguments)]
fn head(ui: &Ui, app: &App, p: &rules::preset::Preset, shown: Shown, dialogs: bool, st: &mut PresetsUi, actions: &mut Vec<Action>) {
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
        let options: [drawer::Segment<'_>; 2] = [("All", Some(shown.all)), ("Changed", Some(shown.changed))];
        let w = drawer::segments_width(row.ui(), &options);
        let mut picked = None;
        row.item(w, |ui| picked = drawer::segments(ui, "preset-show", &options, usize::from(st.changed_only)));
        if let Some(i) = picked {
            st.changed_only = i == 1;
        }
        row.ui().set_item_tooltip("Changed shows only the values this preset sets");
        if row.action_off(&format!("{} Playtest", icon::PLAY), "preset-playtest", no_level) {
            edit(actions, PresetEdit::Playtest);
        }
        if no_level.is_none() {
            row.ui().set_item_tooltip("Play this preset on the open level");
        }
        if row.action_off("Export\u{2026}", "preset-export", no_picker)
            && let Some(path) = crate::ui::file_dialog::FileDialog::new()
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
    // What it changes, in words, wrapped to the pane: never cut.
    let summary = presets::preset_summary(p);
    let line = if summary.is_empty() { "Changes nothing: every value is the game type's own".to_owned() } else { summary };
    {
        let _wrap = ui.push_text_wrap_pos(0.0);
        ui.text_colored(theme::DIM, &line);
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
    // Rounds is a count in the table, but each value is a named length.
    if row.is_some_and(|r| r.name == "rounds") {
        let mut menu: Vec<(i32, String)> = presets::ROUNDS.iter().map(|(v, l)| (*v, (*l).to_owned())).collect();
        if !menu.iter().any(|(v, _)| *v == now) {
            menu.push((now, format!("{now} (unnamed)")));
        }
        return Control::Menu(menu);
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
/// value is the game type's own, cut to the label column (whole on hover).
/// Leaves the cursor at the values' column; answers the row's left.
fn row_label(ui: &Ui, label: &str, set: bool, cols: Columns) -> f32 {
    let left = ui.cursor_pos()[0];
    ui.align_text_to_frame_padding();
    let [x, y] = ui.cursor_screen_pos();
    if set {
        let h = theme::control_h();
        theme::paint().add_rect([x - 7.0, y], [x - 4.0, y + h], theme::ACCENT).filled(true).build();
    }
    let room = (cols.label - 8.0).max(24.0);
    let shown = controls::fit_text(ui, label, room);
    ui.text_colored(if set { theme::TEXT } else { theme::DIM }, &shown);
    if shown != label && ui.is_item_hovered() {
        ui.set_item_tooltip(label);
    }
    ui.same_line_with_pos(left + cols.label);
    left
}

/// What a number means beside its field ("No limit", "8 minutes"), faint.
fn meaning(ui: &Ui, text: &str) {
    ui.same_line_with_spacing(0.0, 10.0);
    ui.text_colored(theme::FAINT, text);
}

/// The ↺ column of a row whose value the preset changes: ↺, which puts
/// back the game type's own value `was`, and that value, dim ("Game type:
/// Normal"). A faint dotted leader runs from a short control (a switch, a
/// number) to ↺, so the two read as one row. Whether ↺ was clicked.
fn reset_column(ui: &Ui, left: f32, cols: Columns, key: &str, was: &str) -> bool {
    let from = ui.item_rect_max()[0] + 8.0;
    ui.same_line_with_pos(left + cols.reset);
    let [to, y] = ui.cursor_screen_pos();
    if to - 6.0 - from >= 16.0 {
        let mid = (y + theme::control_h() * 0.5).round();
        let dl = theme::paint();
        let mut x = from;
        while x < to - 6.0 {
            dl.add_rect([x, mid], [x + 1.0, mid + 1.0], theme::FAINT).filled(true).build();
            x += 4.0;
        }
    }
    let size = theme::control_h();
    let clicked = theme::icon_button_sized(ui, icon::UNDO, &format!("{key}-reset"), &format!("Use the game type's own value: {was}"), false, size);
    ui.same_line_with_spacing(0.0, 6.0);
    ui.align_text_to_frame_padding();
    let text = format!("Game type: {was}");
    let shown = controls::fit_text(ui, &text, ui.content_region_avail()[0].max(24.0));
    ui.text_colored(theme::FAINT, &shown);
    if shown != text && ui.is_item_hovered() {
        ui.set_item_tooltip(&text);
    }
    clicked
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
/// control of its own kind. With Changed, only the values the preset sets,
/// every section that holds one open. A setting no source names
/// (`Setting <n>`) is not shown: the form leaves its value as the preset
/// has it, and the Rules lens shows any line that sets one.
fn settings(ui: &Ui, app: &mut App, p: &rules::preset::Preset, cols: Columns, st: &mut PresetsUi, actions: &mut Vec<Action>) {
    let drafts = app.game_setup.presets.drafts.clone();
    let defaults = app.preset_defaults().cloned();
    let changed_only = st.changed_only;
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
                    named && v.get(*id).is_some() && (!changed_only || set.contains(&id.0))
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            let sets = shown.iter().filter(|id| set.contains(&id.0)).count();
            let open = n == 0 || sets > 0;
            // Changed's folds are their own, so each opens with it.
            let fold = if changed_only { format!("{}##preset-page-{}-changed", page.title, page.id) } else { format!("{}##preset-page-{}", page.title, page.id) };
            if theme::fold_count(ui, &fold, shown.len(), open) {
                for id in shown {
                    let row = Row { id, carrier, set: set.contains(&id.0), was: defaults.as_ref().and_then(|d| d.get(id)), cols };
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
/// it, the game type's own value, and the form's columns.
struct Row {
    id: SettingId,
    carrier: u8,
    set: bool,
    was: Option<i32>,
    cols: Columns,
}

/// One setting's row: its label, then a switch, its named values, or a
/// number field that keeps its typed text, says beside it what its value
/// means, and says under it what it holds only while the text is not one
/// of its values; ↺ and the game type's value when the preset changes it.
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
    let left = row_label(ui, &label, row.set, row.cols);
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
            // What the number means as it is typed, not the value before.
            let typed_value = held.and_then(|t| t.trim().parse::<i32>().ok()).unwrap_or(value);
            if problem.is_none()
                && let Some(m) = presets::number_meaning(id, row.carrier, typed_value)
            {
                meaning(ui, &m);
            }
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
            choice_field(ui, st, Target::Setting(id), &label, menu, value, &key, &def.help, row.cols.value, actions);
        }
    }
    if row.set
        && let Some(was) = row.was
        && was != value
    {
        let text = match &control {
            Control::Switch(_, on) => if was == *on { "On" } else { "Off" }.to_owned(),
            Control::Menu(menu) => menu.iter().find(|(v, _)| *v == was).map_or_else(|| was.to_string(), |(_, l)| l.clone()),
            Control::Number => presets::number_meaning(id, row.carrier, was).map_or_else(|| was.to_string(), |m| format!("{was} ({m})")),
        };
        if reset_column(ui, left, row.cols, &key, &text) {
            edit(actions, PresetEdit::Set { id, value: was });
        }
    }
    if let Some(why) = problem {
        controls::field_note(ui, &format!("{why}. Esc puts back {value}"), row.cols.label, Some(theme::ERROR));
    }
}

/// The script's own options, in its terms: a switch, its named values, or
/// a number committed on Enter; ↺ and the script's own value when the
/// preset changes one. With Changed, only those.
fn options(ui: &Ui, app: &mut App, p: &rules::preset::Preset, cols: Columns, st: &mut PresetsUi, actions: &mut Vec<Action>) {
    let Some(ir) = app.presets_parsed().ir.clone() else { return };
    let Some(view) = app.game_setup.presets.editor().and_then(|e| e.current()).map(|v| variants::panel::script_view(&ir, v)) else {
        return;
    };
    let set = |name: &str| p.options.iter().any(|(n, _)| n == name);
    let shown: Vec<_> = view.options.iter().filter(|o| !st.changed_only || set(&o.name)).collect();
    if shown.is_empty() {
        return;
    }
    let fold = if st.changed_only { "Script options##preset-options-changed" } else { "Script options##preset-options" };
    if !theme::fold_count(ui, fold, shown.len(), true) {
        return;
    }
    for o in shown {
        let label = if o.label.is_empty() { o.name.clone() } else { o.label.clone() };
        let set = set(&o.name);
        let left = row_label(ui, &label, set, cols);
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
                choice_field(ui, st, Target::Option(o.index), &label, &menu, o.value, &key, &o.description, cols.value, actions);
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
        if set && o.default != o.value && reset_column(ui, left, cols, &key, &o.text(o.default)) {
            edit(actions, PresetEdit::Option { index: o.index, value: o.default });
        }
        if let Some(why) = problem {
            controls::field_note(ui, &why, cols.label, Some(theme::ERROR));
        }
    }
}

#[cfg(test)]
mod tests {
    use variants::record::SettingId;

    use super::{Control, Shown, byte_at, changed_text, control_of, number_label, switch_values};
    use crate::app::game_setup::presets::{number_meaning, preset_summary};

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

    /// Rounds is a menu of lengths; a 0 that means more than 0 says so; a
    /// time of a minute or more is said in words.
    #[test]
    fn a_number_says_what_its_value_means() {
        let Control::Menu(rounds) = control_of(SettingId(0), &[], SLAYER, 0) else { panic!("rounds is a menu") };
        assert_eq!(rounds.first(), Some(&(0, "1 round".to_owned())));
        assert_eq!(rounds.last(), Some(&(6, "First to 4".to_owned())));
        assert_eq!(number_meaning(SettingId(2), SLAYER, 0).as_deref(), Some("No limit"));
        assert_eq!(number_meaning(SettingId(2), SLAYER, 25), None);
        assert_eq!(number_meaning(SettingId(10), SLAYER, 0).as_deref(), Some("No limit"));
        assert_eq!(number_meaning(SettingId(10), SLAYER, 480).as_deref(), Some("8 minutes"));
        assert_eq!(number_meaning(SettingId(16), SLAYER, 0).as_deref(), Some("Unlimited"));
        assert_eq!(number_meaning(SettingId(16), SLAYER, 3), None);
        assert_eq!(number_meaning(SettingId(17), SLAYER, 5), None);
    }

    /// Blind review, pass 5: a preset of only values the form has no row
    /// for never reads as changing nothing.
    #[test]
    fn a_list_row_counts_the_values_only_rules_shows() {
        let s = |changed, unshown| Shown { all: 30, changed, unshown };
        assert_eq!(changed_text(s(0, 0)), "No changes");
        assert_eq!(changed_text(s(3, 0)), "3 changed");
        assert_eq!(changed_text(s(0, 2)), "Rules sets 2");
        assert_eq!(changed_text(s(3, 2)), "3 changed +2");
    }

    /// A preset in one line, in plain words.
    #[test]
    fn a_preset_is_summed_up_in_a_line() {
        let parsed = crate::app::game_setup::presets::parse(
            "rules \"T\" 1\ntype slayer\nuses slayer\n\npreset \"Long\" {\n    score_limit = 50\n    time_limit = 600s\n    shields = overshields\n    motion_sensor = false\n}\n",
        );
        let p = parsed.presets.first().expect("one preset");
        assert_eq!(preset_summary(p), "First to 50 \u{b7} Time limit: 10 minutes \u{b7} Shields: Overshields \u{b7} Motion sensor off");
    }

    /// Go to line lands on the error's line and column.
    #[test]
    fn an_error_s_line_and_column_is_a_byte_of_the_text() {
        assert_eq!(byte_at("ab\ncd\nef\n", 2, 2), 4);
        // A column counts characters, not bytes.
        assert_eq!(byte_at("\u{e9}1\nxy", 1, 2), 2);
        // Past the end, the end.
        assert_eq!(byte_at("ab\ncd\n", 9, 1), 6);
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
