//! The Map home's tool panel beside the level viewport
//! (docs/apps/studio/studio-redesign.md, "Two homes"): a narrow column
//! with a rail of the map's tools (`LevelTab`) at its outer edge and the
//! tool picked beside it. The rail's icon of the tool shown folds the
//! panel to the rail; the divider drags its width. A tag is not edited
//! here: it opens in the one editor, the Bench.
use super::*;
use crate::app::level_tab::LevelTab;

/// The level, a placement of it, or a block-out node is in front: the
/// Map home's column shows. A scenario in a tag lens is the tag editor's.
fn level_link(link: &frame::Link) -> bool {
    scenario_head(link)
        || matches!(&link.address, Address::Other { kind, .. } if kind == "place" || kind == "brush" || kind == crate::app::plan_marks::KIND)
}

pub(super) fn visible(app: &App) -> bool {
    if repository(app) || app.level_tab().is_none() {
        return false;
    }
    match bench_of(app) {
        Bench::Level => true,
        Bench::Link(link) => level_link(&link),
        _ => false,
    }
}


/// The rail of tool icons at the panel's outer edge, and one icon in it.
pub(super) const RAIL_W: f32 = 40.0;
const RAIL_ICON: f32 = 32.0;
/// The tool panel's width without its rail: its floor and ceiling.
pub(super) const PANEL_MIN: f32 = 300.0;
const PANEL_MAX: f32 = 720.0;
/// The panel's own head: the tool's name and the fold button.
const HEAD: f32 = 28.0;

/// The width of the tool panel with its rail, of `total` points shared
/// with the viewport: the rail alone when folded; else the width the user
/// dragged, the share asked for (`chain.layout {here}`, the backtick key),
/// or a quarter of the room between 340 and 420 points. The viewport
/// keeps its floor.
pub(super) fn width(app: &App, total: f32) -> f32 {
    use crate::app::bench_share;
    let w = app.frame.widths;
    if w.map_panel_collapsed {
        return RAIL_W.min(total);
    }
    let panel = match (w.map_panel, app.bench_share.get(bench_share::class(app))) {
        (Some(points), _) => points,
        (None, Some(split)) => total - bench_share::widths(total, split.percent()).0 - RAIL_W,
        (None, None) => (total * 0.25).clamp(340.0, 420.0),
    };
    let most = (total - bench_share::HERE_MIN.min(total * 0.5) - RAIL_W).max(0.0);
    panel.clamp(PANEL_MIN.min(most), PANEL_MAX.min(most)) + RAIL_W
}

/// A drag of the divider to `x` (window points) with the panel's right
/// edge at `right`: the panel's own width.
pub(super) fn dragged(app: &mut App, x: f32, right: f32) {
    app.frame.widths.map_panel = Some((right - x - RAIL_W).clamp(PANEL_MIN, PANEL_MAX));
    app.frame.widths.map_panel_collapsed = false;
}

/// The rail: one icon a tool, top down; `active` is None while a
/// block-out node has the panel. The tool clicked.
fn rail(ui: &Ui, active: Option<LevelTab>, folded: bool) -> Option<LevelTab> {
    let x = ((ui.window_size()[0] - RAIL_ICON) * 0.5).round();
    let mut choice = None;
    for (n, job) in LevelTab::ALL.into_iter().enumerate() {
        ui.set_cursor_pos([x, 4.0 + n as f32 * (RAIL_ICON + 2.0)]);
        let on = Some(job) == active;
        let tip = match (on, folded) {
            (true, false) => format!("{}: click to fold the panel to this rail", job.label()),
            (true, true) => format!("{}: click to open the panel", job.label()),
            _ => job.label().to_owned(),
        };
        if controls::level_tab(ui, job, RAIL_ICON, on, &tip) {
            choice = Some(job);
        }
    }
    choice
}

impl Studio {
    pub(super) fn level_panel(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        r: Rect,
        actions: &mut Vec<Action>,
    ) {
        let _dense = theme::density(ui, theme::Density::Compact);
        // A scenario lens that names a tool shows the tool.
        if let Bench::Link(l) = bench_of(app)
            && scenario_head(&l)
            && let Some(tool) = LevelTab::of_lens(&l.lens)
        {
            app.choose_level_tab(tool);
        }
        let mut tab = app.level_tab().unwrap_or_default();
        // A block-out brush or a plan mark takes the panel while picked.
        let mut contextual = matches!(bench_of(app), Bench::Link(l)
            if matches!(&l.address, Address::Other { kind, .. } if kind != "place"));
        // A node picked while the panel is folded opens it.
        if contextual {
            app.frame.widths.map_panel_collapsed = false;
        }
        let mut folded = app.frame.widths.map_panel_collapsed;
        let (panel, rail_r) = if folded { (None, r) } else {
            let (panel, rail_r) = r.split_x(r.size[0] - RAIL_W - PANE_GAP);
            (Some(panel), rail_r)
        };
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        {
            let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
            let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
            let active = (!contextual).then_some(tab);
            let choice = pinned(ui.window("##level-tabs"), rail_r, flags)
                .build(|| rail(ui, active, folded))
                .flatten();
            if let Some(job) = choice {
                // The tool shown folds the panel; any other opens on it.
                folded = if job == tab && !contextual { !folded } else { false };
                app.frame.widths.map_panel_collapsed = folded;
                app.choose_level_tab(job);
                tab = job;
                contextual = false;
            }
        }
        let Some(panel) = panel.filter(|_| !folded) else {
            self.sidebar_tags.release(app);
            return;
        };
        if contextual {
            self.bench(ui, app, gpu, panel, actions);
            return;
        }
        // The panel's head: the tool's name and the fold button.
        let (head, body) = panel.cut_top(HEAD);
        let fold = pinned(ui.window("##level-panel-head"), head, flags)
            .build(|| {
                ui.set_cursor_pos([ui.cursor_pos()[0], ((HEAD - ui.text_line_height()) * 0.5).round()]);
                theme::type_glyph::lead(ui, theme::type_glyph::level_tab(tab));
                {
                    let _bold = ui.push_font(self.fonts.bold);
                    ui.text_colored(theme::TEXT, tab.label());
                }
                ui.set_cursor_pos([ui.window_size()[0] - theme::control_h() - 6.0, ((HEAD - theme::control_h()) * 0.5).round()]);
                theme::chevron_button(ui, "level-panel-fold", "Fold the tools to their rail", theme::Chevron::Right)
            })
            .unwrap_or(false);
        if fold {
            app.frame.widths.map_panel_collapsed = true;
        }
        // The Map tags list's outlines in the viewport go with the list.
        if tab != LevelTab::Tags {
            self.sidebar_tags.release(app);
        }
        match tab {
            LevelTab::Outliner => self.scenario_window(ui, app, gpu, body, actions),
            LevelTab::Tags => {
                let window = pinned(ui.window("Scenario tags###level-map-tags"), body, WindowFlags::empty());
                window.build(|| self.map_tags_tool(ui, app));
            }
            LevelTab::Environment => {
                let window = pinned(ui.window(&self.keys.light), body, WindowFlags::empty());
                let light = &mut self.light;
                let clouds_ui = &mut self.tags.clouds;
                window.build(|| super::super::light::draw(ui, app, light, gpu, clouds_ui));
            }
            LevelTab::Geometry => {
                let window = pinned(ui.window("Geometry###level-geometry"), body, WindowFlags::empty());
                window.build(|| self.level_bsp(ui, app, gpu, actions));
            }
            LevelTab::Encounters => {
                let window = pinned(ui.window("Encounters###level-encounters"), body, WindowFlags::empty());
                window.build(|| self.level_encounters(ui, app, actions));
            }
            LevelTab::Firefight => {
                let window = pinned(ui.window("Firefight###level-firefight"), body, WindowFlags::empty());
                let gs = &mut self.game_setup;
                window.build(|| super::super::game_setup::firefight_panel(ui, app, gs, actions));
            }
            LevelTab::Siege => {
                let window = pinned(ui.window("Siege###level-siege"), body, WindowFlags::empty());
                window.build(|| super::super::game_setup::siege_panel(ui, app, actions));
            }
            LevelTab::Playtest => {
                let window = pinned(ui.window(&self.keys.playtest), body, WindowFlags::empty());
                window.build(|| super::super::playtest::draw(ui, app, &mut self.playtest_ui, actions));
            }
            LevelTab::Scripts => self.scripts_bench(ui, app, body, actions),
            LevelTab::Cinematics => {
                let key = self.keys.cinematics.clone();
                let window = pinned(ui.window(&key), body, WindowFlags::empty());
                window.build(|| self.level_cinematics(ui, app, actions));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_panel_is_a_narrow_column_and_the_viewport_keeps_its_floor() {
        let mut app = App::new();
        // A quarter of the room, between 340 and 420, and the rail.
        assert_eq!(width(&app, 1440.0), 360.0 + RAIL_W);
        assert_eq!(width(&app, 2400.0), 420.0 + RAIL_W);
        assert_eq!(width(&app, 1000.0), 340.0 + RAIL_W);
        // A narrow window: the viewport keeps 260 points.
        assert_eq!(width(&app, 600.0), 600.0 - 260.0);
        // A dragged width holds; folded, the rail alone shows.
        dragged(&mut app, 900.0, 1440.0);
        assert_eq!(app.frame.widths.map_panel, Some(500.0));
        assert_eq!(width(&app, 1440.0), 500.0 + RAIL_W);
        app.frame.widths.map_panel_collapsed = true;
        assert_eq!(width(&app, 1440.0), RAIL_W);
        // A share asked for takes the panel off its dragged width.
        crate::app::bench_share::set_user(&mut app, crate::app::frame::Split::Half);
        assert_eq!(app.frame.widths.map_panel, None);
        assert_eq!(width(&app, 1440.0), 720.0);
    }
}
