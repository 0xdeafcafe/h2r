//! The World toolbar's BSP menu and the BSP area picker
//! (docs/apps/studio/bsp-editing.md, "The rendered BSP" and "The Geometry
//! tool"; docs/tools/mesh-edit/modeling.md, "Picking an area").
//!
//! Two things, kept apart. **Rendered BSP** is which structure BSP the
//! paired game draws: the toolbar reads it back from the game
//! (`Rendered BSP: bsp_02`, `Loading bsp_03…`) and a row switches it
//! (`AreaAction::Render`, `area.render`). **BSP areas** is what Studio
//! selects and edits: each BSP's clusters and instanced geometry as a grid
//! of cells, the area's number over a bar of its face count. A click
//! selects the area and frames the camera on it; a double-click, or a
//! click in the geometry mode, opens it for editing; the cell under the
//! pointer is outlined in the World. The viewport and the Inspector's
//! Modeling section draw the same grid (`id` keeps their widget ids
//! apart); the commands are `Action::Area`, the same as the agent API's
//! `area.select`.

use dear_imgui_rs::{MouseButton, Ui};
use geometry_edit::areas::{AreaRow, BspGroup, faces_label};

use crate::app::bsp_areas::AreaAction;
use crate::app::rendered_bsp::{RenderedBsp, ScenarioBsp};
use crate::ui::kit::tips;
use super::controls::{self, MenuItem, MenuRow};
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::ViewportView;

pub(super) fn bsp_picker(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, label_width: f32) {
    let groups = app.bsp_groups();
    if groups.is_empty() {
        return;
    }
    let many = app.scenario_bsps().len() > 1;
    let label = if many { app.areas.rendered.label() } else { "BSP areas".to_owned() };
    let fitted = super::controls::fit_text(ui, &label, label_width);
    ui.same_line();
    let tip = if fitted != label {
        label.clone()
    } else if many {
        app.areas.rendered.status_line()
    } else {
        "Find and open geometry".to_owned()
    };
    if let Some(_popup) = super::controls::menu(ui, &fitted, "viewport-bsps", &tip) {
        bsp_list(ui, app, viewport, actions);
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Pick {
    Render(u16),
    Follow(bool),
    Volume,
}

/// The Rendered BSP rows: one per structure BSP, the one the game renders
/// marked, then the camera follow switch. None for a level of one BSP.
fn rendered_rows(list: &[ScenarioBsp], groups: &[BspGroup], r: &RenderedBsp) -> Vec<MenuRow<Pick>> {
    if list.len() < 2 {
        return Vec::new();
    }
    let mut rows = vec![MenuRow::group("Rendered BSP")];
    let shown = r.shown();
    let loading = r.switch.map(|s| s.to());
    for b in list {
        let explain = match groups.iter().find(|g| g.tag == b.tag) {
            Some(g) => format!("{} clusters, {}", g.clusters.len(), faces_label(g.faces())),
            None => "No areas read".to_owned(),
        };
        let explain = match (loading == Some(b.index), shown == Some(b.index), r.refusal()) {
            (true, _, _) => "The game is loading it".to_owned(),
            (_, true, _) => format!("{explain} \u{b7} the game renders it"),
            (_, _, Some(_)) => format!("{explain} \u{b7} frames it (no game to switch)"),
            _ => format!("{explain} \u{b7} the game loads it, then the camera frames it"),
        };
        rows.push(
            MenuItem::new(Pick::Render(b.index), format!("render-bsp-{}", b.index), theme::icon::MAP, b.name.clone(), explain)
                .current(shown == Some(b.index))
                .row(),
        );
    }
    rows.push(
        MenuItem::new(Pick::Follow(!r.follow), "render-bsp-follow", theme::icon::EYE, "Follow the camera", "In a held game, render the BSP the editor camera goes into")
            .switch(r.follow)
            .keep_open()
            .row(),
    );
    rows
}

/// The BSP menu: the Rendered BSP rows and the switch volume, then the
/// area picker.
pub(super) fn bsp_list(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>) {
    let groups = app.bsp_groups();
    let list = app.scenario_bsps();
    let mut rows = rendered_rows(&list, &groups, &app.areas.rendered);
    if !rows.is_empty() {
        ui.text_disabled(app.areas.rendered.status_line());
        if app.loaded_halo1().is_none() {
            rows.push(MenuRow::Rule);
            rows.push(
                MenuItem::new(Pick::Volume, "draw-bsp-switch-volume", theme::icon::BOX, "Draw BSP switch volume\u{2026}", "Draw the trigger, then choose Link BSPs in its Inspector")
                    .row(),
            );
        }
        match controls::rich_rows(ui, &rows, true) {
            Some(Pick::Render(index)) => actions.push(Action::Area(AreaAction::Render(index))),
            Some(Pick::Follow(on)) => actions.push(Action::Area(AreaAction::Follow(on))),
            Some(Pick::Volume) => viewport.arm_volume(),
            None => {}
        }
    }
    picker(ui, app, "viewport", actions);
}

/// The Rendered BSP line of Level details: what the game renders, read
/// back, with a menu to switch it.
pub(super) fn level_details_row(ui: &Ui, app: &mut App) {
    let list = app.scenario_bsps();
    if list.len() < 2 {
        return;
    }
    let label = app.areas.rendered.label();
    let tip = app.areas.rendered.status_line();
    if let Some(_popup) = controls::menu(ui, &label, "level-details-rendered-bsp", &tip) {
        let groups = app.bsp_groups();
        ui.text_disabled(&tip);
        match controls::rich_rows(ui, &rendered_rows(&list, &groups, &app.areas.rendered), true) {
            Some(Pick::Render(index)) => app.dispatch(Action::Area(AreaAction::Render(index))),
            Some(Pick::Follow(on)) => app.dispatch(Action::Area(AreaAction::Follow(on))),
            _ => {}
        }
    }
}

/// The World's rendered BSP line: `Loading bsp_03…` while the game
/// switches, else the offer to render the BSP the camera went into while
/// the game plays. Drawn over the World's top-left corner.
pub(crate) fn rendered_note(ui: &Ui, app: &mut App, [x, y, _w, _h]: [f32; 4]) {
    let r = &app.areas.rendered;
    let loading = r.switch.map(|s| r.name_of(s.to()));
    let offer = r.offer.filter(|_| loading.is_none());
    if loading.is_none() && offer.is_none() {
        return;
    }
    let back = ui.cursor_screen_pos();
    let pad = theme::space().item_spacing[0];
    ui.set_cursor_screen_pos([x + pad, y + pad]);
    match (loading, offer) {
        (Some(name), _) => controls::readout(ui, &format!("Loading {name}\u{2026}"), None),
        (None, Some(index)) => {
            let name = r.name_of(index);
            if controls::ghost(ui, &format!("Render {name}"), "world-render-bsp") {
                app.dispatch(Action::Area(AreaAction::Render(index)));
            }
            tips::says(ui, format!("The camera is in {name}; the game renders another BSP"));
        }
        (None, None) => {}
    }
    ui.set_cursor_screen_pos(back);
}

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
pub(super) fn picker(ui: &Ui, app: &mut App, id: &str, actions: &mut Vec<Action>) {
    if !app.session.is_open() {
        return;
    }
    let groups = app.bsp_groups();
    if groups.is_empty() {
        return;
    }
    if !theme::fold(ui, format!("BSP areas##{id}-areas"), true) {
        return;
    }
    let selected = app.areas.selected;
    // The selected area's geometry kind leads its chip.
    match selected.and_then(|t| Some((t, app.areas.chip(t)?))) {
        Some((t, chip)) => {
            let kind = app.desk().geometry_kind(t);
            super::controls::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
            tips::says(ui, kind.about());
            ui.same_line();
            ui.text_disabled(chip);
        }
        None => ui.text_disabled("Click an area here or in the World"),
    }
    let many = groups.len() > 1;
    let mut hovered = None;
    for g in groups.iter() {
        let holds = selected.is_some_and(|t| t.tag == g.tag);
        let node = theme::tree_node(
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
                ui.text_disabled(format!("{title} \u{b7} bars: faces, against the largest"));
            } else {
                ui.text_disabled("Bars: faces, against the largest");
            }
            let most = rows.iter().map(|r| r.faces).max().unwrap_or(0);
            let fit = (((ui.content_region_avail()[0] + CELL_GAP) / (controls::SIZE_CELL[0] + CELL_GAP)).floor() as usize).max(1);
            let cols = balanced_columns(rows.len(), fit);
            for (i, r) in rows.iter().enumerate() {
                if i % cols != 0 {
                    ui.same_line_with_spacing(0.0, CELL_GAP);
                }
                let press = controls::size_cell(
                    ui,
                    &format!("{id}-{}", r.target.id()),
                    &r.target.index.to_string(),
                    controls::size_share(r.faces, most),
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
            assert!(tip.chars().count() <= controls::TOOLTIP_MAX && !tip.contains('\n'), "{tip:?}");
        }
    }

    fn two_bsps(shown: Option<u16>) -> (Vec<ScenarioBsp>, RenderedBsp) {
        let list: Vec<ScenarioBsp> = (0..2)
            .map(|i| ScenarioBsp { index: i, tag: map::TagId(0xe000_0000 + u32::from(i)), name: format!("bsp_0{i}"), bounds: None })
            .collect();
        let live = crate::app::rendered_bsp::Live { on_level: shown.is_some(), bsp: shown, ..Default::default() };
        (list.clone(), RenderedBsp::with_list(list, live))
    }

    #[test]
    fn the_rendered_rows_mark_the_bsp_the_game_reads_back_and_a_pick_renders_it() {
        let (list, r) = two_bsps(Some(1));
        let rows = rendered_rows(&list, &[], &r);
        let items: Vec<&MenuItem<Pick>> = rows.iter().filter_map(|row| match row { MenuRow::Item(i) => Some(i), _ => None }).collect();
        assert!(matches!(&rows[0], MenuRow::Group(g) if g == "Rendered BSP"));
        assert_eq!(items.iter().map(|i| i.key.clone()).collect::<Vec<_>>(), [Pick::Render(0), Pick::Render(1), Pick::Follow(false)]);
        assert!(matches!(items[1].mark, controls::MenuMark::Current), "the game's own BSP is marked");
        assert!(!matches!(items[0].mark, controls::MenuMark::Current));
        assert!(items[1].explain.contains("the game renders it"), "{}", items[1].explain);
        // No game: a row frames, and says so.
        let (list, r) = two_bsps(None);
        let rows = rendered_rows(&list, &[], &r);
        let MenuRow::Item(first) = &rows[1] else { panic!("a row") };
        assert!(first.explain.contains("no game"), "{}", first.explain);
        // One BSP: nothing to switch, no rows.
        assert!(rendered_rows(&list[..1], &[], &r).is_empty());
    }
}
