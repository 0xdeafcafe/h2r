//! Short enumerations use segments. Longer ones open in place. A hole
//! in a definition never renumbers the values on either control.
use super::{Cx, Row, choice_width, picker, row};
use crate::app::{Action, TagAction};
use crate::theme;
use crate::ui::controls;
use dear_imgui_rs::Key;

const SEGMENTS: usize = 4;
const FILTER_AFTER: usize = 12;

fn segment_width(text: f32) -> f32 {
    (text + 16.0).ceil()
}

fn display(names: &[String], current: u32) -> (String, bool) {
    if names.get(current as usize).is_some_and(|s| row::is_name(s)) {
        (row::choice_text(names, current), true)
    } else {
        (format!("Unknown ({current})"), false)
    }
}

/// Fit the whole strip, or the widest dropdown entry with its chevron.
/// The same limit applies on the line below a label.
pub(super) fn width(ui: &dear_imgui_rs::Ui, names: &[String], current: u32) -> f32 {
    let measure = |s: &str| ui.calc_text_size(s)[0];
    let limit = super::sheet::VALUE;
    match names.iter().filter(|name| row::is_name(name)).take(SEGMENTS + 1).count() {
        0 => segment_width(measure(&display(names, current).0)).min(limit),
        1..=SEGMENTS => picker::values(names, "")
            .iter()
            .map(|c| segment_width(measure(&c.name)))
            .sum::<f32>()
            .min(limit),
        _ => choice_width(names, &display(names, current).0, limit, measure),
    }
}

impl Cx<'_, '_> {
    pub(super) fn choice(
        &mut self,
        r: &Row,
        current: u32,
        names: &[String],
        width: f32,
        default: Option<f64>,
    ) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        // A closed dropdown never needs a copy of every option. Count
        // actual names so empty slots do not affect either threshold.
        let count = names.iter().filter(|name| row::is_name(name)).count();
        let (shown, known) = display(names, current);
        let unset = current == 0 || Some(f64::from(current)) == default || matches!(shown.as_str(), "None" | "Default");
        let mut note = None;
        let pick = match count {
            0 => {
                if theme::field_button(ui, "choose-number", &shown, theme::Trail::None, width) {
                    self.open_picker(r, picker::What::Number);
                }
                None
            }
            1..=SEGMENTS => {
                if !known {
                    note = Some((shown, theme::WARN));
                }
                let options = picker::values(names, "");
                self.segments(r, &options, current, unset, width)
            }
            _ => {
                let tone = if !known { theme::WARN } else if unset { theme::DIM } else { theme::TEXT };
                let _combo = theme::field_combo(ui, "enum-dropdown", &shown, width, tone)?;
                let list = if count > FILTER_AFTER {
                    let filter = &mut self.st.choice_filter;
                    let opening = ui.is_window_appearing();
                    if opening {
                        filter.clear();
                    }
                    theme::search_focus(ui, "choice-filter", "Filter choices", filter, width.max(160.0), opening);
                    picker::values(names, filter)
                } else {
                    picker::values(names, "")
                };
                if list.is_empty() {
                    ui.text_disabled("No matching choices");
                }
                if ui.is_window_appearing() {
                    self.st.choice_index = list.iter().position(|c| c.value == current).unwrap_or_default();
                }
                let last = list.len().saturating_sub(1);
                self.st.choice_index = self.st.choice_index.min(last);
                let up = ui.is_key_pressed(Key::UpArrow);
                let down = ui.is_key_pressed(Key::DownArrow);
                if up {
                    self.st.choice_index = self.st.choice_index.saturating_sub(1);
                } else if down {
                    self.st.choice_index = (self.st.choice_index + 1).min(last);
                }
                let mut picked = None;
                for (i, c) in list.into_iter().enumerate() {
                    let selected = i == self.st.choice_index;
                    if controls::option_row(ui, format!("{}##pick-{}", c.name, c.value), selected)
                        || (selected && !ui.is_window_appearing() && ui.is_key_pressed(Key::Enter))
                    {
                        picked = Some(c.value);
                        ui.close_current_popup();
                    }
                    if selected && (up || down) {
                        ui.set_scroll_here_y(0.5);
                    }
                }
                picked
            }
        };
        if let Some(value) = pick.filter(|v| *v != current) {
            let bytes = value.to_le_bytes()[..r.field.kind.width() as usize].to_vec();
            self.write(r.address, bytes, &r.field.name);
            self.actions.push(Action::Tag(TagAction::Seal));
        }
        note
    }

    fn segments(&mut self, r: &Row, choices: &[picker::Choice], current: u32, unset: bool, room: f32) -> Option<u32> {
        let ui = self.ui;
        let _group = ui.begin_group();
        let key = (self.tag, r.address);
        let pending = self.st.choice_focus.filter(|&(tag, address, _)| (tag, address) == key);
        if pending.is_some() {
            self.st.choice_focus = None;
        }
        let keys = r.read_only.is_none() && !ui.io().want_text_input() && if self.form {
            self.st.cursor.field(r.address) && !self.st.block_keys && self.st.cursor.by_keys
        } else {
            ui.is_window_focused()
        };
        let mut picked = None;
        let widths = segment_widths(choices, room, |name| ui.calc_text_size(name)[0]);
        for (i, (c, width)) in choices.iter().zip(widths).enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, 0.0);
            }
            if keys && pending.is_some_and(|(_, _, v)| v == c.value) {
                ui.set_keyboard_focus_here();
            }
            if theme::field_segment(ui, c.value, &c.name, width, current == c.value, unset) {
                picked = Some(c.value);
            }
            if keys && if self.form { c.value == current || (i == 0 && !choices.iter().any(|c| c.value == current)) } else { ui.is_item_focused() } {
                theme::key_ring(ui);
                let next = if self.row_key(r, "left") || (!self.form && ui.is_key_pressed(Key::LeftArrow)) {
                    i.saturating_sub(1)
                } else if self.row_key(r, "right") || (!self.form && ui.is_key_pressed(Key::RightArrow)) {
                    (i + 1).min(choices.len() - 1)
                } else {
                    continue;
                };
                let value = choices[next].value;
                self.st.choice_focus = Some((key.0, key.1, value));
                picked = Some(value);
            }
        }
        picked
    }
}

/// Give short words their natural width and share the remaining space
/// among the longer words. Rounding down keeps every segment in the row.
fn segment_widths(choices: &[picker::Choice], room: f32, measure: impl Fn(&str) -> f32) -> Vec<f32> {
    let mut widths: Vec<_> = choices.iter().map(|c| segment_width(measure(&c.name))).collect();
    let mut indices: Vec<_> = (0..widths.len()).collect();
    indices.sort_by(|&a, &b| widths[a].total_cmp(&widths[b]));
    let mut left = room;
    for (i, index) in indices.into_iter().enumerate() {
        let share = (left / (widths.len() - i) as f32).floor().max(1.0);
        widths[index] = widths[index].min(share);
        left -= widths[index];
    }
    widths
}
