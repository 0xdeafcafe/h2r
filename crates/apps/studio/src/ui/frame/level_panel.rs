//! The level document's job tabs and the editor under them.
use super::*;
use crate::app::level_tab::LevelTab;

pub(super) fn visible(app: &App) -> bool {
    if repository(app) || app.level_tab().is_none() {
        return false;
    }
    match bench_of(app) {
        Bench::Level => true,
        Bench::Link(link) => {
            scenario_head(&link)
                || matches!(&link.address, Address::Other { kind, .. } if kind == "place" || kind == "brush" || kind == crate::app::plan_marks::KIND)
        }
        _ => false,
    }
}

pub(super) const DEFAULT_WIDTH: f32 = 440.0;
const TAB_GAP: f32 = 2.0;
const PAD: f32 = 6.0;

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

fn tabs(ui: &Ui, active: LevelTab) -> Option<LevelTab> {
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
        if controls::level_tab(ui, job, job == active) {
            choice = Some(job);
        }
        x += width + TAB_GAP;
    }
    let hidden = &jobs[shown..];
    if !hidden.is_empty() {
        ui.set_cursor_pos([x, 1.0]);
        if let Some(_menu) = controls::level_overflow(ui, hidden.contains(&active)) {
            for &job in hidden {
                theme::type_glyph::lead(ui, theme::type_glyph::level_tab(job));
                if ui
                    .selectable_config(format!("{}###level-tab-{}", job.label(), job.label()))
                    .selected(job == active)
                    .build()
                {
                    choice = Some(job);
                }
            }
        }
    }
    choice
}

/// Scenario and placement lenses share the picker inside the Scenario editor.
fn scenario_view(ui: &Ui, app: &mut App, bench: &Bench) -> Option<bool> {
    let views: Vec<_> = match bench {
        Bench::Link(link)
            if scenario_head(link)
                || matches!(&link.address, Address::Other { kind, .. } if kind == "place") =>
        {
            lenses(&link.address)
                .into_iter()
                .filter(|&(id, _)| id != "cinematics")
                .map(|(id, label)| (label, Some(id), id == link.lens.as_str()))
                .collect()
        }
        _ => LEVEL_LENSES
            .iter()
            .enumerate()
            .filter(|&(_, label)| *label != "Cinematics")
            .map(|(index, &label)| (label, None, index == app.frame.level_lens))
            .collect(),
    };
    let current = views
        .iter()
        .find(|view| view.2)
        .map_or("Overview", |view| view.0);
    let _menu = controls::menu(
        ui,
        current,
        "scenario-view",
        "Choose a Scenario editor view",
    )?;
    for (label, lens, selected) in views {
        if ui
            .selectable_config(format!("{label}###scenario-view-option-{label}"))
            .selected(selected)
            .build()
        {
            if let Some(lens) = lens {
                if let Some(i) = app.frame.chain.cursor {
                    app.frame.chain.links[i].lens = lens.into();
                }
                return Some(lens != "primary");
            }
            app.frame.chain.restore(None);
            app.frame.level_lens = LEVEL_LENSES
                .iter()
                .position(|&view| view == label)
                .unwrap_or(0);
            return Some(app.frame.level_lens != 0);
        }
    }
    None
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
        let mut tab = app.level_tab().unwrap_or_default();
        let bench = bench_of(app);
        let contextual = matches!(&bench, Bench::Link(l) if l.lens != "primary"
            || matches!(&l.address, Address::Other { kind, .. } if kind != "place"));
        let auxiliary = matches!(bench, Bench::Level) && app.frame.level_lens != 0;
        let mut show_context = contextual || auxiliary;
        let height = theme::control_h() + 3.0;
        let (head, mut body) = r.cut_top(height);
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        {
            let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
            let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
            let active = if show_context {
                LevelTab::Scenario
            } else {
                tab
            };
            let choice = pinned(ui.window("##level-tabs"), head, flags)
                .build(|| tabs(ui, active))
                .flatten();
            if let Some(job) = choice {
                app.choose_level_tab(job);
                tab = job;
                show_context = false;
            }
            if tab == LevelTab::Scenario || show_context {
                let (picker, rest) = body.cut_top(height);
                body = rest;
                let bench = bench_of(app);
                if let Some(context) = pinned(ui.window("##scenario-view"), picker, flags)
                    .build(|| {
                        ui.set_cursor_pos([PAD, 1.0]);
                        scenario_view(ui, app, &bench)
                    })
                    .flatten()
                {
                    if !context {
                        app.choose_level_tab(LevelTab::Scenario);
                    }
                    tab = LevelTab::Scenario;
                    show_context = context;
                }
            }
        }
        if show_context {
            match bench_of(app) {
                Bench::Link(l)
                    if scenario_head(&l)
                        || matches!(&l.address, Address::Other { kind, .. } if kind == "place") =>
                {
                    self.link_body(ui, app, gpu, &l, body, actions)
                }
                Bench::Level => self.bench_body(ui, app, gpu, &Bench::Level, body, actions),
                _ => self.bench(ui, app, gpu, body, actions),
            }
            return;
        }
        if tab == LevelTab::Scenario {
            self.scenario_window(ui, app, gpu, body, actions);
            return;
        }
        let window = format!("{}###level-editor-{}", tab.label(), tab.label());
        pinned(ui.window(&window), body, WindowFlags::empty()).build(|| match tab {
            LevelTab::Scenario => unreachable!(),
            LevelTab::Cinematics => self.level_cinematics(ui, app, actions),
            LevelTab::Animations => self.level_animations(ui, app, gpu, actions),
            LevelTab::Hud => self.level_hud(ui, app, gpu, actions),
            LevelTab::GameTypes => self.level_game_types(ui, app, actions),
            LevelTab::Bitmaps => self.level_bitmaps(ui, app, gpu, actions),
            LevelTab::Models => self.level_models(ui, app, gpu, actions),
            LevelTab::Bsp => self.level_bsp(ui, app, gpu, actions),
        });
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
