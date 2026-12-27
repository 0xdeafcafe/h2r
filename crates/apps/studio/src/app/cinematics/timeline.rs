//! The Cinematics timeline as tracks of items (docs/apps/studio/cinematics.md,
//! "The timeline"): what the panel draws and `cine.read`'s `tracks`, made
//! from the set piece and the scenario's cutscene blocks alone. No UI: what is
//! in sight, the snap and the in and out range ([`View`]), the times
//! ([`time_in`]) and Studio's play in a range ([`play_at`]) are numbers the
//! page and the tests read.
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

/// What the timeline shows and how Studio plays: the ticks in sight, the
/// snap, the in and out range (the work area), how it writes times and how
/// fast it plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The first and the last tick in sight; `None` is all of it.
    pub sight: Option<[f32; 2]>,
    pub snap: bool,
    /// The in and out points Studio's play keeps to ([`play_at`]), set on
    /// the ruler; `None` plays the whole cutscene.
    pub range: Option<(u32, u32)>,
    pub time: TimeDisplay,
    /// How fast Studio plays: 1 is the game's own speed.
    pub speed: f32,
    /// The timeline shows every curve, tall enough to work on.
    pub curves: bool,
    /// The picture through a shot has its thirds and its safe areas drawn.
    pub guides: bool,
}

impl Default for View {
    fn default() -> Self {
        Self { sight: None, snap: true, range: None, time: TimeDisplay::Seconds, speed: 1.0, curves: false, guides: false }
    }
}

/// The slowest and the fastest Studio plays.
pub const SPEEDS: [f32; 2] = [0.1, 4.0];

const TPS: u32 = hs::cinematic::TICKS_PER_SECOND;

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

/// An in and out range made sound for a cutscene `ticks` long: in before
/// out, both inside it, at least a tick apart; `None` when it cannot be.
pub fn clamp_range((i, o): (u32, u32), ticks: u32) -> Option<(u32, u32)> {
    let (a, z) = (i.min(o).min(ticks), i.max(o).min(ticks));
    (z > a).then_some((a, z))
}

/// What Studio's play keeps to: the range when it has one, else the
/// whole cutscene.
pub(super) fn bounds(range: Option<(u32, u32)>, ticks: u32) -> (u32, u32) {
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
