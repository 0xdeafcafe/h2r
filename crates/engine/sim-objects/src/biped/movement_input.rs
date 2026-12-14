//! The biped's movement input `dc5c0` as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Slice 7a bodies"), written
//! from `h2 disasm`: the movement decisions are Rust, and every guest callee
//! stays one [`Callout`] with the registers and stack arguments retail sets.
//!
//! `dc5c0 (stack: object, out)`; `ret 8`. It gathers the unit's look and
//! aim vectors and the body's flags, asks the physics prepare `1e5bb0` for
//! the movement in `out`, then finishes by the body's movement state
//! (`+3dc`, a jump table over 1 to 6):
//!
//! | State | Does |
//! |---|---|
//! | 1 | `1e6120` with the tick over the definition's `+214`, scaled by the crouch byte `+39d` |
//! | 2 | `1e6360` with the body's `+2c4` and `+3a0` |
//! | 3 | `1e67a0` with the byte `+34b` |
//! | 6 | the vehicle-seat aim: a sweep (`1697c0`, twice) from the unit's position toward the seat's target, the clearance `df5f0`, then `1e6850` |
//! | 4, 5 | `e59e0`, `1d0870` and `1cd510` into `1e67f0` (both entries of retail's table are `dd051`) |
//!
//! Any other state indexes past retail's table into code; it is a named gap.
//!
//! The frame is retail's, kept in guest memory below the entry's `ESP`: a
//! callee handed a pointer into it (the vectors, the sweep record) reads and
//! writes it, and the dwords retail loads from byte-written slots keep the
//! bytes it left. `sp` below is retail's `ESP` after the prologue (`sub esp,
//! 0xfc` and four pushes), so a retail `[esp + x]` with no pushes pending is
//! `sp + x`; the slots:
//!
//! | Slot | Holds |
//! |---|---|
//! | `13` | the target-found byte |
//! | `14` | the definition (state 6: the clearance, a float) |
//! | `18` | the unit's position (state 6: the sweep's end) |
//! | `24`, `28` | the crouch bit and the special-part byte (state 6: the target body, a temp) |
//! | `2c`, `54`, `64`, `48` | state 6's vectors |
//! | `38` | the first special-part byte (state 6: the horizontal distance) |
//! | `3c` | the look vector |
//! | `60` | the object's header offset (state 6: an out float) |
//! | `70` | the aim pointer, then its bit |
//! | `74`, `80`, `8c` | the position, the second vector and the output position |
//! | `98`, `9c` | the scale and the gaze |
//! | `a0`, `a4`, `a8`, `ac` | two flag bytes, the unit and the clock |
//! | `b0` | the sweep record |

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO};
use crate::projectile_hit::fpu::Fpu;
use crate::xmm::Xmm;

/// Bytes of the frame below the entry's `ESP`: the locals, the four saved
/// registers and the return address.
pub const FRAME_BYTES: u32 = 0x10c;

/// The guest functions.
pub mod addr {
    pub const POSITION: u32 = 0x000b_9dd0;
    pub const TARGET_ROOT: u32 = 0x000b_af80;
    pub const TARGET_BASIS: u32 = 0x000b_a1d0;
    pub const IN_SIGHT: u32 = 0x0018_3670;
    pub const SIGHT_FRAME: u32 = 0x000e_5d50;
    pub const SWEEP: u32 = 0x0016_97c0;
    pub const SEAT_CLEARANCE: u32 = 0x000d_f5f0;
    pub const SEAT_AIM: u32 = 0x000d_f380;
    pub const CROUCH_GATE: u32 = 0x000d_fa60;
    pub const IMPORT_FRACTION: u32 = 0x000d_1210;
    pub const CROUCH_FORCED: u32 = 0x000e_0dc0;
    pub const VECTORS: u32 = 0x000e_59e0;
    pub const POST_STATE_GATE: u32 = 0x000e_4050;
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    pub const REFERENCE: u32 = 0x0011_d090;
    pub const BODY_VELOCITY: u32 = 0x001d_0870;
    pub const COMPONENT: u32 = 0x001c_d510;
    pub const PREPARE: u32 = 0x001e_5bb0;
    pub const STATE1: u32 = 0x001e_6120;
    pub const STATE2: u32 = 0x001e_6360;
    pub const STATE3: u32 = 0x001e_67a0;
    pub const STATE4: u32 = 0x001e_6850;
    pub const STATE5: u32 = 0x001e_67f0;
    pub const DIFFICULTY_SCALE: u32 = 0x001e_96a0;
}
use addr as a;

/// The globals the input reads.
mod at {
    pub const OBJECTS: u32 = 0x004e_0300;
    pub const UNITS: u32 = 0x0051_e9b8;
    pub const CLOCK: u32 = 0x0051_e9c4;
    pub const ZERO_VECTOR: u32 = 0x0046_87a4;
    pub const MODE_RECORD: u32 = 0x004e_6948;
    pub const GAME_GLOBALS: u32 = 0x004e_034c;
    pub const TICK: u32 = 0x0051_0c54;
    pub const NEGATIVE_FIX: u32 = 0x0045_dbb8;
    pub const RANDOM_SCALE: u32 = 0x0045_e534;
    pub const SWEEP_REACH: u32 = 0x0044_5634;
    pub const SWEEP_FRACTION: u32 = 0x0045_dc84;
    pub const SWEEP_CLEARANCE: u32 = 0x0045_dc1c;
    pub const CLEARANCE_SCALE: u32 = 0x0045_dc0c;
    pub const CLEARANCE_BASE: u32 = 0x0045_dbbc;
    pub const SIGHT_REACH: u32 = 0x0044_ae90;
}

/// The sweep's flags.
const SWEEP_FLAGS: u32 = 0x0480_8c2d;
const NONE: u32 = u32::MAX;

/// The object table's data, `[[0x4e0300] + 0x44]`.
fn objects<H: GuestMem>(h: &H) -> u32 {
    h.read_u32(h.read_u32(at::OBJECTS).wrapping_add(0x44))
}

/// `dc5c0 (object, out)`.
#[allow(clippy::too_many_lines)]
pub async fn movement_input<H: Callout>(h: &mut H, entry: u32, object: u32, out: u32) {
    let sp = entry.wrapping_sub(FRAME_BYTES);
    h.enter(sp);
    let s = |n: u32| sp.wrapping_add(n);
    let mut x = Xmm::new();
    let mut f = Fpu::new();

    // A guest call keeping `xmm3..xmm7` as retail's callee leaves them.
    macro_rules! call {
        ($what:expr, $c:expr) => {{
            let c = x.pass($c, &[3, 4, 5, 6, 7]);
            let r = h.call($what, c).await;
            x.adopt(&r, &[3, 4, 5, 6, 7]);
            r
        }};
    }
    // Three words from `from` to `to`.
    macro_rules! copy3 {
        ($from:expr, $to:expr) => {{
            let (from, to) = ($from, $to);
            for i in 0..3 {
                let v = h.read_u32(from.wrapping_add(i * 4));
                h.write_u32(to.wrapping_add(i * 4), v);
            }
        }};
    }
    // The body and its definition.
    let header = h.header(Datum(object));
    h.write_u32(s(0x60), (object & 0xffff).wrapping_mul(12));
    let body = h.read_u32(header.wrapping_add(8));
    let tag = h.read_u32(body);
    let def = h.definition(tag);
    h.write_u32(s(0x14), def);
    // The part the body's `+12a` indexes, and the unit record (`+b4`, 160
    // bytes apiece) and aim byte pointer.
    let part = body.wrapping_add(h.read_u16(body.wrapping_add(0x12a)) as i16 as i32 as u32);
    let special_a = h.read_u32(part.wrapping_add(0x7c)) == 0x0e00_00c2;
    let units = h.read_u32(h.read_u32(at::UNITS).wrapping_add(0x44));
    let unit = units.wrapping_add((h.read_u32(body.wrapping_add(0xb4)) & 0xffff).wrapping_mul(160));
    h.write_u32(s(0xa8), unit);
    let aim = body.wrapping_add(h.read_u16(body.wrapping_add(0x33e)) as i16 as i32 as u32);
    h.write_u32(s(0x70), aim);
    h.write_u8(s(0x38), u8::from(special_a));
    h.write_u32(s(0x9c), 0);
    x.r[6] = h.f32_at(ONE);
    x.r[5] = x.r[6];
    call!("movement position b9dd0", GuestCall::new(a::POSITION).eax(object).ebx(body).esi(s(0x74)).edi(unit));

    // The look vector: the unit's view of its seat, or zero.
    let view = h.read_u32(h.read_u32(unit.wrapping_add(0x70)).wrapping_add(0x40));
    if h.read_u8(view.wrapping_add(0x40)) == 0 {
        let q = h.read_u32(view.wrapping_add(0x3c));
        copy3!(q.wrapping_add(0x40), s(0x3c));
    } else {
        copy3!(h.read_u32(at::ZERO_VECTOR), s(0x3c));
    }

    // The second vector: the body's `+70`, or `+168` when the definition's
    // `+bc` bit 11 is clear.
    let bit = ((h.read_u32(def.wrapping_add(0xbc)) >> 11) & 1) as u8;
    h.write_u8(s(0x13), bit);
    copy3!(body.wrapping_add(if bit != 0 { 0x70 } else { 0x168 }), s(0x80));

    // The scale (`xmm5`): zero under word `+34c` of 1; else, in state 1 with
    // the gate bit set, the crouch gate's product; then (flags bit 6 of the
    // definition's `+1f0` set) a draw keyed on the object.
    if h.read_u16(body.wrapping_add(0x34c)) == 1 {
        x.r[5] = 0.0;
    } else {
        if h.read_u8(body.wrapping_add(0x3dc)) == 1 {
            let b = ((h.read_u32(def.wrapping_add(0x264)) >> 2) & 1) as u8;
            h.write_u8(s(0x13), b);
            if b != 0 && h.read_u8(s(0x38)) == 0 {
                let globals = h.read_u32(at::GAME_GLOBALS);
                let g = h.read_u32(globals.wrapping_add(0x134));
                let r = call!("movement crouch gate dfa60", GuestCall::new(a::CROUCH_GATE).eax(object).ebx(body).esi(g).edi(object));
                x.r[0] = f32::from_bits(r.xmm0 as u32);
                x.r[1] = h.f32_at(body.wrapping_add(0x2e4));
                x.mul(1, h.f32_at(g.wrapping_add(0x78)));
                x.r[5] = h.f32_at(ONE);
                x.r[6] = h.f32_at(ONE);
                let t = x.r[1];
                x.sub(5, t);
                let m = x.r[0];
                x.mul(5, m);
            }
        }
        let b = ((h.read_u32(def.wrapping_add(0x1f0)) >> 6) & 1) as u8;
        h.write_u8(s(0x13), b);
        if b != 0 && h.read_u8(body.wrapping_add(0x1bc)) == 0 {
            let mode = h.read_u32(at::MODE_RECORD);
            let ecx = if h.read_u32(mode.wrapping_add(8)) == 1 { h.read_u16(mode.wrapping_add(0x132)) as i16 as i32 as u32 } else { 1 };
            let r = call!("movement difficulty 1e96a0", GuestCall::new(a::DIFFICULTY_SCALE).ecx(ecx).args([8]));
            let rem = object % 0x89;
            h.write_u32(s(0x28), r.xmm0 as u32);
            h.write_u32(s(0x24), rem);
            f.ld_int(rem as i32);
            if (rem as i32) < 0 {
                f.op_mem(arith_op::ADD, h.read_u32(at::NEGATIVE_FIX));
            }
            f.op_mem(arith_op::MUL, h.read_u32(at::RANDOM_SCALE));
            f.op_mem(arith_op::MUL, h.read_u32(s(0x28)));
            f.op_mem(arith_op::ADD, h.read_u32(ONE));
            let v = f.store(true);
            h.write_u32(s(0x28), v);
            x.r[5] = f32::from_bits(v);
        }
    }

    // The gaze: the definition's seat reach, when the body's `+148` bit 0 is
    // clear and `+134` bit 23 set.
    let flags = h.read_u32(body.wrapping_add(0x148));
    if flags & 1 == 0 {
        let b = ((h.read_u32(body.wrapping_add(0x134)) >> 23) & 1) as u8;
        h.write_u8(s(0x13), b);
        if b != 0 {
            let gaze = if h.read_u32(def.wrapping_add(0x28c)) != 0 {
                h.read_u32(def.wrapping_add(0x290)).wrapping_add(0x20)
            } else {
                h.read_u32(def.wrapping_add(0x298)).wrapping_add(0x30)
            };
            h.write_u32(s(0x9c), gaze);
        }
    }
    // The import scale `+98` (flags bit 11).
    if flags & 0x800 != 0 {
        let r = call!("movement import fraction d1210", GuestCall::new(a::IMPORT_FRACTION).eax(object).esi(def).edi(object));
        x.r[0] = f32::from_bits(r.xmm0 as u32);
        x.r[1] = h.f32_at(def.wrapping_add(0x1d0));
        let one = x.r[6];
        x.sub(1, one);
        let m = x.r[1];
        x.mul(0, m);
        x.add(0, one);
        h.put_f32(s(0x98), x.r[0]);
    } else {
        h.put_f32(s(0x98), x.r[6]);
    }

    // The special-part byte (`+7c` of the part), the clock, the flag bits.
    let word = h.read_u32(part.wrapping_add(0x7c));
    h.write_u8(s(0x28), u8::from(word == 0x0900_000e || word == 0x0a00_000f));
    let time = h.read_u32(h.read_u32(at::CLOCK));
    let b348 = (h.read_u8(body.wrapping_add(0x348)) >> 1) & 1;
    let w = h.read_u16(body.wrapping_add(0xc0));
    h.write_u32(s(0xac), time);
    h.write_u8(s(0xa4), b348);
    h.write_u8(s(0xa0), ((w >> 8) & 1) as u8);
    let aim_bit = (h.read_u8(h.read_u32(s(0x70))) >> 2) & 1;
    h.write_u8(s(0x24), ((w as u8) >> 6) & 1);
    h.write_u8(s(0x70), aim_bit);

    // The prepare: 21 stack words, first first.
    let gate = call!("movement post state gate e4050", GuestCall::new(a::POST_STATE_GATE).eax(object).ebx(body).edi(object)).eax;
    let flags3 = (h.read_u32(body.wrapping_add(0x148)) >> 3) & 0xffff_ff01;
    let args = [
        object,
        def.wrapping_add(0x264),
        9,
        h.read_u32(s(0x24)),
        h.read_u32(s(0x28)),
        flags3,
        h.read_u32(s(0x70)),
        h.read_u32(s(0xa0)),
        gate,
        h.read_u32(s(0xa4)),
        (body.wrapping_add(0x1b0) & !0xff) | u32::from(h.read_u8(body.wrapping_add(0x39d)) != 0),
        h.read_u32(s(0xac)),
        h.read_u32(s(0x98)),
        body.wrapping_add(0x1b0),
        s(0x74),
        body.wrapping_add(0x70),
        body.wrapping_add(0x7c),
        body.wrapping_add(0x150),
        s(0x80),
        s(0x3c),
        h.read_u32(s(0x9c)),
    ];
    let state_at = body.wrapping_add(0x3dc);
    let prepared = call!(
        "movement prepare 1e5bb0",
        GuestCall::new(a::PREPARE)
            .eax(part)
            .ecx(state_at)
            .edx(h.read_u32(body.wrapping_add(0xb4)))
            .ebx(body)
            .esi(state_at)
            .edi(out)
            .xmm0(u128::from(x.r[5].to_bits()))
            .args(args)
    );

    match h.read_u8(state_at) {
        1 => {
            let tick = h.f32_at(h.read_u32(at::TICK).wrapping_add(4));
            x.r[0] = tick;
            x.div(0, h.f32_at(def.wrapping_add(0x214)));
            x.r[1] = f32::from(h.read_u8(body.wrapping_add(0x39d)));
            let m = x.r[1];
            x.mul(0, m);
            let crouch = u32::from(h.read_u8(body.wrapping_add(0x348)) >> 7);
            let seat = u32::from(h.read_u32(part.wrapping_add(0x70)) == 0x0600_0085);
            let call = GuestCall::new(a::STATE1)
                .eax(out)
                .edx(state_at)
                .xmm0(u128::from(x.r[0].to_bits()))
                .args([h.read_u32(s(0x38)), (def & !0xff) | seat, crouch, h.read_u32(body.wrapping_add(0x2c4))]);
            call!("movement state 1 1e6120", call);
        }
        2 => {
            // dc9aa dispatches in EDX, leaving the result of 1e5bb0 in EAX.
            let call = GuestCall::new(a::STATE2)
                .eax(prepared.eax)
                .edi(out)
                .ebx(body)
                .xmm0(u128::from(h.read_u32(body.wrapping_add(0x3a0))))
                .args([object, h.read_u32(body.wrapping_add(0x2c4))]);
            call!("movement state 2 1e6360", call);
        }
        3 => {
            let flag = u32::from(h.read_u8(body.wrapping_add(0x34b)) != 0);
            let call = GuestCall::new(a::STATE3).eax(state_at).ecx(out).args([1, (prepared.eax & !0xff) | flag]);
            call!("movement state 3 1e67a0", call);
        }
        6 => seat_aim(h, &mut x, &mut f, sp, object, out, body, def).await,
        4 | 5 => {
            call!("movement vectors e59e0", GuestCall::new(a::VECTORS).eax(object).ebx(s(0x3c)).esi(s(0x74)).edi(out));
            let ecx = h.read_u32(s(0xa8));
            call!("movement body velocity 1d0870", GuestCall::new(a::BODY_VELOCITY).eax(0).ecx(ecx).edi(s(0x2c)));
            let r = call!("movement component 1cd510", GuestCall::new(a::COMPONENT).eax(s(0xa0)).ecx(part));
            let word = h.read_u32(r.eax);
            let call = GuestCall::new(a::STATE5).eax(out).ecx(s(0x3c)).edx(s(0x74)).args([word, s(0x2c)]);
            call!("movement state 5 1e67f0", call);
        }
        other => {
            logging::gap!(
                (),
                "movement input dc5c0: state {other} indexes past retail's jump table (object {object:#010x}); nothing is asked of the physics"
            );
        }
    }
}

/// State 6 (`dca7a`): the seat's aim. The target is the body's `+390`; the
/// output position `8c` starts as the position `74`, and the look vector as
/// the zero vector. When the target is a biped in state 2 that `183670`
/// sights, the position is swept toward it and the output's height lowered
/// by the clearance; `1e6850` takes the result.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn seat_aim<H: Callout>(h: &mut H, x: &mut Xmm, f: &mut Fpu, sp: u32, object: u32, out: u32, body: u32, def: u32) {
    let s = |n: u32| sp.wrapping_add(n);
    macro_rules! call {
        ($what:expr, $c:expr) => {{
            let c = x.pass($c, &[3, 4, 5, 6, 7]);
            let r = h.call($what, c).await;
            x.adopt(&r, &[3, 4, 5, 6, 7]);
            r
        }};
    }
    macro_rules! copy3 {
        ($from:expr, $to:expr) => {{
            let (from, to) = ($from, $to);
            for i in 0..3 {
                let v = h.read_u32(from.wrapping_add(i * 4));
                h.write_u32(to.wrapping_add(i * 4), v);
            }
        }};
    }
    let _ = def;
    let target = h.read_u32(body.wrapping_add(0x390));
    copy3!(s(0x74), s(0x8c));
    copy3!(h.read_u32(at::ZERO_VECTOR), s(0x3c));
    h.write_u8(s(0x13), 0);
    h.put_f32(s(0x14), 0.0);

    // The target's body, when it has a unit (`+b4` not none); else no target.
    let table = objects(h);
    let mut aimed = false;
    if target != NONE {
        let root = call!("movement target root baf80", GuestCall::new(a::TARGET_ROOT).ecx(target).ebx(body)).eax;
        let tb = h.read_u32(table.wrapping_add((root & 0xffff).wrapping_mul(12)).wrapping_add(8));
        h.write_u32(s(0x24), tb);
        if h.read_u32(tb.wrapping_add(0xb4)) != NONE {
            aimed = true;
            call!("movement target position b9dd0", GuestCall::new(a::POSITION).eax(target).esi(s(0x8c)).ebx(body));
            call!("movement target basis ba1d0", GuestCall::new(a::TARGET_BASIS).eax(root).ecx(s(0x3c)).args([0]));
            let sighted = call!(
                "movement in sight 183670",
                GuestCall::new(a::IN_SIGHT)
                    .eax(h.read_u32(body.wrapping_add(0xb4)))
                    .ecx(h.read_u32(tb.wrapping_add(0xb4)))
                    .ebx(body)
                    .args([s(0x54), s(0x2c), s(0x14)])
            );
            if sighted.eax as u8 != 0 {
                call!(
                    "movement sight frame e5d50",
                    GuestCall::new(a::SIGHT_FRAME)
                        .eax(object)
                        .ebx(body)
                        .esi(s(0x8c))
                        .edi(target)
                        .args([h.read_u32(body.wrapping_add(0x390)), body.wrapping_add(0x444), s(0x64)])
                );
                // The horizontal distance, kept above the epsilon.
                f.ld(h.read_u32(s(0x2c)));
                f.op_mem(arith_op::SUB, h.read_u32(s(0x54)));
                f.ld(h.read_u32(s(0x30)));
                f.op_mem(arith_op::SUB, h.read_u32(s(0x58)));
                f.ld_st(1);
                f.op_pop(arith_op::MUL, 2);
                f.ld_st(0);
                f.op_st(arith_op::MUL, 0, 1);
                f.op_pop(arith_op::ADD, 2);
                f.xch(1);
                f.sqrt();
                f.store_st(1, true);
                let d = f.store(true);
                h.write_u32(s(0x38), d);
                f.ld(h.read_u32(ZERO));
                f.ld(d);
                let above = f.above();
                f.drop_top();
                h.write_u32(s(0x14), if above { d } else { 0 });
                h.write_u8(s(0x13), 1);
            }
        }
    }
    // The target's header must be a biped (type 0) in state 2.
    let mut reach = false;
    if aimed {
        let th = table.wrapping_add((target & 0xffff).wrapping_mul(12));
        let kind = h.read_u8(th.wrapping_add(3));
        if (1u32 << (kind & 31)) & 1 != 0 {
            let tb = h.read_u32(th.wrapping_add(8));
            reach = h.read_u8(tb.wrapping_add(0x3dc)) == 2;
        }
    }
    if reach {
        sweep_toward(h, x, f, sp, object, out, body).await;
    }

    // `f7f`: nothing found, and the body's `+3f9` byte clear: the default
    // reach along the second vector.
    if h.read_u8(s(0x13)) == 0 && h.read_u8(body.wrapping_add(0x3f9)) == 0 {
        let zero = h.read_u32(at::ZERO_VECTOR);
        let c = h.f32_at(at::SIGHT_REACH);
        x.r[1] = h.f32_at(s(0x80));
        x.mul(1, c);
        x.add(1, h.f32_at(s(0x74)));
        h.put_f32(s(0x8c), x.r[1]);
        x.r[1] = h.f32_at(s(0x84));
        x.mul(1, c);
        x.add(1, h.f32_at(s(0x78)));
        h.put_f32(s(0x90), x.r[1]);
        x.r[1] = h.f32_at(s(0x88));
        h.put_f32(body.wrapping_add(0x434), c);
        x.mul(1, c);
        x.add(1, h.f32_at(s(0x7c)));
        h.put_f32(s(0x14), c);
        copy3!(zero, s(0x3c));
        h.put_f32(s(0x94), x.r[1]);
        h.write_u8(s(0x13), 1);
    }
    let found = h.read_u8(s(0x13));
    call!(
        "movement state 6 1e6850",
        GuestCall::new(a::STATE4).eax(out).ecx(s(0x3c)).edx(u32::from(found)).ebx(body).xmm0(u128::from(h.read_u32(s(0x14)))).args([s(0x8c)])
    );
}

/// `dcbe8` to `dcf76`: the sight's two sweeps from the unit's position
/// toward the target, then the output's height by the seat clearance.
#[allow(clippy::too_many_lines)]
async fn sweep_toward<H: Callout>(h: &mut H, x: &mut Xmm, _f: &mut Fpu, sp: u32, object: u32, out: u32, body: u32) {
    let s = |n: u32| sp.wrapping_add(n);
    macro_rules! call {
        ($what:expr, $c:expr) => {{
            let c = x.pass($c, &[3, 4, 5, 6, 7]);
            let r = h.call($what, c).await;
            x.adopt(&r, &[3, 4, 5, 6, 7]);
            r
        }};
    }
    macro_rules! copy3 {
        ($from:expr, $to:expr) => {{
            let (from, to) = ($from, $to);
            for i in 0..3 {
                let v = h.read_u32(from.wrapping_add(i * 4));
                h.write_u32(to.wrapping_add(i * 4), v);
            }
        }};
    }
    let table = objects(h);
    // This object's body and definition, read again through the header.
    let own = h.read_u32(table.wrapping_add(h.read_u32(s(0x60))).wrapping_add(8));
    let def2 = h.definition(h.read_u32(own));
    call!("movement own position b9dd0", GuestCall::new(a::POSITION).eax(object).esi(s(0x18)).ebx(body).edi(own));
    let forced = call!("movement crouch forced e0dc0", GuestCall::new(a::CROUCH_FORCED).eax(object).esi(object).ebx(body).edi(own)).eax as u8 != 0;
    x.r[1] = 0.0;
    if !forced {
        x.r[1] = h.f32_at(own.wrapping_add(0x2c4));
    }
    // The position's height lifted by the definition's blend of `+218` and
    // `+21c` over the body's `+a0`.
    x.r[0] = h.f32_at(ONE);
    x.r[2] = h.f32_at(def2.wrapping_add(0x21c));
    let (ecx, edx) = (h.read_u32(s(0x18)), h.read_u32(s(0x1c)));
    let t = x.r[1];
    x.sub(0, t);
    x.mul(0, h.f32_at(def2.wrapping_add(0x218)));
    x.mul(2, t);
    let m = x.r[2];
    x.add(0, m);
    x.mul(0, h.f32_at(own.wrapping_add(0xa0)));
    x.add(0, h.f32_at(s(0x20)));
    h.put_f32(s(0x20), x.r[0]);
    let eax = h.read_u32(s(0x20));
    h.write_u32(s(0x48), ecx);
    h.write_u32(s(0x4c), edx);
    h.write_u32(s(0x50), eax);
    copy3!(own.wrapping_add(0x168), s(0x2c));
    h.write_u16(s(0xd4), 0xffff);
    // `11d090` leaves `edx` (the out vector) alone: `df380`'s last word.
    call!("movement reference 11d090", GuestCall::new(a::REFERENCE).ecx(s(0x2c)).edx(s(0x54)).ebx(body).esi(object));
    call!("movement seat aim df380", GuestCall::new(a::SEAT_AIM).eax(object).args([s(0x48), s(0x2c), s(0x54)]));
    // The direction from the position to the lifted one, normalised.
    for i in 0..3 {
        x.r[0] = h.f32_at(s(0x48 + i * 4));
        x.sub(0, h.f32_at(s(0x18 + i * 4)));
        h.put_f32(s(0x64 + i * 4), x.r[0]);
    }
    let length = f32::from_bits(call!("movement normalise 30bf0", GuestCall::new(a::NORMALIZE).eax(s(0x64))).xmm0 as u32);
    if x.cmp(length, h.f32_at(ZERO)).ja() {
        let k = h.f32_at(at::SWEEP_REACH);
        for i in 0..3 {
            x.r[1] = h.f32_at(s(0x64 + i * 4));
            x.mul(1, k);
            h.put_f32(s(0x2c + i * 4), x.r[1]);
        }
        let hit = call!(
            "movement sweep 1697c0",
            GuestCall::new(a::SWEEP).ebx(body).args([SWEEP_FLAGS, s(0x18), s(0x2c), NONE, NONE, s(0xb0)])
        )
        .eax as u8
            != 0;
        if hit {
            x.r[0] = h.f32_at(s(0xb4));
            x.mul(0, h.f32_at(at::SWEEP_FRACTION));
            for i in 0..3 {
                x.r[1] = h.f32_at(s(0x2c + i * 4));
                let m = x.r[0];
                x.mul(1, m);
                x.add(1, h.f32_at(s(0x18 + i * 4)));
                h.put_f32(s(0x54 + i * 4), x.r[1]);
            }
        } else {
            copy3!(s(0xb8), s(0x54));
        }
        let hit = call!(
            "movement second sweep 1697c0",
            GuestCall::new(a::SWEEP).ebx(body).args([SWEEP_FLAGS, s(0x54), s(0x64), NONE, NONE, s(0xb0)])
        )
        .eax as u8
            != 0;
        let mut moved = false;
        if hit {
            // Registers as retail holds them.
            x.r[1] = h.f32_at(s(0x54));
            x.r[2] = h.f32_at(s(0xb8));
            x.r[6] = h.f32_at(s(0x58));
            x.r[7] = h.f32_at(s(0x5c));
            x.r[4] = h.f32_at(s(0x48));
            x.r[3] = h.f32_at(s(0xbc));
            x.r[0] = h.f32_at(s(0xc0));
            x.r[5] = h.f32_at(s(0x4c));
            let (e, y, z) = (x.r[1], x.r[6], x.r[7]);
            x.sub(2, e);
            x.sub(4, e);
            x.r[1] = h.f32_at(s(0x50));
            x.sub(1, z);
            x.sub(0, z);
            x.r[7] = h.f32_at(s(0x68));
            x.sub(3, y);
            x.sub(5, y);
            x.r[6] = h.f32_at(s(0x6c));
            let (f7, f6) = (x.r[7], x.r[6]);
            x.mul(0, f6);
            x.mul(3, f7);
            let m = x.r[3];
            x.add(0, m);
            x.r[3] = h.f32_at(s(0x64));
            x.mul(1, f6);
            let f3 = x.r[3];
            x.mul(2, f3);
            let m = x.r[2];
            x.add(0, m);
            x.r[2] = h.f32_at(at::SWEEP_CLEARANCE);
            x.mul(5, f7);
            let m = x.r[5];
            x.add(1, m);
            x.mul(4, f3);
            let m = x.r[4];
            x.add(1, m);
            let eps = x.r[2];
            x.add(1, eps);
            if x.cmp(x.r[1], x.r[0]).ja() {
                moved = true;
                x.r[0] = h.f32_at(s(0xb8));
                x.mul(3, eps);
                let m = x.r[3];
                x.sub(0, m);
                h.put_f32(s(0x18), x.r[0]);
                x.r[0] = h.f32_at(s(0xbc));
                x.mul(7, eps);
                let m = x.r[7];
                x.sub(0, m);
                h.put_f32(s(0x1c), x.r[0]);
                x.r[0] = h.f32_at(s(0xc0));
                x.mul(6, eps);
                let m = x.r[6];
                x.sub(0, m);
                h.put_f32(s(0x20), x.r[0]);
            }
        }
        if !moved {
            copy3!(s(0x48), s(0x18));
        }
    }
    // The clearance: the output's height lowered by the larger of the
    // seat's reach and its floor.
    call!(
        "movement seat clearance df5f0",
        GuestCall::new(a::SEAT_CLEARANCE).eax(h.read_u32(body.wrapping_add(0x390))).ecx(s(0x2c)).ebx(body).args([s(0x24), s(0x60)])
    );
    x.r[0] = h.f32_at(s(0x60));
    x.mul(0, h.f32_at(at::CLEARANCE_SCALE));
    x.r[1] = h.f32_at(s(0x24));
    if !x.cmp(x.r[0], x.r[1]).ja() {
        x.r[0] = x.r[1];
    }
    x.mul(0, h.f32_at(at::CLEARANCE_BASE));
    x.r[1] = h.f32_at(s(0x20));
    x.sub(1, h.f32_at(out.wrapping_add(0xf0)));
    x.add(0, h.f32_at(s(0x34)));
    let m = x.r[1];
    x.sub(0, m);
    x.r[1] = h.f32_at(s(0x94));
    let m = x.r[0];
    x.sub(1, m);
    h.put_f32(s(0x94), x.r[1]);
}
