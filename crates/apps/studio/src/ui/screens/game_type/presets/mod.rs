//! The Presets lens (docs/apps/studio/game-setup.md, "Presets lens"): the
//! file's presets in a list at the left, and the one picked as a form, a
//! section a page of the game's own editor and one for the script's
//! options. A value the preset sets has the mark of a change, with what the
//! game type has after it.

mod lines;

use std::collections::BTreeMap;

use dear_imgui_rs::{Key, Ui};
use rules::preset::{MAX_PRESETS, Preset};

use self::lines::{Control, Count, Line, Section};
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_type::Lens;
use crate::app::game_setup::presets::{self, PresetEdit};
#[cfg(feature = "native")]
use crate::app::panel_state::Fix;
use crate::app::{Action, App};
use crate::theme;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool, check};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Boxed, Change, Combo, Number};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, text};
use crate::ui::screens::parts::{Held, button, says, words_in};
use crate::ui::shell::Cx;
#[cfg(not(feature = "native"))]
use crate::web::start::Ask;

const START: &str = "##preset-start-list";
const FORM: &str = "presets-form";
/// Said while the form has no disc's settings.
#[cfg(feature = "native")]
const BUILT_IN: &str = "These are the settings built into ick. A disc has the game's own names and ranges.";
/// They are in the disc's main menu, and the page reads one map at a time.
#[cfg(not(feature = "native"))]
const BUILT_IN: &str = "These are the settings built into ick. h2studio reads the game's own names and ranges from a disc.";
const NO_FILES: &str = "File pickers open in the window only";

#[derive(Default)]
pub(super) struct Presets {
    /// The name or the line under it, while it is typed.
    held: Held,
    naming: Option<Draft<(String, String)>>,
    name_field: Option<Draft<(String, String)>>,
    /// Only the values the preset sets.
    changed: bool,
    /// The sections that were opened or folded, by id.
    folds: BTreeMap<String, bool>,
    /// The preset the form showed last: another starts at its top.
    shown: Option<String>,
    /// What each preset sets, in the list's order.
    counts: Option<Vec<Count>>,
}

fn edit(cx: &mut Cx<'_, '_>, edit: PresetEdit) {
    cx.actions.push(Action::GameSetup(SetupAction::Preset(edit)));
}

/// What the status bar says of the lens.
pub(super) fn hint(app: &App) -> &'static str {
    if app.game_setup.presets.selected.is_none() {
        "A preset is a set of this game type's values with a name, which players pick"
    } else {
        "Drag a number, or click it and type. The words after a changed value put the game type's own back"
    }
}

impl Presets {
    /// Brings the lens up to the script, once a frame before it is drawn.
    pub(super) fn turn(&mut self, ui: &Ui, app: &mut App) {
        app.presets_sync();
        if !ui.is_any_item_active() {
            app.game_setup.presets.seal();
        }
        self.counts = lines::counts(app);
        let now = app.game_setup.presets.selected.clone();
        if self.shown != now {
            self.shown = now;
            self.folds.clear();
            form::to_top(FORM);
        }
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, dialogs) = (cx.ui, cx.studio.dialogs);
        let wrong = cx.app.presets_parsed().problem.is_some().then_some("The script does not build. Put it right in Rules first");
        let none = wrong.or(cx.app.game_setup.presets.selected.is_none().then_some("Pick a preset first"));
        let full = (cx.app.presets_listed().len() >= MAX_PRESETS).then(|| format!("A game type holds at most {MAX_PRESETS} presets"));
        let no_more = wrong.or(full.as_deref());
        if Tool::new("preset-new", Icon::New, "New preset", "Adds one with the game type's own values").off(no_more).show(ui) {
            edit(cx, PresetEdit::New);
        }
        bar::next(ui);
        let start = Tool::new("preset-start", Icon::Add, "Start from", "Adds a copy of a preset, or one from a game variant file");
        if start.more().off(no_more).show(ui) {
            menu::open_below(ui, START, false);
        }
        start_list(cx);
        bar::gap(ui);
        if Tool::new("preset-duplicate", Icon::Duplicate, "Duplicate", "Adds a copy of the preset").off(none.or(no_more)).show(ui) {
            edit(cx, PresetEdit::Duplicate);
        }
        bar::next(ui);
        let delete = Tool::new("preset-delete", Icon::Delete, "Delete", "Takes the preset out of the file. Undo brings it back");
        if delete.key(Bound::Focused("Delete")).off(none).show(ui) {
            edit(cx, PresetEdit::Delete);
        }
        bar::gap(ui);
        #[cfg(feature = "native")]
        let no_level = (!cx.app.session.is_open()).then_some("Open a level first: the game plays it there");
        #[cfg(not(feature = "native"))]
        let no_game = cx.app.in_game_off(crate::app::Doc::Rules);
        #[cfg(not(feature = "native"))]
        let no_level = no_game.as_deref();
        let play = Tool::new("preset-playtest", Icon::Play, "Play it", "Starts the game on the level that is open, with this preset");
        if play.off(none.or(no_level)).show(ui) {
            edit(cx, PresetEdit::Playtest);
        }
        bar::next(ui);
        let export = Tool::new("preset-export", Icon::Upload, "Export", "Writes it to a .h2variant file, for a playlist or Live");
        if export.off(none.or((!dialogs).then_some(NO_FILES))).show(ui) {
            export_to_file(cx);
        }
        bar::gap(ui);
        let only = Tool::new("preset-changed", Icon::Filter, "Only what it changes", "Shows only the values the preset sets");
        if only.switch(self.changed).off(none).show(ui) {
            self.changed = !self.changed;
            form::to_top(FORM);
        }
    }

    /// The pane at the left: the file's presets.
    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let listed = cx.app.presets_listed();
        let selected = cx.app.game_setup.presets.selected.clone();
        let mut asked = None;
        scroll(ui, "##presets", cx.room, || {
            if listed.is_empty() {
                words_in(ui, "None yet.");
            }
            for (n, p) in listed.iter().enumerate() {
                if let Some(draft) = self.naming.as_mut().filter(|draft| draft.of.1 == p.name && draft.of.0 == cx.app.rules.display_name()) {
                    if draft.row_checked(ui, "preset-row-name", size::ROW, |name| cx.app.rename_preset(&p.name, name)).is_some() {
                        self.naming = None;
                    }
                    continue;
                }
                let count = self.counts.as_ref().and_then(|c| c.get(n)).copied();
                let note = count.map_or_else(|| p.values_text(), Count::words);
                let does: Vec<String> = [p.about.clone(), count.and_then(Count::rest)].into_iter().flatten().collect();
                let does = if does.is_empty() { "Shows its values".to_owned() } else { does.join("\n") };
                let on = selected.as_ref() == Some(&p.name);
                let id = format!("preset-{}", p.name);
                let hit = Row::new(&id, &p.name).list().icon(Icon::Settings).note(&note).does(&does).selected(on, cx.focused).show(ui);
                let mut rename = hit.rename;
                if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                    rename |= MenuRow::new("preset-row-rename", "Rename").does("Changes the name players pick").key(Bound::Own("F2")).show(ui);
                }
                if rename {
                    self.naming = Some(Draft::new((cx.app.rules.display_name(), p.name.clone()), &p.name));
                    crate::perf::keep_drawing("preset rename");
                } else if on && hit.at.key(ui, Key::Delete) {
                    asked = Some(PresetEdit::Delete);
                } else if (hit.clicked || hit.opened) && !on {
                    asked = Some(PresetEdit::Select(p.name.clone()));
                }
            }
        });
        if let Some(asked) = asked {
            edit(cx, asked);
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some((message, at)) = cx.app.presets_parsed().error.clone() {
            return script_error(cx, &message, at);
        }
        let Some(p) = cx.app.preset_selected() else {
            let hint = "It is a set of this game type's values with a name. Players pick it like a game variant";
            let act = Some(("New preset", "Adds one with the game type's own values"));
            if feedback::empty(ui, "preset-none", Icon::Settings, "No preset yet", hint, act, cx.room) {
                edit(cx, PresetEdit::New);
            }
            return;
        };
        let sections = lines::sections(cx.app, &p);
        let at = cx.app.presets_parsed().presets.iter().position(|q| q.name == p.name);
        let count = at.and_then(|n| self.counts.as_ref()?.get(n).copied()).unwrap_or_default();
        form::form(ui, FORM, || {
            self.head(cx, &p);
            if let Some(why) = cx.app.game_setup.presets.refused.clone() {
                return says(ui, Level::Error, &format!("These values don't make a game variant: {why}"));
            }
            match cx.app.game_setup.presets.note {
                Some(note) if note == editor_core::variant_sources::NO_DISC => {
                    says(ui, Level::Info, BUILT_IN);
                    #[cfg(feature = "native")]
                    {
                        let open = Button::new("preset-open-disc", "Open a disc or a map\u{2026}", "Reads the game's own settings from it");
                        if button(ui, open.icon(Icon::Disc)) {
                            crate::ui::states::press_fix(Fix::OpenSource);
                        }
                    }
                }
                Some(note) => says(ui, Level::Info, note),
                None => {}
            }
            if let Some(rest) = count.rest().filter(|_| self.changed) {
                says(ui, Level::Info, &format!("{rest}."));
            }
            if self.changed && count.changed == 0 {
                words_in(ui, "Every value here is the game type's own.");
                if button(ui, Button::new("preset-show-all", "Show every value", "Shows what the preset leaves as it is too")) {
                    self.changed = false;
                }
                return;
            }
            for (n, section) in sections.iter().enumerate() {
                self.section(cx, section, n == 0);
            }
        });
    }

    /// Its name, what players read under it, and what it changes in a line.
    fn head(&mut self, cx: &mut Cx<'_, '_>, p: &Preset) {
        let ui = cx.ui;
        let about = p.about.clone().unwrap_or_default();
        let named = Tip::new("Name", "What players pick it by").key(Bound::Own("F2"));
        let key = (cx.app.rules.display_name(), p.name.clone());
        if self.name_field.as_ref().is_none_or(|draft| draft.of != key) {
            self.name_field = Some(Draft::new(key, &p.name).unfocused());
        }
        Property { id: "preset-name", tip: named, fixed: true, ..Property::default() }.form(ui, |w, _| {
            let draft = self.name_field.as_mut().expect("preset name is visible");
            let field = Boxed { tip: named, width: w, ..Boxed::default() };
            if draft.boxed_checked(ui, "##preset-name", field, "A name", |name| cx.app.rename_preset(&p.name, name)).is_some() {
                self.name_field = None;
            } else if crate::ui::kit::rename::focused(ui) {
                draft.focus();
            }
        });
        let said = Tip::new("Description", "The line players read under its name").note(&about);
        let mut to = None;
        Property { id: "preset-about", tip: said, fixed: true, ..Property::default() }.form(ui, |w, _| {
            to = self.held.show(ui, "preset-about", &Boxed { tip: said, width: w, ..Boxed::default() }, "None", &about);
        });
        if let Some(words) = to {
            edit(cx, PresetEdit::About(words));
        }
        let changes = presets::preset_summary(p);
        words_in(ui, if changes.is_empty() { "It changes nothing: every value is the game type's own." } else { &changes });
    }

    fn section(&mut self, cx: &mut Cx<'_, '_>, section: &Section, first: bool) {
        let ui = cx.ui;
        let lines: Vec<&Line> = section.lines.iter().filter(|l| !self.changed || l.set).collect();
        if lines.is_empty() {
            return;
        }
        let sets = lines.iter().filter(|l| l.set).count();
        // Those of Only what it changes are folded on their own.
        let key = if self.changed { format!("{}-changed", section.id) } else { section.id.clone() };
        let was = self.folds.get(&key).copied().unwrap_or(first || sets > 0);
        let mut open = was;
        let note = if sets == 0 || self.changed { lines.len().to_string() } else { format!("{}, {sets} changed", lines.len()) };
        form::section(ui, &section.id, &section.name, &note, &mut open, || {
            for line in &lines {
                if let Some(to) = row(ui, line) {
                    edit(cx, line.target.edit(to));
                }
            }
        });
        if open != was {
            self.folds.insert(key, open);
        }
    }
}

/// A value's row, and what it was set to.
fn row(ui: &Ui, line: &Line) -> Option<i32> {
    let tip = Tip::new(&line.name, if line.help.is_empty() { "What the preset plays with" } else { &line.help });
    let changed = line.changed();
    let change = if changed { Change::Everywhere } else { Change::None };
    let was = line.own.map(|own| line.words(own)).unwrap_or_default();
    let words = line.words(line.value);
    let mut to = None;
    let hit = Property { id: &line.id, tip, change, was: &was, value: &words, ..Property::default() }.form(ui, |w, _| match &line.control {
        Control::Switch(off, on) => {
            let mut now = line.value == *on;
            if check(ui, &line.id, &Tip { name: &words, ..tip }, &mut now, changed, None) {
                to = Some(if now { *on } else { *off });
            }
        }
        Control::Choice(names) => {
            let options: Vec<&str> = names.iter().map(|(_, name)| name.as_str()).collect();
            let on = names.iter().position(|(v, _)| *v == line.value).unwrap_or(names.len());
            to = Combo::new(&line.id, tip, &words, w).change(change).choose(ui, &options, on).map(|n| names[n].0);
        }
        Control::Number(_) => {
            let mut now = line.value as f32;
            if Number::new(&line.id, tip, w).step(0.2, 0).unit(&line.meaning).change(change).show(ui, &mut now) {
                to = Some(line.held(now));
            }
        }
    });
    let to = if hit.reset { line.own } else { to.or_else(|| line.read(hit.copied.as_deref()?)) };
    to.filter(|to| *to != line.value)
}

/// What a new preset starts from: a copy of one of the file's, or a
/// `.h2variant` file.
fn start_list(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let Some(_list) = menu::popup(ui, START) else { return };
    let listed = cx.app.presets_listed();
    if !listed.is_empty() {
        menu::group(ui, "A copy of");
        for p in &listed {
            let copy = format!("preset-start-copy-{}", p.name);
            if MenuRow::new(&copy, &p.name).icon(Icon::Duplicate).does("Adds a copy of it and shows it").show(ui) {
                edit(cx, PresetEdit::Select(p.name.clone()));
                edit(cx, PresetEdit::Duplicate);
            }
        }
        menu::rule(ui);
    }
    let file = MenuRow::new("preset-start-import", "A game variant file\u{2026}").icon(Icon::FolderOpen);
    if !file.does("Adds a preset with the values of a .h2variant file").off((!cx.studio.dialogs).then_some(NO_FILES)).show(ui) {
        return;
    }
    #[cfg(feature = "native")]
    if let Some(path) = FileDialog::new().add_filter("Game variant", &[variants::portable::EXTENSION]).pick_file() {
        edit(cx, PresetEdit::Import(path));
    }
    // It comes back through `App::variant_came`.
    #[cfg(not(feature = "native"))]
    cx.app.start.ask(Ask::Text(VARIANT));
}

/// What the picker shows.
#[cfg(not(feature = "native"))]
const VARIANT: &str = ".h2variant";

#[cfg(not(feature = "native"))]
fn export_to_file(cx: &mut Cx<'_, '_>) {
    match cx.app.preset_bundle() {
        Ok((name, text)) => super::files::give(cx.app, "", ("Game variant", variants::portable::EXTENSION), name, text),
        Err(why) => cx.app.error(why),
    }
}

#[cfg(feature = "native")]
fn export_to_file(cx: &mut Cx<'_, '_>) {
    let Some(name) = cx.app.game_setup.presets.selected.clone() else { return };
    let ending = variants::portable::EXTENSION;
    let asked = FileDialog::new().add_filter("Game variant", &[ending]).set_file_name(format!("{name}.{ending}"));
    if let Some(path) = asked.save_file() {
        edit(cx, PresetEdit::Export(path));
    }
}

/// The lens while the script does not build: its first error, the way to
/// it, and the lines it is on.
fn script_error(cx: &mut Cx<'_, '_>, message: &str, at: Option<(u32, u32)>) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let half = (cx.room[1] * 0.5).max(120.0);
    let (words, go) = match at {
        Some((line, _)) => (format!("Line {line}: {message}"), format!("Go to line {line}")),
        None => (message.to_owned(), "Show the script".to_owned()),
    };
    let hint = "The presets can't be read until the script builds";
    let pressed = feedback::empty(ui, "presets-error", Icon::Error, &words, hint, Some((&go, "Shows it in Rules")), [cx.room[0], half]);
    if let Some((line, col)) = at {
        let _mono = crate::ui::kit::words::push_code(ui);
        // A letter of the code font is as wide as any other.
        let letter = ui.calc_text_size("0")[0].max(1.0);
        let room = (cx.room[0] - 2.0 * space::EDGE).clamp(80.0, size::FORM_LABEL_W + size::FORM_W);
        let shown = lines::excerpt(&cx.app.rules.text, line, col, (room / letter) as usize);
        let wide = shown.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32 * letter;
        let left = x + ((cx.room[0] - wide) * 0.5).max(space::EDGE).floor();
        let dl = theme::paint();
        for (n, words) in shown.iter().enumerate() {
            // The line with the error, then the caret under it.
            let ink = match shown.len() - n {
                1 => t::ERROR,
                2 => t::TEXT,
                _ => t::DIM,
            };
            text(ui, &dl, left, y + half + n as f32 * size::ROW, size::ROW, wide + letter, ink, words);
        }
    }
    end_at(ui, [x, y + cx.room[1]]);
    if pressed {
        if let Some((line, col)) = at {
            let byte = lines::byte_at(&cx.app.rules.text, line, col);
            cx.app.rules.jump(byte);
        }
        cx.actions.push(Action::GameSetup(SetupAction::Lens(Lens::Rules)));
    }
}

#[cfg(test)]
mod tests;
