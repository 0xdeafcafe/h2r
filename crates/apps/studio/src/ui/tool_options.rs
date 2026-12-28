//! The Level viewport's tool options (docs/tools/scenario-edit/scenario-editor.md,
//! "Tool options"): the Options popover on the toolbar, the nudge keys,
//! and the footer's pointer, camera and speed readout. The switches and
//! what they do are [`crate::viewport::placing`]; `tool.*` drives the
//! same state ([`crate::api`]).

use dear_imgui_rs::{Key, Ui};

use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::app::shortcuts::Command;
use crate::ui::kit::bar;
use crate::ui::kit::tips::{self, Bound};
use crate::ui::kit::tokens::{size, space};
use crate::viewport::placing::{self, Nudge};
use crate::viewport::{GizmoOp, ViewportView};

/// The translate steps the popover offers, in world units.
pub const NUDGE_STEPS: [f32; 6] = [0.01, 0.05, 0.1, 0.25, 0.5, 1.0];
/// The angular steps, in degrees.
pub const ANGLE_NUDGE_STEPS: [f32; 6] = [1.0, 5.0, 15.0, 30.0, 45.0, 90.0];

/// The toolbar's Options button and its popover. Returns whether the
/// button is hovered, for the status bar's hint.
pub(super) fn button(ui: &Ui, app: &mut App, viewport: &mut ViewportView) -> bool {
    if crate::ui::kit::button::tool(ui, icon::SLIDERS, "tool-options", false, true) {
        crate::ui::kit::popup_anchor::open_popup_below(ui, "tool-options");
    }
    let hovered = ui.is_item_hovered();
    tips::says_key(ui, "Tool options: nudge steps, gravity, snaps and random turns", Bound::Shell(Command::Tool("options")));
    let popup = {
        let _style = crate::ui::kit::popup_anchor::style(ui);
        crate::ui::kit::popup_anchor::begin_popup_below(ui, "tool-options")
    };
    if let Some(_popup) = popup {
        controls(ui, app, viewport);
    }
    hovered
}

const STEP_WIDTH: f32 = 80.0;

fn step_combo(ui: &Ui, id: &str, suffix: &str, value: &mut f32, steps: &[f32]) {
    if let Some(_combo) = crate::ui::kit::field::combo(ui, &format!("##{id}"), &format!("{value}{suffix}"), STEP_WIDTH) { // tip: the caller's
        for &s in steps {
            if crate::ui::kit::row::option_row(ui, format!("{s}{suffix}"), s == *value) {
                *value = s;
            }
        }
    }
}

/// A switch of the Options list.
#[derive(Clone, Copy)]
enum Flip {
    Local,
    Grid,
    Angle,
    Gravity,
    Markers,
    Normal,
    Readout,
    Transparent,
}

/// The Options list (docs/apps/studio/design-standards.md, "Menus"): the nudge steps
/// and the gizmo's handles, then every switch as a rich setting row under
/// its group, the slope limit and the random turns last.
pub(super) fn controls(ui: &Ui, app: &mut App, viewport: &mut ViewportView) {
    use crate::ui::kit::menu::rich::MenuItem;
    use crate::ui::kit::menu::rich::MenuRow;
    use crate::ui::kit::menu::rich::rich_row;
    use crate::ui::kit::menu::rich::rich_width;
    let switch = |key: Flip, id: &str, glyph: &'static str, title: &str, explain: &str, on: bool| {
        MenuItem::new(key, id, glyph, title, explain).switch(on).row()
    };
    let o = &app.tool_options;
    let placing: Vec<MenuRow<Flip>> = vec![
        MenuRow::group("Placing"),
        switch(Flip::Local, "options-local", icon::BOX, "Local axes", "The gizmo follows the placement, not the world", viewport.local),
        switch(Flip::Grid, "options-grid-snap", icon::MAP, "Grid snap", "Moves land on grid steps", viewport.snap.grid),
        switch(Flip::Angle, "options-angle-snap", icon::ROTATE, "Angle snap", "Turns land on angle steps", viewport.snap.angle),
        switch(Flip::Gravity, "options-gravity", icon::MOVE, "Gravity", "A new or nudged entry rests on the surface below", o.gravity),
    ];
    let snapping: Vec<MenuRow<Flip>> = vec![
        MenuRow::group("Snap new entries to"),
        switch(Flip::Markers, "options-snap-markers", icon::CROSSHAIR, "Markers", "Near a placement's marker, it goes onto it", o.snap_markers),
        switch(Flip::Normal, "options-snap-normal", icon::FOCUS, "Surface normal", "It tilts to the surface it lands on", o.snap_normal),
    ];
    let display: Vec<MenuRow<Flip>> = vec![
        MenuRow::group("Display"),
        switch(Flip::Readout, "options-readout", icon::SCROLL, "Viewport status line", "The pointer, camera and speed under the picture", o.readout),
        switch(
            Flip::Transparent,
            "options-transparent",
            icon::LAYERS,
            "Transparent geometry",
            "Draw glass, water and other blended surfaces",
            app.layers.transparent_geometry,
        ),
    ];
    let width = rich_width(ui, &placing).max(rich_width(ui, &snapping)).max(rich_width(ui, &display));
    let _density = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    let col = ui.cursor_pos()[0] + space::word() + crate::ui::kit::tokens::rich_menu::MENU_ICON_COL;

    crate::ui::kit::menu::rich::menu_group(ui, "Nudge", width);
    ui.set_cursor_pos([col, ui.cursor_pos()[1]]);
    bar::action_group(ui, |row| {
        row.item(STEP_WIDTH, |ui| {
            step_combo(ui, "nudge", " wu", &mut app.tool_options.nudge, &NUDGE_STEPS);
            tips::says(ui, "Nudge: how far an arrow key moves what is picked, and PgUp or PgDn lifts or lowers it");
        });
        row.item(STEP_WIDTH, |ui| {
            step_combo(ui, "angle-nudge", "\u{b0}", &mut app.tool_options.angle_nudge, &ANGLE_NUDGE_STEPS);
            tips::says(ui, "Turn: how far an arrow key with Shift turns what is picked");
        });
    });

    crate::ui::kit::menu::rich::menu_group(ui, "Handles", width);
    ui.set_cursor_pos([col, ui.cursor_pos()[1]]);
    let ops = [GizmoOp::Translate, GizmoOp::Rotate, GizmoOp::Scale];
    let active = ops.iter().position(|op| *op == viewport.op).unwrap_or(0);
    if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &["Move", "Rotate", "Scale"], &["Drags what is picked along an arrow", "Turns what is picked about a ring", "Makes what is picked larger or smaller"], "placement-gizmo", active) {
        viewport.op = ops[i];
    }

    let mut flips = Vec::new();
    {
        let spacing = ui.clone_style().item_spacing()[0];
        let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([spacing, 0.0]));
        for row in placing.iter().chain(&snapping).chain(&display) {
            match row {
                MenuRow::Group(label) => crate::ui::kit::menu::rich::menu_group(ui, label, width),
                MenuRow::Rule => crate::ui::kit::menu::rich::menu_rule(ui, width),
                MenuRow::Item(item) => {
                    if rich_row(ui, item, width) {
                        flips.push(item.key);
                    }
                }
            }
        }
    }
    for flip in flips {
        let o = &mut app.tool_options;
        match flip {
            Flip::Local => viewport.local = !viewport.local,
            Flip::Grid => viewport.snap.grid = !viewport.snap.grid,
            Flip::Angle => viewport.snap.angle = !viewport.snap.angle,
            Flip::Gravity => o.gravity = !o.gravity,
            Flip::Markers => o.snap_markers = !o.snap_markers,
            Flip::Normal => o.snap_normal = !o.snap_normal,
            Flip::Readout => o.readout = !o.readout,
            Flip::Transparent => {
                let mut layers = app.layers.clone();
                layers.transparent_geometry = !layers.transparent_geometry;
                app.dispatch(Action::SetLayers(layers));
            }
        }
    }

    crate::ui::kit::menu::rich::menu_group(ui, "Gravity's slope limit", width);
    ui.set_cursor_pos([col, ui.cursor_pos()[1]]);
    let o = &mut app.tool_options;
    if crate::ui::kit::number::number_f32_with_unit(ui, "max-nudge-slope", &mut o.max_slope, 48.0, 0.5, 1, None, "\u{b0}", None).0 {
        o.max_slope = if o.max_slope.is_finite() { o.max_slope.clamp(0.0, 90.0) } else { 45.0 };
    }
    tips::says(ui, "With gravity, a nudge onto a surface steeper than this is refused");

    crate::ui::kit::menu::rich::menu_group(ui, "Random turn on create", width);
    ui.set_cursor_pos([col, ui.cursor_pos()[1]]);
    bar::action_group(ui, |row| {
        for (axis, name) in ["Yaw", "Pitch", "Roll"].into_iter().enumerate() {
            let width = size::CHECK + space::tab() + ui.calc_text_size(name)[0];
            row.item(width, |ui| {
                tips::told(ui, crate::ui::kit::button::inline::checkbox(ui, &format!("{name}##random-{axis}"), &mut o.random[axis]), "Gives each new object a different turn this way");
            });
        }
    });
}

/// The nudge keys over the viewport: the arrows move the selection along
/// the camera's heading, PgUp and PgDn raise and lower it, and with Shift
/// the arrows turn it (left and right yaw, up and down pitch) and PgUp
/// and PgDn roll it. Local axes ([`crate::viewport::ViewportView::local`])
/// move it along its own.
pub(super) fn nudge_keys(ui: &Ui, app: &App, local: bool, actions: &mut Vec<Action>) {
    let io = ui.io();
    if io.want_text_input() || io.key_ctrl() || io.key_super() || io.key_alt() {
        return;
    }
    let table: [(Key, Nudge, Nudge); 6] = [
        (Key::UpArrow, Nudge::Forward, Nudge::PitchUp),
        (Key::DownArrow, Nudge::Back, Nudge::PitchDown),
        (Key::LeftArrow, Nudge::Left, Nudge::YawLeft),
        (Key::RightArrow, Nudge::Right, Nudge::YawRight),
        (Key::PageUp, Nudge::Up, Nudge::RollRight),
        (Key::PageDown, Nudge::Down, Nudge::RollLeft),
    ];
    for (key, plain, shifted) in table {
        if ui.is_key_pressed(key) {
            let nudge = if io.key_shift() { shifted } else { plain };
            actions.extend(nudge_actions(app, nudge, local));
        }
    }
}

/// The actions one nudge key makes of the selection: its new position and
/// turn as one gesture, or nothing (with the reason in the log) when
/// nothing is selected or the slope limit refuses.
pub fn nudge_actions(app: &App, key: Nudge, local: bool) -> Vec<Action> {
    match nudge_result(app, key, local) {
        Ok((position, ypr)) => vec![Action::GestureSet { position, ypr }, Action::EndGesture],
        Err(_) => Vec::new(),
    }
}

/// What a nudge key makes of the selected placement (position, then yaw,
/// pitch, roll in radians), or why it makes nothing.
pub fn nudge_result(app: &App, key: Nudge, local: bool) -> Result<([f32; 3], [f32; 3]), String> {
    let at = app
        .session
        .selected_transform()
        .ok_or("nothing is selected")?;
    placing::nudge(
        &app.tool_options,
        app.session.world().0,
        &at,
        key,
        app.session.camera().yaw,
        local,
    )
}

pub(crate) fn selection_count(app: &App) -> usize {
    if app.blockout.on {
        return app.blockout.picked().len();
    }
    if app.areas.mode == crate::app::bsp_areas::AreaMode::Geometry {
        return usize::from(app.areas.selected.is_some());
    }
    app.session.selection().len()
        + usize::from(app.session.selected_volume().is_some()
            || app.session.selected_surface().is_some()
            || app.session.selected_nav().is_some()
            || app.session.selected_stood().is_some())
}

pub(crate) fn readout_eye(app: &App) -> Option<[f32; 3]> {
    app.tool_options.shown.map_or_else(|| Some(app.session.camera().eye()), |v| v.eye)
}

/// The UI and tool.readout describe the same displayed picture.
fn readings(app: &App) -> [String; 5] {
    let xyz = |point: Option<[f32; 3]>| point.map_or_else(
        || "—".to_owned(),
        |[x, y, z]| format!("{x:.1}, {y:.1}, {z:.1}"),
    );
    let shown = app.tool_options.shown;
    let pointer = shown.filter(|_| app.tool_options.readout).and_then(|v| v.hit);
    let dimensions = shown.map_or_else(|| "—".to_owned(), |v| {
        let [w, h] = v.pixels;
        format!("{w}×{h}")
    });
    [
        xyz(pointer),
        xyz(readout_eye(app)),
        format!("{:.1} wu/s", app.fly_speed()),
        selection_count(app).to_string(),
        dimensions,
    ]
}

fn full_line([hit, camera, speed, count, size]: &[String; 5]) -> String {
    format!("Pointer {hit}  ·  Camera {camera}  ·  Speed {speed}  ·  {count} selected  ·  {size} px")
}

pub fn readout(app: &App) -> String {
    full_line(&readings(app))
}

const FIELD_GAP: f32 = 16.0;
const VALUE_GAP: f32 = 4.0;

/// Keep complete measurements in priority order. A short measurement
/// can still fit when a longer one has to move to the tooltip.
fn visible_fields(mut room: f32, widths: [f32; 5]) -> [bool; 5] {
    let mut gap = 0.0;
    widths.map(|width| {
        if width + gap > room {
            return false;
        }
        room -= width + gap;
        gap = FIELD_GAP;
        true
    })
}

pub(crate) fn footer_height(app: &App) -> f32 {
    if app.tool_options.readout { 22.0 } else { 0.0 }
}

/// One compact text row in the reserved strip below the map. A narrow
/// viewport keeps the full coordinates and counts available on hover.
pub(super) fn footer(ui: &Ui, app: &App, fonts: &theme::Fonts, rect: super::frame::Rect) {
    if !app.tool_options.readout || app.tool_options.shown.is_none() {
        return;
    }
    let y = rect.pos[1] + rect.size[1] - footer_height(app);
    let _font = ui.push_font(fonts.caption);
    ui.set_cursor_screen_pos([rect.pos[0], y]);
    ui.separator();
    let top = y + ((footer_height(app) - ui.text_line_height()) * 0.5).round();
    ui.set_cursor_screen_pos([rect.pos[0] + 8.0, top]);
    let values = readings(app);
    let labels = ["Pointer", "Camera", "Speed", "selected", "px"];
    let widths = std::array::from_fn(|i| {
        ui.calc_text_size(labels[i])[0] + VALUE_GAP + ui.calc_text_size(&values[i])[0]
    });
    let visible = visible_fields(rect.size[0] - 16.0, widths);
    ui.group(|| {
        bar::action_group_spaced(ui, FIELD_GAP, |row| {
            for (i, value) in values.iter().enumerate().filter(|(i, _)| visible[*i]) {
                let label = (labels[i], None);
                let number = (value.as_str(), Some(theme::TEXT));
                let (left, right) = if i < 3 { (label, number) } else { (number, label) };
                row.item(widths[i], |ui| ui.group(|| {
                    bar::action_group_spaced(ui, VALUE_GAP, |pair| {
                        pair.item(ui.calc_text_size(left.0)[0], |ui| crate::ui::kit::words::readout(ui, left.0, left.1));
                        pair.item(ui.calc_text_size(right.0)[0], |ui| crate::ui::kit::words::readout(ui, right.0, right.1));
                    });
                }));
            }
        });
        if !visible.contains(&true) {
            crate::ui::kit::words::readout(ui, "…", None);
        }
    });
    tips::says(ui, format!("{} · X, Y, Z in world units", full_line(&values)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_are_never_cut_between_axes() {
        let widths = [150.0, 140.0, 85.0, 65.0, 78.0];
        assert_eq!(visible_fields(231.0, widths), [true, false, false, true, false]);
        assert_eq!(visible_fields(230.0, widths), [true, false, false, false, false]);
        assert_eq!(visible_fields(582.0, widths), [true; 5]);
        assert_eq!(visible_fields(0.0, widths), [false; 5]);
    }
}
