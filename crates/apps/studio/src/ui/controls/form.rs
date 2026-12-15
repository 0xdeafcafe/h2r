//! The aligned field row: a label, its unit and a value, in one label column
//! shared by the rows of a group. A row too narrow for that puts the value
//! under its label, so a label is never cut. A read-only value wraps in
//! its column ([`fact_row`]); a note and a row of commands start at the
//! value column ([`field_note`], [`action_row`])
//! (docs/apps/studio/design-standards.md, "Data views").
use dear_imgui_rs::{StyleColor, Ui};

use crate::theme;

/// Between the label column and the value.
fn gutter() -> f32 {
    theme::space().frame_padding[0]
}
/// Between a label and its unit, at least.
fn unit_gap() -> f32 {
    theme::space().item_inner_spacing[0]
}
/// The narrowest a value is beside its label.
const MIN_VALUE_W: f32 = 120.0;

/// The label column that holds every `(label, unit)` of a group of rows
/// ("" for no unit). Measure it once and hand it to each [`field_row`].
pub fn field_column(ui: &Ui, fields: &[(&str, &str)]) -> f32 {
    fields
        .iter()
        .map(|(label, unit)| need(text_w(ui, label), text_w(ui, unit)))
        .fold(0.0, f32::max)
        .ceil()
}

/// The share of a row's width a section's label column takes at most.
const COLUMN_SHARE: f32 = 0.45;

/// The label column a section's rows share: [`field_column`], held to
/// 45 % of the width there is. A label longer than that stacks its own
/// value under it, rather than pushing every value of the section aside.
pub fn section_column(ui: &Ui, fields: &[(&str, &str)]) -> f32 {
    section_column_in(ui, fields, ui.content_region_avail()[0])
}

/// [`section_column`] for rows that will have `avail` points, measured
/// before the cursor is where they start (the tag form measures a section
/// before the edited dot that leads each of its rows).
pub fn section_column_in(ui: &Ui, fields: &[(&str, &str)], avail: f32) -> f32 {
    capped_column(field_column(ui, fields), avail)
}

fn capped_column(column: f32, avail: f32) -> f32 {
    column.min((avail * COLUMN_SHARE).round().max(1.0))
}

/// One field: `label` with its faint `unit` at the end of the label column,
/// and `value` beside it, or both stacked where that does not fit. `value`
/// is given the width it has, and must submit an item; its last item stays
/// the row's last, for a tooltip or a held check.
pub fn field_row<R>(
    ui: &Ui,
    label: &str,
    unit: &str,
    column: f32,
    value: impl FnOnce(f32) -> R,
) -> R {
    let place = FieldPlace::at(ui, label, unit, column);
    if place.stacked() {
        let _ink = ui.push_style_color(StyleColor::Text, theme::DIM);
        ui.text_wrapped(label);
    } else {
        ui.align_text_to_frame_padding();
        ui.text_colored(theme::DIM, label);
    }
    let width = place.to_value(ui, unit);
    value(width)
}

/// Where the parts of a [`field_row`] go, for a row whose label is an
/// item of its own: the tag form's label is a selectable that a click
/// selects and a right-click opens the row's menu on. Measure it at the
/// row's start ([`FieldPlace::at`]), submit the label as one item
/// [`FieldPlace::label_w`] wide (its text in [`FieldPlace::label_lines`]),
/// then [`FieldPlace::to_value`] draws the unit and puts the cursor where
/// the value goes. Beside or stacked as [`field_row`] decides, so the
/// label is never cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldPlace {
    origin: [f32; 2],
    avail: f32,
    column: f32,
    label_w: f32,
    unit_w: f32,
    /// The value's width beside the label; `None` when the row stacks.
    inline: Option<f32>,
}

impl FieldPlace {
    /// The row of `label` and `unit` from the cursor, in a label column
    /// `column` wide.
    pub fn at(ui: &Ui, label: &str, unit: &str, column: f32) -> Self {
        let origin = ui.cursor_screen_pos();
        let avail = ui.content_region_avail()[0];
        Self::measured(origin, avail, column, text_w(ui, label), text_w(ui, unit))
    }

    fn measured(origin: [f32; 2], avail: f32, column: f32, label_w: f32, unit_w: f32) -> Self {
        let inline = inline_width(avail, column, need(label_w, unit_w));
        Self { origin, avail, column, label_w, unit_w, inline }
    }

    /// Whether the value goes under its label.
    pub fn stacked(&self) -> bool {
        self.inline.is_none()
    }

    /// The label item's width: the label column up to its unit beside the
    /// value; the label's own width, at most the row's, stacked.
    pub fn label_w(&self) -> f32 {
        match self.inline {
            Some(_) => {
                let unit = if self.unit_w > 0.0 { unit_gap() + self.unit_w } else { 0.0 };
                (self.column - gutter() - unit).max(1.0)
            }
            None => self.label_w.min(self.avail).max(1.0),
        }
    }

    /// The label's lines: one beside the value, wrapped at the row's width
    /// by `measure` ([`wrap_value`]) when stacked.
    pub fn label_lines(&self, label: &str, measure: impl Fn(&str) -> f32) -> Vec<String> {
        match self.inline {
            Some(_) => vec![label.to_owned()],
            None => wrap_value(label, self.avail, measure),
        }
    }

    /// The value's width: beside the label, or the row's under it.
    pub fn value_w(&self) -> f32 {
        self.inline.unwrap_or(self.avail.max(1.0))
    }

    /// After the label item: `unit` (faint) at the end of the label
    /// column, or after a stacked label where it fits; then the cursor
    /// where the value starts. The value's width.
    pub fn to_value(&self, ui: &Ui, unit: &str) -> f32 {
        let [x, y] = self.origin;
        if let Some(width) = self.inline {
            if !unit.is_empty() {
                ui.set_cursor_screen_pos([x + self.column - gutter() - self.unit_w, y]);
                ui.align_text_to_frame_padding();
                ui.text_colored(theme::FAINT, unit);
            }
            ui.set_cursor_screen_pos([x + self.column, y]);
            return width;
        }
        if !unit.is_empty() {
            if self.label_w + unit_gap() + self.unit_w <= self.avail {
                ui.same_line_with_spacing(0.0, unit_gap());
            }
            ui.text_colored(theme::FAINT, unit);
        }
        // Under the label, from the row's start (past a lead the row has,
        // as the tag form's edited dot).
        let [_, below] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, below]);
        self.value_w()
    }
}

/// A read-only field: `label` and `unit` as [`field_row`] lays them out,
/// and `value` in `colour` (the value ink for `None`) wrapped at the value
/// column's edge. A word or number wider than the column breaks between
/// characters, after a separator where it can, so nothing is cut.
pub fn fact_row(ui: &Ui, label: &str, unit: &str, value: &str, column: f32, colour: Option<[f32; 4]>) {
    field_row(ui, label, unit, column, |width| {
        let lines = wrap_value(value, width, |s| text_w(ui, s));
        let [x, y] = ui.cursor_screen_pos();
        let line = ui.text_line_height();
        let pad = theme::space().frame_padding[1];
        let ink = theme::faded(colour.unwrap_or(theme::TEXT), ui.clone_style().alpha());
        {
            let dl = theme::paint();
            for (i, l) in lines.iter().enumerate() {
                dl.add_text([x, y + pad + i as f32 * line], ink, l);
            }
        }
        ui.dummy([width, lines.len() as f32 * line + 2.0 * pad]);
    });
}

/// A line under a field's value (why it is invalid, in [`theme::ERROR`];
/// where it came from, in `None`'s dim): wrapped in the value column, or
/// across the row where the value column has no room.
pub fn field_note(ui: &Ui, text: &str, column: f32, colour: Option<[f32; 4]>) {
    in_value_column(ui, column, || super::note(ui, text, colour));
}

/// A row of commands on a section's fields, as the transform editor's
/// Snap to ground: from the value column, wrapping back to it, or from
/// the left edge where the value column has no room. Each item is placed
/// as [`super::action_group`] places it.
pub fn action_row<R>(ui: &Ui, column: f32, body: impl FnOnce(&mut super::ActionGroup<'_>) -> R) -> R {
    in_value_column(ui, column, || super::action_group(ui, body))
}

/// Run `body` indented to the value column, when a value fits there.
fn in_value_column<R>(ui: &Ui, column: f32, body: impl FnOnce() -> R) -> R {
    let indent = value_indent(ui.content_region_avail()[0], column);
    if indent > 0.0 {
        ui.indent_by(indent);
    }
    let out = body();
    if indent > 0.0 {
        ui.unindent_by(indent);
    }
    out
}

/// How far a line under the values starts: the label column, or 0 where
/// the rows stack.
fn value_indent(avail: f32, column: f32) -> f32 {
    if avail - column >= MIN_VALUE_W { column } else { 0.0 }
}

/// `text` in lines no wider than `width` by `measure`: broken at spaces
/// and its own line breaks, and a word wider than a line broken between
/// characters (after a `,` `.` `/` `\` `_` or `-` when one fits).
pub(crate) fn wrap_value(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let width = width.max(1.0);
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if measure(&candidate) <= width {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            let mut rest = word;
            // One character too wide for the line stays whole on its own.
            while measure(rest) > width && rest.chars().nth(1).is_some() {
                let cut = break_at(rest, width, &measure);
                out.push(rest[..cut].to_owned());
                rest = &rest[cut..];
            }
            line = rest.to_owned();
        }
        out.push(line);
    }
    out
}

/// The byte length of the head of `word` that fits `width`: up to the last
/// separator that fits, else every character that fits, and never less
/// than one character.
fn break_at(word: &str, width: f32, measure: &impl Fn(&str) -> f32) -> usize {
    let (mut fits, mut soft) = (0, 0);
    for (i, c) in word.char_indices() {
        let end = i + c.len_utf8();
        if measure(&word[..end]) > width {
            break;
        }
        fits = end;
        if matches!(c, ',' | '.' | '/' | '\\' | '_' | '-') {
            soft = end;
        }
    }
    match (soft, fits) {
        (0, 0) => word.chars().next().map_or(word.len(), char::len_utf8),
        (0, fits) => fits,
        (soft, _) => soft,
    }
}

fn text_w(ui: &Ui, text: &str) -> f32 {
    if text.is_empty() {
        0.0
    } else {
        ui.calc_text_size(text)[0]
    }
}

/// The column one label and unit take, the gutter included.
fn need(label_w: f32, unit_w: f32) -> f32 {
    let unit = if unit_w > 0.0 {
        unit_gap() + unit_w
    } else {
        0.0
    };
    label_w + unit + gutter()
}

/// The value's width beside its label, or `None` when the row stacks.
fn inline_width(avail: f32, column: f32, need: f32) -> Option<f32> {
    let width = avail - column;
    (need.ceil() <= column && width >= MIN_VALUE_W).then_some(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_widens_the_column_only_when_there_is_one() {
        assert_eq!(need(40.0, 0.0), 40.0 + gutter());
        assert_eq!(need(40.0, 20.0), 40.0 + unit_gap() + 20.0 + gutter());
    }

    #[test]
    fn a_row_stacks_when_narrow_or_its_label_would_be_cut() {
        assert_eq!(inline_width(300.0, 100.0, 100.0), Some(200.0));
        assert_eq!(
            inline_width(100.0 + MIN_VALUE_W, 100.0, 80.0),
            Some(MIN_VALUE_W)
        );
        assert_eq!(inline_width(99.0 + MIN_VALUE_W, 100.0, 80.0), None);
        assert_eq!(inline_width(400.0, 100.0, 140.0), None);
    }

    /// Seven points a character, as a fixed-pitch stand-in for the font.
    fn seven(s: &str) -> f32 {
        s.chars().count() as f32 * 7.0
    }

    #[test]
    fn a_value_wraps_at_spaces_and_keeps_every_character() {
        let text = "A sentence long enough to wrap";
        let lines = wrap_value(text, 70.0, seven);
        assert_eq!(lines, ["A sentence", "long", "enough to", "wrap"]);
        assert!(lines.iter().all(|l| seven(l) <= 70.0));
        assert_eq!(wrap_value("", 70.0, seven), [""]);
        assert_eq!(wrap_value("one\ntwo", 700.0, seven), ["one", "two"]);
    }

    #[test]
    fn a_huge_number_or_path_breaks_after_a_separator_not_mid_group() {
        // 17 characters at 7 pt: 119 pt, in a 63 pt (9 character) column.
        assert_eq!(wrap_value("1,234,567,890,123", 63.0, seven), ["1,234,", "567,890,", "123"]);
        assert_eq!(wrap_value(r"objects\weapons\rifle", 70.0, seven), [r"objects\", r"weapons\", "rifle"]);
        // No separator: cut at the width, and nothing is lost.
        let lines = wrap_value("abcdefghij", 21.0, seven);
        assert_eq!(lines, ["abc", "def", "ghi", "j"]);
        // Narrower than one character still makes progress.
        assert_eq!(wrap_value("ab", 1.0, seven), ["a", "b"]);
    }

    #[test]
    fn one_long_label_does_not_widen_a_sections_column() {
        assert_eq!(capped_column(80.0, 400.0), 80.0);
        assert_eq!(capped_column(260.0, 400.0), 180.0);
        assert_eq!(capped_column(260.0, 224.0), 101.0);
    }

    /// A label item of its own (the tag form's): beside the value it
    /// fills the label column up to its unit; stacked it is its own width,
    /// wrapped at the row's, and the value takes the row. An empty label
    /// and unit still leave the value its column.
    #[test]
    fn a_placed_row_gives_its_label_the_column_or_its_own_lines() {
        let at = [10.0, 20.0];
        let filled = FieldPlace::measured(at, 400.0, 100.0, 40.0, 14.0);
        assert!(!filled.stacked());
        assert_eq!(filled.value_w(), 300.0);
        assert_eq!(filled.label_w(), 100.0 - gutter() - unit_gap() - 14.0);
        assert_eq!(filled.label_lines("Speed", seven), ["Speed"]);

        let empty = FieldPlace::measured(at, 400.0, 100.0, 0.0, 0.0);
        assert!(!empty.stacked());
        assert_eq!((empty.value_w(), empty.label_w()), (300.0, 100.0 - gutter()));

        // Narrow: the value would have less than MIN_VALUE_W.
        let narrow = FieldPlace::measured(at, 99.0 + MIN_VALUE_W, 100.0, 40.0, 0.0);
        assert!(narrow.stacked());
        assert_eq!(narrow.value_w(), 99.0 + MIN_VALUE_W);
        assert_eq!(narrow.label_w(), 40.0);
        // A label longer than the column stacks and wraps, never cut.
        let long = "Maximum distance before fading";
        let wide = FieldPlace::measured(at, 140.0, 100.0, seven(long), 0.0);
        assert!(wide.stacked());
        assert_eq!(wide.label_w(), 140.0);
        let lines = wide.label_lines(long, seven);
        assert!(lines.len() > 1 && lines.iter().all(|l| seven(l) <= 140.0), "{lines:?}");
        assert_eq!(lines.join(" "), long);
    }

    #[test]
    fn lines_under_the_values_start_at_the_value_column_only_when_it_has_room() {
        assert_eq!(value_indent(100.0 + MIN_VALUE_W, 100.0), 100.0);
        assert_eq!(value_indent(99.0 + MIN_VALUE_W, 100.0), 0.0);
    }
}
