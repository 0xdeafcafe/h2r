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

/// Positions in reading order. Wrap whole labels, including at the narrowest split.
fn tab_positions(widths: &[f32], room: f32, pitch: f32) -> Vec<[f32; 2]> {
    let (mut x, mut y) = (0.0, 0.0);
    widths
        .iter()
        .map(|&w| {
            if x > 0.0 && x + w > room {
                x = 0.0;
                y += pitch;
            }
            let pos = [x, y];
            x += w + 2.0;
            pos
        })
        .collect()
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
        let inspect = tab == LevelTab::Scenario || show_context;
        let pitch = theme::control_h();
        let mut widths: Vec<_> = LevelTab::ALL
            .iter()
            .map(|t| ui.calc_text_size(t.label())[0] + 2.0 * theme::space().bar_control_pad)
            .collect();
        if inspect {
            widths.push(theme::menu_button_width(ui, "Inspect", false));
        }
        let pad = 6.0;
        let positions = tab_positions(&widths, r.size[0] - 2.0 * pad, pitch);
        let height = positions.last().unwrap()[1] + pitch + 3.0;
        let (head, body) = r.cut_top(height);
        {
            let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
            let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
            pinned(ui.window("##level-tabs"), head, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE).build(|| {
                for (i, job) in LevelTab::ALL.into_iter().enumerate() {
                    let [x, y] = positions[i];
                    ui.set_cursor_pos([pad + x, y + 1.0]);
                    if controls::level_tab(ui, job.label(), job == if show_context { LevelTab::Scenario } else { tab }) {
                        app.choose_level_tab(job);
                        tab = job;
                        show_context = false;
                    }
                }
                if inspect {
                    let [x, y] = positions[LevelTab::ALL.len()];
                    ui.set_cursor_pos([pad + x, y + 1.0]);
                    if let Some(_menu) = controls::menu(ui, "Inspect", "level-inspect", "Additional views for this selection") {
                        match &bench {
                            Bench::Link(l) if scenario_head(l) || matches!(&l.address, Address::Other { kind, .. } if kind == "place") => {
                                for (lens, label) in lenses(&l.address).into_iter().filter(|(id, _)| !matches!(*id, "primary" | "cinematics")) {
                                    if ui.menu_item(label) && let Some(i) = app.frame.chain.cursor {
                                        app.frame.chain.links[i].lens = lens.into();
                                        show_context = true;
                                    }
                                }
                            }
                            _ => {
                                for (i, label) in LEVEL_LENSES.iter().enumerate().filter(|(_, l)| !matches!(**l, "Overview" | "Cinematics")) {
                                    if ui.menu_item(*label) {
                                        app.frame.chain.restore(None);
                                        app.frame.level_lens = i;
                                        show_context = true;
                                    }
                                }
                            }
                        }
                    }
                }
            });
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
