//! The sizes and spacing of a surface as it draws.

use std::cell::Cell;

use dear_imgui_rs::Ui;

use crate::theme::{
    CONTROL_H, CONTROL_H_COMPACT, FONT_SIZE, FORM_ROW_H, GAP, GROUP_GAP, ROW_H, ROW_H_COMPACT,
    TIGHT, WINDOW_PADDING, pop_vars, push_padding,
};

#[cfg(all(feature = "native", debug_assertions))]
use crate::theme::look_number;

#[cfg(all(feature = "native", debug_assertions))]
use super::size;

/// Comfortable for chrome, panels and dialogs, Form for Tag data,
/// Compact for dense tables, trees and the other data lenses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Density {
    #[default]
    Comfortable,
    Form,
    Compact,
}

/// One density's spacing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub control_h: f32,
    pub row_h: f32,
    pub frame_padding: [f32; 2],
    pub item_spacing: [f32; 2],
    pub item_inner_spacing: [f32; 2],
    pub window_padding: [f32; 2],
    pub cell_padding: [f32; 2],
    pub indent_spacing: f32,
    /// The gap above a section or a group heading.
    pub section_gap: f32,
    /// Padding at each end of a control on a bar.
    pub bar_control_pad: f32,
    /// Padding at each end of a raised command in a form.
    pub raised_button_pad: f32,
}

impl Density {
    pub const fn space(self) -> Space {
        let (control, row) = match self {
            Density::Comfortable => (CONTROL_H, ROW_H),
            Density::Form => (CONTROL_H_COMPACT, CONTROL_H_COMPACT),
            Density::Compact => (CONTROL_H_COMPACT, ROW_H_COMPACT),
        };
        self.space_with(GAP, TIGHT, WINDOW_PADDING, GROUP_GAP, [control, row, FORM_ROW_H])
    }

    #[inline(always)]
    pub(crate) fn draw_space(self) -> Space {
        #[cfg(not(all(feature = "native", debug_assertions)))]
        {
            self.space()
        }
        #[cfg(all(feature = "native", debug_assertions))]
        {
            let field = size::field();
            let row = if matches!(self, Density::Form) { field } else { size::row() };
            self.space_with(
                look_number("theme.GAP", GAP),
                look_number("theme.TIGHT", TIGHT),
                [look_number("theme.EDGE", WINDOW_PADDING[0]), look_number("theme.GAP", WINDOW_PADDING[1])],
                look_number("theme.GROUP_GAP", GROUP_GAP),
                [field, row, size::form_row()],
            )
        }
    }

    const fn space_with(
        self,
        gap: f32,
        tight: f32,
        window_padding: [f32; 2],
        group_gap: f32,
        [control_h, row_h, form]: [f32; 3],
    ) -> Space {
        Space {
            control_h,
            row_h,
            frame_padding: [gap, (control_h - FONT_SIZE) * 0.5],
            item_spacing: [gap, if matches!(self, Density::Form) { form - control_h } else { tight }],
            item_inner_spacing: [tight; 2],
            window_padding,
            cell_padding: [gap, tight],
            indent_spacing: group_gap,
            section_gap: gap,
            bar_control_pad: gap,
            raised_button_pad: gap,
        }
    }
}

thread_local! {
    /// The density of what is being drawn ([`density`]).
    static DENSITY: Cell<Density> = const { Cell::new(Density::Comfortable) };
}

/// The density of what is being drawn.
pub fn current_density() -> Density {
    DENSITY.with(Cell::get)
}

/// The current density's spacing.
pub fn space() -> Space {
    current_density().draw_space()
}

/// A control's height in the current density ([`CONTROL_H`] or
/// [`CONTROL_H_COMPACT`]).
pub fn control_h() -> f32 {
    space().control_h
}

/// A list or tree row's height in the current density ([`ROW_H`] or
/// [`ROW_H_COMPACT`]).
pub fn row_h() -> f32 {
    space().row_h
}

/// Restores the density and pops its style on drop ([`density`]).
pub struct DensityGuard {
    prev: Density,
}

impl Drop for DensityGuard {
    fn drop(&mut self) {
        pop_vars(6);
        DENSITY.with(|d| d.set(self.prev));
    }
}

/// Draw at `d` while the guard lives: pushes its frame padding, item
/// spacings, window padding (for windows begun inside), cell padding and
/// indent, and makes [`control_h`], [`row_h`] and the primitives follow it.
pub fn density(ui: &Ui, d: Density) -> DensityGuard {
    let _ = ui;
    use dear_imgui_rs::sys as s;
    let sp = d.draw_space();
    push_padding(s::ImGuiStyleVar_FramePadding, sp.frame_padding);
    push_padding(s::ImGuiStyleVar_ItemSpacing, sp.item_spacing);
    push_padding(s::ImGuiStyleVar_ItemInnerSpacing, sp.item_inner_spacing);
    push_padding(s::ImGuiStyleVar_WindowPadding, sp.window_padding);
    push_padding(s::ImGuiStyleVar_CellPadding, sp.cell_padding);
    // SAFETY: on the UI thread's context; popped by the guard's drop.
    unsafe { s::igPushStyleVar_Float(s::ImGuiStyleVar_IndentSpacing, sp.indent_spacing) };
    DensityGuard { prev: DENSITY.with(|c| c.replace(d)) }
}
