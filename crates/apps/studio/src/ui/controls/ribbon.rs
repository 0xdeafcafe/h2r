//! Grouped command flyout for the app bar (Maps, Modes, Assets): each
//! group a column of rich rows under its heading (none for a ribbon of
//! one list), every row with its one-line explanation, or why it is off
//! in its place, and the current page marked. Columns sit side by side
//! while they fit and wrap as units. A short window scrolls the flyout
//! instead of hiding its last commands.
use super::{MenuItem, Ui, dropdown, next_popup_size, rich_row, theme};

const GUTTER: f32 = 12.0;
const EDGE: f32 = 8.0;

/// A group's column: room for a row's explanation of about 44 characters
/// (the catalogue's test keeps the ribbons' rows within it).
pub(crate) const COLUMN: f32 = 300.0;

/// Whether each group sits beside the one before it, and the widest line:
/// groups go side by side while they fit in `room`, then wrap.
fn layout(groups: usize, room: f32) -> (Vec<bool>, f32) {
    let mut line = 0.0_f32;
    let mut widest = 0.0_f32;
    let beside = (0..groups)
        .map(|_| {
            let beside = line > 0.0 && line + GUTTER + COLUMN <= room;
            line = if beside { line + GUTTER + COLUMN } else { COLUMN };
            widest = widest.max(line);
            beside
        })
        .collect();
    (beside, widest)
}

/// Reuse the bar's popup, keyboard navigation and row hit targets.
/// Construct items only when this menu is open or about to open.
pub fn ribbon<K: Clone>(
    ui: &Ui,
    label: &str,
    id: &str,
    tip: &str,
    groups: &[(&'static str, Vec<&'static str>)],
    mut command: impl FnMut(&'static str) -> MenuItem<K>,
) -> Option<K> {
    let mut result = None;
    let _menu = dropdown(
        ui,
        label,
        id,
        tip,
        None,
        || false,
        || {
            let [w, h] = ui.main_viewport().work_size();
            let padding = 2.0 * theme::POPUP_PADDING[0];
            let scroll = ui.clone_style().scrollbar_size();
            let (layout, width) = layout(groups.len(), w - padding - scroll - 2.0 * EDGE);
            let popup_w = width + padding + scroll;
            let height = (h - theme::BAR - 2.0 * EDGE).max(theme::MENU_TILE_H);
            next_popup_size([popup_w, 0.0], [popup_w, height]);
            result = Some(layout);
        },
    )?;
    let layout = result?;
    let mut picked = None;
    let _gap = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([GUTTER, 0.0]));
    for (i, ((title, ids), beside)) in groups.iter().zip(layout).enumerate() {
        if beside {
            ui.same_line();
        }
        let colour = theme::RIBBON_INKS[i % theme::RIBBON_INKS.len()];
        ui.group(|| {
            // A ribbon of one list has no heading.
            if title.is_empty() {
                ui.dummy([COLUMN, theme::TIGHT]);
            } else {
                theme::menu_group(ui, title, COLUMN);
            }
            for &id in ids {
                let item = command(id).colour(colour);
                if rich_row(ui, &item, COLUMN) && picked.is_none() {
                    picked = Some(item.key.clone());
                }
            }
        });
    }
    if picked.is_some() {
        ui.close_current_popup();
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ribbon_groups_fit_the_window_and_wrap_as_units() {
        for groups in [1, 2, 4] {
            for room in [245.0, 450.0, 730.0, 1300.0] {
                let (beside, width) = layout(groups, room);
                assert_eq!(beside.len(), groups);
                assert!(!beside[0]);
                assert!(width <= room.max(COLUMN));
                let lines = beside.iter().filter(|b| !**b).count();
                let per_line = ((room + GUTTER) / (COLUMN + GUTTER)).floor().max(1.0) as usize;
                assert_eq!(lines, groups.div_ceil(per_line), "{groups} groups in {room}");
            }
        }
        // Four groups side by side on a wide window.
        assert_eq!(layout(4, 1300.0).0, [false, true, true, true]);
        // Maps, Modes and Assets are each one list: one column, on one line
        // even in the narrowest window.
        use crate::app::commands::catalogue::{Menu, groups};
        for menu in Menu::ALL.into_iter().filter(|m| m.ribbon()) {
            let n = groups(menu).len();
            assert_eq!(n, 1, "{}", menu.title());
            assert_eq!(layout(n, 245.0).0, [false], "{}", menu.title());
        }
    }
}
