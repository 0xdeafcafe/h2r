//! History's field names and paired values, aligned for scanning.

use dear_imgui_rs::Ui;

use super::{PICTURE, Seen, VALUES, columns as groups, has_picture};
use crate::app::past::{Thing, Value};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::Shown;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Len, Pad, Stick};
use crate::ui::kit::row::TableRow;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::aside;
use crate::ui::kit::words;

const RESTORE: &str = "Restore value";

impl Seen {
    /// Room for values below a picture, from what is left after the comparison bar.
    pub(in crate::ui::screens) fn history_values_height(&self, thing: &Thing, wide: f32, available: f32) -> f32 {
        if thing.values.is_empty() || !has_picture(thing) {
            return 0.0;
        }
        if self.values_shut {
            return size::BAND;
        }
        let shown = if self.all { thing.values.len() } else { thing.values.len().min(VALUES) };
        let rows = shown.div_ceil(groups(wide));
        let head = size::BAND + 2.0 * space::GROUP;
        let wanted = head + rows as f32 * row_height();
        let under = (available - PICTURE).max(0.0);
        let minimum = head + row_height();
        let under = if under < minimum { (available - size::VALUE_ROW_INLINE).max(0.0) } else { under };
        if under < minimum { 0.0 } else { wanted.min(under) }
    }

    /// Show one row per value, returning the original index of a restore press.
    pub(in crate::ui::screens) fn history_values(&mut self, ui: &Ui, thing: &Thing, room: [f32; 2], sides: [&str; 2]) -> Option<usize> {
        let action = ui.calc_text_size(RESTORE)[0].ceil();
        // What it was has the room its longest words need, for all rows alike.
        let was = thing.values.iter().map(|v| ui.calc_text_size(nothing(&v.was))[0].ceil()).fold(size::NUMBER_WELL, f32::max);
        self.value_columns(ui, thing, room, VALUES, [row_height(), space::HISTORY_VALUES_GAP], |n, area| {
            let value = &thing.values[n];
            let id = format!("history-value-{n}");
            // A step has a name and no value on either side.
            let step = is_step(value);
            let does = if step { format!("Takes this back: {}", value.name) } else { format!("Puts {} back to {}", value.name, nothing(&value.was)) };
            let off = value.off.as_deref().or(value.undone.then_some("It is as it was already"));
            let restore = Button::new(&id, if step { "Undo it" } else { RESTORE }, &does).tone(Tone::Link).off(off).key(Bound::Focused("Return"));
            let mut back = false;
            area.pad(Pad::sides(space::edge(), 0.0)).draw(ui, |area| {
                let lengths = [
                    Len::Part { share: 0.30, least: 0.0, most: size::HISTORY_VALUE_NAME },
                    Len::Part { share: 0.19, least: 0.0, most: was },
                    Len::Is(size::CAPTION_LINE),
                    Len::REST,
                    Len::Part { share: 0.3, least: 0.0, most: action },
                ];
                layout::across(ui, area.size(), &lengths, space::word(), |column, cell| {
                    if column == 4 {
                        cell.stick(Stick::Left, [cell.width(), size::button()]).draw(ui, |cell| {
                            back = restore.width(cell.width()).show(ui);
                        });
                    } else if step && column > 0 {
                        // Its name says all there is.
                    } else if column == 2 {
                        let side = size::CAPTION_LINE.min(cell.width());
                        let (at, _) = cell.stick(Stick::Centre, [side; 2]).corners();
                        icon::draw_at(ui, Icon::Forward, at, side, if value.undone { 0.5 } else { 1.0 });
                    } else {
                        let column = if column == 3 { 2 } else { column };
                        let (text, ink) = cells(value)[column];
                        let id = format!("history-value-{n}-cell-{column}");
                        let name = match column {
                            0 => value.name.clone(),
                            n => format!("{} · {}", value.name, sides[n - 1]),
                        };
                        cell.stick(Stick::Left, [cell.width(), size::field()]).draw(ui, |cell| {
                            let tip = Tip::new(&name, text);
                            let _bold = if column == 2 && !value.undone { words::push_bold(ui) } else { None };
                            aside(ui, || Shown { ink, ..Shown::new(&id, tip, text, cell.width()) }.show(ui));
                        });
                    }
                });
            });
            back
        })
    }
}

/// Whether `value` is something that was done, which nothing is known of but
/// its name.
pub(super) fn is_step(value: &Value) -> bool {
    value.was.is_empty() && value.is.is_empty()
}

fn row_height() -> f32 {
    TableRow::Standard.height().max(size::field()).max(size::button())
}

fn cells(value: &Value) -> [(&str, [f32; 4]); 3] {
    [
        (&value.name, t::TEXT),
        (nothing(&value.was), t::DIM),
        (nothing(&value.is), if value.undone { t::DIM } else { t::TEXT }),
    ]
}

fn nothing(words: &str) -> &str {
    if words.is_empty() { "nothing" } else { words }
}

#[cfg(test)]
mod tests;
