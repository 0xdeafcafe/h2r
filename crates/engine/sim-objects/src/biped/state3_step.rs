//! The biped's state 3 step `e0ef0`, as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 7a bodies"),
//! transcribed from `h2 disasm`. Every guest callee stays one [`Callout`]
//! with the registers and stack arguments retail sets; the frame is
//! retail's, so a callee handed a pointer into it (the cluster out word, the
//! centroid vectors) reads what retail wrote there.
//!
//! `e0ef0 (stack: object)`; `ret 4`; `al` is whether the step ran. It
//! branches on the body's state byte (`+34b`):
//!
//! | State | Does |
//! |---|---|
//! | 0 | the unit's idle gates (`e4050`, `1ecef0`), the definition and animation gates (`138fa0`, `10f720`), then the entry: state 1, the settle `b9b90`, the animation start `e16b0`, the contact's cluster (`1ed430`, `183c60`) and the impulses along the body's records (`1d1010`) |
//! | 1 | when the debug byte `[5107ec]` is clear and the flags `+c1` set, state 2 and the wake `b77d0` with the request `1c3770`; else the periodic `e1a80` and `e0e00` |
//! | other | `e18d0` unless `+c1` has bit 0 set |
//!
//! The result is the byte retail keeps in its argument slot (`res` below).
//! The frame is `0x4c` bytes of locals and three saved registers (`edi` is
//! pushed on the entry path); `a` below is `ESP` after the three, and a
//! retail `[esp + x]` there is `a + x` (`a + x - p` with `p` bytes pushed
//! since).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::x80::f32_from_f80;
use crate::xmm::Xmm;

const NONE: u32 = u32::MAX;

/// Bytes of the frame below the entry's `ESP`: `0x4c` of locals, three
/// saved registers and `edi`.
pub const FRAME_BYTES: u32 = 0x5c;

/// The guest functions and globals.
pub mod addr {
    pub const POST_STATE_GATE: u32 = 0x000e_4050;
    pub const UNIT_GATE: u32 = 0x001e_cef0;
    pub const STATE_GATE: u32 = 0x0013_8fa0;
    pub const ANIMATION_READY: u32 = 0x0010_f720;
    pub const SETTLE: u32 = 0x000b_9b90;
    pub const ANIMATION_START: u32 = 0x000e_16b0;
    pub const CLUSTER: u32 = 0x001e_d430;
    pub const CLUSTER_OBJECT: u32 = 0x0018_3c60;
    pub const RANDOM_RANGE: u32 = 0x0002_59d0;
    pub const RECORD_WEIGHT: u32 = 0x001d_0bb0;
    pub const NORMALISE: u32 = 0x0003_0bf0;
    pub const IMPULSE: u32 = 0x001d_1010;
    pub const RECORD_INDEX: u32 = 0x000b_67a0;
    pub const FALLBACK: u32 = 0x000e_18d0;
    pub const PERIODIC: u32 = 0x000e_1a80;
    pub const TICK: u32 = 0x000e_0e00;
    pub const WAKE: u32 = 0x000b_77d0;
    pub const REQUEST: u32 = 0x001c_3770;
    pub const DEBUG_BYTES: u32 = 0x0051_07ec;
    pub const CLOCK: u32 = 0x0051_0c54;
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    pub const ROWS: u32 = 0x0051_e9b8;
    pub const COUNTER: u32 = 0x004e_6948;
    pub const WAKE_VECTOR: u32 = 0x0046_87a4;
    pub const UNIT_VECTOR: u32 = 0x0046_8788;
    pub const OFFSET_VECTOR: u32 = 0x0046_87bc;
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const K_RATE: u32 = 0x0044_ae90;
}
use addr::*;

/// `fistp dword` of `v` under the game's round-to-nearest-even control
/// word: the integer indefinite for a value out of range.
fn fistp(v: f32) -> i32 {
    let r = v.round_ties_even();
    if r.is_nan() || r >= 2_147_483_648.0 || r < -2_147_483_648.0 { i32::MIN } else { r as i32 }
}

/// `e0ef0`; `entry` is the callee's `ESP` at its first instruction.
#[allow(unused_assignments, unused_variables, clippy::too_many_lines)]
pub async fn state3_step<H: Callout>(h: &mut H, entry: u32, object: u32, entry_edi: u32) -> u8 {
    let t = entry.wrapping_sub(0x4c);
    // `ebx`, `ebp` and `esi` are pushed; `edi` joins them past the gates.
    let a = t.wrapping_sub(12);
    h.enter(a.wrapping_sub(4));
    let l = move |o: u32| a.wrapping_add(o);
    let mut x = Xmm::new();
    let (mut eax, mut ecx, mut edx, mut esi, edi);
    let mut ebp = object;
    let mut res = 0u8;

    let header = h.header(Datum(object));
    let body = h.read_u32(header.wrapping_add(8));
    let idx = object & 0xffff;
    let state = i32::from(h.read_u8(body.wrapping_add(0x34b)) as i8);
    if state != 0 && state != 1 {
        if h.read_u8(body.wrapping_add(0xc1)) & 1 != 0 {
            return res;
        }
        h.call("biped state fallback e18d0", GuestCall::new(FALLBACK).eax(object).ebx(body).args([1])).await;
        return res;
    }
    if state == 1 {
        let debug = h.read_u8(DEBUG_BYTES) != 0;
        if !debug && h.read_u8(body.wrapping_add(0xc1)) & 1 != 0 {
            if object != NONE && h.read_u16(body.wrapping_add(0x112)) != 0xffff {
                h.write_u32(body.wrapping_add(4), h.read_u32(body.wrapping_add(4)) | 0x2000_0000);
            }
            let vector = h.read_u32(WAKE_VECTOR);
            h.write_u8(body.wrapping_add(0x34b), 2);
            h.call("biped state 1 wake b77d0", GuestCall::new(WAKE).eax(vector).esi(object).args([vector])).await;
            h.call("biped state 1 request 1c3770", GuestCall::new(REQUEST).args([object, 0])).await;
            let counter = h.read_u32(COUNTER);
            h.write_u32(counter.wrapping_add(0x1130), h.read_u32(counter.wrapping_add(0x1130)).wrapping_sub(1));
            return 1;
        }
        let clock = h.read_u32(CLOCK);
        let rate = f32::from(h.read_u16(clock.wrapping_add(2)) as i16);
        let mut s = crate::sse::Sse::new();
        let scaled = s.mul(rate, h.f32_at(K_RATE));
        // retail spills the product (`[esp + 5c]`) and the rounded period
        // (`[esp + 14]`, frame word `+8`) before the `idiv` reads it.
        h.put_f32(l(0x5c), scaled);
        let period = fistp(scaled);
        h.write_u32(l(0x14), period as u32);
        let tick = h.read_u32(clock.wrapping_add(8)).wrapping_add(idx) as i32;
        // `idiv`: a zero or overflowing divisor faults on retail's CPU.
        assert!(period != 0 && !(tick == i32::MIN && period == -1), "biped state 1: the periodic's divide faults ({tick} / {period})");
        if tick % period == 0 {
            h.call("biped state 1 periodic e1a80", GuestCall::new(PERIODIC).eax(object)).await;
        }
        h.call("biped state 1 tick e0e00", GuestCall::new(TICK).eax(object)).await;
        return 1;
    }

    // State 0.
    esi = body.wrapping_add(0x3ec);
    let mut gate = true;
    if h.read_u8(body.wrapping_add(0x3fd)) != 0 && h.read_u8(esi.wrapping_add(0x12)) == 0 {
        let r = h.call("biped state 0 post gate e4050", GuestCall::new(POST_STATE_GATE).eax(object)).await;
        gate = r.eax as u8 != 0 && h.read_u8(body.wrapping_add(0xc1)) & 1 == 0;
    }
    if gate {
        let r = h.call("biped state 0 unit gate 1ecef0", GuestCall::new(UNIT_GATE).eax(esi)).await;
        if r.eax as u8 == 0 {
            return res;
        }
    }
    let def = h.definition(h.read_u32(body));
    let def2 = h.definition(h.read_u32(def.wrapping_add(0x38)));
    if h.read_u32(def2.wrapping_add(0x24)) == NONE {
        return res;
    }
    esi = u32::from(h.read_u16(body.wrapping_add(0x348)));
    if (esi >> 10) & 1 != 0 {
        return res;
    }
    res = 1;
    if h.read_u8(DEBUG_BYTES.wrapping_add(1)) != 0 {
        h.write_u8(body.wrapping_add(0x349), h.read_u8(body.wrapping_add(0x349)) | 1);
        return res;
    }
    if (h.read_u32(def.wrapping_add(0x1f0)) >> 11) & 1 != 0 {
        return res;
    }
    let held = (h.read_u32(body.wrapping_add(0x134)) >> 27) & 1 != 0 && (esi >> 9) & 1 == 0;
    let gate_arg = u32::from(!held);
    let r = h.call("biped state 0 state gate 138fa0", GuestCall::new(STATE_GATE).ecx(gate_arg).args([gate_arg])).await;
    if r.eax as u8 == 0 {
        h.write_u8(body.wrapping_add(0x349), h.read_u8(body.wrapping_add(0x349)) | 2);
        return res;
    }
    let first = h.call("biped state 0 animation 10f720", GuestCall::new(ANIMATION_READY).eax(object).ecx(r.ecx).esi(esi).args([1])).await;
    esi = first.eax;
    let second = h.call("biped state 0 animation 10f720", GuestCall::new(ANIMATION_READY).eax(object).ecx(first.ecx).esi(esi).args([0])).await;
    if (h.read_u32(body.wrapping_add(0x134)) >> 27) & 1 == 0 && (first.eax == 2 || second.eax == 2) {
        return res;
    }
    h.write_u8(body.wrapping_add(0x34b), 1);
    h.call("biped state 0 settle b9b90", GuestCall::new(SETTLE).edx(0).args([object])).await;
    esi = 0x100;
    if h.read_u8(DEBUG_BYTES) != 0 {
        h.write_u16(body.wrapping_add(0xc0), h.read_u16(body.wrapping_add(0xc0)) | 0x100);
    }
    let held_bit = ((u32::from(h.read_u16(body.wrapping_add(0x348))) >> 9) & 1) as u8;
    h.write_u8(a.wrapping_add(0x0f), held_bit);
    let start = GuestCall::new(ANIMATION_START).eax(u32::from(held_bit)).ebx(body).esi(esi).edi(entry_edi).args([object]);
    let r = h.call("biped state 0 animation start e16b0", start).await;
    if r.eax as u8 == 0 {
        h.write_u8(body.wrapping_add(0x34b), 0);
        h.write_u16(body.wrapping_add(0x348), h.read_u16(body.wrapping_add(0x348)) | esi as u16);
        return res;
    }
    let counter = h.read_u32(COUNTER);
    h.write_u32(counter.wrapping_add(0x1130), h.read_u32(counter.wrapping_add(0x1130)).wrapping_add(1));
    eax = h.read_u32(body.wrapping_add(0xb4));
    if eax == NONE {
        h.write_u8(body.wrapping_add(0x349), h.read_u8(body.wrapping_add(0x349)) & 0xfe);
        return res;
    }
    // `edi` is pushed: every `[esp + x]` below is `a + x - 4` until the
    // pushed arguments move it again.
    ecx = h.read_u32(ROWS);
    edx = h.read_u32(ecx.wrapping_add(0x44));
    edi = (eax & 0xffff).wrapping_mul(0xa0).wrapping_add(edx);
    'entry: {
        if (h.read_u32(edi.wrapping_add(4)) >> 11) & 1 == 0 {
            break 'entry;
        }
        let out = l(0x14);
        esi = l(0x34);
        ecx = body.wrapping_add(0x3ec);
        let r = h.call("biped state 0 cluster 1ed430", GuestCall::new(CLUSTER).ecx(ecx).esi(esi).args([out])).await;
        if r.eax as u8 == 0 {
            break 'entry;
        }
        ecx = h.read_u32(l(0x14));
        let r = h.call("biped state 0 cluster object 183c60", GuestCall::new(CLUSTER_OBJECT).ecx(ebp).args([ecx])).await;
        ebp = r.eax;
        h.write_u32(l(0x20), ebp);
        if ebp == NONE {
            break 'entry;
        }
        edx = h.read_u32(body);
        eax = h.read_u32(0x004e_3b44);
        esi = h.read_u32(RANDOM_STATE);
        let def = h.definition(h.read_u32(body));
        ecx = def;
        h.write_u32(l(0x18), ecx);
        let r = h.call("biped state 0 random 259d0", GuestCall::new(RANDOM_RANGE).ecx(esi).args([0x3fc0_0000, 0x4050_0000])).await;
        h.write_u32(l(0x1c), f32_from_f80(r.st0.expect("biped state 0: 259d0 left nothing in st(0)")).to_bits());
        let r = h.call("biped state 0 random 259d0", GuestCall::new(RANDOM_RANGE).ecx(esi).args([0x3f40_0000, 0x3fc0_0000])).await;
        h.write_u32(l(0x24), f32_from_f80(r.st0.expect("biped state 0: 259d0 left nothing in st(0)")).to_bits());
    edx = h.read_u32(0x00468788);  // e1214
    eax = h.read_u32(edx);  // e121a
    ecx = h.read_u32(edx.wrapping_add(0x4));  // e121c
    edx = h.read_u32(edx.wrapping_add(0x8));  // e121f
    x.r[3] = 0.0;  // e1222
    h.write_u32(l(0x28), eax);  // e1225
    x.r[6] = h.f32_at(l(0x28));  // e1229
    eax = ebp.wrapping_add(ebp.wrapping_mul(2));  // e122f
    ebp = h.read_u32(edi.wrapping_add(0x74));  // e1233
    eax <<= 5;  // e1236
    h.write_u32(l(0x2c), ecx);  // e1239
    ecx = h.read_u32(edi.wrapping_add(0x70));  // e123d
    x.r[5] = h.f32_at(l(0x2c));  // e1240
    h.write_u32(l(0x30), edx);  // e1246
    edx = h.read_u32(eax.wrapping_add(ecx).wrapping_add(0x40));  // e124a
    eax = h.read_u32(edx.wrapping_add(0x3c));  // e124e
    x.r[1] = h.f32_at(eax.wrapping_add(0x70));  // e1251
    x.r[2] = h.f32_at(eax.wrapping_add(0x74));  // e1256
    x.r[7] = h.f32_at(eax.wrapping_add(0x78));  // e125b
    x.r[4] = h.f32_at(l(0x30));  // e1260
    eax = eax.wrapping_add(0x70);  // e1266
    esi = 0;  // e1269
    // TODO test ebp,ebp  // e126b
    h.put_f32(l(0x10), x.r[3]);  // e126d
    h.put_f32(l(0x40), x.r[1]);  // e1273
    h.put_f32(l(0x44), x.r[2]);  // e1279
    h.put_f32(l(0x48), x.r[7]);  // e127f
        if (ebp as i32) > 0 {
            ecx = ecx.wrapping_add(0x40);
            h.write_u32(l(0x14), ecx);
            loop {
                eax = esi;
                ecx = edi;
                let call = x.pass(GuestCall::new(RECORD_WEIGHT).eax(eax).ecx(ecx), &[3, 4, 5, 6]);
                let r = h.call("biped state 0 record weight 1d0bb0", call).await;
                x.adopt(&r, &[3, 4, 5, 6]);
                x.r[0] = f32::from_bits(r.xmm0 as u32);
    edx = h.read_u32(l(0x14));  // e1299
    eax = h.read_u32(edx);  // e129d
    eax = h.read_u32(eax.wrapping_add(0x3c));  // e129f
    x.r[1] = h.f32_at(eax.wrapping_add(0x74));  // e12a2
    x.r[2] = h.f32_at(eax.wrapping_add(0x78));  // e12a7
    eax = eax.wrapping_add(0x70);  // e12ac
    ecx = Xmm::cvtt(x.r[0]);  // e12af
    x.r[0] = h.f32_at(eax);  // e12b3
    x.r[3] = (ecx as i32) as f32;  // e12b7
    x.mul(0, x.r[3]);  // e12bb
    x.mul(1, x.r[3]);  // e12bf
    x.mul(2, x.r[3]);  // e12c3
    x.add(3, h.f32_at(l(0x10)));  // e12c7
    esi = esi.wrapping_add(1);  // e12cd
    edx = edx.wrapping_add(0x60);  // e12ce
    // TODO cmp esi,ebp  // e12d1
    x.add(0, x.r[6]);  // e12d3
    x.add(1, x.r[5]);  // e12d7
    x.add(2, x.r[4]);  // e12db
    x.r[6] = x.r[0];  // e12df
    x.r[5] = x.r[1];  // e12e2
    x.r[4] = x.r[2];  // e12e5
    h.put_f32(l(0x10), x.r[3]);  // e12e8
    h.write_u32(l(0x14), edx);  // e12ee
                if !((esi as i32) < (ebp as i32)) {
                    break;
                }
            }
    x.r[7] = h.f32_at(l(0x48));  // e12f4
    x.r[2] = h.f32_at(l(0x44));  // e12fa
    x.r[1] = h.f32_at(l(0x40));  // e1300
        }
        // e1306
    x.r[0] = h.f32_at(0x0045dbc0);  // e1306
    x.div(0, x.r[3]);  // e130e
    x.mul(6, x.r[0]);  // e1312
    x.mul(5, x.r[0]);  // e1316
    x.mul(4, x.r[0]);  // e131a
    x.sub(1, x.r[6]);  // e131e
    x.sub(2, x.r[5]);  // e1322
    x.sub(7, x.r[4]);  // e1326
    eax = l(0x40);  // e132a
    h.put_f32(l(0x28), x.r[6]);  // e132e
    h.put_f32(l(0x2c), x.r[5]);  // e1334
    h.put_f32(l(0x30), x.r[4]);  // e133a
    h.put_f32(l(0x40), x.r[1]);  // e1340
    h.put_f32(l(0x44), x.r[2]);  // e1346
    h.put_f32(l(0x48), x.r[7]);  // e134c
        let r = h.call("biped state 0 normalise 30bf0", GuestCall::new(NORMALISE).eax(eax)).await;
        x.r[0] = f32::from_bits(r.xmm0 as u32);
        if !x.cmp(x.r[0], h.f32_at(0x0045_dc70)).ja() {
            break 'entry;
        }
    x.r[2] = h.f32_at(l(0x3c));  // e1364
    x.r[4] = h.f32_at(l(0x40));  // e136a
    x.r[1] = h.f32_at(l(0x34));  // e1370
    x.r[6] = h.f32_at(l(0x48));  // e1376
    x.r[5] = h.f32_at(l(0x44));  // e137c
    x.r[0] = x.r[4];  // e1382
    x.mul(0, x.r[1]);  // e1385
    x.r[3] = x.r[2];  // e1389
    x.mul(3, x.r[6]);  // e138c
    x.add(0, x.r[3]);  // e1390
    x.r[3] = h.f32_at(l(0x38));  // e1394
    x.r[7] = x.r[3];  // e139a
    x.mul(7, x.r[5]);  // e139d
    x.add(0, x.r[7]);  // e13a1
    x.mul(4, x.r[0]);  // e13a5
    x.mul(5, x.r[0]);  // e13a9
    x.mul(6, x.r[0]);  // e13ad
    x.sub(1, x.r[4]);  // e13b1
    x.sub(3, x.r[5]);  // e13b5
    x.sub(2, x.r[6]);  // e13b9
    eax = l(0x34);  // e13bd
    h.put_f32(l(0x34), x.r[1]);  // e13c1
    h.put_f32(l(0x38), x.r[3]);  // e13c7
    h.put_f32(l(0x3c), x.r[2]);  // e13cd
        let r = h.call("biped state 0 normalise 30bf0", GuestCall::new(NORMALISE).eax(eax)).await;
        x.r[0] = f32::from_bits(r.xmm0 as u32);
        x.r[4] = 0.0;
        if x.ucmp(x.r[0], x.r[4]).jnp() {
            break 'entry;
        }
    eax = h.read_u32(l(0x18));  // e13e8
    x.r[1] = h.f32_at(eax.wrapping_add(0x258));  // e13ec
    x.r[0] = h.f32_at(0x0045dd1c);  // e13f4
        if !x.cmp(x.r[1], x.r[0]).ja() {
            x.r[0] = x.r[1];
        }
        let count_over_zero = (ebp as i32) > 0;
    x.mul(0, h.f32_at(l(0x1c)));  // e1406
    x.r[7] = h.f32_at(l(0x38));  // e140c
    x.r[1] = h.f32_at(l(0x3c));  // e1412
    x.r[6] = x.r[0];  // e1418
    x.mul(6, h.f32_at(l(0x34)));  // e141b
    x.mul(7, x.r[0]);  // e1421
    x.mul(1, x.r[0]);  // e1425
    h.put_f32(l(0x34), x.r[6]);  // e1429
    h.put_f32(l(0x38), x.r[7]);  // e142f
    h.put_f32(l(0x3c), x.r[1]);  // e1435
    x.r[3] = x.r[4];  // e143b
        if count_over_zero {
    eax = h.read_u32(edi.wrapping_add(0x70));  // e1440
    ecx = eax.wrapping_add(0x40);  // e1443
    edx = ebp;  // e1446
            edx = ebp;
            loop {
    eax = h.read_u32(ecx);  // e1450
    eax = h.read_u32(eax.wrapping_add(0x3c));  // e1452
    x.r[0] = h.f32_at(eax.wrapping_add(0x70));  // e1455
    x.sub(0, h.f32_at(l(0x28)));  // e145a
    x.r[2] = h.f32_at(eax.wrapping_add(0x78));  // e1460
    x.r[1] = h.f32_at(eax.wrapping_add(0x74));  // e1465
    x.sub(2, h.f32_at(l(0x30)));  // e146a
    x.mul(0, h.f32_at(l(0x40)));  // e1470
    x.sub(1, h.f32_at(l(0x2c)));  // e1476
    x.mul(2, h.f32_at(l(0x48)));  // e147c
    x.mul(1, h.f32_at(l(0x44)));  // e1482
    eax = eax.wrapping_add(0x70);  // e1488
    x.add(0, x.r[2]);  // e148b
    x.add(0, x.r[1]);  // e148f
                if !x.cmp(x.r[3], x.r[0]).ja() {
                    x.r[3] = x.r[0];
                }
    ecx = ecx.wrapping_add(0x60);  // e149b
                edx = edx.wrapping_sub(1);
                if edx == 0 {
                    break;
                }
            }
        }
        ecx = 0;
        h.write_u32(l(0x10), ecx);
        if (ebp as i32) <= 0 {
            h.write_u8(body.wrapping_add(0x349), h.read_u8(body.wrapping_add(0x349)) & 0xfe);
            return res;
        }
    x.r[5] = h.f32_at(0x0045dbc0);  // e14af
    x.div(5, x.r[3]);  // e14b7
    h.put_f32(l(0x1c), x.r[5]);  // e14bb
    ebp = 0;  // e14c1
        let mut first_pass = true;
        loop {
            if !first_pass {
    x.r[7] = h.f32_at(l(0x38));  // e14c5
    x.r[5] = h.f32_at(l(0x1c));  // e14cb
    x.r[6] = h.f32_at(l(0x34));  // e14d1
    x.r[4] = 0.0;  // e14d7
    ecx = h.read_u32(l(0x10));  // e14da
    // e14de: mov edi, edi
            }
            first_pass = false;
    edx = h.read_u32(edi.wrapping_add(0x70));  // e14e0
    eax = h.read_u32(edx.wrapping_add(ebp).wrapping_add(0x40));  // e14e3
    eax = h.read_u32(eax.wrapping_add(0x3c));  // e14e7
    x.r[0] = h.f32_at(eax.wrapping_add(0x70));  // e14ea
    x.sub(0, h.f32_at(l(0x28)));  // e14ef
    x.r[2] = h.f32_at(eax.wrapping_add(0x78));  // e14f5
    x.r[1] = h.f32_at(eax.wrapping_add(0x74));  // e14fa
    x.sub(1, h.f32_at(l(0x2c)));  // e14ff
    x.sub(2, h.f32_at(l(0x30)));  // e1505
    x.mul(0, h.f32_at(l(0x40)));  // e150b
    x.mul(2, h.f32_at(l(0x48)));  // e1511
    x.mul(1, h.f32_at(l(0x44)));  // e1517
    eax = eax.wrapping_add(0x70);  // e151d
    x.add(0, x.r[2]);  // e1520
    x.add(0, x.r[1]);  // e1524
    let f = x.cmp(x.r[4], x.r[0]);  // e1528
            x.r[1] = if f.ja() { h.f32_at(0x0045_dc28) } else { h.f32_at(0x0045_dbc0) };
            let same = ecx == h.read_u32(l(0x20));
    x.mul(1, x.r[5]);  // e1541
    x.mul(1, x.r[0]);  // e1545
    x.r[0] = x.r[1];  // e1549
            if same {
    x.mul(0, h.f32_at(0x0045dc0c));  // e154e
            }
    x.r[1] = h.f32_at(l(0x3c));  // e1556
    x.mul(1, x.r[0]);  // e155c
    x.add(1, h.f32_at(l(0x24)));  // e1560
    x.mul(6, x.r[0]);  // e1566
    x.mul(7, x.r[0]);  // e156a
    edx = l(0x4c);  // e156e
    esi = edi;  // e1572
    h.put_f32(l(0x4c), x.r[6]);  // e1574
    h.put_f32(l(0x50), x.r[7]);  // e157a
    h.put_f32(l(0x54), x.r[1]);  // e1580
            h.call("biped state 0 impulse 1d1010", GuestCall::new(IMPULSE).ecx(ecx).edx(edx).esi(esi)).await;
    eax = h.read_u32(l(0x10));  // e158b
    ecx = h.read_u32(edi.wrapping_add(0x74));  // e158f
    eax = eax.wrapping_add(1);  // e1592
    ebp = ebp.wrapping_add(0x60);  // e1593
    // e1596: cmp eax,ecx; the count is stored back (`[esp + 14]`) before the `jl`
    h.write_u32(l(0x10), eax);  // e1598
            if !((eax as i32) < (ecx as i32)) {
                break;
            }
        }
        h.write_u8(body.wrapping_add(0x349), h.read_u8(body.wrapping_add(0x349)) & 0xfe);
        return res;
    }
    // e15b7
    if (h.read_u32(edi.wrapping_add(0x74)) as i32) > 0 {
    eax = h.read_u32(0x004687bc);  // e15be
    x.r[0] = h.f32_at(0x0045dc0c);  // e15c3
    x.r[1] = h.f32_at(eax);  // e15cb
    x.mul(1, x.r[0]);  // e15cf
    h.put_f32(l(0x4c), x.r[1]);  // e15d3
    x.r[1] = h.f32_at(eax.wrapping_add(0x4));  // e15d9
    x.mul(1, x.r[0]);  // e15de
    h.put_f32(l(0x50), x.r[1]);  // e15e2
    x.r[1] = h.f32_at(eax.wrapping_add(0x8));  // e15e8
    x.mul(1, x.r[0]);  // e15ed
    ecx = edi;  // e15f1
    h.put_f32(l(0x54), x.r[1]);  // e15f3
        let r = h.call("biped state 0 record index b67a0", GuestCall::new(RECORD_INDEX).ecx(ecx)).await;
        ecx = i32::from(r.eax as u16 as i16) as u32;
        edx = l(0x4c);
        esi = edi;
        h.call("biped state 0 impulse 1d1010", GuestCall::new(IMPULSE).ecx(ecx).edx(edx).esi(esi)).await;
    }
    h.write_u8(body.wrapping_add(0x349), h.read_u8(body.wrapping_add(0x349)) & 0xfe);
    res
}
