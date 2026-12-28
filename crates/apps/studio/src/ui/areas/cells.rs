//! The picker of a level's areas (docs/tools/mesh-edit/modeling.md, "Picking
//! an area"): each BSP's clusters and instanced geometry as a grid of cells.

use crate::ui::kit::words;
use dear_imgui_rs::{MouseButton, Ui};
use geometry_edit::areas::{AreaRow, faces_label};

use crate::app::bsp_areas::AreaAction;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::tips;

/// The gap between two cells of the area grid.
const CELL_GAP: f32 = 2.0;

/// The cells a row of `n` takes where `fit` fit across: as few rows as
/// `fit` allows, the cells spread evenly over them, so the last row is
/// never one cell stranded under full ones (7 at 6 a row: 4 and 3).
fn balanced_columns(n: usize, fit: usize) -> usize {
    let fit = fit.max(1);
    if n <= fit {
        return n.max(1);
    }
    n.div_ceil(n.div_ceil(fit))
}

/// What a cell's tooltip says: the area, its size, and what a click does.
fn cell_tip(r: &AreaRow) -> String {
    if r.local {
        format!("{} \u{b7} click flies there, double-click edits", r.label)
    } else {
        format!("{} \u{b7} in a shared cache: shown, not saved", r.label)
    }
}

/// The area picker: each BSP's clusters and instanced geometry as a grid
/// of cells, a cell's bar its face count against the biggest. A click
/// selects the area and flies the camera to it, a double-click opens it
/// for editing, and the cell under the pointer is outlined in the World
/// (`BspAreas::list_hover`).
pub(in crate::ui) fn picker(ui: &Ui, app: &mut App, id: &str, actions: &mut Vec<Action>) {
    if !app.session.is_open() {
        return;
    }
    let groups = app.bsp_groups();
    if groups.is_empty() {
        return;
    }
    if !crate::ui::kit::disclosure::fold(ui, format!("BSP areas##{id}-areas"), true) {
        return;
    }
    let selected = app.areas.selected;
    // The selected area's geometry kind leads its chip.
    match selected.and_then(|t| Some((t, app.areas.chip(t)?))) {
        Some((t, chip)) => {
            let kind = app.desk().geometry_kind(t);
            crate::ui::kit::tools::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
            tips::says(ui, kind.about());
            crate::ui::kit::bar::same_line_with_room(ui, ui.calc_text_size(&chip)[0]);
            words::muted(ui, chip);
        }
        None => words::muted(ui, "Click an area here or in the World"),
    }
    let many = groups.len() > 1;
    let mut hovered = None;
    for g in groups.iter() {
        let holds = selected.is_some_and(|t| t.tag == g.tag);
        let node = crate::ui::kit::disclosure::tree_node(
            ui,
            &format!("{id}-bsp-{:08x}", g.tag.0),
            &format!("{} \u{b7} {} clusters \u{b7} {}", g.label, g.clusters.len(), faces_label(g.faces())),
            dear_imgui_rs::TreeNodeFlags::OPEN_ON_ARROW | if !many || holds { dear_imgui_rs::TreeNodeFlags::DEFAULT_OPEN } else { dear_imgui_rs::TreeNodeFlags::empty() },
        );
        if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left)
            && let Some(row) = g.clusters.iter().chain(&g.instances).find(|row| row.local)
        {
            actions.push(Action::Area(AreaAction::Edit(row.target)));
            close_viewport_picker(ui, id);
        }
        let Some(_node) = node else {
            continue;
        };
        let mut cells = |title: &str, rows: &[AreaRow]| {
            if rows.is_empty() {
                return;
            }
            // What the bars measure, said once over the cells.
            if many || !g.instances.is_empty() {
                words::muted(ui, format!("{title} \u{b7} bars: faces, against the largest"));
            } else {
                words::muted(ui, "Bars: faces, against the largest");
            }
            let most = rows.iter().map(|r| r.faces).max().unwrap_or(0);
            let fit = (((ui.content_region_avail()[0] + CELL_GAP) / (crate::ui::kit::tile::SIZE_CELL[0] + CELL_GAP)).floor() as usize).max(1);
            let cols = balanced_columns(rows.len(), fit);
            for (i, r) in rows.iter().enumerate() {
                if i % cols != 0 {
                    ui.same_line_with_spacing(0.0, CELL_GAP);
                }
                let press = crate::ui::kit::tile::size_cell(
                    ui,
                    &format!("{id}-{}", r.target.id()),
                    &r.target.index.to_string(),
                    crate::ui::kit::tile::size_share(r.faces, most),
                    selected == Some(r.target),
                    !r.local,
                );
                tips::says(ui, cell_tip(r));
                if press.hovered {
                    hovered = Some(r.target);
                }
                if press.clicked {
                    let action = if ui.is_mouse_double_clicked(MouseButton::Left) && r.local {
                        AreaAction::Edit(r.target)
                    } else {
                        AreaAction::Select(Some(r.target))
                    };
                    if matches!(action, AreaAction::Edit(_)) {
                        close_viewport_picker(ui, id);
                    }
                    actions.push(Action::Area(action));
                }
            }
        };
        cells("Clusters", &g.clusters);
        cells("Instanced geometry", &g.instances);
    }
    if let Some(t) = hovered {
        app.areas.list_hover = Some((t, ui.frame_count()));
    }
}

fn close_viewport_picker(ui: &Ui, id: &str) {
    if id == "viewport" {
        ui.close_current_popup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::{Target, TargetKind};

    #[test]
    fn cells_spread_over_their_rows_with_none_stranded() {
        assert_eq!(balanced_columns(7, 6), 4);
        assert_eq!(balanced_columns(19, 6), 5);
        assert_eq!(balanced_columns(12, 6), 6);
        assert_eq!(balanced_columns(3, 6), 3);
        assert_eq!(balanced_columns(5, 1), 1);
        assert_eq!(balanced_columns(0, 6), 1);
    }

    fn row(local: bool) -> AreaRow {
        AreaRow {
            target: Target::new(TargetKind::Cluster, map::TagId(4), 12),
            name: "Cluster 12".into(),
            label: "Cluster 12 \u{b7} 340 faces".into(),
            faces: 340,
            local,
        }
    }

    #[test]
    fn a_cells_tooltip_is_one_short_line_that_says_what_a_click_does() {
        let tip = cell_tip(&row(true));
        assert!(tip.starts_with("Cluster 12") && tip.contains("double-click edits"));
        assert!(cell_tip(&row(false)).contains("not saved"));
        for local in [true, false] {
            let tip = cell_tip(&row(local));
            assert!(tip.chars().count() <= crate::ui::kit::tips::TOOLTIP_MAX && !tip.contains('\n'), "{tip:?}");
        }
    }
}
