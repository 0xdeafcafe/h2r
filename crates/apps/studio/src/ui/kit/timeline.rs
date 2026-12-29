//! A timeline: named tracks one under another, each with bars, keys or a
//! curve over the same time, under a ruler. Effects, clips, cinematics and
//! sounds are drawn with it. A screen describes its tracks ([`Timeline`]),
//! keeps what is looked at and picked ([`Span`]) and does what the timeline
//! answers ([`Hit`]); the timeline changes nothing itself. Times are in
//! seconds.

pub(crate) mod audio;
pub(crate) mod labels;
pub(crate) mod scrub;
mod sweep;

use std::collections::BTreeSet;

use dear_imgui_rs::{FocusedFlags, Key as Press, MouseButton, MouseCursor, TextureId, Ui, sys};

use super::card::{self, Shown};
use super::drag::{self, Carried};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, aside, exact, fill, finish, label, line, mid, scroll, text, tight, touch};
use crate::theme::{self, Paint, motion};

/// The starting width of the names rail and its drag limits.
const NAMES: f32 = 196.0;
const FILM_NAMES: f32 = 126.0;
const TALL_RULER: f32 = 24.0;
const FILM_ROW: f32 = 24.0;
/// A row of a timeline with a few bars that are all looked at together.
const TALL_ROW: f32 = 34.0;
/// How dark a bar that warns is, with its colour round it.
const WARNS: f32 = 0.75;
const SOUND_NAMES: f32 = 160.0;
const NAMES_BOUNDS: [f32; 2] = [120.0, 480.0];
/// How tall a track with a curve drags to.
const TALLEST: f32 = 160.0;
/// How near an end of a bar is a press on it, and how near a time catches.
const END: f32 = 5.0;
const CATCH: f32 = 6.0;
/// The corner of a bar that fades it.
const CORNER: f32 = 9.0;
/// A key, half across, and the painted diamond inside it.
const KEY: f32 = 5.0;
const KEY_MARK: f32 = 4.5;
/// How wide the line at an end of the part that is kept is.
const KEPT: f32 = 2.0;
/// The least a bar is wide, on the screen.
const LEAST: f32 = 4.0;
/// Space above and below a clip.
const CLIP_EDGE: f32 = 1.0;
const CLIP_INK: [f32; 4] = t::CLIP_INK;
const CLIP_SELECTED_INNER: [f32; 4] = t::CLIP_SELECTED_INNER;
const CLIP_FAINT: f32 = 0.45;
/// The least height of a bar that shows its picture.
const PICTURED: f32 = 36.0;
const RULER_TICK: [f32; 4] = t::RULER_TICK;
const LANE_RULE: [f32; 4] = t::LANE_RULE;
/// The room a track's switch takes, at the right of its name.
const SWITCH_W: f32 = 24.0;
/// Half the height of the words beside a bar's sound.
const HALF: f32 = 7.0;
/// How far a press goes before it is a drag.
const SLOP: f32 = 3.0;
/// How many frames a key that was asked for is waited for.
const FRESH: u8 = 6;
/// The room between two of the ruler's labels, at least.
const APART: f32 = 56.0;
/// The room a track's tick takes, at the left of its arrow.
const TICK_W: f32 = 16.0;
/// How much of a pinch or a turn of the wheel is how much nearer.
const NEARER: f32 = 1.15;

/// What a bar is, by its colour.
pub(crate) use super::tokens::ink;
pub(crate) use sweep::{Stretch, Wave};

/// How times are written on the ruler.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Clock {
    #[default]
    Seconds,
    /// Frames, this many a second.
    Frames(f32),
    /// Thousandths of a second, for what happens inside a frame.
    Millis,
    /// Hours of a day, midnight to midnight, each as a second is.
    Hours,
}

/// A bar. One that ends where it starts is a moment: its name is beside it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Clip<'a> {
    /// Its number, unlike any other bar's of the timeline.
    pub id: u32,
    pub from: f32,
    pub to: f32,
    /// The earliest and the latest it starts, where that differs each time.
    pub spread: Option<[f32; 2]>,
    pub name: &'a str,
    pub does: &'a str,
    pub colour: [f32; 4],
    pub moves: bool,
    /// Its start and its end drag alone.
    pub trims: [bool; 2],
    /// How long it fades in and out, for one that can.
    pub fades: Option<[f32; 2]>,
    /// The sound of it, drawn under a strip with its name.
    pub wave: Option<Wave<'a>>,
    /// It is there and does nothing.
    pub faint: bool,
    /// It asks to be looked at: a dark bar with its colour round it.
    pub warns: bool,
    /// What it shows, filling a bar tall enough for it. Its name is then at
    /// its foot.
    pub picture: Option<Shown>,
    /// At the right of its name: how long it is.
    pub note: &'a str,
}

/// A key, on a curve or alone on its track.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Key {
    /// Its number, unlike any other key's of the timeline.
    pub id: u32,
    pub at: f32,
    /// How far up its track, 0 to 1.
    pub value: Option<f32>,
}

/// A way a track is shown, turned on and off at the right of its name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Switch<'a> {
    pub icon: Icon,
    pub on: bool,
    pub tip: Tip<'a>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Track<'a> {
    pub id: u32,
    pub depth: u8,
    pub icon: Option<Icon>,
    pub name: &'a str,
    pub does: &'a str,
    /// At the right of its name: where it plays, how long it is.
    pub note: &'a str,
    /// Under its name, on a track tall enough.
    pub under: &'a str,
    /// It has tracks under it, and whether they show.
    pub folds: Option<bool>,
    /// Its height, for one with a curve; 0 is a plain track.
    pub high: f32,
    /// Its page fits it to the room there is: it has no edge to drag.
    pub fitted: bool,
    pub clips: Vec<Clip<'a>>,
    pub keys: Vec<Key>,
    /// Its curve as times and heights, 0 to 1. With two, the space between
    /// them is filled.
    pub lines: Vec<Vec<[f32; 2]>>,
    /// The colour of each of `lines`, for curves that are not one value's
    /// least and most: the space between them is not filled. The last is that
    /// of all after it too. Empty: all of them have the one colour.
    pub inks: &'a [[f32; 4]],
    /// The colour of it at one time after another, painted along its lane
    /// from each to the next.
    pub washes: Vec<(f32, [f32; 4])>,
    /// The numbers at the top and the foot of its curve.
    pub ends: Option<[&'a str; 2]>,
    /// The loudness of its sound over the time of its first bar, 0 to 1.
    pub wave: &'a [f32],
    /// It can be turned off, and whether it is.
    pub muted: Option<bool>,
    /// What is wrong with it and what to do: the track is red.
    pub wrong: Option<&'a str>,
    pub switch: Option<Switch<'a>>,
    pub audio: Option<audio::Controls>,
    /// Words beside the sound of its bars, by how far up that they are, 0 to
    /// 1. Those with no room under its name are left out.
    pub scale: &'a [(f32, &'a str)],
}

impl Track<'_> {
    fn height(&self) -> f32 {
        if self.high > 0.0 {
            self.high
        } else if !self.wave.is_empty() || self.clips.iter().any(|clip| clip.wave.is_some()) {
            size::WAVE_TRACK
        } else {
            size::TRACK
        }
    }
}

/// A named time on the ruler.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mark<'a> {
    pub at: f32,
    pub name: &'a str,
}

/// Something of a timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Item {
    Track(u32),
    Clip(u32),
    Key(u32),
}

/// What was asked of the timeline. A drag answers whole new times as it
/// goes, and `done` with the last, so a screen makes one undo step.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Hit {
    /// The playhead was put here; `done` when it was let go.
    Head { at: f32, done: bool },
    /// Something else is picked.
    Picked,
    /// Bars and when they start.
    Moved { clips: Vec<(u32, f32)>, done: bool },
    Trimmed { clip: u32, from: f32, to: f32, done: bool },
    Spread { clip: u32, spread: [f32; 2], done: bool },
    Faded { clip: u32, fades: [f32; 2], done: bool },
    /// Keys, their times and their heights.
    KeysMoved { keys: Vec<Key>, done: bool },
    /// A key for a track, at a time and, on a curve, at a height: a double
    /// click on an empty part of its lane, or K. On sound a double click on a
    /// waveform with a curve over it asks too, and a press on the curve.
    AddKey { track: u32, at: f32, value: Option<f32> },
    Folded(u32),
    Muted(u32),
    /// A track's [`Switch`].
    Switched(u32),
    /// A track's height.
    High { track: u32, high: f32 },
    Open(Item),
    Menu { on: Option<Item>, at: f32, anchor: Option<crate::ui::kit::popup_anchor::Rect> },
    /// The part that repeats, or none.
    Range(Option<[f32; 2]>),
    /// The part that is kept ([`Span::kept`]).
    Kept { part: [f32; 2], done: bool },
    Play,
    Delete,
    Duplicate,
    /// Something carried was let go here.
    Dropped { what: Carried, track: Option<u32>, at: f32 },
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.at.to_bits(), self.value.map(f32::to_bits)) == (other.id, other.at.to_bits(), other.value.map(f32::to_bits))
    }
}

/// The drag in hand.
#[derive(Clone, Debug, Default, PartialEq)]
enum Hand {
    #[default]
    None,
    Pan,
    Head,
    Range { from: f32 },
    Kept { end: usize, was: [f32; 2], moved: bool },
    Names,
    Clips { from: f32, was: Vec<(u32, f32, f32)>, first: usize, rows: [usize; 3], moved: bool, alone: u32 },
    Sweep(sweep::Sweep),
    Trim { clip: u32, end: usize, was: [f32; 2], moved: bool },
    Spread { clip: u32, end: usize, was: [f32; 2], moved: bool },
    Fade { clip: u32, end: usize, was: [f32; 2], moved: bool },
    Keys { from: [f32; 2], was: Vec<Key>, first: usize, high: f32, moved: bool },
    /// A key that was asked for, until its track has it: then it is in hand.
    /// `left` is how many frames that is waited for.
    Fresh { track: u32, from: [f32; 2], high: f32, left: u8 },
    High { track: u32, y: f32, was: f32 },
    Box(super::selection::Drag<BTreeSet<Item>>),
}

/// What a timeline shows and has picked, kept by the screen that shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Span {
    /// The time at the left edge, and how much time is in sight: 0 is all.
    from: f32,
    wide: f32,
    pub head: f32,
    pub picked: BTreeSet<Item>,
    /// The part of the time that is kept: a line at each end drags over all
    /// the tracks, and what is outside is dark.
    pub kept: Option<[f32; 2]>,
    names: f32,
    names_home: f32,
    ruler: f32,
    min_track: f32,
    hand: Hand,
    pinch: f32,
    /// Bring this track into sight.
    go: Option<u32>,
    /// A drag over sound picks a stretch of it.
    sweeps: bool,
    pub stretch: Option<Stretch>,
    rows: i32,
}

impl Default for Span {
    fn default() -> Self {
        Self {
            from: 0.0,
            wide: 0.0,
            head: 0.0,
            picked: BTreeSet::new(),
            kept: None,
            names: NAMES,
            names_home: NAMES,
            ruler: size::RULER,
            min_track: size::TRACK,
            hand: Hand::None,
            pinch: 0.0,
            go: None,
            sweeps: false,
            stretch: None,
            rows: 0,
        }
    }
}

impl Span {
    /// Film events and saved clips share a taller ruler and shorter name rail.
    pub(crate) fn film() -> Self {
        Self { min_track: FILM_ROW, ..Self::editor_ruler(FILM_NAMES) }
    }

    /// An editor timeline with the tall ruler and its own starting names rail.
    pub(crate) fn editor_ruler(names: f32) -> Self {
        Self { names, names_home: names, ruler: TALL_RULER, ..Self::default() }
    }

    /// Taller rows, for a few tracks.
    pub(crate) fn tall_rows(self) -> Self {
        Self { min_track: TALL_ROW, ..self }
    }

    pub(crate) fn day() -> Self {
        let names = size::SKYBOX_DAY_NAMES;
        Self { names, names_home: names, ..Self::default() }
    }

    fn ruler_height(&self) -> f32 {
        self.ruler
    }

    fn track_height(&self, track: &Track<'_>) -> f32 {
        let height = track.height();
        if track.high <= 0.0 { height.max(self.min_track) } else { height }
    }

    /// For a timeline whose tracks have no names beside them: one curve, in
    /// a pane.
    pub(crate) fn bare() -> Self {
        Self { names: 0.0, names_home: 0.0, ..Self::default() }
    }

    /// Show all of it.
    pub(crate) fn fit(&mut self) {
        (self.from, self.wide) = (0.0, 0.0);
    }

    /// The first and the last second in sight; none while all of it is.
    pub(crate) fn sight(&self) -> Option<[f32; 2]> {
        (self.wide > 0.0).then_some([self.from, self.from + self.wide])
    }

    /// Show from one second to another, or all of it.
    pub(crate) fn look(&mut self, sight: Option<[f32; 2]>) {
        match sight.map(|[a, b]| (a.min(b).max(0.0), a.max(b))) {
            Some((from, to)) if to - from > 0.0 && to.is_finite() => (self.from, self.wide) = (from, to - from),
            _ => self.fit(),
        }
    }

    /// Pick one thing alone.
    pub(crate) fn pick(&mut self, item: Item) {
        self.picked = BTreeSet::from([item]);
        if matches!(item, Item::Clip(_) | Item::Key(_)) {
            self.stretch = None;
        }
    }

    pub(crate) fn show_track(&mut self, track: u32) {
        self.go = Some(track);
    }

    /// Whether the playhead is being dragged.
    pub(crate) fn scrubbing(&self) -> bool {
        self.hand == Hand::Head
    }

    fn clips(&self) -> BTreeSet<u32> {
        self.picked.iter().filter_map(|i| if let Item::Clip(c) = i { Some(*c) } else { None }).collect()
    }

    fn keys(&self) -> BTreeSet<u32> {
        self.picked.iter().filter_map(|i| if let Item::Key(k) = i { Some(*k) } else { None }).collect()
    }

    /// A press on `item`: alone, or with Shift or Command as well. Whether
    /// what is picked changed.
    fn press(&mut self, item: Item, more: bool) -> bool {
        let was = self.picked.clone();
        // A stretch is not picked with bars or keys.
        let had = matches!(item, Item::Clip(_) | Item::Key(_)) && self.stretch.take().is_some();
        if more {
            if !self.picked.remove(&item) {
                self.picked.insert(item);
            }
        } else if !self.picked.contains(&item) {
            self.pick(item);
        }
        had || was != self.picked
    }
}

/// The time in sight, laid across the screen.
#[derive(Clone, Copy, Debug)]
struct Across {
    x: f32,
    from: f32,
    /// Points for a second.
    per: f32,
}

impl Across {
    /// `length` of time in `room` points, as `span` looks at it.
    fn new(span: &Span, x: f32, room: f32, length: f32) -> Self {
        let wide = if span.wide > 0.0 { span.wide } else { (length * 1.02).max(0.01) };
        Self { x, from: if span.wide > 0.0 { span.from } else { 0.0 }, per: room.max(1.0) / wide }
    }

    fn x(&self, at: f32) -> f32 {
        self.x + (at - self.from) * self.per
    }

    fn at(&self, x: f32) -> f32 {
        self.from + (x - self.x) / self.per
    }
}

/// The time between two labels of the ruler, and the marks between them.
fn steps(clock: Clock, per: f32) -> (f32, usize) {
    const SECONDS: [(f32, usize); 15] = [
        (0.01, 5),
        (0.02, 4),
        (0.05, 5),
        (0.1, 5),
        (0.2, 4),
        (0.5, 5),
        (1.0, 5),
        (2.0, 4),
        (5.0, 5),
        (10.0, 5),
        (30.0, 3),
        (60.0, 6),
        (120.0, 4),
        (300.0, 5),
        (600.0, 5),
    ];
    const FRAMES: [(f32, usize); 11] = [(1.0, 1), (2.0, 2), (5.0, 5), (10.0, 5), (30.0, 3), (60.0, 6), (150.0, 5), (300.0, 5), (900.0, 3), (1800.0, 6), (9000.0, 5)];
    const MILLIS: [(f32, usize); 13] = [
        (0.01, 5),
        (0.05, 5),
        (0.1, 5),
        (0.2, 4),
        (0.5, 5),
        (1.0, 5),
        (2.0, 4),
        (5.0, 5),
        (10.0, 5),
        (20.0, 4),
        (50.0, 5),
        (100.0, 5),
        (500.0, 5),
    ];
    const HOURS: [(f32, usize); 7] = [(0.25, 3), (0.5, 2), (1.0, 4), (2.0, 4), (3.0, 3), (6.0, 6), (12.0, 4)];
    let (list, each): (&[(f32, usize)], f32) = match clock {
        Clock::Hours => (&HOURS, 1.0),
        Clock::Seconds => (&SECONDS, 1.0),
        Clock::Millis => (&MILLIS, 0.001),
        Clock::Frames(rate) => (&FRAMES, 1.0 / rate.max(1.0)),
    };
    let fits = list.iter().find(|(s, _)| s * each * per >= APART).or(list.last());
    fits.map_or((1.0, 1), |(s, n)| (s * each, *n))
}

/// A time as the ruler writes it, `step` between its labels.
fn said(clock: Clock, at: f32, step: f32) -> String {
    match clock {
        Clock::Hours => {
            let minutes = (at * 60.0).round() as u32;
            format!("{:02}:{:02}", minutes / 60, minutes % 60)
        }
        Clock::Frames(rate) => format!("{}", (at * rate).round()),
        Clock::Millis if step < 0.000_1 => format!("{:.2} ms", at * 1000.0),
        Clock::Millis if step < 0.001 => format!("{:.1} ms", at * 1000.0),
        Clock::Millis => format!("{:.0} ms", at * 1000.0),
        Clock::Seconds if step < 0.1 => format!("{at:.2} s"),
        Clock::Seconds if step < 1.0 || at < 60.0 => format!("{at:.1} s"),
        Clock::Seconds => {
            let seconds = at.round() as u32;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
    }
}

/// A row that was drawn: which track, and where.
struct Row {
    track: usize,
    top: f32,
    high: f32,
    /// The part at the top that its curve stays out of: the names of bars
    /// that show their sound.
    strip: f32,
}

impl Row {
    /// How tall its curve is drawn.
    fn room(&self) -> f32 {
        (self.high - self.strip - 8.0).max(1.0)
    }

    /// How far up its curve the screen's `y` is, 0 to 1.
    fn up(&self, y: f32) -> f32 {
        (1.0 - (y - self.top - self.strip - 4.0) / self.room()).clamp(0.0, 1.0)
    }
}

/// Bars or keys that take a press this frame, by their number.
type Touches = Vec<(u32, Touch)>;

/// The parts of a row that was drawn.
struct Drawn {
    row: usize,
    name: Touch,
    keys: Touches,
    clips: Touches,
}

pub(crate) struct Timeline<'a> {
    pub id: &'a str,
    pub length: f32,
    pub clock: Clock,
    /// The least time there is: a frame. What is dragged keeps to it.
    pub step: f32,
    pub tracks: &'a [Track<'a>],
    pub marks: &'a [Mark<'a>],
    /// The part that repeats.
    pub range: Option<[f32; 2]>,
    /// What is dragged catches on the ends of the others.
    pub snap: bool,
    /// What a carried thing does here, or why it can't.
    pub takes: Option<&'a dyn Fn(&Carried) -> Option<Result<String, String>>>,
    pub off: Option<&'a str>,
}

impl Timeline<'_> {
    /// The timeline, `room` in points: its ruler, then its tracks.
    pub(crate) fn show(&self, ui: &Ui, room: [f32; 2], span: &mut Span) -> Vec<Hit> {
        self.show_with_band(ui, room, span, 0.0, |_, _, _| {}).0
    }

    /// Reserve a fixed band between the ruler and scrolling tracks. The
    /// band shares their time scale and name rail.
    pub(crate) fn show_with_band(
        &self,
        ui: &Ui,
        room: [f32; 2],
        span: &mut Span,
        height: f32,
        draw_band: impl FnOnce([f32; 2], f32, [f32; 2]),
    ) -> (Vec<Hit>, Vec<(u32, audio::Hit)>) {
        let mut hits = Vec::new();
        let mut audio = Vec::new();
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let live = crate::ui::kit::touch::posed().is_none() && self.off.is_none() && crate::ui::kit::touch::disabled::off_now().is_none();
        let corner = ui.cursor_screen_pos();
        let names = span.names.min(room[0] * 0.6);
        let lane = [corner[0] + names, corner[0] + room[0]];
        let across = Across::new(span, lane[0], lane[1] - lane[0], self.length);
        tight(ui, || {
            self.ruler(ui, corner, names, room[0], &across, live, span, &mut hits);
            let top = corner[1] + span.ruler_height();
            let height = height.min((room[1] - span.ruler_height()).max(0.0));
            if height > 0.0 {
                ui.set_cursor_screen_pos([corner[0], top]);
                draw_band([room[0], height], names, lane.map(|x| across.at(x)));
            }
            ui.set_cursor_screen_pos([corner[0], top + height]);
            let size = [room[0], (room[1] - span.ruler_height() - height).max(1.0)];
            scroll(ui, &format!("##{}-tracks", self.id), size, || {
                self.rows(ui, size, names, &across, live, span, &mut hits, &mut audio);
            });
        });
        if live {
            self.look(ui, corner, room, &across, span);
            if audio.is_empty() {
                self.keys(ui, span, &mut hits);
            }
        }
        if span.hand != Hand::None {
            crate::perf::keep_drawing("timeline");
        }
        (hits, audio)
    }

    fn clip(&self, id: u32) -> Option<&Clip<'_>> {
        self.tracks.iter().flat_map(|t| &t.clips).find(|c| c.id == id)
    }

    /// A time kept to the clock and inside the timeline.
    fn held(&self, at: f32) -> f32 {
        let at = at.max(0.0);
        if self.step > 0.0 { (at / self.step).round() * self.step } else { at }
    }

    /// Where a dragged time goes: to the nearest end near it, or to the
    /// clock. `not` are the bars and keys in hand.
    fn catch(&self, at: f32, per: f32, head: f32, not: &BTreeSet<Item>) -> f32 {
        if !self.snap {
            return self.held(at);
        }
        let near = CATCH / per;
        let clips = self.tracks.iter().flat_map(|t| &t.clips).filter(|c| !not.contains(&Item::Clip(c.id)));
        let keys = self.tracks.iter().flat_map(|t| &t.keys).filter(|k| !not.contains(&Item::Key(k.id)));
        let ends = clips.flat_map(|c| [c.from, c.to]).chain(keys.map(|k| k.at)).chain(self.marks.iter().map(|m| m.at)).chain([0.0, head, self.length]);
        let far = |e: &f32| (e - at).abs();
        let best = ends.filter(|e| far(e) <= near).min_by(|a, b| far(a).total_cmp(&far(b)));
        best.unwrap_or_else(|| self.held(at))
    }

    #[allow(clippy::too_many_arguments)]
    fn ruler(&self, ui: &Ui, corner: [f32; 2], names: f32, wide: f32, across: &Across, live: bool, span: &mut Span, hits: &mut Vec<Hit>) {
        let [x, y] = corner;
        let foot = y + span.ruler_height();
        let dl = theme::paint();
        fill(&dl, corner, [x + wide, foot], t::WINDOW);
        // The names' column, whose edge drags.
        self.edge(ui, "names", [x + names, y], span.ruler_height(), live, span);
        ui.set_cursor_screen_pos([x + names, y]);
        let tip = Tip::new("Ruler", "Click to go there, drag to play under the pointer. Shift and a drag sets the part that repeats").key(Bound::Own("Space"));
        let on = touch(ui, &format!("##{}-ruler", self.id), [(wide - names).max(1.0), span.ruler_height()], &tip);
        let _caption = crate::ui::kit::words::push_caption(ui);
        let (step, parts) = steps(self.clock, across.per);
        let clip = dl.clip(on.min, on.max);
        if let Some([a, b]) = self.range {
            fill(&dl, [across.x(a), y], [across.x(b), foot], theme::faded(t::ACCENT, 0.35));
        }
        let mut n = (across.from / step).floor().max(0.0) as i64;
        while across.x(n as f32 * step) < on.max[0] {
            let at = n as f32 * step;
            let mark = across.x(at).round();
            fill(&dl, [mark, foot - 8.0], [mark + 1.0, foot], RULER_TICK);
            let words = said(self.clock, at, step);
            // The last one is whole or not there.
            if mark + 4.0 + ui.calc_text_size(&words)[0] <= on.max[0] {
                text(ui, &dl, mark + 4.0, y, span.ruler_height() - 4.0, APART * 2.0, t::DIM, &words);
            }
            for k in 1..parts {
                let small = across.x(at + step * k as f32 / parts as f32).round();
                fill(&dl, [small, foot - 4.0], [small + 1.0, foot], RULER_TICK);
            }
            n += 1;
        }
        for m in self.marks {
            let at = across.x(m.at).round();
            fill(&dl, [at, y], [at + 1.0, foot], t::GOLD);
            text(ui, &dl, at + 4.0, y, span.ruler_height(), 120.0, t::GOLD, m.name);
        }
        let head = across.x(span.head).round();
        dl.add_poly(&[[head - 5.0, foot - 11.0], [head + 6.0, foot - 11.0], [head + 6.0, foot - 5.0], [head + 0.5, foot], [head - 5.0, foot - 5.0]], theme::ink(t::TEXT));
        drop(clip);
        if names > 0.0 {
            fill(&dl, [x + names - 1.0, y], [x + names, foot], t::LINE);
        }
        fill(&dl, [x, foot - 1.0], [x + wide, foot], t::LINE);
        let now = match self.clock {
            Clock::Seconds => format!("{:.3} of {:.2} s", span.head, self.length),
            Clock::Frames(rate) => format!("{} of {} frames", (span.head * rate).round(), (self.length * rate).round()),
            Clock::Millis => format!("{:.2} of {:.2} ms", span.head * 1000.0, self.length * 1000.0),
            Clock::Hours => said(Clock::Hours, span.head, 0.25),
        };
        if names > 0.0 && self.clock == Clock::Hours {
            // At the ruler, for what a screen has at the left of it.
            let w = ui.calc_text_size(&now)[0].ceil();
            text(ui, &dl, x + names - w - space::EDGE, y, span.ruler_height(), w + 1.0, t::TEXT, &now);
        } else if names > 0.0 {
            text(ui, &dl, x + space::EDGE, y, span.ruler_height(), names - 2.0 * space::EDGE, t::DIM, &now);
        }
        on.ring(ui, &dl, false);
        if !live {
            return;
        }
        let mouse = ui.io().mouse_pos()[0];
        let down = ui.is_mouse_down(MouseButton::Left);
        if on.pressed {
            span.hand = if ui.io().key_shift() { Hand::Range { from: self.held(across.at(mouse)) } } else { Hand::Head };
        }
        match span.hand {
            Hand::Head => {
                let at = self.held(across.at(mouse)).min(self.length);
                if at != span.head || !down {
                    span.head = at;
                    hits.push(Hit::Head { at, done: !down });
                }
            }
            Hand::Range { from } => {
                let at = self.held(across.at(mouse)).min(self.length);
                let range = if at == from { None } else { Some([from.min(at), from.max(at)]) };
                if !down || range != self.range {
                    hits.push(Hit::Range(range));
                }
            }
            Hand::Names => {
                span.names = (mouse - x).clamp(NAMES_BOUNDS[0], NAMES_BOUNDS[1]);
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            _ => return,
        }
        if !down {
            span.hand = Hand::None;
        }
    }

    /// The edge between the names and the bars, `high` tall from `at`.
    /// Whether it is under the pointer or in the hand.
    fn edge(&self, ui: &Ui, id: &str, at: [f32; 2], high: f32, live: bool, span: &mut Span) -> bool {
        if span.names <= 0.0 {
            return false;
        }
        ui.set_cursor_screen_pos([at[0] - 3.0, at[1]]);
        let tip = Tip::new("Names", "Drag to make the names wider. Double click puts them back");
        let edge = aside(ui, || exact(touch(ui, &format!("##{}-{id}", self.id), [6.0, high.max(1.0)], &tip)));
        let lit = edge.hovered || edge.held;
        if lit {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        if live && edge.pressed {
            span.hand = Hand::Names;
        }
        if live && edge.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            span.names = span.names_home;
        }
        lit
    }

    #[allow(clippy::too_many_arguments)]
    fn rows(&self, ui: &Ui, room: [f32; 2], names: f32, across: &Across, live: bool, span: &mut Span, hits: &mut Vec<Hit>, audio: &mut Vec<(u32, audio::Hit)>) {
        let [x, top] = ui.cursor_screen_pos();
        let (sight, width) = (ui.window_pos()[1], ui.content_region_avail()[0]);
        let mouse = ui.io().mouse_pos();
        let mut rows: Vec<Row> = Vec::with_capacity(self.tracks.len());
        let mut y = top;
        for (n, track) in self.tracks.iter().enumerate() {
            let high = span.track_height(track);
            rows.push(Row { track: n, top: y, high, strip: sweep::over(track) });
            y += high;
        }
        let all = (y - top).max(room[1]);
        if let Some(row) = span.go.take().and_then(|id| rows.iter().find(|r| self.tracks[r.track].id == id)) {
            let at = row.top - top;
            if row.top < sight || row.top + row.high > sight + room[1] {
                ui.set_scroll_y((at - room[1] * 0.4).max(0.0));
            }
        }
        // What takes a press is laid from the top down: the first one under
        // the pointer has it.
        let lit = self.edge(ui, "names-edge", [x + names, sight], room[1], live, span);
        let kept = self.kept(ui, [[x + names, sight], [x + width, sight + room[1]]], across, live, span, hits);
        let mut drawn: Vec<Drawn> = Vec::new();
        for (n, row) in rows.iter().enumerate() {
            if names > 0.0 && (row.top + row.high < sight || row.top > sight + room[1]) {
                // Out of sight: only its name, for Tab to reach it.
                let track = &self.tracks[row.track];
                ui.set_cursor_screen_pos([x, row.top]);
                let on = touch(ui, &label(track.name, &format!("{}-track-{}", self.id, track.id)), [names, row.high], &Tip::new(track.name, track.does));
                if live && on.focused && on.clicked && span.press(Item::Track(track.id), false) {
                    hits.push(Hit::Picked);
                }
                continue;
            }
            let (keys, clips) = self.touch_lane(ui, row, names, width, across, live, span, hits);
            let name = if names <= 0.0 { Touch::default() } else { self.name(ui, x, names, row, live, span, hits) };
            drawn.push(Drawn { row: n, name, keys, clips });
        }
        ui.set_cursor_screen_pos([x, top]);
        // The rail of a sound track has its own controls, drawn over this.
        if self.tracks.iter().any(|t| t.audio.is_some()) {
            ui.set_next_item_allow_overlap();
        }
        let ground = aside(ui, || touch(ui, &format!("##{}-lanes", self.id), [width, all], &Tip::new("Timeline", "Drag to pick what is in the box")));
        if ground.hovered {
            super::tips::withdraw();
            let over = span.sweeps && mouse[0] > x + names && !self.tracks.is_empty();
            ui.set_mouse_cursor(Some(if over { MouseCursor::TextInput } else { MouseCursor::Arrow }));
        }
        let view = [[x + names, sight], [x + width, sight + room[1]]];
        if live {
            self.press(ui, &ground, &rows, x + names, across, span, hits);
            self.drag(ui, &rows, across, view, span, hits);
        }

        let dl = theme::paint();
        fill(&dl, [x, top], [x + width, top + all], t::DOCUMENT);
        fill(&dl, [x, top], [x + names, top + all], t::PANE);
        for on in &drawn {
            let row = &rows[on.row];
            self.paint_row(ui, &dl, row, x, names, width, across, on, span);
            let track = &self.tracks[row.track];
            if let Some(controls) = track.audio {
                let area = super::layout::Area::new([x, row.top], [names, row.high]);
                area.overlay(ui, |area| {
                    if let Some(hit) = controls.show(ui, &format!("{}-track-{}", self.id, track.id), area)
                        && live
                    {
                        audio.push((track.id, hit));
                    }
                });
            }
        }
        if let Hand::Box(sweep) = &span.hand && sweep.active() {
            let a = [across.x(sweep.from[0]), top + sweep.from[1]];
            super::selection::paint(view, super::selection::bounds(a, mouse));
        }
        let clip = dl.clip([x + names, sight], [x + width, sight + room[1]]);
        self.paint_stretch(&dl, &rows, across, span);
        let end = across.x(self.length);
        fill(&dl, [end, sight], [x + width, sight + room[1]], t::SHADE);
        if let Some([from, to]) = span.kept {
            let ([left, top], [right, foot]) = ([x + names, sight], [x + width, sight + room[1]]);
            let (from, to) = (across.x(from).round(), across.x(to).round());
            fill(&dl, [left, top], [from.max(left), foot], t::SHADE);
            fill(&dl, [to.max(left), top], [right.min(end).max(to.max(left)), foot], t::SHADE);
            for (n, at) in [from, to - KEPT].into_iter().enumerate() {
                fill(&dl, [at, top], [at + KEPT, foot], if kept == Some(n) { t::LINK } else { t::ACCENT });
            }
        }
        let head = across.x(span.head).round();
        fill(&dl, [head, sight], [head + 1.0, sight + room[1]], t::TEXT);
        drop(clip);
        fill(&dl, [x + names - 1.0, sight], [x + names, sight + room[1]], if lit { t::LINK } else { t::LINE });
        if let Some(takes) = self.takes
            && let Some(what) = drag::land(ui, [x + names, sight], [x + width, sight + room[1]], |c| takes(c))
        {
            let track = rows.iter().find(|r| r.top <= mouse[1] && mouse[1] < r.top + r.high).map(|r| self.tracks[r.track].id);
            hits.push(Hit::Dropped { what, track, at: self.held(across.at(mouse[0])) });
        }
        super::touch::end_at(ui, [x, top + all]);
    }

    /// The two ends of the part that is kept, over `view`. The one under the
    /// pointer or in the hand.
    fn kept(&self, ui: &Ui, [min, max]: [[f32; 2]; 2], across: &Across, live: bool, span: &mut Span, hits: &mut Vec<Hit>) -> Option<usize> {
        let part = span.kept?;
        let mut lit = None;
        for (n, name, does) in [(0, "Starts here", "Drag to where it starts. What is before stays, and is not in it"), (1, "Ends here", "Drag to where it ends. What is after stays, and is not in it")] {
            let at = across.x(part[n]);
            if at < min[0] - END || at > max[0] + END {
                continue;
            }
            // Inside the part, so that the first and the last frame have it.
            let left = if n == 0 { at - 1.0 } else { at + 1.0 - END };
            ui.set_cursor_screen_pos([left.max(min[0]), min[1]]);
            let id = format!("##{}-kept-{n}", self.id);
            let on = aside(ui, || exact(touch(ui, &id, [END, (max[1] - min[1]).max(1.0)], &Tip::new(name, does))));
            if on.hovered || on.held {
                lit = Some(n);
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            if live && on.pressed {
                span.hand = Hand::Kept { end: n, was: part, moved: false };
            }
        }
        let down = ui.is_mouse_down(MouseButton::Left);
        if let Hand::Kept { end, was, moved } = &mut span.hand {
            let end = *end;
            *moved |= ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0)[0].abs() > SLOP;
            if *moved {
                let to = self.catch(across.at(ui.io().mouse_pos()[0]), across.per, span.head, &BTreeSet::new());
                let next = trimmed(*was, end, to.min(self.length), self.step);
                if next != part || !down {
                    hits.push(Hit::Kept { part: next, done: !down });
                }
            }
            lit = Some(end);
            if !down {
                span.hand = Hand::None;
            }
        }
        lit
    }

    /// A track's name with its tick and its arrow.
    #[allow(clippy::too_many_arguments)]
    fn name(&self, ui: &Ui, x: f32, names: f32, row: &Row, live: bool, span: &mut Span, hits: &mut Vec<Hit>) -> Touch {
        let track = &self.tracks[row.track];
        let line_h = row.high.min(span.ruler_height());
        aside(ui, || {
            if track.high > 0.0 && !track.fitted {
                ui.set_cursor_screen_pos([x, row.top + row.high - 3.0]);
                let foot = touch(ui, &format!("##{}-high-{}", self.id, track.id), [names, 4.0], &Tip::new("Height", "Drag to make it taller"));
                if foot.hovered || foot.held {
                    ui.set_mouse_cursor(Some(MouseCursor::ResizeNS));
                }
                if live && foot.pressed {
                    span.hand = Hand::High { track: track.id, y: ui.io().mouse_pos()[1], was: row.high };
                }
            }
            if let Some(muted) = track.muted.filter(|_| track.audio.is_none()) {
                ui.set_cursor_screen_pos([x, row.top]);
                let does = match (muted, span.sweeps) {
                    (true, _) => "Plays it again",
                    (false, false) => "Leaves it out while you look, and changes nothing",
                    (false, true) => "Leaves it out of the sound",
                };
                let tick = touch(ui, &format!("##{}-mute-{}", self.id, track.id), [TICK_W, line_h], &Tip::new(if muted { "Turn on" } else { "Mute" }, does));
                if live && tick.clicked {
                    hits.push(Hit::Muted(track.id));
                }
            }
            if let Some(switch) = &track.switch {
                ui.set_cursor_screen_pos([x + names - SWITCH_W, row.top]);
                let on = touch(ui, &format!("##{}-switch-{}", self.id, track.id), [size::ICON, line_h], &switch.tip);
                if live && on.clicked {
                    hits.push(Hit::Switched(track.id));
                }
            }
            if track.folds.is_some() {
                ui.set_cursor_screen_pos([x + TICK_W + f32::from(track.depth) * size::INDENT, row.top]);
                let arrow = touch(ui, &format!("##{}-fold-{}", self.id, track.id), [size::ARROW, line_h], &Tip::new("Fold", "Shows or hides what is under it").key(Bound::Focused("Left, Right")));
                if live && arrow.clicked {
                    hits.push(Hit::Folded(track.id));
                }
            }
        });
        ui.set_cursor_screen_pos([x, row.top]);
        let tip = Tip::new(track.name, track.does).note(track.wrong.unwrap_or(track.note)).key(Bound::Focused("Return"));
        let room = if track.audio.is_some() { [(names - audio::SWITCHES).max(1.0), line_h] } else { [names, row.high] };
        let on = touch(ui, &label(track.name, &format!("{}-track-{}", self.id, track.id)), room, &tip);
        super::focus::row(ui);
        if !live {
            return on;
        }
        let item = Item::Track(track.id);
        if on.pressed || (on.focused && on.clicked) {
            let more = ui.io().key_shift() || ui.io().key_super() || ui.io().key_ctrl();
            if !more && span.picked.len() > 1 {
                span.picked.clear();
            }
            if span.press(item, more) {
                hits.push(Hit::Picked);
            }
        }
        if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            hits.push(Hit::Open(item));
        }
        if on.asks_menu(ui) {
            if !span.picked.contains(&item) {
                span.pick(item);
                hits.push(Hit::Picked);
            }
            hits.push(Hit::Menu { on: Some(item), at: span.head, anchor: Some(on.rect()) });
        }
        if let Some(open) = track.folds
            && (on.key(ui, Press::LeftArrow) && open || on.key(ui, Press::RightArrow) && !open)
        {
            hits.push(Hit::Folded(track.id));
        }
        on
    }

    /// The keys and the bars of a track that take a press.
    #[allow(clippy::too_many_arguments)]
    fn touch_lane(&self, ui: &Ui, row: &Row, names: f32, width: f32, across: &Across, live: bool, span: &mut Span, hits: &mut Vec<Hit>) -> (Touches, Touches) {
        let track = &self.tracks[row.track];
        let left = ui.window_pos()[0] + names;
        let right = ui.window_pos()[0] + width;
        let more = ui.io().key_shift() || ui.io().key_super() || ui.io().key_ctrl();
        let double = ui.is_mouse_double_clicked(MouseButton::Left);
        let mouse = ui.io().mouse_pos();
        let (mut keys, mut clips) = (Vec::new(), Vec::new());
        for k in &track.keys {
            let c = key_at(k, row, across);
            if c[0] < left - KEY || c[0] > right + KEY {
                continue;
            }
            ui.set_cursor_screen_pos([c[0] - KEY - 1.0, c[1] - KEY - 1.0]);
            let does = "Drag to move it. Shift keeps it level or upright";
            let on = exact(touch(ui, &format!("##{}-key-{}", self.id, k.id), [2.0 * KEY + 2.0; 2], &Tip::new("Key", does).note(&said(if self.clock == Clock::Hours { Clock::Hours } else { Clock::Seconds }, k.at, 0.01))));
            keys.push((k.id, on));
            if !live {
                continue;
            }
            let item = Item::Key(k.id);
            if on.pressed || (on.focused && on.clicked) {
                if span.press(item, more) {
                    hits.push(Hit::Picked);
                }
                let picked = span.keys();
                let was: Vec<Key> = self.tracks.iter().flat_map(|t| &t.keys).filter(|k| picked.contains(&k.id)).copied().collect();
                if on.pressed && let Some(first) = was.iter().position(|w| w.id == k.id) {
                    span.hand = Hand::Keys { from: [across.at(mouse[0]), mouse[1]], was, first, high: row.room(), moved: false };
                }
            }
            self.menu_on(ui, &on, item, k.at, across, span, hits);
        }
        for c in &track.clips {
            let (a, b) = clip_at(c, row, across);
            if b[0] < left || a[0] > right {
                continue;
            }
            let seen = [a[0].max(left), b[0].min(right)];
            // The lighter part is a bar's own, before and after its start.
            if let Some(spread) = c.spread.filter(|s| s[1] > s[0]) {
                aside(ui, || {
                    for (end, at) in spread.into_iter().enumerate() {
                        let px = across.x(at);
                        if px < left || px > right {
                            continue;
                        }
                        ui.set_cursor_screen_pos([px - END, b[1] - 6.0]);
                        let name = ["Starts at least", "Starts at most"][end];
                        let on = exact(touch(ui, &format!("##{}-spread-{}-{end}", self.id, c.id), [2.0 * END, 7.0], &Tip::new(name, "Drag to change how much its start differs each time")));
                        if on.hovered || on.held {
                            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
                        }
                        if live && on.pressed {
                            span.hand = Hand::Spread { clip: c.id, end, was: spread, moved: false };
                        }
                    }
                });
            }
            ui.set_cursor_screen_pos([seen[0], a[1]]);
            let tip = Tip::new(c.name, c.does).key(Bound::Focused("Return"));
            let on = exact(touch(ui, &label(c.name, &format!("{}-clip-{}", self.id, c.id)), [(seen[1] - seen[0]).max(1.0), b[1] - a[1]], &tip));
            clips.push((c.id, on));
            let part = part_of(c, a, b, mouse, across);
            let line = (part == Part::Body && !more).then(|| on_line(track, row, across, mouse)).flatten();
            if on.hovered {
                ui.set_mouse_cursor(Some(match part {
                    Part::Middle if c.moves => MouseCursor::Hand,
                    Part::Middle => MouseCursor::Arrow,
                    Part::Body if line.is_some() => MouseCursor::Hand,
                    Part::Body => MouseCursor::TextInput,
                    Part::End(_) => MouseCursor::ResizeEW,
                    Part::Fade(_) => MouseCursor::ResizeNWSE,
                }));
            }
            if !live {
                continue;
            }
            let item = Item::Clip(c.id);
            let shift = ui.io().key_shift();
            if on.pressed && line.is_some() {
                self.add_key(row, across.at(mouse[0]), line, mouse[1], span, hits);
            } else if on.pressed && part == Part::Body && (shift || !more) {
                span.hand = self.sweep(span, across.at(mouse[0]), row.track, Some(c.id), across, shift);
            } else if on.pressed || (on.focused && on.clicked) {
                if span.press(item, more) {
                    hits.push(Hit::Picked);
                }
                if on.pressed {
                    let was = [c.from, c.to];
                    span.hand = match part {
                        Part::End(end) => Hand::Trim { clip: c.id, end, was, moved: false },
                        Part::Fade(end) => Hand::Fade { clip: c.id, end, was: c.fades.unwrap_or_default(), moved: false },
                        Part::Middle | Part::Body => self.hold(span, c.id, across.at(mouse[0])),
                    };
                    span.rows = 0;
                }
            }
            if on.hovered && double && part == Part::Body && !track.lines.is_empty() {
                if line.is_none() {
                    self.add_key(row, across.at(mouse[0]), Some(row.up(mouse[1])), mouse[1], span, hits);
                }
            } else if on.hovered && double {
                span.hand = Hand::None;
                hits.push(Hit::Open(item));
            }
            self.menu_on(ui, &on, item, c.from, across, span, hits);
        }
        (keys, clips)
    }

    /// The picked bars that move, taken by `clip`.
    fn hold(&self, span: &Span, clip: u32, from: f32) -> Hand {
        let picked = span.clips();
        let all = self.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.moves && picked.contains(&c.id));
        let was: Vec<(u32, f32, f32)> = all.map(|c| (c.id, c.from, c.to)).collect();
        match was.iter().position(|w| w.0 == clip) {
            Some(first) => {
                let rows = sweep::rows_of(self.tracks, &was, first);
                Hand::Clips { from, was, first, rows, moved: false, alone: clip }
            }
            None => Hand::None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn menu_on(&self, ui: &Ui, on: &Touch, item: Item, at: f32, across: &Across, span: &mut Span, hits: &mut Vec<Hit>) {
        let right = on.right_click(ui);
        if right || on.menu_key(ui) {
            let at = self.held(if right { across.at(ui.io().mouse_pos()[0]) } else { at });
            let swept = span.stretch.as_ref().is_some_and(|s| (s.from..=s.to).contains(&at));
            if !swept && !span.picked.contains(&item) {
                span.pick(item);
                hits.push(Hit::Picked);
            }
            hits.push(Hit::Menu { on: Some(item), at, anchor: Some(on.rect()) });
        }
    }

    /// Presses on nothing: a box, or the menu.
    #[allow(clippy::too_many_arguments)]
    fn press(&self, ui: &Ui, ground: &Touch, rows: &[Row], lane: f32, across: &Across, span: &mut Span, hits: &mut Vec<Hit>) {
        let mouse = ui.io().mouse_pos();
        if ui.is_window_hovered() && ui.is_mouse_clicked(MouseButton::Middle) {
            span.hand = Hand::Pan;
        }
        if !ground.hovered && !ground.pressed {
            return;
        }
        let at = across.at(mouse[0]);
        if ui.is_mouse_double_clicked(MouseButton::Left) && mouse[0] > lane {
            let row = rows.iter().find(|r| r.top <= mouse[1] && mouse[1] < r.top + r.high);
            if let Some(r) = row {
                let track = &self.tracks[r.track];
                let value = (!track.lines.is_empty()).then(|| r.up(mouse[1]));
                self.add_key(r, at, value, mouse[1], span, hits);
            }
        } else if ground.pressed && span.sweeps && mouse[0] > lane {
            let shift = ui.io().key_shift();
            let n = sweep::row_at(rows, mouse[1]);
            let line = rows.get(n).filter(|_| !shift).and_then(|r| Some((r, on_line(&self.tracks[r.track], r, across, mouse)?)));
            match line {
                Some((r, value)) => self.add_key(r, at, Some(value), mouse[1], span, hits),
                None => span.hand = self.sweep(span, at, n, None, across, shift),
            }
        } else if ground.pressed {
            let from = [at, mouse[1] - ground.min[1]];
            let sweep = super::selection::Drag::new(ui, from, span.picked.clone());
            if sweep.mode == super::selection::Mode::Replace && !span.picked.is_empty() {
                span.picked.clear();
                hits.push(Hit::Picked);
            }
            span.hand = Hand::Box(sweep);
        }
        if ui.is_mouse_clicked(MouseButton::Right) {
            hits.push(Hit::Menu { on: None, at: self.held(at), anchor: None });
        }
    }

    /// Asks for a key on the track of `row`. On sound it is in hand as soon as
    /// it is there, for a press that goes on as a drag.
    fn add_key(&self, row: &Row, at: f32, value: Option<f32>, y: f32, span: &mut Span, hits: &mut Vec<Hit>) {
        let (track, at) = (self.tracks[row.track].id, self.held(at));
        hits.push(Hit::AddKey { track, at, value });
        if span.sweeps && value.is_some() {
            span.hand = Hand::Fresh { track, from: [at, y], high: row.room(), left: FRESH };
        }
    }

    /// What is in hand follows the pointer, and ends with the button.
    fn drag(&self, ui: &Ui, rows: &[Row], across: &Across, view: super::selection::Bounds, span: &mut Span, hits: &mut Vec<Hit>) {
        let down = ui.is_mouse_down(MouseButton::Left);
        let mouse = ui.io().mouse_pos();
        let at = across.at(mouse[0]);
        let past = {
            let [x, y] = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0);
            x.hypot(y) > SLOP
        };
        let mut hand = std::mem::take(&mut span.hand);
        let ended = match &mut hand {
            Hand::None => return,
            Hand::Pan => {
                let by = ui.io().mouse_delta()[0];
                self.pan(span, across, -by / across.per);
                !ui.is_mouse_down(MouseButton::Middle)
            }
            // The ruler's own.
            Hand::Head | Hand::Range { .. } | Hand::Names | Hand::Kept { .. } => {
                span.hand = hand;
                return;
            }
            Hand::Sweep(s) => {
                self.sweeps(s, at, sweep::row_at(rows, mouse[1]), past, down, across, span, hits);
                !down
            }
            Hand::Clips { from, was, first, rows: own, moved, alone } => {
                *moved |= past;
                if *moved {
                    let not: BTreeSet<Item> = was.iter().map(|w| Item::Clip(w.0)).collect();
                    let (_, a, b) = was[*first];
                    let to = a + at - *from;
                    // Either end catches, the nearer one first.
                    let start = self.catch(to, across.per, span.head, &not);
                    let end = self.catch(to + b - a, across.per, span.head, &not) - (b - a);
                    let on_clock = |v: f32| (v - self.held(v)).abs() < 1e-6;
                    let to = if on_clock(start) && !on_clock(end + b - a) { end } else { start };
                    let least = was.iter().map(|w| w.1).fold(f32::INFINITY, f32::min);
                    let by = (to - a).max(-least);
                    let clips: Vec<(u32, f32)> = was.iter().map(|w| (w.0, w.1 + by)).collect();
                    let mut changed = clips.iter().any(|(id, from)| self.clip(*id).is_none_or(|c| (c.from - from).abs() > 1e-6));
                    if span.sweeps {
                        let rows = sweep::down_to(*own, sweep::row_at(rows, mouse[1]), self.tracks.len());
                        changed |= std::mem::replace(&mut span.rows, rows) != rows;
                    }
                    if changed || !down {
                        hits.push(Hit::Moved { clips, done: !down });
                    }
                } else if !down && span.picked.len() > 1 && !ui.io().key_shift() && !ui.io().key_super() && !ui.io().key_ctrl() {
                    span.pick(Item::Clip(*alone));
                    hits.push(Hit::Picked);
                }
                !down
            }
            Hand::Trim { clip, end, was, moved } => {
                *moved |= past;
                if *moved {
                    let to = self.catch(at, across.per, span.head, &BTreeSet::from([Item::Clip(*clip)]));
                    let [from, until] = trimmed(*was, *end, to, self.step);
                    hits.push(Hit::Trimmed { clip: *clip, from, to: until, done: !down });
                }
                !down
            }
            Hand::Spread { clip, end, was, moved } => {
                *moved |= past;
                if *moved {
                    let mut spread = *was;
                    spread[*end] = self.held(at);
                    spread = if *end == 0 { [spread[0].min(spread[1]), spread[1]] } else { [spread[0], spread[1].max(spread[0])] };
                    hits.push(Hit::Spread { clip: *clip, spread, done: !down });
                }
                !down
            }
            Hand::Fade { clip, end, was, moved } => {
                *moved |= past;
                if *moved && let Some(c) = self.clip(*clip) {
                    let mut fades = *was;
                    let long = if *end == 0 { at - c.from } else { c.to - at };
                    fades[*end] = self.held(long).min((c.to - c.from - fades[1 - *end]).max(0.0));
                    hits.push(Hit::Faded { clip: *clip, fades, done: !down });
                }
                !down
            }
            Hand::Keys { from, was, first, high, moved } => {
                *moved |= past;
                if *moved {
                    let not: BTreeSet<Item> = was.iter().map(|k| Item::Key(k.id)).collect();
                    let grabbed = was[*first];
                    let mut by = self.catch(grabbed.at + at - from[0], across.per, span.head, &not) - grabbed.at;
                    let mut up = (from[1] - mouse[1]) / *high;
                    if ui.io().key_shift() {
                        if (by * across.per).abs() < (up * *high).abs() { by = 0.0 } else { up = 0.0 }
                    }
                    let keys = was.iter().map(|k| Key { at: (k.at + by).max(0.0), value: k.value.map(|v| (v + up).clamp(0.0, 1.0)), ..*k }).collect();
                    hits.push(Hit::KeysMoved { keys, done: !down });
                }
                !down
            }
            Hand::Fresh { track, from, high, left } => {
                let off = |k: &Key| (k.at - from[0]).abs();
                let keys = self.tracks.iter().filter(|t| t.id == *track).flat_map(|t| &t.keys);
                let made = keys.copied().min_by(|a, b| off(a).total_cmp(&off(b))).filter(|k| off(k) <= self.step.max(1e-3));
                if let Some(key) = made {
                    span.pick(Item::Key(key.id));
                    hits.push(Hit::Picked);
                    if down {
                        span.hand = Hand::Keys { from: *from, was: vec![key], first: 0, high: *high, moved: false };
                    }
                    return;
                }
                *left = left.saturating_sub(1);
                *left == 0
            }
            Hand::High { track, y, was } => {
                let sound = self.tracks.iter().any(|t| t.id == *track && t.audio.is_some());
                let limits = if sound { [audio::COMPACT, 2.0 * audio::DETAIL] } else { [size::TRACK, TALLEST] };
                let high = (*was + mouse[1] - *y).clamp(limits[0], limits[1]);
                hits.push(Hit::High { track: *track, high });
                ui.set_mouse_cursor(Some(MouseCursor::ResizeNS));
                !down
            }
            Hand::Box(sweep) => {
                use super::selection::{self, Follow};
                match sweep.follow(ui) {
                    Follow::Click => true,
                    Follow::Waiting => false,
                    Follow::Cancelled => {
                        span.picked.clone_from(&sweep.before);
                        hits.push(Hit::Picked);
                        true
                    }
                    Follow::Box { point, done } => {
                        if !done {
                            selection::scroll(ui, point, view);
                            let by = selection::edge_speed(point[0], view[0][0], view[1][0]);
                            if by != 0.0 {
                                self.pan(span, across, by / across.per);
                            }
                        }
                        let end = selection::clamp(point, view);
                        let top = rows.first().map_or(view[0][1], |r| r.top);
                        let from = [sweep.from[0], top + sweep.from[1]];
                        let [a, b] = selection::bounds(from, [across.at(end[0]), end[1]]);
                        let picked = sweep.mode.apply(&sweep.before, self.within(rows, [a[0], b[0]], [a[1], b[1]], across));
                        if picked != span.picked {
                            span.picked = picked;
                            hits.push(Hit::Picked);
                        }
                        done
                    }
                }
            }
        };
        if !ended {
            span.hand = hand;
        }
    }

    /// The bars and keys a box touches.
    fn within(&self, rows: &[Row], times: [f32; 2], highs: [f32; 2], across: &Across) -> BTreeSet<Item> {
        let mut out = BTreeSet::new();
        for row in rows.iter().filter(|r| r.top < highs[1] && r.top + r.high > highs[0]) {
            let track = &self.tracks[row.track];
            out.extend(track.clips.iter().filter(|c| c.from <= times[1] && c.to >= times[0]).map(|c| Item::Clip(c.id)));
            let keys = track.keys.iter().filter(|k| {
                let y = key_at(k, row, across)[1];
                (times[0]..=times[1]).contains(&k.at) && (highs[0]..=highs[1]).contains(&y)
            });
            out.extend(keys.map(|k| Item::Key(k.id)));
        }
        out
    }

    fn pan(&self, span: &mut Span, across: &Across, by: f32) {
        if span.wide > 0.0 {
            span.from = (across.from + by).clamp(0.0, (self.length - span.wide * 0.5).max(0.0));
        }
    }

    /// The wheel and a pinch zoom on the pointer or go along.
    fn look(&self, ui: &Ui, corner: [f32; 2], room: [f32; 2], across: &Across, span: &mut Span) {
        if !ui.is_mouse_hovering_rect(corner, [corner[0] + room[0], corner[1] + room[1]]) || !ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS) {
            return;
        }
        let (wheel, aside) = (ui.io().mouse_wheel(), ui.io().mouse_wheel_h());
        span.pinch += crate::ui::interact::pinch_take();
        let near = if ui.io().key_super() || ui.io().key_ctrl() || ui.is_mouse_hovering_rect([across.x, corner[1]], [corner[0] + room[0], corner[1] + span.ruler_height()]) { wheel } else { 0.0 };
        let factor = NEARER.powf(near) * (1.0 + std::mem::take(&mut span.pinch)).clamp(0.5, 2.0);
        if factor != 1.0 {
            let x = ui.io().mouse_pos()[0];
            self.nearer(span, across, x, (corner[0] + room[0] - across.x).max(1.0), factor);
        } else if aside != 0.0 || (wheel != 0.0 && ui.io().key_shift()) {
            let turns = if aside == 0.0 { wheel } else { aside };
            self.pan(span, across, -turns * 40.0 / across.per);
        }
    }

    /// `factor` times nearer, the time at `x` staying where it is.
    fn nearer(&self, span: &mut Span, across: &Across, x: f32, room: f32, factor: f32) {
        let all = (self.length * 1.02).max(0.01);
        let wide = (room / (across.per * factor)).max(self.step.max(0.001) * 4.0);
        if wide >= all {
            span.fit();
            return;
        }
        let keep = across.at(x.max(across.x));
        span.wide = wide;
        span.from = (keep - (x.max(across.x) - across.x) * wide / room).clamp(0.0, all - wide);
    }

    fn keys(&self, ui: &Ui, span: &mut Span, hits: &mut Vec<Hit>) {
        if ui.is_key_pressed(Press::Escape) && self.put_back(span, hits) {
            return;
        }
        if !ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) || ui.io().want_text_input() {
            return;
        }
        let (shift, command) = (ui.io().key_shift(), ui.io().key_super() || ui.io().key_ctrl());
        // Its own keys while something of it is picked: the arrows do not
        // also move the keyboard's ring.
        let owner = ui.get_id(&format!("##{}-keys", self.id)).raw();
        let pressed = |key: Press| {
            // SAFETY: names the key's owner on the UI thread's context.
            unsafe { sys::igSetKeyOwner(key as sys::ImGuiKey, owner, 0) };
            ui.is_key_pressed(key)
        };
        let any = !span.picked.is_empty() || span.stretch.is_some();
        if command {
            if ui.is_key_pressed(Press::D) && any {
                hits.push(Hit::Duplicate);
            }
            return;
        }
        let frame = if self.step > 0.0 { self.step } else { 1.0 / 30.0 };
        let mut go = None;
        if pressed(Press::Space) {
            hits.push(Hit::Play);
        }
        if ui.is_key_pressed(Press::Home) {
            go = Some(0.0);
        }
        if ui.is_key_pressed(Press::End) {
            go = Some(self.length);
        }
        for (key, by) in [(Press::Comma, -frame), (Press::Period, frame)] {
            if ui.is_key_pressed(key) {
                go = Some(self.held(span.head + by).min(self.length));
            }
        }
        if let Some(at) = go {
            span.head = at;
            hits.push(Hit::Head { at, done: true });
        }
        let range = self.range.unwrap_or([0.0, self.length]);
        if ui.is_key_pressed(Press::I) {
            hits.push(Hit::Range(Some([span.head.min(range[1]), range[1]])));
        }
        if ui.is_key_pressed(Press::O) {
            hits.push(Hit::Range(Some([range[0].min(span.head), span.head])));
        }
        if ui.is_key_pressed(Press::F) {
            self.show_picked(span);
        }
        if ui.is_key_pressed(Press::K)
            && let Some(track) = span.picked.iter().find_map(|i| if let Item::Track(t) = i { Some(*t) } else { None })
        {
            hits.push(Hit::AddKey { track, at: span.head, value: None });
        }
        if (ui.is_key_pressed(Press::Delete) || ui.is_key_pressed(Press::Backspace)) && any {
            hits.push(Hit::Delete);
        }
        let (clips, keys) = (span.clips(), span.keys());
        if clips.is_empty() && keys.is_empty() && !span.sweeps {
            return;
        }
        let far = if span.sweeps { self.nudged() } else { frame * if shift { 10.0 } else { 1.0 } };
        for (key, by) in [(Press::LeftArrow, -far), (Press::RightArrow, far)] {
            if !pressed(key) || span.sweeps && self.nudge(span, by.signum(), shift, hits) {
                continue;
            }
            span.rows = 0;
            let moving = || self.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.moves && clips.contains(&c.id));
            if moving().next().is_some() {
                let by = by.max(-moving().map(|c| c.from).fold(f32::INFINITY, f32::min));
                hits.push(Hit::Moved { clips: moving().map(|c| (c.id, c.from + by)).collect(), done: true });
            }
            if !keys.is_empty() {
                let all = self.tracks.iter().flat_map(|t| &t.keys).filter(|k| keys.contains(&k.id));
                hits.push(Hit::KeysMoved { keys: all.map(|k| Key { at: (k.at + by).max(0.0), ..*k }).collect(), done: true });
            }
        }
        if span.sweeps {
            // The screen's, and not the keyboard's ring's.
            pressed(Press::UpArrow);
            pressed(Press::DownArrow);
        }
        let up = if shift { 0.1 } else { 0.01 };
        for (key, by) in [(Press::UpArrow, up), (Press::DownArrow, -up)] {
            if !keys.is_empty() && pressed(key) {
                let all = self.tracks.iter().flat_map(|t| &t.keys).filter(|k| keys.contains(&k.id));
                hits.push(Hit::KeysMoved { keys: all.map(|k| Key { value: k.value.map(|v| (v + by).clamp(0.0, 1.0)), ..*k }).collect(), done: true });
            }
        }
    }

    /// Look at the picked bars and keys, or at all of it.
    fn show_picked(&self, span: &mut Span) {
        if span.near() {
            return;
        }
        let (clips, keys) = (span.clips(), span.keys());
        let bars = self.tracks.iter().flat_map(|t| &t.clips).filter(|c| clips.contains(&c.id)).flat_map(|c| [c.from, c.to]);
        let points = self.tracks.iter().flat_map(|t| &t.keys).filter(|k| keys.contains(&k.id)).map(|k| k.at);
        let (a, b) = bars.chain(points).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
        if a > b {
            span.fit();
            return;
        }
        let edge = ((b - a) * 0.2).max(self.step.max(0.01) * 2.0);
        span.wide = b - a + 2.0 * edge;
        span.from = (a - edge).max(0.0);
    }

    /// Escape puts back what is in hand.
    fn put_back(&self, span: &mut Span, hits: &mut Vec<Hit>) -> bool {
        span.rows = 0;
        match std::mem::take(&mut span.hand) {
            Hand::None => return false,
            Hand::Sweep(s) => {
                s.put_back(span);
                hits.push(Hit::Picked);
            }
            Hand::Clips { was, moved: true, .. } => hits.push(Hit::Moved { clips: was.iter().map(|w| (w.0, w.1)).collect(), done: true }),
            Hand::Kept { was, moved: true, .. } => hits.push(Hit::Kept { part: was, done: true }),
            Hand::Trim { clip, was, moved: true, .. } => hits.push(Hit::Trimmed { clip, from: was[0], to: was[1], done: true }),
            Hand::Spread { clip, was, moved: true, .. } => hits.push(Hit::Spread { clip, spread: was, done: true }),
            Hand::Fade { clip, was, moved: true, .. } => hits.push(Hit::Faded { clip, fades: was, done: true }),
            Hand::Keys { was, moved: true, .. } => hits.push(Hit::KeysMoved { keys: was, done: true }),
            Hand::Box(sweep) => {
                span.picked = sweep.before;
                hits.push(Hit::Picked);
            }
            _ => {}
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row(&self, ui: &Ui, dl: &Paint, row: &Row, x: f32, names: f32, width: f32, across: &Across, drawn: &Drawn, span: &Span) {
        let Drawn { name, keys, clips, .. } = drawn;
        let track = &self.tracks[row.track];
        let (a, b) = ([x, row.top], [x + width, row.top + row.high]);
        let lane = [x + names, row.top];
        let picked = span.picked.contains(&Item::Track(track.id)) || track.clips.iter().any(|c| span.picked.contains(&Item::Clip(c.id)));
        let faint = if track.muted == Some(true) { CLIP_FAINT } else { 1.0 };
        let under = if track.depth > 0 { t::TRACK_SUB } else { t::DOCUMENT };
        fill(dl, lane, b, if picked { motion::blend(under, t::SELECTED, 0.22) } else { under });
        let rest = if picked { t::SELECTED } else { t::PANE };
        let face = motion::blend(rest, if picked { t::SELECTED } else { t::BUTTON }, motion::hover_key(ui, name.id, name.hovered));
        fill(dl, a, [lane[0], b[1]], face);
        fill(dl, [a[0], b[1] - 1.0], b, LANE_RULE);

        if names > 0.0 {
            self.paint_name(ui, dl, row, x, lane[0], name, picked, span);
        }

        let _in = dl.clip(lane, b);
        if let Some([top, foot]) = track.ends.filter(|_| row.high >= 2.0 * size::TRACK) {
            text(ui, dl, lane[0] + space::ICON, row.top, size::TRACK, 80.0, t::DIM, top);
            text(ui, dl, lane[0] + space::ICON, b[1] - size::TRACK, size::TRACK, 80.0, t::DIM, foot);
        }
        for c in &track.clips {
            let on = clips.iter().find(|(id, _)| *id == c.id).map(|(_, on)| on);
            self.paint_clip(ui, dl, c, row, across, on, track, span, faint);
            if c.to <= c.from {
                let (_, end) = clip_at(c, row, across);
                let room = beside(track, c, across, b[0]) - end[0] - space::ICON;
                text(ui, dl, end[0] + space::ICON, row.top, row.high, room, theme::faded(t::TEXT, faint), c.name);
            }
        }
        for pair in track.washes.windows(2) {
            let [(from, left), (to, right)] = [pair[0], pair[1]];
            let (a, b) = ([across.x(from), row.top + 2.0], [across.x(to), b[1] - 3.0]);
            dl.add_rect_across(a, b, theme::faded(left, faint), theme::faded(right, faint));
        }
        if let Some(controls) = track.audio {
            let _caption = crate::ui::kit::words::push_caption(ui);
            let high = controls.display.wave_height(Wave::body(row.high));
            for (up, words) in track.scale {
                let y = b[1] - CLIP_EDGE - up * high - HALF;
                let x = lane[0] + space::FIELD;
                let wide = ui.calc_text_size(words)[0] + 8.0;
                fill(dl, [x, y], [x + wide, y + 2.0 * HALF], theme::faded(t::DOCUMENT, 0.72));
                text(ui, dl, x + 3.0, y, 2.0 * HALF, wide - 4.0, t::LABEL, words);
            }
        }
        self.paint_lines(dl, track, row, across, faint);
        for k in &track.keys {
            let Some((_, on)) = keys.iter().find(|(id, _)| *id == k.id) else { continue };
            let c = key_at(k, row, across);
            let picked = span.picked.contains(&Item::Key(k.id));
            let r = if on.hovered || on.held { KEY_MARK + 1.0 } else { KEY_MARK };
            let ink = if picked { t::TEXT } else { theme::faded(t::KEYFRAME, faint) };
            dl.add_poly(&[[c[0], c[1] - r], [c[0] + r, c[1]], [c[0], c[1] + r], [c[0] - r, c[1]]], theme::ink(ink));
            if picked {
                let r = r - 2.0;
                dl.add_poly(&[[c[0], c[1] - r], [c[0] + r, c[1]], [c[0], c[1] + r], [c[0] - r, c[1]]], theme::ink(t::KEYFRAME));
            }
            finish(ui, dl, on.min, on.max, on.focused, false);
        }
    }

    /// A track's name with its tick, its arrow and its note, up to `right`.
    #[allow(clippy::too_many_arguments)]
    fn paint_name(&self, ui: &Ui, dl: &Paint, row: &Row, x: f32, right: f32, name: &Touch, picked: bool, span: &Span) {
        let track = &self.tracks[row.track];
        let faint = if track.muted == Some(true) { CLIP_FAINT } else { 1.0 };
        let (a, b) = ([x, row.top], [right, row.top + row.high]);
        let line_h = row.high.min(span.ruler_height());
        let tick = [x + 2.0, mid(row.top, line_h, size::CHECK)];
        let pointed = ui.is_mouse_hovering_rect(a, b) && ui.is_window_hovered();
        if let Some(muted) = track.muted.filter(|_| track.audio.is_none())
            && (muted || pointed)
        {
            fill(dl, tick, [tick[0] + size::CHECK, tick[1] + size::CHECK], t::FIELD);
            line(dl, tick, [tick[0] + size::CHECK, tick[1] + size::CHECK], t::FIELD_LINE);
            if !muted {
                icon::draw_at(ui, Icon::Done, [tick[0] + 1.0, tick[1] + 1.0], size::CHECK - 2.0, 1.0);
            }
        }
        let controls = track.audio.is_some();
        let mut at = x + if controls { space::EDGE } else { TICK_W + f32::from(track.depth) * size::INDENT };
        if let Some(open) = track.folds {
            icon::draw(ui, if open { Icon::Opened } else { Icon::Closed }, [at + 1.0, mid(row.top, line_h, size::ICON)]);
        }
        if !controls {
            at += size::ARROW;
        }
        if let Some(i) = track.icon {
            icon::draw_at(ui, i, [at, mid(row.top, line_h, size::ICON)], size::ICON, faint);
            at += size::ICON + space::ICON;
        }
        let (words, dim) = match (track.wrong.is_some(), picked) {
            (true, false) => (t::ERROR, t::ERROR),
            (_, true) => (t::ON_SELECTED, t::ON_SELECTED_NOTE),
            _ => (t::TEXT, t::DIM),
        };
        let note = track.wrong.unwrap_or(track.note);
        for (up, words) in track.scale.iter().filter(|_| !controls) {
            let high = Wave::body(row.high);
            let y = row.top + row.high - CLIP_EDGE - up * high - HALF;
            if y >= row.top + line_h {
                let w = ui.calc_text_size(words)[0];
                text(ui, dl, right - w - 2.0 * space::EDGE, y, 2.0 * HALF, w + 1.0, theme::faded(dim, faint), words);
                fill(dl, [right - space::EDGE - 2.0, y + HALF], [right - 1.0, y + HALF + 1.0], theme::faded(dim, faint));
            }
        }
        let mut right = right - if controls { audio::SWITCHES } else { 0.0 };
        if let Some(switch) = &track.switch {
            let at = [right - SWITCH_W, mid(row.top, line_h, size::ICON)];
            if switch.on {
                fill(dl, at, [at[0] + size::ICON, at[1] + size::ICON], t::ACCENT);
            }
            icon::draw_at(ui, switch.icon, at, size::ICON, if switch.on || pointed { 1.0 } else { 0.5 });
            right -= SWITCH_W;
        }
        let note_w = ui.calc_text_size(note)[0].min((right - at) * 0.5);
        text(ui, dl, at, row.top, line_h, right - at - note_w - 2.0 * space::EDGE, theme::faded(words, faint), track.name);
        text(ui, dl, right - note_w - space::EDGE, row.top, line_h, note_w + 1.0, theme::faded(dim, faint), note);
        if row.high >= 2.0 * size::TRACK && !controls {
            text(ui, dl, at, row.top + line_h, line_h, right - at - space::EDGE, theme::faded(dim, faint), track.under);
        }
        finish(ui, dl, a, b, name.focused, picked);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_clip(&self, ui: &Ui, dl: &Paint, c: &Clip<'_>, row: &Row, across: &Across, on: Option<&Touch>, track: &Track<'_>, span: &Span, faint: f32) {
        let (a, b) = clip_at(c, row, across);
        let picked = span.picked.contains(&Item::Clip(c.id));
        let colour = if track.wrong.is_some() { t::ERROR } else { c.colour };
        let faint = if c.faint { faint.min(CLIP_FAINT) } else { faint };
        if let Some([least, most]) = c.spread {
            let foot = b[1] - 4.0;
            fill(dl, [across.x(least), foot], [across.x(most), b[1]], theme::faded(motion::blend(colour, t::ON_SELECTED, 0.4), 0.8 * faint));
        }
        let lit = on.map_or(0.0, |on| motion::hover_key(ui, on.id, on.hovered || on.held));
        let face = if c.warns { motion::blend(colour, t::WINDOW, WARNS) } else { colour };
        fill(dl, a, b, theme::faded(motion::blend(face, t::ON_SELECTED, 0.12 * lit), faint));
        if let Some(wave) = &c.wave {
            self.paint_wave(ui, dl, wave, a, b, colour, across, faint);
        }
        let pictured = c.picture.filter(|_| b[1] - a[1] >= PICTURED && b[0] > a[0] + 2.0);
        if let Some(picture) = pictured {
            card::cover(ui, picture, a, b, [0.5; 2]);
            fill(dl, [a[0], b[1] - size::CAPTION_LINE - 2.0], b, t::LABEL_SHADE);
        }
        if let (Some([rise, fall]), true) = (c.fades, b[0] - a[0] > 2.0 * CORNER) {
            let ink = theme::ink(theme::faded(t::STRIPE, faint));
            for (from, long) in [(a[0], rise * across.per), (b[0], -fall * across.per)] {
                if long != 0.0 {
                    dl.add_poly(&[[from, a[1]], [from + long, a[1]], [from, b[1]]], ink);
                }
                if on.is_some_and(|on| on.hovered) {
                    fill(dl, [from + long - 2.0, a[1]], [from + long + 3.0, a[1] + 5.0], t::ON_SELECTED);
                }
            }
        }
        if !track.wave.is_empty() {
            let (mid, half) = ((a[1] + b[1]) * 0.5, (b[1] - a[1]) * 0.5 - 1.0);
            let from = a[0].max(ui.window_pos()[0]);
            let mut x = from;
            while x < b[0].min(from + 4096.0) {
                let n = ((x - a[0]) / (b[0] - a[0]) * track.wave.len() as f32) as usize;
                let loud = track.wave.get(n).copied().unwrap_or(0.0).clamp(0.0, 1.0) * half;
                fill(dl, [x, mid - loud], [x + 1.0, mid + loud + 1.0], theme::white(0.4 * faint));
                x += 1.0;
            }
        }
        if c.to > c.from {
            let left = a[0].max(across.x) + 1.0 + space::FIELD;
            let right = b[0] - 1.0 - space::FIELD;
            let _caption = crate::ui::kit::words::push_caption(ui);
            let (mut top, mut strip) = (a[1], sweep::strip(c, b[1] - a[1]));
            if pictured.is_some() {
                (top, strip) = (b[1] - size::CAPTION_LINE - 1.0, size::CAPTION_LINE);
            }
            // Where there is no room for both the name is worth more.
            let wide = ui.calc_text_size(c.note)[0].ceil();
            let noted = !c.note.is_empty() && right - left > 2.0 * wide + space::FIELD;
            let room = if noted { right - left - wide - space::FIELD } else { right - left };
            text(ui, dl, left, top, strip, room, theme::faded(t::ON_SELECTED, faint), c.name);
            if noted {
                text(ui, dl, right - wide, top, strip, wide + 1.0, theme::faded(t::ON_SELECTED, faint), c.note);
            }
        }
        let edge = if picked { t::ON_SELECTED } else if c.warns { colour } else { CLIP_INK };
        line(dl, a, b, theme::faded(edge, faint));
        if picked && b[1] - a[1] > 4.0 {
            line(dl, a.map(|p| p + 1.0), b.map(|p| p - 1.0), theme::faded(CLIP_SELECTED_INNER, faint));
        }
        if let Some(on) = on {
            finish(ui, dl, on.min, on.max, on.focused, true);
        }
    }

    /// A track's curve, or its two with the space between them.
    fn paint_lines(&self, dl: &Paint, track: &Track<'_>, row: &Row, across: &Across, faint: f32) {
        let place = |p: &[f32; 2]| [across.x(p[0]), height_of(p[1], row)];
        if let ([a, b, ..], true) = (&track.lines[..], track.inks.is_empty()) {
            for (p, q) in a.windows(2).zip(b.windows(2)) {
                dl.add_poly(&[place(&p[0]), place(&p[1]), place(&q[1]), place(&q[0])], theme::ink(theme::faded(t::LINK, 0.18 * faint)));
            }
        }
        for (n, l) in track.lines.iter().enumerate() {
            let ink = track.inks.get(n).or(track.inks.last()).copied().unwrap_or(t::LINK);
            dl.add_polyline(l.iter().map(place).collect(), theme::ink(theme::faded(ink, faint))).thickness(1.5).build();
        }
    }
}

/// Which part of a bar the pointer is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Middle,
    /// Its waveform, which a drag picks a stretch of.
    Body,
    End(usize),
    Fade(usize),
}

fn part_of(c: &Clip<'_>, a: [f32; 2], b: [f32; 2], p: [f32; 2], across: &Across) -> Part {
    let wide = b[0] - a[0];
    if let Some([rise, fall]) = c.fades
        && wide > 3.0 * CORNER
        && p[1] < a[1] + CORNER * 0.7
    {
        let at = [a[0] + rise * across.per, b[0] - fall * across.per];
        if let Some(end) = (0..2).find(|e| (p[0] - at[*e]).abs() <= CORNER * 0.7) {
            return Part::Fade(end);
        }
    }
    // The middle keeps a third of a narrow bar.
    let near = END.min(wide / 3.0);
    match p[0] {
        x if c.trims[1] && x >= b[0] - near => Part::End(1),
        x if c.trims[0] && x <= a[0] + near => Part::End(0),
        _ if sweep::is_body(c, a[1], p[1]) => Part::Body,
        _ => Part::Middle,
    }
}

/// A bar's times with one end put at `to`, a frame long at least.
fn trimmed(was: [f32; 2], end: usize, to: f32, step: f32) -> [f32; 2] {
    let least = step.max(0.001);
    if end == 0 { [to.min(was[1] - least).max(0.0), was[1]] } else { [was[0], to.max(was[0] + least)] }
}

/// The corners of a bar on the screen.
fn clip_at(c: &Clip<'_>, row: &Row, across: &Across) -> ([f32; 2], [f32; 2]) {
    let x = across.x(c.from);
    ([x, row.top + CLIP_EDGE], [across.x(c.to).max(x + LEAST), row.top + row.high - CLIP_EDGE])
}

/// How far across the name of the moment `c` goes: to the next bar of its
/// track, or to `end`.
fn beside(track: &Track<'_>, c: &Clip<'_>, across: &Across, end: f32) -> f32 {
    let next = track.clips.iter().filter(|o| o.id != c.id && o.from >= c.from).map(|o| across.x(o.from));
    next.fold(end, f32::min)
}

fn height_of(value: f32, row: &Row) -> f32 {
    row.top + row.strip + 4.0 + (1.0 - value.clamp(0.0, 1.0)) * row.room()
}

/// How far up the curve of `track` under the pointer at `p` is, 0 to 1.
fn on_line(track: &Track<'_>, row: &Row, across: &Across, p: [f32; 2]) -> Option<f32> {
    let at = across.at(p[0]);
    let pieces = track.lines.iter().flat_map(|l| l.windows(2)).filter(|w| w[0][0] <= at && at <= w[1][0]);
    let ups = pieces.map(|w| {
        let along = if w[1][0] > w[0][0] { (at - w[0][0]) / (w[1][0] - w[0][0]) } else { 0.0 };
        w[0][1] + (w[1][1] - w[0][1]) * along
    });
    let off = |v: &f32| (height_of(*v, row) - p[1]).abs();
    ups.filter(|v| off(v) <= END).min_by(|a, b| off(a).total_cmp(&off(b)))
}

/// Where a key is on the screen.
fn key_at(k: &Key, row: &Row, across: &Across) -> [f32; 2] {
    [across.x(k.at), k.value.map_or(row.top + row.high * 0.5, |v| height_of(v, row))]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: u32, from: f32, to: f32) -> Clip<'static> {
        Clip { id, from, to, name: "smoke", moves: true, trims: [true, true], ..Clip::default() }
    }

    fn line<'a>(tracks: &'a [Track<'a>]) -> Timeline<'a> {
        Timeline { id: "test", length: 2.0, clock: Clock::Seconds, step: 1.0 / 30.0, tracks, marks: &[], range: None, snap: true, takes: None, off: None }
    }

    #[test]
    fn the_default_names_rail_and_plain_tracks_match_the_animation_drawing() {
        assert_eq!(Span::default().names, 196.0);
        assert_eq!(Span::bare().names, 0.0);
        assert_eq!(Span::sweeping().names, 160.0);
        let editor = Span::editor_ruler(size::EFFECT_TRACK_NAMES);
        assert_eq!((editor.names_home, editor.ruler_height(), editor.track_height(&Track::default())), (240.0, 24.0, 20.0));
        let sound = Span::sweeping_ruler();
        assert_eq!((sound.names_home, sound.ruler_height(), sound.sweeps), (160.0, 24.0, true));
        let film = Span::film();
        assert_eq!((film.names, film.ruler_height(), film.track_height(&Track::default())), (126.0, 24.0, 24.0));
        assert_eq!((size::RULER, Track::default().height()), (20.0, 20.0));
        assert_eq!(Track { high: size::WAVE_TRACK, ..Track::default() }.height(), 40.0);
    }

    #[test]
    fn the_rulers_labels_keep_apart() {
        for per in [4.0, 60.0, 600.0, 9000.0] {
            for clock in [Clock::Seconds, Clock::Frames(30.0)] {
                let (step, parts) = steps(clock, per);
                assert!(step * per >= APART || step >= 300.0, "{clock:?} {per}: {step}");
                assert!(parts >= 1);
            }
        }
        assert_eq!(steps(Clock::Seconds, 600.0).0, 0.1);
        assert_eq!([(0.5, 0.1), (0.25, 0.05), (90.0, 30.0)].map(|(at, step)| said(Clock::Seconds, at, step)), ["0.5 s", "0.25 s", "1:30"]);
        assert_eq!(said(Clock::Seconds, 119.999_9, 30.0), "2:00", "a label short of the minute by a rounding is not 1:60");
        assert_eq!(said(Clock::Frames(30.0), 0.5, 0.1), "15");
        // A 60th of a second across 800 points.
        assert_eq!(steps(Clock::Millis, 48_000.0).0, 0.002);
        assert_eq!([(0.012, 0.002), (0.0125, 0.000_5), (0.000_25, 0.000_05)].map(|(at, step)| said(Clock::Millis, at, step)), ["12 ms", "12.5 ms", "0.25 ms"]);
    }

    #[test]
    fn a_day_is_told_in_hours_and_quarters() {
        assert_eq!([0.0, 9.0, 21.7, 24.0].map(|at| said(Clock::Hours, at, 3.0)), ["00:00", "09:00", "21:42", "24:00"]);
        // Across 800 points, across fewer, and close in.
        assert_eq!([33.0, 24.0, 400.0].map(|per| steps(Clock::Hours, per)), [(2.0, 4), (3.0, 3), (0.25, 3)]);
    }

    /// A moment's name goes up to the next bar, whichever order the bars
    /// are in, and to the end of the row after the last.
    #[test]
    fn a_moments_name_stops_at_the_next_bar() {
        let track = Track { id: 1, clips: vec![clip(1, 1.5, 1.5), clip(2, 0.5, 0.5), clip(3, 0.0, 0.2)], ..Track::default() };
        let across = Across { x: 100.0, from: 0.0, per: 200.0 };
        let to = |n: usize| beside(&track, &track.clips[n], &across, 640.0);
        assert_eq!([to(1), to(0), to(2)], [400.0, 640.0, 200.0]);
    }

    #[test]
    fn a_time_catches_the_nearest_end_or_the_clock() {
        let tracks = [Track { id: 1, clips: vec![clip(1, 0.0, 0.51), clip(2, 1.0, 1.5)], ..Track::default() }];
        let t = line(&tracks);
        let none = BTreeSet::new();
        assert_eq!(t.catch(0.52, 300.0, 0.0, &none), 0.51);
        let own = BTreeSet::from([Item::Clip(1)]);
        assert!((t.catch(0.52, 300.0, 0.0, &own) - 16.0 / 30.0).abs() < 1e-5, "its own end does not hold it");
        assert_eq!(t.catch(0.79, 300.0, 0.8, &none), 0.8, "the playhead");
        let free = Timeline { snap: false, ..line(&tracks) };
        assert!((free.catch(0.52, 300.0, 0.0, &none) - 16.0 / 30.0).abs() < 1e-5);
    }

    #[test]
    fn zoom_keeps_the_time_at_the_pointer() {
        let t = line(&[]);
        let mut span = Span::default();
        let across = |span: &Span| Across::new(span, 240.0, 800.0, 2.0);
        let was = across(&span).at(700.0);
        for factor in [1.5, 2.0, 0.7] {
            let now = across(&span);
            t.nearer(&mut span, &now, 700.0, 800.0, factor);
            assert!((across(&span).at(700.0) - was).abs() < 1e-3);
        }
        let now = across(&span);
        t.nearer(&mut span, &now, 700.0, 800.0, 0.01);
        assert_eq!((span.from, span.wide), (0.0, 0.0), "all of it, and no further");
    }

    #[test]
    fn the_time_in_sight_is_read_and_set() {
        let mut span = Span::default();
        assert_eq!(span.sight(), None);
        for (asked, seen) in [([1.0, 1.5], Some([1.0, 1.5])), ([1.5, 1.0], Some([1.0, 1.5])), ([-1.0, 2.0], Some([0.0, 2.0])), ([1.0, 1.0], None), ([f32::NAN; 2], None)] {
            span.look(Some(asked));
            assert_eq!(span.sight(), seen, "{asked:?}");
        }
        span.look(Some([1.0, 1.5]));
        assert_eq!(Across::new(&span, 100.0, 500.0, 9.0).at(350.0), 1.25);
        span.look(None);
        assert_eq!(span, Span::default());
    }

    #[test]
    fn a_bar_is_taken_by_its_ends_its_corners_or_its_middle() {
        let across = Across { x: 0.0, from: 0.0, per: 100.0 };
        let row = Row { track: 0, top: 0.0, high: 20.0, strip: 0.0 };
        let mut c = clip(1, 1.0, 2.0);
        let on = |c: &Clip<'_>, x, y| {
            let (a, b) = clip_at(c, &row, &across);
            part_of(c, a, b, [x, y], &across)
        };
        assert_eq!([102.0, 150.0, 198.0].map(|x| on(&c, x, 12.0)), [Part::End(0), Part::Middle, Part::End(1)]);
        c.fades = Some([0.2, 0.0]);
        assert_eq!(on(&c, 120.0, 4.0), Part::Fade(0));
        assert_eq!(on(&c, 120.0, 14.0), Part::Middle);
        assert_eq!(trimmed([1.0, 2.0], 0, 5.0, 0.1), [1.9, 2.0]);
        assert_eq!(trimmed([1.0, 2.0], 1, 0.0, 0.1), [1.0, 1.1]);
        let short = clip(2, 0.0, 0.01);
        assert_eq!(on(&short, 2.0, 10.0), Part::Middle, "a narrow bar can still be moved");
    }

    #[test]
    fn a_box_picks_the_bars_and_keys_it_touches() {
        let keys = vec![Key { id: 7, at: 0.5, value: Some(1.0) }, Key { id: 8, at: 0.6, value: Some(0.0) }];
        let tracks = [Track { id: 1, clips: vec![clip(1, 0.0, 0.5), clip(2, 1.0, 1.5)], ..Track::default() }, Track { id: 2, keys, high: 100.0, ..Track::default() }];
        let rows = [Row { track: 0, top: 0.0, high: 20.0, strip: 0.0 }, Row { track: 1, top: 20.0, high: 100.0, strip: 0.0 }];
        let across = Across { x: 0.0, from: 0.0, per: 100.0 };
        let t = line(&tracks);
        assert_eq!(t.within(&rows, [0.4, 0.9], [5.0, 50.0], &across), BTreeSet::from([Item::Clip(1), Item::Key(7)]));
        assert_eq!(t.within(&rows, [0.4, 0.9], [90.0, 130.0], &across), BTreeSet::from([Item::Key(8)]));
    }

    #[test]
    fn a_press_picks_alone_or_as_well() {
        let mut s = Span::default();
        assert!(s.press(Item::Clip(1), false));
        assert!(!s.press(Item::Clip(1), false), "a press on what is picked leaves the rest");
        assert!(s.press(Item::Key(4), true));
        assert_eq!((s.clips(), s.keys()), (BTreeSet::from([1]), BTreeSet::from([4])));
        assert!(s.press(Item::Key(4), true));
        assert!(s.keys().is_empty());
    }
}
