//! Where things go in time.
//!
//! The game plays an effect's events one after another, so two things at
//! different times are in different events. A person drops an item at a
//! time, and here the event for that time is found or made, and the other
//! events keep the times they had.

use serde::{Deserialize, Serialize};
use tags::defs::{self, Defs, Record, StructDef, Val};

use crate::fields::{block, block_mut, float, int, pair, slot};
use crate::view::{EventView, List, events, middle};
use crate::{Refused, Result, TICK, refuse};

/// Two times closer than this are one: the game keeps times in 32 bits.
const SAME: f64 = 1e-4;

/// Where to put something.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// With an event, at its start.
    Event(usize),
    /// At a time in seconds. An event that starts within half a tick of it
    /// takes the item, and otherwise the item gets an event of its own.
    Time(f64),
}

/// What an event made for some items has to be.
#[derive(Clone, Copy, Debug)]
pub struct Need {
    pub length: [f64; 2],
    pub chance: f64,
    /// Whether the items go on for as long as the event does.
    pub runs: bool,
}

impl Need {
    /// For something that happens at once.
    pub fn moment() -> Self {
        Self {
            length: [TICK; 2],
            chance: 1.0,
            runs: false,
        }
    }
}

/// The definition of a block of the effect.
pub fn definition(path: &str) -> Result<&'static StructDef> {
    let effe = Defs::builtin().group(crate::tag::EFFE);
    let def = if path.is_empty() {
        effe
    } else {
        effe.and_then(|d| d.child(path))
    };
    def.ok_or_else(|| Refused(format!("there is no definition of an effect's `{path}`")))
}

fn put_pair(r: &mut Record, name: &str, v: [f64; 2]) -> Result<()> {
    *slot(r, name)? = Val::floats(&v.map(|v| v as f32));
    Ok(())
}

/// Moves a least and a most so that their middle is `to`, as far apart as
/// they were where neither falls below nought.
fn around(bounds: [f64; 2], to: f64) -> [f64; 2] {
    let by = to - middle(bounds);
    let [a, b] = bounds.map(|v| v + by);
    if a.min(b) >= 0.0 {
        [a, b]
    } else {
        [0.0, 2.0 * to]
    }
}

/// Sets an event's wait, length or chance.
pub fn time(
    effect: &mut Record,
    event: usize,
    wait: Option<[f64; 2]>,
    length: Option<[f64; 2]>,
    chance: Option<f64>,
) -> Result<()> {
    let e = event_mut(effect, event)?;
    for (name, v) in [("delay_bounds", wait), ("duration_bounds", length)] {
        let Some(v) = v else { continue };
        if !v.iter().all(|v| *v >= 0.0 && (*v as f32).is_finite()) {
            return refuse("a wait and a length are seconds, from 0 up");
        }
        put_pair(e, name, v)?;
    }
    if let Some(c) = chance {
        if !(0.0..=1.0).contains(&c) {
            return refuse("a chance is from 0, never, to 1, always");
        }
        *slot(e, "skip_fraction")? = Val::Float((1.0 - c) as f32);
    }
    Ok(())
}

pub fn event_mut(effect: &mut Record, event: usize) -> Result<&mut Record> {
    match block_mut(effect, "events")?.get_mut(event) {
        Some(e) => Ok(e),
        None => refuse(format!("the effect has no event {event}")),
    }
}

/// Changes an event's wait so that it starts at a time. False when the
/// events before it end after that, and then it follows straight on.
pub fn start_at(effect: &mut Record, event: usize, at: f64) -> Result<bool> {
    let all = events(effect)?;
    let Some(e) = all.get(event) else {
        return Ok(true);
    };
    if (e.start - at).abs() <= SAME {
        return Ok(true);
    }
    let wait = at - (e.start - middle(e.wait));
    time(
        effect,
        event,
        Some(around(e.wait, wait.max(0.0))),
        None,
        None,
    )?;
    Ok(wait >= -SAME)
}

/// Keeps the event the effect loops to the same one. `to` gives an event's
/// new number.
fn renumber(effect: &mut Record, to: impl Fn(i64) -> i64) -> Result<()> {
    let was = int(effect, "loop_start_event")?;
    if was >= 0 {
        *slot(effect, "loop_start_event")? = Val::Int(to(was));
    }
    Ok(())
}

/// An event with nothing in it.
pub fn insert_event(effect: &mut Record, at: usize, wait: f64, need: Need) -> Result<()> {
    let mut event = defs::default_record(definition("events")?);
    put_pair(&mut event, "delay_bounds", [wait; 2])?;
    put_pair(&mut event, "duration_bounds", need.length)?;
    *slot(&mut event, "skip_fraction")? = Val::Float((1.0 - need.chance) as f32);
    insert_record(effect, at, event)
}

pub fn insert_record(effect: &mut Record, at: usize, event: Record) -> Result<()> {
    let list = block_mut(effect, "events")?;
    if at > list.len() {
        return refuse(format!("the effect has no event {at}"));
    }
    if list.len() >= i16::MAX as usize {
        return refuse("the effect has as many events as it can");
    }
    list.insert(at, event);
    renumber(effect, |i| if i >= at as i64 { i + 1 } else { i })
}

/// Takes an event out. With `hold`, the ones after it keep their times.
pub fn remove_event(effect: &mut Record, at: usize, hold: bool) -> Result<Record> {
    let after = events(effect)?.get(at + 1).map(|e| e.start);
    let list = block_mut(effect, "events")?;
    if at >= list.len() {
        return refuse(format!("the effect has no event {at}"));
    }
    let taken = list.remove(at);
    let left = list.len() as i64;
    renumber(effect, |i| {
        let i = if i > at as i64 { i - 1 } else { i };
        if i < left { i } else { -1 }
    })?;
    if let Some(start) = after.filter(|_| hold) {
        start_at(effect, at, start)?;
    }
    Ok(taken)
}

/// Whether anything in an event goes on for as long as the event does.
fn is_running(effect: &Record, event: usize) -> Result<bool> {
    let e = &block(effect, "events")?[event];
    for list in List::ALL {
        if list.runs() && !block(e, list.field())?.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn too_long<T>(length: f64, room: f64) -> Result<T> {
    refuse(format!(
        "it goes on for {length:.2} s and the next event starts {room:.2} s after it: make it shorter, or move that event"
    ))
}

/// Readies an event for something more. One where nothing goes on yet takes
/// the length of what comes, and the later events keep their times. One
/// where something does keeps its length, which its items share.
pub fn join(effect: &mut Record, event: usize, need: Need) -> Result<usize> {
    let all = events(effect)?;
    let Some(e) = all.get(event) else {
        return refuse(format!("the effect has no event {event}"));
    };
    let length = middle(need.length);
    if !need.runs || is_running(effect, event)? {
        return Ok(event);
    }
    let next = all.get(event + 1).map(|n| n.start);
    if let Some(next) = next
        && e.start + length > next + SAME
    {
        if length > TICK + SAME {
            return too_long(length, next - e.start);
        }
        return Ok(event);
    }
    time(effect, event, None, Some(need.length), None)?;
    if let Some(next) = next {
        start_at(effect, event + 1, next)?;
    }
    Ok(event)
}

/// The event for something at `at`, found or made. The other events keep
/// their times, or it is refused with the reason.
pub fn event_at(effect: &mut Record, at: f64, mut need: Need) -> Result<usize> {
    if !(at >= 0.0 && (at as f32).is_finite()) {
        return refuse("a time is seconds from the effect's start, from 0 up");
    }
    let all = events(effect)?;
    let near = |e: &EventView| (e.start - at).abs();
    let closest = all
        .iter()
        .enumerate()
        .min_by(|a, b| near(a.1).total_cmp(&near(b.1)));
    if let Some((i, e)) = closest
        && near(e) <= TICK / 2.0 + 1e-9
    {
        return join(effect, i, need);
    }

    // The first event that is not over by then.
    let index = all
        .iter()
        .position(|e| at < e.end - SAME)
        .unwrap_or(all.len());
    let before = index.checked_sub(1).map_or(0.0, |i| all[i].end);
    let mut length = middle(need.length);
    let (index, wait) = match all.get(index) {
        // In the middle of an event: it ends here, and what is left of it
        // is time.
        Some(e) if e.start < at => {
            if is_running(effect, index)? {
                return refuse(format!(
                    "event {index} goes on until {:.2} s and the game plays one event at a time: put it at that event's start, or after its end",
                    e.end
                ));
            }
            if e.chance < 1.0 {
                return refuse(format!(
                    "event {index} only plays sometimes, so nothing can start in the middle of it"
                ));
            }
            if index + 1 == all.len() && !need.runs && e.end - at > length {
                length = e.end - at;
                need.length = [length; 2];
            }
            time(
                effect,
                index,
                None,
                Some(around(e.length, at - e.start)),
                None,
            )?;
            (index + 1, 0.0)
        }
        _ => (index, (at - before).max(0.0)),
    };
    // What came next, which stays where it was.
    let next = all.iter().find(|e| e.start > at).map(|e| e.start);
    if let Some(next) = next
        && at + length > next + SAME
    {
        if need.runs && length > TICK + SAME {
            return too_long(length, next - at);
        }
        need.length = [next - at; 2];
    }
    insert_event(effect, index, wait, need)?;
    if let Some(next) = next {
        start_at(effect, index + 1, next)?;
    }
    Ok(index)
}

/// What an event for some of another event's items has to be.
pub fn need_of(event: &Record, runs: bool) -> Result<Need> {
    Ok(Need {
        length: if runs {
            pair(event, "duration_bounds")?
        } else {
            [TICK; 2]
        },
        chance: 1.0 - f64::from(float(event, "skip_fraction")?),
        runs,
    })
}
