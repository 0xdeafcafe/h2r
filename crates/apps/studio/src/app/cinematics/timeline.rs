//! The Cinematics timeline as tracks of items (docs/apps/studio/cinematics.md,
//! "The timeline panel"): what the panel draws and `cine.read`'s `tracks`, made
//! from the set piece and the scenario's cutscene blocks alone. No UI: the
//! view's zoom, pan and snap ([`View`]) and the ruler's steps
//! ([`ruler_step`]) are numbers the panel and the tests read.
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
//! map gives one (a sleep, a travel, a recording's ticks); else it is a
//! mark at its tick (`end == start`).

use hs::cinematic::level::Flag;

use super::set_piece::edit::CutStyle;
use super::set_piece::{Actor, ActorKind, SetPiece};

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
        .map_or_else(String::new, |t| t.split_whitespace().collect::<Vec<_>>().join(" "))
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
            let label = match (&c.source, what) {
                (Some(s), "object") => format!("{} {s}", short(&c.call)),
                (Some(s), _) => s.clone(),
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
            // A known call's own length argument (`hs::cinematic::CALLS`).
            let ticks = hs::cinematic::CALLS
                .iter()
                .find(|k| k.name.eq_ignore_ascii_case(&c.call))
                .and_then(|k| k.ticks_arg)
                .and_then(|i| c.args.get(i))
                .and_then(|a| a.trim().parse::<f64>().ok())
                .filter(|t| t.is_finite() && (0.0..=1.0e6).contains(t))
                .map_or(0, |t| t.round() as u32);
            Item {
                start: c.tick,
                end: c.tick.saturating_add(ticks),
                label: c.call.clone(),
                detail: text(source, c.span),
                what: match c.track {
                    "fade" => "fade",
                    "wait" => "wait",
                    "script" => "script",
                    "control" => "control",
                    _ => "call",
                },
                open: c.after_open,
                span: Some(c.span),
                movable: c.top && c.track != "wait",
                target: Target::Call(c.span),
            }
        })
        .collect();
    out.push(Track { kind: Kind::Calls, name: "Calls".into(), actor: None, items: calls });
    out
}

/// The zoom, pan and snap of the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Points a tick.
    pub zoom: f32,
    /// The tick at the left edge.
    pub pan: f32,
    pub snap: bool,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 0.0, pan: 0.0, snap: true }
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

    /// Move the view by `dx` points.
    pub fn pan_by(&mut self, dx: f32, ticks: u32, width: f32) {
        if self.zoom > 0.0 && dx.is_finite() {
            self.pan -= dx / self.zoom;
            self.clamp_pan(ticks, width);
        }
    }

    /// Keep some of the cutscene on screen.
    fn clamp_pan(&mut self, ticks: u32, width: f32) {
        let shown = width / self.zoom.max(1e-6);
        let lo = -shown * 0.5;
        let hi = (ticks as f32 - shown * 0.5).max(lo);
        self.pan = self.pan.clamp(lo, hi);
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
/// a label at least 70 points apart, and a minor step a fifth or so of it.
pub fn ruler_step(zoom: f32) -> (u32, u32) {
    const MAJOR: [(u32, u32); 12] = [
        (1, 1),
        (5, 1),
        (10, 2),
        (15, 5),
        (30, 5),
        (60, 15),
        (150, 30),
        (300, 60),
        (600, 150),
        (900, 300),
        (1800, 300),
        (3600, 900),
    ];
    let z = if zoom > 0.0 && zoom.is_finite() { zoom } else { 1.0 };
    MAJOR
        .into_iter()
        .find(|(major, _)| *major as f32 * z >= 70.0)
        .unwrap_or(MAJOR[MAJOR.len() - 1])
}

/// A tick on the ruler: whole seconds as `12s`, else seconds and ticks
/// as `12s+15`.
pub fn ruler_label(tick: u32) -> String {
    let (s, t) = (tick / hs::cinematic::TICKS_PER_SECOND, tick % hs::cinematic::TICKS_PER_SECOND);
    if t == 0 { format!("{s}s") } else { format!("{s}s+{t}") }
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
