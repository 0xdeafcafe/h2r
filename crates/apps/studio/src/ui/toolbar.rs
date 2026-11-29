//! Map viewport tools. The labels behind the glyphs are stable script targets.

use dear_imgui_rs::{SliderFlags, StyleColor, StyleVar, Ui};

use super::layers;
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::{Action, App};
use crate::camera::{MAX_SPEED, MIN_SPEED};
use crate::play::{Play, presence::CameraMode};
use crate::theme::{self, icon};
use crate::viewport::tools::PLACEABLE;
use crate::viewport::{ANGLE_STEPS, GRID_STEPS, GizmoOp, ViewportView};

pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    actions: &mut Vec<Action>,
    hint: &mut Option<String>,
) {
    let _padding = ui.push_style_var(StyleVar::FramePadding([6.0, 4.0]));
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    ui.dummy([0.0, 2.0]);
    edit_tools(ui, app, viewport, actions, hint, right);
    next_group(ui, right, 155.0);
    ui.group(|| {
        if button(ui, hint, icon::MAXIMIZE, "Frame map (Home)", false) {
            actions.push(Action::FrameAll);
        }
        ui.same_line();
        if button(ui, hint, icon::FOCUS, "Frame selection (F)", false) {
            actions.push(Action::FocusSelected);
        }
        ui.same_line();
        ui.set_next_item_width(76.0);
        let mut speed = app.fly_speed();
        if ui
            .slider_config("##Fly speed", MIN_SPEED, MAX_SPEED)
            .display_format(dear_imgui_rs::NumericFormat::new("%.1f u/s").expect("a valid float format"))
            .flags(SliderFlags::LOGARITHMIC | SliderFlags::ALWAYS_CLAMP)
            .build(&mut speed)
        {
            actions.push(Action::SetFlySpeed(speed));
        }
        describe(ui, hint, "Fly speed (wheel while flying)");
    });

    next_group(ui, right, 40.0);
    let building = app.ground_state() == crate::app::ground::GroundState::Building;
    if button(ui, hint, icon::FLAG, "Build AI ground", building) {
        actions.push(Action::BuildGround);
    }

    next_group(ui, right, 124.0);
    ui.set_next_item_width(124.0);
    let mode = app.pairing.camera.mode;
    if let Some(_combo) = ui.begin_combo("##Camera mode", mode.label()) {
        for choice in CameraMode::ALL {
            if ui
                .selectable_config(choice.label())
                .selected(choice == mode)
                .build()
                && let Err(why) = Play::set_camera_mode(app, choice)
            {
                app.error(why);
            }
        }
    }
    describe(ui, hint, "Viewport camera mode");

    next_group(ui, right, 132.0);
    ui.set_next_item_width(132.0);
    if let Some(_combo) = ui.begin_combo("##Lighting", app.lighting.name()) {
        for choice in scenario_edit::native_view::Lighting::ALL {
            if ui
                .selectable_config(choice.name())
                .selected(choice == app.lighting)
                .build()
            {
                actions.push(Action::SetLighting(choice));
            }
        }
    }
    describe(ui, hint, "Lighting: what the level is drawn with");
}

/// The editing tools the viewport and the Game panel's picture share
/// (docs/editor/game-view.md, "Editing in the panel"): the gizmo's
/// operation and axes, snapping, placing and drawing, delete and
/// duplicate, and what is shown. Both surfaces' presses go to the same
/// [`ViewportView::tool_input`]. `right` is the row's right edge.
pub(super) fn edit_tools(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    actions: &mut Vec<Action>,
    hint: &mut Option<String>,
    right: f32,
) {
    // What a click does: move objects, or pick a BSP area and edit its
    // geometry. The active one is the accent button.
    ui.group(|| {
        for (index, mode) in AreaMode::ALL.into_iter().enumerate() {
            if index != 0 {
                ui.same_line();
            }
            let on = app.areas.mode == mode;
            let glyph = match mode {
                AreaMode::Objects => "Objects",
                AreaMode::Geometry => "Geometry",
            };
            if button(ui, hint, glyph, mode.hint(), on) && !on {
                actions.push(Action::Area(AreaAction::Mode(mode)));
            }
        }
    });
    next_group(ui, right, 190.0);
    ui.group(|| {
        for (index, (op, glyph, name)) in [
            (GizmoOp::Translate, icon::MOVE, "Move (W)"),
            (GizmoOp::Rotate, icon::ROTATE, "Rotate (E)"),
            (GizmoOp::Scale, icon::MAXIMIZE, "Scale (R)"),
        ]
        .into_iter()
        .enumerate()
        {
            if index != 0 {
                ui.same_line();
            }
            if button(ui, hint, glyph, name, viewport.op == op) {
                viewport.op = op;
            }
        }
        ui.same_line();
        let axes = if viewport.local {
            "Local axes (X)"
        } else {
            "World axes (X)"
        };
        let glyph = if viewport.local {
            icon::BOX
        } else {
            icon::CROSSHAIR
        };
        if button(ui, hint, glyph, axes, viewport.local) {
            viewport.local = !viewport.local;
        }
    });

    next_group(ui, right, 207.0);
    ui.group(|| {
        let snap = &mut viewport.snap;
        if button(ui, hint, "# ", "Toggle grid snapping", snap.grid) {
            snap.grid = !snap.grid;
        }
        ui.same_line();
        if step(ui, hint, "Grid step", "", &mut snap.grid_step, &GRID_STEPS) {
            snap.grid = true;
        }
        ui.same_line();
        if button(ui, hint, "∠", "Toggle angle snapping", snap.angle) {
            snap.angle = !snap.angle;
        }
        ui.same_line();
        if step(
            ui,
            hint,
            "Angle step",
            "°",
            &mut snap.angle_step,
            &ANGLE_STEPS,
        ) {
            snap.angle = true;
        }
    });

    next_group(ui, right, 236.0);
    ui.group(|| {
        place_menu(ui, app, viewport, hint);
        ui.same_line();
        let refusal = app
            .session
            .volume_add_refusal(scenario_edit::volumes::VolumeKind::Trigger);
        let off = ui.begin_disabled_with_cond(refusal.is_some());
        if button(ui, hint, icon::BOX, "Draw trigger volume", viewport.drawing_volume) {
            if viewport.drawing_volume {
                viewport.disarm();
            } else {
                viewport.arm_volume();
            }
        }
        drop(off);
        ui.same_line();
        let any = !app.session.selection().is_empty() || app.session.selected_volume().is_some();
        let off = ui.begin_disabled_with_cond(!any);
        if button(ui, hint, icon::TRASH, "Delete (Del)", false) {
            actions.push(Action::Delete);
        }
        drop(off);
        ui.same_line();
        let off = ui.begin_disabled_with_cond(app.session.selection().is_empty());
        if button(ui, hint, icon::COPY, "Duplicate (Ctrl+D)", false) {
            actions.push(Action::Duplicate);
        }
        drop(off);
    });

    next_group(ui, right, 76.0);
    if layers::show_button(ui, app, actions) {
        *hint = Some("Choose what the viewport shows".to_owned());
    }
    ui.same_line();
    if super::tool_options::button(ui, app) {
        *hint = Some("Nudge steps, gravity, snaps and random turns".to_owned());
    }
}

/// The Place menu: arm placing a new entry of a block (a spawn point, a
/// netgame flag, an object from its palette) at the next click on the
/// level.
fn place_menu(ui: &Ui, app: &App, viewport: &mut ViewportView, hint: &mut Option<String>) {
    let armed = viewport.placing.map(|(kind, _)| kind);
    let label = PLACEABLE
        .iter()
        .find(|(kind, _)| Some(*kind) == armed)
        .map_or("Place", |(_, name)| name);
    ui.set_next_item_width(120.0);
    let tone = armed.is_some().then(|| ui.push_style_color(StyleColor::FrameBg, theme::ACCENT));
    let combo = ui.begin_combo("##Place", format!("{} {label}", icon::PLUS));
    drop(tone);
    if let Some(_combo) = combo {
        for (kind, name) in PLACEABLE {
            let refusal = app.session.add_refusal(kind);
            let off = ui.begin_disabled_with_cond(refusal.is_some());
            if ui.selectable_config(name).selected(armed == Some(kind)).build() {
                viewport.arm_place(kind, None);
            }
            drop(off);
            if let Some(why) = refusal {
                ui.set_item_tooltip(why);
            }
        }
    }
    describe(ui, hint, "Place at the next click on the level");
}

fn next_group(ui: &Ui, right: f32, width: f32) {
    if ui.item_rect_max()[0] + width + 14.0 <= right {
        ui.same_line_with_spacing(0.0, 14.0);
    }
}

fn button(ui: &Ui, hint: &mut Option<String>, glyph: &str, name: &str, active: bool) -> bool {
    let tone = active.then(|| ui.push_style_color(StyleColor::Button, theme::ACCENT));
    let clicked = ui.button(format!("{glyph}##{name}"));
    drop(tone);
    describe(ui, hint, name);
    clicked
}

fn step(
    ui: &Ui,
    hint: &mut Option<String>,
    name: &str,
    suffix: &str,
    value: &mut f32,
    steps: &[f32],
) -> bool {
    ui.set_next_item_width(60.0);
    let combo = ui.begin_combo(format!("##{name}"), format!("{value}{suffix}"));
    let mut changed = false;
    if let Some(_combo) = combo {
        for &s in steps {
            if ui
                .selectable_config(format!("{s}{suffix}"))
                .selected(s == *value)
                .build()
            {
                *value = s;
                changed = true;
            }
        }
    }
    describe(ui, hint, name);
    changed
}

fn describe(ui: &Ui, hint: &mut Option<String>, text: &str) {
    if ui.is_item_hovered() {
        *hint = Some(text.to_owned());
    }
    ui.set_item_tooltip(text);
}
