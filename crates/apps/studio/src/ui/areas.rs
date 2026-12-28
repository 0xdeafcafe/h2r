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

use dear_imgui_rs::Ui;
use geometry_edit::areas::{BspGroup, faces_label};

use crate::app::bsp_areas::AreaAction;
use crate::app::rendered_bsp::{RenderedBsp, ScenarioBsp};
use crate::ui::kit::tips;
use crate::ui::kit::menu::rich::MenuItem;
use crate::ui::kit::menu::rich::MenuRow;
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::ViewportView;

mod cells;
pub(super) use cells::picker;

pub(super) fn bsp_picker(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, label_width: f32) {
    let groups = app.bsp_groups();
    if groups.is_empty() {
        return;
    }
    let many = app.scenario_bsps().len() > 1;
    let label = if many { app.areas.rendered.label() } else { "BSP areas".to_owned() };
    let fitted = crate::ui::kit::overlay::fit_text(ui, &label, label_width);
    crate::ui::kit::bar::same_line_if_fits(ui, &fitted);
    let tip = if fitted != label {
        label.clone()
    } else if many {
        app.areas.rendered.status_line()
    } else {
        "Find and open geometry".to_owned()
    };
    if let Some(_popup) = crate::ui::kit::menu::rich::menu(ui, &fitted, "viewport-bsps", &tip) {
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
        crate::ui::kit::words::muted(ui, app.areas.rendered.status_line());
        if app.loaded_halo1().is_none() {
            rows.push(MenuRow::Rule);
            rows.push(
                MenuItem::new(Pick::Volume, "draw-bsp-switch-volume", theme::icon::BOX, "Draw BSP switch volume\u{2026}", "Draw the trigger, then choose Link BSPs in its Inspector")
                    .row(),
            );
        }
        match crate::ui::kit::menu::rich::rich_rows(ui, &rows, true) {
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
    if let Some(_popup) = crate::ui::kit::menu::rich::menu(ui, &label, "level-details-rendered-bsp", &tip) {
        let groups = app.bsp_groups();
        crate::ui::kit::words::muted(ui, &tip);
        match crate::ui::kit::menu::rich::rich_rows(ui, &rendered_rows(&list, &groups, &app.areas.rendered), true) {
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
    let pad = crate::ui::kit::tokens::density::space().item_spacing[0];
    ui.set_cursor_screen_pos([x + pad, y + pad]);
    match (loading, offer) {
        (Some(name), _) => crate::ui::kit::words::readout(ui, &format!("Loading {name}\u{2026}"), None),
        (None, Some(index)) => {
            let name = r.name_of(index);
            if crate::ui::kit::button::ghost(ui, &format!("Render {name}"), "world-render-bsp") {
                app.dispatch(Action::Area(AreaAction::Render(index)));
            }
            tips::says(ui, format!("The camera is in {name}; the game renders another BSP"));
        }
        (None, None) => {}
    }
    ui.set_cursor_screen_pos(back);
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(matches!(items[1].mark, crate::ui::kit::menu::rich::MenuMark::Current), "the game's own BSP is marked");
        assert!(!matches!(items[0].mark, crate::ui::kit::menu::rich::MenuMark::Current));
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
