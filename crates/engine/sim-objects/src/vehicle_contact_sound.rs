//! The vehicle's contact sound and slip update `f6670`, as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Vehicle contact effects"),
//! transcribed from `h2 disasm`. Every guest callee stays one [`Callout`]
//! with the registers and stack arguments retail sets; the frame is
//! retail's, so a callee handed a pointer into it (the iterator state, the
//! marker block, the point `182800` and `168f40` read) sees what retail
//! wrote there.
//!
//! `f6670 (stack: object, flag byte)`; `ret 8`; `al` is whether a sound
//! level changed (the object is woken with `bba20`). A definition whose
//! `+2ac` has bit 0 set skips the loop. Otherwise the contact records of
//! the body (at `+12a`, `+118`, `+11a`) are walked with the iterator
//! `1dceb0`; each step asks `b8d30` for the marker, looks up the
//! definition's block of `0x4c`-byte rows (`+2f0` count, `+2f4` rows) for
//! the iterator's id, and from the row or the iterator's own vectors makes
//! a level (the body's `+390` and `+398` bytes, quantised by `11f470`, per
//! iterator index). The level is chosen by the byte at `+390 + index`
//! (`0xff` is one), the body's attached handle (`+b4`, through `182800`)
//! or `168f40`. With the flag, the level of every fourth tick is kept.
//! After the loop the largest slip, scaled, is played on the object
//! (`189060`) when the definition names a sound (`+288`).
//!
//! The frame is `0xec` bytes of locals and three saved registers; `t`
//! below is `ESP` after the saved registers, and a retail `[esp + x]` there
//! is `t + x` (`t + x - 4` once `ebp` is pushed for the loop, and each
//! pushed argument moves it a further four bytes).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::damage::guest::ONE;
use crate::sse::Sse;

const NONE: u32 = u32::MAX;

/// Bytes of the frame below the entry's `ESP`: `0xec` of locals and three
/// saved registers.
pub const FRAME_BYTES: u32 = 0xf8;

/// The guest functions, globals and constants.
pub mod addr {
    pub const ITERATOR: u32 = 0x001d_ceb0;
    pub const MARKER: u32 = 0x000b_8d30;
    pub const SHAPE: u32 = 0x0018_2800;
    pub const PROBE: u32 = 0x0016_8f40;
    pub const QUANTISE: u32 = 0x0011_f470;
    pub const SOUND: u32 = 0x0018_9060;
    pub const WAKE: u32 = 0x000b_ba20;
    /// The clock record's pointer; its `+8` is the tick.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The pointer to the table `182800` reads (rows of `0xa0` bytes at
    /// `[+44]`).
    pub const ROWS: u32 = 0x0051_e9b8;
    /// The values `189060` is handed in `eax` and `ecx`.
    pub const SOUND_EAX: u32 = 0x0046_87a8;
    pub const SOUND_ECX: u32 = 0x0046_8788;
    pub const K_BYTE: u32 = 0x0045_dbb4;
    pub const K_MEAN: u32 = 0x0045_dbbc;
    pub const K_FLOOR: u32 = 0x0044_ae90;
    pub const K_SLIP: u32 = 0x0045_e588;
}
use addr::*;

/// `f6670`'s effect on its frame and the body; the byte it returns.
pub async fn contact_sound<H: Callout>(h: &mut H, entry: u32, object: u32, flag: u32) -> u8 {
    let t = entry.wrapping_sub(FRAME_BYTES);
    h.enter(t);
    let l = move |o: u32| t.wrapping_add(o);
    let flag = flag as u8 != 0;

    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let tag = h.read_u32(body);
    let word_12a = h.read_u16(body.wrapping_add(0x12a)) as i16;
    let def = h.definition(tag);
    let rec = body.wrapping_add(i32::from(word_12a) as u32);
    h.write_u8(l(0x0e), 0);
    h.write_u32(l(0x24), def);
    h.write_u32(l(0x58), rec);

    if h.read_u8(def.wrapping_add(0x2ac)) & 1 == 0 {
        walk(h, t, object, body, rec, flag).await;
    }

    // The flag sets or clears bit 0 of the body's `+349`.
    let byte = h.read_u8(body.wrapping_add(0x349));
    h.write_u8(body.wrapping_add(0x349), if flag { byte | 1 } else { byte & 0xfe });
    h.read_u8(l(0x0e))
}

/// `f6670`'s loop and what follows it (`f66ce`..`f6b8c`).
async fn walk<H: Callout>(h: &mut H, t: u32, object: u32, body: u32, rec: u32, flag: bool) {
    let l = move |o: u32| t.wrapping_add(o);
    let def = h.read_u32(l(0x24));
    let w118 = i32::from(h.read_u16(body.wrapping_add(0x118)) as i16);
    let w11a = i32::from(h.read_u16(body.wrapping_add(0x11a)) as i16);
    // `imul 66666667h; sar 2; add sign`: the signed division by ten.
    let records = body.wrapping_add(w11a as u32).wrapping_add(((w118 / 10) as u32).wrapping_mul(2));
    let record_def = h.definition(h.read_u32(rec.wrapping_add(0x68)));

    // The iterator state at `l(5c)`.
    h.write_u32(l(0x5c), NONE);
    h.write_u32(l(0x64), 0);
    h.write_u32(l(0x68), 0);
    h.write_u32(l(0x6c), 0);
    h.write_u32(l(0x7c), NONE);
    for at in [0x80, 0x82, 0x84, 0x86] {
        h.write_u16(l(at), 0xffff);
    }
    h.write_u32(l(0x14), 0);
    h.write_u32(l(0x54), records);
    h.write_u8(l(0x0f), 0);
    let mut more = h
        .call("vehicle sound iterator 1dceb0", GuestCall::new(ITERATOR).eax(l(0x5c)).edx(record_def))
        .await
        .eax
        & 0xff
        != 0;

    while more {
        step(h, t, object, body, def, flag).await;
        let rec_tag = h.read_u32(h.read_u32(l(0x58)).wrapping_add(0x68));
        let d = h.definition(rec_tag);
        more = h.call("vehicle sound iterator 1dceb0", GuestCall::new(ITERATOR).eax(l(0x5c)).edx(d)).await.eax & 0xff != 0;
    }

    // After the loop `ebp` is none: the definition's sound.
    let sound = h.read_u32(h.read_u32(l(0x24)).wrapping_add(0x288));
    if sound != NONE {
        let mut s = Sse::new();
        let (floor, slip) = (h.f32_at(K_FLOOR), h.f32_at(l(0x14)));
        if s.above(slip, floor) && flag {
            let d = s.sub(slip, floor);
            let x0 = s.mul(d, h.f32_at(K_SLIP));
            let zero = 0.0f32;
            if s.above(zero, x0) {
                h.put_f32(l(0x14), zero);
            } else {
                let one = h.f32_at(ONE);
                h.put_f32(l(0x14), one);
                if !s.above(x0, one) {
                    h.put_f32(l(0x14), x0);
                }
            }
            let value = h.read_u32(l(0x14));
            let (eax, ecx) = (h.read_u32(SOUND_EAX), h.read_u32(SOUND_ECX));
            // `f6af7`: `ebx` holds the sound, which `189060` reads (it hands
            // it to `189010` and `189340`).
            let g = GuestCall::new(SOUND).eax(eax).ecx(ecx).ebx(sound).args([object, NONE, value]);
            h.call("vehicle sound play 189060", g).await;
            h.write_u8(l(0x0e), 1);
        }
    }
    if h.read_u8(l(0x0f)) != 0 {
        h.call("vehicle sound wake bba20", GuestCall::new(WAKE).eax(object)).await;
    }
}

/// One iteration of the loop (`f6770`..`f6ac6`), `ebp` being the
/// iterator's index.
async fn step<H: Callout>(h: &mut H, t: u32, object: u32, body: u32, def: u32, flag: bool) {
    let l = move |o: u32| t.wrapping_add(o);
    let idx = h.read_u32(l(0x7c));
    let at = |base: u32| body.wrapping_add(idx).wrapping_add(base);
    let (one, k_byte) = (h.f32_at(ONE), h.f32_at(K_BYTE));
    let mut s = Sse::new();

    // The level the byte at `+398` holds: one for `ff`.
    let b = h.read_u8(at(0x398));
    let x0 = if b == 0xff { one } else { s.mul(f32::from(b), k_byte) };
    let marker = h.read_u32(l(0x5c));
    h.put_f32(l(0x1c), x0);
    let found = h
        .call(
            "vehicle sound marker b8d30",
            GuestCall::new(addr::MARKER).ecx(object & !0xff).ebx(l(0x88)).args([object, marker, 1]),
        )
        .await
        .eax;
    if found as u16 == 1 && marker != 0 {
        level(h, t, object, body, def, flag, idx).await;
    }
}

/// The body of a step once the marker is found (`f67d0`..`f6ac6`).
async fn level<H: Callout>(h: &mut H, t: u32, object: u32, body: u32, def: u32, flag: bool, idx: u32) {
    let l = move |o: u32| t.wrapping_add(o);
    let at = |base: u32| body.wrapping_add(idx).wrapping_add(base);
    let (one, k_byte) = (h.f32_at(ONE), h.f32_at(K_BYTE));

    // The row of the definition's block with the iterator's id: a row
    // whose `+48` is set and whose byte of the record is under its `+42`
    // takes the iterator's second vector instead of its first.
    let count = h.read_u32(def.wrapping_add(0x2f0)) as i32;
    let mut special = false;
    if count > 0 {
        let rows = h.read_u32(def.wrapping_add(0x2f4));
        let id = h.read_u32(l(0x60));
        for k in 0..count as u32 {
            let row = rows.wrapping_add(0x4c * k);
            if h.read_u32(row.wrapping_add(0x44)) == id && h.read_u32(row.wrapping_add(0x48)) != NONE {
                let index = h.read_u32(row.wrapping_add(0x48));
                let rec = h.read_u32(l(0x54));
                let byte = h.read_u8(rec.wrapping_add(index.wrapping_mul(8)).wrapping_add(1)) as i8;
                special = i16::from(byte) >= h.read_u16(row.wrapping_add(0x42)) as i16;
                break;
            }
        }
    }
    let (x0, x1) = if special {
        let first = h.f32_at(l(0x78));
        let x0 = h.f32_at(l(0x70));
        h.put_f32(l(0x28), first);
        (x0, h.f32_at(l(0x74)))
    } else {
        let first = h.f32_at(l(0x6c));
        let x0 = h.f32_at(l(0x64));
        h.put_f32(l(0x28), first);
        (x0, h.f32_at(l(0x68)))
    };
    let marker_set = h.read_u16(l(0x88)) != 0;

    // The point `p = (iterator `+8c` vector) + (body `+7c` vector) * x0`
    // at `l(2c)`, and the vector `-(x1) * (body vector)` at `l(38)`.
    let mut s = Sse::new();
    let (a, b, c) = (h.read_u32(l(0xe8)), h.read_u32(l(0xec)), h.read_u32(l(0xf0)));
    h.write_u32(l(0x2c), a);
    h.write_u32(l(0x30), b);
    let v = body.wrapping_add(0x7c);
    let (vx, vy, vz) = (h.read_u32(v), h.read_u32(v.wrapping_add(4)), h.read_u32(v.wrapping_add(8)));
    h.put_f32(l(0x18), x1);
    h.write_u32(l(0x38), vx);
    let mut y1 = h.f32_at(l(0x38));
    h.write_u32(l(0x34), c);
    let mut y2;
    {
        let m = s.mul(y1, x0);
        let sum = s.add(m, h.f32_at(l(0x2c)));
        h.write_u32(l(0x3c), vy);
        h.put_f32(l(0x2c), sum);
        y2 = h.f32_at(l(0x3c));
        let m2 = s.mul(y2, x0);
        let sum2 = s.add(m2, h.f32_at(l(0x30)));
        h.write_u32(l(0x40), vz);
        h.put_f32(l(0x30), sum2);
        let y3 = h.f32_at(l(0x40));
        let m3 = s.mul(y3, x0);
        let sum3 = s.add(m3, h.f32_at(l(0x34)));
        h.put_f32(l(0x34), sum3);
        let neg = s.sub(0.0, h.f32_at(l(0x18)));
        y1 = s.mul(y1, neg);
        y2 = s.mul(y2, neg);
        let y3 = s.mul(y3, neg);
        h.put_f32(l(0x38), y1);
        h.put_f32(l(0x3c), y2);
        h.put_f32(l(0x40), y3);
    }

    // The level into `l(10)`, then `xmm1` is it (or one).
    let x1: f32;
    if marker_set {
        h.put_f32(l(0x10), 0.0);
        x1 = h.f32_at(l(0x10));
    } else {
        let mut ticks_skip = false;
        if flag {
            let clock = h.read_u32(CLOCK);
            let sum = h.read_u32(clock.wrapping_add(8)).wrapping_add(idx) as i32;
            // `and 80000003h; jns; dec; or -4; inc`: the signed remainder.
            ticks_skip = sum % 4 != 0;
        }
        if ticks_skip {
            let b = h.read_u8(at(0x390));
            if b == 0xff {
                x1 = one;
            } else {
                let v = s.mul(f32::from(b), k_byte);
                h.put_f32(l(0x10), v);
                x1 = h.f32_at(l(0x10));
            }
        } else {
            let value = fresh_level(h, t, object, body, idx).await;
            h.put_f32(l(0x10), value);
            let v = h.read_u32(l(0x10));
            let q = h.call("vehicle sound quantise 11f470", GuestCall::new(QUANTISE).args([0, 0x3f80_0000, v])).await.eax;
            h.write_u8(at(0x390), q as u8);
            x1 = h.f32_at(l(0x10));
        }
    }

    // The slip: `level - mean`, the largest is kept at `l(14)`.
    let mut s = Sse::new();
    let x2 = h.f32_at(l(0x1c));
    let d = s.sub(x1, x2);
    if s.above(d, h.f32_at(l(0x14))) {
        h.put_f32(l(0x14), d);
    }
    let mut x1 = x1;
    if flag {
        let sum = s.add(x1, x2);
        x1 = s.mul(sum, h.f32_at(K_MEAN));
    }
    h.put_f32(l(0x20), x1);
    let v = h.read_u32(l(0x20));
    let q = h.call("vehicle sound quantise 11f470", GuestCall::new(QUANTISE).args([0, 0x3f80_0000, v])).await.eax;
    let q = q as u8;
    let old = h.read_u8(at(0x398));
    if old != q {
        h.write_u8(l(0x0f), 1);
        h.write_u8(at(0x398), q);
    }
}

/// `f6970`..`f6a3d`: the level from the body's attached handle (`+b4`,
/// when it names a live row of the table at `[51e9b8]` whose `+9c` is set
/// and `182800` accepts the point at `l(2c)`) as the fraction along its
/// span, else from `168f40` (one when it answers, zero when not).
async fn fresh_level<H: Callout>(h: &mut H, t: u32, object: u32, body: u32, _idx: u32) -> f32 {
    let l = move |o: u32| t.wrapping_add(o);
    let handle = h.read_u32(body.wrapping_add(0xb4));
    if handle != NONE {
        let table = h.read_u32(h.read_u32(ROWS).wrapping_add(0x44));
        let row = table.wrapping_add((handle & 0xffff).wrapping_mul(0xa0));
        let live = h.read_u32(row.wrapping_add(4)) >> 5 & 1 != 0;
        let shape = h.read_u32(row.wrapping_add(0x9c));
        if live && shape != 0 {
            let ok = h.call("vehicle sound shape 182800", GuestCall::new(SHAPE).eax(l(0x2c)).edx(NONE).esi(shape)).await.eax & 0xff != 0;
            if ok {
                let mut s = Sse::new();
                let (x0, x1, x2) = (h.f32_at(l(0x18)), h.f32_at(l(0x28)), h.f32_at(l(0x44)));
                let mut x2 = s.mul(x2, x0);
                let x0 = s.sub(x0, x1);
                x2 = s.sub(x2, x1);
                let one = h.f32_at(ONE);
                x2 = s.div(x2, x0);
                let x0 = s.sub(one, x2);
                let zero = 0.0f32;
                // `comiss 0, x0; jbe`: below zero is zero; `comiss x0, one;
                // jbe`: over one is one.
                return if s.above(zero, x0) {
                    zero
                } else if s.above(x0, one) {
                    one
                } else {
                    x0
                };
            }
        }
    }
    let hit = h.call("vehicle sound probe 168f40", GuestCall::new(PROBE).args([0x8c2d, l(0x2c), object, NONE])).await.eax & 0xff != 0;
    if hit { h.f32_at(ONE) } else { 0.0 }
}
