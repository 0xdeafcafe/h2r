//! The floating tool palette over the World while an editing mode runs
//! (docs/apps/studio/frame.md, "One World"): a compact vertical strip of
//! large icon buttons, the mode's name above them, an exit button with
//! "Esc" under them. One component serves every mode; a mode supplies only
//! its [`Mode`] (name and tools). The strip is dragged by its title, stays
//! inside the picture, remembers where it was left, and is not drawn when
//! no mode runs.

use dear_imgui_rs::{MouseButton, MouseCursor, Ui};

use crate::theme::{self, Face, Press};

/// A button's side, and the strip's inner padding.
const BUTTON: f32 = 40.0;
const PAD: f32 = 6.0;
/// The strip's width: a button and its padding.
pub(crate) const WIDTH: f32 = BUTTON + 2.0 * PAD;
/// The title row's height.
const TITLE: f32 = 22.0;
/// Where a fresh strip starts, from the picture's top left.
const START: [f32; 2] = [10.0, 10.0];

/// One tool of a mode.
#[derive(Clone, Debug)]
pub(crate) struct Tool {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    /// The key that picks it, shown in its tooltip ("" for none).
    pub key: &'static str,
    pub active: bool,
}

/// What a mode shows: its name and tools.
#[derive(Clone, Debug)]
pub(crate) struct Mode {
    pub name: &'static str,
    pub tools: Vec<Tool>,
}

/// What the strip answered this frame.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Answer {
    /// The pointer is over the strip: the picture takes no click.
    pub over: bool,
    /// The tool clicked.
    pub picked: Option<&'static str>,
    /// The exit button was clicked.
    pub exit: bool,
}

/// The strip's remembered place and drag.
#[derive(Default)]
pub(crate) struct Palette {
    /// Offset from the picture's top left.
    at: Option<[f32; 2]>,
    /// Where in the title the drag holds.
    grab: Option<[f32; 2]>,
}

/// The strip's height for `tools` buttons.
pub(crate) fn height(tools: usize) -> f32 {
    TITLE + PAD + tools as f32 * (BUTTON + 4.0) + 4.0 + BUTTON * 0.8 + PAD
}

/// `at` kept inside a picture of `size` for a strip of `tools` buttons.
pub(crate) fn clamp(at: [f32; 2], size: [f32; 2], tools: usize) -> [f32; 2] {
    [
        at[0].clamp(0.0, (size[0] - WIDTH).max(0.0)),
        at[1].clamp(0.0, (size[1] - height(tools)).max(0.0)),
    ]
}

fn inside(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> bool {
    p[0] >= a[0] && p[0] <= b[0] && p[1] >= a[1] && p[1] <= b[1]
}

impl Palette {
    /// The strip's offset in a picture of `size`.
    pub(crate) fn offset(&self, size: [f32; 2], tools: usize) -> [f32; 2] {
        clamp(self.at.unwrap_or(START), size, tools)
    }

    /// Draws `mode`'s strip over the picture at `origin`, `size`, and runs
    /// its mouse.
    pub(crate) fn run(&mut self, ui: &Ui, origin: [f32; 2], size: [f32; 2], mode: &Mode) -> Answer {
        let n = mode.tools.len();
        let off = self.offset(size, n);
        let a = [origin[0] + off[0], origin[1] + off[1]];
        let b = [a[0] + WIDTH, a[1] + height(n)];
        let mouse = ui.io().mouse_pos();
        let down = ui.is_mouse_down(MouseButton::Left);
        let dl = theme::paint();
        let mut answer = Answer { over: inside(mouse, a, b) || self.grab.is_some(), ..Answer::default() };
        dl.add_rect(a, b, theme::faded(theme::CANVAS, 0.94)).rounding(8.0).filled(true).build();
        dl.add_rect(a, b, theme::CONTROL_BORDER).rounding(8.0).build();

        // The title: the mode's name, and the handle to drag by.
        let title = crate::ui::controls::fit_text(ui, mode.name, WIDTH - 8.0);
        let tw = ui.calc_text_size(&title)[0];
        dl.add_text([a[0] + (WIDTH - tw) * 0.5, a[1] + 4.0], theme::TEXT, &title);
        let handle = inside(mouse, a, [b[0], a[1] + TITLE]);
        if handle {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
            if title != mode.name {
                ui.tooltip_text(mode.name);
            }
        }
        if self.grab.is_none() && handle && ui.is_mouse_clicked(MouseButton::Left) {
            self.grab = Some([mouse[0] - a[0], mouse[1] - a[1]]);
        }
        if let Some(grab) = self.grab {
            if down {
                let want = [mouse[0] - grab[0] - origin[0], mouse[1] - grab[1] - origin[1]];
                self.at = Some(clamp(want, size, n));
            } else {
                self.grab = None;
            }
        }

        // The tools, large.
        let mut y = a[1] + TITLE + PAD;
        for tool in &mode.tools {
            let (p, q) = ([a[0] + PAD, y], [a[0] + PAD + BUTTON, y + BUTTON]);
            let hovered = inside(mouse, p, q) && self.grab.is_none();
            theme::paint_face(&dl, p, q, Face::Bare, Press { selected: tool.active, hovered, held: hovered && down });
            let g = ui.calc_text_size(tool.icon);
            dl.add_text([p[0] + (BUTTON - g[0]) * 0.5, p[1] + (BUTTON - g[1]) * 0.5], theme::TEXT, tool.icon);
            if hovered {
                ui.set_mouse_cursor(Some(MouseCursor::Hand));
                if tool.key.is_empty() {
                    ui.tooltip_text(tool.label);
                } else {
                    ui.tooltip_text(format!("{} ({})", tool.label, tool.key));
                }
                if ui.is_mouse_clicked(MouseButton::Left) {
                    answer.picked = Some(tool.id);
                }
            }
            y += BUTTON + 4.0;
        }

        // The exit: the cross and Esc, plainly.
        let (p, q) = ([a[0] + PAD, y + 4.0], [a[0] + PAD + BUTTON, y + 4.0 + BUTTON * 0.8]);
        let hovered = inside(mouse, p, q) && self.grab.is_none();
        theme::paint_face(&dl, p, q, Face::Raised, Press { selected: false, hovered, held: hovered && down });
        let cross = theme::icon::CLOSE;
        let cw = ui.calc_text_size(cross)[0];
        let esc = "Esc";
        let ew = ui.calc_text_size(esc)[0];
        let line = ui.text_line_height();
        let top = p[1] + (q[1] - p[1] - 2.0 * line) * 0.5;
        dl.add_text([p[0] + (BUTTON - cw) * 0.5, top], theme::TEXT, cross);
        dl.add_text([p[0] + (BUTTON - ew) * 0.5, top + line], theme::faded(theme::TEXT, 0.7), esc);
        if hovered {
            ui.set_mouse_cursor(Some(MouseCursor::Hand));
            ui.tooltip_text("Done: leave this mode (Esc)");
            answer.exit = ui.is_mouse_clicked(MouseButton::Left);
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip stays inside the picture, however it was dragged.
    #[test]
    fn the_strip_stays_inside_the_picture() {
        let size = [800.0, 500.0];
        assert_eq!(clamp([-50.0, -50.0], size, 4), [0.0, 0.0]);
        let far = clamp([5000.0, 5000.0], size, 4);
        assert_eq!(far, [size[0] - WIDTH, size[1] - height(4)]);
        // A picture smaller than the strip pins it to the corner.
        assert_eq!(clamp([30.0, 30.0], [20.0, 20.0], 4), [0.0, 0.0]);
    }

    /// A fresh strip starts at the left, and a moved one is remembered.
    #[test]
    fn the_strip_remembers_where_it_was_left() {
        let size = [800.0, 500.0];
        let mut p = Palette::default();
        assert_eq!(p.offset(size, 3), START);
        p.at = Some([100.0, 120.0]);
        assert_eq!(p.offset(size, 3), [100.0, 120.0]);
    }
}
