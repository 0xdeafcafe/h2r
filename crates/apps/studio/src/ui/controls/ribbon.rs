//! Grouped command flyout for the app bar. Groups wrap as units. A short
//! window scrolls the flyout instead of hiding its last commands.
use super::{MenuItem, Ui, dropdown, next_popup_size, rich_tiles, theme};
use theme::{MENU_TILE_GAP as GAP, MENU_TILE_W as TILE};

const GUTTER: f32 = GAP * 2.0;
const EDGE: f32 = 8.0;

#[derive(Debug)]
struct Group {
    columns: usize,
    width: f32,
    beside: bool,
}

/// Two rows per group on the wide bar. On a narrower display, first
/// reduce the widest group, then wrap between groups.
fn layout(counts: &[usize], room: f32) -> (Vec<Group>, f32) {
    let available = ((room + GAP) / (TILE + GAP)).floor().max(1.0) as usize;
    let span = |n: usize| (TILE + GAP) * n as f32 - GAP;
    let width = |cap: usize| {
        counts
            .iter()
            .map(|n| span(n.div_ceil(2).min(cap)))
            .sum::<f32>()
            + GUTTER * counts.len().saturating_sub(1) as f32
    };
    let cap = if width(3) <= room { 3 } else { 2 }.min(available);
    let mut line = 0.0;
    let mut widest = 0.0_f32;
    let groups = counts
        .iter()
        .map(|n| {
            let columns = n.div_ceil(2).min(cap);
            let width = span(columns);
            let beside = line > 0.0 && line + GUTTER + width <= room;
            line = if beside { line + GUTTER + width } else { width };
            widest = widest.max(line);
            Group {
                columns,
                width,
                beside,
            }
        })
        .collect();
    (groups, widest)
}

/// Reuse the bar's popup, keyboard navigation and tile hit targets.
/// Construct items only when this menu is open or about to open.
pub fn ribbon<K: Clone>(
    ui: &Ui,
    label: &str,
    id: &str,
    tip: &str,
    groups: &[(&str, &[&'static str])],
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
            let counts: Vec<_> = groups.iter().map(|(_, ids)| ids.len()).collect();
            let (layout, width) = layout(&counts, w - padding - scroll - 2.0 * EDGE);
            let popup_w = width + padding + scroll;
            let height = (h - theme::BAR - 2.0 * EDGE).max(theme::MENU_TILE_H);
            next_popup_size([popup_w, 0.0], [popup_w, height]);
            result = Some(layout);
        },
    )?;
    let layout = result?;
    let mut picked = None;
    let _gap = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([GUTTER, GAP]));
    for (i, ((title, ids), group)) in groups.iter().zip(layout).enumerate() {
        if group.beside {
            ui.same_line();
        }
        let colour = theme::RIBBON_INKS[i % theme::RIBBON_INKS.len()];
        ui.group(|| {
            theme::menu_group(ui, title, group.width);
            let items: Vec<_> = ids.iter().map(|id| command(id).colour(colour)).collect();
            picked = rich_tiles(ui, &items, group.columns).or(picked.take());
        });
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ribbon_groups_fit_the_window_and_wrap_between_commands() {
        for counts in [&[4, 3, 5, 2][..], &[3, 4, 4], &[2, 4]] {
            for room in [245.0, 450.0, 730.0, 880.0, 1200.0] {
                let (groups, width) = layout(counts, room);
                assert!(width <= room && !groups[0].beside);
                assert!(groups.iter().all(|g| g.columns > 0 && g.width <= width));
                if room >= 880.0 {
                    assert!(groups.iter().skip(1).all(|g| g.beside));
                }
            }
        }
    }
}
