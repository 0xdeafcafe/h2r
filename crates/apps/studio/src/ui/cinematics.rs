//! The Cinematics panel in the bottom dock (docs/apps/studio/cinematics.md,
//! slices 1 and 2): the open map's cutscenes, the shown one's timeline
//! with a playhead, play and stop in the paired game, and the camera
//! points' fields. [`bars`] and [`tick_at`] place the timeline from the
//! document alone, so tests read them without a window.
//!
//! Under it, the shown cutscene's set piece (docs/apps/studio/cinematics.md,
//! "Set pieces"): its shots as bars whose right edge drags to retime the
//! shot ([`drag_ticks`], one `CinematicAction::Retime` when the drag
//! ends), **Add shot**, a row for each actor, the lines and the other
//! calls.
use dear_imgui_rs::{MouseButton, MouseCursor, Ui};
use hs::cinematic::{TICKS_PER_SECOND, Timeline, Track};

use crate::app::cinematics::set_piece::SetPiece;
use crate::app::cinematics::{CinematicAction, CinematicsTool, NONE, Row};
use crate::app::{Action, App};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, icon};

/// One call drawn on the timeline: its track's row, where it starts and
/// ends as fractions of the cutscene's length, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub track: Track,
    /// The row, counted over the tracks that have a call.
    pub row: usize,
    pub start: f32,
    pub end: f32,
    pub label: String,
    /// Its tick is a lower bound: an untimed wait or a branch precedes it.
    pub open: bool,
}

/// A request for the shared Game controls, returned to the root UI for routing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameRequest {
    Start,
}

/// The tracks of `timeline` that have a call, in [`Track::ALL`]'s order.
pub fn tracks(timeline: &Timeline) -> Vec<Track> {
    Track::ALL
        .into_iter()
        .filter(|t| timeline.events.iter().any(|e| e.track == *t))
        .collect()
}

/// The timeline's calls as bars. A call with no length of its own is a
/// mark at its tick (`start == end`).
pub fn bars(timeline: &Timeline) -> Vec<Bar> {
    let rows = tracks(timeline);
    let length = timeline.ticks.max(1) as f32;
    timeline
        .events
        .iter()
        .map(|e| {
            let end = e
                .tick
                .saturating_add(e.ticks.unwrap_or(0))
                .min(timeline.ticks.max(e.tick));
            Bar {
                track: e.track,
                row: rows.iter().position(|t| *t == e.track).unwrap_or(0),
                start: (e.tick as f32 / length).min(1.0),
                end: (end as f32 / length).min(1.0),
                label: match e.subject() {
                    Some(s) => format!("{} {s}", e.call),
                    None => e.call.clone(),
                },
                open: e.after_open,
            }
        })
        .collect()
}

/// The tick under `x` of a timeline `width` wide and `ticks` long.
pub fn tick_at(x: f32, width: f32, ticks: u32) -> u32 {
    if width <= 0.0 || !x.is_finite() {
        return 0;
    }
    ((x / width).clamp(0.0, 1.0) * ticks as f32).round() as u32
}

/// `ticks` as seconds and ticks: `2.50 s (75)`.
pub fn clock(ticks: u32) -> String {
    format!("{:.2} s ({ticks})", ticks as f32 / TICKS_PER_SECOND as f32)
}

fn colour(track: Track) -> [f32; 4] {
    match track {
        Track::Camera => theme::ACCENT,
        Track::Title => theme::OK,
        Track::Fade | Track::Recording => theme::WARN,
        Track::Wait => theme::ERROR,
        Track::Control | Track::Script => theme::DIM,
    }
}

const LABELS: f32 = 84.0;
const ROW: f32 = 20.0;

pub fn draw(ui: &Ui, app: &App, actions: &mut Vec<Action>) -> Option<GameRequest> {
    let tool = &app.cinematics;
    if !states::panel(ui, app, Panel::Cinematics) {
        return None;
    }
    let rows = tool.rows.as_ref()?;
    let request = transport(ui, app, tool, actions);
    ui.separator();
    theme::panel_body(ui, "##cinematics-body", || {
        theme::section(ui, "Cutscenes");
        match rows {
            // The panel's banner says why.
            Err(_) => {}
            Ok(rows) if rows.is_empty() => states::empty(ui, NONE),
            Ok(rows) => {
                for r in rows {
                    let on = tool.selected.as_deref() == Some(r.name.as_str());
                    let label = format!("{}  {}##cine-{}", r.name, clock(r.timeline.ticks), r.name);
                    if ui.selectable_config(label).selected(on).build() && !on {
                        actions.push(Action::Cinematic(CinematicAction::Select(r.name.clone())));
                    }
                }
            }
        }
        for (name, why) in &tool.unread {
            ui.text_colored(theme::WARN, format!("{name}: {why}"));
        }
        if let Some(row) = tool.row() {
            timeline(ui, tool, row, actions);
            set_piece(ui, tool, actions);
            events(ui, tool, row, actions);
        }
        theme::section(ui, "Camera points");
        match tool.level.as_ref() {
            Some(Ok(level)) if level.points.is_empty() => {
                states::empty(ui, "This map has no camera points")
            }
            Some(Ok(level)) => {
                for (i, p) in level.points.iter().enumerate() {
                    let on = tool.point == Some(i);
                    let mark = if level.edited(i) { " *" } else { "" };
                    let label = format!("{}{mark}##cine-point-{i}", p.name);
                    if ui.selectable_config(label).selected(on).build() {
                        actions.push(Action::Cinematic(CinematicAction::SelectPoint(
                            (!on).then_some(i),
                        )));
                    }
                }
            }
            Some(Err(why)) => states::failed(ui, "The camera points could not be read", why),
            None => {}
        }
        point(ui, tool, actions);
    });
    request
}

/// Play, stop, the playhead, look-through and undo.
fn transport(ui: &Ui, app: &App, tool: &CinematicsTool, actions: &mut Vec<Action>) -> Option<GameRequest> {
    let paired = app
        .pairing
        .published
        .as_ref()
        .is_some_and(|s| s["state"] == "connected");
    let row = tool.row();
    let narrow = ui.content_region_avail()[0] < 580.0;
    let play_off = if row.is_none() {
        Some("Select a cutscene to play")
    } else {
        (!paired).then_some("Start a game to play the cutscene")
    };
    if super::controls::action_off(ui, "Play", "cine-play", play_off)
        && let Some(r) = row
    {
        actions.push(Action::Cinematic(CinematicAction::Play(r.name.clone())));
    }
    let mut request = None;
    if !paired {
        ui.same_line();
        if super::controls::action(ui, "Start game", "cine-start") {
            request = Some(GameRequest::Start);
        }
    }
    ui.same_line();
    if super::controls::action_off(ui, "Stop", "cine-stop", (!paired).then_some("Connect a game to stop playback")) {
        actions.push(Action::Cinematic(CinematicAction::Stop));
    }
    if !narrow { ui.same_line(); }
    let mut look = tool.look_through;
    let disabled = ui.begin_disabled_with_cond(!app.cinematic_can_look() && !look);
    if theme::checkbox(ui, &format!("{} Look through##cine-look", icon::EYE), &mut look) {
        actions.push(Action::Cinematic(CinematicAction::LookThrough(look)));
    }
    ui.set_item_tooltip(
        "Studio's own game draws from the playhead's camera, or the picked camera point",
    );
    disabled.end();
    ui.same_line();
    let level = tool.level();
    let disabled = ui.begin_disabled_with_cond(!level.is_some_and(|l| l.can_undo()));
    if ui.button(format!("{}##cine-undo", icon::UNDO)) {
        actions.push(Action::Cinematic(CinematicAction::Step { redo: false }));
    }
    ui.set_item_tooltip("Undo the last camera point edit");
    disabled.end();
    ui.same_line();
    let disabled = ui.begin_disabled_with_cond(!level.is_some_and(|l| l.can_redo()));
    if ui.button(format!("{}##cine-redo", icon::REDO)) {
        actions.push(Action::Cinematic(CinematicAction::Step { redo: true }));
    }
    ui.set_item_tooltip("Redo");
    disabled.end();
    ui.same_line();
    let mut shown = !tool.hide_points;
    if theme::checkbox(ui, "In viewport##cine-points", &mut shown) {
        actions.push(Action::Cinematic(CinematicAction::ShowPoints(shown)));
    }
    ui.set_item_tooltip(
        "Draw the camera points and the shown cutscene's camera path in the viewport",
    );
    if let Some(outcome) = &tool.game {
        match outcome {
            Ok(line) => ui.text_colored(theme::OK, line),
            Err(line) => ui.text_colored(theme::ERROR, line),
        }
    }
    if let Some(r) = row {
        let mut tick = tool.playhead as i32;
        let end = r.timeline.ticks.min(i32::MAX as u32) as i32;
        ui.set_next_item_width(-170.0);
        if ui.slider_i32("##cine-playhead", &mut tick, 0, end.max(1)) {
            actions.push(Action::Cinematic(
                CinematicAction::Scrub(tick.max(0) as u32),
            ));
        }
        ui.same_line();
        ui.text(format!(
            "{} / {}",
            clock(tool.playhead),
            clock(r.timeline.ticks)
        ));
        if r.timeline.open > 0 {
            ui.text_colored(
                theme::WARN,
                format!(
                    "Approximate timeline: {} wait{} or branch{} cannot be timed; later ticks are lower bounds. Playback follows the script.",
                    r.timeline.open,
                    if r.timeline.open == 1 { "" } else { "s" },
                    if r.timeline.open == 1 { "" } else { "es" },
                ),
            );
        }
    }
    request
}

/// The tracks, their bars and the playhead; a click or a drag scrubs.
fn timeline(ui: &Ui, tool: &CinematicsTool, row: &Row, actions: &mut Vec<Action>) {
    let rows = tracks(&row.timeline);
    if rows.is_empty() {
        return;
    }
    let origin = ui.cursor_screen_pos();
    let width = (ui.content_region_avail()[0] - LABELS - 8.0).max(64.0);
    let height = ROW * rows.len() as f32;
    let x0 = origin[0] + LABELS;
    let dl = ui.get_window_draw_list();
    dl.add_rect(
        [x0, origin[1]],
        [x0 + width, origin[1] + height],
        theme::RAISED,
    )
    .filled(true)
    .build();
    for (i, t) in rows.iter().enumerate() {
        dl.add_text(
            [origin[0], origin[1] + ROW * i as f32 + 3.0],
            theme::DIM,
            t.name(),
        );
    }
    for b in bars(&row.timeline) {
        let y = origin[1] + ROW * b.row as f32;
        let (a, z) = (x0 + b.start * width, x0 + b.end * width);
        let c = if b.open { theme::WARN } else { colour(b.track) };
        dl.add_rect([a, y + 3.0], [z.max(a + 3.0), y + ROW - 3.0], c)
            .filled(true)
            .build();
    }
    let at = x0 + (tool.playhead as f32 / row.timeline.ticks.max(1) as f32).min(1.0) * width;
    dl.add_line([at, origin[1]], [at, origin[1] + height], theme::TEXT)
        .thickness(2.0)
        .build();
    ui.set_cursor_screen_pos([x0, origin[1]]);
    ui.invisible_button("##cine-timeline", [width, height]);
    if ui.is_item_active() && ui.is_mouse_down(MouseButton::Left) {
        let tick = tick_at(ui.io().mouse_pos()[0] - x0, width, row.timeline.ticks);
        if tick != tool.playhead {
            actions.push(Action::Cinematic(CinematicAction::Scrub(tick)));
        }
    }
}

/// The length a shot starting at `start` has when its right edge is
/// dragged to `x` along a strip `width` wide for `total` ticks. A drag
/// past the strip's end lengthens it; one before the shot's start is 0.
pub fn drag_ticks(x: f32, width: f32, total: u32, start: u32) -> u32 {
    if width <= 0.0 || !x.is_finite() {
        return 0;
    }
    let tick = (x / width).max(0.0) * total.max(1) as f32;
    (tick.round() as i64 - i64::from(start)).clamp(0, 1_000_000) as u32
}

/// The set piece's rows: shots (each drags at its end), each actor, the
/// lines and the other calls; **Add shot** after the playhead's shot.
fn set_piece(ui: &Ui, tool: &CinematicsTool, actions: &mut Vec<Action>) {
    let Some(piece) = tool.piece.as_ref() else {
        return;
    };
    theme::section(ui, "Set piece");
    let piece: &SetPiece = match piece {
        Ok(p) => p,
        Err(why) => {
            ui.text_colored(theme::WARN, format!("The set piece does not read: {why}"));
            return;
        }
    };
    if let Some(p) = tool.pending_of(&piece.name) {
        ui.text_colored(
            theme::WARN,
            format!(
                "Pending: the map's scripts do not compile the edit here ({}). The timeline shows it; the map keeps its own source.",
                p.why
            ),
        );
    }
    let after = piece
        .shot_at(tool.playhead)
        .map_or(piece.shots.len().saturating_sub(1), |s| s.index);
    let points: Vec<String> = tool
        .level()
        .map(|l| l.points.iter().map(|p| p.name.clone()).collect())
        .unwrap_or_default();
    let add_off = if piece.shots.is_empty() {
        Some("The cutscene has no shot to add after")
    } else if points.is_empty() {
        Some("The map has no camera point to cut to")
    } else {
        None
    };
    if add_off.is_none() {
        if let Some(_menu) = super::controls::menu(
            ui,
            "Add shot",
            "cine-add-shot",
            "Cut to a camera point after the playhead's shot, held two seconds",
        ) {
            for p in &points {
                if ui.menu_item(format!("{p}##cine-add-{p}")) {
                    actions.push(Action::Cinematic(CinematicAction::AddShot {
                        after,
                        point: p.clone(),
                        ticks: 2 * TICKS_PER_SECOND,
                        travel: 0,
                    }));
                }
            }
        }
    } else {
        super::controls::action_off(ui, "Add shot", "cine-add-shot-off", add_off);
    }
    ui.same_line();
    if super::controls::action_off(
        ui,
        "Undo shot edit",
        "cine-shot-undo",
        tool.shot_undo.is_empty().then_some("No shot edit to undo"),
    ) {
        actions.push(Action::Cinematic(CinematicAction::ShotUndo));
    }

    let total = piece.ticks.max(1);
    let origin = ui.cursor_screen_pos();
    let width = (ui.content_region_avail()[0] - LABELS - 8.0).max(64.0);
    let x0 = origin[0] + LABELS;
    let rows = 3 + piece.actors.len();
    let height = ROW * rows as f32;
    let at = |tick: u32| x0 + (tick as f32 / total as f32).min(1.0) * width;
    let dl = ui.get_window_draw_list();
    dl.add_rect([x0, origin[1]], [x0 + width, origin[1] + height], theme::RAISED)
        .filled(true)
        .build();
    let row_y = |i: usize| origin[1] + ROW * i as f32;
    let label = |i: usize, text: &str| {
        let shown = super::controls::fit_text(ui, text, LABELS - 6.0);
        dl.add_text([origin[0], row_y(i) + 3.0], theme::DIM, &shown);
    };
    label(0, "shots");
    for (i, a) in piece.actors.iter().enumerate() {
        label(1 + i, &a.name);
    }
    label(1 + piece.actors.len(), "lines");
    label(2 + piece.actors.len(), "calls");

    // Shots: alternating fills, the right edge a handle.
    for s in &piece.shots {
        let y = row_y(0);
        let a = at(s.start);
        let mut ticks = s.ticks;
        let end = at(s.start.saturating_add(s.ticks));
        let handle = s.sleep.is_some();
        if handle {
            ui.set_cursor_screen_pos([end - 3.0, y]);
            ui.invisible_button(format!("##cine-shot-edge-{}", s.index), [6.0, ROW]);
            if ui.is_item_hovered() || ui.is_item_active() {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            if ui.is_item_active() {
                ticks = drag_ticks(ui.io().mouse_pos()[0] - x0, width, total, s.start);
            }
            if ui.is_item_deactivated() {
                let to = drag_ticks(ui.io().mouse_pos()[0] - x0, width, total, s.start);
                if to != s.ticks {
                    actions.push(Action::Cinematic(CinematicAction::Retime {
                        shot: s.index,
                        ticks: to,
                    }));
                }
            }
            if ui.is_item_hovered() {
                ui.set_item_tooltip(format!(
                    "Shot {}: {}. Drag to retime (rewrites its last sleep)",
                    s.index,
                    clock(ticks)
                ));
            }
        }
        let z = (x0 + (s.start.saturating_add(ticks) as f32 / total as f32) * width).max(a + 3.0);
        let fill = if s.open {
            theme::WARN
        } else if s.index % 2 == 0 {
            theme::ACCENT
        } else {
            theme::OK
        };
        dl.add_rect([a, y + 3.0], [z, y + ROW - 3.0], fill).filled(true).build();
        let name = s.points.first().map_or(s.call.as_str(), String::as_str);
        if z - a > 24.0 {
            let shown = super::controls::fit_text(ui, name, z - a - 6.0);
            dl.add_text([a + 3.0, y + 3.0], [0.1, 0.1, 0.1, 1.0], &shown);
        }
        if handle {
            dl.add_line([z, y + 1.0], [z, y + ROW - 1.0], theme::TEXT)
                .thickness(2.0)
                .build();
        }
    }
    // Actors: from their first cue to the end of the longest one timed.
    for (i, a) in piece.actors.iter().enumerate() {
        let y = row_y(1 + i);
        let (start, end) = a.span();
        let (l, r) = (at(start), at(end).max(at(start) + 3.0));
        dl.add_rect([l, y + 4.0], [r, y + ROW - 4.0], theme::WARN)
            .filled(true)
            .build();
        for c in &a.cues {
            let x = at(c.tick);
            dl.add_line([x, y + 2.0], [x, y + ROW - 2.0], theme::TEXT).build();
        }
    }
    let marks = |row: usize, ticks: &mut dyn Iterator<Item = u32>, colour: [f32; 4]| {
        let y = row_y(row);
        for t in ticks {
            let x = at(t);
            dl.add_rect([x - 1.5, y + 4.0], [x + 1.5, y + ROW - 4.0], colour)
                .filled(true)
                .build();
        }
    };
    marks(1 + piece.actors.len(), &mut piece.lines.iter().map(|l| l.tick), theme::OK);
    marks(
        2 + piece.actors.len(),
        &mut piece.calls.iter().filter(|c| c.track == "call").map(|c| c.tick),
        theme::DIM,
    );
    let x = x0 + (tool.playhead as f32 / total as f32).min(1.0) * width;
    dl.add_line([x, origin[1]], [x, origin[1] + height], theme::TEXT)
        .thickness(2.0)
        .build();
    ui.set_cursor_screen_pos([origin[0], origin[1] + height + 4.0]);
    ui.dummy([1.0, 1.0]);
    // What the rows say, in words.
    for a in &piece.actors {
        let what = a
            .cues
            .iter()
            .filter_map(|c| c.source.as_deref())
            .collect::<Vec<_>>()
            .join(", ");
        ui.text_disabled(format!(
            "{} ({}, schematic{}){}",
            a.name,
            a.kind.name(),
            if a.placed.is_some() { ", placed" } else { "" },
            if what.is_empty() { String::new() } else { format!(": {what}") },
        ));
    }
    for l in &piece.lines {
        let what = l.text.as_deref().or(l.sound.as_deref()).unwrap_or("");
        ui.text_disabled(format!(
            "{}{}  {} {what}",
            if l.after_open { ">= " } else { "" },
            clock(l.tick),
            l.call
        ));
    }
}

/// Each call in order; a click puts the playhead on it.
fn events(ui: &Ui, tool: &CinematicsTool, row: &Row, actions: &mut Vec<Action>) {
    theme::section(ui, format!("{} ({})", row.name, row.kind));
    for (i, e) in row.timeline.events.iter().enumerate() {
        let on = e.tick == tool.playhead;
        let took = e
            .ticks
            .map_or(String::new(), |t| format!("  over {}", clock(t)));
        let label = format!(
            "{}{}  {:<9} ({} {}){took}##cine-event-{i}",
            if e.after_open { ">= " } else { "" },
            clock(e.tick),
            e.track.name(),
            e.call,
            e.args.join(" "),
        );
        if ui.selectable_config(label).selected(on).build() {
            actions.push(Action::Cinematic(CinematicAction::Scrub(e.tick)));
        }
    }
    if !row.flags.is_empty() {
        ui.text_disabled(format!("Cutscene flags: {}", row.flags.join(", ")));
    }
}

/// The picked camera point's fields. The viewport's gizmo moves and turns
/// the same point.
fn point(ui: &Ui, tool: &CinematicsTool, actions: &mut Vec<Action>) {
    let Some((index, p)) = tool
        .point
        .and_then(|i| Some((i, tool.level()?.points.get(i)?)))
    else {
        return;
    };
    theme::section(ui, format!("Camera point {}", p.name));
    let mut position = p.position;
    let mut degrees = p.orientation.map(f32::to_degrees);
    let axes = |label: &str, values: &mut [f32; 3], names: [&str; 3], speed: f32| {
        ui.align_text_to_frame_padding();
        ui.text_disabled(label);
        let x = ui.cursor_pos()[0] + 68.0;
        ui.same_line_with_pos(x);
        let each = ((ui.content_region_avail()[0] - 12.0) / 3.0).max(1.0);
        let mut changed = false;
        for (i, (name, value)) in names.into_iter().zip(values.iter_mut()).enumerate() {
            if i > 0 { ui.same_line_with_spacing(0.0, 6.0); }
            ui.align_text_to_frame_padding();
            ui.text_disabled(name);
            ui.same_line_with_spacing(0.0, 2.0);
            let width = (each - ui.calc_text_size(name)[0] - 2.0).max(1.0);
            changed |= theme::number_f32(ui, &format!("##cine-{label}-{i}"), value, width, speed, 2);
        }
        changed && values.iter().all(|v| v.is_finite())
    };
    let moved = axes("Position", &mut position, ["X", "Y", "Z"], 0.05);
    let turned = axes("Rotation °", &mut degrees, ["Y", "P", "R"], 1.0);
    if moved || turned {
        actions.push(Action::Cinematic(CinematicAction::PointSet {
            index,
            position: moved.then_some(position),
            orientation: turned.then(|| degrees.map(f32::to_radians)),
        }));
    }
    ui.text_disabled(
        "A camera point has no field of view: the script's camera_set_field_of_view sets it.",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeline() -> Timeline {
        let source = "(script static void intro\n  (cinematic_start)\n  (camera_set cam_a 0)\n  (sleep 30)\n  \
                      (camera_set cam_b 60)\n  (sleep 90))";
        hs::cinematic::timeline(source, "intro", &|_| false).unwrap()
    }

    #[test]
    fn each_call_is_a_bar_on_its_tracks_row() {
        let t = timeline();
        assert_eq!(tracks(&t), [Track::Control, Track::Camera]);
        let b = bars(&t);
        let rows: Vec<_> = b
            .iter()
            .map(|b| (b.row, b.label.as_str(), b.start, b.end))
            .collect();
        assert_eq!(
            rows,
            [
                (0, "cinematic_start", 0.0, 0.0),
                (1, "camera_set cam_a", 0.0, 0.0),
                (1, "camera_set cam_b", 0.25, 0.75),
            ]
        );
        assert!(b.iter().all(|b| !b.open));
        // An empty timeline draws nothing and divides by nothing.
        assert!(bars(&Timeline::default()).is_empty());
        assert!(tracks(&Timeline::default()).is_empty());
    }

    #[test]
    fn a_dragged_shot_edge_reads_as_the_shots_new_length() {
        // A 120-tick strip 240 wide: 2 points a tick.
        assert_eq!(drag_ticks(120.0, 240.0, 120, 30), 30);
        assert_eq!(drag_ticks(240.0, 240.0, 120, 30), 90);
        // Past the end lengthens the last shot; before its start is 0.
        assert_eq!(drag_ticks(300.0, 240.0, 120, 30), 120);
        assert_eq!(drag_ticks(20.0, 240.0, 120, 30), 0);
        assert_eq!(drag_ticks(f32::NAN, 240.0, 120, 30), 0);
        assert_eq!(drag_ticks(10.0, 0.0, 120, 0), 0);
    }

    #[test]
    fn a_click_reads_as_the_tick_under_it() {
        assert_eq!(tick_at(0.0, 200.0, 120), 0);
        assert_eq!(tick_at(100.0, 200.0, 120), 60);
        assert_eq!(tick_at(200.0, 200.0, 120), 120);
        // Outside the bar holds at its ends.
        assert_eq!(tick_at(-50.0, 200.0, 120), 0);
        assert_eq!(tick_at(900.0, 200.0, 120), 120);
        assert_eq!(tick_at(10.0, 0.0, 120), 0);
        assert_eq!(tick_at(f32::NAN, 200.0, 120), 0);
        assert_eq!(clock(75), "2.50 s (75)");
    }
}
