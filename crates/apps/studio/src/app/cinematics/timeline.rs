//! The Cinematics timeline as tracks of items (docs/apps/studio/cinematics.md,
//! "The timeline panel"): what the panel draws and `cine.read`'s `tracks`, made
//! from the set piece and the scenario's cutscene blocks alone. No UI: the
//! view's zoom, pan, snap, in and out range and time display ([`View`]), the
//! ruler's steps and labels ([`ruler_step`], [`ruler_label_in`]), the
//! transport's times ([`time_in`]), the overview bar's window
//! ([`overview_window`], [`view_of_window`]), a pinch's zoom
//! ([`pinch_factor`]) and Studio's play in a range ([`play_at`]) are numbers
//! the panel and the tests read.
//!
//! | Track | Items | From |
//! |---|---|---|
//! | Camera | one block a shot: its point, cut style and travel | [`SetPiece::shots`], [`CutStyle::of`] |
//! | Actor (one each) | its recordings (their own length), animations, teleports, creates and placings | [`Actor::cues`] |
//! | Dialogue | spoken lines and titles, by name | [`SetPiece::lines`] with a line or title |
//! | Sound | sound starts | [`SetPiece::lines`] with a sound |
//! | Points | camera points at each shot's start, cutscene flags at each call that names one | shots, calls, the scenario's flags |
//! | Calls | every other call the script makes | [`SetPiece::calls`] |
//!
//! Every tick is the set piece's: a lower bound after an untimed wait
//! (`open`). An item's length is the call's own when the script or the
//! map gives one (a sleep, a travel, an animation's frames, a recording's
//! ticks); else it is a mark at its tick (`end == start`).

use hs::cinematic::level::Flag;

use super::set_piece::edit::CutStyle;
use super::set_piece::{Actor, ActorKind, COUNTED, SetPiece};

/// What a track holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Camera,
    Actor,
    Dialogue,
    Sound,
    Points,
    Calls,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Camera => "camera",
            Kind::Actor => "actor",
            Kind::Dialogue => "dialogue",
            Kind::Sound => "sound",
            Kind::Points => "points",
            Kind::Calls => "calls",
        }
    }
}

/// What a click on an item focuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Shot `index`, and its camera point by name.
    Shot(usize, Option<String>),
    /// A camera point, by name.
    Point(String),
    /// A cutscene flag, by name.
    Flag(String),
    /// An actor, by name.
    Actor(String),
    /// A call at its span in the source.
    Call((usize, usize)),
}

/// One block or mark on a track.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub start: u32,
    /// `start` for a mark.
    pub end: u32,
    pub label: String,
    /// The call as written, for the side panel and the tooltip.
    pub detail: String,
    /// `recording`, `animation`, `object`, `ai`, `shot`, `line`, `title`,
    /// `sound`, `point`, `flag`, `call`, `fade`, `wait`, `script`,
    /// `control`, `camera`.
    pub what: &'static str,
    /// Its tick is a lower bound.
    pub open: bool,
    /// The call's span, when the item is one call.
    pub span: Option<(usize, usize)>,
    /// Drag moves it: one call on the script's own sequence.
    pub movable: bool,
    pub target: Target,
}

/// One row of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub kind: Kind,
    pub name: String,
    /// For an actor: what it is shown as (`recording`, `animation`,
    /// `object`, `ai`) and whether a unit of that name can be possessed
    /// (a plain object name that is not a squad).
    pub actor: Option<(&'static str, bool)>,
    pub items: Vec<Item>,
}

fn top(piece: &SetPiece, span: (usize, usize)) -> bool {
    piece.calls.iter().any(|c| c.span == span && c.top)
}

fn text(piece_source: Option<&str>, span: (usize, usize)) -> String {
    piece_source
        .and_then(|s| s.get(span.0..span.1))
        .map_or_else(String::new, |t| super::words::unescape(&t.split_whitespace().collect::<Vec<_>>().join(" ")))
}

fn actor_track(piece: &SetPiece, a: &Actor, source: Option<&str>) -> Track {
    let items = a
        .cues
        .iter()
        .map(|c| {
            let call = piece.calls.iter().find(|k| k.call == c.call && k.tick == c.tick && k.args.first() == Some(&a.name));
            let span = call.map(|k| k.span);
            let what = match ActorKind::of_call(&c.call) {
                Some(ActorKind::Recording) => "recording",
                Some(ActorKind::Animation) => "animation",
                Some(ActorKind::Ai) => "ai",
                _ => "object",
            };
            // A short name on the clip: a tag path's last part, the
            // animation after its graph's. The tooltip has the call whole.
            let label = match (&c.source, what) {
                (Some(s), "object") => format!("{} {}", short(&c.call), super::words::short_source(s)),
                (Some(s), _) => super::words::short_source(s),
                (None, _) => short(&c.call).to_owned(),
            };
            Item {
                start: c.tick,
                end: c.tick.saturating_add(c.ticks.unwrap_or(0)),
                label,
                detail: span.map_or_else(|| c.call.clone(), |s| text(source, s)),
                what,
                open: c.after_open,
                span,
                movable: span.is_some_and(|s| top(piece, s)),
                target: span.map_or_else(|| Target::Actor(a.name.clone()), Target::Call),
            }
        })
        .collect();
    let possessable = a.named && a.kind != ActorKind::Ai;
    Track {
        kind: Kind::Actor,
        name: a.name.clone(),
        actor: Some((a.kind.name(), possessable)),
        items,
    }
}

/// A call's name without its family prefix, for a narrow block.
fn short(call: &str) -> &str {
    call.strip_prefix("object_").unwrap_or(call)
}

/// The tracks of `piece`, with `flags` the scenario's cutscene flags and
/// `source` the script's source (for each item's text).
pub fn tracks(piece: &SetPiece, flags: &[Flag], source: Option<&str>) -> Vec<Track> {
    let mut out = Vec::new();
    // Camera: each shot a block.
    let shots = piece
        .shots
        .iter()
        .map(|s| {
            let style = CutStyle::of(s);
            let point = s.points.first().cloned();
            let label = match (&point, style) {
                (Some(p), CutStyle::Other) => p.clone(),
                (Some(p), st) => match s.travel {
                    Some(t) if t > 0 => format!("{p} · {} {t}", st.name()),
                    _ => format!("{p} · {}", st.name()),
                },
                (None, _) => s.call.clone(),
            };
            Item {
                start: s.start,
                end: s.start.saturating_add(s.ticks),
                label,
                detail: text(source, s.span),
                what: "shot",
                open: s.open,
                span: Some(s.span),
                movable: false,
                target: Target::Shot(s.index, point),
            }
        })
        .collect();
    out.push(Track { kind: Kind::Camera, name: "Camera".into(), actor: None, items: shots });
    for a in &piece.actors {
        out.push(actor_track(piece, a, source));
    }
    let mut dialogue = Vec::new();
    let mut sound = Vec::new();
    for l in &piece.lines {
        let title = l.call.starts_with("cinematic_set_title");
        let item = |label: String, what| Item {
            start: l.tick,
            end: l.tick,
            label,
            detail: text(source, l.span),
            what,
            open: l.after_open,
            span: Some(l.span),
            movable: top(piece, l.span),
            target: Target::Call(l.span),
        };
        match (&l.text, &l.sound) {
            (Some(t), _) => dialogue.push(item(t.clone(), if title { "title" } else { "line" })),
            (None, Some(s)) => {
                let leaf = s.rsplit(['\\', '/']).next().unwrap_or(s).to_owned();
                sound.push(item(leaf, "sound"));
            }
            (None, None) => {}
        }
    }
    out.push(Track { kind: Kind::Dialogue, name: "Dialogue".into(), actor: None, items: dialogue });
    out.push(Track { kind: Kind::Sound, name: "Sound".into(), actor: None, items: sound });
    // Points: where the camera goes, and the flags the calls name.
    let mut points: Vec<Item> = piece
        .shots
        .iter()
        .filter_map(|s| {
            let p = s.points.first()?;
            Some(Item {
                start: s.start,
                end: s.start,
                label: p.clone(),
                detail: format!("camera point {p}"),
                what: "point",
                open: s.open,
                span: None,
                movable: false,
                target: Target::Point(p.clone()),
            })
        })
        .collect();
    for c in &piece.calls {
        for a in &c.args {
            if let Some(f) = flags.iter().find(|f| !f.name.is_empty() && f.name.eq_ignore_ascii_case(a.trim())) {
                points.push(Item {
                    start: c.tick,
                    end: c.tick,
                    label: f.name.clone(),
                    detail: format!("cutscene flag {} ({})", f.name, c.call),
                    what: "flag",
                    open: c.after_open,
                    span: None,
                    movable: false,
                    target: Target::Flag(f.name.clone()),
                });
            }
        }
    }
    points.sort_by_key(|p| p.start);
    out.push(Track { kind: Kind::Points, name: "Points".into(), actor: None, items: points });
    // Calls: what no other track shows.
    let calls = piece
        .calls
        .iter()
        .filter(|c| !matches!(c.track, "camera" | "actor" | "line" | "title" | "recording"))
        .map(|c| {
            // The call's own length: an argument's, or a counted sleep's.
            let ticks = c.ticks.unwrap_or(0);
            // A sleep of an expression is not rewritten, so it does not move.
            let wait = matches!(c.track, "wait" | COUNTED);
            Item {
                start: c.tick,
                end: c.tick.saturating_add(ticks),
                label: c.call.clone(),
                detail: text(source, c.span),
                what: match c.track {
                    "fade" => "fade",
                    "wait" | COUNTED => "wait",
                    "script" => "script",
                    "control" => "control",
                    _ => "call",
                },
                open: c.after_open,
                span: Some(c.span),
                movable: c.top && !wait,
                target: Target::Call(c.span),
            }
        })
        .collect();
    out.push(Track { kind: Kind::Calls, name: "Calls".into(), actor: None, items: calls });
    out
}

/// How the transport and the ruler write a time: the timecode
/// (`00:01.15`), frames (`45f`, a frame a tick) or seconds (`1.50s`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimeDisplay {
    #[default]
    Timecode,
    Frames,
    Seconds,
}

impl TimeDisplay {
    /// The next in the transport's toggle: timecode, frames, seconds.
    pub fn next(self) -> Self {
        match self {
            TimeDisplay::Timecode => TimeDisplay::Frames,
            TimeDisplay::Frames => TimeDisplay::Seconds,
            TimeDisplay::Seconds => TimeDisplay::Timecode,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TimeDisplay::Timecode => "timecode",
            TimeDisplay::Frames => "frames",
            TimeDisplay::Seconds => "seconds",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [TimeDisplay::Timecode, TimeDisplay::Frames, TimeDisplay::Seconds].into_iter().find(|d| d.name() == s)
    }
}

/// The zoom, pan and snap of the timeline, its in and out range (the work
/// area) and how it writes times.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Points a tick.
    pub zoom: f32,
    /// The tick at the left edge.
    pub pan: f32,
    pub snap: bool,
    /// The in and out points Studio's play keeps to ([`play_at`]), set on
    /// the ruler; `None` plays the whole cutscene.
    pub range: Option<(u32, u32)>,
    pub time: TimeDisplay,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 0.0, pan: 0.0, snap: true, range: None, time: TimeDisplay::Timecode }
    }
}

/// The closest a zoom goes: a tick 40 points wide.
pub const ZOOM_MAX: f32 = 40.0;
/// How near (points) a drag must come to a mark to snap to it.
pub const SNAP_POINTS: f32 = 6.0;

impl View {
    /// Whether the view has been fitted yet (a zero zoom has not).
    pub fn ready(&self) -> bool {
        self.zoom > 0.0
    }

    /// The whole of `ticks` across `width` points.
    pub fn fit(&mut self, ticks: u32, width: f32) {
        self.zoom = (width / ticks.max(1) as f32).clamp(self.zoom_min(ticks, width), ZOOM_MAX);
        self.pan = 0.0;
    }

    /// The furthest a zoom goes out: the cutscene a quarter of the width.
    pub fn zoom_min(&self, ticks: u32, width: f32) -> f32 {
        (width / 4.0 / ticks.max(1) as f32).min(ZOOM_MAX)
    }

    pub fn x(&self, tick: f32) -> f32 {
        (tick - self.pan) * self.zoom
    }

    pub fn tick(&self, x: f32) -> f32 {
        if self.zoom <= 0.0 || !x.is_finite() {
            return self.pan;
        }
        self.pan + x / self.zoom
    }

    /// Zoom by `factor` keeping the tick under `x` where it is.
    pub fn zoom_at(&mut self, factor: f32, x: f32, ticks: u32, width: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let under = self.tick(x);
        self.zoom = (self.zoom * factor).clamp(self.zoom_min(ticks, width), ZOOM_MAX);
        self.pan = under - x / self.zoom;
        self.clamp_pan(ticks, width);
    }

    /// Zoom to `zoom` points a tick keeping the tick under `x` where it
    /// is (the zoom slider, about the canvas's middle).
    pub fn zoom_to(&mut self, zoom: f32, x: f32, ticks: u32, width: f32) {
        if self.zoom > 0.0 && zoom.is_finite() && zoom > 0.0 {
            self.zoom_at(zoom / self.zoom, x, ticks, width);
        }
    }

    /// Move the view by `dx` points.
    pub fn pan_by(&mut self, dx: f32, ticks: u32, width: f32) {
        if self.zoom > 0.0 && dx.is_finite() {
            self.pan -= dx / self.zoom;
            self.clamp_pan(ticks, width);
        }
    }

    /// Keep the view on the cutscene: never before its first tick, never
    /// past its end. A cutscene shorter than the canvas starts at the
    /// left edge.
    fn clamp_pan(&mut self, ticks: u32, width: f32) {
        let shown = width / self.zoom.max(1e-6);
        let hi = (ticks as f32 - shown).max(0.0);
        self.pan = if self.pan.is_finite() { self.pan.clamp(0.0, hi) } else { 0.0 };
    }

    /// Pan so ticks `a` to `z` are on screen with a little room either
    /// side; a span wider than the view shows its start. Leaves a view
    /// that already shows them alone.
    pub fn reveal(&mut self, a: u32, z: u32, ticks: u32, width: f32) {
        if !self.ready() {
            return;
        }
        let shown = width / self.zoom;
        let room = shown * 0.05;
        let (a, z) = (a.min(z) as f32, a.max(z) as f32);
        if z - a > shown - 2.0 * room || a < self.pan + room {
            self.pan = a - room;
        } else if z > self.pan + shown - room {
            self.pan = z - shown + room;
        }
        self.clamp_pan(ticks, width);
    }

    /// This view held to the cutscene ([`Self::clamp_pan`]): a view kept
    /// from another length, or a canvas that grew, never shows past an end.
    pub fn clamped(mut self, ticks: u32, width: f32) -> View {
        if self.ready() {
            self.clamp_pan(ticks, width);
        }
        self
    }

    /// The tick a drag to `x` lands on: the nearest of `marks` within
    /// [`SNAP_POINTS`], else (snapping) the ruler's minor step, else the
    /// tick itself. Never below 0.
    pub fn snapped(&self, x: f32, marks: &[u32]) -> u32 {
        let raw = self.tick(x).max(0.0);
        if !self.snap {
            return raw.round() as u32;
        }
        let near = marks
            .iter()
            .map(|&m| (m, (self.x(m as f32) - x).abs()))
            .filter(|(_, d)| *d <= SNAP_POINTS)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((m, _)) = near {
            return m;
        }
        let (_, minor) = ruler_step(self.zoom);
        ((raw / minor as f32).round() * minor as f32) as u32
    }
}

/// The ruler's steps in ticks at `zoom` (points a tick): a major step with
/// a label at least 70 points apart, and a minor step between. Every
/// major step reads as a round time: a frame, a tenth or a fifth of a
/// second, half a second, then whole seconds and minutes.
pub fn ruler_step(zoom: f32) -> (u32, u32) {
    const MAJOR: [(u32, u32); 13] = [
        (1, 1),
        (3, 1),
        (6, 3),
        (15, 3),
        (30, 6),
        (60, 15),
        (150, 30),
        (300, 60),
        (600, 150),
        (900, 300),
        (1800, 300),
        (3600, 900),
        (9000, 1800),
    ];
    let z = if zoom > 0.0 && zoom.is_finite() { zoom } else { 1.0 };
    MAJOR
        .into_iter()
        .find(|(major, _)| *major as f32 * z >= 70.0)
        .unwrap_or(MAJOR[MAJOR.len() - 1])
}

const TPS: u32 = hs::cinematic::TICKS_PER_SECOND;

/// Whole seconds as a person reads them: `12s` under a minute, `1:05`
/// from one.
fn whole_seconds(s: u32) -> String {
    if s < 60 { format!("{s}s") } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// A label on the ruler at `tick` when its labels are `major` ticks apart
/// ([`ruler_step`]): whole seconds as `12s` (or `1:05` past a minute);
/// between them tenths (`1.5s`) while the labels are a tenth or more
/// apart, else the frame in its second (`15f`, 30 to a second).
pub fn ruler_label(tick: u32, major: u32) -> String {
    let (s, f) = (tick / TPS, tick % TPS);
    if f == 0 {
        return whole_seconds(s);
    }
    if major < 3 {
        return format!("{f}f");
    }
    let tenths = ((f * 10 + TPS / 2) / TPS).min(9);
    if s < 60 { format!("{s}.{tenths}s") } else { format!("{}:{:02}.{tenths}", s / 60, s % 60) }
}

/// The transport's timecode: minutes, seconds and frames (`mm:ss.ff`, 30
/// frames to a second; a frame is a tick).
pub fn timecode(tick: u32) -> String {
    let (s, f) = (tick / TPS, tick % TPS);
    format!("{:02}:{:02}.{f:02}", s / 60, s % 60)
}

/// A length or a start in a list's note: seconds to a tenth (`1.5s`).
pub fn seconds(tick: u32) -> String {
    format!("{:.1}s", tick as f32 / TPS as f32)
}

/// A time as `display` writes it: the [`timecode`], frames (`45f`) or
/// seconds to a hundredth (`1.50s`).
pub fn time_in(tick: u32, display: TimeDisplay) -> String {
    match display {
        TimeDisplay::Timecode => timecode(tick),
        TimeDisplay::Frames => format!("{tick}f"),
        TimeDisplay::Seconds => format!("{:.2}s", tick as f32 / TPS as f32),
    }
}

/// A ruler label as `display` writes it: [`ruler_label`] for the
/// timecode, the frame count, or seconds (to a tenth where the labels are
/// closer than a second).
pub fn ruler_label_in(tick: u32, major: u32, display: TimeDisplay) -> String {
    match display {
        TimeDisplay::Timecode => ruler_label(tick, major),
        TimeDisplay::Frames => format!("{tick}"),
        TimeDisplay::Seconds if major % TPS == 0 => format!("{}s", tick / TPS),
        TimeDisplay::Seconds => format!("{:.1}s", tick as f32 / TPS as f32),
    }
}

/// The overview bar's window: the visible ticks of `view` (`width` points
/// of canvas) as `[left, right]` points along a bar `bar` points wide that
/// holds the whole cutscene of `ticks`, held inside the bar.
pub fn overview_window(view: &View, ticks: u32, width: f32, bar: f32) -> [f32; 2] {
    if !view.ready() || bar <= 0.0 {
        return [0.0, bar.max(0.0)];
    }
    let per = bar / ticks.max(1) as f32;
    let a = (view.pan * per).clamp(0.0, bar);
    let z = ((view.pan + width / view.zoom) * per).clamp(a, bar);
    [a, z]
}

/// The view whose visible ticks are the overview's window `[left, right]`
/// (points along a `bar` wide bar for `ticks`): the window's drag pans, an
/// end's drag zooms. The zoom keeps to the view's limits.
pub fn view_of_window(view: &View, [a, z]: [f32; 2], ticks: u32, width: f32, bar: f32) -> View {
    if bar <= 0.0 || width <= 0.0 {
        return *view;
    }
    let per = ticks.max(1) as f32 / bar;
    let (from, to) = (a.min(z) * per, a.max(z) * per);
    let mut next = *view;
    next.zoom = (width / (to - from).max(1.0)).clamp(view.zoom_min(ticks, width), ZOOM_MAX);
    next.pan = from;
    next.clamp_pan(ticks, width);
    next
}

/// The zoom factor of a trackpad pinch of `delta` (the window's
/// magnification: positive spreads the fingers), held to between a half
/// and double a frame.
pub fn pinch_factor(delta: f32) -> f32 {
    if !delta.is_finite() { 1.0 } else { (1.0 + delta).clamp(0.5, 2.0) }
}

/// The zoom slider's place for `zoom`: 0 all the way out
/// ([`View::zoom_min`]) to 1 all the way in ([`ZOOM_MAX`]), on a log scale
/// so each part of the slider zooms by the same factor.
pub fn zoom_share(zoom: f32, ticks: u32, width: f32) -> f32 {
    let lo = View::default().zoom_min(ticks, width).max(1e-6);
    if ZOOM_MAX <= lo || !zoom.is_finite() || zoom <= 0.0 {
        return 0.0;
    }
    ((zoom.max(lo).ln() - lo.ln()) / (ZOOM_MAX.ln() - lo.ln())).clamp(0.0, 1.0)
}

/// The zoom at slider place `share` ([`zoom_share`]'s inverse).
pub fn zoom_of_share(share: f32, ticks: u32, width: f32) -> f32 {
    let lo = View::default().zoom_min(ticks, width).max(1e-6);
    if ZOOM_MAX <= lo {
        return lo;
    }
    let s = if share.is_finite() { share.clamp(0.0, 1.0) } else { 0.0 };
    (lo.ln() + s * (ZOOM_MAX.ln() - lo.ln())).exp().clamp(lo, ZOOM_MAX)
}

/// An in and out range made sound for a cutscene `ticks` long: in before
/// out, both inside it, at least a tick apart; `None` when it cannot be.
pub fn clamp_range((i, o): (u32, u32), ticks: u32) -> Option<(u32, u32)> {
    let (a, z) = (i.min(o).min(ticks), i.max(o).min(ticks));
    (z > a).then_some((a, z))
}

/// What Studio's play keeps to: the range when it has one, else the
/// whole cutscene.
fn bounds(range: Option<(u32, u32)>, ticks: u32) -> (u32, u32) {
    range.and_then(|r| clamp_range(r, ticks)).unwrap_or((0, ticks))
}

/// Where Studio's play starts from the playhead: where it is when that
/// is inside the range (or the cutscene), else the range's start.
pub fn play_from(playhead: u32, range: Option<(u32, u32)>, ticks: u32) -> u32 {
    let (a, z) = bounds(range, ticks);
    if playhead < a || playhead >= z { a } else { playhead }
}

/// Where Studio's play is `elapsed` ticks after it started at `from`,
/// and whether it plays on: it stops at the range's out (or the end), or
/// with `looping` goes round to the range's in.
pub fn play_at(from: u32, elapsed: f64, range: Option<(u32, u32)>, ticks: u32, looping: bool) -> (u32, bool) {
    let (a, z) = bounds(range, ticks.max(1));
    let at = f64::from(from) + if elapsed.is_finite() { elapsed.max(0.0) } else { 0.0 };
    if at < f64::from(z) {
        return (at as u32, true);
    }
    if !looping {
        return (z, false);
    }
    let span = f64::from(z.saturating_sub(a).max(1));
    ((f64::from(a) + (at - f64::from(a)).rem_euclid(span)) as u32, true)
}

/// The first of `marks` after `at`: the transport's next key.
pub fn next_mark(marks: &[u32], at: u32) -> Option<u32> {
    marks.iter().copied().filter(|&m| m > at).min()
}

/// The last of `marks` before `at`: the transport's previous key.
pub fn prev_mark(marks: &[u32], at: u32) -> Option<u32> {
    marks.iter().copied().filter(|&m| m < at).max()
}

/// Every item edge on `tracks`, for snapping.
pub fn marks(tracks: &[Track]) -> Vec<u32> {
    let mut m: Vec<u32> = tracks
        .iter()
        .flat_map(|t| t.items.iter().flat_map(|i| [i.start, i.end]))
        .collect();
    m.sort_unstable();
    m.dedup();
    m
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
