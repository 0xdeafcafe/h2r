//! The pane under the face: the line's loudness, its words, the shapes they
//! need and the curve the game plays, on the kit's timeline, with the
//! buttons that play them over it.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::{Key as Press, MouseButton, StyleVar, Ui};
use map::TagId;
use sound_edit::words::Shape;

use super::{act, go, let_go, part, tell, toggle};
use crate::app::App;
use crate::app::anim::Transport;
use crate::app::frame::plural;
use crate::app::lips::{self, Act, By, FaceTrack, HZ, Showing, Take};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Key, Span, Timeline, Track, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::Cx;

/// How tall the pane starts.
pub(super) const HIGH: f32 = 348.0;
const WAVE: f32 = 56.0;
/// How tall the curve starts.
const CURVE: f32 = 48.0;
const TICK: f32 = 1.0 / HZ;

const SOUND: u32 = 1;
const WORDS: u32 = 2;
const SHAPES: u32 = 3;
const OPEN: u32 = 4;
const LOOKS_AT: u32 = 5;
const BROWS: u32 = 6;
const BLINKS: u32 = 7;
const FACE_KEY: u32 = 1 << 29;
pub(super) const NO_TARGET: &str = "The portrait has no staged target for this line";

/// The number of a shape's bar: its word above, its place in the word below.
const PIECE: u32 = 1 << 20;
const IN_WORD: u32 = 6;

const MENU: &str = "##lips-menu";
const MOUTHS: &str = "##lips-mouths";
/// Mouths in a row.
const ACROSS: usize = 3;

const TIMES: [(&str, &str); 2] = [("Seconds", "Writes times in seconds"), ("Frames", "Writes times in ticks of the mouth, 30 a second")];
const SIDES: [(&str, &str); 2] = [("Clips", "Words and shapes with facial keys"), ("Curves", "Shows the values between facial keys")];

/// A shape as a person says it, its letters, and what the lips do.
pub(super) fn named(shape: Shape) -> (&'static str, &'static str, &'static str) {
    match shape {
        Shape::Closed => ("M, as in map", "m, b, p", "The lips are pressed"),
        Shape::Open => ("A, as in cat", "a", "The jaw goes all the way down"),
        Shape::Round => ("O, as in you", "o, u, w", "The lips go forward"),
        Shape::Teeth => ("F, as in five", "f, v", "The lower lip is under the teeth"),
        Shape::Wide => ("E, as in see", "e, i, s", "The corners go out"),
    }
}

/// What a bar stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bar {
    Sound,
    Word(usize),
    Piece(usize, usize),
}

impl Bar {
    fn id(self) -> u32 {
        match self {
            Bar::Sound => 0,
            Bar::Word(n) => 1 + n as u32,
            Bar::Piece(n, piece) => PIECE + ((n as u32) << IN_WORD) + piece as u32,
        }
    }

    fn of(id: u32) -> Self {
        match id {
            0 => Bar::Sound,
            n if n < PIECE => Bar::Word(n as usize - 1),
            n => Bar::Piece(((n - PIECE) >> IN_WORD) as usize, ((n - PIECE) & ((1 << IN_WORD) - 1)) as usize),
        }
    }
}

/// What is picked: a word, a piece of it, and keys.
type Picked = (Option<usize>, Option<usize>, BTreeSet<usize>, BTreeSet<(FaceTrack, usize)>);

fn picked(app: &App) -> Picked {
    (app.lips.word, app.lips.piece, app.lips.keys.clone(), app.lips.face_keys.clone())
}

fn face_id(track: FaceTrack) -> u32 {
    match track {
        FaceTrack::Brows => BROWS,
        FaceTrack::Blinks => BLINKS,
    }
}

fn face_key(track: FaceTrack, tick: usize) -> u32 {
    (face_id(track) - BROWS + 1) * FACE_KEY + tick as u32
}

fn face_key_of(id: u32) -> Option<(FaceTrack, usize)> {
    let track = match id / FACE_KEY {
        1 => FaceTrack::Brows,
        2 => FaceTrack::Blinks,
        _ => return None,
    };
    Some((track, (id % FACE_KEY) as usize))
}

fn of_item(item: Item) -> Option<u32> {
    match item {
        Item::Track(id) => Some(id),
        Item::Key(id) => Some(face_key_of(id).map_or(OPEN, |(track, _)| face_id(track))),
        Item::Clip(_) => None,
    }
}

fn face_track(id: u32) -> Option<FaceTrack> {
    FaceTrack::ALL.into_iter().find(|&track| face_id(track) == id)
}

fn item_track(item: Item) -> u32 {
    match item {
        Item::Track(id) => id,
        Item::Key(id) => of_item(Item::Key(id)).unwrap_or(OPEN),
        Item::Clip(id) => match Bar::of(id) {
            Bar::Sound => SOUND,
            Bar::Word(_) => WORDS,
            Bar::Piece(..) => SHAPES,
        },
    }
}

fn key_help(app: &mut App, s: &Showing, lane: u32) -> (&'static str, Option<&'static str>) {
    let (does, why) = match lane {
        OPEN => ("Keeps the mouth as open as it is here", None),
        LOOKS_AT => ("Keeps the speaker looking at the target here", Some(NO_TARGET)),
        BROWS | BLINKS => {
            let track = face_track(lane).expect("facial track");
            let why = (!app.lips_face_rig().is_ok_and(|rig| rig.moves(track)))
                .then_some("The speaker's rig has no bones for this track");
            let does = if track == FaceTrack::Brows { "Keeps the brows at this height" } else { "Keeps the lids as closed as they are here" };
            (does, why)
        }
        _ => ("Keys the selected facial track", Some("Pick a facial key track first")),
    };
    (does, why.or(s.why.as_ref().map(|_| "The timing sheet is unavailable")))
}

fn key_here(app: &mut App, s: &Showing, lane: u32, at: f32, value: Option<f32>) {
    let tick = lips::tick_at(at).min(s.ticks().saturating_sub(1));
    if lane == OPEN {
        act(app, &Act::Open { at: Some(tick), open: value.unwrap_or_else(|| s.open(at)) });
    } else if let Some(track) = face_track(lane) {
        act(app, &Act::FaceKey { track, at: Some(tick), value: value.unwrap_or_else(|| s.sheet.face_at(track, at)) });
    } else {
        let (_, why) = key_help(app, s, lane);
        tell(app, Err(why.unwrap_or("Pick a facial key track first").to_owned()));
    }
}

fn items((word, piece, keys, face): &Picked) -> BTreeSet<Item> {
    let bar = word.map(|w| piece.map_or(Bar::Word(w), |p| Bar::Piece(w, p)));
    bar.map(|b| Item::Clip(b.id())).into_iter()
        .chain(keys.iter().map(|k| Item::Key(*k as u32)))
        .chain(face.iter().map(|&(track, tick)| Item::Key(face_key(track, tick))))
        .collect()
}

/// Pick word `n` alone and put the playhead on it.
pub(super) fn pick_word(app: &mut App, s: &Showing, n: usize) {
    let Some(word) = s.sheet.words.get(n) else { return };
    (app.lips.word, app.lips.piece) = (Some(n), None);
    app.lips.keys.clear();
    app.lips.face_keys.clear();
    go(app, s, lips::secs(word.from));
}

/// Take away the keys picked.
pub(super) fn delete(app: &mut App) {
    if app.lips.keys.is_empty() && app.lips.face_keys.is_empty() && app.lips.word.is_some() {
        tell(app, Err("A word goes when it is taken out of The words".to_owned()));
    } else {
        act(app, &Act::Unkey {});
    }
}

pub(super) struct Tracks {
    of: Option<(TagId, Take)>,
    span: Span,
    /// How tall the curve was made.
    high: BTreeMap<u32, f32>,
    /// What was picked when the timeline last looked.
    was: Picked,
    /// What the menu that is open is of, and when it was asked at.
    menu: (Option<Item>, f32),
    /// A shape was pressed: let go of where it is, it asks for another.
    pressed: bool,
    only_picked: bool,
    copied: [Vec<sound_edit::lipsync::Key>; 3],
}

impl Default for Tracks {
    fn default() -> Self {
        Self {
            of: None,
            span: Span::editor_ruler(size::LEFT.0),
            high: BTreeMap::new(),
            was: Picked::default(),
            menu: (None, 0.0),
            pressed: false,
            only_picked: false,
            copied: Default::default(),
        }
    }
}

impl Tracks {
    /// The timeline has a track picked: it answers K itself.
    pub(super) fn answers_k(&self) -> bool {
        self.span.picked.iter().any(|i| matches!(i, Item::Track(_)))
    }

    fn key_lane(&self) -> u32 {
        self.span.picked.iter().find_map(|&item| of_item(item)).unwrap_or(OPEN)
    }

    pub(super) fn key_at_head(&self, app: &mut App, s: &Showing) {
        key_here(app, s, self.key_lane(), app.lips.head, None);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        use crate::ui::kit::layout::{Area, Dock};
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let of = Some((s.id, s.take));
        if self.of != of {
            *self = Self { of, high: std::mem::take(&mut self.high), copied: std::mem::take(&mut self.copied), ..Self::default() };
        }
        let app = &mut *cx.app;
        if cx.focused && super::free(ui) && (ui.io().key_ctrl() || ui.io().key_super()) {
            if ui.is_key_pressed_with_repeat(Press::C, false) && Self::has_keys(app) {
                self.copy(app, s);
            }
            if ui.is_key_pressed_with_repeat(Press::V, false) && self.paste_off(app, s).is_none() {
                self.paste(app);
            }
        }
        pane.top(size::TOOLBAR, |head| {
        bar::ground(ui, head.width(), head.height());
        let right = 4.0 * size::TOOL + 3.0 * bar::next_width();
        bar::tools(ui, "lips-timeline-more", head.width(), right, |end, _| match end {
            bar::End::Left => self.left(ui, app, s),
            bar::End::Right => {
                self.edit_tools(ui, app, s);
                bar::next(ui);
                if Tool::new("lips-fit", Icon::Fit, "Show all of it", "Puts the whole line in sight").key(Bound::Panel("Show all of it")).show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    self.span.fit();
                }
            }
        });
        });
        self.follow(ui, app);
        if cx.focused && super::free(ui) && ui.is_key_pressed_with_repeat(Press::Escape, false) && !ui.is_mouse_down(MouseButton::Left) {
            let_go(app);
        }
        pane.fill(|timeline| {
            for hit in self.show(ui, app, s, timeline.size()) {
                self.hit(ui, app, s, hit);
            }
        });
        if !ui.is_mouse_down(MouseButton::Left) && std::mem::take(&mut self.pressed) {
            menu::open_here(ui, MOUTHS);
        }
        if let Some(_menu) = menu::popup(ui, MENU) {
            self.rows(ui, app, s);
        }
        if let Some(_mouths) = menu::here(ui, MOUTHS) {
            mouths(ui, app, s);
        }
    }

    /// Take over what was picked elsewhere, and where the playhead is.
    fn follow(&mut self, ui: &Ui, app: &App) {
        if !self.span.scrubbing() {
            self.span.head = app.lips.head;
        }
        // A key that is dragged keeps its number until it is let go.
        let now = picked(app);
        if ui.is_mouse_down(MouseButton::Left) || self.was == now {
            return;
        }
        self.span.picked = items(&now);
        self.was = now;
    }

    fn show(&mut self, ui: &Ui, app: &mut App, s: &Showing, room: [f32; 2]) -> Vec<Hit> {
        let sheet = &s.sheet;
        let open = s.why.is_none();
        let name = s.name();
        let long = format!("{:.2} s", s.length);
        let missed = sheet.words.iter().filter(|w| !w.heard).count();
        let fitted = match (sheet.words.len(), missed) {
            (0, _) => "none yet".to_owned(),
            (_, 0) => "fitted".to_owned(),
            (_, n) => format!("{n} not heard"),
        };
        let keys = app.lips.keys_shown(s);
        let count = match sheet.by {
            By::Sound | By::Missing => sheet.by.words().to_owned(),
            _ => plural(keys.len(), "key", "keys"),
        };
        let bar = |bar: Bar, name, does, from: f64, to: f64, colour| Clip {
            id: bar.id(),
            from: lips::secs(from),
            to: lips::secs(to),
            name,
            does,
            colour,
            moves: open && bar != Bar::Sound,
            trims: [open && bar != Bar::Sound; 2],
            ..Clip::default()
        };
        let words = sheet.words.iter().enumerate().map(|(n, w)| {
            let (does, colour) = if w.heard {
                ("Drag it to where it is said. Its shapes go with it", ink::LIGHT)
            } else {
                ("Not heard here: nothing in the sound was found for it. Drag it to where it is said", t::GOLD)
            };
            bar(Bar::Word(n), w.text.as_str(), does, w.from, w.to, colour)
        });
        let shapes = sheet.words.iter().enumerate().flat_map(|(n, w)| w.pieces.iter().enumerate().map(move |p| (n, p)));
        let used = sheet.by == By::Words;
        let shapes = shapes.map(|(n, (i, p))| Clip { faint: !used, ..bar(Bar::Piece(n, i), p.letters.as_str(), named(p.shape).0, p.from, p.to, ink::THING) });
        let line: Vec<[f32; 2]> = s.curve.iter().enumerate().map(|(n, b)| [lips::secs(n as f64), f32::from(*b) / 255.0]).collect();
        let loud = s.wave.as_deref().unwrap_or_default();
        let why = s.wave.as_ref().err().map(|why| crate::plain::shown(why));
        let rig = app.lips_face_rig();
        let brow_count = s.sheet.face_keys(FaceTrack::Brows).len().to_string();
        let blink_count = s.sheet.face_keys(FaceTrack::Blinks).len().to_string();
        let face = |track: FaceTrack, count, does, icon| {
            let supported = rig.as_ref().is_ok_and(|rig| rig.moves(track));
            let id = face_id(track);
            let keys = sheet.face_keys(track);
            let curves = app.lips.curves;
            let line = || {
                let mut values = vec![[0.0, track.neutral()]];
                if let Some(first) = keys.first() {
                    values.push([lips::secs(first.tick as f64), track.neutral()]);
                }
                values.extend(keys.iter().map(|key| [lips::secs(key.tick as f64), key.value]));
                values.push([s.length, sheet.face_at(track, s.length)]);
                values
            };
            Track {
                id,
                name: track.label(),
                icon: Some(icon),
                note: if supported { count } else { "" },
                does: if supported { does } else { "The speaker's rig has no bones for this track" },
                keys: keys.iter().map(|key| Key { id: face_key(track, key.tick), at: lips::secs(key.tick as f64), value: curves.then_some(key.value) }).collect(),
                high: if curves { self.high.get(&id).copied().unwrap_or(CURVE) } else { 0.0 },
                lines: if curves { vec![line()] } else { Vec::new() },
                ends: curves.then_some(match track {
                    FaceTrack::Brows => ["100% up", "100% down"],
                    FaceTrack::Blinks => ["100%", "0%"],
                }),
                ..Track::default()
            }
        };
        let tracks = [
            Track {
                id: SOUND,
                icon: Some(Icon::Sound),
                name,
                does: "How loud the line is",
                note: &long,
                clips: vec![Clip { to: s.length, ..bar(Bar::Sound, "", "The line", 0.0, 0.0, ink::SOUND) }],
                wave: loud,
                high: WAVE,
                wrong: why.as_deref(),
                ..Track::default()
            },
            Track { id: WORDS, icon: Some(Icon::Text), name: "Words", does: "Each word where it is said", note: &fitted, clips: words.collect(), ..Track::default() },
            Track {
                id: SHAPES,
                icon: Some(Icon::Mouth),
                name: "Mouth shapes",
                does: "The shape each part of a word needs. They are the mouth's once it is drawn From the words",
                note: if used { "from the words" } else if sheet.words.is_empty() { "" } else { "not used" },
                clips: shapes.collect(),
                ..Track::default()
            },
            Track {
                id: OPEN,
                icon: Some(Icon::Curve),
                name: "Mouth open",
                does: "How far open the mouth is: the curve the game plays",
                note: if sheet.by == By::Words || sheet.by == By::Loudness { sheet.by.words() } else { &count },
                high: self.high.get(&OPEN).copied().unwrap_or(CURVE),
                keys: keys.iter().map(|(id, k)| Key { id: *id, at: lips::secs(k.tick as f64), value: Some(k.value) }).collect(),
                lines: vec![line],
                ends: Some(["100%", "0%"]),
                ..Track::default()
            },
            Track { id: LOOKS_AT, icon: Some(Icon::Players), name: "Looks at", does: NO_TARGET, ..Track::default() },
            face(FaceTrack::Brows, &brow_count, "Raise or lower the brows. Pick a key to edit its value in Properties", Icon::Key),
            face(FaceTrack::Blinks, &blink_count, "Close or open the eyelids. Pick a key to edit its value in Properties", Icon::Key),
        ];
        let picked: BTreeSet<_> = self.span.picked.iter().copied().map(item_track).collect();
        let tracks: Vec<_> = tracks.into_iter().filter(|track| !self.only_picked || picked.is_empty() || picked.contains(&track.id)).collect();
        let timeline = Timeline {
            id: "lips",
            length: s.length.max(TICK),
            clock: if app.lips.frames { Clock::Frames(HZ) } else { Clock::Seconds },
            step: TICK,
            tracks: &tracks,
            marks: &[],
            range: app.lips.range,
            snap: app.lips.snap,
            takes: None,
            off: None,
        };
        timeline.show(ui, room, &mut self.span)
    }

    fn has_keys(app: &App) -> bool {
        !app.lips.keys.is_empty() || !app.lips.face_keys.is_empty()
    }

    fn copy(&mut self, app: &App, s: &Showing) {
        let mouth = s.keys.iter().copied().filter(|key| app.lips.keys.contains(&key.tick));
        let facial = |track| s.sheet.face_keys(track).iter().copied().filter(move |key| app.lips.face_keys.contains(&(track, key.tick)));
        let mut copied: [Vec<_>; 3] = [mouth.collect(), facial(FaceTrack::Brows).collect(), facial(FaceTrack::Blinks).collect()];
        let Some(first) = copied.iter().flatten().map(|key| key.tick).min() else { return };
        for key in copied.iter_mut().flatten() {
            key.tick -= first;
        }
        self.copied = copied;
    }

    fn paste_off<'a>(&self, app: &mut App, s: &'a Showing) -> Option<&'a str> {
        if let Some(why) = &s.why {
            return Some(why);
        }
        let head = lips::tick_at(app.lips.head);
        let Some(last) = self.copied.iter().flatten().map(|key| key.tick).max() else {
            return Some("Copy some keys first");
        };
        if head.saturating_add(last) >= s.ticks() {
            return Some("The copied keys extend past the end of the line");
        }
        for (i, track) in [FaceTrack::Brows, FaceTrack::Blinks].into_iter().enumerate() {
            if !self.copied[i + 1].is_empty() && !app.lips_face_rig().is_ok_and(|rig| rig.moves(track)) {
                return Some("The speaker's rig has no bones for one of the copied tracks");
            }
        }
        None
    }

    fn paste(&self, app: &mut App) {
        let head = lips::tick_at(app.lips.head);
        let [mouth, brows, blinks] = self.copied.each_ref().map(|keys| {
            keys.iter().map(|key| sound_edit::lipsync::Key { tick: head + key.tick, value: key.value }).collect()
        });
        act(app, &Act::PasteKeys { mouth, brows, blinks });
    }

    fn hit(&mut self, ui: &Ui, app: &mut App, s: &Showing, hit: Hit) {
        let run = Some(app.lips.run());
        match hit {
            Hit::Head { at, .. } => go(app, s, at),
            Hit::Play => toggle(app),
            Hit::Range(range) => app.lips.range = range.and_then(|r| part(r, s.length)),
            Hit::Picked => self.picked(ui, app),
            Hit::High { track, high } => { self.high.insert(track, high); }
            Hit::Menu { on, at, anchor } => {
                self.menu = (on, at);
                menu::open_at(ui, MENU, anchor);
            }
            Hit::Open(Item::Clip(id)) => match Bar::of(id) {
                Bar::Word(n) => pick_word(app, s, n),
                Bar::Piece(..) => menu::open_here(ui, MOUTHS),
                Bar::Sound => go(app, s, 0.0),
            },
            Hit::Open(Item::Key(id)) => {
                let tick = face_key_of(id).map_or(id as usize, |(_, tick)| tick);
                go(app, s, lips::secs(tick as f64));
            }
            Hit::Delete => delete(app),
            Hit::Duplicate => tell(app, Err("A word is there once for each time it is written under The words".to_owned())),
            Hit::AddKey { track, at, value } => key_here(app, s, track, at + TICK * 0.5, value),
            Hit::KeysMoved { keys, done } => {
                if done {
                    self.move_face_keys(app, s, &keys);
                }
                let to: Vec<_> = keys.iter().filter(|key| face_key_of(key.id).is_none()).map(|k| (k.id, k.at, k.value)).collect();
                if !to.is_empty() {
                    let moved = app.lips_keys_moved(s, &to, done);
                    tell(app, moved);
                } else if done {
                    app.lips.let_go();
                }
            }
            Hit::Moved { mut clips, .. } => {
                self.pressed = false;
                // The first in the way goes first, to make room for the rest.
                clips.sort_by(|a, b| a.1.total_cmp(&b.1));
                if clips.last().is_some_and(|(id, at)| ends(s, Bar::of(*id)).is_some_and(|e| *at > lips::secs(e[0]))) {
                    clips.reverse();
                }
                for (id, at) in clips {
                    // As long as it is, from its new start.
                    let Some([from, to]) = ends(s, Bar::of(id)) else { continue };
                    let at = f64::from(at * HZ);
                    let _said = app.lips_act_in(&placed(Bar::of(id), at, at + to - from), run);
                }
            }
            Hit::Trimmed { clip, from, to, .. } => {
                self.pressed = false;
                if ends(s, Bar::of(clip)).is_some() {
                    let _said = app.lips_act_in(&placed(Bar::of(clip), f64::from(from * HZ), f64::from(to * HZ)), run);
                }
            }
            // Nothing here folds, fades, is muted or takes a thing dropped.
            _ => {}
        }
    }

    /// Pick what was picked here for the rest of the page too.
    fn picked(&mut self, ui: &Ui, app: &mut App) {
        let bench = &mut app.lips;
        (bench.word, bench.piece) = (None, None);
        bench.keys.clear();
        bench.face_keys.clear();
        self.pressed = false;
        for item in &self.span.picked {
            match item {
                Item::Key(id) => {
                    if let Some(key) = face_key_of(*id) {
                        bench.face_keys.insert(key);
                    } else {
                        bench.keys.insert(*id as usize);
                    }
                }
                Item::Clip(id) => match Bar::of(*id) {
                    Bar::Word(n) => (bench.word, bench.piece) = (Some(n), None),
                    Bar::Piece(n, piece) => {
                        (bench.word, bench.piece) = (Some(n), Some(piece));
                        self.pressed = ui.is_mouse_clicked(MouseButton::Left);
                    }
                    Bar::Sound => {}
                },
                Item::Track(_) => {}
            }
        }
        // Several at once are moved, not changed.
        if self.span.picked.len() > 1 {
            self.pressed = false;
        }
        self.was = picked(app);
    }

    fn move_face_keys(&self, app: &mut App, s: &Showing, moved: &[Key]) {
        for track in FaceTrack::ALL {
            let moves: Vec<_> = moved.iter().filter_map(|key| {
                let (from, tick) = face_key_of(key.id)?;
                let to = lips::tick_at(key.at + TICK * 0.5).min(s.ticks().saturating_sub(1));
                (from == track).then_some((tick, to, key.value))
            }).collect();
            if moves.is_empty() {
                continue;
            }
            let before = s.sheet.face_keys(track);
            let mut keys: Vec<_> = before.iter().copied().filter(|key| !moves.iter().any(|&(from, _, _)| from == key.tick)).collect();
            let mut picked = BTreeSet::new();
            for (from, to, value) in moves {
                if let Some(key) = before.iter().find(|key| key.tick == from) {
                    let key = sound_edit::lipsync::Key { tick: to, value: value.unwrap_or(key.value).clamp(0.0, 1.0) };
                    if sound_edit::lipsync::add_key(&mut keys, key).is_ok() {
                        picked.insert((track, to));
                    }
                }
            }
            if app.lips_act_in(&Act::FaceKeys { track, keys }, Some(app.lips.run())).is_ok() {
                app.lips.face_keys.retain(|(channel, _)| *channel != track);
                app.lips.face_keys.extend(picked);
            }
        }
    }

    fn rows(&self, ui: &Ui, app: &mut App, s: &Showing) {
        let off = s.why.as_deref();
        let (on, at) = self.menu;
        if matches!(on, Some(Item::Clip(id)) if matches!(Bar::of(id), Bar::Piece(..))) {
            for (shape, (name, _, does)) in Shape::ALL.map(|s| (s, named(s))) {
                let is = picked_shape(app, s) == Some(shape);
                if MenuRow::new(name, name).does(does).radio(is).off(off).show(ui) {
                    set_shape(app, shape);
                }
            }
            menu::rule(ui);
        }
        let none = off.or(s.sheet.text.trim().is_empty().then_some("Write what is said under The words first"));
        if MenuRow::new("lips-menu-fit", "Fit the words again").does("Puts each word where it is heard").icon(Icon::Text).off(none).show(ui) {
            act(app, &Act::Fit {});
        }
        let lane = on.and_then(of_item).unwrap_or_else(|| self.key_lane());
        let (does, key_off) = key_help(app, s, lane);
        if MenuRow::new("lips-menu-key", "Key it here").does(does).icon(Icon::Key).key(Bound::Panel("Key how open it is here")).off(off.or(key_off)).show(ui) {
            key_here(app, s, lane, at, None);
        }
        let none = off.or((app.lips.keys.is_empty() && app.lips.face_keys.is_empty()).then_some("Pick the keys first"));
        if MenuRow::new("lips-menu-unkey", "Take the keys away").does("The keys picked").icon(Icon::Delete).key(Bound::Panel("Take away the keys picked")).danger().off(none).show(ui) {
            act(app, &Act::Unkey {});
        }
    }

    fn edit_tools(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let no_track = (!self.only_picked && self.span.picked.is_empty()).then_some("Pick a track, a clip or a key first");
        if Tool::new("lips-picked-tracks", Icon::Filter, "Only picked tracks", "Shows the tracks of selected tracks, clips and keys")
            .switch(self.only_picked).off(no_track).show(ui)
        {
            self.only_picked = !self.only_picked;
        }
        bar::next(ui);
        if Tool::new("lips-copy-keys", Icon::Copy, "Copy keys", "Copies the picked keys and keeps their spacing")
            .key(Bound::Own("Cmd+C")).off((!Self::has_keys(app)).then_some("Pick the keys to copy first")).show(ui)
        {
            self.copy(app, s);
        }
        bar::next(ui);
        if Tool::new("lips-paste-keys", Icon::Paste, "Paste keys", "Pastes the copied keys into their tracks from the playhead")
            .key(Bound::Own("Cmd+V")).off(self.paste_off(app, s)).show(ui)
        {
            self.paste(app);
        }
    }

    /// The buttons over the tracks.
    fn left(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let off = s.why.as_deref();
        if Tool::new("lips-start", Icon::ToStart, "To the start", "Puts the playhead where the line starts").key(Bound::Panel("To the start")).show(ui) {
            crate::ui::kit::touch::acted("to_the_start");
            go(app, s, 0.0);
        }
        bar::next(ui);
        let unheard = s.wave.as_ref().err().map(String::as_str);
        let (face, name, does) = if app.lips_playing() { (Icon::Pause, "Pause", "Stops here") } else { (Icon::Play, "Play", "Says the line here, on the face") };
        if Tool::new("lips-play", face, name, does).key(Bound::Panel("Play it here, or stop")).off(unheard).show(ui) {
            toggle(app);
        }
        bar::next(ui);
        if Tool::new("lips-end", Icon::ToEnd, "To the end", "Puts the playhead where the line ends").key(Bound::Panel("To the end")).show(ui) {
            go(app, s, s.length);
        }
        bar::next(ui);
        if Tool::new("lips-loop", Icon::Repeat, "Go round", "Starts again at the end, or at the end of the part marked").switch(app.lips.looping).show(ui) {
            app.lips.looping = !app.lips.looping;
            // What plays goes on with it.
            if app.lips_playing() {
                go(app, s, app.lips.head);
            }
        }
        bar::gap(ui);
        bar::word(ui, "Speed");
        let words = Transport::SPEEDS.map(|speed| format!("{speed}×"));
        let listed = words.each_ref().map(String::as_str);
        let on = Transport::SPEEDS.iter().position(|&speed| speed == app.lips.speed).unwrap_or(2);
        let tip = Tip::new("Speed", "How fast the line and the portrait play here");
        if let Some(pick) = Combo::new("lips-speed", tip, listed[on], size::VALUE_ROW_INLINE).bar().choose(ui, &listed, on) {
            let changed = app.lips_speed(Transport::SPEEDS[pick]);
            tell(app, changed);
        }
        bar::gap(ui);
        let (does, key_off) = key_help(app, s, self.key_lane());
        if Tool::new("lips-key", Icon::Key, "Key it here", does).key(Bound::Panel("Key how open it is here")).off(off.or(key_off)).show(ui) {
            self.key_at_head(app, s);
        }
        bar::next(ui);
        if Tool::new("lips-snap", Icon::Snap, "Snap", "What is dragged catches on the words, the keys and the playhead").switch(app.lips.snap).show(ui) {
            app.lips.snap = !app.lips.snap;
        }
        bar::gap(ui);
        if let Some(n) = tabs::switch(ui, "lips-sides", &SIDES, usize::from(app.lips.curves)) {
            app.lips.curves = n == 1;
        }
        bar::gap(ui);
        if let Some(n) = tabs::switch(ui, "lips-times", &TIMES, usize::from(app.lips.frames)) {
            app.lips.frames = n == 1;
        }
        if s.takes.len() > 1 {
            bar::gap(ui);
            bar::word(ui, "Take");
            let ranges = s.takes.iter().any(|t| t.0 != s.take.0);
            let label = |(r, p): Take| if ranges { format!("Range {} / {}", r + 1, p + 1) } else { (p + 1).to_string() };
            let tip = Tip::new("Take", "The recorded line and its own mouth, grouped by pitch range");
            let names: Vec<_> = s.takes.iter().copied().map(label).collect();
            let words: Vec<_> = names.iter().map(String::as_str).collect();
            let on = s.takes.iter().position(|t| *t == s.take).unwrap_or(words.len());
            let shown = label(s.take);
            let field = Combo::new("lips-take", tip, &shown, if ranges { 112.0 } else { 56.0 }).bar();
            if let Some(n) = field.choose(ui, &words, on).filter(|n| *n != on) {
                app.lips_stop(true);
                app.lips.show(s.takes[n]);
            }
        }
    }
}

/// From where to where `bar` is, in ticks.
fn ends(s: &Showing, bar: Bar) -> Option<[f64; 2]> {
    match bar {
        Bar::Sound => None,
        Bar::Word(n) => s.sheet.words.get(n).map(|w| [w.from, w.to]),
        Bar::Piece(n, i) => s.sheet.words.get(n)?.pieces.get(i).map(|p| [p.from, p.to]),
    }
}

/// What puts `bar` from `from` to `to`.
fn placed(bar: Bar, from: f64, to: f64) -> Act {
    let (from, to) = (Some(from), Some(to));
    match bar {
        Bar::Word(word) => Act::Word { word, from, to },
        Bar::Piece(word, piece) => Act::Shape { word, piece, shape: None, much: None, from, to },
        // [`ends`] has none for it.
        Bar::Sound => Act::Unkey {},
    }
}

fn picked_shape(app: &App, s: &Showing) -> Option<Shape> {
    Some(s.sheet.words.get(app.lips.word?)?.pieces.get(app.lips.piece?)?.shape)
}

fn set_shape(app: &mut App, shape: Shape) {
    if let (Some(word), Some(piece)) = (app.lips.word, app.lips.piece) {
        act(app, &Act::Shape { word, piece, shape: Some(shape), much: None, from: None, to: None });
    }
}

/// Another mouth for the shape picked.
fn mouths(ui: &Ui, app: &mut App, s: &Showing) {
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([space::ICON, space::ICON]));
    let now = picked_shape(app, s);
    for (line, shapes) in Shape::ALL.chunks(ACROSS).enumerate() {
        bar::action_group(ui, |row| {
            for (column, &shape) in shapes.iter().enumerate() {
                let n = line * ACROSS + column;
                let (name, note, does) = named(shape);
                let id = format!("lips-mouth-{n}");
                let card = Card { id: &id, tip: Tip::new(name, does), note, picture: None, icon: Icon::Mouth, selected: now == Some(shape), off: s.why.as_deref() };
                if row.item(SMALL[0], |ui| card.small(ui, SMALL[0], "")).clicked {
                    set_shape(app, shape);
                    ui.close_current_popup();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_is_found_again_by_its_number() {
        for bar in [Bar::Sound, Bar::Word(0), Bar::Word(700), Bar::Piece(0, 0), Bar::Piece(0, 63), Bar::Piece(700, 3)] {
            assert_eq!(Bar::of(bar.id()), bar);
        }
    }

    #[test]
    fn what_is_picked_on_the_page_is_picked_on_the_tracks() {
        assert_eq!(items(&(Some(2), None, BTreeSet::new(), BTreeSet::new())), BTreeSet::from([Item::Clip(Bar::Word(2).id())]));
        assert_eq!(items(&(Some(2), Some(1), BTreeSet::new(), BTreeSet::new())), BTreeSet::from([Item::Clip(Bar::Piece(2, 1).id())]));
        assert_eq!(items(&(None, None, BTreeSet::from([4, 9]), BTreeSet::new())), BTreeSet::from([Item::Key(4), Item::Key(9)]));
        assert!(items(&(None, None, BTreeSet::new(), BTreeSet::new())).is_empty());
    }
}
