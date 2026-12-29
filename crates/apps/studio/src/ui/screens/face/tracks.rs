//! What is over time at the foot: while it records, the voice and what the
//! camera makes of the face; in Clean up, what every part of the take comes
//! from over the words, the shapes and the curves, with the buttons that
//! play it.

use std::collections::BTreeMap;
use std::sync::Arc;

use dear_imgui_rs::Ui;
use face_desk::{HZ, Part, Seen, Settings, sight, sources};
use mocap::face::{Channel, SourceTrack, Stretch, Track as Face, Tracks as Performance};
use sound_edit::words::Word;

use super::{FROM, SOURCES, act, go, here, record_or_stop, secs, slice, tick, told};
use crate::app::App;
use crate::app::faces::{Act, Taken, channel_words};
use crate::app::lips::Showing;
use crate::theme;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Stick};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Timeline, Track, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::Cx;

const TICK: f32 = 1.0 / HZ as f32;
const SPEEDS: [f32; 5] = [0.1, 0.25, 0.5, 1.0, 2.0];
const SPEED_W: f32 = 68.0;
/// The parts of the Recording pane: the button, the time and the count.
const PRESS_W: f32 = 204.0;
const TIME_W: f32 = 120.0;
const COUNT_W: f32 = 28.0;
const TIME: f32 = 32.0;
/// How wide the names are while it records.
const NAMES: f32 = 112.0;
/// How tall the voice, the curve of the mouth and the other curves are.
const VOICE: f32 = 40.0;
const OPEN: f32 = 52.0;
const CURVE: f32 = 28.0;
/// Columns of loudness a voice is drawn with.
const COLUMNS: usize = 400;
/// Radians a look or a turn goes from the middle to the edge of its curve.
const FAR: f32 = 0.8;

const SIDES: [(&str, &str); 2] = [("Clips", "What each part comes from, the words and their shapes"), ("Curves", "Everything the camera reads of your face, as it is kept")];

const VOICE_TRACK: u32 = 1;
const GUESSED: u32 = 2;
const COMES: u32 = 3;
const WORDS: u32 = 4;
const SHAPES: u32 = 5;
const CURVES: u32 = 8;

/// A bar's number: its track, and its place on it.
fn bar_id(track: u32, n: usize) -> u32 {
    (track << 16) + n as u32
}

/// A stretch of the face between two others is not one that was made: it has
/// no end of its own to drag.
const BETWEEN: usize = 1 << 12;

/// A trim in hand: which stretch, and what was chosen before it.
struct Trim {
    clip: u32,
    was: Settings,
}

pub(super) struct Tracks {
    /// The line and the take the timeline is of.
    of: Option<(map::TagId, u32)>,
    span: Span,
    live: Span,
    held: bool,
    trim: Option<Trim>,
    /// Where every bar shown is, for one that is pressed.
    ends: BTreeMap<u32, [f32; 2]>,
    /// How tall the tracks are that were dragged taller or lower.
    high: BTreeMap<u32, f32>,
    /// The loudness of the voice of the take in front.
    loud: Arc<[f32]>,
    /// The words shown, for the title of Properties.
    words: Arc<[Word]>,
}

impl Default for Tracks {
    fn default() -> Self {
        Self {
            of: None,
            span: Span::editor_ruler(size::LEFT.0),
            live: Span::editor_ruler(NAMES),
            held: false,
            trim: None,
            ends: BTreeMap::new(),
            high: BTreeMap::new(),
            loud: Arc::from([]),
            words: Arc::from([]),
        }
    }
}

/// The loudest of each part of `pcm`, against the loudest of all.
fn peaks(pcm: &[i16]) -> Arc<[f32]> {
    let each = pcm.len().div_ceil(COLUMNS).max(1);
    let of = |some: &[i16]| some.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    let most = f32::from(of(pcm).max(1));
    pcm.chunks(each).map(|some| f32::from(of(some)) / most).collect()
}

/// Up and down round the middle.
fn round(value: f32) -> f32 {
    (0.5 + value * 0.5).clamp(0.0, 1.0)
}

/// Both brows, 0 all down and 1 all up.
fn brows(track: &Face) -> f32 {
    let up = track.get(Channel::LeftBrowUp) + track.get(Channel::RightBrowUp);
    let down = track.get(Channel::LeftBrowDown) + track.get(Channel::RightBrowDown);
    round((up - down) * 0.5)
}

fn blink(track: &Face) -> f32 {
    track.get(Channel::LeftBlink).min(track.get(Channel::RightBlink))
}

fn looks(track: &Face) -> f32 {
    round(track.get(Channel::LookX))
}

/// `channel` as a height.
fn height(track: &Face, channel: Channel) -> f32 {
    let value = track.get(channel);
    match channel {
        Channel::LookX | Channel::LookY => round(value),
        c if Channel::HEAD.contains(&c) => round(value / FAR),
        _ => value.clamp(0.0, 1.0),
    }
}

fn curve(tracks: &Performance, of: impl Fn(&Face) -> f32) -> Vec<[f32; 2]> {
    tracks.samples.iter().enumerate().map(|(n, s)| [secs(n), of(&s.track)]).collect()
}

fn seconds(at: f32) -> String {
    format!("{at:.1} s")
}

/// What a bar says a stretch comes from.
fn source_words(s: &Stretch) -> String {
    if s.source != SourceTrack::Blend {
        return SOURCES.iter().position(|of| *of == s.source).map_or("", |n| FROM[n].0).to_owned();
    }
    let w = s.weights.unwrap_or_default();
    let parts: Vec<&str> = [(w.face, "face"), (w.words, "words"), (w.sound, "sound")].into_iter().filter(|(share, _)| *share > 0.0).map(|(_, words)| words).collect();
    let words = parts.join(", ");
    // A bar begins as its neighbours do.
    words.get(..1).map_or(String::new(), |first| first.to_uppercase()) + words.get(1..).unwrap_or_default()
}

/// The colour of what most of a stretch comes from.
fn source_ink(s: &Stretch) -> [f32; 4] {
    let w = s.weights.unwrap_or_default();
    match s.source {
        SourceTrack::Face => ink::PICTURE,
        SourceTrack::Words => ink::LIGHT,
        SourceTrack::Sound => ink::SOUND,
        SourceTrack::Blend if w.face >= w.words.max(w.sound) => ink::PICTURE,
        SourceTrack::Blend if w.words >= w.sound => ink::LIGHT,
        SourceTrack::Blend => ink::SOUND,
    }
}

/// Every stretch of the take with the number of its bar: those that were
/// made by their place in the list, so that it stays while an end drags.
fn numbered(settings: &Settings, ticks: usize) -> Vec<(u32, Stretch)> {
    let mut made = 0;
    let of = |(n, s): (usize, Stretch)| {
        let own = settings.stretches.get(made).is_some_and(|m| m.from == s.from);
        let id = if own { made } else { BETWEEN + n };
        made += usize::from(own);
        (bar_id(COMES, id), s)
    };
    sources(settings, ticks).into_iter().enumerate().map(of).collect()
}

/// `was` with stretch `n` from `from` to `to`, as far as the ones beside it
/// leave some of themselves.
fn trimmed(was: &Settings, n: usize, from: usize, to: usize, ticks: usize) -> Option<Settings> {
    let old = *was.stretches.get(n)?;
    let least = n.checked_sub(1).and_then(|p| was.stretches.get(p)).map_or(0, |p| p.from + 1);
    let most = was.stretches.get(n + 1).map_or(ticks, |next| next.to - 1);
    let from = from.clamp(least, most.saturating_sub(1).max(least));
    let to = to.clamp(from + 1, most.max(from + 1));
    let mut next = was.clone();
    next.lay(Stretch { source: SourceTrack::Face, weights: None, ..old });
    next.lay(Stretch { from, to, ..old });
    Some(next)
}

impl Tracks {
    /// Whether a drag was under way, which is let go of now.
    pub(super) fn let_go(&mut self) -> bool {
        self.trim = None;
        std::mem::take(&mut self.held)
    }

    /// The word most of ticks `from` to `to` say.
    pub(super) fn word_in(&self, from: usize, to: usize) -> Option<&str> {
        let (from, to) = (from as f64, to as f64);
        let over = |w: &Word| (w.to.min(to) - w.from.max(from)).max(0.0);
        let best = self.words.iter().max_by(|a, b| over(a).total_cmp(&over(b)))?;
        (over(best) * 2.0 >= to - from).then_some(best.text.as_str())
    }

    /// The recording under way, or how the take in front was seen.
    pub(super) fn recording(&mut self, cx: &mut Cx<'_, '_>, line: &Showing) {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let app = &mut *cx.app;
        let busy = app.faces.busy();
        pane.left(Len::Is(PRESS_W), |area| press(ui, app, area, busy));
        let bench = &app.faces;
        let taken = bench.taken().filter(|_| !busy);
        let (long, frames) = match taken {
            Some(taken) => (taken.length(), taken.take.observations.len()),
            None if bench.recording() => bench.so_far(),
            None => (0.0, 0),
        };
        pane.left(Len::Is(TIME_W), |area| {
            let middle = |high: f32, top: f32, ink: [f32; 4], words: &str| {
                let _font = ui.push_font_with_size(None, high);
                let wide = ui.calc_text_size(words)[0];
                let ([x, y], _) = area.corners();
                text(ui, &theme::paint(), x + ((area.width() - wide) * 0.5).max(0.0), y + top, high + space::ICON, area.width(), ink, words);
            };
            let top = ((area.height() - TIME - size::TOOL) * 0.5).max(0.0);
            middle(TIME, top, t::TEXT, &seconds(long));
            middle(theme::TITLE_SIZE, top + TIME + space::ICON, t::DIM, &format!("{frames} frames"));
        });
        let count = bench.count().map(|(n, _)| n);
        for n in [3, 2, 1] {
            pane.left(Len::Is(COUNT_W), |area| {
                let words = n.to_string();
                let on = count == Some(n);
                let _font = ui.push_font_with_size(if on { theme::BOLD_FONT.get() } else { None }, theme::TITLE_SIZE);
                let ([x, y], _) = area.corners();
                let wide = ui.calc_text_size(&words)[0];
                text(ui, &theme::paint(), x + (area.width() - wide) * 0.5, y, area.height(), wide + 1.0, if on { t::GOLD } else { t::DIM }, &words);
            });
        }
        // A little more than the line is in sight, or all that there is.
        let all = (line.length * 1.1).max(long).max(TICK);
        self.live.head = long;
        let (trail, loud) = bench.trail();
        let kept = taken.and_then(Taken::heard);
        let of = |f: fn(&Face) -> f32| -> Vec<Vec<[f32; 2]>> {
            match kept {
                Some(heard) => vec![curve(&heard.tracks, f)],
                None => vec![trail.iter().map(|(at, s)| [*at, f(&s.track)]).collect()],
            }
        };
        let voice: Arc<[f32]> = match kept {
            Some(heard) => heard.voice.as_ref().map_or_else(|| Arc::from([]), |v| peaks(&v.pcm)),
            None => loud.iter().map(|(_, l)| l.sqrt()).collect(),
        };
        let level = match bench.level {
            Some(level) if bench.looking() => format!("{level:.0} dB"),
            _ => String::new(),
        };
        let seen = bench.live.as_ref().filter(|_| busy).map(sight);
        let note = |part: Part| match seen.map(|s| s[Part::ALL.iter().position(|p| *p == part).unwrap_or(0)]) {
            Some(Seen::Clear) => "Seen",
            Some(seen) => seen.words(),
            None => "",
        };
        let sound = Clip { id: bar_id(VOICE_TRACK, 0), to: long, does: "How loud you are", colour: ink::SOUND, ..Clip::default() };
        let mouth = |face: &Face| face.get(Channel::Open);
        let lane = |id, icon, name, does, part, f| Track { id, icon: Some(icon), name, does, note: note(part), lines: of(f), inks: &[t::LINK], ..Track::default() };
        let tracks = [
            Track { id: VOICE_TRACK, icon: Some(Icon::Mic), name: "Your voice", does: "How loud you are", note: &level, clips: vec![sound], wave: &voice, high: size::TRACK, ..Track::default() },
            lane(2, Icon::Mouth, Part::Mouth.words(), "How far open your mouth is", Part::Mouth, mouth),
            lane(3, Icon::Curve, Part::Brows.words(), "Your brows, up and down", Part::Brows, brows),
            lane(4, Icon::Show, Part::Eyes.words(), "Up is shut", Part::Eyes, blink),
        ];
        let timeline = Timeline { id: "face-seen", length: all, clock: Clock::Seconds, step: TICK, tracks: &tracks, marks: &[], range: None, snap: false, takes: None, off: None };
        pane.fill(|area| {
            // It is only looked at: nothing here is moved.
            timeline.show(ui, area.size(), &mut self.live);
        });
    }

    /// The take in front over time.
    pub(super) fn timeline(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let (Some(taken), Some(line)) = (app.faces.taken().cloned(), app.lips_sound()) else {
            feedback::empty(ui, "face-no-timeline", Icon::Film, "No take in front", "Record one, or pick one under Takes", None, cx.room);
            return;
        };
        let of = Some((line, taken.id));
        if self.of != of {
            *self = Self { of, ..Self::default() };
        }
        let long = taken.length();
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::TOOLBAR, |head| {
            bar::ground(ui, head.width(), head.height());
            bar::tools(ui, "face-timeline-more", head.width(), size::TOOL, |end, _| match end {
                bar::End::Left => left(ui, app, &taken),
                bar::End::Right => {
                    if Tool::new("face-fit", Icon::Fit, "Show all of it", "Puts the whole take in sight").show(ui) {
                        crate::ui::kit::touch::acted("fit");
                        self.span.fit();
                    }
                }
            });
        });
        if !self.span.scrubbing() {
            self.span.head = app.faces.head();
        }
        if taken.heard().is_none() {
            let why = taken.words();
            pane.fill(|area| feedback::empty(ui, "face-being-read", Icon::Clock, "The take is not read yet", &why, None, area.size()));
            return;
        }
        self.words = app.faces_words();
        let was = self.span.picked.clone();
        let hits = pane.fill(|area| self.show(ui, app, &taken, long, area.size())).unwrap_or_default();
        for hit in hits {
            self.hit(app, &taken, long, hit);
        }
        // A press on any bar works on the time it takes.
        if self.span.picked != was
            && let Some(Item::Clip(id)) = self.span.picked.first()
            && self.span.picked.len() == 1
            && let Some([from, to]) = self.ends.get(id).copied()
            && *id != bar_id(VOICE_TRACK, 0)
        {
            app.faces.set_range(Some([from, to]));
            if !(from..to).contains(&app.faces.head()) {
                go(app, from);
            }
        }
    }

    fn show(&mut self, ui: &Ui, app: &mut App, taken: &Taken, long: f32, room: [f32; 2]) -> Vec<Hit> {
        let Some(heard) = taken.heard().cloned() else { return Vec::new() };
        if self.loud.is_empty()
            && let Some(voice) = &heard.voice
        {
            self.loud = peaks(&voice.pcm);
        }
        let made = app.faces_made();
        let unfit = app.faces_unfit();
        let settings = app.faces.settings().cloned().unwrap_or_default();
        let bench = &app.faces;
        let words = self.words.clone();
        // While a take cannot be made, it is shown as it was seen.
        let kept: &Performance = made.as_ref().map_or(&heard.tracks, |m| &**m);
        let wrong = made.as_ref().err().map(String::as_str);
        let (length, guessed) = (format!("{long:.2} s"), taken.guesses.len().to_string());
        let guesses = taken.guesses.iter().enumerate().map(|(n, g)| Clip {
            id: bar_id(GUESSED, n),
            from: secs(g.from),
            to: secs(g.to),
            name: g.why.words(),
            does: "Your mouth was not seen here, so its place is a guess",
            colour: t::GOLD,
            faint: settings.right.contains(&g.from),
            ..Clip::default()
        });
        let all: Vec<(u32, Stretch, String)> = numbered(&settings, taken.ticks()).into_iter().map(|(id, s)| (id, s, source_words(&s))).collect();
        let comes = all.iter().map(|(id, s, name)| Clip {
            id: *id,
            from: secs(s.from),
            to: secs(s.to).min(long),
            name: name.as_str(),
            does: if s.source == SourceTrack::Face { "It is as your face was seen. Press it, then choose under Comes from" } else { "Press it, then choose under Comes from. Drag an end to where it starts or stops" },
            colour: source_ink(s),
            trims: [s.source != SourceTrack::Face; 2],
            ..Clip::default()
        });
        let at = |tick: f64| (tick / HZ) as f32;
        let said = words.iter().enumerate().map(|(n, w)| Clip {
            id: bar_id(WORDS, n),
            from: at(w.from),
            to: at(w.to),
            name: &w.text,
            does: if w.heard { "Where you say it" } else { "Nothing in your voice was found for it" },
            colour: if w.heard { ink::LIGHT } else { t::GOLD },
            ..Clip::default()
        });
        let pieces = words.iter().flat_map(|w| &w.pieces);
        let mut kinds: Vec<_> = pieces.clone().map(|p| format!("{:?}", p.shape)).collect();
        kinds.sort_unstable();
        kinds.dedup();
        let kinds = crate::app::frame::plural(kinds.len(), "kind", "kinds");
        let shapes = pieces.enumerate().map(|(n, p)| Clip {
            id: bar_id(SHAPES, n),
            from: at(p.from),
            to: at(p.to),
            name: &p.letters,
            does: "The mouth this part of the word needs",
            colour: ink::THING,
            ..Clip::default()
        });
        let fitted = if words.is_empty() { "none yet" } else { "fitted" };
        let both = |f: &dyn Fn(&Face) -> f32| vec![curve(&heard.tracks, f), curve(kept, f)];
        // Dim is what was seen, bright what is kept of it.
        let inks: &[[f32; 4]] = &[t::DIM, t::LINK];
        let blinks = face_desk::blinks(kept).to_string();
        let voice = Clip { id: bar_id(VOICE_TRACK, 0), to: long, does: "How loud you are", colour: ink::SOUND, ..Clip::default() };
        let mut tracks = vec![
            Track { id: VOICE_TRACK, icon: Some(Icon::Mic), name: "Your voice", does: "How loud you are", note: &length, clips: vec![voice], wave: &self.loud, high: VOICE, ..Track::default() },
            Track { id: GUESSED, icon: Some(Icon::Warning), name: "Camera guessed", does: "When your mouth was not seen", note: &guessed, clips: guesses.collect(), ..Track::default() },
        ];
        if bench.curves {
            tracks.extend(Channel::ALL.into_iter().enumerate().map(|(n, c)| Track {
                id: CURVES + n as u32,
                icon: Some(Icon::Curve),
                name: channel_words(c),
                does: "Dim is what the camera saw, bright what is kept",
                high: CURVE,
                lines: both(&|f: &Face| height(f, c)),
                inks,
                wrong: wrong.filter(|_| n == 0),
                ..Track::default()
            }));
        } else {
            tracks.extend([
                Track { id: COMES, icon: Some(Icon::Point), name: "Comes from", does: "What each stretch of the mouth is made of", note: "each stretch", clips: comes.collect(), wrong, ..Track::default() },
                Track { id: WORDS, icon: Some(Icon::Text), name: "Words", does: "Each word where you say it", note: fitted, clips: said.collect(), wrong: unfit.as_deref(), ..Track::default() },
                Track { id: SHAPES, icon: Some(Icon::Mouth), name: "Mouth shapes", does: "The shapes the words need", note: &kinds, clips: shapes.collect(), ..Track::default() },
                Track { id: CURVES, icon: Some(Icon::Curve), name: "Mouth open", does: "Dim is what the camera saw, bright what the line gets", note: "face, and kept", high: OPEN, lines: both(&|f: &Face| f.get(Channel::Open)), inks, ..Track::default() },
                Track { id: CURVES + 1, icon: Some(Icon::Show), name: "Looks at", does: "Your eyes, from one side to the other. No line drives this in the game", note: "side to side", lines: both(&looks), inks, ..Track::default() },
                Track { id: CURVES + 2, icon: Some(Icon::Curve), name: "Brows", does: "Both of them, up and down", note: "from my face", high: CURVE, lines: both(&brows), inks, ..Track::default() },
                Track { id: CURVES + 3, icon: Some(Icon::Curve), name: "Blinks", does: "Up is shut", note: &blinks, lines: both(&blink), inks, ..Track::default() },
            ]);
        }
        for track in &mut tracks {
            if let Some(&high) = self.high.get(&track.id) {
                track.high = high;
            }
        }
        self.ends = tracks.iter().flat_map(|t| &t.clips).map(|c| (c.id, [c.from, c.to])).collect();
        let timeline = Timeline {
            id: "face-timeline",
            length: long.max(TICK),
            clock: Clock::Seconds,
            step: TICK,
            tracks: &tracks,
            marks: &[],
            range: bench.range(),
            snap: bench.snap,
            takes: None,
            off: None,
        };
        timeline.show(ui, room, &mut self.span)
    }

    fn hit(&mut self, app: &mut App, taken: &Taken, long: f32, hit: Hit) {
        match hit {
            Hit::Head { at, .. } => go(app, at),
            Hit::Play => act(app, &Act::Play {}),
            Hit::High { track, high } => { self.high.insert(track, high); }
            Hit::Range(range) => app.faces.set_range(range.filter(|[a, b]| b - a >= TICK && !(*a <= 0.0 && *b >= long))),
            Hit::Trimmed { clip, from, to, .. } => {
                let Some(settings) = app.faces.settings().cloned() else { return };
                if self.trim.as_ref().is_none_or(|t| t.clip != clip) {
                    self.trim = Some(Trim { clip, was: settings });
                }
                let n = (clip & 0xffff) as usize;
                let Some(next) = self.trim.as_ref().and_then(|t| trimmed(&t.was, n, tick(from), tick(to), taken.ticks())) else { return };
                if let Some(s) = next.stretches.get(n) {
                    app.faces.set_range(Some([secs(s.from), secs(s.to)]));
                }
                let run = Some(app.faces.run());
                let done = app.faces_set("Comes from", run, |s| *s = next);
                told(app, done);
                self.held = true;
            }
            // A stretch goes back to the face.
            Hit::Delete => match self.span.picked.first() {
                Some(Item::Clip(id)) if id >> 16 == COMES && (id & 0xffff) < BETWEEN as u32 => {
                    let n = (id & 0xffff) as usize;
                    let stretch = app.faces.settings().and_then(|s| s.stretches.get(n).copied());
                    if let Some(s) = stretch {
                        act(app, &Act::From { from: s.from, to: s.to, source: SourceTrack::Face, weights: None });
                    }
                    self.span.picked.clear();
                }
                _ => app.faces.said = Some(Err("Pick a stretch under Comes from that is not your face's first".to_owned())),
            },
            Hit::Open(Item::Clip(id)) => {
                if let Some([from, _]) = self.ends.get(&id).copied() {
                    go(app, from);
                }
            }
            // Nothing else here moves, folds, fades or takes a thing dropped.
            _ => {}
        }
    }
}

/// The large button that starts and stops it, and what else stops it.
fn press(ui: &Ui, app: &mut App, area: Area, busy: bool) {
    let (words, does, icon, tone) = if busy {
        ("Stop", "Keeps the take", Icon::Stop, Tone::Danger)
    } else {
        ("Record", super::pictures::RECORD, Icon::Record, Tone::Primary)
    };
    let off = if busy { None } else { app.faces.no_camera() };
    let button = Button::new("face-stop", words, does).icon(icon).tone(tone).big().key(Bound::Panel("Record, stop, or play the take")).off(off);
    let sizes = [button.natural(ui), size::dialog_button_height()];
    let mut hit = false;
    let high = sizes[1] + space::EDGE + size::TOOL;
    area.stick(Stick::Centre, [area.width(), high]).draw(ui, |both| {
        both.stick(Stick::Top, sizes).draw(ui, |_| hit = button.show(ui));
        let words = match (busy, app.faces.hush) {
            (true, true) => "Space or stop talking",
            (true, false) => "Space stops it",
            (false, _) => "Space starts it",
        };
        let wide = ui.calc_text_size(words)[0].ceil();
        both.stick(Stick::Bottom, [wide + 1.0, size::TOOL]).draw(ui, |under| {
            let ([x, y], _) = under.corners();
            text(ui, &theme::paint(), x, y, size::TOOL, under.width(), t::DIM, words);
        });
    });
    if hit {
        record_or_stop(app);
    }
}

/// The tools of the take's timeline.
fn left(ui: &Ui, app: &mut App, taken: &Taken) {
    if Tool::new("face-start", Icon::ToStart, "To the start", "Puts the playhead where the take starts").key(Bound::Panel("To the start of the take")).show(ui) {
        crate::ui::kit::touch::acted("to_the_start");
        go(app, 0.0);
    }
    bar::next(ui);
    let (icon, name) = if app.faces.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
    if Tool::new("face-play", icon, name, "Plays the take with the voice that is kept").key(Bound::Panel("Record, stop, or play the take")).show(ui) {
        act(app, &Act::Play {});
    }
    bar::next(ui);
    if Tool::new("face-end", Icon::ToEnd, "To the end", "Puts the playhead where the take ends").key(Bound::Panel("To the end of the take")).show(ui) {
        go(app, taken.length());
    }
    bar::next(ui);
    let bench = &mut app.faces;
    if Tool::new("face-repeat", Icon::Repeat, "Go round", "Starts again at the end, or at the end of the part marked").switch(bench.looping).show(ui) {
        bench.looping = !bench.looping;
    }
    bar::gap(ui);
    bar::word(ui, "Speed");
    let words = SPEEDS.map(|s| format!("{s}\u{d7}"));
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let shown = format!("{}\u{d7}", bench.speed);
    let on = SPEEDS.iter().position(|s| *s == bench.speed).unwrap_or(SPEEDS.len());
    let tip = Tip::new("Speed", "How fast it plays here. The voice is heard at 1\u{d7} alone, and the line keeps its own pace");
    if let Some(n) = Combo::new("face-speed", tip, &shown, SPEED_W).bar().choose(ui, &words, on) {
        bench.speed = SPEEDS[n];
    }
    bar::gap(ui);
    if Tool::new("face-snap", Icon::Snap, "Snap", "An end that is dragged catches on the others and on the playhead").switch(bench.snap).show(ui) {
        bench.snap = !bench.snap;
    }
    bar::next(ui);
    let now = here(app);
    let own = app.faces.settings().is_some_and(|s| s.stretches.iter().any(|s| s.from < now && now < s.to));
    let off = (!own).then_some("Put the playhead inside a stretch that does not come from your face alone");
    if Tool::new("face-slice", Icon::Slice, "Cut it here", "Makes two of the stretch at the playhead, each with what it comes from").key(Bound::Panel("Cut the stretch here")).off(off).show(ui) {
        slice(app);
    }
    bar::gap(ui);
    let bench = &mut app.faces;
    if let Some(n) = tabs::switch(ui, "face-side", &SIDES, usize::from(bench.curves)) {
        bench.curves = n == 1;
    }
    bar::gap(ui);
    let off = if taken.guesses.is_empty() { Some("The camera guessed nothing in this take") } else { None };
    let does = "Every guess that nobody chose something for comes from the words";
    if Button::new("face-words-for-all", "Use the words for every guess", does).icon(Icon::Text).beside_field().off(off).show(ui) {
        act(app, &Act::WordsForGuesses {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mocap::face::BlendWeights;

    fn words(from: usize, to: usize) -> Stretch {
        Stretch { from, to, source: SourceTrack::Words, weights: None }
    }

    #[test]
    fn an_end_that_is_dragged_leaves_some_of_the_next_stretch() {
        let mut was = Settings::default();
        was.lay(words(10, 20));
        was.lay(words(25, 30));
        let next = trimmed(&was, 0, 5, 60, 90).unwrap();
        assert_eq!(next.stretches, [words(5, 29), words(29, 30)], "one tick of it is left");
        let next = trimmed(&was, 0, 14, 12, 90).unwrap();
        assert_eq!(next.stretches, [words(14, 15), words(25, 30)], "an end never passes the start");
        assert!(trimmed(&was, 7, 0, 1, 90).is_none());
    }

    #[test]
    fn a_stretch_keeps_its_number_while_what_is_before_it_changes() {
        let mut settings = Settings::default();
        settings.lay(words(10, 20));
        assert_eq!(numbered(&settings, 30).iter().map(|(id, _)| id & 0xffff).collect::<Vec<_>>(), [BETWEEN as u32, 0, BETWEEN as u32 + 2]);
        settings.lay(words(0, 10));
        assert_eq!(numbered(&settings, 30).iter().map(|(id, _)| id & 0xffff).collect::<Vec<_>>(), [0, 1, BETWEEN as u32 + 2]);
    }

    #[test]
    fn a_bar_says_what_it_is_made_of() {
        let blend = Stretch { source: SourceTrack::Blend, weights: Some(BlendWeights { face: 0.4, words: 0.6, sound: 0.0 }), ..words(0, 1) };
        assert_eq!((source_words(&blend).as_str(), source_words(&words(0, 1)).as_str()), ("Face, words", "Words"));
        assert_eq!(source_ink(&blend), ink::LIGHT);
    }

    #[test]
    fn a_voice_is_as_loud_as_its_loudest_part() {
        assert_eq!(&*peaks(&[0, 50, -100, 25]), [0.0, 0.5, 1.0, 0.25]);
        assert!(peaks(&[]).is_empty());
    }
}
