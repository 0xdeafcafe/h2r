//! Items out of an effect: copying, moving and pasting them.

use tags::defs::{Record, Val};

use crate::fields::{block, block_mut, int, slot};
use crate::place::{Need, Place, event_at, event_mut, join, need_of, remove_event};
use crate::view::{ItemId, List, PLACE, events, item, markers};
use crate::{Result, refuse};

/// Items copied from an effect, with their curves, their times apart and
/// the names of their markers. They paste into any effect.
#[derive(Clone, Debug)]
pub struct Clip {
    groups: Vec<Group>,
}

/// Items of one event.
#[derive(Clone, Debug)]
struct Group {
    /// Seconds after the clip's first event.
    after: f64,
    need: Need,
    items: Vec<(List, Record, Marker)>,
}

/// Where an item was.
#[derive(Clone, Debug)]
enum Marker {
    /// At a named marker, or where the effect is.
    At(Option<String>),
    /// At no marker the effect has: the number as it stood.
    Lost(i64),
}

impl Clip {
    /// How many items it has.
    pub fn len(&self) -> usize {
        self.groups.iter().map(|g| g.items.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

/// Copies items, in the order of the timeline whatever order they are
/// named in.
pub fn copy(effect: &Record, items: &[ItemId]) -> Result<Clip> {
    let mut ids = items.to_vec();
    ids.sort();
    ids.dedup();
    let names = markers(effect)?;
    let times = events(effect)?;
    let list = block(effect, "events")?;
    let mut groups: Vec<(usize, Group)> = Vec::new();
    for id in ids {
        let r = item(effect, id)?;
        let at = int(r, id.list.marker())?;
        let marker = usize::try_from(at)
            .ok()
            .and_then(|i| names.get(i))
            .map_or(Marker::Lost(at), |name| Marker::At(name.clone()));
        if groups.last().is_none_or(|g| g.0 != id.event) {
            let first = groups.first().map_or(id.event, |g| g.0);
            groups.push((
                id.event,
                Group {
                    after: times[id.event].start - times[first].start,
                    need: need_of(&list[id.event], false)?,
                    items: Vec::new(),
                },
            ));
        }
        if let Some((event, group)) = groups.last_mut() {
            if id.list.runs() {
                group.need = need_of(&list[*event], true)?;
            }
            group.items.push((id.list, r.clone(), marker));
        }
    }
    Ok(Clip {
        groups: groups.into_iter().map(|g| g.1).collect(),
    })
}

/// Puts a clip in, its first items at `place`, and says where each item
/// is.
pub fn paste(effect: &mut Record, clip: &Clip, place: Place) -> Result<Vec<ItemId>> {
    let mut out = Vec::new();
    let mut start = 0.0;
    for (i, group) in clip.groups.iter().enumerate() {
        let event = match (i, place) {
            (0, Place::Event(event)) => match events(effect)?.get(event) {
                Some(e) => {
                    start = e.start;
                    join(effect, event, group.need)?
                }
                None => return refuse(format!("the effect has no event {event}")),
            },
            (0, Place::Time(at)) => {
                start = at;
                event_at(effect, at, group.need)?
            }
            _ => event_at(effect, start + group.after, group.need)?,
        };
        for (list, record, marker) in &group.items {
            let mut r = record.clone();
            let at = match marker {
                Marker::At(name) => marker_index(effect, name.as_deref())?,
                Marker::Lost(at) => *at,
            };
            *slot(&mut r, list.marker())? = Val::Int(at);
            out.push(add(effect, event, *list, r)?);
        }
    }
    Ok(out)
}

/// Adds a record to the end of one of an event's lists.
pub fn add(effect: &mut Record, event: usize, list: List, r: Record) -> Result<ItemId> {
    let items = block_mut(event_mut(effect, event)?, list.field())?;
    items.push(r);
    Ok(ItemId {
        event,
        list,
        index: items.len() - 1,
    })
}

/// The number of a marker, which the effect gets when it has not got it.
pub fn marker_index(effect: &mut Record, name: Option<&str>) -> Result<i64> {
    let name = name.filter(|n| !n.is_empty() && *n != PLACE);
    let all = markers(effect)?;
    if let Some(i) = all.iter().position(|m| m.as_deref() == name) {
        if name.is_none() {
            // One without a name would play nothing.
            *slot(&mut block_mut(effect, "locations")?[i], "marker")? = Val::text(PLACE);
        }
        return Ok(i as i64);
    }
    if all.len() >= i16::MAX as usize {
        return refuse("the effect has as many markers as it can");
    }
    let mut r = tags::defs::default_record(crate::place::definition("locations")?);
    *slot(&mut r, "marker")? = Val::text(name.unwrap_or(PLACE));
    block_mut(effect, "locations")?.push(r);
    Ok(all.len() as i64)
}

/// Takes items out. An event left with nothing in it goes too, and the
/// events after it keep their times. `keep` is an event that stays, and
/// what comes back is its number now.
pub fn remove(effect: &mut Record, items: &[ItemId], keep: Option<usize>) -> Result<Option<usize>> {
    let mut ids = items.to_vec();
    ids.sort();
    ids.dedup();
    for id in &ids {
        item(effect, *id)?;
    }
    for id in ids.iter().rev() {
        block_mut(event_mut(effect, id.event)?, id.list.field())?.remove(id.index);
    }
    let mut keep = keep;
    let mut from: Vec<usize> = ids.iter().map(|id| id.event).collect();
    from.dedup();
    for event in from.into_iter().rev() {
        let all = events(effect)?;
        // The last event's time is the effect's own when it loops.
        let ends = event + 1 == all.len() && int(effect, "loop_start_event")? >= 0;
        if all[event].items > 0 || all.len() == 1 || ends || keep == Some(event) {
            continue;
        }
        remove_event(effect, event, true)?;
        keep = keep.map(|k| if k > event { k - 1 } else { k });
    }
    Ok(keep)
}

/// Moves items, keeping their times apart. The first go to `place`.
pub fn shift(effect: &mut Record, items: &[ItemId], place: Place) -> Result<Vec<ItemId>> {
    let clip = copy(effect, items)?;
    let place = match place {
        Place::Event(event) => {
            let keep = remove(effect, items, Some(event))?;
            Place::Event(keep.unwrap_or(event))
        }
        Place::Time(_) => {
            remove(effect, items, None)?;
            place
        }
    };
    paste(effect, &clip, place)
}
