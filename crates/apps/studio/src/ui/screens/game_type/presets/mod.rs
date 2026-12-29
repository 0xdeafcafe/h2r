//! The Match tab's side panes. The presets above the test levels pick
//! which values the inspector edits. Each section comes from the game's
//! own editor or the options the script declares.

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
use crate::ui::kit::button::{Button, Tone, Tool, tick};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Boxed, Change, Combo, Number, Shown, search};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::screens::parts::{Held, button, says, words_in};
use crate::ui::shell::Cx;
#[cfg(not(feature = "native"))]
use crate::web::start::Ask;

const START: &str = "##preset-start-list";
const FIX_SCRIPT: &str = "Fix the errors in Script first";
/// Said while the form has no disc's settings.
#[cfg(feature = "native")]
const BUILT_IN: &str = "These are the settings built into ick. A disc has the game's own names and ranges.";
/// They are in the disc's main menu, and the page reads one map at a time.
#[cfg(not(feature = "native"))]
const BUILT_IN: &str = "These are the settings built into ick. h2studio reads the game's own names and ranges from a disc.";
const NO_FILES: &str = "File pickers open in the window only";

#[derive(Default)]
pub(super) struct Presets {
    find_preset: String,
    find_option: String,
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
    reset_scroll: bool,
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
        "Drag a number, or click it and type. Press a filled square to restore the game type's value"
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
            self.reset_scroll = true;
        }
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, dialogs) = (cx.ui, cx.studio.dialogs);
        let wrong = cx.app.presets_parsed().problem.is_some().then_some(FIX_SCRIPT);
        let none = wrong.or(cx.app.game_setup.presets.selected.is_none().then_some("Pick a preset first"));
        let full = (cx.app.presets_parsed().presets.len() >= MAX_PRESETS).then(|| format!("A game type holds at most {MAX_PRESETS} presets"));
        let no_more = wrong.or(full.as_deref());
        let start = Tool::new("preset-start", Icon::Add, "Start from", "Adds a copy of a preset, or one from a game variant file");
        if start.more().off(no_more).show(ui) {
            menu::open_below(ui, START, false);
        }
        start_list(cx);
        bar::gap(ui);
        let export = Tool::new("preset-export", Icon::Upload, "Export", "Writes it to a .h2variant file, for a playlist or Live");
        if export.off(none.or((!dialogs).then_some(NO_FILES))).show(ui) {
            export_to_file(cx);
        }
        bar::gap(ui);
        let only = Tool::new("preset-changed", Icon::Filter, "Only what it changes", "Shows only the values the preset sets");
        if only.switch(self.changed).off(none).show(ui) {
            self.changed = !self.changed;
            self.reset_scroll = true;
        }
    }

    fn list_tools(&mut self, cx: &mut Cx<'_, '_>, area: Area, wrong: Option<&str>, count: usize) {
        let ui = cx.ui;
        let none = wrong.or(cx.app.game_setup.presets.selected.is_none().then_some("Pick a preset first"));
        let full = (count >= MAX_PRESETS).then(|| format!("A game type holds at most {MAX_PRESETS} presets"));
        let find_w = area.width().min(size::PRESET_SEARCH);
        bar::pane_bar(ui, "preset-tools", area.width(), find_w, |end, width| match end {
            bar::End::Left => {
                let new = Tool::new("preset-new", Icon::Add, "New preset", "Starts with the game type's own values");
                if new.off(wrong.or(full.as_deref())).show(ui) {
                    self.find_preset.clear();
                    edit(cx, PresetEdit::New);
                }
                bar::next(ui);
                let copy = Tool::new("preset-duplicate", Icon::Duplicate, "Duplicate", "Adds a copy of the preset");
                if copy.off(none.or(full.as_deref())).show(ui) {
                    edit(cx, PresetEdit::Duplicate);
                }
                bar::next(ui);
                let delete = Tool::new("preset-delete", Icon::Delete, "Delete", "Removes the preset. Undo brings it back");
                if delete.key(Bound::Focused("Delete")).off(none).show(ui) {
                    edit(cx, PresetEdit::Delete);
                }
            }
            bar::End::Right => {
                let tip = Tip::new("Find a preset", "Searches names, descriptions and settings");
                bar::centred(ui, size::SEARCH, || search(ui, "preset-find", tip, "Find a preset", &mut self.find_preset, width));
            }
        });
    }

    /// The top of the left pane. Leave the rest to the level list.
    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let parsed = cx.app.presets_parsed();
        let wrong = parsed.problem.is_some().then_some(FIX_SCRIPT);
        let icon = crate::ui::screens::game_content::type_icon(parsed.ir.as_ref().map(|ir| ir.header.game_type));
        let listed = parsed.presets.clone();
        let mut dock = Dock::new(ui, area);
        dock.top(size::PANE_TOOLS, |area| self.list_tools(cx, area, wrong, listed.len()));
        let selected = cx.app.game_setup.presets.selected.clone();
        let why = cx.app.match_play_off();
        let no_level = why.as_deref();
        let query = self.find_preset.trim().to_lowercase();
        dock.rest().scroll(ui, "##presets", |col| col.put(|_| {
            if listed.is_empty() {
                return words_in(ui, wrong.unwrap_or("No presets yet."));
            }
            let mut found = false;
            for (n, p) in listed.iter().enumerate() {
                let count = self.counts.as_ref().and_then(|c| c.get(n)).copied();
                let changes = presets::preset_summary(p);
                let about = p.about.as_deref().filter(|s| !s.is_empty());
                let note = count.map_or_else(|| presets::values_text(p.len()), Count::words);
                let description = about.unwrap_or(if changes.is_empty() { &note } else { &changes });
                if !query.is_empty() && ![p.name.as_str(), description, changes.as_str()].iter().any(|s| s.to_lowercase().contains(&query)) {
                    continue;
                }
                found = true;
                if let Some(draft) = self.naming.as_mut().filter(|draft| draft.of.1 == p.name && draft.of.0 == cx.app.rules.display_name()) {
                    if draft.row_checked(ui, "preset-row-name", size::TWO_LINE_ROW, |name| cx.app.rename_preset(&p.name, name)).is_some() {
                        self.naming = None;
                    }
                    continue;
                }
                let rest = count.and_then(Count::rest);
                let details = [about, Some(changes.as_str()), Some(note.as_str()), rest.as_deref()].into_iter()
                    .flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
                let on = selected.as_ref() == Some(&p.name);
                let id = format!("preset-{}", p.name);
                let tip = Tip::new(&p.name, "Shows this preset's options").note(&details).key(Bound::Focused("Return"));
                let row = Row::new(&id, &p.name).subtitle(description).icon(icon).selected(on, cx.focused).show(ui);
                tips::last(ui, &tip);
                let hit = row.at;
                let mut rename = row.rename;
                let mut play = no_level.is_none() && hit.key(ui, Key::F7) && ui.is_key_pressed_with_repeat(Key::F7, false);
                if let Some(_menu) = menu::context(ui, &id, &hit) {
                    rename |= MenuRow::new("preset-row-rename", "Rename").does("Changes the name players pick").key(Bound::Own("F2")).show(ui);
                    play |= MenuRow::new("preset-playtest", "Play this preset").icon(Icon::Play)
                        .does("Starts the game on the open level with this preset").key(Bound::Panel("Play this preset")).off(no_level).show(ui);
                }
                if rename {
                    self.naming = Some(Draft::new((cx.app.rules.display_name(), p.name.clone()), &p.name));
                    crate::perf::keep_drawing("preset rename");
                } else if on && hit.key(ui, Key::Delete) {
                    edit(cx, PresetEdit::Delete);
                } else if hit.clicked || play {
                    if !on {
                        edit(cx, PresetEdit::Select(p.name.clone()));
                    }
                    if play {
                        edit(cx, PresetEdit::Playtest);
                    }
                }
            }
            if !found {
                words_in(ui, "No presets match this search.");
            }
        }));
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let preset = cx.app.preset_selected();
        let sections = lines::sections(cx.app, preset.as_ref());
        let listed = &cx.app.presets_parsed().presets;
        let at = preset.as_ref().and_then(|p| listed.iter().position(|q| q.name == p.name));
        let full = (listed.len() >= MAX_PRESETS).then(|| format!("A game type holds at most {MAX_PRESETS} presets"));
        let count = at.and_then(|n| self.counts.as_ref()?.get(n).copied()).unwrap_or_default();
        let tip = Tip::new("Search options", "Looks in section names, options and their descriptions");
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        if dock.search(|area| search(ui, "preset-option-find", tip, "Search options", &mut self.find_option, area.width())).unwrap_or(false) {
            self.reset_scroll = true;
            self.folds.retain(|id, _| !id.ends_with("-search"));
        }
        if let Some((message, at)) = cx.app.presets_parsed().error.clone() {
            cx.room = dock.rest().size();
            dock.fill(|_| script_error(cx, &message, at));
            return;
        }
        if preset.is_none() {
            let new = Button::new("preset-none", "New preset", "Adds a preset with the game type's own values")
                .icon(Icon::Add).tone(Tone::Primary).off(full.as_deref());
            dock.top(size::PANE_TOOLS, |area| bar::pane_bar(ui, "preset-default-tools", area.width(), 0.0, |end, _| {
                if end == bar::End::Left && bar::centred(ui, size::button(), || new.show(ui)) {
                    self.find_preset.clear();
                    edit(cx, PresetEdit::New);
                }
            }));
        }
        let editable = preset.is_some();
        let changed = editable && self.changed;
        let query = self.find_option.trim().to_lowercase();
        let names = sections.iter().flat_map(|section| &section.lines).map(|line| line.name.as_str());
        dock.rest().scroll(ui, "##presets-form", |col| col.put(|_| form::names_whole(ui, names, || {
            if std::mem::take(&mut self.reset_scroll) {
                ui.set_scroll_y(0.0);
            }
            if query.is_empty() && let Some(p) = &preset {
                self.head(cx, p);
            }
            if let Some(why) = cx.app.game_setup.presets.refused.clone() {
                let tip = Tip::new("Cannot use these values", "Check the preset in Script").note(&why);
                return feedback::state(ui, "preset-refused", Some(Level::Error), &tip);
            }
            if preset.is_some() {
                for why in lines::issues(cx.app) {
                    says(ui, Level::Warning, &format!("{why}."));
                }
            }
            if let Some(rest) = count.rest().filter(|_| changed) {
                says(ui, Level::Info, &format!("{rest}."));
            }
            if changed && count.changed == 0 {
                words_in(ui, "Every value here is the game type's own.");
                if button(ui, Button::new("preset-show-all", "Show every value", "Shows what the preset leaves as it is too")) {
                    self.changed = false;
                }
                return;
            }
            let mut found = false;
            for (n, section) in sections.iter().enumerate() {
                found |= self.section(cx, section, n < 5, &query, editable);
            }
            if !found && !query.is_empty() {
                words_in(ui, "No options match this search.");
            }
            if !editable && cx.app.preset_defaults().is_none() {
                words_in(ui, "The script could not supply a game variant's settings.");
            }
            if query.is_empty() {
                self.sources(cx);
            }
        })));
    }

    pub(super) fn changes(&self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.presets_parsed().problem.is_some() {
            return words_in(ui, FIX_SCRIPT);
        }
        let Some(preset) = cx.app.preset_selected() else {
            return words_in(ui, "Choose a preset to see what it changes.");
        };
        if let Some(why) = &cx.app.game_setup.presets.refused {
            return says(ui, Level::Error, why);
        }
        let sections = lines::sections(cx.app, Some(&preset));
        let count = cx.app.presets_parsed().presets.iter().position(|p| p.name == preset.name)
            .and_then(|n| self.counts.as_ref()?.get(n).copied()).unwrap_or_default();
        Area::here(ui, cx.room).scroll(ui, "##preset-changes", |col| col.put(|_| {
            let mut shown = false;
            for line in sections.iter().flat_map(|section| &section.lines).filter(|line| line.changed()) {
                let id = format!("{}-change", line.id);
                let current = line.words(line.value);
                let words = line.own.map_or(current.clone(), |value| format!("{} → {current}", line.words(value)));
                Row::new(&id, &line.name).icon(Icon::Settings).subtitle(&words).does(&line.help).says(ui);
                shown = true;
            }
            if let Some(rest) = count.rest() {
                words_in(ui, &rest);
            } else if !shown {
                words_in(ui, "Every value is the game type's own.");
            }
        }));
    }

    fn sources(&self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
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
    }

    /// Its name and what players read under it.
    fn head(&mut self, cx: &mut Cx<'_, '_>, p: &Preset) {
        let ui = cx.ui;
        let about = p.about.clone().unwrap_or_default();
        let named = Tip::new("Name", "What players pick it by").key(Bound::Own("F2"));
        let key = (cx.app.rules.display_name(), p.name.clone());
        if self.name_field.as_ref().is_none_or(|draft| draft.of != key) {
            self.name_field = Some(Draft::new(key, &p.name).unfocused());
        }
        Property { id: "preset-name", tip: named, fixed: true, ..Property::default() }.show(ui, |w, _| {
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
        Property { id: "preset-about", tip: said, fixed: true, ..Property::default() }.show(ui, |w, _| {
            to = self.held.show(ui, "preset-about", &Boxed { tip: said, width: w, ..Boxed::default() }, "None", &about);
        });
        if let Some(words) = to {
            edit(cx, PresetEdit::About(words));
        }
    }

    fn section(&mut self, cx: &mut Cx<'_, '_>, section: &Section, expanded: bool, query: &str, editable: bool) -> bool {
        let ui = cx.ui;
        let changed = editable && self.changed;
        let entire = query.is_empty() || section.name.to_lowercase().contains(query);
        let lines: Vec<&Line> = section.lines.iter()
            .filter(|l| !changed || l.set)
            .filter(|l| entire || l.name.to_lowercase().contains(query) || l.help.to_lowercase().contains(query))
            .collect();
        if lines.is_empty() {
            return false;
        }
        let sets = lines.iter().filter(|l| l.set).count();
        // Looking for a value must not fold the sections left open before the search.
        let mut key = section.id.clone();
        if changed {
            key.push_str("-changed");
        }
        if !query.is_empty() {
            key.push_str("-search");
        }
        let was = self.folds.get(&key).copied().unwrap_or(expanded || sets > 0 || !query.is_empty());
        let mut open = was;
        let note = if open || sets == 0 { String::new() } else { format!("{sets} changed") };
        form::band(ui, &section.id, &section.name, &note, &mut open);
        if open {
            for line in &lines {
                if let Some(to) = row(ui, line, editable) {
                    edit(cx, line.target.edit(to));
                }
            }
        }
        if open != was {
            self.folds.insert(key, open);
        }
        true
    }
}

/// A value's row, and what it was set to.
fn row(ui: &Ui, line: &Line, editable: bool) -> Option<i32> {
    let help = if editable { "What the preset plays with" } else { "The game type's own value" };
    let tip = Tip::new(&line.name, if line.help.is_empty() { help } else { &line.help });
    let changed = line.changed();
    let change = if changed { Change::Everywhere } else { Change::None };
    let was = line.own.map(|own| line.words(own)).unwrap_or_default();
    let words = line.words(line.value);
    if !editable {
        let shown = if line.meaning.is_empty() || line.minutes() { &words } else { &line.meaning };
        Property { id: &line.id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
            Shown { ink: t::TEXT, ..Shown::new(&line.id, tip, shown, w) }.show(ui);
        });
        return None;
    }
    let mut to = None;
    let hit = Property { id: &line.id, tip, change, was: &was, value: &words, ..Property::default() }.show(ui, |w, _| match &line.control {
        Control::Switch(off, on) => {
            let mut now = line.value == *on;
            if tick(ui, &line.id, &tip.key(Bound::Focused("Space")), &mut now, None) {
                to = Some(if now { *on } else { *off });
            }
        }
        Control::Choice(names) => {
            let options: Vec<&str> = names.iter().map(|(_, name)| name.as_str()).collect();
            let on = names.iter().position(|(v, _)| *v == line.value).unwrap_or(names.len());
            to = Combo::new(&line.id, tip, &words, w).change(change).choose(ui, &options, on).map(|n| names[n].0);
        }
        Control::Number(_) if line.minutes() => {
            let mut minutes = line.value as f32 / 60.0;
            let number = Number::new(&line.id, tip, w).step(0.1, 2).unit("min").change(change);
            if number.show(ui, &mut minutes) {
                to = Some(line.held(minutes * 60.0));
            }
        }
        Control::Number(bounds) => {
            let mut now = line.value as f32;
            let unit = if line.unit.is_empty() { &line.meaning } else { line.unit };
            let mut number = Number::new(&line.id, tip, w).step(0.2, 0).unit(unit).change(change);
            // Fit a range to the field only if one point of drag still moves at most one step.
            if let Some((lo, hi)) = bounds.filter(|(lo, hi)| hi > lo && hi.saturating_sub(*lo) <= w as i32) {
                number = number.ends([lo as f32, hi as f32]);
            }
            if let Some(own) = line.own {
                number = number.usual(own as f32);
            }
            if number.show(ui, &mut now) {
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
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let state = dock.cut(Edge::Top, Len::Part { share: 0.5, least: size::FORM_INLINE_MIN, most: f32::INFINITY });
    let (words, go) = match at {
        Some((line, _)) => (format!("Check line {line} in Script"), format!("Go to line {line}")),
        None => ("Check the game type script".to_owned(), "Show the script".to_owned()),
    };
    let hint = "The presets can't be read until the script builds";
    let why = format!("Shows the problem in Script. {message}");
    let pressed = state.draw(ui, |area| feedback::empty(ui, "presets-error", Icon::Error, &words, hint, Some((&go, &why)), area.size())).unwrap_or(false);
    if let Some((line, col)) = at {
        let _mono = crate::ui::kit::words::push_code(ui);
        // A letter of the code font is as wide as any other.
        let letter = ui.calc_text_size("0")[0].max(1.0);
        let area = dock.rest().pad(Pad::sides(space::EDGE, 0.0));
        let shown = lines::excerpt(&cx.app.rules.text, line, col, (area.width() / letter) as usize);
        let wide = shown.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32 * letter + letter;
        area.stick(Stick::Top, [wide, area.height()]).draw(ui, |area| {
            crate::ui::kit::layout::column_wide(ui, area.width(), |col| {
                for (n, words) in shown.iter().enumerate() {
                    let ink = match shown.len() - n {
                        1 => t::ERROR,
                        2 => t::TEXT,
                        _ => t::DIM,
                    };
                    col.band(size::ROW, |row| {
                        let ([x, y], _) = row.corners();
                        text(ui, &theme::paint(), x, y, row.height(), row.width(), ink, words);
                    });
                }
            });
        });
    }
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
