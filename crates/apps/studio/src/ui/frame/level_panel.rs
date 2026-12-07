//! The Map home's column beside the level viewport
//! (docs/apps/studio/studio-redesign.md, "Two homes"): one row of the
//! map's tools (`LevelTab`) and the tool under it. A tag is not edited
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


pub(super) const DEFAULT_WIDTH: f32 = 440.0;
/// The tab rows' gap between tabs and the room at their ends.
const TAB_GAP: f32 = theme::SEGMENT_GAP;
const PAD: f32 = theme::STRIP_EDGE;

/// Keep the first tabs in order and reserve room for the overflow button.
fn inline_count(widths: &[f32], room: f32, overflow: f32) -> usize {
    let count = widths.len();
    let pitch = |w: f32| w + TAB_GAP;
    if widths.iter().copied().map(pitch).sum::<f32>() - TAB_GAP <= room {
        return count;
    }
    let mut left = room - overflow;
    widths
        .iter()
        .take_while(|&&w| {
            left -= pitch(w);
            left >= 0.0
        })
        .count()
}

/// The tool row; `active` is None while a block-out node has the column.
fn tabs(ui: &Ui, active: Option<LevelTab>) -> Option<LevelTab> {
    let jobs = LevelTab::ALL;
    let widths = jobs.map(|job| {
        theme::tab_width(
            ui,
            job.short_label(),
            Some(theme::type_glyph::level_tab(job)),
        )
    });
    let overflow = theme::tab_width(ui, controls::LEVEL_OVERFLOW, None);
    let shown = inline_count(&widths, ui.window_size()[0] - 2.0 * PAD, overflow);
    let mut choice = None;
    let mut x = PAD;
    for (&job, width) in jobs[..shown].iter().zip(widths) {
        ui.set_cursor_pos([x, 1.0]);
        if controls::level_tab(ui, job, Some(job) == active) {
            choice = Some(job);
        }
        x += width + TAB_GAP;
    }
    let hidden = &jobs[shown..];
    if !hidden.is_empty() {
        ui.set_cursor_pos([x, 1.0]);
        if let Some(_menu) = controls::level_overflow(ui, active.is_some_and(|a| hidden.contains(&a))) {
            for &job in hidden {
                theme::type_glyph::lead(ui, theme::type_glyph::level_tab(job));
                if ui
                    .selectable_config(format!("{}###level-tab-{}", job.label(), job.label()))
                    .selected(Some(job) == active)
                    .build()
                {
                    choice = Some(job);
                }
            }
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
        // A block-out brush or a plan mark takes the column while picked.
        let mut contextual = matches!(bench_of(app), Bench::Link(l)
            if matches!(&l.address, Address::Other { kind, .. } if kind != "place"));
        let height = theme::control_h() + 3.0;
        let (head, body) = r.cut_top(height);
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        {
            let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
            let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
            let active = (!contextual).then_some(tab);
            let choice = pinned(ui.window("##level-tabs"), head, flags)
                .build(|| {
                    let _popups = theme::popup_padding(ui);
                    tabs(ui, active)
                })
                .flatten();
            if let Some(job) = choice {
                app.choose_level_tab(job);
                tab = job;
                contextual = false;
            }
        }
        if contextual {
            self.bench(ui, app, gpu, body, actions);
            return;
        }
        // The Map tags list's outlines in the viewport go with the list.
        if tab != LevelTab::Tags {
            self.sidebar_tags.release(app);
        }
        match tab {
            LevelTab::Outliner => self.scenario_window(ui, app, gpu, body, actions),
            LevelTab::Tags => {
                let window = pinned(ui.window("Map tags###level-map-tags"), body, WindowFlags::empty());
                window.build(|| self.map_tags_tool(ui, app));
            }
            LevelTab::Environment => {
                let run = self.play.run_label();
                let offered = self.play.play.engine_offered();
                let window = pinned(ui.window(&self.keys.light), body, WindowFlags::empty());
                let light = &mut self.light;
                let asked = window.build(|| super::super::light::draw(ui, app, light, run, offered)).flatten();
                if let Some(super::super::light::Request::Start) = asked {
                    self.play.start_from_light(app);
                }
            }
            LevelTab::Geometry => {
                let window = pinned(ui.window("Geometry###level-geometry"), body, WindowFlags::empty());
                window.build(|| self.level_bsp(ui, app, gpu, actions));
            }
            LevelTab::Encounters => {
                let window = pinned(ui.window("Encounters###level-encounters"), body, WindowFlags::empty());
                window.build(|| self.level_encounters(ui, app, actions));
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
    fn the_strip_reserves_overflow_only_when_it_is_needed() {
        let widths = [30.0, 28.0, 40.0];
        assert_eq!(inline_count(&widths, 102.0, 18.0), 3);
        assert_eq!(inline_count(&widths, 101.0, 18.0), 2);
        assert_eq!(inline_count(&widths, 80.0, 18.0), 2);
        assert_eq!(inline_count(&widths, 79.0, 18.0), 1);
        assert_eq!(inline_count(&widths, 49.0, 18.0), 0);
    }
}
