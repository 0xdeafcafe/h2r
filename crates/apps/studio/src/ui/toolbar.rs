//! The labelled tools shared by the scenario canvas and the test preview.
//! Secondary tools sit in More. See docs/apps/studio/frame.md.

use dear_imgui_rs::{SliderFlags, Ui};

use super::{controls, layers};
use crate::app::blockout_tools;
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::{Action, App};
use crate::camera::{MAX_SPEED, MIN_SPEED};
use crate::play::{Play, presence::CameraMode};
use crate::theme::{self, icon};
use crate::viewport::tools::PLACEABLE;
use crate::viewport::{ANGLE_STEPS, GRID_STEPS, GizmoOp, ViewportView};

/// One button of the row, in the row's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    /// What a click does: move objects, or pick a BSP area and edit its
    /// geometry (`app::bsp_areas`). The active mode stays selected.
    Objects,
    Geometry,
    /// Block-out mode: the level's brushes on a grid (`app::blockout`).
    Blockout,
    /// New block-out brushes subtract: form cut (`Blockout::new_cut`).
    BlockoutCut,
    /// The block-out brush tool the next gesture draws with: a list.
    BlockoutBrush,
    /// The Plan tool: marks drawn on the draft (`app::plan_marks`).
    BlockoutPlan,
    Move,
    Rotate,
    Scale,
    Axes,
    Snap,
    Options,
    Place,
    Volume,
    Delete,
    Duplicate,
    Show,
    FrameMap,
    FrameSelection,
    Speed,
    Camera,
    Shading,
    Ground,
    /// A click on the World's picture picks what is under it
    /// (docs/apps/studio/inspect.md, "Pick anything") and hops to it.
    Inspect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(test)]
enum Group {
    Mode,
    Transform,
    Snap,
    Place,
    View,
}

impl Tool {
    const ALL: [Tool; 24] = [
        Tool::Objects,
        Tool::Geometry,
        Tool::Blockout,
        Tool::BlockoutCut,
        Tool::BlockoutBrush,
        Tool::BlockoutPlan,
        Tool::Move,
        Tool::Rotate,
        Tool::Scale,
        Tool::Axes,
        Tool::Snap,
        Tool::Options,
        Tool::Place,
        Tool::Volume,
        Tool::Delete,
        Tool::Duplicate,
        Tool::Show,
        Tool::FrameMap,
        Tool::FrameSelection,
        Tool::Speed,
        Tool::Camera,
        Tool::Shading,
        Tool::Ground,
        Tool::Inspect,
    ];

    #[cfg(test)]
    fn group(self) -> Group {
        match self {
            Tool::Objects | Tool::Geometry | Tool::Blockout | Tool::BlockoutCut | Tool::BlockoutBrush | Tool::BlockoutPlan => Group::Mode,
            Tool::Move | Tool::Rotate | Tool::Scale | Tool::Axes => Group::Transform,
            Tool::Snap | Tool::Options => Group::Snap,
            Tool::Place | Tool::Volume | Tool::Delete | Tool::Duplicate => Group::Place,
            Tool::Show
            | Tool::FrameMap
            | Tool::FrameSelection
            | Tool::Speed
            | Tool::Camera
            | Tool::Shading
            | Tool::Ground
            | Tool::Inspect => Group::View,
        }
    }

    /// The tool's name beside its button in the overflow list.
    fn title(self) -> &'static str {
        match self {
            Tool::Objects => "Move objects",
            Tool::Geometry => "Edit area geometry",
            Tool::Blockout => "Block-out: lay brushes on a grid",
            Tool::BlockoutCut => "Block-out: new brushes cut",
            Tool::BlockoutBrush => "Block-out: brush tool",
            Tool::BlockoutPlan => "Block-out: draw the plan",
            Tool::Move => "Move",
            Tool::Rotate => "Rotate",
            Tool::Scale => "Scale",
            Tool::Axes => "Local axes",
            Tool::Snap => "Snap",
            Tool::Options => "Tool options",
            Tool::Place => "Place",
            Tool::Volume => "Trigger volume",
            Tool::Delete => "Delete",
            Tool::Duplicate => "Duplicate",
            Tool::Show => "Show",
            Tool::FrameMap => "Frame map",
            Tool::FrameSelection => "Frame selection",
            Tool::Speed => "Camera speed",
            Tool::Camera => "Camera mode",
            Tool::Shading => "Shading",
            Tool::Ground => "Build AI ground",
            Tool::Inspect => "Inspect: a click picks what is under it",
        }
    }
}

/// What the strip's More list asked for in a narrow pane.
#[derive(Default)]
pub(super) struct Asked {
    pub find: bool,
    pub bsps: bool,
}

/// The viewport's row: every tool, from the cursor to `right` (a screen x).
/// `narrow` (under 420 pt) is the one-row strip: icon tools for Select,
/// Move and Rotate, and More holding the rest, Find placements and BSPs.
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    actions: &mut Vec<Action>,
    hint: &mut Option<String>,
    right: f32,
    narrow: bool,
) -> Asked {
    let mut asked = Asked::default();
    const COMMON: &[Tool] = &[Tool::Objects, Tool::Move, Tool::Rotate, Tool::Place, Tool::Show];
    const BLOCKOUT: &[Tool] = &[Tool::Blockout, Tool::BlockoutBrush, Tool::BlockoutCut, Tool::BlockoutPlan];
    let spacing = ui.clone_style().item_spacing()[0];
    let more = controls::menu_width(ui, "More") - spacing;
    let available = (right - ui.cursor_screen_pos()[0] - more).max(0.0);
    // Width helpers include the normal item gap. A group boundary replaces
    // that gap with the rule and both of its margins.
    let rule_extra = controls::strip_rule_width() - spacing;
    let blockout_width = controls::button_width(ui, "Blockout")
        + controls::menu_width(ui, &brush_label(&app.blockout.tool))
        + controls::switch_width(ui, "Cut brush") + spacing
        + controls::button_width(ui, "Plan")
        + rule_extra;
    let extra: &[Tool] = if app.blockout.on && !narrow
        && available >= blockout_width + controls::button_width(ui, "Select")
    {
        BLOCKOUT
    } else {
        &[]
    };
    let mut room = available - if extra.is_empty() { 0.0 } else { blockout_width };
    let shown = if narrow {
        ((room / (theme::control_h() + spacing)).floor() as usize).min(3)
    } else {
        ["Select", "Move", "Rotate", "Add placement…", "Overlays…"].into_iter()
            .enumerate()
            .take_while(|(i, label)| {
                room -= controls::button_width(ui, label);
                if matches!(*i, 1 | 3) {
                    room -= rule_extra;
                }
                room >= 0.0
            })
            .count()
    };
    let common = &COMMON[..shown];
    // The groups of the strip: Select | Move Rotate | Add placement…, then
    // Overlays… and More at the right edge, a rule between the groups.
    let group_of = |tool: Tool| match tool {
        Tool::Objects => 0,
        Tool::Move | Tool::Rotate => 1,
        _ => 2,
    };
    let mut drawn = false;
    let mut last_group = 0;
    for &tool in common.iter().filter(|&&tool| tool != Tool::Show) {
        if drawn {
            if narrow || group_of(tool) == last_group {
                ui.same_line();
            } else {
                controls::strip_rule(ui);
            }
        }
        drawn = true;
        last_group = group_of(tool);
        match tool {
            Tool::Objects if narrow => draw_tool(ui, app, viewport, actions, hint, Tool::Objects),
            Tool::Move | Tool::Rotate if narrow => draw_tool(ui, app, viewport, actions, hint, tool),
            Tool::Objects => {
                if controls::named_tool(ui, "Select", "area-objects", app.areas.mode == AreaMode::Objects) {
                    actions.push(Action::Area(AreaAction::Mode(AreaMode::Objects)));
                }
                describe(ui, hint, "Select objects, spawns and volumes");
            }
            Tool::Move | Tool::Rotate => {
                let (label, id, op, tip) = if tool == Tool::Move {
                    ("Move", "toolbar-transform-0", GizmoOp::Translate, "Move (W)")
                } else {
                    ("Rotate", "toolbar-transform-1", GizmoOp::Rotate, "Rotate (E)")
                };
                if controls::named_tool(ui, label, id, viewport.op == op) {
                    viewport.op = op;
                }
                describe(ui, hint, tip);
            }
            _ => draw_tool(ui, app, viewport, actions, hint, tool),
        }
    }
    for (i, &tool) in extra.iter().enumerate() {
        if drawn && i == 0 {
            controls::strip_rule(ui);
        } else if drawn {
            ui.same_line();
        }
        drawn = true;
        draw_tool(ui, app, viewport, actions, hint, tool);
    }
    // Overlays… and More sit at the right edge when there is room for both.
    let overlays = common.contains(&Tool::Show);
    let right_width = more + if overlays { controls::button_width(ui, "Overlays…") } else { 0.0 };
    let at = right - right_width;
    if drawn && at >= ui.item_rect_max()[0] + spacing {
        ui.same_line_with_pos(at - ui.window_pos()[0] + ui.scroll_x());
    } else if drawn {
        ui.same_line();
    }
    if overlays {
        draw_tool(ui, app, viewport, actions, hint, Tool::Show);
        ui.same_line();
    }
    if let Some(_popup) = controls::menu(ui, "More", "toolbar-more", "Additional viewport tools") {
        if narrow {
            if (app.session.is_open() || app.loaded_halo1().is_some()) && ui.menu_item("Find placements…###more-find") {
                asked.find = true;
            }
            if (app.session.is_open() || app.loaded_halo1().is_some())
                && !app.bsp_groups().is_empty()
                && ui.menu_item("BSPs…###more-bsps")
            {
                asked.bsps = true;
            }
        }
        if app.session.is_open()
            && app.loaded_halo1().is_none()
            && ui.menu_item("Add map text…###add-map-text")
        {
            viewport.arm_map_text(app);
        }
        if app.loaded_halo1().is_none()
            && let Some(map) = crate::app::places::here_map(app)
            && ui.menu_item("New map tag…###new-map-tag")
        {
            super::new_tag::open(app, crate::app::assets::NewTagScope::Map(map));
        }
        for tool in Tool::ALL.into_iter().filter(|tool| !common.contains(tool) && !extra.contains(tool)) {
            draw_tool(ui, app, viewport, actions, hint, tool);
            if !matches!(tool, Tool::Place | Tool::Show | Tool::Blockout | Tool::BlockoutBrush | Tool::BlockoutCut | Tool::BlockoutPlan) {
                ui.same_line();
                ui.text(tool.title());
            }
        }
    }
    asked
}

fn brush_label(tool: &str) -> String {
    let mut chars = tool.chars();
    chars.next().map_or_else(|| "Brush".to_owned(), |first| {
        format!("Brush · {}{}", first.to_uppercase(), chars.as_str())
    })
}

fn draw_tool(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    actions: &mut Vec<Action>,
    hint: &mut Option<String>,
    tool: Tool,
) {
    match tool {
        Tool::Objects | Tool::Geometry => {
            let mode = if tool == Tool::Objects { AreaMode::Objects } else { AreaMode::Geometry };
            let glyph = if tool == Tool::Objects { icon::CROSSHAIR } else { icon::BOX };
            let on = app.areas.mode == mode;
            let id = if tool == Tool::Objects { "##area-objects" } else { "##area-geometry" };
            if button(ui, hint, glyph, id, mode.hint(), on) && !on {
                actions.push(Action::Area(AreaAction::Mode(mode)));
            }
        }
        Tool::Blockout => {
            let on = app.blockout.on;
            let tip = "Block-out: drag on the grid to place a box, click a brush to pick it";
            if controls::named_tool(ui, "Blockout", "blockout-mode", on) {
                if let Err(e) = app.blockout_set_mode(!on, None) {
                    app.info(format!("block-out: {}", e.message));
                }
            }
            describe(ui, hint, tip);
        }
        Tool::BlockoutCut => {
            let off = ui.begin_disabled_with_cond(!app.blockout.on);
            controls::toggle(ui, "Cut brush", "blockout-cut", &mut app.blockout.new_cut);
            describe(ui, hint, "New brushes cut a hole in the geometry");
            drop(off);
        }
        Tool::BlockoutPlan => {
            let off = ui.begin_disabled_with_cond(!app.blockout.on);
            let on = app.plan.tool.kind.is_some();
            if controls::named_tool(ui, "Plan", "blockout-plan-tool", on) {
                let kind = if on { None } else { Some(plan_gen::Section::Regions) };
                app.plan_tool(kind);
            }
            describe(ui, hint, "Plan: draw regions, paths and points on the top view");
            drop(off);
        }
        Tool::BlockoutBrush => {
            let _off = ui.begin_disabled_with_cond(!app.blockout.on);
            if let Some(_popup) = controls::menu(ui, &brush_label(&app.blockout.tool), "blockout-brush", "Choose a brush shape") {
                for name in blockout_tools::TOOLS {
                    if ui.selectable_config(name).selected(app.blockout.tool == name).build() {
                        app.blockout.tool = name.to_owned();
                        ui.close_current_popup();
                    }
                }
            }
        }
        Tool::Move => gizmo(ui, viewport, hint, GizmoOp::Translate, icon::MOVE, "Move (W)"),
        Tool::Rotate => gizmo(ui, viewport, hint, GizmoOp::Rotate, icon::ROTATE, "Rotate (E)"),
        Tool::Scale => gizmo(ui, viewport, hint, GizmoOp::Scale, icon::MAXIMIZE, "Scale (R)"),
        Tool::Axes => {
            let (glyph, name) = if viewport.local {
                (icon::BOX, "Local axes (X)")
            } else {
                (icon::CROSSHAIR, "World axes (X)")
            };
            if button(ui, hint, glyph, name, name, viewport.local) {
                viewport.local = !viewport.local;
            }
        }
        Tool::Inspect => {
            let on = app.pairing.inspect.on;
            let tip = "Inspect: a click on the picture picks what is under it (Shift: the pixel)";
            if button(ui, hint, icon::EYE, "##inspect-tool", tip, on) {
                app.pairing.inspect.on = !on;
            }
        }
        Tool::Snap => snap(ui, viewport, hint),
        Tool::Options => {
            if super::tool_options::button(ui, app) {
                *hint = Some("Nudge steps, gravity, snaps and random turns".to_owned());
            }
        }
        Tool::Place => place(ui, app, viewport, hint),
        Tool::Volume => {
            let refusal = app
                .session
                .volume_add_refusal(scenario_edit::volumes::VolumeKind::Trigger);
            let off = ui.begin_disabled_with_cond(refusal.is_some());
            let name = "Draw trigger volume";
            if button(ui, hint, icon::BOX, name, name, viewport.drawing_volume) {
                if viewport.drawing_volume {
                    viewport.disarm();
                } else {
                    viewport.arm_volume();
                }
            }
            drop(off);
        }
        Tool::Delete => {
            let any =
                !app.session.selection().is_empty() || app.session.selected_volume().is_some();
            let off = ui.begin_disabled_with_cond(!any);
            if button(ui, hint, icon::TRASH, "Delete (Del)", "Delete (Del)", false) {
                actions.push(Action::Delete);
            }
            drop(off);
        }
        Tool::Duplicate => {
            let off = ui.begin_disabled_with_cond(app.session.selection().is_empty());
            let name = "Duplicate (Ctrl+D)";
            if button(ui, hint, icon::COPY, name, name, false) {
                actions.push(Action::Duplicate);
            }
            drop(off);
        }
        Tool::Show => {
            if layers::show_button(ui, app, actions) {
                *hint = Some("Choose what the viewport shows".to_owned());
            }
        }
        Tool::FrameMap => {
            let name = "Frame map (Home)";
            if button(ui, hint, icon::MAXIMIZE, name, name, false) {
                actions.push(Action::FrameAll);
            }
        }
        Tool::FrameSelection => {
            let name = "Frame selection (F)";
            if button(ui, hint, icon::FOCUS, name, name, false) {
                actions.push(Action::FocusSelected);
            }
        }
        Tool::Speed => speed(ui, app, actions, hint),
        Tool::Camera => camera(ui, app, hint),
        Tool::Shading => shading(ui, app, actions, hint),
        Tool::Ground => {
            let building = app.ground_state() == crate::app::ground::GroundState::Building;
            let name = "Build AI ground";
            if button(ui, hint, icon::FLAG, name, name, building) {
                actions.push(Action::BuildGround);
            }
        }
    }
}

fn gizmo(
    ui: &Ui,
    viewport: &mut ViewportView,
    hint: &mut Option<String>,
    op: GizmoOp,
    glyph: &str,
    name: &str,
) {
    if button(ui, hint, glyph, name, name, viewport.op == op) {
        viewport.op = op;
    }
}

/// The snap button's tooltip: what is on, with its step.
fn snap_tip(grid: Option<f32>, angle: Option<f32>) -> String {
    match (grid, angle) {
        (None, None) => "Snap: off".to_owned(),
        (Some(grid), None) => format!("Snap: grid {grid}"),
        (None, Some(angle)) => format!("Snap: angle {angle}°"),
        (Some(grid), Some(angle)) => format!("Snap: grid {grid}, angle {angle}°"),
    }
}

/// Grid and angle snapping: one button, lit while either is on, and one
/// popover with both switches and their steps. Picking a step turns its
/// snapping on.
fn snap(ui: &Ui, viewport: &mut ViewportView, hint: &mut Option<String>) {
    let snap = &mut viewport.snap;
    let tip = snap_tip(
        snap.grid.then_some(snap.grid_step),
        snap.angle.then_some(snap.angle_step),
    );
    // The space keeps the glyph out of Dear ImGui's `###`.
    if list_button(ui, hint, "# ", "Snap", &tip, snap.grid || snap.angle) {
        ui.open_popup("##toolbar-snap");
    }
    if let Some(_popup) = ui.begin_popup("##toolbar-snap") {
        controls::toggle(ui, "Grid", "Toggle grid snapping", &mut snap.grid);
        ui.same_line_with_pos(theme::TOOL_POPOVER_LABEL);
        if step(ui, hint, "Grid step", "", &mut snap.grid_step, &GRID_STEPS) {
            snap.grid = true;
        }
        controls::toggle(ui, "Angle", "Toggle angle snapping", &mut snap.angle);
        ui.same_line_with_pos(theme::TOOL_POPOVER_LABEL);
        if step(ui, hint, "Angle step", "°", &mut snap.angle_step, &ANGLE_STEPS) {
            snap.angle = true;
        }
    }
}

/// The Add placement button: its list arms placing a new entry of a block (a
/// spawn point, a netgame flag, an object from its palette) at the next
/// click on the level. Its tooltip names the armed placement.
fn place(ui: &Ui, app: &App, viewport: &mut ViewportView, hint: &mut Option<String>) {
    let armed = viewport.placing.map(|(kind, _)| kind);
    let tip = PLACEABLE
        .iter()
        .find(|(kind, _)| Some(*kind) == armed)
        .map_or_else(
            || "Place at the next click on the level".to_owned(),
            |(_, name)| format!("Placing {name}: click on the level"),
        );
    if controls::picker(ui, "Add placement", "viewport-place") {
        ui.open_popup("##toolbar-place");
    }
    describe(ui, hint, &tip);
    if let Some(_popup) = ui.begin_popup("##toolbar-place") {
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
}

fn speed(ui: &Ui, app: &App, actions: &mut Vec<Action>, hint: &mut Option<String>) {
    let mut speed = app.fly_speed();
    let tip = format!("Camera speed: {speed:.1} u/s (wheel while flying)");
    if list_button(ui, hint, icon::RUN, "Camera speed", &tip, false) {
        ui.open_popup("##toolbar-speed");
    }
    if let Some(_popup) = ui.begin_popup("##toolbar-speed") {
        ui.set_next_item_width(theme::TOOL_POPOVER_SLIDER);
        if ui
            .slider_config("##Fly speed", MIN_SPEED, MAX_SPEED)
            .display_format(
                dear_imgui_rs::NumericFormat::new("%.1f u/s").expect("a valid float format"),
            )
            .flags(SliderFlags::LOGARITHMIC | SliderFlags::ALWAYS_CLAMP)
            .build(&mut speed)
        {
            actions.push(Action::SetFlySpeed(speed));
        }
    }
}

fn camera(ui: &Ui, app: &mut App, hint: &mut Option<String>) {
    let mode = app.pairing.camera.mode;
    let tip = format!("Camera: {}", mode.label());
    if list_button(ui, hint, icon::EYE, "Camera mode", &tip, false) {
        ui.open_popup("##toolbar-camera");
    }
    if let Some(_popup) = ui.begin_popup("##toolbar-camera") {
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
}

fn shading(ui: &Ui, app: &App, actions: &mut Vec<Action>, hint: &mut Option<String>) {
    let tip = format!("Shading: {}", app.lighting.name());
    if list_button(ui, hint, icon::ZAP, "Shading", &tip, false) {
        ui.open_popup("##toolbar-shading");
    }
    if let Some(_popup) = ui.begin_popup("##toolbar-shading") {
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
}

/// An icon button. `id` is its stable script target, `tip` its one-line
/// tooltip and the status bar's hint.
fn button(ui: &Ui, hint: &mut Option<String>, glyph: &str, id: &str, tip: &str, active: bool) -> bool {
    tool_button(ui, hint, glyph, id, tip, active, false)
}

/// A [`button`] that opens a list: its corner is marked
/// (docs/apps/studio/frame.md, "Controls").
fn list_button(ui: &Ui, hint: &mut Option<String>, glyph: &str, id: &str, tip: &str, active: bool) -> bool {
    tool_button(ui, hint, glyph, id, tip, active, true)
}

fn tool_button(
    ui: &Ui,
    hint: &mut Option<String>,
    glyph: &str,
    id: &str,
    tip: &str,
    active: bool,
    opens: bool,
) -> bool {
    let clicked = controls::tool(ui, glyph, id, active, opens);
    describe(ui, hint, tip);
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
    let combo = theme::combo(ui, &format!("##{name}"), &format!("{value}{suffix}"), 72.0);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_groups_run_in_order() {
        let mut groups: Vec<Group> = Tool::ALL.iter().map(|t| t.group()).collect();
        groups.dedup();
        assert_eq!(groups, [Group::Mode, Group::Transform, Group::Snap, Group::Place, Group::View]);
    }

    #[test]
    fn the_snap_tooltip_names_what_is_on() {
        assert_eq!(snap_tip(None, None), "Snap: off");
        assert_eq!(snap_tip(Some(0.5), None), "Snap: grid 0.5");
        assert_eq!(snap_tip(Some(0.5), Some(15.0)), "Snap: grid 0.5, angle 15°");
    }
}
