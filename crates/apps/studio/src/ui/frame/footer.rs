//! One row for drawer navigation and status. Every item owns a complete
//! hit box. No preceding ImGui line can change another item's baseline.
use super::{Drawer, Rect, Studio, controls, pinned};
use crate::app::App;
use crate::theme::{self, icon};
use dear_imgui_rs::{StyleColor, StyleVar, Ui, WindowFlags};

const PAD: f32 = 9.0;
const GAP: f32 = 6.0;
const BETWEEN: f32 = 3.0;
const ICON: f32 = 16.0;
const H: f32 = theme::CONTROL_H;

struct Tab {
    drawer: Drawer,
    glyph: &'static str,
    count: String,
    tone: [f32; 4],
}

impl Tab {
    fn all(app: &mut App) -> [Self; Drawer::ALL.len()] {
        use crate::api::checks::Severity;
        let count = |n: usize| if n == 0 { String::new() } else { n.to_string() };
        let (problems, worst) = app.problems.badge();
        let severity = match worst {
            Severity::Error => theme::ERROR,
            Severity::Warning => theme::WARN,
            Severity::Note => theme::DIM,
        };
        let progress = app
            .content_progress()
            .filter(|p| p.finished.is_none())
            .map(|p| {
                match (p.done * 100).checked_div(p.total) {
                    Some(share) => format!("{}%", share.min(100)),
                    None => "…".into(),
                }
            });
        [
            Self {
                drawer: Drawer::Console,
                glyph: icon::TERMINAL,
                count: String::new(),
                tone: theme::DIM,
            },
            Self {
                drawer: Drawer::Problems,
                glyph: icon::ALERT,
                count: count(problems),
                tone: severity,
            },
            Self {
                drawer: Drawer::Jobs,
                glyph: icon::LOG,
                count: count(app.jobs.running_count()),
                tone: theme::ACCENT,
            },
            Self {
                drawer: Drawer::Patches,
                glyph: icon::LAYERS,
                count: count(app.patch_view().rows.len()),
                tone: theme::ACCENT,
            },
            Self {
                drawer: Drawer::Imports,
                glyph: icon::PACKAGE,
                count: progress.unwrap_or_default(),
                tone: theme::ACCENT,
            },
            Self {
                drawer: Drawer::Review,
                glyph: icon::CHECK,
                count: count(app.reviews.count(crate::app::review::State::Pending)),
                tone: theme::ACCENT,
            },
        ]
    }

    fn width(&self, ui: &Ui) -> f32 {
        let badge = if self.count.is_empty() {
            0.0
        } else {
            GAP + theme::caption_width(ui, &self.count) + 2.0 * theme::BADGE_PAD
        };
        2.0 * PAD + ICON + GAP + ui.calc_text_size(self.drawer.label())[0] + badge
    }

    fn draw(&self, ui: &Ui, cell: Cell, active: bool, compact: bool) -> bool {
        let label = self.drawer.label();
        let id = format!("{label}###drawer-{}", self.drawer.id());
        let (clicked, hover, held) = cell.hit(ui, &id);
        controls::record(controls::Kind::Tab, &id);
        let text = theme::tab_face(ui, active, hover, held);
        let colour = if active { theme::ACCENT } else { text };
        let dl = theme::paint();
        let glyph_x = if compact {
            cell.x + cell.w * 0.5
        } else {
            cell.x + PAD + ICON * 0.5
        };
        let y = cell.text_y(ui.text_line_height());
        dl.add_text(
            [
                (glyph_x - ui.calc_text_size(self.glyph)[0] * 0.5).round(),
                y,
            ],
            colour,
            self.glyph,
        );
        if compact {
            if !self.count.is_empty() {
                dl.add_circle([cell.x + cell.w - 4.0, cell.cy - 7.0], 2.5, self.tone)
                    .build();
            }
        } else {
            let x = cell.x + PAD + ICON + GAP;
            dl.add_text([x, y], if active { theme::TEXT } else { colour }, label);
            if !self.count.is_empty() {
                theme::pill_at(
                    ui,
                    [
                        x + ui.calc_text_size(label)[0] + GAP,
                        cell.cy - theme::pill_h() * 0.5,
                    ],
                    self.tone,
                    &self.count,
                );
            }
        }
        theme::nav_ring(ui);
        if hover && compact {
            ui.set_item_tooltip(format!("{label} {}", self.count));
        }
        clicked
    }
}

#[derive(Clone, Copy)]
struct Cell {
    x: f32,
    cy: f32,
    w: f32,
}

impl Cell {
    fn min(self) -> [f32; 2] {
        [self.x, self.cy - H * 0.5]
    }
    fn max(self) -> [f32; 2] {
        [self.x + self.w, self.cy + H * 0.5]
    }
    fn text_y(self, h: f32) -> f32 {
        (self.cy - h * 0.5).round()
    }
    fn hit(self, ui: &Ui, label: &str) -> (bool, bool, bool) {
        ui.set_cursor_screen_pos(self.min());
        theme::press_box(ui, label, [self.w, H])
    }
}

struct Layout<const N: usize> {
    tabs: [Cell; N],
    compact: bool,
    status: Cell,
}

fn layout<const N: usize>(row: Rect, widths: [f32; N], has_status: bool) -> Layout<N> {
    let cy = row.pos[1] + row.size[1] * 0.5;
    let mut x = row.pos[0] + theme::BAR_PAD_X;
    let right = row.pos[0] + row.size[0] - theme::BAR_PAD_X;
    let room = right - x;
    let reserve = if has_status { 100.0 } else { 0.0 };
    let gaps = BETWEEN * (widths.len() - 1) as f32;
    let compact = widths.iter().sum::<f32>() + gaps + reserve > room;
    let small = ((room - gaps - if has_status { 44.0 } else { 0.0 }) / widths.len() as f32)
        .floor()
        .clamp(1.0, 34.0);
    let tabs = widths.map(|width| {
        let w = if compact { small } else { width };
        let cell = Cell { x, cy, w };
        x += w + BETWEEN;
        cell
    });
    x += GAP;
    Layout {
        tabs,
        compact,
        status: Cell {
            x,
            cy,
            w: (right - x).max(0.0),
        },
    }
}

impl Studio {
    pub(super) fn footer(&mut self, ui: &Ui, app: &mut App, row: Rect) {
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        pinned(ui.window("##drawer-row"), row, flags).build(|| {
            let _popups = theme::popup_padding(ui);
            let opening = app.loading().filter(|p| p.show_notice());
            if app.frame.home {
                let cell = Cell {
                    x: row.pos[0] + theme::BAR_PAD_X,
                    cy: row.pos[1] + row.size[1] * 0.5,
                    w: row.size[0] - 2.0 * theme::BAR_PAD_X,
                };
                if let Some(progress) = opening && opening_status(ui, cell, &progress.step_text()) {
                    app.cancel_load();
                }
                return;
            }
            let tabs = Tab::all(app);
            let (alert, note) = match (app.workspace.progress(), app.status_bar()) {
                (Some((frac, line)), _) => (false, format!("{line}  {:.0}%", frac * 100.0)),
                (_, Some(editor_core::Status::Error(s))) => (true, s.clone()),
                (_, Some(editor_core::Status::Info(s))) => (false, s.clone()),
                _ => (false, self.hint.clone().unwrap_or_default()),
            };
            let bounds = layout(
                row,
                tabs.each_ref().map(|t| t.width(ui)),
                opening.is_some() || !note.is_empty(),
            );
            for (tab, cell) in tabs.iter().zip(bounds.tabs) {
                let active = app.frame.drawer == Some(tab.drawer);
                if tab.draw(ui, cell, active, bounds.compact) {
                    app.frame.drawer = (!active).then_some(tab.drawer);
                }
            }
            if let Some(progress) = opening {
                if opening_status(ui, bounds.status, &progress.step_text()) {
                    app.cancel_load();
                }
            } else if !note.is_empty() && bounds.status.w >= ICON + 2.0 * PAD {
                status(ui, app, bounds.status, alert, &note);
            }
        });
    }
}

/// Use the existing status slot on every bench. Keep the action anchored
/// at the right edge even when the step needs shortening. `step` is
/// [`crate::app::loading::Progress::step_text`]: the level, the time so far
/// and the stage a slow open waits on.
fn opening_status(ui: &Ui, cell: Cell, step: &str) -> bool {
    let h = theme::control_h();
    let cancel = theme::action_width(ui, "Cancel", theme::ButtonKind::Ghost);
    let right = cell.x + cell.w;
    let top = (cell.cy - h * 0.5).round();
    let id = "world-load-cancel";
    if cell.w < cancel + GAP + 48.0 {
        ui.set_cursor_screen_pos([right - h, top]);
        let clicked = controls::tool(ui, icon::CLOSE, id, false, false);
        ui.set_item_tooltip(format!("Cancel: {step}"));
        return clicked;
    }
    let room = cell.w - cancel - GAP;
    let label = theme::fit_middle(ui, step, room);
    let [w, _] = ui.calc_text_size(&label);
    let at = [(cell.x + room - w).round(), cell.text_y(ui.text_line_height())];
    theme::paint().add_text(at, theme::DIM, &label);
    controls::record_overlay(&label, at, [w, ui.text_line_height()]);
    ui.set_cursor_screen_pos([right - cancel, top]);
    controls::ghost(ui, "Cancel", id)
}

fn status(ui: &Ui, app: &mut App, mut cell: Cell, alert: bool, full: &str) {
    let short = crate::ui::console::short_paths(full).replace(['\n', '\r', '\t'], " ");
    let room = cell.w - 2.0 * PAD - ICON - GAP;
    // A sentence is cut at its end, never in its middle: the paths in it
    // are already short, and the whole line is the tooltip.
    let label = if room >= 30.0 {
        theme::fit(ui, &short, room)
    } else {
        String::new()
    };
    let width = 2.0 * PAD
        + ICON
        + if label.is_empty() {
            0.0
        } else {
            GAP + ui.calc_text_size(&label)[0]
        };
    cell.x += cell.w - width;
    cell.w = width;
    let (clicked, hover, held) = cell.hit(ui, "##footer-status");
    let dl = theme::paint();
    if alert || hover || held {
        let fill = if held {
            theme::PRESS
        } else if hover {
            theme::HOVER
        } else {
            theme::ERROR_SOFT
        };
        dl.add_rect(cell.min(), cell.max(), fill)
            .rounding(theme::CONTROL_R)
            .filled(true)
            .build();
    }
    let ink = if alert { theme::ERROR } else { theme::INFO };
    let x = cell.x + PAD + ICON * 0.5;
    let y = cell.cy;
    // The circle and its mark share the row centre even when font metrics change.
    dl.add_circle([x, y], 6.0, ink).filled(false).build();
    let dir = if alert { 1.0 } else { -1.0 };
    dl.add_line([x, y - 3.0 * dir], [x, y + 0.5 * dir], ink)
        .thickness(1.5)
        .build();
    dl.add_circle([x, y + 3.0 * dir], 0.85, ink).build();
    dl.add_text(
        [x + ICON * 0.5 + GAP, cell.text_y(ui.text_line_height())],
        if alert || hover {
            theme::TEXT
        } else {
            theme::DIM
        },
        &label,
    );
    theme::nav_ring(ui);
    if hover {
        ui.set_item_tooltip(format!("{full} · Open Console · Right-click to copy"));
    }
    if clicked {
        app.frame.drawer = Some(Drawer::Console);
    }
    if let Some(_menu) = ui.begin_popup_context_item() {
        if ui.menu_item("Copy message") {
            crate::ui::console::copy_text(ui, full);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_read_uses_the_footer_status_slot_even_on_a_narrow_window() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use dear_imgui_rs::Condition;
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([960.0, 480.0], 1.0) else { return };
        for width in [940.0, 240.0] {
            let row = Rect::new(0.0, 400.0, width, theme::DRAWER_ROW);
            let bounds = layout(row, [100.0; 5], true);
            for _ in 0..2 {
                h.draw(|ui| {
                    ui.window("##drawer-row")
                        .size(row.size, Condition::Always)
                        .position(row.pos, Condition::Always)
                        .flags(WindowFlags::NO_DECORATION)
                        .build(|| {
                            opening_status(ui, bounds.status, "Opening Guardian (0.8 s): bsp");
                        });
                }).unwrap();
            }
            let drawn: Vec<_> = h.overlay.iter().map(|o| o.text.as_str()).collect();
            let id = if width > 240.0 {
                assert_eq!(drawn, ["Opening Guardian (0.8 s): bsp"]);
                "Cancel###world-load-cancel".to_owned()
            } else {
                assert!(drawn.is_empty());
                format!("{}##world-load-cancel", icon::CLOSE)
            };
            let ([x0, y0, x1, y1], _) = h.scene.find(&id).unwrap();
            assert!(x0 >= bounds.status.x && x1 <= row.pos[0] + width);
            assert!(y0 >= row.pos[1] && y1 <= row.pos[1] + row.size[1]);
        }
    }

    #[test]
    fn footer_buttons_and_status_share_one_center_without_overlaps() {
        for width in [240.0, 360.0, 600.0, 960.0, 1840.0] {
            let row = Rect::new(17.0, 301.0, width, theme::DRAWER_ROW);
            let bounds = layout(row, [110.0, 165.0, 83.0, 175.0, 145.0], true);
            let mut edge = row.pos[0];
            for cell in bounds.tabs.into_iter().chain([bounds.status]) {
                assert!(cell.min()[0] >= edge);
                assert!(cell.min()[1] >= row.pos[1] + 4.0);
                assert!(cell.max()[1] <= row.pos[1] + row.size[1] - 4.0);
                for font in [11.0, 13.0, 16.0] {
                    assert!((cell.text_y(font) + font * 0.5 - bounds.status.cy).abs() <= 0.5);
                }
                edge = cell.max()[0];
            }
            assert!(edge <= row.pos[0] + width - theme::BAR_PAD_X);
            assert_eq!(bounds.compact, width < 700.0);
        }
    }
}
