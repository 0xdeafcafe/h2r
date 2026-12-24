//! Task-specific squad areas (docs/games/h1-runtime/ai-control.md, "Task-specific squad areas"): the rules
//! that pick an actor's area list from a scenario order's optional per-task lists, written once for both
//! paths that walk an actor's areas: the native walk (`props::third`: `261ec0`'s walk and `262590`) and the
//! guest hooks for guest callers (`crates/extensions/game-core/src/order_areas.rs`, through
//! `sim_bridge::sim_ai_host::order_areas`). The descriptor's format is `tags::order_areas`
//! (`sim_tags::order_areas`).
//!
//! The rules read through [`Read`]: guest memory for the scenario, and the actor and squad from whichever
//! copy is current (the AI's records natively, guest memory in a hook). An unmarked order is refused before
//! the actor is read.

pub use sim_tags::order_areas::{DESCRIPTOR, FIRST, GUARD, MARKER, PURSUIT, SEARCH, alternate};

/// No datum, no script, no squad.
pub const NONE: u32 = u32::MAX;

/// The task an active behaviour (its index in the table at `0x0046f0c8`) asks areas for. Pursuit is itself a
/// child of search, so the leaf behaviour decides.
pub fn task(behavior: u16) -> Option<u16> {
    match behavior {
        5 => Some(GUARD),
        27 | 28 | 34..=36 | 39 | 40 => Some(SEARCH),
        37 | 38 => Some(PURSUIT),
        _ => None,
    }
}

/// The scenario fields the rules read, by offset in the scenario, an order or an area. A block is a count
/// word and then the address of its rows.
pub mod scenario {
    /// The orders (scenario squads) block: rows of [`ORDER_BYTES`].
    pub const ORDERS: u32 = 0x240;
    pub const ORDER_BYTES: u32 = 0x7c;
    /// The order's flags byte; [`LINKED`] hands the walk to another order (`+0x4e`).
    pub const ORDER_FLAGS: u32 = 0x24;
    pub const LINKED: u8 = 0x20;
    /// The order's primary area references: rows of [`REFERENCE_BYTES`], a kind word at `+0`, the zone at
    /// `+4` and the area at `+6`.
    pub const PRIMARY: u32 = 0x54;
    pub const REFERENCE_BYTES: u32 = 8;
    /// The zones (firing sets) block: rows of [`ZONE_BYTES`], each with its areas block at [`ZONE_AREAS`] of
    /// rows of [`AREA_BYTES`].
    pub const ZONES: u32 = 0x168;
    pub const ZONE_BYTES: u32 = 0x38;
    pub const ZONE_AREAS: u32 = 0x30;
    pub const AREA_BYTES: u32 = 0x88;
    /// The area's flags (bit 0 must equal whether the actor has a target reference, `+0x26c`, as `262180` and
    /// `262590` match it; nothing more of it is known) and its contiguous firing positions, a signed first and
    /// count (`262640`).
    pub const AREA_FLAGS: u32 = 0x20;
    pub const AREA_FIRST: u32 = 0x38;
    pub const AREA_COUNT: u32 = 0x3a;
}

/// Where the rules read: guest memory, or one record's bytes. `None` is a fault; the caller then keeps the
/// retail path.
pub trait Read {
    fn read(&mut self, at: u32, out: &mut [u8]) -> Option<()>;

    fn u8(&mut self, at: u32) -> Option<u8> {
        let mut b = [0; 1];
        self.read(at, &mut b)?;
        Some(b[0])
    }

    fn u16(&mut self, at: u32) -> Option<u16> {
        let mut b = [0; 2];
        self.read(at, &mut b)?;
        Some(u16::from_le_bytes(b))
    }

    fn i16(&mut self, at: u32) -> Option<i16> {
        let mut b = [0; 2];
        self.read(at, &mut b)?;
        Some(i16::from_le_bytes(b))
    }

    fn u32(&mut self, at: u32) -> Option<u32> {
        let mut b = [0; 4];
        self.read(at, &mut b)?;
        Some(u32::from_le_bytes(b))
    }
}

/// One record's bytes, read at its offsets (the AI's copy of an actor or a squad, retail layout).
pub struct Bytes<'a>(pub &'a [u8]);

impl Read for Bytes<'_> {
    fn read(&mut self, at: u32, out: &mut [u8]) -> Option<()> {
        let start = usize::try_from(at).ok()?;
        out.copy_from_slice(self.0.get(start..start.checked_add(out.len())?)?);
        Some(())
    }
}

/// What the rules read of an actor, at its record's offsets ([`crate::records::Actor`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor {
    /// `+0x30`: its squad, [`NONE`] for none.
    pub squad: u32,
    /// The active behaviour: the frame at `+0x90 + 0x40 * top`, the stack's top the `i16` at `+0x190`
    /// (`records::Actor::stack_top`, as `world.ai` reads it); none outside `0..4`.
    pub behavior: Option<u16>,
    /// `+0x858`: the running command script, [`NONE`] for none.
    pub command: u32,
    /// `+0x26c`, the target prop reference (`records::Actor::o26c`), is not none; an area's [`Area::flag0`]
    /// must equal it.
    pub has_target: bool,
    /// `+0x3f2`.
    pub wants_target: bool,
}

impl Actor {
    pub const SQUAD: u32 = 0x30;
    pub const STACK: u32 = 0x90;
    pub const FRAME_BYTES: u32 = 0x40;
    pub const STACK_TOP: u32 = 0x190;
    pub const TARGET: u32 = 0x26c;
    pub const WANTS_TARGET: u32 = 0x3f2;
    pub const COMMAND: u32 = 0x858;

    /// The actor whose record starts at `at`.
    pub fn read(r: &mut (impl Read + ?Sized), at: u32) -> Option<Actor> {
        let top = r.i16(at.checked_add(Self::STACK_TOP)?)?;
        let behavior = match u32::try_from(top) {
            Ok(d) if d < 4 => Some(r.u16(at.checked_add(Self::STACK + Self::FRAME_BYTES * d)?)?),
            _ => None,
        };
        Some(Actor {
            squad: r.u32(at.checked_add(Self::SQUAD)?)?,
            behavior,
            command: r.u32(at.checked_add(Self::COMMAND)?)?,
            has_target: r.u32(at.checked_add(Self::TARGET)?)? != NONE,
            wants_target: r.u8(at.checked_add(Self::WANTS_TARGET)?)? != 0,
        })
    }
}

/// What the rules read of a runtime squad, at its record's offsets ([`crate::records::Squad`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Squad {
    /// `+0x2a`: its scenario order, `0xffff` for none.
    pub order: u16,
    /// `+0x60`: it walks its secondary lists.
    pub secondary: bool,
    /// `+0x80`: its explicit runtime areas, [`NONE`] for none.
    pub held: u32,
}

impl Squad {
    pub const ORDER: u32 = 0x2a;
    pub const SECONDARY: u32 = 0x60;
    pub const HELD: u32 = 0x80;

    /// The squad whose record starts at `at`.
    pub fn read(r: &mut (impl Read + ?Sized), at: u32) -> Option<Squad> {
        Some(Squad {
            order: r.u16(at.checked_add(Self::ORDER)?)?,
            secondary: r.u8(at.checked_add(Self::SECONDARY)?)? != 0,
            held: r.u32(at.checked_add(Self::HELD)?)?,
        })
    }
}

/// One validated area reference of the selected list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    /// 0 ordinary, 1, or 2 (a goal area).
    pub kind: u16,
    pub zone: u16,
    pub index: u16,
    /// The area's row in the scenario.
    pub row: u32,
    /// The area's flag bit 0 ([`scenario::AREA_FLAGS`]): it must equal [`Actor::has_target`].
    pub flag0: bool,
}

/// The alternate order an actor's task selects, and its validated areas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The alternate order's row: its primary list ([`scenario::PRIMARY`]) stands in for the current order's.
    pub order: u32,
    pub areas: Vec<Area>,
}

/// The `index` row of the block at `block`: in range of the block's count and of a signed word (block indices
/// are signed words in the guest).
fn row(r: &mut (impl Read + ?Sized), block: u32, index: u16, stride: u32) -> Option<u32> {
    if index > i16::MAX as u16 || u32::from(index) >= r.u32(block)? {
        return None;
    }
    let base = r.u32(block.checked_add(4)?)?;
    let at = base.checked_add(u32::from(index) * stride)?;
    (base != 0 && at.checked_add(stride).is_some()).then_some(at)
}

/// The alternate order for the actor walking squad `walked` (whose runtime fields are `squad`), with the actor
/// as `actor` read it, or none to keep the ordinary walk. Refused before `actor` is called: explicit runtime
/// areas, secondary lists, a squad with no order, an unmarked or linked order. Refused after: a squad other
/// than the actor's own (a linked walk), a running command script, a behaviour with no task, a task the order
/// has no list for, or any row out of range. The whole list is validated before a guest call may use it.
pub fn select<R: Read + ?Sized>(
    r: &mut R,
    scenario: u32,
    walked: u32,
    squad: &Squad,
    actor: impl FnOnce(&mut R) -> Option<Actor>,
) -> Option<(Actor, Selection)> {
    use scenario::*;
    if squad.held != NONE || squad.secondary {
        return None;
    }
    let orders = scenario.checked_add(ORDERS)?;
    let base = squad.order;
    let order = row(r, orders, base, ORDER_BYTES)?;
    let descriptor = r.u16(order + DESCRIPTOR as u32)?;
    if descriptor == 0 || r.u8(order + ORDER_FLAGS)? & LINKED != 0 {
        return None;
    }
    let actor = actor(r)?;
    if actor.squad == NONE || actor.squad != walked || actor.command != NONE {
        return None;
    }
    let task = task(actor.behavior?)?;
    let alternate = alternate(descriptor, r.u16(order + FIRST as u32)?, task, base, r.u32(orders)?)?;
    let order = row(r, orders, alternate, ORDER_BYTES)?;
    let block = order + PRIMARY;
    let count = r.u32(block)?;
    if !(1..=i16::MAX as u32).contains(&count) {
        return None;
    }
    let zones = scenario.checked_add(ZONES)?;
    let mut areas = Vec::with_capacity(count as usize);
    for i in 0..count as u16 {
        let reference = row(r, block, i, REFERENCE_BYTES)?;
        let kind = r.u16(reference)?;
        if kind > 2 {
            return None;
        }
        let zone = r.u16(reference + 4)?;
        let index = r.u16(reference + 6)?;
        let zone_row = row(r, zones, zone, ZONE_BYTES)?;
        let area = row(r, zone_row + ZONE_AREAS, index, AREA_BYTES)?;
        let flag0 = r.u8(area + AREA_FLAGS)? & 1 != 0;
        areas.push(Area { kind, zone, index, row: area, flag0 });
    }
    Some((actor, Selection { order, areas }))
}

impl Selection {
    /// The area kinds the walk takes, as `0x261fe4` and the iterator `0x204f34` make them: ordinary (bit 0)
    /// and goal (bit 2) areas, kind 1 (bit 1) for an actor that wants a target. A goal-only query (`goal`)
    /// still takes ordinary areas when the list has no goal area.
    pub fn mask(&self, actor: &Actor, goal: bool) -> u16 {
        let mut mask = if actor.wants_target { 6 } else { 4 };
        if !goal || !self.areas.iter().any(|a| a.kind == 2) {
            mask |= 1;
        }
        mask
    }

    /// Whether the firing position `pair` (zone in the high word, position in the low) is one of the list's
    /// for `actor` (`262590`): an area of a kind the mask takes, whose [`Area::flag0`] equals whether the actor
    /// has a target reference (`0x2625d5`, `0x20518c`), and whose contiguous range holds it (`262640`).
    pub fn contains(&self, r: &mut (impl Read + ?Sized), actor: &Actor, pair: u32, goal: bool) -> Option<bool> {
        use scenario::*;
        let mask = self.mask(actor, goal);
        let low = i32::from(pair as u16 as i16);
        for area in &self.areas {
            if area.zone != (pair >> 16) as u16 || mask & (1 << area.kind) == 0 || area.flag0 != actor.has_target {
                continue;
            }
            let first = i32::from(r.u16(area.row + AREA_FIRST)? as i16);
            let count = i32::from(r.u16(area.row + AREA_COUNT)? as i16);
            if (first..first + count).contains(&low) {
                return Some(true);
            }
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests;
