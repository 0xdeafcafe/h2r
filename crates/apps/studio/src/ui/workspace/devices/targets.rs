//! The device picker stays visible during a run. Buttons have the same
//! stable labels at every width, including in keyboard navigation.
use super::{LABELS, PLATFORMS, art};
use crate::theme::{self, Fonts};
use crate::ui::controls;
use dear_imgui_rs::{StyleColor, StyleVar, Ui};

const DETAILS: [&str; 5] = [
    "iOS · iPadOS",
    "tvOS",
    "Standalone",
    "Stream from Mac",
    "Developer Mode",
];

pub(super) fn picker(ui: &Ui, fonts: &Fonts, active: usize) -> Option<usize> {
    let width = ui.content_region_avail()[0];
    let cols = if width < 340. {
        2
    } else if width < 590. {
        3
    } else {
        5
    };
    let gap = 8.;
    let w = ((width + gap) / cols as f32).floor() - gap;
    let compact = cols < 5 || ui.content_region_avail()[1] < 480.;
    let image = if compact { 48. } else { 80. };
    let h = image + if compact { 32. } else { 56. };
    let mut pick = None;
    let _round = ui.push_style_var(StyleVar::FrameRounding(8.));
    for (i, &target) in PLATFORMS.iter().enumerate() {
        if i % cols != 0 {
            ui.same_line_with_spacing(0., gap);
        }
        let [x, y] = ui.cursor_screen_pos();
        let selected = i == active;
        let label = LABELS[i];
        let clicked = {
            let _text = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
            let _fill = ui.push_style_color(
                StyleColor::Button,
                if selected {
                    [0.095, 0.18, 0.22, 1.]
                } else {
                    [0.13, 0.15, 0.18, 1.]
                },
            );
            let _hover = ui.push_style_color(StyleColor::ButtonHovered, [0.16, 0.23, 0.28, 1.]);
            let _press = ui.push_style_color(StyleColor::ButtonActive, theme::SELECT);
            ui.button_with_size(format!("{label}###device-target-{i}"), [w.max(1.), h])
        };
        if clicked {
            pick = Some(i);
        }
        let hot = ui.is_item_hovered();
        let (brand, owner) = match target {
            crate::device_build::Target::Ios | crate::device_build::Target::Tvos => {
                ("\u{e001}", "Apple Inc.")
            }
            crate::device_build::Target::Quest | crate::device_build::Target::QuestViewer => {
                ("\u{e002}", "Meta Platforms, Inc.")
            }
            crate::device_build::Target::Xbox => ("\u{e003}", "Microsoft Corporation"),
        };
        if hot {
            if ui.is_mouse_hovering_rect([x + 6., y + 5.], [x + 32., y + 31.]) {
                ui.set_item_tooltip(format!(
                    "Trademark of {owner}\nIcon from Simple Icons. No endorsement implied."
                ));
            } else {
                ui.set_item_tooltip(format!("{label} · {}", DETAILS[i]));
            }
        }
        let accent = [0.45, 0.88, 0.83, 1.];
        let ink = if selected {
            accent
        } else if hot {
            theme::ACCENT
        } else {
            theme::CONTROL_BORDER
        };
        {
            let dl = ui.get_window_draw_list();
            dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink)
                .rounding(8.)
                .thickness(if selected { 1.8 } else { 1. })
                .build();
            if selected {
                let at = [x + w - 14., y + 14.];
                dl.add_circle(at, 7., accent).filled(true).build();
                dl.add_line([at[0] - 3.5, at[1]], [at[0] - 1., at[1] + 2.5], theme::BG)
                    .thickness(1.6)
                    .build();
                dl.add_line(
                    [at[0] - 1., at[1] + 2.5],
                    [at[0] + 3.5, at[1] - 2.5],
                    theme::BG,
                )
                .thickness(1.6)
                .build();
            }
        }
        let mid = x + w * 0.5;
        {
            let _font = ui.push_font(fonts.device_marks);
            ui.get_window_draw_list()
                .add_text([x + 10., y + 9.], theme::TEXT, brand);
        }
        art::draw(
            ui,
            target,
            [mid, y + image * 0.5 + 5.],
            [(w - 54.).max(1.), image],
            selected,
        );
        let center_text = |text: &str, top, color| {
            let text = controls::fit_text(ui, text, w - 8.);
            let left = (mid - ui.calc_text_size(&text)[0] * 0.5).round();
            ui.get_window_draw_list()
                .add_text([left, top], color, &text);
        };
        {
            let _font = ui.push_font(fonts.bold);
            center_text(label, y + image + 7., theme::TEXT);
        }
        if !compact {
            let _font = ui.push_font(fonts.caption);
            center_text(
                DETAILS[i],
                y + image + 27.,
                if selected { accent } else { theme::DIM },
            );
        }
    }
    pick
}
