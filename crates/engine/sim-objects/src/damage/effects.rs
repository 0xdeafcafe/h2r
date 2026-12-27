//! Two damage effect callouts as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage effect
//! callouts"), transcribed from `h2 disasm`: the pending damage `dbfb0`
//! and the section effects `dbc80`. Every callee they make is one
//! [`Callout`] with the registers and stack arguments retail sets.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `dbfb0` | `edi` object, `esi` a vector or 0; stack: three flag bytes; `ret 0c` | `eax` |
//! | `dbc80` | stack: object, word of levels, word of regions; `ret 0c` | `eax` |
//!
//! `dbfb0`'s frame is `0x88` bytes below the entry `ESP` (`e`): the damage
//! record `d6660` fills and `d7b80` applies is the frame itself (`e-88`).
//!
//! `dbc80`'s frame is `0x13e0` bytes, which retail allocates through the
//! stack probe `320560`; the probe leaves its return address at `e-4` and
//! the entry `ecx` at `e-8`, and the kernel writes those two words instead
//! of calling it. With the four pushes, `S = e - 13f0`:
//!
//! | `S+` | Holds |
//! |---|---|
//! | `24` | the `0xc4`-byte placement `b7930` fills and `b7b40` takes: `+1c` the place (`b9dd0`), `+28` and `+34` the body's `+70` and `+7c`, `+40` and `+4c` the orientation (`ba1d0`), `+ac` the regions kept, `+b0` and `+b2` the body's `+e0` and `+e2`, `+b8` 1, `+bc` and `+c0` the body's `+28` and `+2c` |
//! | `e8` | the buffer `1d1a20` fills and `1d1b60` reads |

use guest_layout::entry::GuestCall;
use guest_layout::object::DEPLETED;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{HlmtNewDamageInfo as Information, Obje};

use super::area_object::{Element, ELEMENT_DATA};
use super::guest::IMAGE_ONE;
use super::record::DamageRecord;
use super::section::{BODY_MASK_HIGH, BODY_MASK_LOW};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;

pub const DATA_INIT: u32 = 0x000d_6660;
pub const INSTANCE: u32 = 0x000d_7b80;
pub const LEVELS: u32 = 0x000d_bb40;
pub const REGION_MASK: u32 = 0x000d_b810;
pub const RECORD_BEGIN: u32 = 0x001d_1a20;
pub const RECORD_END: u32 = 0x001d_1b60;
pub const PLACEMENT_NEW: u32 = 0x000b_7930;
pub const PLACE: u32 = 0x000b_9dd0;
pub const ORIENT: u32 = 0x000b_a1d0;
pub const OBJECT_NEW: u32 = 0x000b_7b40;
pub const RELEASE: u32 = 0x001c_3770;

/// The guest functions the two kernels call, for the lift's keep list.
pub const CALLS: &[u32] =
    &[DATA_INIT, INSTANCE, LEVELS, REGION_MASK, RECORD_BEGIN, RECORD_END, PLACEMENT_NEW, PLACE, ORIENT, OBJECT_NEW, RELEASE];

/// The globals tag's pointer: `+144` a block whose `+14` is what the
/// pending damage is.
pub const GLOBALS: u32 = 0x004e_034c;
/// The table of `0xa0`-byte elements a body's physics index names (`+44`
/// its data).
pub const RECORDS: u32 = super::area_object::global::ELEMENTS;
/// The globals tag's block the pending damage is in, and the damage
/// definition it names.
const PENDING_BLOCK: Off<u32> = Off::new(0x144);
const PENDING_DAMAGE: Off<u32> = Off::new(0x14);
/// The return address the stack probe `320560` leaves at `e-4`.
pub const PROBE_RETURN: u32 = 0x000d_bc8a;

/// `dbfb0`'s frame below the entry `ESP`: `sub esp, 88`.
pub const PENDING_FRAME: u32 = 0x88;
/// `dbc80`'s: the probe's `13e0` and four pushes.
pub const EFFECTS_FRAME: u32 = 0x13f0;
const PLACEMENT: u32 = 0x24;
const BUFFER: u32 = 0xe8;

guest_layout::layout! {
    /// The `0xc4`-byte placement `b7930` fills and `b7b40` takes.
    struct Placement: 0xc4 {
        /// The place (`b9dd0`).
        PLACE place @ 0x1c: u32,
        /// The body's forward vector (three words).
        FORWARD forward @ 0x28: [u32; 3],
        /// The body's up vector (three words).
        UP up @ 0x34: [u32; 3],
        /// The orientation `ba1d0` fills, and the vector it is handed.
        ORIENTATION orientation @ 0x40: u32,
        ORIENT_ARGUMENT orient_argument @ 0x4c: u32,
        /// The regions kept.
        KEPT kept @ 0xac: u32,
        /// The body's two masks.
        LEVELS levels @ 0xb0: u16,
        REGIONS regions @ 0xb2: u16,
        /// Set to 1.
        FLAG flag @ 0xb8: u8,
        /// The body's location words.
        LOCATION_FIRST location_first @ 0xbc: u32,
        LOCATION_SECOND location_second @ 0xc0: u32,
    }
}

fn shl(n: u32) -> u32 {
    1u32 << (n & 31)
}

/// `dbfb0 (edi: object, esi: vector or 0; stack: three flag bytes) ->
/// eax`, entered at `e`: nothing for an object whose body has bit 2 of
/// `+10a`, or when the globals name no pending damage (`eax` the body,
/// then all ones). Otherwise the record at `e-88` is filled for it
/// (`d6660`, its word `+7c` all ones first), given a scale of 1.0 (`+54`),
/// the vector's three words (`+8`) when there is one, and flag bits 2, 4,
/// 7 and 11 (`+4`: 2 always, the others by the three bytes), and applied
/// to the object (`d7b80`); `eax` the instance's.
pub async fn pending<H: Callout + Send>(h: &mut H, e: u32, object: u32, vector: u32, flags: [u32; 3]) -> u32 {
    let s = e.wrapping_sub(PENDING_FRAME);
    h.enter(s);
    let body = h.body(Datum(object));
    if h.field(body, ObjectCore::DAMAGE_FLAGS) & DEPLETED != 0 {
        return body;
    }
    let block = h.field(h.read_u32(GLOBALS), PENDING_BLOCK);
    let what = h.field(block, PENDING_DAMAGE);
    if what == u32::MAX {
        return u32::MAX;
    }
    h.set_field(s, DamageRecord::MATERIAL, 0xffff);
    let mut ecx = h.call("damage pending data d6660", GuestCall::new(DATA_INIT).edx(s).args([what])).await.ecx;
    let one = h.read_u32(IMAGE_ONE);
    h.write_u32(DamageRecord::SHARE.at(s), one);
    if vector != 0 {
        for k in 0..3 {
            let v = h.read_u32(vector.wrapping_add(4 * k));
            if k == 1 {
                ecx = v;
            }
            h.write_u32(DamageRecord::OWNER_PLAYER.at(s).wrapping_add(4 * k), v);
        }
    }
    let mut bits = h.field(s, DamageRecord::FLAGS) | 4;
    for (byte, bit) in flags.into_iter().zip([0x10u32, 0x80, 0x800]) {
        bits = if byte & 0xff != 0 { bits | bit } else { bits & !bit };
    }
    h.set_field(s, DamageRecord::FLAGS, bits);
    // dc062: the last flag overwrites CL only. ECX otherwise carries the
    // vector's middle word, or the data initializer's result without a vector.
    let c = GuestCall::new(INSTANCE)
        .eax(s)
        .ecx((ecx & !0xff) | (flags[2] & 0xff))
        .esi(vector)
        .args([s, object, u32::MAX, u32::MAX, u32::MAX, 0]);
    h.call("damage pending instance d7b80", c).await.eax
}

/// `dbc80 (object, levels, regions) -> eax`, entered at `e` with the entry
/// `ecx`: the damage information's sections (`+e0` many) whose bits are
/// in the low words of `levels` and `regions` set those bits of the body's
/// words `+e0` and `+e2`. The regions kept (`db810(object, dbb40(object))`)
/// are read; with the definition's `+38` and the body's record `+b4` both
/// set, the record is opened into the buffer (`1d1a20`). With `levels`'
/// low word set, each of the body's region bytes (`+11a`, a signed offset;
/// `+118 / 10` many) neither `ff` nor kept is cleared to `ff` with its
/// eight-byte entry (after the bytes, `2n` past them) reset, and its bit
/// pended; while bits are pending and the definition's `+40` is set, the
/// lowest names a region whose mask (`db810`) clears them, and an object
/// of the definition's `+40` is made at the body (`b7930`, `b9dd0`,
/// `ba1d0`, `b7b40`) with what the region keeps, its record closed into
/// the buffer (`1d1b60`). Then the object is released (`1c3770`) and the
/// buffer closed against the first record (`1d1b60`), whose `eax` is the
/// answer; the definition when its `+38` is none, all ones when the
/// body's record is.
pub async fn section_effects<H: Callout + Send>(h: &mut H, e: u32, ecx: u32, object: u32, levels: u32, regions: u32) -> u32 {
    h.write_u32(e.wrapping_sub(4), PROBE_RETURN);
    h.write_u32(e.wrapping_sub(8), ecx);
    let s = e.wrapping_sub(EFFECTS_FRAME);
    h.enter(s);
    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let info = h.info(Datum(object));
    if info != 0 {
        let count = h.field(info, Information::DAMAGE_CONSTRAINTS_COUNT);
        let mut i = 0u32;
        while (i as i32) < count {
            let bit = shl(i);
            if bit & (levels & 0xffff) != 0 {
                let v = h.field(body, BODY_MASK_LOW) | bit as u16;
                h.set_field(body, BODY_MASK_LOW, v);
            }
            if bit & (regions & 0xffff) != 0 {
                let v = h.field(body, BODY_MASK_HIGH) | bit as u16;
                h.set_field(body, BODY_MASK_HIGH, v);
            }
            i += 1;
        }
    }
    let lv = h.call("damage effects levels dbb40", GuestCall::new(LEVELS).eax(object)).await.eax;
    let kept = h.call("damage effects regions db810", GuestCall::new(REGION_MASK).args([object, lv])).await.eax;
    if h.field(def, Obje::MODEL).0 == u32::MAX {
        return def;
    }
    let b4 = h.field(body, ObjectCore::PHYSICS);
    if b4 == u32::MAX {
        return u32::MAX;
    }
    let first = record_of(h, b4);
    let buffer = s.wrapping_add(BUFFER);
    h.call("damage effects record begin 1d1a20", GuestCall::new(RECORD_BEGIN).ebx(buffer).args([first])).await;
    if levels & 0xffff != 0 {
        let now = h.body(Datum(object));
        let bytes = now.wrapping_add(i32::from(h.field(now, ObjectCore::REGIONS_OFFSET)) as u32);
        let n = i32::from(h.field(now, ObjectCore::REGIONS_SIZE) as i16) / 10;
        let mut pending = 0u32;
        for i in 0..n.max(0) as u32 {
            let at = bytes.wrapping_add(i);
            if h.read_u8(at) == 0xff || kept & shl(i) != 0 {
                continue;
            }
            h.write_u8(at, 0xff);
            pending |= shl(i);
            let entry = bytes.wrapping_add(2 * n as u32).wrapping_add(8 * i);
            h.write_u8(entry, 0xff);
            h.write_u8(entry.wrapping_add(1), 0);
            h.write_u8(entry.wrapping_add(2), 0);
            h.write_u32(entry.wrapping_add(4), u32::MAX);
        }
        if (pending as i32) > 0 && h.field(def, Obje::CRATE_OBJECT).0 != u32::MAX {
            while pending != 0 {
                let region = (0..n as u32).find(|&i| pending & shl(i) != 0).unwrap_or(u32::MAX);
                let mask = h.call("damage effects regions db810", GuestCall::new(REGION_MASK).args([object, region])).await.eax;
                pending &= !mask;
                spawn(h, s, object, body, def, !mask).await;
            }
        }
    }
    h.call("damage effects release 1c3770", GuestCall::new(RELEASE).args([object, 0])).await;
    h.call("damage effects record end 1d1b60", GuestCall::new(RECORD_END).edi(first).args([buffer])).await.eax
}

/// The `0xa0`-byte record a body's `+b4` names.
fn record_of<H: Callout>(h: &H, b4: u32) -> u32 {
    let data = h.field(h.read_u32(RECORDS), ELEMENT_DATA);
    (b4 & 0xffff).wrapping_mul(Element::SIZE).wrapping_add(data)
}

/// One object of the definition's `+40` made at the body for a region
/// (`dbe50..dbf6f`), the placement at `S+24`.
async fn spawn<H: Callout + Send>(h: &mut H, s: u32, object: u32, body: u32, def: u32, kept: u32) {
    let placement = s.wrapping_add(PLACEMENT);
    let what = h.field(def, Obje::CRATE_OBJECT).0;
    let c = GuestCall::new(PLACEMENT_NEW).esi(placement).args([what, object, 0]);
    h.call("damage effects placement b7930", c).await;
    let location = ObjectCore::LOCATION.at(body);
    let (b2c, b28) = (h.read_u32(location.wrapping_add(4)), h.read_u32(location));
    h.write_u32(Placement::LOCATION_SECOND.at(placement), b2c);
    h.write_u32(Placement::LOCATION_FIRST.at(placement), b28);
    h.set_field(placement, Placement::FLAG, 1);
    h.call("damage effects place b9dd0", GuestCall::new(PLACE).eax(object).esi(Placement::PLACE.at(placement))).await;
    for (from, to) in [(ObjectCore::UP.at(body), Placement::UP.at(placement)), (ObjectCore::FORWARD.at(body), Placement::FORWARD.at(placement))] {
        for k in 0..3 {
            let v = h.read_u32(from.wrapping_add(4 * k));
            h.write_u32(to.wrapping_add(4 * k), v);
        }
    }
    let c = GuestCall::new(ORIENT).eax(object).ecx(Placement::ORIENTATION.at(placement)).args([Placement::ORIENT_ARGUMENT.at(placement)]);
    h.call("damage effects orient ba1d0", c).await;
    let (levels, regions) = (h.field(body, BODY_MASK_LOW), h.field(body, BODY_MASK_HIGH));
    h.set_field(placement, Placement::KEPT, kept);
    h.set_field(placement, Placement::LEVELS, levels);
    h.set_field(placement, Placement::REGIONS, regions);
    let made = h.call("damage effects object new b7b40", GuestCall::new(OBJECT_NEW).args([placement])).await.eax;
    if made == u32::MAX {
        return;
    }
    let b4 = h.field(h.body(Datum(made)), ObjectCore::PHYSICS);
    if b4 == u32::MAX {
        return;
    }
    let record = record_of(h, b4);
    let buffer = s.wrapping_add(BUFFER);
    h.call("damage effects record end 1d1b60", GuestCall::new(RECORD_END).edi(record).args([buffer])).await;
}
