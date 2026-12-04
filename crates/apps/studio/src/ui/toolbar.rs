//! The viewport's tools (docs/apps/studio/studio-redesign.md, "The shell"): icon
//! buttons on one row, each with a one-line tooltip, in four groups:
//! transform, snap, place and view. The row never wraps: the tools that do
//! not fit are listed under its last button ([`fit`]). The ids behind the
//! glyphs are stable script targets.

use dear_imgui_rs::{SliderFlags, StyleColor, StyleVar, Ui};

use super::layers;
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
    /// geometry (`app::bsp_areas`). The active one is the accent button.
    Objects,
    Geometry,
    /// Block-out mode: the level's brushes on a grid (`app::blockout`).
    Blockout,
    /// New block-out brushes subtract: form cut (`Blockout::new_cut`).
    BlockoutCut,
    /// The block-out brush tool the next gesture draws with: a list.
    BlockoutBrush,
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
enum Group {
    Mode,
    Transform,
    Snap,
    Place,
    View,
}

impl Tool {
    const ALL: [Tool; 23] = [
        Tool::Objects,
        Tool::Geometry,
        Tool::Blockout,
        Tool::BlockoutCut,
        Tool::BlockoutBrush,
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

    /// How many of [`Self::ALL`], from its start, edit the level: the ones
    /// the Game panel's picture has too.
    const EDITING: usize = 16;

    fn group(self) -> Group {
        match self {
            Tool::Objects | Tool::Geometry | Tool::Blockout | Tool::BlockoutCut | Tool::BlockoutBrush => Group::Mode,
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

/// How many of `tools`, from the first, a row `avail` points wide shows.
/// When some do not fit, the count leaves room for the overflow button.
fn fit(tools: &[Tool], avail: f32) -> usize {
    let mut end = 0.0;
    let mut ends = Vec::with_capacity(tools.len());
    for (i, tool) in tools.iter().enumerate() {
        if i > 0 {
            end += gap_width(tools[i - 1].group() != tool.group());
        }
        end += theme::TOOL_BUTTON;
        ends.push(end);
    }
    if ends.last().is_none_or(|&last| last <= avail) {
        return tools.len();
    }
    let more = gap_width(true) + theme::TOOL_BUTTON;
    ends.iter().take_while(|&&end| end + more <= avail).count()
}

fn gap_width(between_groups: bool) -> f32 {
    if between_groups {
        theme::TOOL_GROUP_GAP
    } else {
        theme::TOOL_GAP
    }
}

/// The viewport's row: every tool, from the cursor to `right` (a screen x).
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    actions: &mut Vec<Action>,
    hint: &mut Option<String>,
    right: f32,
) {
    row(ui, app, viewport, actions, hint, right, &Tool::ALL);
}

/// The editing tools the viewport and the Game panel's picture share
/// (docs/apps/studio/game-view.md, "Editing in the panel"): the gizmo's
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
    row(ui, app, viewport, actions, hint, right, &Tool::ALL[..Tool::EDITING]);
}

fn row(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    actions: &mut Vec<Action>,
    hint: &mut Option<String>,
    right: f32,
    tools: &[Tool],
) {
    let _padding = ui.push_style_var(StyleVar::FramePadding(theme::STRIP_PADDING));
    let shown = fit(tools, right - ui.cursor_screen_pos()[0]);
    for (i, &tool) in tools[..shown].iter().enumerate() {
        if i > 0 {
            gap(ui, tools[i - 1].group() != tool.group());
        }
        draw_tool(ui, app, viewport, actions, hint, tool);
    }
    if shown == tools.len() {
        return;
    }
    if shown > 0 {
        gap(ui, true);
    }
    let more = super::controls::menu(ui, "", "toolbar-more", "");
    describe(ui, hint, "More tools");
    if let Some(_popup) = more {
        for &tool in &tools[shown..] {
            draw_tool(ui, app, viewport, actions, hint, tool);
            ui.same_line();
            ui.text(tool.title());
        }
    }
}

/// Go on along the row; between two groups, with a rule in the gap.
fn gap(ui: &Ui, between_groups: bool) {
    let width = gap_width(between_groups);
    ui.same_line_with_spacing(0.0, width);
    if between_groups {
        let [x, y] = ui.cursor_screen_pos();
        let x = x - width * 0.5;
        ui.get_window_draw_list()
            .add_line([x, y + 4.0], [x, y + ui.frame_height() - 4.0], theme::RULE)
            .build();
    }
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
            let glyph = if tool == Tool::Objects { icon::MOVE } else { icon::BOX };
            let on = app.areas.mode == mode;
            let id = if tool == Tool::Objects { "##area-objects" } else { "##area-geometry" };
            if button(ui, hint, glyph, id, mode.hint(), on) && !on {
                actions.push(Action::Area(AreaAction::Mode(mode)));
            }
        }
        Tool::Blockout => {
            let on = app.blockout.on;
            let tip = "Block-out: drag on the grid to place a box, click a brush to pick it";
            if button(ui, hint, icon::MAP, "##blockout-mode", tip, on) {
                if let Err(e) = app.blockout_set_mode(!on, None) {
                    app.info(format!("block-out: {}", e.message));
                }
            }
        }
        Tool::BlockoutCut => {
            let off = ui.begin_disabled_with_cond(!app.blockout.on);
            let tip = "Block-out: new brushes cut a hole in the others; off, they are solid";
            if button(ui, hint, icon::KNIFE, "##blockout-cut", tip, app.blockout.new_cut) {
                app.blockout.new_cut = !app.blockout.new_cut;
            }
            drop(off);
        }
        Tool::BlockoutBrush => {
            let off = ui.begin_disabled_with_cond(!app.blockout.on);
            let tip = format!("Block-out brush: {} (a list of the tools)", app.blockout.tool);
            if list_button(ui, hint, icon::PLUS, "##blockout-brush", &tip, false) {
                ui.open_popup("##toolbar-blockout-brush");
            }
            drop(off);
            if let Some(_popup) = ui.begin_popup("##toolbar-blockout-brush") {
                for name in blockout_tools::TOOLS {
                    if ui.selectable_config(name).selected(app.blockout.tool == name).build() {
                        app.blockout.tool = name.to_owned();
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
        ui.checkbox("Grid##Toggle grid snapping", &mut snap.grid);
        ui.same_line_with_pos(theme::TOOL_POPOVER_LABEL);
        if step(ui, hint, "Grid step", "", &mut snap.grid_step, &GRID_STEPS) {
            snap.grid = true;
        }
        ui.checkbox("Angle##Toggle angle snapping", &mut snap.angle);
        ui.same_line_with_pos(theme::TOOL_POPOVER_LABEL);
        if step(ui, hint, "Angle step", "°", &mut snap.angle_step, &ANGLE_STEPS) {
            snap.angle = true;
        }
    }
}

/// The Place button: its list arms placing a new entry of a block (a
/// spawn point, a netgame flag, an object from its palette) at the next
/// click on the level. Lit while one is armed.
fn place(ui: &Ui, app: &App, viewport: &mut ViewportView, hint: &mut Option<String>) {
    let armed = viewport.placing.map(|(kind, _)| kind);
    let tip = PLACEABLE
        .iter()
        .find(|(kind, _)| Some(*kind) == armed)
        .map_or_else(
            || "Place at the next click on the level".to_owned(),
            |(_, name)| format!("Placing {name}: click on the level"),
        );
    if list_button(ui, hint, icon::PLUS, "Place", &tip, armed.is_some()) {
        ui.open_popup("##toolbar-place");
    }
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
    let clicked = super::controls::tool(ui, glyph, id, active, opens);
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
    ui.set_next_item_width(72.0);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The width of a row of `tools`.
    fn width(tools: &[Tool]) -> f32 {
        let gaps: f32 = tools
            .windows(2)
            .map(|pair| gap_width(pair[0].group() != pair[1].group()))
            .sum();
        gaps + theme::TOOL_BUTTON * tools.len() as f32
    }

    #[test]
    fn a_wide_row_shows_every_tool_and_no_overflow() {
        let all = width(&Tool::ALL);
        assert_eq!(fit(&Tool::ALL, all), Tool::ALL.len());
        assert_eq!(fit(&Tool::ALL, all + 400.0), Tool::ALL.len());
        assert_eq!(fit(&[], 0.0), 0);
    }

    #[test]
    fn a_narrow_row_never_passes_its_edge_with_the_overflow_button() {
        let more = gap_width(true) + theme::TOOL_BUTTON;
        let all = width(&Tool::ALL);
        let mut last = Tool::ALL.len();
        let mut avail = all - 1.0;
        while avail > -1.0 {
            let shown = fit(&Tool::ALL, avail);
            assert!(shown < Tool::ALL.len(), "{avail}");
            assert!(shown <= last, "a narrower row shows no more");
            if shown > 0 {
                assert!(width(&Tool::ALL[..shown]) + more <= avail, "{avail}: {shown}");
            }
            last = shown;
            avail -= 7.0;
        }
        assert_eq!(fit(&Tool::ALL, 0.0), 0);
    }

    #[test]
    fn the_editing_tools_end_at_show_and_the_groups_run_in_order() {
        assert_eq!(Tool::ALL[Tool::EDITING - 1], Tool::Show);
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
