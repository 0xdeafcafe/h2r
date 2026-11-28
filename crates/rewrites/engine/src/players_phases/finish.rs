//! The first-person finish `0x166d75(user)` (`ret 4`), phase 26's last
//! step for a user whose block holds a unit, as typed Rust over guest calls.
//!
//! `B` is the user's block (`[0x4e9bc8] + 0x20cc * user`), `S` a weapon
//! slot (`B + 0xc + 0x1010 * slot`), `U` the unit object and `W` the slot's
//! weapon object. Read from `h2 disasm 0x166d75`:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | `B+4` (the unit) `-1`: return. The seat id ([`slot::seat_id`], `166561`) | `cd660` |
//! | 2 | the four filter bounds `[45e590]`, `[45dbf8]`, `[45e58c]`, `[45dbfc]`, each replaced by the slot 0 weapon's tag word `+2e0 + 4k` when that is not `0.0` | |
//! | 3 | four seat axes through the filter: `U+1b0` and `U+1b4` into `B+2030`/`B+2034`, then the clamped roll `B+2058 / dt` and pitch `[45dbcc] / dt * B+205c` into `B+2040`/`B+2044` | `11eed0` ×4 |
//! | 4 | `B` bit 0 set: `B+2058` and `B+205c` smoothed from the seat inputs (`[4ed284] + 0x94 * user + 0x24`), else copied from `[4687c4]`; the inputs into `B+2050`, `B` bit 0 on | `bff60` ×2 |
//! | 5 | per slot: `S+f2` counts down; `S` bit 0 to whether the slot animates ([`slot::clear`], `168311`) | `155760`, `b6780` |
//! | 6 | a slot with a weapon: its animation update, the near and far tests on `|U+1b0|`, the channels `S+98` and `S+b8` (reset, bound, stepped), the damping filter on `S+e4`, the idle timer and its event, the pose | below |
//! | 7 | per slot: `S+f0` counts down; at zero and not paused, the slot's last step ([`slot::slot_end`], `16840e`) | `13cb40`, `16e5e0` |
//! | 8 | both slots off: `B` bit 0 off; `B+202d` set: the timer `B+202c` | `1d9320` |
//!
//! Step 6, for a slot whose state `S+4` is a weapon:
//!
//! | Guest | Calls |
//! |---|---|
//! | `1cb710(esi S+8; fn, user, S+300, bank+800, bank)` (`bank` = `[4e9bc4] + (slot + 2 user) << 12`, `fn` `166d50` or `166d62`); true and `S+19 & 0xa`: the slot event | `1cb710`, `16674e` |
//! | `near` = the length of `U+1b0` (`st(0)`) above `[45dc68]`, `far` = `near` and `c8a10(B+4)`; `d03b0(B+4)` clears both; `far` with `1cc260` finding no `0x60000d8`: not far | `24590`, `c8a10`, `d03b0`, `1cc260` |
//! | `S+98` live: `S+b0` = 1 when far, the length clamped to `[0.5, 1]` when near; the channel stepped; reset ([`slot::reset_channel`]) unless it already runs the wanted clip (`S+a0`), and with neither test the track `[4454e4]` when `S+84` is `0x400000c` | `b6760`, `1cb5b0`, `166c39` |
//! | near or far and `S+98` not live: bound (`0x60000d8` far, `0x6000060` near) and the track `[45dcd0]` | `b6760`, `1cb520`, `166c39` |
//! | `S+b8` live: with `S+84` `0xb000067` bound and set to `fmod(2 (W+188 + 1) dt + S+d4 [45dc6c], value) [45dcfc]`, else reset | `b6760`, `1cb520`, `1c6ea0`, `373b6a`, `1c6560` |
//! | `S+e4` damped toward 0; at 1, `S+e8` is 0; the manager stepped | `11eed0`, `1cd4e0` |
//! | at rest (speed 0, nothing held, the five axes 0) and `S+84` `0x400000c`: the idle timer `S+ec` against `S+ee` (drawn from the session's range when 0); past it, a random draw above `[G+9c]` sends `0x600005f`. Not at rest: the timer to 0, and `0x600005f` goes back to `0x400000c` | `187420`, `187a40`, `259d0`, `1469f0`, `166992` |
//! | `S` bit 0: the pose | `16760c` |
//!
//! **Registers.** Each call sets what its callee reads, checked against
//! the callee's code: the filter `11eed0` reads `esi`, `edi`, `dl` and
//! `xmm5` (the guest leaves `dl` and `xmm5` from one axis to the next; here
//! each call states them). The rest-test compares against `xmm1 = 0`
//! across `1cd4e0`, `187420` and `187a40`, none of which writes `xmm1`.
//!
//! **Floats.** SSE arithmetic is the Pentium III's ([`Sse`], MXCSR
//! `0x1f80`). x87 arithmetic runs on the x87 crate under the tick's control
//! word (`0x27f`: 53-bit precision, round to nearest, all masked; the tick
//! sets it through `_controlfp`, docs/engine/sim-rewrite-tick.md); a float
//! the guest spills through the x87 is `fld dword; fstp dword` ([`spill`]).
//! The length `24590`, the range `259d0` and `fmod` `373b6a` answer in
//! `st(0)` ([`Regs::st0`]); `fmod` takes both operands on the x87 stack
//! ([`GuestCall::st`]).

use guest_layout::entry::{Cx, EntryError, GuestCall, Regs, f80_from_f32};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use x87::abi::arith_op;

use super::slot::{self, BIND, CHANNEL_EVENT, ONE, SESSION, TAGS};
use super::{BLOCK, SLOT_STRIDE, USER_SIZE, object_of};
use crate::light_constants::{Error, Sse, X87};

/// The filter step (`ret 14h`).
pub const FILTER: u32 = crate::sim_anim::filter::FILTER;
/// `bff60(xmm0 input, stack previous)`: a smoothed seat input in `xmm0`.
pub const SMOOTH: u32 = 0x000b_ff60;
/// `155760(eax user)`: nonzero stops the slots animating.
pub const USER_TEST: u32 = 0x0015_5760;
pub const ANIMATION_VALID: u32 = points::ANIMATION_VALID.base;
/// `1cb710(esi manager; fn, user, word, bank + 0x800, bank)`, `ret 14h`.
pub const UPDATE: u32 = 0x001c_b710;
/// `16674e(user, slot)`, `ret 8`.
pub const SLOT_EVENT: u32 = 0x0016_674e;
/// The 3D vector length, in `st(0)`.
pub const LENGTH: u32 = points::VECTOR_LENGTH_3D.base;
/// `c8a10(ecx unit)` and `d03b0(eax unit)`: `al`.
pub const UNIT_FLAG: u32 = 0x000c_8a10;
pub const UNIT_FLAG_2: u32 = 0x000d_03b0;
/// `1cc260(eax manager, esi out; name)`, `ret 4`: the word at `out + 2` is
/// `0xffff` when the name is not found.
pub const LOOKUP: u32 = 0x001c_c260;
/// `b6760(eax channel)`: `al`, whether the channel runs.
pub const CHANNEL_LIVE: u32 = 0x000b_6760;
/// `1cb5b0(ecx manager, edx channel; 0, 0)`, `ret 8`.
pub const CHANNEL_STEP: u32 = 0x001c_b5b0;
/// `1c6ea0(eax channel)`: its value in `xmm0`.
pub const CHANNEL_VALUE: u32 = 0x001c_6ea0;
/// `_CIfmod`: `st(1)` and `st(0)` in, the remainder in `st(0)`.
pub const FMOD: u32 = points::CRT_FMOD.base;
/// `1c6560(eax channel; value)`, `ret 4`.
pub const CHANNEL_SET: u32 = 0x001c_6560;
/// `1cd4e0(esi manager)`.
pub const MANAGER_STEP: u32 = 0x001c_d4e0;
/// `187420(eax user)`: the user's speed in `xmm0`.
pub const SPEED: u32 = 0x0018_7420;
/// `187a40(ecx user)`: `ax`, `0xffff` when nothing is held.
pub const HELD: u32 = 0x0018_7a40;
/// `259d0(ecx seed; lo, hi)`, `ret 8`: a random value in `st(0)`.
pub const RANGE: u32 = 0x0002_59d0;
pub const SECONDS: u32 = points::GAME_SECONDS_TO_TICKS.base;
/// `16760c(user, slot)`, `ret 8`.
pub const POSE: u32 = points::FIRST_PERSON_POSE_UPDATE.base;
/// `13cb40()`: `al`, nonzero while paused.
pub const IDLE_TEST: u32 = 0x0013_cb40;
/// `1d9320(ecx timer)`.
pub const TIMER: u32 = 0x001d_9320;
/// `166c39(eax user, ecx slot; value)`, `ret 4`.
pub const TRACK: u32 = 0x0016_6c39;

/// The callbacks slot 0 and slot 1 hand to [`UPDATE`].
pub const CALLBACKS: [u32; 2] = [0x0016_6d50, 0x0016_6d62];

/// Every function the finish calls as a guest call, and the two callbacks
/// it hands to the guest, less the slot module's own
/// ([`slot::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    CALLBACKS[0],
    CALLBACKS[1],
    FILTER,
    SMOOTH,
    USER_TEST,
    ANIMATION_VALID,
    UPDATE,
    SLOT_EVENT,
    LENGTH,
    UNIT_FLAG,
    UNIT_FLAG_2,
    LOOKUP,
    CHANNEL_LIVE,
    CHANNEL_STEP,
    CHANNEL_VALUE,
    FMOD,
    CHANNEL_SET,
    MANAGER_STEP,
    SPEED,
    HELD,
    RANGE,
    SECONDS,
    POSE,
    IDLE_TEST,
    TIMER,
    TRACK,
];

/// The frame the guest keeps under its caller: the argument, the return
/// word, `ebp`, `0x2c` bytes of locals and three saved registers.
pub const FRAME: u32 = 0x50;
/// `[ebp-10h]`, the one local a callee reads through a pointer (`1cc260`),
/// at this offset below the caller's stack.
const LOOKUP_OUT: u32 = 0x10;

const TIME: u32 = 0x0051_0c54;
const SEAT_INPUTS: u32 = 0x004e_d284;
const REST: u32 = 0x0046_87c4;
const PALETTES: u32 = 0x004e_9bc4;
const RANDOM: u32 = 0x004e_7408;
/// The filter bounds: the first two axes' acceleration and speed, then the
/// last two's.
const BOUNDS: [u32; 4] = [0x0045_e590, 0x0045_dbf8, 0x0045_e58c, 0x0045_dbfc];
const LO: u32 = 0x0045_dbcc;
const HALF: u32 = 0x0045_dbbc;
const NEAR: u32 = 0x0045_dc68;
const PHASE: u32 = 0x0045_dc6c;
const PHASE_SCALE: u32 = 0x0045_dcfc;
const DAMP_ACCEL: u32 = 0x0044_0328;
const DRAW_SCALE: u32 = 0x0045_dc50;
const TRACK_IDLE: u32 = 0x0044_54e4;
const TRACK_BOUND: u32 = 0x0045_dcd0;

const NONE: u32 = u32::MAX;
const F_ONE: u32 = 0x3f80_0000;
/// `_controlfp(0x9001f, 0xfffff)`'s control word.
const CW: u16 = 0x027f;
const MXCSR: u32 = 0x1f80;

const IDLE: u32 = 0x0400_000c;
const FIDGET: u32 = 0x0600_005f;
const PHASED: u32 = 0x0b00_0067;
const FAR_CLIP: u32 = 0x0600_00d8;
const NEAR_CLIP: u32 = 0x0600_0060;
const PHASE_NAME: u32 = 0x1200_0068;
const KEY: u32 = 0x0700_0101;

fn fp<T>(what: &str, r: Result<T, Error>) -> T {
    r.unwrap_or_else(|e| panic!("first-person finish: {what}: {e:?}"))
}

/// `fld dword; fstp dword`: a binary32 the guest passes through the x87
/// (an SNaN comes out quiet).
fn spill(bits: u32) -> u32 {
    let mut x = X87::new(CW);
    fp("spill", x.fld(bits));
    fp("spill", x.fstp_m32())
}

/// `fstp dword` of a callee's `st(0)`.
fn narrow(st0: [u8; 10]) -> u32 {
    let mut x = X87::new(CW);
    fp("st(0)", X87::ok(x87::abi::ld_f80(&mut x.0, st0)));
    fp("st(0)", x.fstp_m32())
}

fn st0(what: &str, r: &Regs) -> [u8; 10] {
    r.st0
        .unwrap_or_else(|| panic!("first-person finish: {what} left nothing in st(0)"))
}

fn f80(bits: u32) -> [u8; 10] {
    f80_from_f32(f32::from_bits(bits))
}

/// A weapon object's tag data: `[[TAGS] + 16 * (tag & 0xffff) + 8]`.
fn tag_data(m: &dyn GuestMemory, weapon: u32) -> Result<u32, MemFault> {
    let tag = m.u32(object_of(m, weapon)?)? & 0xffff;
    m.u32(m.u32(TAGS)?.wrapping_add(tag << 4).wrapping_add(8))
}

fn word(cx: &Cx, at: u32) -> Result<u32, MemFault> {
    cx.read(|m| m.u32(at))
}

fn half(cx: &Cx, at: u32) -> Result<u16, MemFault> {
    cx.read(|m| m.u16(at))
}

fn put(cx: &Cx, at: u32, v: u32) -> Result<(), MemFault> {
    cx.write(|m| m.set_u32(at, v))
}

fn put_half(cx: &Cx, at: u32, v: u16) -> Result<(), MemFault> {
    cx.write(|m| m.set_u16(at, v))
}

/// The finish for `user`. `below` is the stack the caller keeps below its
/// entry; the finish's frame lies under it.
pub async fn run(cx: &Cx, below: u32, user: u32) -> Result<(), EntryError> {
    let inner = below.wrapping_add(FRAME);
    let call = |target: u32| GuestCall::new(target).reserve(inner);
    let mut sse = Sse { mxcsr: MXCSR };
    let b = word(cx, BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE));
    let at = |o: u32| b.wrapping_add(o);
    let held = word(cx, at(4))?;
    if held == NONE {
        return Ok(());
    }
    let unit = cx.read(|m| object_of(m, held))?;
    let seat = slot::seat_id(cx, inner, user).await?;

    // Step 2: the bounds, the slot 0 weapon's when it sets them.
    let mut bounds = [0u32; 4];
    for (v, from) in bounds.iter_mut().zip(BOUNDS) {
        *v = word(cx, from)?;
    }
    let weapon = word(cx, at(0xc + 4))?;
    if at(0xc) != 0 && weapon != NONE {
        let def = cx.read(|m| tag_data(m, weapon))?;
        for (k, v) in bounds.iter_mut().enumerate() {
            let w = word(cx, def.wrapping_add(0x2e0 + 4 * k as u32))?;
            if !fp("a bound", sse.equal(w, 0)) {
                *v = w;
            }
        }
    }
    let [accel_a, speed_a, accel_b, speed_b] = bounds;
    // `[ebp-10h]` holds the third bound until `1cc260` writes it.
    let out = cx.entry().esp.wrapping_sub(below).wrapping_sub(LOOKUP_OUT);
    put(cx, out, accel_b)?;

    // Step 3: the four axes.
    let lo = word(cx, LO)?;
    let one = word(cx, ONE)?;
    let tick = || -> Result<u32, MemFault> { word(cx, word(cx, TIME)?.wrapping_add(4)) };
    let filter = |position: u32, velocity: u32, speed: u32, args: [u32; 5]| {
        call(FILTER)
            .edi(position)
            .esi(velocity)
            .edx(0)
            .xmm(5, u128::from(speed))
            .args(args.map(spill))
    };
    for (target, position) in [(0x1b0u32, 0x2030u32), (0x1b4, 0x2034)] {
        let target = word(cx, unit.wrapping_add(target))?;
        cx.call(filter(
            at(position),
            at(position + 8),
            speed_a,
            [target, tick()?, accel_a, lo, F_ONE],
        ))
        .await?;
    }
    let roll = fp("roll", sse.div(word(cx, at(0x2058))?, tick()?));
    let roll = fp("roll", sse.clamp(roll, lo, one));
    let pitch = fp("pitch", sse.div(lo, tick()?));
    let pitch = fp("pitch", sse.mul(pitch, word(cx, at(0x205c))?));
    let pitch = fp("pitch", sse.clamp(pitch, lo, one));
    for (target, position) in [(roll, 0x2040u32), (pitch, 0x2044)] {
        cx.call(filter(
            at(position),
            at(position + 8),
            speed_b,
            [target, tick()?, accel_b, lo, F_ONE],
        ))
        .await?;
    }

    // Step 4: the seat inputs.
    let inputs = word(cx, SEAT_INPUTS)?
        .wrapping_add(user.wrapping_mul(0x94))
        .wrapping_add(0x24);
    let flags = word(cx, b)?;
    if flags & 1 != 0 {
        for k in 0..2 {
            let input = word(cx, inputs.wrapping_add(4 * k))?;
            let previous = word(cx, at(0x2050 + 4 * k))?;
            let r = cx
                .call(call(SMOOTH).xmm0(u128::from(input)).args([spill(previous)]))
                .await?;
            put(cx, at(0x2058 + 4 * k), r.xmm0 as u32)?;
        }
    } else {
        let rest = word(cx, REST)?;
        put(cx, at(0x2058), word(cx, rest)?)?;
        put(cx, at(0x205c), word(cx, rest.wrapping_add(4))?)?;
    }
    put(cx, at(0x2050), word(cx, inputs)?)?;
    put(cx, at(0x2054), word(cx, inputs.wrapping_add(4))?)?;
    put(cx, b, flags | 1)?;

    // Steps 5 to 7: the slots.
    for slot in 0..2u32 {
        let s = at(0xc).wrapping_add(slot.wrapping_mul(SLOT_STRIDE));
        let sa = |o: u32| s.wrapping_add(o);
        let n = half(cx, sa(0xf2))?;
        if (n as i16) > 0 {
            put_half(cx, sa(0xf2), n.wrapping_sub(1))?;
        }
        let mut on = 0u8;
        if word(cx, at(4))? != NONE && word(cx, sa(4))? != NONE {
            let r = cx.call(call(USER_TEST).eax(user)).await?;
            if r.eax == 0 {
                let r = cx.call(call(ANIMATION_VALID).eax(sa(8))).await?;
                on = u8::from(r.eax as u8 != 0);
            }
        }
        cx.write(|m| slot::clear(m, user, slot, on))?;
        let state = word(cx, sa(4))?;
        if state != NONE {
            weapon_slot(
                cx,
                inner,
                &mut sse,
                Slot {
                    user,
                    slot,
                    b,
                    s,
                    unit,
                    seat,
                    state,
                    out,
                    one,
                },
            )
            .await?;
        }
        let t = half(cx, sa(0xf0))?.wrapping_sub(1);
        put_half(cx, sa(0xf0), t)?;
        if (t as i16) <= 0 && cx.call(call(IDLE_TEST)).await?.eax as u8 == 0 {
            slot::slot_end(cx, inner, user, slot).await?;
        }
    }

    // Step 8.
    let (first, second) =
        cx.read(|m| -> Result<_, MemFault> { Ok((m.u8(at(0xc))?, m.u8(at(0x101c))?)) })?;
    if first & 1 == 0 && second & 1 == 0 {
        let flags = word(cx, b)?;
        put(cx, b, flags & !1)?;
    }
    if cx.read(|m| m.u8(at(0x202d)))? != 0 {
        cx.call(call(TIMER).ecx(at(0x202c))).await?;
    }
    Ok(())
}

/// What step 6 reads of its caller.
struct Slot {
    user: u32,
    slot: u32,
    b: u32,
    s: u32,
    unit: u32,
    seat: u32,
    state: u32,
    out: u32,
    one: u32,
}

/// Step 6, `0x167102..0x1675ad`.
async fn weapon_slot(cx: &Cx, inner: u32, sse: &mut Sse, v: Slot) -> Result<(), EntryError> {
    let call = |target: u32| GuestCall::new(target).reserve(inner);
    let Slot {
        user,
        slot,
        b,
        s,
        unit,
        seat,
        state,
        out,
        one,
    } = v;
    let sa = |o: u32| s.wrapping_add(o);
    let track = |value: u32| -> Result<GuestCall, MemFault> {
        Ok(call(TRACK)
            .eax(user)
            .ecx(slot)
            .args([spill(word(cx, value)?)]))
    };
    let live = |channel: u32| call(CHANNEL_LIVE).eax(channel);
    let weapon = cx.read(|m| object_of(m, state))?;

    let bank = word(cx, PALETTES)?.wrapping_add(slot.wrapping_add(user.wrapping_mul(2)) << 12);
    let anim = CALLBACKS[(slot != 0) as usize];
    let args = [
        anim,
        user,
        word(cx, sa(0x300))?,
        bank.wrapping_add(0x800),
        bank,
    ];
    let r = cx.call(call(UPDATE).esi(sa(8)).args(args)).await?;
    if r.eax as u8 != 0 && cx.read(|m| m.u8(sa(0x19)))? & 0xa != 0 {
        cx.call(call(SLOT_EVENT).args([user, slot])).await?;
    }

    // The near and far tests.
    let r = cx.call(call(LENGTH).eax(unit.wrapping_add(0x1b0))).await?;
    let length = narrow(st0("vector length 24590", &r));
    let above = {
        let mut x = X87::new(CW);
        fp("length", x.fld(word(cx, NEAR)?));
        fp("length", x.fld(length));
        let flags = fp("length", x.fcomip(1));
        fp("length", x.fstp_st(0));
        flags & 0x41 == 0
    };
    let unit_handle = word(cx, b.wrapping_add(4))?;
    let mut near = above;
    let mut far = above && cx.call(call(UNIT_FLAG).ecx(unit_handle)).await?.eax as u8 != 0;
    if cx.call(call(UNIT_FLAG_2).eax(unit_handle)).await?.eax as u8 != 0 {
        near = false;
        far = false;
    }
    if far {
        cx.call(call(LOOKUP).eax(sa(8)).esi(out).args([FAR_CLIP]))
            .await?;
        if half(cx, out.wrapping_add(2))? == 0xffff {
            far = false;
        }
    }

    // The channel `S+98`.
    let channel = sa(0x98);
    if cx.call(live(channel)).await?.eax as u8 != 0 {
        if near || far {
            let weight = if far {
                one
            } else {
                fp("weight", sse.clamp(length, word(cx, HALF)?, one))
            };
            put(cx, sa(0xb0), weight)?;
        }
        cx.call(call(CHANNEL_STEP).ecx(sa(8)).edx(channel).args([0, 0]))
            .await?;
        let clip = word(cx, sa(0xa0))?;
        let reset = if far {
            clip != FAR_CLIP
        } else if near {
            clip == FAR_CLIP
        } else {
            true
        };
        if reset {
            cx.write(|m| slot::reset_channel(m, channel))?;
            if !near && !far && word(cx, sa(0x84))? == IDLE {
                cx.call(track(TRACK_IDLE)?).await?;
            }
        }
    }
    if (near || far) && cx.call(live(channel)).await?.eax as u8 == 0 {
        let (flags, name) = if far {
            (0x3f, FAR_CLIP)
        } else {
            (0x803f, NEAR_CLIP)
        };
        cx.call(
            call(BIND)
                .ecx(seat)
                .edx(KEY)
                .esi(sa(8))
                .edi(name)
                .args([channel, flags]),
        )
        .await?;
        cx.call(track(TRACK_BOUND)?).await?;
    }

    // The channel `S+b8`.
    let channel = sa(0xb8);
    if cx.call(live(channel)).await?.eax as u8 != 0 {
        if word(cx, sa(0x84))? != PHASED {
            cx.write(|m| slot::reset_channel(m, channel))?;
        } else {
            cx.call(
                call(BIND)
                    .ecx(seat)
                    .edx(KEY)
                    .esi(sa(8))
                    .edi(PHASE_NAME)
                    .args([channel, 0x803f]),
            )
            .await?;
            let dt = word(cx, word(cx, TIME)?.wrapping_add(4))?;
            let phase = {
                let mut x = X87::new(CW);
                fp("phase", x.fld(word(cx, weapon.wrapping_add(0x188))?));
                fp("phase", x.fadd_m(word(cx, ONE)?));
                fp("phase", x.fmul_m(dt));
                fp("phase", x.arith_st(arith_op::ADD, 0));
                fp("phase", x.fld(word(cx, sa(0xd4))?));
                fp("phase", x.fmul_m(word(cx, PHASE)?));
                fp("phase", x.arith_reg(arith_op::ADD, 1, 0, true));
                fp("phase", x.fstp_m32())
            };
            let value = cx.call(call(CHANNEL_VALUE).eax(channel)).await?.xmm0 as u32;
            let r = cx.call(call(FMOD).st(f80(phase)).st(f80(value))).await?;
            let scaled = {
                let mut x = X87::new(CW);
                fp(
                    "fmod",
                    X87::ok(x87::abi::ld_f80(&mut x.0, st0("fmod 373b6a", &r))),
                );
                fp("fmod", x.fmul_m(word(cx, PHASE_SCALE)?));
                fp("fmod", x.fstp_m32())
            };
            cx.call(call(CHANNEL_SET).eax(channel).args([scaled]))
                .await?;
        }
    }

    // The damping filter and the rest test.
    let position = sa(0xe4);
    let dt = word(cx, word(cx, TIME)?.wrapping_add(4))?;
    let damp = [0, dt, word(cx, DAMP_ACCEL)?, 0, F_ONE].map(spill);
    let speed = word(cx, BOUNDS[3])?;
    cx.call(
        call(FILTER)
            .edi(position)
            .esi(sa(0xe8))
            .edx(0)
            .xmm(5, u128::from(speed))
            .args(damp),
    )
    .await?;
    if fp("damped", sse.equal(word(cx, position)?, one)) {
        put(cx, sa(0xe8), 0)?;
    }
    cx.call(call(MANAGER_STEP).esi(sa(8))).await?;
    let moving = cx.call(call(SPEED).eax(user)).await?.xmm0 as u32;
    let mut rest = fp("speed", sse.equal(moving, 0));
    if rest {
        rest = cx.call(call(HELD).ecx(user)).await?.eax as u16 == 0xffff;
    }
    if rest {
        for p in [
            position,
            b.wrapping_add(0x2030),
            b.wrapping_add(0x2034),
            b.wrapping_add(0x2040),
            b.wrapping_add(0x2044),
        ] {
            if !fp("rest", sse.equal(word(cx, p)?, 0)) {
                rest = false;
                break;
            }
        }
    }

    // The idle timer.
    let clip = word(cx, sa(0x84))?;
    let mut event = None;
    if !rest {
        put_half(cx, sa(0xec), 0)?;
        if clip == FIDGET {
            event = Some(IDLE);
        }
    } else if clip != IDLE {
        put_half(cx, sa(0xec), 0)?;
    } else {
        let range = word(cx, word(cx, SESSION)?.wrapping_add(0x134))?;
        let random = word(cx, RANDOM)?;
        if half(cx, sa(0xee))? == 0 {
            let lo = spill(word(cx, range.wrapping_add(0x94))?);
            let hi = spill(word(cx, range.wrapping_add(0x98))?);
            let r = cx
                .call(call(RANGE).ecx(random.wrapping_add(4)).args([lo, hi]))
                .await?;
            let seconds = narrow(st0("random range 259d0", &r));
            let ticks = cx.call(call(SECONDS).args([seconds])).await?.eax;
            put_half(cx, sa(0xee), ticks as u16)?;
        }
        let n = half(cx, sa(0xec))?.wrapping_add(1);
        put_half(cx, sa(0xec), n)?;
        if (n as i16) > (half(cx, sa(0xee))? as i16) {
            put_half(cx, sa(0xee), 0)?;
            let seed = word(cx, random.wrapping_add(4))?
                .wrapping_mul(0x0019_660d)
                .wrapping_add(0x3c6e_f35f);
            put(cx, random.wrapping_add(4), seed)?;
            let mut x = X87::new(CW);
            fp("draw", x.fild((seed >> 16) as i32));
            fp("draw", x.fmul_m(word(cx, DRAW_SCALE)?));
            fp("draw", x.fld(word(cx, range.wrapping_add(0x9c))?));
            fp("draw", x.fxch(1));
            let flags = fp("draw", x.fcomip(1));
            fp("draw", x.fstp_st(0));
            if flags & 1 == 0 {
                event = Some(FIDGET);
            }
        }
    }
    if let Some(clip) = event {
        cx.call(call(CHANNEL_EVENT).eax(clip).args([user, slot, 1]))
            .await?;
    }
    if cx.read(|m| m.u8(s))? & 1 != 0 {
        cx.call(call(POSE).args([user, slot])).await?;
    }
    Ok(())
}
