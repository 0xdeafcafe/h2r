//! The measurements and chrome for the modal frames in the drawings.

use crate::theme;
use dear_imgui_rs::sys;

use super::{size, space, t};

const FILE_BODY_TOP: f32 = 12.0;
const REPORT_TITLE: f32 = 28.0;
const CLOSE_GLYPH: f32 = 14.0;
const FILE_TITLE_TOP: [f32; 4] = theme::rgb(55, 55, 59);
const REPORT_TITLE_BOTTOM: [f32; 4] = theme::rgb(50, 50, 54);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Frame {
    Standard,
    New,
    Open,
    Preview,
    Report,
}

impl Frame {
    pub(super) fn width(self) -> f32 {
        match self {
            Self::Standard => size::modal_width(),
            Self::New => size::dialog_creation(),
            Self::Open | Self::Preview => size::dialog_wide(),
            Self::Report => size::dialog_report(),
        }
    }

    pub(super) fn title_height(self) -> f32 {
        if self == Self::Report {
            REPORT_TITLE
        } else {
            size::dialog_title()
        }
    }

    pub(super) fn title_fill(self) -> [[f32; 4]; 2] {
        match self {
            Self::New | Self::Open => [file_title_top(), t::WINDOW],
            Self::Report => [file_title_top(), report_title_bottom()],
            _ => [t::DIALOG_HEAD, t::WINDOW],
        }
    }

    pub(super) fn border(self) -> [f32; 4] {
        match self {
            Self::New | Self::Open => t::BUTTON_LINE,
            Self::Report => t::LINE,
            _ => t::DIALOG_LINE,
        }
    }

    pub(super) fn close_inset(self) -> f32 {
        if self.uses_large_buttons() {
            space::edge()
        } else {
            space::icon()
        }
    }

    pub(super) fn close_glyph(self) -> f32 {
        if self.uses_large_buttons() {
            size::ICON
        } else {
            CLOSE_GLYPH
        }
    }

    pub(super) fn footer_height(self) -> f32 {
        size::dialog_footer()
            + if self == Self::Report {
                size::dialog_border()
            } else {
                0.0
            }
    }

    pub(super) fn footer_fill(self) -> [[f32; 4]; 2] {
        match self {
            Self::New | Self::Open => [t::PANE, t::DIALOG_RULE],
            Self::Report => [t::PANE, t::LINE],
            _ => [t::DIALOG_FOOT, t::DIALOG_RULE],
        }
    }

    pub(super) fn uses_large_buttons(self) -> bool {
        matches!(self, Self::New | Self::Open | Self::Report)
    }

    pub(super) fn footer_button(self) -> [f32; 2] {
        if self.uses_large_buttons() {
            [size::DIALOG_BUTTON[0], size::dialog_button_height()]
        } else {
            [size::dialog_min_button(), size::dialog_control()]
        }
    }

    pub(super) fn body_top(self) -> f32 {
        match self {
            Self::New | Self::Open | Self::Report => FILE_BODY_TOP,
            Self::Preview => space::icon(),
            Self::Standard => space::edge(),
        }
    }

    pub(super) fn shadow(self, at: [f32; 2], end: [f32; 2]) {
        let dl = theme::paint();
        // The modal's own list puts the shadow over its scrim and below
        // any child menus. It must extend outside the window's item clip.
        // SAFETY: this is the current popup's draw list on the UI thread.
        unsafe { sys::ImDrawList_PushClipRectFullScreen(dl.0) };
        match self {
            Self::New | Self::Open => shadow_layer(&dl, at, end, 12.0, 40.0, 0.42),
            Self::Report => shadow_layer(&dl, at, end, 8.0, 32.0, 0.42),
            _ => {
                shadow_layer(&dl, at, end, 14.0, 40.0, 0.42);
                shadow_layer(&dl, at, end, 2.0, 8.0, 0.31);
            }
        }
        // SAFETY: balances the clip pushed on the same list above.
        unsafe { sys::ImDrawList_PopClipRect(dl.0) };
    }
}

fn file_title_top() -> [f32; 4] {
    if theme::is_light() {
        theme::rgb(250, 250, 252)
    } else {
        FILE_TITLE_TOP
    }
}

fn report_title_bottom() -> [f32; 4] {
    if theme::is_light() {
        theme::rgb(245, 245, 248)
    } else {
        REPORT_TITLE_BOTTOM
    }
}

/// Draw the four sides and corners outside the frame so the shadow never
/// covers the body's child windows or its controls.
fn shadow_layer(
    dl: &theme::Paint,
    [x, y]: [f32; 2],
    [r, b]: [f32; 2],
    down: f32,
    blur: f32,
    alpha: f32,
) {
    let radius = blur * 0.5;
    let left = x - radius;
    let right = r + radius;
    let top = y - radius + down;
    let bottom = b + radius + down;
    let clear = theme::black(0.0);
    let near = theme::black(alpha);
    let upper = theme::black(alpha * (1.0 - down / radius));
    dl.add_gradient([x, top], [r, y], [clear, clear, upper, upper]);
    dl.add_gradient([x, b], [r, bottom], [near, near, clear, clear]);
    dl.add_gradient([left, y], [x, b], [clear, upper, near, clear]);
    dl.add_gradient([r, y], [right, b], [upper, clear, clear, near]);
    dl.add_gradient([left, top], [x, y], [clear, clear, upper, clear]);
    dl.add_gradient([r, top], [right, y], [clear, clear, clear, upper]);
    dl.add_gradient([left, b], [x, bottom], [clear, near, clear, clear]);
    dl.add_gradient([r, b], [right, bottom], [near, clear, clear, clear]);
}
