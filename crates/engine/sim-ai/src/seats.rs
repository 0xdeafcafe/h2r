//! The seats of a unit and who sits in them, read from the object bodies: the seat list `c8b80`
//! makes (through `c8a40`) and the occupant `c8f60` finds. The dialogue's vehicle search
//! (`20ea60`), its last-man matcher (`20bbb0`, type 21) and the look's far reach (`263810`) walk
//! them; none calls the guest for them.
//!
//! | Address | Port | What |
//! |---|---|---|
//! | `c8b80` | [`unit_seats`] | `c8a40` from a count of 0: the seats of a unit and of the units it carries |
//! | `c8a40` | [`unit_seats`] | (one level of the walk, [`collect_seats`]) |
//! | `c8f60` | [`seat_occupant`] | the first child of a unit that is a unit in a seat |

use crate::cx::AiCx;
use crate::l2;

/// No object.
const NONE: u32 = u32::MAX;

/// The most seats each caller has `c8b80` list (`mov eax, 40h`; `20ea60` pushes `40h` to `c8a40`).
pub(crate) const SEAT_LIMIT: usize = 0x40;

/// The object kinds that are units, as the bits of `1 << kind` `c8a40` and `c8f60` test
/// (`test dl, 3`): bipeds (0) and vehicles (1).
const SEATED_KINDS: u32 = 0b11;

/// Body offsets the walks read.
const OBJECT_FLAGS: u32 = 0x4;
/// `c8a40` lists a child's seats only while bit 26 of its flags is set.
const CHILD_SEATS_LISTED: u32 = 1 << 26;
const DEFINITION: u32 = 0x0;
const NEXT_SIBLING: u32 = 0xc;
const FIRST_CHILD: u32 = 0x10;
const KIND: u32 = 0xaa;
/// The unit's flags byte; bit 2 marks it dead.
const UNIT_FLAGS: u32 = 0x10a;
const UNIT_DEAD: u8 = 1 << 2;
/// The seat word of a unit that rides in its parent.
const UNIT_SEAT: u32 = 0x1fc;

/// `[0x4e3b44]`: the tag index, 16 bytes a tag with its definition at `+8`.
const TAG_INDEX: u32 = 0x004e_3b44;
/// The unit definition's seat count; its seats are `0xb0` bytes each from the address at `+0x1cc`.
const UNIT_DEFINITION_SEAT_COUNT: u32 = 0x1c8;

/// One seat `c8a40` lists: the unit it belongs to and its index in the unit definition's seats.
/// (`c8a40` also writes the address of the seat's definition, which no caller here reads.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seat {
    pub unit: u32,
    pub seat: u16,
}

/// `c8b80` (`eax` the most entries, `edx` the buffer, stack 0 a unit; `ret 4`), which is
/// `c8a40` from a count of 0: the seats of `unit` and of the units it carries, at most
/// [`SEAT_LIMIT`]. Every caller asks for `0x40` and walks the count it answers.
pub(crate) fn unit_seats(cx: &mut AiCx, unit: u32) -> Vec<Seat> {
    let mut seats = Vec::new();
    collect_seats(cx, unit, SEAT_LIMIT, &mut seats);
    seats
}

/// One level of `c8a40`: a live unit's own seats in order (the unit's kind from its header,
/// `[header+3]`), then the seats of each child whose body kind is a unit's and whose flags list its
/// seats, depth first. Each level stops once `limit` seats are listed.
fn collect_seats(cx: &mut AiCx, unit: u32, limit: usize, seats: &mut Vec<Seat>) {
    if seats.len() >= limit {
        return;
    }
    if is_seated_kind(cx.obj(unit).kind) && l2::body_u8(cx, unit, UNIT_FLAGS) & UNIT_DEAD == 0 {
        let definition = definition(cx, l2::body_u32(cx, unit, DEFINITION));
        let count = cx.mem_u32(definition.wrapping_add(UNIT_DEFINITION_SEAT_COUNT)) as i32;
        for seat in 0..count.max(0) {
            if seats.len() >= limit {
                return;
            }
            seats.push(Seat { unit, seat: seat as u16 });
        }
    }
    if seats.len() >= limit {
        return;
    }
    let mut child = l2::body_u32(cx, unit, FIRST_CHILD);
    while child != NONE {
        if is_seated_kind(l2::body_u8(cx, child, KIND)) && l2::body_u32(cx, child, OBJECT_FLAGS) & CHILD_SEATS_LISTED != 0 {
            collect_seats(cx, child, limit, seats);
        }
        child = l2::body_u32(cx, child, NEXT_SIBLING);
    }
}

/// `c8f60` (`eax` a unit, stack 0 a seat word; `ret 4`): the unit that sits in seat `seat` of
/// `unit`: the first of its children (body `+0x10`, then each one's `+0xc`) whose body kind is a
/// unit's and whose seat word (`+0x1fc`) is `seat`; none when no child is. The children are not
/// checked for life or for the listed flag, and the salt of each handle is not compared.
pub(crate) fn seat_occupant(cx: &AiCx, unit: u32, seat: u16) -> u32 {
    let mut child = l2::body_u32(cx, unit, FIRST_CHILD);
    while child != NONE {
        if is_seated_kind(l2::body_u8(cx, child, KIND)) && l2::body_u16(cx, child, UNIT_SEAT) == seat {
            return child;
        }
        child = l2::body_u32(cx, child, NEXT_SIBLING);
    }
    NONE
}

/// Whether `c8a40` and `c8f60` take an object of `kind` for a unit: `1 << kind` (the shift count
/// taken mod 32, as `shl` takes it) among [`SEATED_KINDS`].
pub(crate) fn is_seated_kind(kind: u8) -> bool {
    (1u32 << (kind & 0x1f)) & SEATED_KINDS != 0
}

/// The definition of the tag `handle` names, as `[[0x4e3b44] + (handle & 0xffff) * 16 + 8]`.
fn definition(cx: &mut AiCx, handle: u32) -> u32 {
    let tags = cx.mem_u32(TAG_INDEX);
    cx.mem_u32(tags.wrapping_add((handle & 0xffff) << 4).wrapping_add(8))
}
