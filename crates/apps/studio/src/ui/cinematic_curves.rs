//! An actor's recording as curves on the Cinematics timeline
//! (docs/apps/studio/cinematics.md, "Recording curves"): the actor's
//! row folds out into one lane a channel, flag lanes are blocks you drag
//! and resize, and the channel picked in a lane opens in a curve editor
//! under the timeline on the same ticks.
//!
//! The panel reads `&App` and pushes [`CinematicAction`]s. A drag is
//! stateless: each frame the new keys are the committed ones moved by
//! the drag so far (`CurveDraft`), and the release writes them
//! (`CurveCommit`), so a whole gesture is one undo step. The edits
//! themselves are `app::cinematics::curves_edit`'s.
use std::collections::BTreeSet;

use dear_imgui_rs::{DrawListMut, Key, MouseButton, MouseCursor, Ui};
use hs::recording_curves::{Channel, Curves, Interp, Key as CKey, Kind, kind};

use crate::app::cinematics::CinematicAction;
use crate::app::cinematics::curves_edit as edit;
use crate::app::cinematics::timeline::{self, Kind as TrackKind, Track, View};
use crate::app::{Action, App};
use crate::theme;

use super::cinematics::clock;
use super::controls;

/// A channel lane's height.
pub const LANE: f32 = 18.0;
/// The curve editor's canvas.
const EDITOR: f32 = 150.0;
/// A new flag block's length.
const BLOCK: u32 = 15;
/// How near (points) the pointer must be to grab a key.
const GRAB: f32 = 7.0;

/// Where the timeline's canvas is this frame.
pub struct Geo<'a> {
    pub view: View,
    /// The headers' left edge, and the canvas's.
    pub origin_x: f32,
    pub x0: f32,
    pub width: f32,
    pub head: f32,
    /// The cutscene's ticks and the items' edges, for snapping.
    pub marks: &'a [u32],
}

impl Geo<'_> {
    fn at(&self, tick: f32) -> f32 {
        self.x0 + self.view.x(tick)
    }
}

/// An actor's recording: as the map has it, and as the drag shows it.
pub struct Expanded {
    pub recording: String,
    pub committed: Curves,
    pub shown: Curves,
}

/// Recording `name` read, with the drag in progress applied to what is
/// shown.
pub fn load(app: &App, name: &str) -> Option<Expanded> {
    let (committed, _) = app.cinematic_curves(name).ok()?;
    let mut shown = committed.clone();
    if let Some(d) = &app.cinematics.curves.draft
        && d.recording.eq_ignore_ascii_case(name)
    {
        shown.set_keys(&d.channel, d.keys.clone()).ok();
    }
    Some(Expanded { recording: name.to_owned(), committed, shown })
}

fn recording_of(app: &App, t: &Track) -> Option<String> {
    if t.kind != TrackKind::Actor {
        return None;
    }
    let actor = app.cinematics.piece()?.actors.iter().find(|a| a.name == t.name)?;
    app.cinematic_actor_recording(actor)
}

/// Whether actor track `t` plays a recording the map holds: its channels
/// can be read and the game seeks it (a recording, not an inferred cue).
pub fn seekable(app: &App, t: &Track) -> bool {
    recording_of(app, t).is_some()
}

/// The first picked key of the picked channel, as the drag shows it:
/// recording, channel, and the key (for the key inspector).
pub fn picked_key(app: &App) -> Option<(String, String, CKey, usize)> {
    let state = &app.cinematics.curves;
    let (recording, name) = state.channel.clone()?;
    let tick = *state.selected.iter().next()?;
    let e = load(app, &recording)?;
    let key = *e.shown.channel(&name)?.keys.iter().find(|k| k.tick == tick)?;
    Some((recording, name, key, state.selected.len()))
}

/// The expanded recording of each track (`None`: folded or none).
pub fn expanded(app: &App, tracks: &[Track]) -> Vec<Option<Expanded>> {
    tracks
        .iter()
        .map(|t| {
            if !app.cinematics.curves.open.contains(&t.name.to_ascii_lowercase()) {
                return None;
            }
            load(app, &recording_of(app, t)?)
        })
        .collect()
}

/// The room an expanded recording's lanes take.
pub fn lanes_height(e: &Expanded) -> f32 {
    (e.shown.channels.len() + 1) as f32 * LANE
}

/// The fold-out arrow in an actor's header, when it plays a recording.
pub fn toggle(ui: &Ui, dl: &DrawListMut<'_>, app: &App, t: &Track, at: [f32; 2], h: f32, head: f32, actions: &mut Vec<Action>) {
    if recording_of(app, t).is_none() {
        return;
    }
    let open = app.cinematics.curves.open.contains(&t.name.to_ascii_lowercase());
    let (x, y) = (at[0] + head - 34.0, at[1] + (h - 14.0) * 0.5);
    ui.set_cursor_screen_pos([x, y]);
    ui.invisible_button(format!("##cv-toggle-{}", t.name), [14.0, 14.0]);
    let hot = ui.is_item_hovered();
    let c = if hot { theme::TEXT } else { theme::DIM };
    if open {
        dl.add_triangle([x + 3.0, y + 4.0], [x + 11.0, y + 4.0], [x + 7.0, y + 11.0], c).filled(true).build();
    } else {
        dl.add_triangle([x + 4.0, y + 3.0], [x + 4.0, y + 11.0], [x + 11.0, y + 7.0], c).filled(true).build();
    }
    if hot {
        ui.set_item_tooltip("Show this actor's recording as curves");
        if ui.is_mouse_clicked(MouseButton::Left) {
            actions.push(Action::Cinematic(CinematicAction::CurveToggle(t.name.clone())));
        }
    }
}

fn channel_of(app: &App, recording: &str) -> Option<String> {
    app.cinematics
        .curves
        .channel
        .as_ref()
        .filter(|(r, _)| r.eq_ignore_ascii_case(recording))
        .map(|(_, c)| c.clone())
}

/// The lanes of `e` from `y`; the height they took.
pub fn lanes(ui: &Ui, dl: &DrawListMut<'_>, app: &App, e: &Expanded, g: &Geo<'_>, y: f32, actions: &mut Vec<Action>) -> f32 {
    let picked = channel_of(app, &e.recording);
    for (i, c) in e.shown.channels.iter().enumerate() {
        let ly = y + i as f32 * LANE;
        let selected = picked.as_deref() == Some(c.name.as_str());
        let committed = e.committed.channel(&c.name);
        lane(ui, dl, g, e, c, committed, selected, ly, actions);
    }
    add_flag(ui, e, g, y + e.shown.channels.len() as f32 * LANE, app.cinematics.playhead, actions);
    lanes_height(e)
}

/// The row that adds a flag lane.
fn add_flag(ui: &Ui, e: &Expanded, g: &Geo<'_>, y: f32, playhead: u32, actions: &mut Vec<Action>) {
    ui.set_cursor_screen_pos([g.origin_x + 22.0, y]);
    let Some(_menu) = controls::menu(ui, "+ Flag", &format!("cv-add-flag-{}", e.recording), "A control flag as blocks on the timeline") else {
        return;
    };
    for bit in (0..32).filter(|b| e.shown.channel(&hs::recording_curves::flag_name(*b)).is_none()) {
        if ui.menu_item_enabled_selected_no_shortcut(format!("Flag {bit}##cv-flag-{bit}"), false, true) {
            let at = playhead.min(e.shown.ticks.saturating_sub(1));
            actions.push(Action::Cinematic(CinematicAction::CurveSet {
                recording: e.recording.clone(),
                channel: hs::recording_curves::flag_name(bit),
                keys: edit::from_spans(&[(at, at + BLOCK)], e.shown.ticks),
            }));
        }
    }
}

fn value_y(name: &str, keys: &[CKey], v: f32, top: f32, h: f32) -> f32 {
    let (lo, hi) = edit::range(name, keys);
    top + h - (v - lo) / (hi - lo).max(1e-6) * h
}

/// `c`'s curve as points across the visible canvas.
fn polyline(c: &Channel, g: &Geo<'_>, ticks: u32, top: f32, h: f32) -> Vec<[f32; 2]> {
    let (a, z) = (g.at(0.0).max(g.x0), g.at(ticks.saturating_sub(1) as f32).min(g.x0 + g.width));
    if z <= a {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut x = a;
    while x < z + 3.0 {
        let tick = g.view.tick(x.min(z) - g.x0).clamp(0.0, ticks.saturating_sub(1) as f32);
        out.push([x.min(z), value_y(&c.name, &c.keys, c.value_at(tick), top, h)]);
        x += 3.0;
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn lane(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    g: &Geo<'_>,
    e: &Expanded,
    c: &Channel,
    committed: Option<&Channel>,
    selected: bool,
    ly: f32,
    actions: &mut Vec<Action>,
) {
    let ticks = e.shown.ticks;
    let is_flag = kind(&c.name) == Some(Kind::Flag);
    let head_bg = if selected { theme::faded(theme::ACCENT, 0.25) } else { theme::PANEL };
    dl.add_rect([g.origin_x, ly], [g.x0, ly + LANE], head_bg).filled(true).build();
    let label = controls::fit_text(ui, &hs::recording_curves::label(&c.name), g.head - 26.0);
    dl.add_text([g.origin_x + 20.0, ly + (LANE - ui.text_line_height()) * 0.5], theme::DIM, &label);
    ui.set_cursor_screen_pos([g.origin_x, ly]);
    ui.invisible_button(format!("##cv-head-{}-{}", e.recording, c.name), [g.head, LANE]);
    if ui.is_item_hovered() && ui.is_mouse_clicked(MouseButton::Left) {
        let to = (!selected && !is_flag).then(|| (e.recording.clone(), c.name.clone()));
        actions.push(Action::Cinematic(CinematicAction::CurveSelect(to)));
    }

    let _clip = dl.push_clip_rect([g.x0, ly], [g.x0 + g.width, ly + LANE], true);
    dl.add_line([g.origin_x, ly + LANE], [g.x0 + g.width, ly + LANE], theme::RULE).build();
    let (a, z) = (g.at(0.0).max(g.x0), g.at(ticks as f32).min(g.x0 + g.width));
    if z > a {
        dl.add_rect([a, ly], [z, ly + LANE], theme::INPUT).filled(true).build();
    }
    ui.set_cursor_screen_pos([g.x0, ly]);
    ui.invisible_button(format!("##cv-lane-{}-{}", e.recording, c.name), [g.width, LANE]);
    let over = ui.is_item_hovered();
    if is_flag {
        flag_lane(ui, dl, g, e, c, committed, ly, over, actions);
        return;
    }
    if over && ui.is_mouse_clicked(MouseButton::Left) && !selected {
        actions.push(Action::Cinematic(CinematicAction::CurveSelect(Some((e.recording.clone(), c.name.clone())))));
    }
    let colour = if selected { theme::ACCENT } else { theme::faded(theme::WARN, 0.9) };
    let pts = polyline(c, g, ticks, ly + 2.0, LANE - 4.0);
    if pts.len() > 1 {
        dl.add_polyline(pts, colour).thickness(1.5).build();
    }
    for k in &c.keys {
        let (x, y) = (g.at(k.tick as f32), value_y(&c.name, &c.keys, k.value, ly + 2.0, LANE - 4.0));
        dl.add_rect([x - 2.0, y - 2.0], [x + 2.0, y + 2.0], colour).filled(true).build();
    }
}

/// A block's pointer parts: its body and each edge.
const PARTS: [i8; 3] = [0, -1, 1];

#[allow(clippy::too_many_arguments)]
fn flag_lane(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    g: &Geo<'_>,
    e: &Expanded,
    c: &Channel,
    committed: Option<&Channel>,
    ly: f32,
    over: bool,
    actions: &mut Vec<Action>,
) {
    let ticks = e.shown.ticks;
    let live = committed.map_or_else(Vec::new, |c| edit::spans(&c.keys, ticks));
    for (s, z) in edit::spans(&c.keys, ticks) {
        let (a, b) = (g.at(s as f32), g.at(z as f32));
        dl.add_rect([a, ly + 3.0], [b, ly + LANE - 3.0], theme::faded(theme::OK, 0.8)).rounding(3.0).filled(true).build();
    }
    if over && ui.is_mouse_double_clicked(MouseButton::Left) {
        let t = g.view.tick(ui.io().mouse_pos()[0] - g.x0).round().clamp(0.0, ticks.saturating_sub(1) as f32) as u32;
        let mut all = live.clone();
        all.push((t, t + BLOCK));
        actions.push(Action::Cinematic(CinematicAction::CurveSet {
            recording: e.recording.clone(),
            channel: c.name.clone(),
            keys: edit::from_spans(&all, ticks),
        }));
        return;
    }
    for (si, &(s, z)) in live.iter().enumerate() {
        let (a, b) = (g.at(s as f32), g.at(z as f32));
        for part in PARTS {
            let (l, r) = match part {
                0 => (a + 4.0, (b - 4.0).max(a + 5.0)),
                -1 => (a - 3.0, a + 4.0),
                _ => (b - 4.0, b + 3.0),
            };
            ui.set_cursor_screen_pos([l, ly + 2.0]);
            ui.invisible_button(format!("##cv-block-{}-{}-{si}-{part}", e.recording, c.name), [(r - l).max(2.0), LANE - 4.0]);
            if part != 0 && (ui.is_item_hovered() || ui.is_item_active()) {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            let edges: Vec<i64> = match part {
                0 => vec![i64::from(s), i64::from(z)],
                -1 => vec![i64::from(s)],
                _ => vec![i64::from(z)],
            };
            if ui.is_item_active() && moved(ui) {
                let dt = snap_dt(g, &edges, (ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0] / g.view.zoom.max(1e-3)).round() as i64);
                let mut all = live.clone();
                all[si] = edit::drag_span((s, z), part, dt, ticks);
                let keys = edit::from_spans(&all, ticks);
                if keys != c.keys {
                    actions.push(Action::Cinematic(CinematicAction::CurveDraft {
                        recording: e.recording.clone(),
                        channel: c.name.clone(),
                        keys,
                    }));
                }
                ui.set_tooltip(format!("{} to {}", clock(all[si].0), clock(all[si].1)));
            } else if ui.is_item_hovered() {
                ui.set_item_tooltip(format!("{} to {}. Drag to move, drag an edge to resize, right-click to delete", clock(s), clock(z)));
                if ui.is_mouse_clicked(MouseButton::Right) {
                    let rest: Vec<_> = live.iter().enumerate().filter(|(i, _)| *i != si).map(|(_, b)| *b).collect();
                    actions.push(Action::Cinematic(CinematicAction::CurveSet {
                        recording: e.recording.clone(),
                        channel: c.name.clone(),
                        keys: edit::from_spans(&rest, ticks),
                    }));
                }
            }
            if ui.is_item_deactivated() && moved(ui) {
                actions.push(Action::Cinematic(CinematicAction::CurveCommit));
            }
        }
    }
}

/// Whether the pointer has moved enough since the press to be a drag.
fn moved(ui: &Ui) -> bool {
    let d = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0);
    d[0].abs() > 3.0 || d[1].abs() > 3.0
}

/// `dt` ticks nudged so a moved edge lands on a mark within reach.
fn snap_dt(g: &Geo<'_>, edges: &[i64], dt: i64) -> i64 {
    if !g.view.snap {
        return dt;
    }
    let reach = (timeline::SNAP_POINTS / g.view.zoom.max(1e-3)).ceil() as i64;
    let mut best: Option<i64> = None;
    for &e in edges {
        for &m in g.marks {
            let d = i64::from(m) - (e + dt);
            if d.abs() <= reach && best.is_none_or(|b| d.abs() < b.abs()) {
                best = Some(d);
            }
        }
    }
    dt + best.unwrap_or(0)
}

/// The picked channel as an editable curve, under the timeline. Flags
/// are edited in their lanes.
pub fn editor(ui: &Ui, app: &App, tracks: &[Track], g: &Geo<'_>, actions: &mut Vec<Action>) {
    let state = &app.cinematics.curves;
    let Some((recording, name)) = state.channel.clone() else {
        return;
    };
    // Only while the actor's lanes are open: the editor follows them.
    let shown = tracks
        .iter()
        .any(|t| state.open.contains(&t.name.to_ascii_lowercase()) && recording_of(app, t).is_some_and(|r| r.eq_ignore_ascii_case(&recording)));
    let Some(e) = load(app, &recording).filter(|_| shown) else {
        return;
    };
    let (Some(now), Some(was)) = (e.shown.channel(&name), e.committed.channel(&name)) else {
        return;
    };
    let sel = &state.selected;
    let ticks = e.shown.ticks;
    let on = |t: u32| sel.contains(&t);

    theme::section(ui, format!("{recording} \u{b7} {name}"));
    let none = sel.is_empty();
    for (label, interp) in [("Step", Interp::Step), ("Linear", Interp::Linear), ("Smooth", Interp::Smooth)] {
        if controls::action_off(ui, label, &format!("cv-interp-{label}"), none.then_some("Pick keys first")) {
            actions.push(set(&e, &name, edit::set_interp(&was.keys, sel, interp)));
        }
        ui.same_line();
    }
    if controls::action_off(ui, "Delete", "cv-delete", none.then_some("Pick keys first")) {
        actions.push(set(&e, &name, edit::delete_keys(&was.keys, sel)));
    }
    ui.same_line();
    if controls::ghost(ui, "Undo", "cv-undo") {
        actions.push(Action::Cinematic(CinematicAction::CurveStep { redo: false }));
    }
    ui.same_line();
    if controls::ghost(ui, "Redo", "cv-redo") {
        actions.push(Action::Cinematic(CinematicAction::CurveStep { redo: true }));
    }
    ui.same_line();
    if controls::ghost(ui, "Close", "cv-close") {
        actions.push(Action::Cinematic(CinematicAction::CurveSelect(None)));
    }
    ui.same_line();
    ui.text_disabled("Drag keys, drag a box, double-click to add, Delete removes. Ctrl: time only. Alt: value only");

    let at = ui.cursor_screen_pos();
    let top = at[1] + 4.0;
    let (x0, w) = (g.x0, g.width);
    let dl = ui.get_window_draw_list();
    dl.add_rect([x0, top], [x0 + w, top + EDITOR], theme::INPUT).filled(true).build();
    let (lo, hi) = edit::range(&name, &now.keys);
    let vy = |v: f32| top + EDITOR - (v - lo) / (hi - lo).max(1e-6) * EDITOR;
    let value_at = |y: f32| lo + (top + EDITOR - y) / EDITOR * (hi - lo);
    {
        let _clip = dl.push_clip_rect([g.origin_x, top], [x0 + w, top + EDITOR], true);
        for i in 0..=4 {
            let v = lo + (hi - lo) * i as f32 / 4.0;
            let y = vy(v);
            dl.add_line([x0, y], [x0 + w, y], theme::RULE).build();
            dl.add_text([g.origin_x + 6.0, y - ui.text_line_height() * 0.5], theme::FAINT, format!("{v:.2}"));
        }
        let (a, z) = (g.at(0.0).max(x0), g.at(ticks as f32).min(x0 + w));
        if z > a {
            dl.add_rect([a, top], [z, top + EDITOR], theme::faded(theme::PANEL, 0.4)).filled(true).build();
        }
        let pts: Vec<[f32; 2]> = polyline(now, g, ticks, top, EDITOR);
        if pts.len() > 1 {
            dl.add_polyline(pts, theme::ACCENT).thickness(2.0).build();
        }
    }

    // The pointer: a press, a drag, a release.
    ui.set_cursor_screen_pos([x0, top]);
    ui.invisible_button("##cv-area", [w, EDITOR]);
    let io = ui.io();
    let mouse = io.mouse_pos();
    let drag = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0);
    let active = ui.is_item_active();
    let press = if active || ui.is_item_deactivated() { [mouse[0] - drag[0], mouse[1] - drag[1]] } else { mouse };
    let hit = |p: [f32; 2]| {
        was.keys
            .iter()
            .map(|k| (k, (g.at(k.tick as f32) - p[0]).hypot(vy(k.value) - p[1])))
            .filter(|(_, d)| *d <= GRAB)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| *k)
    };
    let grabbed = hit(press);
    let (shift, time_only, value_only) = (io.key_shift(), io.key_ctrl() || io.key_super(), io.key_alt());
    let pointer_tick = |x: f32| g.view.tick(x - x0).round().clamp(0.0, ticks.saturating_sub(1) as f32) as u32;
    let mut box_pick: Option<BTreeSet<u32>> = None;
    if active && ui.is_mouse_clicked(MouseButton::Left) {
        if ui.is_mouse_double_clicked(MouseButton::Left) && grabbed.is_none() {
            actions.push(set(&e, &name, edit::add_key(&name, &was.keys, pointer_tick(mouse[0]), value_at(mouse[1]), ticks)));
        } else if let Some(k) = grabbed {
            let mut next = sel.clone();
            if shift {
                if !next.remove(&k.tick) {
                    next.insert(k.tick);
                }
            } else if !next.contains(&k.tick) {
                next = BTreeSet::from([k.tick]);
            }
            actions.push(Action::Cinematic(CinematicAction::CurveKeysPicked(next)));
        } else if !shift {
            actions.push(Action::Cinematic(CinematicAction::CurveKeysPicked(BTreeSet::new())));
        }
    }
    if active && moved(ui) {
        if let Some(k) = grabbed {
            let group: BTreeSet<u32> = if sel.contains(&k.tick) { sel.clone() } else { BTreeSet::from([k.tick]) };
            let rest: Vec<u32> = was.keys.iter().map(|x| x.tick).filter(|t| !group.contains(t)).collect();
            let to = if value_only { k.tick } else { g.view.snapped(mouse[0] - x0 - (press[0] - g.at(k.tick as f32)), &rest).min(ticks.saturating_sub(1)) };
            let dv = if time_only { 0.0 } else { value_at(mouse[1]) - value_at(press[1]) };
            let keys = edit::move_keys(&name, &was.keys, &group, i64::from(to) - i64::from(k.tick), dv, ticks);
            if keys != now.keys {
                actions.push(Action::Cinematic(CinematicAction::CurveDraft { recording: e.recording.clone(), channel: name.clone(), keys }));
            }
            let moved_to = edit::clamp_value(&name, k.value + dv);
            ui.set_tooltip(format!("tick {to}  value {moved_to:.3}"));
        } else {
            let (a, z) = ([press[0].min(mouse[0]), press[1].min(mouse[1])], [press[0].max(mouse[0]), press[1].max(mouse[1])]);
            dl.add_rect(a, z, theme::faded(theme::ACCENT, 0.2)).filled(true).build();
            dl.add_rect(a, z, theme::ACCENT).build();
            box_pick = Some(edit::in_box(
                &was.keys,
                (g.view.tick(a[0] - x0), g.view.tick(z[0] - x0)),
                (value_at(z[1]), value_at(a[1])),
            ));
        }
    }
    if ui.is_item_deactivated() && moved(ui) {
        if grabbed.is_some() {
            actions.push(Action::Cinematic(CinematicAction::CurveCommit));
        } else {
            let (a, z) = ([press[0].min(mouse[0]), press[1].min(mouse[1])], [press[0].max(mouse[0]), press[1].max(mouse[1])]);
            let mut next = edit::in_box(&was.keys, (g.view.tick(a[0] - x0), g.view.tick(z[0] - x0)), (value_at(z[1]), value_at(a[1])));
            if shift {
                next.extend(sel.iter().copied());
            }
            actions.push(Action::Cinematic(CinematicAction::CurveKeysPicked(next)));
        }
    }
    if ui.is_item_hovered() && !ui.io().want_text_input() && (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace)) && !none {
        actions.push(set(&e, &name, edit::delete_keys(&was.keys, sel)));
    }

    // The keys, over the pointer's work.
    {
        let _clip = dl.push_clip_rect([x0, top], [x0 + w, top + EDITOR], true);
        // While dragging, the shown keys are the draft's and the picked
        // ticks the committed keys': a key is picked by its place in the
        // list (when no two merged).
        let same = now.keys.len() == was.keys.len();
        for (i, k) in now.keys.iter().enumerate() {
            let (x, y) = (g.at(k.tick as f32), vy(k.value));
            let picked = match &box_pick {
                Some(p) => p.contains(&k.tick),
                None => on(if same { was.keys[i].tick } else { k.tick }),
            };
            let c = if picked { theme::TEXT } else { theme::ACCENT };
            dl.add_rect([x - 4.0, y - 4.0], [x + 4.0, y + 4.0], c).filled(true).build();
            dl.add_rect([x - 4.0, y - 4.0], [x + 4.0, y + 4.0], theme::INPUT).build();
            if k.interp == Interp::Smooth {
                dl.add_circle([x, y], 6.0, theme::faded(c, 0.5)).build();
            }
        }
        let px = g.at(app.cinematics.playhead as f32);
        if px >= x0 && px <= x0 + w {
            dl.add_line([px, top], [px, top + EDITOR], theme::faded(theme::TEXT, 0.5)).build();
        }
    }
    drop(dl);
    ui.set_cursor_screen_pos([g.origin_x, top + EDITOR + 6.0]);
    ui.dummy([1.0, 1.0]);
}

/// A whole-channel replacement.
fn set(e: &Expanded, channel: &str, keys: Vec<CKey>) -> Action {
    Action::Cinematic(CinematicAction::CurveSet { recording: e.recording.clone(), channel: channel.to_owned(), keys })
}
