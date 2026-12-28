//! The measurements and chrome for the modal frames in the drawings.

use super::{size, space, t};
use crate::ui::kit::find;

const FILE_BODY_TOP: f32 = 12.0;
const REPORT_TITLE: f32 = 28.0;
const CLOSE_GLYPH: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Frame {
    Standard,
    New,
    CardCreation,
    Open,
    Preview,
    SkyPicker,
    Report,
    Command(usize),
}

impl Frame {
    pub(super) fn width(self) -> f32 {
        match self {
            Self::Standard => size::modal_width(),
            Self::New => size::dialog_creation(),
            Self::CardCreation => 890.0,
            Self::Open | Self::Preview => size::dialog_wide(),
            Self::Report => size::dialog_report(),
            Self::SkyPicker => size::SKY_PICKER[0],
            Self::Command(_) => find::SIZE[0],
        }
    }

    pub(super) fn fixed_height(self) -> Option<f32> {
        (self == Self::SkyPicker).then_some(size::SKY_PICKER[1])
    }

    pub(super) fn command_top() -> f32 {
        size::TITLE + size::MENU_BAR + size::toolbar()
    }

    pub(super) fn title_height(self) -> f32 {
        match self {
            Self::Command(_) => 0.0,
            Self::CardCreation => 36.0,
            Self::Report | Self::SkyPicker => REPORT_TITLE,
            _ => size::dialog_title(),
        }
    }

    pub(super) fn title_fill(self) -> [[f32; 4]; 2] {
        match self {
            Self::New | Self::CardCreation | Self::Open => [t::TOP[0], t::WINDOW],
            Self::Report => [t::TOP[0], t::TOP[1]],
            Self::SkyPicker => [t::ACCENT, t::ACCENT],
            _ => [t::DIALOG_HEAD, t::WINDOW],
        }
    }

    pub(super) fn border(self) -> [f32; 4] {
        match self {
            Self::New | Self::CardCreation | Self::Open => t::BUTTON_LINE,
            Self::Report => t::LINE,
            _ => t::DIALOG_LINE,
        }
    }

    pub(super) fn close_inset(self) -> f32 {
        if self.uses_large_close() {
            space::edge()
        } else {
            space::icon()
        }
    }

    pub(super) fn close_glyph(self) -> f32 {
        if self.uses_large_close() {
            size::ICON
        } else {
            CLOSE_GLYPH
        }
    }

    pub(super) fn footer_height(self) -> f32 {
        if matches!(self, Self::Command(_)) {
            return 0.0;
        }
        size::dialog_footer()
            + if self == Self::Report {
                size::dialog_border()
            } else {
                0.0
            }
    }

    pub(super) fn footer_fill(self) -> [[f32; 4]; 2] {
        match self {
            Self::New | Self::CardCreation | Self::Open => [t::PANE, t::DIALOG_RULE],
            Self::Report => [t::PANE, t::LINE],
            _ => [t::DIALOG_FOOT, t::DIALOG_RULE],
        }
    }

    fn uses_large_close(self) -> bool {
        matches!(self, Self::New | Self::CardCreation | Self::Open | Self::Report)
    }

    pub(super) fn body_inset(self) -> f32 {
        if self == Self::SkyPicker { 0.0 } else { size::dialog_inset() }
    }

    pub(super) fn body_top(self) -> f32 {
        match self {
            Self::New | Self::Open | Self::Report => FILE_BODY_TOP,
            Self::CardCreation => space::icon(),
            Self::Preview | Self::Command(_) => space::icon(),
            Self::SkyPicker => 0.0,
            Self::Standard => space::edge(),
        }
    }

    pub(super) fn field_width(self, room: f32) -> f32 {
        if self == Self::CardCreation { room.min(size::CARD_CREATION_FIELD) } else { room }
    }
}
