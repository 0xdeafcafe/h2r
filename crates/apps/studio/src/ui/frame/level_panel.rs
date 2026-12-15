//! The Map home's tools (docs/apps/studio/frame.md, "Docking"): the
//! scenario's Outliner, its tags, Environment, Geometry and the run tools.
//! Each is a panel of the dock (`app::dock`) that sits wherever the user
//! put it; this file draws one tool into the rectangle the dock gave it. A
//! tag is not edited here: it opens in the one editor, the Bench.
use super::*;
use crate::app::level_tab::LevelTab;

/// The level, a placement of it, or a block-out node is in front: the
/// Map home's tools show. A scenario in a tag lens is the tag editor's.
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

/// A block-out brush or a plan mark is in front: its own bench shows
/// where the tools would.
pub(super) fn contextual(app: &App) -> bool {
    matches!(bench_of(app), Bench::Link(l)
        if matches!(&l.address, Address::Other { kind, .. } if kind != "place"))
}

/// The tools are what the level has in front: the Inspector has nothing
/// to show beside them.
pub(super) fn tools_front(app: &App) -> bool {
    visible(app) && !contextual(app)
}

/// The tool column's floor and ceiling, points.
pub(super) const PANEL_MIN: f32 = 300.0;
const PANEL_MAX: f32 = 720.0;

/// The Outliner can fold its table columns away. Allow its automatic
/// width to contract with the window, including the 40 pt tool rail.
/// Other editors need the wider floor for their field controls.
fn default_width(total: f32, tab: Option<LevelTab>) -> f32 {
    let floor = if tab == Some(LevelTab::Outliner) {
        (total * 0.28).clamp(256.0, 340.0).round()
    } else {
        340.0
    };
    (total * 0.25).clamp(floor, 420.0)
}

/// A pinned width or explicit bench share overrides the default. The
/// viewport keeps its floor in all three cases.
pub(super) fn width(app: &App, total: f32) -> f32 {
    use crate::app::bench_share;
    let w = app.frame.widths;
    let most = (total - bench_share::HERE_MIN.min(total * 0.5)).max(0.0);
    let panel = match (w.map_panel, app.bench_share.get(bench_share::class(app))) {
        (Some(points), _) => points,
        (None, Some(split)) => total - bench_share::widths(total, split.percent()).0,
        (None, None) => return default_width(total, app.level_tab()).min(most),
    };
    panel.clamp(PANEL_MIN.min(most), PANEL_MAX.min(most))
}

impl Studio {
    /// One tool of the Map home, drawn into `body`.
    pub(super) fn level_tool(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        tab: LevelTab,
        body: Rect,
        actions: &mut Vec<Action>,
    ) {
        let _dense = theme::density(ui, theme::Density::Compact);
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
            LevelTab::Lighting => {
                let window = pinned(ui.window("Lighting###level-lighting"), body, WindowFlags::empty());
                window.build(|| super::super::lighting::draw(ui, app));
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
            LevelTab::Cinematics => self.cinematics_tool(ui, app, body, actions),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outliner_contracts_on_a_laptop_without_shrinking_the_other_editors() {
        let tab = Some(LevelTab::Outliner);
        assert_eq!(default_width(900.0, tab), 256.0);
        assert_eq!(default_width(1100.0, tab), 308.0);
        assert_eq!(default_width(1440.0, tab), 360.0);
        assert_eq!(default_width(2400.0, tab), 420.0);
        assert_eq!(default_width(900.0, Some(LevelTab::Environment)), 340.0);
    }

    #[test]
    fn the_tool_column_is_a_quarter_of_the_room_and_the_viewport_keeps_its_floor() {
        let mut app = App::new();
        // A quarter of the room, between 340 and 420.
        assert_eq!(width(&app, 1440.0), 360.0);
        assert_eq!(width(&app, 2400.0), 420.0);
        assert_eq!(width(&app, 1000.0), 340.0);
        // A narrow window: the viewport keeps its floor (HERE_MIN, 260).
        assert_eq!(width(&app, 600.0), 340.0);
        assert_eq!(width(&app, 500.0), 250.0);
        // A set width holds.
        app.frame.widths.map_panel = Some(500.0);
        assert_eq!(width(&app, 1440.0), 500.0);
        // A share asked for takes the column off its set width.
        crate::app::bench_share::set_user(&mut app, crate::app::frame::Split::Half);
        assert_eq!(app.frame.widths.map_panel, None);
        assert_eq!(width(&app, 1440.0), 720.0);
    }
}
