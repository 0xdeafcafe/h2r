//! The effect as a person reads it: items on a line of time.

use std::fmt;

use map::FourCC;
use serde::{Deserialize, Serialize};
use tags::defs::{Record, Val};
use tags::effects::function::Function;
use tags::object::is_object_group;

use crate::curve::{self, Shape};
use crate::drive::{CurveId, CurveName, Drive, PER_PARTICLE};
use crate::fields::{self, Field, block, float, inner, int, leaf, pair, text};
use crate::{Refused, Result, TICK, refuse};

/// Which of an event's lists an item is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum List {
    /// Sounds, lights, decals, objects and damage.
    Parts,
    Beams,
    /// Pushes on whatever loose things are near.
    Pushes,
    /// Particle systems.
    Particles,
}

impl List {
    pub const ALL: [Self; 4] = [Self::Parts, Self::Beams, Self::Pushes, Self::Particles];

    /// Its block in the tag's definition.
    pub(crate) fn field(self) -> &'static str {
        match self {
            Self::Parts => "parts",
            Self::Beams => "beams",
            Self::Pushes => "accelerations",
            Self::Particles => "particle_systems",
        }
    }

    /// The field an item keeps its marker's number in.
    pub(crate) fn marker(self) -> &'static str {
        match self {
            Self::Beams => "location_index",
            _ => "location",
        }
    }

    /// The field an item names its tag in. A push has none.
    pub(crate) fn reference(self) -> Option<&'static str> {
        match self {
            Self::Parts => Some("reference"),
            Self::Beams => Some("shader"),
            Self::Pushes => None,
            Self::Particles => Some("particle"),
        }
    }

    /// Whether its items go on for as long as their event does. A part
    /// happens as the event starts, and then its own tag says how long it
    /// lasts.
    pub(crate) fn runs(self) -> bool {
        self != Self::Parts
    }
}

/// An item: its event, its list and its place there. Adding, moving and
/// removing change the places of others, so ask for the timeline again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemId {
    pub event: usize,
    pub list: List,
    pub index: usize,
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.list {
            List::Parts => "part",
            List::Beams => "beam",
            List::Pushes => "push",
            List::Particles => "particle system",
        };
        write!(f, "{what} {} of event {}", self.index, self.event)
    }
}

/// What an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Particles,
    Sound,
    Light,
    Flare,
    Decal,
    Object,
    Damage,
    LightVolume,
    Trail,
    Beam,
    Push,
    /// A part of a group the game does not make here.
    Other,
}

/// The group word of a part that makes any object.
const OBJE: FourCC = FourCC(*b"obje");

const PART_KINDS: [(Kind, FourCC); 8] = [
    (Kind::Sound, FourCC(*b"snd!")),
    (Kind::Light, FourCC(*b"ligh")),
    (Kind::Flare, FourCC(*b"lens")),
    (Kind::Decal, FourCC(*b"deca")),
    (Kind::Object, OBJE),
    (Kind::Damage, FourCC(*b"jpt!")),
    (Kind::LightVolume, FourCC(*b"MGS2")),
    (Kind::Trail, FourCC(*b"tdtl")),
];

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Particles => "Particles",
            Self::Sound => "Sound",
            Self::Light => "Light",
            Self::Flare => "Lens flare",
            Self::Decal => "Decal",
            Self::Object => "Object",
            Self::Damage => "Damage",
            Self::LightVolume => "Light volume",
            Self::Trail => "Trail",
            Self::Beam => "Beam",
            Self::Push => "Push",
            Self::Other => "Other",
        }
    }

    pub(crate) fn list(self) -> List {
        match self {
            Self::Particles => List::Particles,
            Self::Beam => List::Beams,
            Self::Push => List::Pushes,
            _ => List::Parts,
        }
    }

    /// The group word a part of this kind has.
    pub(crate) fn part_group(self) -> Option<FourCC> {
        PART_KINDS.iter().find(|k| k.0 == self).map(|k| k.1)
    }

    /// The groups of the tags it takes, for a picker. An object takes any
    /// group of object.
    pub fn takes(self) -> Vec<String> {
        match self {
            Self::Particles => vec!["prt3".into(), "PRTM".into()],
            Self::Beam => vec!["shad".into()],
            _ => self
                .part_group()
                .map(|g| g.to_string())
                .into_iter()
                .collect(),
        }
    }

    pub(crate) fn accepts(self, group: FourCC) -> bool {
        match self {
            Self::Object => is_object_group(group),
            _ => self.takes().contains(&group.to_string()),
        }
    }

    pub(crate) fn of(list: List, r: &Record) -> Result<Self> {
        Ok(match list {
            List::Beams => Self::Beam,
            List::Pushes => Self::Push,
            List::Particles => Self::Particles,
            List::Parts => {
                let word = int(r, "type_group")?;
                PART_KINDS
                    .iter()
                    .find(|k| i64::from(k.1.as_u32()) == word)
                    .map_or(Self::Other, |k| k.0)
            }
        })
    }
}

/// A tag by group and path.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    /// Four letters: `prt3`.
    pub group: String,
    pub path: String,
}

/// An event: a stretch of time that starts when the one before it ends.
/// Times are in seconds. Each effect draws its own between a least and a
/// most, and the timeline is drawn at the middle.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EventView {
    /// The wait before it starts.
    pub wait: [f64; 2],
    pub length: [f64; 2],
    /// When it starts and ends at the middle of every wait and length.
    pub start: f64,
    pub end: f64,
    /// How often it plays, 0 to 1.
    pub chance: f64,
    pub items: usize,
}

/// A thing on the timeline.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    pub id: ItemId,
    pub kind: Kind,
    /// What a person calls it: its tag's last name, or its kind.
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<Reference>,
    /// The marker of the object it is at. None is where the effect is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marker: Option<String>,
    pub start: f64,
    /// How long it goes on. None when only its tag knows and the owner did
    /// not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    /// How long the last of it stays after that: a particle's lifespan.
    pub after: f64,
    pub emitters: usize,
    /// The row it is drawn on. The items of a row are of one kind and none
    /// covers another, and the rows of a kind are together.
    pub row: usize,
}

/// The effect laid out in time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Timeline {
    pub events: Vec<EventView>,
    pub items: Vec<Item>,
    /// When the last of it is gone, in seconds.
    pub length: f64,
    /// The event it goes back to when whatever plays it loops it.
    pub loops_to: usize,
    /// Whether it goes back at all.
    pub loops: bool,
    /// The markers it plays at. None is where the effect is.
    pub markers: Vec<Option<String>>,
    /// The sound that lasts as long as the effect does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<Reference>,
}

/// A curve with what moves it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CurveView {
    pub id: CurveId,
    pub label: &'static str,
    /// None for a beam's, which run along the beam.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive: Option<Drive>,
    pub shape: Shape,
    /// How far this shape is from the game's curve at most, in the value's own
    /// unit: next to nothing, but for formulas that keys only come close to.
    pub off: f64,
    /// Whether each particle has its own value.
    pub each: bool,
}

/// One source of a particle system's particles.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EmitterView {
    /// How its particles move on their own: gravity, drag, wind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub movement: Option<String>,
    pub fields: Vec<Field>,
    pub curves: Vec<CurveView>,
}

/// Something that keeps the effect, or a piece of it, from playing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Note {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    pub what: String,
}

/// The middle of a least and a most.
pub(crate) fn middle([a, b]: [f64; 2]) -> f64 {
    let m = (a + b) / 2.0;
    if m > 0.0 { m } else { 0.0 }
}

/// The events of an effect, in time.
pub(crate) fn events(effect: &Record) -> Result<Vec<EventView>> {
    let mut end = 0.0;
    block(effect, "events")?
        .iter()
        .map(|e| {
            let (wait, length) = (pair(e, "delay_bounds")?, pair(e, "duration_bounds")?);
            let start = end + middle(wait);
            end = start + middle(length);
            let mut items = 0;
            for list in List::ALL {
                items += block(e, list.field())?.len();
            }
            Ok(EventView {
                wait,
                length,
                start,
                end,
                chance: 1.0 - f64::from(float(e, "skip_fraction")?).clamp(0.0, 1.0),
                items,
            })
        })
        .collect()
}

/// The game's name for where an effect is. Every effect has it, whether an
/// impact, an object or a detonation starts it. The game finds no place for
/// a location without a name, and plays nothing there.
pub(crate) const PLACE: &str = "up";

/// The markers' names. None is where the effect is.
pub(crate) fn markers(effect: &Record) -> Result<Vec<Option<String>>> {
    Ok(block(effect, "locations")?
        .iter()
        .map(|l| text(l.get("marker")).filter(|name| name != PLACE))
        .collect())
}

/// An item's record.
pub(crate) fn item(effect: &Record, id: ItemId) -> Result<&Record> {
    let missing = || Refused(format!("the effect has no {id}"));
    let event = block(effect, "events")?.get(id.event).ok_or_else(missing)?;
    block(event, id.list.field())?
        .get(id.index)
        .ok_or_else(missing)
}

pub(crate) fn emitter(effect: &Record, id: ItemId, index: usize) -> Result<&Record> {
    if id.list != List::Particles {
        return refuse(format!("{id} has no emitters"));
    }
    match block(item(effect, id)?, "emitters")?.get(index) {
        Some(e) => Ok(e),
        None => refuse(format!("{id} has no emitter {index}")),
    }
}

/// A named tag, or none.
pub(crate) fn reference(v: Option<&Val>) -> Option<Reference> {
    match v {
        Some(Val::Ref { group, target }) => Some(Reference {
            group: FourCC::from_u32(*group).to_string(),
            path: fields::path(target)?,
        }),
        _ => None,
    }
}

/// The timeline. `lasts` says how long a tag an item names goes on by
/// itself: a sound's length, a light's or a decal's life.
pub(crate) fn timeline(
    effect: &Record,
    lasts: &dyn Fn(&Reference) -> Option<f64>,
) -> Result<Timeline> {
    let events = events(effect)?;
    let markers = markers(effect)?;
    let mut items = Vec::new();
    for (e, (record, event)) in block(effect, "events")?.iter().zip(&events).enumerate() {
        for list in List::ALL {
            for (index, r) in block(record, list.field())?.iter().enumerate() {
                let kind = Kind::of(list, r)?;
                let named = list.reference().and_then(|f| reference(r.get(f)));
                let emitters = match list {
                    List::Particles => block(r, "emitters")?,
                    _ => &[],
                };
                let mut after = 0.0_f64;
                for emitter in emitters {
                    let life = shape(emitter, CurveName::Lifespan).ok();
                    after = after.max(life.and_then(|l| l.1.most()).unwrap_or(0.0));
                }
                items.push(Item {
                    id: ItemId {
                        event: e,
                        list,
                        index,
                    },
                    kind,
                    name: named
                        .as_ref()
                        .map_or(kind.label(), |n| leaf(&n.path))
                        .to_owned(),
                    marker: usize::try_from(int(r, list.marker())?)
                        .ok()
                        .and_then(|i| markers.get(i).cloned().flatten()),
                    start: event.start,
                    length: if list.runs() {
                        Some(event.end - event.start)
                    } else {
                        named.as_ref().and_then(lasts)
                    },
                    after,
                    emitters: emitters.len(),
                    row: 0,
                    reference: named,
                });
            }
        }
    }
    rows(&mut items);
    let last = |i: &Item| i.start + i.length.unwrap_or(0.0) + i.after;
    let length = items
        .iter()
        .map(last)
        .fold(events.last().map_or(0.0, |e| e.end), f64::max);
    Ok(Timeline {
        length,
        loops_to: usize::try_from(int(effect, "loop_start_event")?).unwrap_or(0),
        loops: int(effect, "loop_start_event")? >= 0,
        sound: reference(effect.get("looping_sound")),
        events,
        items,
        markers,
    })
}

/// Gives each item the first row of its kind with nothing there. Items come
/// in the order they start.
fn rows(items: &mut [Item]) {
    // Each row's kind, and when the last on it is gone.
    let mut rows: Vec<(Kind, f64)> = Vec::new();
    for item in items.iter_mut() {
        let lasts = item.length.unwrap_or(0.0) + item.after;
        let end = item.start + lasts.max(TICK);
        let free = |r: &(Kind, f64)| r.0 == item.kind && r.1 <= item.start + TICK / 100.0;
        item.row = match rows.iter().position(free) {
            Some(row) => {
                rows[row].1 = end;
                row
            }
            None => {
                rows.push((item.kind, end));
                rows.len() - 1
            }
        };
    }
    let first = |row: usize| rows.iter().position(|r| r.0 == rows[row].0);
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|row| (first(*row), *row));
    for item in items {
        item.row = order.iter().position(|r| *r == item.row).unwrap_or(0);
    }
}

/// A curve's bytes, read. `owner` is the emitter's or the beam's record.
pub(crate) fn function(owner: &Record, name: CurveName) -> Result<Function> {
    let holder = if name.is_beam() {
        owner.get(name.field())
    } else {
        inner(owner, name.field())?.get("function")
    };
    match holder {
        Some(Val::Data(bytes)) => Function::parse(bytes)
            .map_err(|e| Refused(format!("the curve `{}` does not read: {e}", name.field()))),
        _ => refuse(format!("the curve `{}` has no bytes", name.field())),
    }
}

/// A curve and its keys.
pub(crate) fn shape(owner: &Record, name: CurveName) -> Result<(Function, Shape)> {
    let f = function(owner, name)?;
    let shape = curve::read(&f, name.carries());
    Ok((f, shape))
}

pub(crate) fn curve_view(owner: &Record, id: CurveId) -> Result<CurveView> {
    let (f, shape) = shape(owner, id.curve)?;
    let drive = if id.curve.is_beam() {
        None
    } else {
        Some(Drive::read(inner(owner, id.curve.field())?)?)
    };
    let mask = drive.map_or(0, |d| d.mask(&shape));
    let once = match id.curve.once_bit() {
        0 => false,
        bit => int(owner, "property_evaluation_mask")? & i64::from(bit) != 0,
    };
    Ok(CurveView {
        id,
        label: id.curve.label(),
        drive,
        off: curve::distance(&shape, &f),
        shape,
        each: mask & PER_PARTICLE != 0 && !once,
    })
}

pub(crate) fn emitter_view(effect: &Record, item: ItemId, index: usize) -> Result<EmitterView> {
    let r = emitter(effect, item, index)?;
    Ok(EmitterView {
        movement: reference(r.get("movement")).map(|m| m.path),
        fields: fields::of_emitter(r),
        curves: CurveName::EMITTER
            .into_iter()
            .map(|curve| {
                curve_view(
                    r,
                    CurveId {
                        item,
                        emitter: Some(index),
                        curve,
                    },
                )
            })
            .collect::<Result<_>>()?,
    })
}

/// What keeps the effect, or a piece of it, from playing.
pub(crate) fn notes(effect: &Record) -> Result<Vec<Note>> {
    let line = timeline(effect, &|_| None)?;
    let mut out = Vec::new();
    let mut say = |item: Option<ItemId>, what: String| out.push(Note { item, what });
    if line.items.is_empty() {
        say(None, "there is nothing in this effect yet".into());
    }
    if line.loops_to >= line.events.len().max(1) {
        say(
            None,
            format!("it loops to event {}, which is not there", line.loops_to),
        );
    }
    for (i, e) in line.events.iter().enumerate() {
        if e.chance <= 0.0 {
            say(None, format!("event {i} never plays: its chance is 0"));
        }
    }
    for item in &line.items {
        let r = self::item(effect, item.id)?;
        let kind = item.kind.label().to_lowercase();
        if item.kind == Kind::Other {
            say(Some(item.id), "the game makes nothing of this part".into());
        } else if item.reference.is_none() && item.id.list.reference().is_some() {
            let what = if item.kind == Kind::Particles {
                "no particle is chosen".into()
            } else {
                format!("no {kind} is chosen")
            };
            say(Some(item.id), what);
        }
        let at = int(r, item.id.list.marker())?;
        if item.id.list == List::Parts && !(0..line.markers.len() as i64).contains(&at) {
            say(
                Some(item.id),
                "it is at a marker the effect does not have, so the game skips it".into(),
            );
        }
        if item.id.list == List::Particles {
            if item.emitters == 0 {
                say(Some(item.id), "it has no emitters".into());
            } else if item.length == Some(0.0) {
                say(
                    Some(item.id),
                    "its event lasts no time, so it gives off nothing".into(),
                );
            }
        }
    }
    Ok(out)
}
