//! History's field names and paired values, aligned for scanning.

use dear_imgui_rs::Ui;

use super::{GAP, PICTURE, Seen, VALUES, columns as groups, has_picture};
use crate::app::past::{Thing, Value};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::Shown;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{aside, end_at, mid, scroll, tight};
use crate::ui::kit::words;

const ROW: f32 = 24.0;
const BEFORE: f32 = 64.0;
const NAME: f32 = 136.0;
const RESTORE: &str = "Restore value";

impl Seen {
    /// Room for values below a picture, from what is left after the comparison bar.
    pub(in crate::ui::screens) fn history_values_height(&self, thing: &Thing, wide: f32, available: f32) -> f32 {
        if thing.values.is_empty() || !has_picture(thing) {
            return 0.0;
        }
        if self.values_shut {
            return size::BAND + space::GROUP;
        }
        let rows = self.history_shown(thing).div_ceil(groups(wide));
        let head = size::BAND + 2.0 * space::GROUP;
        let wanted = head + rows as f32 * row_height();
        let under = (available - PICTURE).max(0.0);
        let minimum = head + row_height();
        let under = if under < minimum { (available - 60.0).max(0.0) } else { under };
        if under < minimum { 0.0 } else { wanted.min(under) }
    }

    /// Show one row per value, returning the original index of a restore press.
    pub(in crate::ui::screens) fn history_values(&mut self, ui: &Ui, thing: &Thing, room: [f32; 2], sides: [&str; 2]) -> Option<usize> {
        let [x, y] = ui.cursor_screen_pos();
        let from = self.values_heading(ui, thing, VALUES)?;
        let height = y + room[1] - from;
        if thing.values.is_empty() || height <= 0.0 {
            end_at(ui, [x, from.min(y + room[1])]);
            return None;
        }
        let mut back = None;
        ui.set_cursor_screen_pos([x, from]);
        scroll(ui, "history-values", [room[0], height], || {
            let [x, y] = ui.cursor_screen_pos();
            let shown = self.history_shown(thing);
            let groups = groups(room[0]).min(shown);
            let down = shown.div_ceil(groups);
            let width = ((ui.content_region_avail()[0] - (groups - 1) as f32 * GAP) / groups as f32).floor();
            let action = ui.calc_text_size(RESTORE)[0].ceil();
            let columns = columns(width, action);
            let row = row_height();
            tight(ui, || {
                for (n, value) in thing.values.iter().take(shown).enumerate() {
                    let x = x + (n / down) as f32 * (width + GAP);
                    let top = y + (n % down) as f32 * row;
                    for (column, ([left, wide], (words, ink))) in columns.into_iter().zip(cells(value)).enumerate() {
                        if wide <= 0.0 {
                            continue;
                        }
                        ui.set_cursor_screen_pos([x + left, mid(top, row, size::field())]);
                        let id = format!("history-value-{n}-cell-{column}");
                        let name = match column {
                            0 => value.name.clone(),
                            n => format!("{} · {}", value.name, sides[n - 1]),
                        };
                        let tip = Tip::new(&name, words);
                        let _bold = if column == 2 && !value.undone { words::push_bold(ui) } else { None };
                        aside(ui, || Shown { ink, ..Shown::new(&id, tip, words, wide) }.show(ui));
                    }
                    let act_x = x + columns[2][0] + columns[2][1] + space::WORD;
                    let act_w = (x + width - space::EDGE - act_x).max(1.0);
                    ui.set_cursor_screen_pos([act_x, mid(top, row, size::button())]);
                    let id = format!("history-value-{n}");
                    let does = format!("Puts {} back to {}", value.name, nothing(&value.was));
                    let off = value.off.as_deref().or(value.undone.then_some("It is as it was already"));
                    if Button::new(&id, RESTORE, &does).width(act_w).tone(Tone::Link).off(off).key(Bound::Focused("Return")).show(ui) {
                        back = Some(n);
                    }
                }
            });
            end_at(ui, [x, y + down as f32 * row]);
        });
        back
    }

    fn history_shown(&self, thing: &Thing) -> usize {
        if self.all { thing.values.len() } else { thing.values.len().min(VALUES) }
    }
}

fn row_height() -> f32 {
    ROW.max(size::field()).max(size::button())
}

/// Left edge and width of the field name, previous value and current value.
fn columns(width: f32, action: f32) -> [[f32; 2]; 3] {
    let action = action.min((width * 0.35).max(1.0));
    let content = (width - 2.0 * space::EDGE - 3.0 * space::WORD - action).max(0.0);
    let name = (content * 0.38).min(NAME).floor();
    let old = ((content - name) * 0.5).min(BEFORE).floor();
    let new = (content - name - old).floor();
    let before = space::EDGE + name + space::WORD;
    [[space::EDGE, name], [before, old], [before + old + space::WORD, new]]
}

fn cells(value: &Value) -> [(&str, [f32; 4]); 3] {
    [
        (&value.name, t::LABEL),
        (nothing(&value.was), t::DIM),
        (nothing(&value.is), if value.undone { t::DIM } else { t::TEXT }),
    ]
}

fn nothing(words: &str) -> &str {
    if words.is_empty() { "nothing" } else { words }
}

#[cfg(test)]
mod tests;
