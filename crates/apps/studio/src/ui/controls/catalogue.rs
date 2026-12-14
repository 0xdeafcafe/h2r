//! Live specimens for shell.capture. Only the layout and sample data live
//! here. Each control draws through the same entry point as an editor.
use dear_imgui_rs::{Condition, StyleColor, Ui, WindowFlags};

use super::{action_group, field_column, field_row, list_row, note, segmented, toggle};
use crate::theme::{self, ButtonKind, Density};

pub(crate) fn draw(ui: &Ui, density: Density) {
    let _density = theme::density(ui, density);
    let space = density.space();
    let size = ui.io().display_size();
    let _canvas = ui.push_style_color(StyleColor::WindowBg, theme::BG);
    ui.window("Studio components###studio-components")
        .position([0.0; 2], Condition::Always)
        .size(size, Condition::Always)
        .flags(WindowFlags::NO_DECORATION | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_DOCKING)
        .build(|| {
            theme::section(ui, "Studio controls");
            note(ui, &format!(
                "{density:?}   ·   {:.0} pt controls   ·   {:.0} × {:.0} pt pane inset   ·   {:.0} pt section gap",
                space.control_h, space.window_padding[0], space.window_padding[1], space.section_gap,
            ), None);
            ui.spacing();
            let width = ui.content_region_avail()[0];
            let across = width >= 680.0;
            let column = if across { ((width - space.item_spacing[0]) * 0.5).floor() } else { width };
            let _panel = ui.push_style_color(StyleColor::ChildBg, theme::PANEL);
            theme::inset_pane(ui, "##choices", [column, if across { 0.0 } else { 11.0 * space.control_h }], || {
                theme::group_header(ui, "Selection");
                let _ = segmented(ui, &["Path", "Related", "Similar"], "catalogue-tabs", 0);
                theme::search(ui, "catalogue-search", "Search tags", &mut String::new(), ui.content_region_avail()[0]);
                for (i, name) in ["Environment", "Lighting", "Sky", "Water"].iter().enumerate() {
                    list_row(ui, name, i == 1);
                }
                theme::group_header(ui, "Settings");
                toggle(ui, "Show preview", "catalogue-preview", &mut true);
                toggle(ui, "Only changed fields", "catalogue-changed", &mut false);
            });
            if across {
                ui.same_line();
            }
            theme::inset_pane(ui, "##commands", [0.0; 2], || {
                theme::group_header(ui, "Inspector");
                let labels = [("Exposure", "EV"), ("Transition", "s")];
                let column = field_column(ui, &labels);
                for ((label, unit), mut number) in labels.into_iter().zip([0.5, 2.0]) {
                    field_row(ui, label, unit, column, |width| {
                        theme::number_f32(ui, &format!("##{label}"), &mut number, width, 0.01, 2);
                    });
                }
                theme::group_header(ui, "Actions");
                action_group(ui, |row| {
                    row.button("Apply", ButtonKind::Primary);
                    row.button("Reset", ButtonKind::Secondary);
                    row.ghost("Cancel", "catalogue-cancel");
                    row.button("Delete…", ButtonKind::Danger);
                });
                super::action_off(ui, "Send to game", "catalogue-pair", Some("Start a playtest first"));
                note(ui, "Start a playtest to send edits to the game.", None);
                theme::group_header(ui, "Status");
                for (label, colour) in [
                    ("Connected", theme::OK), ("Checking", theme::INFO),
                    ("Unsaved changes", theme::WARN), ("Failed", theme::ERROR),
                ] {
                    theme::badge(ui, colour, label);
                }
            });
        });
}
