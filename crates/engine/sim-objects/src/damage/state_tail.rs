//! Three callees of a section's state change `da110` as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "State change callees"),
//! transcribed from `h2 disasm`: the spawn `d9e70`, the end `d9ff0` and the
//! region draw `da860`. `da110` runs them as Rust, each at the entry `ESP`
//! its call would have given it.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d9e70` | `esi` owner, `edi` object, `ecx` the byte's word; stack: what, marker, byte; `ret 0c` | none |
//! | `d9ff0` | `eax` object; stack: word; `ret 4` | none |
//! | `da860` | stack: information, entry, word, mask; `ret 10` | none |
//!
//! `d9e70`'s frame is `0x100` bytes below the entry `ESP` (`e`); the area
//! record it builds and hands to `d6660`, `ba300` and `d6c80` is the
//! `0x88` bytes at `e-f8`, `b8d30`'s buffer at `e-70`.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{
    Hlmt, HlmtNewDamageInfo as Information, HlmtNewDamageInfoDamageConstraints as Constraint,
    HlmtNewDamageInfoDamageSectionsInstantResponses as State, HlmtVariants, HlmtVariantsObjects, Obje,
};

use super::guest::IMAGE_ONE;
use super::record::DamageRecord;
use super::section::draw;
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// The guest functions the kernels call.
pub mod callee {
    /// `b8d30`: the object's marker.
    pub const MARKER: u32 = 0x000b_8d30;
    /// `d6660`: fills an area record for a damage definition.
    pub const DATA_INIT: u32 = 0x000d_6660;
    /// `ba300`: the place of an object (a point and vectors).
    pub const PLACE: u32 = 0x000b_a300;
    /// `d6c80`: the area pass.
    pub const AREA: u32 = 0x000d_6c80;
    /// `d6bc0`: destroys a child.
    pub const DESTROYED: u32 = 0x000d_6bc0;
}

pub use callee::*;

/// The body flags bit 26 a child needs to be destroyed by `d9ff0`.
const TAKES_PARENT_DAMAGE: u32 = 1 << 26;
/// Where `b8d30`'s buffer lies in `d9e70`'s frame, and the area record.
const SPAWN_MARKER_BUFFER: u32 = 0x90;
const SPAWN_RECORD: u32 = 8;
/// `ba300`'s output in `d9e70`'s frame: the point (three words), then
/// three words of a vector.
const PLACE_POINT: u32 = 0xf0;
const PLACE_VECTOR: u32 = 0xcc;
/// The owner block's words: the player, the object and the team.
const OWNER_PLAYER: Off<u32> = Off::new(0);
const OWNER_OBJECT: Off<u32> = Off::new(4);
const OWNER_TEAM: Off<u32> = Off::new(8);

/// The guest functions the three kernels call, for the lift's keep list.
pub const CALLS: &[u32] = &[MARKER, DATA_INIT, PLACE, AREA, DESTROYED];

/// The frames below the entry `ESP`: `d9e70` `sub esp, f8` and two
/// pushes, `d9ff0` `sub esp, 14` and four, `da860` `sub esp, 8` and four.
pub const SPAWN_FRAME: u32 = 0x100;
pub const END_FRAME: u32 = 0x24;
pub const REGIONS_FRAME: u32 = 0x18;

fn shl(n: u32) -> u32 {
    1u32 << (n & 31)
}

/// `d9e70 (esi: owner, edi: object, ecx: byte's word; stack: what,
/// marker, byte)`, entered at `e`: unless the marker (neither all ones nor
/// 0) is missing on the object (`b8d30` answers 0 in `ax`), an area
/// record at `e-f8` is filled for `what` (`d6660`), given the owner's
/// three words, the byte, a scale of 1.0 and the object's place
/// (`ba300`), and applied around the object by the area pass `d6c80`.
#[allow(clippy::too_many_arguments)]
pub async fn spawn<H: Callout + Send>(h: &mut H, e: u32, owner: u32, object: u32, ecx: u32, what: u32, marker: u32, byte: u8) {
    let f = e.wrapping_sub(SPAWN_FRAME);
    h.enter(f);
    let c = GuestCall::new(MARKER).ecx(ecx & !0xff).ebx(f.wrapping_add(SPAWN_MARKER_BUFFER)).args([object, marker, 1]);
    let found = h.call("damage state spawn marker b8d30", c).await.eax as u16;
    if marker != u32::MAX && marker != 0 && found == 0 {
        return;
    }
    let record = f.wrapping_add(SPAWN_RECORD);
    h.set_field(record, DamageRecord::MATERIAL, 0xffff);
    h.call("damage state spawn data d6660", GuestCall::new(DATA_INIT).edx(record).args([what])).await;
    let (a, c, b) = (h.field(owner, OWNER_PLAYER), h.field(owner, OWNER_TEAM), h.field(owner, OWNER_OBJECT));
    let one = h.read_u32(IMAGE_ONE);
    h.write_u32(DamageRecord::OWNER_PLAYER.at(record), a);
    h.write_u32(DamageRecord::OWNER_TEAM.at(record), c);
    h.set_field(record, DamageRecord::TEAM_BYTE, byte);
    h.write_u32(DamageRecord::OWNER_OBJECT.at(record), b);
    h.write_u32(DamageRecord::SHARE.at(record), one);
    h.call("damage state spawn place ba300", GuestCall::new(PLACE).eax(DamageRecord::PLACE.at(record)).ecx(object)).await;
    // The place's point and vectors copied where the area pass reads them.
    let place = f.wrapping_add(PLACE_POINT);
    let (x, y, z) = (h.read_u32(place), h.read_u32(place.wrapping_add(4)), h.read_u32(place.wrapping_add(8)));
    let (point, near, area_point) = (DamageRecord::POINT.at(record), DamageRecord::TO_NEAR.at(record), DamageRecord::AREA_POINT.at(record));
    let vector = f.wrapping_add(PLACE_VECTOR);
    h.write_u32(point.wrapping_add(8), z);
    h.write_u32(area_point.wrapping_add(8), z);
    let w = h.read_u32(vector);
    h.write_u32(near, w);
    h.write_u32(point, x);
    h.write_u32(point.wrapping_add(4), y);
    h.write_u32(area_point, x);
    let w = h.read_u32(vector.wrapping_add(4));
    h.write_u32(area_point.wrapping_add(4), y);
    let v = h.read_u32(vector.wrapping_add(8));
    h.write_u32(near.wrapping_add(4), w);
    h.write_u32(near.wrapping_add(8), v);
    h.write_u32(DamageRecord::SKIPPED_OBJECT.at(record), object);
    h.call("damage state spawn area d6c80", GuestCall::new(AREA).args([record, u32::MAX])).await;
}

/// `d9ff0 (eax: object; stack: word)`, entered at `e`: the object's
/// definition `+38` names a second definition whose blocks (`+50` many of
/// `0x38` bytes at `+54`) list entries (`+1c` many of `0x10` bytes at
/// `+20`); each entry keyed by `word` with a tag (`+0c`) destroys
/// (`d6bc0`) every child of the object with that tag whose body has bit
/// 26 of `+4`.
pub async fn end<H: Callout + Send>(h: &mut H, e: u32, object: u32, word: u32) {
    h.enter(e.wrapping_sub(END_FRAME));
    let body = h.body(Datum(object));
    let second = h.field(h.definition(h.field(body, ObjectCore::DEFINITION).0), Obje::MODEL).0;
    if second == u32::MAX {
        return;
    }
    let def = h.definition(second);
    let n = h.field(def, Hlmt::VARIANTS_COUNT);
    for j in 0..n.max(0) as u32 {
        let block = h.field(def, Hlmt::VARIANTS).wrapping_add(j.wrapping_mul(HlmtVariants::SIZE));
        let m = h.field(block, HlmtVariants::OBJECTS_COUNT);
        for k in 0..m.max(0) as u32 {
            let at = h.field(block, HlmtVariants::OBJECTS).wrapping_add(k.wrapping_mul(HlmtVariantsObjects::SIZE));
            if h.field(at, HlmtVariantsObjects::PARENT_MARKER) != word {
                continue;
            }
            let tag = h.field(at, HlmtVariantsObjects::OBJECT).0;
            if tag == u32::MAX {
                continue;
            }
            let mut child = h.field(body, ObjectCore::FIRST_CHILD).0;
            while child != u32::MAX {
                let cb = h.body(Datum(child));
                let flags = h.field(cb, ObjectCore::BODY_FLAGS);
                let next = h.field(cb, ObjectCore::NEXT_SIBLING).0;
                if flags & TAKES_PARENT_DAMAGE != 0 && h.field(cb, ObjectCore::DEFINITION).0 == tag {
                    h.call("damage state end destroyed d6bc0", GuestCall::new(DESTROYED).args([child])).await;
                }
                child = next;
            }
        }
    }
}

/// One region's weight: its `+0c` when the word lacks its bit and its key
/// (`+8`) is the state's `+3c`.
fn weight<H: Callout>(h: &H, list: u32, entry: u32, word: u32, i: u32) -> Option<f32> {
    let at = list.wrapping_add(i.wrapping_mul(Constraint::SIZE));
    (word & shl(i) == 0 && h.field(at, Constraint::DAMAGE_CONSTRAINT_GROUP_NAME) == h.field(entry, State::CONSTRAINT_GROUP_NAME))
        .then(|| h.field(at, Constraint::GROUP_PROBABILITY_SCALE))
}

/// `da860 (information, entry, word, mask)`, entered at `e`: the regions
/// (`+e0` many of `0x14` bytes at `+e4`) open to the state sum their
/// weights; a draw of the shared stream scales the sum, and the first
/// region whose running weight reaches it sets its bit in the mask. The
/// sum runs four regions a step while four remain (`x + sum`), the draw is
/// on the x87 at 53 bits and stored as an `f32` over the information's
/// argument slot.
#[expect(clippy::assign_op_pattern, reason = "Retail adds each weight before the running sum; preserve floating-point operand and NaN payload order.")]
pub fn regions<H: Callout>(h: &mut H, e: u32, info: u32, entry: u32, word: u32, mask: u32) {
    h.enter(e.wrapping_sub(REGIONS_FRAME));
    for (k, v) in [info, entry, word, mask].into_iter().enumerate() {
        h.write_u32(e.wrapping_add(4 + 4 * k as u32), v);
    }
    let word = word & 0xffff;
    let mut sum = 0.0f32;
    let mut i = 0u32;
    let n = h.field(info, Information::DAMAGE_CONSTRAINTS_COUNT);
    if n >= 4 {
        let list = h.field(info, Information::DAMAGE_CONSTRAINTS);
        loop {
            for j in i..i + 4 {
                if let Some(x) = weight(h, list, entry, word, j) {
                    sum = x + sum;
                }
            }
            i += 4;
            if !((i as i32) < n - 3) {
                break;
            }
        }
    }
    let n = h.field(info, Information::DAMAGE_CONSTRAINTS_COUNT);
    if (i as i32) < n {
        let list = h.field(info, Information::DAMAGE_CONSTRAINTS);
        while (i as i32) < n {
            if let Some(x) = weight(h, list, entry, word, i) {
                sum = x + sum;
            }
            i += 1;
        }
    }
    let goal = (draw(h) * f64::from(sum)) as f32;
    h.put_f32(e.wrapping_add(4), goal);
    let n = h.field(info, Information::DAMAGE_CONSTRAINTS_COUNT);
    if n <= 0 {
        return;
    }
    let list = h.field(info, Information::DAMAGE_CONSTRAINTS);
    let mut acc = 0.0f32;
    for c in 0..n as u32 {
        if let Some(x) = weight(h, list, entry, word, c) {
            acc += x;
            if acc >= goal {
                let v = h.read_u16(mask) | shl(c) as u16;
                h.write_u16(mask, v);
                return;
            }
        }
    }
}
