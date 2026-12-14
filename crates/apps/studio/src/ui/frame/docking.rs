                window.build(|| {
                    super::super::library::draw(ui, app, &mut self.library, "here", true, gpu, &mut self.map_list, actions);
                    // A window here must end on an item (the abort in
                    // `ImGui::End()` under `dock_panel`).
                    theme::settle_cursor(ui);
                });//! The frame's dock (docs/apps/studio/frame.md, "Docking"): the panels of
//! the window laid out from the tree of `app::dock`, each place with a
//! strip of tabs, the dividers between places, the panels that float, and
//! the drag that moves a panel by its tab.
//!
//! ```text
//! +--------------------------+-+--------------------------+
//! | World  Tags         [x]  ||| Inspector  Outliner  [x] |
//! +--------------------------+ +--------------------------+
//! | the panel's body         ||| the panel's body         |
//! +--------------------------+-+--------------------------+
//! ```
//!
//! A drag of a tab shows where it would land (`target_at`): in the middle
//! of a place as a tab, along a side of it as a split beside it, along the
//! window's left, right or bottom edge. Let go outside the window and the
//! panel floats. The panels draw as they always did, into the rectangle
//! the dock gives them (`dock_panel`).
use std::collections::BTreeSet;

use dear_imgui_rs::MouseCursor;

use super::*;
use crate::app::dock::{Area, Auto, Axis, Divider, Drop, Float, GAP, Leaf, Panel, Placed, Side};
use crate::app::level_tab::LevelTab;

/// What the dock keeps between frames: the panel being dragged by its
/// tab, and what the last frame saw of the app's own choices.
#[derive(Default)]
pub(crate) struct DockUi {
    drag: Option<Panel>,
    seen_tool: Option<LevelTab>,
    seen_tools_front: Option<bool>,
}

/// The size a panel floats at when it is let go outside the window.
const FLOAT_SIZE: [f32; 2] = [380.0, 480.0];
/// The smallest a floating panel is dragged to.
const FLOAT_MIN: [f32; 2] = [240.0, 160.0];
/// The band along the window's left, right and bottom edges that docks a
/// panel along the whole edge.
const EDGE_BAND: f32 = 28.0;

fn rect_of(a: Area) -> Rect {
    Rect::new(a.x, a.y, a.w, a.h)
}

fn area_of(r: Rect) -> Area {
    Area::new(r.pos[0], r.pos[1], r.size[0], r.size[1])
}

/// Whether the panel has something to draw now. A panel that has not keeps
/// its place in the dock and takes no room.
pub(super) fn available(app: &App, panel: Panel) -> bool {
    // A floating home was put beside the work on purpose.
    let parked = || home_parked(app) && !app.frame.docks[panel_index(app)].is_floating(panel);
    match panel {
        Panel::World => (map_is_visible(app) || app.loaded_halo1().is_some()) && !parked(),
        Panel::Library => !parked(),
        Panel::Console | Panel::Problems | Panel::Jobs | Panel::Patches | Panel::Imports => true,
        Panel::Bench => !level_panel::tools_front(app),
        _ => !repository(app) && app.level_tab().is_some(),
    }
}

/// Layout filters out World until a level is open. The document strip
/// still owns the shared Tags switch even when only its pane survived.
fn shared_home(dock: &crate::app::dock::Dock, visible: &[Panel]) -> bool {
    visible.iter().any(|p| matches!(p, Panel::World | Panel::Library))
        && dock.neighbours(Panel::World).contains(&Panel::Library)
}

/// The rail of tool icons at a place's outer edge, and one icon in it.
pub(crate) const RAIL_W: f32 = 40.0;
const RAIL_ICON: f32 = 32.0;
/// The head over a tool's body where no strip is: the tool's name.
const RAIL_HEAD: f32 = 28.0;

/// The tools a place shows on a rail: two or more of the Map home's tools
/// make a rail; one alone is a tab.
pub(super) fn rail_tools(leaf: &Leaf) -> Vec<Panel> {
    let tools: Vec<Panel> = leaf.panels.iter().copied().filter(|p| p.tool().is_some()).collect();
    if tools.len() >= 2 { tools } else { Vec::new() }
}

/// Where the rail of a place sits: along the place's edge that is nearer
/// the window's edge, so it follows the place to the left or the right.
pub(super) fn rail_rect(place: Area, window: Area) -> Rect {
    let left = place.x + place.w * 0.5 < window.x + window.w * 0.5;
    let w = RAIL_W.min(place.w);
    Rect::new(if left { place.x } else { place.x + place.w - w }, place.y, w, place.h)
}

/// What a place has left beside its rail.
fn rail_rest(place: Area, rail: Rect) -> Rect {
    let w = (place.w - rail.size[0] - GAP).max(1.0);
    let x = if rail.pos[0] <= place.x { place.x + rail.size[0] + GAP } else { place.x };
    Rect::new(x, place.y, w, place.h)
}

/// The document row already identifies a tag editor; the Inspector tab is
/// redundant when it is the only ordinary label and its tool rail remains
/// available for panel actions.
fn redundant_inspector_label(
    labels: &[(Panel, String)],
    active: Panel,
    tag_selected: bool,
    has_rail: bool,
) -> bool {
    has_rail
        && tag_selected
        && active == Panel::Bench
        && labels.len() == 1
        && labels[0].0 == Panel::Bench
}

/// The document row's selected tab, using the same conditions under which
/// `document_tabs` marks its front document as selected.
fn tag_document_selected(app: &App) -> bool {
    !app.frame.home
        && app.browsing().is_none()
        && matches!(app.front_doc(), Some(crate::app::shell::Doc::Tag(_)))
        && (!app.frame.repository || app.frame.chain.current().is_some())
}

/// What a tab's menu asks for.
enum Ask {
    Float(Panel),
    Close(Panel),
    Edge(Panel, Side),
}

/// Where a drag of a tab would land.
enum Hit {
    /// Outside the window: the panel floats.
    Outside,
    /// Over the window, but nothing to land on.
    Nothing,
    Zone(Drop, Area),
}

/// The tab strip's labels, a drawer's with its count.
fn tab_label(app: &mut App, panel: Panel) -> String {
    match panel {
        Panel::Jobs => counted("Jobs", app.jobs.running_count()),
        Panel::Patches => counted("Pending edits", app.patch_view().rows.len()),
        Panel::Imports => app.imports_tab_label(),
        Panel::Problems => counted("Problems", app.problems.badge().0),
        other => other.label().to_owned(),
    }
}

/// The windows begun so far this frame.
fn active_windows() -> Vec<*mut dear_imgui_rs::sys::ImGuiWindow> {
    use dear_imgui_rs::sys;
    let mut out = Vec::new();
    // SAFETY: the UI thread's context; the list is read at once and the
    // pointers are not kept past the frame.
    unsafe {
        let ctx = sys::igGetCurrentContext();
        if ctx.is_null() {
            return out;
        }
        let list = &(*ctx).Windows;
        for i in 0..list.Size.max(0) as usize {
            let w = *list.Data.add(i);
            if !w.is_null() && (*w).Active {
                out.push(w);
            }
        }
    }
    out
}

/// Bring the windows begun since `before` over the ones before them, so a
/// floating panel is over the places it overlaps (a window keeps the
/// place it first took in the stack otherwise).
fn raise_since(before: &[*mut dear_imgui_rs::sys::ImGuiWindow]) {
    use dear_imgui_rs::sys;
    let transient = sys::ImGuiWindowFlags_ChildWindow | sys::ImGuiWindowFlags_Tooltip | sys::ImGuiWindowFlags_Popup;
    for w in active_windows() {
        // SAFETY: a window of this frame's list, on the UI thread.
        unsafe {
            if !before.contains(&w) && (*w).Flags & transient == 0 {
                sys::igBringWindowToDisplayFront(w);
            }
        }
    }
}

/// What a drag of a tab at `m` would do, over `area` with `placed`.
fn target_at(placed: &Placed, area: Area, m: [f32; 2], panel: Panel) -> Hit {
    if panel == Panel::Imports || placed.leaves.iter().any(|l| l.active == Panel::Imports && l.rect.contains(m)) {
        return Hit::Nothing;
    }
    if !area.contains(m) {
        return Hit::Outside;
    }
    // The window's own edges.
    let (band_w, band_h) = (area.w * 0.25, area.h * 0.25);
    if m[0] < area.x + EDGE_BAND {
        return Hit::Zone(Drop::Window(Side::Left), Area::new(area.x, area.y, band_w, area.h));
    }
    if m[0] >= area.x + area.w - EDGE_BAND {
        return Hit::Zone(Drop::Window(Side::Right), Area::new(area.x + area.w - band_w, area.y, band_w, area.h));
    }
    if m[1] >= area.y + area.h - EDGE_BAND {
        return Hit::Zone(Drop::Window(Side::Bottom), Area::new(area.x, area.y + area.h - band_h, area.w, band_h));
    }
    let Some(leaf) = placed.leaves.iter().find(|l| l.rect.contains(m)) else {
        return Hit::Nothing;
    };
    // Beside a panel of the place that is not the one dragged.
    let Some(reference) = leaf.panels.iter().copied().find(|p| *p != panel) else {
        return Hit::Nothing;
    };
    let r = leaf.rect;
    let (u, v) = ((m[0] - r.x) / r.w.max(1.0), (m[1] - r.y) / r.h.max(1.0));
    if m[1] < r.y + theme::STRIP_H || ((0.25..0.75).contains(&u) && (0.25..0.75).contains(&v)) {
        return Hit::Zone(Drop::Tab(reference), r);
    }
    let nearest = [(u, Side::Left), (1.0 - u, Side::Right), (v, Side::Top), (1.0 - v, Side::Bottom)]
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(Side::Right, |(_, s)| s);
    let half = match nearest {
        Side::Left => Area::new(r.x, r.y, r.w * 0.5, r.h),
        Side::Right => Area::new(r.x + r.w * 0.5, r.y, r.w * 0.5, r.h),
        Side::Top => Area::new(r.x, r.y, r.w, r.h * 0.5),
        Side::Bottom => Area::new(r.x, r.y + r.h * 0.5, r.w, r.h * 0.5),
    };
    Hit::Zone(Drop::Edge(reference, nearest), half)
}

fn panel_menu(ui: &Ui, panel: Panel) -> Option<Ask> {
    let _menu = ui.begin_popup_context_item()?;
    if ui.menu_item("Float") {
        return Some(Ask::Float(panel));
    }
    if panel.closable() && ui.menu_item("Close") {
        return Some(Ask::Close(panel));
    }
    ui.separator();
    for (text, side) in [("Dock left", Side::Left), ("Dock right", Side::Right), ("Dock at the bottom", Side::Bottom)] {
        if ui.menu_item(text) {
            return Some(Ask::Edge(panel, side));
        }
    }
    None
}

impl Studio {
    /// The footer is the tab strip for a drawer-only dock. Retain all
    /// the tab's placement actions on the same hit target.
    pub(super) fn footer_dock_actions(&mut self, ui: &Ui, app: &mut App, drawer: Drawer) {
        let idx = panel_index(app);
        if drawer == Drawer::Imports || app.frame.panels[idx].locked || scripts_in_front(app) || cinematics_in_front(app) || full_width_editor(app) {
            return;
        }
        let panel = Panel::of_drawer(drawer);
        if ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
            self.dock_ui.drag = Some(panel);
        }
        self.dock_ask(ui, app, idx, panel_menu(ui, panel));
    }


    /// The dock of the workspace in front, in `area`: its places with
    /// their tabs and panels, the dividers, the floating panels and a drag
    /// in progress.
    pub(super) fn dock_body(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, area: Rect, actions: &mut Vec<Action>) {
        let idx = panel_index(app);
        self.dock_sync(app, idx);
        // A parked World takes no input.
        if app.pairing.input.captured() && !app.game_window.popped() && home_parked(app) {
            app.pairing.input.request_release();
        }
        let avail: BTreeSet<Panel> = Panel::ALL.into_iter().filter(|p| available(app, *p)).collect();
        let placed = {
            let vis = |p: Panel| avail.contains(&p);
            let auto = |kind: Auto, a: Area| match kind {
                Auto::Main(_) => main_share(app, a.w),
                Auto::Drawer => ((a.h - drawer_height(app, a.h)) / a.h.max(1.0)).clamp(0.05, 0.95),
            };
            app.frame.docks[idx].place(area_of(area), &vis, &auto)
        };
        let locked = app.frame.panels[idx].locked;
        app.frame.dock_seen = placed.leaves.iter().map(|l| (l.active, l.rect)).collect();

        for leaf in &placed.leaves {
            self.dock_leaf(ui, app, gpu, idx, leaf, area_of(area), locked, actions);
        }
        // After the places, so a divider's hit area is over their edges.
        for divider in &placed.dividers {
            self.dock_divider(ui, app, idx, divider, locked);
        }
        self.dock_floats(ui, app, gpu, idx, &avail, locked, actions);

        // The Scenario tags list's outlines in the viewport go with the list.
        let tags_shown = placed.leaves.iter().any(|l| l.active == Panel::Tags)
            || app.frame.docks[idx].floats.iter().any(|f| f.panel == Panel::Tags && avail.contains(&Panel::Tags));
        if !tags_shown {
            self.sidebar_tags.release(app);
        }
        self.dock_drag_frame(ui, app, idx, &placed, area_of(area));
    }

    /// Bring the dock and the app's own choices into step: the drawer's
    /// tab, the tool a lens or the chain names, the home in front.
    fn dock_sync(&mut self, app: &mut App, idx: usize) {
        // A scenario lens that names a tool shows the tool.
        if let Bench::Link(l) = bench_of(app)
            && scenario_head(&l)
            && let Some(tool) = LevelTab::of_lens(&l.lens)
        {
            app.choose_level_tab(tool);
        }
        // The drawer: `frame.drawer` changed from outside (the row, the
        // API, a state's fix), or the dock changed it by closing a tab.
        let front = app.frame.docks[idx].front_drawer();
        if app.frame.drawer != app.frame.drawer_seen {
            let want = app.frame.drawer;
            app.frame.docks.iter_mut().for_each(|d| d.set_drawer(want));
        } else if front != app.frame.drawer {
            app.frame.drawer = front;
            app.frame.docks.iter_mut().for_each(|d| d.set_drawer(front));
        }
        app.frame.drawer_seen = app.frame.drawer;

        let repository = repository(app);
        let tools_front = level_panel::tools_front(app);
        let tool = app.level_tab();
        let (tool_changed, front_changed) =
            (tool != self.dock_ui.seen_tool, Some(tools_front) != self.dock_ui.seen_tools_front);
        (self.dock_ui.seen_tool, self.dock_ui.seen_tools_front) = (tool, Some(tools_front));
        let dock = &mut app.frame.docks[idx];
        // The home in front is the tab of the place the two share.
        if dock.neighbours(Panel::World).contains(&Panel::Library) {
            dock.activate(if repository { Panel::Library } else { Panel::World });
        }
        match (tools_front, tool) {
            (true, Some(tool)) if tool_changed || front_changed => dock.open(Panel::of_tool(tool)),
            (false, _) if front_changed => dock.activate(Panel::Bench),
            _ => {}
        }
    }

    /// One place: its tab strip over its active panel.
    fn dock_leaf(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        idx: usize,
        leaf: &Leaf,
        window: Area,
        locked: bool,
        actions: &mut Vec<Action>,
    ) {
        // A place of tools has the rail of their icons at its outer edge.
        let tools = rail_tools(leaf);
        let rail = (!tools.is_empty()).then(|| rail_rect(leaf.rect, window));
        let place = match rail {
            Some(r) => rail_rest(leaf.rect, r),
            None => rect_of(leaf.rect),
        };
        // The two homes sharing a place are chosen by the document row's
        // World | Tags switch, not by tabs.
        let homes = shared_home(&app.frame.docks[idx], &leaf.panels);
        let labels: Vec<(Panel, String)> = leaf
            .panels
            .iter()
            .filter(|p| rail.is_none() || !tools.contains(p))
            .filter(|p| !homes || !matches!(p, Panel::World | Panel::Library))
            .map(|p| (*p, tab_label(app, *p)))
            .collect();
        let hide_inspector_label =
            redundant_inspector_label(&labels, leaf.active, tag_document_selected(app), rail.is_some());
        // Where a rail or the home switch chooses, the strip holds the other
        // panels and is not there when there are none: the tool's name heads
        // the body.
        let drawer_only = leaf.panels.iter().all(|p| p.drawer().is_some());
        let has_strip = !drawer_only && ((rail.is_none() && !homes) || !labels.is_empty()) && !hide_inspector_label;
        let head_h = if !has_strip && leaf.active.tool().is_some() { RAIL_HEAD } else { 0.0 };
        let (strip, body) = if has_strip {
            place.cut_top(theme::STRIP_H)
        } else if head_h > 0.0 {
            place.cut_top(head_h)
        } else {
            (Rect::new(place.pos[0], place.pos[1], place.size[0], 0.0), place)
        };
        let name = format!("##dock-strip-{}", leaf.path.iter().map(|b| if *b { '1' } else { '0' }).collect::<String>());
        let mut clicked = None;
        let mut dragged = None;
        let mut ask = None;
        let mut closed = false;
        if has_strip {
            let _pad = ui.push_style_var(StyleVar::WindowPadding([theme::BAR_PAD_X, 0.0]));
            let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
            let window = pinned(ui.window(&name), strip, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE);
            window.build(|| {
                let _popups = theme::popup_padding(ui);
                let bottom = strip.pos[1] + strip.size[1];
                ui.get_window_draw_list()
                    .add_line([strip.pos[0], bottom - 0.5], [strip.pos[0] + strip.size[0], bottom - 0.5], theme::RULE)
                    .build();
                // The tabs that fit, the active one always among them; the
                // rest are in a menu.
                let room = strip.size[0] - 2.0 * theme::BAR_PAD_X - theme::control_h() - 48.0;
                let mut shown: Vec<usize> = Vec::new();
                let mut used = 0.0;
                for (i, (_, label)) in labels.iter().enumerate() {
                    let w = theme::tab_width(ui, label, None) + theme::SEGMENT_GAP;
                    if used + w > room && !shown.is_empty() {
                        break;
                    }
                    used += w;
                    shown.push(i);
                }
                let active = labels.iter().position(|(p, _)| *p == leaf.active).unwrap_or(0);
                if !shown.contains(&active) {
                    shown.pop();
                    shown.push(active);
                }
                ui.set_cursor_pos([theme::BAR_PAD_X, theme::STRIP_INSET_Y]);
                for (n, i) in shown.iter().enumerate() {
                    let (panel, label) = &labels[*i];
                    if n > 0 {
                        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
                    }
                    let tab = controls::document_tab(ui, label, &format!("dock-tab-{}", panel.id()), *panel == leaf.active);
                    if !locked && ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                        dragged = Some(*panel);
                    } else if tab {
                        clicked = Some(*panel);
                    }
                    if !locked {
                        if let Some(action) = panel_menu(ui, *panel) {
                            ask = Some(action);
                        }
                    }
                }
                if shown.len() < labels.len() {
                    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
                    let more = labels.len() - shown.len();
                    if let Some(_menu) = controls::menu(ui, &format!("+{more}"), &format!("dock-more-{}", leaf.panels[0].id()), "More panels in this place") {
                        for (i, (panel, label)) in labels.iter().enumerate() {
                            if !shown.contains(&i) && ui.selectable_config(label).build() {
                                clicked = Some(*panel);
                            }
                        }
                    }
                }
                // The World has no close button: it never closes
                // (`Panel::closable`).
                if !locked && leaf.active.closable() {
                    ui.set_cursor_pos([strip.size[0] - theme::BAR_PAD_X - theme::control_h(), theme::STRIP_INSET_Y]);
                    closed = theme::icon_button(ui, theme::icon::CLOSE, &format!("dock-close-{}", leaf.active.id()), "Close this panel (the Workspace menu opens it again)", false);
                }
            });
        }
        if head_h > 0.0 {
            self.rail_head(ui, &leaf.path, strip, leaf.active);
        }
        if let Some(rail) = rail
            && let Some((picked, dragging, menu)) = self.dock_rail(ui, leaf, &tools, rail, locked, hide_inspector_label)
        {
            if dragging {
                dragged = Some(picked);
            } else if menu.is_some() {
                ask = menu;
            } else {
                clicked = Some(picked);
            }
        }
        self.dock_panel(ui, app, gpu, leaf.active, body, actions);

        if let Some(panel) = dragged {
            self.dock_ui.drag = Some(panel);
        }
        if let Some(panel) = clicked {
            self.dock_pick(app, idx, panel);
        }
        if closed && leaf.active.closable() {
            app.frame.docks[idx].close(leaf.active);
        }
        self.dock_ask(ui, app, idx, ask);
    }

    /// The tool's name over its body where the place has a rail and no strip.
    fn rail_head(&mut self, ui: &Ui, path: &[bool], head: Rect, tool: Panel) {
        let Some(tab) = tool.tool() else { return };
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        let name = format!("##dock-strip-{}", path.iter().map(|b| if *b { '1' } else { '0' }).collect::<String>());
        pinned(ui.window(&name), head, flags).build(|| {
            ui.set_cursor_pos([ui.cursor_pos()[0], ((RAIL_HEAD - ui.text_line_height()) * 0.5).round()]);
            theme::type_glyph::lead(ui, theme::type_glyph::level_tab(tab));
            let _bold = ui.push_font(self.fonts.bold);
            ui.text_colored(theme::TEXT, tab.label());
        });
    }

    /// The rail: one icon a tool, top down, the front one lit. Answers the
    /// icon clicked or dragged, or what its menu asks for.
    fn dock_rail(
        &mut self,
        ui: &Ui,
        leaf: &Leaf,
        tools: &[Panel],
        rail: Rect,
        locked: bool,
        inspector_actions: bool,
    ) -> Option<(Panel, bool, Option<Ask>)> {
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let name = format!("##dock-rail-{}", leaf.path.iter().map(|b| if *b { '1' } else { '0' }).collect::<String>());
        let _surface = ui.push_style_color(StyleColor::WindowBg, theme::INPUT);
        pinned(ui.window(&name), rail, flags)
            .build(|| {
                let _popups = theme::popup_padding(ui);
                let x = ((ui.window_size()[0] - RAIL_ICON) * 0.5).round();
                let mut out = None;
                for (n, panel) in tools.iter().enumerate() {
                    let Some(tab) = panel.tool() else { continue };
                    ui.set_cursor_pos([x, 4.0 + n as f32 * (RAIL_ICON + 2.0)]);
                    let clicked = controls::level_tab(ui, tab, RAIL_ICON, *panel == leaf.active, tab.label());
                    if !locked && ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                        out = Some((*panel, true, None));
                    } else if clicked {
                        out = Some((*panel, false, None));
                    }
                    if !locked && let Some(_menu) = ui.begin_popup_context_item() {
                        let mut ask = None;
                        if ui.menu_item("Float") {
                            ask = Some(Ask::Float(*panel));
                        }
                        if ui.menu_item("Close") {
                            ask = Some(Ask::Close(*panel));
                        }
                        ui.separator();
                        for (text, side) in [("Dock left", Side::Left), ("Dock right", Side::Right), ("Dock at the bottom", Side::Bottom)] {
                            if ui.menu_item(text) {
                                ask = Some(Ask::Edge(*panel, side));
                            }
                        }
                        if ask.is_some() {
                            out = Some((*panel, false, ask));
                        }
                    }
                }
                if inspector_actions && !locked {
                    ui.set_cursor_pos([x, 4.0 + tools.len() as f32 * (RAIL_ICON + 2.0)]);
                    if let Some(_menu) = controls::menu(ui, "…", "dock-inspector-actions", "Inspector panel actions") {
                        let mut ask = None;
                        if ui.menu_item("Float") {
                            ask = Some(Ask::Float(Panel::Bench));
                        }
                        if ui.menu_item("Close") {
                            ask = Some(Ask::Close(Panel::Bench));
                        }
                        ui.separator();
                        for (text, side) in [("Dock left", Side::Left), ("Dock right", Side::Right), ("Dock at the bottom", Side::Bottom)] {
                            if ui.menu_item(text) {
                                ask = Some(Ask::Edge(Panel::Bench, side));
                            }
                        }
                        if ask.is_some() {
                            out = Some((Panel::Bench, false, ask));
                        }
                    }
                }
                out
            })
            .flatten()
    }

    /// A tab was clicked: its panel comes forward, and the app's own state
    /// says the same (the home in front, the tool).
    fn dock_pick(&mut self, app: &mut App, idx: usize, panel: Panel) {
        app.frame.docks[idx].activate(panel);
        match panel {
            Panel::Library => show_repository(app),
            Panel::World => show_map(app),
            Panel::Bench => {}
            p if p.drawer().is_some() => {
                app.frame.drawer = p.drawer();
            }
            tool => {
                if let Some(tab) = tool.tool() {
                    app.choose_level_tab(tab);
                }
            }
        }
    }

    fn dock_ask(&mut self, ui: &Ui, app: &mut App, idx: usize, ask: Option<Ask>) {
        let Some(ask) = ask else { return };
        let dock = &mut app.frame.docks[idx];
        match ask {
            Ask::Close(panel) => dock.close(panel),
            Ask::Edge(panel, side) => {
                dock.dock(panel, crate::app::dock::Drop::Window(side));
            }
            Ask::Float(panel) => {
                let at = ui.io().mouse_pos();
                dock.float(panel, Area::new(at[0] - 24.0, at[1] - 12.0, FLOAT_SIZE[0], FLOAT_SIZE[1]));
            }
        }
    }

    /// One panel's body in `r`: what it always drew.
    fn dock_panel(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, panel: Panel, r: Rect, actions: &mut Vec<Action>) {
        match panel {
            Panel::World => {
                let _t = crate::perf::span("ui.viewport");
                self.viewport_window(ui, app, gpu, r, actions);
            }
            Panel::Library => {
                let _t = crate::perf::span("ui.here");
                let window = pinned(ui.window("Library###here-library"), r, WindowFlags::empty());
                window.build(|| {
                    super::super::library::draw(ui, app, &mut self.library, "here", true, gpu, &mut self.map_list, actions);
                    // The window must end on an item, not on a cursor set
                    // past its content (`ImGui::End()`'s check).
                    theme::settle_cursor(ui);
                });
            }
            Panel::Bench => {
                let _t = crate::perf::span("ui.bench");
                self.bench(ui, app, gpu, r, actions);
            }
            Panel::Console | Panel::Problems | Panel::Jobs | Panel::Patches | Panel::Imports => {
                if let Some(d) = panel.drawer() {
                    self.drawer_body(ui, app, gpu, d, r, actions);
                }
            }
            tool => {
                if let Some(tab) = tool.tool() {
                    let _t = crate::perf::span("ui.bench");
                    self.level_tool(ui, app, gpu, tab, r, actions);
                }
            }
        }
    }

    /// The divider between two places: a drag sets the share, a double
    /// click gives it back to the window.
    fn dock_divider(&mut self, ui: &Ui, app: &mut App, idx: usize, d: &Divider, locked: bool) {
        let r = rect_of(d.rect);
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        // Narrower than Dear ImGui's smallest window, which would cover
        // the places' edges.
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, [0.0; 4]);
        let name = format!("##dock-divider-{}", d.path.iter().map(|b| if *b { '1' } else { '0' }).collect::<String>());
        let window = pinned(ui.window(&name), r, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE);
        window.build(|| {
            let _popups = theme::popup_padding(ui);
            let _disabled = ui.begin_disabled_with_cond(locked);
            ui.invisible_button("##divider", r.size);
            let hot = ui.is_item_hovered() || ui.is_item_active();
            if hot && !locked {
                ui.set_mouse_cursor(Some(match d.axis {
                    Axis::Across => MouseCursor::ResizeEW,
                    Axis::Down => MouseCursor::ResizeNS,
                }));
            }
            if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
                app.frame.docks[idx].unpin(&d.path);
            } else if ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                let m = ui.io().mouse_pos();
                let parent = d.parent;
                let share = match d.axis {
                    Axis::Across => (m[0] - parent.x) / (parent.w - GAP).max(1.0),
                    Axis::Down => (m[1] - parent.y) / (parent.h - GAP).max(1.0),
                };
                app.frame.docks[idx].set_ratio(&d.path, share);
            }
            if !locked {
                ui.set_item_tooltip("Drag to resize, double-click to follow the window");
            }
            // Nothing at rest: the gap under it is the rule.
            if hot {
                let dl = ui.get_window_draw_list();
                match d.axis {
                    Axis::Across => {
                        let x = r.pos[0] + r.size[0] * 0.5;
                        dl.add_line([x, r.pos[1]], [x, r.pos[1] + r.size[1]], theme::DIM).thickness(2.0).build();
                    }
                    Axis::Down => {
                        let y = r.pos[1] + r.size[1] * 0.5;
                        dl.add_line([r.pos[0], y], [r.pos[0] + r.size[0], y], theme::DIM).thickness(2.0).build();
                    }
                }
            }
        });
    }

    /// The panels that float: a title to move them by, the panel, and a
    /// grip at the corner to size them.
    fn dock_floats(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        idx: usize,
        avail: &BTreeSet<Panel>,
        locked: bool,
        actions: &mut Vec<Action>,
    ) {
        let floats: Vec<Float> = app.frame.docks[idx].floats.clone();
        if floats.is_empty() {
            return;
        }
        let vp = ui.main_viewport();
        let (origin, extent) = (vp.work_pos(), vp.work_size());
        for f in floats {
            if !avail.contains(&f.panel) || !app.frame.docks[idx].is_open(f.panel) {
                continue;
            }
            // Kept inside the window, with its title in reach.
            let size = [f.rect.w.clamp(FLOAT_MIN[0], extent[0]), f.rect.h.clamp(FLOAT_MIN[1], extent[1])];
            let pos = [
                f.rect.x.clamp(origin[0], origin[0] + extent[0] - size[0]),
                f.rect.y.clamp(origin[1], origin[1] + extent[1] - theme::STRIP_H),
            ];
            let whole = Rect::new(pos[0], pos[1], size[0], size[1]);
            let (title, body) = whole.cut_top(theme::STRIP_H);
            let before = active_windows();
            let mut moved = [0.0f32; 2];
            let mut grown = [0.0f32; 2];
            let (mut redock, mut close) = (false, false);
            {
                let _pad = ui.push_style_var(StyleVar::WindowPadding([theme::BAR_PAD_X, 0.0]));
                let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
                let name = format!("##dock-float-{}", f.panel.id());
                let window = pinned(ui.window(&name), title, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE);
                window.build(|| {
                    let _popups = theme::popup_padding(ui);
                    let buttons = 2.0 * theme::control_h() + theme::SEGMENT_GAP + theme::BAR_PAD_X;
                    ui.set_cursor_pos([0.0, 0.0]);
                    ui.invisible_button("##float-move", [(title.size[0] - buttons).max(1.0), theme::STRIP_H]);
                    if !locked && ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                        moved = ui.io().mouse_delta();
                    }
                    ui.get_window_draw_list().add_text(
                        [title.pos[0] + theme::BAR_PAD_X, title.pos[1] + ((theme::STRIP_H - ui.text_line_height()) * 0.5).round()],
                        theme::TEXT,
                        f.panel.label(),
                    );
                    ui.set_cursor_pos([title.size[0] - buttons, theme::STRIP_INSET_Y]);
                    redock = theme::icon_button(ui, theme::icon::LAYERS, &format!("dock-back-{}", f.panel.id()), "Dock this panel back into the window", false);
                    if f.panel.closable() {
                        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
                        close = theme::icon_button(ui, theme::icon::CLOSE, &format!("dock-float-close-{}", f.panel.id()), "Close this panel (the Workspace menu opens it again)", false);
                    }
                });
            }
            self.dock_panel(ui, app, gpu, f.panel, body, actions);
            if !locked {
                let grip = Rect::new(whole.pos[0] + whole.size[0] - 16.0, whole.pos[1] + whole.size[1] - 16.0, 16.0, 16.0);
                let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
                let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
                let _bg = ui.push_style_color(StyleColor::WindowBg, [0.0; 4]);
                let name = format!("##dock-float-grip-{}", f.panel.id());
                let window = pinned(ui.window(&name), grip, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE);
                window.build(|| {
                    ui.invisible_button("##float-size", grip.size);
                    if ui.is_item_hovered() || ui.is_item_active() {
                        ui.set_mouse_cursor(Some(MouseCursor::ResizeNWSE));
                    }
                    if ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                        grown = ui.io().mouse_delta();
                    }
                });
            }
            // A line round it, over what lies under.
            ui.get_foreground_draw_list()
                .add_rect(whole.pos, [whole.pos[0] + whole.size[0], whole.pos[1] + whole.size[1]], theme::RULE)
                .build();
            raise_since(&before);

            let dock = &mut app.frame.docks[idx];
            if redock {
                dock.redock(f.panel);
            } else if close {
                dock.close(f.panel);
            } else if let Some(slot) = dock.floats.iter_mut().find(|x| x.panel == f.panel) {
                slot.rect = Area::new(
                    pos[0] + moved[0],
                    pos[1] + moved[1],
                    (size[0] + grown[0]).max(FLOAT_MIN[0]),
                    (size[1] + grown[1]).max(FLOAT_MIN[1]),
                );
            }
        }
    }

    /// A drag in progress: where it would land, drawn over the window, and
    /// the landing when the button is let go.
    fn dock_drag_frame(&mut self, ui: &Ui, app: &mut App, idx: usize, placed: &Placed, area: Area) {
        let Some(panel) = self.dock_ui.drag else { return };
        let m = ui.io().mouse_pos();
        let hit = target_at(placed, area, m, panel);
        let dl = ui.get_foreground_draw_list();
        if let Hit::Zone(_, zone) = &hit {
            let (a, b) = ([zone.x, zone.y], [zone.x + zone.w, zone.y + zone.h]);
            dl.add_rect(a, b, theme::faded(theme::ACCENT, 0.25)).filled(true).build();
            dl.add_rect(a, b, theme::ACCENT).thickness(2.0).build();
        }
        let caption = match &hit {
            Hit::Outside => format!("{} (floats here)", panel.label()),
            _ => panel.label().to_owned(),
        };
        dl.add_text([m[0] + 14.0, m[1] + 14.0], theme::TEXT, &caption);
        if ui.is_mouse_down(MouseButton::Left) {
            return;
        }
        self.dock_ui.drag = None;
        let dock = &mut app.frame.docks[idx];
        match hit {
            Hit::Zone(to, _) => {
                dock.dock(panel, to);
                dock.activate(panel);
            }
            Hit::Outside => dock.float(panel, Area::new(m[0] - 24.0, m[1] - 12.0, FLOAT_SIZE[0], FLOAT_SIZE[1])),
            Hit::Nothing => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::dock::Dock;

    fn placed() -> (Placed, Area) {
        let area = Area::new(0.0, 0.0, 1600.0, 900.0);
        let dock = Dock::default();
        (dock.place(area, &|_| true, &|_, _| 0.7), area)
    }

    #[test]
    fn tags_has_one_switch_even_before_a_world_is_open() {
        let mut dock = Dock::default();
        let area = Area::new(0.0, 0.0, 1400.0, 900.0);
        let placed = dock.place(area, &|p| p != Panel::World, &|_, _| 0.7);
        let tree = placed.leaves.iter().find(|l| l.active == Panel::Library).unwrap();
        assert!(shared_home(&dock, &tree.panels));
        assert!(!shared_home(&dock, &[Panel::Bench]));
        dock.dock(Panel::Library, Drop::Window(Side::Left));
        assert!(!shared_home(&dock, &[Panel::Library]), "a separate pane keeps its drag handle");
    }

    #[test]
    fn the_inspector_label_yields_only_to_the_selected_tag_and_keeps_its_actions_on_the_rail() {
        let inspector = [(Panel::Bench, "Inspector".to_owned())];
        assert!(redundant_inspector_label(&inspector, Panel::Bench, true, true));
        assert!(!redundant_inspector_label(&inspector, Panel::Bench, false, true));
        assert!(!redundant_inspector_label(&inspector, Panel::Outliner, true, true));
        assert!(!redundant_inspector_label(&inspector, Panel::Bench, true, false));

        let ordinary_tabs = [(Panel::Bench, "Inspector".to_owned()), (Panel::Jobs, "Jobs".to_owned())];
        assert!(!redundant_inspector_label(&ordinary_tabs, Panel::Bench, true, true));
    }

    #[test]
    fn the_rail_lists_the_tools_of_its_place_and_follows_it_to_a_side() {
        let (placed, area) = placed();
        let leaf = placed.leaves.iter().find(|l| l.panels.contains(&Panel::Outliner)).unwrap();
        let tools = rail_tools(leaf);
        assert!(tools.contains(&Panel::Outliner) && tools.contains(&Panel::Cinematics));
        assert!(tools.iter().all(|p| p.tool().is_some()) && !tools.contains(&Panel::Bench));
        // The place at the right has its rail at the right edge; at the left, the left.
        let rail = rail_rect(leaf.rect, area);
        assert_eq!(rail.pos[0] + rail.size[0], leaf.rect.x + leaf.rect.w);
        let left = Area::new(0.0, 0.0, 400.0, 900.0);
        assert_eq!(rail_rect(left, area).pos[0], 0.0);
        // A tool dragged out leaves the rail; one alone is a tab, not a rail.
        let mut dock = Dock::default();
        dock.dock(Panel::Cinematics, Drop::Window(Side::Left));
        let placed = dock.place(area, &|_| true, &|_, _| 0.7);
        let leaf = placed.leaves.iter().find(|l| l.panels.contains(&Panel::Outliner)).unwrap();
        assert!(!rail_tools(leaf).contains(&Panel::Cinematics));
        let alone = placed.leaves.iter().find(|l| l.panels == [Panel::Cinematics]).unwrap();
        assert!(rail_tools(alone).is_empty());
    }

    #[test]
    fn a_drag_over_the_middle_of_a_place_makes_a_tab() {
        let (placed, area) = placed();
        let leaf = placed.leaves.iter().find(|l| l.panels.contains(&Panel::Outliner)).unwrap();
        let m = [leaf.rect.x + leaf.rect.w * 0.5, leaf.rect.y + leaf.rect.h * 0.5];
        let Hit::Zone(Drop::Tab(reference), zone) = target_at(&placed, area, m, Panel::Tags) else {
            panic!("a tab");
        };
        assert_ne!(reference, Panel::Tags);
        assert_eq!(zone, leaf.rect);
    }

    #[test]
    fn a_drag_over_a_side_of_a_place_splits_beside_it() {
        let (placed, area) = placed();
        let leaf = placed.leaves.iter().find(|l| l.panels.contains(&Panel::Outliner)).unwrap();
        let m = [leaf.rect.x + leaf.rect.w - 40.0, leaf.rect.y + leaf.rect.h * 0.5];
        let Hit::Zone(Drop::Edge(_, Side::Right), zone) = target_at(&placed, area, m, Panel::Tags) else {
            panic!("the right side");
        };
        assert!(zone.x > leaf.rect.x && zone.w < leaf.rect.w);
    }

    #[test]
    fn a_drag_along_the_window_edge_docks_along_it_and_outside_it_floats() {
        let (placed, area) = placed();
        assert!(matches!(target_at(&placed, area, [5.0, 400.0], Panel::Tags), Hit::Zone(Drop::Window(Side::Left), _)));
        assert!(matches!(target_at(&placed, area, [1595.0, 400.0], Panel::Tags), Hit::Zone(Drop::Window(Side::Right), _)));
        assert!(matches!(target_at(&placed, area, [800.0, 895.0], Panel::Tags), Hit::Zone(Drop::Window(Side::Bottom), _)));
        assert!(matches!(target_at(&placed, area, [800.0, 1000.0], Panel::Tags), Hit::Outside));
    }

    #[test]
    fn a_place_holding_only_the_dragged_panel_is_not_a_target() {
        let area = Area::new(0.0, 0.0, 1600.0, 900.0);
        let mut dock = Dock::default();
        dock.dock(Panel::Tags, Drop::Edge(Panel::Outliner, Side::Right));
        let placed = dock.place(area, &|_| true, &|_, _| 0.7);
        let leaf = placed.leaves.iter().find(|l| l.panels == [Panel::Tags]).unwrap();
        let m = [leaf.rect.x + leaf.rect.w * 0.5, leaf.rect.y + leaf.rect.h * 0.5];
        assert!(matches!(target_at(&placed, area, m, Panel::Tags), Hit::Nothing));
    }
}
