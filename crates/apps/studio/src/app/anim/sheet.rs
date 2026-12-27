//! The Clip screen's tracks: what starts when, how the clip moves him, and
//! the keys of his bones with a curve for each number of them
//! (docs/apps/studio/design/animation.md). Built from the document and its
//! graph and nothing else, so the screen and `clip.view` list the same.
//! Times are in frames.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anim_edit::graph::{self, EventList, What};
use anim_edit::{AnimDoc, Key};
use tags::anim_keys::Kind;
use tags::anim_move::{self, Step};

use super::bench::{KeyAt, channels};
use super::{find, grab, node_label, tree_order};

/// The tracks above the bones'.
pub(crate) const MOMENTS: u32 = 1;
pub(crate) const SOUNDS: u32 = 2;
pub(crate) const MOVES: u32 = 3;
/// Four numbers for each bone from here: its own track and its channels'.
const BONES: u32 = 16;
/// The bars of one list of events.
const LIST: u32 = 0x1_0000;

/// What a track is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Of {
    Moments,
    Sounds,
    Moves,
    Bone(usize),
    Channel(usize, Kind),
}

impl Of {
    pub fn id(self) -> u32 {
        match self {
            Self::Moments => MOMENTS,
            Self::Sounds => SOUNDS,
            Self::Moves => MOVES,
            Self::Bone(node) => BONES + node as u32 * 4,
            Self::Channel(node, kind) => BONES + node as u32 * 4 + 1 + kind_at(kind) as u32,
        }
    }

    pub fn from_id(id: u32) -> Option<Self> {
        match id {
            MOMENTS => Some(Self::Moments),
            SOUNDS => Some(Self::Sounds),
            MOVES => Some(Self::Moves),
            _ => {
                let at = id.checked_sub(BONES)?;
                let node = (at / 4) as usize;
                Some(match at % 4 {
                    0 => Self::Bone(node),
                    k => Self::Channel(node, Kind::ALL[k as usize - 1]),
                })
            }
        }
    }

    pub fn bone(self) -> Option<usize> {
        match self {
            Self::Bone(node) | Self::Channel(node, _) => Some(node),
            _ => None,
        }
    }
}

fn kind_at(kind: Kind) -> usize {
    match kind {
        Kind::Rotation => 0,
        Kind::Translation => 1,
        Kind::Scale => 2,
    }
}

/// The frames `node` has a key at.
pub(crate) fn key_frames(doc: &AnimDoc, node: usize) -> BTreeSet<usize> {
    Kind::ALL.iter().flat_map(|k| doc.keys(node, *k)).map(|k| k.frame).collect()
}

/// What a channel is called.
pub(crate) fn kind_words(kind: Kind) -> &'static str {
    match kind {
        Kind::Rotation => "Turn",
        Kind::Translation => "Move",
        Kind::Scale => "Size",
    }
}

/// What a key on the timeline stands for: a bone's keys at a frame, or one
/// number of one channel's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Dot {
    Bone { node: usize, frame: usize },
    Axis { node: usize, kind: Kind, axis: usize, frame: usize },
}

impl Dot {
    /// The frame takes 15 bits, which the longest clip fits in, and the bone
    /// 8, which the format's count of bones does.
    pub fn id(self) -> u32 {
        let (node, kind, part, frame) = match self {
            Self::Bone { node, frame } => (node, 0, 0, frame),
            Self::Axis { node, kind, axis, frame } => (node, kind_at(kind), axis + 1, frame),
        };
        frame as u32 & 0x7fff | (node as u32 & 0xff) << 15 | (kind as u32) << 23 | (part as u32) << 25
    }

    pub fn from_id(id: u32) -> Option<Self> {
        let (frame, node) = ((id & 0x7fff) as usize, (id >> 15 & 0xff) as usize);
        match (id >> 25) as usize {
            0 => Some(Self::Bone { node, frame }),
            part @ 1..=3 => Some(Self::Axis { node, kind: *Kind::ALL.get((id >> 23 & 3) as usize)?, axis: part - 1, frame }),
            _ => None,
        }
    }
}

/// The number of an event's bar.
pub(crate) fn bar_id(list: EventList, index: usize) -> u32 {
    let list = match list {
        EventList::Frame => 0,
        EventList::Sound => 1,
        EventList::Effect => 2,
    };
    list * LIST + index as u32
}

pub(crate) fn bar_of(id: u32) -> Option<(EventList, usize)> {
    let list = match id / LIST {
        0 => EventList::Frame,
        1 => EventList::Sound,
        2 => EventList::Effect,
        _ => return None,
    };
    Some((list, (id % LIST) as usize))
}

/// What starts at a moment, on its track.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    pub id: u32,
    pub list: EventList,
    pub from: f32,
    /// Where it ends; a moment and an effect end where they start.
    pub to: f32,
    pub name: String,
    pub does: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub of: Of,
    pub name: String,
    pub does: String,
    pub note: String,
    pub folds: Option<bool>,
    pub bars: Vec<Bar>,
    /// Each key's number, its frame and how high it is on its curve.
    pub dots: Vec<(u32, usize, Option<f32>)>,
    /// Frames and heights, 0 to 1.
    pub curves: Vec<Vec<[f32; 2]>>,
    /// The numbers at the foot and the top of the curves.
    pub range: Option<[f32; 2]>,
    pub wrong: Option<String>,
}

impl Row {
    fn new(of: Of, name: &str, does: &str) -> Self {
        Self {
            of,
            name: name.to_owned(),
            does: does.to_owned(),
            note: String::new(),
            folds: None,
            bars: Vec::new(),
            dots: Vec::new(),
            curves: Vec::new(),
            range: None,
            wrong: None,
        }
    }
}

/// The name and the length in frames of what an event starts.
pub(crate) type Named<'a> = &'a dyn Fn(&What) -> (String, f32);

/// What the tracks are made from.
pub(crate) struct Ask<'a> {
    pub doc: Option<&'a AnimDoc>,
    pub clip: Option<&'a graph::Clip>,
    pub named: Named<'a>,
    pub steps: Result<&'a [Step], &'a str>,
    /// The bones whose curves show.
    pub open: &'a BTreeSet<usize>,
    /// The curves of every bone listed show.
    pub curves: bool,
    /// Only what is picked is listed.
    pub only: bool,
    pub bones: &'a BTreeSet<usize>,
    pub held: Option<&'a Held>,
}

/// How far a clip moves him, in words: `1.1 units on, turns 90 degrees`.
pub(crate) fn moves_words(steps: &[Step]) -> String {
    let end = anim_move::path(steps).last().copied().unwrap_or_default();
    let far = |v: f32, on: &str, back: &str| (v.abs() >= 0.005).then(|| format!("{:.*} units {}", if v.abs() < 0.1 { 2 } else { 1 }, v.abs(), if v > 0.0 { on } else { back }));
    let turn = end[3].to_degrees();
    let said = [
        far(end[0], "on", "back"),
        far(end[1], "to his left", "to his right"),
        far(end[2], "up", "down"),
        (turn.abs() >= 0.5).then(|| format!("turns {:.0} degrees {}", turn.abs(), if turn > 0.0 { "left" } else { "right" })),
    ];
    let words: Vec<String> = said.into_iter().flatten().collect();
    if words.is_empty() { "stays in place".to_owned() } else { words.join(", ") }
}

fn events(clip: &graph::Clip, named: Named<'_>) -> [Row; 2] {
    let mut moments = Row::new(Of::Moments, "Moments", "What the game does at a frame: a footstep, the shot, the reload");
    let mut sounds = Row::new(Of::Sounds, "Sounds, effects", "What starts with the clip. Drop a sound or an effect here");
    for e in &clip.events {
        let (list, from) = (e.what.list(), f32::from(e.frame).max(0.0));
        let (name, long) = named(&e.what);
        let mut does = format!("{name}, at {}", e.frame);
        if let What::Sound { marker, .. } = &e.what
            && !marker.is_empty()
        {
            does.push_str(&format!(", at his {marker}"));
        }
        let bar = Bar { id: bar_id(list, e.index), list, from, to: from + long, name, does };
        let row = if list == EventList::Frame { &mut moments } else { &mut sounds };
        row.bars.push(bar);
    }
    [moments, sounds]
}

fn moves(steps: Result<&[Step], &str>) -> Option<Row> {
    let mut row = Row::new(Of::Moves, "Moves him", "How far the clip takes him from where it starts");
    match steps {
        Ok([]) => return None,
        Err(why) => row.wrong = Some(format!("How it moves him does not read: {why}")),
        Ok(steps) => {
            row.note = moves_words(steps);
            let far: Vec<f32> = anim_move::path(steps).iter().map(|[x, y, z, _]| (x * x + y * y + z * z).sqrt()).collect();
            let top = far.iter().copied().fold(0.0f32, f32::max);
            if top > 0.0 {
                row.curves = vec![far.iter().enumerate().map(|(f, v)| [f as f32, v / top]).collect()];
                row.range = Some([0.0, top]);
            }
        }
    }
    Some(row)
}

fn bone(ask: &Ask<'_>, doc: &AnimDoc, node: usize, out: &mut Vec<Row>) {
    let open = ask.curves || ask.open.contains(&node);
    let mut row = Row::new(Of::Bone(node), &node_label(doc.nodes(), node), "The frames this bone has a key at. Fold it open for its curves");
    let frames = key_frames(doc, node);
    row.note = match frames.len() {
        0 => "no keys".to_owned(),
        1 => "1 key".to_owned(),
        n => format!("{n} keys"),
    };
    row.folds = Some(open);
    let was = |frame: usize| ask.held.map_or(frame, |h| h.bone_was(node, frame));
    row.dots = frames.iter().map(|&f| (Dot::Bone { node, frame: was(f) }.id(), f, None)).collect();
    out.push(row);
    if !open {
        return;
    }
    for kind in channels(doc, node) {
        let mut row = Row::new(Of::Channel(node, kind), kind_words(kind), channel_does(kind));
        let points = grab::curve(doc, node, kind);
        let [lo, hi] = ask.held.and_then(|h| h.range(node, kind)).unwrap_or_else(|| grab::plot_range(&points, kind));
        let high = |v: f32| ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
        let axes = grab::axes(kind);
        if points.is_empty() {
            "no keys".clone_into(&mut row.note);
        } else {
            row.range = Some([lo, hi]);
            row.curves = (0..axes).map(|a| points.iter().map(|(f, v)| [*f, high(v[a])]).collect()).collect();
        }
        for key in doc.keys(node, kind) {
            let Some(shown) = grab::at(&points, key.frame) else { continue };
            let frame = ask.held.map_or(key.frame, |h| h.was(node, kind, key.frame));
            row.dots.extend((0..axes).map(|axis| (Dot::Axis { node, kind, axis, frame }.id(), key.frame, Some(high(shown[axis])))));
        }
        out.push(row);
    }
}

fn channel_does(kind: Kind) -> &'static str {
    match kind {
        Kind::Rotation => "Its turn about X, Y and Z, in degrees. Double click puts a key there",
        Kind::Translation => "Where it is from the bone above it, along X, Y and Z",
        Kind::Scale => "How big it is",
    }
}

/// The tracks, top to bottom.
pub(crate) fn rows(ask: &Ask<'_>) -> Vec<Row> {
    let mut out = Vec::new();
    if let Some(clip) = ask.clip {
        out.extend(events(clip, ask.named));
    }
    out.extend(moves(ask.steps));
    let Some(doc) = ask.doc else { return out };
    let keyed = |n: usize| Kind::ALL.iter().any(|k| !doc.keys(n, *k).is_empty());
    for (node, _) in tree_order(doc.nodes()) {
        if ask.bones.contains(&node) || (!ask.only && keyed(node)) {
            bone(ask, doc, node, &mut out);
        }
    }
    out
}

/// What an event is called without the graph's lists to look in.
pub(crate) fn plain(what: &What) -> String {
    match what {
        What::Frame(n) => find::event_words(*n),
        What::Sound { sound, .. } => format!("sound {sound}"),
        What::Effect(n) => format!("effect {n}"),
    }
}

/// Keys in hand on the timeline. Every frame of a drag is made from the keys
/// as they were when it began, so what they pass over comes back.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Held {
    pub doc: u64,
    was: BTreeMap<(usize, Kind), Vec<Key>>,
    /// The numbers shown at the keys, and the room their curves have.
    shown: HashMap<KeyAt, [f32; 3]>,
    ranges: HashMap<(usize, Kind), [f32; 2]>,
    /// Where each key that moved was, by where it is.
    channels: HashMap<KeyAt, usize>,
    bones: HashMap<(usize, usize), usize>,
}

impl Held {
    /// Take hold of the keys `dots` stand for.
    pub fn new(id: u64, doc: &AnimDoc, dots: &[Dot]) -> Self {
        let mut out = Self { doc: id, ..Self::default() };
        for dot in dots {
            let (node, kinds) = match *dot {
                Dot::Bone { node, .. } => (node, Kind::ALL.to_vec()),
                Dot::Axis { node, kind, .. } => (node, vec![kind]),
            };
            for kind in kinds {
                let keys = doc.keys(node, kind);
                if keys.is_empty() || out.was.contains_key(&(node, kind)) {
                    continue;
                }
                let points = grab::curve(doc, node, kind);
                out.ranges.insert((node, kind), grab::plot_range(&points, kind));
                out.shown.extend(keys.iter().filter_map(|k| Some(((node, kind, k.frame), grab::at(&points, k.frame)?))));
                out.was.insert((node, kind), keys.to_vec());
            }
        }
        out
    }

    fn range(&self, node: usize, kind: Kind) -> Option<[f32; 2]> {
        self.ranges.get(&(node, kind)).copied()
    }

    fn was(&self, node: usize, kind: Kind, frame: usize) -> usize {
        self.channels.get(&(node, kind, frame)).copied().unwrap_or(frame)
    }

    fn bone_was(&self, node: usize, frame: usize) -> usize {
        self.bones.get(&(node, frame)).copied().unwrap_or(frame)
    }

    /// Where `at`, as it was when the drag began, is now.
    pub fn now(&self, (node, kind, frame): KeyAt) -> usize {
        self.channels.iter().find(|((n, k, _), was)| (*n, *k) == (node, kind) && **was == frame).map_or(frame, |((.., now), _)| *now)
    }

    /// The number of the key that had the number `id` when the drag began.
    pub fn renumbered(&self, id: u32) -> u32 {
        match Dot::from_id(id) {
            Some(Dot::Bone { node, frame }) => {
                let now = self.bones.iter().find(|((n, _), was)| *n == node && **was == frame).map_or(frame, |((_, now), _)| *now);
                Dot::Bone { node, frame: now }.id()
            }
            Some(Dot::Axis { node, kind, axis, frame }) => Dot::Axis { node, kind, axis, frame: self.now((node, kind, frame)) }.id(),
            None => id,
        }
    }

    /// The keys of every track in hand once each of `to` is at its new frame
    /// and height. One let go on another takes its place.
    pub fn moved(&mut self, to: &[(Dot, usize, Option<f32>)], last: usize) -> Vec<(usize, Kind, Vec<Key>)> {
        let mut moves: BTreeMap<KeyAt, (usize, [Option<f32>; 3])> = BTreeMap::new();
        (self.channels, self.bones) = (HashMap::new(), HashMap::new());
        for &(dot, frame, high) in to {
            let frame = frame.min(last);
            match dot {
                Dot::Bone { node, frame: was } => {
                    self.bones.insert((node, frame), was);
                    for kind in Kind::ALL {
                        moves.entry((node, kind, was)).or_insert((frame, [None; 3])).0 = frame;
                    }
                }
                Dot::Axis { node, kind, axis, frame: was } => {
                    let to = moves.entry((node, kind, was)).or_insert((frame, [None; 3]));
                    to.0 = frame;
                    to.1[axis] = high;
                }
            }
        }
        let mut out = Vec::new();
        for (&(node, kind), was) in &self.was {
            let mut keys: BTreeMap<usize, Key> = was.iter().filter(|k| !moves.contains_key(&(node, kind, k.frame))).map(|k| (k.frame, *k)).collect();
            for key in was {
                let Some(&(frame, highs)) = moves.get(&(node, kind, key.frame)) else { continue };
                let key = self.raised((node, kind), key, highs);
                self.channels.insert((node, kind, frame), key.frame);
                keys.insert(frame, Key { frame, ..key });
            }
            out.push((node, kind, keys.into_values().collect()));
        }
        out
    }

    /// `key` with the numbers that were given a height at that height. A
    /// height it already has leaves the number as it is stored.
    fn raised(&self, (node, kind): (usize, Kind), key: &Key, highs: [Option<f32>; 3]) -> Key {
        let (Some(was), Some([lo, hi])) = (self.shown.get(&(node, kind, key.frame)), self.range(node, kind)) else { return *key };
        let mut now = *was;
        for (v, high) in now.iter_mut().zip(highs) {
            if let Some(high) = high
                && (high - (*v - lo) / (hi - lo)).abs() > 1e-4
            {
                *v = lo + (hi - lo) * high;
            }
        }
        if now == *was {
            return *key;
        }
        grab::shifted(kind, &[*key], key.value, grab::stored(kind, now))[0]
    }
}

#[cfg(test)]
#[path = "sheet_tests.rs"]
mod tests;
