//! The frame's dock (docs/apps/studio/frame.md, "Docking"): the three fixed
//! regions of `app::dock` in the area under the page strip, and the two
//! dividers between them.
//!
//! ```text
//! +--------------------------+-+--+--------------------+
//! | main: World or Tags      ||| R | the tool's name    |
//! |                          ||| A +--------------------+
//! |                          ||| I | the side's body    |
//! |                          ||| L |                    |
//! +--------------------------+-+--+--------------------+
//! | drawer: the panel the footer row chose             |
//! +----------------------------------------------------+
//! ```
//!
//! No region has a tab strip of its own: the page strip chooses what the
//! main region shows, the rail chooses the World's tool, the side shows
//! the Inspector when no tool is in front, and the footer row chooses the
//! drawer's panel. The panels draw as they always did, into the rectangle
//! their region gets (`dock_panel`).
use dear_imgui_rs::MouseCursor;

use super::*;
use crate::app::frame::LibraryScope;
use crate::app::dock::{Area, Axis, Cut, Divider, GAP, Leaf, Panel, Region, Side};
use crate::app::level_tab::LevelTab;

/// What the dock keeps between frames: the World tool the last frame saw
/// (`None` before the first frame), so a tool newly chosen shows the side
/// panel it lives in.
#[derive(Default)]
pub(crate) struct DockUi {
    seen_tool: Option<Option<LevelTab>>,
    /// The rail's front tool and list height the last frame drew: a change
    /// of either scrolls the front tool into view.
    rail_seen: Option<(Panel, i32)>,
}

fn rect_of(a: Area) -> Rect {
    Rect::new(a.x, a.y, a.w, a.h)
}

fn area_of(r: Rect) -> Area {
    Area::new(r.pos[0], r.pos[1], r.size[0], r.size[1])
}

/// Whether the panel has something to draw now. A panel that has not
/// takes no room; a region with none takes none.
pub(super) fn available(app: &App, panel: Panel) -> bool {
    match panel {
        Panel::World => (map_is_visible(app) || app.loaded_halo1().is_some()) && !home_parked(app),
        Panel::Library => true,
        Panel::Console | Panel::Problems | Panel::Jobs | Panel::Patches | Panel::Review => true,
        Panel::Bench => !level_panel::tools_front(app),
        _ => app.level_tab().is_some(),
    }
}

/// The panel each region wants in front: the main region's is the page
/// (the Tags home or the World), the side's the World's tool when the
/// tools are in front and else the Inspector, the drawer's the footer
/// row's choice (none: no drawer).
pub(super) fn front_of(app: &App, region: Region) -> Option<Panel> {
    match region {
        Region::Library => Some(Panel::Library),
        Region::Main => Some(Panel::World),
        Region::Side => Some(match app.level_tab() {
            Some(tab) if level_panel::tools_front(app) => Panel::of_tool(tab),
            _ => Panel::Bench,
        }),
        Region::Drawer => active_drawer(app).map(Panel::of_drawer),
    }
}

/// The rail of tool icons at the side panel's outer edge, and one icon in it.
/// A rail's numbers are the theme's (`theme::RAIL_W`), shared with the tag
/// library's strip and the Pose page's tools.
pub(crate) const RAIL_W: f32 = theme::RAIL_W;
const RAIL_ICON: f32 = theme::RAIL_ICON;
/// From one icon's top to the next's, and the list's inset at each end.
const RAIL_STEP: f32 = theme::RAIL_STEP;
const RAIL_INSET: f32 = theme::RAIL_INSET;
/// The overflow control under a rail too short for its icons.
const RAIL_MORE: f32 = 26.0;
/// The overflow control's list of the tools out of view.
const RAIL_MORE_LIST: &str = "##side-rail-more-list";

/// The tools the side panel shows on its rail: two or more of the World's
/// tools make a rail.
pub(super) fn rail_tools(leaf: &Leaf) -> Vec<Panel> {
    let tools: Vec<Panel> = leaf.panels.iter().copied().filter(|p| p.tool().is_some()).collect();
    if tools.len() >= 2 { tools } else { Vec::new() }
}

/// Where the rail sits: along the side panel's edge that is nearer the
/// window's edge, so it follows the panel to the left or the right.
pub(super) fn rail_rect(place: Area, window: Area) -> Rect {
    let left = place.x + place.w * 0.5 < window.x + window.w * 0.5;
    let w = RAIL_W.min(place.w);
    Rect::new(if left { place.x } else { place.x + place.w - w }, place.y, w, place.h)
}

/// What the side panel has left beside its rail.
fn rail_rest(place: Area, rail: Rect) -> Rect {
    let w = (place.w - rail.size[0] - GAP).max(1.0);
    let x = if rail.pos[0] <= place.x { place.x + rail.size[0] + GAP } else { place.x };
    Rect::new(x, place.y, w, place.h)
}

/// The height of a rail's list of `n` icons, its insets included.
fn rail_list_h(n: usize) -> f32 {
    2.0 * RAIL_INSET + n as f32 * RAIL_STEP - (RAIL_STEP - RAIL_ICON)
}

/// Where icon `i` lies in the list: its top and bottom.
fn rail_icon_span(i: usize) -> [f32; 2] {
    let top = RAIL_INSET + i as f32 * RAIL_STEP;
    [top, top + RAIL_ICON]
}

/// The rail split for `n` icons: the list, and under it the overflow
/// control when the list does not fit (the drawer squeezed the side).
fn rail_split(rail: Rect, n: usize) -> (Rect, Option<Rect>) {
    if rail_list_h(n) <= rail.size[1] {
        return (rail, None);
    }
    let (list, more) = rail.cut_top((rail.size[1] - RAIL_MORE).max(1.0));
    (list, Some(more))
}

/// The scroll that brings icon `i` of `n` wholly into a list `h` tall
/// scrolled to `scroll`, moving it as little as it can.
fn rail_reveal(scroll: f32, h: f32, n: usize, i: usize) -> f32 {
    let [top, bottom] = rail_icon_span(i);
    let to = if top - RAIL_INSET < scroll {
        top - RAIL_INSET
    } else if bottom + RAIL_INSET > scroll + h {
        bottom + RAIL_INSET - h
    } else {
        scroll
    };
    to.clamp(0.0, (rail_list_h(n) - h).max(0.0))
}

/// The icons of `n` not wholly in a list `h` tall scrolled to `scroll`.
fn rail_hidden(scroll: f32, h: f32, n: usize) -> Vec<usize> {
    (0..n)
        .filter(|&i| {
            let [top, bottom] = rail_icon_span(i);
            top < scroll - 0.5 || bottom > scroll + h + 0.5
        })
        .collect()
}

impl Studio {
    /// The dock of the workspace in front, in `area`: its regions and the
    /// dividers between them.
    pub(super) fn dock_body(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, area: Rect, actions: &mut Vec<Action>) {
        self.dock_sync(app);
        // A parked World takes no input.
        if app.pairing.input.captured() && !app.game_window.popped() && home_parked(app) {
            app.pairing.input.request_release();
        }
        let placed = {
            let vis = |p: Panel| available(app, p);
            let front = |r: Region| front_of(app, r);
            let share = main_share(app, area.size[0]);
            let mut drawer_h = drawer_height(app, area.size[1]);
            if !app.frame.dock.side_hidden && front(Region::Side) == Some(Panel::Outliner)
                && crate::ui::inspector::has_scene_pick(app)
            {
                let left = area.size[1] - GAP - crate::ui::outliner::SELECTED_MIN;
                drawer_h = drawer_h.min(left.max(DRAWER_MIN));
            }
            let library_w = sidebar::width(app);
            app.frame.dock.place(area_of(area), &vis, &front, share, drawer_h, library_w)
        };
        let locked = app.frame.panel.locked;
        app.frame.dock_seen = placed.leaves.iter().map(|l| (l.active, l.rect)).collect();

        for leaf in &placed.leaves {
            self.dock_leaf(ui, app, gpu, leaf, area_of(area), actions);
        }
        // After the regions, so a divider's hit area is over their edges.
        for divider in &placed.dividers {
            self.dock_divider(ui, app, divider, locked);
        }
        // The Scenario tags list's outlines in the viewport go with the list.
        if !(app.frame.library.showing() && app.frame.library.scope == LibraryScope::Scenario) {
            self.sidebar_tags.release(app);
        }
    }

    /// Bring the dock into step with the app's own choices: the tool a
    /// lens or the chain names, and the side panel shown for a World tool
    /// newly chosen (the rail, a menu, `chain.layout {level_tab}`).
    fn dock_sync(&mut self, app: &mut App) {
        // A scenario lens that names a tool shows the tool.
        if let Bench::Link(l) = bench_of(app)
            && scenario_head(&l)
            && let Some(tool) = LevelTab::of_lens(&l.lens)
        {
            app.choose_level_tab(tool);
        }
        let tool = app.level_tab();
        // The first frame only notes the tool: a side panel the session
        // kept hidden stays hidden until a tool is chosen.
        if self.dock_ui.seen_tool.is_some_and(|seen| seen != tool) && tool.is_some() && level_panel::tools_front(app) {
            app.frame.dock.side_hidden = false;
        }
        self.dock_ui.seen_tool = Some(tool);
    }

    /// One region: the side's rail and its tool's name over the body, or
    /// the body alone.
    fn dock_leaf(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, leaf: &Leaf, window: Area, actions: &mut Vec<Action>) {
        let tools = rail_tools(leaf);
        let rail = (!tools.is_empty()).then(|| rail_rect(leaf.rect, window));
        let place = match rail {
            Some(r) => rail_rest(leaf.rect, r),
            None => rect_of(leaf.rect),
        };
        let body = if leaf.active.tool().is_some() {
            let (head, body) = place.cut_top(crate::ui::tags::grid::HEAD_H);
            self.rail_head(ui, head, leaf.active);
            body
        } else {
            place
        };
        let picked = rail.and_then(|r| self.dock_rail(ui, &tools, leaf.active, r));
        self.dock_panel(ui, app, gpu, leaf.active, body, actions);
        if let Some(tab) = picked.and_then(Panel::tool) {
            app.choose_level_tab(tab);
        }
    }

    /// The tool's name over its body.
    fn rail_head(&mut self, ui: &Ui, head: Rect, tool: Panel) {
        let Some(tab) = tool.tool() else { return };
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        pinned(ui.window("##side-head"), head, flags).build(|| {
            let _face = theme::panel_face(ui, true);
            let height = crate::ui::tags::grid::HEAD_H;
            ui.set_cursor_pos([ui.cursor_pos()[0], ((height - ui.text_line_height()) * 0.5).round()]);
            theme::type_glyph::lead(ui, theme::type_glyph::level_tab(tab));
            let _bold = ui.push_font(self.fonts.bold);
            ui.text_colored(theme::TEXT, tab.label());
        });
    }

    /// The rail: one icon a tool, top down, the front one lit. A rail too
    /// short for its icons scrolls with the wheel, brings the front tool
    /// into view when it or the rail's height changes, and shows under the
    /// list how many tools are out of view, as a list to pick from.
    /// Answers the tool picked.
    fn dock_rail(&mut self, ui: &Ui, tools: &[Panel], active: Panel, rail: Rect) -> Option<Panel> {
        let (list, more) = rail_split(rail, tools.len());
        let seen = (active, list.size[1].round() as i32);
        let reveal = self.dock_ui.rail_seen != Some(seen);
        self.dock_ui.rail_seen = Some(seen);
        let front = tools.iter().position(|p| *p == active);
        // The wheel scrolls it; a scrollbar would not fit beside the icons.
        let flags = WindowFlags::NO_SCROLLBAR;
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _surface = ui.push_style_color(StyleColor::WindowBg, theme::RAIL_BG);
        let (mut out, scroll) = pinned(ui.window("##side-rail"), list, flags)
            .build(|| {
                let _face = theme::panel_face(ui, false);
                let x = ((ui.window_size()[0] - RAIL_ICON) * 0.5).round();
                let mut out = None;
                for (n, panel) in tools.iter().enumerate() {
                    let Some(tab) = panel.tool() else { continue };
                    ui.set_cursor_pos([x, rail_icon_span(n)[0]]);
                    if controls::level_tab(ui, tab, *panel == active, tab.label()) {
                        out = Some(*panel);
                    }
                }
                // The list ends at its inset, so the last icon scrolls clear.
                ui.set_cursor_pos([x, rail_list_h(tools.len()) - 1.0]);
                ui.dummy([1.0, 1.0]);
                let mut scroll = ui.scroll_y();
                if reveal && let Some(i) = front {
                    let to = rail_reveal(scroll, ui.window_size()[1], tools.len(), i);
                    if to != scroll {
                        ui.set_scroll_y(to);
                        scroll = to;
                    }
                }
                (out, scroll)
            })
            .unwrap_or((None, 0.0));
        if let Some(more) = more {
            let hidden: Vec<Panel> = rail_hidden(scroll, list.size[1], tools.len()).into_iter().map(|i| tools[i]).collect();
            out = self.rail_more(ui, &hidden, active, more).or(out);
        }
        out
    }

    /// Under a rail too short for its icons: "+N", the tools out of view;
    /// a click lists them to pick from. Answers the tool picked.
    fn rail_more(&mut self, ui: &Ui, hidden: &[Panel], active: Panel, r: Rect) -> Option<Panel> {
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
        pinned(ui.window("##side-rail-more"), r, flags)
            .build(|| {
                let _face = theme::panel_face(ui, false);
                if hidden.is_empty() {
                    return None;
                }
                let names: Vec<&str> = hidden.iter().filter_map(|p| p.tool()).map(|t| t.label()).collect();
                ui.set_cursor_pos([2.0, ((r.size[1] - theme::control_h()) * 0.5).max(0.0).round()]);
                if controls::ghost(ui, &format!("+{}", hidden.len()), "side-rail-more") {
                    crate::ui::controls::open_popup_below(ui, RAIL_MORE_LIST);
                }
                ui.set_item_tooltip(format!("Out of view: {}; scroll the rail or pick one here", names.join(", ")));
                let rows: Vec<controls::MenuRow<Panel>> = hidden
                    .iter()
                    .filter_map(|p| {
                        let tab = p.tool()?;
                        let (glyph, colour) = theme::type_glyph::level_tab(tab);
                        Some(controls::MenuItem::new(*p, format!("side-rail-more-{}", tab.label()), glyph, tab.label(), "").colour(colour).current(*p == active).row())
                    })
                    .collect();
                crate::ui::controls::begin_popup_below(ui, RAIL_MORE_LIST).and_then(|_list| controls::rich_rows(ui, &rows, false))
            })
            .flatten()
    }

    /// One panel's body in `r`: what it always drew.
    fn dock_panel(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, panel: Panel, r: Rect, actions: &mut Vec<Action>) {
        match panel {
            Panel::World => {
                let _t = crate::perf::span("ui.viewport");
                self.viewport_window(ui, app, gpu, r, actions);
            }
            Panel::Library => {
                self.sidebar(ui, app, gpu, r, actions);
            }
            Panel::Bench => {
                let _t = crate::perf::span("ui.bench");
                self.bench(ui, app, gpu, r, actions);
            }
            Panel::Console | Panel::Problems | Panel::Jobs | Panel::Patches | Panel::Review => {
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

    /// A divider between two regions: a drag sizes the side panel or the
    /// drawer, a double click gives the size back to the window.
    fn dock_divider(&mut self, ui: &Ui, app: &mut App, d: &Divider, locked: bool) {
        let r = rect_of(d.rect);
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        // Narrower than Dear ImGui's smallest window, which would cover
        // the regions' edges.
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, [0.0; 4]);
        let name = format!("##dock-divider-{}", d.cut.id());
        // A newly opened sidebar adds its divider after its search box.
        // Appearing must not move keyboard focus to the resize handle.
        let flags = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE | WindowFlags::NO_FOCUS_ON_APPEARING;
        let window = pinned(ui.window(&name), r, flags);
        window.build(|| {
            let _popups = theme::popup_padding(ui);
            let _disabled = theme::off_if(ui, locked, "The panel is locked: unlock it to move this divider");
            ui.invisible_button("##divider", r.size);
            let hot = ui.is_item_hovered() || ui.is_item_active();
            if hot && !locked {
                ui.set_mouse_cursor(Some(match d.axis {
                    Axis::Across => MouseCursor::ResizeEW,
                    Axis::Down => MouseCursor::ResizeNS,
                }));
            }
            let p = d.parent;
            if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
                match d.cut {
                    Cut::Library => app.frame.library.width = None,
                    Cut::Side => app.frame.dock.follow_window(),
                    Cut::Drawer => app.frame.widths.drawer = None,
                }
            } else if ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                let m = ui.io().mouse_pos();
                match d.cut {
                    Cut::Library => app.frame.library.set_width(m[0] - p.x),
                    Cut::Side => {
                        let dock = &mut app.frame.dock;
                        let width = match dock.side {
                            Side::Right => p.x + p.w - m[0],
                            Side::Left => m[0] - p.x,
                        };
                        dock.set_side_width(width);
                    }
                    Cut::Drawer => app.frame.widths.drawer = Some((p.y + p.h - m[1]).max(1.0)),
                }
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::dock::Dock;

    fn place_of(dock: &Dock) -> (crate::app::dock::Placed, Area) {
        let area = Area::new(0.0, 0.0, 1600.0, 900.0);
        let front = |r: Region| match r {
            Region::Library => Some(Panel::Library),
            Region::Main => Some(Panel::World),
            Region::Side => Some(Panel::Outliner),
            Region::Drawer => None,
        };
        (dock.place(area, &|_| true, &front, 0.7, 300.0, 0.0), area)
    }

    #[test]
    fn the_rail_lists_the_side_panels_tools_and_follows_it_to_an_edge() {
        let mut dock = Dock::default();
        let (placed, area) = place_of(&dock);
        let leaf = placed.leaves.iter().find(|l| l.region == Region::Side).unwrap();
        let tools = rail_tools(leaf);
        assert!(tools.contains(&Panel::Outliner) && tools.contains(&Panel::Cinematics));
        assert!(tools.iter().all(|p| p.tool().is_some()) && !tools.contains(&Panel::Bench));
        // The side panel at the right has its rail at the right edge.
        let rail = rail_rect(leaf.rect, area);
        assert_eq!(rail.pos[0] + rail.size[0], leaf.rect.x + leaf.rect.w);
        // At the left, the left.
        dock.mirror_main();
        let (placed, area) = place_of(&dock);
        let leaf = placed.leaves.iter().find(|l| l.region == Region::Side).unwrap();
        assert_eq!(rail_rect(leaf.rect, area).pos[0], 0.0);
    }

    /// Ten tools need 364 points. Squeezed to 160 by the drawer, the rail
    /// keeps an overflow control under its list, scrolls Playtest (the
    /// ninth) into view, and the control counts the rest. A tall rail has
    /// no control and hides nothing.
    #[test]
    fn a_squeezed_rail_scrolls_to_its_front_tool_and_counts_the_hidden() {
        let n = 10;
        assert_eq!(rail_list_h(n), 364.0);
        let tall = Rect::new(0.0, 0.0, RAIL_W, 400.0);
        assert_eq!(rail_split(tall, n), (tall, None));
        assert!(rail_hidden(0.0, 400.0, n).is_empty());
        assert_eq!(rail_reveal(0.0, 400.0, n, 9), 0.0, "all in view: no scroll");

        let squeezed = Rect::new(0.0, 0.0, RAIL_W, 160.0);
        let (list, more) = rail_split(squeezed, n);
        let more = more.expect("an overflow control");
        assert_eq!(list.size[1] + more.size[1], 160.0);
        let h = list.size[1];
        assert_eq!(rail_hidden(0.0, h, n), [3, 4, 5, 6, 7, 8, 9], "at the top the lower tools are out of view");
        let to = rail_reveal(0.0, h, n, 8);
        let [top, bottom] = rail_icon_span(8);
        assert!(top >= to && bottom <= to + h, "Playtest in view: {to}");
        assert!(!rail_hidden(to, h, n).contains(&8));
        assert!(rail_hidden(to, h, n).contains(&0), "the top ones go out of view");
        // Back up to the first: the scroll returns to the top.
        assert_eq!(rail_reveal(to, h, n, 0), 0.0);
        // Never past the list's end.
        assert!(rail_reveal(0.0, h, n, 9) <= rail_list_h(n) - h);
    }

    #[test]
    fn no_region_but_the_side_has_a_rail() {
        let (placed, _) = place_of(&Dock::default());
        for leaf in placed.leaves.iter().filter(|l| l.region != Region::Side) {
            assert!(rail_tools(leaf).is_empty(), "{:?}", leaf.region);
        }
    }
}
