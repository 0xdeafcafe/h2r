//! Live specimens for shell.capture. Only the layout and sample data live
//! here. Each control draws through the same entry point as an editor. The
//! data-view kit draws at three fixed widths, with what it replaces.
use dear_imgui_rs::{ChildFlags, Condition, StyleColor, Ui, WindowFlags};

use crate::ui::kit::anchored::{Anchor, Host, anchored_window};
use crate::ui::kit::bar::action_group;
use crate::ui::kit::button::{action, action_off, flip_setting};
use crate::ui::kit::form::layout::{action_row, fact_row, field_column, field_note, field_row, section_column};
use crate::ui::kit::pane::value_row::{row_label, value_row};
use crate::ui::kit::row::list_row;
use crate::ui::kit::tabs::segmented;
use crate::ui::kit::view_head::{HeadAction, PageHead, ViewState, WriteChip, page_header, page_section, view_state};
use crate::ui::kit::words::note;
use crate::{theme, ui::kit::{button::ButtonKind, number::ValueBar, tokens::density::Density}};

pub(crate) fn draw(ui: &Ui, density: Density) {
    let _density = crate::ui::kit::tokens::density::density(ui, density);
    let space = density.space();
    let size = ui.io().display_size();
    let canvas = theme::Around::default().colour(StyleColor::WindowBg, theme::BG);
    anchored_window(ui, "ick components###studio-components", Host { pos: [0.0; 2], size }, Anchor::TopLeft, [0.0, 0.0], WindowFlags::NO_DECORATION)
        .size(size, Condition::Always)
        .build(|| {
            drop(canvas);
            crate::ui::kit::words::section(ui, "ick controls");
            note(ui, &format!(
                "{density:?}   ·   {:.0} pt controls   ·   {:.0} × {:.0} pt pane inset   ·   {:.0} pt section gap",
                space.control_h, space.window_padding[0], space.window_padding[1], space.section_gap,
            ), None);
            ui.spacing();
            let width = ui.content_region_avail()[0];
            let across = width >= 680.0;
            let column = if across { ((width - space.item_spacing[0]) * 0.5).floor() } else { width };
            let _panel = theme::Around::default().colour(StyleColor::ChildBg, theme::CANVAS);
            kit_pane(ui, "##choices", column, || {
                crate::ui::kit::words::group_header(ui, "Selection");
                let _ = segmented(ui, &["Path", "Related", "Similar"], "catalogue-tabs", 0);
                crate::ui::kit::field::Search::new("catalogue-search", "Search tags", ui.content_region_avail()[0]).show(ui, &mut String::new(), &mut false).0;
                for (i, name) in ["Environment", "Lighting", "Sky", "Water"].iter().enumerate() {
                    list_row(ui, name, i == 1);
                }
                crate::ui::kit::words::group_header(ui, "Settings");
                flip_setting(ui, "Show preview", "catalogue-preview", &mut true);
                flip_setting(ui, "Only changed fields", "catalogue-changed", &mut false);
            });
            if across {
                ui.same_line();
            }
            kit_pane(ui, "##commands", 0.0, || {
                crate::ui::kit::words::group_header(ui, "Inspector");
                let labels = [("Exposure", "EV"), ("Transition", "s")];
                let column = field_column(ui, &labels);
                for ((label, unit), mut number) in labels.into_iter().zip([0.5, 2.0]) {
                    field_row(ui, label, unit, column, |width| {
                        crate::ui::kit::number::number_f32(ui, &format!("##{label}"), &mut number, width, 0.01, 2);
                    });
                }
                crate::ui::kit::words::group_header(ui, "Actions");
                action_group(ui, |row| {
                    row.button("Apply", ButtonKind::Primary);
                    row.button("Reset", ButtonKind::Secondary);
                    row.ghost("Cancel", "catalogue-cancel");
                    row.button("Delete…", ButtonKind::Danger);
                });
                action_off(ui, "Send to game", "catalogue-pair", Some("Start a playtest first"));
                note(ui, "Start a playtest to send edits to the game.", None);
                crate::ui::kit::words::group_header(ui, "Status");
                for (label, colour) in [
                    ("Connected", theme::OK), ("Checking", theme::INFO),
                    ("Unsaved changes", theme::WARN), ("Failed", theme::ERROR),
                ] {
                    crate::ui::kit::feedback::badge::badge(ui, colour, label);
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
    use crate::ui::kit::pane::section_card::{CardHead, card};
    use crate::ui::kit::tile::{RowThumb, ThumbRow, thumb_row};
    use crate::ui::kit::timeline::scrub::{Scrub, Transport, scrub_bar, transport};
    let wave: Vec<f32> = (0..96).map(|i| ((i as f32 * 0.4).sin() * 0.5 + 0.5) * 0.8 + 0.1).collect();
    kit_pane(ui, "##panels", column, || {
        crate::ui::kit::words::group_header(ui, "Panels");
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
        crate::ui::kit::words::group_header(ui, "Playback");
        let t = Transport { playing: false, looping: true, readout: "0:01.2 / 0:03.4", speed: 1.0, speeds: &[0.5, 1.0, 2.0] };
        let _ = transport(ui, "catalogue-transport", t, Scrub { length: 3.4, position: 1.2, wave: Some(&wave), ..Default::default() });
        let _ = scrub_bar(ui, "catalogue-frames", Scrub { length: 30.0, position: 12.0, ticks: Some(1.0), ..Default::default() }, ui.content_region_avail()[0]);
    });
}

/// A pane `width` wide (0 for the rest of the row) as tall as what it
/// holds, with the pane inset.
fn kit_pane(ui: &Ui, id: &str, width: f32, body: impl FnOnce()) {
    let _pad = theme::Around::default().pair(
        dear_imgui_rs::sys::ImGuiStyleVar_WindowPadding,
        crate::ui::kit::tokens::density::space().window_padding,
    );
    crate::ui::kit::pane::window::scroll(ui, id, [width, 0.0], dear_imgui_rs::WindowFlags::empty(), ChildFlags::AUTO_RESIZE_Y | ChildFlags::ALWAYS_USE_WINDOW_PADDING, "a specimen's pane", body);
}

/// The widths every data-view specimen is drawn at.
const WIDTHS: [(&str, f32); 3] = [("narrow", 260.0), ("intermediate", 440.0), ("production form", 900.0)];

/// The data-view kit (docs/apps/studio/design-standards.md, "Data
/// views"): one page and its states at three widths, with long names, a
/// huge number and an invalid value, then what the kit replaces.
fn data_views(ui: &Ui, space: crate::ui::kit::tokens::density::Space) {
    crate::ui::kit::words::section(ui, "Data views");
    note(ui, "One page and its states at three widths: long names, a huge number, an invalid value.", None);
    let gap = space.item_spacing[0];
    for (row, body) in [("page", page_specimen as fn(&Ui, usize)), ("states", states_specimen)] {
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
    let _caption = crate::ui::kit::words::push_caption(ui);
    let (word, colour) = if good { ("Do", theme::OK) } else { ("Don't", theme::ERROR) };
    crate::ui::kit::words::coloured(ui, colour, word);
    ui.same_line_with_spacing(0.0, 4.0);
    crate::ui::kit::words::coloured(ui, theme::DIM, format!("· {what}"));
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
            crate::ui::kit::number::number_f32(ui, &format!("##kit-fog-{i}"), &mut fog, width.min(160.0), 0.1, 1);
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
            crate::ui::kit::field::launcher::field_button(ui, &id("weather"), "Overcast", crate::ui::kit::field::launcher::Trail::Chevron, width.min(220.0));
        });
        field_row(ui, names[1].0, names[1].1, column, |width| {
            crate::ui::kit::field::launcher::field_button(ui, &id("clouds"), LONG_PATH, crate::ui::kit::field::launcher::Trail::Ellipsis, width);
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
    crate::ui::kit::number::number_f32(ui, "##kit-bad-fixed", &mut v, ui.content_region_avail()[0], 1.0, 1);
}

fn bad_cut_value(ui: &Ui) {
    ui.align_text_to_frame_padding();
    crate::ui::kit::words::coloured(ui, theme::DIM, "Source");
    ui.same_line();
    ui.text(crate::ui::kit::words::fit(ui, LONG_PATH, ui.content_region_avail()[0]));
}

fn bad_error(ui: &Ui) {
    crate::ui::kit::words::coloured(ui, theme::ERROR, "Error");
}

/// What the write chip replaces: a view's own save word, which can go
/// stale and says nothing of where the edit goes.
fn bad_own_save(ui: &Ui) {
    crate::ui::kit::feedback::badge::badge(ui, theme::OK, "Saved");
    ui.same_line();
    action(ui, "Save", "kit-bad-save");
}
