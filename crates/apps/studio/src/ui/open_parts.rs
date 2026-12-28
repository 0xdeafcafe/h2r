//! The Open filters and the detail shared by preview pickers.

use dear_imgui_rs::Ui;

use super::kit::{
    card::Shot,
    layout::{self, Area, Len, Pad},
    tabs,
    tokens::{size, space},
    touch::Touch,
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
    layout::across(ui, [width, size::TOOL], &cells, space::edge(), |index, cell| {
        if index == 0 {
            picked = tabs::choice(ui, "Show", &["Levels", "Tags", "Packages", "Recent"], tips, "open-kinds", selected, cell.width());
        } else {
            draw(index - 1, cell, picked.unwrap_or(selected));
        }
    });
    picked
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
