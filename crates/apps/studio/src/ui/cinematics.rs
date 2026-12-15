//! The Cinematics page (docs/apps/studio/cinematics.md, "The document"):
//! the open map's cutscenes in the outline, the game view, the inspector,
//! the transport and a full-width timeline. [`document`] is the only UI
//! the panel has: the dock's Cinematics tool and a `cine:` address on the
//! bench open this page. [`regions`] lays it out of one rectangle, so
//! tests read the layout without a window.
//!
//! When the shown cutscene reads as a set piece, the timeline is
//! [`super::cinematic_timeline`]'s tracks; else the plain strip here,
//! placed by [`bars`] and [`tick_at`] from the document alone. In the
//! inspector, the set piece's verbs (docs/apps/studio/cinematics.md, "Set
//! pieces"): **Add shot**, undo, and its actors and lines in words.
//! [`drag_ticks`] is the plain strip's shot-edge drag.
use dear_imgui_rs::{ChildFlags, Condition, Key, MouseButton, StyleVar, Ui, WindowFlags, WindowHoveredFlags};
use hs::cinematic::{TICKS_PER_SECOND, Timeline, Track};
use hs::recording_curves::{Interp, Key as CKey};

use crate::app::cinematics::curves_edit as edit;
use crate::app::cinematics::set_piece::SetPiece;
use crate::app::cinematics::set_piece::Shot;
use crate::app::cinematics::set_piece::edit::CutStyle;
use crate::app::cinematics::timeline::{self as tl, Item, Kind as LaneKind, Target, Track as Lane};
use crate::app::cinematics::words;
use crate::app::cinematics::{CinematicAction, CinematicsTool, NONE, Row};
use crate::app::{Action, App};
use crate::app::panel_state::Panel;
use crate::ui::states;
use super::cinematic_timeline as tracks_ui;
use super::controls::{Mark, ToolItem};
use super::{cinematic_curves as curves_ui, controls};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, icon};

/// Why a cutscene command is off: none is shown.
const NO_CUTSCENE: &str = "Pick a cutscene first";
/// Why a zoom is off: the timeline has not been fitted to its width yet.
const NOT_FITTED: &str = "The timeline has not been laid out yet";

/// A package cinematic's form, lists and World menu.
#[path = "cinematic_authored.rs"]
pub mod authored;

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

/// Whether `name` matches the outline's search (`filter` in lower case;
/// empty matches everything).
pub fn matches(name: &str, filter: &str) -> bool {
    filter.is_empty() || name.to_ascii_lowercase().contains(filter)
}

/// The outline's camera points matching `filter`; a click picks one for
/// the inspector and the viewport's gizmo, a second click lets it go.
fn camera_points(ui: &Ui, tool: &CinematicsTool, filter: &str, actions: &mut Vec<Action>) {
    match tool.level.as_ref() {
        Some(Ok(level)) => {
            let shown: Vec<(usize, &str)> = level
                .points
                .iter()
                .enumerate()
                .filter(|(_, p)| matches(&p.name, filter))
                .map(|(i, p)| (i, p.name.as_str()))
                .collect();
            if shown.is_empty() {
                return;
            }
            // Open while a search narrows it, else as the author left it.
            if !theme::fold_count(ui, "Camera points##cine-points", shown.len(), !filter.is_empty()) {
                return;
            }
            for (i, name) in shown {
                let on = tool.point == Some(i);
                let note = if level.edited(i) { "edited" } else { "" };
                if line(ui, &format!("##cine-point-{i}"), name, note, on, false, 0.0, "") {
                    actions.push(Action::Cinematic(CinematicAction::SelectPoint((!on).then_some(i))));
                }
            }
        }
        Some(Err(why)) => states::failed(ui, "The camera points could not be read", why),
        None => {}
    }
}

/// The tracks, their bars and the playhead; a click or a drag scrubs.
fn timeline(ui: &Ui, tool: &CinematicsTool, row: &Row, actions: &mut Vec<Action>) {
    let rows = tracks(&row.timeline);
    if rows.is_empty() {
        // Nothing drawn, so the cursor stays put (a move with no item
        // after it trips Dear ImGui's boundary assert).
        return;
    }
    ui.set_cursor_pos(theme::space().window_padding);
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
            controls::note(ui, &format!("The set piece does not read: {why}"), Some(theme::WARN));
            return;
        }
    };
    if let Some(p) = tool.pending_of(&piece.name) {
        controls::note(
            ui,
            &format!(
                "Draft: the recompile failed ({}). The timeline shows the draft; the map keeps its own source until it compiles, and leaving the map lists the draft as unsaved.",
                p.why
            ),
            Some(theme::WARN),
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
                if theme::MenuEntry::new(&format!("{p}##cine-add-{p}")).icon(icon::CROSSHAIR).show(ui) {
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
    // The cinematic's one Undo: the newest edit, a point, a shot or a
    // curve's keys, as Cmd-Z takes it.
    if super::controls::action_off(
        ui,
        "Undo",
        "cine-undo",
        (!tool.history.can().0).then_some("No edit of this cinematic to undo"),
    ) {
        actions.push(Action::Cinematic(CinematicAction::Undo { redo: false }));
    }

    // The actors as rows: the name, a chip for what it is shown as, and
    // what it plays by its short name; the full paths are the tooltip.
    for (i, a) in piece.actors.iter().enumerate() {
        let sources: Vec<&str> = a.cues.iter().filter_map(|c| c.source.as_deref()).collect();
        let mut shown: Vec<String> = Vec::new();
        for s in &sources {
            let short = words::short_source(s);
            if !shown.contains(&short) {
                shown.push(short);
            }
        }
        let kind = a.kind.name();
        let mut chips = vec![(kind, tracks_ui::badge(kind).1)];
        if a.placed.is_some() {
            chips.push(("placed", theme::DIM));
        }
        let mut tip = format!("{} \u{b7} {kind}, from the script (schematic){}", a.name, if a.placed.is_some() { "; placed in the scenario" } else { "" });
        for s in &sources {
            tip.push('\n');
            tip.push_str(s);
        }
        piece_row(ui, &format!("##cine-piece-actor-{i}"), "", &a.name, &chips, &shown.join(", "), &tip);
    }
    for (i, l) in piece.lines.iter().enumerate() {
        // The call in words, from its arguments when the set piece has them.
        let said = match piece.calls.iter().find(|c| c.span == l.span) {
            Some(c) => words::call_words(&c.call, &c.args, c.ticks),
            None => format!("{} {}", l.call, l.text.as_deref().or(l.sound.as_deref()).map(words::tag_leaf).unwrap_or("")),
        };
        let when = format!("{}{}", if l.after_open { "\u{2265}" } else { "" }, tl::timecode(l.tick));
        let tip = l.sound.as_deref().or(l.text.as_deref()).map_or_else(|| said.clone(), |s| format!("{said}\n{s}"));
        piece_row(ui, &format!("##cine-piece-line-{i}"), &when, &said, &[], "", &tip);
    }
}

/// One row of the set piece: a time (or nothing), a name, chips, then a
/// detail in the faint ink, cut to the row with `…`; the whole of it in
/// the tooltip. `DENSE` tall across the pane.
fn piece_row(ui: &Ui, id: &str, time: &str, name: &str, chips: &[(&str, [f32; 4])], detail: &str, tip: &str) {
    let w = ui.content_region_avail()[0].max(60.0);
    let at = ui.cursor_screen_pos();
    ui.invisible_button(id, [w, DENSE]);
    let hot = ui.is_item_hovered();
    if hot && !tip.is_empty() {
        ui.set_item_tooltip(tracks_ui::tip(tip));
    }
    let ty = at[1] + (DENSE - ui.text_line_height()) * 0.5;
    let right = at[0] + w - 4.0;
    {
        let dl = ui.get_window_draw_list();
        if hot {
            dl.add_rect(at, [at[0] + w, at[1] + DENSE], theme::RAISED).filled(true).build();
        }
        let mut x = at[0] + 4.0;
        if !time.is_empty() {
            dl.add_text([x, ty], theme::FAINT, time);
            x += TIME_W - 4.0;
        }
        let name = controls::fit_text(ui, name, (right - x).max(10.0));
        dl.add_text([x, ty], theme::TEXT, &name);
        x += ui.calc_text_size(&name)[0] + 8.0;
        drop(dl);
        let py = at[1] + ((DENSE - theme::pill_h()) * 0.5).round();
        for (text, colour) in chips {
            let pw = theme::caption_width(ui, text) + 2.0 * theme::BADGE_PAD;
            if x + pw > right {
                break;
            }
            x += theme::pill_at(ui, [x, py], *colour, text) + 6.0;
        }
        if !detail.is_empty() && right - x > 24.0 {
            let shown = controls::fit_text(ui, detail, right - x);
            ui.get_window_draw_list().add_text([x, ty], theme::FAINT, &shown);
        }
    }
}

/// Names as chips after a label, wrapping to the next line when one does
/// not fit: the cutscene flags a scene names.
fn chip_flow(ui: &Ui, label: &str, items: &[String]) {
    ui.align_text_to_frame_padding();
    ui.text_colored(theme::DIM, label);
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    for item in items {
        let w = theme::caption_width(ui, item) + 2.0 * theme::BADGE_PAD;
        ui.same_line();
        if ui.cursor_screen_pos()[0] + w > right {
            ui.new_line();
        }
        theme::badge(ui, theme::TEXT, item);
        if ui.is_item_hovered() {
            ui.set_item_tooltip(format!("Cutscene flag {item}: a camera or an actor's animation is put at it"));
        }
    }
}

/// The time column of the script events.
const TIME_W: f32 = 64.0;

/// Each call in order, as a row in words: its time (`≥` and amber when it
/// is a lower bound) and what it does (`words::call_words`), the raw call
/// its tooltip. A click puts the playhead on it.
fn events(ui: &Ui, tool: &CinematicsTool, row: &Row, actions: &mut Vec<Action>) {
    let w = ui.content_region_avail()[0].max(60.0);
    for (i, e) in row.timeline.events.iter().enumerate() {
        let at = ui.cursor_screen_pos();
        ui.invisible_button(format!("##cine-event-{i}"), [w, DENSE]);
        let hot = ui.is_item_hovered();
        if ui.is_item_clicked() {
            actions.push(Action::Cinematic(CinematicAction::Scrub(e.tick)));
            actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
        }
        let said = words::call_words(&e.call, &e.args, e.ticks);
        if hot {
            let raw = words::unescape(&format!("({} {})", e.call, e.args.join(" ")));
            let when = if e.after_open { "at least at " } else { "at " };
            ui.set_item_tooltip(tracks_ui::tip(&format!("{raw} \u{b7} {when}{}", clock(e.tick))));
        }
        let dl = ui.get_window_draw_list();
        if e.tick == tool.playhead {
            dl.add_rect(at, [at[0] + w, at[1] + DENSE], theme::faded(theme::ACCENT, 0.25)).filled(true).build();
        } else if hot {
            dl.add_rect(at, [at[0] + w, at[1] + DENSE], theme::RAISED).filled(true).build();
        }
        let ty = at[1] + (DENSE - ui.text_line_height()) * 0.5;
        let time = format!("{}{}", if e.after_open { "\u{2265}" } else { "" }, tl::timecode(e.tick));
        let tc = if e.after_open { theme::WARN } else { theme::FAINT };
        dl.add_text([at[0] + 4.0, ty], tc, &time);
        let shown = controls::fit_text(ui, &said, (w - TIME_W - 8.0).max(10.0));
        dl.add_text([at[0] + TIME_W, ty], theme::TEXT, &shown);
    }
    if !row.flags.is_empty() {
        chip_flow(ui, "Cutscene flags", &row.flags);
    }
}

/// What the game said last: a line in green, or a failure as a band that
/// wraps, says what went wrong and offers the next step
/// (`words::game_problem`).
fn game_said(ui: &Ui, tool: &CinematicsTool, actions: &mut Vec<Action>) {
    match &tool.game {
        Some(Ok(text)) => controls::note(ui, &words::sentence(text), Some(theme::OK)),
        Some(Err(text)) => {
            let (title, step) = words::game_problem(text);
            let [x, y] = ui.cursor_screen_pos();
            ui.indent_by(10.0);
            let pressed = ui.group(|| {
                controls::note(ui, title, Some(theme::ERROR));
                controls::note(ui, &words::sentence(text), None);
                let next = controls::action(ui, step.label(), "cine-game-next");
                let dismiss = step != words::NextStep::Dismiss && {
                    ui.same_line();
                    controls::ghost(ui, "Dismiss", "cine-game-dismiss")
                };
                (next, dismiss)
            });
            ui.unindent_by(10.0);
            let bottom = ui.item_rect_max()[1];
            ui.get_window_draw_list().add_rect([x, y], [x + 3.0, bottom], theme::ERROR).filled(true).build();
            match pressed {
                (true, _) => match step {
                    words::NextStep::SeekAgain => {
                        actions.push(Action::Cinematic(CinematicAction::Scrub(tool.playhead)));
                        actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
                    }
                    words::NextStep::StopAgain => actions.push(Action::Cinematic(CinematicAction::Stop)),
                    words::NextStep::Dismiss => actions.push(Action::Cinematic(CinematicAction::Dismiss)),
                },
                (_, true) => actions.push(Action::Cinematic(CinematicAction::Dismiss)),
                _ => {}
            }
        }
        None => {}
    }
}

/// The band [`game_said`] draws in: across the top of `centre` (the room
/// of the game picture), as tall as its wrapped text and its buttons.
fn said_band(ui: &Ui, tool: &CinematicsTool, centre: [f32; 4], actions: &mut Vec<Action>) {
    let Some(said) = &tool.game else { return };
    if !has_room(centre) {
        return;
    }
    let pad = theme::space().window_padding;
    let wrap = (centre[2] - 2.0 * pad[0] - 12.0).max(40.0);
    let line = ui.text_line_height_with_spacing();
    let text = match said {
        Ok(t) | Err(t) => words::sentence(t),
    };
    let body = ui.calc_text_size_with_opts(&text, false, wrap)[1];
    let h = match said {
        Ok(_) => body + 2.0 * pad[1],
        Err(_) => line + body + 6.0 + theme::control_h() + 2.0 * pad[1] + 4.0,
    }
    .min(centre[3] * 0.5);
    let at = [centre[0], centre[1]];
    {
        let dl = ui.get_window_draw_list();
        dl.add_rect(at, [at[0] + centre[2], at[1] + h], theme::faded(theme::CANVAS, 0.94)).filled(true).build();
        dl.add_line([at[0], at[1] + h], [at[0] + centre[2], at[1] + h], theme::RULE).build();
    }
    let _inset = ui.push_style_var(StyleVar::WindowPadding(pad));
    theme::placed_pane(ui, "##cine-said", at, [centre[2], h], WindowFlags::NO_BACKGROUND, ChildFlags::ALWAYS_USE_WINDOW_PADDING, || {
        game_said(ui, tool, actions)
    });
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
    controls::note(ui, "A camera point has no field of view: the script's camera_set_field_of_view sets it.", Some(theme::FAINT));
}

// ---------------------------------------------------------------------
// The document (docs/apps/studio/cinematics.md, "The document"): the
// whole cutscene as one page laid out in a rectangle the caller gives.

/// The gap between the document's columns.
const GAP: f32 = 4.0;
/// A dense row of the outline and the inspector.
const DENSE: f32 = 22.0;
/// The transport strip's height.
const BAR_H: f32 = 36.0;
/// The inspector's label column.
const LABEL_W: f32 = 96.0;
/// The timeline canvas's track headers (the canvas is flush right).
const CANVAS_MARGIN: f32 = tracks_ui::HEAD;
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
            ("Travel", shot.travel.map_or_else(|| "\u{2013}".to_owned(), clock)),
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
        Target::Shot(i, _) => {
            let tool = &app.cinematics;
            let shot = tool.piece()?.shots.get(*i)?;
            let mut f = shot_facts(shot);
            // The BSP it plays in, known for the shot the playhead is in.
            if let (Some((_, seen)), Some((_, name))) = (&tool.shot_seen, &tool.shot_bsp)
                && *seen == shot.index
            {
                f.rows.push(("BSP", name.clone()));
            }
            Some(f)
        }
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
    crate::ui::controls::anchored_window(ui, "##cine-document", crate::ui::controls::Host::rect(rect), crate::ui::controls::Anchor::TopLeft, [0.0, 0.0], flags)
        .size([rect[2], rect[3]], Condition::Always)
        .build(|| {
            paint(ui, &r);
            // The tracks as the document groups them, for the keys, the
            // outline, the inspector, the transport and the timeline.
            let lanes = app.cinematic_tracks().map(document_tracks);
            keys(ui, app, lanes.as_deref(), actions);
            if has_room(r.stage) {
                stage(ui, app, r.stage);
            }
            // What the game said, over the top of the stage: on the page at
            // every width, the inspector's column or not.
            said_band(ui, &app.cinematics, r.centre, actions);
            // New cinematic's form covers the game view while it is open.
            if app.cinematics.authored.form.is_some() && has_room(r.centre) {
                authored::form(ui, app, r.centre, actions);
            }
            let pane = |id: &str, at: [f32; 4], flags: WindowFlags, body: &mut dyn FnMut()| {
                if !has_room(at) {
                    return;
                }
                // The transport and the timeline are flush: their own parts
                // inset themselves.
                let flush = id == "##cine-transport" || id == "##cine-timeline";
                let pad = if flush { [0.0; 2] } else { theme::space().window_padding };
                let _inset = ui.push_style_var(StyleVar::WindowPadding(pad));
                theme::placed_pane(ui, id, [at[0], at[1]], [at[2], at[3]], flags,
                    ChildFlags::ALWAYS_USE_WINDOW_PADDING, body);
            };
            let plain = WindowFlags::empty();
            let fixed = WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE;
            pane("##cine-outline", r.outline, plain, &mut || {
                authored::new_button(ui, app, "cine-new-outline", actions);
                if theme::fold(ui, "Drafts", app.cinematic_drafts.active.is_some()) {
                    super::cinematic_drafts::draw(ui, app, actions);
                }
                outline(ui, app, lanes.as_deref().unwrap_or(&[]), actions);
            });
            pane("##cine-inspector", r.inspector, plain, &mut || {
                authored::inspector(ui, app, actions);
                inspector(ui, app, lanes.as_deref().unwrap_or(&[]), actions)
            });
            pane("##cine-transport", r.transport, fixed, &mut || {
                request = transport_bar(ui, app, lanes.as_deref(), (r.timeline[2] - CANVAS_MARGIN).max(120.0), actions);
            });
            // The tracks scroll in a pane of their own under the pinned ruler.
            pane("##cine-timeline", r.timeline, fixed, &mut || {
                timeline_pane(ui, app, lanes.as_deref(), has_room(r.outline), actions)
            });
        });
    request
}

/// The columns' fills and the game view's backdrop.
fn paint(ui: &Ui, r: &Regions) {
    let dl = ui.get_window_draw_list();
    for (rect, c) in [
        (r.outline, theme::CANVAS),
        (r.centre, theme::INPUT),
        (r.inspector, theme::CANVAS),
        (r.transport, theme::RAISED),
        (r.timeline, theme::CANVAS),
    ] {
        dl.add_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], c).filled(true).build();
    }
}

/// Space plays and pauses, `,` and `.` step a tick, J K L shuttle (J
/// back half a second, K pauses, L plays), Home and End go to the ends,
/// Up and Down to the previous and next key, I and O set the in and out
/// range at the playhead and X clears it, F fits the cutscene. Only when
/// the pointer is over the document and no text field, popup, game
/// capture, drag or modifier has the keyboard
/// ([`curves_ui::keyboard_is_ours`]); a toggle fires on a press, not a
/// repeat. Delete is the curve editor's, which deletes once and only on a
/// visible selection.
fn keys(ui: &Ui, app: &App, lanes: Option<&[Lane]>, actions: &mut Vec<Action>) {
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
    if tool.row().is_none() {
        return;
    }
    let (ticks, at, playing) = (tool.length(), tool.playhead, tool.preview.is_some());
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
    if once(Key::Home) {
        step_to(actions, playing, 0, ticks);
    }
    if once(Key::End) {
        step_to(actions, playing, ticks, ticks);
    }
    let marks = lanes.map(|l| tracks_ui::transport_marks(tool, l)).unwrap_or_default();
    if ui.is_key_pressed(Key::UpArrow) {
        step_to(actions, playing, tl::prev_mark(&marks, at).unwrap_or(0), ticks);
    }
    if ui.is_key_pressed(Key::DownArrow) {
        step_to(actions, playing, tl::next_mark(&marks, at).unwrap_or(ticks), ticks);
    }
    if once(Key::M) {
        actions.push(Action::Cinematic(CinematicAction::MarkerAdd { tick: at, name: None }));
    }
    let span = tracks_ui::length(tool);
    let view = tool.view;
    let (a, z) = view.range.unwrap_or((0, span));
    let set = |range| Action::Cinematic(CinematicAction::View(tl::View { range, ..view }));
    if once(Key::I) && at < z {
        actions.push(set(tl::clamp_range((at, z), span)));
    }
    if once(Key::O) && at > a {
        actions.push(set(tl::clamp_range((a, at), span)));
    }
    if once(Key::X) && view.range.is_some() {
        actions.push(set(None));
    }
    if once(Key::F) {
        actions.push(set_fit(view));
    }
}

/// The whole cutscene across the timeline (the view fits it again on its
/// next frame).
fn set_fit(view: tl::View) -> Action {
    Action::Cinematic(CinematicAction::View(tl::View { zoom: 0.0, pan: 0.0, ..view }))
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
pub(super) fn line(ui: &Ui, id: &str, label: &str, note: &str, on: bool, dim: bool, indent: f32, tip: &str) -> bool {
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

thread_local! {
    /// The outline's search, as typed.
    static SEARCH: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The outline: a search, then Scenes (the shown scene's shots under it),
/// Helpers, Camera points and Actors, each a section that folds and
/// that the search narrows. A level with no cutscene says so once.
fn outline(ui: &Ui, app: &App, lanes: &[Lane], actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    if !states::panel(ui, app, Panel::Cinematics) {
        return;
    }
    let rows = match tool.rows.as_ref() {
        None | Some(Err(_)) => return,
        Some(Ok(rows)) if rows.is_empty() => {
            // The page's one explanation of an empty level, and the way to
            // another: the timeline and the inspector ask for nothing.
            if states::empty_action(ui, NONE, "Open another level\u{2026}") {
                actions.push(Action::ShowHome);
            }
            return;
        }
        Some(Ok(rows)) => rows,
    };
    let filter = SEARCH.with(|s| {
        let mut text = s.borrow_mut();
        theme::search(ui, "cine-search", "Search scenes, points, actors", &mut text, ui.content_region_avail()[0]);
        text.trim().to_ascii_lowercase()
    });
    let (helpers, scenes): (Vec<&Row>, Vec<&Row>) =
        rows.iter().filter(|r| matches(&r.name, &filter)).partition(|r| is_helper(r));
    if !scenes.is_empty() && theme::fold_count(ui, "Scenes##cine-scenes", scenes.len(), true) {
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
                    let note = format!("{}{}", if s.open { "~" } else { "" }, tl::seconds(s.start));
                    let tip = if s.open { "Its start is approximate: an untimed wait comes before it" } else { "" };
                    let picked = tool.picked.as_ref() == Some(&target);
                    let id = format!("##doc-shot-{}-{}", r.name, s.index);
                    if line(ui, &id, &label, &note, picked, false, 14.0, tip) {
                        actions.push(Action::Cinematic(CinematicAction::Pick(Some(target))));
                    }
                }
            }
        }
    }
    if !helpers.is_empty() && theme::fold_count(ui, "Helpers##cine-helpers", helpers.len(), true) {
        for r in helpers {
            let on = tool.selected.as_deref() == Some(r.name.as_str());
            let tip = format!("{} script: not a scene, it takes no camera", r.kind);
            let id = format!("##doc-helper-{}", r.name);
            if line(ui, &id, &r.name, &short(r), on, true, 0.0, &tip) && !on {
                actions.push(Action::Cinematic(CinematicAction::Select(r.name.clone())));
            }
        }
    }
    camera_points(ui, tool, &filter, actions);
    tracks_ui::actors(ui, app, lanes, &filter, actions);
    for (name, why) in &tool.unread {
        controls::note(ui, &format!("{name} does not read: {why}"), Some(theme::WARN));
    }
}

/// The transport, grouped as an editor's: the keys (to the start, to the
/// previous key, play or pause, to the next key, to the end) and Loop as
/// icons; the timecode (`mm:ss.ff`) and the in and out range; then at the
/// right Snap, the zoom slider and Fit, the game's verbs (**Play in game**,
/// **Stop scene**) and the **View** menu. `canvas` is the timeline's
/// width, for the zoom; `lanes` the tracks, for the key steps. What does
/// not fit the strip ([`transport_tier`]) is in the View menu.
fn transport_bar(ui: &Ui, app: &App, lanes: Option<&[Lane]>, canvas: f32, actions: &mut Vec<Action>) -> Option<GameRequest> {
    let tool = &app.cinematics;
    let full = ui.content_region_avail()[0];
    let tier = transport_tier(full);
    let h = theme::control_h();
    ui.set_cursor_pos([8.0, ((BAR_H - h) * 0.5).round()]);
    let row = tool.row();
    let off = row.is_none().then_some("Pick a scene");
    let (ticks, at, playing) = (if row.is_some() { tool.length() } else { 0 }, tool.playhead, tool.preview.is_some());
    let span = tracks_ui::length(tool);
    let paired = app.pairing.published.as_ref().is_some_and(|s| s["state"] == "connected");
    // The stage shows a start that failed or a game that stopped, with its
    // one way out (Restart game, Locate h2): no second Start game here.
    let stage_offers = !matches!(app.pairing.recovery, crate::play::recovery::Recovery::None)
        || app.pairing.start_failure.is_some();
    let marks = lanes.map(|l| tracks_ui::transport_marks(tool, l)).unwrap_or_default();
    let prev = tl::prev_mark(&marks, at).unwrap_or(0);
    let next = tl::next_mark(&marks, at).unwrap_or(ticks).min(ticks);
    let mut request = None;

    // The keys and Loop.
    let play = if playing {
        ToolItem::new(Mark::Drawn(ToolGlyph::Pause), "doc-play", "Pause (Space)").on(true)
    } else {
        ToolItem::new(Mark::Font(icon::PLAY), "doc-play", "Play in ick from the playhead (Space)")
    };
    let mut keys = vec![ToolItem::new(Mark::Drawn(ToolGlyph::ToStart), "doc-start", "Go to the start (Home)").off(off)];
    if tier <= 2 {
        keys.push(ToolItem::new(Mark::Drawn(ToolGlyph::PrevKey), "doc-prev-key", "Previous key (Up)").off(off));
    }
    keys.push(play.off(off));
    if tier <= 2 {
        keys.push(ToolItem::new(Mark::Drawn(ToolGlyph::NextKey), "doc-next-key", "Next key (Down)").off(off));
        keys.push(ToolItem::new(Mark::Drawn(ToolGlyph::ToEnd), "doc-end", "Go to the end (End)").off(off));
    }
    let looping = [ToolItem::new(Mark::Drawn(ToolGlyph::Loop), "doc-loop", "Loop ick's play (in the in and out range when it has one)")
        .on(tool.loop_play)];
    let groups: Vec<&[ToolItem]> = if tier <= 2 { vec![keys.as_slice(), looping.as_slice()] } else { vec![keys.as_slice()] };
    if let Some((g, i)) = controls::icon_toolbar(ui, &groups) {
        match groups[g][i].id.as_str() {
            "doc-start" => step_to(actions, playing, 0, ticks),
            "doc-prev-key" => step_to(actions, playing, prev, ticks),
            "doc-play" => actions.push(Action::Cinematic(CinematicAction::Preview(!playing))),
            "doc-next-key" => step_to(actions, playing, next, ticks),
            "doc-end" => step_to(actions, playing, ticks, ticks),
            "doc-loop" => actions.push(Action::Cinematic(CinematicAction::Loop(!tool.loop_play))),
            _ => {}
        }
    }
    // The timecode, and the range when the ruler has one.
    if tier <= 1 && row.is_some() {
        ui.same_line_with_spacing(0.0, 14.0);
        ui.align_text_to_frame_padding();
        let d = tool.view.time;
        let shown = tool.skim.filter(|&s| s != at);
        // While the pointer skims, the time is the skim's, in the accent.
        match shown {
            Some(s) => ui.text_colored(theme::ACCENT, tl::time_in(s, d)),
            None => ui.text(tl::time_in(at, d)),
        }
        let hint = match d {
            tl::TimeDisplay::Timecode => "The playhead and the cutscene's length: minutes:seconds.frames, 30 frames a second. Click for frames",
            tl::TimeDisplay::Frames => "The playhead and the cutscene's length in frames (ticks), 30 a second. Click for seconds",
            tl::TimeDisplay::Seconds => "The playhead and the cutscene's length in seconds. Click for the timecode",
        };
        ui.set_item_tooltip(hint);
        if ui.is_item_clicked() {
            actions.push(Action::Cinematic(CinematicAction::View(tl::View { time: d.next(), ..tool.view })));
        }
        ui.same_line_with_spacing(0.0, 6.0);
        ui.text_colored(theme::FAINT, format!("/ {}", tl::time_in(ticks, d)));
        ui.set_item_tooltip(hint);
        if let Some((a, z)) = tool.view.range {
            ui.same_line_with_spacing(0.0, 14.0);
            ui.text_colored(theme::ACCENT, format!("In {} \u{2013} Out {}", tl::time_in(a, d), tl::time_in(z, d)));
            ui.set_item_tooltip("ick's play keeps to the in and out range (I and O set it at the playhead)");
            ui.same_line_with_spacing(0.0, 2.0);
            let clear = ToolItem::new(Mark::Font(icon::CLOSE), "doc-range-clear", "Clear in and out (X)");
            if controls::icon_tool(ui, &clear) {
                actions.push(Action::Cinematic(CinematicAction::View(tl::View { range: None, ..tool.view })));
            }
        }
    }

    // The right end: Snap, zoom and Fit; the game's verbs; View.
    let gap = theme::space().item_spacing[0];
    let zoom_w = 132.0;
    let game_label = if !paired && !stage_offers { "Start game" } else { "Play in game" };
    let mut right = controls::menu_width(ui, "View") + 8.0;
    if tier == 0 {
        right += h + gap + h + gap + zoom_w + gap + h + 13.0;
    }
    if tier <= 1 {
        right += controls::button_width(ui, game_label) + gap + controls::button_width(ui, "Stop scene") + 13.0;
    }
    let from = (full - right).max(ui.item_rect_max()[0] - ui.window_pos()[0] + 14.0);
    ui.same_line_with_pos(from);
    if tier == 0 {
        let mut snap = tool.view.snap;
        if controls::icon_toggle(ui, Mark::Drawn(ToolGlyph::Snap), "doc-snap", "Snap drags to other items' edges and the ruler", &mut snap) {
            actions.push(Action::Cinematic(CinematicAction::View(tl::View { snap, ..tool.view })));
        }
        ui.same_line();
        let mut out = tool.step_out;
        let tip = "Step out: the stage shows a free camera over every camera setup, not the shot camera";
        if controls::icon_toggle(ui, Mark::Drawn(ToolGlyph::StepOut), "doc-step-out-t", tip, &mut out) {
            actions.push(Action::Cinematic(CinematicAction::StepOut(out)));
        }
        ui.same_line();
        let mut share = tl::zoom_share(tool.view.zoom, span, canvas);
        // No length until a cutscene's view is fitted (no scene shown).
        let shown = if tool.view.ready() { tl::seconds((canvas / tool.view.zoom) as u32) } else { "-".to_owned() };
        let bar = theme::ValueBar { label: "Zoom", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
        if controls::value_bar_shown(ui, "doc-zoom", &mut share, zoom_w, bar, &shown) && tool.view.ready() {
            let mut v = tool.view;
            v.zoom_to(tl::zoom_of_share(share, span, canvas), canvas * 0.5, span, canvas);
            actions.push(Action::Cinematic(CinematicAction::View(v)));
        }
        ui.set_item_tooltip("Zoom the timeline: drag; the number is how long the timeline shows. Ctrl or Cmd and the wheel zoom about the pointer");
        ui.same_line();
        let fit = ToolItem::new(Mark::Font(icon::MAXIMIZE), "doc-fit", "Fit the whole cutscene (F)");
        if controls::icon_tool(ui, &fit) {
            actions.push(set_fit(tool.view));
        }
        controls::strip_rule(ui);
    }
    if tier <= 1 {
        if game_label == "Start game" {
            if controls::action(ui, "Start game", "doc-game-start") {
                request = Some(GameRequest::Start);
            }
            ui.set_item_tooltip("Start the game, to play and seek the scene in it");
        } else if let Some(r) = row {
            if controls::action(ui, "Play in game", "doc-game-play") {
                actions.push(Action::Cinematic(CinematicAction::Play(r.name.clone())));
            }
            ui.set_item_tooltip("Play this scene in the running game, from its start");
        } else {
            controls::action_off(ui, "Play in game", "doc-game-play", Some("Pick a scene"));
        }
        ui.same_line();
        if controls::action_off(ui, "Stop scene", "doc-game-stop", (!paired).then_some("No game is connected")) {
            actions.push(Action::Cinematic(CinematicAction::Stop));
        }
        if paired {
            ui.set_item_tooltip("Stop the scene in the game and put the game back as it was");
        }
        controls::strip_rule(ui);
    }
    if let Some(_menu) = controls::menu(ui, "View", "doc-view", "What the views look through, the range, and what the strip has no room for") {
        // What the strip had no room for.
        if tier >= 1 {
            let mut snap = tool.view.snap;
            if theme::MenuEntry::new("Snap##doc-snap-m").checked(snap).show(ui) {
                snap = !snap;
                actions.push(Action::Cinematic(CinematicAction::View(tl::View { snap, ..tool.view })));
            }
            if theme::MenuEntry::new("Fit (F)##doc-fit-m").icon(icon::MAXIMIZE).show(ui) {
                actions.push(set_fit(tool.view));
            }
            for (text, factor) in [("Zoom out##doc-zoom-out-m", 0.8_f32), ("Zoom in##doc-zoom-in-m", 1.25)] {
                if theme::menu_item(ui, text, None, false, (!tool.view.ready()).then_some(NOT_FITTED)) {
                    actions.push(Action::Cinematic(CinematicAction::View(zoomed(tool.view, factor, canvas, span))));
                }
            }
        }
        if tier >= 2 {
            ui.text_disabled(format!("{} / {}", tl::timecode(at), tl::timecode(ticks)));
            if !paired && !stage_offers {
                if theme::MenuEntry::new("Start game##doc-game-start-m").icon(icon::PLAY).show(ui) {
                    request = Some(GameRequest::Start);
                }
            } else if let Some(r) = row
                && theme::MenuEntry::new("Play in game##doc-game-play-m").icon(icon::PLAY).show(ui)
            {
                actions.push(Action::Cinematic(CinematicAction::Play(r.name.clone())));
            }
            if theme::menu_item(ui, "Stop scene##doc-game-stop-m", None, false, (!paired).then_some("Needs a game running")) {
                actions.push(Action::Cinematic(CinematicAction::Stop));
            }
        }
        if tier >= 3 {
            for (text, to) in [
                ("Previous key (Up)##doc-prev-key-m", prev),
                ("Next key (Down)##doc-next-key-m", next),
                ("Go to the end (End)##doc-end-m", ticks),
            ] {
                if theme::menu_item(ui, text, None, false, row.is_none().then_some(NO_CUTSCENE)) {
                    step_to(actions, playing, to, ticks);
                }
            }
            if theme::MenuEntry::new("Loop##doc-loop-m").checked(tool.loop_play).show(ui) {
                actions.push(Action::Cinematic(CinematicAction::Loop(!tool.loop_play)));
            }
        }
        if row.is_some() {
            ui.separator();
            tracks_ui::range_items(ui, tool, span, actions);
        }
        ui.separator();
        // The cinematic's one history: points, shots and curves in the
        // order they were edited, the call Cmd-Z makes on this page.
        let (undo, redo) = app.cinematic_can();
        if theme::menu_item(ui, "Undo##doc-undo", None, false, (!undo).then_some("Nothing to undo")) {
            actions.push(Action::Cinematic(CinematicAction::Undo { redo: false }));
        }
        if theme::menu_item(ui, "Redo##doc-redo", None, false, (!redo).then_some("Nothing to redo")) {
            actions.push(Action::Cinematic(CinematicAction::Undo { redo: true }));
        }
        ui.separator();
        let look = tool.look_through;
        let why = (!app.cinematic_can_look() && !look).then_some("Needs Studio's own game running to look through");
        if theme::menu_item(ui, "Look through##doc-look", None, look, why) {
            actions.push(Action::Cinematic(CinematicAction::LookThrough(!look)));
        }
        if theme::MenuEntry::new("Follow camera##doc-follow").checked(tool.follow).show(ui) {
            actions.push(Action::Cinematic(CinematicAction::Follow(!tool.follow)));
        }
        if theme::MenuEntry::new("Camera points in viewport##doc-points").checked(!tool.hide_points).show(ui) {
            actions.push(Action::Cinematic(CinematicAction::ShowPoints(tool.hide_points)));
        }
        if theme::menu_item(ui, "Step out of the shot camera##doc-step-out", None, tool.step_out, row.is_none().then_some(NO_CUTSCENE)) {
            actions.push(Action::Cinematic(CinematicAction::StepOut(!tool.step_out)));
        }
        if theme::MenuEntry::new("Skim the game##doc-skim-game").checked(tool.skim_game).show(ui) {
            actions.push(Action::Cinematic(CinematicAction::SkimGame(!tool.skim_game)));
        }
        if ui.is_item_hovered() {
            ui.set_tooltip("Hovering the timeline seeks Studio's own game too, not only the World and the stage");
        }
        ui.separator();
        if theme::menu_item(ui, "Add a marker at the playhead (M)##doc-marker", None, false, row.is_none().then_some(NO_CUTSCENE)) {
            actions.push(Action::Cinematic(CinematicAction::MarkerAdd { tick: at, name: None }));
        }
        ui.text_disabled("Times as");
        for d in [tl::TimeDisplay::Timecode, tl::TimeDisplay::Frames, tl::TimeDisplay::Seconds] {
            let label = match d {
                tl::TimeDisplay::Timecode => "Timecode (00:01.15)##doc-time-timecode",
                tl::TimeDisplay::Frames => "Frames (45f)##doc-time-frames",
                tl::TimeDisplay::Seconds => "Seconds (1.50s)##doc-time-seconds",
            };
            if theme::MenuEntry::new(label).checked(tool.view.time == d).show(ui) {
                actions.push(Action::Cinematic(CinematicAction::View(tl::View { time: d, ..tool.view })));
            }
        }
        ui.separator();
        tracks_ui::menu_items(ui, app, actions);
    }
    request
}

/// `view` zoomed by `factor` about the middle of a canvas `canvas` wide.
fn zoomed(view: tl::View, factor: f32, canvas: f32, ticks: u32) -> tl::View {
    let mut v = view;
    v.zoom_at(factor, canvas * 0.5, ticks, canvas);
    v
}

/// The open level has no cutscene: the outline says so, once.
fn no_scenes(tool: &CinematicsTool) -> bool {
    matches!(&tool.rows, Some(Ok(rows)) if rows.is_empty())
}

/// The tracks (the document's regrouping of them) under their ruler,
/// filling the pane; or the plain strip when the script does not read as
/// a set piece. What the marks mean is the ruler's corner legend.
fn timeline_pane(ui: &Ui, app: &App, lanes: Option<&[Lane]>, outline: bool, actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    let Some(row) = tool.row() else {
        // New cinematic is the outline's, at its top: the timeline offers
        // it only while the outline has no room to show. With no scenes
        // and the outline shown the pane stays empty: the cursor moves only
        // when an item follows, or Dear ImGui asserts that the move
        // extends the pane.
        let (empty, button) = (!no_scenes(tool), !outline);
        if !empty && !button {
            return;
        }
        ui.set_cursor_pos(theme::space().window_padding);
        if empty {
            states::empty(ui, "Pick a scene in the outline");
        }
        if button {
            authored::new_button(ui, app, "cine-new-timeline", actions);
        }
        return;
    };
    super::cinematic_timeline::pump(ui, tool, actions);
    match lanes {
        Some(t) => super::cinematic_timeline::canvas(ui, app, t, actions),
        None => timeline(ui, tool, row, actions),
    }
}

/// Dense rows of `facts`: a label column and a value column, 22 points
/// a row; an inferred timing in the warning colour.
fn facts_table(ui: &Ui, f: &Facts) {
    facts_grid(ui, f, &[], &mut |_| {});
}

/// The facts as a grid of rows, the label in its column and the value
/// after it. A row named in `editable` draws `edit`'s controls in place of
/// its value (a shot's cut style and travel), wrapping under the value's
/// column when they do not fit; the row grows to hold them. A value with
/// nothing to say (`-`) is a faint dash.
fn facts_grid(ui: &Ui, f: &Facts, editable: &[&str], edit: &mut dyn FnMut(&str)) {
    theme::section(ui, &f.title);
    let w = ui.content_region_avail()[0].max(60.0);
    for (label, value) in &f.rows {
        let at = ui.cursor_screen_pos();
        let ty = at[1] + (DENSE - ui.text_line_height()) * 0.5;
        if editable.contains(label) {
            ui.get_window_draw_list().add_text([at[0] + 8.0, ty], theme::DIM, label);
            let pad = ((DENSE - theme::control_h()) * 0.5).max(1.0);
            ui.set_cursor_screen_pos([at[0] + LABEL_W, at[1] + pad]);
            ui.group(|| edit(label));
            let bottom = (ui.item_rect_max()[1] + pad).max(at[1] + DENSE);
            ui.get_window_draw_list().add_line([at[0], bottom], [at[0] + w, bottom], theme::RULE).build();
            ui.set_cursor_screen_pos([at[0], bottom]);
            ui.dummy([w, 0.0]);
            continue;
        }
        ui.dummy([w, DENSE]);
        let hot = ui.is_item_hovered();
        let dl = ui.get_window_draw_list();
        dl.add_text([at[0] + 8.0, ty], theme::DIM, label);
        if matches!(value.as_str(), "-" | "\u{2013}" | "") {
            dl.add_text([at[0] + LABEL_W, ty], theme::FAINT, "\u{2013}");
        } else {
            let shown = controls::fit_text(ui, value, (w - LABEL_W - 12.0).max(10.0));
            let c = if *label == "Timing" && value.starts_with("inferred") { theme::WARN } else { theme::TEXT };
            dl.add_text([at[0] + LABEL_W, ty], c, &shown);
            if hot && shown != *value {
                ui.set_item_tooltip(value);
            }
        }
        dl.add_line([at[0], at[1] + DENSE], [at[0] + w, at[1] + DENSE], theme::RULE).build();
    }
}

/// What the game said last (a failure first, with its next step), then
/// the picked key, item or shot: its properties, and its verbs; then the
/// scene's shots and lines, and its script events in words.
fn inspector(ui: &Ui, app: &App, lanes: &[Lane], actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    let item = selected(app, lanes);
    let key = curves_ui::selection_visible(app, lanes).then(|| curves_ui::picked_key(app)).flatten();
    if item.is_none() && key.is_none() && !no_scenes(tool) {
        theme::section(ui, "Selected");
        controls::note(ui, "Pick a shot, a call or a key on the timeline.", None);
    }
    if let Some(f) = &item {
        // A picked shot's cut style and travel edit in their rows.
        match &tool.picked {
            Some(Target::Shot(i, _)) => {
                let i = *i;
                let rows = super::cinematic_timeline::shot_editable(tool, i);
                facts_grid(ui, f, &rows, &mut |label| super::cinematic_timeline::shot_edit(ui, tool, i, label, actions));
            }
            _ => facts_table(ui, f),
        }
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
        if theme::fold_count(ui, "Script events##cine-events", row.timeline.events.len(), false) {
            events(ui, tool, row, actions);
        }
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
