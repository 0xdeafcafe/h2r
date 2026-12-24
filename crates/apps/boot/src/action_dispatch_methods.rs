//! The unit action system's integer dispatch: finished, interrupted and
//! animation events, the reload, grenade, weapon switch, seat, open and
//! posture actions, as native Rust. Guest memory is read and written in the
//! retail order, registers and flags are left as the original leaves them,
//! and every guest callee is still called. A reload switch reads the guest's
//! own tables, so a value without a case jumps where retail jumps.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{
    CpuAbi, Dispatch, Guest, GuestFault, TransferAbi,
    guest::{Access, FaultReason},
};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:action-dispatch";
pub(crate) const NAME: &str = "Unit action dispatch";

/// The object header table; its entries are 12 bytes, the object at `+8`.
const OBJECTS: u32 = 0x4e0300;
const TAGS: u32 = 0x4e3b44;
const RANDOM: u32 = 0x4e7408;
/// One method table per action type.
const ACTION_TYPES: u32 = 0x46_77c8;
/// Four melee strike records of 12 bytes, the seat label at `+8`.
const STRIKES: u32 = 0x4407f4;

const PREPARE_SUBMIT: u32 = 0xb7360;
const REPORT_SUBMIT: u32 = 0x1e77c0;
const SUBMIT: u32 = 0xe6900;
const EVENT: u32 = 0xcf040;
const ANIMATION_STATE: u32 = 0xc7070;
const PLAY_ANIMATION: u32 = 0xe68c0;
const FINISHED: u32 = 0xe6960;
const POSTURE: u32 = 0xe70b0;
const HAS_ANIMATION: u32 = 0x10f3b0;
const FIND_ANIMATION: u32 = 0x10f340;
const CURRENT_ANIMATION: u32 = 0x10f630;
const QUEUE_ANIMATION: u32 = 0x10f430;
const REMAINING: u32 = 0x10f720;
const RELOAD: u32 = 0xe7110;
const RELOAD_WEAPON: u32 = 0x100880;
const INTERRUPT_RELOAD: u32 = 0x1015a0;
const PLAY_UNIT: u32 = 0x114040;
const THROW: u32 = 0xe7900;
const THROW_ANIMATE: u32 = 0xe7730;
const ATTACH_WEAPON: u32 = 0x100130;
const HOLSTER: u32 = 0x104080;
const HIDE_WEAPON: u32 = 0x10cd50;
const SEND_WEAPON: u32 = 0xee7f0;
const STOP_WEAPON: u32 = 0xc86e0;
const START_OVERLAY: u32 = 0x113e90;
const CLEAR_OVERLAY: u32 = 0x1140b0;
const DROP_WEAPON: u32 = 0x105fa0;
const DELETE_WEAPON: u32 = 0x100350;
const CAN_SWITCH: u32 = 0x110ab0;
const SWITCH_START: u32 = 0xe8510;
const SWITCH_END: u32 = 0xe8460;
const READY_WEAPON: u32 = 0xe8720;
const VEHICLE_ANIMATION: u32 = 0xe92e0;
const OPEN_VEHICLE: u32 = 0x1cdf50;
const HAS_SEAT: u32 = 0x168470;
const ENTER_SEAT: u32 = 0xea1f0;
const ENTRY_DONE: u32 = 0xea6b0;
const ENTRY_STATE: u32 = 0xd1360;
const EXIT: u32 = 0xeac90;
const EXIT_SEAT: u32 = 0xea8e0;
const SWAP_SEAT: u32 = 0xd0f30;
const EJECT: u32 = 0xeb520;
const DETACH_PHYSICS: u32 = 0x152140;
const POSTURE_EXIT: u32 = 0xec050;
const POSTURE_EXIT_END: u32 = 0xec0d0;
const STOP_FLIGHT: u32 = 0xe5750;
const SET_POSTURE: u32 = 0xee090;
const CLEAR_ACTION: u32 = 0x1e54d0;
const PERCH_DONE: u32 = 0xe4770;
const DEPLOY: u32 = 0xeda70;
const EMIT: u32 = 0xed600;

type Step = Result<TransferAbi, GuestFault>;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    resumes: &'static [u32],
    /// The direct callees.
    calls: &'static [u32],
}

const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
    resumes: &'static [u32],
    calls: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        calls,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0xe6800, 39, 0x82cb7fdbc635d481, can_act, &[], &[]),
    site(SUBMIT, 88, 0x135e3b632dcfef2e, submit, &[0xe6915, 0xe6919, 0xe6952], &[PREPARE_SUBMIT, REPORT_SUBMIT]),
    site(FINISHED, 84, 0x5d579c7d4204a36b, finished, &[0xe6993], &[]),
    site(0xe69c0, 84, 0x578942382dc61a17, interrupted, &[0xe69f3], &[]),
    site(0xe6a20, 217, 0xfd1a1ea82f7ccc3a, animation_event, &[0xe6a5c, 0xe6a98, 0xe6ae2, 0xe6af5], &[EVENT, FINISHED]),
    site(0xe6b00, 1155, 0x3b0640c8c3f82e1e, animation_finished, &[0xe6b58, 0xe6ba3, 0xe6bc8, 0xe6bfd, 0xe6c12, 0xe6c91, 0xe6cb0, 0xe6cf2, 0xe6d0f, 0xe6d30, 0xe6d6f, 0xe6d90, 0xe6db1, 0xe6dce, 0xe6e24, 0xe6e45, 0xe6e77, 0xe6f5f], &[ANIMATION_STATE, FINISHED, POSTURE, PLAY_ANIMATION]),
    site(0xe6fe0, 62, 0xcdfcab68093b083c, executing, &[], &[]),
    site(0xe7020, 139, 0xe124cfe6a3e8974f, validate_animation, &[0xe703a, 0xe7052, 0xe706a, 0xe7086, 0xe7097], &[HAS_ANIMATION, FIND_ANIMATION, CURRENT_ANIMATION]),
    site(POSTURE, 38, 0x6215f05bda6cd139, current_posture, &[], &[]),
    site(0xe70e0, 34, 0x3716cf6872a63cd3, grenade_state, &[], &[]),
    site(0xe7280, 130, 0xce01cdba4aa5c194, reload_submit, &[0xe72d7], &[RELOAD]),
    site(0xe7320, 121, 0xe3af7077e30d28f7, reload_update, &[0xe7393], &[RELOAD_WEAPON]),
    site(0xe73c0, 123, 0x735b2bbb3fa9b0a5, reload_interrupt, &[0xe7438], &[INTERRUPT_RELOAD]),
    site(0xe8380, 160, 0x08ac81bc2b67adb9, grenade_update, &[0xe83cd, 0xe83dd, 0xe83fc, 0xe840f], &[PLAY_UNIT, THROW, THROW_ANIMATE]),
    site(0xe8420, 57, 0x8951f72eace09520, grenade_interrupt, &[0xe8451], &[THROW]),
    site(SWITCH_END, 172, 0x12565f15527b2a1f, switch_end, &[0xe84b7, 0xe84bf, 0xe84e4, 0xe84eb, 0xe8505], &[INTERRUPT_RELOAD, ATTACH_WEAPON, HOLSTER, HIDE_WEAPON, SEND_WEAPON]),
    site(SWITCH_START, 263, 0xf0b1cc32df2c9512, switch_start, &[0xe8579, 0xe859e, 0xe85ab, 0xe85c5, 0xe85de, 0xe85f6, 0xe860d], &[PLAY_UNIT, ATTACH_WEAPON, STOP_WEAPON, SEND_WEAPON, START_OVERLAY, SWITCH_END]),
    site(0xe8b20, 226, 0x22723c574f460fda, switch_update, &[0xe8b7d, 0xe8bb5, 0xe8bbc, 0xe8bcb, 0xe8bd9, 0xe8bee], &[CLEAR_OVERLAY, DROP_WEAPON, DELETE_WEAPON, CAN_SWITCH, SWITCH_START, READY_WEAPON]),
    site(0xe8c10, 249, 0xdb2b43810e558dfd, switch_interrupt, &[0xe8ca9, 0xe8cb1, 0xe8cbe, 0xe8cd0, 0xe8ce9, 0xe8cf1, 0xe8d02], &[PLAY_UNIT, ATTACH_WEAPON, STOP_WEAPON, SEND_WEAPON, START_OVERLAY, SWITCH_END, READY_WEAPON]),
    site(0xe8d10, 199, 0x332ef316868e9745, switch_finished, &[0xe8d77, 0xe8d7f, 0xe8d8c, 0xe8d9e, 0xe8db7, 0xe8dbf, 0xe8dd2], &[PLAY_UNIT, ATTACH_WEAPON, STOP_WEAPON, SEND_WEAPON, START_OVERLAY, SWITCH_END, READY_WEAPON]),
    site(VEHICLE_ANIMATION, 144, 0x11f8cf8b9d68b97c, vehicle_animation, &[0xe930f, 0xe9320, 0xe9359], &[START_OVERLAY, VEHICLE_ANIMATION]),
    site(0xe9370, 389, 0xc31817d33c2401b8, open_submit, &[0xe9387, 0xe93d4, 0xe93f0, 0xe9416], &[VEHICLE_ANIMATION, OPEN_VEHICLE]),
    site(0xe9500, 389, 0x1285e16ee7b278b1, close_submit, &[0xe9517, 0xe9564, 0xe9580, 0xe95a6], &[VEHICLE_ANIMATION, OPEN_VEHICLE]),
    site(0xe99a0, 127, 0xe9ea7ce06323a2fe, choose_strike, &[0xe99c1], &[HAS_SEAT]),
    site(0xea1c0, 43, 0x3770e6fcd6c4e515, melee_interrupt, &[], &[]),
    site(0xea830, 161, 0x6579c56af609a74e, entry_submit, &[0xea887, 0xea89c, 0xea8bf], &[ENTER_SEAT, ENTRY_DONE, ENTRY_STATE]),
    site(0xeae60, 55, 0x45440f057a44cc12, exit_finished, &[0xeae94], &[EXIT]),
    site(0xeaea0, 16, 0x39a9967537952a70, exit_immediate, &[0xeaeab], &[EXIT_SEAT]),
    site(0xeb270, 201, 0x918f70f97b94e7e7, board_finished, &[0xeb2fa, 0xeb303, 0xeb31d, 0xeb324, 0xeb332], &[SWAP_SEAT, EXIT_SEAT, ENTER_SEAT, ENTRY_DONE]),
    site(EJECT, 123, 0x3ab6b798e56d3814, ejection_finished, &[0xeb564, 0xeb571], &[DETACH_PHYSICS, EXIT]),
    site(0xeb5a0, 44, 0x77a91f44097c171d, ejection_update, &[0xeb5b3, 0xeb5c4], &[PLAY_UNIT, EJECT]),
    site(POSTURE_EXIT, 115, 0xa1f49f23f001a3a5, posture_exit, &[0xec0a1, 0xec0bc], &[QUEUE_ANIMATION, POSTURE_EXIT_END]),
    site(0xec2d0, 82, 0xcf205d30352a790c, flight_exit, &[0xec2e3], &[POSTURE_EXIT]),
    site(0xec330, 67, 0x6eb592945e91b99f, flight_exit_finished, &[0xec35d, 0xec36e], &[POSTURE_EXIT_END, STOP_FLIGHT]),
    site(0xec940, 36, 0xbd2d930573148a1e, vault_submit, &[0xec961], &[SET_POSTURE]),
    site(0xec970, 36, 0x14122ffe7935842c, hoist_submit, &[0xec991], &[SET_POSTURE]),
    site(0xecb20, 85, 0xf4976a02894271e6, takeoff_finished, &[0xecb36, 0xecb59], &[POSTURE_EXIT_END, CLEAR_ACTION]),
    site(0xecb80, 234, 0xea8c4fffda121098, land_submit, &[0xecba6, 0xecbda, 0xecc0b, 0xecc47], &[SET_POSTURE, CURRENT_ANIMATION, QUEUE_ANIMATION, CLEAR_ACTION]),
    site(0xecc70, 72, 0x44b722aa776c2dec, land_finished, &[0xecc85, 0xeccb4], &[POSTURE_EXIT_END, CLEAR_ACTION]),
    site(0xeccc0, 126, 0x1adf621e4075072e, perch_submit, &[0xecd39], &[SET_POSTURE]),
    site(0xecd50, 100, 0x4f0bd0737ff747fc, perch_jump_submit, &[0xecd64], &[POSTURE_EXIT]),
    site(0xecfc0, 46, 0xb405369a89797d3f, leap_finished, &[0xecfeb], &[PERCH_DONE]),
    site(0xed680, 129, 0xaf3a88e559c2d8d9, emit_submit, &[0xed6d0, 0xed6e5, 0xed6f0], &[CURRENT_ANIMATION, VEHICLE_ANIMATION, EMIT]),
    site(0xeda30, 54, 0x45b1a7a3795e7bf4, flurry_submit, &[0xeda5a], &[QUEUE_ANIMATION]),
    site(0xedf10, 69, 0x61277a7593dc8034, turret_update, &[0xedf29, 0xedf3c, 0xedf45], &[CURRENT_ANIMATION, REMAINING, DEPLOY]),
    site(0xedf60, 53, 0x2c2adeb7390c65cf, turret_finished, &[0xedf92], &[DEPLOY]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES.iter().flat_map(|s| s.calls.iter().copied())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown action function at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate action function or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected action function at {entry:#x}"
        );
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn invalid(pc: u32) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

fn cmp16(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 16);
}

fn cmp8(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 8);
}

fn test(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v);
}

fn test8(c: &mut CpuAbi, v: u32) {
    logic_flags(c, v as u8 as i8 as u32);
}

fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

fn or(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a | b);
    a | b
}

fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

fn minus_one(c: &mut CpuAbi) -> u32 {
    logic_flags(c, u32::MAX);
    u32::MAX
}

/// Run an instruction that leaves CF as it was.
fn keep_carry(c: &mut CpuAbi, f: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    f(c);
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
}

fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(c, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

fn dec(c: &mut CpuAbi, a: u32) -> u32 {
    keep_carry(c, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

/// `inc r8`.
fn inc8(c: &mut CpuAbi, a: u8) -> u8 {
    let r = a.wrapping_add(1);
    keep_carry(c, |c| add_flags(c, u32::from(a) << 24, 1 << 24));
    let parity = u32::from(r.count_ones() % 2 == 0) << 2;
    let half = u32::from(a & 0xf == 0xf) << 4;
    c.eflags = c.eflags & !0x14 | parity | half;
    r
}

/// `neg r8`.
fn neg8(c: &mut CpuAbi, mut v: u32) -> u32 {
    sub_flags(c, 0, v, 8);
    let low = (v as u8).wrapping_neg();
    set_low(&mut v, low);
    v
}

/// `sbb r, r`: all ones if CF was set.
fn sbb_self(c: &mut CpuAbi) -> u32 {
    let carry = c.eflags & 1;
    sub(c, 0, carry)
}

/// `lea r, [r+r*2]`.
fn triple(v: u32) -> u32 {
    v.wrapping_mul(3)
}

fn set_low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

fn set_word(register: &mut u32, value: u32) {
    *register = *register & !0xffff | value & 0xffff;
}

fn byte(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(m.u8(addr)?.into())
}

fn signed_byte(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(m.u8(addr)? as i8 as u32)
}

fn word(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(u16::from_le_bytes(m.read(addr)?).into())
}

fn signed_word(m: &Guest, addr: u32) -> Result<u32, GuestFault> {
    Ok(i16::from_le_bytes(m.read(addr)?) as u32)
}

fn store_word(m: &mut Guest, addr: u32, v: u32) -> Result<(), GuestFault> {
    m.write(addr, (v as u16).to_le_bytes())
}

/// A multi-bit shift defines CF, SF, ZF and PF. The next guest access
/// can fault before another instruction overwrites them.
fn shifted(c: &mut CpuAbi, result: u32, carry: u32) -> u32 {
    logic_flags(c, result);
    c.eflags |= carry & 1;
    c.eflags_defined &= !0x800;
    result
}

fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    match count & 31 {
        0 => value,
        1 => {
            let result = shifted(c, value << 1, value >> 31);
            c.eflags |= ((value ^ result) >> 31) << 11;
            c.eflags_defined |= 0x800;
            result
        }
        n => shifted(c, value << n, value >> (32 - n)),
    }
}

fn action_word(c: &mut CpuAbi, index: u32) -> u32 {
    shifted(c, (index as i32 >> 5) as u32, index >> 4)
}

/// `mov r, [4E0300h]; mov r, [r+44h]`: the object entries.
fn entries_at(m: &Guest, register: &mut u32) -> Result<(), GuestFault> {
    *register = m.u32(OBJECTS)?;
    *register = m.u32(register.wrapping_add(0x44))?;
    Ok(())
}

/// `and eax, 0xffff; lea eax, [eax+eax*2]; mov r, [entries+eax*4+8]`: the
/// object of the handle in EAX, which a fault leaves as the tripled index.
fn unit(c: &mut CpuAbi, m: &Guest, entries: u32) -> Result<u32, GuestFault> {
    c.eax = triple(and(c, c.eax, 0xffff));
    m.u32(entries.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))
}

/// `or dword [addr], bits`: a faulting store leaves the flags.
fn or_dword(c: &mut CpuAbi, m: &mut Guest, addr: u32, bits: u32) -> Result<(), GuestFault> {
    let value = m.u32(addr)? | bits;
    m.set_u32(addr, value)?;
    logic_flags(c, value);
    Ok(())
}

/// `or`/`and byte [addr]` with the result `f` gives, flags after the store.
fn update_byte(
    c: &mut CpuAbi,
    m: &mut Guest,
    addr: u32,
    f: impl FnOnce(u8) -> u8,
) -> Result<(), GuestFault> {
    let value = f(m.u8(addr)?);
    m.set_u8(addr, value)?;
    test8(c, value.into());
    Ok(())
}

/// `movsx r, word [object+346h]; add r, object`: the unit's action component.
fn component(c: &mut CpuAbi, m: &Guest, object: u32) -> Result<u32, GuestFault> {
    let offset = signed_word(m, object.wrapping_add(0x346))?;
    Ok(add(c, offset, object))
}

fn ret(c: &mut CpuAbi, m: &mut Guest, cleanup: u32) -> Step {
    m.ret(c, cleanup)
}

/// Push `args` in order.
fn pushes(c: &mut CpuAbi, m: &mut Guest, args: &[u32]) -> Result<(), GuestFault> {
    for &v in args {
        push(c, m, v)?;
    }
    Ok(())
}

/// `arg n` of the current frame, `n` dwords above ESP.
fn at(c: &CpuAbi, offset: u32) -> u32 {
    c.esp.wrapping_add(offset)
}

fn can_act(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0xe6800 {
        return Err(invalid(pc));
    }
    let flags = m.u8(c.eax.wrapping_add(0x12))? & 1;
    test8(c, flags.into());
    let mut allowed = flags != 0;
    if allowed {
        let blocked = m.u8(c.eax.wrapping_add(0x11))? & 9;
        test8(c, blocked.into());
        allowed = blocked == 0;
    }
    c.eax = if allowed { 1 } else { zero(c) };
    c.ecx = zero(c);
    test8(c, c.eax);
    let result = u32::from(c.eax == 0);
    c.ecx = result;
    set_low(&mut c.eax, result as u8);
    ret(c, m, 0)
}

/// `0xe6900`: run the submit method of the action named at `[edi]` for unit
/// EAX, and report the result for a unit with a player.
fn submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        SUBMIT => {
            pushes(c, m, &[c.ecx, c.ebx, c.esi])?;
            c.esi = c.eax;
            c.eax = m.u32(c.edi)?;
            c.ebx = m.u32(ACTION_TYPES.wrapping_add(c.eax.wrapping_mul(4)))?;
            c.eax = c.esi;
            m.call(c, PREPARE_SUBMIT, 0xe6915)
        }
        0xe6915 => {
            pushes(c, m, &[c.edi, c.esi])?;
            let method = m.u32(c.ebx)?;
            m.call(c, method, 0xe6919)
        }
        0xe6919 => {
            cmp(c, c.esi, u32::MAX);
            let result = c.eax as u8;
            set_low(&mut c.ebx, result);
            m.set_u8(at(c, 8), result)?;
            if c.esi == u32::MAX {
                return submitted(c, m);
            }
            c.edx = m.u32(OBJECTS)?;
            c.eax = m.u32(c.edx.wrapping_add(0x44))?;
            c.esi = and(c, c.esi, 0xffff);
            c.ecx = triple(c.esi);
            c.eax = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(8))?;
            c.eax = m.u32(c.eax.wrapping_add(0x13c))?;
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return submitted(c, m);
            }
            c.ecx = m.u32(at(c, 8))?;
            c.edx = m.u32(c.edi)?;
            pushes(c, m, &[c.ecx, c.edx])?;
            m.call(c, REPORT_SUBMIT, 0xe6952)
        }
        0xe6952 => submitted(c, m),
        _ => Err(invalid(pc)),
    }
}

fn submitted(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    let result = c.ebx as u8;
    set_low(&mut c.eax, result);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    ret(c, m, 0)
}

fn finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    action_method(pc, c, m, FINISHED, 0xe6993, 8)
}

fn interrupted(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    action_method(pc, c, m, 0xe69c0, 0xe69f3, 0xc)
}

/// Call the action type's method at `slot`, then clear its action bit.
fn action_method(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
    entry: u32,
    resume: u32,
    slot: u32,
) -> Step {
    if pc == entry {
        entries_at(m, &mut c.edx)?;
        c.eax = c.ecx;
        c.eax = unit(c, m, c.edx)?;
        push(c, m, c.esi)?;
        c.esi = component(c, m, c.eax)?;
        c.eax = m.u32(ACTION_TYPES.wrapping_add(c.edi.wrapping_mul(4)))?;
        c.eax = m.u32(c.eax.wrapping_add(slot))?;
        test(c, c.eax);
        if c.eax != 0 {
            pushes(c, m, &[c.edi, c.ecx])?;
            return m.call(c, c.eax, resume);
        }
    } else if pc != resume {
        return Err(invalid(pc));
    }
    c.ecx = c.edi;
    c.ecx = and(c, c.ecx, 0x1f);
    c.edx = 1 << c.ecx;
    c.eax = action_word(c, c.edi);
    c.ecx = m.u32(c.esi.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(4))?;
    c.eax = c.esi.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(4);
    c.edx = !c.edx;
    c.ecx = and(c, c.ecx, c.edx);
    m.set_u32(c.eax, c.ecx)?;
    c.esi = pop(c, m)?;
    ret(c, m, 0)
}

fn animation_event(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe6a20 => {
            let flag = m.u8(at(c, 4))? & 1;
            test8(c, flag.into());
            if flag == 0 {
                return ret(c, m, 8);
            }
            cmp(c, c.eax, 0x0c00_0077);
            push(c, m, c.edi)?;
            match event_kind(c) {
                Event::Notify(code, resume) => {
                    push(c, m, code)?;
                    c.edi = c.esi;
                    m.call(c, EVENT, resume)
                }
                Event::Flagged => flagged_event(c, m),
                Event::None => event_end(c, m),
            }
        }
        0xe6a5c | 0xe6a98 | 0xe6af5 => event_end(c, m),
        0xe6ae2 => {
            let flag = m.u8(at(c, 0xc))? & 1;
            test8(c, flag.into());
            if flag != 0 {
                return event_end(c, m);
            }
            c.edi = 0x1a;
            c.ecx = c.esi;
            m.call(c, FINISHED, 0xe6af5)
        }
        _ => Err(invalid(pc)),
    }
}

enum Event {
    Notify(u32, u32),
    Flagged,
    None,
}

/// The `cmp`/`sub` tree over the event identifier, which consumes EAX.
fn event_kind(c: &mut CpuAbi) -> Event {
    let id = c.eax as i32;
    if id <= 0x0c00_0077 {
        if id == 0x0c00_0077 {
            return Event::Flagged;
        }
        cmp(c, c.eax, 0x0a00_05b9);
        if id > 0x0a00_05b9 {
            c.eax = sub(c, c.eax, 0x0b00_05b2);
            if c.eax == 0 {
                return Event::Flagged;
            }
            c.eax = sub(c, c.eax, 0x00ff_fac1);
            if c.eax == 0 {
                return Event::Flagged;
            }
            c.eax = sub(c, c.eax, 2);
            return last(c);
        }
        if id == 0x0a00_05b9 {
            return Event::Flagged;
        }
        cmp(c, c.eax, 0x0500_000a);
        if c.eax == 0x0500_000a {
            return Event::Flagged;
        }
        cmp(c, c.eax, 0x0900_06b2);
        if c.eax == 0x0900_06b2 {
            return Event::Notify(1, 0xe6a5c);
        }
        cmp(c, c.eax, 0x0a00_0040);
        return if c.eax == 0x0a00_0040 {
            Event::Flagged
        } else {
            Event::None
        };
    }
    cmp(c, c.eax, 0x0e00_067d);
    if id > 0x0e00_067d {
        c.eax = sub(c, c.eax, 0x1100_0074);
        if c.eax == 0 {
            return Event::Flagged;
        }
        c.eax = sub(c, c.eax, 2);
        if c.eax == 0 {
            return Event::Flagged;
        }
        c.eax = sub(c, c.eax, 0x0300_053d);
        return last(c);
    }
    if id == 0x0e00_067d {
        return Event::Flagged;
    }
    c.eax = sub(c, c.eax, 0x0c00_06b3);
    if c.eax == 0 {
        return Event::Notify(2, 0xe6a98);
    }
    c.eax = sub(c, c.eax, 0x1a);
    if c.eax == 0 {
        return Event::Flagged;
    }
    c.eax = sub(c, c.eax, 0x01ff_f96b);
    last(c)
}

fn last(c: &CpuAbi) -> Event {
    if c.eax == 0 {
        Event::Flagged
    } else {
        Event::None
    }
}

fn flagged_event(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.eax = c.esi;
    c.eax = unit(c, m, c.edx)?;
    c.ecx = signed_word(m, c.eax.wrapping_add(0x346))?;
    c.edx = m.u32(c.ecx.wrapping_add(c.eax).wrapping_add(4))?;
    c.edx >>= 0x1a;
    test8(c, c.edx & 1);
    if c.edx & 1 == 0 {
        return event_end(c, m);
    }
    push(c, m, 0)?;
    c.edi = c.esi;
    m.call(c, EVENT, 0xe6ae2)
}

fn event_end(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    ret(c, m, 8)
}

/// `0xe6b00`: after an animation, finish the action and pick the next one.
/// Locals at `esp0-8` and `esp0-4` are the two animation identifiers the
/// caller receives through its second and third arguments.
fn animation_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe6b00 => {
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebp)?;
            c.eax = c.ebx;
            c.eax = and(c, c.eax, 0xffff);
            c.ebp = triple(c.eax);
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            c.ebp = shl(c, c.ebp, 2);
            push(c, m, c.esi)?;
            c.esi = m.u32(c.ecx.wrapping_add(c.ebp).wrapping_add(8))?;
            push(c, m, c.edi)?;
            c.edi = signed_word(m, c.esi.wrapping_add(0x346))?;
            c.eax = 0x0700_0101;
            m.set_u32(at(c, 0x10), c.eax)?;
            m.set_u32(at(c, 0xc), c.eax)?;
            c.eax = m.u32(at(c, 0x1c))?;
            c.edi = add(c, c.edi, c.esi);
            test(c, c.eax);
            if c.eax != 0 {
                c.edx = m.u32(c.eax)?;
                m.set_u32(at(c, 0x10), c.edx)?;
            }
            c.eax = m.u32(at(c, 0x20))?;
            test(c, c.eax);
            if c.eax != 0 {
                c.eax = m.u32(c.eax)?;
                m.set_u32(at(c, 0xc), c.eax)?;
            }
            c.ecx = c.ebx;
            m.call(c, ANIMATION_STATE, 0xe6b58)
        }
        0xe6b58 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return by_animation(c, m);
            }
            c.ecx = signed_word(m, c.esi.wrapping_add(0x12a))?;
            c.esi = m.u32(c.ecx.wrapping_add(c.esi).wrapping_add(0x70))?;
            for value in [0x1100_01b4, 0x1200_01b5, 0x0c00_06c3] {
                cmp(c, c.esi, value);
                if c.esi == value {
                    return finish(c, m, 0x24, 0xe6c12);
                }
            }
            for (value, edi, resume) in [(0x0500_0281, 0x2a, 0xe6ba3), (0x0500_0534, 0x2b, 0xe6bc8)]
            {
                cmp(c, c.esi, value);
                if c.esi == value {
                    return finish(c, m, edi, resume);
                }
            }
            for value in [0x0f00_0545, 0x1000_0546, 0x1100_0555, 0x1200_0547] {
                cmp(c, c.esi, value);
                if c.esi == value {
                    return finish(c, m, 0x2d, 0xe6c12);
                }
            }
            finish(c, m, 0x1c, 0xe6bfd)
        }
        0xe6ba3 => {
            c.esi = m.u32(at(c, 0x18))?;
            m.set_u32(at(c, 0xc), 0x0800_001e)?;
            m.set_u32(at(c, 0x10), 0x0600_0086)?;
            special(c, m)
        }
        0xe6bc8 => {
            c.esi = m.u32(at(c, 0x18))?;
            m.set_u32(at(c, 0xc), 0x0400_000c)?;
            m.set_u32(at(c, 0x10), 0x0600_0086)?;
            special(c, m)
        }
        0xe6c12 => {
            c.esi = m.u32(at(c, 0x18))?;
            m.set_u32(at(c, 0x10), 0x0700_0101)?;
            m.set_u32(at(c, 0xc), 0x0400_000c)?;
            special(c, m)
        }
        0xe6bfd => {
            c.esi = m.u32(at(c, 0x18))?;
            special(c, m)
        }
        0xe6c91 => {
            let posture = word(m, c.eax)?;
            cmp16(c, posture, 0);
            if posture == 0 {
                return finish(c, m, 0x1d, 0xe6d30);
            }
            c.edi = m.u32(c.edi.wrapping_add(8))?;
            c.edx = c.edi >> 8;
            test8(c, c.edx & 1);
            c.ecx = c.ebx;
            if c.edx & 1 != 0 {
                return finish(c, m, 0x28, 0xe6cb0);
            }
            c.eax = c.edi >> 0xe;
            test8(c, c.eax & 1);
            if c.eax & 1 != 0 {
                c.edi = 0x2e;
                return m.call(c, FINISHED, 0xe6d90);
            }
            finish(c, m, 0x27, 0xe6d30)
        }
        0xe6cb0 => set_next(c, m, 0x0600_0542, 0x0400_000c),
        0xe6d0f => set_next(c, m, 0x0500_00cb, 0x0400_000c),
        0xe6d30 => set_next(c, m, 0x0600_0086, 0x0800_001e),
        0xe6d6f => set_next(c, m, 0x0600_0542, 0x0400_000c),
        0xe6d90 => set_next(c, m, 0x0600_0086, 0x0400_000c),
        0xe6e24 => {
            m.set_u32(at(c, 0xc), 0x0d00_003f)?;
            deliver(c, m)
        }
        0xe6cf2 | 0xe6db1 | 0xe6dce | 0xe6e45 | 0xe6f5f => deliver(c, m),
        0xe6e77 => {
            m.set_u32(at(c, 0xc), 0x0400_000c)?;
            m.set_u32(at(c, 0x10), 0x0600_0086)?;
            special(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

/// Finish action `edi` of unit `ebx`, resuming at `resume`.
fn finish(c: &mut CpuAbi, m: &mut Guest, edi: u32, resume: u32) -> Step {
    c.edi = edi;
    c.ecx = c.ebx;
    m.call(c, FINISHED, resume)
}

/// `[esp+10h]` and `[esp+0Ch]`, then deliver.
fn set_next(c: &mut CpuAbi, m: &mut Guest, second: u32, third: u32) -> Step {
    m.set_u32(at(c, 0x10), second)?;
    m.set_u32(at(c, 0xc), third)?;
    deliver(c, m)
}

/// The animation-identifier switch (`0xe6c32`).
fn by_animation(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = m.u32(at(c, 0x18))?;
    let id = c.esi as i32;
    let is = |c: &mut CpuAbi, v: u32| {
        cmp(c, c.esi, v);
        c.esi == v
    };
    cmp(c, c.esi, 0x0800_061e);
    if id > 0x0800_061e {
        cmp(c, c.esi, 0x0e00_003b);
        if id > 0x0e00_003b {
            if is(c, 0x0f00_003a) {
                return finish(c, m, 0x31, 0xe6e77);
            }
            if is(c, 0x0f00_067f) || is(c, 0x1000_067e) {
                return overlay(c, m, 0x3a);
            }
            return special(c, m);
        }
        if id == 0x0e00_003b {
            return finish(c, m, 0x31, 0xe6e77);
        }
        cmp(c, c.esi, 0x0b00_006d);
        if id > 0x0b00_006d {
            if is(c, 0x0d00_0539) {
                return finish(c, m, 0x12, 0xe6e45);
            }
            return special(c, m);
        }
        if id == 0x0b00_006d {
            return overlay(c, m, 0x37);
        }
        c.eax = c.esi;
        c.eax = sub(c, c.eax, 0x0a00_003e);
        if c.eax == 0 {
            return finish(c, m, 0x30, 0xe6e24);
        }
        c.eax = sub(c, c.eax, 0x28);
        if c.eax == 0 {
            return overlay(c, m, 0x37);
        }
        return special(c, m);
    }
    if id == 0x0800_061e {
        m.set_u32(at(c, 0xc), 0x0400_000c)?;
        m.set_u32(at(c, 0x10), 0x0700_0101)?;
        return deliver(c, m);
    }
    cmp(c, c.esi, 0x0600_00cd);
    if id > 0x0600_00cd {
        cmp(c, c.esi, 0x0800_0025);
        if id > 0x0800_0025 {
            if is(c, 0x0800_00c4) {
                return finish(c, m, 0x20, 0xe6dce);
            }
            return special(c, m);
        }
        if id == 0x0800_0025 {
            return finish(c, m, 8, 0xe6db1);
        }
        if is(c, 0x0600_06ac) {
            return finish(c, m, 0x35, 0xe6d90);
        }
        if is(c, 0x0700_0543) {
            return finish(c, m, 0x2c, 0xe6d6f);
        }
        return special(c, m);
    }
    if id == 0x0600_00cd {
        return finish(c, m, 0x23, 0xe6d30);
    }
    cmp(c, c.esi, 0x0500_00c3);
    if id > 0x0500_00c3 {
        if is(c, 0x0600_00cc) {
            return finish(c, m, 0x22, 0xe6d0f);
        }
        return special(c, m);
    }
    if id == 0x0500_00c3 {
        return finish(c, m, 0x1f, 0xe6cf2);
    }
    if is(c, 0x0400_004a) {
        c.ecx = c.ebx;
        c.eax = at(c, 0x18);
        return m.call(c, POSTURE, 0xe6c91);
    }
    if is(c, 0x0400_069d) {
        return finish(c, m, 0x2f, 0xe6d90);
    }
    special(c, m)
}

/// `0xe6e87`: the two identifiers that only overlay for a weapon of type 3.
fn special(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.esi, 0x0600_0007);
    let (slot, code) = if c.esi == 0x0600_0007 {
        (0x212, 0x37)
    } else {
        cmp(c, c.esi, 0x0b00_053f);
        if c.esi != 0x0b00_053f {
            return deliver(c, m);
        }
        (0x213, 0x3a)
    };
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.ebp = m.u32(c.edx.wrapping_add(c.ebp).wrapping_add(8))?;
    let held = signed_byte(m, c.ebp.wrapping_add(slot))?;
    set_word(&mut c.eax, held);
    cmp16(c, c.eax, 0xffff);
    if c.eax as u16 == 0xffff {
        return deliver(c, m);
    }
    c.eax = c.eax as i16 as u32;
    c.eax = m.u32(
        c.ebp
            .wrapping_add(c.eax.wrapping_mul(4))
            .wrapping_add(0x218),
    )?;
    cmp(c, c.eax, u32::MAX);
    if c.eax == u32::MAX {
        return deliver(c, m);
    }
    c.eax = and(c, c.eax, 0xffff);
    c.edx = triple(c.eax);
    c.eax = m.u32(c.ecx.wrapping_add(0x44))?;
    c.ecx = m.u32(c.eax.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
    c.edx = m.u32(c.ecx)?;
    c.eax = m.u32(TAGS)?;
    c.edx = and(c, c.edx, 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.ecx = m.u32(c.edx.wrapping_add(c.eax).wrapping_add(8))?;
    let kind = word(m, c.ecx.wrapping_add(0x292))?;
    cmp16(c, kind, 3);
    if kind != 3 {
        return deliver(c, m);
    }
    overlay(c, m, code)
}

fn overlay(c: &mut CpuAbi, m: &mut Guest, code: u32) -> Step {
    c.ecx = code;
    push(c, m, c.ebx)?;
    m.call(c, PLAY_ANIMATION, 0xe6f5f)
}

fn deliver(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(at(c, 0x1c))?;
    test(c, c.eax);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    if c.eax != 0 {
        c.edx = m.u32(at(c, 4))?;
        m.set_u32(c.eax, c.edx)?;
    }
    c.eax = m.u32(at(c, 0x14))?;
    test(c, c.eax);
    if c.eax != 0 {
        c.ecx = m.u32(c.esp)?;
        m.set_u32(c.eax, c.ecx)?;
    }
    c.esp = add(c, c.esp, 8);
    ret(c, m, 0xc)
}

fn executing(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0xe6fe0 {
        return Err(invalid(pc));
    }
    entries_at(m, &mut c.edx)?;
    c.eax = unit(c, m, c.edx)?;
    push(c, m, c.esi)?;
    c.esi = signed_word(m, c.eax.wrapping_add(0x346))?;
    push(c, m, c.edi)?;
    c.edx = c.ecx;
    c.esi = add(c, c.esi, c.eax);
    c.ecx = and(c, c.ecx, 0x1f);
    c.edi = 1 << c.ecx;
    c.edx = action_word(c, c.edx);
    c.eax = m.u32(c.esi.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(4))?;
    c.eax = and(c, c.eax, c.edi);
    let set = c.eax != 0;
    c.edi = pop(c, m)?;
    c.eax = u32::from(set);
    // `neg; sbb; neg` leaves the flags of the second `neg`.
    let mask = if set { u32::MAX } else { 0 };
    sub_flags(c, 0, mask, 32);
    c.esi = pop(c, m)?;
    ret(c, m, 0)
}

fn validate_animation(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe7020 => {
            push(c, m, c.ecx)?;
            test(c, c.ebx);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(at(c, 0xc))?;
            if c.ebx != 0 {
                m.set_u8(c.ebx, 0)?;
            }
            push(c, m, c.ebp)?;
            c.edx = 0x0700_0101;
            c.eax = c.edi;
            m.call(c, HAS_ANIMATION, 0xe703a)
        }
        0xe703a => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return validated(c, m);
            }
            pushes(c, m, &[c.ebp, 0x0700_0101])?;
            c.eax = c.edi;
            m.call(c, FIND_ANIMATION, 0xe7052)
        }
        0xe7052 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return validated(c, m);
            }
            test(c, c.ebx);
            if c.ebx == 0 {
                return rejected(c, m);
            }
            push(c, m, c.esi)?;
            c.edx = at(c, 8);
            c.esi = at(c, 0x10);
            c.eax = c.edi;
            m.call(c, CURRENT_ANIMATION, 0xe706a)
        }
        0xe706a => {
            test8(c, c.eax);
            let found = c.eax as u8 != 0;
            c.esi = pop(c, m)?;
            if !found {
                return rejected(c, m);
            }
            let current = m.u32(at(c, 0xc))?;
            cmp(c, current, 0x0600_0085);
            if current != 0x0600_0085 {
                return rejected(c, m);
            }
            push(c, m, c.ebp)?;
            c.edx = 0x0600_0086;
            c.eax = c.edi;
            m.call(c, HAS_ANIMATION, 0xe7086)
        }
        0xe7086 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return accept(c, m);
            }
            pushes(c, m, &[c.ebp, 0x0600_0086])?;
            c.eax = c.edi;
            m.call(c, FIND_ANIMATION, 0xe7097)
        }
        0xe7097 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return rejected(c, m);
            }
            accept(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

fn accept(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.eax, 1);
    m.set_u8(c.ebx, 1)?;
    end_validation(c, m)
}

fn validated(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.eax, 1);
    end_validation(c, m)
}

fn rejected(c: &mut CpuAbi, m: &mut Guest) -> Step {
    set_low(&mut c.eax, 0);
    logic_flags(c, 0);
    end_validation(c, m)
}

fn end_validation(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.ecx = pop(c, m)?;
    ret(c, m, 4)
}

fn current_posture(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != POSTURE {
        return Err(invalid(pc));
    }
    entries_at(m, &mut c.edx)?;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = triple(c.ecx);
    c.ecx = m.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(8))?;
    c.edx = signed_word(m, c.ecx.wrapping_add(0x346))?;
    let posture = word(m, c.edx.wrapping_add(c.ecx).wrapping_add(0x36))?;
    set_word(&mut c.ecx, posture);
    store_word(m, c.eax, c.ecx)?;
    ret(c, m, 0)
}

fn grenade_state(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0xe70e0 {
        return Err(invalid(pc));
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.eax = unit(c, m, c.edx)?;
    c.ecx = signed_word(m, c.eax.wrapping_add(0x346))?;
    c.eax = signed_byte(m, c.ecx.wrapping_add(c.eax).wrapping_add(0xc))?;
    ret(c, m, 0)
}

/// A reload switch's two arms, or where else its `jmp` goes.
enum Arm {
    Zero,
    One,
    Elsewhere(TransferAbi),
}

/// `movzx r, byte [value+indices]`, unbounded, as retail has it.
fn switch_index(m: &Guest, value: u32, indices: u32) -> Result<u32, GuestFault> {
    byte(m, value.wrapping_add(indices))
}

/// `jmp [index*4+jumps]`, against the arms' addresses. An index of 2 reads
/// the zero after the two arms, so those values jump to address 0.
fn switch_arm(m: &Guest, index: u32, jumps: u32, arms: [u32; 2]) -> Result<Arm, GuestFault> {
    let target = m.u32(jumps.wrapping_add(index.wrapping_mul(4)))?;
    Ok(match target {
        t if t == arms[0] => Arm::Zero,
        t if t == arms[1] => Arm::One,
        t => Arm::Elsewhere(TransferAbi::jump(t)),
    })
}

fn reload_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe7280 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            pushes(c, m, &[c.ebx, c.ebp])?;
            c.ebp = m.u32(at(c, 0x10))?;
            push(c, m, c.esi)?;
            c.esi = m.u32(at(c, 0x10))?;
            c.eax = c.esi;
            c.eax = unit(c, m, c.edx)?;
            push(c, m, c.edi)?;
            c.edi = component(c, m, c.eax)?;
            c.eax = m.u32(c.ebp)?;
            c.ecx = zero(c);
            set_low(&mut c.ebx, 0);
            logic_flags(c, 0);
            let value = c.eax;
            cmp(c, value, 1);
            c.eax = switch_index(m, value, 0xe7310)?;
            c.ecx = u32::from((value as i32) > 1);
            match switch_arm(m, c.eax, 0xe7304, [0xe72c7, 0xe72cb])? {
                Arm::Zero => c.eax = zero(c),
                Arm::One => c.eax = 1,
                Arm::Elsewhere(jump) => return Ok(jump),
            }
            pushes(c, m, &[c.eax, c.ecx])?;
            m.call(c, RELOAD, 0xe72d7)
        }
        0xe72d7 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                c.ecx = m.u32(c.ebp)?;
                c.edx = action_word(c, c.ecx);
                c.eax = c.edi.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(4);
                c.ecx = and(c, c.ecx, 0x1f);
                c.edx = shl(c, 1, c.ecx);
                c.ecx = m.u32(c.eax)?;
                set_low(&mut c.ebx, 1);
                c.ecx = or(c, c.ecx, c.edx);
                m.set_u32(c.eax, c.ecx)?;
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            let taken = c.ebx as u8;
            set_low(&mut c.eax, taken);
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn reload_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe7320 => {
            c.ecx = m.u32(at(c, 4))?;
            entries_at(m, &mut c.edx)?;
            push(c, m, c.esi)?;
            c.ecx = and(c, c.ecx, 0xffff);
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c, 0x10))?;
            set_low(&mut c.eax, 0);
            logic_flags(c, 0);
            c.esi = minus_one(c);
            let value = c.edi;
            cmp(c, value, 1);
            c.ecx = triple(c.ecx);
            c.ecx = m.u32(c.edx.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(8))?;
            let slot = if value as i32 <= 1 { 0x212 } else { 0x213 };
            let held = signed_byte(m, c.ecx.wrapping_add(slot))?;
            set_word(&mut c.edx, held);
            cmp16(c, c.edx, 0xffff);
            if c.edx as u16 != 0xffff {
                c.edx = c.edx as i16 as u32;
                c.esi = m.u32(
                    c.ecx
                        .wrapping_add(c.edx.wrapping_mul(4))
                        .wrapping_add(0x218),
                )?;
            }
            c.ecx = switch_index(m, value, 0xe73a8)?;
            match switch_arm(m, c.ecx, 0xe739c, [0xe737a, 0xe737e])? {
                Arm::Zero => c.ecx = zero(c),
                Arm::One => c.ecx = 1,
                Arm::Elsewhere(jump) => return Ok(jump),
            }
            cmp(c, c.esi, u32::MAX);
            if c.esi != u32::MAX {
                push(c, m, c.ebx)?;
                c.ebx = c.ecx as i16 as u32;
                c.eax = c.esi;
                return m.call(c, RELOAD_WEAPON, 0xe7393);
            }
            reload_done(c, m)
        }
        0xe7393 => {
            c.ebx = pop(c, m)?;
            reload_done(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

fn reload_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    ret(c, m, 8)
}

fn reload_interrupt(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe73c0 => {
            let value = m.u32(at(c, 8))?;
            cmp(c, value, 1);
            c.eax = m.u32(at(c, 4))?;
            if value as i32 > 1 {
                c.ecx = m.u32(OBJECTS)?;
                c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                c.eax = unit(c, m, c.edx)?;
                let held = signed_byte(m, c.eax.wrapping_add(0x213))?;
                set_word(&mut c.ecx, held);
                c.edx = minus_one(c);
                cmp16(c, c.ecx, 0xffff);
                if c.ecx as u16 != 0xffff {
                    c.ecx = c.ecx as i16 as u32;
                    c.edx = m.u32(
                        c.eax
                            .wrapping_add(c.ecx.wrapping_mul(4))
                            .wrapping_add(0x218),
                    )?;
                }
            } else {
                c.eax = and(c, c.eax, 0xffff);
                c.edx = triple(c.eax);
                c.eax = m.u32(OBJECTS)?;
                c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
                c.eax = m.u32(c.ecx.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
                let held = signed_byte(m, c.eax.wrapping_add(0x212))?;
                set_word(&mut c.ecx, held);
                c.edx = minus_one(c);
                cmp16(c, c.ecx, 0xffff);
                if c.ecx as u16 != 0xffff {
                    c.edx = c.ecx as i16 as u32;
                    c.edx = m.u32(
                        c.eax
                            .wrapping_add(c.edx.wrapping_mul(4))
                            .wrapping_add(0x218),
                    )?;
                }
            }
            cmp(c, c.edx, u32::MAX);
            if c.edx == u32::MAX {
                return ret(c, m, 8);
            }
            c.eax = c.edx;
            m.call(c, INTERRUPT_RELOAD, 0xe7438)
        }
        0xe7438 => ret(c, m, 8),
        _ => Err(invalid(pc)),
    }
}

fn grenade_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe8380 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            pushes(c, m, &[c.ebx, c.ebp])?;
            c.ebp = m.u32(at(c, 0xc))?;
            c.eax = c.ebp;
            c.eax = unit(c, m, c.edx)?;
            push(c, m, c.esi)?;
            c.esi = component(c, m, c.eax)?;
            let count = m.u8(c.esi.wrapping_add(0xe))?;
            set_low(&mut c.eax, count);
            let count = inc8(c, count);
            set_low(&mut c.eax, count);
            m.set_u8(c.esi.wrapping_add(0xe), count)?;
            set_low(&mut c.ecx, count);
            c.eax = signed_byte(m, c.esi.wrapping_add(0xc))?;
            c.eax = dec(c, c.eax);
            set_low(&mut c.ebx, 1);
            if c.eax == 0 {
                cmp8(c, c.ecx, 2);
                if c.ecx as i8 >= 2 {
                    push(c, m, c.ebp)?;
                    return m.call(c, THROW_ANIMATE, 0xe840f);
                }
                return grenade_updated(c, m);
            }
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                let goal = byte(m, c.esi.wrapping_add(0xf))?;
                cmp8(c, c.ecx, goal);
                if (c.ecx as i8) < goal as i8 {
                    return grenade_updated(c, m);
                }
                pushes(c, m, &[0, 0, 0, c.ebp])?;
                return m.call(c, THROW, 0xe83fc);
            }
            c.eax = dec(c, c.eax);
            if c.eax != 0 {
                return grenade_updated(c, m);
            }
            push(c, m, c.edi)?;
            c.edi = 0x0d00_0021;
            c.eax = c.ebp;
            m.call(c, PLAY_UNIT, 0xe83cd)
        }
        0xe83cd => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return grenade_played(c, m);
            }
            c.edi = 0x1000_006c;
            c.eax = c.ebp;
            m.call(c, PLAY_UNIT, 0xe83dd)
        }
        0xe83dd => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return grenade_played(c, m);
            }
            c.edi = pop(c, m)?;
            m.set_u8(c.esi.wrapping_add(0xc), c.eax as u8)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        0xe83fc => grenade_updated(c, m),
        0xe840f => grenade_updated(c, m),
        _ => Err(invalid(pc)),
    }
}

fn grenade_played(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    grenade_updated(c, m)
}

fn grenade_updated(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    let result = c.ebx as u8;
    set_low(&mut c.eax, result);
    c.ebx = pop(c, m)?;
    ret(c, m, 8)
}

fn grenade_interrupt(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe8420 => {
            c.ecx = m.u32(at(c, 4))?;
            entries_at(m, &mut c.edx)?;
            push(c, m, c.esi)?;
            c.eax = c.ecx;
            c.eax = and(c, c.eax, 0xffff);
            push(c, m, 0)?;
            c.eax = triple(c.eax);
            c.eax = m.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            c.esi = signed_word(m, c.eax.wrapping_add(0x346))?;
            pushes(c, m, &[0, 1, c.ecx])?;
            c.esi = add(c, c.esi, c.eax);
            m.call(c, THROW, 0xe8451)
        }
        0xe8451 => {
            m.set_u8(c.esi.wrapping_add(0xc), 0)?;
            c.esi = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn switch_end(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        SWITCH_END => {
            push(c, m, c.ebx)?;
            let flag = c.eax as u8;
            set_low(&mut c.ebx, flag);
            c.eax = zero(c);
            test8(c, c.ebx);
            set_low(&mut c.eax, u8::from(c.ebx as u8 == 0));
            push(c, m, c.ebp)?;
            c.ebp = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = m.u32(at(c, 0x10))?;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = shl(c, triple(c.eax), 2);
            c.ecx = m.u32(c.ecx.wrapping_add(c.eax).wrapping_add(8))?;
            let held = signed_byte(m, c.ecx.wrapping_add(c.edi).wrapping_add(0x212))?;
            set_word(&mut c.edx, held);
            cmp16(c, c.edx, 0xffff);
            if c.edx as u16 == 0xffff {
                return switch_ended(c, m);
            }
            c.edx = c.edx as i16 as u32;
            push(c, m, c.esi)?;
            c.esi = m.u32(
                c.ecx
                    .wrapping_add(c.edx.wrapping_mul(4))
                    .wrapping_add(0x218),
            )?;
            cmp(c, c.esi, u32::MAX);
            if c.esi == u32::MAX {
                c.esi = pop(c, m)?;
                return switch_ended(c, m);
            }
            c.ecx = m.u32(c.ebp.wrapping_add(0x44))?;
            c.ebp = m.u32(c.ecx.wrapping_add(c.eax).wrapping_add(8))?;
            c.eax = c.esi;
            m.call(c, INTERRUPT_RELOAD, 0xe84b7)
        }
        0xe84b7 => {
            pushes(c, m, &[1, c.esi])?;
            m.call(c, ATTACH_WEAPON, 0xe84bf)
        }
        0xe84bf => {
            c.eax = c.esi;
            c.eax = and(c, c.eax, 0xffff);
            c.edx = triple(c.eax);
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            c.edx = m.u32(c.ecx.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
            push(c, m, c.esi)?;
            store_word(m, c.edx.wrapping_add(0x16e), 0)?;
            m.call(c, HOLSTER, 0xe84e4)
        }
        0xe84e4 => {
            c.eax = c.esi;
            m.call(c, HIDE_WEAPON, 0xe84eb)
        }
        0xe84eb => {
            c.ecx = m.u32(at(c, 0x14))?;
            c.ebx = neg8(c, c.ebx);
            m.set_u8(c.edi.wrapping_add(c.ebp).wrapping_add(0x212), 0xff)?;
            c.ebx = sbb_self(c);
            c.ebx = add(c, c.ebx, 0x19);
            c.eax = c.ebx;
            m.call(c, SEND_WEAPON, 0xe8505)
        }
        0xe8505 => {
            c.esi = pop(c, m)?;
            switch_ended(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

fn switch_ended(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    ret(c, m, 4)
}

/// `13h` without the flag, `12h` with it: `neg cl; sbb ecx, ecx; add ecx, 13h`.
fn weapon_message(c: &mut CpuAbi) {
    let bl = c.ebx as u8;
    set_low(&mut c.ecx, bl);
    c.ecx = neg8(c, c.ecx);
    c.ecx = sbb_self(c);
    c.ecx = add(c, c.ecx, 0x13);
}

/// `push 0; push 3E88B439h; push edi; push owner; dec ecx; and ecx, 3`.
fn overlay_args(c: &mut CpuAbi, m: &mut Guest, owner: u32) -> Result<(), GuestFault> {
    c.ecx = zero(c);
    test8(c, c.ebx);
    set_low(&mut c.ecx, u8::from(c.ebx as u8 != 0));
    pushes(c, m, &[0, 0x3e88_b439, c.edi, owner])?;
    c.ecx = dec(c, c.ecx);
    c.ecx = and(c, c.ecx, 3);
    Ok(())
}

/// The overlay animation for the flag, `D000539h` or `7000025h`, in EAX.
fn switch_animation(c: &mut CpuAbi) {
    let bl = c.ebx as u8;
    set_low(&mut c.eax, bl);
    c.eax = neg8(c, c.eax);
    c.eax = sbb_self(c);
    c.eax = and(c, c.eax, 0xfaff_faec);
    c.eax = add(c, c.eax, 0x0d00_0539);
}

fn switch_start(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        SWITCH_START => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(at(c, 8))?;
            c.ecx = zero(c);
            c.eax = c.ebp;
            c.eax = and(c, c.eax, 0xffff);
            test8(c, c.ebx);
            set_low(&mut c.ecx, u8::from(c.ebx as u8 == 0));
            c.eax = triple(c.eax);
            c.eax = m.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            push(c, m, c.esi)?;
            c.esi = minus_one(c);
            let held = signed_byte(m, c.ecx.wrapping_add(c.eax).wrapping_add(0x212))?;
            set_word(&mut c.ecx, held);
            cmp16(c, c.ecx, 0xffff);
            if c.ecx as u16 != 0xffff {
                c.edx = c.ecx as i16 as u32;
                c.esi = m.u32(
                    c.eax
                        .wrapping_add(c.edx.wrapping_mul(4))
                        .wrapping_add(0x218),
                )?;
            }
            cmp(c, c.esi, u32::MAX);
            set_low(&mut c.eax, 1);
            m.set_u8(at(c, 0xc), 1)?;
            if c.esi == u32::MAX {
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                return ret(c, m, 0xc);
            }
            push(c, m, c.edi)?;
            switch_animation(c);
            c.edi = c.eax;
            c.eax = c.ebp;
            m.call(c, PLAY_UNIT, 0xe8579)
        }
        0xe8579 => {
            test8(c, c.eax);
            let playing = c.eax as u8 != 0;
            c.eax = m.u32(at(c, 0x14))?;
            if playing {
                test8(c, c.eax);
                if c.eax as u8 == 0 {
                    c.edi = pop(c, m)?;
                    c.esi = pop(c, m)?;
                    c.ebp = pop(c, m)?;
                    return ret(c, m, 0xc);
                }
            }
            let force = m.u8(at(c, 0x18))?;
            set_low(&mut c.ecx, force);
            test8(c, c.ecx);
            if force != 0 {
                test8(c, c.eax);
                if c.eax as u8 != 0 {
                    return switch_now(c, m);
                }
            }
            pushes(c, m, &[c.eax, c.esi])?;
            m.call(c, ATTACH_WEAPON, 0xe859e)
        }
        0xe859e => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return switch_end_first(c, m);
            }
            push(c, m, 0)?;
            c.eax = c.ebp;
            m.call(c, STOP_WEAPON, 0xe85ab)
        }
        0xe85ab => {
            let force = m.u8(at(c, 0x18))?;
            set_low(&mut c.eax, force);
            test8(c, c.eax);
            if force != 0 {
                return switch_overlay(c, m);
            }
            weapon_message(c);
            c.eax = c.ecx;
            c.ecx = c.ebp;
            m.call(c, SEND_WEAPON, 0xe85c5)
        }
        0xe85c5 => switch_overlay(c, m),
        0xe85de => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return switch_now(c, m);
            }
            let skip = m.u8(at(c, 0x14))?;
            set_low(&mut c.eax, skip);
            test8(c, c.eax);
            m.set_u8(at(c, 0x10), skip)?;
            if skip == 0 {
                return switch_reported(c, m);
            }
            switch_end_first(c, m)
        }
        0xe85f6 => switch_reported(c, m),
        0xe860d => {
            let result = m.u8(at(c, 0x10))?;
            set_low(&mut c.eax, result);
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            ret(c, m, 0xc)
        }
        _ => Err(invalid(pc)),
    }
}

fn switch_overlay(c: &mut CpuAbi, m: &mut Guest) -> Step {
    overlay_args(c, m, c.ebp)?;
    m.call(c, START_OVERLAY, 0xe85de)
}

/// `0xe85ee`: end the old weapon's switch and report the slot's saved byte.
fn switch_end_first(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    let bl = c.ebx as u8;
    set_low(&mut c.eax, bl);
    m.call(c, SWITCH_END, 0xe85f6)
}

fn switch_reported(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let result = m.u8(at(c, 0x10))?;
    set_low(&mut c.eax, result);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    ret(c, m, 0xc)
}

/// `0xe8600`: end at once and report success.
fn switch_now(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    let bl = c.ebx as u8;
    set_low(&mut c.eax, bl);
    m.set_u8(at(c, 0x14), 1)?;
    m.call(c, SWITCH_END, 0xe860d)
}

fn switch_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe8b20 => {
            pushes(c, m, &[c.ebx, c.ebp, c.esi, c.edi])?;
            c.edi = m.u32(at(c, 0x14))?;
            c.eax = c.edi;
            c.eax = and(c, c.eax, 0xffff);
            c.esi = triple(c.eax);
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            c.esi = shl(c, c.esi, 2);
            c.eax = m.u32(c.ecx.wrapping_add(c.esi).wrapping_add(8))?;
            let kind = m.u32(at(c, 0x18))?;
            cmp(c, kind, 8);
            set_low(&mut c.ebx, u8::from(kind == 8));
            c.edx = zero(c);
            test8(c, c.ebx);
            set_low(&mut c.edx, u8::from(c.ebx as u8 == 0));
            m.set_u8(at(c, 0x14), 1)?;
            c.ebp = c.edx;
            let held = m.u8(c.eax.wrapping_add(c.ebp).wrapping_add(0x216))?;
            set_low(&mut c.ecx, held);
            let current = byte(m, c.eax.wrapping_add(c.ebp).wrapping_add(0x212))?;
            cmp8(c, c.ecx, current);
            if u32::from(held) != current {
                push(c, m, c.edi)?;
                return m.call(c, CAN_SWITCH, 0xe8bcb);
            }
            c.ebx = neg8(c, c.ebx);
            c.ebx = sbb_self(c);
            c.ebx = and(c, c.ebx, 0xfaff_faec);
            c.ebx = add(c, c.ebx, 0x0d00_0539);
            push(c, m, c.ebx)?;
            m.call(c, CLEAR_OVERLAY, 0xe8b7d)
        }
        0xe8b7d => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return switch_dropped(c, m);
            }
            c.edx = m.u32(OBJECTS)?;
            c.eax = m.u32(c.edx.wrapping_add(0x44))?;
            c.esi = m.u32(c.eax.wrapping_add(c.esi).wrapping_add(8))?;
            let held = signed_byte(m, c.esi.wrapping_add(c.ebp).wrapping_add(0x212))?;
            set_word(&mut c.eax, held);
            cmp16(c, c.eax, 0xffff);
            if c.eax as u16 == 0xffff {
                return switch_dropped(c, m);
            }
            c.ecx = c.eax as i16 as u32;
            c.esi = m.u32(
                c.esi
                    .wrapping_add(c.ecx.wrapping_mul(4))
                    .wrapping_add(0x218),
            )?;
            cmp(c, c.esi, u32::MAX);
            if c.esi == u32::MAX {
                return switch_dropped(c, m);
            }
            push(c, m, 0)?;
            c.ebx = c.esi;
            m.call(c, DROP_WEAPON, 0xe8bb5)
        }
        0xe8bb5 => {
            c.edx = c.esi;
            m.call(c, DELETE_WEAPON, 0xe8bbc)
        }
        0xe8bbc => switch_dropped(c, m),
        0xe8bcb => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                return switch_kept(c, m);
            }
            pushes(c, m, &[0, 0, c.edi])?;
            m.call(c, SWITCH_START, 0xe8bd9)
        }
        0xe8bd9 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return switch_kept(c, m);
            }
            pushes(c, m, &[0, 0, 0x0700_0101, c.edi])?;
            let bl = c.ebx as u8;
            set_low(&mut c.eax, bl);
            m.call(c, READY_WEAPON, 0xe8bee)
        }
        0xe8bee => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            set_low(&mut c.eax, 0);
            logic_flags(c, 0);
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn switch_dropped(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    set_low(&mut c.eax, 0);
    logic_flags(c, 0);
    c.ebx = pop(c, m)?;
    ret(c, m, 8)
}

fn switch_kept(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let result = m.u8(at(c, 0x14))?;
    set_low(&mut c.eax, result);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    ret(c, m, 8)
}

fn switch_interrupt(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe8c10 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.ecx = m.u32(at(c, 8))?;
            pushes(c, m, &[c.ebx, c.ebp, c.esi])?;
            c.esi = m.u32(at(c, 0x10))?;
            c.eax = c.esi;
            c.eax = and(c, c.eax, 0xffff);
            c.eax = shl(c, triple(c.eax), 2);
            c.edx = m.u32(c.edx.wrapping_add(c.eax).wrapping_add(8))?;
            c.ebp = signed_word(m, c.edx.wrapping_add(0x346))?;
            cmp(c, c.ecx, 8);
            set_low(&mut c.ebx, u8::from(c.ecx == 8));
            c.ebp = add(c, c.ebp, c.edx);
            push(c, m, c.edi)?;
            c.edi = c.ecx;
            c.ecx = and(c, c.ecx, 0x1f);
            c.edx = 1 << c.ecx;
            c.edi = action_word(c, c.edi);
            let mask = m.u32(c.ebp.wrapping_add(c.edi.wrapping_mul(4)).wrapping_add(4))?;
            test(c, mask & c.edx);
            if mask & c.edx == 0 {
                return switch_left(c, m);
            }
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.eax = m.u32(c.edx.wrapping_add(c.eax).wrapping_add(8))?;
            c.ecx = zero(c);
            test8(c, c.ebx);
            set_low(&mut c.ecx, u8::from(c.ebx as u8 == 0));
            let held = signed_byte(m, c.ecx.wrapping_add(c.eax).wrapping_add(0x212))?;
            set_word(&mut c.ecx, held);
            cmp16(c, c.ecx, 0xffff);
            if c.ecx as u16 == 0xffff {
                return switch_ready(c, m);
            }
            c.edx = c.ecx as i16 as u32;
            c.ebp = m.u32(
                c.eax
                    .wrapping_add(c.edx.wrapping_mul(4))
                    .wrapping_add(0x218),
            )?;
            cmp(c, c.ebp, u32::MAX);
            if c.ebp == u32::MAX {
                return switch_ready(c, m);
            }
            switch_animation(c);
            c.edi = c.eax;
            c.eax = c.esi;
            m.call(c, PLAY_UNIT, 0xe8ca9)
        }
        0xe8ca9 => {
            pushes(c, m, &[1, c.ebp])?;
            m.call(c, ATTACH_WEAPON, 0xe8cb1)
        }
        0xe8cb1 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return switch_close(c, m, 0xe8cf1);
            }
            push(c, m, 0)?;
            c.eax = c.esi;
            m.call(c, STOP_WEAPON, 0xe8cbe)
        }
        0xe8cbe => {
            weapon_message(c);
            c.eax = c.ecx;
            c.ecx = c.esi;
            m.call(c, SEND_WEAPON, 0xe8cd0)
        }
        0xe8cd0 => {
            overlay_args(c, m, c.esi)?;
            m.call(c, START_OVERLAY, 0xe8ce9)
        }
        0xe8ce9 => switch_close(c, m, 0xe8cf1),
        0xe8cf1 => switch_ready(c, m),
        0xe8d02 => switch_left(c, m),
        _ => Err(invalid(pc)),
    }
}

/// `push esi; mov al, bl; call 0xe8460`.
fn switch_close(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    push(c, m, c.esi)?;
    let bl = c.ebx as u8;
    set_low(&mut c.eax, bl);
    m.call(c, SWITCH_END, resume)
}

fn ready_weapon(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Step {
    pushes(c, m, &[0, 0, 0x0700_0101, c.esi])?;
    let bl = c.ebx as u8;
    set_low(&mut c.eax, bl);
    m.call(c, READY_WEAPON, resume)
}

fn switch_ready(c: &mut CpuAbi, m: &mut Guest) -> Step {
    ready_weapon(c, m, 0xe8d02)
}

fn switch_left(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    ret(c, m, 8)
}

fn switch_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe8d10 => {
            c.eax = m.u32(at(c, 8))?;
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            cmp(c, c.eax, 8);
            pushes(c, m, &[c.ebx, c.esi])?;
            c.esi = m.u32(at(c, 0xc))?;
            set_low(&mut c.ebx, u8::from(c.eax == 8));
            c.ecx = zero(c);
            c.eax = c.esi;
            c.eax = and(c, c.eax, 0xffff);
            test8(c, c.ebx);
            set_low(&mut c.ecx, u8::from(c.ebx as u8 == 0));
            c.eax = triple(c.eax);
            c.eax = m.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            let held = signed_byte(m, c.ecx.wrapping_add(c.eax).wrapping_add(0x212))?;
            set_word(&mut c.ecx, held);
            cmp16(c, c.ecx, 0xffff);
            if c.ecx as u16 == 0xffff {
                return ready_weapon(c, m, 0xe8dd2);
            }
            c.edx = c.ecx as i16 as u32;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(
                c.eax
                    .wrapping_add(c.edx.wrapping_mul(4))
                    .wrapping_add(0x218),
            )?;
            cmp(c, c.ebp, u32::MAX);
            if c.ebp == u32::MAX {
                c.ebp = pop(c, m)?;
                return ready_weapon(c, m, 0xe8dd2);
            }
            let bl = c.ebx as u8;
            set_low(&mut c.eax, bl);
            c.eax = neg8(c, c.eax);
            push(c, m, c.edi)?;
            c.eax = sbb_self(c);
            c.eax = and(c, c.eax, 0xfaff_faec);
            c.eax = add(c, c.eax, 0x0d00_0539);
            c.edi = c.eax;
            c.eax = c.esi;
            m.call(c, PLAY_UNIT, 0xe8d77)
        }
        0xe8d77 => {
            pushes(c, m, &[1, c.ebp])?;
            m.call(c, ATTACH_WEAPON, 0xe8d7f)
        }
        0xe8d7f => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return switch_close(c, m, 0xe8dbf);
            }
            push(c, m, 0)?;
            c.eax = c.esi;
            m.call(c, STOP_WEAPON, 0xe8d8c)
        }
        0xe8d8c => {
            weapon_message(c);
            c.eax = c.ecx;
            c.ecx = c.esi;
            m.call(c, SEND_WEAPON, 0xe8d9e)
        }
        0xe8d9e => {
            overlay_args(c, m, c.esi)?;
            m.call(c, START_OVERLAY, 0xe8db7)
        }
        0xe8db7 => switch_close(c, m, 0xe8dbf),
        0xe8dbf => {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            ready_weapon(c, m, 0xe8dd2)
        }
        0xe8dd2 => {
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn vehicle_animation(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        VEHICLE_ANIMATION => {
            c.ecx = m.u32(at(c, 4))?;
            entries_at(m, &mut c.edx)?;
            pushes(c, m, &[c.ebx, c.ebp])?;
            c.ebp = m.u32(at(c, 0x10))?;
            pushes(c, m, &[c.esi, 0])?;
            c.eax = c.ecx;
            push(c, m, 0)?;
            c.eax = and(c, c.eax, 0xffff);
            push(c, m, c.ebp)?;
            c.eax = triple(c.eax);
            c.esi = m.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            push(c, m, c.ecx)?;
            c.ecx = zero(c);
            m.call(c, START_OVERLAY, 0xe930f)
        }
        0xe930f => {
            c.edx = m.u32(c.esi.wrapping_add(0x10))?;
            cmp(c, c.edx, u32::MAX);
            let played = c.eax as u8;
            set_low(&mut c.ebx, played);
            if c.edx == u32::MAX {
                return animated(c, m);
            }
            push(c, m, c.edi)?;
            next_child(c, m)
        }
        0xe9320 => next_child(c, m),
        0xe9359 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                set_low(&mut c.ebx, 1);
            }
            advance_child(c, m)
        }
        _ => Err(invalid(pc)),
    }
}

/// Walk the children, animating each unit seated in the parent.
fn next_child(c: &mut CpuAbi, m: &mut Guest) -> Step {
    for _ in 0..256 {
        entries_at(m, &mut c.ecx)?;
        c.eax = c.edx;
        c.eax = and(c, c.eax, 0xffff);
        c.eax = triple(c.eax);
        c.edi = m.u32(c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
        c.esi = c.ecx.wrapping_add(c.eax.wrapping_mul(4));
        c.eax = m.u32(c.edi.wrapping_add(4))?;
        c.eax >>= 0x1a;
        test8(c, c.eax & 1);
        if c.eax & 1 != 0 {
            let kind = m.u8(c.esi.wrapping_add(3))?;
            set_low(&mut c.ecx, kind);
            c.eax = 1 << (kind & 31);
            test8(c, c.eax & 3);
            if c.eax & 3 != 0 {
                pushes(c, m, &[c.ebp, c.edx])?;
                return m.call(c, VEHICLE_ANIMATION, 0xe9359);
            }
        }
        if let Some(step) = child_link(c, m)? {
            return Ok(step);
        }
    }
    Ok(TransferAbi::resume(0xe9320))
}

fn advance_child(c: &mut CpuAbi, m: &mut Guest) -> Step {
    match child_link(c, m)? {
        Some(step) => Ok(step),
        None => next_child(c, m),
    }
}

/// `mov edx, [edi+0Ch]`: the next sibling, or the end of the walk.
fn child_link(c: &mut CpuAbi, m: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    c.edx = m.u32(c.edi.wrapping_add(0xc))?;
    cmp(c, c.edx, u32::MAX);
    if c.edx != u32::MAX {
        return Ok(None);
    }
    c.edi = pop(c, m)?;
    animated(c, m).map(Some)
}

fn animated(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    let result = c.ebx as u8;
    set_low(&mut c.eax, result);
    c.ebx = pop(c, m)?;
    ret(c, m, 8)
}

/// What differs between opening and closing a vehicle.
struct Door {
    animation: u32,
    started: u32,
    first: u32,
    walk: u32,
    next: u32,
}

const OPENING: Door = Door {
    animation: 0x0700_005c,
    started: 0xe9387,
    first: 0xe93d4,
    walk: 0xe93f0,
    next: 0xe9416,
};

const CLOSING: Door = Door {
    animation: 0x0700_005d,
    started: 0xe9517,
    first: 0xe9564,
    walk: 0xe9580,
    next: 0xe95a6,
};

fn open_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    door(pc, c, m, 0xe9370, &OPENING)
}

fn close_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    door(pc, c, m, 0xe9500, &CLOSING)
}

/// `0xe9370`/`0xe9500`: animate the vehicle, then update its seat flags or
/// its doors. The result byte is the top byte of the pushed ECX slot.
fn door(pc: u32, c: &mut CpuAbi, m: &mut Guest, entry: u32, door: &Door) -> Step {
    if pc == entry {
        pushes(c, m, &[c.ecx, c.esi])?;
        c.esi = m.u32(at(c, 0xc))?;
        push(c, m, c.edi)?;
        pushes(c, m, &[door.animation, c.esi])?;
        m.set_u8(at(c, 0x13), 0)?;
        return m.call(c, VEHICLE_ANIMATION, door.started);
    }
    if pc == door.started {
        test8(c, c.eax);
        if c.eax as u8 == 0 {
            return door_done(c, m, 0xb);
        }
        c.eax = m.u32(at(c, 0x14))?;
        let side = m.u8(c.eax.wrapping_add(4))?;
        set_low(&mut c.ecx, side);
        set_low(&mut c.edx, 1);
        c.esi = and(c, c.esi, 0xffff);
        cmp8(c, c.ecx, c.edx);
        push(c, m, c.ebx)?;
        m.set_u8(at(c, 0xf), 1)?;
        if side != 1 {
            return door_flags(c, m);
        }
        c.eax = m.u32(OBJECTS)?;
        c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
        c.esi = shl(c, triple(c.esi), 2);
        c.eax = m.u32(c.ecx.wrapping_add(c.esi).wrapping_add(8))?;
        if !door_is(c, m, door)? {
            return door_first(c, m, door);
        }
        return m.call(c, OPEN_VEHICLE, door.first);
    }
    if pc == door.first {
        return door_first(c, m, door);
    }
    if pc == door.walk {
        return door_walk(c, m, door);
    }
    if pc == door.next {
        return door_next(c, m, door);
    }
    Err(invalid(pc))
}

/// `movsx edi, word [eax+12Ah]; add edi, eax; cmp [edi+7Ch], animation`.
fn door_is(c: &mut CpuAbi, m: &Guest, door: &Door) -> Result<bool, GuestFault> {
    c.edi = signed_word(m, c.eax.wrapping_add(0x12a))?;
    c.edi = add(c, c.edi, c.eax);
    let current = m.u32(c.edi.wrapping_add(0x7c))?;
    cmp(c, current, door.animation);
    Ok(current == door.animation)
}

fn door_first(c: &mut CpuAbi, m: &mut Guest, door: &Door) -> Step {
    c.edx = m.u32(OBJECTS)?;
    c.ecx = m.u32(c.edx.wrapping_add(0x44))?;
    c.eax = m.u32(c.ecx.wrapping_add(c.esi).wrapping_add(8))?;
    c.eax = m.u32(c.eax.wrapping_add(0x10))?;
    c.ebx = minus_one(c);
    cmp(c, c.eax, c.ebx);
    if c.eax == c.ebx {
        c.ebx = pop(c, m)?;
        return door_done(c, m, 0xb);
    }
    door_walk(c, m, door)
}

/// Open the doors of each child that shows the animation.
fn door_walk(c: &mut CpuAbi, m: &mut Guest, door: &Door) -> Step {
    for _ in 0..256 {
        c.eax = and(c, c.eax, 0xffff);
        c.esi = shl(c, triple(c.eax), 2);
        c.eax = m.u32(c.esi.wrapping_add(c.ecx).wrapping_add(8))?;
        if door_is(c, m, door)? {
            return m.call(c, OPEN_VEHICLE, door.next);
        }
        if !door_sibling(c, m)? {
            return door_walked(c, m);
        }
    }
    Ok(TransferAbi::resume(door.walk))
}

fn door_next(c: &mut CpuAbi, m: &mut Guest, door: &Door) -> Step {
    if door_sibling(c, m)? {
        door_walk(c, m, door)
    } else {
        door_walked(c, m)
    }
}

/// Load the next child into EAX; false at the end.
fn door_sibling(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    entries_at(m, &mut c.ecx)?;
    c.edx = m.u32(c.esi.wrapping_add(c.ecx).wrapping_add(8))?;
    c.eax = m.u32(c.edx.wrapping_add(0xc))?;
    cmp(c, c.eax, c.ebx);
    Ok(c.eax != c.ebx)
}

fn door_walked(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let result = m.u8(at(c, 0xf))?;
    set_low(&mut c.eax, result);
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    ret(c, m, 8)
}

/// Reload the result byte at `offset` and return.
fn door_done(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Step {
    let result = m.u8(at(c, offset))?;
    set_low(&mut c.eax, result);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    ret(c, m, 8)
}

/// Set (side 1) or clear the three seat flag bytes. DL is 1, CL 0FEh when
/// clearing and EBX -1.
fn door_flags(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let side = m.u8(c.eax.wrapping_add(5))?;
    set_low(&mut c.ecx, side);
    c.ebx = minus_one(c);
    cmp8(c, c.ecx, c.edx);
    entries_at(m, &mut c.ecx)?;
    c.eax = triple(c.esi);
    c.ecx = m.u32(c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
    c.eax = signed_word(m, c.ecx.wrapping_add(0x12a))?;
    if side == 1 {
        c.eax = add(c, c.eax, c.ecx);
        if seat_wanted(c, m, 0x40, 0x46, 0x52)? {
            set_bit(c, m, 0x51)?;
        }
        if seat_wanted(c, m, 0, 6, 0x12)? {
            set_bit(c, m, 0x11)?;
        }
        if !seat_wanted(c, m, 0x20, 0x26, 0x32)? {
            c.ebx = pop(c, m)?;
            return door_done(c, m, 0xb);
        }
        let slot = c.eax.wrapping_add(0x31);
        let value = m.u8(slot)?;
        c.ebx = pop(c, m)?;
        let value = value | c.edx as u8;
        set_low(&mut c.ecx, value);
        test8(c, value.into());
        c.edi = pop(c, m)?;
        m.set_u8(slot, value)?;
        let result = m.u8(at(c, 7))?;
        set_low(&mut c.eax, result);
        c.esi = pop(c, m)?;
        c.ecx = pop(c, m)?;
        return ret(c, m, 8);
    }
    c.esi = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(0x40))?;
    c.eax = add(c, c.eax, c.ecx);
    cmp(c, c.esi, c.ebx);
    set_low(&mut c.ecx, 0xfe);
    if c.esi != c.ebx {
        if seat_checks(c, m, 0x46, 0x52)? {
            clear_bit(c, m, 0x51)?;
        }
        let owner = m.u32(c.eax.wrapping_add(0x40))?;
        cmp(c, owner, c.ebx);
        if owner != c.ebx {
            let index = word(m, c.eax.wrapping_add(0x46))?;
            cmp16(c, index, c.ebx);
            if index != 0xffff {
                c.ebx = pop(c, m)?;
                return door_done(c, m, 0xb);
            }
        }
    }
    if seat_wanted(c, m, 0, 6, 0x12)? {
        clear_bit(c, m, 0x11)?;
    }
    if seat_wanted(c, m, 0x20, 0x26, 0x32)? {
        clear_bit(c, m, 0x31)?;
    }
    c.ebx = pop(c, m)?;
    door_done(c, m, 0xb)
}

/// `or [eax+offset], dl`.
fn set_bit(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Result<(), GuestFault> {
    let bits = c.edx as u8;
    update_byte(c, m, c.eax.wrapping_add(offset), |v| v | bits)
}

/// `cmp [eax+handle], ebx; je; cmp [eax+index], bx; je; test [eax+flag], dl`.
fn seat_wanted(
    c: &mut CpuAbi,
    m: &Guest,
    handle: u32,
    index: u32,
    flag: u32,
) -> Result<bool, GuestFault> {
    let owner = m.u32(c.eax.wrapping_add(handle))?;
    cmp(c, owner, c.ebx);
    if owner == c.ebx {
        return Ok(false);
    }
    seat_checks(c, m, index, flag)
}

fn seat_checks(c: &mut CpuAbi, m: &Guest, index: u32, flag: u32) -> Result<bool, GuestFault> {
    let seat = word(m, c.eax.wrapping_add(index))?;
    cmp16(c, seat, c.ebx);
    if seat == 0xffff {
        return Ok(false);
    }
    let bits = m.u8(c.eax.wrapping_add(flag))? & c.edx as u8;
    test8(c, bits.into());
    Ok(bits != 0)
}

/// `and [eax+offset], cl`.
fn clear_bit(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Result<(), GuestFault> {
    let bits = c.ecx as u8;
    update_byte(c, m, c.eax.wrapping_add(offset), |v| v & bits)
}

fn choose_strike(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xe99a0 => {
            c.esp = sub(c, c.esp, 0x10);
            pushes(c, m, &[c.ebx, c.ebp])?;
            c.ebp = m.u32(at(c, 0x1c))?;
            pushes(c, m, &[c.esi, c.edi])?;
            c.ebx = zero(c);
            c.edi = zero(c);
            c.esi = zero(c);
            strike_candidate(c, m)
        }
        0xe99c1 => {
            test(c, c.eax);
            if c.eax != 0 {
                m.set_u32(at(c, c.ebx.wrapping_mul(4).wrapping_add(0x10)), c.edi)?;
                c.ebx = inc(c, c.ebx);
            }
            c.esi = add(c, c.esi, 0xc);
            c.edi = inc(c, c.edi);
            cmp(c, c.esi, 0x30);
            if c.esi < 0x30 {
                return strike_candidate(c, m);
            }
            test(c, c.ebx);
            if c.ebx as i32 <= 0 {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                c.eax = zero(c);
                c.ebx = pop(c, m)?;
                c.esp = add(c, c.esp, 0x10);
                return ret(c, m, 4);
            }
            c.ecx = m.u32(RANDOM)?;
            c.eax = m.u32(c.ecx)?;
            c.eax = c.eax.wrapping_mul(0x19660d);
            c.eax = add(c, c.eax, 0x3c6e_f35f);
            m.set_u32(c.ecx, c.eax)?;
            c.eax >>= 0x10;
            c.ecx = c.ebx as i16 as u32;
            c.eax = c.eax.wrapping_mul(c.ecx);
            c.eax = shifted(c, c.eax >> 16, c.eax >> 15);
            c.edx = c.eax as i16 as u32;
            c.eax = m.u32(at(c, c.edx.wrapping_mul(4).wrapping_add(0x10)))?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.eax = triple(c.eax);
            c.ebp = pop(c, m)?;
            c.eax = c.eax.wrapping_mul(4).wrapping_add(STRIKES);
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x10);
            ret(c, m, 4)
        }
        _ => Err(invalid(pc)),
    }
}

fn strike_candidate(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(c.esi.wrapping_add(STRIKES + 8))?;
    pushes(c, m, &[0, c.eax])?;
    c.ecx = c.ebp;
    m.call(c, HAS_SEAT, 0xe99c1)
}

fn melee_interrupt(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc != 0xea1c0 {
        return Err(invalid(pc));
    }
    c.eax = m.u32(at(c, 4))?;
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
    c.eax = unit(c, m, c.edx)?;
    c.ecx = signed_word(m, c.eax.wrapping_add(0x346))?;
    m.set_u32(c.ecx.wrapping_add(c.eax).wrapping_add(0x2c), u32::MAX)?;
    ret(c, m, 8)
}

fn entry_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xea830 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(at(c, 8))?;
            pushes(c, m, &[c.ebp, c.esi])?;
            c.esi = m.u32(at(c, 0x14))?;
            push(c, m, c.edi)?;
            c.eax = c.ebx;
            c.edi = unit(c, m, c.edx)?;
            c.edx = m.u32(c.esi)?;
            c.ebp = signed_word(m, c.edi.wrapping_add(0x346))?;
            c.eax = zero(c);
            set_low(&mut c.eax, m.u8(c.esi.wrapping_add(0xb))?);
            c.ecx = at(c, 0x14);
            c.ebp = add(c, c.ebp, c.edi);
            m.set_u8(at(c, 0x14), 0)?;
            pushes(c, m, &[c.eax, c.ecx])?;
            c.eax = zero(c);
            set_low(&mut c.eax, m.u8(c.esi.wrapping_add(0xa))?);
            c.ecx = zero(c);
            let seat = word(m, c.esi.wrapping_add(8))?;
            set_word(&mut c.ecx, seat);
            push(c, m, c.edx)?;
            c.edx = m.u32(c.esi.wrapping_add(4))?;
            push(c, m, c.eax)?;
            c.eax = c.ebx;
            pushes(c, m, &[c.ecx, c.edx])?;
            m.call(c, ENTER_SEAT, 0xea887)
        }
        0xea887 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                set_low(&mut c.eax, 0);
                logic_flags(c, 0);
                c.ebx = pop(c, m)?;
                return ret(c, m, 8);
            }
            let direct = m.u8(at(c, 0x14))?;
            set_low(&mut c.eax, direct);
            test8(c, c.eax);
            if direct != 0 {
                c.eax = m.u32(c.esi)?;
                pushes(c, m, &[c.eax, c.ebx])?;
                return m.call(c, ENTRY_DONE, 0xea89c);
            }
            or_dword(c, m, c.ebp.wrapping_add(4), 0x1000_0000)?;
            c.edx = signed_word(m, c.edi.wrapping_add(0x1fc))?;
            c.eax = m.u32(c.edi.wrapping_add(0x14))?;
            pushes(c, m, &[1, 0])?;
            m.call(c, ENTRY_STATE, 0xea8bf)
        }
        0xea89c | 0xea8bf => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            set_low(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn exit_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xeae60 => {
            c.ecx = m.u32(at(c, 4))?;
            entries_at(m, &mut c.edx)?;
            c.eax = c.ecx;
            c.eax = unit(c, m, c.edx)?;
            c.edx = signed_word(m, c.eax.wrapping_add(0x346))?;
            c.eax = byte(m, c.edx.wrapping_add(c.eax))?;
            push(c, m, 0)?;
            c.eax = and(c, c.eax, 0xffff_ff01);
            pushes(c, m, &[c.eax, c.ecx])?;
            m.call(c, EXIT, 0xeae94)
        }
        0xeae94 => ret(c, m, 8),
        _ => Err(invalid(pc)),
    }
}

fn exit_immediate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xeaea0 => {
            c.eax = m.u32(at(c, 4))?;
            push(c, m, 0)?;
            m.call(c, EXIT_SEAT, 0xeaeab)
        }
        0xeaeab => {
            set_low(&mut c.eax, 1);
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn board_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xeb270 => {
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            pushes(c, m, &[c.ebp, c.edi])?;
            c.edi = m.u32(at(c, 0xc))?;
            c.eax = c.edi;
            c.eax = and(c, c.eax, 0xffff);
            c.edx = triple(c.eax);
            c.eax = m.u32(c.ecx.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
            c.edx = m.u32(c.eax.wrapping_add(0x14))?;
            c.ebp = minus_one(c);
            cmp(c, c.edx, c.ebp);
            if c.edx == c.ebp {
                return board_left(c, m);
            }
            let seat = word(m, c.eax.wrapping_add(0x1fc))?;
            set_word(&mut c.edx, seat);
            cmp16(c, c.edx, c.ebp);
            if c.edx as u16 == 0xffff {
                return board_left(c, m);
            }
            push(c, m, c.ebx)?;
            c.ebx = m.u32(c.eax.wrapping_add(0x14))?;
            push(c, m, c.esi)?;
            c.eax = c.ebx;
            c.ecx = unit(c, m, c.ecx)?;
            c.eax = m.u32(c.ecx)?;
            c.ecx = m.u32(TAGS)?;
            c.esi = c.edx as i16 as u32;
            c.esi = c.esi.wrapping_mul(0xb0);
            c.eax = and(c, c.eax, 0xffff);
            c.eax = shl(c, c.eax, 4);
            c.eax = m.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
            let seats = m.u32(c.eax.wrapping_add(0x1cc))?;
            c.esi = add(c, c.esi, seats);
            let next = word(m, c.esi.wrapping_add(0x3e))?;
            cmp16(c, next, c.ebp);
            if next == 0xffff {
                return board_done(c, m);
            }
            c.ecx = m.u32(c.esi)?;
            c.ecx >>= 0xd;
            test8(c, c.ecx & 1);
            push(c, m, 1)?;
            if c.ecx & 1 == 0 {
                c.eax = c.edi;
                return m.call(c, EXIT_SEAT, 0xeb332);
            }
            pushes(c, m, &[0, c.edi])?;
            m.call(c, SWAP_SEAT, 0xeb2fa)
        }
        0xeb2fa => {
            push(c, m, 1)?;
            c.eax = c.edi;
            m.call(c, EXIT_SEAT, 0xeb303)
        }
        0xeb303 => {
            c.ebp = m.u32(at(c, 0x18))?;
            push(c, m, 0)?;
            c.edx = zero(c);
            let next = word(m, c.esi.wrapping_add(0x3e))?;
            set_word(&mut c.edx, next);
            pushes(c, m, &[0, c.ebp, 1])?;
            c.eax = c.edi;
            pushes(c, m, &[c.edx, c.ebx])?;
            m.call(c, ENTER_SEAT, 0xeb31d)
        }
        0xeb31d => {
            pushes(c, m, &[c.ebp, c.edi])?;
            m.call(c, ENTRY_DONE, 0xeb324)
        }
        0xeb324 => board_done(c, m),
        0xeb332 => board_done(c, m),
        _ => Err(invalid(pc)),
    }
}

fn board_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    board_left(c, m)
}

fn board_left(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    ret(c, m, 8)
}

fn ejection_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        EJECT => {
            pushes(c, m, &[c.esi, c.edi])?;
            c.edi = m.u32(at(c, 0xc))?;
            c.eax = c.edi;
            c.eax = and(c, c.eax, 0xffff);
            c.esi = triple(c.eax);
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            c.esi = shl(c, c.esi, 2);
            c.eax = m.u32(c.ecx.wrapping_add(c.esi).wrapping_add(8))?;
            c.edx = signed_word(m, c.eax.wrapping_add(0x346))?;
            c.ecx = m.u32(c.edx.wrapping_add(c.eax))?;
            c.eax = m.u32(c.eax.wrapping_add(0x13c))?;
            c.ecx >>= 1;
            let bit = c.ecx as u8 & 1;
            set_low(&mut c.ecx, bit);
            test8(c, bit.into());
            cmp(c, c.eax, u32::MAX);
            m.set_u8(at(c, 0xc), bit)?;
            if c.eax != u32::MAX {
                c.ecx = c.eax;
                return m.call(c, DETACH_PHYSICS, 0xeb564);
            }
            eject(c, m)
        }
        0xeb564 => eject(c, m),
        0xeb571 => {
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
            c.eax = c.ecx.wrapping_add(c.esi);
            let kind = m.u8(c.eax.wrapping_add(3))?;
            set_low(&mut c.ecx, kind);
            c.edx = shl(c, 1, kind.into());
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            test8(c, c.edx & 1);
            if c.edx & 1 != 0 {
                c.eax = m.u32(c.eax.wrapping_add(8))?;
                c.eax = add(c, c.eax, 0x348);
                update_byte(c, m, c.eax, |v| v | 0x40)?;
            }
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn eject(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(at(c, 0xc))?;
    pushes(c, m, &[c.edx, 0, c.edi])?;
    m.call(c, EXIT, 0xeb571)
}

fn ejection_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xeb5a0 => {
            pushes(c, m, &[c.ebx, c.esi])?;
            c.esi = m.u32(at(c, 0xc))?;
            push(c, m, c.edi)?;
            c.edi = 0x0800_00c4;
            c.eax = c.esi;
            m.call(c, PLAY_UNIT, 0xeb5b3)
        }
        0xeb5b3 => {
            let playing = c.eax as u8;
            set_low(&mut c.ebx, playing);
            test8(c, c.ebx);
            if playing == 0 {
                c.eax = m.u32(at(c, 0x14))?;
                pushes(c, m, &[c.eax, c.esi])?;
                return m.call(c, EJECT, 0xeb5c4);
            }
            ejected(c, m)
        }
        0xeb5c4 => ejected(c, m),
        _ => Err(invalid(pc)),
    }
}

fn ejected(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    let result = c.ebx as u8;
    set_low(&mut c.eax, result);
    c.ebx = pop(c, m)?;
    ret(c, m, 8)
}

fn posture_exit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        POSTURE_EXIT => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            pushes(c, m, &[c.ebx, c.esi])?;
            c.esi = m.u32(at(c, 0xc))?;
            c.eax = c.esi;
            c.eax = unit(c, m, c.edx)?;
            c.ecx = signed_word(m, c.eax.wrapping_add(0x346))?;
            set_low(&mut c.ebx, 0);
            logic_flags(c, 0);
            let posture = word(m, c.ecx.wrapping_add(c.eax).wrapping_add(0x36))?;
            cmp16(c, posture, 0);
            if posture == 0 {
                return posture_exited(c, m);
            }
            pushes(
                c,
                m,
                &[
                    0,
                    0x3dcc_cccd,
                    0x0400_004a,
                    0x0700_0101,
                    0x0700_0101,
                    0x0700_0101,
                    c.esi,
                ],
            )?;
            c.eax = zero(c);
            m.call(c, QUEUE_ANIMATION, 0xec0a1)
        }
        0xec0a1 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                c.esi = pop(c, m)?;
                set_low(&mut c.eax, 1);
                c.ebx = pop(c, m)?;
                return ret(c, m, 8);
            }
            pushes(c, m, &[0x0400_000c, 0x0600_0086, c.esi])?;
            m.call(c, POSTURE_EXIT_END, 0xec0bc)
        }
        0xec0bc => posture_exited(c, m),
        _ => Err(invalid(pc)),
    }
}

/// `pop esi; mov al, bl; pop ebx; ret 8`.
fn posture_exited(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    let result = c.ebx as u8;
    set_low(&mut c.eax, result);
    c.ebx = pop(c, m)?;
    ret(c, m, 8)
}

fn flight_exit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xec2d0 => {
            c.eax = m.u32(at(c, 8))?;
            pushes(c, m, &[c.ebx, c.esi])?;
            c.esi = m.u32(at(c, 0xc))?;
            pushes(c, m, &[c.eax, c.esi])?;
            set_low(&mut c.ebx, 0);
            logic_flags(c, 0);
            m.call(c, POSTURE_EXIT, 0xec2e3)
        }
        0xec2e3 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                return posture_exited(c, m);
            }
            c.edx = m.u32(OBJECTS)?;
            c.eax = m.u32(c.edx.wrapping_add(0x44))?;
            c.esi = and(c, c.esi, 0xffff);
            c.ecx = triple(c.esi);
            c.eax = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(8))?;
            c.ecx = signed_word(m, c.eax.wrapping_add(0x346))?;
            c.eax = c.ecx.wrapping_add(c.eax).wrapping_add(4);
            c.ecx = m.u32(c.eax.wrapping_add(4))?;
            c.ecx = or(c, c.ecx, 0x100);
            c.esi = pop(c, m)?;
            m.set_u32(c.eax.wrapping_add(4), c.ecx)?;
            set_low(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn flight_exit_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xec330 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            push(c, m, c.esi)?;
            c.esi = m.u32(at(c, 8))?;
            pushes(c, m, &[c.edi, 0x0400_000c])?;
            c.eax = c.esi;
            c.eax = and(c, c.eax, 0xffff);
            push(c, m, 0x0600_0542)?;
            c.eax = triple(c.eax);
            c.edi = m.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            push(c, m, c.esi)?;
            m.call(c, POSTURE_EXIT_END, 0xec35d)
        }
        0xec35d => {
            let flying = m.u8(c.edi.wrapping_add(0xaa))?;
            set_low(&mut c.eax, flying);
            test8(c, c.eax);
            if flying == 0 {
                c.eax = c.esi;
                return m.call(c, STOP_FLIGHT, 0xec36e);
            }
            flight_done(c, m)
        }
        0xec36e => flight_done(c, m),
        _ => Err(invalid(pc)),
    }
}

fn flight_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    ret(c, m, 8)
}

fn vault_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    vault_or_hoist(pc, c, m, 0xec940, 0xec961, 2, 0x0500_0281)
}

fn hoist_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    vault_or_hoist(pc, c, m, 0xec970, 0xec991, 1, 0x0500_0534)
}

/// Set the posture for a vault or a hoist.
fn vault_or_hoist(
    pc: u32,
    c: &mut CpuAbi,
    m: &mut Guest,
    entry: u32,
    resume: u32,
    kind: u32,
    animation: u32,
) -> Step {
    if pc == entry {
        c.eax = m.u32(at(c, 8))?;
        c.ecx = c.eax.wrapping_add(0x10);
        push(c, m, c.ecx)?;
        c.ecx = m.u32(at(c, 8))?;
        c.eax = add(c, c.eax, 4);
        pushes(c, m, &[c.eax, 0x0500_0049, kind])?;
        c.eax = animation;
        return m.call(c, SET_POSTURE, resume);
    }
    if pc == resume {
        return ret(c, m, 8);
    }
    Err(invalid(pc))
}

fn takeoff_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xecb20 => {
            push(c, m, c.esi)?;
            c.esi = m.u32(at(c, 8))?;
            pushes(c, m, &[c.edi, 0x0400_000c, 0x0600_0542, c.esi])?;
            m.call(c, POSTURE_EXIT_END, 0xecb36)
        }
        0xecb36 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.esi = and(c, c.esi, 0xffff);
            c.eax = triple(c.esi);
            c.esi = m.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            push(c, m, 2)?;
            c.edi = c.esi.wrapping_add(0x3dc);
            m.call(c, CLEAR_ACTION, 0xecb59)
        }
        0xecb59 => {
            set_low(&mut c.eax, 0);
            logic_flags(c, 0);
            c.edi = pop(c, m)?;
            store_word(m, c.esi.wrapping_add(0x34c), 0xffff)?;
            m.set_u8(c.esi.wrapping_add(0x34e), 0)?;
            m.set_u8(c.esi.wrapping_add(0x34f), 0)?;
            c.esi = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn land_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xecb80 => {
            c.eax = m.u32(at(c, 8))?;
            pushes(c, m, &[c.ebx, c.ebp])?;
            c.ebp = m.u32(at(c, 0xc))?;
            push(c, m, c.edi)?;
            c.ecx = c.eax.wrapping_add(0x10);
            push(c, m, c.ecx)?;
            c.eax = add(c, c.eax, 4);
            pushes(c, m, &[c.eax, 0x0400_069d, 4])?;
            c.eax = 0x0600_0542;
            c.ecx = c.ebp;
            m.call(c, SET_POSTURE, 0xecba6)
        }
        0xecba6 => {
            c.edx = m.u32(OBJECTS)?;
            let taken = c.eax as u8;
            set_low(&mut c.ebx, taken);
            c.eax = c.ebp;
            c.eax = and(c, c.eax, 0xffff);
            c.edi = triple(c.eax);
            c.eax = m.u32(c.edx.wrapping_add(0x44))?;
            c.edi = shl(c, c.edi, 2);
            let busy = m.u8(c.eax.wrapping_add(c.edi).wrapping_add(3))?;
            set_low(&mut c.ecx, busy);
            test8(c, c.ecx);
            if busy != 0 {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                let result = c.ebx as u8;
                set_low(&mut c.eax, result);
                c.ebx = pop(c, m)?;
                return ret(c, m, 8);
            }
            push(c, m, c.esi)?;
            c.edx = at(c, 0x18);
            c.esi = at(c, 0x14);
            c.eax = c.ebp;
            m.call(c, CURRENT_ANIMATION, 0xecbda)
        }
        0xecbda => {
            test8(c, c.ebx);
            if c.ebx as u8 != 0 {
                let current = m.u32(at(c, 0x18))?;
                cmp(c, current, 0x0400_069d);
                if current == 0x0400_069d {
                    let result = c.ebx as u8;
                    return landed(c, m, result);
                }
            }
            pushes(
                c,
                m,
                &[
                    0,
                    0x4100_0000,
                    0x0400_000c,
                    0x0700_0101,
                    0x0700_0101,
                    0x0600_0086,
                    c.ebp,
                ],
            )?;
            c.eax = zero(c);
            m.call(c, QUEUE_ANIMATION, 0xecc0b)
        }
        0xecc0b => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                c.esi = pop(c, m)?;
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                set_low(&mut c.eax, 0);
                logic_flags(c, 0);
                c.ebx = pop(c, m)?;
                return ret(c, m, 8);
            }
            c.edx = m.u32(OBJECTS)?;
            c.ecx = m.u32(c.edx.wrapping_add(0x44))?;
            c.ecx = m.u32(c.edi.wrapping_add(c.ecx).wrapping_add(8))?;
            c.eax = signed_word(m, c.ecx.wrapping_add(0x346))?;
            c.eax = add(c, c.eax, c.ecx);
            c.esi = c.eax.wrapping_add(4);
            c.ecx = zero(c);
            m.set_u32(c.esi, c.ecx)?;
            m.set_u32(c.esi.wrapping_add(4), c.ecx)?;
            store_word(m, c.eax.wrapping_add(0x36), c.ecx)?;
            c.edx = m.u32(c.edx.wrapping_add(0x44))?;
            c.edi = m.u32(c.edi.wrapping_add(c.edx).wrapping_add(8))?;
            push(c, m, 1)?;
            c.edi = add(c, c.edi, 0x3dc);
            m.call(c, CLEAR_ACTION, 0xecc47)
        }
        0xecc47 => landed(c, m, 1),
        _ => Err(invalid(pc)),
    }
}

fn landed(c: &mut CpuAbi, m: &mut Guest, result: u8) -> Step {
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    set_low(&mut c.eax, result);
    c.ebx = pop(c, m)?;
    ret(c, m, 8)
}

fn land_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xecc70 => {
            push(c, m, c.esi)?;
            c.esi = m.u32(at(c, 8))?;
            pushes(c, m, &[0x0400_000c, 0x0600_0086, c.esi])?;
            m.call(c, POSTURE_EXIT_END, 0xecc85)
        }
        0xecc85 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.esi = and(c, c.esi, 0xffff);
            c.eax = triple(c.esi);
            let busy = m.u8(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(3))?;
            set_low(&mut c.ecx, busy);
            test8(c, c.ecx);
            c.eax = c.edx.wrapping_add(c.eax.wrapping_mul(4));
            c.esi = pop(c, m)?;
            if busy != 0 {
                return ret(c, m, 8);
            }
            push(c, m, c.edi)?;
            c.edi = m.u32(c.eax.wrapping_add(8))?;
            push(c, m, 1)?;
            c.edi = add(c, c.edi, 0x3dc);
            m.call(c, CLEAR_ACTION, 0xeccb4)
        }
        0xeccb4 => {
            c.edi = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn perch_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xeccc0 => {
            push(c, m, c.esi)?;
            c.esi = m.u32(at(c, 0xc))?;
            c.ecx = signed_word(m, c.esi.wrapping_add(4))?;
            set_low(&mut c.eax, 0);
            logic_flags(c, 0);
            cmp(c, c.ecx, 3);
            let animation = match c.ecx {
                0 => 0x0f00_0545,
                1 => 0x1000_0546,
                2 => 0x1100_0555,
                3 => 0x1200_0547,
                _ => {
                    c.esi = pop(c, m)?;
                    return ret(c, m, 8);
                }
            };
            c.eax = animation;
            c.ecx = m.u32(at(c, 8))?;
            push(c, m, c.edi)?;
            entries_at(m, &mut c.edi)?;
            c.edx = c.ecx;
            c.edx = and(c, c.edx, 0xffff);
            c.edx = triple(c.edx);
            c.edx = m.u32(c.edi.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8))?;
            c.edx = byte(m, c.edx.wrapping_add(0x3dc))?;
            cmp(c, c.edx, 5);
            if c.edx == 5 {
                c.edx = 0x0400_000c;
            } else {
                cmp(c, c.edx, 4);
                c.edx = if c.edx == 4 { 0x0400_000c } else { 0x0500_0049 };
            }
            c.edi = c.esi.wrapping_add(0x14);
            push(c, m, c.edi)?;
            c.esi = add(c, c.esi, 8);
            pushes(c, m, &[c.esi, c.edx, 5])?;
            m.call(c, SET_POSTURE, 0xecd39)
        }
        0xecd39 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn perch_jump_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xecd50 => {
            pushes(c, m, &[c.ebx, c.esi])?;
            c.esi = m.u32(at(c, 0xc))?;
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c, 0x14))?;
            pushes(c, m, &[c.edi, c.esi])?;
            set_low(&mut c.ebx, 0);
            logic_flags(c, 0);
            m.call(c, POSTURE_EXIT, 0xecd64)
        }
        0xecd64 => {
            test8(c, c.eax);
            if c.eax as u8 == 0 {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                let result = c.ebx as u8;
                set_low(&mut c.eax, result);
                c.ebx = pop(c, m)?;
                return ret(c, m, 8);
            }
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            c.esi = and(c, c.esi, 0xffff);
            c.eax = triple(c.esi);
            c.ecx = m.u32(c.edx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(8))?;
            c.eax = signed_word(m, c.ecx.wrapping_add(0x346))?;
            c.eax = add(c, c.eax, c.ecx);
            or_dword(c, m, c.eax.wrapping_add(8), 0x4000)?;
            c.edi = add(c, c.edi, 4);
            c.ecx = m.u32(c.edi)?;
            c.eax = add(c, c.eax, 0x20);
            m.set_u32(c.eax, c.ecx)?;
            c.edx = m.u32(c.edi.wrapping_add(4))?;
            m.set_u32(c.eax.wrapping_add(4), c.edx)?;
            c.ecx = m.u32(c.edi.wrapping_add(8))?;
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            m.set_u32(c.eax.wrapping_add(8), c.ecx)?;
            set_low(&mut c.eax, 1);
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn leap_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xecfc0 => {
            c.ecx = m.u32(at(c, 4))?;
            entries_at(m, &mut c.edx)?;
            c.eax = c.ecx;
            c.eax = unit(c, m, c.edx)?;
            let flying = m.u8(c.eax.wrapping_add(0xaa))?;
            set_low(&mut c.edx, flying);
            test8(c, c.edx);
            if flying != 0 {
                return ret(c, m, 8);
            }
            push(c, m, c.ecx)?;
            m.call(c, PERCH_DONE, 0xecfeb)
        }
        0xecfeb => ret(c, m, 8),
        _ => Err(invalid(pc)),
    }
}

fn emit_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xed680 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(at(c, 8))?;
            c.eax = c.ebx;
            c.eax = unit(c, m, c.edx)?;
            pushes(c, m, &[c.esi, c.edi])?;
            c.edi = component(c, m, c.eax)?;
            c.eax = m.u32(at(c, 0x14))?;
            let low = word(m, c.eax.wrapping_add(4))?;
            set_word(&mut c.ecx, low);
            store_word(m, c.edi.wrapping_add(0x3a), c.ecx)?;
            let high = word(m, c.eax.wrapping_add(6))?;
            set_word(&mut c.edx, high);
            store_word(m, c.edi.wrapping_add(0x3c), c.edx)?;
            c.edx = at(c, 0x10);
            c.esi = at(c, 0x14);
            c.eax = c.ebx;
            store_word(m, c.edi.wrapping_add(0x38), 0xffff)?;
            m.call(c, CURRENT_ANIMATION, 0xed6d0)
        }
        0xed6d0 => {
            let current = m.u32(at(c, 0x10))?;
            cmp(c, current, 0x0700_005d);
            if current == 0x0700_005d {
                pushes(c, m, &[0x0700_005c, c.ebx])?;
                return m.call(c, VEHICLE_ANIMATION, 0xed6e5);
            }
            c.esi = c.edi;
            c.ecx = c.ebx;
            m.call(c, EMIT, 0xed6f0)
        }
        0xed6e5 | 0xed6f0 => {
            test8(c, c.eax);
            if c.eax as u8 != 0 {
                or_dword(c, m, c.edi.wrapping_add(8), 0x40000)?;
            }
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn flurry_submit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xeda30 => {
            c.eax = m.u32(at(c, 4))?;
            pushes(
                c,
                m,
                &[
                    c.ebx,
                    0,
                    0x3e4c_cccd,
                    0x0c00_06b3,
                    0x0700_0101,
                    0x0700_0101,
                    0x0600_0086,
                    c.eax,
                ],
            )?;
            c.eax = zero(c);
            set_low(&mut c.ebx, 0);
            logic_flags(c, 0);
            m.call(c, QUEUE_ANIMATION, 0xeda5a)
        }
        0xeda5a => {
            test8(c, c.eax);
            let queued = c.eax as u8 != 0;
            set_low(&mut c.eax, 1);
            if !queued {
                let result = c.ebx as u8;
                set_low(&mut c.eax, result);
            }
            c.ebx = pop(c, m)?;
            ret(c, m, 8)
        }
        _ => Err(invalid(pc)),
    }
}

fn turret_update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xedf10 => {
            pushes(c, m, &[c.ecx, c.ebx, c.esi, c.edi])?;
            c.edi = m.u32(at(c, 0x14))?;
            c.edx = at(c, 0x14);
            c.esi = at(c, 0xc);
            c.eax = c.edi;
            set_low(&mut c.ebx, 0);
            logic_flags(c, 0);
            m.call(c, CURRENT_ANIMATION, 0xedf29)
        }
        0xedf29 => {
            let current = m.u32(at(c, 0x14))?;
            cmp(c, current, 0x0600_06ac);
            if current != 0x0600_06ac {
                return turret_done(c, m, true);
            }
            push(c, m, 1)?;
            c.eax = c.edi;
            m.call(c, REMAINING, 0xedf3c)
        }
        0xedf3c => {
            c.eax = dec(c, c.eax);
            if c.eax != 0 {
                return turret_done(c, m, false);
            }
            push(c, m, c.edi)?;
            m.call(c, DEPLOY, 0xedf45)
        }
        0xedf45 => turret_done(c, m, true),
        _ => Err(invalid(pc)),
    }
}

fn turret_done(c: &mut CpuAbi, m: &mut Guest, failed: bool) -> Step {
    if failed {
        set_low(&mut c.ebx, 1);
    }
    c.edi = pop(c, m)?;
    c.eax = zero(c);
    test8(c, c.ebx);
    c.esi = pop(c, m)?;
    set_low(&mut c.eax, u8::from(c.ebx as u8 == 0));
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    ret(c, m, 8)
}

fn turret_finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xedf60 => {
            c.ecx = m.u32(at(c, 4))?;
            entries_at(m, &mut c.edx)?;
            c.eax = c.ecx;
            c.eax = unit(c, m, c.edx)?;
            c.edx = signed_word(m, c.eax.wrapping_add(0x346))?;
            push(c, m, c.ebx)?;
            let done = m.u8(c.edx.wrapping_add(c.eax).wrapping_add(0x40))?;
            set_low(&mut c.ebx, done);
            test8(c, c.ebx);
            c.ebx = pop(c, m)?;
            if done != 0 {
                return ret(c, m, 8);
            }
            push(c, m, c.ecx)?;
            m.call(c, DEPLOY, 0xedf92)
        }
        0xedf92 => ret(c, m, 8),
        _ => Err(invalid(pc)),
    }
}

#[cfg(test)]
mod tests;
