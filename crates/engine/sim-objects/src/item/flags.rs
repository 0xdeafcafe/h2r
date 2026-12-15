//! Four small item functions, as kernels over a [`Callout`] host,
//! transcribed from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Biped leaves"): the drop reset `10c850`, the held test `10cf50`, the
//! first counted item `10ca00` and the flag refresh `10ccc0`. Their callees
//! are guest calls at retail's `ESP` and registers.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;

/// The image's guest callees, by address.
pub mod addr {
    /// `b9b90 (dl 0; object)`, `ret 4`.
    pub const B9B90: u32 = 0x000b_9b90;
    /// `baeb0 (iterator) -> eax body`, `ret 4`: the objects' iterator.
    pub const NEXT: u32 = 0x000b_aeb0;
    /// `15e300`: the multiplayer item's notice.
    pub const NOTICE: u32 = 0x0015_e300;
}

/// `10c850 (ecx item)`; `ret`. `e` is the entry `ESP`; `b9b90` takes `dl` 0
/// (`edx` the objects' data past it). Clears the byte `+13a` and bit 5 of
/// `+12c` after `b9b90`. Answers `b9b90`'s `eax`.
pub async fn drop_reset<H: Callout>(h: &mut H, e: u32, item: u32) -> u32 {
    let body = h.body(Datum(item));
    let data = h.read_u32(h.read_u32(guest_layout::points::OBJECTS.base).wrapping_add(0x44));
    h.enter(e.wrapping_sub(4));
    let g = GuestCall::new(addr::B9B90)
        .eax((item & 0xffff).wrapping_mul(3))
        .ecx(item)
        .edx(data & !0xff)
        .esi(body)
        .args([item]);
    let eax = h.call("item drop reset b9b90", g).await.eax;
    h.write_u8(body.wrapping_add(0x13a), 0);
    let b = h.read_u8(body.wrapping_add(0x12c));
    h.write_u8(body.wrapping_add(0x12c), b & 0xdf);
    eax
}

/// `10cf50 (ecx item) -> al`; `ret`: bit 0 of `+12c` set and bit 1
/// clear. `eax` is the entry's past `al`.
pub fn held<H: Callout>(h: &H, item: u32, eax: u32) -> u32 {
    let b = h.read_u8(h.body(Datum(item)).wrapping_add(0x12c));
    (eax & !0xff) | u32::from(b & 1 != 0 && (b >> 1) & 1 == 0)
}

/// `10ca00 (out: stack 0) -> al`; `ret 4`. `e` is the entry `ESP`. Walks
/// the objects of mask `1c` (`baeb0` over the iterator at `E-10`) for the
/// first whose word `+12e` is above 0, its handle into `[out]`, and
/// answers 1; 0 when there is none.
pub async fn first_counted<H: Callout>(h: &mut H, e: u32, out: u32) -> u32 {
    let it = e.wrapping_sub(0x10);
    h.write_u32(e.wrapping_sub(4), 0x8686_8686);
    h.write_u32(it, 0x1c);
    h.write_u8(it.wrapping_add(4), 1);
    h.write_u16(it.wrapping_add(6), 0);
    h.write_u32(it.wrapping_add(8), u32::MAX);
    h.enter(e.wrapping_sub(0x18));
    let mut first = true;
    loop {
        let g = if first { GuestCall::new(addr::NEXT).eax(it) } else { GuestCall::new(addr::NEXT).ecx(it) };
        first = false;
        let body = h.call("item first counted baeb0", g.ebx(0).args([it])).await.eax;
        h.write_u32(e.wrapping_sub(0x14), body);
        if body == 0 {
            return 0;
        }
        if h.read_u16(body.wrapping_add(0x12e)) as i16 > 0 {
            let handle = h.read_u32(it.wrapping_add(8));
            h.write_u32(out, handle);
            return (out & !0xff) | 1;
        }
    }
}

/// `10ccc0 (eax item)`; `ret`. `e` is the entry `ESP`. Bit 3 of `+12c`
/// follows bit 0 with the object at `+154` holding a player (`+13c`); a
/// type 2 item with bit 6 of `+16c` then goes to `15e300`. Answers `eax`
/// as retail leaves it, which no caller reads.
pub async fn refresh<H: Callout>(h: &mut H, e: u32, item: u32, ecx: u32) -> u32 {
    let objects = h.read_u32(guest_layout::points::OBJECTS.base);
    let data = h.read_u32(objects.wrapping_add(0x44));
    let idx = (item & 0xffff).wrapping_mul(12);
    let body = h.read_u32(data.wrapping_add(idx).wrapping_add(8));
    let flags = h.read_u8(body.wrapping_add(0x12c));
    let mut ecx = ecx & !0xff;
    if flags & 1 != 0 {
        let other = h.read_u32(body.wrapping_add(0x154)) & 0xffff;
        let obody = h.read_u32(data.wrapping_add(other.wrapping_mul(12)).wrapping_add(8));
        ecx = (obody & !0xff) | u32::from(h.read_u32(obody.wrapping_add(0x13c)) != u32::MAX);
    }
    let flags = if ecx as u8 != 0 { flags | 8 } else { flags & 0xf7 };
    h.write_u8(body.wrapping_add(0x12c), flags);
    let kind = h.read_u8(h.read_u32(objects.wrapping_add(0x44)).wrapping_add(idx).wrapping_add(3));
    let ebx = 1u32.wrapping_shl(u32::from(kind));
    if ebx & 4 == 0 {
        return idx;
    }
    let dl = h.read_u8(body.wrapping_add(0x16c)) >> 6;
    if dl & 1 == 0 {
        return idx;
    }
    let data2 = h.read_u32(objects.wrapping_add(0x44));
    h.enter(e.wrapping_sub(0xc));
    let g = GuestCall::new(addr::NOTICE)
        .eax(idx)
        .ecx((data2 & !0xff) | u32::from(kind))
        .edx((body & !0xff) | u32::from(dl))
        .ebx(ebx)
        .esi(item)
        .edi(data);
    h.call("item refresh 15e300", g).await.eax
}
