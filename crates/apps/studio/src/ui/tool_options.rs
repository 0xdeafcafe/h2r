//! The Level viewport's tool options (docs/tools/scenario-edit/scenario-editor.md,
//! "Tool options"): the Options popover on the toolbar, the nudge keys,
//! and the footer's pointer, camera and speed readout. The switches and
//! what they do are [`crate::viewport::placing`]; `tool.*` drives the
//! same state ([`crate::api`]).

use dear_imgui_rs::{Key, Ui};

use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::viewport::placing::{self, Nudge, ToolOptions};

/// The translate steps the popover offers, in world units.
pub const NUDGE_STEPS: [f32; 6] = [0.01, 0.05, 0.1, 0.25, 0.5, 1.0];
/// The angular steps, in degrees.
pub const ANGLE_NUDGE_STEPS: [f32; 6] = [1.0, 5.0, 15.0, 30.0, 45.0, 90.0];

/// The toolbar's Options button and its popover. Returns whether the
/// button is hovered, for the status bar's hint.
pub(super) fn button(ui: &Ui, app: &mut App) -> bool {
    if ui.button_with_size(
        format!("{}##tool-options", icon::SLIDERS),
        [theme::TOOL_BUTTON, ui.frame_height()],
    ) {
        ui.open_popup("tool-options");
    }
    let hovered = ui.is_item_hovered();
    ui.set_item_tooltip("Tool options: nudge steps, gravity, snaps and random turns");
    if let Some(_popup) = ui.begin_popup("tool-options") {
        controls(ui, &mut app.tool_options);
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

fn controls(ui: &Ui, o: &mut ToolOptions) {
    ui.text_disabled("Nudge keys (arrows, PgUp, PgDn; Shift turns)");
    ui.align_text_to_frame_padding();
    ui.text("Translate");
    ui.same_line();
    step_combo(ui, "nudge", " u", &mut o.nudge, &NUDGE_STEPS);
    ui.same_line();
    ui.text("Angular");
    ui.same_line();
    step_combo(ui, "angle-nudge", "°", &mut o.angle_nudge, &ANGLE_NUDGE_STEPS);
    ui.separator();
    theme::checkbox(ui, &"Gravity", &mut o.gravity);
    ui.set_item_tooltip("A new entry, and a nudged one, rests on the surface below it");
    ui.align_text_to_frame_padding();
    ui.text("Max nudge slope");
    ui.same_line();
    ui.set_next_item_width(80.0);
    if ui.input_float("°##max-slope", &mut o.max_slope) {
        o.max_slope = if o.max_slope.is_finite() { o.max_slope.clamp(0.0, 90.0) } else { 45.0 };
    }
    ui.set_item_tooltip("With gravity, a nudge onto a surface steeper than this is refused");
    theme::checkbox(ui, &"Snap to markers", &mut o.snap_markers);
    ui.set_item_tooltip("A new entry near a placement's marker goes onto it");
    theme::checkbox(ui, &"Snap to normal", &mut o.snap_normal);
    ui.set_item_tooltip("A new entry tilts to the surface's normal");
    ui.separator();
    ui.text_disabled("Random on create");
    for (axis, name) in ["Yaw", "Pitch", "Roll"].into_iter().enumerate() {
        if axis != 0 {
            ui.same_line();
        }
        theme::checkbox(ui, &format!("{name}##random-{axis}"), &mut o.random[axis]);
    }
    ui.separator();
    theme::checkbox(ui, &"Pointer, camera and speed readout", &mut o.readout);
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

/// The readout's text: where the cursor meets the level (left out when it
/// meets nothing), the camera and its fly speed, one decimal each,
/// separated by ` · `.
pub fn readout(app: &App) -> String {
    let at = |p: [f32; 3]| format!("{:.1}, {:.1}, {:.1}", p[0], p[1], p[2]);
    let mut parts = Vec::new();
    if let Some(pointer) = app.tool_options.pointer {
        parts.push(format!("pointer {}", at(pointer)));
    }
    parts.push(format!("camera {}", at(app.session.camera().eye())));
    parts.push(format!("speed {:.1} u/s", app.fly_speed()));
    parts.join(" \u{b7} ")
}

/// The footer over the bottom-left of the viewport's picture
/// (`rect`: x, y, width, height): the readout as a plain dim line.
pub(super) fn footer(ui: &Ui, app: &App, rect: Option<[f32; 4]>) {
    let Some([x, y, _, h]) = rect else { return };
    if !app.tool_options.readout {
        return;
    }
    ui.get_window_draw_list()
        .add_text([x + 8.0, y + h - 20.0], theme::DIM, readout(app));
}

/// [`footer`] as a plate (`theme::plate_text`) 8 pt in from the corner.
#[allow(dead_code)]
pub(super) fn footer_plate(ui: &Ui, app: &App, rect: Option<[f32; 4]>, fonts: &theme::Fonts) {
    let Some([x, y, _, h]) = rect else { return };
    if !app.tool_options.readout {
        return;
    }
    let plate_h = theme::CAPTION_SIZE + 6.0;
    theme::plate_text(&ui.get_window_draw_list(), fonts, [x + 8.0, y + h - 8.0 - plate_h], &readout(app));
}
