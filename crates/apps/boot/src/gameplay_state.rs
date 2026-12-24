//! Player training and Territories state: the training records, their
//! profile copies and completion, and the territories' owners, flags and
//! simulation words. Each leaves the registers, flags and stack bytes
//! retail's body leaves, and calls what retail calls. See
//! docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64 as hash, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:gameplay_state";
pub(crate) const NAME: &str = "Gameplay state";

/// The local users: the player of each at `+0xc`.
const USERS: u32 = 0x004e_8c20;
/// The player data array.
const PLAYERS: u32 = 0x004e_8c24;
/// The object data array.
const OBJECTS: u32 = 0x004e_0300;
const SCENARIO: u32 = 0x004e_0350;
const TAGS: u32 = 0x004e_3b44;
const OPTIONS: u32 = 0x004e_6948;
const ENGINE: u32 = 0x004e_9ae8;
const ENGINES: u32 = 0x0055_e4d0;
const CLOCK: u32 = 0x0051_0c54;
/// The globals tag that holds the training entries.
const GLOBALS_TAG: u32 = 0x0051_0c94;
/// The four local users' training records, `0x1b0` bytes each.
const TRAINING: u32 = 0x0051_e9c0;
const TERRITORIES: u32 = 0x0051_eccc;
const UNIT_SIZE: u32 = 0x21c;
const RECORD_SIZE: u32 = 0x1b0;
/// The player profile records.
const PROFILES: u32 = 0x0054_e8e0;
const PROFILE_SIZE: u32 = 0xc70;

const READ_STREAM: u32 = 0x0016_3ba0;
const RECORD_ACTION: u32 = 0x001e_6980;
const SET_COMPLETION: u32 = 0x001e_6a00;
const INCREMENT_COMPLETION: u32 = 0x001e_8d80;
const BUILD_INFLUENCER: u32 = 0x000a_7c50;
const ADD_INFLUENCER: u32 = 0x0019_eb30;
const QUEUE_ENTITY: u32 = 0x000b_58c0;
const MULTIPLAYER_WEAPON: u32 = 0x0015_e410;
const UNREGISTER_OBJECTIVE: u32 = 0x0015_e130;
const DELETE_OBJECT: u32 = 0x000b_8540;
const PLAYER_DATUM: u32 = 0x0016_bae0;
const HAS_TEAMS: u32 = 0x0015_eaf0;
const NEUTRAL_COLOR: u32 = 0x0013_927e;
const TEAM_COLOR: u32 = 0x0015_fe20;
const TERRITORY_COLOR: u32 = 0x002b_f8d0;
const ADD_NAV_POINT: u32 = 0x0024_e59f;
const PROJECT_PLAYER: u32 = 0x0016_2550;
const NEXT_PLAYER: u32 = 0x0019_f240;
const COMPARE_TOKEN: u32 = 0x0032_1ce4;
const TAG_STRING: u32 = 0x001a_0180;
const FORMAT_STRING: u32 = 0x0013_fb50;
const FLAG_COLOR: u32 = 0x002c_0b70;
const CHANGE_COLORS: u32 = 0x0015_f330;
const SET_OBJECT_COLOR: u32 = 0x000b_e240;
const SAVE_PROFILE: u32 = 0x0018_fcc4;
const FLUSH_PROFILE: u32 = 0x0018_fd20;

type Step = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;
type Resume = fn(u32, &mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

struct Body {
    entry: u32,
    /// The retail extent, alignment padding included.
    len: u32,
    /// FNV-1a of those bytes.
    hash: u64,
    run: Step,
    /// The return sites of the body's calls and what follows them.
    resume: Option<(&'static [u32], Resume)>,
}

const fn leaf(entry: u32, len: u32, hash: u64, run: Step) -> Body {
    Body {
        entry,
        len,
        hash,
        run,
        resume: None,
    }
}

const fn calling(
    entry: u32,
    len: u32,
    hash: u64,
    run: Step,
    sites: &'static [u32],
    resume: Resume,
) -> Body {
    Body {
        entry,
        len,
        hash,
        run,
        resume: Some((sites, resume)),
    }
}

#[rustfmt::skip]
const BODIES: &[Body] = &[
    leaf(0x1e69d0, 48, 0x623a_1d1b_55a3_cde8, recently_performed),
    leaf(0x1e6a00, 59, 0x8991_5b86_bca4_1208, set_completion),
    calling(0x1e6a40, 64, 0x9133_b19d_cc1e_7302, initialize_training, &[0x1e6a76], training_initialized),
    leaf(0x1e73b0, 540, 0xd01e_924d_95f6_034b, load_profiles),
    calling(0x1e75d0, 488, 0x8fc3_8a40_a3fa_c9dd, save_profiles, &[0x1e7730, 0x1e775a], profile_saved),
    leaf(0x1e77c0, 61, 0x6064_43f3_0ff7_85d7, submit_unit_action),
    leaf(0x1e78b0, 173, 0x44b3_01e2_2664_e6b4, activate_crouch),
    leaf(0x1e7a10, 69, 0x7150_f5b2_4d57_1ce3, is_completed),
    leaf(0x1e7a60, 65, 0xa9d3_2090_2eb9_5e7b, completion_count),
    leaf(0x1e8cb0, 43, 0x7115_789b_5bb5_6a39, training_text),
    leaf(0x1e8d50, 37, 0xe33b_306a_86b4_bfa6, training_entry),
    calling(0x1e8d80, 296, 0x044f_8d0f_fe47_6729, increment_completion, &[0x1e8dee, 0x1e8e7a], completion_incremented),
    leaf(0x1e8eb0, 161, 0x20fb_973a_f2e6_c73f, unit_in_driving_seat),
    leaf(0x1e8f60, 59, 0xa3ef_228e_4a37_e530, device_touched),
    leaf(0x1e90b0, 144, 0x096f_c4f7_e34d_c426, corners_from_rect),
    leaf(0x2bf310, 191, 0x6e9a_0148_c693_3103, initialize_for_new_map),
    calling(0x2bf3d0, 173, 0x272e_63eb_9e96_9564, initialize_for_new_round, &[0x2bf43e, 0x2bf443, 0x2bf455, 0x2bf45b], new_round),
    calling(0x2bf480, 90, 0x5093_5487_552c_e79a, player_activated, &[0x2bf4ca, 0x2bf4d3], influencer_built),
    calling(0x2bf4e0, 207, 0xfa37_d267_ea4a_b942, player_changed_teams, &[0x2bf566, 0x2bf56b, 0x2bf57d, 0x2bf583], changed_teams),
    leaf(0x2bf740, 398, 0xcecb_85f1_21f2_60f3, starting_location_influencers),
    calling(0x2bf8d0, 135, 0xddc8_3d47_33f8_c21f, territory_color, &[0x2bf8f2, 0x2bf8fb, 0x2bf91d, 0x2bf92b], color_resume),
    calling(0x2bf960, 640, 0xa6f4_c5b7_7ca3_ee78, render_nav_points, &[0x2bf9ca, 0x2bfafc, 0x2bfb68, 0x2bfbaa, 0x2bfbb8, 0x2bfbc6, 0x2bfbcf], nav_resume),
    leaf(0x2bfbe0, 83, 0xd44d_10c9_e509_08c2, allow_weapon_pickup),
    calling(0x2c02f0, 231, 0x2e4b_d4dc_07ca_3946, parse_string_token, &[0x2c030d, 0x2c03a3, 0x2c03c3], token_resume),
    calling(0x2c0400, 14, 0x0503_4840_ec85_3bad, register_weapon, &[0x2c040a], weapon_registered),
    calling(0x2c0410, 64, 0x950c_f932_beec_4a2c, build_baseline, &[0x2c044b], baseline_built),
    calling(0x2c0450, 413, 0x41e5_b2cc_e77d_0a2a, build_update, &[0x2c047b], update_based),
    calling(0x2c05f0, 321, 0x1fbc_5ea1_2346_f8e8, apply_update, &[0x2c0614, 0x2c06aa, 0x2c06bc], apply_resume),
    calling(0x2c0b70, 117, 0xbf94_5aaf_5f42_c369, update_flag_color, &[0x2c0bbb, 0x2c0bd5, 0x2c0be0], flag_color_resume),
];

fn sext8(v: u8) -> u32 {
    v as i8 as u32
}

fn sext16(v: u16) -> u32 {
    v as i16 as u32
}

fn set_low8(register: &mut u32, value: u8) {
    *register = *register & !0xff | u32::from(value);
}

fn set_low16(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

fn read16(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn write16(mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    mem.write(at, value.to_le_bytes())
}

/// The words a run of PUSHes leaves below ESP, for registers popped again.
fn saved(cpu: &CpuAbi, mem: &mut Guest, words: &[u32]) -> Result<(), GuestFault> {
    let mut at = cpu.esp;
    for &word in words {
        at = at.wrapping_sub(4);
        mem.set_u32(at, word)?;
    }
    Ok(())
}

/// The dword `n` above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, n: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(n))
}

fn set_stack(cpu: &CpuAbi, mem: &mut Guest, n: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(cpu.esp.wrapping_add(n), value)
}

/// `add esp, bytes`, then `ret cleanup`.
fn leave(
    cpu: &mut CpuAbi,
    mem: &Guest,
    bytes: u32,
    cleanup: u32,
) -> Result<TransferAbi, GuestFault> {
    add(cpu, cpu.esp, bytes);
    cpu.esp = cpu.esp.wrapping_add(bytes);
    mem.ret(cpu, cleanup)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

fn test8(cpu: &mut CpuAbi, value: u8) -> bool {
    logic_flags(cpu, sext8(value));
    value != 0
}

/// `cmp a, b`, answering whether they were equal.
fn is(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    a == b
}

/// `cmp a, b`, answering the signed `a < b`.
fn below(cpu: &mut CpuAbi, a: u32, b: u32) -> bool {
    sub_flags(cpu, a, b, 32);
    (a as i32) < b as i32
}

/// The flags `imul` leaves: CF and OF say whether the product was cut.
fn product_flags(cpu: &mut CpuAbi, cut: bool) {
    cpu.eflags = (cpu.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    cpu.eflags_defined = (cpu.eflags_defined & !0x8d5) | 0x801;
}

fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    product_flags(cpu, i64::from(product as i32) != product);
    product as u32
}

fn imul16(cpu: &mut CpuAbi, a: u16, b: u16) -> u16 {
    let product = i32::from(a as i16) * i32::from(b as i16);
    product_flags(cpu, i32::from(product as i16) != product);
    product as u16
}

/// The flags `shl value, count` leaves, for counts from 2 to 31.
fn shl(cpu: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let result = value << count;
    logic_flags(cpu, result);
    cpu.eflags = (cpu.eflags & !0x800) | ((value >> (32 - count)) & 1);
    cpu.eflags_defined &= !0x800;
    result
}

/// The string instructions' step: down with DF set.
fn stride(cpu: &CpuAbi, width: u32) -> u32 {
    if cpu.eflags & 0x400 == 0 {
        width
    } else {
        width.wrapping_neg()
    }
}

/// `rep stosd` of EAX, ECX dwords from EDI.
fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = stride(cpu, 4);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `rep movsd`, ECX dwords from ESI to EDI.
fn movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = stride(cpu, 4);
    while cpu.ecx != 0 {
        let word = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, word)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `movss` from memory: the upper lanes clear.
fn load_ss(cpu: &mut CpuAbi, mem: &Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    cpu.xmm[register] = u128::from(mem.u32(at)?).to_le_bytes();
    Ok(())
}

/// `movss` to memory.
fn store_ss(cpu: &CpuAbi, mem: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    let [a, b, c, d, ..] = cpu.xmm[register];
    mem.write(at, [a, b, c, d])
}

/// `cvtsi2ss` of a word: the upper lanes keep their values.
fn convert_ss(cpu: &mut CpuAbi, register: usize, value: u16) {
    cpu.xmm[register][..4].copy_from_slice(&f32::from(value as i16).to_le_bytes());
}

/// EDX four (time, action) pairs, EBX the action, EDI the window: AL whether
/// it was performed inside it.
fn recently_performed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = mem.u32(CLOCK)?;
    saved(cpu, mem, &[cpu.ebp, cpu.esi])?;
    let now = mem.u32(cpu.eax.wrapping_add(8))?;
    set_low8(&mut cpu.eax, 0);
    cpu.ecx = 0;
    logic_flags(cpu, 0);
    loop {
        let at = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(8));
        let action = u32::from(read16(mem, at.wrapping_add(4))?);
        if is(cpu, action, cpu.ebx) {
            let age = now.wrapping_sub(mem.u32(at)?);
            if below(cpu, age, cpu.edi) {
                set_low8(&mut cpu.eax, 1);
                break;
            }
        }
        cpu.ecx = inc(cpu, cpu.ecx);
        if !below(cpu, cpu.ecx, 4) {
            break;
        }
    }
    mem.ret(cpu, 0)
}

/// EDX a record's two completion words, CL the entry, AL's low two bits the
/// values.
fn set_completion(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let (values, shift) = (cpu.eax, cpu.ecx & 31);
    saved(cpu, mem, &[cpu.ebx])?;
    let mask = 1u32 << shift;
    cpu.eax = mask;
    let first = mem.u32(cpu.edx)?;
    if values & 1 != 0 {
        mem.set_u32(cpu.edx, first | mask)?;
    } else {
        mem.set_u32(cpu.esp.wrapping_sub(8), cpu.esi)?;
        mem.set_u32(cpu.edx, first & !mask)?;
    }
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(4))?;
    if values & 2 != 0 {
        cpu.ecx |= mask;
    } else {
        cpu.eax = !mask;
        cpu.ecx &= cpu.eax;
    }
    logic_flags(cpu, cpu.ecx);
    mem.set_u32(cpu.edx.wrapping_add(4), cpu.ecx)?;
    mem.ret(cpu, 0)
}

fn initialize_training(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(0x4e_6084)?;
    cpu.ecx = mem.u32(0x4e_6080)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax.wrapping_add(cpu.ecx);
    cpu.eax = add(cpu, cpu.eax, 0x6c8);
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(0x4e_6084, cpu.eax)?;
    push(cpu, mem, 0x4e_608c)?;
    cpu.edi = 4;
    cpu.eax = cpu.esp.wrapping_add(0xc);
    set_stack(cpu, mem, 0xc, 0x6c8)?;
    mem.call(cpu, READ_STREAM, 0x1e6a76)
}

fn training_initialized(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(TRAINING, cpu.esi)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EDX the user found: the first from `from` with a player, or -1.
fn user_from(cpu: &mut CpuAbi, mem: &Guest, users: u32, from: u32) -> Result<u32, GuestFault> {
    cpu.eax = from;
    cpu.ecx = users.wrapping_add(from.wrapping_mul(4)).wrapping_add(0xc);
    loop {
        let player = mem.u32(cpu.ecx)?;
        if !is(cpu, player, u32::MAX) {
            return Ok(cpu.eax);
        }
        cpu.eax = inc(cpu, cpu.eax);
        cpu.ecx = add(cpu, cpu.ecx, 4);
        if !below(cpu, cpu.eax, 4) {
            return Ok(u32::MAX);
        }
    }
}

/// Copies each local user's completion words and counts out of its profile.
fn load_profiles(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp &= !7;
    logic_flags(cpu, cpu.esp);
    cpu.esp = cpu.esp.wrapping_sub(0x1e8);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(USERS)?;
    cpu.ebp = 0;
    cpu.edx = user_from(cpu, mem, cpu.edi, 0)?;
    set_stack(cpu, mem, 0x14, cpu.edx)?;
    let mut user_is = !is(cpu, cpu.edx, u32::MAX);
    while user_is {
        load_profile(cpu, mem)?;
        cpu.edi = mem.u32(USERS)?;
        cpu.edx = stack(cpu, mem, 0x14)?;
        cpu.esi = u32::MAX;
        cpu.eax = if is(cpu, cpu.edx, u32::MAX) {
            0
        } else {
            cpu.edx.wrapping_add(1)
        };
        if below(cpu, cpu.eax, 4) {
            let found = user_from(cpu, mem, cpu.edi, cpu.eax)?;
            if found != u32::MAX {
                cpu.esi = found;
            }
        }
        user_is = !is(cpu, cpu.esi, u32::MAX);
        set_stack(cpu, mem, 0x14, cpu.esi)?;
        if user_is {
            cpu.edx = stack(cpu, mem, 0x14)?;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EDX a user: nothing without a player and a profile slot.
fn load_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    if is(cpu, cpu.edx, u32::MAX) {
        return Ok(());
    }
    cpu.eax = mem.u32(
        cpu.edi
            .wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_add(0xc),
    )?;
    if is(cpu, cpu.eax, u32::MAX) {
        return Ok(());
    }
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    cpu.eax = add(cpu, cpu.eax, cpu.esi);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
    if is(cpu, cpu.eax, u32::MAX) {
        return Ok(());
    }
    cpu.eax = imul(cpu, cpu.eax, PROFILE_SIZE);
    cpu.eax = add(cpu, cpu.eax, PROFILES);
    let mut live = false;
    if cpu.eax != 0 {
        let flags = mem.u8(cpu.eax)? & 0x10;
        live = test8(cpu, flags);
    }
    if live {
        cpu.esi = cpu.eax.wrapping_add(0x18);
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1f8))?;
        cpu.ecx = 0x78;
        cpu.edi = cpu.esp.wrapping_add(0x18);
        movsd(cpu, mem)?;
    } else {
        cpu.eax = 0;
        logic_flags(cpu, 0);
        cpu.ecx = 0x78;
        cpu.edi = cpu.esp.wrapping_add(0x18);
        stosd(cpu, mem)?;
        cpu.eax = u32::MAX;
        logic_flags(cpu, cpu.eax);
    }
    cpu.ecx = mem.u32(TRAINING)?;
    cpu.edx = imul(cpu, cpu.edx, RECORD_SIZE);
    cpu.edx = add(cpu, cpu.edx, cpu.ecx);
    cpu.ebx = cpu.edx.wrapping_add(0x170);
    cpu.ecx = 8;
    cpu.esi = cpu.esp.wrapping_add(0x140);
    cpu.edi = cpu.ebx;
    movsd(cpu, mem)?;
    mem.set_u32(cpu.edx.wrapping_add(0x190), cpu.eax)?;
    cpu.esi = 2;
    cpu.edx = add(cpu, cpu.edx, 4);
    loop {
        write16(mem, cpu.edx.wrapping_sub(2), 0)?;
        for k in 0..4 {
            cpu.edi = mem.u32(cpu.ebx)?;
            let bit = 1u32 << ((cpu.esi.wrapping_sub(2).wrapping_add(k)) & 31);
            let second = mem.u32(cpu.ebx.wrapping_add(4))?;
            cpu.ecx = (if second & bit != 0 { 2 } else { 0 }) + u32::from(cpu.edi & bit != 0);
            cpu.eax = if cpu.ecx == 3 { 5 } else { 0 };
            if k < 3 {
                write16(mem, cpu.edx.wrapping_add(2 + 4 * k), 0)?;
            }
            write16(
                mem,
                cpu.edx.wrapping_add(4 * k).wrapping_sub(4),
                cpu.eax as u16,
            )?;
        }
        cpu.esi = add(cpu, cpu.esi, 4);
        cpu.eax = cpu.esi.wrapping_sub(2);
        cpu.edx = add(cpu, cpu.edx, 0x10);
        if !below(cpu, cpu.eax, 0x20) {
            return Ok(());
        }
    }
}

/// One stack argument: zero writes each changed record to its profile,
/// otherwise the changed ones are flushed.
fn save_profiles(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    cpu.esp &= !7;
    cpu.esp = cpu.esp.wrapping_sub(0x1f4);
    cpu.ecx = mem.u32(USERS)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.edx = u32::MAX;
    cpu.eax = 0;
    push(cpu, mem, cpu.edi)?;
    cpu.edx = user_from(cpu, mem, cpu.ecx, 0)?;
    let found = !is(cpu, cpu.edx, u32::MAX);
    set_stack(cpu, mem, 0x14, cpu.edx)?;
    if !found {
        return saved_all(cpu, mem);
    }
    save_from(cpu, mem)
}

/// The loop from a user's record to the next call or the end.
fn save_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        if let Some((target, resume)) = save_profile(cpu, mem)? {
            return mem.call(cpu, target, resume);
        }
        if !next_save(cpu, mem)? {
            return saved_all(cpu, mem);
        }
    }
}

fn next_save(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.esi = u32::MAX;
    cpu.eax = if is(cpu, cpu.edx, u32::MAX) {
        0
    } else {
        cpu.edx.wrapping_add(1)
    };
    if below(cpu, cpu.eax, 4) {
        cpu.ecx = mem.u32(USERS)?;
        let found = user_from(cpu, mem, cpu.ecx, cpu.eax)?;
        if found != u32::MAX {
            cpu.esi = found;
        }
    }
    let more = !is(cpu, cpu.esi, u32::MAX);
    set_stack(cpu, mem, 0x14, cpu.esi)?;
    if more {
        cpu.edx = stack(cpu, mem, 0x14)?;
    }
    Ok(more)
}

/// EDX a user; answers the profile call to make, if any.
fn save_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Option<(u32, u32)>, GuestFault> {
    if is(cpu, cpu.edx, u32::MAX) {
        return Ok(None);
    }
    cpu.eax = mem.u32(USERS)?;
    cpu.eax = mem.u32(
        cpu.eax
            .wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_add(0xc),
    )?;
    if is(cpu, cpu.eax, u32::MAX) {
        return Ok(None);
    }
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.esi).wrapping_add(0x24))?;
    cpu.eax = add(cpu, cpu.eax, cpu.esi);
    let none = is(cpu, cpu.ecx, u32::MAX);
    set_stack(cpu, mem, 0x1c, cpu.eax)?;
    if none {
        return Ok(None);
    }
    cpu.ecx = imul(cpu, cpu.ecx, PROFILE_SIZE);
    cpu.ecx = add(cpu, cpu.ecx, PROFILES);
    cpu.eax = cpu.ecx;
    let mut live = false;
    if cpu.eax != 0 {
        let flags = mem.u8(cpu.eax)? & 0x10;
        live = test8(cpu, flags);
    }
    if !live {
        cpu.ecx = 0x78;
        cpu.eax = 0;
        logic_flags(cpu, 0);
        cpu.edi = cpu.esp.wrapping_add(0x20);
        stosd(cpu, mem)?;
        return Ok(None);
    }
    cpu.esi = cpu.eax.wrapping_add(0x18);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1f8))?;
    let unset = is(cpu, cpu.eax, u32::MAX);
    cpu.ecx = 0x78;
    cpu.edi = cpu.esp.wrapping_add(0x20);
    movsd(cpu, mem)?;
    set_stack(cpu, mem, 0x18, cpu.eax)?;
    if unset {
        return Ok(None);
    }
    cpu.ecx = mem.u32(TRAINING)?;
    cpu.ebx = imul(cpu, cpu.edx, RECORD_SIZE);
    let stamp = mem.u32(cpu.ebx.wrapping_add(cpu.ecx).wrapping_add(0x190))?;
    if !is(cpu, stamp, cpu.eax) {
        return Ok(None);
    }
    cpu.eax = cpu.ebx.wrapping_add(cpu.ecx).wrapping_add(0x170);
    cpu.ecx = 0x20;
    cpu.edi = cpu.eax;
    cpu.esi = cpu.esp.wrapping_add(0x148);
    cpu.edx = 0;
    logic_flags(cpu, 0);
    // REPE CMPSB.
    let step = stride(cpu, 1);
    let mut differs = None;
    while cpu.ecx != 0 {
        let (a, b) = (mem.u8(cpu.esi)?, mem.u8(cpu.edi)?);
        sub_flags(cpu, a.into(), b.into(), 8);
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
        if a != b {
            differs = Some(a < b);
            break;
        }
    }
    mem.set_u8(cpu.esp.wrapping_add(0x13), 0)?;
    if let Some(less) = differs {
        cpu.edx = if less { u32::MAX } else { 1 };
    }
    logic_flags(cpu, cpu.edx);
    if cpu.edx != 0 {
        cpu.edx = mem.u32(TRAINING)?;
        cpu.esi = cpu.eax;
        cpu.ecx = 8;
        cpu.edi = cpu.esp.wrapping_add(0x148);
        movsd(cpu, mem)?;
        mem.set_u8(cpu.ebx.wrapping_add(cpu.edx).wrapping_add(0x19d), 1)?;
        set_low8(&mut cpu.eax, 1);
    } else {
        let changed = mem.u8(cpu.esp.wrapping_add(0x13))?;
        set_low8(&mut cpu.eax, changed);
    }
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(8))?;
    logic_flags(cpu, cpu.ecx);
    if cpu.ecx == 0 {
        if test8(cpu, cpu.eax as u8) {
            cpu.eax = stack(cpu, mem, 0x18)?;
            cpu.edx = stack(cpu, mem, 0x1c)?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x24))?;
            cpu.ecx = cpu.esp.wrapping_add(0x24);
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            return Ok(Some((SAVE_PROFILE, 0x1e7730)));
        }
    } else {
        cpu.ecx = mem.u32(TRAINING)?;
        let dirty = mem.u8(cpu.ebx.wrapping_add(cpu.ecx).wrapping_add(0x19d))?;
        set_low8(&mut cpu.eax, dirty);
        if test8(cpu, dirty) {
            cpu.edx = stack(cpu, mem, 0x18)?;
            cpu.ecx = stack(cpu, mem, 0x1c)?;
            push(cpu, mem, cpu.edx)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x24))?;
            cpu.eax = cpu.esp.wrapping_add(0x24);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, cpu.edx)?;
            return Ok(Some((FLUSH_PROFILE, 0x1e775a)));
        }
    }
    cpu.edx = stack(cpu, mem, 0x14)?;
    Ok(None)
}

fn profile_saved(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x1e775a {
        cpu.eax = mem.u32(TRAINING)?;
        mem.set_u8(cpu.ebx.wrapping_add(cpu.eax).wrapping_add(0x19d), 0)?;
    }
    cpu.edx = stack(cpu, mem, 0x14)?;
    if next_save(cpu, mem)? {
        save_from(cpu, mem)
    } else {
        saved_all(cpu, mem)
    }
}

fn saved_all(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX a player, two stack arguments: its user's record takes the action.
fn submit_unit_action(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    let user = read16(mem, cpu.eax.wrapping_add(0x28))?;
    set_low16(&mut cpu.eax, user);
    sub_flags(cpu, user.into(), 0xffff, 16);
    if user == 0xffff {
        return mem.ret(cpu, 8);
    }
    cpu.edx = sext16(user);
    cpu.eax = mem.u32(TRAINING)?;
    cpu.edx = imul(cpu, cpu.edx, RECORD_SIZE);
    cpu.eax = cpu.edx.wrapping_add(cpu.eax).wrapping_add(0x150);
    Ok(TransferAbi::jump(RECORD_ACTION))
}

/// Marks each local user's training record with the crouch prompt.
fn activate_crouch(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    saved(cpu, mem, &[cpu.esi, cpu.edi])?;
    let users = mem.u32(USERS)?;
    cpu.edx = users.wrapping_add(0xc);
    cpu.eax = 0;
    cpu.ecx = u32::MAX;
    loop {
        let player = mem.u32(cpu.edx)?;
        if !is(cpu, player, u32::MAX) {
            cpu.ecx = cpu.eax;
            break;
        }
        cpu.eax = inc(cpu, cpu.eax);
        cpu.edx = add(cpu, cpu.edx, 4);
        if !below(cpu, cpu.eax, 4) {
            break;
        }
    }
    if is(cpu, cpu.ecx, u32::MAX) {
        return mem.ret(cpu, 0);
    }
    let pool = mem.u32(PLAYERS)?;
    mem.set_u32(cpu.esp.wrapping_sub(12), cpu.ebp)?;
    let training = mem.u32(TRAINING)?;
    loop {
        if !is(cpu, cpu.ecx, u32::MAX) {
            cpu.eax = mem.u32(
                users
                    .wrapping_add(cpu.ecx.wrapping_mul(4))
                    .wrapping_add(0xc),
            )?;
            if !is(cpu, cpu.eax, u32::MAX) {
                cpu.edx = mem.u32(pool.wrapping_add(0x44))?;
                cpu.eax &= 0xffff;
                cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
                cpu.eax = sext16(read16(
                    mem,
                    cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x28),
                )?);
                if !is(cpu, cpu.eax, u32::MAX) {
                    cpu.eax = imul(cpu, cpu.eax, RECORD_SIZE);
                    let flags = mem.u8(cpu.eax.wrapping_add(training).wrapping_add(0x194))?;
                    set_low8(&mut cpu.edx, flags | 2);
                    cpu.eax = add(cpu, cpu.eax, training);
                    logic_flags(cpu, sext8(flags | 2));
                    mem.set_u8(cpu.eax.wrapping_add(0x194), flags | 2)?;
                }
            }
        }
        cpu.edx = u32::MAX;
        cpu.eax = if is(cpu, cpu.ecx, cpu.edx) {
            0
        } else {
            cpu.ecx.wrapping_add(1)
        };
        if below(cpu, cpu.eax, 4) {
            cpu.ecx = users
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(0xc);
            loop {
                let player = mem.u32(cpu.ecx)?;
                if !is(cpu, player, u32::MAX) {
                    cpu.edx = cpu.eax;
                    break;
                }
                cpu.eax = inc(cpu, cpu.eax);
                cpu.ecx = add(cpu, cpu.ecx, 4);
                if !below(cpu, cpu.eax, 4) {
                    break;
                }
            }
        }
        let done = is(cpu, cpu.edx, u32::MAX);
        cpu.ecx = cpu.edx;
        if done {
            return mem.ret(cpu, 0);
        }
    }
}

/// The two completion bits of entry `bit`: the second, then the first.
fn completion(mem: &Guest, words: u32, bit: u32) -> Result<(bool, bool), GuestFault> {
    let mask = 1u32 << (bit & 31);
    Ok((
        mem.u32(words.wrapping_add(4))? & mask != 0,
        mem.u32(words)? & mask != 0,
    ))
}

/// ECX a user, one stack argument an entry: AL whether both bits are set.
fn is_completed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    set_low8(&mut cpu.eax, 0);
    if !is(cpu, cpu.ecx, u32::MAX) {
        cpu.eax = mem.u32(TRAINING)?;
        cpu.ecx = imul(cpu, cpu.ecx, RECORD_SIZE);
        let words = cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0x170);
        let bit = stack(cpu, mem, 4)?;
        let (second, first) = completion(mem, words, bit)?;
        cpu.eax = 1 << (bit & 31);
        cpu.edx = first.into();
        cpu.ecx = u32::from(second) * 2 + cpu.edx;
        let both = is(cpu, cpu.ecx, 3);
        set_low8(&mut cpu.eax, both.into());
    }
    mem.ret(cpu, 4)
}

/// ECX a user, one stack argument an entry: EAX the two bits.
fn completion_count(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = 0;
    logic_flags(cpu, 0);
    if !is(cpu, cpu.ecx, u32::MAX) {
        cpu.eax = mem.u32(TRAINING)?;
        cpu.ecx = imul(cpu, cpu.ecx, RECORD_SIZE);
        saved(cpu, mem, &[cpu.esi])?;
        let words = cpu.ecx.wrapping_add(cpu.eax).wrapping_add(0x170);
        let bit = stack(cpu, mem, 4)?;
        let (second, first) = completion(mem, words, bit)?;
        cpu.edx = 1 << (bit & 31);
        cpu.ecx = first.into();
        let high = u32::from(second) * 2;
        cpu.eax = add(cpu, high, cpu.ecx);
    }
    mem.ret(cpu, 4)
}

/// ECX an entry: EDX the globals tag, when it holds that entry.
fn training_index(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.edx = mem.u32(GLOBALS_TAG)?;
    cpu.eax = 0;
    logic_flags(cpu, cpu.edx);
    if cpu.edx == 0 {
        return Ok(false);
    }
    logic_flags(cpu, cpu.ecx);
    if (cpu.ecx as i32) < 0 {
        return Ok(false);
    }
    let count = mem.u32(cpu.edx.wrapping_add(0x420))?;
    Ok(below(cpu, cpu.ecx, count))
}

/// ECX an entry: EAX its text's id.
fn training_text(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if training_index(cpu, mem)? {
        cpu.edx = mem.u32(cpu.edx.wrapping_add(0x424))?;
        cpu.ecx = cpu.ecx.wrapping_mul(5);
        cpu.ecx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            cpu.eax = mem.u32(cpu.ecx)?;
        }
    }
    mem.ret(cpu, 0)
}

/// ECX an entry: EAX its record.
fn training_entry(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if training_index(cpu, mem)? {
        cpu.eax = cpu.ecx.wrapping_mul(5);
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x424))?;
        cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(4));
    }
    mem.ret(cpu, 0)
}

/// Stack: the entry, the record, its definition and the message out. Counts
/// one more completion toward it.
fn increment_completion(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 8)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    let second = mem.u32(cpu.edx.wrapping_add(0x174))?;
    cpu.ecx = cpu.ebx;
    cpu.ebp = 1 << (cpu.ecx & 31);
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x170))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.edx.wrapping_add(0x170);
    cpu.esi = if second & cpu.ebp != 0 { 2 } else { 0 };
    cpu.eax = u32::from(cpu.ecx & cpu.ebp != 0);
    cpu.esi = add(cpu, cpu.esi, cpu.eax);
    if is(cpu, cpu.ebx, 0x15) {
        cpu.ecx = mem.u32(GLOBALS_TAG)?;
        cpu.eax = 0;
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx != 0 {
            let count = mem.u32(cpu.ecx.wrapping_add(0x420))?;
            sub_flags(cpu, count, 0x16, 32);
            if count as i32 > 0x16 {
                cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x424))?;
                cpu.eax = add(cpu, cpu.eax, 0x1b8);
            }
        }
        cpu.ecx = cpu.edx.wrapping_add(0x58);
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.eax)?;
        push(cpu, mem, cpu.edx)?;
        push(cpu, mem, 0x16)?;
        return mem.call(cpu, INCREMENT_COMPLETION, 0x1e8dee);
    }
    count_completion(cpu, mem)
}

fn completion_incremented(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x1e8dee {
        return count_completion(cpu, mem);
    }
    incremented(cpu, mem, false)
}

fn count_completion(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = stack(cpu, mem, 0x1c)?;
    logic_flags(cpu, cpu.edx);
    if cpu.edx == 0 {
        cpu.eax = stack(cpu, mem, 0x20)?;
        cpu.edx = mem.u32(CLOCK)?;
        write16(mem, cpu.eax, 4)?;
        let rate = read16(mem, cpu.edx.wrapping_add(2))?;
        let ticks = imul16(cpu, rate, 5);
        set_low16(&mut cpu.ecx, ticks);
        write16(mem, cpu.eax.wrapping_add(2), ticks)?;
        return incremented(cpu, mem, false);
    }
    let needed = read16(mem, cpu.edx.wrapping_add(6))?;
    set_low16(&mut cpu.ecx, needed);
    if needed != 0 && needed <= 3 {
        cpu.ecx = needed.into();
        cpu.eax = cpu.esi.wrapping_add(1);
        let enough = !below(cpu, cpu.eax, cpu.ecx);
        cpu.ecx = stack(cpu, mem, 0x20)?;
        if enough {
            write16(mem, cpu.ecx, 5)?;
            write16(mem, cpu.ecx.wrapping_add(2), 0)?;
            cpu.edx = mem.u32(cpu.edi)? | cpu.ebp;
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))? | cpu.ebp;
            logic_flags(cpu, cpu.ecx);
            mem.set_u32(cpu.edi, cpu.edx)?;
            mem.set_u32(cpu.edi.wrapping_add(4), cpu.ecx)?;
            return incremented(cpu, mem, true);
        }
        cpu.esi = mem.u32(CLOCK)?;
        write16(mem, cpu.ecx, 4)?;
        let rate = read16(mem, cpu.esi.wrapping_add(2))?;
        let ticks = imul16(cpu, rate, read16(mem, cpu.edx.wrapping_add(0xa))?);
        set_low16(&mut cpu.esi, ticks);
        write16(mem, cpu.ecx.wrapping_add(2), ticks)?;
        cpu.ecx = cpu.ebx;
        cpu.edx = cpu.edi;
        return mem.call(cpu, SET_COMPLETION, 0x1e8e7a);
    }
    cpu.eax = stack(cpu, mem, 0x20)?;
    cpu.ecx = mem.u32(CLOCK)?;
    write16(mem, cpu.eax, 4)?;
    let rate = read16(mem, cpu.ecx.wrapping_add(2))?;
    let ticks = imul16(cpu, rate, read16(mem, cpu.edx.wrapping_add(0xa))?);
    set_low16(&mut cpu.ecx, ticks);
    write16(mem, cpu.eax.wrapping_add(2), ticks)?;
    incremented(cpu, mem, false)
}

fn incremented(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    completed: bool,
) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, completed.into());
    if !completed {
        logic_flags(cpu, 0);
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// EAX a unit; stack: a seat label and whether any labelled seat counts.
fn unit_in_driving_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = (cpu.eax & 0xffff) * 3;
    saved(cpu, mem, &[cpu.esi])?;
    let unit = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    cpu.ecx = mem.u32(unit.wrapping_add(0x14))?;
    set_low8(&mut cpu.eax, 0);
    if is(cpu, cpu.ecx, u32::MAX) {
        return mem.ret(cpu, 8);
    }
    let seat = read16(mem, unit.wrapping_add(0x1fc))?;
    sub_flags(cpu, seat.into(), 0xffff, 16);
    if seat == 0xffff {
        return mem.ret(cpu, 8);
    }
    cpu.ecx = (cpu.ecx & 0xffff) * 3;
    mem.set_u32(cpu.esp.wrapping_sub(8), cpu.ebx)?;
    cpu.edx = cpu.edx.wrapping_add(cpu.ecx * 4);
    let kind = mem.u8(cpu.edx.wrapping_add(3))?;
    set_low8(&mut cpu.ecx, kind);
    let biped = 1u32 << (cpu.ecx & 31) & 2;
    if !test8(cpu, biped as u8) {
        return mem.ret(cpu, 8);
    }
    cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.edx)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = (cpu.ecx & 0xffff) << 4;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
    cpu.edx = sext16(seat);
    let seats = mem.u32(cpu.ecx.wrapping_add(0x1cc))?;
    cpu.edx = imul(cpu, cpu.edx, 0xb0);
    cpu.edx = mem.u32(cpu.edx.wrapping_add(seats))? >> 2;
    let driver = cpu.edx as u8 & 1;
    if !test8(cpu, driver) {
        return mem.ret(cpu, 8);
    }
    let label = read16(mem, cpu.ecx.wrapping_add(0x21a))?;
    set_low16(&mut cpu.ecx, label);
    let wanted = stack(cpu, mem, 4)?;
    cpu.edx = sext16(label);
    let mut drives = is(cpu, cpu.edx, wanted);
    if !drives {
        let any = mem.u8(cpu.esp.wrapping_add(8))?;
        set_low8(&mut cpu.edx, any);
        if test8(cpu, any) {
            logic_flags(cpu, sext16(label));
            drives = label != 0;
        }
    }
    if drives {
        set_low8(&mut cpu.eax, 1);
    }
    mem.ret(cpu, 8)
}

/// EAX a player: stamps its user's record with the tick rate.
fn device_touched(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(PLAYERS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    cpu.eax = sext16(read16(
        mem,
        cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x28),
    )?);
    if !is(cpu, cpu.eax, u32::MAX) {
        cpu.ecx = mem.u32(CLOCK)?;
        cpu.eax = imul(cpu, cpu.eax, RECORD_SIZE);
        let rate = mem.u8(cpu.ecx.wrapping_add(2))?;
        set_low8(&mut cpu.edx, rate);
        cpu.ecx = mem.u32(TRAINING)?;
        mem.set_u8(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0x195), rate)?;
    }
    mem.ret(cpu, 0)
}

/// The signed remainder by four that `and 0x80000003` and its fix-up give.
fn corner(cpu: &mut CpuAbi, value: u32) -> u32 {
    let mut rest = value & 0x8000_0003;
    logic_flags(cpu, rest);
    if rest & 0x8000_0000 != 0 {
        rest = rest.wrapping_sub(1) | 0xffff_fffc;
        logic_flags(cpu, rest);
        rest = inc(cpu, rest);
    }
    rest
}

/// EDX a rectangle, ECX four points, EAX the first corner.
fn corners_from_rect(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    saved(cpu, mem, &[cpu.esi])?;
    let rect = cpu.edx;
    convert_ss(cpu, 0, read16(mem, rect.wrapping_add(2))?);
    convert_ss(cpu, 1, read16(mem, rect.wrapping_add(6))?);
    let top = read16(mem, rect)?;
    convert_ss(cpu, 3, read16(mem, rect.wrapping_add(4))?);
    convert_ss(cpu, 2, top);
    let first = cpu.eax;
    for (step, x, y) in [(0, 0, 2), (1, 1, 2), (2, 1, 3)] {
        let index = corner(cpu, first.wrapping_add(step));
        cpu.edx = cpu.ecx.wrapping_add(index.wrapping_mul(8));
        store_ss(cpu, mem, x, cpu.edx)?;
        store_ss(cpu, mem, y, cpu.edx.wrapping_add(4))?;
    }
    cpu.eax = add(cpu, cpu.eax, 3);
    cpu.eax = corner(cpu, cpu.eax);
    cpu.eax = cpu.ecx.wrapping_add(cpu.eax.wrapping_mul(8));
    store_ss(cpu, mem, 0, cpu.eax)?;
    store_ss(cpu, mem, 3, cpu.eax.wrapping_add(4))?;
    mem.ret(cpu, 0)
}

fn initialize_for_new_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = mem.u32(ENGINE)?;
    cpu.edx = add(cpu, cpu.edx, 0xfc);
    let (esi, edi) = (cpu.esi, cpu.edi);
    saved(cpu, mem, &[esi, edi])?;
    cpu.eax = 0;
    cpu.ecx = 0x46;
    cpu.edi = cpu.edx;
    stosd(cpu, mem)?;
    cpu.eax = u32::MAX;
    cpu.ecx = cpu.eax;
    for offset in [0x60, 0x64, 0x68, 0x6c] {
        mem.set_u32(cpu.edx.wrapping_add(offset), cpu.ecx)?;
    }
    cpu.ecx = mem.u32(OPTIONS)?;
    for slot in 0..8 {
        mem.set_u32(cpu.edx.wrapping_add(0x70 + 4 * slot), cpu.eax)?;
    }
    let seconds = read16(mem, cpu.ecx.wrapping_add(0x22e))?;
    mem.set_u32(TERRITORIES, cpu.edx)?;
    set_low16(&mut cpu.eax, seconds);
    let clock = mem.u32(CLOCK)?;
    let capture = ticks(cpu, mem, seconds, clock)?;
    write16(mem, cpu.edx.wrapping_add(0x110), capture)?;
    let contest = read16(mem, cpu.ecx.wrapping_add(0x230))?;
    set_low16(&mut cpu.eax, contest);
    let contest = ticks(cpu, mem, contest, clock)?;
    write16(mem, cpu.edx.wrapping_add(0x112), contest)?;
    let count = read16(mem, cpu.ecx.wrapping_add(0x22c))?;
    set_low16(&mut cpu.eax, count);
    write16(mem, cpu.edx.wrapping_add(0x114), count)?;
    set_low8(&mut cpu.eax, 1);
    cpu.edi = edi;
    mem.ret(cpu, 0)
}

/// A capture or contest time in ticks: at least a second.
fn ticks(cpu: &mut CpuAbi, mem: &Guest, seconds: u16, clock: u32) -> Result<u16, GuestFault> {
    sub_flags(cpu, seconds.into(), 1, 16);
    cpu.eax = if (seconds as i16) < 1 {
        1
    } else {
        sext16(seconds)
    };
    let rate = read16(mem, clock.wrapping_add(2))?;
    Ok(imul16(cpu, rate, cpu.eax as u16))
}

/// The territory count.
fn territory_count(mem: &Guest, state: u32) -> Result<u16, GuestFault> {
    read16(mem, state.wrapping_add(0x114))
}

fn initialize_for_new_round(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(TERRITORIES)?;
    cpu.ebx = 0;
    let count = territory_count(mem, cpu.edi)?;
    sub_flags(cpu, count.into(), 0, 16);
    if count as i16 <= 0 {
        return round_begun(cpu, mem);
    }
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ebp = 0x70;
    set_stack(cpu, mem, 0x10, 0x60)?;
    round_from(cpu, mem)
}

/// The loop over the territories from the start of one.
fn round_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        cpu.eax = stack(cpu, mem, 0x10)?;
        let flag = read16(mem, cpu.eax.wrapping_add(cpu.edi))?;
        sub_flags(cpu, flag.into(), 0xffff, 16);
        let owner = cpu.edi.wrapping_add(cpu.ebp);
        if flag != 0xffff {
            let player = mem.u32(owner)?;
            if !is(cpu, player, u32::MAX) {
                cpu.eax = mem.u32(ENGINE)?;
                mem.set_u32(owner, u32::MAX)?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xc14))?;
                cpu.edx = mem.u32(ENGINES.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
                logic_flags(cpu, cpu.edx);
                if cpu.edx != 0 {
                    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
                    if !is(cpu, cpu.eax, u32::MAX) {
                        push(cpu, mem, 0x20)?;
                        push(cpu, mem, cpu.eax)?;
                        return mem.call(cpu, QUEUE_ENTITY, 0x2bf43e);
                    }
                }
                return mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bf443);
            }
        }
        if !next_round_territory(cpu, mem)? {
            break;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    round_begun(cpu, mem)
}

fn next_round_territory(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let at = cpu.esp.wrapping_add(0x10);
    let cursor = mem.u32(at)?;
    let cursor = add(cpu, cursor, 2);
    mem.set_u32(at, cursor)?;
    cpu.edx = sext16(territory_count(mem, cpu.edi)?);
    cpu.ebx = inc(cpu, cpu.ebx);
    cpu.ebp = cpu.ebp.wrapping_add(4);
    Ok(below(cpu, cpu.ebx, cpu.edx))
}

fn round_begun(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn new_round(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2bf43e => return mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bf443),
        0x2bf443 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.esi = mem.u32(cpu.eax)?;
                if !is(cpu, cpu.esi, u32::MAX) {
                    cpu.eax = cpu.esi;
                    return mem.call(cpu, UNREGISTER_OBJECTIVE, 0x2bf455);
                }
            }
        }
        0x2bf455 => {
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, DELETE_OBJECT, 0x2bf45b);
        }
        _ => cpu.edi = mem.u32(TERRITORIES)?,
    }
    if next_round_territory(cpu, mem)? {
        return round_from(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    round_begun(cpu, mem)
}

/// One stack argument, a player: builds the respawn influencer it brings.
fn player_activated(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0x24);
    cpu.edx = mem.u32(OPTIONS)?;
    cpu.eax = u32::MAX;
    cpu.ecx = 0;
    for offset in [0xc, 0x10, 0x14, 0x18] {
        set_stack(cpu, mem, offset, cpu.eax)?;
    }
    write16(mem, cpu.esp.wrapping_add(0x20), 0xffff)?;
    let kind = mem.u8(cpu.edx.wrapping_add(0xc))?;
    sub_flags(cpu, kind.into(), 4, 8);
    set_stack(cpu, mem, 4, cpu.ecx)?;
    set_stack(cpu, mem, 0x1c, cpu.ecx)?;
    cpu.ecx = stack(cpu, mem, 0x28)?;
    set_stack(cpu, mem, 0, 9)?;
    set_stack(cpu, mem, 8, cpu.ecx)?;
    if kind == 4 {
        return leave(cpu, mem, 0x24, 4);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.edx = cpu.esp.wrapping_add(4);
    mem.call(cpu, BUILD_INFLUENCER, 0x2bf4ca)
}

fn influencer_built(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x2bf4ca {
        cpu.edi = cpu.esp.wrapping_add(4);
        return mem.call(cpu, ADD_INFLUENCER, 0x2bf4d3);
    }
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem, 0x24, 4)
}

/// One stack argument, a player: releases the territories it owns.
fn player_changed_teams(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = mem.u32(OPTIONS)?;
    let kind = mem.u8(cpu.eax.wrapping_add(0xc))?;
    sub_flags(cpu, kind.into(), 4, 8);
    if kind == 4 {
        cpu.ecx = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(TERRITORIES)?;
    cpu.ebx = 0;
    let count = territory_count(mem, cpu.edi)?;
    sub_flags(cpu, count.into(), 0, 16);
    if count as i16 <= 0 {
        return teams_left(cpu, mem);
    }
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ebp = 0x70;
    set_stack(cpu, mem, 0x10, 0x60)?;
    changed_from(cpu, mem)
}

fn changed_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        cpu.ecx = stack(cpu, mem, 0x10)?;
        let flag = read16(mem, cpu.ecx.wrapping_add(cpu.edi))?;
        sub_flags(cpu, flag.into(), 0xffff, 16);
        if flag != 0xffff {
            let owner = cpu.edi.wrapping_add(cpu.ebp);
            cpu.eax = mem.u32(owner)?;
            let player = stack(cpu, mem, 0x18)?;
            if is(cpu, cpu.eax, player) && !is(cpu, cpu.eax, u32::MAX) {
                cpu.eax = mem.u32(ENGINE)?;
                mem.set_u32(owner, u32::MAX)?;
                cpu.edx = mem.u32(cpu.eax.wrapping_add(0xc14))?;
                cpu.ecx = mem.u32(ENGINES.wrapping_add(cpu.edx.wrapping_mul(4)))?;
                logic_flags(cpu, cpu.ecx);
                if cpu.ecx != 0 {
                    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
                    if !is(cpu, cpu.eax, u32::MAX) {
                        push(cpu, mem, 0x20)?;
                        push(cpu, mem, cpu.eax)?;
                        return mem.call(cpu, QUEUE_ENTITY, 0x2bf566);
                    }
                }
                return mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bf56b);
            }
        }
        if !next_changed(cpu, mem)? {
            break;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    teams_left(cpu, mem)
}

fn next_changed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.esi = stack(cpu, mem, 0x10)?;
    cpu.eax = sext16(territory_count(mem, cpu.edi)?);
    cpu.ebx = inc(cpu, cpu.ebx);
    cpu.esi = add(cpu, cpu.esi, 2);
    cpu.ebp = cpu.ebp.wrapping_add(4);
    let more = below(cpu, cpu.ebx, cpu.eax);
    set_stack(cpu, mem, 0x10, cpu.esi)?;
    Ok(more)
}

fn teams_left(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn changed_teams(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2bf566 => return mem.call(cpu, MULTIPLAYER_WEAPON, 0x2bf56b),
        0x2bf56b => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.esi = mem.u32(cpu.eax)?;
                if !is(cpu, cpu.esi, u32::MAX) {
                    cpu.eax = cpu.esi;
                    return mem.call(cpu, UNREGISTER_OBJECTIVE, 0x2bf57d);
                }
            }
        }
        0x2bf57d => {
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, DELETE_OBJECT, 0x2bf583);
        }
        _ => cpu.edi = mem.u32(TERRITORIES)?,
    }
    if next_changed(cpu, mem)? {
        return changed_from(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    teams_left(cpu, mem)
}

/// Stack: a player and an influencer list. Adds the influencer of each
/// territory its team holds.
fn starting_location_influencers(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0xc);
    cpu.eax = mem.u32(TERRITORIES)?;
    let count = territory_count(mem, cpu.eax)?;
    sub_flags(cpu, count.into(), 0, 16);
    set_stack(cpu, mem, 8, 0)?;
    if count as i16 <= 0 {
        return leave(cpu, mem, 0xc, 8);
    }
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0x18)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(PLAYERS)?;
    cpu.ecx = cpu.eax.wrapping_add(0x60);
    push(cpu, mem, cpu.esi)?;
    cpu.eax = add(cpu, cpu.eax, 0x70);
    push(cpu, mem, cpu.edi)?;
    set_stack(cpu, mem, 0x14, cpu.ecx)?;
    set_stack(cpu, mem, 0x10, cpu.eax)?;
    loop {
        cpu.edx = stack(cpu, mem, 0x14)?;
        let flag = read16(mem, cpu.edx)?;
        set_low16(&mut cpu.esi, flag);
        sub_flags(cpu, flag.into(), 0xffff, 16);
        if flag != 0xffff && same_side(cpu, mem)? {
            add_influencer(cpu, mem)?;
        }
        cpu.edx = stack(cpu, mem, 0x14)?;
        cpu.ecx = mem.u32(TERRITORIES)?;
        cpu.eax = stack(cpu, mem, 0x18)?;
        cpu.esi = stack(cpu, mem, 0x10)?;
        cpu.edx = add(cpu, cpu.edx, 2);
        set_stack(cpu, mem, 0x14, cpu.edx)?;
        cpu.edx = sext16(territory_count(mem, cpu.ecx)?);
        cpu.eax = inc(cpu, cpu.eax);
        cpu.esi = add(cpu, cpu.esi, 4);
        let more = below(cpu, cpu.eax, cpu.edx);
        set_stack(cpu, mem, 0x18, cpu.eax)?;
        set_stack(cpu, mem, 0x10, cpu.esi)?;
        if !more {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0xc, 8)
}

/// Whether the territory's owner is the player or a live player of its team.
fn same_side(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = stack(cpu, mem, 0x10)?;
    cpu.eax = mem.u32(cpu.eax)?;
    let player = stack(cpu, mem, 0x20)?;
    if is(cpu, cpu.eax, player) {
        return Ok(true);
    }
    if is(cpu, cpu.eax, u32::MAX) {
        return Ok(false);
    }
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x38))?;
    cpu.edx = cpu.eax & 0xffff;
    if !below(cpu, cpu.edx, cpu.ecx) {
        return Ok(false);
    }
    cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x24))?;
    cpu.edi = mem.u32(cpu.ebp.wrapping_add(0x44))?;
    cpu.ecx = imul(cpu, cpu.ecx, cpu.edx);
    cpu.ecx = add(cpu, cpu.ecx, cpu.edi);
    let salt = read16(mem, cpu.ecx)?;
    set_low16(&mut cpu.ecx, salt);
    logic_flags(cpu, sext16(salt));
    if salt == 0 {
        return Ok(false);
    }
    cpu.edx = cpu.eax;
    cpu.ecx = sext16(salt);
    cpu.edx = (cpu.edx as i32 >> 16) as u32;
    if !is(cpu, cpu.ecx, cpu.edx) {
        return Ok(false);
    }
    cpu.edx = stack(cpu, mem, 0x20)?;
    cpu.eax &= 0xffff;
    cpu.edx &= 0xffff;
    cpu.eax = imul(cpu, cpu.eax, UNIT_SIZE);
    cpu.edx = imul(cpu, cpu.edx, UNIT_SIZE);
    cpu.ecx = cpu.edi;
    let theirs = mem.u8(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(0xc0))?;
    set_low8(&mut cpu.eax, theirs);
    let ours = mem.u8(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(0xc0))?;
    sub_flags(cpu, theirs.into(), ours.into(), 8);
    Ok(theirs == ours)
}

/// SI the territory's scenario flag: appends its position and the five
/// influencer values to the list at EBX.
fn add_influencer(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(SCENARIO)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x11c))?;
    for (register, at) in [0x50_22ec, 0x50_225c, 0x50_2258, 0x50_22e8, 0x50_22e4]
        .into_iter()
        .enumerate()
    {
        load_ss(cpu, mem, register, at)?;
    }
    cpu.eax = sext16(cpu.esi as u16);
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.edx))?;
    cpu.edi = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(4))?;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = mem.u32(cpu.ebx)?;
    let room = below(cpu, cpu.edx, 0x80);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    if !room {
        return Ok(());
    }
    cpu.ecx = shl(cpu, cpu.edx, 5);
    cpu.ecx = cpu.ecx.wrapping_add(cpu.ebx).wrapping_add(4);
    cpu.edx = inc(cpu, cpu.edx);
    mem.set_u32(cpu.ebx, cpu.edx)?;
    cpu.edx = cpu.ecx;
    mem.set_u32(cpu.edx, cpu.esi)?;
    mem.set_u32(cpu.edx.wrapping_add(4), cpu.edi)?;
    mem.set_u32(cpu.edx.wrapping_add(8), cpu.eax)?;
    for (offset, register) in [(0xc, 4), (0x10, 3), (0x14, 2), (0x18, 1), (0x1c, 0)] {
        store_ss(cpu, mem, register, cpu.ecx.wrapping_add(offset))?;
    }
    Ok(())
}

fn color_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn default_color(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(0x46_8714)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    mem.set_u32(cpu.ebx, cpu.edx)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
    mem.set_u32(cpu.ebx.wrapping_add(4), cpu.eax)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u32(cpu.ebx.wrapping_add(8), cpu.ecx)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX a player, ECX a territory, EBX receives its owner's colour.
fn territory_color(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let none = is(cpu, cpu.eax, u32::MAX);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    if !none {
        cpu.eax = mem.u32(TERRITORIES)?;
        cpu.edi = mem.u32(
            cpu.eax
                .wrapping_add(cpu.ecx.wrapping_mul(4))
                .wrapping_add(0x70),
        )?;
        if !is(cpu, cpu.edi, u32::MAX) {
            cpu.esi = mem.u32(PLAYERS)?;
            cpu.eax = cpu.edi;
            return mem.call(cpu, PLAYER_DATUM, 0x2bf8f2);
        }
    }
    default_color(cpu, mem)
}

fn color_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2bf8f2 => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax == 0 {
                return default_color(cpu, mem);
            }
            mem.call(cpu, HAS_TEAMS, 0x2bf8fb)
        }
        0x2bf8fb => {
            if !test8(cpu, cpu.eax as u8) {
                cpu.ecx = mem.u32(0x4b_9ed8)?;
                return mem.call(cpu, NEUTRAL_COLOR, 0x2bf92b);
            }
            cpu.edx = mem.u32(cpu.esi.wrapping_add(0x44))?;
            cpu.edi &= 0xffff;
            cpu.edi = imul(cpu, cpu.edi, UNIT_SIZE);
            cpu.eax = sext8(mem.u8(cpu.edi.wrapping_add(cpu.edx).wrapping_add(0xc0))?);
            cpu.esi = cpu.ebx;
            mem.call(cpu, TEAM_COLOR, 0x2bf91d)
        }
        0x2bf91d => color_done(cpu, mem),
        _ => {
            cpu.ecx = mem.u32(cpu.eax)?;
            mem.set_u32(cpu.ebx, cpu.ecx)?;
            cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
            mem.set_u32(cpu.ebx.wrapping_add(4), cpu.edx)?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
            cpu.edi = pop(cpu, mem)?;
            mem.set_u32(cpu.ebx.wrapping_add(8), cpu.eax)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// One stack argument, a local user: its territories' nav points, then its
/// team-mates'.
fn render_nav_points(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0xa8);
    cpu.eax = stack(cpu, mem, 0xac)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebx = u32::MAX;
    logic_flags(cpu, cpu.ebx);
    let none = is(cpu, cpu.eax, u32::MAX);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    set_stack(cpu, mem, 0x10, cpu.ebx)?;
    if !none {
        cpu.ecx = mem.u32(USERS)?;
        cpu.edx = mem.u32(
            cpu.ecx
                .wrapping_add(cpu.eax.wrapping_mul(4))
                .wrapping_add(0xc),
        )?;
        set_stack(cpu, mem, 0x10, cpu.edx)?;
        cpu.ebx = cpu.edx;
    }
    cpu.esi = mem.u32(TERRITORIES)?;
    cpu.edi = 0;
    let count = territory_count(mem, cpu.esi)?;
    sub_flags(cpu, count.into(), 0, 16);
    if count as i16 <= 0 {
        return nav_players(cpu, mem);
    }
    set_stack(cpu, mem, 0x14, 0x70)?;
    cpu.ebp = 0x60;
    nav_territories(cpu, mem)
}

fn nav_territories(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        let flag = read16(mem, cpu.esi.wrapping_add(cpu.ebp))?;
        sub_flags(cpu, flag.into(), 0xffff, 16);
        if flag != 0xffff {
            cpu.eax = stack(cpu, mem, 0x10)?;
            cpu.ebx = cpu.esp.wrapping_add(0x18);
            cpu.ecx = cpu.edi;
            return mem.call(cpu, TERRITORY_COLOR, 0x2bf9ca);
        }
        if !next_nav(cpu, mem)? {
            return nav_players(cpu, mem);
        }
    }
}

fn next_nav(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = stack(cpu, mem, 0x14)?;
    cpu.eax = sext16(territory_count(mem, cpu.esi)?);
    cpu.edi = inc(cpu, cpu.edi);
    cpu.edx = add(cpu, cpu.edx, 4);
    cpu.ebp = add(cpu, cpu.ebp, 2);
    let more = below(cpu, cpu.edi, cpu.eax);
    set_stack(cpu, mem, 0x14, cpu.edx)?;
    Ok(more)
}

/// Fills the nav point for the territory whose colour is at `esp+0x18`.
fn territory_point(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = sext16(read16(mem, cpu.esi.wrapping_add(cpu.ebp))?);
    cpu.ecx = mem.u32(SCENARIO)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x11c))?;
    load_ss(cpu, mem, 0, 0x45_dd30)?;
    cpu.eax = shl(cpu, cpu.eax, 5);
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(4))?;
    cpu.eax = add(cpu, cpu.eax, cpu.edx);
    cpu.edx = mem.u32(cpu.eax)?;
    set_stack(cpu, mem, 0x30, cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.eax = stack(cpu, mem, 0x14)?;
    cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.esi))?;
    store_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x3c))?;
    load_ss(cpu, mem, 0, 0x45_dc68)?;
    cpu.ebx = 0;
    let free = is(cpu, cpu.esi, u32::MAX);
    store_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x40))?;
    cpu.xmm[0] = [0; 16];
    mem.set_u8(cpu.esp.wrapping_add(0x28), 0)?;
    mem.set_u8(cpu.esp.wrapping_add(0x29), 0)?;
    set_stack(cpu, mem, 0x2c, 1)?;
    set_stack(cpu, mem, 0x34, cpu.ecx)?;
    set_stack(cpu, mem, 0x38, cpu.edx)?;
    store_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x44))?;
    set_stack(cpu, mem, 0x48, u32::MAX)?;
    let mut live = false;
    if !free {
        cpu.edx = mem.u32(PLAYERS)?;
        cpu.eax = mem.u32(cpu.edx.wrapping_add(0x38))?;
        cpu.ecx = cpu.esi & 0xffff;
        if below(cpu, cpu.ecx, cpu.eax) {
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x24))?;
            cpu.eax = imul(cpu, cpu.eax, cpu.ecx);
            let data = mem.u32(cpu.edx.wrapping_add(0x44))?;
            cpu.eax = add(cpu, cpu.eax, data);
            let salt = read16(mem, cpu.eax)?;
            set_low16(&mut cpu.eax, salt);
            sub_flags(cpu, salt.into(), 0, 16);
            if salt != 0 {
                cpu.ecx = sext16(salt);
                cpu.esi = (cpu.esi as i32 >> 16) as u32;
                live = is(cpu, cpu.ecx, cpu.esi);
            }
        }
    }
    if !live {
        store_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x3c))?;
    }
    cpu.edx = stack(cpu, mem, 0x20)?;
    cpu.eax = stack(cpu, mem, 0x18)?;
    cpu.ecx = stack(cpu, mem, 0x1c)?;
    load_ss(cpu, mem, 0, 0x45_dbc0)?;
    for offset in [0x7c, 0x88, 0x54, 0x60] {
        set_stack(cpu, mem, offset, cpu.edx)?;
    }
    cpu.edx = cpu.esp.wrapping_add(0x28);
    push(cpu, mem, cpu.edx)?;
    store_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x68))?;
    store_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x6c))?;
    set_stack(cpu, mem, 0x70, 1)?;
    set_stack(cpu, mem, 0x74, 7)?;
    set_stack(cpu, mem, 0x78, cpu.eax)?;
    set_stack(cpu, mem, 0x7c, cpu.ecx)?;
    set_stack(cpu, mem, 0x84, cpu.eax)?;
    set_stack(cpu, mem, 0x88, cpu.ecx)?;
    store_ss(cpu, mem, 0, cpu.esp.wrapping_add(0x90))?;
    set_stack(cpu, mem, 0x94, u32::MAX)?;
    set_stack(cpu, mem, 0x50, cpu.eax)?;
    set_stack(cpu, mem, 0x54, cpu.ecx)?;
    set_stack(cpu, mem, 0x5c, cpu.eax)?;
    set_stack(cpu, mem, 0x60, cpu.ecx)?;
    mem.call(cpu, ADD_NAV_POINT, 0x2bfafc)
}

/// The team-mates of the target.
fn nav_players(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = u32::MAX;
    logic_flags(cpu, cpu.ecx);
    if !is(cpu, cpu.ebx, cpu.ecx) {
        cpu.eax = mem.u32(PLAYERS)?;
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0x44))?;
        cpu.edi = cpu.ebx & 0xffff;
        cpu.edi = imul(cpu, cpu.edi, UNIT_SIZE);
        cpu.edx = mem.u32(cpu.edi.wrapping_add(cpu.esi).wrapping_add(0x2c))?;
        cpu.edi = add(cpu, cpu.edi, cpu.esi);
        if !is(cpu, cpu.edx, cpu.ecx) {
            cpu.esi = cpu.esp.wrapping_add(0x18);
            set_stack(cpu, mem, 0x1c, cpu.eax)?;
            set_stack(cpu, mem, 0x24, cpu.ecx)?;
            set_stack(cpu, mem, 0x20, cpu.ecx)?;
            return mem.call(cpu, NEXT_PLAYER, 0x2bfb68);
        }
    }
    navigated(cpu, mem)
}

fn navigated(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0xa8, 4)
}

fn next_nav_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = cpu.esp.wrapping_add(0x18);
    mem.call(cpu, NEXT_PLAYER, 0x2bfbcf)
}

/// ESI the iterator's player id: project its position.
fn project_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.esi)?;
    cpu.eax = cpu.esp.wrapping_add(0x2c);
    mem.call(cpu, PROJECT_PLAYER, 0x2bfbb8)
}

fn nav_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2bf9ca => territory_point(cpu, mem),
        0x2bfafc => {
            cpu.esi = mem.u32(TERRITORIES)?;
            cpu.ebx = stack(cpu, mem, 0x10)?;
            if next_nav(cpu, mem)? {
                nav_territories(cpu, mem)
            } else {
                nav_players(cpu, mem)
            }
        }
        0x2bfb68 | 0x2bfbcf => {
            if !test8(cpu, cpu.eax as u8) {
                return navigated(cpu, mem);
            }
            cpu.esi = stack(cpu, mem, 0x20)?;
            if is(cpu, cpu.esi, cpu.ebx) {
                return next_nav_player(cpu, mem);
            }
            cpu.ecx = stack(cpu, mem, 0x18)?;
            let theirs = sext8(mem.u8(cpu.ecx.wrapping_add(0xc0))?);
            set_low16(&mut cpu.edx, theirs as u16);
            cpu.ecx = mem.u32(ENGINE)?;
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0xc14))?;
            cpu.ecx = mem.u32(ENGINES.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
            logic_flags(cpu, cpu.ecx);
            let ours = sext8(mem.u8(cpu.edi.wrapping_add(0xc0))?);
            set_low16(&mut cpu.eax, ours as u16);
            if cpu.ecx != 0 {
                cpu.ebp = mem.u32(cpu.ecx)?;
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, cpu.edx)?;
                let target = mem.u32(cpu.ebp.wrapping_add(0x6c))?;
                return mem.call(cpu, target, 0x2bfbaa);
            }
            project_player(cpu, mem)
        }
        0x2bfbaa => {
            if test8(cpu, cpu.eax as u8) {
                return next_nav_player(cpu, mem);
            }
            project_player(cpu, mem)
        }
        0x2bfbb8 => {
            if !test8(cpu, cpu.eax as u8) {
                return next_nav_player(cpu, mem);
            }
            cpu.edx = cpu.esp.wrapping_add(0x28);
            push(cpu, mem, cpu.edx)?;
            mem.call(cpu, ADD_NAV_POINT, 0x2bfbc6)
        }
        _ => next_nav_player(cpu, mem),
    }
}

/// Two stack arguments, the second a weapon: AL whether it may be taken.
fn allow_weapon_pickup(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = stack(cpu, mem, 8)?;
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = (cpu.ecx & 0xffff) * 3;
    saved(cpu, mem, &[cpu.ebx])?;
    cpu.edx = cpu.edx.wrapping_add(cpu.ecx * 4);
    let kind = mem.u8(cpu.edx.wrapping_add(3))?;
    set_low8(&mut cpu.ecx, kind);
    let weapon = (1u32 << (cpu.ecx & 31) & 4) as u8;
    set_low8(&mut cpu.eax, 1);
    if test8(cpu, weapon) {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(8))?;
        cpu.edx = mem.u32(cpu.ecx)?;
        cpu.ecx = mem.u32(TAGS)?;
        cpu.edx = (cpu.edx & 0xffff) << 4;
        cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(8))?;
        let held = read16(mem, cpu.edx.wrapping_add(0x290))?;
        sub_flags(cpu, held.into(), 1, 16);
        if held == 1 {
            set_low8(&mut cpu.eax, 0);
            logic_flags(cpu, 0);
        }
    }
    mem.ret(cpu, 8)
}

/// Five stack arguments: a token pair, its definition, the buffer's size and
/// the buffer. EAX the formatted length, or zero.
fn parse_string_token(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 8)?;
    cpu.ecx = stack(cpu, mem, 4)?;
    cpu.esp = cpu.esp.wrapping_sub(0x204);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, 0x45_ca14)?;
    cpu.esi = 0;
    logic_flags(cpu, 0);
    mem.call(cpu, COMPARE_TOKEN, 0x2c030d)
}

fn token_parsed(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 0x204, 0x14)
}

fn token_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2c030d => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = cpu.esi;
                return token_parsed(cpu, mem);
            }
            cpu.eax = stack(cpu, mem, 0x214)?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax == 0 {
                cpu.eax = cpu.esi;
                return token_parsed(cpu, mem);
            }
            let token = read16(mem, cpu.eax.wrapping_add(0x20))?;
            set_low16(&mut cpu.eax, token);
            sub_flags(cpu, token.into(), 0xffff, 16);
            if token == 0xffff {
                cpu.eax = cpu.esi;
                return token_parsed(cpu, mem);
            }
            cpu.eax = sext16(token);
            sub_flags(cpu, cpu.eax, 7, 32);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = if cpu.eax <= 7 {
                0x1a00_06c5 + cpu.eax
            } else {
                stack(cpu, mem, 8)?
            };
            cpu.edx = mem.u32(SCENARIO)?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0x3a4))?;
            let none = is(cpu, cpu.eax, u32::MAX);
            write16(mem, cpu.esp.wrapping_add(0xc), 0)?;
            if !none {
                cpu.ecx = cpu.esp.wrapping_add(0xc);
                push(cpu, mem, cpu.ecx)?;
                return mem.call(cpu, TAG_STRING, 0x2c03a3);
            }
            format_token(cpu, mem)
        }
        0x2c03a3 => format_token(cpu, mem),
        _ => {
            cpu.esp = add(cpu, cpu.esp, 0xc);
            logic_flags(cpu, cpu.eax);
            cpu.edi = pop(cpu, mem)?;
            if (cpu.eax as i32) < 0 {
                cpu.eax = cpu.esi;
            }
            token_parsed(cpu, mem)
        }
    }
}

fn format_token(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eax = stack(cpu, mem, 0x21c)?;
    cpu.esi = stack(cpu, mem, 0x220)?;
    cpu.edx = cpu.esp.wrapping_add(0xc);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, 0x45_3a2c)?;
    push(cpu, mem, cpu.eax)?;
    cpu.edx = cpu.esi;
    mem.call(cpu, FORMAT_STRING, 0x2c03c3)
}

/// One stack argument, the weapon.
fn register_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 8)?;
    mem.call(cpu, FLAG_COLOR, 0x2c040a)
}

fn weapon_registered(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ECX the engine; two stack arguments, the second the baseline.
fn build_baseline(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = cpu.ecx;
    cpu.eax = 0;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0xc)?;
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = 0x19;
    cpu.edi = cpu.esi;
    stosd(cpu, mem)?;
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.eax);
    cpu.ecx = cpu.esi.wrapping_add(0x24);
    for slot in 0..8 {
        mem.set_u32(cpu.ecx.wrapping_add(4 * slot), cpu.eax)?;
    }
    cpu.eax = mem.u32(cpu.edx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.edx;
    let target = mem.u32(cpu.eax.wrapping_add(0xa4))?;
    mem.call(cpu, target, 0x2c044b)
}

fn baseline_built(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// ECX the engine; stack: the update's mask, a word and its data.
fn build_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = stack(cpu, mem, 0x1c)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = stack(cpu, mem, 0x18)?;
    cpu.eax = mem.u32(cpu.edi)? & 0x1f;
    logic_flags(cpu, cpu.eax);
    set_stack(cpu, mem, 0x10, 0)?;
    if cpu.eax != 0 {
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.ebx = cpu.esp.wrapping_add(0x14);
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx.wrapping_add(0xa8))?;
        return mem.call(cpu, target, 0x2c047b);
    }
    update_territories(cpu, mem)
}

fn update_based(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    update_territories(cpu, mem)
}

fn update_territories(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let mask = mem.u8(cpu.edi)? & 0x20;
    let wanted = test8(cpu, mask);
    cpu.edx = mem.u32(TERRITORIES)?;
    if wanted {
        cpu.edi = 0;
        let count = territory_count(mem, cpu.edx)?;
        sub_flags(cpu, count.into(), 0, 16);
        mem.set_u8(cpu.esp.wrapping_add(0x20), 0)?;
        if count as i16 > 0 {
            cpu.ecx = cpu.esi.wrapping_add(0x24);
            cpu.ebp = cpu.edx.wrapping_add(0x70);
            cpu.ebx = cpu.edx.wrapping_add(0x60);
            loop {
                let flag = read16(mem, cpu.ebx)?;
                sub_flags(cpu, flag.into(), 0xffff, 16);
                if flag != 0xffff {
                    cpu.eax = mem.u32(cpu.ebp)?;
                    if is(cpu, cpu.eax, u32::MAX) {
                        logic_flags(cpu, cpu.eax);
                    } else {
                        cpu.eax &= 0xffff;
                    }
                    let sent = mem.u32(cpu.ecx)?;
                    if !is(cpu, sent, cpu.eax) {
                        mem.set_u32(cpu.ecx, cpu.eax)?;
                        mem.set_u8(cpu.esp.wrapping_add(0x20), 1)?;
                    }
                }
                cpu.eax = sext16(territory_count(mem, cpu.edx)?);
                cpu.edi = inc(cpu, cpu.edi);
                cpu.ebx = cpu.ebx.wrapping_add(2);
                cpu.ebp = cpu.ebp.wrapping_add(4);
                cpu.ecx = cpu.ecx.wrapping_add(4);
                if !below(cpu, cpu.edi, cpu.eax) {
                    break;
                }
            }
        }
        let mut changed = false;
        if count as i16 > 0 {
            let dirty = mem.u8(cpu.esp.wrapping_add(0x20))?;
            set_low8(&mut cpu.eax, dirty);
            changed = test8(cpu, dirty);
        }
        cpu.eax = stack(cpu, mem, 0x10)?;
        cpu.eax = if changed {
            cpu.eax | 0x20
        } else {
            cpu.eax & !0x20
        };
        logic_flags(cpu, cpu.eax);
        set_stack(cpu, mem, 0x10, cpu.eax)?;
    }
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.edx = add(cpu, cpu.edx, 0x96);
    loop {
        cpu.ebp = cpu.eax.wrapping_add(7);
        for k in 0..4 {
            cpu.ecx = cpu.ebp.wrapping_add(k).wrapping_sub(1);
            cpu.edi = 1 << (cpu.ecx & 31);
            cpu.ecx = stack(cpu, mem, 0x18)?;
            let bits = mem.u32(cpu.ecx)?;
            logic_flags(cpu, bits & cpu.edi);
            if bits & cpu.edi == 0 {
                continue;
            }
            let source = cpu.edx.wrapping_add(8 * k);
            let held = cpu.eax.wrapping_add(cpu.esi).wrapping_add(k);
            let owner = mem.u8(source.wrapping_sub(1))?;
            set_low8(&mut cpu.ecx, owner);
            let was = mem.u8(held.wrapping_add(0x44))?;
            sub_flags(cpu, was.into(), owner.into(), 8);
            if was == owner {
                let progress = mem.u8(held.wrapping_add(0x54))?;
                set_low8(&mut cpu.ebx, progress);
                let now = mem.u8(source)?;
                sub_flags(cpu, progress.into(), now.into(), 8);
                if progress == now {
                    continue;
                }
            }
            mem.set_u8(held.wrapping_add(0x44), owner)?;
            let now = mem.u8(source)?;
            set_low8(&mut cpu.ecx, now);
            mem.set_u8(held.wrapping_add(0x54), now)?;
            let update = stack(cpu, mem, 0x10)? | cpu.edi;
            logic_flags(cpu, update);
            set_stack(cpu, mem, 0x10, update)?;
        }
        cpu.eax = add(cpu, cpu.eax, 4);
        cpu.edx = add(cpu, cpu.edx, 0x20);
        if !below(cpu, cpu.eax, 0x10) {
            break;
        }
    }
    cpu.edx = stack(cpu, mem, 0x10)?;
    cpu.eax = stack(cpu, mem, 0x18)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.set_u32(cpu.eax, cpu.edx)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// ECX the engine; stack: the mask, a word and the data.
fn apply_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.esp = cpu.esp.wrapping_sub(0xc);
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = stack(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = stack(cpu, mem, 0x20)?;
    cpu.eax = cpu.ebx & 0x1f;
    logic_flags(cpu, cpu.eax);
    push(cpu, mem, cpu.esi)?;
    mem.set_u8(cpu.esp.wrapping_add(0xf), 1)?;
    if cpu.eax != 0 {
        cpu.edx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.eax)?;
        let target = mem.u32(cpu.edx.wrapping_add(0xac))?;
        return mem.call(cpu, target, 0x2c0614);
    }
    apply_territories(cpu, mem)
}

fn apply_territories(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let wanted = cpu.ebx as u8 & 0x20;
    let wanted = test8(cpu, wanted);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(TERRITORIES)?;
    if wanted {
        cpu.ebx = 0;
        let count = territory_count(mem, cpu.edi)?;
        sub_flags(cpu, count.into(), 0, 16);
        if count as i16 > 0 {
            cpu.esi = mem.u32(PLAYERS)?;
            cpu.eax = cpu.edi.wrapping_add(0x70);
            cpu.ecx = cpu.edi.wrapping_add(0x60);
            set_stack(cpu, mem, 0x18, cpu.eax)?;
            cpu.ebp = add(cpu, cpu.ebp, 0x24);
            set_stack(cpu, mem, 0x14, cpu.ecx)?;
            return apply_from(cpu, mem);
        }
        cpu.ebx = stack(cpu, mem, 0x20)?;
    }
    apply_colors(cpu, mem)
}

fn apply_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loop {
        cpu.edx = stack(cpu, mem, 0x14)?;
        let flag = read16(mem, cpu.edx)?;
        sub_flags(cpu, flag.into(), 0xffff, 16);
        if flag != 0xffff {
            owner_datum(cpu, mem)?;
            cpu.ecx = stack(cpu, mem, 0x18)?;
            mem.set_u32(cpu.ecx, cpu.eax)?;
            return mem.call(cpu, MULTIPLAYER_WEAPON, 0x2c06aa);
        }
        if !next_applied(cpu, mem)? {
            return applied_territories(cpu, mem);
        }
    }
}

/// Turns the player index at `[ebp]` into its datum, or -1.
fn owner_datum(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = mem.u32(cpu.ebp)?;
    cpu.edx = 0;
    logic_flags(cpu, 0);
    if !is(cpu, cpu.ecx, u32::MAX) {
        logic_flags(cpu, cpu.ecx);
        if cpu.ecx as i32 >= 0 {
            let size = mem.u32(cpu.esi.wrapping_add(0x38))?;
            if below(cpu, cpu.ecx, size) {
                cpu.eax = mem.u32(cpu.esi.wrapping_add(0x24))?;
                cpu.eax = imul(cpu, cpu.eax, cpu.ecx);
                let data = mem.u32(cpu.esi.wrapping_add(0x44))?;
                cpu.eax = add(cpu, cpu.eax, data);
                let salt = read16(mem, cpu.eax)?;
                sub_flags(cpu, salt.into(), cpu.edx, 16);
                if salt != cpu.edx as u16 {
                    cpu.edx = cpu.eax;
                }
            }
        }
    }
    cpu.eax = u32::MAX;
    logic_flags(cpu, cpu.edx);
    if cpu.edx != 0 && !is(cpu, cpu.ecx, u32::MAX) {
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x24))?;
        cpu.edx = mem.u32(cpu.esi.wrapping_add(0x44))?;
        cpu.eax = imul(cpu, cpu.eax, cpu.ecx);
        cpu.eax = sext16(read16(mem, cpu.eax.wrapping_add(cpu.edx))?);
        cpu.eax = shl(cpu, cpu.eax, 16);
        cpu.eax |= cpu.ecx;
        logic_flags(cpu, cpu.eax);
    }
    Ok(())
}

fn next_applied(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.eax = stack(cpu, mem, 0x14)?;
    cpu.ecx = stack(cpu, mem, 0x18)?;
    cpu.edx = sext16(territory_count(mem, cpu.edi)?);
    cpu.ebx = inc(cpu, cpu.ebx);
    cpu.eax = add(cpu, cpu.eax, 2);
    cpu.ecx = add(cpu, cpu.ecx, 4);
    cpu.ebp = add(cpu, cpu.ebp, 4);
    let more = below(cpu, cpu.ebx, cpu.edx);
    set_stack(cpu, mem, 0x14, cpu.eax)?;
    set_stack(cpu, mem, 0x18, cpu.ecx)?;
    Ok(more)
}

fn applied_territories(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ebp = stack(cpu, mem, 0x28)?;
    cpu.ebx = stack(cpu, mem, 0x20)?;
    apply_colors(cpu, mem)
}

fn apply_colors(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.edx = cpu.edi.wrapping_add(0x96);
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.edi = pop(cpu, mem)?;
    loop {
        cpu.ecx = cpu.eax.wrapping_add(6);
        cpu.esi = 1 << (cpu.ecx & 31);
        logic_flags(cpu, cpu.ebx & cpu.esi);
        if cpu.ebx & cpu.esi != 0 {
            let from = cpu.eax.wrapping_add(cpu.ebp);
            let owner = mem.u8(from.wrapping_add(0x44))?;
            set_low8(&mut cpu.ecx, owner);
            mem.set_u8(cpu.edx.wrapping_sub(1), owner)?;
            let progress = mem.u8(from.wrapping_add(0x54))?;
            set_low8(&mut cpu.ecx, progress);
            mem.set_u8(cpu.edx, progress)?;
        }
        cpu.eax = inc(cpu, cpu.eax);
        cpu.edx = cpu.edx.wrapping_add(8);
        if !below(cpu, cpu.eax, 0x10) {
            break;
        }
    }
    let ok = mem.u8(cpu.esp.wrapping_add(0xf))?;
    set_low8(&mut cpu.eax, ok);
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0xc, 0xc)
}

fn apply_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2c0614 => {
            let ok = test8(cpu, cpu.eax as u8);
            mem.set_u8(cpu.esp.wrapping_add(0xf), ok.into())?;
            return apply_territories(cpu, mem);
        }
        0x2c06aa => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.eax = mem.u32(cpu.eax)?;
                if !is(cpu, cpu.eax, u32::MAX) {
                    cpu.edi = cpu.eax;
                    return mem.call(cpu, FLAG_COLOR, 0x2c06bc);
                }
            }
        }
        _ => cpu.edi = mem.u32(TERRITORIES)?,
    }
    if next_applied(cpu, mem)? {
        apply_from(cpu, mem)
    } else {
        applied_territories(cpu, mem)
    }
}

/// EDI a flag weapon: colours it for its territory's owner.
fn update_flag_color(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.eax = (cpu.edi & 0xffff) * 3;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4).wrapping_add(8))?;
    cpu.eax = sext16(read16(mem, cpu.eax.wrapping_add(0x17e))?);
    cpu.esp = cpu.esp.wrapping_sub(0x30);
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 >= 0 {
        cpu.ecx = mem.u32(TERRITORIES)?;
        cpu.edx = sext16(territory_count(mem, cpu.ecx)?);
        if below(cpu, cpu.eax, cpu.edx) {
            cpu.eax = mem.u32(
                cpu.ecx
                    .wrapping_add(cpu.eax.wrapping_mul(4))
                    .wrapping_add(0x70),
            )?;
            if !is(cpu, cpu.eax, u32::MAX) {
                push(cpu, mem, cpu.esi)?;
                cpu.esi = mem.u32(PLAYERS)?;
                return mem.call(cpu, PLAYER_DATUM, 0x2c0bbb);
            }
        }
    }
    leave(cpu, mem, 0x30, 0)
}

fn flag_color_resume(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x2c0bbb => {
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                let team = sext8(mem.u8(cpu.eax.wrapping_add(0xc0))?);
                set_low16(&mut cpu.ecx, team as u16);
                cpu.eax = add(cpu, cpu.eax, 0x84);
                cpu.esi = cpu.esp.wrapping_add(4);
                return mem.call(cpu, CHANGE_COLORS, 0x2c0bd5);
            }
        }
        0x2c0bd5 => {
            cpu.eax = cpu.esi;
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, 0xf)?;
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, SET_OBJECT_COLOR, 0x2c0be0);
        }
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 0x30, 0)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    BODIES.iter().map(|b| b.entry)
}

/// The callees outside this group that the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        READ_STREAM,
        RECORD_ACTION,
        BUILD_INFLUENCER,
        ADD_INFLUENCER,
        QUEUE_ENTITY,
        MULTIPLAYER_WEAPON,
        UNREGISTER_OBJECTIVE,
        DELETE_OBJECT,
        PLAYER_DATUM,
        HAS_TEAMS,
        NEUTRAL_COLOR,
        TEAM_COLOR,
        ADD_NAV_POINT,
        PROJECT_PLAYER,
        NEXT_PLAYER,
        COMPARE_TOKEN,
        TAG_STRING,
        FORMAT_STRING,
        CHANGE_COLORS,
        SET_OBJECT_COLOR,
        SAVE_PROFILE,
        FLUSH_PROFILE,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let body = BODIES
            .iter()
            .find(|b| b.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown gameplay state body at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && body
                    .resume
                    .is_none_or(|(sites, _)| sites.iter().all(|&pc| !dispatch.resume_claimed(pc))),
            "duplicate gameplay state body or resume at {entry:#x}"
        );
        ensure!(
            hash(x.bytes_at(entry, body.len as usize)?) == body.hash,
            "unexpected gameplay state body at {entry:#x}"
        );
        let run = body.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| run(cpu, &mut ctx.memory()));
        if let Some((sites, resume)) = body.resume {
            dispatch.implement_resumes(entry, sites, move |cpu, ctx, pc| {
                resume(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
