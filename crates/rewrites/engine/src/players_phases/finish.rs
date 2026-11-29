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
//! | `S+98` live: `S+b0` = 1 when far, the length clamped to `[0.5, 1]` when near; the channel stepped; reset ([`Channel::reset`]) unless it already runs the wanted clip (`S+a0`), and with neither test the track `[4454e4]` when `S+84` is `0x400000c` | `b6760`, `1cb5b0`, `166c39` |
//! | near or far and `S+98` not live: bound (`0x60000d8` far, `0x6000060` near) and the track `[45dcd0]` | `b6760`, `1cb520`, `166c39` |
//! | `S+b8` live: with `S+84` `0xb000067` bound and set to `fmod(2 (W+188 + 1) dt + S+d4 [45dc6c], value) [45dcfc]`, else reset | `b6760`, `1cb520`, `1c6ea0`, `373b6a`, `1c6560` |
//! | `S+e4` damped toward 0; at 1, `S+e8` is 0; the manager stepped | `11eed0`, `1cd4e0` |
//! | at rest (speed 0, nothing held, the five axes 0) and `S+84` `0x400000c`: the idle timer `S+ec` against `S+ee` (drawn from the session's range when 0); past it, a random draw above `[G+9c]` sends `0x600005f`. Not at rest: the timer to 0, and `0x600005f` goes back to `0x400000c` | `187420`, `187a40`, `259d0`, `1469f0`, `166992` |
//! | `S` bit 0: the pose | `16760c` |
//!
//! The manager calls (`1cb710`, `1cc260`, `1cb5b0`, `1c6ea0`, `1c6560`,
//! `1cb520`, `b6760`, `1cd4e0`, `1d9320`) are Rust in
//! [`crate::animation_manager`] ([`Manager`], [`Channel`], [`tick_timer`]);
//! what they still call in the guest is in
//! [`crate::animation_manager::GUEST_CALLS`].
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

use guest_layout::entry::{EntryError, GuestCall, Regs, f80_from_f32};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use sim_players::seats::first_person::PoseBlend;
use x87::abi::arith_op;

use super::{Host, leaves};
use super::slot::{self, CHANNEL_EVENT, ONE, SESSION, TAGS};
use super::{BLOCK, SLOT_STRIDE, USER_SIZE, object_of};
use crate::animation_manager::{Channel, ClipQuery, Manager, Update, tick_timer};
use crate::light_constants::{Error, Sse, X87};

/// `16674e(user, slot)`, `ret 8`.
pub const SLOT_EVENT: u32 = 0x0016_674e;
/// `_CIfmod`: `st(1)` and `st(0)` in, the remainder in `st(0)`.
pub const FMOD: u32 = points::CRT_FMOD.base;
/// `16760c(user, slot)`, `ret 8`.
pub const POSE: u32 = points::FIRST_PERSON_POSE_UPDATE.base;
/// `166c39(eax user, ecx slot; value)`, `ret 4`.
pub const TRACK: u32 = 0x0016_6c39;

/// The palette and timer bridge for `166c39`. The palette has two adjacent
/// banks. Copy forward as retail does, before testing the timer.
pub fn blend_track(
    m: &mut dyn GuestMemory,
    user: u32,
    slot: u32,
    seconds: u32,
) -> Result<(), MemFault> {
    let block = m.u32(BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE));
    if m.u8(block)? & 2 == 0 {
        return Ok(());
    }
    let slot_address = block.wrapping_add(0xc).wrapping_add(slot.wrapping_mul(SLOT_STRIDE));
    let bank_index = slot.wrapping_add(user.wrapping_mul(2));
    let bank = m.u32(PALETTES)?.wrapping_add(bank_index << 12);
    let len = m.u32(slot_address.wrapping_add(0x300))? << 5;
    let mut transform = [0; 32];
    for offset in (0..len).step_by(transform.len()) {
        m.read_bytes(bank.wrapping_add(offset), &mut transform)?;
        m.write_bytes(bank.wrapping_add(0x800).wrapping_add(offset), &transform)?;
    }

    let timer = slot_address.wrapping_add(0x6c);
    let duration = m.u8(timer.wrapping_add(1))? as i8;
    let previous = if duration == 0 {
        PoseBlend { elapsed: 0, duration, flags: 0 }
    } else {
        PoseBlend {
            elapsed: m.u8(timer)? as i8,
            duration,
            flags: m.u8(timer.wrapping_add(3))?,
        }
    };
    let tick_seconds = if duration == 0 {
        0.0
    } else {
        f32::from_bits(m.u32(m.u32(TIME)?.wrapping_add(4))?)
    };
    let seconds = f32::from_bits(seconds);
    if previous.accepts(seconds, tick_seconds) {
        let rate = m.u16(m.u32(TIME)?.wrapping_add(2))? as i16;
        let next = previous.restart_forward(seconds, rate);
        m.set_u8(timer, next.elapsed as u8)?;
        m.set_u8(timer.wrapping_add(1), next.duration as u8)?;
        m.set_u8(timer.wrapping_add(3), next.flags)?;
    }
    Ok(())
}

/// The callbacks slot 0 and slot 1 hand to the manager update ([`Manager::update`]).
pub const CALLBACKS: [u32; 2] = [0x0016_6d50, 0x0016_6d62];

/// Every function the finish calls as a guest call, and the two callbacks
/// it hands to the guest, less the slot module's own
/// ([`slot::GUEST_CALLS`]) and the manager's
/// ([`crate::animation_manager::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    CALLBACKS[0],
    CALLBACKS[1],
    SLOT_EVENT,
    FMOD,
    POSE,
];

/// The frame the guest keeps under its caller: the argument, the return
/// word, `ebp`, `0x2c` bytes of locals and three saved registers.
pub const FRAME: u32 = 0x50;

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

fn word(cx: &impl Host, at: u32) -> Result<u32, MemFault> {
    cx.read(|m| m.u32(at))
}

fn half(cx: &impl Host, at: u32) -> Result<u16, MemFault> {
    cx.read(|m| m.u16(at))
}

fn put(cx: &impl Host, at: u32, v: u32) -> Result<(), MemFault> {
    cx.write(|m| m.set_u32(at, v))
}

fn put_half(cx: &impl Host, at: u32, v: u16) -> Result<(), MemFault> {
    cx.write(|m| m.set_u16(at, v))
}

/// The finish for `user`. `below` is the stack the caller keeps below its
/// entry; the finish's frame lies under it.
pub async fn run(cx: &impl Host, below: u32, user: u32) -> Result<(), EntryError> {
    let inner = below.wrapping_add(FRAME);
    let mut sse = Sse { mxcsr: MXCSR };
    let b = word(cx, BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE));
    let at = |o: u32| b.wrapping_add(o);
    let held = word(cx, at(4))?;
    if held == NONE {
        return Ok(());
    }
    let unit = cx.read(|m| object_of(m, held))?;
    let seat = slot::seat_id(cx, user)?;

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
    // Step 3: the four axes.
    let lo = word(cx, LO)?;
    let one = word(cx, ONE)?;
    let tick = || -> Result<u32, MemFault> { word(cx, word(cx, TIME)?.wrapping_add(4)) };
    let filter = |position: u32, velocity: u32, speed: u32, args: [u32; 5]| {
        cx.write(|m| leaves::filter(m, position, velocity, speed, args))
    };
    for (target, position) in [(0x1b0u32, 0x2030u32), (0x1b4, 0x2034)] {
        let target = word(cx, unit.wrapping_add(target))?;
        filter(at(position), at(position + 8), speed_a, [target, tick()?, accel_a, lo, F_ONE].map(spill))?;
    }
    let roll = fp("roll", sse.div(word(cx, at(0x2058))?, tick()?));
    let roll = fp("roll", sse.clamp(roll, lo, one));
    let pitch = fp("pitch", sse.div(lo, tick()?));
    let pitch = fp("pitch", sse.mul(pitch, word(cx, at(0x205c))?));
    let pitch = fp("pitch", sse.clamp(pitch, lo, one));
    for (target, position) in [(roll, 0x2040u32), (pitch, 0x2044)] {
        filter(at(position), at(position + 8), speed_b, [target, tick()?, accel_b, lo, F_ONE].map(spill))?;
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
            let smoothed = cx.read(|m| leaves::smooth(m, input, spill(previous)))?;
            put(cx, at(0x2058 + 4 * k), smoothed)?;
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
            if cx.read(|m| leaves::user_test(m, user))? == 0 {
                on = u8::from(cx.read(|m| leaves::animation_valid(m, sa(8)))?);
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
                    one,
                },
            )
            .await?;
        }
        let t = half(cx, sa(0xf0))?.wrapping_sub(1);
        put_half(cx, sa(0xf0), t)?;
        if (t as i16) <= 0 && cx.read(|m| leaves::paused(m))? == 0 {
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
        cx.write(|memory| tick_timer(memory, at(0x202c)))?;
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
    one: u32,
}

/// Step 6, `0x167102..0x1675ad`.
async fn weapon_slot(cx: &impl Host, inner: u32, sse: &mut Sse, v: Slot) -> Result<(), EntryError> {
    let call = |target: u32| GuestCall::new(target).reserve(inner);
    let Slot {
        user,
        slot,
        b,
        s,
        unit,
        seat,
        state,
        one,
    } = v;
    let sa = |o: u32| s.wrapping_add(o);
    let live = |channel: u32| cx.read(|m| Channel(channel).is_bound(m));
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
    let manager = Manager(sa(8));
    let updated = manager.update(cx, inner, Update::from(args)).await?;
    if updated && cx.read(|m| m.u8(sa(0x19)))? & 0xa != 0 {
        cx.call(call(SLOT_EVENT).args([user, slot])).await?;
    }

    // The near and far tests.
    let length = cx.read(|m| leaves::length(m, unit.wrapping_add(0x1b0)))?;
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
    let mut far = above && cx.read(|m| leaves::unit_flag(m, unit_handle))? != 0;
    if cx.read(|m| leaves::unit_flag_2(m, unit_handle))? != 0 {
        near = false;
        far = false;
    }
    if far {
        far = manager.lookup_named(cx, inner, FAR_CLIP).await?.is_bound();
    }
    let query = |name| ClipQuery { name, seat, weapon: KEY };

    // The channel `S+98`.
    let channel = sa(0x98);
    if live(channel)? {
        if near || far {
            let weight = if far {
                one
            } else {
                fp("weight", sse.clamp(length, word(cx, HALF)?, one))
            };
            put(cx, sa(0xb0), weight)?;
        }
        manager.step_channel(cx, inner, Channel(channel), 0, 0).await?;
        let clip = word(cx, sa(0xa0))?;
        let reset = if far {
            clip != FAR_CLIP
        } else if near {
            clip == FAR_CLIP
        } else {
            true
        };
        if reset {
            cx.write(|m| Channel(channel).reset(m))?;
            if !near && !far && word(cx, sa(0x84))? == IDLE {
                let seconds = word(cx, TRACK_IDLE)?;
                cx.write(|m| blend_track(m, user, slot, seconds))?;
            }
        }
    }
    if (near || far) && !live(channel)? {
        let (flags, name) = if far {
            (0x3f, FAR_CLIP)
        } else {
            (0x803f, NEAR_CLIP)
        };
        manager.bind(cx, inner, query(name), Channel(channel), flags).await?;
        let seconds = word(cx, TRACK_BOUND)?;
        cx.write(|m| blend_track(m, user, slot, seconds))?;
    }

    // The channel `S+b8`.
    let channel = sa(0xb8);
    if live(channel)? {
        if word(cx, sa(0x84))? != PHASED {
            cx.write(|m| Channel(channel).reset(m))?;
        } else {
            manager.bind(cx, inner, query(PHASE_NAME), Channel(channel), 0x803f).await?;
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
            let value = Channel(channel).duration(cx, inner).await?;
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
            Channel(channel).set_frame(cx, inner, scaled).await?;
        }
    }

    // The damping filter and the rest test.
    let position = sa(0xe4);
    let dt = word(cx, word(cx, TIME)?.wrapping_add(4))?;
    let damp = [0, dt, word(cx, DAMP_ACCEL)?, 0, F_ONE].map(spill);
    let speed = word(cx, BOUNDS[3])?;
    cx.write(|m| leaves::filter(m, position, sa(0xe8), speed, damp))?;
    if fp("damped", sse.equal(word(cx, position)?, one)) {
        put(cx, sa(0xe8), 0)?;
    }
    cx.write(|memory| Manager(sa(8)).tick_blends(memory))?;
    let moving = cx.read(|m| leaves::speed(m, user))?;
    let mut rest = fp("speed", sse.equal(moving, 0));
    if rest {
        rest = cx.read(|m| leaves::held(m, user))? == 0xffff;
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
            let seconds = cx.write(|m| leaves::range(m, random.wrapping_add(4), lo, hi))?;
            let ticks = cx.read(|m| leaves::seconds_to_ticks(m, seconds))?;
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
