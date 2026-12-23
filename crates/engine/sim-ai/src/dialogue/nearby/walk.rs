//! The actors an AI index names, over the AI's store: the walk `272d90` sets up and `272e20` steps.
//! The index's top two bits choose what it names:
//!
//! | Bits 31..30 | Names | Actors visited |
//! |---|---|---|
//! | 0 | one squad (the low word) | the squad's actor chain (`204d30`, `204d70`) |
//! | 1 | a squad group (the low word) | each squad of the group's subtree, children before their parent (`204db0`, `204e10`) |
//! | 2 | one actor (the low word; `272b70` adds the slot's salt) | that actor |
//! | 3 | a starting location of a scenario squad (`272b70`) | the first actor of the squad whose `+0x38` is the location's name |
//!
//! Records are taken by the handle's low word with no salt compare, as retail takes them.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::l2;
use crate::records::SquadGroup;

const NONE: u32 = u32::MAX;

/// A squad's next squad of its group, a signed word (`+0x74`).
const SQUAD_NEXT: usize = 0x74;
/// A squad group's first child group, first squad, next sibling and parent (`+4` to `+0x10`).
const GROUP_CHILD: usize = 0x4;
const GROUP_SQUADS: usize = 0x8;
const GROUP_SIBLING: usize = 0xc;
const GROUP_PARENT: usize = 0x10;
/// The name of the starting location an actor was placed at (`+0x38`).
const ACTOR_LOCATION: usize = 0x38;

/// `[0x4e0350]`: the scenario. Its squads block is at `+0x160` (count) and `+0x164` (address),
/// `0x74` bytes a squad; a squad's starting locations at `+0x48` and `+0x4c`, `0x64` bytes each,
/// a location's first word its name.
const SCENARIO: u32 = 0x004e_0350;
const SQUAD_COUNT: u32 = 0x160;
const SQUADS: u32 = 0x164;
const SQUAD_BYTES: u32 = 0x74;
const LOCATION_COUNT: u32 = 0x48;
const LOCATIONS: u32 = 0x4c;
const LOCATION_BYTES: u32 = 0x64;

/// `204d30`/`204d70`: the actors of one squad, each actor's `next_in_squad` after the squad's
/// first; with no squad, every actor from the AI globals' first (`+0x14`). None while the AI is
/// off.
struct SquadActors {
    next: u32,
}

impl SquadActors {
    fn new(cx: &AiCx<'_>, squad: u32) -> Self {
        let next = if cx.ai.globals.enabled() == 0 {
            NONE
        } else if squad == NONE {
            cx.ai.globals.o14()
        } else {
            l2::squad(cx.ai, squad).first_actor()
        };
        Self { next }
    }

    fn step(&mut self, cx: &AiCx<'_>) -> Option<Handle> {
        if cx.ai.globals.enabled() == 0 || self.next == NONE {
            return None;
        }
        let actor = Handle::from_raw(self.next);
        self.next = cx.actor(actor).next_in_squad();
        Some(actor)
    }
}

/// A squad group's links, by the slot `raw` names. A free slot is a named gap read as a group with
/// no links, which ends the walk there.
#[track_caller]
fn group(cx: &AiCx<'_>, raw: u32) -> GroupLinks {
    let pool = &cx.ai.squad_groups;
    match pool.handle_at(raw as u16).and_then(|h| pool.get(h)) {
        Some(g) => GroupLinks::of(g),
        None => crate::gap!(GroupLinks::NONE, "dialogue: a squad group slot the AI index walk reads is free", 0x204e10u32),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GroupLinks {
    child: u32,
    squads: u32,
    sibling: u32,
    parent: u32,
}

impl GroupLinks {
    const NONE: Self = Self { child: NONE, squads: NONE, sibling: NONE, parent: NONE };

    fn of(g: &SquadGroup) -> Self {
        let at = |o| l2::rd32(&g.bytes, o);
        Self { child: at(GROUP_CHILD), squads: at(GROUP_SQUADS), sibling: at(GROUP_SIBLING), parent: at(GROUP_PARENT) }
    }
}

/// `204db0`/`204e10`: the squads of a group's subtree, each group's squads by their `+0x74`
/// chain, a group after its children and before its next sibling's subtree.
struct GroupSquads {
    /// The group being walked (its slot), none once finished.
    node: Option<u32>,
    root: u32,
    /// The squad last returned and the one after it.
    squad: u32,
    next: u32,
}

impl GroupSquads {
    fn new(cx: &AiCx<'_>, root: u32) -> Self {
        let root = root & 0xffff;
        let node = deepest_first_child(cx, root);
        Self { node: Some(node), root, squad: NONE, next: group(cx, node).squads }
    }

    /// Whether another squad was found; it is [`GroupSquads::squad`].
    fn step(&mut self, cx: &AiCx<'_>) -> bool {
        loop {
            let Some(node) = self.node else { return false };
            if self.next != NONE {
                self.squad = self.next;
                self.next = i32::from(l2::rd16(&l2::squad(cx.ai, self.squad).bytes, SQUAD_NEXT) as i16) as u32;
                return true;
            }
            if node == self.root {
                self.node = None;
                return false;
            }
            let links = group(cx, node);
            let next = if links.sibling != NONE {
                deepest_first_child(cx, links.sibling & 0xffff)
            } else if links.parent != NONE {
                links.parent & 0xffff
            } else {
                // A group below the root has a parent; only a free slot's gap reads none.
                self.node = None;
                return crate::gap!(false, "dialogue: a squad group below the walk's root has no parent", 0x204e10u32);
            };
            self.node = Some(next);
            self.next = group(cx, next).squads;
        }
    }
}

/// The group reached from `group` by first children until one has none.
fn deepest_first_child(cx: &AiCx<'_>, mut node: u32) -> u32 {
    loop {
        let child = group(cx, node).child;
        if child == NONE {
            return node;
        }
        node = child & 0xffff;
    }
}

/// `272b70` (`ecx` an AI index naming an actor): the actor's handle, none when it names none.
///
/// For an actor (bits 2) the handle is the slot's salt over the low word, a free slot's salt being
/// 0. For a starting location (bits 3: the scenario squad in bits 16 to 29, the location in the low
/// word) it is the first actor of that squad placed at the location, none when the squad or the
/// location is outside the scenario's or no actor of the squad was placed there.
pub(super) fn actor_handle(cx: &mut AiCx<'_>, ai: u32) -> u32 {
    match ai >> 30 {
        2 => {
            let index = ai as u16;
            match cx.ai.actors.handle_at(index) {
                Some(h) => h.raw(),
                None if u32::from(index) < cx.ai.actors.capacity() => u32::from(index),
                None => crate::gap!(NONE, "dialogue: an AI index names an actor past the actor array", 0x272b70u32),
            }
        }
        3 => {
            let squad = (ai >> 16) & 0x3fff;
            let scenario = cx.mem_u32(SCENARIO);
            if squad as i32 >= cx.mem_u32(scenario.wrapping_add(SQUAD_COUNT)) as i32 {
                return NONE;
            }
            let entry = cx.mem_u32(scenario.wrapping_add(SQUADS)).wrapping_add(squad * SQUAD_BYTES);
            let location = i32::from(ai as u16 as i16);
            if location < 0 || location >= cx.mem_u32(entry.wrapping_add(LOCATION_COUNT)) as i32 {
                return NONE;
            }
            let locations = cx.mem_u32(entry.wrapping_add(LOCATIONS));
            let name = cx.mem_u32(locations.wrapping_add(location as u32 * LOCATION_BYTES));
            let mut actors = SquadActors::new(cx, squad);
            while let Some(actor) = actors.step(cx) {
                if l2::rd32(&cx.actor(actor).bytes, ACTOR_LOCATION) == name {
                    return actor.raw();
                }
            }
            NONE
        }
        _ => NONE,
    }
}

/// The walk `272d90` sets up and `272e20` steps: the actors the AI index names.
pub(super) struct AiActors {
    /// The squad whose actors are being visited, none for none.
    squad: u32,
    actors: SquadActors,
    group: Option<GroupSquads>,
    /// The one actor an actor or starting-location index names, until it is returned.
    single: Option<u32>,
}

impl AiActors {
    pub(super) fn new(cx: &mut AiCx<'_>, ai: u32) -> Self {
        match ai >> 30 {
            0 => {
                let squad = ai & 0xffff;
                Self { squad, actors: SquadActors::new(cx, squad), group: None, single: None }
            }
            1 => {
                let mut group = GroupSquads::new(cx, ai);
                group.step(cx);
                let squad = group.squad;
                Self { squad, actors: SquadActors::new(cx, squad), group: Some(group), single: None }
            }
            _ => Self { squad: NONE, actors: SquadActors { next: NONE }, group: None, single: Some(actor_handle(cx, ai)) },
        }
    }

    /// The next actor.
    pub(super) fn step(&mut self, cx: &AiCx<'_>) -> Option<Handle> {
        loop {
            if self.squad == NONE {
                return self.single.take().filter(|&h| h != NONE).map(Handle::from_raw);
            }
            if let Some(actor) = self.actors.step(cx) {
                return Some(actor);
            }
            let group = self.group.as_mut()?;
            let more = group.step(cx);
            self.squad = group.squad;
            if !more {
                return None;
            }
            self.actors = SquadActors::new(cx, self.squad);
        }
    }
}
