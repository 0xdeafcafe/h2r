//! The device list at the page's left: each device a two-line row with
//! its small portrait, its name, whether it is connected, what is on it
//! and the step to take next. The selection drives the flow beside it.
//! Rows keep the ids `{label}###device-target-{i}` at every width.
//!
//! ```text
//!  Devices                         [Refresh]
//!  ───────────────────────────────────────────
//!   Apple
//! ▌[▭] iPhone & iPad            ● Install
//!      Pocket · connected · Built 2 h ago
//!  [▭] Apple TV                   Build
//!      Not found · Not built
//! ```
use dear_imgui_rs::Ui;

use super::{LABELS, PLATFORMS, Panel, art};
use crate::app::App;
use crate::device_build::Target;
use crate::theme::{self, DeviceMark, Fonts};
use crate::ui::controls::{self, drawer};

/// The vendors the rows are grouped under, with their marks.
const VENDORS: [(&str, DeviceMark, &str, &[usize]); 3] = [
    ("Apple", DeviceMark::Apple, "Apple Inc.", &[0, 1]),
    ("Meta Quest", DeviceMark::Meta, "Meta Platforms, Inc.", &[2, 3]),
    ("Xbox", DeviceMark::Xbox, "Microsoft Corporation", &[4]),
];

/// The portrait's box at a row's left.
const ART: [f32; 2] = [38.0, 26.0];

impl Panel {
    /// The list; the index of a row clicked. True in the second place when
    /// Refresh was pressed.
    pub(super) fn rail(&mut self, ui: &Ui, app: &App, fonts: &Fonts) -> (Option<usize>, bool) {
        let scanning = app.device_build.scan.scanning();
        let mut head = drawer::head(ui, "Devices", None);
        let refresh = head
            .actions(&[drawer::Act::button("Refresh", "device-refresh", theme::ButtonKind::Ghost)
                .off(scanning.then_some("Looking for devices"))
                .tip("Look again for paired devices, consoles and game content")])
            .is_some();
        head.end();
        let mut pick = None;
        for (vendor, mark, owner, rows) in VENDORS {
            vendor_head(ui, fonts, vendor, mark, owner);
            for &i in rows {
                if self.rail_row(ui, app, fonts, i) {
                    pick = Some(i);
                }
            }
        }
        if scanning {
            ui.dummy([0.0, 4.0]);
            controls::readout(ui, "Looking for devices…", None);
        }
        (pick, refresh)
    }

    fn rail_row(&self, ui: &Ui, app: &App, fonts: &Fonts, i: usize) -> bool {
        let target = PLATFORMS[i];
        let line = theme::row_h();
        let h = (line * 1.75).round();
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0].max(1.0);
        let label = format!("{}###device-target-{i}", LABELS[i]);
        let (clicked, hovered, held) = {
            let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([theme::space().item_spacing[0], 0.0]));
            theme::press_box(ui, &label, [w, h])
        };
        let selected = i == self.platform;
        let dl = theme::paint();
        let fill = match (selected, hovered, held) {
            (_, _, true) => Some(if selected { theme::SELECT_PRESS } else { theme::PRESS }),
            (true, true, _) => Some(theme::SELECT_HOVER),
            (true, false, _) => Some(theme::SELECT),
            (false, true, _) => Some(theme::HOVER),
            _ => None,
        };
        if let Some(fill) = fill {
            dl.add_rect([x, y], [x + w, y + h], fill).filled(true).build();
        }
        if selected {
            dl.add_rect([x, y], [x + 2.0, y + h], theme::ACCENT).filled(true).build();
        }
        let inset = controls::row_inset();
        art::draw(ui, target, [x + inset + ART[0] * 0.5, y + h * 0.5], ART, selected);
        let left = x + inset + ART[0] + drawer::GAP * 1.5;
        let right = x + w - inset;
        let state = self.device_state(app, target);
        // The next step at the right of the name line, the accent while it
        // can be taken.
        let next_w = if state.next.is_empty() {
            0.0
        } else {
            let _caption = ui.push_font(fonts.caption);
            let nw = ui.calc_text_size(&state.next)[0];
            let ink = if state.blocked { theme::FAINT } else { theme::ACCENT };
            dl.add_text([right - nw, y + 7.0], ink, &state.next);
            nw + drawer::GAP
        };
        // The connection dot before the next step.
        let dot = [right - next_w - 4.0, (y + 7.0 + ui.text_line_height() * 0.5).round()];
        if state.link.ready && state.link.tone != theme::DIM {
            dl.add_circle(dot, 3.5, state.link.tone).filled(true).build();
        } else {
            dl.add_circle(dot, 3.5, theme::FAINT).filled(false).build();
        }
        {
            let _medium = theme::push_medium(ui);
            let name = theme::fit(ui, LABELS[i], (dot[0] - 8.0 - left).max(1.0));
            dl.add_text([left, y + 6.0], theme::TEXT, &name);
        }
        let detail = format!("{} · {}", state.link.words, state.on_it);
        {
            let _caption = ui.push_font(fonts.caption);
            let shown = theme::fit(ui, &detail, (right - left).max(1.0));
            dl.add_text([left, y + line - 2.0], theme::DIM, &shown);
        }
        if self.running(app, target) {
            drawer::bar(ui, [x, y + h - 2.0], [x + w, y + h], None);
        }
        if hovered {
            ui.set_item_tooltip(format!("{}\n{}\nNext: {}", LABELS[i], detail, if state.next.is_empty() { "nothing to do" } else { state.next.as_str() }));
        }
        theme::nav_ring(ui);
        clicked
    }
}

/// A vendor's head over its rows: the mark, faint, and the name. The mark's
/// tooltip credits its owner (THIRD_PARTIES.md, "Studio device marks").
fn vendor_head(ui: &Ui, fonts: &Fonts, vendor: &str, mark: DeviceMark, owner: &str) {
    let h = theme::row_h();
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    ui.dummy([w, h]);
    let inset = controls::row_inset();
    let mark_at = [x + inset, y + (h - 18.0) * 0.5];
    mark.draw(ui, fonts, mark_at);
    let _caption = ui.push_font(fonts.caption);
    let ty = (y + (h - ui.text_line_height()) * 0.5).round();
    theme::paint().add_text([x + inset + 24.0, ty], theme::DIM, vendor);
    if ui.is_mouse_hovering_rect(mark_at, [mark_at[0] + 20.0, mark_at[1] + 20.0]) {
        ui.tooltip_text(format!("{owner} trademark · Simple Icons · No endorsement implied"));
    }
}

impl Panel {
    /// Whether the device job runs on `target` now.
    pub(super) fn running(&self, app: &App, target: Target) -> bool {
        app.device_build.busy() && app.device_build.target == target
    }
}
