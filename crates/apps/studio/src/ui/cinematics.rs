//! The Cinematics panel in the bottom dock (docs/apps/studio/cinematics.md,
//! slices 1 and 2): the open map's cutscenes, the shown one's timeline
//! with a playhead, play and stop in the paired game, and the camera
//! points' fields. [`bars`] and [`tick_at`] place the timeline from the
//! document alone, so tests read them without a window.
//!
//! When the shown cutscene reads as a set piece, the timeline is
//! [`super::cinematic_timeline`]'s tracks; else the plain one here. Under
//! it, the set piece's verbs (docs/apps/studio/cinematics.md, "Set
//! pieces"): **Add shot**, undo, and its actors and lines in words.
//! [`drag_ticks`] is the plain strip's shot-edge drag.
//!
//! [`document`] is the same cutscene as a full page (docs/apps/studio/cinematics.md,
//! "The document"): [`regions`] lays the outline, the game view, the
//! inspector, the transport and a full-width timeline out of one
//! rectangle, so tests read the layout without a window.
use dear_imgui_rs::{ChildFlags, Condition, Key, MouseButton, StyleVar, Ui, WindowFlags, WindowHoveredFlags};
use hs::cinematic::{TICKS_PER_SECOND, Timeline, Track};
use hs::recording_curves::{Interp, Key as CKey};

use crate::app::cinematics::curves_edit as edit;
use crate::app::cinematics::set_piece::SetPiece;
use crate::app::cinematics::set_piece::Shot;
use crate::app::cinematics::set_piece::edit::CutStyle;
use crate::app::cinematics::timeline::{self as tl, Item, Kind as LaneKind, Target, Track as Lane};
use crate::app::cinematics::{CinematicAction, CinematicsTool, NONE, Row};
use crate::app::{Action, App};
use crate::app::panel_state::Panel;
use crate::ui::states;
use super::{cinematic_curves as curves_ui, controls};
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
            theme::section(ui, "Timeline");
            if !super::cinematic_timeline::draw(ui, app, actions) {
                timeline(ui, tool, row, actions);
            }
            set_piece(ui, tool, actions);
            events(ui, tool, row, actions);
        }
        theme::section(ui, "Camera points");
        camera_points(ui, tool, actions);
        point(ui, tool, actions);
    });
    request
}

fn camera_points(ui: &Ui, tool: &CinematicsTool, actions: &mut Vec<Action>) {
    match tool.level.as_ref() {
        Some(Ok(level)) if level.points.is_empty() => {
            states::empty(ui, "This scenario has no camera points")
        }
        Some(Ok(level)) => {
            for (i, p) in level.points.iter().enumerate() {
                let on = tool.point == Some(i);
                let mark = if level.edited(i) { " *" } else { "" };
                let label = format!("{}{mark}##cine-point-{i}", p.name);
                if controls::list_row(ui, &label, on) {
                    actions.push(Action::Cinematic(CinematicAction::SelectPoint(
                        (!on).then_some(i),
                    )));
                }
            }
        }
        Some(Err(why)) => states::failed(ui, "The camera points could not be read", why),
        None => {}
    }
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
    if super::controls::action_off(ui, "Play in game", "cine-play", play_off)
        && let Some(r) = row
    {
        actions.push(Action::Cinematic(CinematicAction::Play(r.name.clone())));
    }
    let mut request = None;
    if !paired {
        controls::same_line_if_fits(ui, "Start game");
        if super::controls::action(ui, "Start game", "cine-start") {
            request = Some(GameRequest::Start);
        }
    }
    controls::same_line_if_fits(ui, "Stop scene");
    if super::controls::action_off(ui, "Stop scene", "cine-stop", (!paired).then_some("No game is connected")) {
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
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{}##cine-undo", icon::UNDO)) {
        actions.push(Action::Cinematic(CinematicAction::Step { redo: false }));
    }
    ui.set_item_tooltip("Undo the last camera point edit");
    disabled.end();
    ui.same_line();
    let disabled = ui.begin_disabled_with_cond(!level.is_some_and(|l| l.can_redo()));
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{}##cine-redo", icon::REDO)) {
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
            Err(line) => crate::ui::message::line(ui, "cinematics-1", &line, theme::ERROR),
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
        if ui.is_item_deactivated_after_edit() {
            actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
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
    if ui.is_item_deactivated() {
        actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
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

/// The set piece's verbs (**Add shot** after the playhead's shot, undo)
/// and its actors and lines in words.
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

// ---------------------------------------------------------------------
// The document (docs/apps/studio/cinematics.md, "The document"): the
// whole cutscene as one page laid out in a rectangle the caller gives.

/// The gap between the document's columns.
const GAP: f32 = 4.0;
/// A dense row of the outline and the inspector.
const DENSE: f32 = 22.0;
/// The transport strip's height.
const BAR_H: f32 = 34.0;
/// The inspector's label column.
const LABEL_W: f32 = 96.0;
/// The timeline canvas's track headers and its right margin.
const CANVAS_MARGIN: f32 = 136.0;
/// The document's widths under which the inspector, then the outline, are
/// not drawn.
const INSPECTOR_MIN_W: f32 = 760.0;
const OUTLINE_MIN_W: f32 = 520.0;

/// Whether a region has room to draw anything: a zero-size child would
/// take the room that is left and cover the panes below it.
pub fn has_room(region: [f32; 4]) -> bool {
    region.iter().all(|v| v.is_finite()) && region[2] >= 1.0 && region[3] >= 1.0
}

/// How much of the transport strip fits at `width`: 0 everything, 1 the
/// zoom and snap controls go to the View menu, 2 the game's verbs and the
/// readout go too, 3 only Start and Preview stay on the strip.
pub fn transport_tier(width: f32) -> u8 {
    match width {
        w if w >= 900.0 => 0,
        w if w >= 700.0 => 1,
        w if w >= 520.0 => 2,
        _ => 3,
    }
}

/// Where each part of the document is, as `[x, y, w, h]` screen points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Regions {
    /// Scenes and their shots, and the helper scripts.
    pub outline: [f32; 4],
    /// The room the game picture's 16:9 frame is fitted in.
    pub centre: [f32; 4],
    /// The game picture's frame, as handed to the caller's `stage`.
    pub stage: [f32; 4],
    /// The key inspector.
    pub inspector: [f32; 4],
    /// Play, step, loop, snap, zoom and the game's verbs: full width.
    pub transport: [f32; 4],
    /// The tracks: full width.
    pub timeline: [f32; 4],
}

/// The largest 16:9 frame inside `region`, centred in it.
pub fn fit_16_9([x, y, w, h]: [f32; 4]) -> [f32; 4] {
    let (w, h) = (w.max(0.0), h.max(0.0));
    let fw = w.min(h * 16.0 / 9.0);
    let fh = fw * 9.0 / 16.0;
    [x + (w - fw) * 0.5, y + (h - fh) * 0.5, fw, fh]
}

/// The document's parts inside `rect`: the outline and the inspector are
/// columns either side of the game view, the transport and the timeline
/// run the full width under them.
pub fn regions(rect: [f32; 4]) -> Regions {
    let [x, y, w, h] = rect.map(|v| if v.is_finite() { v } else { 0.0 });
    let (w, h) = (w.max(0.0), h.max(0.0));
    // Below the breakpoints a side pane gives its room to the game view:
    // the inspector first, then the outline.
    let outline_w = if w < OUTLINE_MIN_W { 0.0 } else { (w * 0.17).clamp(150.0, 240.0).min(w / 3.0) };
    let inspector_w = if w < INSPECTOR_MIN_W { 0.0 } else { (w * 0.22).clamp(220.0, 320.0).min(w / 3.0) };
    let timeline_h = (h * 0.44).clamp(200.0, 460.0).min(h * 0.6);
    let bar_h = BAR_H.min((h - timeline_h).max(0.0));
    let top_h = (h - timeline_h - bar_h).max(0.0);
    let centre_w = (w - outline_w - inspector_w - 2.0 * GAP).max(0.0);
    let centre = [x + outline_w + GAP, y, centre_w, top_h];
    Regions {
        outline: [x, y, outline_w, top_h],
        centre,
        stage: fit_16_9(centre),
        inspector: [x + w - inspector_w, y, inspector_w, top_h],
        transport: [x, y + top_h, w, bar_h],
        timeline: [x, y + top_h + bar_h, w, timeline_h],
    }
}

/// Whether `row` is a helper script rather than a scene: it takes no
/// camera, is a stub or a command, or closes a segment
/// (`..._end_segment`). Helpers are listed apart in the outline.
pub fn is_helper(row: &Row) -> bool {
    !tracks(&row.timeline).contains(&Track::Camera)
        || matches!(row.kind.as_str(), "stub" | "command")
        || row.name.to_ascii_lowercase().contains("end_segment")
}

/// Whether script call `call` changes the light: the sun, the cinematic
/// lights, the lightmap, fog, sky, atmosphere or ambient.
pub fn lighting_call(call: &str) -> bool {
    // Whole words of the call's name: `sun_set_azimuth` is the sun's,
    // `sunset_cleanup` is not.
    call.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| matches!(w, "lighting" | "lightmap" | "light" | "lights" | "sun" | "fog" | "atmosphere" | "ambient" | "sky"))
}

/// The set piece's tracks regrouped for the document: the lighting
/// calls leave Calls for a **Lighting** track after Sound (always there;
/// `Lighting (none)` and empty when the script has none), and calls to
/// other scripts move to a **Helpers** track at the end.
pub fn document_tracks(tracks: Vec<Lane>) -> Vec<Lane> {
    let mut lighting = Vec::new();
    let mut helpers = Vec::new();
    let mut out: Vec<Lane> = tracks
        .into_iter()
        .map(|mut t| {
            if t.kind == LaneKind::Calls && t.name == "Calls" {
                let mut rest = Vec::new();
                for item in std::mem::take(&mut t.items) {
                    // What the script says it is comes first: a helper named
                    // `sunset_cleanup` is a helper, whatever its name holds.
                    if item.what == "script" {
                        helpers.push(item);
                    } else if lighting_call(&item.label) {
                        lighting.push(item);
                    } else {
                        rest.push(item);
                    }
                }
                t.items = rest;
            }
            t
        })
        .collect();
    let name = if lighting.is_empty() { "Lighting (none)" } else { "Lighting" };
    let at = out.iter().position(|t| t.kind == LaneKind::Sound).map_or(out.len(), |i| i + 1);
    out.insert(at, Lane { kind: LaneKind::Calls, name: name.into(), actor: None, items: lighting });
    if !helpers.is_empty() {
        out.push(Lane { kind: LaneKind::Calls, name: "Helpers".into(), actor: None, items: helpers });
    }
    out
}

/// How a tick is known: scripted, or inferred after an untimed wait.
pub fn timing(open: bool) -> String {
    if open {
        "inferred (a lower bound: an untimed wait or a branch comes before it)".into()
    } else {
        "scripted".into()
    }
}

/// The inspector's rows for one thing: a title, and label and value
/// pairs aligned in two columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub title: String,
    pub rows: Vec<(&'static str, String)>,
}

impl Facts {
    /// The value on row `label`.
    pub fn get(&self, label: &str) -> Option<&str> {
        self.rows.iter().find(|(l, _)| *l == label).map(|(_, v)| v.as_str())
    }
}

/// A shot's properties.
pub fn shot_facts(shot: &Shot) -> Facts {
    Facts {
        title: format!("Shot {}", shot.index),
        rows: vec![
            ("Call", shot.call.clone()),
            ("Camera point", shot.points.first().cloned().unwrap_or_else(|| "-".into())),
            ("Start", clock(shot.start)),
            ("Length", clock(shot.ticks)),
            ("Cut style", CutStyle::of(shot).name().to_owned()),
            ("Travel", shot.travel.map_or_else(|| "(not a number)".to_owned(), clock)),
            ("Timing", timing(shot.open)),
        ],
    }
}

/// A timeline item's properties; `seekable` is whether this cue's recording
/// is one the map holds and whose stream reads.
pub fn item_facts(track: &Lane, item: &Item, seekable: bool) -> Facts {
    let mut rows = vec![
        ("Track", track.name.clone()),
        ("Kind", item.what.to_owned()),
        ("Tick", clock(item.start)),
    ];
    if item.end > item.start {
        rows.push(("Length", clock(item.end - item.start)));
    }
    rows.push(("Timing", timing(item.open)));
    if item.what == "recording" {
        let text = if seekable {
            "readable: its channels edit as curves"
        } else {
            "not read: the map does not hold it, or its stream does not decode"
        };
        rows.push(("Recording", text.to_owned()));
    }
    let edit_text = if item.movable { "drag, or nudge the tick" } else { "in the script" };
    rows.push(("Edit", edit_text.to_owned()));
    rows.push(("Source", super::cinematic_timeline::tip(&item.detail)));
    Facts { title: item.label.clone(), rows }
}

/// An actor's properties.
pub fn actor_facts(track: &Lane, seekable: bool) -> Facts {
    let (kind, possessable) = track.actor.unwrap_or(("object", false));
    Facts {
        title: format!("Actor {}", track.name),
        rows: vec![
            ("Kind", kind.to_owned()),
            ("Cues", track.items.len().to_string()),
            ("Possess", (if possessable { "yes" } else { "no" }).to_owned()),
            ("Recording", (if seekable { "readable" } else { "none read" }).to_owned()),
        ],
    }
}

/// A channel key's properties: `count` keys are picked, this is the first.
pub fn key_facts(recording: &str, channel: &str, key: &CKey, count: usize) -> Facts {
    let interp = match key.interp {
        Interp::Step => "Step (held to the next key)",
        Interp::Linear => "Linear",
        Interp::Smooth => "Smooth (smoothstep)",
    };
    let mut rows = vec![
        ("Tick", clock(key.tick)),
        ("Value", format!("{:.3}", key.value)),
        ("Interpolation", interp.to_owned()),
    ];
    if count > 1 {
        rows.push(("Picked", format!("{count} keys")));
    }
    rows.push(("Recording", format!("readable: {recording}")));
    Facts { title: format!("Key {channel}"), rows }
}

/// The picked timeline item's properties.
pub fn selected(app: &App, tracks: &[Lane]) -> Option<Facts> {
    let target = app.cinematics.picked.as_ref()?;
    match target {
        Target::Shot(i, _) => Some(shot_facts(app.cinematics.piece()?.shots.get(*i)?)),
        Target::Actor(name) => {
            let t = tracks.iter().find(|t| t.kind == LaneKind::Actor && t.name.eq_ignore_ascii_case(name))?;
            let mut f = actor_facts(t, curves_ui::seekable(app, t));
            f.rows.push(seek_row(app));
            Some(f)
        }
        _ => {
            let (t, item) = tracks.iter().find_map(|t| t.items.iter().find(|i| &i.target == target).map(|i| (t, i)))?;
            let mut f = item_facts(t, item, curves_ui::item_readable(app, item));
            if item.what == "recording" {
                f.rows.push(seek_row(app));
            }
            Some(f)
        }
    }
}

/// Whether the playhead can seek the game now, and if not why: a stream
/// that reads is not a game that can follow.
fn seek_row(app: &App) -> (&'static str, String) {
    match app.cinematic_seek_gate() {
        Ok(_) => ("In-game seek", "available".to_owned()),
        Err(why) => ("In-game seek", format!("not now: {why}")),
    }
}

/// One frame of the cutscene document in a pinned window at `rect`.
///
/// `stage` is called once with the screen rectangle for the game
/// picture (16:9, in the room between the outline and the inspector);
/// the caller draws the picture there. Returns the request the Game
/// controls route (Start game).
pub fn document(
    ui: &Ui,
    app: &mut App,
    rect: [f32; 4],
    actions: &mut Vec<Action>,
    stage: &mut dyn FnMut(&Ui, &mut App, [f32; 4]),
) -> Option<GameRequest> {
    let r = regions(rect);
    app.sync_cinematics();
    let mut request = None;
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS
        | WindowFlags::NO_SCROLL_WITH_MOUSE
        | WindowFlags::NO_BACKGROUND;
    let _padding = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    ui.window("##cine-document")
        .flags(flags)
        .position([rect[0], rect[1]], Condition::Always)
        .size([rect[2], rect[3]], Condition::Always)
        .build(|| {
            paint(ui, &r);
            keys(ui, app, actions);
            if has_room(r.stage) {
                stage(ui, app, r.stage);
            }
            let lanes = app.cinematic_tracks().map(document_tracks);
            let pane = |id: &str, at: [f32; 4], flags: WindowFlags, body: &mut dyn FnMut()| {
                if !has_room(at) {
                    return;
                }
                let pad = if id == "##cine-transport" { [0.0; 2] } else { theme::space().window_padding };
                let _inset = ui.push_style_var(StyleVar::WindowPadding(pad));
                theme::placed_pane(ui, id, [at[0], at[1]], [at[2], at[3]], flags,
                    ChildFlags::ALWAYS_USE_WINDOW_PADDING, body);
            };
            let plain = WindowFlags::empty();
            let fixed = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
            pane("##cine-outline", r.outline, plain, &mut || {
                if theme::fold(ui, "Drafts", app.cinematic_drafts.active.is_some()) {
                    super::cinematic_drafts::draw(ui, app, actions);
                }
                outline(ui, app, actions);
                if theme::fold(ui, "Camera points", false) {
                    camera_points(ui, &app.cinematics, actions);
                }
            });
            pane("##cine-inspector", r.inspector, plain, &mut || {
                inspector(ui, app, lanes.as_deref().unwrap_or(&[]), actions)
            });
            pane("##cine-transport", r.transport, fixed, &mut || {
                request = transport_bar(ui, app, (r.timeline[2] - CANVAS_MARGIN).max(120.0), actions);
            });
            pane("##cine-timeline", r.timeline, plain, &mut || {
                timeline_pane(ui, app, lanes.as_deref(), actions)
            });
        });
    request
}

/// The columns' fills and the game view's backdrop.
fn paint(ui: &Ui, r: &Regions) {
    let dl = ui.get_window_draw_list();
    for (rect, c) in [
        (r.outline, theme::PANEL),
        (r.centre, theme::INPUT),
        (r.inspector, theme::PANEL),
        (r.transport, theme::RAISED),
        (r.timeline, theme::PANEL),
    ] {
        dl.add_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], c).filled(true).build();
    }
}

/// Space plays and pauses, `,` and `.` step a tick, J K L shuttle (J
/// back half a second, K pauses, L plays). Only when the pointer is over
/// the document and no text field, popup, game capture, drag or modifier
/// has the keyboard ([`curves_ui::keyboard_is_ours`]); a toggle fires on a
/// press, not a repeat. Delete is the curve editor's, which deletes once
/// and only on a visible selection.
fn keys(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let io = ui.io();
    if !curves_ui::keyboard_is_ours(
        io.want_text_input(),
        ui.is_window_hovered_with_flags(WindowHoveredFlags::CHILD_WINDOWS),
        app.pairing.input.captured(),
        ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP),
        ui.is_any_item_active(),
        io.key_ctrl() || io.key_alt() || io.key_super() || io.key_shift(),
    ) {
        return;
    }
    let tool = &app.cinematics;
    let Some(row) = tool.row() else {
        return;
    };
    let (ticks, at, playing) = (row.timeline.ticks, tool.playhead, tool.preview.is_some());
    let half = TICKS_PER_SECOND / 2;
    let once = |key| ui.is_key_pressed_with_repeat(key, false);
    if once(Key::Space) {
        actions.push(Action::Cinematic(CinematicAction::Preview(!playing)));
    }
    if ui.is_key_pressed(Key::Comma) {
        step_to(actions, playing, at.saturating_sub(1), ticks);
    }
    if ui.is_key_pressed(Key::Period) {
        step_to(actions, playing, at.saturating_add(1), ticks);
    }
    if ui.is_key_pressed(Key::J) {
        step_to(actions, playing, at.saturating_sub(half), ticks);
    }
    if once(Key::K) && playing {
        actions.push(Action::Cinematic(CinematicAction::Preview(false)));
    }
    if once(Key::L) && !playing {
        actions.push(Action::Cinematic(CinematicAction::Preview(true)));
    }
}

/// Pause, put the playhead at `to` (not past `ticks`) and land the game.
fn step_to(actions: &mut Vec<Action>, playing: bool, to: u32, ticks: u32) {
    if playing {
        actions.push(Action::Cinematic(CinematicAction::Preview(false)));
    }
    actions.push(Action::Cinematic(CinematicAction::Scrub(to.min(ticks))));
    actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
}

/// One dense row: `DENSE` tall across the pane, a name on the left and a
/// note on the right; whether it was clicked.
#[allow(clippy::too_many_arguments)]
fn line(ui: &Ui, id: &str, label: &str, note: &str, on: bool, dim: bool, indent: f32, tip: &str) -> bool {
    let w = ui.content_region_avail()[0].max(40.0);
    let at = ui.cursor_screen_pos();
    ui.invisible_button(id, [w, DENSE]);
    let clicked = ui.is_item_clicked();
    let hot = ui.is_item_hovered();
    if hot && !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    let dl = ui.get_window_draw_list();
    if on {
        dl.add_rect(at, [at[0] + w, at[1] + DENSE], theme::faded(theme::ACCENT, 0.35)).filled(true).build();
    } else if hot {
        dl.add_rect(at, [at[0] + w, at[1] + DENSE], theme::RAISED).filled(true).build();
    }
    let ty = at[1] + (DENSE - ui.text_line_height()) * 0.5;
    let note_w = ui.calc_text_size(note)[0];
    let name = controls::fit_text(ui, label, (w - indent - note_w - 18.0).max(10.0));
    dl.add_text([at[0] + indent + 8.0, ty], if dim { theme::DIM } else { theme::TEXT }, &name);
    dl.add_text([at[0] + w - note_w - 8.0, ty], theme::FAINT, note);
    clicked
}

/// A scene's length as seconds, with `~` when part of it is inferred.
fn short(row: &Row) -> String {
    let s = row.timeline.ticks as f32 / TICKS_PER_SECOND as f32;
    format!("{}{s:.1}s", if row.timeline.open > 0 { "~" } else { "" })
}

/// The outline: the scenes, the shown scene's shots under it, then the
/// helper scripts.
fn outline(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    if !states::panel(ui, app, Panel::Cinematics) {
        return;
    }
    let rows = match tool.rows.as_ref() {
        None | Some(Err(_)) => return,
        Some(Ok(rows)) if rows.is_empty() => {
            states::empty(ui, NONE);
            return;
        }
        Some(Ok(rows)) => rows,
    };
    let (helpers, scenes): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|r| is_helper(r));
    theme::section(ui, format!("Scenes ({})", scenes.len()));
    for r in scenes {
        let on = tool.selected.as_deref() == Some(r.name.as_str());
        let mark = if tool.pending_of(&r.name).is_some() { " *" } else { "" };
        let tip = format!("{} script, {}", r.kind, clock(r.timeline.ticks));
        let id = format!("##doc-scene-{}", r.name);
        if line(ui, &id, &format!("{}{mark}", r.name), &short(r), on, false, 0.0, &tip) && !on {
            actions.push(Action::Cinematic(CinematicAction::Select(r.name.clone())));
        }
        if on && let Some(piece) = tool.piece() {
            for s in &piece.shots {
                let point = s.points.first().cloned();
                let target = Target::Shot(s.index, point.clone());
                let label = format!("Shot {}  {}", s.index, point.as_deref().unwrap_or(s.call.as_str()));
                let note = format!("{}{}", if s.open { "~" } else { "" }, tl::ruler_label(s.start));
                let tip = if s.open { "Its start is inferred: an untimed wait comes before it" } else { "" };
                let picked = tool.picked.as_ref() == Some(&target);
                let id = format!("##doc-shot-{}-{}", r.name, s.index);
                if line(ui, &id, &label, &note, picked, false, 14.0, tip) {
                    actions.push(Action::Cinematic(CinematicAction::Pick(Some(target))));
                }
            }
        }
    }
    if !helpers.is_empty() {
        theme::section(ui, format!("Helpers ({})", helpers.len()));
        for r in helpers {
            let on = tool.selected.as_deref() == Some(r.name.as_str());
            let tip = format!("{} script: not a scene, it takes no camera", r.kind);
            let id = format!("##doc-helper-{}", r.name);
            if line(ui, &id, &r.name, &short(r), on, true, 0.0, &tip) && !on {
                actions.push(Action::Cinematic(CinematicAction::Select(r.name.clone())));
            }
        }
    }
    for (name, why) in &tool.unread {
        ui.text_colored(theme::WARN, format!("{name}: {why}"));
    }
}

/// Play, step, loop, snap, fit and zoom, the readout, and the game's
/// verbs. `canvas` is the timeline's width, for the zoom. What does not fit
/// the strip ([`transport_tier`]) is in the View menu, with the camera
/// point and shot edit undo.
fn transport_bar(ui: &Ui, app: &App, canvas: f32, actions: &mut Vec<Action>) -> Option<GameRequest> {
    ui.set_cursor_pos([6.0, (BAR_H - theme::CONTROL_H) * 0.5]);
    let tool = &app.cinematics;
    let tier = transport_tier(ui.content_region_avail()[0]);
    let row = tool.row();
    let off = row.is_none().then_some("Pick a scene");
    let (ticks, at, playing) = (row.map_or(0, |r| r.timeline.ticks), tool.playhead, tool.preview.is_some());
    let paired = app.pairing.published.as_ref().is_some_and(|s| s["state"] == "connected");
    let mut request = None;
    if controls::action_off(ui, "Start", "doc-start", off) {
        step_to(actions, playing, 0, ticks);
    }
    ui.same_line();
    if tier <= 2 {
        if controls::action_off(ui, "Step -", "doc-back", off) {
            step_to(actions, playing, at.saturating_sub(1), ticks);
        }
        ui.same_line();
    }
    if controls::action_off(ui, if playing { "Pause" } else { "Preview" }, "doc-play", off) {
        actions.push(Action::Cinematic(CinematicAction::Preview(!playing)));
    }
    if tier <= 2 {
        ui.same_line();
        if controls::action_off(ui, "Step +", "doc-fwd", off) {
            step_to(actions, playing, at.saturating_add(1), ticks);
        }
        ui.same_line();
        if controls::action_off(ui, "End", "doc-end", off) {
            step_to(actions, playing, ticks, ticks);
        }
        ui.same_line();
        let mut looped = tool.loop_play;
        if theme::checkbox(ui, "Loop##doc-loop", &mut looped) {
            actions.push(Action::Cinematic(CinematicAction::Loop(looped)));
        }
    }
    if tier == 0 {
        ui.same_line();
        let mut snap = tool.view.snap;
        if theme::checkbox(ui, "Snap##doc-snap", &mut snap) {
            actions.push(Action::Cinematic(CinematicAction::View(tl::View { snap, ..tool.view })));
        }
        ui.same_line();
        if controls::ghost(ui, "Fit", "doc-fit") {
            actions.push(Action::Cinematic(CinematicAction::View(tl::View { zoom: 0.0, pan: 0.0, ..tool.view })));
        }
        for (text, id, factor) in [("-", "doc-zoom-out", 0.8_f32), ("+", "doc-zoom-in", 1.25)] {
            ui.same_line();
            if controls::ghost(ui, text, id) && tool.view.ready() {
                actions.push(Action::Cinematic(CinematicAction::View(zoomed(tool.view, factor, canvas, ticks))));
            }
        }
    }
    if tier <= 1 {
        ui.same_line();
        ui.text(format!("{} / {}", clock(at), clock(ticks)));
    }
    // The game's verbs, and the view's.
    if tier <= 1 {
        ui.same_line();
        if !paired {
            if controls::action(ui, "Start game", "doc-game-start") {
                request = Some(GameRequest::Start);
            }
        } else if let Some(r) = row
            && controls::action(ui, "Play in game", "doc-game-play")
        {
            actions.push(Action::Cinematic(CinematicAction::Play(r.name.clone())));
        }
        ui.same_line();
        if controls::action_off(ui, "Stop scene", "doc-game-stop", (!paired).then_some("No game is connected")) {
            actions.push(Action::Cinematic(CinematicAction::Stop));
        }
    }
    ui.same_line();
    if let Some(_menu) = controls::menu(ui, "View", "doc-view", "What the game view and the viewport look through, and what the strip has no room for") {
        // What the strip had no room for.
        if tier >= 1 {
            let mut snap = tool.view.snap;
            if ui.menu_item_enabled_selected_no_shortcut("Snap##doc-snap-m", snap, true) {
                snap = !snap;
                actions.push(Action::Cinematic(CinematicAction::View(tl::View { snap, ..tool.view })));
            }
            if ui.menu_item_enabled_selected_no_shortcut("Fit##doc-fit-m", false, true) {
                actions.push(Action::Cinematic(CinematicAction::View(tl::View { zoom: 0.0, pan: 0.0, ..tool.view })));
            }
            for (text, factor) in [("Zoom out##doc-zoom-out-m", 0.8_f32), ("Zoom in##doc-zoom-in-m", 1.25)] {
                if ui.menu_item_enabled_selected_no_shortcut(text, false, tool.view.ready()) {
                    actions.push(Action::Cinematic(CinematicAction::View(zoomed(tool.view, factor, canvas, ticks))));
                }
            }
        }
        if tier >= 2 {
            ui.text_disabled(format!("{} / {}", clock(at), clock(ticks)));
            if !paired {
                if ui.menu_item_enabled_selected_no_shortcut("Start game##doc-game-start-m", false, true) {
                    request = Some(GameRequest::Start);
                }
            } else if let Some(r) = row
                && ui.menu_item_enabled_selected_no_shortcut("Play in game##doc-game-play-m", false, true)
            {
                actions.push(Action::Cinematic(CinematicAction::Play(r.name.clone())));
            }
            if ui.menu_item_enabled_selected_no_shortcut("Stop scene##doc-game-stop-m", false, paired) {
                actions.push(Action::Cinematic(CinematicAction::Stop));
            }
        }
        if tier >= 3 {
            for (text, to) in [
                ("Step back##doc-back-m", at.saturating_sub(1)),
                ("Step forward##doc-fwd-m", at.saturating_add(1)),
                ("End##doc-end-m", ticks),
            ] {
                if ui.menu_item_enabled_selected_no_shortcut(text, false, row.is_some()) {
                    step_to(actions, playing, to, ticks);
                }
            }
            if ui.menu_item_enabled_selected_no_shortcut("Loop##doc-loop-m", tool.loop_play, true) {
                actions.push(Action::Cinematic(CinematicAction::Loop(!tool.loop_play)));
            }
        }
        // The camera point and shot edit undo of the compact panel.
        let level = tool.level();
        if ui.menu_item_enabled_selected_no_shortcut("Undo camera point edit##doc-point-undo", false, level.is_some_and(|l| l.can_undo())) {
            actions.push(Action::Cinematic(CinematicAction::Step { redo: false }));
        }
        if ui.menu_item_enabled_selected_no_shortcut("Redo camera point edit##doc-point-redo", false, level.is_some_and(|l| l.can_redo())) {
            actions.push(Action::Cinematic(CinematicAction::Step { redo: true }));
        }
        if ui.menu_item_enabled_selected_no_shortcut("Undo shot edit##doc-shot-undo", false, !tool.shot_undo.is_empty()) {
            actions.push(Action::Cinematic(CinematicAction::ShotUndo));
        }
        ui.separator();
        let look = tool.look_through;
        if ui.menu_item_enabled_selected_no_shortcut("Look through##doc-look", look, app.cinematic_can_look() || look) {
            actions.push(Action::Cinematic(CinematicAction::LookThrough(!look)));
        }
        if ui.menu_item_enabled_selected_no_shortcut("Follow camera##doc-follow", tool.follow, true) {
            actions.push(Action::Cinematic(CinematicAction::Follow(!tool.follow)));
        }
        if ui.menu_item_enabled_selected_no_shortcut("Camera points in viewport##doc-points", !tool.hide_points, true) {
            actions.push(Action::Cinematic(CinematicAction::ShowPoints(tool.hide_points)));
        }
    }
    request
}

/// `view` zoomed by `factor` about the middle of a canvas `canvas` wide.
fn zoomed(view: tl::View, factor: f32, canvas: f32, ticks: u32) -> tl::View {
    let mut v = view;
    v.zoom_at(factor, canvas * 0.5, ticks, canvas);
    v
}

/// The legend, then the tracks (the document's regrouping of them), or
/// the plain strip when the script does not read as a set piece.
fn timeline_pane(ui: &Ui, app: &App, lanes: Option<&[Lane]>, actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    let Some(row) = tool.row() else {
        states::empty(ui, "Pick a scene in the outline");
        return;
    };
    super::cinematic_timeline::pump(ui, tool, actions);
    if row.timeline.open > 0 {
        ui.text_colored(theme::WARN, "Hatched timings are approximate");
        ui.set_item_tooltip("An untimed wait or branch comes first. The script may take longer.");
    } else {
        ui.text_disabled("Scripted timing");
    }
    if ui.content_region_avail()[0] > 460.0 {
        ui.same_line();
        ui.text_colored(theme::TIMELINE_TEAL, "Teal underline · editable recording");
    }
    match lanes {
        Some(t) => super::cinematic_timeline::canvas(ui, app, t, actions),
        None => timeline(ui, tool, row, actions),
    }
}

/// Dense rows of `facts`: a label column and a value column, 22 points
/// a row; an inferred timing in the warning colour.
fn facts_table(ui: &Ui, f: &Facts) {
    theme::section(ui, &f.title);
    let w = ui.content_region_avail()[0].max(60.0);
    for (label, value) in &f.rows {
        let at = ui.cursor_screen_pos();
        ui.dummy([w, DENSE]);
        let hot = ui.is_item_hovered();
        let dl = ui.get_window_draw_list();
        let ty = at[1] + (DENSE - ui.text_line_height()) * 0.5;
        dl.add_text([at[0] + 8.0, ty], theme::DIM, label);
        let shown = controls::fit_text(ui, value, (w - LABEL_W - 12.0).max(10.0));
        let c = if *label == "Timing" && value.starts_with("inferred") { theme::WARN } else { theme::TEXT };
        dl.add_text([at[0] + LABEL_W, ty], c, &shown);
        dl.add_line([at[0], at[1] + DENSE], [at[0] + w, at[1] + DENSE], theme::RULE).build();
        if hot && shown != *value {
            ui.set_item_tooltip(value);
        }
    }
}

/// The picked key, item or shot: its properties, and its verbs.
fn inspector(ui: &Ui, app: &App, lanes: &[Lane], actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    let item = selected(app, lanes);
    let key = curves_ui::selection_visible(app, lanes).then(|| curves_ui::picked_key(app)).flatten();
    if item.is_none() && key.is_none() {
        theme::section(ui, "Selected");
        ui.text_wrapped("Pick a shot, a call or a key on the timeline.");
    }
    if let Some(f) = &item {
        facts_table(ui, f);
    }
    if let Some((recording, channel, k, count)) = &key {
        facts_table(ui, &key_facts(recording, channel, k, *count));
        key_editor(ui, app, actions);
    }
    // The shot's cut style and travel, the call's nudges, the actor's
    // possession and the pinned props: the timeline's own verbs.
    point(ui, tool, actions);
    super::cinematic_timeline::inspector(ui, app, tool, lanes, actions);
    if let Some(row) = tool.row() {
        if theme::fold(ui, "Shots and dialogue", false) {
            set_piece(ui, tool, actions);
        }
        if theme::fold(ui, "Script events", false) {
            events(ui, tool, row, actions);
        }
    }
    match &tool.game {
        Some(Ok(text)) => ui.text_colored(theme::OK, text),
        Some(Err(text)) => ui.text_colored(theme::ERROR, text),
        None => {}
    }
}

/// Nudge, re-interpolate and delete the picked channel keys. A tick
/// nudge is one action that writes the keys and then picks where they went
/// (never before the write, never different keys than were moved).
fn key_editor(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let Some((recording, channel, key, _)) = curves_ui::picked_key(app) else {
        return;
    };
    let Some(e) = curves_ui::load(app, &recording) else {
        return;
    };
    let Some(was) = e.committed.channel(&channel) else {
        return;
    };
    let sel = &app.cinematics.curves.selected;
    let ticks = e.shown.ticks;
    let set = |keys: Vec<CKey>| {
        Action::Cinematic(CinematicAction::CurveSet { recording: recording.clone(), channel: channel.clone(), keys })
    };
    ui.align_text_to_frame_padding();
    ui.text_disabled("  Tick");
    for (i, (text, dt)) in [("-15", -15_i64), ("-1", -1), ("+1", 1), ("+15", 15)].into_iter().enumerate() {
        controls::same_line_with_room(ui, controls::button_width(ui, text));
        if controls::ghost(ui, text, &format!("doc-key-t{i}")) {
            actions.push(Action::Cinematic(CinematicAction::CurveNudge {
                recording: recording.clone(),
                channel: channel.clone(),
                keys: edit::move_keys(&channel, &was.keys, sel, dt, 0.0, ticks),
                picked: edit::moved_ticks(&was.keys, sel, dt, ticks),
            }));
        }
    }
    let step = edit::value_step(&channel);
    ui.align_text_to_frame_padding();
    ui.text_disabled("  Value");
    for (i, dv) in [-step, step].into_iter().enumerate() {
        let text = format!("{dv:+}");
        controls::same_line_with_room(ui, controls::button_width(ui, &text));
        if controls::ghost(ui, &text, &format!("doc-key-v{i}")) {
            actions.push(set(edit::move_keys(&channel, &was.keys, sel, 0, dv, ticks)));
        }
    }
    if edit::interpolates(&channel) {
        let options = ["Step", "Linear", "Smooth"];
        let now = match key.interp {
            Interp::Step => 0,
            Interp::Linear => 1,
            Interp::Smooth => 2,
        };
        ui.text_disabled("  Interpolation");
        ui.same_line();
        if let Some(i) = controls::segmented(ui, &options, "doc-key-interp", now)
            && i != now
        {
            let interp = [Interp::Step, Interp::Linear, Interp::Smooth][i];
            actions.push(set(edit::set_interp(&was.keys, sel, interp)));
        }
    } else {
        ui.text_disabled("  Holds its value (step)");
    }
    if controls::ghost(ui, "Delete key", "doc-key-delete") {
        actions.push(set(edit::delete_keys(&was.keys, sel)));
    }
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

    fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
        inner[0] >= outer[0] - 0.01
            && inner[1] >= outer[1] - 0.01
            && inner[0] + inner[2] <= outer[0] + outer[2] + 0.01
            && inner[1] + inner[3] <= outer[1] + outer[3] + 0.01
    }

    #[test]
    fn the_timeline_spans_the_full_width_and_the_game_view_keeps_16_by_9() {
        for (w, h) in [(1024.0, 700.0), (1440.0, 900.0)] {
            let rect = [10.0, 20.0, w, h];
            let r = regions(rect);
            // Full-width timeline and transport, flush to the bottom.
            assert_eq!([r.timeline[0], r.timeline[2]], [10.0, w]);
            assert_eq!([r.transport[0], r.transport[2]], [10.0, w]);
            assert!((r.timeline[1] + r.timeline[3] - (20.0 + h)).abs() < 0.01);
            assert!((r.transport[1] + r.transport[3] - r.timeline[1]).abs() < 0.01);
            // The columns and the game view sit above the transport, apart.
            for part in [r.outline, r.centre, r.inspector, r.stage] {
                assert!(inside(part, rect));
                assert!(part[1] + part[3] <= r.transport[1] + 0.01);
            }
            assert!(r.outline[0] + r.outline[2] <= r.centre[0]);
            assert!(r.centre[0] + r.centre[2] <= r.inspector[0]);
            assert!(inside(r.stage, r.centre));
            // 16:9, as large as its room allows.
            assert!((r.stage[2] / r.stage[3] - 16.0 / 9.0).abs() < 0.01, "{:?}", r.stage);
            let by_width = (r.stage[2] - r.centre[2]).abs() < 0.01;
            let by_height = (r.stage[3] - r.centre[3]).abs() < 0.01;
            assert!(by_width || by_height);
            // A usable game view, wide timeline, inspector of key rows.
            assert!(r.stage[2] > 500.0 && r.timeline[3] >= 200.0 && r.inspector[2] >= 220.0);
        }
    }

    /// At real window sizes every region stays inside the rect, none of the
    /// transport, timeline, columns and stage overlap, and the side panes
    /// give way (inspector first) instead of squeezing the game view.
    #[test]
    fn the_regions_fit_apart_at_several_window_sizes() {
        let apart = |a: [f32; 4], b: [f32; 4]| {
            a[0] + a[2] <= b[0] + 0.01 || b[0] + b[2] <= a[0] + 0.01 || a[1] + a[3] <= b[1] + 0.01 || b[1] + b[3] <= a[1] + 0.01
        };
        for (w, h) in [(1920.0, 1080.0), (1280.0, 720.0), (800.0, 500.0), (640.0, 400.0), (480.0, 300.0), (300.0, 200.0), (100.0, 50.0)] {
            let rect = [5.0, 7.0, w, h];
            let r = regions(rect);
            let all = [r.outline, r.centre, r.inspector, r.transport, r.timeline];
            for part in all.iter().chain(&[r.stage]) {
                assert!(inside(*part, rect), "{w}x{h}: {part:?}");
            }
            for (i, a) in all.iter().enumerate() {
                for b in &all[i + 1..] {
                    // The centre is the room between the columns, not a pane.
                    if *a != r.centre && *b != r.centre && has_room(*a) && has_room(*b) {
                        assert!(apart(*a, *b), "{w}x{h}: {a:?} {b:?}");
                    }
                }
            }
            assert!(inside(r.stage, r.centre), "{w}x{h}");
            if r.centre[3] >= 1.0 {
                assert_eq!(has_room(r.inspector), w >= INSPECTOR_MIN_W, "{w}x{h}: {:?}", r.inspector);
                assert_eq!(has_room(r.outline), w >= OUTLINE_MIN_W, "{w}x{h}: {:?}", r.outline);
            }
        }
        // No pane without room is drawn: nothing to overlap the lower panes.
        let tiny = regions([0.0, 0.0, 100.0, 50.0]);
        assert!(!has_room(tiny.outline) && !has_room(tiny.inspector) && !has_room(tiny.stage));
        assert!(!has_room([0.0, 0.0, 0.0, 30.0]) && !has_room([0.0, 0.0, f32::NAN, 30.0]));
    }

    #[test]
    fn the_transport_gives_up_controls_to_its_menu_as_it_narrows() {
        assert_eq!(
            [1920.0, 900.0, 899.0, 700.0, 699.0, 520.0, 519.0, 100.0].map(transport_tier),
            [0, 0, 1, 1, 2, 2, 3, 3]
        );
    }

    #[test]
    fn the_layout_survives_a_tiny_or_broken_rect() {
        for rect in [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 100.0, 50.0], [f32::NAN, 0.0, -5.0, f32::INFINITY]] {
            let r = regions(rect);
            for part in [r.outline, r.centre, r.stage, r.inspector, r.transport, r.timeline] {
                assert!(part.iter().all(|v| v.is_finite()), "{rect:?} {part:?}");
                assert!(part[2] >= 0.0 && part[3] >= 0.0, "{rect:?} {part:?}");
            }
        }
        assert_eq!(fit_16_9([0.0, 0.0, 160.0, 900.0]), [0.0, 405.0, 160.0, 90.0]);
        assert_eq!(fit_16_9([0.0, 0.0, 1600.0, 90.0]), [720.0, 0.0, 160.0, 90.0]);
    }

    fn row(name: &str, kind: &str, timeline: Timeline) -> Row {
        Row { name: name.into(), kind: kind.into(), timeline, flags: Vec::new() }
    }

    #[test]
    fn helpers_are_listed_apart_from_scenes() {
        assert!(!is_helper(&row("intro", "static", timeline())));
        // No camera call: a helper.
        assert!(is_helper(&row("c10_cleanup", "static", Timeline::default())));
        // A segment's end is a helper even when it takes the camera.
        assert!(is_helper(&row("c10_end_segment", "static", timeline())));
        assert!(is_helper(&row("c10_stub", "stub", timeline())));
    }

    fn item(what: &'static str, label: &str, start: u32, end: u32, open: bool) -> Item {
        Item {
            start,
            end,
            label: label.into(),
            detail: format!("({label})"),
            what,
            open,
            span: Some((0, 1)),
            movable: !open,
            target: Target::Call((start as usize, end as usize + 1)),
        }
    }

    fn lane(kind: LaneKind, name: &str, items: Vec<Item>) -> Lane {
        Lane { kind, name: name.into(), actor: None, items }
    }

    #[test]
    fn lighting_calls_and_helper_calls_get_tracks_of_their_own() {
        assert!(lighting_call("cinematic_lighting_set_primary_light"));
        assert!(lighting_call("sun_set_azimuth"));
        assert!(lighting_call("fog_set_density"));
        assert!(!lighting_call("camera_set"));
        assert!(!lighting_call("object_create"));
        assert!(!lighting_call("sunset_cleanup"), "words, not substrings");
        let mislabelled = document_tracks(vec![lane(
            LaneKind::Calls,
            "Calls",
            vec![item("script", "sunset_cleanup", 10, 10, false), item("call", "sun_set_azimuth", 20, 20, false)],
        )]);
        let by = |n: &str| mislabelled.iter().find(|t| t.name == n).unwrap();
        assert_eq!(by("Helpers").items[0].label, "sunset_cleanup");
        assert_eq!(by("Lighting").items[0].label, "sun_set_azimuth");
        let tracks = vec![
            lane(LaneKind::Camera, "Camera", vec![]),
            lane(LaneKind::Sound, "Sound", vec![]),
            lane(LaneKind::Points, "Points", vec![]),
            lane(
                LaneKind::Calls,
                "Calls",
                vec![
                    item("call", "cinematic_lighting_set_primary_light", 10, 10, false),
                    item("script", "c10_end_segment", 90, 90, false),
                    item("call", "object_create", 20, 20, false),
                ],
            ),
        ];
        let out = document_tracks(tracks);
        let names: Vec<_> = out.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Camera", "Sound", "Lighting", "Points", "Calls", "Helpers"]);
        let by = |n: &str| out.iter().find(|t| t.name == n).unwrap();
        assert_eq!(by("Lighting").items.len(), 1);
        assert_eq!(by("Calls").items[0].label, "object_create");
        assert_eq!(by("Helpers").items[0].label, "c10_end_segment");
        // No lighting call: the track stays, empty and named so.
        let none = document_tracks(vec![lane(LaneKind::Calls, "Calls", vec![item("call", "object_create", 0, 0, false)])]);
        assert!(none.iter().any(|t| t.name == "Lighting (none)" && t.items.is_empty()));
        assert!(none.iter().all(|t| t.name != "Helpers"));
    }

    #[test]
    fn inferred_timing_is_flagged_and_scripted_timing_is_not() {
        assert!(timing(true).starts_with("inferred"));
        assert_eq!(timing(false), "scripted");
        let t = lane(LaneKind::Calls, "Calls", vec![]);
        let open = item_facts(&t, &item("call", "object_create", 45, 45, true), false);
        assert!(open.get("Timing").is_some_and(|v| v.starts_with("inferred")));
        assert_eq!(open.get("Edit"), Some("in the script"));
        let fixed = item_facts(&t, &item("call", "object_create", 45, 45, false), false);
        assert_eq!(fixed.get("Timing"), Some("scripted"));
        assert_eq!(fixed.get("Tick"), Some("1.50 s (45)"));
    }

    #[test]
    fn a_recording_item_says_whether_it_is_seekable() {
        let t = lane(LaneKind::Actor, "grunt", vec![]);
        let rec = item("recording", "walk", 30, 90, false);
        let yes = item_facts(&t, &rec, true);
        assert!(yes.get("Recording").is_some_and(|v| v.starts_with("readable")));
        assert_eq!(yes.get("Length"), Some("2.00 s (60)"));
        let no = item_facts(&t, &rec, false);
        assert!(no.get("Recording").is_some_and(|v| v.starts_with("not read")));
        assert_eq!(actor_facts(&t, true).get("Recording"), Some("readable"));
    }

    #[test]
    fn the_inspector_shows_the_selected_key() {
        let key = CKey { tick: 45, value: 0.5, interp: Interp::Smooth };
        let f = key_facts("c10_grunt_walk", "throttle_y", &key, 1);
        assert_eq!(f.title, "Key throttle_y");
        assert_eq!(f.get("Tick"), Some("1.50 s (45)"));
        assert_eq!(f.get("Value"), Some("0.500"));
        assert_eq!(f.get("Interpolation"), Some("Smooth (smoothstep)"));
        assert_eq!(f.get("Picked"), None);
        assert!(f.get("Recording").is_some_and(|v| v.contains("c10_grunt_walk")));
        let many = key_facts("r", "c", &CKey { interp: Interp::Step, ..key }, 3);
        assert_eq!(many.get("Picked"), Some("3 keys"));
        assert!(many.get("Interpolation").is_some_and(|v| v.starts_with("Step")));
    }

    #[test]
    fn the_inspector_shows_the_selected_shot() {
        let source = "(script static void intro\n  (begin\n    (cinematic_start)\n    (camera_set cam_a 0)\n    \
                      (sleep 30)\n    (camera_set cam_b 60)\n    (sleep 90)\n    \
                      (if (some_test) (begin (sleep 10)))\n    (camera_set cam_a 0)\n    (sleep 15)\n    \
                      (cinematic_stop)))\n";
        let piece = crate::app::cinematics::set_piece::read(source, "intro", &|_| false).unwrap();
        let f = shot_facts(&piece.shots[1]);
        assert_eq!(f.title, "Shot 1");
        assert_eq!(f.get("Camera point"), Some("cam_b"));
        assert_eq!(f.get("Start"), Some("1.00 s (30)"));
        assert_eq!(f.get("Length"), Some("3.00 s (90)"));
        assert_eq!(f.get("Travel"), Some("2.00 s (60)"));
        assert_eq!(f.get("Cut style"), Some("ease"));
        assert_eq!(f.get("Timing"), Some("scripted"));
        // After the branch a shot's start is inferred.
        let late = shot_facts(&piece.shots[2]);
        assert!(late.get("Timing").is_some_and(|v| v.starts_with("inferred")));
    }
}
