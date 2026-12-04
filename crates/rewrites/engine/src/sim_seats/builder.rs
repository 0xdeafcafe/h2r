//! The local action builder `0x186ab0` (docs/live/sim-bench/sim-phantom-build.md,
//! "The builder body in Rust"): one local user's control update, the
//! dialog and input-block tests, the unit's weapon and grenade slots, the
//! zoom and flashlight latches, the interaction search, the facing of a
//! unit whose controller asked for it, and the 0x5c-byte action at `out`.
//!
//! A register-level body in the style of [`super::look`]: each segment
//! runs from the entry or a call's return site to the next call or the
//! return, buffering its stores in a plan, and leaves every register,
//! flag, x87 and SSE state the original leaves there. A segment that
//! cannot take its shape declines and the original runs from the same
//! point, with nothing written:
//!
//! - the direction flag set (the `rep stos` and `rep movs` copies);
//! - a float environment [`crate::sim_native::supported`] refuses, or an
//!   x87 step the x87 crate stops on (the facing's `fpatan` under a
//!   directed rounding mode);
//! - the grenade slot walk past [`SLOT_WALK`] steps (a slot count no tag
//!   has, on which the original spins);
//! - a read or write that faults.
//!
//! The callees [`GUEST_CALLS`] names stay the guest's, made in place by the
//! caller's driver: weapon selection `0xcdeb0` and the script look
//! `0x187510`, beside the control update `0x185be0` ([`super::look`]) and
//! the interaction search `0x151110` ([`super::interaction`]), which are
//! seats. The dialog test (`sim_players::seats::dialog`), the zoom test and
//! next level (`sim_players::seats::zoom`) and the CRT `fmod` are Rust. The zoom latch
//! and the final action are typed records in `sim_players::seats::action`.
use super::camera_mode::{self, director_kind};
use crate::light_constants::X87;
use crate::sim_native::{Memory, Result, plan::segment, sub_flags};
use crate::sim_objects::sse::{self, lane0, load};
use crate::sim_physics::{
    ARITH, arithmetic, byte, logic, pop, push,
    spatial::{finish_fpu, fp_error, load_fpu},
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_players::{
    seats::{
        action::{LocalAction, Zoom, selectable_weapon},
        camera_mode::DirectorKind,
        zoom::{HeldZoom, trigger_busy, zoom_allowed, zoom_next},
    },
    system::Entry,
};
use x87::abi::{arith_op, unary_op};

/// The callees the body still makes in the guest. The dialog test
/// (`0x148fff`, [`dialog_blocked`]), the zoom test and next level (`0xc85c0`, `0xc8960`, with their leaves `0xe6fe0`,
/// `0x100880`, `0x101010`) and the CRT `fmod` are Rust here
/// ([`sim_players::seats::zoom`], [`fmod`]); the control update and the
/// interaction search are seats of their own ([`super::look`],
/// [`super::interaction`]).
pub const GUEST_CALLS: &[u32] = &[
    CONTROL_UPDATE,
    WEAPON_SELECT,
    SCRIPT_LOOK,
    INTERACTION,
];

pub const BUILD: u32 = 0x0018_6ab0;
/// The return sites of the body's calls, sorted.
pub const SITES: &[u32] = &[0x186b1b, 0x186c05, 0x186e03, 0x186f0f];
const TEXT: std::ops::Range<u32> = BUILD..0x0018_709b;

/// The callees, in the body's order.
pub const CONTROL_UPDATE: u32 = super::look::UPDATE;
/// The ported callees, for the differentials.
pub const DIALOG_TEST: u32 = 0x0014_8fff;
pub const WEAPON_SELECT: u32 = 0x000c_deb0;
pub const ZOOM_ALLOWED: u32 = 0x000c_85c0;
pub const ZOOM_NEXT: u32 = 0x000c_8960;
pub const SCRIPT_LOOK: u32 = 0x0018_7510;
pub const INTERACTION: u32 = super::interaction::SEARCH;
pub const FMOD: u32 = sim_players::seats::crt::ENTRY;
const SETTINGS_STAGES: u32 = 0x134;
const SETTINGS_STAGE_COUNT: u32 = 0xb8;
const STATE_SET: u32 = 0x346;
const HAND: u32 = 0x212;
const HAND_WEAPONS: u32 = 0x218;
const FMOD_END: u32 = 0x0037_3b7f;

/// The grenade slot walk's bound: the original walks until it comes back
/// to the slot it started from, which a slot outside 0 and 1 never does
/// when neither of those holds a grenade.
pub const SLOT_WALK: u32 = 0x1_0000;

const PLAYERS: u32 = 0x004e_8c24;
const CONTROL_GLOBALS: u32 = 0x004e_d284;
const SETTINGS: u32 = 0x004e_034c;
const OBJECT_HEADER: u32 = 0x004e_0300;
const USERS: u32 = 0x004e_8c99;
const SLOWDOWN: u32 = 0x0051_0c50;
const PAUSE: u32 = 0x0051_0c54;
const SIM_GLOBALS: u32 = 0x004e_6948;
const PROFILE_FLAGS: u32 = 0x0054_e8e0;
const PROFILES: u32 = 0x0054_e9f4;
const PROFILE_STRIDE: u32 = 0xc70;
const ZOOM_THRESHOLD: u32 = 0x0045_dbbc;
const TINY: u32 = 0x0045_dbdc;
const TWO_PI: u32 = 0x0043_f17c;
const PI: u32 = 0x0045_e3a0;
const FULL_TURN: u32 = 0x0045_e088;
const HALF_TURN: u32 = 0x0045_dddc;
const DF: u32 = 1 << 10;

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

fn low16(word: u32, v: u16) -> u32 {
    (word & !0xffff) | u32::from(v)
}

fn sx8(v: u8) -> u32 {
    v as i8 as i32 as u32
}

fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

fn logic8(c: &mut CpuAbi, v: u8) {
    logic(c, u32::from(v), 0x80);
}

fn logic16(c: &mut CpuAbi, v: u16) {
    logic(c, u32::from(v), 0x8000);
}

fn logic32(c: &mut CpuAbi, v: u32) {
    logic(c, v, 1 << 31);
}

// Hand the point back to the original with nothing written.
fn declined(pc: u32) -> GuestFault {
    crate::sim_native::refuse(pc, crate::sim_native::Decline::Boundary)
}

type Unit = std::result::Result<(), GuestFault>;

fn forward(c: &CpuAbi, pc: u32) -> Unit {
    if c.eflags & DF != 0 { Err(crate::sim_native::refuse(pc, crate::sim_native::Decline::Direction)) } else { Ok(()) }
}

/// `rep stosd` / `rep movsd` with the direction flag clear: `ecx` words.
fn rep_stos(c: &mut CpuAbi, m: &mut impl Memory) -> Unit {
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, 4);
        c.ecx -= 1;
    }
    Ok(())
}

fn rep_movs(c: &mut CpuAbi, m: &mut impl Memory) -> Unit {
    while c.ecx != 0 {
        let v = m.u32(c.esi)?;
        m.set_u32(c.edi, v)?;
        c.edi = at(c.edi, 4);
        c.esi = at(c.esi, 4);
        c.ecx -= 1;
    }
    Ok(())
}

/// The object a handle names: `[[0x4e0300] + 0x44] + (handle & 0xffff) * 12 + 8`,
/// with `eax` and the index registers as the original leaves them.
fn object_index(c: &mut CpuAbi, handle: u32) -> u32 {
    let index = handle & 0xffff;
    logic32(c, index);
    index.wrapping_mul(3)
}

/// One body segment.
pub fn run(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> std::result::Result<Option<TransferAbi>, GuestFault> {
    segment::<96, _>(c, g, pc, TEXT, SITES, |c, p, pc| step(c, p, pc))
}

fn step(c: &mut CpuAbi, m: &mut impl Memory, pc: u32) -> Result {
    let sp = c.esp;
    match pc {
        BUILD => enter(c, m),
        0x186b1b => {
            c.eax = m.u32(at(c.esi, 0x24))?;
            let held = dialog_blocked(m, c.eax)?;
            c.eax = byte(c.eax, u8::from(held));
            c.edx = byte(c.edx, c.eax as u8);
            let cinematic = super::input::cinematic_barrier(|a| m.u8(a), |a| m.u32(a))?;
            push(c, m, 0x186b2b)?;
            c.esp = sp;
            c.eax = byte(c.eax, u8::from(cinematic));
            blocked(c, m, sp)
        }
        0x186c05 => {
            c.ebx = m.u32(OBJECT_HEADER)?;
            m.set_u8(at(c.ebp, 0x2a), c.eax as u8)?;
            weapon_index(c, m)
        }
        0x186e03 => flashlight(c, m, sp),
        0x186f0f => publish(c, m, sp),
        _ => Err(declined(pc)),
    }
}

/// `0x186ab0`..`0x186b16`: the frame, the user's control block in `ebp`,
/// then the control update with the action at `esp + 0x18`.
fn enter(c: &mut CpuAbi, m: &mut impl Memory) -> Result {
    c.esp = c.esp.wrapping_sub(0x54);
    c.eax = m.u32(PLAYERS)?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(at(c.esp, 0x64))?;
    c.edx = m.u32(CONTROL_GLOBALS)?;
    c.esi = (c.esi & 0xffff).wrapping_mul(0x21c);
    push(c, m, c.edi)?;
    let sp = c.esp;
    c.edi = m.u32(at(c.eax, 0x44))?;
    c.eax = sx16(m.u16(at(at(c.esi, c.edi), 0x28))?);
    c.esi = c.esi.wrapping_add(c.edi);
    c.ecx = c.eax.wrapping_mul(0x94);
    c.ebp = at(at(c.ecx, c.edx), 0x14);
    c.ecx = m.u32(SETTINGS)?;
    c.edx = m.u32(at(c.ecx, 0xf4))?;
    m.set_u32(at(sp, 0x14), c.edx)?;
    c.ecx = at(sp, 0x18);
    push(c, m, c.ecx)?;
    c.ecx = m.u32(at(c.esp, 0x74))?;
    c.edx = at(c.esp, 0x14);
    push(c, m, c.edx)?;
    c.edx = m.u32(at(c.esp, 0x74))?;
    push(c, m, c.ecx)?;
    push(c, m, c.edx)?;
    c.edx = m.u32(at(c.esi, 0x24))?;
    c.ebx = 0;
    logic32(c, 0);
    push(c, m, c.eax)?;
    m.set_u32(at(c.esp, 0x24), c.ebx)?;
    m.call(c, CONTROL_UPDATE, 0x186b1b)
}

/// `0x186b2b`: input blocked (a dialog, the console, the user's director)
/// clears the action but its zoom bit; then the unit's weapon state.
fn blocked(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    let dl = (c.edx as u8) | (c.eax as u8);
    c.edx = byte(c.edx, dl);
    logic8(c, dl);
    c.eax = sx16(m.u16(at(c.esi, 0x28))?).wrapping_mul(5) << 6;
    let dl = dl | m.u8(at(c.eax, 0x004e_8c9a))?;
    c.edx = byte(c.edx, dl);
    logic8(c, dl);
    if dl == 0 {
        c.eax = u32::MAX;
        logic32(c, c.eax);
    } else {
        forward(c, 0x186b2b)?;
        let cl = m.u8(at(sp, 0x39))?;
        sse::zero(c, 0);
        let cl = cl & 1;
        c.ecx = byte(c.ecx, cl);
        logic8(c, cl);
        m.set_u8(at(sp, 0x70), cl)?;
        c.eax = c.ebx;
        c.ecx = 0x13;
        c.edi = at(sp, 0x18);
        rep_stos(c, m)?;
        c.eax = u32::MAX;
        let zero = lane0(c, 0);
        m.set_u32(at(sp, 0x5c), zero)?;
        m.set_u32(at(sp, 0x60), zero)?;
        for offset in [0x40, 0x44, 0x48] {
            m.set_u32(at(sp, offset), c.eax)?;
        }
        m.set_u16(at(sp, 0x58), c.ebx as u16)?;
        let bits = at(sp, 0x39);
        let v = if cl == 0 { m.u8(bits)? & 0xfe } else { m.u8(bits)? | 1 };
        m.set_u8(bits, v)?;
        logic8(c, v);
    }
    // 0x186b8f
    c.edx = m.u32(c.ebp)?;
    sub_flags(c, c.edx, c.eax, 32);
    if c.edx == c.eax {
        return interaction(c, m, sp);
    }
    c.ebx = m.u32(OBJECT_HEADER)?;
    c.ecx = m.u32(at(c.ebx, 0x44))?;
    c.eax = object_index(c, c.edx);
    c.edi = m.u32(at(at(c.ecx, c.eax.wrapping_mul(4)), 8))?;
    let ax = m.u16(at(c.ebp, 0x28))?;
    c.eax = low16(c.eax, ax);
    let weapon = m.u16(at(c.edi, 0x214))?;
    sub_flags(c, u32::from(ax), u32::from(weapon), 16);
    m.set_u32(at(sp, 0x70), c.edi)?;
    if ax != weapon {
        c.ecx = m.u32(at(c.edi, 0x214))?;
        m.set_u32(at(c.ebp, 0x28), c.ecx)?;
    }
    // 0x186bcb
    let al = m.u8(at(sp, 0x34))?;
    let cl = m.u8(at(c.ebp, 0x2a))?;
    c.ecx = byte(c.ecx, cl);
    let al = al & 1;
    c.eax = byte(c.eax, al);
    logic8(c, al);
    let held = m.u8(at(c.edi, 0x213))?;
    sub_flags(c, u32::from(held), 0xff, 8);
    if held != 0xff {
        c.eax = byte(c.eax, 0);
        logic8(c, 0);
    }
    sub_flags(c, u32::from(cl), 0xff, 8);
    if cl == 0xff {
        c.ecx = byte(c.ecx, m.u8(at(c.edi, 0x212))?);
    }
    // 0x186bea
    let al = c.eax as u8;
    let cl = c.ecx as u8;
    logic8(c, al);
    if al == 0 {
        sub_flags(c, u32::from(cl), 0xff, 8);
        if cl != 0xff {
            return weapon_index(c, m);
        }
    }
    // 0x186bf3
    c.eax = low16(c.eax, u16::from(al));
    c.ecx = low16(c.ecx, cl as i8 as i16 as u16);
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    push(c, m, u32::MAX)?;
    push(c, m, c.edx)?;
    m.call(c, WEAPON_SELECT, 0x186c05)
}

/// Resolve the unit and weapon definitions for the typed inventory walk.
fn weapon_index(c: &mut CpuAbi, m: &mut impl Memory) -> Result {
    let sp = c.esp;
    c.edi = m.u32(c.ebp)?;
    let bodies = m.u32(at(m.u32(OBJECT_HEADER)?, 0x44))?;
    let unit = m.u32(at(bodies, (c.edi & 0xffff) * 12 + 8))?;
    let tags = m.u32(guest_layout::points::TAG_ENTRIES.base)?;

    push(c, m, 0x186c18)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    c.esp = sp;

    let mut last = u32::MAX;
    let selected = selectable_weapon(|slot| -> std::result::Result<bool, GuestFault> {
        let weapon = m.u32(at(unit, 0x218 + slot * 4))?;
        if weapon == u32::MAX {
            last = weapon;
            return Ok(false);
        }
        let body = m.u32(at(bodies, (weapon & 0xffff) * 12 + 8))?;
        let tag = m.u32(body)?;
        let definition = m.u32(at(tags, (tag & 0xffff) * 16 + 8))?;
        last = m.u32(at(definition, 0x12c))? >> 3;
        Ok(last & 1 != 0)
    })?;

    c.eax = u32::from(selected.unwrap_or(u16::MAX));
    c.ecx = last;
    c.edx = bodies;
    after_weapon_index(c, m, sp)
}

/// `0x186c18`: the unit's weapon slot against the block's, then its
/// grenade slot.
fn after_weapon_index(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    let ax = c.eax as u16;
    sub_flags(c, u32::from(ax), 0xffff, 16);
    if ax != 0xffff {
        c.edx = m.u32(at(sp, 0x70))?;
        let cx = m.u8(at(c.edx, 0x212))? as i8 as i16 as u16;
        c.ecx = low16(c.ecx, cx);
        sub_flags(c, u32::from(cx), u32::from(ax), 16);
        if cx != ax {
            m.set_u8(at(c.ebp, 0x2a), ax as u8)?;
            m.set_u8(at(c.ebp, 0x2b), 0xff)?;
        }
    }
    // 0x186c36
    let al = m.u8(at(c.ebp, 0x2a))?;
    c.eax = byte(c.eax, al);
    let next = m.u8(at(c.ebp, 0x2b))?;
    sub_flags(c, u32::from(al), u32::from(next), 8);
    if al == next {
        sub_flags(c, u32::from(al), 0xff, 8);
        if al != 0xff {
            m.set_u8(at(c.ebp, 0x2b), 0xff)?;
        }
    }
    // 0x186c46
    let cx = m.u16(at(c.ebp, 0x2c))?;
    c.ecx = low16(c.ecx, cx);
    sub_flags(c, u32::from(cx), 0xffff, 16);
    let mut held = false;
    if cx != 0xffff {
        c.eax = object_index(c, c.edi);
        c.edx = c.eax;
        c.eax = m.u32(at(c.ebx, 0x44))?;
        c.edx = m.u32(at(at(c.eax, c.edx.wrapping_mul(4)), 8))?;
        c.ecx = sx16(cx);
        let count = m.u8(at(at(c.edx, c.ecx), 0x23e))? as i8 as i16 as u16;
        c.eax = low16(c.eax, count);
        logic16(c, count);
        held = count != 0;
    }
    if !held {
        // 0x186c72
        c.eax = m.u32(at(sp, 0x70))?;
        let slot = m.u8(at(c.eax, 0x23d))? as i8 as i16 as u16;
        c.ecx = low16(c.ecx, slot);
        m.set_u16(at(c.ebp, 0x2c), slot)?;
    }
    // 0x186c82
    let wanted = m.u8(at(sp, 0x34))? & 2;
    logic8(c, wanted);
    if wanted == 0 {
        c.ecx = 0;
        logic32(c, 0);
        let cx = m.u16(at(c.ebp, 0x2c))?;
        c.ecx = u32::from(cx);
        sub_flags(c, c.ecx, 0xffff, 16);
        if cx != 0xffff {
            return grenade_count(c, m, sp, cx as i16);
        }
    }
    grenade_walk(c, m, sp)
}

/// The current grenade type keeps its slot when its signed stock is nonzero.
fn grenade_count(c: &mut CpuAbi, m: &mut impl Memory, sp: u32, slot: i16) -> Result {
    push(c, m, 0x186c9c)?;
    c.esp = sp;
    let bodies = m.u32(at(m.u32(OBJECT_HEADER)?, 0x44))?;
    c.edx = m.u32(at(bodies, (c.edi & 0xffff) * 12 + 8))?;
    c.ecx = slot as i32 as u32;
    let count = m.u8(at(at(c.edx, c.ecx), 0x23e))? as i8;
    let ax = count as i16 as u16;
    c.eax = low16((c.edi & 0xffff) * 3, ax);
    logic16(c, ax);
    if count != 0 {
        pause(c, m, sp)
    } else {
        grenade_walk(c, m, sp)
    }
}

/// `0x186ca1`: the next grenade slot with a grenade, from the block's.
fn grenade_walk(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    let cx = m.u16(at(c.ebp, 0x2c))?;
    c.ecx = low16(c.ecx, cx);
    c.eax = object_index(c, c.edi);
    c.edx = c.eax;
    c.eax = m.u32(at(c.ebx, 0x44))?;
    c.edi = m.u32(at(at(c.eax, c.edx.wrapping_mul(4)), 8))?;
    c.ebx = u32::MAX;
    logic32(c, c.ebx);
    sub_flags(c, u32::from(cx), 0xffff, 16);
    if cx == 0xffff {
        c.ecx = 0;
        logic32(c, 0);
    }
    c.eax = c.ecx;
    let mut steps = 0;
    loop {
        // 0x186cc3
        c.edx = sx16(c.eax as u16);
        let count = m.u8(at(at(c.edi, c.edx), 0x23e))?;
        sub_flags(c, u32::from(count), 0, 8);
        if (count as i8) > 0 {
            sub_flags(c, c.eax, c.ecx, 16);
            c.ebx = c.eax;
            if c.eax as u16 != c.ecx as u16 {
                break;
            }
        }
        // 0x186cd7
        sub_flags(c, c.eax, 1, 16);
        if c.eax as u16 == 1 {
            c.eax = 0;
            logic32(c, 0);
        } else {
            c.eax = c.edx.wrapping_add(1);
        }
        // 0x186ce4
        sub_flags(c, c.eax, c.ecx, 16);
        if c.eax as u16 == c.ecx as u16 {
            break;
        }
        steps += 1;
        if steps >= SLOT_WALK {
            return Err(crate::sim_native::unported(0x186cc3, "the weapon slot walk passes its bound"));
        }
    }
    // 0x186ce9
    m.set_u16(at(c.ebp, 0x2c), c.ebx as u16)?;
    pause(c, m, sp)
}

/// `0x186ced`: no zoom while the game is slowed, the console is up or
/// the tick is paused; else the camera mode.
fn pause(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    c.eax = m.u32(SLOWDOWN)?;
    logic32(c, c.eax);
    if c.eax != 0 {
        let cl = m.u8(at(c.eax, 5))?;
        c.ecx = byte(c.ecx, cl);
        logic8(c, cl);
        if cl != 0 {
            return no_zoom(c, m, sp);
        }
    }
    // 0x186d01
    c.ecx = m.u32(CONTROL_GLOBALS)?;
    let console = m.u8(at(c.ecx, 0x10))? & 1;
    logic8(c, console);
    if console != 0 {
        return no_zoom(c, m, sp);
    }
    c.eax = m.u32(PAUSE)?;
    let paused = m.u8(c.eax)?;
    sub_flags(c, u32::from(paused), 0, 8);
    if paused != 0 {
        let cl = m.u8(at(c.eax, 1))?;
        c.ecx = byte(c.ecx, cl);
        logic8(c, cl);
        if cl != 0 {
            return no_zoom(c, m, sp);
        }
    }
    // 0x186d26
    let user = sx16(m.u16(at(c.esi, 0x28))?);
    let camera = at(camera_mode::CAMERAS, user.wrapping_mul(camera_mode::CAMERA_LEN));
    c.ecx = m.u32(at(camera, 0xc))?;
    c.edx = 3;
    let director = director_kind(c.ecx);
    let blended = if director == DirectorKind::FirstPerson {
        let blend = m.u32(at(camera, 4))?;
        load(c, 0, blend);
        sse::ucomiss(c, blend, m.u32(camera_mode::BLEND_FIRST_PERSON)?) != 0x40
    } else {
        false
    };
    let special_flying = director == DirectorKind::Flying && m.u8(camera_mode::FLYING_MODE)? != 0;
    c.eax = director.mode(blended, special_flying) as u32;
    push(c, m, 0x186d2f)?;
    c.esp = sp;
    after_camera(c, m, sp)
}

/// `0x186d2f`.
fn after_camera(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    logic32(c, c.eax);
    if c.eax != 0 {
        return no_zoom(c, m, sp);
    }
    c.eax = m.u32(c.ebp)?;
    c.edi = u32::MAX;
    logic32(c, c.edi);
    sub_flags(c, c.eax, c.edi, 32);
    if c.eax == c.edi {
        return zoom_cleared(c, m, sp);
    }
    let allowed = zoom_permitted(m, c.eax)?;
    c.eax = byte(c.eax, u8::from(allowed));
    after_zoom_allowed(c, m, sp)
}

/// `0x148fff(index)`: the dialog sources hold the user's input blocked
/// (`sim_players::seats::dialog`). The sources are guest memory
/// (`[g+8]`, `[g+0xc]`; the mask record `[g+0x34]`, its `i16` at `+8`).
pub fn dialog_blocked(m: &impl Memory, index: u32) -> std::result::Result<bool, GuestFault> {
    sim_players::seats::dialog::dialog_blocked(
        index,
        |g| Ok(m.u32(at(g, 8))? != 0 || m.u32(at(g, 0xc))? != 0),
        |g| {
            let record = m.u32(at(g, 0x34))?;
            if record == 0 {
                return Ok(false);
            }
            Ok(sim_players::seats::dialog::mask_has(m.u16(at(record, 8))? as i16, index))
        },
    )
}

/// The object body a handle names.
fn body(m: &impl Memory, handle: u32) -> std::result::Result<u32, GuestFault> {
    let bodies = m.u32(at(m.u32(OBJECT_HEADER)?, 0x44))?;
    m.u32(at(bodies, (handle & 0xffff) * 12 + 8))
}

/// The tag definition of an object body.
fn definition(m: &impl Memory, object: u32) -> std::result::Result<u32, GuestFault> {
    let tags = m.u32(guest_layout::points::TAG_ENTRIES.base)?;
    m.u32(at(tags, (m.u32(object)? & 0xffff) * 16 + 8))
}

/// `0x100880` on a weapon handle, every trigger: the working trigger test.
/// The states are the words at `+0x224` of the object's 16-byte trigger
/// records, as many as the definition's count at `+0x2c0`.
fn weapon_busy(m: &impl Memory, weapon: u32) -> std::result::Result<bool, GuestFault> {
    let object = body(m, weapon)?;
    let count = m.u32(at(definition(m, object)?, 0x2c0))? as i32;
    let mut states = Vec::new();
    for i in 0..count.max(0) {
        states.push(m.u16(at(object, 0x224 + (i as u32 & 0xffff) * 16))? as i16);
    }
    Ok(trigger_busy(states))
}

/// `0xc85c0(unit)`: the unit may zoom (a parent, a state bit, a hand with a
/// working trigger refuse it).
pub fn zoom_permitted(m: &impl Memory, unit: u32) -> std::result::Result<bool, GuestFault> {
    let object = body(m, unit)?;
    let parent = m.u32(at(object, 0x14))? != u32::MAX;
    let set = at(object, sx16(m.u16(at(object, STATE_SET))?));
    zoom_allowed(
        parent,
        |bit| Ok(m.u32(at(set, 4 + (bit >> 5) * 4))? & (1 << (bit & 31)) != 0),
        |hand| {
            let slot = sx8(m.u8(at(object, HAND + hand as u32))?) as i16;
            if slot == -1 {
                return Ok(false);
            }
            let weapon = m.u32(at(object, HAND_WEAPONS + (slot as i32 as u32).wrapping_mul(4)))?;
            if weapon == u32::MAX {
                return Ok(false);
            }
            weapon_busy(m, weapon)
        },
    )
}

/// `0xc8960(unit; level)`: the level a zoom press selects.
pub fn next_zoom(m: &impl Memory, unit: u32, previous: i16) -> std::result::Result<i16, GuestFault> {
    let object = body(m, unit)?;
    let slot = sx8(m.u8(at(object, HAND))?) as i16;
    let weapon = if slot == -1 {
        u32::MAX
    } else {
        m.u32(at(object, HAND_WEAPONS + (slot as i32 as u32).wrapping_mul(4)))?
    };
    let held = if weapon == u32::MAX {
        None
    } else {
        let definition = definition(m, body(m, weapon)?)?;
        Some(HeldZoom {
            levels: m.u16(at(definition, 0x1fe))? as i16,
            holds_view: m.u8(at(definition, 0x12e))? & 1 != 0,
            busy: weapon_busy(m, weapon)?,
        })
    };
    zoom_next(held, previous, || {
        Ok(m.u32(at(m.u32(at(m.u32(SETTINGS)?, SETTINGS_STAGES))?, SETTINGS_STAGE_COUNT))? as i32)
    })
}

/// `0x186d4a`: the zoom button steps the zoom; held, it counts towards
/// the reset.
fn after_zoom_allowed(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    let al = c.eax as u8;
    logic8(c, al);
    if al == 0 {
        return zoom_cleared(c, m, sp);
    }
    let bl = m.u8(at(sp, 0x34))?;
    c.ebx = byte(c.ebx, bl);
    let pressed = bl & 4;
    logic8(c, pressed);
    if pressed != 0 {
        c.eax = m.u32(c.ebp)?;
        c.ecx = 0;
        logic32(c, 0);
        let mut zoom = read_zoom(m, c.ebp)?;
        zoom.press();
        c.ecx = u32::from(zoom.previous as u16);
        m.set_u16(at(c.ebp, 0x8a), zoom.previous as u16)?;
        let level = next_zoom(m, c.eax, zoom.previous)?;
        c.eax = level as i32 as u32;
        let mut zoom = read_zoom(m, c.ebp)?;
        zoom.selected(level);
        write_zoom(m, c.ebp, zoom)?;
        return script_look(c, m, sp);
    }
    let held = bl & 8 != 0;
    let mut zoom = read_zoom(m, c.ebp)?;
    let restored = zoom.update_hold(held);
    if restored {
        // Retail also leaves the restored level in DX until script_look.
        c.edx = low16(c.edx, zoom.level as u16);
    }
    write_zoom(m, c.ebp, zoom)?;
    script_look(c, m, sp)
}

fn read_zoom(m: &impl Memory, block: u32) -> std::result::Result<Zoom, GuestFault> {
    Ok(Zoom {
        level: m.u16(at(block, 0x2e))? as i16,
        previous: m.u16(at(block, 0x8a))? as i16,
        held_ticks: m.u16(at(block, 0x8c))? as i16,
        armed: m.u8(at(block, 0x89))?,
    })
}

fn write_zoom(m: &mut impl Memory, block: u32, zoom: Zoom) -> Unit {
    m.set_u16(at(block, 0x2e), zoom.level as u16)?;
    m.set_u8(at(block, 0x89), zoom.armed)?;
    m.set_u16(at(block, 0x8c), zoom.held_ticks as u16)
}

/// `0x186dce`.
fn no_zoom(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    c.edi = u32::MAX;
    logic32(c, c.edi);
    zoom_cleared(c, m, sp)
}

/// `0x186dd1`.
fn zoom_cleared(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    c.ebx = byte(c.ebx, m.u8(at(sp, 0x34))?);
    let mut zoom = read_zoom(m, c.ebp)?;
    zoom.disable();
    write_zoom(m, c.ebp, zoom)?;
    script_look(c, m, sp)
}

/// `0x186de0`: a user whose look a script does not hold reads it.
fn script_look(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    c.eax = sx16(m.u16(at(c.esi, 0x28))?);
    // `shl ecx, 6`: its flags are replaced by the `test` below.
    c.ecx = c.eax.wrapping_mul(5) << 6;
    let dl = m.u8(at(c.ecx, USERS))?;
    c.edx = byte(c.edx, dl);
    logic8(c, dl);
    if dl == 0 {
        c.edx = m.u32(at(sp, 0x2c))?;
        c.ecx = m.u32(at(sp, 0x28))?;
        push(c, m, c.edx)?;
        push(c, m, c.ecx)?;
        return m.call(c, SCRIPT_LOOK, 0x186e03);
    }
    flashlight(c, m, sp)
}

/// `0x186e03`: the flashlight's hold count, for a unit with no parent and
/// a profile that holds it.
fn flashlight(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    c.ecx = m.u32(at(sp, 0x70))?;
    let parent = m.u32(at(c.ecx, 0x14))?;
    sub_flags(c, parent, c.edi, 32);
    if parent != c.edi {
        m.set_u8(at(c.ebp, 0x30), 0)?;
    } else if !hold_count(c, m, sp)? {
        // 0x186e8d
        m.set_u8(at(c.ebp, 0x31), 0)?;
        m.set_u8(at(c.ebp, 0x30), 0)?;
    }
    zoom_toggle(c, m, sp)
}

/// `0x186e10`..`0x186e8b`: true when it set the hold count and its flag;
/// false at `0x186e8d`.
fn hold_count(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> std::result::Result<bool, GuestFault> {
    c.esi = m.u32(at(c.esi, 0x24))?.wrapping_mul(PROFILE_STRIDE);
    // `shr edx, 4` and `shr eax, 3`: replaced by the tests after them.
    c.edx = m.u32(at(c.esi, PROFILE_FLAGS))? >> 4;
    let on = (c.edx as u8) & 1;
    logic8(c, on);
    if on == 0 {
        return Ok(false);
    }
    c.eax = m.u32(at(c.esi, PROFILES))? >> 3;
    let al = (c.eax as u8) & 1;
    c.eax = byte(c.eax, al);
    logic8(c, al);
    m.set_u8(at(sp, 0x70), al)?;
    if al == 0 {
        return Ok(false);
    }
    // fld [ebp+18h]; fabs; fld threshold; fxch; fcomip; fstp st(0).
    let mut x = load_fpu(c);
    x.fld(m.u32(at(c.ebp, 0x18))?).map_err(fp_error)?;
    x.unary(unary_op::ABS).map_err(fp_error)?;
    x.fld(m.u32(ZOOM_THRESHOLD)?).map_err(fp_error)?;
    x.fxch(1).map_err(fp_error)?;
    let flags = x.fcomip(1).map_err(fp_error)?;
    x.fstp_st(0).map_err(fp_error)?;
    finish_fpu(c, m, x, 0x186e47, ZOOM_THRESHOLD)?;
    c.eflags = c.eflags & !ARITH | flags;
    c.eflags_defined |= ARITH;
    if flags & 0x41 != 0 {
        return Ok(false);
    }
    load(c, 0, m.u32(TINY)?);
    let small = lane0(c, 0);
    if sse::comiss(c, small, m.u32(at(sp, 0x2c))?) & 0x41 != 0 {
        return Ok(false);
    }
    let al = m.u8(at(c.ebp, 0x68))?;
    c.eax = byte(c.eax, al);
    logic8(c, al);
    if al != 0 {
        return Ok(false);
    }
    // `inc eax`: replaced by the `xor` or the `cmp` after it.
    c.eax = sx8(m.u8(at(c.ebp, 0x31))?).wrapping_add(1);
    if (c.eax as i32) < 0 {
        c.eax = 0;
        logic32(c, 0);
    } else {
        sub_flags(c, c.eax, 0x7f, 32);
        if (c.eax as i32) > 0x7f {
            c.eax = 0x7f;
        }
    }
    // 0x186e76
    let dx = c.eax as u8 as i8 as i16 as u16;
    c.edx = low16(c.edx, dx);
    m.set_u8(at(c.ebp, 0x31), c.eax as u8)?;
    c.eax = m.u32(at(sp, 0x14))?;
    let limit = m.u16(at(c.eax, 0x6e))?;
    sub_flags(c, u32::from(dx), u32::from(limit), 16);
    let over = u8::from((dx as i16) > (limit as i16));
    c.edx = byte(c.edx, over);
    m.set_u8(at(c.ebp, 0x30), over)?;
    Ok(true)
}

/// `0x186e95`: the zoom toggle's latch, outside a film's playback.
fn zoom_toggle(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    c.eax = m.u32(SIM_GLOBALS)?;
    c.edx = at(c.eax, 8);
    logic32(c, c.edx);
    if c.edx == 0 {
        return interaction(c, m, sp);
    }
    let mode = m.u8(at(c.eax, 0xd))?;
    sub_flags(c, u32::from(mode), 3, 8);
    if mode == 3 {
        return interaction(c, m, sp);
    }
    let toggle = (c.ebx as u8) & 0x40;
    logic8(c, toggle);
    if toggle == 0 {
        // 0x18708f
        m.set_u8(at(c.ebp, 0x92), 0)?;
    } else {
        let al = m.u8(at(c.ebp, 0x92))?;
        c.eax = byte(c.eax, al);
        logic8(c, al);
        if al == 0 {
            let on = m.u8(at(c.ebp, 0x91))?;
            logic8(c, on);
            let flipped = u8::from(on == 0);
            c.eax = byte(c.eax, flipped);
            m.set_u8(at(c.ebp, 0x92), 1)?;
            m.set_u8(at(c.ebp, 0x91), flipped)?;
        }
    }
    // 0x186ed2
    let bits = m.u8(at(sp, 0x30))? & 0x60;
    logic8(c, bits);
    let off = if bits != 0 {
        true
    } else {
        let bits = m.u32(at(sp, 0x30))? & 0x0463_0200;
        logic32(c, bits);
        bits != 0
    };
    if off {
        m.set_u8(at(c.ebp, 0x91), 0)?;
    }
    // 0x186eea
    let al = m.u8(at(c.ebp, 0x91))?;
    c.eax = byte(c.eax, al);
    logic8(c, al);
    if al != 0 {
        let parent = m.u32(at(c.ecx, 0x14))?;
        sub_flags(c, parent, c.edi, 32);
        if parent == c.edi {
            let v = m.u32(at(sp, 0x30))? | 0x4000;
            m.set_u32(at(sp, 0x30), v)?;
            logic32(c, v);
        }
    }
    interaction(c, m, sp)
}

/// `0x186f01`: the interaction search into the block at `ebp + 0x6c`.
fn interaction(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    c.ecx = m.u32(at(sp, 0x68))?;
    c.ebx = at(c.ebp, 0x6c);
    push(c, m, c.ebx)?;
    push(c, m, c.ecx)?;
    m.call(c, INTERACTION, 0x186f0f)
}

/// `0x186f0f`: the action's halves into the control block, and the facing
/// of a unit whose controller asked for it (`+0x348` bit 5).
fn publish(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    forward(c, 0x186f0f)?;
    let ax = m.u16(at(sp, 0x38))?;
    c.eax = low16(c.eax, ax);
    c.edx = m.u32(at(sp, 0x30))?;
    load(c, 0, m.u32(at(sp, 0x20))?);
    c.edi = at(c.ebp, 0x44);
    c.ecx = 9;
    c.esi = at(sp, 0x40);
    m.set_u32(at(sp, 0x68), c.edi)?;
    m.set_u16(at(c.ebp, 8), ax)?;
    c.eax = m.u32(c.ebp)?;
    sub_flags(c, c.eax, u32::MAX, 32);
    rep_movs(c, m)?;
    c.ecx = m.u32(at(sp, 0x18))?;
    m.set_u32(at(c.ebp, 4), c.edx)?;
    c.edx = m.u32(at(sp, 0x1c))?;
    m.set_u32(at(c.ebp, 0x20), lane0(c, 0))?;
    load(c, 0, m.u32(at(sp, 0x24))?);
    m.set_u32(at(c.ebp, 0x18), c.ecx)?;
    m.set_u32(at(c.ebp, 0x1c), c.edx)?;
    m.set_u32(at(c.ebp, 0x24), lane0(c, 0))?;
    if c.eax == u32::MAX {
        return copy_action(c, m, sp);
    }
    c.ecx = m.u32(OBJECT_HEADER)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = object_index(c, c.eax);
    let entry = at(c.edx, c.eax.wrapping_mul(4));
    let cl = m.u8(at(entry, 3))?;
    c.ecx = byte(c.ecx, cl);
    c.esi = entry;
    // `shl eax, cl`: replaced by the `test` below.
    c.eax = 1u32 << (cl & 31);
    let unit = (c.eax as u8) & 1;
    logic8(c, unit);
    if unit == 0 {
        return copy_action(c, m, sp);
    }
    c.esi = m.u32(at(c.esi, 8))?;
    let cl = m.u8(at(c.esi, 0x348))? >> 5;
    c.ecx = byte(c.ecx, cl);
    let asked = cl & 1;
    logic8(c, asked);
    if asked == 0 {
        return copy_action(c, m, sp);
    }
    let (x, y, z) = (
        m.u32(at(c.esi, 0x168))?,
        m.u32(at(c.esi, 0x16c))?,
        m.u32(at(c.esi, 0x170))?,
    );
    let mut f = load_fpu(c);
    let e = fp_error;
    f.fld(y).map_err(e)?;
    f.fld(x).map_err(e)?;
    f.unary(unary_op::PATAN).map_err(e)?;
    let yaw = f.fstp_m32().map_err(e)?;
    m.set_u32(at(c.ebp, 0x10), yaw)?;
    f.fld(y).map_err(e)?;
    f.fld(x).map_err(e)?;
    f.fld(z).map_err(e)?;
    f.fld_st(2).map_err(e)?;
    f.arith_reg(arith_op::MUL, 3, 0, true).map_err(e)?;
    f.fld_st(1).map_err(e)?;
    f.arith_reg(arith_op::MUL, 0, 2, false).map_err(e)?;
    f.arith_reg(arith_op::ADD, 3, 0, true).map_err(e)?;
    f.fxch(2).map_err(e)?;
    f.unary(unary_op::SQRT).map_err(e)?;
    f.fxch(2).map_err(e)?;
    f.fxch(1).map_err(e)?;
    f.fxch(2).map_err(e)?;
    f.unary(unary_op::PATAN).map_err(e)?;
    f.fstp_st(1).map_err(e)?;
    let pitch = f.fstp_m32().map_err(e)?;
    m.set_u32(at(c.ebp, 0x14), pitch)?;
    f.fld(m.u32(at(c.ebp, 0x10))?).map_err(e)?;
    f.fadd_m(m.u32(TWO_PI)?).map_err(e)?;
    X87::ok(x87::abi::ld_f64(&mut f.0, m.u64(FULL_TURN)?)).map_err(e)?;
    fmod(c, m, f)?;
    wrapped_yaw(c, m, sp)
}

/// `0x186feb`: the yaw stored, the pitch wrapped the same way.
fn wrapped_yaw(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    let mut x = load_fpu(c);
    let yaw = x.fstp_m32().map_err(fp_error)?;
    m.set_u32(at(c.ebp, 0x10), yaw)?;
    x.fld(m.u32(at(c.ebp, 0x14))?).map_err(fp_error)?;
    x.fadd_m(m.u32(PI)?).map_err(fp_error)?;
    X87::ok(x87::abi::ld_f64(&mut x.0, m.u64(FULL_TURN)?)).map_err(fp_error)?;
    fmod(c, m, x)?;
    wrapped_pitch(c, m, sp)
}

/// `0x187002`: the pitch stored, then the facing request cleared.
fn wrapped_pitch(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    let mut x = load_fpu(c);
    x.arith_m(arith_op::SUB, m.u32(HALF_TURN)?).map_err(fp_error)?;
    let pitch = x.fstp_m32().map_err(fp_error)?;
    let slot = at(c.ebp, 0x14);
    m.set_u32(slot, pitch)?;
    finish_fpu(c, m, x, 0x187008, slot)?;
    let flags = at(c.esi, 0x348);
    let v = m.u8(flags)? & 0xdf;
    m.set_u8(flags, v)?;
    logic8(c, v);
    copy_action(c, m, sp)
}

/// The CRT `_CIfmod` (`0x373b6a`, through the dispatcher `0x3733cc`) on the
/// x87 stack: `st(1)` the dividend, `st(0)` the divisor, both popped for
/// the remainder. The classes the dispatcher's table maps (see
/// [`sim_players::seats::crt`]):
///
/// - two normal operands: `fxch`, `fprem` until C2 clears, `fstp st(1)`
///   (`0x373b74`..`0x373b81`);
/// - a zero dividend over a normal divisor: both popped and `+0` loaded
///   (`0x327e68`);
/// - anything else (a NaN, an infinity, a denormal or zero divisor) is
///   unported and names the gap: both call sites divide a sum of finite
///   floats by the finite constant `2 * pi`.
///
/// What it leaves besides the stack: the status word the last `fprem`
/// set, and the last-instruction state of the `fstp` that ends the CRT's
/// loop (the zero path's `fldz` is not tracked). The registers and flags
/// the CRT clobbers are dead at both call sites.
fn fmod(c: &mut CpuAbi, m: &mut impl Memory, mut x: X87) -> Unit {
    fmod_stack(&mut x)?;
    finish_fpu(c, m, x, FMOD_END, FULL_TURN)
}

/// [`fmod`] on the stack alone.
fn fmod_stack(x: &mut X87) -> Unit {
    let tag = |x: &X87, i: u32| x.0.tag_of(x.0.phys(i));
    let (divisor, dividend) = (tag(x, 0), tag(x, 1));
    let valid = x87::abi::TAG_VALID;
    let zero = x87::abi::TAG_ZERO;
    if divisor != valid || (dividend != valid && dividend != zero) {
        return Err(crate::sim_native::unported(FMOD, "fmod of a NaN, infinity, denormal or zero divisor"));
    }
    if dividend == zero {
        x.fstp_st(0).map_err(fp_error)?;
        x.fstp_st(0).map_err(fp_error)?;
        x.fld(0).map_err(fp_error)?;
        return Ok(());
    }
    x.fxch(1).map_err(fp_error)?;
    while {
        x.unary(unary_op::PREM).map_err(fp_error)?;
        x.0.status & 0x0400 != 0
    } {}
    x.fstp_st(1).map_err(fp_error)
}

/// Publish the completed action and return through the old entry ABI.
fn copy_action(c: &mut CpuAbi, m: &mut impl Memory, sp: u32) -> Result {
    forward(c, 0x187012)?;
    let out = m.u32(at(sp, 0x74))?;
    // Preserve the initializer's scratch writes for the guest stack.
    push(c, m, 0x18701d)?;
    push(c, m, out)?;
    push(c, m, c.edi)?;
    let mut cleared = Entry::default();
    cleared.neutral();
    m.write_bytes(out, &cleared.0, 1)?;
    c.esp = sp;
    sse::zero(c, 0);

    let block = c.ebp;
    let interaction = words(m, c.ebx)?;
    let action = LocalAction {
        buttons: m.u32(at(block, 4))?,
        view_angles: floats(m, at(block, 0x10))?,
        movement: floats(m, at(block, 0x18))?,
        triggers: floats(m, at(block, 0x20))?,
        flags: m.u16(at(block, 8))?,
        weapon_selection: m.load(at(block, 0x28))?,
        grenade_slot: m.u16(at(block, 0x2c))? as i16,
        zoom_level: m.u16(at(block, 0x2e))? as i16,
        interaction,
        aim_assist: words(m, m.u32(at(sp, 0x68))?)?,
    };
    m.write_bytes(out, &Entry::from(action).0, 1)?;

    c.eax = interaction[1];
    c.ecx = 0;
    c.edx = interaction[2];
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = arithmetic(c, c.esp, 0x54, false);
    m.ret(c, 0x10)
}

fn words<const N: usize>(m: &impl Memory, base: u32) -> std::result::Result<[u32; N], GuestFault> {
    let mut words = [0; N];
    for (i, value) in words.iter_mut().enumerate() {
        *value = m.u32(at(base, 4 * i as u32))?;
    }
    Ok(words)
}

fn floats(m: &impl Memory, base: u32) -> std::result::Result<[f32; 2], GuestFault> {
    Ok(words::<2>(m, base)?.map(f32::from_bits))
}

#[cfg(test)]
mod fmod_tests {
    use super::*;

    fn stack(dividend: u64, divisor: u64) -> X87 {
        let mut x = X87::new(0x027f);
        x.fld_m64(dividend).unwrap();
        x.fld_m64(divisor).unwrap();
        x
    }

    fn top(x: &X87) -> u64 {
        x87::abi::st_f64(&x.0, 0).1.value
    }

    /// The divisor is the binary32 `2 * pi` the builder loads as a binary64.
    const FULL_TURN_BITS: u64 = 0x4019_21fb_6000_0000;

    #[test]
    fn the_full_turn_constant_is_a_binary32() {
        assert_eq!(f64::from_bits(FULL_TURN_BITS), f64::from(std::f32::consts::TAU));
    }

    #[test]
    // 6.283185 is a dividend just under a turn, not an approximation of tau.
    #[allow(clippy::approx_constant)]
    fn a_remainder_keeps_the_dividends_sign_and_pops_one() {
        let turn = f64::from_bits(FULL_TURN_BITS);
        for dividend in [1.0f64, 7.5, 6.283185, 12.9, 1.0e6, -3.0, -7.5, 0.25] {
            let mut x = stack(dividend.to_bits(), FULL_TURN_BITS);
            fmod_stack(&mut x).unwrap();
            assert_eq!(f64::from_bits(top(&x)), dividend % turn, "{dividend}");
            // One value is left: popping it empties the stack.
            x.fstp_st(0).unwrap();
            assert_eq!(x.0.top(), X87::new(0x027f).0.top());
        }
    }

    #[test]
    fn a_zero_dividend_is_positive_zero() {
        for zero in [0.0f64, -0.0] {
            let mut x = stack(zero.to_bits(), FULL_TURN_BITS);
            fmod_stack(&mut x).unwrap();
            assert_eq!(top(&x), 0);
        }
    }

    #[test]
    fn a_nan_or_infinite_dividend_is_a_named_gap() {
        for dividend in [f64::NAN, f64::INFINITY] {
            let mut x = stack(dividend.to_bits(), FULL_TURN_BITS);
            assert!(fmod_stack(&mut x).is_err());
        }
    }
}
