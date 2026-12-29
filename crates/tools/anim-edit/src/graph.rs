//! An animation graph as what it means: which clip plays in which state,
//! how one state goes to the next, and what happens at a clip's frames
//! (docs/tools/anim-edit/animation-documents.md, "The graph").
//!
//! ```text
//!  Source (bytes at an address, the text of a name)
//!     │ Graph::read
//!     ▼
//!  Graph ── find, uses, problems, unused
//!     ▲
//!     │ apply(host, edits)      Host = Source that takes edits:
//!  Edit                         GraphDoc here, the open map's tag in Studio
//! ```
//!
//! The layout is [`schema`]; its evidence is docs/formats/tags/animation.md
//! and `tag-defs-data/defs/jmad.txt`.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

mod doc;
mod edit;
mod schema;

pub use doc::GraphDoc;
pub use edit::{Cue, Edit, EventList, Host, Pick, Place, Value, apply};
use schema::Row;

/// A lookup's word for "whichever".
pub const ANY: &str = "any";
/// Where a hit came from, in the order damage clips are held.
pub const DIRECTIONS: [&str; 4] = ["front", "left", "right", "back"];
/// The part hit, in the order damage clips are held.
pub const PARTS: [&str; 11] = [
    "gut", "chest", "head", "l_arm", "l_hand", "l_leg", "l_foot", "r_arm", "r_hand", "r_leg",
    "r_foot",
];
/// The frame events with a word, from 0.
pub const EVENTS: [&str; 4] = ["primary_key", "secondary_key", "left_foot", "right_foot"];
/// A transition the game takes whichever frame the clip being left is on.
pub const LINK_NONE: u8 = 0;
/// The frame events a transition can be tied to, by its link from 1. The
/// game asks for each at the frame being played, and takes the transition
/// when the event is that frame or up to [`CHANGE_LEAD`] after it
/// (`1ccda0`, docs/tools/anim-edit/animation-documents.md, "Ways between states").
pub const CHANGE_POINTS: [i16; 4] = [5, 6, 7, 8];
/// How many frames before its change point a tied transition is taken.
pub const CHANGE_LEAD: i16 = 2;

/// The frame event the link names, none for [`LINK_NONE`].
pub fn change_point(link: u8) -> Option<i16> {
    let n = usize::from(link).checked_sub(1)?;
    CHANGE_POINTS.get(n).copied()
}

/// More entries than any list has: a count past it is not a list.
const MOST: u32 = 0x4000;

/// Where a graph's bytes and names come from.
pub trait Source {
    /// The address of the graph's first byte.
    fn root(&self) -> u32;
    fn read(&self, at: u32, len: u32) -> Option<Vec<u8>>;
    /// The text of a string ID.
    fn text(&self, id: u32) -> Option<String>;
}

/// The clip a state plays: `graph` is -1 for this graph, else a place in
/// [`Graph::parents`]; `clip` is -1 for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ClipRef {
    pub graph: i16,
    pub clip: i16,
}

impl ClipRef {
    pub const NONE: Self = Self {
        graph: -1,
        clip: -1,
    };

    /// Clip `clip` of this graph.
    pub fn own(clip: usize) -> Self {
        Self {
            graph: -1,
            clip: i16::try_from(clip).unwrap_or(-1),
        }
    }

    /// The clip's number, when it is one of this graph's.
    pub fn local(self) -> Option<usize> {
        (self.graph == -1)
            .then(|| usize::try_from(self.clip).ok())
            .flatten()
    }
}

/// A weapon type's place in the graph: `combat:rifle:br`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Set {
    pub mode: String,
    pub class: String,
    pub kind: String,
}

impl Set {
    pub fn new(mode: &str, class: &str, kind: &str) -> Self {
        Self {
            mode: mode.into(),
            class: class.into(),
            kind: kind.into(),
        }
    }

    /// The sets the game looks in for a state, in its order: each word
    /// exact and then `any`, the mode's change last.
    pub fn tried(&self) -> Vec<Self> {
        let either = |s: &String| {
            let mut words = vec![s.clone()];
            if s != ANY {
                words.push(ANY.to_owned());
            }
            words
        };
        let (classes, kinds) = (either(&self.class), either(&self.kind));
        let mut out = Vec::with_capacity(8);
        for mode in either(&self.mode) {
            for class in &classes {
                for kind in &kinds {
                    out.push(Self {
                        mode: mode.clone(),
                        class: class.clone(),
                        kind: kind.clone(),
                    });
                }
            }
        }
        out
    }
}

impl fmt::Display for Set {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.mode, self.class, self.kind)
    }
}

impl FromStr for Set {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let words: Vec<&str> = s.split(':').collect();
        match words[..] {
            [mode, class, kind] if words.iter().all(|w| !w.is_empty()) => {
                Ok(Self::new(mode, class, kind))
            }
            _ => Err(format!(
                "{s:?} is not a mode, a weapon class and a weapon type, as in combat:rifle:br"
            )),
        }
    }
}

impl TryFrom<String> for Set {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl From<Set> for String {
    fn from(s: Set) -> Self {
        s.to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipType {
    Base,
    Overlay,
    Replacement,
    Unknown(u8),
}

impl ClipType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Overlay => "overlay",
            Self::Replacement => "replacement",
            Self::Unknown(_) => "unknown",
        }
    }
}

/// What a clip does at a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// A frame event, by its number ([`EVENTS`]).
    Frame(i16),
    /// A sound, by its place in [`Graph::sounds`], at a marker.
    Sound { sound: i16, marker: String },
    /// An effect, by its place in [`Graph::effects`].
    Effect(i16),
}

impl What {
    pub fn list(&self) -> EventList {
        match self {
            Self::Frame(_) => EventList::Frame,
            Self::Sound { .. } => EventList::Sound,
            Self::Effect(_) => EventList::Effect,
        }
    }

    /// `left_foot`, `event 10`, `sound 3`.
    pub fn words(&self) -> String {
        match self {
            Self::Frame(n) => usize::try_from(*n)
                .ok()
                .and_then(|n| EVENTS.get(n))
                .map_or_else(|| format!("event {n}"), |w| (*w).to_owned()),
            Self::Sound { sound, marker } if marker.is_empty() => format!("sound {sound}"),
            Self::Sound { sound, marker } => format!("sound {sound} at {marker}"),
            Self::Effect(n) => format!("effect {n}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub frame: i16,
    pub what: What,
    /// Its place in its own list.
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    pub kind: ClipType,
    pub frames: i16,
    /// The frame it repeats from.
    pub loop_from: i16,
    /// How often it is drawn beside its variants, added up along them.
    pub weight: f32,
    /// The next variant, and the first of them on every later one.
    pub next: Option<usize>,
    pub first: Option<usize>,
    /// The way the root travels, 0 for none.
    pub movement: u8,
    /// Every event, by frame.
    pub events: Vec<Event>,
}

impl Clip {
    /// The frames a transition with `link` can be taken at the end of, in
    /// order. Empty for [`LINK_NONE`], and for a point this clip lacks.
    pub fn change_frames(&self, link: u8) -> Vec<i16> {
        let Some(point) = change_point(link) else {
            return Vec::new();
        };
        let at = |e: &&Event| e.what == What::Frame(point);
        self.events.iter().filter(at).map(|e| e.frame).collect()
    }
}

/// A name and the clip it plays: an action or an overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Play {
    pub name: String,
    pub clip: ClipRef,
}

/// A weapon's marker held to one of the body's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ik {
    pub marker: String,
    pub attach_to: String,
}

/// The clips of one kind of damage, by [`DIRECTIONS`] and [`PARTS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage {
    pub name: String,
    pub hits: Vec<Vec<ClipRef>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    /// Its long name, which spells the clip's.
    pub name: String,
    pub mode: String,
    pub state: String,
    pub link: u8,
    pub index: [i8; 2],
    pub clip: ClipRef,
}

/// The ways out of a state that have a clip of their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub name: String,
    pub state: String,
    pub index: [i8; 2],
    pub to: Vec<Destination>,
}

/// A weapon type and everything it can play.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Type {
    pub name: String,
    pub actions: Vec<Play>,
    pub overlays: Vec<Play>,
    pub damage: Vec<Damage>,
    pub transitions: Vec<Transition>,
}

impl Type {
    pub fn plays(&self, overlay: bool) -> &[Play] {
        if overlay {
            &self.overlays
        } else {
            &self.actions
        }
    }

    /// Whether a state, an overlay or a way between states plays such a clip.
    pub fn has(&self, is_it: impl Fn(ClipRef) -> bool) -> bool {
        let plays = self.actions.iter().chain(&self.overlays).map(|p| p.clip);
        let ways = self.transitions.iter().flat_map(|t| &t.to).map(|d| d.clip);
        plays.chain(ways).any(is_it)
    }
}

/// How many words of `set` the clip's name starts with, `any` left out at the
/// end of the set. 0 when it starts otherwise.
fn spells(clip: &str, set: [&str; 3]) -> usize {
    let said = set.iter().rposition(|word| *word != ANY).map_or(0, |last| last + 1);
    let mut words = clip.split(':');
    let is_so = set[..said].iter().all(|word| words.next() == Some(*word));
    // What is left names the state.
    if is_so && words.next().is_some() { said } else { 0 }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Class {
    pub name: String,
    pub types: Vec<Type>,
    pub ik: Vec<Ik>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub name: String,
    pub classes: Vec<Class>,
    pub ik: Vec<Ik>,
}

/// A clip the object plays by itself: a wheel's travel by its marker, or an
/// overlay a function drives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Driven {
    pub name: String,
    pub clip: ClipRef,
    /// The marker, or the function.
    pub by: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub clips: Vec<Clip>,
    pub modes: Vec<Mode>,
    /// The other graphs it plays clips of, as tag IDs.
    pub parents: Vec<u32>,
    pub sounds: Vec<u32>,
    pub effects: Vec<u32>,
    pub suspension: Vec<Driven>,
    pub driven: Vec<Driven>,
}

/// Where a lookup ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub set: Set,
    /// The entry's field path: `modes[1].classes[0].types[2].actions[4]`.
    pub path: String,
    pub clip: ClipRef,
}

/// A place that plays a clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub path: String,
    /// `combat:rifle:br idle`.
    pub words: String,
    pub clip: ClipRef,
}

/// Something the game cannot play as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub path: String,
    pub words: String,
}

/// One entry's bytes.
struct Rec(Vec<u8>);

impl Rec {
    fn bytes<const N: usize>(&self, at: u32) -> [u8; N] {
        let at = at as usize;
        self.0
            .get(at..at + N)
            .and_then(|b| b.try_into().ok())
            .unwrap_or([0; N])
    }
    fn u32(&self, at: u32) -> u32 {
        u32::from_le_bytes(self.bytes(at))
    }
    fn i16(&self, at: u32) -> i16 {
        i16::from_le_bytes(self.bytes(at))
    }
    fn u8(&self, at: u32) -> u8 {
        self.bytes::<1>(at)[0]
    }
    fn pair_of_i8(&self, at: u32) -> [i8; 2] {
        self.bytes::<2>(at).map(|b| b as i8)
    }
    fn clip(&self, at: u32) -> ClipRef {
        ClipRef {
            graph: self.i16(at),
            clip: self.i16(at + 2),
        }
    }
}

struct Reader<'a, S: ?Sized>(&'a S);

impl<S: Source + ?Sized> Reader<'_, S> {
    /// The entries of `owner`'s list `name`, laid out as `row` says.
    fn list(
        &self,
        owner: &Rec,
        row: &'static Row,
        name: &str,
    ) -> Result<(&'static Row, Vec<Rec>), String> {
        let list = row.list(name)?;
        let (count, at) = (owner.u32(list.at), owner.u32(list.at + 4));
        if count == 0 {
            return Ok((list, Vec::new()));
        }
        let bytes = (count <= MOST)
            .then(|| self.0.read(at, count * list.size))
            .flatten()
            .filter(|b| b.len() == (count * list.size) as usize)
            .ok_or_else(|| format!("the graph's {name} list of {count} is outside the tag"))?;
        Ok((
            list,
            bytes
                .chunks_exact(list.size as usize)
                .map(|b| Rec(b.to_vec()))
                .collect(),
        ))
    }

    /// The text of the string ID at `at`; an unreadable one reads as its
    /// number, so it is seen.
    fn name(&self, rec: &Rec, at: u32) -> String {
        let id = rec.u32(at);
        self.0.text(id).unwrap_or_else(|| {
            if id == 0 {
                String::new()
            } else {
                format!("#{id:08x}")
            }
        })
    }

    fn refs(&self, owner: &Rec, row: &'static Row, name: &str) -> Result<Vec<u32>, String> {
        // A reference is its group and then its tag.
        Ok(self
            .list(owner, row, name)?
            .1
            .iter()
            .map(|r| r.u32(4))
            .collect())
    }

    fn plays(&self, owner: &Rec, row: &'static Row, name: &str) -> Result<Vec<Play>, String> {
        let (_, rows) = self.list(owner, row, name)?;
        Ok(rows
            .iter()
            .map(|r| Play {
                name: self.name(r, 0),
                clip: r.clip(4),
            })
            .collect())
    }

    fn ik(&self, owner: &Rec, row: &'static Row, name: &str) -> Result<Vec<Ik>, String> {
        let (_, rows) = self.list(owner, row, name)?;
        Ok(rows
            .iter()
            .map(|r| Ik {
                marker: self.name(r, 0),
                attach_to: self.name(r, 4),
            })
            .collect())
    }

    fn driven(
        &self,
        owner: &Rec,
        row: &'static Row,
        name: &str,
        by: u32,
    ) -> Result<Vec<Driven>, String> {
        let (_, rows) = self.list(owner, row, name)?;
        Ok(rows
            .iter()
            .map(|r| Driven {
                name: self.name(r, 0),
                clip: r.clip(4),
                by: self.name(r, by),
            })
            .collect())
    }

    fn events(&self, clip: &Rec, row: &'static Row) -> Result<Vec<Event>, String> {
        let mut out = Vec::new();
        for (index, r) in self.list(clip, row, "frame_events")?.1.iter().enumerate() {
            out.push(Event {
                frame: r.i16(2),
                what: What::Frame(r.i16(0)),
                index,
            });
        }
        for (index, r) in self.list(clip, row, "sound_events")?.1.iter().enumerate() {
            let what = What::Sound {
                sound: r.i16(0),
                marker: self.name(r, 4),
            };
            out.push(Event {
                frame: r.i16(2),
                what,
                index,
            });
        }
        for (index, r) in self.list(clip, row, "effect_events")?.1.iter().enumerate() {
            out.push(Event {
                frame: r.i16(2),
                what: What::Effect(r.i16(0)),
                index,
            });
        }
        out.sort_by_key(|e| e.frame);
        Ok(out)
    }

    fn clip(&self, r: &Rec, row: &'static Row) -> Result<Clip, String> {
        let link = |at| usize::try_from(r.i16(at)).ok();
        Ok(Clip {
            name: self.name(r, 0),
            kind: match r.u8(0x10) {
                0 => ClipType::Base,
                1 => ClipType::Overlay,
                2 => ClipType::Replacement,
                n => ClipType::Unknown(n),
            },
            movement: r.u8(0x11),
            frames: r.i16(0x14),
            weight: f32::from_bits(r.u32(0x1c)),
            loop_from: r.i16(0x2e),
            first: link(0x30),
            next: link(0x32),
            events: self.events(r, row)?,
        })
    }

    fn damage(&self, owner: &Rec, row: &'static Row) -> Result<Vec<Damage>, String> {
        let (row, rows) = self.list(owner, row, "death_and_damage")?;
        rows.iter()
            .map(|r| {
                let (sides, from) = self.list(r, row, "directions")?;
                let hits = from
                    .iter()
                    .map(|d| {
                        Ok(self
                            .list(d, sides, "regions")?
                            .1
                            .iter()
                            .map(|p| p.clip(0))
                            .collect())
                    })
                    .collect::<Result<_, String>>()?;
                Ok(Damage {
                    name: self.name(r, 0),
                    hits,
                })
            })
            .collect()
    }

    fn transitions(&self, owner: &Rec, row: &'static Row) -> Result<Vec<Transition>, String> {
        let (row, rows) = self.list(owner, row, "transitions")?;
        rows.iter()
            .map(|r| {
                let to = self.list(r, row, "destinations")?.1;
                Ok(Transition {
                    name: self.name(r, 0),
                    state: self.name(r, 4),
                    index: r.pair_of_i8(0xa),
                    to: to
                        .iter()
                        .map(|d| Destination {
                            name: self.name(d, 0),
                            mode: self.name(d, 4),
                            state: self.name(d, 8),
                            link: d.u8(0xc),
                            index: d.pair_of_i8(0xe),
                            clip: d.clip(0x10),
                        })
                        .collect(),
                })
            })
            .collect()
    }

    fn kind(&self, r: &Rec, row: &'static Row) -> Result<Type, String> {
        Ok(Type {
            name: self.name(r, 0),
            actions: self.plays(r, row, "actions")?,
            overlays: self.plays(r, row, "overlays")?,
            damage: self.damage(r, row)?,
            transitions: self.transitions(r, row)?,
        })
    }

    fn class(&self, r: &Rec, row: &'static Row) -> Result<Class, String> {
        let (types, rows) = self.list(r, row, "types")?;
        Ok(Class {
            name: self.name(r, 0),
            types: rows
                .iter()
                .map(|t| self.kind(t, types))
                .collect::<Result<_, _>>()?,
            ik: self.ik(r, row, "weapon_ik")?,
        })
    }

    fn mode(&self, r: &Rec, row: &'static Row) -> Result<Mode, String> {
        let (classes, rows) = self.list(r, row, "classes")?;
        Ok(Mode {
            name: self.name(r, 0),
            classes: rows
                .iter()
                .map(|c| self.class(c, classes))
                .collect::<Result<_, _>>()?,
            ik: self.ik(r, row, "mode_ik")?,
        })
    }
}

/// The names a graph plays its clips by, each list in order and once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub modes: Vec<String>,
    pub classes: Vec<String>,
    pub types: Vec<String>,
    pub plays: Vec<String>,
}

impl Graph {
    /// The names it plays its actions by, or its `overlay`s.
    pub fn names(&self, overlay: bool) -> Names {
        let in_order = |mut all: Vec<&str>| -> Vec<String> {
            all.retain(|name| !name.is_empty());
            all.sort_unstable();
            all.dedup();
            all.into_iter().map(str::to_owned).collect()
        };
        let classes = || self.modes.iter().flat_map(|mode| &mode.classes);
        let types = || classes().flat_map(|class| &class.types);
        let plays = types().flat_map(|kind| kind.plays(overlay));
        Names {
            modes: in_order(self.modes.iter().map(|mode| mode.name.as_str()).collect()),
            classes: in_order(classes().map(|class| class.name.as_str()).collect()),
            types: in_order(types().map(|kind| kind.name.as_str()).collect()),
            plays: in_order(plays.map(|play| play.name.as_str()).collect()),
        }
    }

    pub fn read<S: Source + ?Sized>(source: &S) -> Result<Self, String> {
        let r = Reader(source);
        let root = &schema::GRAPH;
        let head = Rec(source
            .read(source.root(), root.size)
            .ok_or("the graph's first bytes are outside the tag")?);
        let (clip, clips) = r.list(&head, root, "animations")?;
        let (mode, modes) = r.list(&head, root, "modes")?;
        Ok(Self {
            clips: clips
                .iter()
                .map(|c| r.clip(c, clip))
                .collect::<Result<_, _>>()?,
            modes: modes
                .iter()
                .map(|m| r.mode(m, mode))
                .collect::<Result<_, _>>()?,
            parents: r.refs(&head, root, "inheritance")?,
            sounds: r.refs(&head, root, "sound_references")?,
            effects: r.refs(&head, root, "effect_references")?,
            suspension: r.driven(&head, root, "vehicle_suspension", 8)?,
            driven: r.driven(&head, root, "object_overlays", 0xc)?,
        })
    }

    /// Every set with its field path, in the graph's order.
    pub fn sets(&self) -> Vec<(Set, String, &Type)> {
        let mut out = Vec::new();
        for (m, mode) in self.modes.iter().enumerate() {
            for (c, class) in mode.classes.iter().enumerate() {
                for (t, kind) in class.types.iter().enumerate() {
                    let set = Set::new(&mode.name, &class.name, &kind.name);
                    out.push((set, format!("modes[{m}].classes[{c}].types[{t}]"), kind));
                }
            }
        }
        out
    }

    /// The set named exactly `set`.
    pub fn set(&self, set: &Set) -> Option<(String, &Type)> {
        self.sets()
            .into_iter()
            .find(|(s, ..)| s == set)
            .map(|(_, path, kind)| (path, kind))
    }

    /// The entry the game plays for `state` with `set` asked for
    /// ([`Set::tried`]): an action, or an overlay.
    pub fn find(&self, set: &Set, overlay: bool, state: &str) -> Option<Found> {
        let sets = self.sets();
        find_in(&sets, set, overlay, state)
    }

    /// The name of a clip of this graph.
    pub fn clip_name(&self, clip: ClipRef) -> Option<&str> {
        self.clips.get(clip.local()?).map(|c| c.name.as_str())
    }

    /// Everything that plays a clip.
    pub fn plays(&self) -> Vec<Use> {
        let mut out = Vec::new();
        let mut add =
            |path: String, words: String, clip: ClipRef| out.push(Use { path, words, clip });
        for (set, path, kind) in self.sets() {
            for (list, plays) in [("actions", &kind.actions), ("overlays", &kind.overlays)] {
                for (i, p) in plays.iter().enumerate() {
                    add(
                        format!("{path}.{list}[{i}]"),
                        format!("{set} {}", p.name),
                        p.clip,
                    );
                }
            }
            for (i, d) in kind.damage.iter().enumerate() {
                for (s, side) in d.hits.iter().enumerate() {
                    for (p, clip) in side
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| **c != ClipRef::NONE)
                    {
                        let path =
                            format!("{path}.death_and_damage[{i}].directions[{s}].regions[{p}]");
                        add(
                            path,
                            format!(
                                "{set} {} {} {}",
                                d.name,
                                word(&DIRECTIONS, s),
                                word(&PARTS, p)
                            ),
                            *clip,
                        );
                    }
                }
            }
            for (i, t) in kind.transitions.iter().enumerate() {
                for (n, d) in t.to.iter().enumerate() {
                    let path = format!("{path}.transitions[{i}].destinations[{n}]");
                    add(
                        path,
                        format!("{set} {} to {}:{}", t.state, d.mode, d.state),
                        d.clip,
                    );
                }
            }
        }
        for (list, driven) in [
            ("vehicle_suspension", &self.suspension),
            ("object_overlays", &self.driven),
        ] {
            for (i, d) in driven.iter().enumerate() {
                add(format!("{list}[{i}]"), d.name.clone(), d.clip);
            }
        }
        out
    }

    /// Where the set to see clip `clip` in stands, as its mode, class and type:
    /// one that plays it, else the one its name spells (`combat:rifle:idle` is
    /// of combat, rifle, any). Of several the one its name says most of.
    pub fn set_of(&self, clip: usize) -> Option<[usize; 3]> {
        let own = self.clips.get(clip)?;
        let first = own.first.unwrap_or(clip);
        let is_it = |c: ClipRef| c.local().is_some_and(|c| c == clip || c == first);
        let mut best: Option<((bool, usize), [usize; 3])> = None;
        for (m, mode) in self.modes.iter().enumerate() {
            for (c, class) in mode.classes.iter().enumerate() {
                for (t, kind) in class.types.iter().enumerate() {
                    let says = spells(&own.name, [&mode.name, &class.name, &kind.name]);
                    let is_played = kind.has(is_it);
                    if !is_played && says == 0 {
                        continue;
                    }
                    let score = (is_played, says);
                    if best.is_none_or(|(had, _)| score > had) {
                        best = Some((score, [m, c, t]));
                    }
                }
            }
        }
        best.map(|(_, at)| at)
    }

    /// What plays clip `clip` of this graph, by its own number or as a
    /// variant of the clip a place names.
    pub fn uses(&self, clip: usize) -> Vec<Use> {
        let first = self.clips.get(clip).and_then(|c| c.first).unwrap_or(clip);
        self.plays()
            .into_iter()
            .filter(|u| u.clip.local().is_some_and(|c| c == clip || c == first))
            .collect()
    }

    /// The clips of this graph nothing in it plays.
    pub fn unused(&self) -> Vec<usize> {
        let played: BTreeSet<usize> = self.plays().iter().filter_map(|u| u.clip.local()).collect();
        let variant = |c: &Clip| c.first.is_some_and(|f| played.contains(&f));
        let clips = self.clips.iter().enumerate();
        clips
            .filter(|&(i, c)| !played.contains(&i) && !variant(c))
            .map(|(i, _)| i)
            .collect()
    }

    /// Clip numbers past the graph's clips, graph numbers past its parents,
    /// and events past their clip or naming no sound or effect.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        for u in self.plays() {
            let bad = match (u.clip.graph, u.clip.clip) {
                (_, -1) => None,
                (-1, c) if usize::try_from(c).is_ok_and(|c| c < self.clips.len()) => None,
                (-1, c) => Some(format!(
                    "plays clip {c}, and the graph has {}",
                    self.clips.len()
                )),
                (g, _) if usize::try_from(g).is_ok_and(|g| g < self.parents.len()) => None,
                (g, _) => Some(format!(
                    "plays from graph {g}, and it has {} others",
                    self.parents.len()
                )),
            };
            out.extend(bad.map(|why| Problem {
                path: u.path,
                words: format!("{} {why}", u.words),
            }));
        }
        let missing = |i: i16, of: &[u32]| usize::try_from(i).map_or(true, |i| i >= of.len());
        for (i, c) in self.clips.iter().enumerate() {
            for e in &c.events {
                let path = format!("animations[{i}].{}[{}]", e.what.list().field(), e.index);
                let said = format!("{}: {} at frame {}", c.name, e.what.words(), e.frame);
                if !(0..c.frames.max(1)).contains(&e.frame) {
                    out.push(Problem {
                        path,
                        words: format!("{said}, and the clip has {}", c.frames),
                    });
                } else if match &e.what {
                    What::Sound { sound, .. } => missing(*sound, &self.sounds),
                    What::Effect(n) => missing(*n, &self.effects),
                    What::Frame(_) => false,
                } {
                    out.push(Problem {
                        path,
                        words: format!("{said}, which the graph does not list"),
                    });
                }
            }
        }
        out
    }
}

/// [`Graph::find`] over sets already listed.
fn find_in(sets: &[(Set, String, &Type)], set: &Set, overlay: bool, state: &str) -> Option<Found> {
    let list = if overlay { "overlays" } else { "actions" };
    set.tried().into_iter().find_map(|t| {
        let (_, path, kind) = sets.iter().find(|(s, ..)| *s == t)?;
        let i = kind.plays(overlay).iter().position(|p| p.name == state)?;
        Some(Found {
            set: t,
            path: format!("{path}.{list}[{i}]"),
            clip: kind.plays(overlay)[i].clip,
        })
    })
}

/// `words[i]`, or the number of one past them.
fn word(words: &[&str], i: usize) -> String {
    words
        .get(i)
        .map_or_else(|| i.to_string(), |w| (*w).to_owned())
}

#[cfg(test)]
mod tests;
