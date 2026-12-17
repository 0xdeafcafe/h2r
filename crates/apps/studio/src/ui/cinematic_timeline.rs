//! The Cinematics timeline (docs/apps/studio/cinematics.md, "The
//! timeline panel"), drawn as a non-linear editor's: the overview bar
//! (`cinematic_marks::overview`), a pinned ruler of times that adapt to the
//! zoom ([`timeline::ruler_label_in`]) with the markers' strip, the work
//! area's bar and the playhead's handle, then one track a row
//! (`app::cinematics::timeline::tracks`) in a pane of its own under it.
//! Each track has a header (collapse, its icon, its name, a fold-out arrow,
//! solo, mute and lock, [`header_parts`]; the switches show while on or
//! under the pointer); its items draw as clips with names ([`clip`]): a
//! shot is a camera clip with its cut style, a line a dialogue clip, a call
//! a compact chip that opens under the pointer, and each says what it is,
//! when and for how long on hover ([`tip_rows`]). The Camera track folds
//! out into its property lanes (`cinematic_lanes`). Empty tracks are slim
//! rows; open tracks grow to fill the drawer ([`fill_rows`]). Items that
//! start at one tick stack, a sub-row each ([`levels`]). A click picks an
//! item for the inspector and focuses it; a drag moves a call by where it
//! was grabbed (snapping its start to the other items' edges, the markers
//! and the ruler) or a shot's right edge (its length), unless its track is
//! locked. The pointer over the ruler or the tracks skims
//! (`CinematicAction::Skim`). A pinch, or Ctrl or Cmd and the wheel, zoom
//! about the pointer; Shift and the wheel, the side wheel or the middle
//! button pan; Shift and a drag on the ruler, or I and O, set the in and
//! out range.
//!
//! The page (`super::cinematics::document`) reads `&App` and pushes
//! [`CinematicAction`]s; the geometry is [`timeline::View`]'s and the
//! layout's pure functions here, so the tests read it without a window.
//! Collapse, solo, mute and lock are the panel's own (per track, for the
//! session): mute dims a track and leaves its items out of snapping and
//! of the transport's key steps, solo does that to every track not
//! soloed; lock stops its drags.
use std::cell::RefCell;
use std::collections::HashSet;

use dear_imgui_rs::{DrawListMut, Key, MouseButton, MouseCursor, Ui, WindowFlags, WindowHoveredFlags};
use scenario_edit::{BlockKind, Role};

use crate::app::cinematics::set_piece::edit::CutStyle;
use crate::app::cinematics::timeline::{self, Item, Kind, Target, Track, View};
use crate::app::cinematics::{CinematicAction, CinematicsTool, MENU_SCRIPT};
use crate::app::{Action, App, Selection};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, icon};

use super::cinematic_curves as curves_ui;
use super::cinematic_lanes as lanes_ui;
use super::cinematic_marks as marks_ui;
use super::cinematics::clock;
use super::controls::{self, Mark};

/// The track headers' width.
pub const HEAD: f32 = 196.0;
/// The ruler's height: its labels and ticks, the markers' strip and the
/// work area's bar ([`RULER_LABELS`], [`RULER_MARKS`]).
pub const RULER: f32 = 44.0;
/// Where the ruler's markers' strip starts, from its top.
pub const RULER_LABELS: f32 = 22.0;
/// Where the work area's bar starts, from the ruler's top.
pub const RULER_MARKS: f32 = 38.0;

/// The ruler's height for the shown cutscene: the markers' strip only while
/// it has markers, so no empty band sits between the times and the tracks.
pub fn ruler_h(tool: &CinematicsTool) -> f32 {
    if tool.markers_shown().is_empty() { RULER - (RULER_MARKS - RULER_LABELS) } else { RULER }
}
const TRACK: f32 = 26.0;
/// How tall the tracks pane's foot fades while more tracks are below.
const FOOT_FADE: f32 = 16.0;
/// An actor's row: taller, for its badge.
const ACTOR: f32 = 30.0;
/// A collapsed or empty track's row.
pub const SLIM: f32 = 16.0;
/// The most an open track grows to fill the drawer, as a share of its own
/// height.
pub const GROW: f32 = 1.75;
/// A further item's sub-row, under a track's first row.
const STACK: f32 = 18.0;
/// A call's chip: this wide until the pointer opens it.
pub const CHIP: f32 = 8.0;
/// A clip's label inset, after its 3-point edge.
pub const PAD: f32 = 6.0;
/// The solid edge at a clip's start: where its tick is.
const EDGE: f32 = 3.0;
/// The narrowest a clip with a length draws.
const MIN_BAR: f32 = 4.0;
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

/// Whether `t` is the document's Lighting track (`Lighting`, or
/// `Lighting (none)` while the script has no lighting call).
fn is_lighting(t: &Track) -> bool {
    t.kind == Kind::Calls && t.name.starts_with("Lighting")
}

/// A track's icon in its header, and its colour.
pub fn track_mark(t: &Track) -> (Mark, [f32; 4]) {
    match t.kind {
        Kind::Camera => (Mark::Font(icon::FILM), theme::ACCENT),
        Kind::Actor => (Mark::Font(icon::USERS), theme::TEXT),
        Kind::Dialogue => (Mark::Drawn(ToolGlyph::Speech), theme::OK),
        Kind::Sound => (Mark::Font(icon::SOUND), TEAL),
        Kind::Points => (Mark::Font(icon::CROSSHAIR), theme::ACCENT),
        Kind::Calls if is_lighting(t) => (Mark::Drawn(ToolGlyph::Sun), theme::WARN),
        Kind::Calls if t.name == "Helpers" => (Mark::Font(icon::SCROLL), theme::DIM),
        Kind::Calls => (Mark::Font(icon::TERMINAL), theme::DIM),
    }
}

/// The name a track's header shows: `Lighting (none)` is `Lighting`, its
/// emptiness said by the slim row.
pub fn track_title(t: &Track) -> &str {
    if is_lighting(t) { "Lighting" } else { &t.name }
}

/// Whether a track's items draw as compact chips (calls), not named clips.
pub fn chips(t: &Track) -> bool {
    t.kind == Kind::Calls && !is_lighting(t)
}

// ---------------------------------------------------------------------
// A track's switches: collapsed, soloed, muted, locked.

/// The panel's switches for one track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Switches {
    pub collapsed: bool,
    pub soloed: bool,
    pub muted: bool,
    pub locked: bool,
}

impl Switches {
    /// Whether the track is left out: muted, or another track is soloed
    /// and it is not (`any_solo`).
    pub fn quiet(self, any_solo: bool) -> bool {
        self.muted || (any_solo && !self.soloed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    Collapsed,
    Soloed,
    Muted,
    Locked,
}

/// The switches set, by track ([`track_key`]), and a ruler drag that is
/// setting the range: the tick it started at.
#[derive(Default)]
struct PanelState {
    collapsed: HashSet<String>,
    soloed: HashSet<String>,
    muted: HashSet<String>,
    locked: HashSet<String>,
    range_from: Option<u32>,
    /// The tick the ruler's right-click menu was opened at.
    menu_at: Option<u32>,
    /// The pick the view last went to ([`View::reveal`]): a new pick of a
    /// shot brings it and the playhead into view once.
    revealed: Option<Target>,
}

thread_local! {
    static STATE: RefCell<PanelState> = RefCell::default();
}

/// A track's key in the switches: its kind and its name without case
/// (Lighting keeps one key with or without calls).
pub fn track_key(t: &Track) -> String {
    format!("{}:{}", t.kind.name(), track_title(t).to_ascii_lowercase())
}

/// The switches of track `t`.
pub fn switches(t: &Track) -> Switches {
    let k = track_key(t);
    STATE.with(|s| {
        let s = s.borrow();
        Switches {
            collapsed: s.collapsed.contains(&k),
            soloed: s.soloed.contains(&k),
            muted: s.muted.contains(&k),
            locked: s.locked.contains(&k),
        }
    })
}

fn flip(t: &Track, which: Switch) {
    let k = track_key(t);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let set = match which {
            Switch::Collapsed => &mut s.collapsed,
            Switch::Soloed => &mut s.soloed,
            Switch::Muted => &mut s.muted,
            Switch::Locked => &mut s.locked,
        };
        if !set.remove(&k) {
            set.insert(k);
        }
    });
}

/// Whether any of `tracks` is soloed.
pub fn any_solo(tracks: &[Track]) -> bool {
    tracks.iter().any(|t| switches(t).soloed)
}

/// The item edges of the tracks that are not left out (muted, or not
/// soloed while another is), and `markers`: what a drag snaps to and the
/// transport's previous and next key step between.
pub fn key_marks(tracks: &[Track], markers: &[u32]) -> Vec<u32> {
    let solo = any_solo(tracks);
    let live: Vec<Track> = tracks.iter().filter(|t| !switches(t).quiet(solo)).cloned().collect();
    let mut m = timeline::marks(&live);
    m.extend_from_slice(markers);
    m.sort_unstable();
    m.dedup();
    m
}

// ---------------------------------------------------------------------
// The layout, as numbers.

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

/// How tall track `t` draws before the drawer's room is shared out: its
/// first row and a sub-row for each level its items stack to; a slim row
/// when it is empty or `collapsed`.
pub fn height(t: &Track, collapsed: bool) -> f32 {
    if collapsed || t.items.is_empty() {
        return SLIM;
    }
    let deepest = levels(t).into_iter().max().unwrap_or(0);
    base(t) + STACK * deepest as f32
}

/// The tracks' heights grown to fill `room`: the open tracks (`grow`)
/// share what the `natural` heights leave, each by the same factor and at
/// most [`GROW`] times its own; what is still left stays as empty grid
/// under the last track. Never shorter than `natural`.
pub fn fill_rows(natural: &[f32], grow: &[bool], room: f32) -> Vec<f32> {
    let total: f32 = natural.iter().sum();
    let growing: f32 = natural.iter().zip(grow).filter(|(_, g)| **g).map(|(h, _)| *h).sum();
    let spare = room - total;
    if spare.is_nan() || spare <= 0.0 || growing <= 0.0 {
        return natural.to_vec();
    }
    let k = (1.0 + spare / growing).min(GROW);
    natural.iter().zip(grow).map(|(h, g)| if *g { (h * k).floor().max(*h) } else { *h }).collect()
}

/// The `[top, height]` of level `level` of a track drawn from `y` whose
/// first row is `first` tall.
pub fn level_row(y: f32, first: f32, level: usize) -> [f32; 2] {
    match level {
        0 => [y, first],
        n => [y + first + STACK * (n - 1) as f32, STACK],
    }
}

/// The first row of a track drawn `h` tall: what its stacked sub-rows
/// leave.
pub fn first_row(t: &Track, h: f32) -> f32 {
    let deepest = levels(t).into_iter().max().unwrap_or(0);
    (h - STACK * deepest as f32).max(STACK)
}

/// For each item of `t`, the start of the next item after it on its own
/// sub-row (`levels`): where a clip with no length of its own must stop.
pub fn next_on_row(t: &Track, levels: &[usize]) -> Vec<Option<u32>> {
    t.items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            t.items
                .iter()
                .enumerate()
                .filter(|(j, o)| *j != i && levels.get(*j) == levels.get(i) && o.start > it.start)
                .map(|(_, o)| o.start)
                .min()
        })
        .collect()
}

/// Where one item draws, in screen points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub a: f32,
    pub z: f32,
    /// It has a length of its own; else it is a mark at `a`, its bar only
    /// as long as its name (or a chip).
    pub timed: bool,
    /// Its name fits inside.
    pub label: bool,
}

/// The clip of an item from `a` to `z` (its start's and end's x; `timed`
/// when it has a length of its own). A mark's bar is as long as its name
/// (`name_w`) and stops short of the next item on its row (`next`, an x);
/// a `chip` is [`CHIP`] wide. Never narrower than a chip, or than
/// [`MIN_BAR`] for a timed clip.
pub fn clip(a: f32, z: f32, timed: bool, next: Option<f32>, name_w: f32, chip: bool) -> Clip {
    if timed {
        let z = z.max(a + MIN_BAR);
        return Clip { a, z, timed, label: z - a - EDGE - 2.0 * PAD >= 18.0 };
    }
    let want = if chip { CHIP } else { name_w + EDGE + 2.0 * PAD };
    let room = next.map_or(f32::INFINITY, |n| n - a - 2.0);
    let w = want.min(room).max(CHIP);
    Clip { a, z: a + w, timed, label: !chip && w - EDGE - 2.0 * PAD >= 18.0 }
}

/// A chip opened under the pointer: as wide as its name, over its
/// neighbours.
pub fn opened(a: f32, name_w: f32) -> [f32; 2] {
    [a, a + EDGE + name_w + 2.0 * PAD]
}

/// The parts of a track's header, as runs from its left edge: the
/// collapse chevron, the icon, the name (which picks an actor), the
/// fold-out arrow to an actor's curves (`cinematic_curves::toggle`) or the
/// camera's lanes (`cinematic_lanes::toggle`), at `HEAD - 76`, then solo,
/// mute and lock. No two overlap: one press, one owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderParts {
    pub chevron: (f32, f32),
    pub icon: (f32, f32),
    pub name: (f32, f32),
    pub arrow: Option<(f32, f32)>,
    pub solo: (f32, f32),
    pub mute: (f32, f32),
    pub lock: (f32, f32),
}

/// Where the fold-out arrow starts, from a header's right edge.
pub const ARROW_FROM_RIGHT: f32 = 76.0;

/// [`HeaderParts`] of a header with the fold-out `arrow` or without.
pub fn header_parts(arrow: bool) -> HeaderParts {
    HeaderParts {
        chevron: (2.0, 16.0),
        icon: (18.0, 36.0),
        name: (38.0, if arrow { HEAD - ARROW_FROM_RIGHT - 2.0 } else { HEAD - 62.0 }),
        arrow: arrow.then_some((HEAD - ARROW_FROM_RIGHT, HEAD - ARROW_FROM_RIGHT + 14.0)),
        solo: (HEAD - 60.0, HEAD - 42.0),
        mute: (HEAD - 40.0, HEAD - 22.0),
        lock: (HEAD - 20.0, HEAD - 2.0),
    }
}

// ---------------------------------------------------------------------
// The panel.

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

/// The cutscene's length on the timeline: the script's, or the set
/// piece's when it reads longer.
pub(super) fn length(tool: &CinematicsTool) -> u32 {
    tool.length().max(1)
}

/// The marks the transport's key steps and a drag's snapping use: the
/// edges of the tracks not left out, and the markers.
pub(super) fn transport_marks(tool: &CinematicsTool, tracks: &[Track]) -> Vec<u32> {
    let markers: Vec<u32> = tool.markers_shown().iter().map(|m| m.tick).collect();
    key_marks(tracks, &markers)
}

/// The overview bar and the ruler, pinned, and under them the tracks (and
/// an expanded recording's lanes, the camera's lanes and the curve editor)
/// in a pane that fills the room the window has. The pointer over the
/// ruler or the tracks skims; a trackpad pinch over them zooms. The
/// document's timeline is this one.
pub(super) fn canvas(ui: &Ui, app: &App, tracks: &[Track], actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    if tool.row().is_none() {
        return;
    }
    let ticks = length(tool);
    let avail = ui.content_region_avail();
    // The ruler and the tracks are one width: the tracks' pane keeps its
    // scrollbar's lane whether it shows or not, and the ruler leaves the
    // same lane at its right, so a tick sits at one x in both.
    let lane = ui.clone_style().scrollbar_size();
    let width = (avail[0] - HEAD - lane).max(120.0);
    let mut view = tool.view;
    if !view.ready() {
        view.fit(ticks, width);
        actions.push(Action::Cinematic(CinematicAction::View(view)));
    } else {
        // Never before 0 s or past the end, whatever the view was kept from.
        let held = view.clamped(ticks, width);
        if held != view {
            view = held;
            actions.push(Action::Cinematic(CinematicAction::View(view)));
        }
    }
    // A shot newly picked (here, in the outline or by an agent) comes into
    // view with the playhead: both, and its end too when the view has room.
    let fresh = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let fresh = s.revealed != tool.picked;
        s.revealed = tool.picked.clone();
        fresh
    });
    if fresh
        && view.ready()
        && let Some(Target::Shot(i, _)) = &tool.picked
        && let Some(shot) = tool.piece().and_then(|p| p.shots.get(*i))
    {
        let (start, end) = (shot.start, shot.start + shot.ticks);
        let (lo, hi) = (start.min(tool.playhead), start.max(tool.playhead));
        let room = width / view.zoom * 0.9;
        let hi = if (end.max(hi) - lo) as f32 <= room { end.max(hi) } else { hi };
        let mut v = view;
        v.reveal(lo, hi, ticks, width);
        if v != view {
            view = v;
            actions.push(Action::Cinematic(CinematicAction::View(view)));
        }
    }
    let marks = transport_marks(tool, tracks);
    let origin = ui.cursor_screen_pos();
    let open = tracks.iter().any(|t| t.items.iter().any(|i| i.open));
    let teal = tracks
        .iter()
        .filter(|t| t.kind == Kind::Actor)
        .any(|t| t.items.iter().any(|i| i.end > i.start && curves_ui::item_readable(app, i)));
    marks_ui::overview(ui, tool, tracks, &view, origin, width, ticks, actions);
    let ruler_at = [origin[0], origin[1] + marks_ui::OVERVIEW];
    let rh = ruler_h(tool);
    ruler(ui, tool, &view, ruler_at, width, ticks, &marks, (open, teal), actions);
    ui.set_cursor_screen_pos([origin[0], ruler_at[1] + rh]);
    let body_h = (avail[1] - rh - marks_ui::OVERVIEW).max(SLIM);
    // Ctrl or Shift and the wheel are the timeline's zoom and pan, not
    // the pane's scroll.
    let io = ui.io();
    let flags = if io.key_ctrl() || io.key_super() || io.key_shift() {
        WindowFlags::NO_SCROLL_WITH_MOUSE
    } else {
        WindowFlags::empty()
    };
    // The pane scrolls up and down only: the timeline's own pan moves it
    // sideways, so the headers never slide out under the pane's edge
    // (its content is the lane narrower than it, and a sideways wheel
    // that scrolled it anyway is undone).
    let size = [avail[0].max(HEAD + 120.0 + lane), body_h];
    theme::placed_pane(ui, "##tl-tracks", ui.cursor_screen_pos(), size, flags, dear_imgui_rs::ChildFlags::NONE, || {
        if ui.scroll_x() != 0.0 {
            ui.set_scroll_x(0.0);
        }
        body(ui, app, tracks, &view, ticks, width, body_h, &marks, actions);
        // More tracks below: the foot fades out, so the top of a row cut
        // by the pane's edge (a call's chip) is not a stray sliver.
        if ui.scroll_max_y() - ui.scroll_y() > 1.0 {
            let (p, s) = (ui.window_pos(), ui.window_size());
            let foot = p[1] + s[1];
            theme::paint().add_rect_down([p[0], foot - FOOT_FADE], [p[0] + s[0] - lane, foot], theme::faded(theme::CANVAS, 0.0), theme::CANVAS);
        }
    });
    let x0 = origin[0] + HEAD;
    let rect = [[x0, ruler_at[1]], [x0 + width, ruler_at[1] + rh + body_h]];
    // A pinch over the ruler or the tracks zooms about the pointer.
    if ui.is_window_hovered_with_flags(WindowHoveredFlags::CHILD_WINDOWS) && ui.is_mouse_hovering_rect(rect[0], rect[1]) {
        let pinch = super::interact::pinch_take();
        if pinch != 0.0 {
            let mut next = view;
            next.zoom_at(timeline::pinch_factor(pinch), ui.io().mouse_pos()[0] - x0, ticks, width);
            if next != view {
                actions.push(Action::Cinematic(CinematicAction::View(next)));
            }
        }
    }
    marks_ui::skim(ui, tool, &view, x0, width, rect, ticks, actions);
}

/// The ruler at `at`: the legend in the corner over the headers, then
/// times that adapt to the zoom (written as the transport writes them,
/// `View::time`), the markers' strip and the work area's bar (the in and
/// out range), the skim's ghost and the playhead's handle. A click or a
/// drag scrubs; Shift and a drag set the range, its ends drag; a right
/// click offers the range's verbs and a marker.
#[allow(clippy::too_many_arguments)]
fn ruler(
    ui: &Ui,
    tool: &CinematicsTool,
    view: &View,
    at: [f32; 2],
    width: f32,
    ticks: u32,
    marks: &[u32],
    (open, teal): (bool, bool),
    actions: &mut Vec<Action>,
) {
    let x0 = at[0] + HEAD;
    let rh = ruler_h(tool);
    let (top, bot) = (at[1], at[1] + rh);
    let (labels_bot, marks_bot) = (top + RULER_LABELS, bot - (RULER - RULER_MARKS));
    let px = |tick: f32| x0 + view.x(tick);
    let range = tool.view.range.and_then(|r| timeline::clamp_range(r, ticks));
    {
        let dl = ui.get_window_draw_list();
        dl.add_rect([at[0], top], [x0, bot], theme::RAISED).filled(true).build();
        dl.add_rect([x0, top], [x0 + width, bot], theme::CANVAS).filled(true).build();
        let _clip = dl.push_clip_rect([x0, top], [x0 + width, bot], true);
        // The work area: the in and out range, else the whole cutscene.
        let (wa, wz) = range.unwrap_or((0, ticks));
        let (xa, xz) = (px(wa as f32), px(wz as f32));
        if range.is_some() {
            dl.add_rect([xa, top], [xz, bot], theme::faded(theme::ACCENT, 0.10)).filled(true).build();
            dl.add_rect([xa, marks_bot + 1.0], [xz, bot - 1.0], theme::faded(theme::ACCENT, 0.7)).rounding(theme::control_r(2.0)).filled(true).build();
            for (x, dir) in [(xa, 1.0), (xz, -1.0)] {
                dl.add_line([x, top + 2.0], [x, bot], theme::ACCENT).thickness(2.0).build();
                dl.add_line([x, top + 2.0], [x + 5.0 * dir, top + 2.0], theme::ACCENT).thickness(2.0).build();
            }
        } else {
            dl.add_rect([xa, marks_bot + 1.0], [xz, bot - 1.0], theme::faded(theme::TEXT, 0.12)).rounding(theme::control_r(2.0)).filled(true).build();
        }
        let (major, minor) = timeline::ruler_step(view.zoom);
        let first = (view.tick(0.0).max(0.0) as u32 / minor) * minor;
        let last = view.tick(width).max(0.0) as u32;
        let mut t = first;
        while t <= last {
            let x = px(t as f32);
            if t % major == 0 {
                dl.add_line([x, labels_bot - 10.0], [x, labels_bot], theme::RULE_STRONG).build();
                let c = if t > ticks { theme::FAINT } else { theme::DIM };
                dl.add_text([x + 3.0, top + 2.0], c, timeline::ruler_label_in(t, major, tool.view.time));
            } else {
                dl.add_line([x, labels_bot - 5.0], [x, labels_bot], theme::RULE).build();
            }
            t += minor.max(1);
        }
        dl.add_line([x0, labels_bot], [x0 + width, labels_bot], theme::faded(theme::RULE, 0.6)).build();
        // The cutscene's end.
        let end = px(ticks as f32);
        dl.add_line([end, top + 4.0], [end, bot], theme::faded(theme::TEXT, 0.5)).build();
        // The script's own end, when the set piece runs longer: a tick
        // under the times, the length past it the animations'.
        if let Some(script) = tool.script_end() {
            let x = px(script as f32);
            dl.add_line([x, labels_bot - 12.0], [x, bot], theme::WARN).thickness(2.0).build();
        }
        dl.add_line([at[0], bot], [x0 + width, bot], theme::RULE_STRONG).build();
        dl.add_line([x0, top], [x0, bot], theme::RULE).build();
    }
    legend(ui, at, rh, open, teal);

    // The range's ends drag first: they own the pointer over them.
    if let Some((a, z)) = range {
        for (which, tick) in [(0_usize, a), (1, z)] {
            ui.set_cursor_screen_pos([px(tick as f32) - 5.0, top]);
            ui.invisible_button(format!("##tl-range-{which}"), [10.0, rh]);
            if ui.is_item_hovered() || ui.is_item_active() {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            if ui.is_item_active() {
                let to = view.snapped(ui.io().mouse_pos()[0] - x0, marks).min(ticks);
                let next = if which == 0 { (to, z) } else { (a, to) };
                if let Some(r) = timeline::clamp_range(next, ticks)
                    && Some(r) != range
                {
                    actions.push(Action::Cinematic(CinematicAction::View(View { range: Some(r), ..tool.view })));
                }
                ui.set_tooltip(format!("{} {}", if which == 0 { "In" } else { "Out" }, timeline::time_in(to, tool.view.time)));
            } else if ui.is_item_hovered() {
                ui.set_item_tooltip("Drag to move this end of the work area (the in and out range)");
            }
        }
    }
    // The markers, then the ruler under them.
    marks_ui::ruler_markers(ui, tool, view, x0, width, [labels_bot, marks_bot], marks, actions);

    // The ruler: a click or a drag scrubs; with Shift it sets the range.
    ui.set_cursor_screen_pos([x0, top]);
    ui.invisible_button("##tl-ruler", [width, rh]);
    if let Some(script) = tool.script_end()
        && ui.is_item_hovered()
        && (ui.io().mouse_pos()[0] - px(script as f32)).abs() <= 4.0
    {
        ui.set_item_tooltip(format!(
            "The script's end, {}: its animations run on to {}",
            timeline::time_in(script, tool.view.time),
            timeline::time_in(ticks, tool.view.time)
        ));
    }
    let under =|| view.tick(ui.io().mouse_pos()[0] - x0).round().clamp(0.0, ticks as f32) as u32;
    if ui.is_item_activated() && ui.io().key_shift() {
        STATE.with(|s| s.borrow_mut().range_from = Some(under()));
    }
    let from = STATE.with(|s| s.borrow().range_from);
    if ui.is_item_active() && ui.is_mouse_down(MouseButton::Left) {
        match from {
            Some(f) => {
                let to = view.snapped(ui.io().mouse_pos()[0] - x0, marks).min(ticks);
                let r = timeline::clamp_range((f, to), ticks);
                if r.is_some() && r != tool.view.range {
                    actions.push(Action::Cinematic(CinematicAction::View(View { range: r, ..tool.view })));
                }
            }
            None => {
                let tick = under();
                if tick != tool.playhead {
                    actions.push(Action::Cinematic(CinematicAction::Scrub(tick)));
                }
            }
        }
    }
    // A scrub ends where it was let go; a range drag ends with nothing to land.
    if ui.is_item_deactivated() && STATE.with(|s| s.borrow_mut().range_from.take()).is_none() {
        actions.push(Action::Cinematic(CinematicAction::ScrubEnd));
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Drag to scrub; Shift-drag sets the work area; M adds a marker; right-click for more");
    }
    if ui.is_item_clicked_with_button(MouseButton::Right) {
        STATE.with(|s| s.borrow_mut().menu_at = Some(under()));
        ui.open_popup("##tl-ruler-menu");
    }
    if let Some(_menu) = crate::ui::controls::begin_popup_below(ui, "##tl-ruler-menu") {
        let at = STATE.with(|s| s.borrow().menu_at).unwrap_or(tool.playhead);
        if theme::MenuEntry::new(&format!("Add a marker at {}##tl-marker-add", timeline::time_in(at, tool.view.time))).icon(icon::BOOKMARK_PLUS).show(ui) {
            actions.push(Action::Cinematic(CinematicAction::MarkerAdd { tick: at, name: None }));
        }
        ui.separator();
        range_items(ui, tool, ticks, actions);
    }

    // The skim's ghost and the playhead's handle, over the range.
    let dl = ui.get_window_draw_list();
    marks_ui::ghost(ui, &dl, tool, view, x0, width, [top, bot], true);
    let x = px(tool.playhead as f32);
    if x >= x0 - 7.0 && x <= x0 + width + 7.0 {
        let c = if tool.take.is_some() { LIVE } else { theme::ACCENT };
        let _clip = dl.push_clip_rect([x0 - 7.0, top], [x0 + width + 7.0, bot], true);
        let shape = vec![
            [x - 6.0, top + 3.0],
            [x + 6.0, top + 3.0],
            [x + 6.0, top + 13.0],
            [x, top + 19.0],
            [x - 6.0, top + 13.0],
        ];
        dl.add_polyline(shape, c).filled(true).build();
        dl.add_line([x, top + 19.0], [x, bot], c).thickness(1.5).build();
    }
}

/// The range's verbs: in and out at the playhead, clear (the ruler's
/// right-click menu and the transport's View menu).
pub(super) fn range_items(ui: &Ui, tool: &CinematicsTool, ticks: u32, actions: &mut Vec<Action>) {
    let at = tool.playhead.min(ticks);
    let (a, z) = tool.view.range.unwrap_or((0, ticks));
    let set = |r: Option<(u32, u32)>| Action::Cinematic(CinematicAction::View(View { range: r, ..tool.view }));
    let in_ok = timeline::clamp_range((at, z), ticks).filter(|_| at < z);
    let out_ok = timeline::clamp_range((a, at), ticks).filter(|_| at > a);
    let why = in_ok.is_none().then_some("Move the playhead before the out point first");
    if theme::menu_item(ui, "Set in at the playhead (I)##tl-in", None, false, why) {
        actions.push(set(in_ok));
    }
    let why = out_ok.is_none().then_some("Move the playhead after the in point first");
    if theme::menu_item(ui, "Set out at the playhead (O)##tl-out", None, false, why) {
        actions.push(set(out_ok));
    }
    let why = tool.view.range.is_none().then_some("No in or out point is set");
    if theme::menu_item(ui, "Clear in and out (X)##tl-clear", None, false, why) {
        actions.push(set(None));
    }
}

/// The corner over the headers: what the timeline's marks mean, as
/// swatches that explain themselves on hover. Only the marks the shown
/// cutscene has.
fn legend(ui: &Ui, at: [f32; 2], rh: f32, open: bool, teal: bool) {
    let (top, h) = (at[1] + 6.0, rh - 12.0);
    let mut x = at[0] + 8.0;
    if open {
        {
            let dl = ui.get_window_draw_list();
            dl.add_rect([x, top], [x + 22.0, top + h], theme::faded(theme::DIM, 0.45)).rounding(theme::control_r(2.0)).filled(true).build();
            for (p, q) in hatch([x, top], [x + 22.0, top + h], 4.0) {
                dl.add_line(p, q, theme::faded(INK, 0.6)).build();
            }
            dl.add_text([x + 27.0, at[1] + (rh - ui.text_line_height()) * 0.5], theme::DIM, "~");
        }
        ui.set_cursor_screen_pos([x, at[1]]);
        ui.invisible_button("##tl-legend-open", [40.0, rh]);
        if ui.is_item_hovered() {
            ui.set_item_tooltip(
                "Hatched: approximate; an untimed wait or a branch comes first: its tick is a lower bound",
            );
        }
        x += 46.0;
    }
    if teal {
        {
            let dl = ui.get_window_draw_list();
            dl.add_rect([x, top], [x + 22.0, top + h], theme::faded(theme::WARN, 0.8)).rounding(theme::control_r(2.0)).filled(true).build();
            dl.add_line([x, top + h - 1.0], [x + 22.0, top + h - 1.0], TEAL).thickness(2.0).build();
        }
        ui.set_cursor_screen_pos([x, at[1]]);
        ui.invisible_button("##tl-legend-curves", [26.0, rh]);
        if ui.is_item_hovered() {
            ui.set_item_tooltip("Teal underline: a recording whose channels edit as curves (its header's arrow opens them)");
        }
    }
}

/// The tracks from the cursor: headers, clips, the props, the playhead,
/// and the room left as grid down to the pane's foot; then the curve
/// editor. Empty canvas: a click scrubs and clears the pick; the wheel
/// zooms and pans.
#[allow(clippy::too_many_arguments)]
fn body(
    ui: &Ui,
    app: &App,
    tracks: &[Track],
    view: &View,
    ticks: u32,
    width: f32,
    room: f32,
    marks: &[u32],
    actions: &mut Vec<Action>,
) {
    let tool = &app.cinematics;
    let origin = ui.cursor_screen_pos();
    let x0 = origin[0] + HEAD;
    let top = origin[1];
    let at = |tick: f32| x0 + view.x(tick);
    let props = props(app);
    // An actor's recording folded out into its channel lanes.
    let lanes = curves_ui::expanded(app, tracks);
    let camera_open = lanes_ui::open() && tracks.iter().any(|t| t.kind == Kind::Camera && !t.items.is_empty() && !switches(t).collapsed);
    let lanes_h: f32 = lanes.iter().flatten().map(curves_ui::lanes_height).sum::<f32>() + lanes_ui::height(camera_open);
    let sw: Vec<Switches> = tracks.iter().map(switches).collect();
    let solo = sw.iter().any(|s| s.soloed);
    let natural: Vec<f32> = tracks.iter().zip(&sw).map(|(t, s)| height(t, s.collapsed)).collect();
    let grow: Vec<bool> = tracks.iter().zip(&sw).map(|(t, s)| !s.collapsed && !t.items.is_empty()).collect();
    // The curve editor takes the room under the tracks while it is open.
    let editing = tool.curves.channel.is_some();
    let fixed = lanes_h + TRACK * props.len() as f32;
    let heights = fill_rows(&natural, &grow, if editing { 0.0 } else { room - fixed });
    let content = heights.iter().sum::<f32>() + fixed;
    let bottom = top + content.max(room);
    let range = tool.view.range.and_then(|r| timeline::clamp_range(r, ticks));
    let dl = ui.get_window_draw_list();

    // The header column, the canvas, the cutscene's extent, the range and
    // the grid, all the way down.
    dl.add_rect([origin[0], top], [x0, bottom], theme::RAISED).filled(true).build();
    dl.add_rect([x0, top], [x0 + width, bottom], theme::INPUT).filled(true).build();
    {
        let _clip = dl.push_clip_rect([x0, top], [x0 + width, bottom], true);
        let (a, z) = (at(0.0).max(x0), at(ticks as f32).min(x0 + width));
        if z > a {
            dl.add_rect([a, top], [z, bottom], theme::CANVAS).filled(true).build();
        }
        if let Some((ra, rz)) = range {
            // Outside the range is shaded, as play skips it.
            let shade = theme::faded(INK, 0.35);
            dl.add_rect([x0, top], [at(ra as f32), bottom], shade).filled(true).build();
            dl.add_rect([at(rz as f32), top], [x0 + width, bottom], shade).filled(true).build();
        }
        let (major, _) = timeline::ruler_step(view.zoom);
        let first = (view.tick(0.0).max(0.0) as u32 / major) * major;
        let last = view.tick(width).max(0.0) as u32;
        let mut t = first;
        while t <= last {
            let x = at(t as f32);
            dl.add_line([x, top], [x, bottom], theme::faded(theme::RULE, 0.6)).build();
            t += major.max(1);
        }
    }
    dl.add_line([x0, top], [x0, bottom], theme::RULE).build();

    let mut opened_chip: Option<(f32, [f32; 2], String, [f32; 4])> = None;
    let mut y = top;
    for (ti, t) in tracks.iter().enumerate() {
        let (h, s) = (heights[ti], sw[ti]);
        let camera = t.kind == Kind::Camera && !t.items.is_empty();
        let arrow = !s.collapsed && (camera || curves_ui::seekable(app, t));
        header(ui, &dl, tool, t, [origin[0], y], h, s, solo, arrow, actions);
        if !s.collapsed && camera {
            if let Some(run) = header_parts(true).arrow {
                lanes_ui::toggle(ui, &dl, [origin[0], y], h, HEAD, run);
            }
        } else if !s.collapsed && !t.items.is_empty() {
            curves_ui::toggle(ui, &dl, app, t, [origin[0], y], h, HEAD, actions);
        }
        dl.add_line([origin[0], y + h], [x0 + width, y + h], theme::RULE).build();
        let clip_rect = dl.push_clip_rect([x0, y], [x0 + width, y + h], true);
        if s.collapsed {
            // Collapsed: a tick a item, so the track still says where its
            // things are.
            for item in &t.items {
                let x = at(item.start as f32);
                dl.add_line([x, y + 4.0], [x, y + h - 4.0], theme::faded(fill(item), 0.7)).thickness(2.0).build();
            }
        } else if !t.items.is_empty() {
            if t.kind == Kind::Camera && !s.locked {
                shot_edges(ui, &dl, tool, view, x0, y, h, marks, actions);
            }
            let stacked = levels(t);
            let first = first_row(t, h);
            let next = next_on_row(t, &stacked);
            let chip = chips(t);
            for (ii, item) in t.items.iter().enumerate() {
                let row = level_row(y, first, stacked[ii]);
                let next_x = next[ii].map(|n| at(n as f32));
                let geo = ItemGeo { view, x0, width, row, next_x, chip, muted: s.quiet(solo), locked: s.locked };
                if let Some(o) = item_clip(ui, &dl, tool, &geo, item, (ti, ii), marks, actions) {
                    opened_chip = Some(o);
                }
            }
            if t.kind == Kind::Actor {
                // Each cue judged alone: a recording the map holds and
                // whose stream reads (its channels edit as curves).
                for (ii, item) in t.items.iter().enumerate() {
                    if item.end <= item.start || !curves_ui::item_readable(app, item) {
                        continue;
                    }
                    let [ry, rh] = level_row(y, first, stacked[ii]);
                    let (a, z) = (at(item.start as f32), at(item.end as f32));
                    dl.add_line([a, ry + rh - 3.0], [z.max(a + 4.0), ry + rh - 3.0], TEAL).thickness(2.0).build();
                }
            }
        }
        drop(clip_rect);
        y += h;
        if camera && camera_open {
            y += lanes_ui::draw(ui, &dl, tool, view, [origin[0], x0, width], HEAD, y, ticks, actions);
        }
        if let Some(e) = &lanes[ti] {
            let geo = curves_ui::Geo { view: *view, origin_x: origin[0], x0, width, head: HEAD, marks };
            y += curves_ui::lanes(ui, &dl, app, e, &geo, y, actions);
        }
    }
    for (block, index, name, position, scale) in &props {
        prop_row(ui, &dl, view, [origin[0], x0, width], y, ticks, (*block, *index), name, *position, *scale, actions);
        y += TRACK;
    }

    // A call's chip opened under the pointer, over its neighbours.
    if let Some((a, [t, b], label, colour)) = opened_chip {
        let w = ui.calc_text_size(&label)[0];
        let [a, z] = opened(a, w);
        dl.add_rect([a, t], [z, b], theme::RAISED).rounding(theme::control_r(3.0)).filled(true).build();
        dl.add_rect([a, t], [a + EDGE, b], colour).filled(true).build();
        dl.add_rect([a, t], [z, b], theme::faded(colour, 0.8)).rounding(theme::control_r(3.0)).build();
        dl.add_text([a + EDGE + PAD, (t + b - ui.text_line_height()) * 0.5], theme::TEXT, &label);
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
    if over {
        let io = ui.io();
        let mx = io.mouse_pos()[0] - x0;
        let mut next = *view;
        if (io.key_ctrl() || io.key_super()) && io.mouse_wheel() != 0.0 {
            next.zoom_at(if io.mouse_wheel() > 0.0 { 1.25 } else { 0.8 }, mx, ticks, width);
        } else if io.key_shift() && io.mouse_wheel() != 0.0 {
            next.pan_by(io.mouse_wheel() * 40.0, ticks, width);
        } else if io.mouse_wheel_h() != 0.0 {
            next.pan_by(io.mouse_wheel_h() * 40.0, ticks, width);
        } else if ui.is_mouse_down(MouseButton::Middle) {
            next.pan_by(io.mouse_delta()[0], ticks, width);
        }
        if next != *view {
            actions.push(Action::Cinematic(CinematicAction::View(next)));
        }
    }

    // The markers, the skim's ghost and the playhead (the current-time
    // indicator) over every row.
    marks_ui::marker_lines(&dl, tool, view, x0, width, [top, bottom]);
    marks_ui::ghost(ui, &dl, tool, view, x0, width, [top, bottom], false);
    let px = at(tool.playhead as f32);
    if px >= x0 && px <= x0 + width {
        let c = if tool.take.is_some() { LIVE } else { theme::ACCENT };
        dl.add_line([px, top], [px, bottom], c).thickness(1.5).build();
    }
    // The theme's controls draw on the window's list: let it go first.
    drop(dl);
    ui.set_cursor_screen_pos([origin[0], top + content]);
    ui.dummy([1.0, 1.0]);
    let geo = curves_ui::Geo { view: *view, origin_x: origin[0], x0, width, head: HEAD, marks };
    curves_ui::editor(ui, app, tracks, &geo, actions);
}

/// The main menu's flythrough and its props, for the transport's View
/// menu: open it, or on it pin its props as tracks.
pub(super) fn menu_items(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    let on_menu = tool.row().is_some_and(|r| r.name.eq_ignore_ascii_case(MENU_SCRIPT));
    if !on_menu {
        if theme::MenuEntry::new("Open the main menu's flythrough##tl-menu").icon(icon::FILM).show(ui) {
            actions.push(Action::Cinematic(CinematicAction::OpenMenu));
        }
        return;
    }
    ui.text_disabled("Props as tracks");
    for (block, index, name) in app.cinematic_menu_props() {
        let on = tool.props.contains(&(block, index));
        let leaf = name.rsplit('\\').next().unwrap_or(&name).to_owned();
        if theme::MenuEntry::new(&format!("{leaf} ({index})##tl-prop-{index}")).checked(on).show(ui) {
            actions.push(Action::Cinematic(CinematicAction::Prop { block, index, on: !on }));
        }
    }
}

/// The outline's Actors: the shown cutscene's actors, filtered by
/// `filter`; a click picks one (Possess and Record are its verbs), the
/// possessed one says so, with Record, Release or Stop take under it.
pub(super) fn actors(ui: &Ui, app: &App, tracks: &[Track], filter: &str, actions: &mut Vec<Action>) {
    let tool = &app.cinematics;
    let cast: Vec<&Track> = tracks
        .iter()
        .filter(|t| t.kind == Kind::Actor && (filter.is_empty() || t.name.to_ascii_lowercase().contains(filter)))
        .collect();
    if cast.is_empty() {
        return;
    }
    if !theme::fold_count(ui, "Actors##cine-actors", cast.len(), true) {
        return;
    }
    for t in cast {
        let (kind, possessable) = t.actor.unwrap_or(("object", false));
        let live = tool.possessed.as_ref().is_some_and(|p| p.actor.eq_ignore_ascii_case(&t.name));
        let note = if live { "\u{2022} live" } else { badge(kind).0 };
        let picked = tool.picked.as_ref() == Some(&Target::Actor(t.name.clone()));
        let hint = if possessable { format!("{kind}: pick to possess and record") } else { kind.to_owned() };
        if super::cinematics::line(ui, &format!("##doc-actor-{}", t.name), &t.name, note, picked, false, 0.0, &hint) {
            actions.push(Action::Cinematic(CinematicAction::Pick(Some(Target::Actor(t.name.clone())))));
        }
        if live {
            match &tool.take {
                None => {
                    if controls::action(ui, "Record", "tl-record") {
                        actions.push(Action::Cinematic(CinematicAction::RecordStart));
                    }
                    ui.set_item_tooltip("Record a take from the playhead: drive the unit in the game");
                    ui.same_line();
                    if controls::ghost(ui, "Release (Esc)", "tl-release") {
                        actions.push(Action::Cinematic(CinematicAction::Release));
                    }
                }
                Some(take) => {
                    controls::note(ui, &format!("\u{2022} Recording {} from {}", take.recording, timeline::timecode(take.tick)), Some(LIVE));
                    if controls::action(ui, "Stop take", "tl-record-stop") {
                        actions.push(Action::Cinematic(CinematicAction::RecordStop));
                    }
                    ui.set_item_tooltip("Save the take as its recording and cue it at its tick");
                }
            }
        }
    }
}

/// A header's switch: its glyph, dim at rest, the text colour under the
/// pointer, the accent while on; drawn only while on or while the row is
/// under the pointer, so a quiet row stays quiet. Whether it was clicked.
#[allow(clippy::too_many_arguments)]
fn switch(ui: &Ui, id: &str, glyph: ToolGlyph, (a, z): (f32, f32), at: [f32; 2], h: f32, on: bool, row_hot: bool, tip: &str) -> bool {
    ui.set_cursor_screen_pos([at[0] + a, at[1]]);
    ui.invisible_button(id, [z - a, h]);
    let hot = ui.is_item_hovered();
    if hot {
        ui.set_item_tooltip(tip);
    }
    if on || hot || row_hot {
        let c = if on { theme::ACCENT } else if hot { theme::TEXT } else { theme::FAINT };
        controls::paint_mark(ui, &theme::paint(), Mark::Drawn(glyph), [at[0] + (a + z) * 0.5, at[1] + h * 0.5], c);
    }
    ui.is_item_clicked()
}

/// A track's header: collapse, its icon (an actor's kind badge), its name,
/// solo, mute and lock, the switches shown only while on or under the
/// pointer. `solo`: some track is soloed. `arrow`: the fold-out arrow is
/// on it.
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    tool: &CinematicsTool,
    t: &Track,
    at: [f32; 2],
    h: f32,
    s: Switches,
    solo: bool,
    arrow: bool,
    actions: &mut Vec<Action>,
) {
    let parts = header_parts(arrow && matches!(t.kind, Kind::Actor | Kind::Camera));
    let row_hot = ui.is_mouse_hovering_rect(at, [at[0] + HEAD, at[1] + h]);
    if row_hot {
        dl.add_rect(at, [at[0] + HEAD, at[1] + h], theme::faded(theme::TEXT, 0.04)).filled(true).build();
    }
    // Centred on the track while it is one row, grown or not; a track of
    // stacked rows keeps its name by its first, so a track cut by the
    // pane's foot still says what its chips are.
    let cy = at[1] + h.min(TRACK * 1.75) * 0.5;
    let empty = t.items.is_empty();
    // Collapse: only a track with something to show.
    if !empty {
        let (a, z) = parts.chevron;
        ui.set_cursor_screen_pos([at[0] + a, at[1]]);
        ui.invisible_button(format!("##tl-fold-{}", track_key(t)), [z - a, h]);
        let hot = ui.is_item_hovered();
        let dir = if s.collapsed { theme::Chevron::Right } else { theme::Chevron::Down };
        theme::chevron(dl, [at[0] + (a + z) * 0.5, cy], dir, 7.0, if hot { theme::TEXT } else { theme::DIM });
        if hot {
            ui.set_item_tooltip(if s.collapsed { "Expand this track" } else { "Collapse this track" });
        }
        if ui.is_item_clicked() {
            flip(t, Switch::Collapsed);
        }
    }
    // The icon: an actor's kind badge, else the track's glyph.
    let (ia, iz) = parts.icon;
    let ic = [at[0] + (ia + iz) * 0.5, cy];
    if let Some((kind, _)) = t.actor {
        let (letter, colour) = badge(kind);
        let live = tool.possessed.as_ref().is_some_and(|p| p.actor.eq_ignore_ascii_case(&t.name));
        let r = 8.0;
        dl.add_rect([ic[0] - r, ic[1] - r], [ic[0] + r, ic[1] + r], theme::faded(colour, 0.35))
            .rounding(theme::control_r(theme::CONTROL_R))
            .filled(true)
            .build();
        let edge = if live { LIVE } else { colour };
        dl.add_rect([ic[0] - r, ic[1] - r], [ic[0] + r, ic[1] + r], edge).rounding(theme::control_r(theme::CONTROL_R)).thickness(if live { 2.0 } else { 1.0 }).build();
        let tw = ui.calc_text_size(letter)[0];
        dl.add_text([ic[0] - tw * 0.5, cy - ui.text_line_height() * 0.5], theme::TEXT, letter);
    } else {
        let (mark, colour) = track_mark(t);
        let c = if empty { theme::FAINT } else { colour };
        controls::paint_mark(ui, &theme::paint(), mark, ic, c);
    }
    // The name; an empty track says so after it.
    let (na, nz) = parts.name;
    let title = track_title(t);
    let shown = controls::fit_text(ui, title, nz - na);
    let ink = if empty || s.quiet(solo) { theme::FAINT } else if t.kind == Kind::Actor { theme::TEXT } else { theme::DIM };
    let ty = cy - ui.text_line_height() * 0.5;
    dl.add_text([at[0] + na, ty], ink, &shown);
    if empty {
        let w = ui.calc_text_size(&shown)[0];
        if na + w + 40.0 <= nz {
            dl.add_text([at[0] + na + w + 6.0, ty], theme::faded(theme::FAINT, 0.7), "none");
        }
    }
    ui.set_cursor_screen_pos([at[0] + na, at[1]]);
    ui.invisible_button(format!("##tl-head-{}-{}", t.kind.name(), t.name), [nz - na, h]);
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
    } else if ui.is_item_hovered() && shown != title {
        ui.set_item_tooltip(title);
    }
    if empty {
        return;
    }
    let solo_tip = if s.soloed { "Unsolo: every track again" } else { "Solo: only the soloed tracks snap, step and show at full strength" };
    if switch(ui, &format!("##tl-solo-{}", track_key(t)), ToolGlyph::Solo, parts.solo, at, h, s.soloed, row_hot, solo_tip) {
        flip(t, Switch::Soloed);
    }
    let mute_tip = if s.muted { "Unmute: back in snapping and key steps" } else { "Mute: dim it and leave it out of snapping and key steps" };
    if switch(ui, &format!("##tl-mute-{}", track_key(t)), ToolGlyph::Mute, parts.mute, at, h, s.muted, row_hot, mute_tip) {
        flip(t, Switch::Muted);
    }
    let lock_tip = if s.locked { "Unlock: its clips drag again" } else { "Lock: its clips do not drag" };
    if switch(ui, &format!("##tl-lock-{}", track_key(t)), ToolGlyph::Lock, parts.lock, at, h, s.locked, row_hot, lock_tip) {
        flip(t, Switch::Locked);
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
            ui.set_tooltip(format!("Shot {}: {}", s.index, timeline::time_in(to(), tool.view.time)));
        } else if ui.is_item_hovered() {
            // The trim handle: a grip on the edge.
            dl.add_rect([end - 1.5, y + 3.0], [end + 1.5, y + h - 3.0], theme::TEXT).rounding(theme::control_r(1.0)).filled(true).build();
            ui.set_item_tooltip(format!("Shot {}: {}. Drag to retime (rewrites its sleep)", s.index, timeline::time_in(s.ticks, tool.view.time)));
        }
        if ui.is_item_deactivated() && to() != s.ticks {
            actions.push(Action::Cinematic(CinematicAction::Retime { shot: s.index, ticks: to() }));
        }
    }
}

/// Where one item's row is, and how its track draws.
struct ItemGeo<'a> {
    view: &'a View,
    x0: f32,
    width: f32,
    /// The item's sub-row: `[top, height]`.
    row: [f32; 2],
    /// The next item's start on the row, as an x.
    next_x: Option<f32>,
    chip: bool,
    muted: bool,
    locked: bool,
}

/// One item: a named clip (or a chip), and its click (pick) and drag
/// (move). A chip under the pointer is returned to be drawn open over its
/// neighbours: its start, its row's top and bottom, its name and colour.
#[allow(clippy::too_many_arguments)]
fn item_clip(
    ui: &Ui,
    dl: &DrawListMut<'_>,
    tool: &CinematicsTool,
    g: &ItemGeo<'_>,
    item: &Item,
    (ti, ii): (usize, usize),
    marks: &[u32],
    actions: &mut Vec<Action>,
) -> Option<(f32, [f32; 2], String, [f32; 4])> {
    let [y, h] = g.row;
    let timed = item.end > item.start;
    let name_w = ui.calc_text_size(&item.label)[0];
    let mut c = clip(g.x0 + g.view.x(item.start as f32), g.x0 + g.view.x(item.end as f32), timed, g.next_x, name_w, g.chip);
    if c.z < g.x0 - 2.0 || c.a > g.x0 + g.width + 2.0 {
        return None;
    }
    let picked = tool.picked.as_ref() == Some(&item.target);
    ui.set_cursor_screen_pos([c.a, y + 2.0]);
    ui.invisible_button(format!("##tl-item-{ti}-{ii}"), [(c.z - c.a).max(1.0), (h - 4.0).max(1.0)]);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    let movable = item.movable && !g.locked;
    // Others' edges: the item's own do not snap it.
    let others: Vec<u32> = marks.iter().copied().filter(|&m| m != item.start && m != item.end).collect();
    // Where the drag puts the item's start: its own place moved as far as
    // the pointer, so the point it was grabbed by stays under the pointer.
    let grab = g.view.x(item.start as f32) + ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0];
    let moving = movable && active && ui.is_mouse_dragging(MouseButton::Left);
    if moving {
        let drop = g.view.snapped(grab, &others);
        let dx = g.view.x(drop as f32) - g.view.x(item.start as f32);
        c.a += dx;
        c.z += dx;
        ui.set_tooltip(format!("{} to {}", item.label, timeline::time_in(drop, tool.view.time)));
    }
    let base = fill(item);
    let dim = if g.muted { 0.35 } else { 1.0 };
    let (t, b) = (y + 3.0, y + h - 3.0);
    let lift = if hovered || active { 1.0 } else { 0.85 };
    if c.timed {
        dl.add_rect([c.a, t], [c.z, b], theme::faded(base, lift * dim * if item.open { 0.6 } else { 1.0 }))
            .rounding(theme::control_r(3.0))
            .filled(true)
            .build();
        if item.open {
            // Inferred timing: hatched, not a measured length.
            for (p, q) in hatch_within([c.a, t], [c.z, b], HATCH, [g.x0 - h, g.x0 + g.width + h]) {
                dl.add_line(p, q, theme::faded(INK, 0.5 * dim)).build();
            }
        }
    } else {
        // A mark: a quiet bar its name long, the solid edge at its tick.
        let body = if g.chip { 0.75 } else { 0.28 };
        dl.add_rect([c.a, t], [c.z, b], theme::faded(base, body * lift * dim)).rounding(theme::control_r(3.0)).filled(true).build();
        if item.open {
            dl.add_rect([c.a, t], [c.z, b], theme::faded(base, 0.8 * dim)).rounding(theme::control_r(3.0)).build();
        }
    }
    dl.add_rect([c.a, t], [(c.a + EDGE).min(c.z), b], theme::faded(base, dim)).filled(true).build();
    let mut lead = EDGE + PAD;
    if item.what == "shot" && c.z - c.a >= 24.0 {
        style_glyph(dl, item, [c.a + EDGE + 2.0, t], b);
        lead += 10.0;
    }
    if picked {
        dl.add_rect([c.a - 1.0, t - 1.0], [c.z + 1.0, b + 1.0], theme::TEXT).rounding(theme::control_r(3.0)).thickness(2.0).build();
    }
    // A timed clip's label keeps to the part of it on screen: one whose
    // start is panned off the left reads from the canvas's edge, not cut.
    let (left, right) = if c.timed {
        ((c.a + lead).max(g.x0 + PAD), c.z.min(g.x0 + g.width))
    } else {
        (c.a + lead, c.z)
    };
    if c.label && right - left - PAD >= 12.0 {
        let text = controls::fit_text(ui, &item.label, right - left - PAD);
        let ink = if c.timed { theme::faded(INK, dim.max(0.6)) } else { theme::faded(theme::TEXT, 0.9 * dim) };
        let line = ui.text_line_height();
        // A grown row has room for the length under the name.
        let two = c.timed && b - t >= 2.0 * line + 4.0;
        let ty = if two { t + 2.0 } else { (t + b - line) * 0.5 };
        dl.add_text([left, ty], ink, &text);
        if two {
            let more = timeline::seconds(item.end - item.start);
            dl.add_text([left, ty + line], theme::faded(INK, 0.7 * dim), &more);
        }
    }
    let mut open_chip = None;
    if hovered && !moving {
        // The trim handles: grips on the edges a drag can move.
        if movable && c.z - c.a >= 10.0 {
            dl.add_rect([c.a, t], [c.a + 2.0, b], theme::TEXT).filled(true).build();
            if timed {
                dl.add_rect([c.z - 2.0, t], [c.z, b], theme::faded(theme::TEXT, 0.5)).filled(true).build();
            }
        }
        rich_tip(ui, tool, item, g.locked);
        if g.chip && !timed {
            open_chip = Some((c.a, [t, b], item.label.clone(), base));
        }
    }
    if ui.is_item_deactivated() {
        let drop = g.view.snapped(grab, &others);
        if movable && drop != item.start && dragged(ui) {
            if let Some(span) = item.span {
                actions.push(Action::Cinematic(CinematicAction::MoveCall { span, tick: drop }));
            }
        } else {
            actions.push(Action::Cinematic(CinematicAction::Pick(Some(item.target.clone()))));
        }
    }
    open_chip
}

/// What a kind of item is, in words, for its tooltip.
pub fn what_words(what: &str) -> &'static str {
    match what {
        "shot" => "Shot",
        "recording" => "Recording",
        "animation" => "Animation",
        "object" => "Object cue",
        "ai" => "AI cue",
        "line" => "Dialogue line",
        "title" => "Title",
        "sound" => "Sound",
        "point" => "Camera point",
        "flag" => "Cutscene flag",
        "fade" => "Fade",
        "wait" => "Wait",
        "script" => "Script call",
        "control" => "Cinematic control",
        _ => "Call",
    }
}

/// The rows of an item's tooltip: what it is and its name, when and for
/// how long, a shot's camera (its point, where it stands and its lens), the
/// script line, and how its timing is known.
pub fn tip_rows(tool: &CinematicsTool, item: &Item, locked: bool) -> Vec<(String, [f32; 4])> {
    let d = tool.view.time;
    let mut rows = vec![(format!("{}: {}", what_words(item.what), tip(&item.label)), theme::TEXT)];
    let when = if item.end > item.start {
        format!(
            "{} to {} ({})",
            timeline::time_in(item.start, d),
            timeline::time_in(item.end, d),
            timeline::time_in(item.end - item.start, d)
        )
    } else {
        format!("at {}", timeline::time_in(item.start, d))
    };
    rows.push((when, theme::DIM));
    if let Target::Shot(_, Some(point)) = &item.target {
        let lens = tool.row().map(|r| crate::app::cinematics::lens_at(&r.timeline, item.start));
        let at = tool.shown_points().into_iter().find(|p| p.name.eq_ignore_ascii_case(point)).map(|p| p.position);
        let mut camera = format!("Camera point {point}");
        if let Some([x, y, z]) = at {
            camera.push_str(&format!(" at {x:.1} {y:.1} {z:.1}"));
        }
        if let Some(l) = lens {
            camera.push_str(&format!(", lens {l:.0}\u{b0}"));
        }
        rows.push((camera, theme::DIM));
    }
    if !item.detail.is_empty() {
        rows.push((tip(&item.detail), theme::FAINT));
    }
    if item.open {
        rows.push(("Approximate: an untimed wait or a branch comes before it, so this is the earliest".into(), theme::WARN));
    }
    if item.movable && locked {
        rows.push(("Its track is locked".into(), theme::FAINT));
    } else if item.movable {
        rows.push(("Drag to move it, click to pick it".into(), theme::FAINT));
    }
    rows
}

/// [`tip_rows`] as the hovered item's tooltip.
fn rich_tip(ui: &Ui, tool: &CinematicsTool, item: &Item, locked: bool) {
    let rows = tip_rows(tool, item, locked);
    ui.tooltip(|| {
        for (text, colour) in &rows {
            ui.text_colored(*colour, text);
        }
    });
}

/// Whether the release ends a drag rather than a click: the pointer
/// moved more than a few points since the press.
fn dragged(ui: &Ui) -> bool {
    ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0].abs() > 4.0
}

/// A shot's cut style after its edge, `at` its top left and `b` its
/// bottom: a bar for a cut, a ramp for an ease, an arrow for a travel.
fn style_glyph(dl: &DrawListMut<'_>, item: &Item, at: [f32; 2], b: f32) {
    let (x, t, b) = (at[0] + 2.0, at[1] + 3.0, b - 3.0);
    let (t, b) = if b - t > 14.0 { let m = (t + b) * 0.5; (m - 7.0, m + 7.0) } else { (t, b) };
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
    let parts = header_parts(false);
    let cy = y + TRACK * 0.5;
    controls::paint_mark(ui, &theme::paint(), Mark::Font(icon::BOX), [left + (parts.icon.0 + parts.icon.1) * 0.5, cy], TEAL);
    let shown = controls::fit_text(ui, name, parts.name.1 - parts.name.0);
    dl.add_text([left + parts.name.0, cy - ui.text_line_height() * 0.5], theme::TEXT, &shown);
    dl.add_line([left, y + TRACK], [x0 + width, y + TRACK], theme::RULE).build();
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
    dl.add_rect([a, y + 3.0], [z.max(a + 4.0), y + TRACK - 3.0], theme::faded(TEAL, 0.45))
        .rounding(theme::control_r(3.0))
        .filled(true)
        .build();
    dl.add_rect([a, y + 3.0], [a + EDGE, y + TRACK - 3.0], TEAL).filled(true).build();
    let label = format!(
        "placed {:.1} {:.1} {:.1} · scale {scale:.2}",
        position[0], position[1], position[2]
    );
    let text = controls::fit_text(ui, &label, (z - a - 2.0 * PAD).max(0.0));
    dl.add_text([a.max(x0) + EDGE + PAD, y + (TRACK - ui.text_line_height()) * 0.5], INK, &text);
}


/// The picked item's fields and verbs, and the pinned props' place and
/// scale.
pub(super) fn inspector(ui: &Ui, app: &App, tool: &CinematicsTool, tracks: &[Track], actions: &mut Vec<Action>) {
    if let Some(target) = &tool.picked {
        let found = tracks
            .iter()
            .find_map(|t| t.items.iter().find(|i| &i.target == target).map(|i| (t, i)));
        match target {
            Target::Shot(_, point) => shot_fields(ui, tool, point.as_deref(), actions),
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

/// The rows of a picked shot's facts that edit in place
/// ([`super::cinematics`]'s grid): its cut style when it is one of the
/// editable three, its travel when it is a number.
pub(super) fn shot_editable(tool: &CinematicsTool, index: usize) -> Vec<&'static str> {
    let Some(shot) = tool.piece().and_then(|p| p.shots.get(index)) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    if CutStyle::EDITABLE.contains(&CutStyle::of(shot)) {
        rows.push("Cut style");
    }
    if shot.travel.is_some() {
        rows.push("Travel");
    }
    rows
}

/// A shot's editable row: Cut, Ease or Travel; or the travel and its
/// nudges, wrapping under the value's column.
pub(super) fn shot_edit(ui: &Ui, tool: &CinematicsTool, index: usize, label: &str, actions: &mut Vec<Action>) {
    let Some(shot) = tool.piece().and_then(|p| p.shots.get(index)) else {
        return;
    };
    match label {
        "Cut style" => {
            let style = CutStyle::of(shot);
            let selected = CutStyle::EDITABLE.iter().position(|s| *s == style).unwrap_or(usize::MAX);
            if let Some(i) = controls::segmented(ui, &["Cut", "Ease", "Travel"], "tl-shot-style", selected)
                && let Some(&style) = CutStyle::EDITABLE.get(i)
                && i != selected
            {
                actions.push(Action::Cinematic(CinematicAction::SetStyle { shot: index, style }));
            }
            ui.set_item_tooltip("Cut: no travel. Ease: arrives mid-shot. Travel: still moving at the next shot");
        }
        "Travel" => {
            let Some(travel) = shot.travel else { return };
            ui.align_text_to_frame_padding();
            ui.text(clock(travel));
            for (i, (text, to)) in nudges(travel).into_iter().enumerate() {
                controls::same_line_with_room(ui, controls::button_width(ui, text));
                if controls::ghost(ui, text, &format!("tl-shot-travel-{i}")) && to != travel {
                    actions.push(Action::Cinematic(CinematicAction::SetTravel { shot: index, travel: to }));
                }
            }
        }
        _ => {}
    }
}

/// A picked shot's verb beside its facts: its camera point's fields.
fn shot_fields(ui: &Ui, tool: &CinematicsTool, point: Option<&str>, actions: &mut Vec<Action>) {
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

    fn track(kind: Kind, name: &str, items: Vec<Item>) -> Track {
        Track { kind, name: name.into(), actor: None, items }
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

    /// The header's parts sit side by side inside it, none over another:
    /// the name picks the actor, the arrow folds out its curves, solo, mute
    /// and lock switch, each with its own press.
    #[test]
    fn the_header_parts_do_not_overlap() {
        for arrow in [false, true] {
            let p = header_parts(arrow);
            let mut runs = vec![p.chevron, p.icon, p.name, p.solo, p.mute, p.lock];
            runs.extend(p.arrow);
            for (a, z) in &runs {
                assert!(*a >= 0.0 && z > a && *z <= HEAD, "{a}..{z} leaves the header");
            }
            runs.sort_by(|x, y| x.0.total_cmp(&y.0));
            for w in runs.windows(2) {
                assert!(w[0].1 <= w[1].0, "{:?} overlaps {:?}", w[0], w[1]);
            }
            // The name keeps most of the header.
            assert!(p.name.1 - p.name.0 >= 70.0);
        }
        // The fold-out arrow is where `cinematic_curves::toggle` draws it:
        // 14 points from `HEAD - ARROW_FROM_RIGHT`.
        assert_eq!(header_parts(true).arrow, Some((HEAD - ARROW_FROM_RIGHT, HEAD - ARROW_FROM_RIGHT + 14.0)));
        assert_eq!(header_parts(false).arrow, None);
    }

    /// Calls that share a tick (a print, a sleep_until and a sound at 0)
    /// stack a sub-row each; the row grows to hold them. An empty or a
    /// collapsed track is a slim row.
    #[test]
    fn items_that_share_a_tick_stack_in_sub_rows() {
        let at = |start: u32| Item { start, end: start, ..item("call", "c") };
        let t = track(Kind::Calls, "Calls", vec![at(0), at(0), at(30), at(0), at(30)]);
        assert_eq!(levels(&t), [0, 1, 0, 2, 1]);
        assert_eq!(height(&t, false), TRACK + 2.0 * STACK);
        assert_eq!(height(&t, true), SLIM);
        assert_eq!(height(&track(Kind::Calls, "Lighting (none)", vec![]), false), SLIM);
        assert_eq!(level_row(100.0, TRACK, 0), [100.0, TRACK]);
        assert_eq!(level_row(100.0, TRACK, 2), [100.0 + TRACK + STACK, STACK]);
        // Rows never overlap: each starts where the one above ends.
        let [y1, h1] = level_row(100.0, TRACK, 1);
        assert_eq!(y1, 100.0 + TRACK);
        assert_eq!(level_row(100.0, TRACK, 2)[0], y1 + h1);
        // A grown track gives its first row the extra.
        assert_eq!(first_row(&t, TRACK + 2.0 * STACK + 10.0), TRACK + 10.0);
        let alone = Track { items: vec![at(0), at(5)], ..t };
        assert_eq!(height(&alone, false), TRACK);
    }

    /// The tracks fill the drawer: open tracks share the room by one factor
    /// up to [`GROW`], slim rows stay slim, and none ever shrinks.
    #[test]
    fn the_tracks_grow_to_fill_the_drawer() {
        let natural = [26.0, 16.0, 26.0, 62.0];
        let grow = [true, false, true, true];
        // Room to spare: each open track grows by the same share.
        let rows = fill_rows(&natural, &grow, 200.0);
        assert_eq!(rows[1], 16.0, "a slim row stays slim");
        let total: f32 = rows.iter().sum();
        assert!(total <= 200.0 + 0.01 && total >= 196.0, "{rows:?}");
        let k = rows[0] / 26.0;
        assert!((rows[3] / 62.0 - k).abs() < 0.05, "{rows:?}");
        // A tall drawer: no track grows past GROW times its own; the rest
        // is left as grid.
        let rows = fill_rows(&natural, &grow, 2000.0);
        assert_eq!(rows, [(26.0 * GROW).floor(), 16.0, (26.0 * GROW).floor(), (62.0 * GROW).floor()]);
        // No room, or nothing open: the tracks as they are.
        assert_eq!(fill_rows(&natural, &grow, 50.0), natural);
        assert_eq!(fill_rows(&natural, &[false; 4], 500.0), natural);
        assert_eq!(fill_rows(&natural, &grow, f32::NAN), natural);
        assert!(fill_rows(&[], &[], 300.0).is_empty());
    }

    /// A clip with a length spans it; a mark's bar runs as long as its name
    /// and stops short of the next item on its row; a call is a chip that
    /// opens as wide as its name under the pointer.
    #[test]
    fn clips_are_laid_out_as_named_bars() {
        // A shot from x 100 to 300: its ticks' width, its name inside.
        let shot = clip(100.0, 300.0, true, None, 60.0, false);
        assert_eq!((shot.a, shot.z, shot.timed, shot.label), (100.0, 300.0, true, true));
        // Too short to name, never thinner than a sliver.
        let short = clip(100.0, 101.0, true, None, 60.0, false);
        assert_eq!(short.z, 100.0 + MIN_BAR);
        assert!(!short.label);
        // A line at x 100 with a 60-point name: as long as the name.
        let line = clip(100.0, 100.0, false, None, 60.0, false);
        assert_eq!(line.z, 100.0 + 60.0 + EDGE + 2.0 * PAD);
        assert!(line.label && !line.timed);
        // The next line 40 points on: it stops 2 points short of it.
        let cut = clip(100.0, 100.0, false, Some(140.0), 60.0, false);
        assert_eq!(cut.z, 138.0);
        assert!(cut.label, "a 38-point bar still names it, cut");
        // The next one on the same tick: a chip's width, no name.
        let crowded = clip(100.0, 100.0, false, Some(100.0), 60.0, false);
        assert_eq!(crowded.z, 100.0 + CHIP);
        assert!(!crowded.label);
        // A call: a chip, whatever its name; open, as long as the name.
        let chip = clip(100.0, 100.0, false, None, 60.0, true);
        assert_eq!((chip.z, chip.label), (100.0 + CHIP, false));
        assert_eq!(opened(100.0, 60.0), [100.0, 100.0 + EDGE + 60.0 + 2.0 * PAD]);
        // Every clip starts at its tick: the solid edge marks it.
        for c in [shot, short, line, cut, crowded, chip] {
            assert_eq!(c.a, 100.0);
            assert!(c.z > c.a);
        }
    }

    /// A mark stops at the next item on its own sub-row, not at one
    /// stacked under it.
    #[test]
    fn a_marks_room_ends_at_the_next_item_on_its_row() {
        let at = |start: u32| Item { start, end: start, ..item("line", "l") };
        let t = track(Kind::Dialogue, "Dialogue", vec![at(0), at(0), at(30), at(60)]);
        let lv = levels(&t);
        assert_eq!(lv, [0, 1, 0, 0]);
        assert_eq!(next_on_row(&t, &lv), [Some(30), None, Some(60), None]);
    }

    /// Calls are chips; Lighting's calls, lines and shots are named clips.
    /// Lighting keeps its name and its switches with or without calls.
    #[test]
    fn tracks_say_what_they_hold() {
        let calls = track(Kind::Calls, "Calls", vec![]);
        let none = track(Kind::Calls, "Lighting (none)", vec![]);
        let some = track(Kind::Calls, "Lighting", vec![item("call", "sun_set_azimuth")]);
        assert!(chips(&calls));
        assert!(!chips(&none) && !chips(&some));
        assert!(!chips(&track(Kind::Dialogue, "Dialogue", vec![])));
        assert_eq!(track_title(&none), "Lighting");
        assert_eq!(track_key(&none), track_key(&some));
        assert_ne!(track_key(&calls), track_key(&none));
        assert_eq!(track_mark(&none).0, Mark::Drawn(ToolGlyph::Sun));
        assert_eq!(track_mark(&track(Kind::Camera, "Camera", vec![])).0, Mark::Font(icon::FILM));
    }

    /// A muted track leaves the key steps and snapping; unmuted it is back.
    #[test]
    fn a_muted_track_leaves_the_key_marks() {
        let sound = track(Kind::Sound, "Sound (mute test)", vec![Item { start: 42, end: 42, ..item("sound", "s") }]);
        let camera = track(Kind::Camera, "Camera (mute test)", vec![item("shot", "cam_a · cut")]);
        let both = [sound.clone(), camera.clone()];
        assert!(key_marks(&both, &[]).contains(&42));
        flip(&sound, Switch::Muted);
        assert!(switches(&sound).muted && !switches(&camera).muted);
        assert_eq!(key_marks(&both, &[]), [0, 10]);
        flip(&sound, Switch::Muted);
        assert!(key_marks(&both, &[]).contains(&42));
    }

    /// A soloed track is the only one in the key steps; a marker is always
    /// in them.
    #[test]
    fn a_soloed_track_is_alone_in_the_key_marks() {
        let sound = track(Kind::Sound, "Sound (solo test)", vec![Item { start: 42, end: 42, ..item("sound", "s") }]);
        let camera = track(Kind::Camera, "Camera (solo test)", vec![item("shot", "cam_a · cut")]);
        let both = [sound.clone(), camera.clone()];
        flip(&sound, Switch::Soloed);
        assert!(switches(&camera).quiet(any_solo(&both)) && !switches(&sound).quiet(any_solo(&both)));
        assert_eq!(key_marks(&both, &[7]), [7, 42]);
        flip(&sound, Switch::Soloed);
        assert_eq!(key_marks(&both, &[7]), [0, 7, 10, 42]);
    }

    /// A clip's tooltip says what it is, when and for how long, and how
    /// its timing is known.
    #[test]
    fn a_clips_tooltip_says_what_when_and_how_long() {
        let tool = CinematicsTool::default();
        let clip = Item { start: 30, end: 75, open: true, movable: true, ..item("line", "Hello there") };
        let rows: Vec<String> = tip_rows(&tool, &clip, false).into_iter().map(|(t, _)| t).collect();
        assert_eq!(rows[0], "Dialogue line: Hello there");
        assert_eq!(rows[1], "00:01.00 to 00:02.15 (00:01.15)");
        assert!(rows.iter().any(|r| r.starts_with("Approximate")));
        assert_eq!(rows.last().map(String::as_str), Some("Drag to move it, click to pick it"));
        let locked: Vec<String> = tip_rows(&tool, &clip, true).into_iter().map(|(t, _)| t).collect();
        assert_eq!(locked.last().map(String::as_str), Some("Its track is locked"));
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
