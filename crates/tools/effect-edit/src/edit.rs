//! The edits.

use map::FourCC;
use serde::{Deserialize, Serialize};
use tags::defs::{self, Record, Target, Val};
use tags::effects::function::Function;
use tags::repo::TagKey;

use crate::clip::{add, marker_index, paste, remove, shift};
use crate::curve::{self, Shape};
use crate::drive::{CurveId, CurveName, Drive, PER_PARTICLE};
use crate::fields::{self, Plain, block_mut, inner, inner_mut, int, slot};
use crate::place::{
    Need, Place, definition, event_at, insert_event, insert_record, remove_event, start_at, time,
};
use crate::view::{ItemId, Kind, List, Reference, emitter, events, function, item, shape};
use crate::{Clip, Refused, Result, refuse};

/// One edit: what a control in the window and an agent both ask for.
/// Times are seconds. Items and events are named as they stood before it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "edit", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    /// An event with nothing in it, before the one at `before`. The later
    /// ones move back.
    AddEvent {
        before: usize,
        wait: f64,
        length: f64,
    },
    /// Takes an event out with all it holds.
    RemoveEvent {
        event: usize,
        /// The later events keep their times.
        #[serde(default)]
        hold: bool,
    },
    /// Plays an event at another place in the order.
    MoveEvent {
        event: usize,
        to: usize,
    },
    /// Changes an event. What is left out stays.
    Event {
        event: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<[f64; 2]>,
        /// 0 never to 1 always.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chance: Option<f64>,
        /// The later events keep their times where they can.
        #[serde(default)]
        hold: bool,
    },
    /// The event a looping effect goes back to.
    LoopTo {
        event: usize,
    },
    /// It plays once, also when what plays it would loop it.
    PlayOnce,
    /// A new item. One that needs a tag can be given it later.
    Add {
        kind: Kind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<Reference>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        marker: Option<String>,
        at: Place,
    },
    /// Takes items out.
    Remove {
        items: Vec<ItemId>,
    },
    /// Moves items, keeping their times apart.
    Move {
        items: Vec<ItemId>,
        to: Place,
    },
    /// The tag of an item. None takes it away.
    Reference {
        item: ItemId,
        reference: Option<Reference>,
    },
    /// The marker of the object an item is at. None is where the effect is.
    Marker {
        item: ItemId,
        marker: Option<String>,
    },
    /// One of an item's plain fields, or of its emitter's.
    Field {
        item: ItemId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emitter: Option<usize>,
        field: String,
        value: Plain,
    },
    /// One of the effect's own plain fields.
    EffectField {
        field: String,
        value: Plain,
    },
    /// The sound that lasts as long as the effect does.
    Sound {
        path: Option<String>,
    },
    AddEmitter {
        item: ItemId,
        /// A copy of this one, or a plain new one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        like: Option<usize>,
    },
    RemoveEmitter {
        item: ItemId,
        emitter: usize,
    },
    /// How an emitter's particles move on their own, by a `pmov` tag.
    Movement {
        item: ItemId,
        emitter: usize,
        path: Option<String>,
    },
    /// A curve's keys.
    Curve {
        at: CurveId,
        shape: Shape,
    },
    /// A curve in the game's own bytes.
    Function {
        at: CurveId,
        bytes: Vec<u8>,
    },
    /// What moves an emitter's curve.
    Drive {
        at: CurveId,
        by: Drive,
    },
}

impl Edit {
    /// What it does, in a few words for an undo list.
    pub fn label(&self) -> String {
        let words = match self {
            Self::AddEvent { .. } => "add an event",
            Self::RemoveEvent { .. } => "remove an event",
            Self::MoveEvent { .. } => "move an event",
            Self::Event { .. } => "change an event",
            Self::LoopTo { .. } => "change where it loops to",
            Self::PlayOnce => "play it once",
            Self::Add { kind, .. } => return format!("add {}", kind.label().to_lowercase()),
            Self::Remove { items } if items.len() == 1 => "remove an item",
            Self::Remove { items } => return format!("remove {} items", items.len()),
            Self::Move { items, .. } if items.len() == 1 => "move an item",
            Self::Move { items, .. } => return format!("move {} items", items.len()),
            Self::Reference { .. } => "change an item's tag",
            Self::Marker { .. } => "change an item's marker",
            Self::Field { field, .. } | Self::EffectField { field, .. } => {
                return format!("set {}", field.replace('_', " "));
            }
            Self::Sound { .. } => "change the looping sound",
            Self::AddEmitter { .. } => "add an emitter",
            Self::RemoveEmitter { .. } => "remove an emitter",
            Self::Movement { .. } => "change how particles move",
            Self::Curve { at, .. } | Self::Function { at, .. } => {
                return format!("change the curve {}", at.curve.label().to_lowercase());
            }
            Self::Drive { at, .. } => {
                return format!("change what moves {}", at.curve.label().to_lowercase());
            }
        };
        words.to_owned()
    }
}

/// Makes an edit, and says where the items it was about are now.
pub(crate) fn apply(effect: &mut Record, edit: &Edit) -> Result<Vec<ItemId>> {
    match edit {
        Edit::AddEvent {
            before,
            wait,
            length,
        } => {
            insert_event(effect, *before, 0.0, Need::moment())?;
            time(effect, *before, Some([*wait; 2]), Some([*length; 2]), None)?;
        }
        Edit::RemoveEvent { event, hold } => {
            remove_event(effect, *event, *hold)?;
        }
        Edit::MoveEvent { event, to } => move_event(effect, *event, *to)?,
        Edit::Event {
            event,
            wait,
            length,
            chance,
            hold,
        } => {
            let next = events(effect)?.get(event + 1).map(|e| e.start);
            time(effect, *event, *wait, *length, *chance)?;
            if let Some(next) = next.filter(|_| *hold) {
                start_at(effect, event + 1, next)?;
            }
        }
        Edit::LoopTo { event } => {
            if *event >= events(effect)?.len() {
                return refuse(format!("the effect has no event {event}"));
            }
            *slot(effect, "loop_start_event")? = Val::Int(*event as i64);
        }
        Edit::PlayOnce => *slot(effect, "loop_start_event")? = Val::Int(-1),
        Edit::Add {
            kind,
            reference,
            marker,
            at,
        } => return add_item(effect, *kind, reference.as_ref(), marker.as_deref(), *at),
        Edit::Remove { items } => {
            remove(effect, items, None)?;
        }
        Edit::Move { items, to } => return shift(effect, items, *to),
        Edit::Reference {
            item: id,
            reference,
        } => {
            let kind = Kind::of(id.list, item(effect, *id)?)?;
            refer(item_mut(effect, *id)?, id.list, kind, reference.as_ref())?;
            return Ok(vec![*id]);
        }
        Edit::Marker { item: id, marker } => {
            item(effect, *id)?;
            let at = marker_index(effect, marker.as_deref())?;
            *slot(item_mut(effect, *id)?, id.list.marker())? = Val::Int(at);
            return Ok(vec![*id]);
        }
        Edit::Field {
            item: id,
            emitter,
            field,
            value,
        } => {
            match emitter {
                Some(i) => fields::set_emitter(emitter_mut(effect, *id, *i)?, field, value)?,
                None => fields::set_item(id.list, item_mut(effect, *id)?, field, value)?,
            }
            return Ok(vec![*id]);
        }
        Edit::EffectField { field, value } => fields::set_effect(effect, field, value)?,
        Edit::Sound { path } => {
            let at = int(effect, "location_index")?;
            *slot(effect, "looping_sound")? = named(FourCC(*b"lsnd"), path.as_deref());
            if path.is_some() && at < 0 {
                let at = marker_index(effect, None)?;
                *slot(effect, "location_index")? = Val::Int(at);
            }
        }
        Edit::AddEmitter { item: id, like } => {
            let new = match like {
                Some(i) => emitter(effect, *id, *i)?.clone(),
                None => blank_emitter()?,
            };
            emitters(effect, *id)?.push(new);
            return Ok(vec![*id]);
        }
        Edit::RemoveEmitter { item: id, emitter } => {
            let list = emitters(effect, *id)?;
            if *emitter >= list.len() {
                return refuse(format!("{id} has no emitter {emitter}"));
            }
            list.remove(*emitter);
            return Ok(vec![*id]);
        }
        Edit::Movement {
            item: id,
            emitter,
            path,
        } => {
            let e = emitter_mut(effect, *id, *emitter)?;
            *slot(e, "movement")? = named(FourCC(*b"pmov"), path.as_deref());
            return Ok(vec![*id]);
        }
        Edit::Curve { at, shape } => {
            let owner = owner_mut(effect, *at)?;
            set_shape(owner, at.curve, shape)?;
            return Ok(vec![at.item]);
        }
        Edit::Function { at, bytes } => {
            Function::parse(bytes)
                .map_err(|e| Refused(format!("those bytes are not a curve: {e}")))?;
            let owner = owner_mut(effect, *at)?;
            set_bytes(owner, at.curve, bytes.clone())?;
            return Ok(vec![at.item]);
        }
        Edit::Drive { at, by } => {
            let owner = owner_mut(effect, *at)?;
            if at.curve.is_beam() {
                return refuse("a beam's curve runs along the beam, and nothing else moves it");
            }
            by.write(inner_mut(owner, at.curve.field())?)?;
            feed(owner, at.curve)?;
            return Ok(vec![at.item]);
        }
    }
    Ok(Vec::new())
}

/// Pastes a clip.
pub(crate) fn apply_clip(effect: &mut Record, clip: &Clip, at: Place) -> Result<Vec<ItemId>> {
    if clip.is_empty() {
        return refuse("there is nothing to paste");
    }
    paste(effect, clip, at)
}

fn move_event(effect: &mut Record, event: usize, to: usize) -> Result<()> {
    let count = events(effect)?.len();
    if event >= count || to >= count {
        return refuse(format!("the effect has events 0 to {}", count.max(1) - 1));
    }
    let loops = int(effect, "loop_start_event")?;
    let taken = remove_event(effect, event, false)?;
    insert_record(effect, to, taken)?;
    // The loop follows the event it went to.
    let (from, to) = (event as i64, to as i64);
    let now = match loops {
        i if i == from => to,
        i if i > from && i <= to => i - 1,
        i if i < from && i >= to && i >= 0 => i + 1,
        i => i,
    };
    *slot(effect, "loop_start_event")? = Val::Int(now);
    Ok(())
}

/// A reference to a tag of `group`, or to none of it.
fn named(group: FourCC, path: Option<&str>) -> Val {
    Val::Ref {
        group: group.as_u32(),
        target: match path.filter(|p| !p.is_empty()) {
            Some(p) => Target::Key(TagKey::new(group, p)),
            None => Target::Null,
        },
    }
}

/// Gives an item its tag. A part's tag also says what kind of part it is.
fn refer(r: &mut Record, list: List, kind: Kind, to: Option<&Reference>) -> Result<()> {
    let Some(field) = list.reference() else {
        return refuse("a push has no tag");
    };
    let Some(to) = to else {
        // The kind stays, so the item still says what it wants.
        if let Some(Val::Ref { target, .. }) = r.get_mut(field) {
            *target = Target::Null;
        }
        return Ok(());
    };
    let group: FourCC = to
        .group
        .parse()
        .map_err(|e| Refused(format!("`{}` is not a tag's group: {e}", to.group)))?;
    let kind = if list == List::Parts && !kind.accepts(group) {
        PARTS.into_iter().find(|k| k.accepts(group))
    } else {
        Some(kind).filter(|k| k.accepts(group))
    };
    let Some(kind) = kind else {
        return refuse(format!("an effect can't have a `{}` tag there", to.group));
    };
    if let Some(word) = kind.part_group() {
        *slot(r, "type_group")? = Val::Int(i64::from(word.as_u32()));
    }
    *slot(r, field)? = named(group, Some(&to.path));
    Ok(())
}

/// The kinds a part can turn into when it is given another tag.
const PARTS: [Kind; 8] = [
    Kind::Sound,
    Kind::Light,
    Kind::Flare,
    Kind::Decal,
    Kind::Object,
    Kind::Damage,
    Kind::LightVolume,
    Kind::Trail,
];

fn add_item(
    effect: &mut Record,
    kind: Kind,
    reference: Option<&Reference>,
    marker: Option<&str>,
    at: Place,
) -> Result<Vec<ItemId>> {
    let list = kind.list();
    let mut r = blank(kind)?;
    if reference.is_some() {
        refer(&mut r, list, kind, reference)?;
    }
    // A new item takes the length of the event it lands in.
    let event = match at {
        Place::Event(event) => event,
        Place::Time(t) => event_at(effect, t, Need::moment())?,
    };
    let at = marker_index(effect, marker)?;
    *slot(&mut r, list.marker())? = Val::Int(at);
    Ok(vec![add(effect, event, list, r)?])
}

/// A new item with nothing chosen, that would show once its tag is.
pub(crate) fn blank(kind: Kind) -> Result<Record> {
    let list = kind.list();
    let mut r = defs::default_record(definition(&format!("events.{}", list.field()))?);
    match list {
        List::Parts => {
            let Some(group) = kind.part_group() else {
                return refuse("choose what kind of part to add");
            };
            *slot(&mut r, "type_group")? = Val::Int(i64::from(group.as_u32()));
            // Which object is not known yet, and `obje` itself has no tags.
            *slot(&mut r, "reference")? = named(group, None);
            *slot(&mut r, "radius_modifier_bounds")? = Val::floats(&[1.0, 1.0]);
        }
        List::Beams => {
            *slot(&mut r, "shader")? = named(FourCC(*b"shad"), None);
            for name in CurveName::BEAM {
                let shape = match name {
                    CurveName::BeamColour => Shape::colour([1.0; 4]),
                    CurveName::BeamYaw | CurveName::BeamPitch => Shape::number(0.0),
                    CurveName::BeamWidth => Shape::number(0.1),
                    _ => Shape::number(1.0),
                };
                *slot(&mut r, name.field())? = Val::Data(bytes_of(&shape, name)?);
            }
        }
        List::Pushes => {
            *slot(&mut r, "acceleration")? = Val::Float(1.0);
            *slot(&mut r, "outer_cone_angle")? = Val::Float(180.0);
        }
        List::Particles => {
            *slot(&mut r, "particle")? = named(FourCC(*b"prt3"), None);
            // Seen from any distance.
            *slot(&mut r, "fade")? = Val::floats(&[0.0, 0.0, 1.0]);
            *slot(&mut r, "lod")? = Val::floats(&[99999.0, 10.0, 0.1]);
            *slot(&mut r, "emitters")? = Val::Block(vec![blank_emitter()?]);
        }
    }
    Ok(r)
}

/// An emitter that makes one still, white particle a tick for a second.
fn blank_emitter() -> Result<Record> {
    let def = definition("events.particle_systems.emitters")?;
    let mut e = defs::default_record(def);
    *slot(&mut e, "movement")? = named(FourCC(*b"pmov"), None);
    for name in CurveName::EMITTER {
        let shape = match name {
            CurveName::Tint => Shape::colour([1.0; 4]),
            CurveName::SpawnRate | CurveName::Lifespan | CurveName::Alpha => Shape::number(1.0),
            CurveName::Size => Shape::number(0.1),
            _ => Shape::number(0.0),
        };
        let bytes = bytes_of(&shape, name)?;
        let property = inner_mut(&mut e, name.field())?;
        *slot(property, "modifier_input")? = Val::Int(-1);
        *slot(property, "function")? = Val::Data(bytes);
        feed(&mut e, name)?;
    }
    Ok(e)
}

/// The bytes of a curve made from nothing.
fn bytes_of(shape: &Shape, name: CurveName) -> Result<Vec<u8>> {
    let blank = Function::parse(&[0; tags::effects::function::HEADER_LEN])
        .map_err(|e| Refused(e.to_string()))?;
    Ok(curve::write(shape, &blank, name.carries())?
        .function
        .to_bytes())
}

fn item_mut(effect: &mut Record, id: ItemId) -> Result<&mut Record> {
    item(effect, id)?;
    let event = crate::place::event_mut(effect, id.event)?;
    Ok(&mut block_mut(event, id.list.field())?[id.index])
}

fn emitters(effect: &mut Record, id: ItemId) -> Result<&mut Vec<Record>> {
    if id.list != List::Particles {
        return refuse(format!("{id} has no emitters"));
    }
    block_mut(item_mut(effect, id)?, "emitters")
}

fn emitter_mut(effect: &mut Record, id: ItemId, index: usize) -> Result<&mut Record> {
    emitter(effect, id, index)?;
    Ok(&mut emitters(effect, id)?[index])
}

/// The record a curve is kept in.
fn owner_mut(effect: &mut Record, at: CurveId) -> Result<&mut Record> {
    at.check()?;
    match at.emitter {
        Some(i) => emitter_mut(effect, at.item, i),
        None => item_mut(effect, at.item),
    }
}

/// Gives a curve new keys.
pub(crate) fn set_shape(owner: &mut Record, name: CurveName, to: &Shape) -> Result<()> {
    let was = function(owner, name)?;
    let written = curve::write(to, &was, name.carries())?;
    set_bytes(owner, name, written.function.to_bytes())
}

pub(crate) fn set_drive(owner: &mut Record, name: CurveName, by: Drive) -> Result<()> {
    by.write(inner_mut(owner, name.field())?)?;
    feed(owner, name)
}

fn set_bytes(owner: &mut Record, name: CurveName, bytes: Vec<u8>) -> Result<()> {
    if name.is_beam() {
        *slot(owner, name.field())? = Val::Data(bytes);
        return Ok(());
    }
    *slot(inner_mut(owner, name.field())?, "function")? = Val::Data(bytes);
    feed(owner, name)
}

/// Has the game work out what a curve reads. An emitter names the inputs
/// it needs, and the curves it works out once for all of its particles: a
/// curve that reads a particle's own value is not one of those.
fn feed(emitter: &mut Record, name: CurveName) -> Result<()> {
    let (_, shape) = shape(emitter, name)?;
    let mask = Drive::read(inner(emitter, name.field())?)?.mask(&shape);
    let inputs = int(emitter, "input_mask")?;
    *slot(emitter, "input_mask")? = Val::Int(inputs | i64::from(mask));
    if mask & PER_PARTICLE != 0 {
        let once = int(emitter, "property_evaluation_mask")?;
        *slot(emitter, "property_evaluation_mask")? = Val::Int(once & !i64::from(name.once_bit()));
    }
    Ok(())
}
