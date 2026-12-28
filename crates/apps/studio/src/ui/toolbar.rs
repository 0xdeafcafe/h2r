//! The grouped tools shared by the scenario canvas and the test preview.
//! Secondary tools sit in More. See docs/apps/studio/frame.md.

use dear_imgui_rs::{SliderFlags, Ui};

use crate::ui::kit::{bar, form::Settings};
use crate::ui::kit::menu::rich::MenuItem;
use crate::ui::kit::menu::rich::MenuRow;
use super::layers;
use crate::app::blockout_tools;
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::camera::{MAX_SPEED, MIN_SPEED};
use crate::play::{Play, presence::CameraMode};
use crate::theme::{self, icon};
use crate::app::shortcuts::{self, Command};
use crate::ui::kit::tips::{self, Bound};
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
    /// Forge mode: the scenario edited as a map variant (`app::forge_mode`).
    Forge,
    Move,
    Rotate,
    Scale,
    Axes,
    /// Snap the selection to the ground below it (End).
    Drop,
    Snap,
    Options,
    Place,
    Volume,
    /// Draw a curve and repeat pieces along it (`viewport::path_tool`).
    Path,
    Delete,
    Duplicate,
    View,
    Camera,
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
    const ALL: [Tool; 23] = [
        Tool::Objects,
        Tool::Geometry,
        Tool::Blockout,
        Tool::BlockoutCut,
        Tool::BlockoutBrush,
        Tool::BlockoutPlan,
        Tool::Forge,
        Tool::Move,
        Tool::Rotate,
        Tool::Scale,
        Tool::Axes,
        Tool::Drop,
        Tool::Snap,
        Tool::Options,
        Tool::Place,
        Tool::Volume,
        Tool::Path,
        Tool::Delete,
        Tool::Duplicate,
        Tool::View,
        Tool::Camera,
        Tool::Ground,
        Tool::Inspect,
    ];

    #[cfg(test)]
    fn group(self) -> Group {
        match self {
            Tool::Objects | Tool::Geometry | Tool::Blockout | Tool::BlockoutCut | Tool::BlockoutBrush | Tool::BlockoutPlan | Tool::Forge => Group::Mode,
            Tool::Move | Tool::Rotate | Tool::Scale | Tool::Axes | Tool::Drop => Group::Transform,
            Tool::Snap | Tool::Options => Group::Snap,
            Tool::Place | Tool::Volume | Tool::Path | Tool::Delete | Tool::Duplicate => Group::Place,
            Tool::View
            | Tool::Camera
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
            Tool::Forge => "Forge: edit the map as a variant",
            Tool::Move => "Move",
            Tool::Rotate => "Rotate",
            Tool::Scale => "Scale",
            Tool::Axes => "Local axes",
            Tool::Drop => "Snap to ground",
            Tool::Snap => "Snap",
            Tool::Options => "Tool options",
            Tool::Place => "Place",
            Tool::Volume => "Trigger volume",
            Tool::Path => "Path: repeat pieces along a curve",
            Tool::Delete => "Delete",
            Tool::Duplicate => "Duplicate",
            Tool::View => "View",
            Tool::Camera => "Camera",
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

const TRANSFORM: &[Tool] = &[Tool::Objects, Tool::Move, Tool::Rotate, Tool::Scale];
const PLACEMENT: &[Tool] = &[Tool::Place, Tool::Axes, Tool::Drop];
const FORGE: &[Tool] = &[Tool::Forge];
const BLOCKOUT: &[Tool] = &[Tool::Blockout, Tool::BlockoutBrush, Tool::BlockoutCut, Tool::BlockoutPlan];

struct Strip {
    transform: &'static [Tool],
    placement: &'static [Tool],
    mode: &'static [Tool],
    menus: &'static [Tool],
}

impl Strip {
    fn hidden(&self) -> impl Iterator<Item = Tool> + '_ {
        Tool::ALL.into_iter().filter(move |t| {
            !self.transform.contains(t)
                && !self.placement.contains(t)
                && !self.mode.contains(t)
                && !self.menus.contains(t)
        })
    }
}

/// More is already reserved. Every width includes a trailing gap, with
/// a divider replacing that gap between groups. Keep Select, Move and
/// Rotate together, then the active mode (without Block-out's Plan when
/// tight), before the right-hand menus give up Camera.
fn layout(
    mut room: f32,
    pitch: f32,
    divider: f32,
    mode: &'static [Tool],
    mode_width: f32,
    view: f32,
    camera: f32,
) -> Strip {
    fn take(room: &mut f32, width: f32) -> bool {
        if *room < width {
            return false;
        }
        *room -= width;
        true
    }
    let core = take(&mut room, 3.0 * pitch);
    let full_mode = mode_width + divider;
    let menus_width = view + camera;
    let mode = if !core || mode.is_empty() {
        &[]
    } else if room - full_mode >= menus_width && take(&mut room, full_mode) {
        mode
    } else if mode == BLOCKOUT && take(&mut room, full_mode - pitch) {
        // Plan stays in More's Block-out group so Camera and View keep
        // the strip's right end on a narrower wide rail.
        &BLOCKOUT[..3]
    } else if take(&mut room, full_mode) {
        mode
    } else {
        &[]
    };
    let menus: &[Tool] = if take(&mut room, view + camera) {
        &[Tool::Camera, Tool::View]
    } else if take(&mut room, view) {
        &[Tool::View]
    } else {
        &[]
    };
    let transform: &[Tool] = if !core {
        &[]
    } else if take(&mut room, pitch) {
        TRANSFORM
    } else {
        &TRANSFORM[..3]
    };
    let placement: &[Tool] = if core && take(&mut room, 2.0 * pitch + divider) {
        if take(&mut room, pitch) { PLACEMENT } else { &PLACEMENT[..2] }
    } else {
        &[]
    };
    Strip { transform, placement, mode, menus }
}

/// The room Show and View take: they stand together, Show first.
fn view_width(ui: &Ui) -> f32 {
    crate::ui::kit::menu::rich::menu_width(ui, "Show") + crate::ui::kit::menu::rich::menu_width(ui, "View")
}

/// Leave room for the transform and placement groups before growing the
/// BSP label. Below that threshold both pickers move into More together.
pub(super) fn picker_budget(ui: &Ui, room: f32) -> Option<f32> {
    let spacing = ui.clone_style().item_spacing()[0];
    let icons = (TRANSFORM.len() + PLACEMENT.len()) as f32 * (crate::ui::kit::tokens::density::control_h() + spacing);
    let pickers = crate::ui::kit::bar::strip_rule_width()
        + crate::ui::kit::button::button_width(ui, "Find placements…")
        + crate::ui::kit::menu::rich::menu_width(ui, "BSPs");
    let menus = crate::ui::kit::menu::rich::menu_width(ui, "More")
        + crate::ui::kit::menu::rich::menu_width(ui, "Camera")
        + view_width(ui) - spacing;
    let needed = pickers + icons + (crate::ui::kit::bar::strip_rule_width() - spacing) + menus;
    (room >= needed).then(|| (room - needed + ui.calc_text_size("BSPs")[0]).min(160.0))
}

/// The viewport's row from the cursor to `right` (a screen x). When
/// `narrow`, the More menu also holds Find placements and BSPs.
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
    let spacing = ui.clone_style().item_spacing()[0];
    let more = crate::ui::kit::menu::rich::menu_width(ui, "More") - spacing;
    let left = ui.cursor_screen_pos()[0];
    let pitch = crate::ui::kit::tokens::density::control_h() + spacing;
    let (mode, mode_width): (&'static [Tool], f32) = if app.forge_mode_on() {
        (FORGE, crate::ui::kit::button::button_width(ui, "Forge"))
    } else if app.blockout.on {
        (BLOCKOUT, 3.0 * pitch + crate::ui::kit::menu::rich::menu_width(ui, &capitalised(&app.blockout.tool)))
    } else {
        (&[], 0.0)
    };
    let strip = layout(
        right - left - more,
        pitch,
        crate::ui::kit::bar::strip_rule_width() - spacing,
        mode,
        mode_width,
        view_width(ui),
        crate::ui::kit::menu::rich::menu_width(ui, "Camera"),
    );
    let menus = strip.menus;
    let right_width = more + menus.iter().map(|&tool| if tool == Tool::View { view_width(ui) } else { crate::ui::kit::menu::rich::menu_width(ui, tool.title()) }).sum::<f32>();
    let mut drawn = false;
    for group in [strip.transform, strip.placement, strip.mode] {
        if group.is_empty() {
            continue;
        }
        if drawn {
            crate::ui::kit::bar::strip_rule(ui);
        }
        bar::action_group_spaced(ui, spacing, |row| {
            for &tool in group {
                let width = match tool {
                    Tool::Forge => crate::ui::kit::button::button_width(ui, "Forge"),
                    Tool::BlockoutBrush => crate::ui::kit::menu::rich::menu_width(ui, &capitalised(&app.blockout.tool)) - spacing,
                    _ => crate::ui::kit::tokens::density::control_h(),
                };
                row.item(width, |ui| draw_tool(ui, app, viewport, actions, hint, tool));
            }
        });
        drawn = true;
    }
    // The menus meet the viewport's measured right edge even if the editing
    // tools overflow into More.
    let at = (right - right_width).max(left);
    if drawn {
        ui.same_line_with_pos(at - ui.window_pos()[0] + ui.scroll_x());
    } else {
        ui.set_cursor_screen_pos([at, ui.cursor_screen_pos()[1]]);
    }
    bar::action_group_spaced(ui, spacing, |row| {
        row.item(more, |ui| {
            if let Some(_popup) = crate::ui::kit::menu::rich::drop_menu(ui, "More", "toolbar-more", "The viewport's other tools, by what they do", Bound::None, || {
                !menus.contains(&Tool::View) && layers::placement_drag_over(ui)
            }) {
                let hidden: Vec<Tool> = strip.hidden().collect();
                let rows = more_rows(app, viewport, narrow, &hidden);
                match crate::ui::kit::menu::rich::rich_rows(ui, &rows, false) {
                    Some(More::Find) => asked.find = true,
                    Some(More::Bsps) => app.areas.rendered.open_menu = Some(true),
                    Some(More::MapText) => viewport.arm_map_text(app),
                    Some(More::NewTag) => {
                        if let Some(map) = crate::app::places::here_map(app) {
                            super::new_tag::open(app, crate::app::assets::NewTagScope::Map(map));
                        }
                    }
                    Some(More::Tool(tool)) => match sub_popup(tool) {
                        Some(id) => {
                            ui.open_popup(id);
                        }
                        None => run_tool(app, viewport, actions, tool),
                    },
                    None => {}
                }
                // The lists a row opens, over More.
                for tool in hidden.iter().copied().filter(|t| sub_popup(*t).is_some()) {
                    let Some(_sub) = begin_sub(ui, sub_popup(tool).unwrap_or_default()) else { continue };
                    match tool {
                        Tool::Snap => snap_body(ui, app, viewport, actions, hint),
                        Tool::Options => super::tool_options::controls(ui, app, viewport),
                        Tool::Place => place_body(ui, app, viewport),
                        Tool::View => layers::controls(ui, app, actions),
                        Tool::Camera => camera_body(ui, app, actions),
                        Tool::BlockoutBrush => brush_body(ui, app),
                        _ => {}
                    }
                }
            }
        });
        for &tool in menus {
            let width = if tool == Tool::View { view_width(ui) } else { crate::ui::kit::menu::rich::menu_width(ui, tool.title()) };
            row.item(width - spacing, |ui| draw_tool(ui, app, viewport, actions, hint, tool));
        }
    });
    asked
}

/// What a row of More asks for.
#[derive(Clone, Copy)]
enum More {
    Find,
    Bsps,
    MapText,
    NewTag,
    Tool(Tool),
}

/// The list a tool's row in More opens, by its popup ID; None for a
/// tool that acts at once.
fn sub_popup(tool: Tool) -> Option<&'static str> {
    Some(match tool {
        Tool::Snap => "##more-snap",
        Tool::Options => "##more-options",
        Tool::Place => "##more-place",
        Tool::View => "##more-view",
        Tool::Camera => "##more-camera",
        Tool::BlockoutBrush => "##more-brush",
        _ => return None,
    })
}

/// A list a row opened, in the popups' look.
fn begin_sub<'ui>(ui: &'ui Ui, id: &str) -> Option<crate::ui::kit::popup_anchor::AnchoredPopup<'ui>> {
    let _style = crate::ui::kit::popup_anchor::style(ui);
    crate::ui::kit::popup_anchor::begin_popup_below(ui, id)
}

/// The groups More lists, in order, and the tools under each.
const MORE_GROUPS: [(&str, &[Tool]); 6] = [
    ("Forge", &[Tool::Forge]),
    ("Block-out", &[Tool::Blockout, Tool::BlockoutBrush, Tool::BlockoutCut, Tool::BlockoutPlan]),
    ("Select and transform", &[Tool::Objects, Tool::Geometry, Tool::Move, Tool::Rotate, Tool::Scale, Tool::Axes, Tool::Drop]),
    ("Precision", &[Tool::Snap, Tool::Options]),
    ("Edit", &[Tool::Path, Tool::Volume, Tool::Duplicate, Tool::Delete]),
    ("View", &[Tool::View, Tool::Camera, Tool::Inspect, Tool::Ground]),
];

/// More's rows: finding and adding first, then each group of the tools
/// the strip had no room for.
fn more_rows(app: &mut App, viewport: &ViewportView, narrow: bool, hidden: &[Tool]) -> Vec<MenuRow<More>> {
    let open = app.session.is_open() || app.loaded_halo1().is_some();
    let mut find: Vec<MenuRow<More>> = Vec::new();
    if narrow && open {
        find.push(MenuItem::new(More::Find, "more-find", icon::SEARCH, "Find placements\u{2026}", "Search the level's placements by name or type")
            .shortcut(crate::app::shortcuts::text(crate::app::shortcuts::Command::Find))
            .row());
        if app.scenario_bsps().len() > 1 {
            find.push(MenuItem::new(More::Bsps, "more-bsps", icon::MAP, "BSPs\u{2026}", "Choose a part of the level or follow the camera")
                .shortcut(crate::app::shortcuts::text(crate::app::shortcuts::Command::Tool("bsps")))
                .row());
        }
    }
    if hidden.contains(&Tool::Place) {
        find.push(tool_row(app, viewport, Tool::Place).row());
    }
    if app.session.is_open() && app.loaded_halo1().is_none() {
        find.push(MenuItem::new(More::MapText, "add-map-text", icon::SCROLL, "Add map text\u{2026}", "Click the level to pin a note of text there")
            .shortcut(crate::app::shortcuts::text(crate::app::shortcuts::Command::Tool("map-text")))
            .row());
    }
    if app.loaded_halo1().is_none() && crate::app::places::here_map(app).is_some() {
        find.push(MenuItem::new(More::NewTag, "new-map-tag", icon::PLUS, "New scenario tag\u{2026}", "Make a tag that lives in this scenario only")
            .shortcut(crate::app::shortcuts::text(crate::app::shortcuts::Command::Tool("new-tag")))
            .row());
    }
    let mut rows = Vec::new();
    if !find.is_empty() {
        rows.push(MenuRow::group("Find and add"));
        rows.extend(find);
    }
    for (group, tools) in MORE_GROUPS {
        let here: Vec<Tool> = tools.iter().copied().filter(|t| hidden.contains(t)).collect();
        if here.is_empty() {
            continue;
        }
        rows.push(MenuRow::group(group));
        rows.extend(here.into_iter().map(|t| tool_row(app, viewport, t).row()));
    }
    rows
}

/// Why Forge mode does not offer `tool`, when the mode is on.
fn forge_off(app: &App, tool: Tool) -> Option<&'static str> {
    use crate::app::forge_mode as fm;
    if !app.forge_mode_on() {
        return None;
    }
    match tool {
        Tool::Geometry => Some(fm::GEOMETRY),
        Tool::Blockout | Tool::BlockoutCut | Tool::BlockoutBrush | Tool::BlockoutPlan => Some(fm::NO_BLOCKOUT),
        Tool::Scale => Some("A map variant has no scale"),
        Tool::Drop | Tool::Place | Tool::Path | Tool::Delete | Tool::Duplicate => Some(fm::USE_PANEL),
        Tool::Volume => Some(fm::VOLUMES),
        Tool::Ground => Some(fm::AI),
        _ => None,
    }
}

/// The same refusal applies on the strip and in both overflow lists.
fn tool_off(app: &App, tool: Tool) -> Option<&'static str> {
    forge_off(app, tool).or_else(|| match tool {
        Tool::Drop if app.session.selection().is_empty() && app.desk().encounter_selected().is_none() => {
            Some("Select a placement or encounter first")
        }
        Tool::BlockoutBrush | Tool::BlockoutCut | Tool::BlockoutPlan if !app.blockout.on => {
            Some("Turn Block-out on first")
        }
        _ => None,
    })
}

/// The reason a tool is off, as the status hint (the tooltip is `crate::ui::kit::touch::disabled::off`'s).
fn disabled_hint(ui: &Ui, hint: &mut Option<String>, why: Option<&str>) {
    let Some(why) = why else { return };
    if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        *hint = Some(why.to_owned());
    }
}

/// A tool as a rich row: its icon, name, what it does and its state.
fn tool_row(app: &mut App, viewport: &ViewportView, tool: Tool) -> MenuItem<More> {
    let why = tool_off(app, tool);
    // The key is the one table's (`app::shortcuts`).
    let row = tool_row_base(app, viewport, tool).shortcut(key_text(tool));
    if why.is_some() { row.off(why) } else { row }
}

/// The id a tool's shortcut row carries in the table (`Command::Tool`).
fn tool_id(tool: Tool) -> &'static str {
    match tool {
        Tool::Objects => "objects",
        Tool::Geometry => "geometry",
        Tool::Blockout => "blockout",
        Tool::BlockoutCut => "cut",
        Tool::BlockoutBrush => "brush",
        Tool::BlockoutPlan => "plan",
        Tool::Forge => "forge",
        Tool::Move => "move",
        Tool::Rotate => "rotate",
        Tool::Scale => "scale",
        Tool::Axes => "axes",
        Tool::Drop => "drop",
        Tool::Snap => "snap",
        Tool::Options => "options",
        Tool::Place => "place",
        Tool::Volume => "volume",
        Tool::Path => "path",
        Tool::Delete => "delete",
        Tool::Duplicate => "duplicate",
        Tool::View => "view",
        Tool::Camera => "camera",
        Tool::Ground => "ground",
        Tool::Inspect => "inspect",
    }
}

/// The row of the table that does what a tool does: a gizmo, snap,
/// duplicate and delete have commands of their own, the rest
/// `Command::Tool`.
fn command_of(tool: Tool) -> Command {
    match tool {
        Tool::Move => Command::Take(WorldTool::Move),
        Tool::Rotate => Command::Take(WorldTool::Rotate),
        Tool::Scale => Command::Take(WorldTool::Scale),
        Tool::Axes => Command::LocalAxes,
        Tool::Drop => Command::SnapToGround,
        Tool::Duplicate => Command::Duplicate,
        Tool::Delete => Command::Delete,
        other => Command::Tool(tool_id(other)),
    }
}

/// The key of a tool, from the table.
fn key_text(tool: Tool) -> String {
    shortcuts::text(command_of(tool))
}

/// What a More tool's key does.
pub(super) enum Keyed {
    /// It acted, or was refused with the reason in the log.
    Done,
    /// It is a list: the viewport opens it at the cursor.
    List,
}

/// The tool of a `Command::Tool` id.
fn tool_of(id: &str) -> Option<Tool> {
    Tool::ALL.into_iter().find(|t| tool_id(*t) == id)
}

/// A More row's key: what the row does when picked, run from the keyboard.
/// A tool that opens a list answers [`Keyed::List`] (the viewport opens it
/// at the cursor, `ui::viewport_menus`); a tool the Forge or Block-out
/// state refuses says why, as its row does.
pub(super) fn keyed(app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, _asked: &mut Asked, id: &str) -> Keyed {
    match id {
        "bsps" => {
            if app.scenario_bsps().len() > 1 {
                app.areas.rendered.open_menu = Some(true);
            } else {
                app.info("This level has no other part to choose");
            }
            return Keyed::Done;
        }
        "map-text" => {
            if app.session.is_open() && app.loaded_halo1().is_none() {
                viewport.arm_map_text(app);
            }
            return Keyed::Done;
        }
        "new-tag" => {
            if app.loaded_halo1().is_none()
                && let Some(map) = crate::app::places::here_map(app)
            {
                super::new_tag::open(app, crate::app::assets::NewTagScope::Map(map));
            }
            return Keyed::Done;
        }
        _ => {}
    }
    let Some(tool) = tool_of(id) else { return Keyed::Done };
    if let Some(why) = tool_off(app, tool) {
        app.info(why);
        return Keyed::Done;
    }
    if sub_popup(tool).is_some() {
        return Keyed::List;
    }
    run_tool(app, viewport, actions, tool);
    Keyed::Done
}

/// The list of a tool a key opened, in the popup `ui::viewport_menus`
/// began: the body More shows beside its row.
pub(super) fn keyed_body(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, id: &str) {
    let mut hint = None;
    match tool_of(id) {
        Some(Tool::Snap) => snap_body(ui, app, viewport, actions, &mut hint),
        Some(Tool::Options) => super::tool_options::controls(ui, app, viewport),
        Some(Tool::Place) => place_body(ui, app, viewport),
        Some(Tool::View) => layers::controls(ui, app, actions),
        Some(Tool::Camera) => camera_body(ui, app, actions),
        Some(Tool::BlockoutBrush) => brush_body(ui, app),
        _ => {}
    }
}

fn tool_row_base(app: &mut App, viewport: &ViewportView, tool: Tool) -> MenuItem<More> {
    let item = |id: &str, glyph: &'static str, title: &str, explain: &str| {
        MenuItem::new(More::Tool(tool), id, glyph, title, explain)
    };
    let nothing = app.session.selection().is_empty();
    match tool {
        Tool::Objects => item("more-objects", icon::POINTER, "Select objects", "Click picks a placement; the gizmo moves it")
            .current(app.areas.mode == AreaMode::Objects),
        Tool::Geometry => item("more-geometry", icon::BOX, "Edit area geometry", "Click picks a BSP area and opens it to edit")
            .current(app.areas.mode == AreaMode::Geometry),
        Tool::Blockout => item("more-blockout", icon::PENCIL_RULER, "Block-out", "Lay brushes on a grid to sketch the level")
            .switch(app.blockout.on),
        Tool::BlockoutBrush => item("more-brush", icon::BOX, "Brush", "The shape the next drag on the grid draws")
            .value(capitalised(&app.blockout.tool)),
        Tool::BlockoutCut => item("more-cut", icon::DIFF, "Cut brush", "New brushes cut a hole in the geometry")
            .switch(app.blockout.new_cut),
        Tool::Forge => item("more-forge", icon::PENCIL_RULER, "Forge", "Edit the map as a map variant, with what a variant can hold")
            .switch(app.forge_mode_on()),
        Tool::BlockoutPlan => item("more-plan", icon::MAP_PLUS, "Plan", "Draw regions, paths and points on the top view")
            .switch(app.plan.tool.kind.is_some()),
        Tool::Move => item("more-move", icon::MOVE, "Move", "Drag the selection along its axes")
            .current(viewport.op == GizmoOp::Translate),
        Tool::Rotate => item("more-rotate", icon::ROTATE, "Rotate", "Turn the selection about its axes")
            .current(viewport.op == GizmoOp::Rotate),
        Tool::Scale => item("more-scale", icon::MAXIMIZE, "Scale", "Grow or shrink the selection")
            .current(viewport.op == GizmoOp::Scale),
        Tool::Axes => item("more-axes", icon::BOX, "Local axes", "The gizmo follows the placement, not the world")
            .switch(viewport.local),
        Tool::Drop => item("more-ground-snap", icon::MOUNTAIN, "Snap to ground", "Put the selection on the surface below it"),
        Tool::Snap => {
            let snap = &viewport.snap;
            let value = match (snap.grid, snap.angle) {
                (false, false) => "Off".to_owned(),
                (true, false) => format!("{} u", snap.grid_step),
                (false, true) => format!("{}\u{b0}", snap.angle_step),
                (true, true) => format!("{} u, {}\u{b0}", snap.grid_step, snap.angle_step),
            };
            // `Snap` keeps the script target the strip's button had.
            item("Snap", icon::FOCUS, "Snap", "Round moves to the grid and turns to an angle").value(value)
        }
        Tool::Options => item("more-options", icon::SLIDERS, "Tool options", "Nudge steps, gravity, snaps and random turns").keep_open(),
        Tool::Place => {
            let armed = viewport.placing.and_then(|(kind, _)| PLACEABLE.iter().find(|(k, _)| *k == kind)).map_or("", |(_, name)| *name);
            item("more-place", icon::PLUS, "Add placement", "A spawn, flag, weapon or object at the next click")
                .value(if armed.is_empty() { "Choose" } else { armed })
        }
        Tool::Volume => item("more-volume", icon::BOX, "Trigger volume", "Drag on the level to draw a trigger box")
            .checked(viewport.drawing_volume)
            .off(app.session.volume_add_refusal(scenario_edit::volumes::VolumeKind::Trigger)),
        Tool::Path => item("more-path", icon::BOXES, "Path", "Draw a curve and repeat pieces along it")
            .switch(app.path_tool.on)
            .off(app.desk().path_off()),
        Tool::Delete => item("more-delete", icon::TRASH, "Delete", "Remove the selected placements or volume")
            .off((nothing && app.session.selected_volume().is_none() && app.session.selected_stood().is_none()).then_some("Select something first")),
        Tool::Duplicate => item("more-duplicate", icon::COPY, "Duplicate", "Copy the selection in place")
            .off((nothing && app.session.selected_stood().is_none()).then_some("Select a placement first")),
        Tool::View => item("more-view", icon::EYE, "View", "Shading, layers and what the viewport draws").value(app.lighting.name()),
        Tool::Camera => {
            let item = item("more-camera", icon::FOCUS, "Camera", "Frame the level, fly speed and lens");
            match camera_choice(app) {
                Some(label) => item.value(label),
                None => item,
            }
        }
        Tool::Ground => item("more-ground", icon::FLAG, "Build AI ground", "Bake where the AI can walk in this level")
            .current(app.ground_state() == crate::app::ground::GroundState::Building),
        Tool::Inspect => item("more-inspect", icon::EYE, "Inspect", "A click on the picture picks what is under it")
            .switch(app.pairing.inspect.on),
    }
}

/// What a tool's row in More does when it acts at once.
fn run_tool(app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, tool: Tool) {
    match tool {
        Tool::Objects => actions.push(Action::Area(AreaAction::Mode(AreaMode::Objects))),
        Tool::Geometry => actions.push(Action::Area(AreaAction::Mode(AreaMode::Geometry))),
        Tool::Blockout => {
            app.blockout_toggle(!app.blockout.on);
        }
        Tool::BlockoutCut => app.blockout.new_cut = !app.blockout.new_cut,
        Tool::Forge => {
            if let Err(e) = app.forge_mode_set(!app.forge_mode_on()) {
                app.error(format!("Forge mode: {e}"));
            }
        }
        Tool::BlockoutPlan => {
            let kind = if app.plan.tool.kind.is_some() { None } else { Some(plan_gen::Section::Regions) };
            app.plan_tool(kind);
        }
        Tool::Move => viewport.op = GizmoOp::Translate,
        Tool::Rotate => viewport.op = GizmoOp::Rotate,
        Tool::Scale => viewport.op = GizmoOp::Scale,
        Tool::Axes => viewport.local = !viewport.local,
        Tool::Drop => actions.push(super::snap_to_ground_action(app)),
        Tool::Volume => {
            if viewport.drawing_volume {
                viewport.disarm();
            } else {
                viewport.arm_volume();
            }
        }
        Tool::Path => {
            viewport.disarm();
            actions.push(Action::PathTool(!app.path_tool.on));
        }
        Tool::Delete => actions.push(Action::Delete),
        Tool::Duplicate => actions.push(Action::Duplicate),
        Tool::Ground => actions.push(Action::BuildGround),
        Tool::Inspect => app.pairing.inspect.on = !app.pairing.inspect.on,
        Tool::BlockoutBrush | Tool::Snap | Tool::Options | Tool::Place | Tool::View | Tool::Camera => {}
    }
}

/// `name` with its first letter in capitals (a brush tool's name).
fn capitalised(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| format!("{}{}", first.to_uppercase(), chars.as_str()))
}

/// The brush shapes, as rich rows; a pick sets the brush tool.
fn brush_body(ui: &Ui, app: &mut App) {
    let rows: Vec<MenuRow<&'static str>> = blockout_tools::TOOLS
        .iter()
        .map(|&name| {
            MenuItem::new(name, format!("brush-tool-{name}"), icon::BOX, capitalised(name), "Drag on the grid to draw it")
                .current(app.blockout.tool == name)
                .row()
        })
        .collect();
    if let Some(name) = crate::ui::kit::menu::rich::rich_rows(ui, &rows, false) {
        app.blockout.tool = name.to_owned();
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
    let why = tool_off(app, tool);
    let guard = crate::ui::kit::touch::disabled::off(ui, why);
    draw_tool_base(ui, app, viewport, actions, hint, tool);
    drop(guard);
    disabled_hint(ui, hint, why);
}

fn draw_tool_base(
    ui: &Ui,
    app: &mut App,
    viewport: &mut ViewportView,
    actions: &mut Vec<Action>,
    hint: &mut Option<String>,
    tool: Tool,
) {
    match tool {
        Tool::Forge => {
            let on = app.forge_mode_on();
            let clicked = crate::ui::kit::button::named_tool(ui, "Forge", "forge-mode", on); // tip: describe gives it
            describe(ui, hint, "Shows the pieces of a Forge map and lets you place, move and change them", Bound::Shell(command_of(tool)));
            if clicked && let Err(e) = app.forge_mode_set(!on) {
                app.error(format!("Forge mode: {e}"));
            }
        }
        Tool::Objects | Tool::Geometry => {
            let mode = if tool == Tool::Objects { AreaMode::Objects } else { AreaMode::Geometry };
            let glyph = if tool == Tool::Objects { icon::POINTER } else { icon::BOX };
            let on = app.areas.mode == mode;
            let id = if tool == Tool::Objects { "#area-objects" } else { "#area-geometry" };
            let tip = if tool == Tool::Objects { "Select objects, spawns and volumes" } else { mode.hint() };
            if button(ui, hint, tool, glyph, id, tip, on) && !on {
                actions.push(Action::Area(AreaAction::Mode(mode)));
            }
        }
        Tool::Blockout | Tool::BlockoutCut | Tool::BlockoutPlan => {
            let (glyph, id, tip, on) = match tool {
                Tool::Blockout => (
                    icon::PENCIL_RULER, "#blockout-mode", "Block-out: drag on the grid to lay brushes", app.blockout.on,
                ),
                Tool::BlockoutCut => (
                    icon::DIFF, "#blockout-cut", "Cut brush: new brushes cut holes", app.blockout.new_cut,
                ),
                _ => (
                    icon::MAP_PLUS, "#blockout-plan-tool", "Plan: draws regions, paths and points", app.plan.tool.kind.is_some(),
                ),
            };
            if button(ui, hint, tool, glyph, id, tip, on) {
                run_tool(app, viewport, actions, tool);
            }
        }
        Tool::BlockoutBrush => {
            if let Some(_popup) = crate::ui::kit::menu::rich::menu_key(ui, &capitalised(&app.blockout.tool), "blockout-brush", "Choose a brush shape", Bound::Shell(command_of(tool))) {
                brush_body(ui, app);
            }
        }
        Tool::Move => gizmo(ui, viewport, hint, tool, GizmoOp::Translate, icon::MOVE, "Move: drags the selection along its axes"),
        Tool::Rotate => gizmo(ui, viewport, hint, tool, GizmoOp::Rotate, icon::ROTATE, "Rotate: turns the selection about its axes"),
        Tool::Scale => gizmo(ui, viewport, hint, tool, GizmoOp::Scale, icon::MAXIMIZE, "Scale: grows or shrinks the selection"),
        Tool::Axes => {
            let (glyph, name) = if viewport.local {
                (icon::BOX, "Local axes: press for the world's")
            } else {
                (icon::CROSSHAIR, "World axes: press for the selection's own")
            };
            if button(ui, hint, tool, glyph, "#toolbar-axes", name, viewport.local) {
                viewport.local = !viewport.local;
            }
        }
        Tool::Inspect => {
            let on = app.pairing.inspect.on;
            let tip = "Inspect: a click on the picture picks what is under it (Shift: the pixel)";
            if button(ui, hint, tool, icon::EYE, "##inspect-tool", tip, on) {
                app.pairing.inspect.on = !on;
            }
        }
        Tool::Drop => {
            let tip = "Snap to ground: puts the selection on what is below it";
            if button(ui, hint, tool, icon::MOUNTAIN, "#toolbar-to-ground", tip, false) {
                actions.push(super::snap_to_ground_action(app));
            }
        }
        Tool::Snap => snap(ui, app, viewport, actions, hint, tool),
        Tool::Options => {
            if super::tool_options::button(ui, app, viewport) {
                *hint = Some("Nudge steps, gravity, snaps and random turns".to_owned());
            }
        }
        Tool::Place => place(ui, app, viewport, hint, tool),
        Tool::Volume => {
            let refusal = app
                .session
                .volume_add_refusal(scenario_edit::volumes::VolumeKind::Trigger);
            let off = crate::ui::kit::touch::disabled::off(ui, refusal.as_deref());
            let name = "Draw trigger volume";
            if button(ui, hint, tool, icon::BOX, name, name, viewport.drawing_volume) {
                if viewport.drawing_volume {
                    viewport.disarm();
                } else {
                    viewport.arm_volume();
                }
            }
            drop(off);
        }
        Tool::Path => {
            let off = crate::ui::kit::touch::disabled::off(ui, app.desk().path_off());
            let tip = "Path: repeats pieces along a curve";
            if button(ui, hint, tool, icon::BOXES, "#path-tool", tip, app.path_tool.on) {
                run_tool(app, viewport, actions, tool);
            }
            drop(off);
        }
        Tool::Delete => {
            let any =
                !app.session.selection().is_empty() || app.session.selected_volume().is_some() || app.session.selected_stood().is_some();
            let off = crate::ui::kit::touch::disabled::off_if(ui, !any, "Select an object or volume first");
            // "Delete (Del)" is its script target.
            if button(ui, hint, tool, icon::TRASH, "Delete (Del)", "Delete: takes the selection out of the level", false) {
                actions.push(Action::Delete);
            }
            drop(off);
        }
        Tool::Duplicate => {
            let none = app.session.selection().is_empty() && app.session.selected_stood().is_none();
            let off = crate::ui::kit::touch::disabled::off_if(ui, none, "Select an object first");
            if button(ui, hint, tool, icon::COPY, "Duplicate (Ctrl+D)", "Duplicate: copies the selection in place", false) {
                actions.push(Action::Duplicate);
            }
            drop(off);
        }
        Tool::View => {
            let spacing = ui.clone_style().item_spacing()[0];
            bar::action_group_spaced(ui, spacing, |row| {
                let width = crate::ui::kit::menu::rich::menu_width(ui, "Show") - spacing;
                row.item(width, |ui| {
                    layers::show_menu(ui, app, actions);
                    if ui.is_item_hovered() {
                        *hint = Some("Choose whose markers stay drawn".into());
                    }
                });
                let width = crate::ui::kit::menu::rich::menu_width(ui, "View") - spacing;
                row.item(width, |ui| {
                    layers::view_menu(ui, app, actions);
                    if ui.is_item_hovered() {
                        *hint = Some("Choose what the viewport draws".into());
                    }
                });
            });
        }
        Tool::Camera => {
            camera_menu(ui, app, actions);
            if ui.is_item_hovered() {
                *hint = Some(camera_choice(app).map_or_else(|| "The editor camera".to_owned(), |c| format!("Camera: {c}")));
            }
        }
        Tool::Ground => {
            let building = app.ground_state() == crate::app::ground::GroundState::Building;
            let name = "Build AI ground";
            if button(ui, hint, tool, icon::FLAG, name, name, building) {
                actions.push(Action::BuildGround);
            }
        }
    }
}

fn gizmo(
    ui: &Ui,
    viewport: &mut ViewportView,
    hint: &mut Option<String>,
    tool: Tool,
    op: GizmoOp,
    glyph: &str,
    name: &str,
) {
    // The icon helper adds two hashes. The third keeps the ID independent of the glyph.
    let id = match op {
        GizmoOp::Translate => "#toolbar-transform-0",
        GizmoOp::Rotate => "#toolbar-transform-1",
        GizmoOp::Scale => "#toolbar-transform-2",
    };
    if button(ui, hint, tool, glyph, id, name, viewport.op == op) {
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
fn snap(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, hint: &mut Option<String>, tool: Tool) {
    let snap = &mut viewport.snap;
    let tip = snap_tip(
        snap.grid.then_some(snap.grid_step),
        snap.angle.then_some(snap.angle_step),
    );
    // The space keeps the glyph out of Dear ImGui's `###`.
    if list_button(ui, hint, tool, "# ", "Snap", &tip, snap.grid || snap.angle) {
        crate::ui::kit::popup_anchor::open_popup_below(ui, "##toolbar-snap");
    }
    if let Some(_popup) = begin_sub(ui, "##toolbar-snap") {
        snap_body(ui, app, viewport, actions, hint);
    }
}

/// Grid and angle snapping: a switch row each, with its step under it,
/// then the ground: snapping the selection onto it and sliding along it.
fn snap_body(ui: &Ui, app: &mut App, viewport: &mut ViewportView, actions: &mut Vec<Action>, hint: &mut Option<String>) {
    let snap = &mut viewport.snap;
    let grid = MenuItem::new((), "Toggle grid snapping", icon::MAP, "Snap to grid", "Moves land on grid steps").switch(snap.grid);
    let angle = MenuItem::new((), "Toggle angle snapping", icon::ROTATE, "Snap angles", "Turns land on angle steps").switch(snap.angle);
    let width = crate::ui::kit::menu::rich::rich_width(ui, &[grid.clone().row(), angle.clone().row()]);
    if crate::ui::kit::menu::rich::rich_row(ui, &grid, width) {
        snap.grid = !snap.grid;
    }
    let settings = Settings::new(ui, &["Step"]);
    if settings.show(ui, "Step", |w| step(ui, hint, "Grid step", "how far a move jumps, in world units", "", &mut snap.grid_step, &GRID_STEPS, w)) {
        snap.grid = true;
    }
    if crate::ui::kit::menu::rich::rich_row(ui, &angle, width) {
        snap.angle = !snap.angle;
    }
    if settings.show(ui, "Step", |w| step(ui, hint, "Angle step", "how far a turn jumps, in degrees", "\u{b0}", &mut snap.angle_step, &ANGLE_STEPS, w)) {
        snap.angle = true;
    }
    // The ground: one action and two switches, each with its key.
    let drop = MenuItem::new((), "Snap to ground", icon::MOUNTAIN, "Snap to ground", "Put the selection on the surface below it")
        .shortcut(crate::app::shortcuts::text(crate::app::shortcuts::Command::SnapToGround))
        .off(tool_off(app, Tool::Drop));
    let slide = MenuItem::new((), "Slide along the ground", icon::MOVE, "Slide along the ground", "Dragging the gizmo slides over the surface under the pointer; hold Shift to slide for one drag")
        .shortcut("Shift")
        .switch(app.tool_options.slide);
    let align = MenuItem::new((), "Align to the surface", icon::FOCUS, "Align to the surface", "Snapping and sliding tilt a placement to the surface's normal")
        .switch(app.tool_options.ground_align);
    let width = crate::ui::kit::menu::rich::rich_width(ui, &[drop.clone().row(), slide.clone().row(), align.clone().row()]);
    crate::ui::kit::menu::rich::menu_group(ui, "Ground", width);
    if crate::ui::kit::menu::rich::rich_row(ui, &drop, width) {
        actions.push(super::snap_to_ground_action(app));
    }
    if crate::ui::kit::menu::rich::rich_row(ui, &slide, width) {
        app.tool_options.slide = !app.tool_options.slide;
    }
    if crate::ui::kit::menu::rich::rich_row(ui, &align, width) {
        app.tool_options.ground_align = !app.tool_options.ground_align;
    }
}

/// The Add placement button: its list arms placing a new entry of a block (a
/// spawn point, a netgame flag, an object from its palette) at the next
/// click on the level. Its tooltip names the armed placement.
fn place(ui: &Ui, app: &mut App, viewport: &mut ViewportView, hint: &mut Option<String>, tool: Tool) {
    let armed = viewport.placing.map(|(kind, _)| kind);
    let tip = PLACEABLE
        .iter()
        .find(|(kind, _)| Some(*kind) == armed)
        .map_or_else(
            || "Add placement: choose what to place at the next click".to_owned(),
            |(_, name)| format!("Placing {name}: click on the level"),
        );
    if list_button(ui, hint, tool, icon::PLUS, "#viewport-place", &tip, armed.is_some()) {
        crate::ui::kit::popup_anchor::open_popup_below(ui, "##toolbar-place");
    }
    if let Some(_popup) = begin_sub(ui, "##toolbar-place") {
        place_body(ui, app, viewport);
    }
}

/// What each placeable block is, on its row.
pub(super) fn place_explain(kind: scenario_edit::BlockKind) -> &'static str {
    use scenario_edit::BlockKind::*;
    match kind {
        StartingLocations => "Where players appear; set its team after",
        NetgameFlags => "A game type's spot: flag, hill, base or ball",
        NetgameEquipment => "A weapon or item that respawns on a timer",
        Weapons => "A weapon lying in the level from the start",
        Equipment => "A grenade, powerup or other pickup",
        Vehicles => "A vehicle from the level's palette",
        Scenery => "Rocks, trees and props that stay put",
        Machines => "Doors, lifts and other moving devices",
        Crates => "Props that can be knocked around",
        Creatures => "Animals and other living things no squad leads",
        _ => "An entry of this block",
    }
}

/// The placeable blocks as icon tiles, each its type glyph in its colour;
/// a pick arms it for the next click on the level.
fn place_body(ui: &Ui, app: &mut App, viewport: &mut ViewportView) {
    let armed = viewport.placing.map(|(kind, _)| kind);
    let tiles: Vec<MenuItem<scenario_edit::BlockKind>> = PLACEABLE
        .iter()
        .map(|&(kind, name)| {
            let (glyph, colour) = theme::type_glyph::placement(kind);
            MenuItem::new(kind, format!("place-{name}"), glyph, name, place_explain(kind))
                .colour(colour)
                .current(armed == Some(kind))
                .off(app.session.add_refusal(kind))
        })
        .collect();
    crate::ui::kit::menu::rich::menu_group(ui, "Add at the next click", 3.0 * crate::ui::kit::tokens::rich_menu::MENU_TILE_W + 2.0 * crate::ui::kit::tokens::rich_menu::MENU_TILE_GAP);
    if let Some(kind) = crate::ui::kit::menu::rich::rich_tiles(ui, &tiles, 3) {
        viewport.arm_place(kind, None);
    }
    // Scatter and Launcher place many, or aim one: the Place tool's own
    // sections (docs/apps/studio/editor-scenario.md, "Scatter").
    super::place_tools::section(ui, app);
}

/// Whether Play runs in Studio's own game: the simulation mounted, the
/// Spartan in the level. Outside it the editor camera is the only camera.
pub(crate) fn in_play(app: &App) -> bool {
    !app.pairing.held
        && app.pairing.link.as_deref().and_then(|l| l.own.as_ref()).is_some_and(|own| own.running)
}

/// Whether a connected game's stream carries players to follow (a game
/// Studio did not start, its picture not at rest).
fn following_offered(app: &App) -> bool {
    !app.pairing.held
        && app.pairing.shown.is_some()
        && app.pairing.link.as_deref().is_none_or(|l| l.own.is_none())
}

/// What the Camera menu names as the camera in use: Play's choice
/// (Spartan or Free cam), a connected game's follow mode, or `None` for
/// the editor camera, the only one outside Play.
pub(crate) fn camera_choice(app: &App) -> Option<&'static str> {
    if in_play(app) {
        Some(app.pairing.view.mode().label())
    } else if following_offered(app) {
        Some(app.pairing.camera.mode.label())
    } else {
        None
    }
}

fn camera_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let tip = "Frame the level, fly speed and lens";
    if let Some(_popup) = crate::ui::kit::menu::rich::menu_key(ui, "Camera", "Camera mode", tip, Bound::Shell(command_of(Tool::Camera))) {
        camera_body(ui, app, actions);
    }
}

/// The Camera list: the framing commands with their keys, the fly speed
/// and the lens as bars; in Play, Spartan or Free cam as one segmented row
/// (`play::camera::Mode::PLAY`); with a connected game's stream, its follow
/// modes. Outside Play the editor camera is the only camera: no choice.
fn camera_body(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
        ui.close_current_popup();
        return;
    }
    #[derive(Clone, Copy)]
    enum Frame {
        Map,
        Selection,
    }
    let rows: Vec<MenuRow<Frame>> = vec![
        MenuRow::group("Frame"),
        MenuItem::new(Frame::Map, "camera-frame-map", icon::MAP, "Frame scenario", "Fit the whole level in the view").shortcut(shortcuts::text(Command::FrameAll)).row(),
        MenuItem::new(Frame::Selection, "camera-frame-selection", icon::FOCUS, "Frame selection", "Fit the selection in the view")
            .shortcut(shortcuts::text(Command::Frame))
            .row(),
    ];
    let labels: Vec<String> = CameraMode::ALL.iter().map(|m| format!("{} {}", camera_glyph(*m), m.label())).collect();
    let width = crate::ui::kit::menu::rich::rich_width(ui, &rows).max(crate::ui::kit::tabs::segmented_width(ui, &labels));
    match crate::ui::kit::menu::rich::rich_rows(ui, &rows, false) {
        Some(Frame::Map) => actions.push(Action::FrameAll),
        Some(Frame::Selection) => actions.push(Action::FocusSelected),
        None => {}
    }
    crate::ui::kit::menu::rich::menu_group(ui, "Fly speed", width);
    let mut speed = app.fly_speed();
    let tip = crate::ui::kit::tips::Tip::new("Fly speed", "How fast the free camera flies, in world units a second");
    if crate::ui::kit::field::Slider::typed(ui, "##fly-speed", tip, &mut speed, width, [MIN_SPEED, MAX_SPEED],
        dear_imgui_rs::NumericFormat::new("%.1f u/s").expect("a valid float format"),
        SliderFlags::LOGARITHMIC | SliderFlags::ALWAYS_CLAMP)
    {
        actions.push(Action::SetFlySpeed(speed));
    }
    crate::ui::kit::menu::rich::menu_group(ui, "Field of view", width);
    let mut fov = app.camera_fov();
    let tip = crate::ui::kit::tips::Tip::new("Field of view", "Camera lens across a 4:3 view, as the game measures it. 70 is the game's own");
    if crate::ui::kit::field::Slider::typed(ui, "##camera-fov", tip, &mut fov, width,
        [crate::camera::MIN_FOV, crate::camera::MAX_FOV], dear_imgui_rs::NumericFormat::new("%.0f°").expect("a valid float format"),
        SliderFlags::ALWAYS_CLAMP)
    {
        actions.push(Action::SetCameraFov(fov));
    }
    if in_play(app) {
        use crate::play::camera::Mode;
        crate::ui::kit::menu::rich::menu_group(ui, "Play", width);
        let mode = app.pairing.view.mode();
        let options: Vec<&str> = Mode::PLAY.iter().map(|m| m.label()).collect();
        let at = Mode::PLAY.iter().position(|m| *m == mode).unwrap_or(1);
        let off = crate::ui::kit::touch::disabled::off_if(ui, app.pairing.input.captured(), "The game has the mouse and keys: release them first");
        if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &options, &Mode::PLAY.map(Mode::does), "camera-play", at) {
            app.pairing.view.choose(Mode::PLAY[i], None);
        }
        drop(off);
    } else if following_offered(app) {
        crate::ui::kit::menu::rich::menu_group(ui, "Follow", width);
        let mode = app.pairing.camera.mode;
        let at = CameraMode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
        let options: Vec<&str> = labels.iter().map(String::as_str).collect();
        if let Some(i) = crate::ui::kit::tabs::segmented_tips(ui, &options, &CAMERA_DOES, "camera-mode", at)
            && let Err(why) = Play::set_camera_mode(app, CameraMode::ALL[i])
        {
            app.error(why);
        }
    }
}

/// What each of `CameraMode::ALL` does with the view.
const CAMERA_DOES: [&str; 4] = [
    "Moves only with your mouse and keys",
    "Keeps the player in the middle, and turns with your mouse",
    "Looks out of the player's head",
    "Moves exactly as the running game's own camera does",
];

/// A camera mode's glyph on its segment.
fn camera_glyph(mode: CameraMode) -> &'static str {
    match mode {
        CameraMode::Free => icon::MOVE,
        CameraMode::Follow => icon::USERS,
        CameraMode::Eyes => icon::EYE,
        CameraMode::Game => icon::PLAY,
    }
}

/// The icon button of `tool`, whose key goes with its tooltip. `id` is its
/// stable script target, `tip` its one-line tooltip and the status bar's
/// hint.
fn button(ui: &Ui, hint: &mut Option<String>, tool: Tool, glyph: &str, id: &str, tip: &str, active: bool) -> bool {
    tool_button(ui, hint, tool, glyph, id, tip, active, false)
}

/// A [`button`] that opens a list: its corner is marked
/// (docs/apps/studio/frame.md, "Controls").
fn list_button(ui: &Ui, hint: &mut Option<String>, tool: Tool, glyph: &str, id: &str, tip: &str, active: bool) -> bool {
    tool_button(ui, hint, tool, glyph, id, tip, active, true)
}

#[allow(clippy::too_many_arguments)]
fn tool_button(
    ui: &Ui,
    hint: &mut Option<String>,
    tool: Tool,
    glyph: &str,
    id: &str,
    tip: &str,
    active: bool,
    opens: bool,
) -> bool {
    let clicked = crate::ui::kit::button::tool(ui, glyph, id, active, opens); // tip: describe gives it
    describe(ui, hint, tip, Bound::Shell(command_of(tool)));
    clicked
}

fn step(
    ui: &Ui,
    hint: &mut Option<String>,
    name: &str,
    does: &str,
    suffix: &str,
    value: &mut f32,
    steps: &[f32],
    room: f32,
) -> bool {
    let combo = crate::ui::kit::field::combo(ui, &format!("##{name}"), &format!("{value}{suffix}"), room.min(72.0)); // tip: describe gives it
    let mut changed = false;
    if let Some(_combo) = combo {
        for &s in steps {
            if crate::ui::kit::menu::MenuRow::from_label(&format!("{s}{suffix}"))
                .radio(s == *value)
                .does(does)
                .show(ui)
            {
                *value = s;
                changed = true;
            }
        }
    }
    describe(ui, hint, &format!("{name}: {does}"), Bound::None);
    changed
}

/// The last item's tooltip with the key that does the same, and the status
/// bar's hint.
fn describe(ui: &Ui, hint: &mut Option<String>, text: &str, key: Bound) {
    if ui.is_item_hovered() {
        let chord = key.chord();
        *hint = Some(crate::ui::kit::tools::tip_with_key(text, (!chord.is_empty()).then_some(chord.as_str())));
    }
    tips::says_key(ui, text, key);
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

    fn strip(room: f32) -> Strip {
        layout(room, 30.0, 9.0, &[], 0.0, 48.0, 70.0)
    }

    #[test]
    fn the_transform_group_fits_as_one_unit_before_optional_menus() {
        assert!(strip(89.0).transform.is_empty());
        assert_eq!(strip(90.0).transform, &[Tool::Objects, Tool::Move, Tool::Rotate]);
        assert_eq!(strip(180.0).menus, &[Tool::View]);
        assert_eq!(strip(900.0).transform, TRANSFORM);
    }

    #[test]
    fn viewport_menus_fit_at_their_exact_width_and_overflow_below_it() {
        assert_eq!(strip(208.0).menus, &[Tool::Camera, Tool::View]);
        assert_eq!(strip(207.0).menus, &[Tool::View]);
        assert_eq!(strip(138.0).menus, &[Tool::View]);
        assert!(strip(137.0).menus.is_empty());
    }

    #[test]
    fn placement_and_axes_share_one_group_with_room_for_its_divider() {
        // Four transforms, two menus, a divider replacing one gap and two icons.
        let width = 120.0 + 118.0 + 9.0 + 60.0;
        assert!(strip(width - 1.0).placement.is_empty());
        assert_eq!(strip(width).placement, &[Tool::Place, Tool::Axes]);
        assert_eq!(strip(width + 30.0).placement, PLACEMENT);
    }

    #[test]
    fn blockout_folds_plan_before_camera_leaves_the_rail() {
        // Three core icons (90), Block-out with Plan (154) and Camera +
        // View (118) need 362; without Plan on the strip, 328 is enough.
        let strip = layout(340.0, 30.0, 9.0, BLOCKOUT, 145.0, 48.0, 70.0);
        assert_eq!(strip.mode, &BLOCKOUT[..3]);
        assert_eq!(strip.menus, &[Tool::Camera, Tool::View]);
        assert_eq!(layout(370.0, 30.0, 9.0, BLOCKOUT, 145.0, 48.0, 70.0).mode, BLOCKOUT);
    }

    #[test]
    fn every_world_tool_is_on_the_strip_or_in_more_at_every_width() {
        const MODES: [(&[Tool], f32); 3] = [(&[], 0.0), (FORGE, 56.0), (BLOCKOUT, 145.0)];
        for (mode, width) in MODES {
            for room in 0..=600 {
                let strip = layout(room as f32, 30.0, 9.0, mode, width, 48.0, 70.0);
                let mut used = (strip.transform.len() + strip.placement.len()) as f32 * 30.0;
                if !strip.placement.is_empty() { used += 9.0; }
                if !strip.mode.is_empty() {
                    assert!(mode.starts_with(strip.mode));
                    let kept = if strip.mode.len() == mode.len() { width } else { width - 30.0 };
                    used += kept + 9.0;
                }
                if strip.menus.contains(&Tool::View) { used += 48.0; }
                if strip.menus.contains(&Tool::Camera) { used += 70.0; }
                assert!(used <= room as f32, "overflow at {room} with {mode:?}");
                let mut tools = [strip.transform, strip.placement, strip.mode, strip.menus].concat();
                // Add placement is in Find and add, outside MORE_GROUPS.
                let hidden = strip.hidden().collect::<Vec<_>>();
                if hidden.contains(&Tool::Place) { tools.push(Tool::Place); }
                for (_, group) in MORE_GROUPS {
                    tools.extend(group.iter().copied().filter(|t| hidden.contains(t)));
                }
                assert_eq!(tools.len(), Tool::ALL.len());
                assert!(Tool::ALL.iter().all(|tool| tools.contains(tool)));
            }
        }
    }

    /// Every row More lists has a key in the table, and a key that is the
    /// row's own: no two rows share one, and none is a camera flying key.
    #[test]
    fn every_more_row_has_its_own_key() {
        use crate::app::shortcuts::{Command as C, flies, text};
        let mut keys: Vec<(String, String)> = Vec::new();
        for (_, tools) in MORE_GROUPS {
            for &tool in tools {
                keys.push((key_text(tool), tool.title().to_owned()));
            }
        }
        for id in ["bsps", "map-text", "new-tag"] {
            keys.push((text(C::Tool(id)), id.to_owned()));
        }
        keys.push((text(C::Find), "find".to_owned()));
        keys.push((text(C::Tool("place")), "place".to_owned()));
        for (i, (key, name)) in keys.iter().enumerate() {
            assert!(!key.is_empty(), "{name} has no key");
            if let Some((_, other)) = keys[i + 1..].iter().find(|(k, _)| k == key) {
                // The same row listed twice (Place is in both lists) is fine.
                assert_eq!(name, other, "{key} is on {name} and {other}");
            }
        }
        for row in crate::app::shortcuts::TABLE {
            if let crate::app::shortcuts::Run::Shell(C::Tool(id)) = row.run {
                assert!(!flies(row.chord), "{id} is on a flying key");
                assert!(tool_of(id).is_some() || matches!(id, "bsps" | "map-text" | "new-tag"), "{id} names no tool");
            }
        }
    }

    #[test]
    fn a_tool_id_finds_its_tool() {
        for tool in Tool::ALL {
            assert_eq!(tool_of(tool_id(tool)), Some(tool));
        }
    }

    #[test]
    fn the_snap_tooltip_names_what_is_on() {
        assert_eq!(snap_tip(None, None), "Snap: off");
        assert_eq!(snap_tip(Some(0.5), None), "Snap: grid 0.5");
        assert_eq!(snap_tip(Some(0.5), Some(15.0)), "Snap: grid 0.5, angle 15°");
    }
}
