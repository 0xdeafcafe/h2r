//! The Level viewport's tool options (docs/tools/scenario-edit/scenario-editor.md,
//! "Tool options"): the Options popover on the toolbar, the nudge keys,
//! and the footer's pointer, camera and speed readout. The switches and
//! what they do are [`crate::viewport::placing`]; `tool.*` drives the
//! same state ([`crate::api`]).

use dear_imgui_rs::{Key, Ui};

use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::viewport::placing::{self, Nudge};
use crate::viewport::{GizmoOp, ViewportView};

/// The translate steps the popover offers, in world units.
pub const NUDGE_STEPS: [f32; 6] = [0.01, 0.05, 0.1, 0.25, 0.5, 1.0];
/// The angular steps, in degrees.
pub const ANGLE_NUDGE_STEPS: [f32; 6] = [1.0, 5.0, 15.0, 30.0, 45.0, 90.0];

/// The toolbar's Options button and its popover. Returns whether the
/// button is hovered, for the status bar's hint.
pub(super) fn button(ui: &Ui, app: &mut App, viewport: &mut ViewportView) -> bool {
    if super::controls::tool(ui, icon::SLIDERS, "tool-options", false, true) {
        ui.open_popup("tool-options");
    }
    let hovered = ui.is_item_hovered();
    ui.set_item_tooltip("Tool options: nudge steps, gravity, snaps and random turns");
    if let Some(_popup) = ui.begin_popup("tool-options") {
        controls(ui, app, viewport);
    }
    hovered
}

fn step_combo(ui: &Ui, id: &str, suffix: &str, value: &mut f32, steps: &[f32]) {
    if let Some(_combo) = theme::combo(ui, &format!("##{id}"), &format!("{value}{suffix}"), 80.0) {
        for &s in steps {
            if ui.selectable_config(format!("{s}{suffix}")).selected(s == *value).build() {
                *value = s;
            }
        }
    }
}

/// The same live settings as Options on the World toolbar.
pub(super) fn placement_group(ui: &Ui, app: &mut App, viewport: &mut ViewportView) {
    if theme::fold(ui, "Placement tool", false) {
        controls(ui, app, viewport);
    }
}

fn controls(ui: &Ui, app: &mut App, viewport: &mut ViewportView) {
    let o = &mut app.tool_options;
    let _density = theme::density(ui, theme::Density::Compact);
    let col = ui.cursor_pos()[0] + 108.0;
    ui.align_text_to_frame_padding();
    ui.text("Nudge");
    ui.set_item_tooltip("Arrows move, PgUp and PgDn raise or lower. Hold Shift to turn");
    ui.same_line_with_pos(col);
    step_combo(ui, "nudge", " wu", &mut o.nudge, &NUDGE_STEPS);
    ui.set_item_tooltip("Translation step");
    ui.same_line();
    step_combo(ui, "angle-nudge", "°", &mut o.angle_nudge, &ANGLE_NUDGE_STEPS);
    ui.set_item_tooltip("Rotation step");

    ui.align_text_to_frame_padding();
    ui.text("Handles");
    ui.same_line_with_pos(col);
    let ops = [GizmoOp::Translate, GizmoOp::Rotate, GizmoOp::Scale];
    let active = ops.iter().position(|op| *op == viewport.op).unwrap_or(0);
    if let Some(i) = super::controls::segmented(ui, &["Move", "Rotate", "Scale"], "placement-gizmo", active) {
        viewport.op = ops[i];
    }
    theme::checkbox(ui, "Local axes", &mut viewport.local);
    ui.same_line_with_pos(col);
    theme::checkbox(ui, "Grid snap", &mut viewport.snap.grid);
    ui.same_line();
    theme::checkbox(ui, "Angle snap", &mut viewport.snap.angle);

    theme::checkbox(ui, "Gravity", &mut o.gravity);
    ui.set_item_tooltip("A new entry, and a nudged one, rests on the surface below it");
    ui.same_line_with_pos(col);
    ui.align_text_to_frame_padding();
    ui.text("Max slope");
    ui.same_line();
    if theme::number_f32(ui, "max-nudge-slope", &mut o.max_slope, 48.0, 0.5, 1) {
        o.max_slope = if o.max_slope.is_finite() { o.max_slope.clamp(0.0, 90.0) } else { 45.0 };
    }
    ui.set_item_tooltip("With gravity, a nudge onto a surface steeper than this is refused");
    ui.same_line();
    ui.text_disabled("°");

    ui.align_text_to_frame_padding();
    ui.text("Snap to");
    ui.same_line_with_pos(col);
    theme::checkbox(ui, "Markers", &mut o.snap_markers);
    ui.set_item_tooltip("A new entry near a placement's marker goes onto it");
    ui.same_line();
    theme::checkbox(ui, "Normal", &mut o.snap_normal);
    ui.set_item_tooltip("A new entry tilts to the surface's normal");

    ui.align_text_to_frame_padding();
    ui.text("Random on create");
    ui.same_line_with_pos(col);
    for (axis, name) in ["Yaw", "Pitch", "Roll"].into_iter().enumerate() {
        if axis != 0 {
            ui.same_line();
        }
        theme::checkbox(ui, &format!("{name}##random-{axis}"), &mut o.random[axis]);
    }
    theme::checkbox(ui, "Viewport status line", &mut o.readout);
    let mut transparent = app.layers.transparent_geometry;
    if theme::checkbox(ui, "Transparent geometry", &mut transparent) {
        let mut layers = app.layers.clone();
        layers.transparent_geometry = transparent;
        app.dispatch(Action::SetLayers(layers));
    }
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
        return app.blockout_picked().len();
    }
    if app.areas.mode == crate::app::bsp_areas::AreaMode::Geometry {
        return usize::from(app.areas.selected.is_some());
    }
    app.session.selection().len()
        + usize::from(app.session.selected_volume().is_some()
            || app.session.selected_surface().is_some()
            || app.session.selected_nav().is_some())
}

pub(crate) fn readout_eye(app: &App) -> Option<[f32; 3]> {
    app.tool_options.shown.map_or_else(|| Some(app.session.camera().eye()), |v| v.eye)
}

/// The UI and tool.readout describe the same displayed picture.
pub fn readout(app: &App) -> String {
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
    format!(
        "Pointer {}  ·  Camera {}  ·  Speed {:.1} wu/s  ·  {} selected  ·  {} px",
        xyz(pointer), xyz(readout_eye(app)), app.fly_speed(), selection_count(app), dimensions,
    )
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
    ui.set_cursor_screen_pos([rect.pos[0] + 6.0, y + 4.0]);
    let line = readout(app);
    let display = super::controls::fit_text(ui, &line, (rect.size[0] - 12.0).max(1.0));
    super::controls::readout(ui, &display, None);
    ui.set_item_tooltip(format!("{line} · X, Y, Z in world units"));
}
