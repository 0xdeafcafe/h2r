//! The AI walks `sim_script::natives::ai::AiHost` asks for, over guest memory
//! (`sim-ai`'s store has no typed API yet): `object_list_from_ai`
//! (`0x00272ea0`)'s objects, the squad counts, the first unit and the
//! vehicle lookups.
//!
//! The AI handle's top two bits choose what it names (iterator setup
//! `0x00272d90`, step `0x00272e20`):
//!
//! | Bits 31..30 | Names | Actors visited |
//! |---|---|---|
//! | 0 | one squad (low word) | the squad's actor chain |
//! | 1 | a squad group (low word) | every squad of the group's subtree, children first |
//! | 2 | one actor (low word, `0x00272b70` adds the salt) | that actor |
//! | 3 | a squad's member (`0x00272b70`) | the first actor of the squad whose `+0x38` matches |
//!
//! For each actor the list gets its unit (`+0x18`) and then the chain of
//! objects that hangs off its `+0x1c` link, each at the head of the list
//! (`0x001dedb0`). The structures are named by their guest roles only; the
//! offsets are those the disassembly reads.
use super::OBJECTS;
use guest_layout::datum::layout;
use guest_layout::memory::{GuestMemory, MemFault};

/// The AI globals: byte `+1` is the enabled flag, `+0x14` the first actor
/// of the whole actor chain.
pub(super) const AI_GLOBALS: u32 = 0x004f_55d0;
/// The datum arrays: actors, squads, squad groups and the actor-to-object
/// links.
pub(super) const ACTORS: u32 = 0x004f_55f0;
pub(super) const SQUADS: u32 = 0x0051_e9d8;
pub(super) const GROUPS: u32 = 0x0051_e9dc;
pub(super) const LINKS: u32 = 0x0050_44c8;
/// The scenario's encounter tables: `+0x160` count, `+0x164` records.
pub(super) const ENCOUNTERS: u32 = 0x004e_0350;
pub(super) const ENCOUNTER_COUNT: u32 = 0x160;
pub(super) const ENCOUNTER_RECORDS: u32 = 0x164;
pub(super) const ENCOUNTER: u32 = 0x74;
/// An encounter's members: `+0x48` count, `+0x4c` records.
pub(super) const MEMBER_COUNT: u32 = 0x48;
pub(super) const MEMBER_RECORDS: u32 = 0x4c;
pub(super) const MEMBER: u32 = 0x64;

/// Record sizes of the arrays above.
pub(super) const ACTOR: u32 = 0x888;
pub(super) const SQUAD: u32 = 0x98;
pub(super) const GROUP: u32 = 0x38;
pub(super) const LINK: u32 = 0x34;
/// An object datum's record in the object array.
pub(super) const OBJECT: u32 = 12;

/// Actor fields: unit, link, next in the chain, and the member key.
pub(super) const ACTOR_UNIT: u32 = 0x18;
pub(super) const ACTOR_LINK: u32 = 0x1c;
pub(super) const ACTOR_NEXT: u32 = 0x20;
pub(super) const ACTOR_KEY: u32 = 0x38;
/// A link's first object.
pub(super) const LINK_OBJECT: u32 = 0x18;
/// Squad fields: first actor, next squad of its group.
pub(super) const SQUAD_ACTORS: u32 = 0x68;
pub(super) const SQUAD_NEXT: u32 = 0x74;
/// Group fields: first child, first squad, next sibling, parent.
pub(super) const GROUP_CHILD: u32 = 4;
pub(super) const GROUP_SQUADS: u32 = 8;
pub(super) const GROUP_SIBLING: u32 = 0xc;
pub(super) const GROUP_PARENT: u32 = 0x10;
/// An object's next-in-chain: a word at `+0x134` blocks the chain, else
/// the offset at `+0x13a` locates a record whose `+0xc` is the next.
pub(super) const OBJECT_BLOCK: u32 = 0x134;
pub(super) const OBJECT_OFFSET: u32 = 0x13a;
pub(super) const OBJECT_NEXT: u32 = 0xc;

pub(super) const NONE: u32 = u32::MAX;
/// Steps after which a walk is cut off: a corrupt chain would never end in
/// the guest either, but the host does not hang.
pub(super) const LIMIT: u32 = 0x10_0000;

/// A datum array's record `handle & 0xffff`, `stride` bytes each.
pub(super) fn row(m: &dyn GuestMemory, array: u32, handle: u32, stride: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(array)?.wrapping_add(layout::DATA))?;
    Ok(data.wrapping_add((handle & 0xffff).wrapping_mul(stride)))
}

/// `0x00204d30`/`0x00204d70`: the actors of one squad (all actors for
/// `NONE`), following each actor's `+0x20`.
struct Actors {
    enabled: bool,
    /// The last actor handle returned.
    last: u32,
    next: u32,
}

impl Actors {
    pub(super) fn new(m: &dyn GuestMemory, squad: u32) -> Result<Self, MemFault> {
        let globals = m.u32(AI_GLOBALS)?;
        if m.u8(globals.wrapping_add(1))? == 0 {
            return Ok(Self { enabled: false, last: NONE, next: NONE });
        }
        let next = if squad == NONE {
            m.u32(globals.wrapping_add(0x14))?
        } else {
            m.u32(row(m, SQUADS, squad, SQUAD)?.wrapping_add(SQUAD_ACTORS))?
        };
        Ok(Self { enabled: true, last: NONE, next })
    }

    /// The next actor's address.
    pub(super) fn step(&mut self, m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
        if !self.enabled || self.next == NONE {
            return Ok(None);
        }
        let actor = row(m, ACTORS, self.next, ACTOR)?;
        self.last = self.next;
        self.next = m.u32(actor.wrapping_add(ACTOR_NEXT))?;
        Ok(Some(actor))
    }
}

/// `0x00204db0`/`0x00204e10`: the squads of a group's subtree, children
/// before their parent, each group's squads by `+0x74`.
pub(super) struct Tree {
    /// The group being walked (0 once finished) and the subtree's root.
    node: u32,
    start: u32,
    /// The squad last returned and the one after it.
    pub(super) squad: u32,
    next: u32,
}

impl Tree {
    pub(super) fn new(m: &dyn GuestMemory, group: u32) -> Result<Self, MemFault> {
        let start = row(m, GROUPS, group, GROUP)?;
        let mut node = start;
        loop {
            let child = m.u32(node.wrapping_add(GROUP_CHILD))?;
            if child == NONE {
                break;
            }
            node = row(m, GROUPS, child, GROUP)?;
        }
        let next = m.u32(node.wrapping_add(GROUP_SQUADS))?;
        Ok(Self { node, start, squad: NONE, next })
    }

    /// Whether another squad was found (it is `self.squad`).
    pub(super) fn step(&mut self, m: &dyn GuestMemory) -> Result<bool, MemFault> {
        for _ in 0..LIMIT {
            if self.node == 0 {
                return Ok(false);
            }
            if self.next != NONE {
                self.squad = self.next;
                let squad = row(m, SQUADS, self.squad, SQUAD)?;
                self.next = i32::from(m.u16(squad.wrapping_add(SQUAD_NEXT))? as i16) as u32;
                return Ok(true);
            }
            if self.node == self.start {
                self.node = 0;
                return Ok(false);
            }
            let sibling = m.u32(self.node.wrapping_add(GROUP_SIBLING))?;
            if sibling == NONE {
                let parent = m.u32(self.node.wrapping_add(GROUP_PARENT))?;
                self.node = row(m, GROUPS, parent, GROUP)?;
            } else {
                let mut at = sibling;
                loop {
                    self.node = row(m, GROUPS, at, GROUP)?;
                    at = m.u32(self.node.wrapping_add(GROUP_CHILD))?;
                    if at == NONE {
                        break;
                    }
                }
            }
            self.next = m.u32(self.node.wrapping_add(GROUP_SQUADS))?;
        }
        Ok(false)
    }
}

/// `0x00272b70`: the actor handle an actor or member reference names, or
/// `NONE`.
pub(super) fn actor_handle(m: &dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    match ai >> 30 {
        2 => {
            let index = ai & 0xffff;
            let stride = m.u32(m.u32(ACTORS)?.wrapping_add(layout::ELEMENT_SIZE))?;
            let data = m.u32(m.u32(ACTORS)?.wrapping_add(layout::DATA))?;
            let salt = i32::from(m.u16(data.wrapping_add(stride.wrapping_mul(index)))? as i16);
            Ok(((salt as u32) << 16) | index)
        }
        3 => {
            let encounters = m.u32(ENCOUNTERS)?;
            let group = (ai >> 16) & 0x3fff;
            if group as i32 >= m.i32(encounters.wrapping_add(ENCOUNTER_COUNT))? {
                return Ok(NONE);
            }
            let member = i32::from(ai as u16 as i16);
            let encounter = m
                .u32(encounters.wrapping_add(ENCOUNTER_RECORDS))?
                .wrapping_add(group * ENCOUNTER);
            if member < 0 || member >= m.i32(encounter.wrapping_add(MEMBER_COUNT))? {
                return Ok(NONE);
            }
            let record = m
                .u32(encounter.wrapping_add(MEMBER_RECORDS))?
                .wrapping_add((member as u32).wrapping_mul(MEMBER));
            let key = m.u32(record)?;
            let mut actors = Actors::new(m, group)?;
            for _ in 0..LIMIT {
                let Some(actor) = actors.step(m)? else { break };
                if m.u32(actor.wrapping_add(ACTOR_KEY))? == key {
                    return Ok(actors.last);
                }
            }
            Ok(NONE)
        }
        _ => Ok(NONE),
    }
}

/// The walk `0x00272d90` sets up and `0x00272e20` steps.
pub(super) struct Walk {
    /// The squad whose actors are being visited (`NONE` for none).
    squad: u32,
    actors: Actors,
    tree: Option<Tree>,
    /// The one actor of a single-actor reference, until it is returned.
    single: Option<u32>,
    /// The handle of the actor `step` returned last (`[walk + 8]`).
    last: u32,
}

impl Walk {
    pub(super) fn new(m: &dyn GuestMemory, ai: u32) -> Result<Self, MemFault> {
        let none = Actors { enabled: false, last: NONE, next: NONE };
        Ok(match ai >> 30 {
            0 => {
                let squad = ai & 0xffff;
                Self { squad, actors: Actors::new(m, squad)?, tree: None, single: None, last: NONE }
            }
            1 => {
                let mut tree = Tree::new(m, ai & 0xffff)?;
                tree.step(m)?;
                let squad = tree.squad;
                let actors = if squad == NONE { none } else { Actors::new(m, squad)? };
                Self { squad, actors, tree: Some(tree), single: None, last: NONE }
            }
            2 | 3 => Self { squad: NONE, actors: none, tree: None, single: Some(actor_handle(m, ai)?), last: NONE },
            _ => Self { squad: NONE, actors: none, tree: None, single: None, last: NONE },
        })
    }

    /// The handle of the actor [`Walk::step`] returned last.
    pub(super) fn handle(&self) -> u32 {
        self.last
    }

    /// The next actor's address.
    pub(super) fn step(&mut self, m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
        for _ in 0..LIMIT {
            if self.squad == NONE {
                return match self.single.take() {
                    Some(handle) if handle != NONE => {
                        self.last = handle;
                        Ok(Some(row(m, ACTORS, handle, ACTOR)?))
                    }
                    _ => Ok(None),
                };
            }
            if let Some(actor) = self.actors.step(m)? {
                self.last = self.actors.last;
                return Ok(Some(actor));
            }
            let Some(tree) = self.tree.as_mut() else { return Ok(None) };
            let more = tree.step(m)?;
            self.squad = tree.squad;
            if !more {
                return Ok(None);
            }
            self.actors = Actors::new(m, self.squad)?;
        }
        Ok(None)
    }
}

/// The object after `object` in the chain that hangs off an actor's link
/// (`0x002733d2`): `NONE` when the body's word at
/// `+0x134` blocks it or its offset at `+0x13a` locates nothing.
pub(super) fn chain_next(m: &dyn GuestMemory, object: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(layout::DATA))?;
    let at = m.u32(data.wrapping_add((object & 0xffff).wrapping_mul(OBJECT)).wrapping_add(8))?;
    if m.u32(at.wrapping_add(OBJECT_BLOCK))? != 0 {
        return Ok(NONE);
    }
    let offset = i32::from(m.u16(at.wrapping_add(OBJECT_OFFSET))? as i16) as u32;
    match at.wrapping_add(offset) {
        0 => Ok(NONE),
        record => m.u32(record.wrapping_add(OBJECT_NEXT)),
    }
}

/// `0x00272ea0`'s walk: the objects it puts in its list, in the order it
/// appends them (the caller makes the list).
pub(super) fn object_list_from_ai(m: &dyn GuestMemory, ai: u32) -> Result<Vec<u32>, MemFault> {
    let mut objects = Vec::new();
    let mut walk = Walk::new(m, ai)?;
    while let Some(actor) = walk.step(m)? {
        let unit = m.u32(actor.wrapping_add(ACTOR_UNIT))?;
        if unit != NONE {
            objects.push(unit);
        }
        let link = m.u32(actor.wrapping_add(ACTOR_LINK))?;
        if link == NONE {
            continue;
        }
        let mut object = m.u32(row(m, LINKS, link, LINK)?.wrapping_add(LINK_OBJECT))?;
        for _ in 0..LIMIT {
            if object == NONE {
                break;
            }
            let next = chain_next(m, object)?;
            objects.push(object);
            object = next;
        }
    }
    Ok(objects)
}

pub(super) use sim_script::natives::ai::Counts;

/// A squad record's counts: members, living, total, strength per member.
pub(super) const SQUAD_MEMBERS: u32 = 8;
pub(super) const SQUAD_LIVING: u32 = 0xa;
pub(super) const SQUAD_TOTAL: u32 = 0xc;
pub(super) const SQUAD_STRENGTH: u32 = 0x10;
/// An object body's health, which an actor reference answers with.
pub(super) const BODY_HEALTH: u32 = 0xec;

/// `0x00273f30(ai, mode, 0, 0)`: one squad (`ai` low word), the squads of a
/// group's subtree, or for an actor or member the one actor, counted as 1
/// with its unit's health as the strength.
pub(super) fn counts(m: &dyn GuestMemory, ai: u32, mode: i16) -> Result<Counts, MemFault> {
    let mut c = Counts { sum: 0, members: 0, weighted: 0.0 };
    if matches!(ai >> 30, 2 | 3) {
        let actor = actor_handle(m, ai)?;
        if actor != NONE {
            let unit = m.u32(row(m, ACTORS, actor, ACTOR)?.wrapping_add(ACTOR_UNIT))?;
            let body = m.u32(row(m, OBJECTS, unit, OBJECT)?.wrapping_add(8))?;
            c.weighted = f32::from_bits(m.u32(body.wrapping_add(BODY_HEALTH))?);
            c.sum = 1;
            c.members = 1;
        }
        return Ok(c);
    }
    let mut tree = if ai >> 30 == 1 { Some(Tree::new(m, ai & 0xffff)?) } else { None };
    let mut single = Some(ai & 0xffff);
    for _ in 0..LIMIT {
        let squad = match tree.as_mut() {
            Some(tree) => {
                if !tree.step(m)? {
                    break;
                }
                tree.squad
            }
            None => match single.take() {
                Some(squad) => squad,
                None => break,
            },
        };
        let squad = row(m, SQUADS, squad, SQUAD)?;
        let short = |at: u32| -> Result<i32, MemFault> {
            Ok(i32::from(m.u16(squad.wrapping_add(at))? as i16))
        };
        let (living, total, members) = (short(SQUAD_LIVING)?, short(SQUAD_TOTAL)?, short(SQUAD_MEMBERS)?);
        c.sum = c.sum.wrapping_add(match mode {
            0 => living,
            1 => total,
            _ => living.wrapping_sub(total).max(0),
        });
        let strength = f32::from_bits(m.u32(squad.wrapping_add(SQUAD_STRENGTH))?);
        c.weighted += members as f32 * strength;
        c.members = c.members.wrapping_add(members);
    }
    Ok(c)
}

/// `0x00272d90` then `0x00272e20`: the unit of the first actor an AI
/// reference names, or `NONE`.
pub(super) fn first_unit(m: &dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    if ai == NONE {
        return Ok(NONE);
    }
    match Walk::new(m, ai)?.step(m)? {
        Some(actor) => m.u32(actor.wrapping_add(ACTOR_UNIT)),
        None => Ok(NONE),
    }
}

/// An object body's parent (`+0x14`) and type byte (`+0xaa`, 1 for a
/// vehicle), and the links of an encounter member's objects: the next
/// object (`+0x3a4`) and the member key it was placed for (`+0x3a8`).
pub(super) const BODY_PARENT: u32 = 0x14;
pub(super) const BODY_TYPE: u32 = 0xaa;
pub(super) const VEHICLE: u8 = 1;
pub(super) const BODY_NEXT_PLACED: u32 = 0x3a4;
pub(super) const BODY_KEY: u32 = 0x3a8;
/// A squad's first placed object.
pub(super) const SQUAD_OBJECTS: u32 = 0x70;

/// The body of the object a handle's index names (no check).
pub(super) fn body(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(layout::DATA))?;
    m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(OBJECT)).wrapping_add(8))
}

/// `0x00275e20` (`ai_vehicle_get`): the vehicle an actor or member's unit
/// is in, or `NONE`.
pub(super) fn vehicle(m: &dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    if !matches!(ai >> 30, 2 | 3) {
        return Ok(NONE);
    }
    let handle = actor_handle(m, ai)?;
    if handle == NONE {
        return Ok(NONE);
    }
    let actors = m.u32(ACTORS)?;
    let index = handle & 0xffff;
    if index as i32 >= m.i32(actors.wrapping_add(layout::HIGH_WATER))? {
        return Ok(NONE);
    }
    let actor = m
        .u32(actors.wrapping_add(layout::ELEMENT_SIZE))?
        .wrapping_mul(index)
        .wrapping_add(m.u32(actors.wrapping_add(layout::DATA))?);
    let salt = m.u16(actor)?;
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return Ok(NONE);
    }
    let unit = m.u32(actor.wrapping_add(ACTOR_UNIT))?;
    let parent = m.u32(body(m, unit)?.wrapping_add(BODY_PARENT))?;
    if parent == NONE || m.u8(body(m, parent)?.wrapping_add(BODY_TYPE))? != VEHICLE {
        return Ok(NONE);
    }
    Ok(parent)
}

/// `0x00272c90` (`ai_vehicle_get_from_starting_location`): for an encounter
/// member, the first object placed for it (its key at `+0x3a8`) along the
/// chain that starts at the encounter's squad, or `NONE`.
pub(super) fn vehicle_from_start(m: &dyn GuestMemory, ai: u32) -> Result<u32, MemFault> {
    if ai >> 30 != 3 {
        return Ok(NONE);
    }
    let group = (ai >> 16) & 0x3fff;
    let encounters = m.u32(ENCOUNTERS)?;
    if group as i32 >= m.i32(encounters.wrapping_add(ENCOUNTER_COUNT))? {
        return Ok(NONE);
    }
    let encounter = m.u32(encounters.wrapping_add(ENCOUNTER_RECORDS))?.wrapping_add(group * ENCOUNTER);
    let member = i32::from(ai as u16 as i16);
    if member < 0 || member >= m.i32(encounter.wrapping_add(MEMBER_COUNT))? {
        return Ok(NONE);
    }
    let record = m.u32(encounter.wrapping_add(MEMBER_RECORDS))?.wrapping_add(member as u32 * MEMBER);
    let key = m.u32(record)?;
    let mut object = m.u32(row(m, SQUADS, group, SQUAD)?.wrapping_add(SQUAD_OBJECTS))?;
    for _ in 0..LIMIT {
        if object == NONE {
            break;
        }
        let at = body(m, object)?;
        if m.u32(at.wrapping_add(BODY_KEY))? == key {
            return Ok(object);
        }
        object = m.u32(at.wrapping_add(BODY_NEXT_PLACED))?;
    }
    Ok(NONE)
}
