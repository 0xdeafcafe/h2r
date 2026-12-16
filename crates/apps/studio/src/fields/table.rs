//! The element table (docs/apps/studio/editor-tags.md, "The form"): a
//! list of 9 elements and up opens as a table, 8 rows tall, with the
//! selected element's rows under it ([`Opens`]). Its rows are built only
//! as they scroll into view (a list clipper), so 19,365 elements cost what
//! 8 do.
//!
//! - `#` is the zero-based index the path, the API and the bytes use.
//! - The title is the element's, told apart from equal ones ([`titles`]).
//! - The columns are the first four named one-value fields
//!   ([`default_columns`]); **Columns** picks any.
//! - **Filter** matches the index, the title and the columns' values
//!   (`=0.65` matches a value), and the count reads `3 of 893`.
//! - `#` jumps to an index; out of range is refused in the box.
//! - A header click sorts; sorting is a view, the `#` column keeps the
//!   real indices.
//! - A bar marks a changed element; **Changed** lists only those.
//! - Shift- and Cmd-click pick elements for the list's commands; Up and
//!   Down select, Cmd+Up and Cmd+Down go to the first and the last,
//!   Alt+Up and Alt+Down move the selected element.
//! - A number or choice cell is typed into in place (Enter sets it).
//!
//! [`View`] is the table's state per list, kept with the form's
//! ([`super::form::Shown::table`]); [`page`] is the table as data, what
//! `tag.table` answers.
use std::cmp::Ordering;
use std::sync::Arc;

use dear_imgui_rs::{Key, ListClipper, SelectableFlags, TableColumnFlags, TableColumnWidth, TableFlags};
use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, Kind, Layout};

use super::{Cx, Row, row, titles};
use crate::app::interact::{Payload, Target, doc_drop_check};
use crate::app::tag_structure::{self as structure, Op, thousands};
use crate::app::{Action, TagDoc, tag_api};
use crate::theme::{self, icon};
use crate::ui::interact::{self as pick, Pick};

/// Lists of up to this many elements open as a strip of chips.
pub const CHIPS_UPTO: u32 = 8;
/// Rows the table shows before it scrolls, until its edge is dragged.
pub const ROWS: u32 = 8;
/// Columns a table starts with.
pub const COLUMNS: usize = 4;
/// Fewest rows the table's edge drags it to.
const ROWS_MIN: u32 = 3;
/// Width of a changed element's bar, in points.
const MARK: f32 = 2.0;

/// What an open list shows, by its count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// `No elements` and **Add** with its destination.
    Empty,
    /// The element's rows, no strip.
    Element,
    /// A chip strip and the selected element's rows.
    Chips,
    /// The element table and the selected element's rows.
    Table,
}

impl Opens {
    pub fn of(count: u32) -> Self {
        match count {
            0 => Self::Empty,
            1 => Self::Element,
            n if n <= CHIPS_UPTO => Self::Chips,
            _ => Self::Table,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Element => "element",
            Self::Chips => "chips",
            Self::Table => "table",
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

/// The fields a column can show: the named one-value fields.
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
                    .map(|f| titles::value_words(&tag_api::value(doc, tag, at(i), f)))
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
                    .map(|&i| (sort_key(&tag_api::value(doc, tag, at(i), f)), i))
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
    /// The row's title words (`892  wraith_d:exit`).
    pub title: String,
    /// The columns' values, as `tag.read` gives them.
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
        title: titles::title(titles, i).unwrap_or("").to_owned(),
        cells: cols.iter().map(|f| tag_api::value(doc, tag, at, f)).collect(),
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

/// Whether a cell's field is typed into in place: a number or a choice.
fn editable(f: &Field) -> bool {
    matches!(f.kind, Kind::Int { count: 1, .. } | Kind::Float { count: 1, .. } | Kind::Enum { .. } | Kind::StringId)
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
    /// The element table of the open list in row `r`, showing `shown`:
    /// its tools line, then the rows. The element picked, if one was.
    pub(super) fn element_table(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32) -> Option<u32> {
        let ui = self.ui;
        let (doc, tag, n) = (self.doc, self.tag, list.count);
        let mut view = self.st.settings.form.table(tag, &r.path);
        let titles = titles::of_list(doc, tag, r.address, list, child);
        let mut to = None;

        // The tools: filter, jump, Changed, Columns, ⤢.
        ui.set_next_item_width(160.0);
        ui.input_text("##table-filter", &mut view.filter)
            .hint(format!("{} Filter {}", icon::SEARCH, thousands(n)))
            .build();
        if ui.is_item_hovered() {
            ui.set_item_tooltip("Words in the index, title or columns; =0.65 matches a value");
        }
        let order = order(doc, tag, list, child, &titles, &view);
        if !view.filter.trim().is_empty() || view.changed_only {
            ui.same_line();
            ui.align_text_to_frame_padding();
            ui.text_disabled(format!("{} of {}", thousands(order.len() as u32), thousands(n)));
        }
        ui.same_line();
        ui.set_next_item_width(ui.calc_text_size("Go to #")[0] + 2.0 * theme::space().bar_control_pad + 8.0);
        let entered = ui
            .input_text("##table-jump", &mut view.jump)
            .hint("Go to #")
            .enter_returns_true(true)
            .build();
        let jumped = jump(&view.jump, n);
        if ui.is_item_hovered() {
            ui.set_item_tooltip(match &jumped {
                Ok(i) => format!("Enter shows element {i}"),
                Err(why) => format!("The index to show: {why}"),
            });
        }
        if !view.jump.trim().is_empty()
            && let Err(why) = &jumped
        {
            ui.same_line();
            ui.align_text_to_frame_padding();
            ui.text_colored(theme::ERROR, why);
        }
        let mut scroll_to = None;
        if entered && let Ok(i) = jumped {
            to = Some(i);
            scroll_to = Some(i);
            view.jump.clear();
        }
        ui.same_line();
        if theme::filter_chip(ui, None, "Changed", "table-changed", view.changed_only) {
            view.changed_only = !view.changed_only;
        }
        if ui.is_item_hovered() {
            ui.set_item_tooltip("Only the elements that differ from the file");
        }
        ui.same_line();
        let columns_clicked = crate::ui::controls::ghost(ui, "Columns", "table-columns");
        if ui.is_item_hovered() {
            ui.set_item_tooltip("Pick the fields shown as columns");
        }
        if columns_clicked {
            crate::ui::controls::open_popup_below(ui, "##table-columns");
        }
        if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "##table-columns") {
            let mut names = view.columns.clone().unwrap_or_else(|| default_columns(child));
            let mut changed = false;
            for f in choosable(child) {
                let mut on = names.contains(&f.name);
                if theme::checkbox(ui, &format!("{}##col-{}", row::label(f), f.name), &mut on) {
                    changed = true;
                    if on {
                        names.push(f.name.clone());
                    } else {
                        names.retain(|x| x != &f.name);
                    }
                }
            }
            if changed {
                view.columns = Some(names);
            }
        }
        ui.same_line();
        let whole_tip = if view.whole { "Back to its own height" } else { "Give the table the form's height" };
        if theme::icon_button(ui, icon::MAXIMIZE, "table-whole", whole_tip, view.whole) {
            view.whole = !view.whole;
        }

        // The rows.
        let cols: Vec<Field> = columns(child, view.columns.as_deref()).into_iter().cloned().collect();
        let row_h = ui.frame_height();
        let shown_rows = if view.whole {
            ((ui.content_region_avail()[1] / row_h) as u32).max(ROWS)
        } else {
            view.rows
        };
        let height = (shown_rows.min(order.len().max(1) as u32) + 1) as f32 * row_h + 4.0;
        let picked = pick::picked_elements(tag, &r.path);
        let flags = theme::table_flags()
            .flags(TableFlags::ROW_BG | TableFlags::BORDERS_INNER_H | TableFlags::PAD_OUTER_X | TableFlags::SCROLL_Y);
        // No element has a title: no Title column, the index alone.
        let titled = titles.iter().any(Option::is_some);
        let ncols = 1 + usize::from(titled) + cols.len();
        let pad = theme::space().bar_control_pad;
        let index_w = ui.calc_text_size(n.saturating_sub(1).to_string())[0].max(ui.calc_text_size("# \u{2191}")[0]) + 2.0 * pad;
        let mut clicked: Option<(u32, Option<Pick>)> = None;
        let mut sorted: Option<SortBy> = None;
        let mut moved: Option<(Action, u32)> = None;
        let mut write: Option<(String, String)> = None;
        let mut key_move: Option<u32> = None;
        if let Some(_t) = ui.begin_table_with_sizing("##element-table", ncols, flags, [0.0, height], 0.0) {
            ui.table_setup_scroll_freeze(0, 1);
            ui.table_setup_column("#", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(index_w)));
            if titled {
                ui.table_setup_column("Title", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(160.0)));
            }
            // Each field's share follows its header's words, so a long
            // header is not the one cut.
            for f in &cols {
                let w = ui.calc_text_size(row::label(f))[0].max(64.0) + 2.0 * pad;
                ui.table_setup_column(row::label(f), TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(w)));
            }
            // The header: a click sorts by the column.
            ui.table_next_row_with_flags(dear_imgui_rs::TableRowFlags::HEADERS, row_h);
            let heads: Vec<(String, SortBy)> = [("#".to_owned(), SortBy::Index), ("Title".to_owned(), SortBy::Title)]
                .into_iter()
                .filter(|(_, by)| titled || *by != SortBy::Title)
                .chain(cols.iter().map(|f| (row::label(f), SortBy::Field(f.name.clone()))))
                .collect();
            for (k, (label, by)) in heads.iter().enumerate() {
                ui.table_set_column_index(k);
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
                let _dim = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
                let room = ui.content_region_avail()[0];
                let words = crate::ui::controls::fit_text(ui, &format!("{label}{arrow}"), room);
                if ui.selectable_config(format!("{words}##head{k}")).build() {
                    sorted = Some(by.clone());
                }
                if ui.is_item_hovered() {
                    ui.set_item_tooltip(format!("{label}: a click sorts by it"));
                }
            }
            if let Some(i) = scroll_to.and_then(|i| order.iter().position(|&o| o == i)) {
                ui.set_scroll_y(i as f32 * row_h);
            }
            for k in ListClipper::new(order.len()).begin(ui).iter() {
                let i = order[k];
                let at = list.address + i * child.size;
                ui.table_next_row();
                ui.table_next_column();
                let [x, y] = ui.cursor_screen_pos();
                if element_changed(doc, tag, at, child) {
                    ui.get_window_draw_list()
                        .add_rect([x - 4.0, y], [x - 4.0 + MARK, y + row_h], theme::WARN)
                        .filled(true)
                        .build();
                }
                let on = i == shown || picked.contains(&i);
                // The index centred on the row, on the cells' line.
                let _align = ui.push_style_var(dear_imgui_rs::StyleVar::SelectableTextAlign([0.0, 0.5]));
                if ui
                    .selectable_config(format!("{i}##row{i}"))
                    .size([0.0, row_h])
                    .selected(on)
                    .flags(SelectableFlags::SPAN_ALL_COLUMNS | SelectableFlags::ALLOW_OVERLAP)
                    .build()
                {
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
                if self.form {
                    let path = format!("{}[{i}]", r.path);
                    crate::ui::interact::drag_source(ui, &titles::text(&titles, i), || Payload::Element { tag, path: path.clone() });
                    if let Some(action) = crate::ui::interact::drop_target(
                        ui,
                        |p| matches!(p, Payload::Element { .. }).then(|| Target::Element { tag, path: path.clone() }),
                        |p, t| doc_drop_check(doc, p, t),
                    ) {
                        moved = Some((action, i));
                    }
                    if let Some(_menu) = crate::ui::controls::context_menu(ui, &format!("element-{}-{i}", r.path)) {
                        self.element_menu(r, list, child, i);
                    }
                }
                drop(_align);
                if titled {
                    ui.table_next_column();
                    ui.align_text_to_frame_padding();
                    ui.text(titles::title(&titles, i).unwrap_or(""));
                }
                for f in &cols {
                    ui.table_next_column();
                    let value = tag_api::value(doc, tag, at, f);
                    let mut text = titles::value_words(&value);
                    if self.form && editable(f) && r.read_only.is_none() {
                        ui.set_next_item_width(-1.0);
                        if ui
                            .input_text(format!("##cell{i}-{}", f.offset), &mut text)
                            .enter_returns_true(true)
                            .build()
                        {
                            write = Some((format!("{}[{i}].{}", r.path, tag_api::step_name(child, f)), text));
                        }
                    } else {
                        ui.align_text_to_frame_padding();
                        ui.text(&text);
                    }
                }
            }
            // Keys, while the table has focus and nothing is typed in.
            if ui.is_window_focused() && !ui.is_any_item_active() {
                let io = ui.io();
                let cmd = io.key_super() || io.key_ctrl();
                let at = order.iter().position(|&o| o == shown);
                let up = ui.is_key_pressed(Key::UpArrow);
                let down = ui.is_key_pressed(Key::DownArrow);
                if io.key_alt() && (up || down) && view.sort.is_none() && view.filter.trim().is_empty() {
                    key_move = if up { shown.checked_sub(1) } else { (shown + 1 < n).then_some(shown + 1) };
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
                    let (lo, hi) = ((k as f32 + 1.0 - shown_rows as f32) * row_h, k as f32 * row_h);
                    ui.set_scroll_y(ui.scroll_y().clamp(lo.min(hi), hi));
                }
            }
        }
        // The lower edge drags the table taller or shorter.
        if !view.whole {
            let width = ui.content_region_avail()[0];
            ui.invisible_button("##table-edge", [width.max(1.0), 4.0]);
            if ui.is_item_hovered() || ui.is_item_active() {
                ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeNS));
            }
            if ui.is_item_active() {
                let dy = ui.io().mouse_delta()[1];
                let rows = (view.rows as f32 * row_h + dy) / row_h;
                view.rows = (rows.round() as u32).max(ROWS_MIN);
            }
        }

        if let Some(by) = sorted {
            view.sort = match view.sort.take() {
                Some(s) if s.by == by && !s.descending => Some(Sort { by, descending: true }),
                Some(s) if s.by == by => None,
                _ => Some(Sort { by, descending: false }),
            };
        }
        if let Some((i, how)) = clicked {
            match how {
                Some(how) => pick::pick_element(tag, &r.path, i, how, shown),
                None => {
                    pick::clear_elements();
                    to = Some(i);
                }
            }
            pick::pick_field(tag, &r.path, true);
        }
        if let Some((action, i)) = moved {
            pick::clear_elements();
            to = Some(i);
            self.actions.push(action);
        }
        if let Some((path, text)) = write {
            match tag_api::set_field(doc, tag, &path, &typed_value(&text)) {
                Ok(action) => {
                    self.actions.push(Action::Tag(action));
                    self.actions.push(Action::Tag(crate::app::TagAction::Seal));
                }
                Err(why) => self.st.problem = Some(format!("{path}: {why}")),
            }
        }
        if let Some(dest) = key_move {
            let order = super::form::moved_order(n, &[shown], dest);
            self.actions.push(Action::Structure(structure::Command { tag, path: r.path.clone(), op: Op::Move(order) }));
            to = Some(dest);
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
