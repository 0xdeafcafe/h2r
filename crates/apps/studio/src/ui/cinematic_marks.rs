//! What the Cinematics timeline draws over and above its tracks
//! (docs/apps/studio/cinematics.md, "The timeline panel"): the overview
//! bar over the ruler, whose window is the part of the cutscene shown
//! (drag it to pan, its ends to zoom, click the bar to go there); the
//! markers on the ruler (drag, double-click to rename, right-click for
//! more); and the skim, a ghost playhead under the pointer whose tick the
//! viewport and the own game show until the pointer leaves
//! (`CinematicAction::Skim`).
use std::cell::RefCell;

use dear_imgui_rs::{DrawListMut, MouseButton, MouseCursor, Ui, WindowHoveredFlags};

use crate::app::cinematics::timeline::{self, Kind, Track, View};
use crate::app::cinematics::{CinematicAction, CinematicsTool};
use crate::app::Action;
use crate::theme::{self, icon};

use super::cinematic_timeline::{HEAD, fill};

/// The overview bar's height.
pub const OVERVIEW: f32 = 14.0;
/// The markers' colour.
pub const MARKER: [f32; 4] = theme::TIMELINE_MARKER;
/// The window's ends: how wide each grip is, points.
const GRIP: f32 = 8.0;

/// What a drag on the overview or a marker holds between frames.
#[derive(Default)]
struct MarksState {
    /// The overview window as the drag found it.
    window_from: Option<[f32; 2]>,
    /// The marker a menu or the rename is for, and the name being typed.
    marker: Option<usize>,
    name: String,
    /// The menu asked for the rename: it opens after the menu, outside it.
    rename: bool,
}

thread_local! {
    static STATE: RefCell<MarksState> = RefCell::default();
}

/// The overview window dragged by `dx` points, `part` the end held
/// (`-1` in, `1` out) or the whole (`0`), kept inside a `bar` wide bar
/// and at least a grip wide.
pub fn dragged_window([a, z]: [f32; 2], part: i8, dx: f32, bar: f32) -> [f32; 2] {
    let min = GRIP.min(bar);
    match part {
        -1 => [(a + dx).clamp(0.0, (z - min).max(0.0)), z],
        1 => [a, (z + dx).clamp((a + min).min(bar), bar)],
        _ => {
            let w = (z - a).clamp(0.0, bar);
            let a = (a + dx).clamp(0.0, bar - w);
            [a, a + w]
        }
    }
}

/// The overview bar at `at`: the whole cutscene across the canvas's width,
/// its shots, the range, the markers and the playhead, and the window of
/// the ticks the tracks show. Its window's body pans, its ends zoom, and a
/// click elsewhere centres the window there.
#[allow(clippy::too_many_arguments)]
pub(super) fn overview(
    ui: &Ui,
    tool: &CinematicsTool,
    tracks: &[Track],
    view: &View,
    at: [f32; 2],
    width: f32,
    ticks: u32,
    actions: &mut Vec<Action>,
) {
    let x0 = at[0] + HEAD;
    let (top, bot) = (at[1], at[1] + OVERVIEW);
    let per = width / ticks.max(1) as f32;
    let px = |t: u32| x0 + t as f32 * per;
    let [wa, wz] = timeline::overview_window(view, ticks, width, width);
    let hot_bar = ui.is_mouse_hovering_rect([x0, top], [x0 + width, bot]);
    {
        let dl = ui.get_window_draw_list();
        dl.add_rect([at[0], top], [x0, bot], theme::RAISED).filled(true).build();
        dl.add_rect([x0, top], [x0 + width, bot], theme::INPUT).filled(true).build();
        if let Some(camera) = tracks.iter().find(|t| t.kind == Kind::Camera) {
            for it in &camera.items {
                let (a, z) = (px(it.start), px(it.end.max(it.start + 1)));
                dl.add_rect([a, top + 4.0], [z.max(a + 1.0), bot - 4.0], theme::faded(fill(it), 0.5)).filled(true).build();
            }
        }
        if let Some((a, z)) = tool.view.range.and_then(|r| timeline::clamp_range(r, ticks)) {
            dl.add_rect([px(a), bot - 3.0], [px(z), bot], theme::faded(theme::ACCENT, 0.8)).filled(true).build();
        }
        for m in tool.markers_shown() {
            let x = px(m.tick);
            dl.add_line([x, top + 1.0], [x, bot - 1.0], MARKER).thickness(1.5).build();
        }
        let p = px(tool.playhead);
        dl.add_line([p, top], [p, bot], theme::ACCENT).thickness(1.5).build();
        let edge = if hot_bar { 0.8 } else { 0.45 };
        dl.add_rect([x0 + wa, top + 1.0], [x0 + wz, bot - 1.0], theme::faded(theme::TEXT, 0.08)).filled(true).build();
        dl.add_rect([x0 + wa, top + 1.0], [x0 + wz, bot - 1.0], theme::faded(theme::TEXT, edge)).rounding(theme::control_r(2.0)).build();
        if hot_bar {
            for x in [x0 + wa + 2.0, x0 + wz - 2.0] {
                dl.add_line([x, top + 3.0], [x, bot - 3.0], theme::TEXT).thickness(2.0).build();
            }
        }
        dl.add_line([at[0], bot], [x0 + width, bot], theme::RULE).build();
    }
    // The ends, then the body, then the bar: the first to claim a press
    // keeps it.
    for (id, part, a, w) in [
        ("##tl-ov-in", -1_i8, x0 + wa - GRIP * 0.5, GRIP),
        ("##tl-ov-out", 1, x0 + wz - GRIP * 0.5, GRIP),
        ("##tl-ov-window", 0, x0 + wa + GRIP * 0.5, (wz - wa - GRIP).max(1.0)),
    ] {
        ui.set_cursor_screen_pos([a, top]);
        ui.invisible_button(id, [w, OVERVIEW]);
        if ui.is_item_hovered() || ui.is_item_active() {
            ui.set_mouse_cursor(Some(if part == 0 { MouseCursor::Hand } else { MouseCursor::ResizeEW }));
        }
        if ui.is_item_hovered() && !ui.is_item_active() {
            ui.set_item_tooltip(if part == 0 { "Drag to pan the timeline" } else { "Drag to show more or less of the cutscene" });
        }
        if ui.is_item_activated() {
            STATE.with(|s| s.borrow_mut().window_from = Some([wa, wz]));
        }
        if ui.is_item_active() {
            let from = STATE.with(|s| s.borrow().window_from).unwrap_or([wa, wz]);
            let dx = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0];
            let next = timeline::view_of_window(view, dragged_window(from, part, dx, width), ticks, width, width);
            if next != *view {
                actions.push(Action::Cinematic(CinematicAction::View(next)));
            }
        }
        if ui.is_item_deactivated() {
            STATE.with(|s| s.borrow_mut().window_from = None);
        }
    }
    ui.set_cursor_screen_pos([x0, top]);
    ui.invisible_button("##tl-ov", [width, OVERVIEW]);
    if ui.is_item_hovered() {
        ui.set_item_tooltip("The whole cutscene: click to show that part of it");
    }
    if ui.is_item_clicked() {
        let half = (wz - wa) * 0.5;
        let mx = ui.io().mouse_pos()[0] - x0;
        let next = timeline::view_of_window(view, dragged_window([mx - half, mx + half], 0, 0.0, width), ticks, width, width);
        if next != *view {
            actions.push(Action::Cinematic(CinematicAction::View(next)));
        }
    }
}

/// The markers on the ruler's marker strip (`top` to `bot`): a pennant and
/// its name each, and a line under it. A drag moves one (snapping as a
/// clip does), a click puts the playhead on it, a double click renames it
/// and a right click offers rename, go to and remove.
#[allow(clippy::too_many_arguments)]
pub(super) fn ruler_markers(
    ui: &Ui,
    tool: &CinematicsTool,
    view: &View,
    x0: f32,
    width: f32,
    [top, bot]: [f32; 2],
    marks: &[u32],
    actions: &mut Vec<Action>,
) {
    let list = tool.markers_shown();
    for (i, m) in list.iter().enumerate() {
        let x = x0 + view.x(m.tick as f32);
        let next = list.get(i + 1).map_or(x0 + width, |n| x0 + view.x(n.tick as f32));
        if x < x0 - 80.0 || x > x0 + width + 2.0 {
            continue;
        }
        let room = (next - x - 14.0).max(0.0);
        let name = super::controls::fit_text(ui, &m.name, room);
        let name_w = if room >= 18.0 { ui.calc_text_size(&name)[0] } else { 0.0 };
        ui.set_cursor_screen_pos([x - 4.0, top]);
        ui.invisible_button(format!("##tl-marker-{i}"), [12.0 + name_w, (bot - top).max(1.0)]);
        let hot = ui.is_item_hovered();
        let active = ui.is_item_active();
        let others: Vec<u32> = marks.iter().copied().filter(|&k| k != m.tick).collect();
        let moving = active && ui.is_mouse_dragging(MouseButton::Left);
        let drop = view.snapped(x - x0 + ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0], &others);
        {
            let dl = ui.get_window_draw_list();
            let _clip = dl.push_clip_rect([x0, top], [x0 + width, bot], true);
            let mx = if moving { x0 + view.x(drop as f32) } else { x };
            let c = if hot || active { theme::TEXT } else { MARKER };
            let flag = vec![[mx, top + 1.0], [mx + 8.0, top + 1.0], [mx + 8.0, top + 7.0], [mx, top + 11.0]];
            dl.add_polyline(flag, c).filled(true).build();
            dl.add_line([mx, top + 1.0], [mx, bot], c).thickness(1.0).build();
            if name_w > 0.0 {
                dl.add_text([mx + 11.0, top + (bot - top - ui.text_line_height()) * 0.5], theme::faded(c, 0.9), &name);
            }
        }
        if moving {
            ui.set_tooltip(format!("{} to {}", m.name, timeline::time_in(drop, tool.view.time)));
        } else if hot {
            ui.set_item_tooltip(format!(
                "{} at {}. Drag to move, double-click to rename, right-click for more",
                m.name,
                timeline::time_in(m.tick, tool.view.time)
            ));
        }
        if hot && ui.is_mouse_double_clicked(MouseButton::Left) {
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.marker = Some(i);
                s.name = m.name.clone();
            });
            crate::ui::controls::open_popup_below(ui, "##tl-marker-name");
        } else if ui.is_item_deactivated() {
            if ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0].abs() > 4.0 {
                if drop != m.tick {
                    actions.push(Action::Cinematic(CinematicAction::MarkerSet { index: i, tick: Some(drop), name: None }));
                }
            } else {
                actions.push(Action::Cinematic(CinematicAction::Scrub(m.tick)));
                actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
            }
        }
        if ui.is_item_clicked_with_button(MouseButton::Right) {
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.marker = Some(i);
                s.name = m.name.clone();
            });
            ui.open_popup("##tl-marker-menu");
        }
    }
    let picked = STATE.with(|s| s.borrow().marker).filter(|&i| i < list.len());
    if let Some(_menu) = crate::ui::controls::begin_popup_below(ui, "##tl-marker-menu")
        && let Some(i) = picked
    {
        ui.text_disabled(&list[i].name);
        if theme::MenuEntry::new("Go to it##tl-marker-go").icon(icon::CROSSHAIR).show(ui) {
            actions.push(Action::Cinematic(CinematicAction::Scrub(list[i].tick)));
            actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
        }
        if theme::MenuEntry::new("Rename\u{2026}##tl-marker-rename").icon(icon::PENCIL_RULER).show(ui) {
            STATE.with(|s| s.borrow_mut().rename = true);
        }
        if theme::MenuEntry::new("Remove##tl-marker-remove").icon(icon::TRASH).danger().show(ui) {
            actions.push(Action::Cinematic(CinematicAction::MarkerRemove(i)));
        }
    }
    if STATE.with(|s| std::mem::take(&mut s.borrow_mut().rename)) {
        ui.open_popup("##tl-marker-name");
    }
    if let Some(_popup) = crate::ui::controls::begin_popup_below(ui, "##tl-marker-name")
        && let Some(i) = picked
    {
        ui.text_disabled("Marker name");
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        ui.set_next_item_width(200.0);
        let enter = STATE.with(|s| ui.input_text("##tl-marker-text", &mut s.borrow_mut().name).enter_returns_true(true).build());
        if enter {
            let name = STATE.with(|s| s.borrow().name.trim().to_owned());
            if !name.is_empty() {
                actions.push(Action::Cinematic(CinematicAction::MarkerSet { index: i, tick: None, name: Some(name) }));
            }
            ui.close_current_popup();
        }
    }
}

/// Each marker's line down the tracks, from `top` to `bottom`.
pub(super) fn marker_lines(dl: &DrawListMut<'_>, tool: &CinematicsTool, view: &View, x0: f32, width: f32, [top, bottom]: [f32; 2]) {
    for m in tool.markers_shown() {
        let x = x0 + view.x(m.tick as f32);
        if x >= x0 && x <= x0 + width {
            dl.add_line([x, top], [x, bottom], theme::faded(MARKER, 0.45)).build();
        }
    }
}

/// The skim's ghost playhead from `top` to `bottom`, with its time in a
/// tag at the top when `tag`.
#[allow(clippy::too_many_arguments)]
pub(super) fn ghost(ui: &Ui, dl: &DrawListMut<'_>, tool: &CinematicsTool, view: &View, x0: f32, width: f32, [top, bottom]: [f32; 2], tag: bool) {
    let Some(t) = tool.skim.filter(|&t| t != tool.playhead) else {
        return;
    };
    let x = x0 + view.x(t as f32);
    if x < x0 || x > x0 + width {
        return;
    }
    dl.add_line([x, top], [x, bottom], theme::faded(theme::TEXT, 0.45)).build();
    if tag {
        let text = timeline::time_in(t, tool.view.time);
        let w = ui.calc_text_size(&text)[0] + 8.0;
        let line = ui.text_line_height();
        let a = (x - w * 0.5).clamp(x0, (x0 + width - w).max(x0));
        dl.add_rect([a, top], [a + w, top + line + 2.0], theme::faded(theme::RAISED, 0.95)).rounding(theme::tooltip_r(2.0)).filled(true).build();
        dl.add_text([a + 4.0, top + 1.0], theme::TEXT, &text);
    }
}

/// The tick a pointer at `x` (screen) skims on a canvas from `x0`, or
/// none off it.
pub fn skim_tick(view: &View, x0: f32, width: f32, x: f32, ticks: u32) -> Option<u32> {
    if !x.is_finite() || x < x0 || x > x0 + width {
        return None;
    }
    Some(view.tick(x - x0).round().clamp(0.0, ticks as f32) as u32)
}

/// The skim: while the pointer is over the ruler or the tracks (`rect`,
/// screen) with no button held, its tick; else none. Says when it
/// changes. Call it from the window the ruler and the tracks are in.
#[allow(clippy::too_many_arguments)]
pub(super) fn skim(ui: &Ui, tool: &CinematicsTool, view: &View, x0: f32, width: f32, rect: [[f32; 2]; 2], ticks: u32, actions: &mut Vec<Action>) {
    let io = ui.io();
    let held = [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| ui.is_mouse_down(b));
    let over = ui.is_window_hovered_with_flags(WindowHoveredFlags::CHILD_WINDOWS) && ui.is_mouse_hovering_rect(rect[0], rect[1]);
    let at = if over && !held { skim_tick(view, x0, width, io.mouse_pos()[0], ticks) } else { None };
    if at != tool.skim {
        actions.push(Action::Cinematic(CinematicAction::Skim(at)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overview_window_drags_inside_its_bar() {
        // The body pans and keeps its width at the ends.
        assert_eq!(dragged_window([10.0, 40.0], 0, 20.0, 100.0), [30.0, 60.0]);
        assert_eq!(dragged_window([10.0, 40.0], 0, 500.0, 100.0), [70.0, 100.0]);
        assert_eq!(dragged_window([10.0, 40.0], 0, -50.0, 100.0), [0.0, 30.0]);
        // An end moves alone, never past the other.
        assert_eq!(dragged_window([10.0, 40.0], -1, 5.0, 100.0), [15.0, 40.0]);
        assert_eq!(dragged_window([10.0, 40.0], -1, 50.0, 100.0), [32.0, 40.0]);
        assert_eq!(dragged_window([10.0, 40.0], 1, -50.0, 100.0), [10.0, 18.0]);
        assert_eq!(dragged_window([10.0, 40.0], 1, 90.0, 100.0), [10.0, 100.0]);
    }

    #[test]
    fn the_skim_is_the_tick_under_the_pointer_on_the_canvas() {
        let view = View { zoom: 2.0, pan: 10.0, ..View::default() };
        assert_eq!(skim_tick(&view, 100.0, 400.0, 100.0, 300), Some(10));
        assert_eq!(skim_tick(&view, 100.0, 400.0, 141.0, 300), Some(31));
        assert_eq!(skim_tick(&view, 100.0, 400.0, 99.0, 300), None);
        assert_eq!(skim_tick(&view, 100.0, 400.0, 501.0, 300), None);
        assert_eq!(skim_tick(&view, 100.0, 400.0, 500.0, 100), Some(100));
        assert_eq!(skim_tick(&view, 100.0, 400.0, f32::NAN, 300), None);
    }
}
