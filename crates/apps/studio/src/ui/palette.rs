//! Studio's keyboard command bar (docs/apps/studio/studio-redesign.md,
//! "Command bar"): one input over results in sections, each with a dim
//! header and its count. With a tag open its fields come first
//! (`fields::find` through `command.list`), then commands, tags and the
//! other destinations. Local clicks and keyboard picks run on the same
//! API instance as socket clients (`command.list`, `command.run`),
//! including its registered providers.
use std::collections::HashSet;

use dear_imgui_rs::{DrawListMut, Key, ListClipper, MouseButton, Ui, WindowFlags};
use serde_json::{Value, json};
use studio_proto::method as m;

use super::controls::fit_text;
use crate::api::Api;
use crate::app::App;
use crate::theme::{self, icon};

const POPUP: &str = "Command bar###palette";
/// Rows the bar asks `command.list` for: the open tag's fields, and the
/// other kinds together.
const LIMIT: usize = 200;
/// Rows the fields section shows before its `N more` row, when other
/// sections share the list.
const FIELD_CAP: usize = 8;
/// Rows any other section shows before its `N more` row.
const SECTION_CAP: usize = 5;
/// Rows the list is tall; Page Up and Page Down move this far.
const ROWS: usize = 14;
const HINT: &str = "Up/Down move · Enter go · Tab section · = values  > commands  # tags  @ objects  : panels  ? ask · Esc close";

#[derive(Clone, Copy, Default)]
pub(super) enum Mode {
    #[default]
    All,
    Open,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Open => "open",
        }
    }
}

/// One line of the result list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// A section's dim header and its row count.
    Header { section: Section, count: usize },
    /// `entries[i]`.
    Entry(usize),
    /// The rows a capped section leaves out; Enter or a click shows them.
    More { section: Section, hidden: usize },
}

impl Item {
    fn selectable(self) -> bool {
        !matches!(self, Item::Header { .. })
    }
}

/// The result sections, by row kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Section {
    Fields,
    Commands,
    Tags,
    Open,
    Panels,
    Objects,
    Ask,
    Other,
}

impl Section {
    fn of(kind: &str) -> Section {
        match kind {
            "field" => Section::Fields,
            "command" | "method" => Section::Commands,
            "tag" => Section::Tags,
            "level" | "project" | "recent" | "package" | "item" | "voice" | "map" => Section::Open,
            "panel" | "tab" | "scope" => Section::Panels,
            "object" | "placement" => Section::Objects,
            "chat" => Section::Ask,
            _ => Section::Other,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Section::Fields => "Fields",
            Section::Commands => "Commands",
            Section::Tags => "Tags",
            Section::Open => "Open",
            Section::Panels => "Panels",
            Section::Objects => "Objects",
            Section::Ask => "Ask",
            Section::Other => "Other",
        }
    }
}

/// The list for `entries` (in `command.list`'s order): the fields
/// section first, then each section in the order its best row comes. A
/// section shares the list capped ([`FIELD_CAP`], [`SECTION_CAP`]) with
/// a `More` row unless `expanded` holds it; a section alone is whole.
fn layout(entries: &[Value], expanded: &HashSet<Section>) -> Vec<Item> {
    let mut order: Vec<Section> = Vec::new();
    for e in entries {
        let s = Section::of(text(e, "kind"));
        if !order.contains(&s) {
            order.push(s);
        }
    }
    order.sort_by_key(|s| *s != Section::Fields);
    let alone = order.len() == 1;
    let mut items = Vec::new();
    for section in order {
        let rows: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| Section::of(text(e, "kind")) == section)
            .map(|(i, _)| i)
            .collect();
        items.push(Item::Header { section, count: rows.len() });
        let cap = match section {
            _ if alone || expanded.contains(&section) => usize::MAX,
            Section::Fields => FIELD_CAP,
            _ => SECTION_CAP,
        };
        items.extend(rows.iter().take(cap).map(|&i| Item::Entry(i)));
        if rows.len() > cap {
            items.push(Item::More { section, hidden: rows.len() - cap });
        }
    }
    items
}

/// The selectable item `delta` selectable items from `from`, held at
/// the ends; `from` itself when nothing is selectable.
fn step(items: &[Item], from: usize, delta: isize) -> usize {
    let picks: Vec<usize> = (0..items.len()).filter(|&i| items[i].selectable()).collect();
    let Some(at) = picks.iter().position(|&i| i >= from).or(picks.len().checked_sub(1)) else {
        return from;
    };
    let to = (at as isize + delta).clamp(0, picks.len() as isize - 1);
    picks[to as usize]
}

/// The first selectable item of the section after (or before) the one
/// holding `from`, wrapping round.
fn next_section(items: &[Item], from: usize, forward: bool) -> usize {
    let starts: Vec<usize> = (0..items.len())
        .filter(|&i| matches!(items[i], Item::Header { .. }))
        .collect();
    if starts.is_empty() {
        return from;
    }
    let here = starts.iter().rposition(|&s| s <= from).unwrap_or(0);
    let n = starts.len();
    let next = if forward { (here + 1) % n } else { (here + n - 1) % n };
    step(items, starts[next], 0)
}

/// The words a row's text is marked for: the query's, after its prefix
/// character, leaving out `group:` and `in:` filters.
fn marks(query: &str) -> Vec<String> {
    let q = query.trim_start();
    let q = q.strip_prefix(['>', '#', '@', ':', '?', '=']).unwrap_or(q);
    q.split_whitespace()
        .filter(|w| !w.contains(':'))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The byte ranges of `text` the words cover, in order, merged.
fn spans(text: &str, words: &[String]) -> Vec<(usize, usize)> {
    let lower = text.to_ascii_lowercase();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for w in words.iter().filter(|w| !w.is_empty()) {
        let mut from = 0;
        while let Some(i) = lower[from..].find(w.as_str()) {
            out.push((from + i, from + i + w.len()));
            from += i + w.len();
        }
    }
    out.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in out {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

#[derive(Default)]
pub(super) struct PaletteUi {
    opening: Option<Mode>,
    mode: Mode,
    query: String,
    entries: Vec<Value>,
    items: Vec<Item>,
    expanded: HashSet<Section>,
    /// The selected item of [`Self::items`].
    cursor: usize,
    form: Option<Vec<String>>,
    error: Option<String>,
    focus: bool,
}

impl PaletteUi {
    pub fn open(&mut self, mode: Mode) {
        self.opening = Some(mode);
    }

    pub fn is_open(&self, ui: &Ui) -> bool {
        self.opening.is_some() || ui.is_popup_open(POPUP)
    }

    /// The entry the cursor is on, if it is on one.
    fn selected(&self) -> Option<usize> {
        match self.items.get(self.cursor) {
            Some(Item::Entry(i)) => Some(*i),
            _ => None,
        }
    }

    fn relayout(&mut self) {
        self.items = layout(&self.entries, &self.expanded);
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App, api: &mut Api) {
        let opening = self.opening.take();
        if let Some(mode) = opening {
            *self = Self {
                mode,
                focus: true,
                ..Self::default()
            };
            api.begin_command_bar();
            ui.open_popup(POPUP);
        }
        let Some(_popup) = ui
            .begin_modal_popup_config(POPUP)
            .flags(
                WindowFlags::ALWAYS_AUTO_RESIZE
                    | WindowFlags::NO_SAVED_SETTINGS
                    | WindowFlags::NO_MOVE,
            )
            .begin()
        else {
            api.end_command_bar();
            return;
        };
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            if self.form.take().is_some() {
                self.focus = true;
                self.error = None;
            } else {
                ui.close_current_popup();
                api.end_command_bar();
            }
            return;
        }

        let width = theme::PALETTE_WIDTH.min(ui.main_viewport().work_size()[0] * 0.9);
        let enter = ui.is_key_pressed_with_repeat(Key::Enter, false)
            || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false);
        let chosen = self.selected();
        if self.form.is_some() && chosen.is_none() {
            self.form = None;
        }
        if let (Some(inputs), Some(at)) = (self.form.as_mut(), chosen) {
            let entry = &self.entries[at];
            let fields = fields(entry);
            if draw_fields(
                ui,
                width,
                entry,
                fields,
                inputs,
                std::mem::take(&mut self.focus),
            ) || enter
            {
                match arguments(fields, inputs) {
                    Ok(params) => self.run(ui, app, api, params),
                    Err(error) => self.error = Some(error),
                }
            }
        } else {
            if std::mem::take(&mut self.focus) {
                ui.set_keyboard_focus_here();
            }
            ui.set_next_item_width(width);
            let query_id = match self.mode {
                Mode::All => "##palette-query",
                Mode::Open => "##open-query",
            };
            let changed = ui
                .input_text(query_id, &mut self.query)
                .hint(match self.mode {
                    Mode::Open => "Open a level, project, tag or object…",
                    Mode::All => "Search fields, commands, tags…",
                })
                .build();
            if opening.is_some() || changed {
                self.error = None;
                self.entries.clear();
                self.expanded.clear();
                match api.call(
                    app,
                    m::COMMAND_LIST,
                    json!({"query": self.query, "mode": self.mode.name(), "limit": LIMIT}),
                ) {
                    Ok(mut result) => {
                        if let Value::Array(rows) = result["entries"].take() {
                            self.entries = rows;
                        }
                    }
                    Err(error) => self.error = Some(error.message),
                }
                self.relayout();
                self.cursor = step(&self.items, 0, 0);
            }
            let previous = self.cursor;
            let key = |k| ui.is_key_pressed_with_repeat(k, true);
            let tab = ui.is_key_pressed_with_repeat(Key::Tab, false);
            if key(Key::DownArrow) {
                self.cursor = step(&self.items, self.cursor, 1);
            } else if key(Key::UpArrow) {
                self.cursor = step(&self.items, self.cursor, -1);
            } else if key(Key::PageDown) {
                self.cursor = step(&self.items, self.cursor, ROWS as isize);
            } else if key(Key::PageUp) {
                self.cursor = step(&self.items, self.cursor, -(ROWS as isize));
            } else if key(Key::Home) {
                self.cursor = step(&self.items, 0, 0);
            } else if key(Key::End) {
                self.cursor = step(&self.items, self.items.len(), 0);
            } else if tab {
                // Tab would move the keyboard focus off the input: keep it.
                self.cursor = next_section(&self.items, self.cursor, !ui.io().key_shift());
                self.focus = true;
            }
            let clicked = self.results(
                ui,
                width,
                opening.is_some() || changed || previous != self.cursor,
            );
            if enter || clicked {
                self.activate(ui, app, api);
            }
        }
        if let Some(error) = &self.error {
            ui.separator();
            let _color = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::ERROR);
            ui.text_wrapped(error);
        }
    }

    /// Enter on the cursor: a `More` row shows its section whole; an
    /// entry with arguments opens their form; any other runs.
    fn activate(&mut self, ui: &Ui, app: &mut App, api: &mut Api) {
        match self.items.get(self.cursor).copied() {
            Some(Item::More { section, .. }) => {
                self.expanded.insert(section);
                self.relayout();
                // The first row it hid now sits where the More row was.
                self.cursor = step(&self.items, self.cursor, 0);
                self.focus = true;
            }
            Some(Item::Entry(i)) => {
                let entry = &self.entries[i];
                if !entry["enabled"].as_bool().unwrap_or(true) {
                    return;
                }
                let n = fields(entry).len();
                if n > 0 {
                    self.form = Some(vec![String::new(); n]);
                    self.focus = true;
                    self.error = None;
                } else {
                    self.run(ui, app, api, json!({}));
                }
            }
            _ => {}
        }
    }

    /// The list, the selected row's detail and the key hint. True when a
    /// row was activated by the mouse (a double click, or one click on a
    /// `More` row).
    fn results(&mut self, ui: &Ui, width: f32, reveal: bool) -> bool {
        let row_height = ui.frame_height_with_spacing();
        let height = (row_height * ROWS as f32).min(ui.main_viewport().work_size()[1] * 0.5);
        let words = marks(&self.query);
        let mut activated = false;
        theme::fixed_pane(ui, "##palette-results", [width, height], || {
            if self.items.is_empty() {
                ui.text_disabled(if self.query.trim().is_empty() { "Type to search" } else { "No results" });
                return;
            }
            let mut clipper = ListClipper::new(self.items.len()).begin(ui);
            if reveal {
                clipper.include_item_by_index(self.cursor);
            }
            for i in clipper.iter() {
                let item = self.items[i];
                let selected = self.cursor == i;
                let hit = match item {
                    Item::Header { section, count } => {
                        header(ui, &self.entries, section, count);
                        false
                    }
                    Item::Entry(e) => entry_row(ui, &self.entries[e], i, selected, &words),
                    Item::More { hidden, .. } => more_row(ui, i, selected, hidden),
                };
                if hit {
                    self.cursor = i;
                    self.focus = true;
                    self.error = None;
                    activated = matches!(item, Item::More { .. })
                        || ui.is_mouse_double_clicked(MouseButton::Left);
                }
                if reveal && selected && !ui.is_item_visible() {
                    ui.set_scroll_here_y(0.5);
                }
            }
        });
        // The selected row's detail, one line.
        let detail = self.selected().map_or("", |i| text(&self.entries[i], "detail"));
        let detail = detail.lines().next().unwrap_or("");
        ui.text_colored(theme::DIM, fit_text(ui, detail, width));
        ui.separator();
        ui.text_disabled(fit_text(ui, HINT, width));
        activated
    }

    fn run(&mut self, ui: &Ui, app: &mut App, api: &mut Api, params: Value) {
        let Some(at) = self.selected() else { return };
        let id = &self.entries[at]["id"];
        match api.call(
            app,
            m::COMMAND_RUN,
            json!({
                "id": id, "query": self.query, "mode": self.mode.name(), "params": params
            }),
        ) {
            Ok(_) => {
                ui.close_current_popup();
                api.end_command_bar();
            }
            Err(error) => self.error = Some(error.message),
        }
    }
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or("")
}

fn fields(entry: &Value) -> &[Value] {
    entry["fields"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// A section's header: its title (the fields' names their tag) and, at
/// the right, its count. Not selectable.
fn header(ui: &Ui, entries: &[Value], section: Section, count: usize) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail_width();
    let h = ui.frame_height();
    ui.dummy([w, h]);
    if !ui.is_item_visible() {
        return;
    }
    let title = match section {
        Section::Fields => {
            let tag = entries
                .iter()
                .find_map(|e| e["field"]["tag"].as_str())
                .unwrap_or_default();
            format!("Fields in {tag}")
        }
        s => s.title().to_owned(),
    };
    let ty = y + (h - ui.text_line_height()) * 0.5;
    let count = count.to_string();
    let count_x = x + w - ui.calc_text_size(&count)[0] - 4.0;
    let draw = ui.get_window_draw_list();
    draw.add_text([x + 2.0, ty], theme::DIM, fit_text(ui, &title, (count_x - x - 12.0).max(0.0)));
    draw.add_text([count_x, ty], theme::DIM, &count);
    draw.add_line([x, y + h], [x + w, y + h], theme::RAISED).build();
}

/// `text` from `x`, cut to `max` wide, the words' matches in the accent
/// colour; the x it ends at.
fn marked(ui: &Ui, draw: &DrawListMut<'_>, x: f32, y: f32, text: &str, words: &[String], color: [f32; 4], max: f32) -> f32 {
    if max <= 0.0 {
        return x;
    }
    let text = fit_text(ui, text, max);
    let mut at = 0;
    let mut cx = x;
    let mut put = |piece: &str, color| {
        if !piece.is_empty() {
            draw.add_text([cx, y], color, piece);
            cx += ui.calc_text_size(piece)[0];
        }
    };
    for (a, b) in spans(&text, words) {
        put(&text[at..a], color);
        put(&text[a..b], theme::ACCENT);
        at = b;
    }
    put(&text[at..], color);
    cx
}

/// One result: a glyph, the label with its matches marked and, for a
/// field, its crumbs before it and its value and kind at the right; for
/// any other row its detail dim after the label and its shortcut at the
/// right.
fn entry_row(ui: &Ui, entry: &Value, i: usize, selected: bool, words: &[String]) -> bool {
    let kind = text(entry, "kind");
    let glyph = match kind {
        "field" => icon::SLIDERS,
        "tag" => icon::BOX,
        "placement" | "object" => icon::CROSSHAIR,
        "map" | "level" => icon::MAP,
        "scope" | "panel" | "tab" => icon::LAYERS,
        "package" => icon::PACKAGE,
        "voice" => icon::SOUND,
        "project" => icon::FOLDER,
        "command" | "method" => icon::ZAP,
        _ => icon::FILE,
    };
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail_width();
    let height = ui.frame_height();
    let clicked = ui
        .selectable_config(format!("##palette-{i}"))
        .size([0.0, height])
        .selected(selected)
        .close_popups(false)
        .allow_double_click(true)
        .build();
    if !ui.is_item_visible() {
        return clicked;
    }
    let ty = y + (height - ui.text_line_height()) * 0.5;
    let enabled = entry["enabled"] != false;
    let color = if enabled { theme::TEXT } else { theme::DIM };
    let draw = ui.get_window_draw_list();
    draw.add_text([x + 2.0, ty], theme::DIM, glyph);
    let left = x + ui.frame_height();
    let label = text(entry, "label");
    let label = label.lines().next().unwrap_or("");
    let span = right - left;
    let field = &entry["field"];
    if field.is_object() {
        // [crumbs >] Label ........ value   kind
        let kind_words = text(field, "type");
        let kind_text = fit_text(ui, kind_words, span * 0.2);
        let kind_x = right - ui.calc_text_size(&kind_text)[0] - 4.0;
        draw.add_text([kind_x, ty], theme::DIM, &kind_text);
        let value = text(field, "value");
        let value_max = span * 0.32;
        let value_w = ui.calc_text_size(&fit_text(ui, value, value_max))[0];
        let value_x = kind_x - 12.0 - value_w;
        marked(ui, &draw, value_x, ty, value, words, color, value_max);
        let crumbs: Vec<&str> = field["crumbs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let limit = value_x - 12.0;
        let mut cx = left;
        for crumb in crumbs {
            cx = marked(ui, &draw, cx, ty, crumb, words, theme::DIM, limit - cx);
            cx = marked(ui, &draw, cx, ty, " › ", &[], theme::DIM, limit - cx);
        }
        marked(ui, &draw, cx, ty, label, words, color, limit - cx);
    } else {
        let shortcut = text(entry, "shortcut");
        let key_x = right - ui.calc_text_size(shortcut)[0] - 4.0;
        draw.add_text([key_x, ty], theme::DIM, shortcut);
        let limit = key_x - if shortcut.is_empty() { 0.0 } else { 12.0 };
        let cx = marked(ui, &draw, left, ty, label, words, color, (limit - left).min(span * 0.6));
        let detail = text(entry, "detail");
        let detail = detail.lines().next().unwrap_or("");
        marked(ui, &draw, cx + 12.0, ty, detail, words, theme::DIM, limit - cx - 12.0);
    }
    clicked
}

/// A capped section's `N more` row.
fn more_row(ui: &Ui, i: usize, selected: bool, hidden: usize) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let height = ui.frame_height();
    let clicked = ui
        .selectable_config(format!("##palette-more-{i}"))
        .size([0.0, height])
        .selected(selected)
        .close_popups(false)
        .build();
    if ui.is_item_visible() {
        let ty = y + (height - ui.text_line_height()) * 0.5;
        ui.get_window_draw_list()
            .add_text([x + ui.frame_height(), ty], theme::DIM, format!("{hidden} more"));
    }
    clicked
}

fn draw_fields(
    ui: &Ui,
    width: f32,
    entry: &Value,
    fields: &[Value],
    inputs: &mut [String],
    focus: bool,
) -> bool {
    ui.text(text(entry, "label"));
    ui.separator();
    let line = ui.frame_height_with_spacing() + ui.text_line_height_with_spacing();
    let height = (line * fields.len() as f32).min(ui.main_viewport().work_size()[1] * 0.45);
    theme::fixed_pane(ui, "##command-args", [width, height], || {
            for (i, (field_def, input)) in fields.iter().zip(inputs).enumerate() {
                let name = text(field_def, "name");
                let shape = text(field_def, "shape");
                let optional = if field_def["required"] == true {
                    ""
                } else {
                    " (optional)"
                };
                ui.text(format!("{name}{optional}"));
                if focus && i == 0 {
                    ui.set_keyboard_focus_here();
                }
                let example = &field_def["example"];
                let hint = if example.is_null() {
                    shape.to_owned()
                } else {
                    format!(
                        "{shape}   e.g. {}",
                        example
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| example.to_string())
                    )
                };
                ui.set_next_item_width(-1.0);
                ui.input_text(format!("##arg-{name}"), input)
                    .hint(hint)
                    .build();
            }
        });
    let clicked = ui.button("Run");
    ui.same_line();
    ui.text_disabled("Tab  Next argument     Enter  Run     Esc  Back");
    clicked
}

/// Text and enum fields accept unquoted text. Structured values and
/// numbers use JSON literals, including explicit null and the empty string.
fn arguments(fields: &[Value], inputs: &[String]) -> Result<Value, String> {
    let mut params = serde_json::Map::new();
    for (spec, input) in fields.iter().zip(inputs) {
        let name = text(spec, "name");
        if input.trim().is_empty() {
            if spec["required"] == true {
                return Err(format!("Enter a value for {name}"));
            }
            continue;
        }
        let shape = text(spec, "shape");
        let scalar = shape.split_whitespace().next().unwrap_or("");
        let literal = match scalar {
            "string" | "path" => serde_json::from_str::<String>(input)
                .unwrap_or_else(|_| input.to_owned())
                .into(),
            _ => match serde_json::from_str(input) {
                Ok(value) => value,
                Err(_)
                    if matches!(
                        scalar,
                        "integer" | "number" | "boolean" | "object" | "array"
                    ) || scalar.starts_with(['[', '{']) =>
                {
                    return Err(format!("{name} expects {shape}"));
                }
                Err(_) => Value::String(input.to_owned()),
            },
        };
        params.insert(name.to_owned(), literal);
    }
    Ok(Value::Object(params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_preserves_string_ids_and_parses_typed_arguments() {
        let fields = [
            json!({"name":"name", "shape":"string", "required":true}),
            json!({"name":"at", "shape":"[x,y,z]", "required":true}),
            json!({"name":"snap", "shape":"boolean", "required":false}),
            json!({"name":"count", "shape":"integer", "required":false}),
        ];
        let args = ["007", "[1,2,3]", "false", ""].map(String::from);
        assert_eq!(
            arguments(&fields, &args).unwrap(),
            json!({"name":"007", "at":[1,2,3], "snap":false})
        );
        assert!(arguments(&fields, &["", "bad", "", ""].map(String::from)).is_err());
        assert!(arguments(&fields, &["007", "bad", "", ""].map(String::from)).is_err());
    }

    fn rows(kinds: &[&str]) -> Vec<Value> {
        kinds.iter().map(|k| json!({"kind": k, "label": k})).collect()
    }

    #[test]
    fn fields_come_first_and_sections_cap_with_a_more_row() {
        let mut kinds = vec!["command", "tag"];
        kinds.extend(std::iter::repeat_n("field", 10));
        kinds.push("command");
        let entries = rows(&kinds);
        let items = layout(&entries, &HashSet::new());
        assert_eq!(items[0], Item::Header { section: Section::Fields, count: 10 });
        assert_eq!(items[1], Item::Entry(2));
        assert_eq!(items[1 + FIELD_CAP], Item::More { section: Section::Fields, hidden: 2 });
        // Then the others in the order their best row came.
        assert_eq!(items[2 + FIELD_CAP], Item::Header { section: Section::Commands, count: 2 });
        assert_eq!(items[3 + FIELD_CAP..5 + FIELD_CAP], [Item::Entry(0), Item::Entry(12)]);
        assert_eq!(items[5 + FIELD_CAP], Item::Header { section: Section::Tags, count: 1 });
        // Expanded, the fields are whole.
        let open = layout(&entries, &HashSet::from([Section::Fields]));
        assert!(!open.iter().any(|i| matches!(i, Item::More { .. })));
        assert_eq!(open.len(), items.len() + 1);
        // A section alone is never capped.
        let alone = layout(&rows(&["tag"; 30]), &HashSet::new());
        assert_eq!(alone.len(), 31);
    }

    #[test]
    fn keys_skip_headers_and_tab_jumps_sections() {
        let entries = rows(&["field", "field", "command", "command", "tag"]);
        let items = layout(&entries, &HashSet::new());
        // Header, 2 fields, header, 2 commands, header, 1 tag.
        let first = step(&items, 0, 0);
        assert_eq!(first, 1);
        assert_eq!(step(&items, first, 1), 2);
        assert_eq!(step(&items, 2, 1), 4);
        assert_eq!(step(&items, 4, -1), 2);
        assert_eq!(step(&items, 1, -1), 1);
        assert_eq!(step(&items, 1, ROWS as isize), 7);
        assert_eq!(step(&items, items.len(), 0), 7);
        assert_eq!(next_section(&items, 1, true), 4);
        assert_eq!(next_section(&items, 4, true), 7);
        assert_eq!(next_section(&items, 7, true), 1);
        assert_eq!(next_section(&items, 1, false), 7);
    }

    #[test]
    fn matches_are_marked_case_blind_and_merged() {
        let words = marks("=  Rounds sec group:weap");
        assert_eq!(words, ["rounds", "sec"]);
        assert_eq!(spans("Rounds per second", &words), [(0, 6), (11, 14)]);
        assert_eq!(spans("aaa", &marks("aa a")), [(0, 3)]);
        assert!(spans("Speed", &marks("")).is_empty());
    }
}
