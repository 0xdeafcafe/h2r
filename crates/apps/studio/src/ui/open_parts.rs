//! The Open filters and rows, and the detail shared by preview pickers.

use dear_imgui_rs::{Key, ListClipper, Ui};

use super::kit::{
    card::Shot,
    layout::{self, Area, Len, Pad},
    tabs,
    tokens::{size, space},
    touch::{self, Touch},
    words,
};

pub(super) fn filters(
    ui: &Ui,
    width: f32,
    selected: usize,
    tips: &[&str; 4],
    extras: &[Len],
    mut draw: impl FnMut(usize, Area, usize),
) -> Option<usize> {
    let mut cells = vec![Len::REST];
    cells.extend_from_slice(extras);
    let mut picked = None;
    layout::across(ui, [width, size::dialog_control()], &cells, space::edge(), |index, cell| {
        if index == 0 {
            picked = tabs::choice(ui, "Show", &["Levels", "Tags", "Packages", "Recent"], tips, "open-kinds", selected, cell.width());
        } else {
            draw(index - 1, cell, picked.unwrap_or(selected));
        }
    });
    picked
}

/// Clip at the pictured row's pitch and reveal the selection when it moves
/// by key, including when its new row is beyond the visible ones.
pub(super) fn choices(
    ui: &Ui,
    count: usize,
    selected: usize,
    room: f32,
    reset: bool,
    mut draw: impl FnMut(usize),
) {
    if count == 0 {
        return;
    }
    let pitch = size::DIALOG_KIND_ROW;
    if reset
        || ui.is_window_appearing()
        || ui.is_key_pressed(Key::DownArrow)
        || ui.is_key_pressed(Key::UpArrow)
    {
        let top = selected as f32 * pitch;
        let scroll = ui.scroll_y();
        if reset || top < scroll || top + pitch > scroll + room {
            ui.set_scroll_y((top - room * 0.5).max(0.0));
        }
    }
    touch::tight(ui, || {
        for i in ListClipper::new(count).items_height(pitch).begin(ui).iter() {
            draw(i);
        }
    });
}

pub(super) fn detail(ui: &Ui, width: f32, shot: Shot<'_>, kind: &str, description: Option<&str>) -> Touch {
    layout::column_wide(ui, width, |column| {
        let picked = column.band(width * 9.0 / 16.0, |picture| shot.alone(ui, picture.size()));
        column.inset(Pad::all(space::edge()), |copy| {
            copy.gap(space::icon());
            copy.put(|w| {
                let _title = words::push_bold(ui);
                words::body(ui, words::fit_middle(ui, shot.tip.name, w));
            });
            if !kind.is_empty() {
                copy.put(|w| words::muted(ui, words::fit_middle(ui, kind, w)));
            }
            if let Some(description) = description {
                copy.put(|w| words::paragraph(ui, description, crate::theme::TEXT, w));
            }
        });
        picked.unwrap_or_default()
    })
}
