//! Live specimens for shell.capture. Only the layout and sample data live
//! here. Each control draws through the same entry point as an editor. The
//! data-view kit draws at three fixed widths, with what it replaces.
use dear_imgui_rs::{ChildFlags, Condition, StyleColor, StyleVar, Ui, WindowFlags};

use super::{
    HeadAction, PageHead, ViewState, WriteChip, action_group, action_row, fact_row, field_column, field_note, field_row, list_row, note,
    page_header, page_section, row_label, section_column, segmented, toggle, value_row, view_state,
};
use crate::theme::{self, ButtonKind, Density, ValueBar};

pub(crate) fn draw(ui: &Ui, density: Density) {
    let _density = theme::density(ui, density);
    let space = density.space();
    let size = ui.io().display_size();
    let _canvas = ui.push_style_color(StyleColor::WindowBg, theme::BG);
    super::anchored_window(ui, "ick components###studio-components", super::Host { pos: [0.0; 2], size }, super::Anchor::TopLeft, [0.0, 0.0], WindowFlags::NO_DECORATION)
        .size(size, Condition::Always)
        .build(|| {
            theme::section(ui, "ick controls");
            note(ui, &format!(
                "{density:?}   ·   {:.0} pt controls   ·   {:.0} × {:.0} pt pane inset   ·   {:.0} pt section gap",
                space.control_h, space.window_padding[0], space.window_padding[1], space.section_gap,
            ), None);
            ui.spacing();
            let width = ui.content_region_avail()[0];
            let across = width >= 680.0;
            let column = if across { ((width - space.item_spacing[0]) * 0.5).floor() } else { width };
            let _panel = ui.push_style_color(StyleColor::ChildBg, theme::CANVAS);
            kit_pane(ui, "##choices", column, || {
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
            kit_pane(ui, "##commands", 0.0, || {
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
            panels(ui, column);
            data_views(ui, space);
        });
}

/// A column's card, a thumb row and the transport over a scrub bar
/// (docs/apps/studio/design-standards.md, "Cards", "Thumb row", "Scrub
/// bar").
fn panels(ui: &Ui, column: f32) {
    use super::{CardHead, RowThumb, Scrub, ThumbRow, Transport, card, scrub_bar, thumb_row, transport};
    let wave: Vec<f32> = (0..96).map(|i| ((i as f32 * 0.4).sin() * 0.5 + 0.5) * 0.8 + 0.1).collect();
    kit_pane(ui, "##panels", column, || {
        theme::group_header(ui, "Panels");
        card(ui, "##catalogue-card", CardHead::new("Bone").count(3), || {
            let column = field_column(ui, &[("Parent", "")]);
            fact_row(ui, "Parent", "", "l_upperarm", column, None);
        });
        let row = ThumbRow {
            thumb: Some(RowThumb::Glyph(theme::icon::RUN, theme::ACCENT)),
            title: "Master Chief",
            meta: "biped \u{b7} lockout",
            chips: &["51 bones"],
            trailing: Some((theme::icon::PLAY, "Play")),
            selected: false,
        };
        thumb_row(ui, "catalogue-thumb", row);
        theme::group_header(ui, "Playback");
        let t = Transport { playing: false, looping: true, readout: "0:01.2 / 0:03.4", speed: 1.0, speeds: &[0.5, 1.0, 2.0] };
        let _ = transport(ui, "catalogue-transport", t, Scrub { length: 3.4, position: 1.2, wave: Some(&wave), ..Default::default() });
        let _ = scrub_bar(ui, "catalogue-frames", Scrub { length: 30.0, position: 12.0, ticks: Some(1.0), ..Default::default() }, ui.content_region_avail()[0]);
    });
}

/// A pane `width` wide (0 for the rest of the row) as tall as what it
/// holds, with the pane inset.
fn kit_pane(ui: &Ui, id: &str, width: f32, body: impl FnOnce()) {
    let _pad = ui.push_style_var(StyleVar::WindowPadding(theme::space().window_padding));
    crate::theme::scroll_region(ui, id, [width, 0.0], dear_imgui_rs::WindowFlags::empty(), ChildFlags::AUTO_RESIZE_Y | ChildFlags::ALWAYS_USE_WINDOW_PADDING, "a specimen's pane", body);
}

/// The widths every data-view specimen is drawn at.
const WIDTHS: [(&str, f32); 3] = [("narrow", 260.0), ("intermediate", 440.0), ("production form", 900.0)];

/// The data-view kit (docs/apps/studio/design-standards.md, "Data
/// views"): one page and its states at three widths, with long names, a
/// huge number and an invalid value, then what the kit replaces.
fn data_views(ui: &Ui, space: theme::Space) {
    theme::section(ui, "Data views");
    note(ui, "One page, its states and the Sheet row of every field kind at three widths: long names, a huge number, an invalid value.", None);
    let gap = space.item_spacing[0];
    for (row, body) in [("page", page_specimen as fn(&Ui, usize)), ("states", states_specimen), ("sheet", sheet_specimen)] {
        let mut x = 0.0;
        for (i, (name, width)) in WIDTHS.into_iter().enumerate() {
            flow(ui, &mut x, width, gap);
            ui.group(|| {
                verdict(ui, true, &format!("{name}, {width:.0} pt"));
                kit_pane(ui, &format!("##kit-{row}-{i}"), width, || body(ui, i));
            });
        }
    }
    let mut x = 0.0;
    for (i, (why, body)) in [
        ("a fixed column cuts the label", bad_fixed_column as fn(&Ui)),
        ("a value cut, not wrapped", bad_cut_value),
        ("an error with no cause or next step", bad_error),
        ("save words of the view's own", bad_own_save),
    ]
    .into_iter()
    .enumerate()
    {
        flow(ui, &mut x, WIDTHS[0].1, gap);
        ui.group(|| {
            verdict(ui, false, why);
            kit_pane(ui, &format!("##kit-bad-{i}"), WIDTHS[0].1, || body(ui));
        });
    }
}

/// Put the next specimen `width` wide beside the last when the row has
/// room, else under it; `x` is how far the row has run.
fn flow(ui: &Ui, x: &mut f32, width: f32, gap: f32) {
    if *x > 0.0 && *x + gap + width <= ui.content_region_avail()[0] {
        ui.same_line_with_spacing(0.0, gap);
        *x += gap + width;
    } else {
        *x = width;
    }
}

/// A specimen's caption: **Do** in the good tone or **Don't** in the
/// error tone, then what it shows.
fn verdict(ui: &Ui, good: bool, what: &str) {
    let _caption = theme::push_caption(ui);
    let (word, colour) = if good { ("Do", theme::OK) } else { ("Don't", theme::ERROR) };
    ui.text_colored(colour, word);
    ui.same_line_with_spacing(0.0, 4.0);
    ui.text_colored(theme::DIM, format!("· {what}"));
}

const LONG_NAME: &str = "ivory_tower_dusk_overcast_sky_with_extra_cloud_layers";
const LONG_PATH: &str = r"scenarios\skies\ivory_tower\ivory_tower_dusk_overcast_sky_with_extra_cloud_layers";

/// A page: its header, a section of facts and a section of values with
/// an invalid one and the section's commands.
fn page_specimen(ui: &Ui, i: usize) {
    let id = |s: &str| format!("kit-{s}-{i}");
    let (save, revert) = (id("save"), id("revert"));
    let actions = [
        HeadAction { text: "Save", id: &save, kind: ButtonKind::Primary, off: None },
        HeadAction { text: "Revert", id: &revert, kind: ButtonKind::Secondary, off: Some("Nothing has changed") },
    ];
    let _ = page_header(ui, &PageHead {
        glyph: theme::type_glyph::tag(map::FourCC(*b"sky ")),
        title: LONG_NAME,
        kind: "sky",
        path: LONG_PATH,
        write: Some(WriteChip::To { package: "ivory_tower_overhaul", scope: "This map", unsaved: 3 }),
        actions: &actions,
    });
    if page_section(ui, &id("identity"), "Identity", None, true) {
        let facts = [
            ("Name", "", "Ivory Tower, dusk"),
            ("Source", "", LONG_PATH),
            ("Size", "bytes", "1,234,567,890,123"),
            ("Render model used at a distance", "", "A sentence long enough to wrap onto a second line."),
        ];
        let column = section_column(ui, &facts.map(|(label, unit, _)| (label, unit)));
        for (label, unit, value) in facts {
            fact_row(ui, label, unit, value, column, None);
        }
    }
    if page_section(ui, &id("light"), "Lighting and fog, as the sky sets them", Some(3), true) {
        let names = [("Exposure", ""), ("Sun intensity, global multiplier", ""), ("Fog start", "m")];
        let column = section_column(ui, &names);
        let (mut exposure, mut sun, mut fog) = (0.5, 125_000.0, -5.0);
        let bar = |lo, hi, decimals, unit| ValueBar { label: "", lo, hi, decimals, unit };
        value_row(ui, &id("exposure"), names[0].0, &mut exposure, bar(-4.0, 4.0, 2, "EV"), column);
        value_row(ui, &id("sun"), names[1].0, &mut sun, bar(0.0, 200_000.0, 1, "lx"), column);
        field_row(ui, names[2].0, names[2].1, column, |width| {
            theme::number_f32(ui, &format!("##kit-fog-{i}"), &mut fog, width.min(160.0), 0.1, 1);
        });
        field_note(ui, "Fog start must be 0 m or more.", column, Some(theme::ERROR));
        action_row(ui, column, |row| {
            row.ghost("Reset section", &id("reset"));
            row.ghost("Copy values", &id("copy"));
            row.ghost("Paste values", &id("paste"));
        });
    }
    if page_section(ui, &id("look"), "Appearance", Some(2), true) {
        let names = [("Weather", ""), ("Cloud layer", "")];
        let column = section_column(ui, &names);
        field_row(ui, names[0].0, names[0].1, column, |width| {
            theme::field_button(ui, &id("weather"), "Overcast", theme::Trail::Chevron, width.min(220.0));
        });
        field_row(ui, names[1].0, names[1].1, column, |width| {
            theme::field_button(ui, &id("clouds"), LONG_PATH, theme::Trail::Ellipsis, width);
        });
        field_note(ui, "Changed. The map shipped with none.", column, None);
    }
}

/// The states a view names, each with its next step.
fn states_specimen(ui: &Ui, i: usize) {
    let id = |s: &str| format!("kit-{s}-{i}");
    let _ = page_header(ui, &PageHead {
        glyph: theme::type_glyph::tag(map::FourCC(*b"sky ")),
        title: "ivory_tower_dusk",
        kind: "sky",
        path: r"scenarios\skies\ivory_tower\ivory_tower_dusk",
        write: Some(WriteChip::ReadOnly("Shipped tags are read-only. Copy it to a package to change it.")),
        actions: &[],
    });
    view_state(
        ui,
        ViewState::Failed,
        "Couldn't read the sky",
        "The file ends 412 bytes before its last block. Open the source to see the bytes.",
        Some(("Open source", id("open").as_str())),
    );
    ui.spacing();
    view_state(ui, ViewState::Stale, "Showing the last good read", "The tag changed on disk after this view loaded.", Some(("Reload", id("reload").as_str())));
    ui.spacing();
    view_state(ui, ViewState::ReadOnly, "Shipped tag, read-only", "Copy it to a package to change it.", Some(("Copy to package", id("copy-package").as_str())));
    view_state(ui, ViewState::NoMatches, "No fields match \u{201c}fogg\u{201d}", "Check the spelling, or search every section.", Some(("Clear search", id("clear").as_str())));
}

/// What [`value_row`] and [`fact_row`] replace: a fixed column that cuts.
fn bad_fixed_column(ui: &Ui) {
    let mut v = 125_000.0;
    row_label(ui, "Sun intensity, global multiplier", 104.0);
    theme::number_f32(ui, "##kit-bad-fixed", &mut v, ui.content_region_avail()[0], 1.0, 1);
}

fn bad_cut_value(ui: &Ui) {
    ui.align_text_to_frame_padding();
    ui.text_colored(theme::DIM, "Source");
    ui.same_line();
    ui.text(theme::fit(ui, LONG_PATH, ui.content_region_avail()[0]));
}

fn bad_error(ui: &Ui) {
    ui.text_colored(theme::ERROR, "Error");
}

/// What the write chip replaces: a view's own save word, which can go
/// stale and says nothing of where the edit goes.
fn bad_own_save(ui: &Ui) {
    theme::badge(ui, theme::OK, "Saved");
    ui.same_line();
    super::action(ui, "Save", "kit-bad-save");
}

/// A Sheet row's control, drawn `width` wide from the cursor.
type SheetControl = fn(&Ui, f32);

/// Every kind of field on the Sheet grid (docs/apps/studio/
/// design-standards.md, "The Sheet row"): label, `?`, the control at its
/// width class, the unit inside its well, `⋯` and the change bar, with a
/// refused fraction, a reversed range, an unnamed choice and the four
/// reference states. A side panel (260, 440) or a page (900).
fn sheet_specimen(ui: &Ui, i: usize) {
    use super::sheet::{Mark, Size};
    let rows: [(&str, Mark, Size, Option<&str>, SheetControl); 14] = [
        ("Shots per burst", Mark::None, Size::S, None, |ui, w| {
            let x = ui.cursor_screen_pos()[0];
            let _ = super::sheet::integer(ui, "##int", 3, w, 0.2, 0, 255, None);
            if let Err(why) = super::sheet::whole(2.75, 0, 255) {
                ui.set_cursor_screen_pos([x, ui.cursor_screen_pos()[1]]);
                let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + super::sheet::M);
                ui.text_colored(theme::ERROR, why);
            }
        }),
        ("Speed", Mark::Edited, Size::S, Some("wu/s"), |ui, w| {
            theme::number_f32(ui, "##speed", &mut 2.5, w, 0.01, 4);
        }),
        ("Barrel offset", Mark::None, Size::M, Some("wu"), |ui, w| {
            let each = (w - 2.0 * super::sheet::GAP) / 3.0;
            for (k, (axis, mut v)) in [("X", 0.12f32), ("Y", -0.04), ("Z", 0.31)].into_iter().enumerate() {
                if k > 0 {
                    ui.same_line_with_spacing(0.0, super::sheet::GAP);
                }
                theme::number_f32_lettered(ui, &format!("##axis{k}"), &mut v, each, 0.01, 4, Some(axis));
            }
        }),
        ("Pitch range", Mark::None, Size::M, Some("wu"), |ui, w| {
            let x = ui.cursor_screen_pos()[0];
            let each = ((w - super::sheet::GAP) / 2.0).min(88.0);
            theme::number_f32_lettered(ui, "##min", &mut 5.0, each, 0.01, 4, Some("min"));
            ui.same_line_with_spacing(0.0, super::sheet::GAP);
            theme::number_f32_lettered(ui, "##max", &mut 2.0, each, 0.01, 4, Some("max"));
            if let Some(note) = super::sheet::bounds_note(5.0, 2.0) {
                ui.set_cursor_screen_pos([x, ui.cursor_screen_pos()[1]]);
                let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + super::sheet::M);
                ui.text_colored(theme::WARN, note);
            }
        }),
        ("Turn angle", Mark::None, Size::S, Some("°"), |ui, w| {
            theme::number_f32(ui, "##angle", &mut 90.0, w, 0.5, 2);
        }),
        ("Mode", Mark::Unknown, Size::M, None, |ui, w| {
            theme::field_button(ui, "mode", "Unknown (7)", theme::Trail::Chevron, w);
        }),
        ("Flags", Mark::None, Size::L, None, |ui, w| {
            let bits: Vec<String> = ["does_not_cast_shadow", "hidden", "_", "fixed"].iter().map(|s| (*s).to_owned()).collect();
            let text = crate::fields::row::flags_well_text(&bits, 0b1_0000_0011, 16, false);
            theme::field_button(ui, "flags", &text, theme::Trail::Chevron, w);
        }),
        ("Model", Mark::Unsaved, Size::L, None, |ui, w| {
            theme::field_button_glyph(ui, "ref-set", (theme::icon::FILE, theme::FAINT), LONG_PATH, "Model", w, 0.0);
        }),
        ("Effect", Mark::None, Size::L, None, |ui, w| {
            theme::field_button_faint(ui, "ref-none", "None", theme::Trail::None, w);
        }),
        ("Owner", Mark::None, Size::L, None, |ui, w| {
            let _off = theme::off(ui, Some("Nothing uses this tag"));
            theme::field_button_faint(ui, "ref-unused", "Unused (0)", theme::Trail::None, w);
        }),
        ("Shader", Mark::None, Size::L, None, |ui, w| {
            theme::field_button(ui, "ref-missing", "Missing shad:0xe1740012", theme::Trail::None, w);
            ui.get_window_draw_list()
                .add_rect(ui.item_rect_min(), ui.item_rect_max(), theme::ERROR)
                .rounding(3.0)
                .build();
        }),
        ("Tint", Mark::Edited, Size::M, Some("×2.50"), |ui, w| {
            let _ = ui.color_button_config("##swatch", theme::SAMPLE_TINT).size([36.0, 0.0]).build();
            ui.same_line_with_spacing(0.0, 4.0);
            theme::field_button(ui, "hex", "#3366ff", theme::Trail::None, (w - 40.0).max(1.0));
        }),
        ("Falloff", Mark::None, Size::L, None, |ui, w| {
            theme::field_button(ui, "curve", "Transition · 0.00 to 1.00", theme::Trail::Chevron, w);
        }),
        ("Name", Mark::None, Size::M, None, |ui, w| {
            theme::field_button(ui, "name", "plasma_rifle", theme::Trail::None, w);
        }),
    ];
    let page = WIDTHS[i].1;
    for (label, mark, size, unit, control) in rows {
        sheet_row(ui, page, label, mark, size, unit, control);
    }
}

/// One Sheet row from the cursor on a page `page` wide, as the field
/// panel lays it out (`fields::Cx::label`, `Cx::tail`).
fn sheet_row(ui: &Ui, page: f32, label: &str, mark: super::sheet::Mark, size: super::sheet::Size, unit: Option<&'static str>, control: SheetControl) {
    use super::sheet;
    let _id = ui.push_id(label);
    let [x, top] = ui.cursor_screen_pos();
    let grid = sheet::Grid::of(ui.content_region_avail()[0], page);
    let place = grid.place(size);
    ui.group(|| {
        ui.set_cursor_screen_pos([x + grid.label_x, top]);
        if !place.under {
            ui.align_text_to_frame_padding();
        }
        let room = grid.label_room();
        ui.text_colored(theme::DIM, super::fit_text(ui, label, room));
        sheet::help(ui, "##help", [x + grid.help_x(), top], true);
        sheet::menu(ui, "##more", [x + grid.menu_x, top], false);
        let y = if place.under { ui.cursor_screen_pos()[1].max(top + theme::control_h()) } else { top };
        ui.set_cursor_screen_pos([x + place.x, y]);
        let _numbers = theme::sheet_numbers(unit, None);
        control(ui, place.w);
        let bottom = ui.item_rect_max()[1].max(y + theme::control_h());
        if let Some(unit) = unit.filter(|_| label == "Tint") {
            let ty = (y + (theme::control_h() - ui.text_line_height()) * 0.5).round();
            let note = place.x + place.w + sheet::GAP;
            if note + ui.calc_text_size(unit)[0] <= grid.reset_x {
                ui.get_window_draw_list().add_text([x + note, ty], theme::FAINT, unit);
            }
        }
        sheet::bar(ui, mark, [x, top], bottom - top);
    });
}
