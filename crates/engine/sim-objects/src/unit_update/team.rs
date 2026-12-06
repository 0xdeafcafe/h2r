//! `c6990 (unit)`: the unit's team, and the seat walk it uses (`d0620`,
//! `d0690`).

use guest_layout::Datum;

use super::{UnitHost, rec, rec_mut};
use crate::table::ObjectTable;
use crate::unit_part::UnitPart;
use crate::{ObjectCore, ObjectRecord};

const NONE: u32 = u32::MAX;
/// Body flags bit 26: the object is carried by its parent as part of it
/// (a seated unit's own children are walked through it).
const CARRIED: u32 = 1 << 26;

/// Retail's `1 << type` against the biped and vehicle bits (`test al, 3`).
fn is_unit_type(r: &ObjectRecord) -> bool {
    (1u32 << (r.field(ObjectCore::BODY_KIND) & 31)) & 3 != 0
}

fn is_carried(r: &ObjectRecord) -> bool {
    r.field(ObjectCore::BODY_FLAGS) & CARRIED != 0
}

fn body(t: &ObjectTable, handle: u32) -> &ObjectRecord {
    t.at_slot_of(handle)
        .unwrap_or_else(|| panic!("unit_update::SeatWalk: handle {handle:08x} names no live object"))
        .1
}

/// The first of `first` and its following siblings that is a unit type and
/// carried, or none.
fn first_carried_unit(t: &ObjectTable, first: u32) -> u32 {
    let mut at = first;
    while at != NONE {
        let r = body(t, at);
        if is_unit_type(r) && is_carried(r) {
            break;
        }
        at = r.field(ObjectCore::NEXT_SIBLING).raw();
    }
    at
}

/// The walk over the units seated in a unit's hierarchy: retail's iterator
/// record (`d0620` fills it, `d0690` advances it), the six words it
/// keeps. It holds handles, not borrows: the table is passed to each step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeatWalk {
    /// The top of the climb (`+0`).
    pub root: u32,
    /// The carried child whose own children are being walked (`+4`); the
    /// root until its own children are used up.
    pub cur: u32,
    /// The next child to look at (`+8`).
    pub child: u32,
    /// The found unit's parent (`+0xc`).
    pub parent: u32,
    /// The found unit (`+0x10`).
    pub found: u32,
    /// The found unit's seat (`+0x14`).
    pub seat: i16,
}

impl SeatWalk {
    /// `d0620 (unit)`: climbs from the unit through its parents while the
    /// unit is carried by one that is a unit type, and stands at the top.
    pub fn begin(t: &ObjectTable, unit: u32) -> Self {
        let mut top = unit;
        let top_rec = loop {
            let r = body(t, top);
            let parent = r.field(ObjectCore::PARENT).raw();
            if parent == NONE || !is_carried(r) || !is_unit_type(body(t, parent)) {
                break r;
            }
            top = parent;
        };
        Self { root: top, cur: top, child: top_rec.field(ObjectCore::FIRST_CHILD).raw(), parent: NONE, found: NONE, seat: -1 }
    }

    /// Records unit `handle` (body `r`) as the found one.
    fn note(&mut self, handle: u32, r: &ObjectRecord) {
        self.found = handle;
        self.seat = r.unit_field(UnitPart::SEAT);
        self.parent = r.field(ObjectCore::PARENT).raw();
    }

    /// `d0690`: moves to the next unit seated under the root and answers
    /// whether it found one. At the root, its own children first (the
    /// first unit among them is the answer; the walk stays at the root
    /// until they are used up), then the children of its first carried unit
    /// child, then of that child's carried siblings, each in sibling order.
    pub fn next(&mut self, t: &ObjectTable) -> bool {
        if self.root == self.cur {
            // `d06ab`..`d0836`: the root's own children.
            while self.child != NONE {
                let at = self.child;
                let r = body(t, at);
                self.child = r.field(ObjectCore::NEXT_SIBLING).raw();
                if is_unit_type(r) {
                    self.note(at, r);
                    return true;
                }
            }
            // `d06e7`..`d0734`: on to the root's first carried unit child.
            let first = body(t, self.root).field(ObjectCore::FIRST_CHILD).raw();
            self.cur = first_carried_unit(t, first);
            if self.cur != NONE {
                self.child = body(t, self.cur).field(ObjectCore::FIRST_CHILD).raw();
            }
        }
        // `d0752`.
        loop {
            if self.root == self.cur || self.cur == NONE {
                return false;
            }
            // `d0768`..`d0770`: the current child's own children.
            while self.child != NONE {
                let at = self.child;
                let r = body(t, at);
                self.child = r.field(ObjectCore::NEXT_SIBLING).raw();
                if is_unit_type(r) {
                    self.note(at, r);
                    return true;
                }
            }
            // `d07aa`..`d0803`: on to its next carried unit sibling.
            let sibling = body(t, self.cur).field(ObjectCore::NEXT_SIBLING).raw();
            self.cur = first_carried_unit(t, sibling);
            if self.cur != NONE {
                self.child = body(t, self.cur).field(ObjectCore::FIRST_CHILD).raw();
            }
        }
    }
}

/// `c6990`: the unit's team. Unless damage flags bit 2 is set: the
/// player's team when the unit has a player, else the actor's when it has an
/// actor, else, for a vehicle (type byte 1), what the units in its seats
/// agree on. `a` is the team of the last unit in a seat the vehicle's
/// definition marks (seat flags bit 11), `b` of the last in another seat;
/// the walk ends early once both are set. The team is `b` when `a` is none
/// or equal to it, else none, and none when `b` is none or no unit is
/// seated.
pub fn team<H: UnitHost>(h: &mut H, unit: Datum) {
    let (player, actor, kind) = {
        let r = rec(h.table(), "team", unit.raw());
        if r.field(ObjectCore::DAMAGE_FLAGS) & 4 != 0 {
            return;
        }
        (r.unit_field(UnitPart::PLAYER), r.unit_field(UnitPart::ACTOR), r.field(ObjectCore::BODY_KIND))
    };
    let team = if !player.is_none() {
        h.player_team(player)
    } else if !actor.is_none() {
        h.actor_team(actor)
    } else if kind != 1 {
        return;
    } else {
        let (mut a, mut b) = (-1i16, -1i16);
        let mut walk = SeatWalk::begin(h.table(), unit.raw());
        if walk.next(h.table()) {
            loop {
                if b != -1 && a != -1 {
                    break;
                }
                if walk.seat != -1 && walk.parent != NONE {
                    let t = h.table();
                    let seated = body(t, walk.found).unit_field(UnitPart::TEAM);
                    let vehicle = body(t, walk.parent).field(ObjectCore::DEFINITION);
                    if h.seat_is_primary(vehicle, walk.seat) {
                        a = seated;
                    } else {
                        b = seated;
                    }
                }
                if !walk.next(h.table()) {
                    break;
                }
            }
        }
        if b != -1 && (b == a || a == -1) { b } else { -1 }
    };
    rec_mut(h.table_mut(), "team", unit.raw()).set_unit_field(UnitPart::TEAM, team);
}
