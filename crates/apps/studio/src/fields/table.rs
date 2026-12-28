//! The element table (docs/apps/studio/editor-tags.md, "The form"): a
//! list's entries with their fields as columns, 8 rows tall over the
//! selected element's rows, when **Show as a table** in the list's menu is
//! on. Its rows are built only as they scroll into view (a list clipper),
//! so 19,365 elements cost what 8 do.
//!
//! - `#` is the zero-based index the path, the API and the bytes use.
//! - The title is the element's, told apart from equal ones ([`titles`]).
//! - The columns are the first four named scalar or fixed text fields
//!   ([`default_columns`]); **Columns** picks any.
//! - **Filter** matches the index, the title and the columns' values
//!   (`=0.65` matches a value), and the count reads `3 of 893`.
//! - `#` jumps to an index; out of range is refused in the box.
//! - A header click sorts; sorting is a view, the `#` column keeps the
//!   real indices.
//! - A bar marks a changed element; **Changed** lists only those.
//! - Shift- and Cmd-click pick elements for the list's commands; Up and
//!   Down select, Cmd+Up and Cmd+Down go to the first and the last,
//!   Alt+Up and Shift+Alt+Down move the selected element.
//! - A number, choice or text cell is typed into in place (Enter sets it).
//!
//! [`View`] is the table's state per list, kept with the form's
//! ([`super::form::Shown::table`]); [`page`] is the table as data, what
//! `tag.table` answers.
use std::cmp::Ordering;
use std::collections::BTreeSet;

use dear_imgui_rs::{Key, ListClipper, TableColumnWidth};
use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, Hint, Kind, Layout};

use super::block_bar::Bar;
use super::{Cx, row, titles};
use crate::app::interact::{Payload, Target, doc_drop_check};
use crate::app::tag_structure::thousands;
use crate::app::{Action, TagDoc, field_range, field_units, tag_api};
use crate::theme;
use crate::ui::kit::form::sheet;
use crate::ui::kit::{field::Boxed, number};
use crate::ui::interact::{self as pick, Pick};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::selection::{self, Bounds, Drag, Follow};
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch;

/// Rows the table shows before it scrolls, until its edge is dragged.
pub const ROWS: u32 = 8;
/// Columns a table starts with.
pub const COLUMNS: usize = 4;
/// Fewest rows the table's edge drags it to.
const ROWS_MIN: u32 = 3;

pub(super) type Sweep = Drag<(u32, BTreeSet<u32>)>;

/// What an open list shows, by its count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// Its header alone, with **Add**.
    Empty,
    /// The element's rows, no list of one.
    Element,
    /// A choice of entries and the fields of the one selected.
    List,
}

impl Opens {
    pub fn of(count: u32) -> Self {
        match count {
            0 => Self::Empty,
            1 => Self::Element,
            _ => Self::List,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Element => "element",
            Self::List => "list",
        }
    }
}

/// What a table sorts by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SortBy {
    Index,
    Title,
    /// A column, by its field's name.
    Field(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sort {
    pub by: SortBy,
    pub descending: bool,
}

/// One list's table, as it was left: not saved with the layout.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// **Show as a table**: the list shows as one.
    pub table: bool,
    pub filter: String,
    /// The index typed into the `#` box, until it is used.
    pub jump: String,
    pub sort: Option<Sort>,
    /// The columns picked, by field name; none for [`default_columns`].
    pub columns: Option<Vec<String>>,
    /// Rows tall.
    pub rows: u32,
    /// `⤢`: the table takes the form's height.
    pub whole: bool,
    /// **Changed**: only changed elements.
    pub changed_only: bool,
    /// The element compared with the one shown (**Compare with**), shown
    /// in the element's place ([`super::compare`]).
    pub compare: Option<u32>,
    /// The comparison lists only the fields that differ.
    pub only_differing: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            table: false,
            filter: String::new(),
            jump: String::new(),
            sort: None,
            columns: None,
            rows: ROWS,
            whole: false,
            changed_only: false,
            compare: None,
            only_differing: false,
        }
    }
}

/// The fields a column can show: the named scalar or fixed text fields.
pub fn choosable(child: &Layout) -> Vec<&Field> {
    child
        .fields
        .iter()
        .filter(|f| f.named && titles::scalar(&f.kind))
        .collect()
}

/// The columns a table starts with: the first [`COLUMNS`] of [`choosable`].
pub fn default_columns(child: &Layout) -> Vec<String> {
    choosable(child).into_iter().take(COLUMNS).map(|f| f.name.clone()).collect()
}

/// The fields of the columns shown: the picked ones that the layout has,
/// in the layout's order, else the defaults.
pub fn columns<'l>(child: &'l Layout, picked: Option<&[String]>) -> Vec<&'l Field> {
    match picked {
        Some(names) => choosable(child).into_iter().filter(|f| names.contains(&f.name)).collect(),
        None => choosable(child).into_iter().take(COLUMNS).collect(),
    }
}

/// A list containing only a fixed name needs one editable title, not a
/// second copy of the same words. Hiding that column restores Title.
fn name_column(child: &Layout, cols: &[Field]) -> bool {
    child.fields.len() == 1 && cols.len() == 1 && titles::text_kind(&cols[0].kind)
}

/// Whether the element at `at` differs from its own element in the loaded
/// file (a new element always does): what the table's bar marks.
pub fn element_changed(doc: &TagDoc, tag: TagId, at: u32, child: &Layout) -> bool {
    if !doc.is_changed(tag) {
        return false;
    }
    match (doc.read(tag, at, child.size), doc.read_origin(tag, at, 0, child.size)) {
        (Some(now), Ok(Some(file))) => now.as_slice() != file,
        (Some(_), Ok(None)) => true,
        (Some(_), Err(_)) => true,
        _ => false,
    }
}

/// Whether a row matches the filter: every word in its index, title and
/// cells (case-insensitive); `=0.65` matches a cell of that value.
pub fn matches(filter: &str, index: u32, title: &str, cells: &[String]) -> bool {
    let filter = filter.trim();
    if filter.is_empty() {
        return true;
    }
    if let Some(want) = filter.strip_prefix('=') {
        let want = want.trim();
        return cells.iter().any(|c| same_value(c, want));
    }
    let text = format!("{index} {title} {}", cells.join(" ")).to_lowercase();
    filter
        .split_whitespace()
        .all(|w| text.contains(&w.to_lowercase()))
}

/// Whether a cell's text is the value typed: numbers as numbers (a
/// single's `0.6499999` is `0.65`), else the words.
fn same_value(cell: &str, want: &str) -> bool {
    match (cell.parse::<f64>(), want.parse::<f64>()) {
        (Ok(a), Ok(b)) => (a - b).abs() <= 1e-4 * b.abs().max(1.0),
        _ => cell.eq_ignore_ascii_case(want),
    }
}

/// The index typed into the `#` box, from 0.
pub fn jump(text: &str, count: u32) -> Result<u32, String> {
    let last = count.checked_sub(1).ok_or("the list has no elements")?;
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|&i| i <= last)
        .ok_or_else(|| format!("type an index from 0 to {last}"))
}

/// A cell's value as its key for a sort.
#[derive(Clone, Debug, PartialEq)]
enum SortKey {
    Number(f64),
    Text(String),
}

fn sort_key(v: &Value) -> SortKey {
    match v {
        Value::Number(n) => SortKey::Number(n.as_f64().unwrap_or(0.0)),
        other => SortKey::Text(titles::value_words(other).to_lowercase()),
    }
}

fn compare_keys(a: &SortKey, b: &SortKey) -> Ordering {
    match (a, b) {
        (SortKey::Number(a), SortKey::Number(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
        (SortKey::Number(_), SortKey::Text(_)) => Ordering::Less,
        (SortKey::Text(_), SortKey::Number(_)) => Ordering::Greater,
        (SortKey::Text(a), SortKey::Text(b)) => a.cmp(b),
    }
}

/// The element indices the table lists, in its order: filtered, then
/// sorted (ties by index). With no filter, no **Changed** and no sort it
/// reads nothing.
pub fn order(
    doc: &TagDoc,
    tag: TagId,
    list: &row::List,
    child: &Layout,
    titles: &[Option<String>],
    view: &View,
) -> Vec<u32> {
    let cols = columns(child, view.columns.as_deref());
    let at = |i: u32| list.address + i * child.size;
    let filtering = !view.filter.trim().is_empty();
    let mut out: Vec<u32> = (0..list.count)
        .filter(|&i| !view.changed_only || element_changed(doc, tag, at(i), child))
        .filter(|&i| {
            !filtering || {
                let cells: Vec<String> = cols
                    .iter()
                    .map(|f| titles::value_words(&titles::cell(doc, tag, at(i), f)))
                    .collect();
                matches(&view.filter, i, titles::title(titles, i).unwrap_or(""), &cells)
            }
        })
        .collect();
    let Some(sort) = &view.sort else {
        return out;
    };
    match &sort.by {
        SortBy::Index => {}
        SortBy::Title => out.sort_by_cached_key(|&i| titles::title(titles, i).unwrap_or("").to_lowercase()),
        SortBy::Field(name) => {
            if let Some(f) = child.fields.iter().find(|f| &f.name == name) {
                let mut keyed: Vec<(SortKey, u32)> = out
                    .iter()
                    .map(|&i| (sort_key(&titles::cell(doc, tag, at(i), f)), i))
                    .collect();
                keyed.sort_by(|a, b| compare_keys(&a.0, &b.0).then(a.1.cmp(&b.1)));
                out = keyed.into_iter().map(|(_, i)| i).collect();
            }
        }
    }
    if sort.descending {
        out.reverse();
    }
    out
}

/// One row of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub index: u32,
    /// The element title or its zero-based index.
    pub title: String,
    /// Column values, with fixed strings decoded for display.
    pub cells: Vec<Value>,
    pub changed: bool,
}

/// Element `i`'s row: only its own bytes are read.
pub fn line(
    doc: &TagDoc,
    tag: TagId,
    list: &row::List,
    child: &Layout,
    cols: &[&Field],
    titles: &[Option<String>],
    i: u32,
) -> Line {
    let at = list.address + i * child.size;
    Line {
        index: i,
        title: titles::title(titles, i).map(str::to_owned).unwrap_or_else(|| i.to_string()),
        cells: cols.iter().map(|f| titles::cell(doc, tag, at, f)).collect(),
        changed: element_changed(doc, tag, at, child),
    }
}

/// A page of a list's table: what `tag.table` answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub count: u32,
    pub capacity: u32,
    /// Rows the filter and **Changed** keep.
    pub matched: u32,
    /// The columns' field names.
    pub columns: Vec<String>,
    pub lines: Vec<Line>,
}

impl Page {
    pub fn json(&self) -> Value {
        json!({
            "count": self.count,
            "capacity": self.capacity,
            "matched": self.matched,
            "opens": Opens::of(self.count).id(),
            "columns": self.columns,
            "rows": self.lines.iter().map(|l| json!({
                "index": l.index,
                "title": l.title,
                "cells": l.cells,
                "changed": l.changed,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Rows `from` to `from + count` of the table of the list whose pair is at
/// `pair`, in the table's order. Only those rows are read.
pub fn page(
    doc: &TagDoc,
    tag: TagId,
    pair: u32,
    list: &row::List,
    child: &Layout,
    view: &View,
    from: usize,
    count: usize,
) -> Page {
    let titles = titles::of_list(doc, tag, pair, list, child);
    let order = order(doc, tag, list, child, &titles, view);
    let cols = columns(child, view.columns.as_deref());
    Page {
        count: list.count,
        capacity: list.capacity,
        matched: order.len() as u32,
        columns: cols.iter().map(|f| f.name.clone()).collect(),
        lines: order
            .iter()
            .skip(from)
            .take(count)
            .map(|&i| line(doc, tag, list, child, &cols, &titles, i))
            .collect(),
    }
}

/// Fields that accept a typed value. Fixed strings also need valid text bytes.
fn editable(f: &Field) -> bool {
    (titles::text_kind(&f.kind) || matches!(f.kind, Kind::Int { count: 1, .. } | Kind::Float { count: 1, .. } | Kind::Enum { .. } | Kind::StringId))
        && f.storage_refusal().is_none()
}

/// What a cell's typed text sets: a number, else the words (a choice's
/// name, a string ID's text).
fn typed_value(text: &str) -> Value {
    let text = text.trim();
    if let Ok(n) = text.parse::<i64>() {
        return json!(n);
    }
    if let Ok(x) = text.parse::<f64>() {
        return json!(x);
    }
    Value::String(text.to_owned())
}

impl Cx<'_, '_> {
    /// Use the same drag, units, range checks and undo boundary as a
    /// number in the entry below. Angles on disk are in radians.
    fn table_number(&mut self, field: &Field, at: u32, path: &str, value: f64, id: &str, width: f32) {
        let ui = self.ui;
        let guide = self.doc.tag(self.tag)
            .and_then(|t| field_units::guide(t.group, &format!("{path}.{}", field.name), field));
        let unit = guide.and_then(|g| g.unit).and_then(|(unit, _)| row::suffix(unit));
        let _sheet = number::sheet_numbers(unit, None);
        let name = row::label(field);
        let tip = Tip::new(&name, "Drag to change the value or click to type it");
        let well = Boxed { tip, width, ..Default::default() };
        let bytes = match field.kind {
            Kind::Int { bytes, .. } => {
                let (lo, hi) = row::int_bounds(field).unwrap_or((i64::MIN, i64::MAX));
                let result = well.show(ui, |w| sheet::integer(ui, id, value as i64, w, 0.2, lo, hi, None));
                if let Some(why) = result.refused {
                    tips::says(ui, why);
                }
                result.taken.map(|v| v.to_le_bytes()[..bytes as usize].to_vec())
            }
            Kind::Float { hint, .. } => {
                let angle = hint == Hint::Angle;
                let mut shown = if angle { (value as f32).to_degrees() } else { value as f32 };
                let speed = guide.map_or(0.01, |g| g.step as f32);
                let was = shown;
                let changed = well.show(ui, |w| {
                    number::number_f32(ui, id, &mut shown, w, speed, if angle { 2 } else { 4 }) // tip: Boxed
                }) && !(angle && format!("{was:.2}") == format!("{shown:.2}"));
                let stored = if angle { shown.to_radians() } else { shown };
                let verdict = changed.then(|| match field_range::outside(field, &[f64::from(stored)]) {
                    Some(_) => Err(format!("Use a value in the range {}", field_range::words(field).unwrap_or_default())),
                    None => Ok(()),
                });
                let accepted = verdict == Some(Ok(()));
                if let Some(why) = sheet::checked(ui, verdict) {
                    tips::says(ui, why);
                }
                accepted.then(|| stored.to_le_bytes().to_vec())
            }
            _ => return,
        };
        if let Some(bytes) = bytes {
            self.write(at + field.offset, bytes, &field.name);
        }
        self.after();
    }

    /// Filter, jump and change which columns or rows the table shows.
    fn table_tools(&self, bar: &Bar<'_>, view: &mut View, titles: &[Option<String>], to: &mut Option<u32>) -> (Vec<u32>, Option<u32>) {
        let Bar { r, list, child, shown, .. } = *bar;
        let ui = self.ui;
        let (doc, tag, n) = (self.doc, self.tag, list.count);
        crate::ui::kit::bar::action_group(ui, |row| {
            let filter_w = ui.content_region_avail()[0].min(size::LIST_SIDE_MIN);
            row.item(filter_w, |ui| sheet::search(ui, "##table-filter", &format!("Filter {}", thousands(n)), &mut view.filter, filter_w));
            if ui.is_item_hovered() {
                tips::says(ui, "Words in the index, title or columns; =0.65 matches a value");
            }
            let order = order(doc, tag, list, child, titles, view);
            if !view.filter.trim().is_empty() || view.changed_only {
                let count = format!("{} of {}", thousands(order.len() as u32), thousands(n));
                row.item(ui.calc_text_size(&count)[0], |ui| {
                    ui.align_text_to_frame_padding();
                    crate::ui::kit::words::muted(ui, count);
                });
            }
            let jump_w = ui.calc_text_size("Go to #")[0] + 2.0 * crate::ui::kit::tokens::density::space().bar_control_pad + space::edge();
            let entered = row.item(jump_w, |ui| sheet::entry(ui, "##table-jump", &mut view.jump, "Go to #", jump_w));
            let jumped = jump(&view.jump, n);
            if ui.is_item_hovered() {
                tips::says(ui, match &jumped {
                    Ok(i) => format!("Enter shows element {i}"),
                    Err(why) => format!("The index to show: {why}"),
                });
            }
            if !view.jump.trim().is_empty()
                && let Err(why) = &jumped
            {
                row.item(ui.calc_text_size(why)[0], |ui| {
                    ui.align_text_to_frame_padding();
                    crate::ui::kit::words::coloured(ui, theme::ERROR, why);
                });
            }
            let mut scroll_to = self.st.focus_blocks.contains(&r.address).then_some(shown).filter(|_| self.st.has_field_focus(tag));
            if entered && let Ok(i) = jumped {
                *to = Some(i);
                scroll_to = Some(i);
                view.jump.clear();
            }
            let only = Tool::new("table-changed", Icon::Filter, "Only changed", "Lists the entries that differ from the file");
            if row.item(size::field(), |ui| only.side(size::field()).on(view.changed_only).show(ui)) {
                view.changed_only = !view.changed_only;
            }
            let pick_columns = Button::new("table-columns", "Columns", "Picks the fields shown as columns").beside_field();
            if row.show(pick_columns) {
                menu::open_below(ui, "##table-columns-list", false);
            }
            if let Some(_popup) = menu::popup(ui, "##table-columns-list") {
                let mut names = view.columns.clone().unwrap_or_else(|| default_columns(child));
                let mut changed = false;
                for f in choosable(child) {
                    let on = names.contains(&f.name);
                    if MenuRow::new(&f.name, &row::label(f)).does("Shows the field as a column").check(on).show(ui) {
                        changed = true;
                        if on {
                            names.retain(|x| x != &f.name);
                        } else {
                            names.push(f.name.clone());
                        }
                    }
                }
                if changed {
                    view.columns = Some(names);
                }
            }
            let (words, does) = if view.whole { ("Shorter", "Gives it back its own height") } else { ("Taller", "Gives the table the form's height") };
            let whole = Button::new("table-whole", words, does).beside_field();
            if row.show(whole) {
                view.whole = !view.whole;
            }
            (order, scroll_to)
        })
    }

    /// The element table of the open list `bar`: its tools line, then the
    /// rows. The element picked, if one was.
    pub(super) fn element_table(&mut self, bar: &Bar<'_>) -> Option<u32> {
        let Bar { r, list, child, shown, .. } = *bar;
        let ui = self.ui;
        let (doc, tag, n) = (self.doc, self.tag, list.count);
        let mut view = self.st.settings.form.table(tag, &r.path);
        let titles = titles::of_list(doc, tag, r.address, list, child);
        let mut to = None;

        let (order, scroll_to) = self.table_tools(bar, &mut view, &titles, &mut to);

        // The rows.
        let cols: Vec<Field> = columns(child, view.columns.as_deref()).into_iter().cloned().collect();
        let h = crate::ui::kit::tokens::density::control_h();
        let cell = crate::ui::kit::tokens::density::space().cell_padding;
        let row_h = h + 2.0 * cell[1];
        let shown_rows = if view.whole {
            ((ui.content_region_avail()[1] / row_h) as u32).max(ROWS)
        } else {
            view.rows
        };
        let height = (shown_rows.min(order.len().max(1) as u32) + 1) as f32 * row_h + space::FIELD;
        let mut picked: BTreeSet<_> = pick::picked_elements(tag, &r.path).into_iter().collect();
        let key = (tag, r.address);
        let mut sweep = self.st.table_sweep.take_if(|(at, _)| *at == key).map(|(_, sweep)| sweep);
        // A name-only list uses its editable name as the title column.
        // Otherwise keep a title slot even for elements with no name.
        let titled = !name_column(child, &cols);
        let ncols = 3 + usize::from(titled) + cols.len();
        let grip_w = sheet::HELP;
        let pad = crate::ui::kit::tokens::density::space().bar_control_pad;
        let index_w = ui.calc_text_size(n.saturating_sub(1).to_string())[0].max(ui.calc_text_size("# \u{2191}")[0]) + 2.0 * pad;
        let mut clicked: Option<(u32, Option<Pick>)> = None;
        let mut sorted: Option<SortBy> = None;
        let mut moved: Option<(Action, u32)> = None;
        let mut write: Option<(String, Result<Value, String>)> = None;
        let keyboard = self.st.cursor.element(r.address) && !self.st.block_keys;
        let mut enter = keyboard && matches!(self.st.cursor.key, Some("edit" | "tab_edit"));
        let vertical = keyboard && self.st.cursor.editing && matches!(self.st.cursor.key, Some("up" | "down"));
        let mut from_cell = None;
        let mut swept = false;
        // On the raw stack: a scrolling table is its own window scope the
        // moment it begins, where a token may not be dropped, and Dear
        // ImGui reads the padding again at every row. Held to the table's end.
        let _cell_pad = theme::push_cell_padding(cell);
        let frame = Area::here(ui, [ui.content_region_avail()[0], height]);
        let begun = crate::ui::kit::row::Table::data(ui, "##element-table", ncols, frame.size());
        if let Some(table) = begun {
            table.freeze_head();
            table.column("##grip", Some(TableColumnWidth::Fixed(grip_w)));
            table.column("#", Some(TableColumnWidth::Fixed(index_w)));
            if titled {
                table.column("Title", Some(TableColumnWidth::Stretch(size::LIST_SIDE_MIN)));
            }
            // Each field's share follows its header's words, so a long
            // header is not the one cut.
            for f in &cols {
                let w = ui.calc_text_size(row::label(f))[0].max(size::VALUE_ROW_INLINE) + 2.0 * pad;
                table.column(row::label(f), Some(TableColumnWidth::Stretch(w)));
            }
            table.column("##actions", Some(TableColumnWidth::Fixed(sheet::MENU)));
            // The header: a click sorts by the column.
            table.heading(row_h);
            let heads: Vec<(String, SortBy)> = [("#".to_owned(), SortBy::Index), ("Title".to_owned(), SortBy::Title)]
                .into_iter()
                .filter(|(_, by)| titled || *by != SortBy::Title)
                .chain(cols.iter().map(|f| (row::label(f), SortBy::Field(f.name.clone()))))
                .collect();
            for (k, (label, by)) in heads.iter().enumerate() {
                table.cell(k + 1);
                let arrow = match &view.sort {
                    Some(s) if &s.by == by => {
                        if s.descending {
                            " \u{2193}"
                        } else {
                            " \u{2191}"
                        }
                    }
                    _ => "",
                };
                let _dim = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::look_colour(theme::DIM));
                let room = ui.content_region_avail()[0];
                let words = crate::ui::kit::overlay::fit_text(ui, &format!("{label}{arrow}"), room);
                if crate::ui::kit::row::list_row(ui, &format!("{words}##head{k}"), false) {
                    sorted = Some(by.clone());
                }
                if ui.is_item_hovered() {
                    tips::says(ui, format!("{label}: a click sorts by it"));
                }
            }
            if let Some(i) = scroll_to.and_then(|i| order.iter().position(|&o| o == i)) {
                ui.set_scroll_y(i as f32 * row_h);
            }
            let [a, b] = selection::window(ui);
            let bounds = [[a[0], a[1] + row_h], b];
            let mut paint: Option<Bounds> = None;
            let mut first = true;
            for k in ListClipper::new(order.len()).items_height(row_h).begin(ui).iter() {
                let i = order[k];
                let at = list.address + i * child.size;
                table.row(row_h);
                table.next_cell();
                let grip_cell = Area::here(ui, [grip_w, h]);
                let (row_start, _) = grip_cell.corners();
                let [x, y] = row_start;
                let row_id = ui.get_id(&format!("table-row-{i}")).raw();
                let start = [a[0], y - cell[1]];
                ui.with_table_background_channel(|| {
                    touch::row_light(ui, row_id, start, b[0]);
                    touch::row_drawn(ui, row_id, start, [b[0], start[1] + row_h]);
                });
                let top = y - k as f32 * row_h - cell[1];
                if std::mem::take(&mut first) && let Some(mut drag) = sweep.take() {
                    match drag.follow(ui) {
                        Follow::Waiting => sweep = Some(drag),
                        Follow::Click => {}
                        Follow::Cancelled => {
                            swept = true;
                            to = Some(drag.before.0);
                            picked = drag.before.1;
                        }
                        Follow::Box { point, done } => {
                            swept = true;
                            if !done {
                                selection::scroll(ui, point, bounds);
                            }
                            let end = selection::clamp(point, bounds);
                            let y = end[1] - top;
                            let hits = selection::rows(drag.from[1], y, row_h, order.len());
                            let before = &drag.before.1;
                            let seed = before.is_empty().then_some(drag.before.0);
                            let base = seed.map_or_else(|| before.clone(), |i| BTreeSet::from([i]));
                            picked = drag.mode.apply(&base, order[hits].iter().copied());
                            to = selection::rows(y, y, row_h, order.len()).next().map(|n| order[n])
                                .filter(|i| picked.contains(i)).or_else(|| picked.first().copied());
                            if !done {
                                paint = Some(selection::bounds([a[0] + drag.from[0], top + drag.from[1]], end));
                                sweep = Some(drag);
                            }
                        }
                    }
                }
                if element_changed(doc, tag, at, child) {
                    let top = y - cell[1];
                    let left = x - space::FIELD;
                    touch::fill(&theme::paint(), [left, top], [left + size::TAB_LINE, top + row_h], theme::ACCENT);
                }
                let on = if swept { picked.contains(&i) } else { i == shown || picked.contains(&i) };
                let path = format!("{}[{i}]", r.path);
                let grip = format!("grip{i}");
                Tool::new(&grip, Icon::Move, "Drag", "Moves this entry to where it is let go").side(grip_w).show(ui);
                pick::drag_source(ui, &titles::text(&titles, i), || Payload::Element { tag, path: path.clone() });
                let target = |p: &Payload| matches!(p, Payload::Element { .. }).then(|| Target::Element { tag, path: path.clone() });
                if let Some(action) = pick::drop_target(ui, target, |p, t| doc_drop_check(doc, p, t)) {
                    moved = Some((action, i));
                }
                table.next_cell();
                // Level with the row's wells: a selectable alone would sit under them.
                crate::ui::kit::row::level_with_cell(ui);
                let mut selected = crate::ui::kit::row::list_row(ui, &format!("{i}##row{i}"), on);
                let begin_sweep = || {
                    if selection::pressed(ui, [ui.item_rect_min(), ui.item_rect_max()]) {
                        let point = ui.io().mouse_pos();
                        Some(Drag::new(ui, [point[0] - a[0], point[1] - top], (shown, picked.clone())))
                    } else {
                        None
                    }
                };
                sweep = begin_sweep().or(sweep);
                if ui.is_item_hovered() {
                    tips::says(ui, "Drag a box to pick entries");
                }
                if let Some(action) = pick::drop_target(ui, target, |p, t| doc_drop_check(doc, p, t)) {
                    moved = Some((action, i));
                }
                if titled {
                    table.next_cell();
                    let title = titles::title(&titles, i).map(str::to_owned).unwrap_or_else(|| i.to_string());
                    // Level with the row's wells: a selectable alone would sit under them.
                    crate::ui::kit::row::level_with_cell(ui);
                    selected |= crate::ui::kit::row::list_row(ui, &format!("{title}##title{i}"), on);
                    sweep = begin_sweep().or(sweep);
                    if ui.is_item_hovered() {
                        tips::says(ui, &title);
                    }
                }
                for f in &cols {
                    table.next_cell();
                    let value = titles::cell(doc, tag, at, f);
                    let mut text = titles::value_words(&value);
                    let fixed = titles::text_kind(&f.kind);
                    let can_edit = editable(f) && r.read_only.is_none() && (!fixed || value.is_string());
                    let width = ui.content_region_avail()[0].max(1.0);
                    if can_edit {
                        let id = format!("##cell{i}-{}", f.offset);
                        let hint = if fixed { "None" } else { "" };
                        if keyboard && i == shown && (enter || self.st.cursor.column == Some(f.offset)) {
                            ui.set_keyboard_focus_here();
                            self.st.cursor.column = None;
                            enter = false;
                        }
                        // Up and Down belong to the table. Submit the active
                        // text without also stepping the number on that key.
                        let moving = vertical && i == shown && crate::ui::kit::field::state::editing_input(ui, &id);
                        let numeric = value.as_f64().filter(|_| matches!(f.kind, Kind::Int { .. } | Kind::Float { .. }));
                        let degrees = moving && matches!(f.kind, Kind::Float { hint: Hint::Angle, .. });
                        let commit = if let Some(number) = numeric.filter(|_| !moving) {
                            self.table_number(f, at, &path, number, &id, width);
                            selected |= ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Left)
                                && crate::ui::kit::field::state::editing_input(ui, &format!("{id}-press"));
                            false
                        } else {
                            if degrees && let Some(number) = numeric {
                                text = (number as f32).to_degrees().to_string();
                            }
                            tips::told(ui, sheet::entry(ui, &id, &mut text, hint, width), format!("{}: type a value. Enter goes to the next row", row::label(f)))
                        };
                        let active = ui.is_item_active();
                        if vertical && active && i == shown {
                            from_cell = Some(f.offset);
                        }
                        if moving || (numeric.is_none() && (commit || (active && (vertical || ui.is_key_pressed(Key::Tab))))) {
                            let name = tag_api::step_name(child, f);
                            // Fixed text is written as the string it is: the set
                            // path keeps it to the slot's printable characters.
                            let value = if fixed {
                                json!(text)
                            } else if degrees {
                                text.trim().parse::<f32>().map_or_else(|_| json!(text), |x| json!(x.to_radians()))
                            } else {
                                typed_value(&text)
                            };
                            write = Some((format!("{path}.{name}"), Ok(value)));
                        }
                        selected |= ui.is_item_activated();
                    } else {
                        let ink = if value.is_null() || text.is_empty() { theme::DIM } else { theme::TEXT };
                        let _ink = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::look_colour(ink));
                        // Level with the row's wells: a selectable alone would sit under them.
                        crate::ui::kit::row::level_with_cell(ui);
                        let target = if matches!(f.kind, Kind::TagRef { .. } | Kind::Datum { .. }) {
                            doc.read(tag, at + f.offset, f.kind.width())
                                .and_then(|bytes| super::reference::datum(&f.kind, &bytes))
                                .and_then(|id| doc.tag(TagId(id)))
                        } else {
                            None
                        };
                        let label = target.map_or(text.as_str(), |t| crate::app::tag_tree::leaf(&t.name));
                        selected |= crate::ui::kit::row::list_row(ui, &format!("{label}##read{i}-{}", f.offset), on);
                        if let Some(t) = target {
                            crate::ui::tags::preview::offer(ui, &tags::repo::TagKey::new(t.group, &t.name), "Select this entry to edit the reference below");
                        }
                    }
                }
                if selected && !swept {
                    let io = ui.io();
                    let how = if io.key_shift() {
                        Some(Pick::Range)
                    } else if io.key_ctrl() || io.key_super() {
                        Some(Pick::Toggle)
                    } else {
                        None
                    };
                    clicked = Some((i, how));
                }
                table.next_cell();
                let menu = format!("##element-actions-{i}");
                let action_cell = Area::here(ui, [sheet::MENU, h]);
                let (_, row_end) = action_cell.corners();
                let context = ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
                    && ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Right)
                    && ui.is_mouse_hovering_rect_with_clip(row_start, row_end, false);
                if keyboard && i == shown && self.st.cursor.by_keys {
                    touch::finish(ui, &theme::paint(), row_start, row_end, true, false);
                }
                let more = format!("element-more-{i}");
                if Tool::new(&more, Icon::More, "More", "What can be done to this entry").side(size::field()).show(ui)
                    || context || (keyboard && i == shown && self.st.cursor.key == Some("menu"))
                {
                    self.st.cursor.choose(super::Place::Element(r.address));
                    menu::open_below(ui, &menu, false);
                }
                if let Some(_menu) = menu::popup(ui, &menu) {
                    self.element_menu(bar, i, shown);
                    // The popup writes its mode and comparison directly.
                    // Keep them when saving this frame's sort and filter.
                    let stored = self.st.settings.form.table(tag, &r.path);
                    view.compare = stored.compare;
                    view.table = stored.table;
                    view.sort = stored.sort;
                }
            }
            if let Some(paint) = paint {
                selection::paint(bounds, paint);
            }
            // Enter edits a cell. Up and Down keep its column across
            // the filtered order, including a move past a clipped edge.
            if !swept && keyboard && self.st.cursor.editing && (!ui.is_any_item_active() || from_cell.is_some()) {
                let io = ui.io();
                let cmd = io.key_super() || io.key_ctrl();
                let at = order.iter().position(|&o| o == shown);
                let up = self.st.cursor.key == Some("up") || (cmd && ui.is_key_pressed(Key::UpArrow));
                let down = self.st.cursor.key == Some("down") || (cmd && ui.is_key_pressed(Key::DownArrow));
                if io.key_alt() {
                    // Reordering belongs to the list head and its shown element.
                } else if cmd && up {
                    to = order.first().copied();
                } else if cmd && down {
                    to = order.last().copied();
                } else if up {
                    to = at.and_then(|k| k.checked_sub(1)).map(|k| order[k]);
                } else if down {
                    to = at.map(|k| k + 1).filter(|&k| k < order.len()).map(|k| order[k]);
                }
                if let Some(i) = to
                    && let Some(k) = order.iter().position(|&o| o == i)
                {
                    if let Some(column) = from_cell {
                        self.st.cursor.column = Some(column);
                        // SAFETY: the cell has submitted its text on this UI thread.
                        unsafe { dear_imgui_rs::sys::igClearActiveID() };
                    }
                    let (lo, hi) = ((k as f32 + 1.0 - shown_rows as f32) * row_h, k as f32 * row_h);
                    ui.set_scroll_y(ui.scroll_y().clamp(lo.min(hi), hi));
                }
            }
        }
        if let Some(sweep) = sweep {
            self.st.table_sweep = Some((key, sweep));
        }
        // The lower edge drags the table taller or shorter.
        if !view.whole {
            let gap = ui.clone_style().item_spacing()[1];
            layout::column(ui, |column| {
                column.band(space::FIELD, |area| {
                    let tip = Tip::new("The table's edge", "Drag it or use Up and Down to change how many rows show");
                    let edge = crate::ui::kit::touch::touch(ui, "##table-edge", area.size(), &tip);
                    let step = i32::from(edge.key(ui, dear_imgui_rs::Key::DownArrow)) - i32::from(edge.key(ui, dear_imgui_rs::Key::UpArrow));
                    view.rows = view.rows.saturating_add_signed(step).max(ROWS_MIN);
                    if ui.is_item_hovered() || ui.is_item_active() {
                        ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeNS));
                    }
                    if ui.is_item_active() {
                        let dy = ui.io().mouse_delta()[1];
                        let rows = (view.rows as f32 * row_h + dy) / row_h;
                        view.rows = (rows.round() as u32).max(ROWS_MIN);
                    }
                });
                column.space(gap);
            });
        }

        if let Some(by) = sorted {
            view.sort = match view.sort.take() {
                Some(s) if s.by == by && !s.descending => Some(Sort { by, descending: true }),
                Some(s) if s.by == by => None,
                _ => Some(Sort { by, descending: false }),
            };
        }
        if let Some((i, how)) = clicked {
            self.st.cursor.choose(super::Place::Element(r.address));
            self.st.cursor.editing = true;
            match how {
                Some(how) => pick::pick_element(tag, &r.path, i, how, shown),
                None => {
                    pick::clear_elements();
                    to = Some(i);
                }
            }
            pick::pick_field(tag, &r.path, true);
        }
        if swept {
            self.st.cursor.choose(super::Place::Element(r.address));
            self.st.cursor.editing = true;
            pick::clear_rows();
            pick::set_elements(tag, &r.path, picked.into_iter().collect());
            pick::pick_field(tag, &r.path, true);
        }
        drop(_cell_pad);
        if let Some((action, i)) = moved {
            pick::clear_elements();
            to = Some(i);
            self.actions.push(action);
        }
        if let Some((path, value)) = write {
            match value.and_then(|v| tag_api::set_field(doc, tag, &path, &v)) {
                Ok(action) => {
                    self.actions.push(Action::Tag(action));
                    self.actions.push(Action::Tag(crate::app::TagAction::Seal));
                }
                Err(why) => self.st.problem = Some(format!("{path}: {why}")),
            }
        }
        if self.st.settings.form.table(tag, &r.path) != view {
            self.st.settings.form.set_table(tag, &r.path, view);
            self.st.settings_changed = true;
        }
        to
    }
}

#[cfg(test)]
mod tests;
