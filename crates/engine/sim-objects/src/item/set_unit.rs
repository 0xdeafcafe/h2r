//! `10ca80 (eax item; stack: unit)`, `ret 4`: the item taken by a unit or
//! dropped, as a kernel over a [`Callout`] host, transcribed from `h2
//! disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped leaves").
//! The flag refresh `10ccc0` runs as Rust ([`super::flags::refresh`]);
//! every other callee is a guest call at retail's `ESP` (`E-1c`) and
//! registers (`ebx` the objects array, `esi` the item, `edi` its header
//! offset).

use guest_layout::entry::GuestCall;
use guest_layout::{DatumArray, ObjectHeader, ObjectType, points};

use super::flags::refresh;
use super::{ItemPart, STAND_IN};
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::unit_update::fistp;

/// `10ca80`'s frame (`sub esp, 0ch` and four pushes).
pub const FRAME: u32 = 0x1c;

/// The image's words and the guest callees, by address.
pub mod callee {
    /// `bfa40 (item; 0)`: clears the object's unwake pose.
    pub const UNWAKE: u32 = 0x000b_fa40;
    /// `b9d20 (eax item) -> al`: stops a moving item.
    pub const STOP_MOVING: u32 = 0x000b_9d20;
    /// `bef30 (item, 0, 1, 0, 0) -> eax`.
    pub const DETACH: u32 = 0x000b_ef30;
    /// `b8b70 (eax)`.
    pub const STOPPED: u32 = 0x000b_8b70;
    /// `bb950 (eax item; timer, none)`: the item's timer is cleared.
    pub const CLEAR_TIMER: u32 = 0x000b_b950;
    /// `10dad0 (eax item)`.
    pub const ITEM_SETTLE: u32 = 0x0010_dad0;
    /// `a7a60 (eax item)`.
    pub const TAKEN: u32 = 0x000a_7a60;
    /// `15e250 (item, unit)`: the multiplayer notice of a pickup.
    pub const TAKEN_NOTICE: u32 = 0x0015_e250;
    /// `1060a0 (eax item, ecx unit)`: the weapon's unit.
    pub const WEAPON_UNIT: u32 = 0x0010_60a0;
    /// `100f00 (eax item) -> al`: allows a held multiplayer weapon to be kept.
    pub const MAY_KEEP: u32 = 0x0010_0f00;
    /// `a7870 (item)`.
    pub const DROPPED: u32 = 0x000a_7870;
    /// `15e460 (holder)`: the multiplayer notice of a drop.
    pub const DROPPED_NOTICE: u32 = 0x0015_e460;
}

/// The image's words, by address.
pub mod global {
    /// The half word the item's location word takes on pickup.
    pub const PICKUP_WORD: u32 = 0x0046_86c4;
    /// The game globals (`[4e6948]`, the mode at `+8`).
    pub const GAME_GLOBALS: u32 = 0x004e_6948;
    /// The tick rate's record (`[510c54]`: the rate at `+2`, the tick at `+8`).
    pub const TICK_RATE: u32 = 0x0051_0c54;
    /// The seconds a dropped item waits.
    pub const DROP_SECONDS: u32 = 0x0045_dcfc;
    /// The multiplayer globals (`[4e9ae8]`, the index at `+c14`).
    pub const MP_GLOBALS: u32 = 0x004e_9ae8;
    /// The table the index picks from.
    pub const MP_TABLE: u32 = 0x0055_e4d0;
}

pub use callee::*;
pub use global::*;

/// The body flag that says the object is awake with a parent (body `+4` bit 29).
const UNWAKE_BIT: u32 = 1 << 29;
/// The body flag of a moving item (body `+4` bit 0).
const MOVING: u32 = 1;
/// The kept bits of the item flags after a pickup (bits 0 to 4).
const KEEP_AFTER_TAKE: u8 = 0x1f;
/// The game mode of a campaign (`[game globals + 8]`).
const CAMPAIGN_MODE: u32 = 1;
/// Bit 3 of the flags: the item's holder has a player.
const HOLDER_HAS_PLAYER: u8 = 1 << 3;

guest_layout::layout! {
    /// The game globals the mode is read from.
    struct GameGlobals: 0xc {
        /// The game mode.
        MODE mode @ 0x8: u32,
    }
}

guest_layout::layout! {
    /// The tick rate's record.
    struct TickRate: 0xc {
        /// Ticks per second.
        RATE rate @ 0x2: i16,
        /// The game tick now.
        NOW now @ 0x8: u32,
    }
}

guest_layout::layout! {
    /// The multiplayer globals the notice table is indexed from.
    struct MpGlobals: 0xc18 {
        /// The index into the notice table.
        TABLE_INDEX table_index @ 0xc14: u32,
    }
}
/// The bits a pickup sets: held (bit 0) and bit 2.
const TAKE_BITS: u8 = 5;
/// The bits a drop clears: held and its holder has a player (bits 0 and 3).
const DROP_CLEARS: u8 = 0x09;
/// Bit 1 of the flags: held by a second hand.
const SECOND_HAND: u8 = 1 << 1;
/// Bit 6 of the notice flags: the item announces its pickup.
const ANNOUNCES: u8 = 1 << 6;
/// The item's slot in the frame: the holder kept at `E-4`, the wait bits
/// and the whole ticks below it, the keep byte over `unit` at `E+4`.
const HOLDER_SLOT: u32 = 4;
const WAIT_SLOT: u32 = 0xc;
const WHOLE_SLOT: u32 = 8;
const KEEP_SLOT: u32 = 4;
/// `unit` of none, and the timer's `none` argument.
const NONE: u32 = u32::MAX;

/// `10ca80`. `e` is the entry `ESP`. Answers `10ccc0`'s `eax`, which no
/// caller reads.
///
/// Taken (`unit` not none): an awake pose with a parent is unwoken (bit 29
/// of `+4`), bits 0 and 2 of `+12c` set and the holder `+154` the unit; a
/// moving item (bit 0 of `+4`) stops (`b9d20`, `bef30`, `b8b70`); the
/// timer `bb950` clears, the bits 1 and 5..7 of `+12c` clear, the place
/// `+28`/`+2c` goes none and `+2e` takes `[4686c4]`; `10dad0`, `a7a60`;
/// a type 2 item with bit 6 of `+16c` notices (`15e250`), and goes to the
/// unit (`1060a0`). Dropped: in the campaign the timer restarts for
/// `[45dcfc]` seconds (its keep byte over `unit` at `E+4`, cleared for a
/// held multiplayer weapon `100f00` allows unless `+12d` bit 0), the drop
/// tick `+150` is now, bits 0 and 3 clear and the holder goes none;
/// `10dad0`, `a7870`, and a type 2 item with bit 6 of `+16c` and the
/// multiplayer table's word notices (`15e460`, with the old holder at
/// `E-4`). Both end in `10ccc0`.
pub async fn set_unit<H: Callout>(h: &mut H, e: u32, item: u32, unit: u32) -> u32 {
    let objects = h.read_u32(points::OBJECTS.base);
    let idx = (item & 0xffff).wrapping_mul(ObjectHeader::SIZE);
    let data = h.field(objects, DatumArray::DATA);
    let header = data.wrapping_add(idx);
    let body = h.field(header, ObjectHeader::BODY);
    let part = kind_part(body);
    let call = |t: u32| GuestCall::new(t).ebx(objects).esi(item).edi(idx);
    let is_weapon = |h: &H| {
        let kind = h.field(h.field(objects, DatumArray::DATA).wrapping_add(idx), ObjectHeader::KIND);
        1u32.wrapping_shl(u32::from(kind)) & 1 << ObjectType::Weapon as u32 != 0
    };
    if unit != NONE {
        if h.field(body, ObjectCore::BODY_FLAGS) & UNWAKE_BIT != 0
            && item != NONE
            && h.field(body, STAND_IN) != 0xffff
        {
            if h.field(body, ObjectCore::BODY_FLAGS) & UNWAKE_BIT != 0 {
                h.call("item set unit unwake bfa40", call(callee::UNWAKE).eax(item).args([0])).await;
            }
            let f = h.field(body, ObjectCore::BODY_FLAGS);
            h.set_field(body, ObjectCore::BODY_FLAGS, f & !UNWAKE_BIT);
        }
        let b = h.field(part, ItemPart::FLAG_BYTE);
        h.set_field(part, ItemPart::FLAG_BYTE, b | TAKE_BITS);
        h.set_field(part, ItemPart::HOLDER, unit);
        let body2 = h.field(h.field(objects, DatumArray::DATA).wrapping_add(idx), ObjectHeader::BODY);
        let f = h.field(body2, ObjectCore::BODY_FLAGS);
        if f & MOVING != 0 {
            h.set_field(body2, ObjectCore::BODY_FLAGS, f & !MOVING);
            let mut eax = h.call("item set unit b9d20", call(callee::STOP_MOVING).eax(item)).await.eax;
            if eax as u8 != 0 {
                eax = h.call("item set unit bef30", call(callee::DETACH).args([item, 0, 1, 0, 0])).await.eax;
            }
            h.call("item set unit b8b70", call(callee::STOPPED).eax(eax)).await;
        }
        let b = h.field(part, ItemPart::FLAG_BYTE);
        h.set_field(part, ItemPart::FLAG_BYTE, b & !SECOND_HAND);
        h.call("item set unit bb950", call(callee::CLEAR_TIMER).eax(item).args([0, NONE])).await;
        let b = h.field(part, ItemPart::FLAG_BYTE);
        h.set_field(part, ItemPart::FLAG_BYTE, b & KEEP_AFTER_TAKE);
        // The location word: none (`+28`, `+2c`), then the image's half word (`+2e`).
        let location = ObjectCore::LOCATION.at(body);
        h.write_u32(location, NONE);
        h.write_u16(location.wrapping_add(4), 0xffff);
        let w = h.read_u16(global::PICKUP_WORD);
        h.write_u16(location.wrapping_add(6), w);
        h.call("item set unit 10dad0", call(callee::ITEM_SETTLE).eax(item)).await;
        h.call("item set unit a7a60", call(callee::TAKEN).eax(item)).await;
        if is_weapon(h) {
            if h.field(part, ItemPart::NOTICE_FLAGS) & ANNOUNCES != 0 {
                h.call("item set unit 15e250", call(callee::TAKEN_NOTICE).args([item, unit])).await;
            }
            h.call("item set unit 1060a0", call(callee::WEAPON_UNIT).eax(item).ecx(unit)).await;
        }
    } else {
        let mut s = Sse::new();
        let holder = h.field(part, ItemPart::HOLDER);
        h.write_u32(e.wrapping_sub(HOLDER_SLOT), holder);
        let globals = h.read_u32(global::GAME_GLOBALS);
        if h.field(globals, GameGlobals::MODE) == CAMPAIGN_MODE {
            h.write_u8(e.wrapping_add(KEEP_SLOT), 1);
            if h.field(part, ItemPart::FLAG_BYTE) & HOLDER_HAS_PLAYER != 0
                && h.field(header, ObjectHeader::KIND) == ObjectType::Weapon as u8
                && h.call("item set unit 100f00", call(callee::MAY_KEEP).eax(item)).await.eax as u8 != 0
                && h.field(part, ItemPart::FLAG_HIGH) & 1 == 0
            {
                h.write_u8(e.wrapping_add(KEEP_SLOT), 0);
            }
            let ticks = h.read_u32(global::TICK_RATE);
            let rate = f32::from(h.field(ticks, TickRate::RATE));
            let wait = s.mul(rate, h.f32_at(global::DROP_SECONDS));
            h.write_u32(e.wrapping_sub(WAIT_SLOT), wait.to_bits());
            let whole = fistp(wait) as u32;
            h.write_u32(e.wrapping_sub(WHOLE_SLOT), whole);
            let keep = h.read_u32(e.wrapping_add(KEEP_SLOT));
            h.call("item set unit bb950", call(callee::CLEAR_TIMER).eax(item).args([keep, whole])).await;
        }
        let body2 = h.field(h.field(objects, DatumArray::DATA).wrapping_add(idx), ObjectHeader::BODY);
        let now = h.field(h.read_u32(global::TICK_RATE), TickRate::NOW);
        h.set_field(kind_part(body2), ItemPart::DROP_TIME, now);
        let b = h.field(part, ItemPart::FLAG_BYTE);
        h.set_field(part, ItemPart::FLAG_BYTE, b & !DROP_CLEARS);
        h.set_field(part, ItemPart::HOLDER, NONE);
        h.call("item set unit 10dad0", call(callee::ITEM_SETTLE).eax(item)).await;
        h.call("item set unit a7870", call(callee::DROPPED).args([item])).await;
        if is_weapon(h) && h.field(part, ItemPart::NOTICE_FLAGS) & ANNOUNCES != 0 {
            let mp = h.read_u32(global::MP_GLOBALS);
            let at = h.field(mp, MpGlobals::TABLE_INDEX);
            if h.read_u32(global::MP_TABLE.wrapping_add(at.wrapping_mul(4))) != 0 {
                let g = GuestCall::new(callee::DROPPED_NOTICE).ebx(objects).esi(item).edi(item).args([holder]);
                h.call("item set unit 15e460", g).await;
            }
        }
    }
    refresh(h, e.wrapping_sub(FRAME).wrapping_sub(4), item, 0).await
}
