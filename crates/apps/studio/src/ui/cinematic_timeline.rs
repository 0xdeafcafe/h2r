//! The Cinematics timeline (docs/apps/studio/cinematics.md, "The
//! timeline panel"): a ruler in seconds and ticks with the playhead, then one
//! row a track (`app::cinematics::timeline::tracks`): Camera (each shot a
//! block with its point and cut style), one row an actor with its kind's
//! badge, Dialogue, Sound, Points and Calls, and the pinned props. Items
//! that start at one tick stack, a sub-row each ([`levels`]). A click
//! picks an item for the inspector under it and focuses it; a drag moves
//! a call by where it was grabbed (snapping its start to the other items'
//! edges and the ruler) or a shot's right edge (its length). Ctrl or
//! Cmd and the wheel zoom about the pointer; Shift and the wheel, the
//! side wheel or the middle button pan. The toolbar plays the cutscene in
//! Studio, follows its camera in the Scene viewport, possesses and
//! records an actor in the paired game, and opens the main menu's
//! flythrough.
//!
//! The panel reads `&App` and pushes [`CinematicAction`]s; the geometry
//! is [`timeline::View`]'s, so the tests read it without a window.
use dear_imgui_rs::{DrawListMut, Key, MouseButton, MouseCursor, Ui};
use scenario_edit::{BlockKind, Role};

use crate::app::cinematics::set_piece::edit::CutStyle;
use crate::app::cinematics::timeline::{self, Item, Kind, Target, Track, View};
use crate::app::cinematics::{CinematicAction, CinematicsTool, MENU_SCRIPT, Row};
use crate::app::{Action, App, Selection};
use crate::theme;

use super::cinematic_curves as curves_ui;
use super::cinematics::clock;
use super::controls;

/// The track headers' width.
const HEAD: f32 = 128.0;
const RULER: f32 = 24.0;
const TRACK: f32 = 24.0;
/// An actor's row: taller, for its badge.
const ACTOR: f32 = 30.0;
/// A tooltip's longest line.
const TIP: usize = 90;

const VIOLET: [f32; 4] = theme::TIMELINE_VIOLET;
const TEAL: [f32; 4] = theme::TIMELINE_TEAL;
const LIVE: [f32; 4] = theme::TIMELINE_LIVE;
const INK: [f32; 4] = theme::TIMELINE_INK;

/// `text` cut to a tooltip's line.
pub fn tip(text: &str) -> String {
    if text.chars().count() <= TIP {
        return text.to_owned();
    }
    let mut s: String = text.chars().take(TIP - 1).collect();
    s.push('\u{2026}');
    s
}

/// The gap between hatch lines on an inferred block.
const HATCH: f32 = 6.0;

/// The diagonal lines that hatch the block from `top_left` to
/// `bottom_right`: each leans up and right from the bottom edge and ends
/// on the block's top or right edge, `step` points apart.
pub fn hatch(top_left: [f32; 2], bottom_right: [f32; 2], step: f32) -> Vec<([f32; 2], [f32; 2])> {
    hatch_within(top_left, bottom_right, step, [f32::NEG_INFINITY, f32::INFINITY])
}

/// [`hatch`], only the lines that touch the screen columns `[left, right]`:
/// the phase is the block's own (a line is where the whole hatch would have
/// it) and the count follows the visible width, not the block's.
pub fn hatch_within(
    top_left: [f32; 2],
    bottom_right: [f32; 2],
    step: f32,
    [left, right]: [f32; 2],
) -> Vec<([f32; 2], [f32; 2])> {
    let (h, w) = (bottom_right[1] - top_left[1], bottom_right[0] - top_left[0]);
    if h <= 0.0 || w <= 0.0 || step < 1.0 || !h.is_finite() || !w.is_finite() || left.is_nan() || right.is_nan() {
        return Vec::new();
    }
    // A line starts at `dx` and leans up to at most `h` further right.
    let first = ((left - top_left[0] - h) / step).ceil().max(0.0);
    let last = (right - top_left[0]).min(w);
    let mut out = Vec::new();
    let mut i = first;
    while i * step < w && i * step <= last {
        let dx = i * step;
        let run = h.min(w - dx);
        out.push((
            [top_left[0] + dx, bottom_right[1]],
            [top_left[0] + dx + run, bottom_right[1] - run],
        ));
        i += 1.0;
    }
    out
}

/// An item's fill.
pub fn fill(item: &Item) -> [f32; 4] {
    match item.what {
        "shot" => match item.label.rsplit(" · ").next().and_then(|s| s.split(' ').next()) {
            Some("cut") => theme::ACCENT,
            Some("ease") => theme::OK,
            Some("travel") => VIOLET,
            _ => theme::DIM,
        },
        "recording" => theme::WARN,
        "animation" => VIOLET,
        "ai" => theme::ERROR,
        "line" | "title" => theme::OK,
        "sound" => TEAL,
        "point" => theme::ACCENT,
        "flag" => theme::WARN,
        "wait" => theme::ERROR,
        "fade" | "control" => theme::DIM,
        _ => theme::FAINT,
    }
}

/// An actor kind's badge: a letter and its colour.
pub fn badge(kind: &str) -> (&'static str, [f32; 4]) {
    match kind {
        "recording" => ("R", theme::WARN),
        "animation" => ("A", VIOLET),
        "ai" => ("AI", theme::ERROR),
        _ => ("O", theme::DIM),
    }
}

/// A further item's sub-row, under a track's first row.
const STACK: f32 = 18.0;

/// The height of track `t`'s first row.
fn base(t: &Track) -> f32 {
    if t.kind == Kind::Actor { ACTOR } else { TRACK }
}

/// Each item's level in its track: how many items before it start at the
/// same tick. Items that share a tick stack, a sub-row each, so neither
/// their marks nor their labels draw over each other.
pub fn levels(t: &Track) -> Vec<usize> {
    let mut seen: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    t.items
        .iter()
        .map(|i| {
            let n = seen.entry(i.start).or_default();
            *n += 1;
            *n - 1
        })
        .collect()
}

/// How tall track `t` is drawn: its first row, and a sub-row for each
/// level its items stack to.
pub fn height(t: &Track) -> f32 {
    let deepest = levels(t).into_iter().max().unwrap_or(0);
    base(t) + STACK * deepest as f32
}

/// The `[top, height]` of level `level` of a track drawn from `y` whose
/// first row is `first` tall.
pub fn level_row(y: f32, first: f32, level: usize) -> [f32; 2] {
    match level {
        0 => [y, first],
        n => [y + first + STACK * (n - 1) as f32, STACK],
    }
}

/// The timeline, when the shown cutscene reads as a set piece. `false`
/// leaves the panel to draw its plain timeline.
pub fn draw(ui: &Ui, app: &App, actions: &mut Vec<Action>) -> bool {
    let tool = &app.cinematics;
    let (Some(row), Some(tracks)) = (tool.row(), app.cinematic_tracks()) else {
        return false;
    };
    pump(ui, tool, actions);
    toolbar(ui, app, tool, row, actions);
    canvas(ui, app, &tracks, actions);
    inspector(ui, app, tool, &tracks, actions);
    true
}

/// What each frame owes the document: a playing preview moves the
/// playhead, Esc gives a possessed actor back.
pub(super) fn pump(ui: &Ui, tool: &CinematicsTool, actions: &mut Vec<Action>) {
    if tool.preview.is_some() {
        actions.push(Action::Cinematic(CinematicAction::Tick));
    }
    if tool.possessed.is_some() && !ui.io().want_text_input() && ui.is_key_pressed(Key::Escape) {
        actions.push(Action::Cinematic(CinematicAction::Release));
    }
}

/// The ruler, the tracks (and an expanded recording's lanes), the
/// playhead and the curve editor, drawn from the cursor across the room
/// the window has. The document's timeline and the panel's are this one.
pub(super) fn canvas(ui: &Ui, app: &App, tracks: &[Track], actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    let Some(row) = tool.row() else {
        return;
    };
    let ticks = row.timeline.ticks.max(tool.piece().map_or(0, |p| p.ticks)).max(1);
    let width = (ui.content_region_avail()[0] - HEAD - 8.0).max(120.0);
    let mut view = tool.view;
    if !view.ready() {
        view.fit(ticks, width);
        actions.push(Action::Cinematic(CinematicAction::View(view)));
    }
    let props = props(app);
    // An actor's recording folded out into its channel lanes.
    let lanes = curves_ui::expanded(app, tracks);
    let lanes_h: f32 = lanes.iter().flatten().map(curves_ui::lanes_height).sum();
    let body: f32 = tracks.iter().map(height).sum::<f32>() + TRACK * props.len() as f32 + lanes_h;
    let origin = ui.cursor_screen_pos();
    let x0 = origin[0] + HEAD;
    let top = origin[1] + RULER;
    let bottom = top + body;
    let at = |tick: f32| x0 + view.x(tick);
    let dl = ui.get_window_draw_list();

    // The canvas and the cutscene's extent.
    dl.add_rect([x0, origin[1]], [x0 + width, bottom], theme::INPUT).filled(true).build();
    {
        let _clip = dl.push_clip_rect([x0, origin[1]], [x0 + width, bottom], true);
        let (a, z) = (at(0.0).max(x0), at(ticks as f32).min(x0 + width));
        if z > a {
            dl.add_rect([a, top], [z, bottom], theme::PANEL).filled(true).build();
        }
        ruler(&dl, &view, [x0, origin[1]], width, bottom);
    }

    // The ruler: a click or a drag scrubs.
    ui.set_cursor_screen_pos([x0, origin[1]]);
    ui.invisible_button("##tl-ruler", [width, RULER]);
    if ui.is_item_active() && ui.is_mouse_down(MouseButton::Left) {
        let tick = view.tick(ui.io().mouse_pos()[0] - x0).round().clamp(0.0, ticks as f32) as u32;
        if tick != tool.playhead {
            actions.push(Action::Cinematic(CinematicAction::Scrub(tick)));
        }
    }
    if ui.is_item_deactivated() {
        actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Drag to scrub (the game follows); Cmd+wheel zooms, Shift+wheel pans");
    }

    let marks = timeline::marks(tracks);
    let geo = curves_ui::Geo { view, origin_x: origin[0], x0, width, head: HEAD, marks: &marks };
    let mut y = top;
    for (ti, t) in tracks.iter().enumerate() {
        let h = height(t);
        header(ui, &dl, tool, t, [origin[0], y], h, curves_ui::seekable(app, t), actions);
        curves_ui::toggle(ui, &dl, app, t, [origin[0], y], h, HEAD, actions);
        dl.add_line([origin[0], y + h], [x0 + width, y + h], theme::RULE).build();
        let clip = dl.push_clip_rect([x0, y], [x0 + width, y + h], true);
        if t.kind == Kind::Camera {
            shot_edges(ui, &dl, tool, &view, x0, y, h, &marks, actions);
        }
        let (first, stacked) = (base(t), levels(t));
        for (ii, item) in t.items.iter().enumerate() {
            let row = level_row(y, first, stacked[ii]);
            item_block(ui, &dl, tool, &view, x0, width, row, item, (ti, ii), &marks, actions);
        }
        if t.kind == Kind::Actor {
            // Each cue judged alone: a recording the map holds and whose
            // stream reads (its channels edit as curves).
            for (ii, item) in t.items.iter().enumerate() {
                if item.end <= item.start || !curves_ui::item_readable(app, item) {
                    continue;
                }
                let [ry, rh] = level_row(y, first, stacked[ii]);
                let (a, z) = (x0 + view.x(item.start as f32), x0 + view.x(item.end as f32));
                dl.add_line([a, ry + rh - 3.0], [z.max(a + 4.0), ry + rh - 3.0], LIVE).thickness(2.0).build();
            }
        }
        drop(clip);
        y += h;
        if let Some(e) = &lanes[ti] {
            y += curves_ui::lanes(ui, &dl, app, e, &geo, y, actions);
        }
    }
    for (block, index, name, position, scale) in &props {
        prop_row(ui, &dl, &view, [origin[0], x0, width], y, ticks, (*block, *index), name, *position, *scale, actions);
        y += TRACK;
    }

    // Empty canvas: a click scrubs and clears the pick.
    let over = ui.is_mouse_hovering_rect([x0, top], [x0 + width, bottom]);
    if over && !ui.is_any_item_hovered() && ui.is_mouse_clicked(MouseButton::Left) {
        let tick = view.tick(ui.io().mouse_pos()[0] - x0).round().clamp(0.0, ticks as f32) as u32;
        actions.push(Action::Cinematic(CinematicAction::Scrub(tick)));
        actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
        if tool.picked.is_some() {
            actions.push(Action::Cinematic(CinematicAction::Pick(None)));
        }
    }
    // Zoom and pan.
    if ui.is_mouse_hovering_rect([x0, origin[1]], [x0 + width, bottom]) {
        let io = ui.io();
        let mx = io.mouse_pos()[0] - x0;
        let mut next = view;
        if (io.key_ctrl() || io.key_super()) && io.mouse_wheel() != 0.0 {
            next.zoom_at(if io.mouse_wheel() > 0.0 { 1.25 } else { 0.8 }, mx, ticks, width);
        } else if io.key_shift() && io.mouse_wheel() != 0.0 {
            next.pan_by(io.mouse_wheel() * 40.0, ticks, width);
        } else if io.mouse_wheel_h() != 0.0 {
            next.pan_by(io.mouse_wheel_h() * 40.0, ticks, width);
        } else if ui.is_mouse_down(MouseButton::Middle) {
            next.pan_by(io.mouse_delta()[0], ticks, width);
        }
        if next != view {
            actions.push(Action::Cinematic(CinematicAction::View(next)));
        }
    }

    // The playhead over every row.
    let px = at(tool.playhead as f32);
    if px >= x0 && px <= x0 + width {
        let c = if tool.take.is_some() { LIVE } else { theme::TEXT };
        dl.add_line([px, origin[1]], [px, bottom], c).thickness(2.0).build();
        dl.add_triangle([px - 6.0, origin[1]], [px + 6.0, origin[1]], [px, origin[1] + 8.0], c)
            .filled(true)
            .build();
    }
    // The theme's controls draw on the window's list: let it go first.
    drop(dl);
    ui.set_cursor_screen_pos([origin[0], bottom + 6.0]);
    ui.dummy([1.0, 1.0]);
    curves_ui::editor(ui, app, tracks, &geo, actions);
}

/// Play, follow, snap, zoom, the main menu, and possession.
fn toolbar(ui: &Ui, app: &App, tool: &CinematicsTool, row: &Row, actions: &mut Vec<Action>) {
    let playing = tool.preview.is_some();
    if controls::action(ui, if playing { "Pause" } else { "Preview" }, "tl-preview") {
        actions.push(Action::Cinematic(CinematicAction::Preview(!playing)));
    }
    ui.set_item_tooltip(if row.kind == "continuous" {
        "Play it here from the playhead, looping as the game loops it"
    } else {
        "Play it here from the playhead: the playhead moves in real time"
    });
    ui.same_line();
    let mut follow = tool.follow;
    if theme::checkbox(ui, "Follow camera##tl-follow", &mut follow) {
        actions.push(Action::Cinematic(CinematicAction::Follow(follow)));
    }
    ui.set_item_tooltip("The Scene viewport looks through the playhead's camera");
    ui.same_line();
    let mut snap = tool.view.snap;
    if theme::checkbox(ui, "Snap##tl-snap", &mut snap) {
        actions.push(Action::Cinematic(CinematicAction::View(View { snap, ..tool.view })));
    }
    ui.set_item_tooltip("Drags land on other items' edges and the ruler's ticks");
    ui.same_line();
    if controls::ghost(ui, "Fit", "tl-fit") {
        // A zero zoom fits on the next frame, at the width there.
        actions.push(Action::Cinematic(CinematicAction::View(View { zoom: 0.0, pan: 0.0, ..tool.view })));
    }
    ui.set_item_tooltip("Show the whole cutscene");
    ui.same_line();
    let on_menu = row.name.eq_ignore_ascii_case(MENU_SCRIPT);
    if !on_menu {
        if controls::ghost(ui, "Main menu", "tl-menu") {
            actions.push(Action::Cinematic(CinematicAction::OpenMenu));
        }
        ui.set_item_tooltip("Open mainmenu.map's flythrough: its camera track and its scene");
    } else if let Some(_menu) = controls::menu(ui, "Props", "tl-props", "Pin the menu scene's props as tracks") {
        for (block, index, name) in app.cinematic_menu_props() {
            let on = tool.props.contains(&(block, index));
            let leaf = name.rsplit('\\').next().unwrap_or(&name).to_owned();
            if ui.menu_item_enabled_selected_no_shortcut(format!("{leaf} ({index})##tl-prop-{index}"), on, true) {
                actions.push(Action::Cinematic(CinematicAction::Prop { block, index, on: !on }));
            }
        }
    }
    // Possession and the take.
    ui.same_line();
    match (&tool.possessed, &tool.take) {
        (Some(p), None) => {
            ui.text_colored(LIVE, format!("\u{2022} {}", p.actor));
            ui.same_line();
            if controls::action(ui, "Record", "tl-record") {
                actions.push(Action::Cinematic(CinematicAction::RecordStart));
            }
            ui.set_item_tooltip("Record a take from the playhead: drive the unit in the game");
            ui.same_line();
            if controls::ghost(ui, "Release (Esc)", "tl-release") {
                actions.push(Action::Cinematic(CinematicAction::Release));
            }
        }
        (_, Some(take)) => {
            ui.text_colored(LIVE, format!("\u{2022} REC {} from {}", take.recording, clock(take.tick)));
            ui.same_line();
            if controls::action(ui, "Stop take", "tl-record-stop") {
                actions.push(Action::Cinematic(CinematicAction::RecordStop));
            }
            ui.set_item_tooltip("Save the take as its recording and cue it at its tick");
        }
        (None, None) => ui.text_disabled("Pick an actor to possess it"),
    }
}

/// The ruler's ticks and labels, and the grid under the tracks.
fn ruler(dl: &DrawListMut<'_>, view: &View, at: [f32; 2], width: f32, bottom: f32) {
    let (major, minor) = timeline::ruler_step(view.zoom);
    let first = (view.tick(0.0).max(0.0) as u32 / minor) * minor;
    let last = view.tick(width).max(0.0) as u32;
    let mut t = first;
    while t <= last {
        let x = at[0] + view.x(t as f32);
        if t % major == 0 {
            dl.add_line([x, at[1] + RULER - 10.0], [x, bottom], theme::RULE).build();
            dl.add_text([x + 3.0, at[1] + 2.0], theme::DIM, timeline::ruler_label(t));
        } else {
            dl.add_line([x, at[1] + RULER - 5.0], [x, at[1] + RULER], theme::RULE).build();
        }
        t += minor.max(1);
    }
    dl.add_line([at[0], at[1] + RULER], [at[0] + width, at[1] + RULER], theme::RULE_STRONG).build();
}

/// The horizontal runs, from a header's left edge, that pick the actor.
/// An actor that plays a recording has the fold-out arrow at
/// `HEAD - 34 .. HEAD - 20` (`cinematic_curves::toggle`), which no run
/// covers: one press, one owner (handle, then arrow, then body).
pub fn header_zones(arrow: bool) -> Vec<(f32, f32)> {
    if arrow { vec![(0.0, HEAD - 36.0), (HEAD - 18.0, HEAD - 4.0)] } else { vec![(0.0, HEAD - 4.0)] }
}

/// A track's header: its name, and an actor's badge and possession.
/// `arrow`: the fold-out arrow is on it.
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    tool: &CinematicsTool,
    t: &Track,
    at: [f32; 2],
    h: f32,
    arrow: bool,
    actions: &mut Vec<Action>,
) {
    let mut x = at[0] + 4.0;
    if let Some((kind, possessable)) = t.actor {
        let (letter, colour) = badge(kind);
        let r = h - 8.0;
        dl.add_rect([x, at[1] + 4.0], [x + r, at[1] + 4.0 + r], theme::faded(colour, 0.35))
            .rounding(theme::CONTROL_R)
            .filled(true)
            .build();
        dl.add_rect([x, at[1] + 4.0], [x + r, at[1] + 4.0 + r], colour).rounding(theme::CONTROL_R).build();
        let tw = ui.calc_text_size(letter)[0];
        dl.add_text([x + (r - tw) * 0.5, at[1] + (h - ui.text_line_height()) * 0.5], theme::TEXT, letter);
        x += r + 6.0;
        let live = tool.possessed.as_ref().is_some_and(|p| p.actor.eq_ignore_ascii_case(&t.name));
        if live {
            dl.add_circle([at[0] + HEAD - 10.0, at[1] + h * 0.5], 4.0, LIVE).filled(true).build();
        } else if possessable {
            dl.add_circle([at[0] + HEAD - 10.0, at[1] + h * 0.5], 3.5, theme::FAINT).build();
        }
    }
    let room = if t.kind == Kind::Actor { 36.0 } else { 18.0 };
    let name = controls::fit_text(ui, &t.name, at[0] + HEAD - room - x);
    let c = if t.kind == Kind::Actor { theme::TEXT } else { theme::DIM };
    dl.add_text([x, at[1] + (h - ui.text_line_height()) * 0.5], c, &name);
    for (zi, (a, z)) in header_zones(arrow && t.kind == Kind::Actor).into_iter().enumerate() {
        ui.set_cursor_screen_pos([at[0] + a, at[1]]);
        ui.invisible_button(format!("##tl-head-{}-{}-{zi}", t.kind.name(), t.name), [z - a, h]);
        if t.kind == Kind::Actor {
            if ui.is_item_clicked() {
                actions.push(Action::Cinematic(CinematicAction::Pick(Some(Target::Actor(t.name.clone())))));
            }
            if ui.is_item_hovered() {
                let (kind, possessable) = t.actor.unwrap_or(("object", false));
                ui.set_item_tooltip(tip(&format!(
                    "{} ({kind}){}",
                    t.name,
                    if possessable { ": pick to possess and record" } else { "" }
                )));
            }
        }
    }
}

/// Each shot's right edge drags its length (`CinematicAction::Retime`).
#[allow(clippy::too_many_arguments)]
fn shot_edges(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    tool: &CinematicsTool,
    view: &View,
    x0: f32,
    y: f32,
    h: f32,
    marks: &[u32],
    actions: &mut Vec<Action>,
) {
    let Some(piece) = tool.piece() else {
        return;
    };
    for s in piece.shots.iter().filter(|s| s.sleep.is_some()) {
        let end = x0 + view.x(s.start.saturating_add(s.ticks) as f32);
        ui.set_cursor_screen_pos([end - 3.0, y]);
        ui.invisible_button(format!("##tl-shot-edge-{}", s.index), [6.0, h]);
        if ui.is_item_hovered() || ui.is_item_active() {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        let to = || view.snapped(ui.io().mouse_pos()[0] - x0, marks).saturating_sub(s.start);
        if ui.is_item_active() {
            let x = x0 + view.x(s.start.saturating_add(to()) as f32);
            dl.add_line([x, y], [x, y + h], theme::TEXT).thickness(2.0).build();
            ui.set_tooltip(format!("Shot {}: {}", s.index, clock(to())));
        } else if ui.is_item_hovered() {
            ui.set_item_tooltip(format!("Shot {}: {}. Drag to retime (rewrites its sleep)", s.index, clock(s.ticks)));
        }
        if ui.is_item_deactivated() && to() != s.ticks {
            actions.push(Action::Cinematic(CinematicAction::Retime { shot: s.index, ticks: to() }));
        }
    }
}

/// One item: a block (or a diamond for a mark), its label, and its
/// click (pick) and drag (move).
#[allow(clippy::too_many_arguments)]
fn item_block(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    tool: &CinematicsTool,
    view: &View,
    x0: f32,
    width: f32,
    [y, h]: [f32; 2],
    item: &Item,
    (ti, ii): (usize, usize),
    marks: &[u32],
    actions: &mut Vec<Action>,
) {
    let mark = item.end <= item.start;
    let (mut a, mut z) = (x0 + view.x(item.start as f32), x0 + view.x(item.end as f32));
    if mark {
        a -= 5.0;
        z = a + 10.0;
    } else {
        z = z.max(a + 4.0);
    }
    if z < x0 - 2.0 || a > x0 + width + 2.0 {
        return;
    }
    let picked = tool.picked.as_ref() == Some(&item.target);
    ui.set_cursor_screen_pos([a, y + 2.0]);
    ui.invisible_button(format!("##tl-item-{ti}-{ii}"), [(z - a).max(1.0), h - 4.0]);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    // Others' edges: the item's own do not snap it.
    let others: Vec<u32> = marks.iter().copied().filter(|&m| m != item.start && m != item.end).collect();
    // Where the drag puts the item's start: its own place moved as far as
    // the pointer, so the point it was grabbed by stays under the pointer.
    let grab = view.x(item.start as f32) + ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0];
    let moving = item.movable && active && ui.is_mouse_dragging(MouseButton::Left);
    if moving {
        let drop = view.snapped(grab, &others);
        let dx = view.x(drop as f32) - view.x(item.start as f32);
        a += dx;
        z += dx;
        ui.set_tooltip(format!("{} to {}", item.label, clock(drop)));
    }
    let base = fill(item);
    let c = if item.open { theme::faded(base, 0.55) } else { base };
    let (t, b) = (y + 3.0, y + h - 3.0);
    if mark {
        let m = (a + z) * 0.5;
        let mid = (t + b) * 0.5;
        // An inferred (uncertain) point is hollow: it is not measured.
        dl.add_polyline(vec![[m, t], [z, mid], [m, b], [a, mid]], c).filled(!item.open).build();
        if picked {
            dl.add_polyline(vec![[m, t - 1.0], [z + 1.0, mid], [m, b + 1.0], [a - 1.0, mid]], theme::TEXT)
                .thickness(2.0)
                .build();
        }
        let text = controls::fit_text(ui, &item.label, 120.0);
        let tw = ui.calc_text_size(&text)[0];
        if view.zoom * 30.0 > tw * 0.5 {
            dl.add_text([z + 3.0, y + (h - ui.text_line_height()) * 0.5], theme::faded(theme::TEXT, 0.8), &text);
        }
    } else {
        dl.add_rect([a, t], [z, b], theme::faded(c, if hovered || active { 0.95 } else { 0.8 }))
            .rounding(3.0)
            .filled(true)
            .build();
        if item.open {
            // Inferred timing: hatched, not a measured length.
            for (p, q) in hatch_within([a, t], [z, b], HATCH, [x0 - h, x0 + width + h]) {
                dl.add_line(p, q, theme::faded(INK, 0.55)).build();
            }
        }
        if item.what == "shot" {
            style_glyph(dl, item, [a, t], [z, b]);
        }
        if picked {
            dl.add_rect([a - 1.0, t - 1.0], [z + 1.0, b + 1.0], theme::TEXT).rounding(3.0).thickness(2.0).build();
        }
        let room = z - a - 16.0;
        if room > 18.0 {
            let text = controls::fit_text(ui, &item.label, room);
            let lead = if item.what == "shot" { 14.0 } else { 4.0 };
            dl.add_text([a + lead, y + (h - ui.text_line_height()) * 0.5], INK, &text);
        }
    }
    if hovered && !moving {
        let when = if item.end > item.start {
            format!("{} to {}", clock(item.start), clock(item.end))
        } else {
            clock(item.start)
        };
        let open = if item.open { " (inferred, at least)" } else { "" };
        let parts = [tip(&item.label), format!("{when}{open}"), tip(&item.detail)];
        ui.set_item_tooltip(parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" \u{b7} "));
    }
    if ui.is_item_deactivated() {
        let drop = view.snapped(grab, &others);
        if item.movable && drop != item.start && dragged(ui) {
            if let Some(span) = item.span {
                actions.push(Action::Cinematic(CinematicAction::MoveCall { span, tick: drop }));
            }
        } else {
            actions.push(Action::Cinematic(CinematicAction::Pick(Some(item.target.clone()))));
        }
    }
}

/// Whether the release ends a drag rather than a click: the pointer
/// moved more than a few points since the press.
fn dragged(ui: &Ui) -> bool {
    ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0].abs() > 4.0
}

/// A shot's cut style at its left end: a bar for a cut, a ramp for an
/// ease, an arrow for a travel.
fn style_glyph(dl: &DrawListMut<'_>, item: &Item, a: [f32; 2], z: [f32; 2]) {
    let (x, t, b) = (a[0] + 4.0, a[1] + 3.0, z[1] - 3.0);
    if z[0] - a[0] < 14.0 {
        return;
    }
    match item.label.rsplit(" · ").next().and_then(|s| s.split(' ').next()) {
        Some("cut") => {
            dl.add_line([x + 2.0, t], [x + 2.0, b], INK).thickness(2.0).build();
        }
        Some("ease") => {
            dl.add_triangle([x, b], [x + 7.0, b], [x + 7.0, t], INK).filled(true).build();
        }
        Some("travel") => {
            let m = (t + b) * 0.5;
            dl.add_line([x, m], [x + 7.0, m], INK).thickness(2.0).build();
            dl.add_triangle([x + 5.0, t + 1.0], [x + 9.0, m], [x + 5.0, b - 1.0], INK).filled(true).build();
        }
        _ => {}
    }
}

type Prop = (BlockKind, usize, String, [f32; 3], f32);

/// The pinned props: block, index, tag leaf, position and scale.
fn props(app: &App) -> Vec<Prop> {
    let Some(s) = app.session.scenario() else {
        return Vec::new();
    };
    app.cinematics
        .props
        .iter()
        .filter_map(|&(block, index)| {
            let m = app.session.markers().iter().find(|m| m.block == block && m.index == index)?;
            let name = m
                .object
                .and_then(|id| s.tag_name(id))
                .map_or_else(|| format!("{block:?} {index}"), |n| n.rsplit('\\').next().unwrap_or(n).to_owned());
            Some((block, index, name, m.position, m.scale))
        })
        .collect()
}

/// A prop's row: placed for the whole cutscene (the scene's own scenery
/// does not move on the timeline: schematic).
#[allow(clippy::too_many_arguments)]
fn prop_row(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    view: &View,
    [left, x0, width]: [f32; 3],
    y: f32,
    ticks: u32,
    (block, index): (BlockKind, usize),
    name: &str,
    position: [f32; 3],
    scale: f32,
    actions: &mut Vec<Action>,
) {
    let (letter, colour) = ("P", TEAL);
    dl.add_rect([left + 4.0, y + 4.0], [left + TRACK - 4.0, y + TRACK - 4.0], theme::faded(colour, 0.35))
        .rounding(theme::CONTROL_R)
        .filled(true)
        .build();
    dl.add_text([left + 9.0, y + (TRACK - ui.text_line_height()) * 0.5], theme::TEXT, letter);
    let shown = controls::fit_text(ui, name, HEAD - TRACK - 8.0);
    dl.add_text([left + TRACK + 2.0, y + (TRACK - ui.text_line_height()) * 0.5], theme::TEXT, &shown);
    ui.set_cursor_screen_pos([left, y]);
    ui.invisible_button(format!("##tl-prop-head-{index}"), [HEAD - 4.0, TRACK]);
    if ui.is_item_clicked() {
        actions.push(Action::GoTo(Selection::Placement(block, index)));
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip(tip(&format!("{name}: select it to edit its place and scale")));
    }
    let _clip = dl.push_clip_rect([x0, y], [x0 + width, y + TRACK], true);
    let (a, z) = (x0 + view.x(0.0), x0 + view.x(ticks as f32));
    dl.add_rect([a, y + 4.0], [z.max(a + 4.0), y + TRACK - 4.0], theme::faded(colour, 0.45))
        .rounding(3.0)
        .filled(true)
        .build();
    let label = format!(
        "placed {:.1} {:.1} {:.1} · scale {scale:.2}",
        position[0], position[1], position[2]
    );
    let text = controls::fit_text(ui, &label, (z - a - 8.0).max(0.0));
    dl.add_text([a.max(x0) + 4.0, y + (TRACK - ui.text_line_height()) * 0.5], INK, &text);
}

/// The picked item's fields and verbs, and the pinned props' place and
/// scale.
pub(super) fn inspector(ui: &Ui, app: &App, tool: &CinematicsTool, tracks: &[Track], actions: &mut Vec<Action>) {
    if let Some(target) = &tool.picked {
        let found = tracks
            .iter()
            .find_map(|t| t.items.iter().find(|i| &i.target == target).map(|i| (t, i)));
        match target {
            Target::Shot(index, point) => shot_fields(ui, tool, *index, point.as_deref(), actions),
            Target::Actor(name) => actor_fields(ui, tool, tracks, name, actions),
            Target::Call(_) => {
                if let Some((track, item)) = found {
                    theme::section(ui, format!("{} · {}", track.name, item.label));
                    call_fields(ui, tool, item, actions);
                    if track.kind == Kind::Actor {
                        actor_fields(ui, tool, tracks, &track.name, actions);
                    }
                }
            }
            Target::Point(name) => {
                theme::section(ui, format!("Camera point {name}"));
                ui.text_disabled("Its fields are under Camera points; the gizmo moves it in the viewport.");
            }
            Target::Flag(name) => {
                theme::section(ui, format!("Cutscene flag {name}"));
                ui.text_disabled("Where an actor is teleported to. The viewport looks at it.");
            }
        }
    }
    prop_fields(ui, app, actions);
}

fn shot_fields(ui: &Ui, tool: &CinematicsTool, index: usize, point: Option<&str>, actions: &mut Vec<Action>) {
    let Some(shot) = tool.piece().and_then(|p| p.shots.get(index)) else {
        return;
    };
    theme::section(ui, format!("Shot {index} · {}", point.unwrap_or(shot.call.as_str())));
    let style = CutStyle::of(shot);
    let options = ["Cut", "Ease", "Travel"];
    let selected = CutStyle::EDITABLE.iter().position(|s| *s == style).unwrap_or(usize::MAX);
    ui.align_text_to_frame_padding();
    ui.text_disabled("Cut style");
    ui.same_line();
    if let Some(i) = controls::segmented(ui, &options, "tl-shot-style", selected)
        && let Some(&style) = CutStyle::EDITABLE.get(i)
        && i != selected
    {
        actions.push(Action::Cinematic(CinematicAction::SetStyle { shot: index, style }));
    }
    ui.set_item_tooltip("Cut: no travel. Ease: arrives mid-shot. Travel: still moving at the next shot");
    ui.align_text_to_frame_padding();
    // Two short lines: the inspector may be 220 points wide.
    ui.text_disabled(format!("Travel {}", shot.travel.map_or_else(|| "(not a number)".to_owned(), clock)));
    ui.text_disabled(format!("Shot {}", clock(shot.ticks)));
    if let Some(travel) = shot.travel {
        for (i, (text, to)) in nudges(travel).into_iter().enumerate() {
            // Each button joins the line when it fits, else starts the next.
            if i > 0 {
                controls::same_line_with_room(ui, controls::button_width(ui, text));
            }
            if controls::ghost(ui, text, &format!("tl-shot-travel-{i}")) && to != travel {
                actions.push(Action::Cinematic(CinematicAction::SetTravel { shot: index, travel: to }));
            }
        }
    }
    if let Some(p) = point
        && let Some(i) = tool.level().and_then(|l| l.point(p))
        && tool.point != Some(i)
        && controls::ghost(ui, "Edit its point", "tl-shot-point")
    {
        actions.push(Action::Cinematic(CinematicAction::SelectPoint(Some(i))));
    }
}

/// The steps a tick or a travel moves by: a tick, half a second, and
/// what each lands on (never below 0).
pub fn nudges(at: u32) -> [(&'static str, u32); 4] {
    let half = hs::cinematic::TICKS_PER_SECOND / 2;
    [
        ("-15", at.saturating_sub(half)),
        ("-1", at.saturating_sub(1)),
        ("+1", at.saturating_add(1)),
        ("+15", at.saturating_add(half)),
    ]
}

fn call_fields(ui: &Ui, tool: &CinematicsTool, item: &Item, actions: &mut Vec<Action>) {
    ui.text_wrapped(&item.detail);
    ui.align_text_to_frame_padding();
    ui.text_disabled(format!("At {}", clock(item.start)));
    let Some(span) = item.span.filter(|_| item.movable) else {
        ui.same_line();
        ui.text_disabled("(inside a block or after a wait: edit the script)");
        return;
    };
    for (i, (text, to)) in nudges(item.start).into_iter().enumerate() {
        controls::same_line_with_room(ui, controls::button_width(ui, text));
        if controls::ghost(ui, text, &format!("tl-call-nudge-{i}")) && to != item.start {
            actions.push(Action::Cinematic(CinematicAction::MoveCall { span, tick: to }));
        }
    }
    controls::same_line_with_room(ui, controls::button_width(ui, "To playhead"));
    let here = tool.playhead;
    if controls::action_off(
        ui,
        "To playhead",
        "tl-call-here",
        (here == item.start).then_some("It is at the playhead"),
    ) {
        actions.push(Action::Cinematic(CinematicAction::MoveCall { span, tick: here }));
    }
}

fn actor_fields(ui: &Ui, tool: &CinematicsTool, tracks: &[Track], name: &str, actions: &mut Vec<Action>) {
    let Some(track) = tracks.iter().find(|t| t.kind == Kind::Actor && t.name.eq_ignore_ascii_case(name)) else {
        return;
    };
    let (kind, possessable) = track.actor.unwrap_or(("object", false));
    theme::section(ui, format!("Actor {} ({kind})", track.name));
    let live = tool.possessed.as_ref().is_some_and(|p| p.actor.eq_ignore_ascii_case(name));
    if live {
        if tool.take.is_none() && controls::action(ui, "Record take", "tl-actor-record") {
            actions.push(Action::Cinematic(CinematicAction::RecordStart));
        }
        if tool.take.is_some() && controls::action(ui, "Stop take", "tl-actor-stop") {
            actions.push(Action::Cinematic(CinematicAction::RecordStop));
        }
        ui.same_line();
        if controls::ghost(ui, "Release", "tl-actor-release") {
            actions.push(Action::Cinematic(CinematicAction::Release));
        }
        if tool.possessed.as_ref().is_some_and(|p| p.ai) {
            ui.text_colored(theme::WARN, "It has an AI actor: the AI may still steer it between your inputs.");
        }
    } else {
        let off = if !possessable {
            Some("Only a unit with an object name can be possessed")
        } else if tool.possessed.is_some() {
            Some("Release the possessed actor first")
        } else {
            None
        };
        if controls::action_off(ui, "Possess", "tl-actor-possess", off) {
            actions.push(Action::Cinematic(CinematicAction::Possess(track.name.clone())));
        }
        if off.is_none() {
            ui.set_item_tooltip("Drive it in the paired game; its camera follows it. Esc releases");
        }
    }
    ui.text_disabled(format!(
        "{} cue{} · schematic: positions between cues are not simulated",
        track.items.len(),
        if track.items.len() == 1 { "" } else { "s" }
    ));
}

/// One prop's edits merge into one undo step while its fields are dragged.
fn merge_key(block: BlockKind, index: usize) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("studio-timeline-prop", block, index).hash(&mut h);
    h.finish()
}

/// The pinned props' place and scale, as scenario field edits.
fn prop_fields(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let Some(s) = app.session.scenario() else {
        return;
    };
    for (block, index, name, position, scale) in props(app) {
        theme::section(ui, format!("Prop {name} ({index})"));
        let def = &s.block(block).def;
        let merge = Some(merge_key(block, index));
        if let Some(f) = def.role(Role::Position) {
            let mut p = position;
            let mut changed = false;
            for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                if i > 0 {
                    ui.same_line();
                }
                ui.text_disabled(axis);
                ui.same_line();
                changed |= theme::number_f32(ui, &format!("##tl-prop-{index}-p{i}"), &mut p[i], 80.0, 0.05, 2);
            }
            if changed && p.iter().all(|v| v.is_finite()) {
                actions.push(Action::SetField {
                    block,
                    index,
                    field: f.name.to_owned(),
                    value: scenario_edit::Value::Vec3(p),
                    merge,
                });
            }
        }
        if let Some(f) = def.role(Role::Scale) {
            let mut v = scale;
            ui.text_disabled("Scale");
            ui.same_line();
            if theme::number_f32(ui, &format!("##tl-prop-{index}-scale"), &mut v, 80.0, 0.01, 2)
                && v.is_finite()
                && v > 0.0
            {
                actions.push(Action::SetField {
                    block,
                    index,
                    field: f.name.to_owned(),
                    value: scenario_edit::Value::Float(v),
                    merge,
                });
            }
        }
        ui.same_line();
        if controls::ghost(ui, "Unpin", &format!("tl-prop-unpin-{index}")) {
            actions.push(Action::Cinematic(CinematicAction::Prop { block, index, on: false }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(what: &'static str, label: &str) -> Item {
        Item {
            start: 0,
            end: 10,
            label: label.into(),
            detail: String::new(),
            what,
            open: false,
            span: None,
            movable: false,
            target: Target::Point("p".into()),
        }
    }

    #[test]
    fn a_shot_is_coloured_by_its_cut_style() {
        assert_eq!(fill(&item("shot", "cam_a · cut")), theme::ACCENT);
        assert_eq!(fill(&item("shot", "cam_b · ease 60")), theme::OK);
        assert_eq!(fill(&item("shot", "ui_path_02 · travel 500")), VIOLET);
        assert_eq!(fill(&item("shot", "camera_set_animation")), theme::DIM);
        assert_eq!(fill(&item("recording", "walk")), theme::WARN);
        assert_eq!(badge("ai").0, "AI");
    }

    #[test]
    fn an_inferred_block_is_hatched_inside_its_edges() {
        let lines = hatch([10.0, 0.0], [70.0, 20.0], 6.0);
        assert_eq!(lines.len(), 10);
        for (p, q) in &lines {
            assert!(p[0] >= 10.0 && q[0] <= 70.0 + 1e-3, "{p:?} {q:?}");
            assert!(p[1] <= 20.0 + 1e-3 && q[1] >= -1e-3, "{p:?} {q:?}");
            // 45 degrees: as far up as along.
            assert!(((q[0] - p[0]) - (p[1] - q[1])).abs() < 1e-3);
        }
        // Nothing to hatch in an empty or inside-out block.
        assert!(hatch([0.0, 0.0], [0.0, 10.0], 6.0).is_empty());
        assert!(hatch([5.0, 5.0], [1.0, 1.0], 6.0).is_empty());
        assert!(hatch([0.0, 0.0], [10.0, 10.0], 0.0).is_empty());
    }

    /// The work follows the visible width, not the block's: a 10,000-tick
    /// block at full zoom hatches a screenful, in the whole hatch's phase.
    #[test]
    fn hatching_work_scales_with_the_viewport_width() {
        let (tl, br) = ([-200_000.0, 0.0], [400_000.0, 20.0]);
        let narrow = hatch_within(tl, br, 6.0, [0.0, 400.0]);
        let wide = hatch_within(tl, br, 6.0, [0.0, 1600.0]);
        assert!(narrow.len() < 100, "{}", narrow.len());
        assert!(wide.len() > narrow.len() * 3 && wide.len() < 400, "{}", wide.len());
        // Every line touches the screen.
        for (p, q) in &narrow {
            assert!(q[0] >= -1e-3 && p[0] <= 400.0 + 1e-3, "{p:?} {q:?}");
        }
        // Where it overlaps, the visible hatch is the whole hatch.
        let whole = hatch([0.0, 0.0], [300.0, 20.0], 6.0);
        let seen = hatch_within([0.0, 0.0], [300.0, 20.0], 6.0, [100.0, 200.0]);
        assert!(!seen.is_empty() && seen.len() < whole.len());
        assert!(seen.iter().all(|l| whole.contains(l)));
    }

    /// The header's pick rectangles leave the fold-out arrow to the arrow.
    #[test]
    fn the_header_picks_around_the_fold_out_arrow() {
        let arrow = (HEAD - 34.0, HEAD - 20.0);
        let zones = header_zones(true);
        assert_eq!(zones.len(), 2);
        for (a, z) in &zones {
            assert!(z > a && (*z <= arrow.0 || *a >= arrow.1), "{a}..{z} overlaps the arrow {arrow:?}");
        }
        assert!(zones[0].1 <= zones[1].0, "the runs do not overlap each other");
        assert_eq!(header_zones(false), [(0.0, HEAD - 4.0)], "no arrow: the whole header picks");
    }

    /// Calls that share a tick (a print, a sleep_until and a sound at 0)
    /// stack a sub-row each; the row grows to hold them.
    #[test]
    fn items_that_share_a_tick_stack_in_sub_rows() {
        let at = |start: u32| Item { start, end: start, ..item("call", "c") };
        let t = Track {
            kind: Kind::Calls,
            name: "Calls".into(),
            actor: None,
            items: vec![at(0), at(0), at(30), at(0), at(30)],
        };
        assert_eq!(levels(&t), [0, 1, 0, 2, 1]);
        assert_eq!(height(&t), TRACK + 2.0 * STACK);
        assert_eq!(level_row(100.0, TRACK, 0), [100.0, TRACK]);
        assert_eq!(level_row(100.0, TRACK, 2), [100.0 + TRACK + STACK, STACK]);
        // Rows never overlap: each starts where the one above ends.
        let [y1, h1] = level_row(100.0, TRACK, 1);
        assert_eq!(y1, 100.0 + TRACK);
        assert_eq!(level_row(100.0, TRACK, 2)[0], y1 + h1);
        let alone = Track { items: vec![at(0), at(5)], ..t };
        assert_eq!(height(&alone), TRACK);
    }

    #[test]
    fn a_nudge_stops_at_zero() {
        assert_eq!(nudges(10).map(|(_, t)| t), [0, 9, 11, 25]);
    }

    #[test]
    fn a_tooltip_line_is_at_most_ninety_characters() {
        assert_eq!(tip("short"), "short");
        let long = "x".repeat(200);
        assert_eq!(tip(&long).chars().count(), 90);
        assert!(tip(&long).ends_with('\u{2026}'));
    }
}
