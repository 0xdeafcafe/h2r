//! `10ca80 (eax item; stack: unit)`, `ret 4`: the item taken by a unit or
//! dropped, as a kernel over a [`Callout`] host, transcribed from `h2
//! disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped leaves").
//! The flag refresh `10ccc0` runs as Rust ([`super::flags::refresh`]);
//! every other callee is a guest call at retail's `ESP` (`E-1c`) and
//! registers (`ebx` the objects array, `esi` the item, `edi` its header
//! offset).

use guest_layout::entry::GuestCall;

use super::flags::refresh;
use crate::callout::Callout;
use crate::sse::Sse;
use crate::unit_update::fistp;

/// `10ca80`'s frame (`sub esp, 0ch` and four pushes).
pub const FRAME: u32 = 0x1c;

/// The image's words and the guest callees, by address.
pub mod addr {
    pub const UNWAKE: u32 = 0x000b_fa40;
    pub const B9D20: u32 = 0x000b_9d20;
    pub const BEF30: u32 = 0x000b_ef30;
    pub const B8B70: u32 = 0x000b_8b70;
    pub const BB950: u32 = 0x000b_b950;
    pub const D_10DAD0: u32 = 0x0010_dad0;
    pub const A7A60: u32 = 0x000a_7a60;
    pub const TAKEN_NOTICE: u32 = 0x0015_e250;
    pub const WEAPON_UNIT: u32 = 0x0010_60a0;
    pub const C_100F00: u32 = 0x0010_0f00;
    pub const A7870: u32 = 0x000a_7870;
    pub const DROPPED_NOTICE: u32 = 0x0015_e460;
    /// The half word the item's `+2e` takes on pickup.
    pub const PICKUP_WORD: u32 = 0x0046_86c4;
    /// The game globals (`[4e6948]`, the mode at `+8`).
    pub const GAME_GLOBALS: u32 = 0x004e_6948;
    /// The tick rate's record (`[510c54]`: the rate at `+2`, the tick at `+8`).
    pub const TICK_RATE: u32 = 0x0051_0c54;
    /// The seconds a dropped item waits.
    pub const K_DROP: u32 = 0x0045_dcfc;
    /// The multiplayer globals (`[4e9ae8]`, the index at `+c14`) and the
    /// table it picks from.
    pub const MP_GLOBALS: u32 = 0x004e_9ae8;
    pub const MP_TABLE: u32 = 0x0055_e4d0;
}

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
    let objects = h.read_u32(guest_layout::points::OBJECTS.base);
    let idx = (item & 0xffff).wrapping_mul(12);
    let data = h.read_u32(objects.wrapping_add(0x44));
    let header = data.wrapping_add(idx);
    let body = h.read_u32(header.wrapping_add(8));
    let call = |t: u32| GuestCall::new(t).ebx(objects).esi(item).edi(idx);
    let kind = |h: &H| h.read_u8(h.read_u32(objects.wrapping_add(0x44)).wrapping_add(idx).wrapping_add(3));
    if unit != u32::MAX {
        if (h.read_u32(body.wrapping_add(4)) >> 29) & 1 != 0
            && item != u32::MAX
            && h.read_u16(body.wrapping_add(0x112)) != 0xffff
        {
            if (h.read_u32(body.wrapping_add(4)) >> 29) & 1 != 0 {
                h.call("item set unit unwake bfa40", call(addr::UNWAKE).eax(item).args([0])).await;
            }
            let f = h.read_u32(body.wrapping_add(4));
            h.write_u32(body.wrapping_add(4), f & 0xdfff_ffff);
        }
        let b = h.read_u8(body.wrapping_add(0x12c));
        h.write_u8(body.wrapping_add(0x12c), b | 5);
        h.write_u32(body.wrapping_add(0x154), unit);
        let body2 = h.read_u32(h.read_u32(objects.wrapping_add(0x44)).wrapping_add(idx).wrapping_add(8));
        let f = h.read_u32(body2.wrapping_add(4));
        if f & 1 != 0 {
            h.write_u32(body2.wrapping_add(4), f & !1);
            let mut eax = h.call("item set unit b9d20", call(addr::B9D20).eax(item)).await.eax;
            if eax as u8 != 0 {
                eax = h.call("item set unit bef30", call(addr::BEF30).args([item, 0, 1, 0, 0])).await.eax;
            }
            h.call("item set unit b8b70", call(addr::B8B70).eax(eax)).await;
        }
        let b = h.read_u8(body.wrapping_add(0x12c));
        h.write_u8(body.wrapping_add(0x12c), b & 0xfd);
        h.call("item set unit bb950", call(addr::BB950).eax(item).args([0, u32::MAX])).await;
        let b = h.read_u8(body.wrapping_add(0x12c));
        h.write_u8(body.wrapping_add(0x12c), b & 0x1f);
        h.write_u32(body.wrapping_add(0x28), u32::MAX);
        h.write_u16(body.wrapping_add(0x2c), 0xffff);
        let w = h.read_u16(addr::PICKUP_WORD);
        h.write_u16(body.wrapping_add(0x2e), w);
        h.call("item set unit 10dad0", call(addr::D_10DAD0).eax(item)).await;
        h.call("item set unit a7a60", call(addr::A7A60).eax(item)).await;
        if 1u32.wrapping_shl(u32::from(kind(h))) & 4 != 0 {
            if (h.read_u8(body.wrapping_add(0x16c)) >> 6) & 1 != 0 {
                h.call("item set unit 15e250", call(addr::TAKEN_NOTICE).args([item, unit])).await;
            }
            h.call("item set unit 1060a0", call(addr::WEAPON_UNIT).eax(item).ecx(unit)).await;
        }
    } else {
        let mut s = Sse::new();
        let holder = h.read_u32(body.wrapping_add(0x154));
        h.write_u32(e.wrapping_sub(4), holder);
        if h.read_u32(h.read_u32(addr::GAME_GLOBALS).wrapping_add(8)) == 1 {
            h.write_u8(e.wrapping_add(4), 1);
            if (h.read_u8(body.wrapping_add(0x12c)) >> 3) & 1 != 0
                && h.read_u8(header.wrapping_add(3)) == 2
                && h.call("item set unit 100f00", call(addr::C_100F00).eax(item)).await.eax as u8 != 0
                && h.read_u8(body.wrapping_add(0x12d)) & 1 == 0
            {
                h.write_u8(e.wrapping_add(4), 0);
            }
            let ticks = h.read_u32(addr::TICK_RATE);
            let rate = f32::from(h.read_u16(ticks.wrapping_add(2)) as i16);
            let wait = s.mul(rate, h.f32_at(addr::K_DROP));
            h.write_u32(e.wrapping_sub(0xc), wait.to_bits());
            let whole = fistp(wait) as u32;
            h.write_u32(e.wrapping_sub(8), whole);
            let keep = h.read_u32(e.wrapping_add(4));
            h.call("item set unit bb950", call(addr::BB950).eax(item).args([keep, whole])).await;
        }
        let body2 = h.read_u32(h.read_u32(objects.wrapping_add(0x44)).wrapping_add(idx).wrapping_add(8));
        let now = h.read_u32(h.read_u32(addr::TICK_RATE).wrapping_add(8));
        h.write_u32(body2.wrapping_add(0x150), now);
        let b = h.read_u8(body.wrapping_add(0x12c));
        h.write_u8(body.wrapping_add(0x12c), b & 0xf6);
        h.write_u32(body.wrapping_add(0x154), u32::MAX);
        h.call("item set unit 10dad0", call(addr::D_10DAD0).eax(item)).await;
        h.call("item set unit a7870", call(addr::A7870).args([item])).await;
        if 1u32.wrapping_shl(u32::from(kind(h))) & 4 != 0 && (h.read_u8(body.wrapping_add(0x16c)) >> 6) & 1 != 0 {
            let mp = h.read_u32(addr::MP_GLOBALS);
            let at = h.read_u32(mp.wrapping_add(0xc14));
            if h.read_u32(addr::MP_TABLE.wrapping_add(at.wrapping_mul(4))) != 0 {
                let g = GuestCall::new(addr::DROPPED_NOTICE).ebx(objects).esi(item).edi(item).args([holder]);
                h.call("item set unit 15e460", g).await;
            }
        }
    }
    refresh(h, e.wrapping_sub(FRAME).wrapping_sub(4), item, 0).await
}
