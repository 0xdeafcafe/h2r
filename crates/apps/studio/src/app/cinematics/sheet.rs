//! What the page's timeline shows (docs/apps/studio/design/cinematic.md,
//! "Tracks"): rows of bars, keys and curves, made from a package cinematic's
//! timeline ([`of_line`]) or from a level's own script ([`of_script`]). No
//! UI: the page draws a row as one of the kit's tracks and turns what was
//! done to a bar back into a change by its number ([`Sheet::bar`]).
//!
//! Times are ticks. A number is 32 bits, as the kit's are: a clip's or a
//! track's own id for a package cinematic, and a count for a script.

use std::collections::BTreeMap;

use ::workspace::cinematic::timeline::{Camera, Clip, Kind, Look, Prop, SoundSource, Stand, Timeline, Track, What};

use super::Row;
use super::set_piece::SetPiece;
use super::timeline::{self as script, Target};

/// What a row holds, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Camera,
    Person,
    Vehicle,
    Line,
    Walk,
    Face,
    Weapon,
    Sound,
    Light,
    Effect,
    Title,
    Fade,
    Sun,
    Event,
    Folder,
    Points,
    Curve,
}

/// A stretch of time on a row.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub id: u32,
    pub from: u32,
    pub to: u32,
    pub name: String,
    pub does: String,
    pub sort: Sort,
    pub moves: bool,
    /// Its start and its end drag alone.
    pub trims: [bool; 2],
    /// How long it comes in and goes, for one that can.
    pub fades: Option<[u32; 2]>,
    /// Its time depends on play: no sooner than `from`.
    pub about: bool,
}

/// A key of a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub id: u32,
    pub at: u32,
    /// How far up its row, for a value that is one number.
    pub high: Option<f32>,
}

/// One track.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub id: u32,
    pub depth: u8,
    pub sort: Sort,
    pub name: String,
    pub note: String,
    pub does: String,
    /// It has rows under it, and whether they show.
    pub folds: Option<bool>,
    pub bars: Vec<Bar>,
    pub dots: Vec<Dot>,
    /// Curves, as ticks and heights 0 to 1.
    pub curves: Vec<Vec<(f32, f32)>>,
    /// The values at the top and the foot of them.
    pub ends: Option<[String; 2]>,
    pub muted: Option<bool>,
    /// What is wrong with it, and what to do.
    pub wrong: Option<String>,
}

impl Line {
    fn new(id: u32, sort: Sort, name: impl Into<String>) -> Self {
        Self {
            id,
            depth: 0,
            sort,
            name: name.into(),
            note: String::new(),
            does: String::new(),
            folds: None,
            bars: Vec::new(),
            dots: Vec::new(),
            curves: Vec::new(),
            ends: None,
            muted: None,
            wrong: None,
        }
    }
}

/// What a row's number stands for in a package cinematic.
#[derive(Clone, Debug, PartialEq)]
pub enum On {
    Track(u64),
    /// A folder of what somebody does, by their name.
    Actor(u64, String),
    /// A value of a track's clips, and the least and the most it shows.
    Prop { track: u64, prop: &'static str, ends: [f64; 2] },
    /// A track that isn't there yet, by what it would hold.
    Missing(Kind),
    /// A track of a level's own script, by its place.
    Script(usize),
}

/// A key's place: its clip, its value and its tick.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyOf {
    pub clip: u64,
    pub prop: &'static str,
    pub at: u32,
}

/// The whole timeline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub ticks: u32,
    pub lines: Vec<Line>,
    pub on: BTreeMap<u32, On>,
    pub keys: BTreeMap<u32, KeyOf>,
    /// A script's bars, by number.
    pub targets: BTreeMap<u32, Target>,
}

impl Sheet {
    /// The row a bar is on, and the bar.
    pub fn bar(&self, id: u32) -> Option<(&Line, &Bar)> {
        self.lines.iter().find_map(|l| l.bars.iter().find(|b| b.id == id).map(|b| (l, b)))
    }

    pub fn line(&self, id: u32) -> Option<&Line> {
        self.lines.iter().find(|l| l.id == id)
    }

    /// The number of a script's bar for `target`.
    pub fn number_of(&self, target: &Target) -> Option<u32> {
        self.targets.iter().find(|(_, t)| *t == target).map(|(id, _)| *id)
    }

    /// The starts and ends of the shots, in order.
    pub fn cuts(&self) -> Vec<u32> {
        let shots = self.lines.iter().filter(|l| l.sort == Sort::Camera).flat_map(|l| &l.bars);
        let mut cuts: Vec<u32> = shots.map(|b| b.from).collect();
        cuts.sort_unstable();
        cuts.dedup();
        cuts
    }
}

/// The values a clip can have keys on, by the timeline's own names, and as
/// the page writes them.
pub const PROPS: [(&str, &str); 22] = [
    ("fov", "Lens"),
    ("position", "Place"),
    ("turn", "Turn"),
    ("roll", "Roll"),
    ("look_at", "Looks at"),
    ("along", "Along its path"),
    ("focus_distance", "Sharp at"),
    ("focus_blur", "Blur"),
    ("shake_shift", "Shake"),
    ("shake_turn", "Shake, turning"),
    ("yaw", "Faces"),
    ("mouth_open", "Mouth open"),
    ("mouth_wide", "Mouth wide"),
    ("mouth_round", "Lips round"),
    ("mouth_teeth", "Teeth on lip"),
    ("mouth_closed", "Lips shut"),
    ("volume_db", "Loudness"),
    ("colour", "Colour"),
    ("brightness", "Brightness"),
    ("reach", "Reach"),
    ("amount", "Covers"),
    ("hour", "Hour"),
];

/// The least and the most a value shows, for one with ends of its own.
fn ends_of(prop: &str) -> Option<[f64; 2]> {
    Some(match prop {
        "fov" => [10.0, 110.0],
        "roll" | "yaw" => [-std::f64::consts::PI, std::f64::consts::PI],
        "along" | "focus_blur" | "amount" => [0.0, 1.0],
        shape if shape.starts_with("mouth_") => [0.0, 1.0],
        "volume_db" => [-40.0, 12.0],
        "hour" => [0.0, 24.0],
        "shake_shift" => [0.0, 0.5],
        "shake_turn" => [0.0, 0.2],
        _ => return None,
    })
}

/// A value as the page writes it at a curve's end.
fn said(prop: &str, v: f64) -> String {
    match prop {
        "fov" => format!("{v:.0}\u{b0}"),
        "roll" | "yaw" | "turn" | "shake_turn" => format!("{:.0}\u{b0}", v.to_degrees()),
        "volume_db" => format!("{v:.0} dB"),
        "along" | "focus_blur" | "amount" => format!("{:.0}%", v * 100.0),
        shape if shape.starts_with("mouth_") => format!("{:.0}%", v * 100.0),
        _ => format!("{v:.1}"),
    }
}

/// The game's own lens, for a shot that sets none.
fn lens() -> f64 {
    f64::from(crate::play::camera::DEFAULT_FOV)
}

const PROP: u32 = 1 << 30;
const MISSING: u32 = 1 << 29;

/// The number of a value's row on a track.
pub fn prop_row(track: u64, prop: &str) -> u32 {
    let place = PROPS.iter().position(|(p, _)| *p == prop).unwrap_or(0) as u32;
    PROP | ((track as u32) << 5) | place
}

/// Seconds as the drawing writes a length: `3.0 s`.
pub fn seconds(ticks: u32) -> String {
    format!("{:.1} s", f64::from(ticks) / f64::from(hs::cinematic::TICKS_PER_SECOND))
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// The last part of a tag's path.
pub fn leaf(path: &str) -> &str {
    path.rsplit(['\\', '/', ':']).next().unwrap_or(path)
}

fn sort_of(kind: Kind) -> Sort {
    match kind {
        Kind::Folder | Kind::Sequence => Sort::Folder,
        Kind::Camera => Sort::Camera,
        Kind::Body => Sort::Person,
        Kind::Move => Sort::Walk,
        Kind::Face => Sort::Face,
        Kind::Weapon => Sort::Weapon,
        Kind::Dialogue => Sort::Line,
        Kind::Sound => Sort::Sound,
        Kind::Light => Sort::Light,
        Kind::Effect => Sort::Effect,
        Kind::Title => Sort::Title,
        Kind::Fade => Sort::Fade,
        Kind::TimeOfDay => Sort::Sun,
        Kind::Event => Sort::Event,
    }
}

/// What a clip shows on its bar.
pub fn clip_name(c: &Clip) -> String {
    match &c.what {
        What::Dialogue(l) if !l.subtitle.trim().is_empty() => l.subtitle.trim().to_owned(),
        What::Title(t) if !t.text.trim().is_empty() => t.text.trim().to_owned(),
        _ if !c.name.trim().is_empty() => c.name.clone(),
        what => what.kind().name().to_owned(),
    }
}

/// What a clip is, in its tip.
fn clip_does(c: &Clip) -> String {
    let what = match &c.what {
        What::Camera(Camera { stand, look, .. }) => {
            let from = match stand {
                Stand::Point { point } => format!("A shot from {point}"),
                Stand::Keys { .. } => "A shot with a place of its own".into(),
                Stand::Path(_) => "A shot along a path".into(),
                Stand::With { actor, .. } => format!("A shot that goes along with {actor}"),
                Stand::Recorded { source, .. } => format!("A camera from {source}"),
            };
            match look {
                Some(Look::Actor { actor, .. }) => format!("{from}, looking at {actor}"),
                Some(Look::Flag { flag }) => format!("{from}, looking at {flag}"),
                _ => from,
            }
        }
        What::Dialogue(l) => leaf(&l.sound).to_owned(),
        What::Sound(s) => match &s.source {
            SoundSource::Mix { mix } => mix.clone(),
            SoundSource::Tag { sound, .. } => sound.clone(),
        },
        What::Title(t) => t.title.clone(),
        What::Event(e) => e.call.clone(),
        _ => c.name.clone(),
    };
    format!("{what}. {}, from {}", seconds(c.len), seconds(c.at))
}

fn bar_of(c: &Clip, locked: bool) -> Bar {
    let kind = c.what.kind();
    let (comes, goes) = kind.fades();
    // A script's call has a moment and no length.
    let long = kind != Kind::Event;
    Bar {
        id: c.id as u32,
        from: c.at,
        to: if long { c.end() } else { c.at },
        name: clip_name(c),
        does: clip_does(c),
        sort: sort_of(kind),
        moves: !locked,
        trims: [!locked && long; 2],
        fades: (!locked && comes && goes).then_some([c.fade_in.ticks, c.fade_out.ticks]),
        about: false,
    }
}

/// The row of one value over a track's clips. A shot with no lens of its
/// own shows the game's.
fn curve_line(t: &Track, prop: &'static str, name: &str, depth: u8, keys: &mut BTreeMap<u32, KeyOf>) -> (Line, [f64; 2]) {
    let mut line = Line::new(prop_row(t.id, prop), Sort::Curve, name);
    line.depth = depth;
    // The samples of each clip: a tick, and the value's one number or three.
    let mut spans: Vec<Vec<(f32, Vec<f64>)>> = Vec::new();
    let mut found: Vec<(u64, u32, Option<f64>)> = Vec::new();
    for c in &t.clips {
        let props = c.what.props();
        let value = props.iter().find(|(p, _)| *p == prop).map(|(_, v)| v);
        let ends = [f64::from(c.at), f64::from(c.end())];
        match value {
            Some(v) => {
                let steps = if v.is_keyed() { (c.len / 2).clamp(1, 120) } else { 1 };
                let at = |i: u32| ends[0] + (ends[1] - ends[0]) * f64::from(i) / f64::from(steps);
                spans.push((0..=steps).map(|i| (at(i) as f32, v.value(c.content(at(i))))).collect());
                for time in v.times() {
                    let tick = c.track_time(time).round();
                    if (ends[0]..=ends[1]).contains(&tick) {
                        let one = if let Prop::Number(v) = v { Some(v.at(time)) } else { None };
                        found.push((c.id, tick as u32, one));
                    }
                }
            }
            None if prop == "fov" => spans.push(ends.map(|t| (t as f32, vec![lens()])).to_vec()),
            None => {}
        }
    }
    let [lo, hi] = ends_of(prop).unwrap_or_else(|| {
        let all = || spans.iter().flatten().flat_map(|(_, v)| v.iter().copied());
        let (lo, hi) = (all().fold(f64::INFINITY, f64::min), all().fold(f64::NEG_INFINITY, f64::max));
        if !lo.is_finite() {
            [0.0, 1.0]
        } else if hi - lo < 1e-6 {
            [lo - 1.0, hi + 1.0]
        } else {
            [lo, hi]
        }
    });
    let high = |v: f64| (((v - lo) / (hi - lo)) as f32).clamp(0.0, 1.0);
    let parts = spans.iter().flatten().map(|(_, v)| v.len()).max().unwrap_or(0);
    for part in 0..parts {
        let mut curve: Vec<(f32, f32)> = Vec::new();
        for (t, v) in spans.iter().flatten() {
            if let Some(v) = v.get(part) {
                curve.push((*t, high(*v)));
            }
        }
        line.curves.push(curve);
    }
    let own = ends_of(prop).is_some();
    for (clip, at, value) in found {
        let id = keys.len() as u32 + 1;
        keys.insert(id, KeyOf { clip, prop, at });
        // A value with no ends of its own only moves in time: its row's
        // ends move with it.
        line.dots.push(Dot { id, at, high: value.filter(|_| own).map(&high) });
    }
    if parts > 0 {
        line.ends = Some([said(prop, hi), said(prop, lo)]);
    }
    (line, [lo, hi])
}

/// How a page asks for a [`Sheet`].
pub struct Ask<'a> {
    /// Whether a row that has rows under it shows them.
    pub open: &'a dyn Fn(u32, bool) -> bool,
    /// Whether the level, or the build, has an object by this name.
    pub object: &'a dyn Fn(&str) -> bool,
    /// Every row's curves show, whatever is folded.
    pub curves: bool,
}

struct Rows<'a> {
    line: &'a Timeline,
    ask: &'a Ask<'a>,
    out: Sheet,
}

impl Rows<'_> {
    /// The rows of a track's values under it, or how many there are.
    fn values(&mut self, t: &Track, depth: u8, show: bool) -> usize {
        let mut names: Vec<&str> = t.clips.iter().flat_map(|c| c.what.props()).map(|(p, _)| p).collect();
        if t.kind == Kind::Camera && !t.clips.is_empty() {
            names.push("fov");
        }
        let mine: Vec<_> = PROPS.iter().filter(|(p, _)| names.contains(p)).collect();
        if show {
            for &&(prop, name) in &mine {
                let (line, ends) = curve_line(t, prop, name, depth, &mut self.out.keys);
                self.out.on.insert(line.id, On::Prop { track: t.id, prop, ends });
                self.out.lines.push(line);
            }
        }
        mine.len()
    }

    fn track(&mut self, t: &Track, depth: u8) {
        let id = t.id as u32;
        let main = &self.line.main;
        let locked = main.is_locked(t.id);
        let mut line = Line::new(id, sort_of(t.kind), t.name.clone());
        line.depth = depth;
        if t.kind.acts() && let Some(actor) = &t.actor {
            line.name.clone_from(actor);
        }
        line.muted = Some(!main.plays(t.id));
        line.bars = t.clips.iter().map(|c| bar_of(c, locked)).collect();
        match (t.kind, t.clips.as_slice()) {
            (Kind::Camera, clips) if !clips.is_empty() => line.note = count(clips.len(), "shot"),
            (Kind::Sound, [c]) => {
                line.name.clone_from(&c.name);
                line.note = match &c.what {
                    What::Sound(s) => match &s.source {
                        SoundSource::Mix { .. } => "mix",
                        SoundSource::Tag { looped: true, .. } => "loops",
                        SoundSource::Tag { .. } => "sound",
                    },
                    _ => "",
                }
                .into();
            }
            (Kind::Dialogue, [c]) => {
                if let What::Dialogue(l) = &c.what {
                    line.name = leaf(&l.sound).to_owned();
                }
                line.note = seconds(c.len);
            }
            _ => {}
        }
        let end = main.ticks();
        if t.kind == Kind::Title
            && let Some(c) = t.clips.iter().find(|c| c.end() > end)
        {
            let past = seconds(c.end() - end);
            line.wrong = Some(format!("{:?} stays up {past} past the end. Make the cinematic longer, or the title shorter", clip_name(c)));
        }
        line.does = match t.kind {
            Kind::Camera => "The shots, end to end. Drag the line between two to make one longer and the next shorter".into(),
            Kind::Event => "Calls of a script, each at its moment".into(),
            kind => format!("{} over time", kind.name()),
        };
        let open = self.ask.curves || (self.ask.open)(id, t.kind == Kind::Camera);
        let at = self.out.lines.len();
        self.out.on.insert(id, On::Track(t.id));
        self.out.lines.push(line);
        if self.values(t, depth + 1, open) > 0 {
            self.out.lines[at].folds = Some(open);
        }
    }

    /// Somebody's folder: what their body does on the folder's own row, and
    /// the rest under it.
    fn actor(&mut self, folder: &Track, name: &str, depth: u8) {
        let main = &self.line.main;
        let inside: Vec<&Track> = main.tracks.iter().filter(|t| t.within == Some(folder.id)).collect();
        let body = inside.iter().find(|t| t.kind == Kind::Body).copied();
        let id = folder.id as u32;
        let who = self.line.actor(name);
        let vehicle = who.is_some_and(|a| a.tag_parts().is_some_and(|(group, _)| group == "vehi"));
        let mut line = Line::new(id, if vehicle { Sort::Vehicle } else { Sort::Person }, name);
        line.depth = depth;
        line.does = format!("What {name} does. Drop a clip, a line or a sound on it");
        line.muted = Some(!main.plays(folder.id));
        if let Some(body) = body {
            line.bars = body.clips.iter().map(|c| bar_of(c, main.is_locked(body.id))).collect();
        }
        if let Some(a) = who.filter(|a| a.tag.is_none() && !(self.ask.object)(&a.object)) {
            line.wrong = Some(format!("The level has no object {:?}. Pick another for {name}", a.object));
        }
        let rest: Vec<&Track> = inside.into_iter().filter(|t| Some(t.id) != body.map(|b| b.id)).collect();
        let open = self.ask.curves || (self.ask.open)(id, false);
        line.folds = (!rest.is_empty()).then_some(open);
        self.out.on.insert(id, On::Actor(body.map_or(folder.id, |b| b.id), name.to_owned()));
        self.out.lines.push(line);
        if open {
            self.within(&rest, depth + 1);
        }
    }

    fn within(&mut self, tracks: &[&Track], depth: u8) {
        for t in tracks {
            match (&t.actor, t.kind) {
                (Some(name), Kind::Folder) => self.actor(t, name, depth),
                (None, Kind::Folder) => {
                    let id = t.id as u32;
                    let open = (self.ask.open)(id, true);
                    let mut line = Line::new(id, Sort::Folder, t.name.clone());
                    line.depth = depth;
                    line.folds = Some(open);
                    line.muted = Some(!self.line.main.plays(t.id));
                    line.does = "Tracks kept together".into();
                    self.out.on.insert(id, On::Track(t.id));
                    self.out.lines.push(line);
                    if open {
                        let inside: Vec<&Track> = self.line.main.tracks.iter().filter(|i| i.within == Some(t.id)).collect();
                        self.within(&inside, depth + 1);
                    }
                }
                _ => self.track(t, depth),
            }
        }
    }
}

/// A package cinematic's rows. One with no camera, sound or titles has an
/// empty row for each, to drop on.
pub fn of_line(line: &Timeline, ask: &Ask<'_>) -> Sheet {
    let mut rows = Rows { line, ask, out: Sheet { ticks: line.main.ticks(), ..Sheet::default() } };
    let top: Vec<&Track> = line.main.tracks.iter().filter(|t| t.within.is_none()).collect();
    let missing = |kind: Kind| !line.main.tracks.iter().any(|t| t.kind == kind);
    if missing(Kind::Camera) {
        rows.out.missing(Kind::Camera);
    }
    rows.within(&top, 0);
    for kind in [Kind::Sound, Kind::Title] {
        if missing(kind) {
            rows.out.missing(kind);
        }
    }
    rows.out
}

impl Sheet {
    fn missing(&mut self, kind: Kind) {
        let id = MISSING | sort_of(kind) as u32;
        let mut line = Line::new(id, sort_of(kind), kind.name());
        line.does = format!("Nothing yet. Drop {} here", if kind == Kind::Camera { "a shot" } else { "a sound or type a title" });
        self.on.insert(id, On::Missing(kind));
        self.lines.push(line);
    }

    /// Before any cinematic is there.
    pub fn nothing() -> Self {
        let mut sheet = Self::default();
        for kind in [Kind::Camera, Kind::Sound, Kind::Title] {
            sheet.missing(kind);
        }
        sheet
    }
}

/// Whether `row` is a helper script rather than a scene: it takes no
/// camera, is a stub or a command, or closes a segment
/// (`..._end_segment`). Helpers are listed apart.
pub fn is_helper(row: &Row) -> bool {
    !row.timeline.events.iter().any(|e| e.track == hs::cinematic::Track::Camera)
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

/// A script's tracks with its lighting calls on a **Lighting** track after
/// Sound, and its calls of other scripts on a **Helpers** one at the end.
pub fn sorted(tracks: Vec<script::Track>) -> Vec<script::Track> {
    let (mut lighting, mut helpers) = (Vec::new(), Vec::new());
    let mut out = tracks;
    for t in out.iter_mut().filter(|t| t.kind == script::Kind::Calls) {
        for item in std::mem::take(&mut t.items) {
            // What the script says it is comes first: a helper named
            // `sunset_cleanup` is a helper, whatever its name holds.
            if item.what == "script" {
                helpers.push(item);
            } else if lighting_call(&item.label) {
                lighting.push(item);
            } else {
                t.items.push(item);
            }
        }
    }
    let track = |name: &str, items| script::Track { kind: script::Kind::Calls, name: name.into(), actor: None, items };
    if !lighting.is_empty() {
        let at = out.iter().position(|t| t.kind == script::Kind::Sound).map_or(out.len(), |i| i + 1);
        out.insert(at, track("Lighting", lighting));
    }
    if !helpers.is_empty() {
        out.push(track("Helpers", helpers));
    }
    out
}

/// A level's own cutscene's rows, from its tracks ([`script::tracks`]).
pub fn of_script(piece: &SetPiece, tracks: &[script::Track], ticks: u32) -> Sheet {
    let mut sheet = Sheet { ticks, ..Sheet::default() };
    let mut number = 0;
    for (i, t) in tracks.iter().enumerate() {
        if t.items.is_empty() {
            continue;
        }
        let sort = match t.kind {
            script::Kind::Camera => Sort::Camera,
            script::Kind::Actor => Sort::Person,
            script::Kind::Dialogue => Sort::Line,
            script::Kind::Sound => Sort::Sound,
            script::Kind::Points => Sort::Points,
            script::Kind::Calls => Sort::Event,
        };
        let id = PROP | i as u32;
        let mut line = Line::new(id, sort, t.name.clone());
        line.note = match t.kind {
            script::Kind::Camera => count(t.items.len(), "shot"),
            _ => String::new(),
        };
        line.does = "The level's own: what its script can hold changes. Make it mine to change the rest".into();
        for item in &t.items {
            number += 1;
            // Only a counted sleep says how long a shot is.
            let longer = matches!(item.target, Target::Shot(s, _) if piece.shots.get(s).is_some_and(|s| s.sleep.is_some()));
            line.bars.push(Bar {
                id: number,
                from: item.start,
                to: item.end,
                name: if item.open { format!("about: {}", item.label) } else { item.label.clone() },
                does: if item.open { format!("{}. When depends on play: no sooner than {}", item.detail, seconds(item.start)) } else { item.detail.clone() },
                sort: match item.what {
                    "title" => Sort::Title,
                    "fade" => Sort::Fade,
                    _ => sort,
                },
                moves: item.movable,
                trims: [false, longer],
                fades: None,
                about: item.open,
            });
            sheet.targets.insert(number, item.target.clone());
        }
        sheet.on.insert(id, On::Script(i));
        sheet.lines.push(line);
    }
    sheet
}

#[cfg(test)]
#[path = "sheet_tests.rs"]
mod tests;
