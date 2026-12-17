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
use crate::app::cinematics::curves::CueRef;
use crate::app::cinematics::curves_edit as edit;
use crate::app::cinematics::timeline::{self, Kind as TrackKind, Track, View};
use crate::app::{Action, App};
use crate::theme::{self, icon};

use super::cinematics::clock;
use super::cinematic_lanes as lanes_ui;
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

    /// The same canvas in a clip's own ticks: a recording cued at scene
    /// tick `start` has its tick 0 there. `marks` are the clip-local marks
    /// ([`local_marks`]).
    fn clip<'b>(&self, start: u32, marks: &'b [u32]) -> Geo<'b> {
        Geo {
            view: local_view(self.view, start),
            origin_x: self.origin_x,
            x0: self.x0,
            width: self.width,
            head: self.head,
            marks,
        }
    }
}

/// `view` seen from a clip that starts at scene tick `start`: the clip's
/// tick `t` is drawn where the scene's `start + t` is.
pub fn local_view(view: View, start: u32) -> View {
    View { pan: view.pan - start as f32, ..view }
}

/// The scene marks as a clip sees them: those from its start on, shifted
/// so its own tick 0 is the start.
pub fn local_marks(marks: &[u32], start: u32) -> Vec<u32> {
    marks.iter().filter_map(|m| m.checked_sub(start)).collect()
}

/// An actor's recording cue: as the map has it, and as the drag shows it.
pub struct Expanded {
    /// The actor whose lanes these are.
    pub actor: String,
    pub recording: String,
    /// Which cue of the actor plays it, and the scene tick that cue starts
    /// at (the clip's tick 0).
    pub cue: usize,
    pub start: u32,
    /// How many cues of the cutscene play this same recording: an edit
    /// writes the one stream they all play.
    pub shared: usize,
    pub committed: Curves,
    pub shown: Curves,
}

impl Expanded {
    /// The clip tick of scene tick `scene`, held inside the clip.
    pub fn start_local(&self, scene: u32) -> u32 {
        scene.saturating_sub(self.start).min(self.shown.ticks.saturating_sub(1))
    }

    /// What ids of this cue's items carry, so two cues of one recording
    /// (or one actor's two) never share an item.
    pub fn id(&self) -> String {
        format!("{}/{}@{}", self.actor, self.recording, self.cue)
    }
}

/// Recording `name` read, with the drag in progress applied to what is
/// shown. For where it plays, use [`load_cue`].
pub fn load(app: &App, name: &str) -> Option<Expanded> {
    build(app, "", name, 0, 0, 0)
}

/// The recording of `cue`, read, with its start and its shared uses.
pub fn load_cue(app: &App, actor: &str, cue: &CueRef) -> Option<Expanded> {
    let shared = app.cinematics.piece().map_or(0, |p| {
        p.actors
            .iter()
            .flat_map(|a| a.cues.iter())
            .filter(|c| {
                c.call.starts_with("recording_play")
                    && c.source.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&cue.recording))
            })
            .count()
    });
    build(app, actor, &cue.recording, cue.cue, cue.start, shared)
}

fn build(app: &App, actor: &str, name: &str, cue: usize, start: u32, shared: usize) -> Option<Expanded> {
    let (committed, _) = app.cinematic_curves(name).ok()?;
    let mut shown = committed.clone();
    if let Some(d) = &app.cinematics.curves.draft
        && d.recording.eq_ignore_ascii_case(name)
    {
        shown.set_keys(&d.channel, d.keys.clone()).ok();
    }
    Some(Expanded { actor: actor.to_owned(), recording: name.to_owned(), cue, start, shared, committed, shown })
}

/// The cue of actor track `t` whose recording its lanes show.
fn cue_of(app: &App, t: &Track) -> Option<CueRef> {
    if t.kind != TrackKind::Actor {
        return None;
    }
    let actor = app.cinematics.piece()?.actors.iter().find(|a| a.name == t.name)?;
    app.cinematic_actor_cue(actor)
}

/// Whether actor track `t` plays a recording the map holds: its channels
/// can be read as curves (the in-game seek is a separate question,
/// `App::cinematic_seek_gate`).
pub fn seekable(app: &App, t: &Track) -> bool {
    cue_of(app, t).is_some()
}

/// Whether the recording cue `item` of an actor's track is one the map
/// holds and whose stream reads: judged per cue, not per track.
pub fn item_readable(app: &App, item: &crate::app::cinematics::timeline::Item) -> bool {
    item.what == "recording" && app.cinematic_recording_readable(&item.label)
}

/// Whether the curve editor is drawn for the picked channel: the actor's
/// lanes are open on that recording. Only a visible selection is acted on.
pub fn selection_visible(app: &App, tracks: &[Track]) -> bool {
    let state = &app.cinematics.curves;
    let Some((recording, _)) = &state.channel else {
        return false;
    };
    tracks.iter().any(|t| {
        state.open.contains(&t.name.to_ascii_lowercase())
            && cue_of(app, t).is_some_and(|c| c.recording.eq_ignore_ascii_case(recording))
    })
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
            load_cue(app, &t.name, &cue_of(app, t)?)
        })
        .collect()
}

/// The room an expanded recording's lanes take.
pub fn lanes_height(e: &Expanded) -> f32 {
    (e.shown.channels.len() + 1) as f32 * LANE
}

/// The fold-out arrow in an actor's header, when it plays a recording.
pub fn toggle(ui: &Ui, dl: &DrawListMut<'_>, app: &App, t: &Track, at: [f32; 2], h: f32, head: f32, actions: &mut Vec<Action>) {
    if cue_of(app, t).is_none() {
        return;
    }
    let open = app.cinematics.curves.open.contains(&t.name.to_ascii_lowercase());
    let (x, y) = (at[0] + head - super::cinematic_timeline::ARROW_FROM_RIGHT, at[1] + (h - 14.0) * 0.5);
    ui.set_cursor_screen_pos([x, y]);
    ui.invisible_button(format!("##cv-toggle-{}", t.name), [14.0, 14.0]);
    let hot = ui.is_item_hovered();
    // Shown while open or while the header is under the pointer: a quiet
    // row stays quiet.
    let row_hot = ui.is_mouse_hovering_rect(at, [at[0] + head, at[1] + h]);
    let c = if hot { theme::TEXT } else { theme::DIM };
    if open {
        dl.add_triangle([x + 3.0, y + 4.0], [x + 11.0, y + 4.0], [x + 7.0, y + 11.0], c).filled(true).build();
    } else if hot || row_hot {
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
    // The lanes draw the clip's own ticks, from where its cue starts.
    let marks = local_marks(g.marks, e.start);
    let g = &g.clip(e.start, &marks);
    let picked = channel_of(app, &e.recording);
    for (i, c) in e.shown.channels.iter().enumerate() {
        let ly = y + i as f32 * LANE;
        let selected = picked.as_deref() == Some(c.name.as_str());
        let committed = e.committed.channel(&c.name);
        lane(ui, dl, g, e, c, committed, selected, ly, actions);
    }
    add_flag(ui, app, e, g, y + e.shown.channels.len() as f32 * LANE, actions);
    lanes_height(e)
}

/// The row that adds a flag lane, and says which cue the lanes are for:
/// with several cues of recordings, a picker; with a recording that more
/// than one cue plays, that an edit changes them all.
fn add_flag(ui: &Ui, app: &App, e: &Expanded, g: &Geo<'_>, y: f32, actions: &mut Vec<Action>) {
    ui.set_cursor_screen_pos([g.origin_x + 22.0, y]);
    let playhead = e.start_local(app.cinematics.playhead);
    if let Some(_menu) = controls::menu(ui, "+ Flag", &format!("cv-add-flag-{}", e.id()), "A control flag as blocks on the timeline") {
        for bit in (0..32).filter(|b| e.shown.channel(&hs::recording_curves::flag_name(*b)).is_none()) {
            if theme::MenuEntry::new(&format!("Flag {bit}##cv-flag-{bit}")).icon(icon::FLAG).show(ui) {
                let at = playhead.min(e.shown.ticks.saturating_sub(1));
                actions.push(Action::Cinematic(CinematicAction::CurveSet {
                    recording: e.recording.clone(),
                    channel: hs::recording_curves::flag_name(bit),
                    keys: edit::from_spans(&[(at, at + BLOCK)], e.shown.ticks),
                }));
            }
        }
    }
    cue_picker(ui, app, e, g, y, actions);
}

/// Which recording cue of the actor the lanes are: a menu of its cues
/// (recording and start), and a note when the recording is shared.
fn cue_picker(ui: &Ui, app: &App, e: &Expanded, g: &Geo<'_>, y: f32, actions: &mut Vec<Action>) {
    let Some(actor) = app.cinematics.piece().and_then(|p| p.actors.iter().find(|a| a.name == e.actor)) else {
        return;
    };
    let cues = app.cinematic_actor_cues(actor);
    ui.set_cursor_screen_pos([g.origin_x + 90.0, y]);
    let mut shown = false;
    if cues.len() > 1 {
        let at = cues.iter().position(|c| c.cue == e.cue).map_or(1, |i| i + 1);
        if let Some(_menu) = controls::menu(
            ui,
            &format!("Cue {at} of {}", cues.len()),
            &format!("cv-cue-{}", actor.name),
            "Which recording this actor plays the lanes are for",
        ) {
            for c in &cues {
                let label = format!("{} at {}##cv-cue-{}-{}", c.recording, clock(c.start), actor.name, c.cue);
                if theme::MenuEntry::new(&label).checked(c.cue == e.cue).show(ui) {
                    actions.push(Action::Cinematic(CinematicAction::CurveCue { actor: actor.name.clone(), cue: c.cue }));
                }
            }
        }
        shown = true;
    }
    if e.shared > 1 {
        if shown {
            ui.same_line();
        }
        ui.text_colored(theme::WARN, format!("{} cues play {}: an edit changes them all", e.shared, e.recording));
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
    let head_bg = if selected { theme::faded(theme::ACCENT, 0.25) } else { theme::CANVAS };
    dl.add_rect([g.origin_x, ly], [g.x0, ly + LANE], head_bg).filled(true).build();
    let label = controls::fit_text(ui, &hs::recording_curves::label(&c.name), g.head - 26.0);
    dl.add_text([g.origin_x + 20.0, ly + (LANE - ui.text_line_height()) * 0.5], theme::DIM, &label);
    ui.set_cursor_screen_pos([g.origin_x, ly]);
    ui.invisible_button(format!("##cv-head-{}-{}", e.id(), c.name), [g.head, LANE]);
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
    if is_flag {
        // The blocks and their edges register first and the lane under
        // them last: a press goes to the handle, then the body, then the
        // empty lane.
        flag_lane(ui, dl, g, e, c, committed, ly, actions);
        return;
    }
    ui.set_cursor_screen_pos([g.x0, ly]);
    ui.invisible_button(format!("##cv-lane-{}-{}", e.id(), c.name), [g.width, LANE]);
    let over = ui.is_item_hovered();
    if over && ui.is_mouse_clicked(MouseButton::Left) && !selected {
        actions.push(Action::Cinematic(CinematicAction::CurveSelect(Some((e.recording.clone(), c.name.clone())))));
    }
    let colour = if selected { theme::ACCENT } else { theme::faded(theme::WARN, 0.9) };
    let pts = polyline(c, g, ticks, ly + 2.0, LANE - 4.0);
    if pts.len() > 1 {
        dl.add_polyline(pts, colour).thickness(1.5).build();
    }
    // Each key by how it leaves (a square holds, a diamond is linear, a
    // circle eases), grown under the pointer.
    let mouse = ui.io().mouse_pos();
    for k in &c.keys {
        let (x, y) = (g.at(k.tick as f32), value_y(&c.name, &c.keys, k.value, ly + 2.0, LANE - 4.0));
        let hot = (mouse[0] - x).abs() <= GRAB && (mouse[1] - y).abs() <= GRAB;
        let ink = if hot { theme::TEXT } else { colour };
        lanes_ui::key_glyph(dl, [x, y], lanes_ui::ease_of(k.interp), if hot { 4.0 } else { 2.5 }, ink);
    }
}

/// A block's pointer parts, in the order they register (the first to claim
/// a press keeps it): each edge, then the body.
const PARTS: [i8; 3] = [-1, 1, 0];

#[allow(clippy::too_many_arguments)]
fn flag_lane(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    g: &Geo<'_>,
    e: &Expanded,
    c: &Channel,
    committed: Option<&Channel>,
    ly: f32,
    actions: &mut Vec<Action>,
) {
    let ticks = e.shown.ticks;
    let live = committed.map_or_else(Vec::new, |c| edit::spans(&c.keys, ticks));
    for (s, z) in edit::spans(&c.keys, ticks) {
        let (a, b) = (g.at(s as f32), g.at(z as f32));
        dl.add_rect([a, ly + 3.0], [b, ly + LANE - 3.0], theme::faded(theme::OK, 0.8)).rounding(theme::control_r(3.0)).filled(true).build();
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
            ui.invisible_button(format!("##cv-block-{}-{}-{si}-{part}", e.id(), c.name), [(r - l).max(2.0), LANE - 4.0]);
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
                        picked: None,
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
            if ui.is_item_deactivated() {
                // A release away from the press writes the drag; one back
                // within a click of it drops the draft.
                let end = if moved(ui) { CinematicAction::CurveCommit } else { CinematicAction::CurveCancel };
                actions.push(Action::Cinematic(end));
            }
        }
    }
    // The lane itself, under the blocks: a double-click on empty lane adds
    // a block there.
    ui.set_cursor_screen_pos([g.x0, ly]);
    ui.invisible_button(format!("##cv-lane-{}-{}", e.id(), c.name), [g.width, LANE]);
    if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
        let t = g.view.tick(ui.io().mouse_pos()[0] - g.x0).round().clamp(0.0, ticks.saturating_sub(1) as f32) as u32;
        let mut all = live.clone();
        all.push((t, t + BLOCK));
        actions.push(Action::Cinematic(CinematicAction::CurveSet {
            recording: e.recording.clone(),
            channel: c.name.clone(),
            keys: edit::from_spans(&all, ticks),
        }));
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
    // Only while the actor's lanes are open: the editor follows them, on
    // the cue they show.
    let Some((actor, cue)) = tracks.iter().find_map(|t| {
        cue_of(app, t)
            .filter(|c| state.open.contains(&t.name.to_ascii_lowercase()) && c.recording.eq_ignore_ascii_case(&recording))
            .map(|c| (t.name.clone(), c))
    }) else {
        return;
    };
    let Some(e) = load_cue(app, &actor, &cue) else {
        return;
    };
    // The editor draws the clip's own ticks, from where its cue starts.
    let marks = local_marks(g.marks, e.start);
    let g = &g.clip(e.start, &marks);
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
        actions.push(Action::Cinematic(CinematicAction::Undo { redo: false }));
    }
    ui.same_line();
    if controls::ghost(ui, "Redo", "cv-redo") {
        actions.push(Action::Cinematic(CinematicAction::Undo { redo: true }));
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
            dl.add_rect([a, top], [z, top + EDITOR], theme::faded(theme::CANVAS, 0.4)).filled(true).build();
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
                let picked = edit::moved_ticks(&was.keys, &group, i64::from(to) - i64::from(k.tick), ticks);
                actions.push(Action::Cinematic(CinematicAction::CurveDraft {
                    recording: e.recording.clone(),
                    channel: name.clone(),
                    keys,
                    picked: Some(picked),
                }));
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
    if ui.is_item_deactivated() && !moved(ui) && grabbed.is_some() {
        // Dragged out and back to the press: no write, and nothing left to
        // be committed by the next action.
        actions.push(Action::Cinematic(CinematicAction::CurveCancel));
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
    // Delete removes the picked keys, once: the editor is on screen with
    // keys picked, the pointer is over this window, no text field, popup or
    // drag has the keyboard and the key is a press, not a repeat.
    let over = ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS);
    if delete_pressed(ui, over, app.pairing.input.captured()) && !none {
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
            // Under the pointer a key grows and an eased one shows its
            // handles, flat across it as smoothstep leaves and lands.
            let hot = (mouse[0] - x).abs() <= GRAB && (mouse[1] - y).abs() <= GRAB;
            if hot && k.interp == Interp::Smooth {
                for dx in [-14.0, 14.0] {
                    dl.add_line([x, y], [x + dx, y], theme::faded(c, 0.7)).thickness(1.0).build();
                    dl.add_circle([x + dx, y], 2.5, c).filled(true).build();
                }
            }
            lanes_ui::key_glyph(&dl, [x, y], lanes_ui::ease_of(k.interp), if hot { 6.0 } else { 4.0 }, c);
        }
        let px = g.at(app.cinematics.playhead as f32 - e.start as f32);
        if px >= x0 && px <= x0 + w {
            dl.add_line([px, top], [px, top + EDITOR], theme::faded(theme::TEXT, 0.5)).build();
        }
    }
    drop(dl);
    ui.set_cursor_screen_pos([g.origin_x, top + EDITOR + 6.0]);
    ui.dummy([1.0, 1.0]);
}

/// One press shared by recording, motion and mouth tracks. The caller
/// supplies its exact hit area, which can be smaller than the window.
pub(super) fn delete_pressed(ui: &Ui, over: bool, captured: bool) -> bool {
    (ui.is_key_pressed_with_repeat(Key::Delete, false)
        || ui.is_key_pressed_with_repeat(Key::Backspace, false))
        && shortcut_allowed(ui, over, captured, false)
}

pub(super) fn shortcut_allowed(ui: &Ui, over: bool, captured: bool, allow_shift: bool) -> bool {
    let io = ui.io();
    keyboard_is_ours(
        io.want_text_input(),
        over,
        captured,
        ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP),
        ui.is_any_item_active(),
        io.key_ctrl() || io.key_alt() || io.key_super() || (io.key_shift() && !allow_shift),
    )
}

/// A track may itself be the active item during a drag.
pub(super) fn pointer_allowed(ui: &Ui, captured: bool) -> bool {
    !captured && !ui.io().want_text_input()
        && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
}

/// Whether a keyboard shortcut of the timeline may act: the pointer is
/// over it, and no text field, popup, game capture, drag in progress or
/// modifier has the key.
pub fn keyboard_is_ours(text: bool, hovered: bool, captured: bool, popup: bool, dragging: bool, modifier: bool) -> bool {
    hovered && !text && !captured && !popup && !dragging && !modifier
}

/// A whole-channel replacement.
fn set(e: &Expanded, channel: &str, keys: Vec<CKey>) -> Action {
    Action::Cinematic(CinematicAction::CurveSet { recording: e.recording.clone(), channel: channel.to_owned(), keys })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clip cued at scene tick 300 draws its tick 10 where the scene's
    /// 310 is, and its marks are the scene's from its start on.
    #[test]
    fn a_clip_draws_where_its_cue_starts() {
        let view = View { zoom: 2.0, pan: 100.0, ..View::default() };
        let clip = local_view(view, 300);
        assert_eq!(clip.x(10.0), view.x(310.0));
        assert_eq!(clip.tick(view.x(310.0)), 10.0);
        assert_eq!(local_view(view, 0), view);
        assert_eq!(local_marks(&[0, 150, 300, 360, 600], 300), [0, 60, 300]);
    }

    /// Delete and the other shortcuts act only when the pointer is over the
    /// timeline and nothing else has the keyboard.
    #[test]
    fn the_keyboard_is_the_timelines_only_when_nothing_else_has_it() {
        assert!(keyboard_is_ours(false, true, false, false, false, false));
        for (text, hovered, captured, popup, dragging, modifier) in [
            (true, true, false, false, false, false),
            (false, false, false, false, false, false),
            (false, true, true, false, false, false),
            (false, true, false, true, false, false),
            (false, true, false, false, true, false),
            (false, true, false, false, false, true),
        ] {
            assert!(!keyboard_is_ours(text, hovered, captured, popup, dragging, modifier));
        }
    }
}
