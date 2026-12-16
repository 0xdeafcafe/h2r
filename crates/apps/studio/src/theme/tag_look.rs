//! Temporary alternatives for the Tag data form. The switch is read once.
//! Only the form enters this scope, leaving shared controls elsewhere alone.
use std::cell::Cell;
use std::sync::LazyLock;

use dear_imgui_rs::{StyleColor, StyleVar, Ui};

use super::{Density, Space};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Cards,
    Flat,
    Lined,
    Dense,
}

static LOOK: LazyLock<Look> = LazyLock::new(|| match std::env::var("H2_TAG_LOOK").as_deref() {
    Ok("flat") => Look::Flat,
    Ok("lined") => Look::Lined,
    Ok("dense") => Look::Dense,
    _ => Look::Cards,
});

thread_local! {
    static ACTIVE: Cell<Look> = const { Cell::new(Look::Cards) };
    static SELECTED: Cell<bool> = const { Cell::new(false) };
    #[cfg(test)]
    static OVERRIDE: Cell<Option<Look>> = const { Cell::new(None) };
}

pub(crate) fn requested() -> Look {
    #[cfg(test)]
    if let Some(look) = OVERRIDE.get() {
        return look;
    }
    *LOOK
}

/// Capture several looks on one UI thread without changing the environment.
#[cfg(test)]
pub(crate) fn preview(look: Look) -> impl Drop {
    struct Restore(Option<Look>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.set(self.0);
        }
    }
    Restore(OVERRIDE.replace(Some(look)))
}

pub(crate) fn enter() -> impl Drop {
    struct Restore(Look);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.set(self.0);
        }
    }
    Restore(ACTIVE.replace(requested()))
}

pub(crate) fn active() -> Look {
    ACTIVE.get()
}

/// An open list draws its own rows inside the parent row.
pub(crate) fn row(selected: bool) -> impl Drop {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SELECTED.set(self.0);
        }
    }
    Restore(SELECTED.replace(selected))
}

impl Look {
    pub(crate) fn space(self) -> Space {
        let mut sp = Density::Form.space();
        if self != Self::Cards {
            sp.item_spacing[1] = 2.0;
        }
        if self == Self::Dense {
            sp.control_h = 20.0;
            sp.row_h = sp.control_h;
            sp.frame_padding[1] = (sp.control_h - super::FONT_SIZE) * 0.5;
        }
        sp
    }

    pub(crate) fn radius(self) -> f32 {
        match self {
            Self::Cards => super::CONTROL_R,
            Self::Flat | Self::Lined => 2.0,
            Self::Dense => 0.0,
        }
    }

    pub(crate) fn unset(self) -> [f32; 4] {
        if self == Self::Cards { super::FAINT } else { super::DIM }
    }

    /// Preview well fill and stroke. Cards keep the standard control renderer.
    fn well(self, hot: bool) -> Option<([f32; 4], [f32; 4])> {
        match self {
            Self::Flat if hot => Some((super::RAISED, super::CONTROL_BORDER)),
            Self::Lined => Some((super::CANVAS, if hot { super::LINE_STRONG } else { super::LINE })),
            _ => None,
        }
    }
}

/// A choice or reference, using the same well as a native text input.
pub(super) fn button(dl: &super::Paint, a: [f32; 2], b: [f32; 2], hot: bool) {
    let look = active();
    if let Some((fill, line)) = look.well(hot || SELECTED.get()) {
        dl.add_rect(a, b, super::ink(fill)).rounding(look.radius()).filled(true).build();
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], super::ink(line))
            .rounding(look.radius())
            .build();
    }
}

/// Style just the input so the row's popup and neighbouring commands
/// retain their normal frames. A number's scrub target covers its input.
pub(crate) fn input<T>(ui: &Ui, id: &str, draw: impl FnOnce() -> T) -> T {
    let look = active();
    if look == Look::Cards {
        return draw();
    }
    let [x, y] = ui.cursor_screen_pos();
    let end = [x + ui.calc_item_width(), y + super::control_h()];
    // SAFETY: reads the active widget in this UI thread's current frame.
    let editing = unsafe { dear_imgui_rs::sys::igGetActiveID() } == ui.get_id(id).raw();
    let hot = SELECTED.get() || editing || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, y], end));
    let well = look.well(hot);
    let (fill, line) = well.unwrap_or((super::FLAT_BUTTON, super::FLAT_BUTTON));
    let _round = ui.push_style_var(StyleVar::FrameRounding(look.radius()));
    let _border = ui.push_style_var(StyleVar::FrameBorderSize(if well.is_some() { 1.0 } else { 0.0 }));
    let _edge = ui.push_style_color(StyleColor::Border, line);
    let _shadow = ui.push_style_color(StyleColor::BorderShadow, super::FLAT_BUTTON);
    let _rest = ui.push_style_color(StyleColor::FrameBg, fill);
    let _hover = ui.push_style_color(StyleColor::FrameBgHovered, fill);
    let _active = ui.push_style_color(StyleColor::FrameBgActive, fill);
    draw()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(look: Look) -> (f32, f32, f32) {
        let s = look.space();
        (s.control_h, s.control_h + s.item_spacing[1], look.radius())
    }

    #[test]
    fn preview_only_changes_the_form_and_restores_the_configured_look() {
        let configured = requested();
        {
            let _preview = preview(Look::Dense);
            assert_eq!(requested(), Look::Dense);
            assert_eq!(active(), Look::Cards);
            {
                let _form = enter();
                assert_eq!(active(), Look::Dense);
            }
            assert_eq!(active(), Look::Cards);
        }
        assert_eq!(requested(), configured);
        assert_eq!(Look::Cards.space(), Density::Form.space());
    }

    #[test]
    fn flat_pitch_and_corners() {
        assert_eq!(metrics(Look::Flat), (24.0, 26.0, 2.0));
        assert_eq!(Look::Flat.well(false), None);
        assert_eq!(Look::Flat.well(true), Some((super::super::RAISED, super::super::CONTROL_BORDER)));
    }

    #[test]
    fn lined_pitch_and_corners() {
        assert_eq!(metrics(Look::Lined), (24.0, 26.0, 2.0));
        assert_eq!(Look::Lined.well(false), Some((super::super::CANVAS, super::super::LINE)));
    }

    #[test]
    fn dense_pitch_and_corners() {
        assert_eq!(metrics(Look::Dense), (20.0, 22.0, 0.0));
        assert_eq!(Look::Dense.well(false), None);
        assert_eq!(Look::Dense.well(true), None);
    }
}
