//! A sound's signed peak band, shared by the editor and its previews.

use dear_imgui_rs::Ui;

use crate::theme;

/// The editor gives quiet columns to the centre line. Previews keep a
/// one-point column so an almost silent take still has a visible line.
#[derive(Clone, Copy)]
pub(crate) enum Band {
    Editor,
    Preview,
}

impl Band {
    /// Reserve a passive waveform at the cursor.
    pub(crate) fn show(self, ui: &Ui, peaks: &[[i16; 2]], size: [f32; 2]) {
        let origin = ui.cursor_screen_pos();
        ui.dummy(size);
        self.paint(ui, peaks, origin, size, 1.0);
    }

    /// Paint over a reserved band or an existing hit target.
    pub(crate) fn paint(self, ui: &Ui, peaks: &[[i16; 2]], origin: [f32; 2], [width, height]: [f32; 2], alpha: f32) {
        let dl = ui.get_window_draw_list();
        let background = match self {
            Self::Editor => theme::BG,
            Self::Preview => theme::WELL,
        };
        let right = origin[0] + width;
        dl.add_rect(origin, [right, origin[1] + height], theme::faded(background, alpha))
            .rounding(theme::CONTAINER_R)
            .filled(true)
            .build();

        let mid = origin[1] + height * 0.5;
        let rule_y = mid.round() + 0.5;
        dl.add_line([origin[0], rule_y], [right, rule_y], theme::faded(theme::RULE, alpha)).build();

        let step = width / peaks.len().max(1) as f32;
        let ink = theme::faded(theme::DIM, alpha);
        for (i, &[low, high]) in peaks.iter().enumerate() {
            let x = origin[0] + i as f32 * step;
            let top = mid - f32::from(high) / 32768.0 * height * 0.5;
            let bottom = mid - f32::from(low) / 32768.0 * height * 0.5;
            let bottom = match self {
                Self::Editor if bottom - top < 2.0 => continue,
                Self::Editor => bottom,
                Self::Preview => bottom.max(top + 1.0),
            };
            dl.add_rect([x, top], [x + step, bottom], ink).filled(true).build();
        }
    }

    /// The hover preview's face when a sound could not be read.
    pub(crate) fn unavailable(ui: &Ui, a: [f32; 2], b: [f32; 2], alpha: f32, why: &str) {
        let dl = ui.get_window_draw_list();
        dl.add_rect(a, b, theme::faded(theme::WELL, alpha))
            .rounding(theme::CONTAINER_R)
            .filled(true)
            .build();
        let y = ((a[1] + b[1] - ui.text_line_height()) * 0.5).round();
        let words = theme::fit(ui, why, b[0] - a[0] - 16.0);
        dl.add_text([a[0] + 8.0, y], theme::faded(theme::DIM, alpha), words);
    }
}

/// A selection and playhead over an editor band, given in milliseconds.
pub(crate) fn playback(
    ui: &Ui,
    origin: [f32; 2],
    [width, height]: [f32; 2],
    duration: u64,
    selection: Option<(u64, u64)>,
    playhead: Option<u64>,
) {
    if duration == 0 {
        return;
    }
    let dl = ui.get_window_draw_list();
    let x = |ms: u64| origin[0] + ms.min(duration) as f32 / duration as f32 * width;
    let foot = origin[1] + height;
    if let Some((a, b)) = selection {
        let mut fill = theme::ACCENT;
        fill[3] = 0.22;
        dl.add_rect([x(a), origin[1]], [x(b).max(x(a) + 1.0), foot], fill).filled(true).build();
    }
    if let Some(at) = playhead.map(x) {
        dl.add_rect([at, origin[1]], [at + 1.0, foot], theme::ACCENT).filled(true).build();
    }
}
