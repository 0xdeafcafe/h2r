//! The world's action events as native Rust: each gathers what happened on
//! its guest stack frame and hands it to the action queue. Registers, flags,
//! the stack and memory are left as the original leaves them; the queue,
//! object and prediction callees stay lifted.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:simulation-actions";
pub(crate) const NAME: &str = "Simulation actions";

/// The object header table: 12-byte entries from the pointer at `+0x44`.
const OBJECTS: u32 = 0x4e_0300;
const TAGS: u32 = 0x4e_3b44;
/// The game's options; the signed byte at `+0xc` is its simulation mode.
const GAME: u32 = 0x4e_6948;
const ENGINE_GLOBALS: u32 = 0x4e_9ae8;
const ENGINES: u32 = 0x55_e4d0;
const POOL_ROOT: u32 = 0x4c_f77c;
const SURFACE_ENTITIES: u32 = 0x4e_ca60;

// What the callees are.
const PREDICTED: u32 = 0x0a_76b0;
const QUEUE: u32 = 0x0b_5a70;
const QUEUE_PICKUP: u32 = 0x0b_5ba0;
const CREATE_ENTITY: u32 = 0x0b_57d0;
const UPDATE_ENTITY: u32 = 0x0b_58c0;
const LINK_ENTITY: u32 = 0x08_a400;

/// Each retained callee with the bytes of arguments it pops.
const CALLEES: [(u32, u32); 18] = [
    (0x06_a690, 4),
    (LINK_ENTITY, 0),
    (0x0a_5930, 0),
    (PREDICTED, 4),
    (CREATE_ENTITY, 8),
    (0x0b_5830, 0xc),
    (UPDATE_ENTITY, 8),
    (0x0b_5920, 0),
    (0x0b_5990, 0),
    (QUEUE, 0x18),
    (QUEUE_PICKUP, 0x18),
    (0x0b_9dd0, 0),
    (0x0b_9fc0, 0),
    (0x0b_b780, 4),
    (0x0c_bf60, 8),
    (0x10_1280, 0),
    (0x10_8e80, 0),
    (0x18_4400, 0),
];

type Step = Result<TransferAbi, GuestFault>;
/// One body, entered at its entry or at one of its resumes.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x0a_7640, 39, 0xdd2d_c73f_a79a_5df7, query_placement, &[0x0a_765d]),
    site(0x0a_7700, 189, 0xdd8c_349b_64b9_0711, query_predictive_control, &[]),
    site(0x0a_77c0, 78, 0x26c6_81df_8de4_9ac1, engine_globals_create, &[0x0a_77de, 0x0a_77eb]),
    site(0x0a_7810, 44, 0x3a72_6f66_a13a_38a8, engine_globals_update, &[0x0a_7839]),
    site(0x0a_7840, 48, 0x92b6_ad8d_9827_b12b, engine_player_update, &[]),
    site(0x0a_7870, 249, 0xfcfe_9650_4a11_11d3, object_create, &[
        0x0a_78c5, 0x0a_78dd, 0x0a_78fd, 0x0a_7906, 0x0a_7924, 0x0a_794e, 0x0a_7957,
    ]),
    site(0x0a_7970, 178, 0x099b_21a7_ea35_d72a, build_entity_types, &[0x0a_79ad, 0x0a_79e2, 0x0a_7a13]),
    site(0x0a_7a30, 46, 0x3dc0_0085_a796_c0ec, object_update, &[0x0a_7a5b]),
    site(0x0a_7a60, 80, 0x1a02_8406_3720_78bd, object_delete, &[0x0a_7a8b, 0x0a_7a9c]),
    site(0x0a_7b30, 129, 0x0166_e31f_cdb8_5a9f, actor_create, &[
        0x0a_7b78, 0x0a_7b86, 0x0a_7b8c, 0x0a_7bb0,
    ]),
    // GAME_EVENT_SEND and its 0xa7ccc continuation belong to sim_seats.
    site(0x0a_8040, 168, 0x1ccc_a540_ba3a_edc1, weapon_effect, &[0x0a_808f, 0x0a_80e2]),
    site(0x0a_8360, 119, 0x7f2d_fb11_634d_da0a, damage_section_response, &[0x0a_8387, 0x0a_83d1]),
    site(0x0a_83e0, 244, 0xb392_ada7_3ea0_1346, projectile_attached, &[0x0a_84cb]),
    site(0x0a_84e0, 214, 0xc787_418e_3ad6_587f, projectile_detonate, &[
        0x0a_8555, 0x0a_8564, 0x0a_85af,
    ]),
    site(0x0a_85c0, 477, 0xb46d_e8e6_3df1_418d, projectile_impact, &[0x0a_86f9, 0x0a_8794]),
    site(0x0a_87a0, 248, 0x28f5_d6c4_7fd4_5b37, breakable_surface_damage, &[0x0a_888f]),
    site(0x0a_88a0, 173, 0x40ec_e6c1_f188_d914, pickup_ammo, &[0x0a_8947]),
    site(0x0a_8950, 105, 0xa093_6601_df3a_7091, pickup_equipment, &[0x0a_89b5]),
    site(0x0a_89c0, 105, 0xe736_2d93_3b89_24e6, pickup_powerup, &[0x0a_8a25]),
    site(0x0a_8a30, 103, 0x2f5b_0a2f_4106_2697, pickup_weapon, &[0x0a_8a93]),
    site(0x0a_8aa0, 102, 0x998e_b5ce_8f2a_62b8, teleporter_blocked, &[0x0a_8b02]),
    site(0x0a_8b10, 125, 0x0cc4_a9ae_1cd7_3af2, unit_exit_vehicle, &[0x0a_8b89]),
    site(0x0a_8b90, 125, 0x1292_0013_6d00_0bab, unit_board_vehicle, &[0x0a_8c09]),
    site(0x0a_8c10, 221, 0x21af_f26c_4fbc_f917, unit_grenade_initiate, &[0x0a_8cb5, 0x0a_8ce7]),
    site(0x0a_8cf0, 216, 0xd95b_ecd3_c154_05c7, unit_melee_initiate, &[0x0a_8d85, 0x0a_8dc0]),
    site(0x0a_8dd0, 182, 0xafb5_b66f_9204_e0ed, unit_reload, &[0x0a_8e60, 0x0a_8e82]),
    site(0x0a_8e90, 78, 0x9e26_96f8_f237_2c17, surface_group_create, &[0x0a_8eb1, 0x0a_8ecc]),
    site(0x0a_8ee0, 43, 0x2574_a8a9_8a7f_13b6, surface_update, &[0x0a_8efd, 0x0a_8f0a]),
    site(0x0a_8f10, 112, 0x1507_a1e6_601f_7475, request_pickup_weapon, &[0x0a_8f21, 0x0a_8f79]),
    site(0x0a_8f80, 162, 0x2841_182c_6806_485b, request_put_away_weapon, &[0x0a_8f93, 0x0a_901a]),
    site(0x0a_9030, 162, 0xf916_b40c_b537_b44c, request_drop_weapon, &[0x0a_9043, 0x0a_90ca]),
    site(0x0a_90e0, 61, 0xf4ae_6a7b_0a2b_c7b4, request_flip_vehicle, &[0x0a_90eb, 0x0a_9117]),
    site(0x0a_9180, 61, 0xb03c_f968_90e0_e1da, request_touch_device, &[0x0a_918b, 0x0a_91b7]),
    site(0x0a_91c0, 147, 0x85a3_b82b_05cd_31e3, request_grenade_release, &[0x0a_91d3, 0x0a_924c]),
    site(0x0a_9260, 209, 0x6b94_ed01_b7de_05fd, request_melee_damage, &[0x0a_926e, 0x0a_932b]),
    site(0x0a_9340, 73, 0x33aa_e5b2_17eb_ca27, request_enter_vehicle, &[0x0a_934b, 0x0a_9383]),
    site(0x0a_9390, 97, 0x48f3_a9cb_d34c_e923, request_exit_vehicle, &[0x0a_93b3, 0x0a_93ec]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The direct callees the lift must keep. The engine's virtual method takes
/// its target from guest memory, and the two calls among these bodies reach
/// their own overrides.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown simulation action at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate simulation action or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected simulation action at {entry:#x}"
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

// Instructions.

fn logic(cpu: &mut CpuAbi, v: u32) -> u32 {
    logic_flags(cpu, v);
    v
}

/// The flags of an 8-bit `test`, `and` or `xor` result.
fn logic8(cpu: &mut CpuAbi, v: u8) {
    logic_flags(cpu, v as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `inc` and `dec` leave CF as it was.
fn keeping_carry(cpu: &mut CpuAbi, op: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (cpu.eflags & 1, cpu.eflags_defined & 1);
    op(cpu);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| add_flags(c, a, 1));
    a.wrapping_add(1)
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    keeping_carry(cpu, |c| sub_flags(c, a, 1, 32));
    a.wrapping_sub(1)
}

/// The flags of a shift by a nonzero `count`: OF is defined only for one, AF
/// never.
fn shifted(cpu: &mut CpuAbi, result: u32, count: u32, carry: u32, overflow: u32) -> u32 {
    logic_flags(cpu, result);
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= overflow << 11;
    } else {
        cpu.eflags_defined &= !(1 << 11);
    }
    result
}

fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let (result, carry) = (a << count, (a >> (32 - count)) & 1);
    shifted(cpu, result, count, carry, (result >> 31) ^ carry)
}

fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    shifted(cpu, a >> count, count, (a >> (count - 1)) & 1, a >> 31)
}

fn set_low(register: &mut u32, byte: u8) {
    *register = *register & !0xff | u32::from(byte);
}

fn set_low_word(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

fn word(mem: &Guest, addr: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(addr)?))
}

/// `esp + offset`.
fn at(cpu: &CpuAbi, offset: u32) -> u32 {
    cpu.esp.wrapping_add(offset)
}

/// `mov r32, [esp + offset]`.
fn get(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(at(cpu, offset))
}

/// `mov [esp + offset], r32`.
fn put(cpu: &CpuAbi, mem: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u32(at(cpu, offset), value)
}

/// `mov [esp + offset], r16`.
fn put16(cpu: &CpuAbi, mem: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.write(at(cpu, offset), (value as u16).to_le_bytes())
}

/// `mov [esp + offset], r8`.
fn put8(cpu: &CpuAbi, mem: &mut Guest, offset: u32, value: u32) -> Result<(), GuestFault> {
    mem.set_u8(at(cpu, offset), value as u8)
}

/// `add esp, bytes`.
fn release(cpu: &mut CpuAbi, bytes: u32) {
    cpu.esp = add(cpu, cpu.esp, bytes);
}

/// `sub esp, bytes`.
fn reserve(cpu: &mut CpuAbi, bytes: u32) {
    cpu.esp = sub(cpu, cpu.esp, bytes);
}

/// `add esp, frame; ret bytes`.
fn leave(cpu: &mut CpuAbi, mem: &Guest, frame: u32, bytes: u32) -> Step {
    release(cpu, frame);
    mem.ret(cpu, bytes)
}

/// STOSD and CMPSD advance only after a completed element.
fn dword_step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    }
}

fn fill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = dword_step(cpu);
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `repe cmpsd`, answering whether ZF is left set.
fn equal_words(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let step = dword_step(cpu);
    while cpu.ecx != 0 {
        let (a, b) = (mem.u32(cpu.esi)?, mem.u32(cpu.edi)?);
        cmp(cpu, a, b);
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
        if a != b {
            return Ok(false);
        }
    }
    Ok(cpu.eflags & 0x40 != 0)
}

/// `movss xmm0, [esp + offset]`.
fn load(cpu: &mut CpuAbi, mem: &Guest, offset: u32) -> Result<(), GuestFault> {
    cpu.xmm[0] = u128::from(get(cpu, mem, offset)?).to_le_bytes();
    Ok(())
}

/// `movss [esp + offset], xmm0`.
fn store(cpu: &CpuAbi, mem: &mut Guest, offset: u32) -> Result<(), GuestFault> {
    let x = cpu.xmm[0];
    mem.write(at(cpu, offset), [x[0], x[1], x[2], x[3]])
}

// What the bodies share.

fn mode(mem: &Guest) -> Result<u32, GuestFault> {
    let options = mem.u32(GAME)?;
    Ok(mem.u8(options.wrapping_add(0xc))? as i8 as u32)
}

/// `cmp r, 4; jl; cmp r, 5; jg`: whether the game is in a networked mode.
fn networked(cpu: &mut CpuAbi, mode: u32) -> bool {
    cmp(cpu, mode, 4);
    if (mode as i32) < 4 {
        return false;
    }
    cmp(cpu, mode, 5);
    mode as i32 <= 5
}

/// The world's test for the authority, with the mode in EAX or ECX: mode 4
/// leaves at the second `sub`.
fn authority(cpu: &mut CpuAbi, register: impl Fn(&mut CpuAbi) -> &mut u32) -> bool {
    let value = *register(cpu);
    if !networked(cpu, value) {
        return false;
    }
    for _ in 0..2 {
        let value = *register(cpu);
        let value = sub(cpu, value, 2);
        *register(cpu) = value;
        if value == 0 {
            return false;
        }
    }
    true
}

/// `movsx eax, byte [mode]; sub esp, frame`, then [`authority`].
fn authority_frame(cpu: &mut CpuAbi, mem: &Guest, frame: u32) -> Result<bool, GuestFault> {
    cpu.eax = mode(mem)?;
    reserve(cpu, frame);
    Ok(authority(cpu, |c| &mut c.eax))
}

/// Whether the mode in EAX is networked and not 4.
fn simulating(cpu: &mut CpuAbi) -> bool {
    if !networked(cpu, cpu.eax) {
        return false;
    }
    cmp(cpu, cpu.eax, 4);
    cpu.eax != 4
}

/// `[headers + (handle & 0xffff) * 12 + 8]`, the registers left to the
/// caller.
fn object(mem: &Guest, headers: u32, index: u32) -> Result<u32, GuestFault> {
    mem.u32(headers.wrapping_add(index * 12 + 8))
}

/// `and r, 0xffff`.
fn index_of(cpu: &mut CpuAbi, handle: u32) -> u32 {
    logic(cpu, handle & 0xffff)
}

/// `or eax, -1; call queue`.
fn queue_unowned(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.eax = logic(cpu, u32::MAX);
    mem.call(cpu, QUEUE, resume)
}

// Queries.

fn query_placement(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_7640 {
        cpu.eax = mem.u32(cpu.eax)?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax == u32::MAX {
            set_low(&mut cpu.eax, 0);
            logic8(cpu, 0);
            return mem.ret(cpu, 0);
        }
        cpu.ecx = mem.u32(GAME)?;
        let mode = mem.u8(cpu.ecx.wrapping_add(0xc))?;
        sub_flags(cpu, mode.into(), 4, 8);
        if mode != 4 {
            set_low(&mut cpu.eax, 1);
            return mem.ret(cpu, 0);
        }
        set_low(&mut cpu.edx, 1);
        return mem.call(cpu, 0x0b_5990, 0x0a_765d);
    }
    cmp(cpu, cpu.eax, u32::MAX);
    let none = u8::from(cpu.eax == u32::MAX);
    set_low(&mut cpu.eax, none);
    mem.ret(cpu, 0)
}

/// Which player, if any, predicts the unit in ECX for the control kind.
fn query_predictive_control(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mode(mem)?;
    cpu.eax = logic(cpu, u32::MAX);
    cmp(cpu, cpu.edx, 4);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = get(cpu, mem, 0xc)?;
    if cpu.edx as i32 >= 4 {
        cmp(cpu, cpu.edx, 5);
        if cpu.edx as i32 <= 5 {
            predicting_player(cpu, mem)?;
        }
    }
    logic(cpu, cpu.ebp);
    if cpu.ebp != 0 {
        mem.set_u32(cpu.ebp, cpu.eax)?;
    }
    cpu.ecx = logic(cpu, 0);
    cmp(cpu, cpu.eax, u32::MAX);
    set_low(&mut cpu.ecx, u8::from(cpu.eax != u32::MAX));
    set_low(&mut cpu.eax, cpu.ecx as u8);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn predicting_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = index_of(cpu, cpu.ecx);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    cpu.esi = mem.u32(cpu.edi.wrapping_add(cpu.ecx.wrapping_mul(4) + 8))?;
    let kind = mem.u8(cpu.esi.wrapping_add(0xaa))?;
    set_low(&mut cpu.ecx, kind);
    cpu.edx = shl(cpu, 1, kind.into());
    logic8(cpu, cpu.edx as u8 & 3);
    if cpu.edx & 3 != 0 {
        cpu.ecx = get(cpu, mem, 0x10)?;
        cpu.ecx = sub(cpu, cpu.ecx, 0);
        let control = cpu.ecx;
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x13c))?;
        let other = if control == 0 {
            Some(0x248)
        } else {
            cpu.ecx = dec(cpu, control);
            (cpu.ecx == 0).then_some(0x24c)
        };
        if let Some(other) = other {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                cpu.ecx = mem.u32(cpu.esi.wrapping_add(other))?;
                cmp(cpu, cpu.ecx, cpu.eax);
                if cpu.ecx != cpu.eax {
                    cpu.ecx = index_of(cpu, cpu.ecx);
                    let index = cpu.ecx;
                    if other == 0x24c {
                        cpu.eax = index.wrapping_mul(3);
                        cpu.ecx = object(mem, cpu.edi, index)?;
                        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x13c))?;
                    } else {
                        cpu.edx = index.wrapping_mul(3);
                        cpu.eax = object(mem, cpu.edi, index)?;
                        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x13c))?;
                    }
                }
            }
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    Ok(())
}

// The game engine.

/// Loads the running engine's slot: the index in ECX, the engine where
/// `register` picks.
fn engine_slot(
    cpu: &mut CpuAbi,
    mem: &Guest,
    register: impl FnOnce(&mut CpuAbi) -> &mut u32,
) -> Result<u32, GuestFault> {
    cpu.eax = mem.u32(ENGINE_GLOBALS)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xc14))?;
    let engine = mem.u32(ENGINES.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
    *register(cpu) = engine;
    logic(cpu, engine);
    Ok(engine)
}

fn engine_globals_create(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_77c0 => {
            if engine_slot(cpu, mem, |c| &mut c.ecx)? != 0 {
                cpu.edx = mem.u32(cpu.ecx)?;
                let method = mem.u32(cpu.edx.wrapping_add(0x9c))?;
                return mem.call(cpu, method, 0x0a_77de);
            }
        }
        0x0a_77de => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                push(cpu, mem, u32::MAX)?;
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, CREATE_ENTITY, 0x0a_77eb);
            }
        }
        _ => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.ecx = mem.u32(POOL_ROOT)?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(4))?;
                cpu.edx = mem.u32(ENGINE_GLOBALS)?;
                cpu.ecx = add(cpu, cpu.ecx, 0x2098);
                mem.set_u32(cpu.edx.wrapping_add(0x24), cpu.eax)?;
                return Ok(TransferAbi::jump(LINK_ENTITY));
            }
        }
    }
    mem.ret(cpu, 0)
}

fn engine_globals_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_7810 && engine_slot(cpu, mem, |c| &mut c.edx)? != 0 {
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x24))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.edx = get(cpu, mem, 4)?;
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, UPDATE_ENTITY, 0x0a_7839);
        }
    }
    mem.ret(cpu, 4)
}

fn engine_player_update(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if engine_slot(cpu, mem, |c| &mut c.edx)? != 0 {
        cpu.edx = word(mem, at(cpu, 4))? as i16 as u32;
        cpu.eax = mem.u32(
            cpu.eax
                .wrapping_add(cpu.edx.wrapping_mul(4))
                .wrapping_add(0x2c),
        )?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            put(cpu, mem, 4, cpu.eax)?;
            return Ok(TransferAbi::jump(UPDATE_ENTITY));
        }
    }
    mem.ret(cpu, 8)
}

// Objects.

/// Creates the entities of an object and its children.
fn object_create(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_7870 => {
            if !authority_frame(cpu, mem, 0x34)? {
                return leave(cpu, mem, 0x34, 4);
            }
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = at(cpu, 0xc);
            push(cpu, mem, cpu.ecx)?;
            cpu.ecx = get(cpu, mem, 0x44)?;
            cpu.edx = at(cpu, 0x20);
            push(cpu, mem, cpu.edx)?;
            cpu.eax = at(cpu, 0x10);
            push(cpu, mem, cpu.eax)?;
            push(cpu, mem, 4)?;
            push(cpu, mem, 1)?;
            cpu.esi = logic(cpu, 0);
            push(cpu, mem, cpu.ecx)?;
            put(cpu, mem, 0x20, cpu.esi)?;
            return mem.call(cpu, 0x0a_7970, 0x0a_78c5);
        }
        0x0a_78c5 => {
            cpu.eax = get(cpu, mem, 8)?;
            cmp(cpu, cpu.eax, 1);
            if cpu.eax == 1 {
                cpu.edx = get(cpu, mem, 0xc)?;
                cpu.eax = get(cpu, mem, 0x1c)?;
                push(cpu, mem, cpu.edx)?;
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, CREATE_ENTITY, 0x0a_78dd);
            }
            if cpu.eax as i32 > 1 {
                cpu.edx = at(cpu, 0xc);
                push(cpu, mem, cpu.edx)?;
                cpu.ecx = at(cpu, 0x20);
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, cpu.eax)?;
                cpu.eax = at(cpu, 0x38);
                return mem.call(cpu, 0x0b_5830, 0x0a_7924);
            }
        }
        0x0a_78dd => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi != u32::MAX {
                cpu.ecx = mem.u32(POOL_ROOT)?;
                cpu.esi = mem.u32(cpu.ecx.wrapping_add(4))?;
                cpu.eax = get(cpu, mem, 0xc)?;
                push(cpu, mem, cpu.edi)?;
                cpu.esi = add(cpu, cpu.esi, 0x2098);
                return mem.call(cpu, 0x0b_b780, 0x0a_78fd);
            }
        }
        0x0a_78fd => {
            cpu.eax = cpu.edi;
            cpu.ecx = cpu.esi;
            return mem.call(cpu, LINK_ENTITY, 0x0a_7906);
        }
        0x0a_7906 => {}
        0x0a_7924 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.edx = mem.u32(POOL_ROOT)?;
                cpu.eax = get(cpu, mem, 8)?;
                push(cpu, mem, cpu.ebx)?;
                cpu.ebx = mem.u32(cpu.edx.wrapping_add(4))?;
                cpu.ebx = add(cpu, cpu.ebx, 0x2098);
                cmp(cpu, cpu.eax, cpu.esi);
                if cpu.eax as i32 > cpu.esi as i32 {
                    return link_next(cpu, mem);
                }
                cpu.ebx = pop(cpu, mem)?;
            }
        }
        0x0a_794e => {
            cpu.eax = cpu.edi;
            cpu.ecx = cpu.ebx;
            return mem.call(cpu, LINK_ENTITY, 0x0a_7957);
        }
        _ => {
            cpu.eax = get(cpu, mem, 0xc)?;
            cpu.esi = inc(cpu, cpu.esi);
            cmp(cpu, cpu.esi, cpu.eax);
            if (cpu.esi as i32) < cpu.eax as i32 {
                return link_next(cpu, mem);
            }
            cpu.ebx = pop(cpu, mem)?;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 0x34, 4)
}

/// The head of the loop over the created entities.
fn link_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let step = cpu.esi.wrapping_mul(4);
    cpu.edi = get(cpu, mem, step.wrapping_add(0x30))?;
    cpu.eax = get(cpu, mem, step.wrapping_add(0x10))?;
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, 0x0b_b780, 0x0a_794e)
}

/// Collects the entity types of an object and, through itself, its children
/// marked as their own entities.
fn build_entity_types(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_7970 => {
            cpu.eax = get(cpu, mem, 4)?;
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = index_of(cpu, cpu.eax);
            cpu.eax = cpu.eax.wrapping_mul(3);
            let header = cpu.edx.wrapping_add(cpu.eax.wrapping_mul(4));
            let flags = mem.u8(header.wrapping_add(2))?;
            set_low(&mut cpu.ecx, flags);
            logic8(cpu, flags & 0x10);
            cpu.eax = header;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.eax.wrapping_add(8))?;
            if flags & 0x10 == 0 {
                let entity = mem.u32(cpu.edi.wrapping_add(0xd4))?;
                cmp(cpu, entity, u32::MAX);
                if entity == u32::MAX {
                    let kind = mem.u8(at(cpu, 0xc))?;
                    set_low(&mut cpu.edx, kind);
                    cpu.eax = mem.u32(cpu.edi)?;
                    return mem.call(cpu, 0x0b_5990, 0x0a_79ad);
                }
            }
            cpu.edi = pop(cpu, mem)?;
            mem.ret(cpu, 0x18)
        }
        0x0a_79ad => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.edx = get(cpu, mem, 0x10)?;
                push(cpu, mem, cpu.esi)?;
                cpu.esi = get(cpu, mem, 0x18)?;
                cpu.ecx = mem.u32(cpu.esi)?;
                cmp(cpu, cpu.ecx, cpu.edx);
                if (cpu.ecx as i32) < cpu.edx as i32 {
                    push(cpu, mem, cpu.ebx)?;
                    cpu.ebx = get(cpu, mem, 0x20)?;
                    mem.set_u32(cpu.ebx.wrapping_add(cpu.ecx.wrapping_mul(4)), cpu.eax)?;
                    cpu.eax = mem.u32(cpu.esi)?;
                    cpu.ecx = get(cpu, mem, 0x10)?;
                    push(cpu, mem, cpu.ebp)?;
                    cpu.ebp = get(cpu, mem, 0x28)?;
                    mem.set_u32(cpu.ebp.wrapping_add(cpu.eax.wrapping_mul(4)), cpu.ecx)?;
                    let count = mem.u32(cpu.esi)?;
                    mem.set_u32(cpu.esi, count.wrapping_add(1))?;
                    inc(cpu, count);
                    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x10))?;
                    cmp(cpu, cpu.ecx, u32::MAX);
                    if cpu.ecx != u32::MAX {
                        return visit_children(cpu, mem);
                    }
                    cpu.ebp = pop(cpu, mem)?;
                    cpu.ebx = pop(cpu, mem)?;
                }
                cpu.esi = pop(cpu, mem)?;
            }
            cpu.edi = pop(cpu, mem)?;
            mem.ret(cpu, 0x18)
        }
        0x0a_79e2 => visit_children(cpu, mem),
        _ => {
            if next_child(cpu, mem)? {
                return visit_children(cpu, mem);
            }
            leave_children(cpu, mem)
        }
    }
}

fn next_child(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0xc))?;
    cmp(cpu, cpu.ecx, u32::MAX);
    Ok(cpu.ecx != u32::MAX)
}

/// Walks the sibling list from the child in ECX until one needs a visit.
fn visit_children(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    for _ in 0..256 {
        cpu.eax = cpu.ecx;
        cpu.eax = index_of(cpu, cpu.eax);
        cpu.edx = cpu.eax.wrapping_mul(3);
        cpu.eax = mem.u32(OBJECTS)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
        cpu.edi = object(mem, cpu.eax, cpu.ecx & 0xffff)?;
        cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
        cpu.edx = shr(cpu, cpu.edx, 26);
        logic8(cpu, cpu.edx as u8 & 1);
        if cpu.edx & 1 != 0 {
            cpu.eax = get(cpu, mem, 0x1c)?;
            for value in [cpu.ebp, cpu.ebx, cpu.esi, cpu.eax, 0, cpu.ecx] {
                push(cpu, mem, value)?;
            }
            return mem.call(cpu, 0x0a_7970, 0x0a_7a13);
        }
        if !next_child(cpu, mem)? {
            return leave_children(cpu, mem);
        }
    }
    Ok(TransferAbi::resume(0x0a_79e2))
}

fn leave_children(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0x18)
}

fn object_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_7a30 {
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.eax = index_of(cpu, cpu.eax);
        cpu.eax = cpu.eax.wrapping_mul(3);
        cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4 + 8))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0xd4))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.ecx = get(cpu, mem, 4)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, UPDATE_ENTITY, 0x0a_7a5b);
        }
    }
    mem.ret(cpu, 4)
}

fn object_delete(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_7a60 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.eax;
            cpu.eax = index_of(cpu, cpu.eax);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax.wrapping_mul(3);
            cpu.eax = mem.u32(OBJECTS)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.esi = shl(cpu, cpu.esi, 2);
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
            cpu.eax = mem.u32(cpu.edx.wrapping_add(0xd4))?;
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                return mem.call(cpu, 0x0b_5920, 0x0a_7a8b);
            }
        }
        0x0a_7a8b => {
            cpu.eax = mem.u32(OBJECTS)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
            return mem.call(cpu, 0x10_8e80, 0x0a_7a9c);
        }
        _ => {
            mem.set_u32(cpu.esi.wrapping_add(0xd4), u32::MAX)?;
            mem.set_u8(cpu.esi.wrapping_add(0xd8), 0)?;
        }
    }
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn actor_create(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_7b30 => {
            cpu.eax = mode(mem)?;
            if authority(cpu, |c| &mut c.eax) {
                cpu.ecx = mem.u32(OBJECTS)?;
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                push(cpu, mem, cpu.ebx)?;
                push(cpu, mem, cpu.esi)?;
                cpu.eax = cpu.edi;
                cpu.eax = index_of(cpu, cpu.eax);
                cpu.esi = cpu.eax.wrapping_mul(3);
                cpu.esi = shl(cpu, cpu.esi, 2);
                cpu.ebx = mem.u32(cpu.edx.wrapping_add(cpu.esi).wrapping_add(8))?;
                cpu.edx = mem.u32(POOL_ROOT)?;
                push(cpu, mem, cpu.edi)?;
                cpu.eax = logic(cpu, u32::MAX);
                return mem.call(cpu, 0x06_a690, 0x0a_7b78);
            }
        }
        0x0a_7b78 => {
            push(cpu, mem, 1)?;
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(cpu.ebx.wrapping_add(0x130), cpu.eax)?;
            return mem.call(cpu, 0x0c_bf60, 0x0a_7b86);
        }
        0x0a_7b86 => {
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, 0x0a_7870, 0x0a_7b8c);
        }
        0x0a_7b8c => {
            cpu.eax = mem.u32(OBJECTS)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
            cpu.eax = mem.u32(cpu.esi.wrapping_add(0xd4))?;
            cmp(cpu, cpu.eax, u32::MAX);
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            if cpu.eax != u32::MAX {
                push(cpu, mem, 0x400)?;
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, UPDATE_ENTITY, 0x0a_7bb0);
            }
        }
        _ => {}
    }
    mem.ret(cpu, 0)
}

// Events.

fn weapon_effect(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_8040 => {
            if authority_frame(cpu, mem, 0x14)? {
                cpu.edx = mem.u32(OBJECTS)?;
                cpu.eax = cpu.edi;
                cpu.eax = index_of(cpu, cpu.eax);
                cpu.ecx = cpu.eax.wrapping_mul(3);
                cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.ecx * 4 + 8))?;
                let entity = mem.u32(cpu.ecx.wrapping_add(0xd4))?;
                cmp(cpu, entity, u32::MAX);
                if entity != u32::MAX {
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, 0x10_1280, 0x0a_808f);
                }
            }
        }
        0x0a_808f => {
            sub_flags(cpu, cpu.eax & 0xffff, 1, 16);
            if cpu.eax as u16 == 1 {
                cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
                cpu.eax = mem.u32(cpu.esi)?;
                cpu.edx = logic(cpu, 0);
                for offset in [8, 0xc, 0x10] {
                    put(cpu, mem, offset, cpu.edx)?;
                }
                cpu.edx = mem.u32(cpu.esi.wrapping_add(8))?;
                put(cpu, mem, 0xc, cpu.ecx)?;
                cpu.ecx = mem.u32(0x4c_ee2c)?;
                push(cpu, mem, cpu.ecx)?;
                put(cpu, mem, 0xc, cpu.eax)?;
                cpu.eax = get(cpu, mem, 0x1c)?;
                put(cpu, mem, 0x14, cpu.edx)?;
                cpu.edx = at(cpu, 8);
                push(cpu, mem, cpu.edx)?;
                put(cpu, mem, 0xc, cpu.eax)?;
                push(cpu, mem, 0x10)?;
                cpu.eax = at(cpu, 0xc);
                for value in [cpu.eax, 1, 0xa] {
                    push(cpu, mem, value)?;
                }
                cpu.eax = logic(cpu, u32::MAX);
                put(cpu, mem, 0x18, cpu.edi)?;
                return mem.call(cpu, QUEUE, 0x0a_80e2);
            }
        }
        _ => {}
    }
    leave(cpu, mem, 0x14, 4)
}

fn damage_section_response(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_8360 => {
            if authority_frame(cpu, mem, 0x10)? {
                cpu.ecx = cpu.esi;
                return mem.call(cpu, 0x0a_5930, 0x0a_8387);
            }
        }
        0x0a_8387 => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                cpu.edx = get(cpu, mem, 0x14)?;
                cpu.eax = get(cpu, mem, 0x18)?;
                cpu.ecx = logic(cpu, 0);
                put(cpu, mem, 8, cpu.ecx)?;
                put(cpu, mem, 4, cpu.edx)?;
                cpu.edx = mem.u32(0x4c_ed78)?;
                push(cpu, mem, cpu.edx)?;
                put(cpu, mem, 0x10, cpu.ecx)?;
                cpu.ecx = get(cpu, mem, 0x20)?;
                put(cpu, mem, 0xc, cpu.eax)?;
                cpu.eax = at(cpu, 8);
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, 0xc)?;
                put(cpu, mem, 0x18, cpu.ecx)?;
                cpu.ecx = at(cpu, 0xc);
                for value in [cpu.ecx, 1, 1] {
                    push(cpu, mem, value)?;
                }
                cpu.eax = logic(cpu, u32::MAX);
                put(cpu, mem, 0x18, cpu.esi)?;
                return mem.call(cpu, QUEUE, 0x0a_83d1);
            }
        }
        _ => {}
    }
    leave(cpu, mem, 0x10, 0xc)
}

fn projectile_attached(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_83e0 {
        reserve(cpu, 0x20);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.eax;
        cpu.eax = mode(mem)?;
        if authority(cpu, |c| &mut c.eax) {
            if attach(cpu, mem)? {
                return mem.call(cpu, QUEUE, 0x0a_84cb);
            }
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
        }
    } else {
        cpu.ebp = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 0x20, 4)
}

/// Builds the attachment of the projectile in ESI; pushes EBX and EBP.
fn attach(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(OBJECTS)?;
    cpu.ebx = mem.u32(cpu.ebx.wrapping_add(0x44))?;
    cpu.eax = cpu.esi;
    cpu.eax = index_of(cpu, cpu.eax);
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.ebx = mem.u32(cpu.ebx.wrapping_add(cpu.eax * 4 + 8))?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.ebx.wrapping_add(0xd4))?;
    cpu.eax = logic(cpu, u32::MAX);
    cmp(cpu, cpu.ebp, cpu.eax);
    if cpu.ebp == cpu.eax {
        return Ok(false);
    }
    cpu.ebx = logic(cpu, 0);
    put(cpu, mem, 0x16, cpu.ebx)?;
    put(cpu, mem, 0x1a, cpu.ebx)?;
    put(cpu, mem, 0xc, cpu.esi)?;
    let node = word(mem, at(cpu, 0x30))?;
    set_low_word(&mut cpu.esi, node);
    put(cpu, mem, 0x1e, cpu.ebx)?;
    put16(cpu, mem, 0x16, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ecx)?;
    put(cpu, mem, 0x22, cpu.ebx)?;
    cmp(cpu, cpu.edx, cpu.eax);
    put(cpu, mem, 0x18, cpu.esi)?;
    cpu.esi = mem.u32(cpu.ecx.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    put(cpu, mem, 0x10, cpu.edx)?;
    let named = u8::from(cpu.edx != cpu.eax);
    set_low(&mut cpu.edx, named);
    logic(cpu, cpu.edi);
    put(cpu, mem, 0x26, cpu.ebx)?;
    put16(cpu, mem, 0x2a, cpu.ebx)?;
    put(cpu, mem, 0x1c, cpu.esi)?;
    put(cpu, mem, 0x20, cpu.ecx)?;
    put8(cpu, mem, 0x14, cpu.edx)?;
    if cpu.edi != 0 {
        cpu.ecx = mem.u32(cpu.edi)?;
        cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
        put(cpu, mem, 0x24, cpu.ecx)?;
        put(cpu, mem, 0x28, cpu.edx)?;
    } else {
        let value = word(mem, 0x46_86c4)?;
        set_low_word(&mut cpu.ecx, value);
        put(cpu, mem, 0x24, cpu.eax)?;
        put16(cpu, mem, 0x28, cpu.eax)?;
        put16(cpu, mem, 0x2a, cpu.ecx)?;
    }
    cpu.edx = mem.u32(0x4c_eda0)?;
    push(cpu, mem, cpu.edx)?;
    cpu.ecx = at(cpu, 0x18);
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, 0x18)?;
    cpu.edx = at(cpu, 0x18);
    for value in [cpu.edx, 2, 3] {
        push(cpu, mem, value)?;
    }
    Ok(true)
}

fn projectile_detonate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_84e0 => {
            cpu.eax = mode(mem)?;
            reserve(cpu, 0x3c);
            cmp(cpu, cpu.eax, 4);
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = get(cpu, mem, 0x44)?;
            if authority(cpu, |c| &mut c.eax) {
                cpu.edx = mem.u32(OBJECTS)?;
                cpu.eax = cpu.ebp;
                cpu.eax = index_of(cpu, cpu.eax);
                cpu.ecx = cpu.eax.wrapping_mul(3);
                cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
                cpu.edx = mem.u32(cpu.eax.wrapping_add(cpu.ecx * 4 + 8))?;
                let entity = mem.u32(cpu.edx.wrapping_add(0xd4))?;
                cmp(cpu, entity, u32::MAX);
                if entity != u32::MAX {
                    push(cpu, mem, cpu.esi)?;
                    push(cpu, mem, cpu.edi)?;
                    cpu.eax = logic(cpu, 0);
                    cpu.ecx = 0xc;
                    cpu.edi = at(cpu, 0x18);
                    fill(cpu, mem)?;
                    cpu.ecx = mem.u32(cpu.edx)?;
                    cpu.esi = at(cpu, 0x1c);
                    cpu.eax = cpu.ebp;
                    put(cpu, mem, 0x18, cpu.ecx)?;
                    return mem.call(cpu, 0x0b_9dd0, 0x0a_8555);
                }
            }
        }
        0x0a_8555 => {
            cpu.edi = at(cpu, 0xc);
            cpu.esi = at(cpu, 0x28);
            cpu.eax = cpu.ebp;
            return mem.call(cpu, 0x0b_9fc0, 0x0a_8564);
        }
        0x0a_8564 => {
            logic8(cpu, cpu.ebx as u8 & 4);
            cpu.edi = pop(cpu, mem)?;
            put(cpu, mem, 0x30, cpu.ebx)?;
            cpu.esi = pop(cpu, mem)?;
            if cpu.ebx & 4 != 0 {
                cpu.edx = get(cpu, mem, 0x48)?;
                let value = word(mem, cpu.edx)?;
                set_low_word(&mut cpu.eax, value);
                put16(cpu, mem, 0x3c, cpu.eax)?;
                cpu.eax = get(cpu, mem, 0x4c)?;
                cpu.ecx = mem.u32(cpu.eax)?;
                cpu.edx = mem.u32(cpu.eax.wrapping_add(4))?;
                cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
                put(cpu, mem, 0x30, cpu.ecx)?;
                put(cpu, mem, 0x34, cpu.edx)?;
                put(cpu, mem, 0x38, cpu.eax)?;
            }
            cpu.ecx = mem.u32(0x4c_edb4)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.edx = at(cpu, 0x14);
            for value in [cpu.edx, 0x30, 0, 0, 4] {
                push(cpu, mem, value)?;
            }
            return queue_unowned(cpu, mem, 0x0a_85af);
        }
        _ => {}
    }
    cpu.ebp = pop(cpu, mem)?;
    leave(cpu, mem, 0x3c, 0xc)
}

fn projectile_impact(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_85c0 {
        cpu.ecx = mode(mem)?;
        reserve(cpu, 0x40);
        if !authority(cpu, |c| &mut c.ecx) {
            return leave(cpu, mem, 0x40, 0xc);
        }
        cpu.ecx = mem.u32(OBJECTS)?;
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
        cpu.eax = index_of(cpu, cpu.eax);
        cpu.eax = cpu.eax.wrapping_mul(3);
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(cpu.ecx.wrapping_add(cpu.eax * 4 + 8))?;
        cpu.eax = mem.u32(cpu.ebx.wrapping_add(0xd4))?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = logic(cpu, u32::MAX);
        cmp(cpu, cpu.eax, cpu.edi);
        if cpu.eax == cpu.edi {
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            return leave(cpu, mem, 0x40, 0xc);
        }
        let resume = if struck_object(cpu, mem)? {
            impact_object(cpu, mem)?;
            0x0a_86f9
        } else {
            impact_world(cpu, mem)?;
            0x0a_8794
        };
        return mem.call(cpu, QUEUE, resume);
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x40, 0xc)
}

/// Whether the impact at EDX names an object with an entity; pushes EBP.
fn struck_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let kind = mem.u32(cpu.edx)?;
    cmp(cpu, kind, 4);
    push(cpu, mem, cpu.ebp)?;
    if kind != 4 {
        return Ok(false);
    }
    cpu.ebp = mem.u32(cpu.edx.wrapping_add(0x40))?;
    cmp(cpu, cpu.ebp, cpu.edi);
    if cpu.ebp == cpu.edi {
        return Ok(false);
    }
    cpu.eax = cpu.ebp;
    cpu.eax = index_of(cpu, cpu.eax);
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.eax * 4 + 8))?;
    let entity = mem.u32(cpu.ecx.wrapping_add(0xd4))?;
    cmp(cpu, entity, cpu.edi);
    Ok(entity != cpu.edi)
}

/// Clears the action and copies the projectile and the point at ESI in.
fn impact_clear(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.eax = logic(cpu, 0);
    cpu.ecx = 0xb;
    cpu.edi = at(cpu, 0x14);
    fill(cpu, mem)?;
    cpu.ecx = mem.u32(cpu.ebx)?;
    Ok(())
}

/// The vectors at `[edx + 0x28]` and `[edx + 8]` and the node at
/// `[edx + 0x24]`, as both impacts copy them.
fn impact_vectors(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = cpu.edx.wrapping_add(0x28);
    cpu.eax = mem.u32(cpu.ecx)?;
    put(cpu, mem, 0x34, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    put(cpu, mem, 0x38, cpu.eax)?;
    cpu.eax = cpu.edx.wrapping_add(8);
    put(cpu, mem, 0x3c, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    put(cpu, mem, 0x28, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    put(cpu, mem, 0x2c, cpu.ecx)?;
    let node = word(mem, cpu.edx.wrapping_add(0x24))?;
    set_low_word(&mut cpu.ecx, node);
    Ok(())
}

fn impact_object(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    impact_clear(cpu, mem)?;
    put(cpu, mem, 0x44, cpu.eax)?;
    put(cpu, mem, 0x48, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi)?;
    put(cpu, mem, 0x10, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
    put(cpu, mem, 0x1c, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
    put(cpu, mem, 0x20, cpu.ecx)?;
    put(cpu, mem, 0x24, cpu.eax)?;
    load(cpu, mem, 0x54)?;
    impact_vectors(cpu, mem)?;
    cpu.edx = word(mem, cpu.edx.wrapping_add(0x46))? as i16 as u32;
    put16(cpu, mem, 0x40, cpu.ecx)?;
    cpu.ecx = mem.u32(0x4c_eddc)?;
    push(cpu, mem, cpu.ecx)?;
    put(cpu, mem, 0x34, cpu.eax)?;
    let byte = mem.u8(at(cpu, 0x54))?;
    set_low(&mut cpu.eax, byte);
    put(cpu, mem, 0x4c, cpu.edx)?;
    cpu.edx = at(cpu, 0x14);
    push(cpu, mem, cpu.edx)?;
    put8(cpu, mem, 0x4c, cpu.eax)?;
    push(cpu, mem, 0x3c)?;
    cpu.eax = at(cpu, 0x18);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, 1)?;
    store(cpu, mem, 0x28)?;
    load(cpu, mem, 0x6c)?;
    push(cpu, mem, 6)?;
    cpu.eax = logic(cpu, u32::MAX);
    put(cpu, mem, 0x24, cpu.ebp)?;
    store(cpu, mem, 0x30)
}

fn impact_world(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    impact_clear(cpu, mem)?;
    cpu.eax = mem.u32(cpu.esi)?;
    put(cpu, mem, 0x10, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
    put(cpu, mem, 0x1c, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
    put(cpu, mem, 0x20, cpu.ecx)?;
    load(cpu, mem, 0x54)?;
    put(cpu, mem, 0x24, cpu.eax)?;
    impact_vectors(cpu, mem)?;
    cpu.edx = mem.u32(0x4c_edc8)?;
    push(cpu, mem, cpu.edx)?;
    put(cpu, mem, 0x34, cpu.eax)?;
    cpu.eax = at(cpu, 0x14);
    for value in [cpu.eax, 0x34, 0, 0] {
        push(cpu, mem, value)?;
    }
    store(cpu, mem, 0x28)?;
    load(cpu, mem, 0x6c)?;
    push(cpu, mem, 5)?;
    cpu.eax = logic(cpu, u32::MAX);
    store(cpu, mem, 0x30)?;
    put16(cpu, mem, 0x58, cpu.ecx)
}

fn breakable_surface_damage(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_87a0 {
        if !authority_frame(cpu, mem, 0x40)? {
            return leave(cpu, mem, 0x40, 0xc);
        }
        surface_damage(cpu, mem)?;
        return queue_unowned(cpu, mem, 0x0a_888f);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem, 0x40, 0xc)
}

/// Builds the damage record from the one at EDX.
fn surface_damage(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    cpu.eax = logic(cpu, 0);
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = 0xc;
    cpu.edi = at(cpu, 0x1c);
    fill(cpu, mem)?;
    cpu.eax = get(cpu, mem, 0x50)?;
    cpu.edi = mem.u32(0x46_87b0)?;
    cpu.ecx = logic(cpu, 0);
    for offset in [0xc, 0x10, 0x14] {
        put(cpu, mem, offset, cpu.ecx)?;
    }
    cpu.ecx = get(cpu, mem, 0x54)?;
    put(cpu, mem, 0x18, cpu.eax)?;
    cpu.eax = get(cpu, mem, 0x58)?;
    put(cpu, mem, 0x1c, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.edx)?;
    put(cpu, mem, 0x20, cpu.eax)?;
    put(cpu, mem, 0x48, cpu.ecx)?;
    cpu.eax = cpu.edx.wrapping_add(0x3c);
    cpu.ecx = 3;
    cpu.esi = cpu.eax;
    cpu.ebx = logic(cpu, 0);
    let mut unset = equal_words(cpu, mem)?;
    if !unset {
        cpu.ecx = 3;
        cpu.edi = at(cpu, 0xc);
        cpu.esi = cpu.eax;
        cpu.ebx = logic(cpu, 0);
        unset = equal_words(cpu, mem)?;
    }
    if unset {
        put8(cpu, mem, 0x2c, 1)?;
    } else {
        cpu.ecx = mem.u32(cpu.eax)?;
        put(cpu, mem, 0x30, cpu.ecx)?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
        put(cpu, mem, 0x34, cpu.ecx)?;
        put(cpu, mem, 0x38, cpu.eax)?;
    }
    cpu.ecx = cpu.edx.wrapping_add(0x30);
    cpu.eax = mem.u32(cpu.ecx)?;
    put(cpu, mem, 0x3c, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    put(cpu, mem, 0x40, cpu.eax)?;
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x1c))?;
    put(cpu, mem, 0x44, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x20))?;
    cpu.edx = mem.u32(0x4c_ed8c)?;
    push(cpu, mem, cpu.edx)?;
    put(cpu, mem, 0x28, cpu.eax)?;
    cpu.eax = at(cpu, 0x1c);
    for value in [cpu.eax, 0x34, 0, 0, 2] {
        push(cpu, mem, value)?;
    }
    put(cpu, mem, 0x40, cpu.ecx)
}

// Pickups, which queue behind the unit's player.

/// Whether the unit in ECX has a player, its object found through the headers
/// in `register`.
fn has_player(
    cpu: &mut CpuAbi,
    mem: &Guest,
    headers: impl Fn(&mut CpuAbi) -> &mut u32,
) -> Result<bool, GuestFault> {
    let table = mem.u32(OBJECTS)?;
    let table = mem.u32(table.wrapping_add(0x44))?;
    *headers(cpu) = table;
    cpu.eax = cpu.ecx;
    cpu.eax = index_of(cpu, cpu.eax);
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.eax = mem.u32(table.wrapping_add(cpu.eax * 4 + 8))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x13c))?;
    cmp(cpu, cpu.eax, u32::MAX);
    Ok(cpu.eax != u32::MAX)
}

fn pickup_ammo(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_88a0 {
        reserve(cpu, 0x10);
        let mut named = true;
        for value in [cpu.ecx, cpu.esi, cpu.edi] {
            if named {
                cmp(cpu, value, u32::MAX);
                named = value != u32::MAX;
            }
        }
        if named && has_player(cpu, mem, |c| &mut c.edx)? {
            put(cpu, mem, 0, cpu.ecx)?;
            cpu.ecx = logic(cpu, 0);
            put(cpu, mem, 8, cpu.ecx)?;
            cpu.edx = cpu.esi;
            cpu.edx = index_of(cpu, cpu.edx);
            put(cpu, mem, 0xc, cpu.ecx)?;
            cpu.ecx = mem.u32(TAGS)?;
            cpu.edx = shl(cpu, cpu.edx, 4);
            cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(8))?;
            let kind = mem.u8(cpu.edx)?;
            set_low(&mut cpu.ecx, kind);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = shl(cpu, 1, kind.into());
            put(cpu, mem, 0xc, cpu.esi)?;
            logic8(cpu, cpu.ebx as u8 & 4);
            let weapon = cpu.ebx & 4 != 0;
            cpu.ebx = pop(cpu, mem)?;
            if !weapon {
                put(cpu, mem, 8, cpu.edi)?;
            }
            let rounds = word(mem, at(cpu, 0x14))?;
            set_low_word(&mut cpu.ecx, rounds);
            cpu.edx = mem.u32(0x4c_ee18)?;
            push(cpu, mem, cpu.edx)?;
            put16(cpu, mem, 0x10, cpu.ecx)?;
            cpu.ecx = at(cpu, 8);
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, 0xc)?;
            cpu.edx = at(cpu, 0xc);
            for value in [cpu.edx, 1, 9] {
                push(cpu, mem, value)?;
            }
            put16(cpu, mem, 0x1c, 1)?;
            return mem.call(cpu, QUEUE_PICKUP, 0x0a_8947);
        }
    }
    leave(cpu, mem, 0x10, 4)
}

#[derive(Clone, Copy, PartialEq)]
enum Pickup {
    Equipment = 2,
    Powerup = 3,
    Weapon,
}

/// The unit in ECX picked up the item in EDX.
fn pickup(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    kind: Pickup,
    entry: u32,
    resume: u32,
) -> Step {
    if pc == entry {
        reserve(cpu, 0x10);
        cmp(cpu, cpu.ecx, u32::MAX);
        let mut named = cpu.ecx != u32::MAX;
        if named {
            cmp(cpu, cpu.edx, u32::MAX);
            named = cpu.edx != u32::MAX;
        }
        if named {
            push(cpu, mem, cpu.esi)?;
            let found = has_player(cpu, mem, |c| &mut c.esi)?;
            cpu.esi = pop(cpu, mem)?;
            if found {
                put(cpu, mem, 0, cpu.ecx)?;
                cpu.ecx = logic(cpu, 0);
                put(cpu, mem, 8, cpu.ecx)?;
                put(cpu, mem, 8, cpu.edx)?;
                cpu.edx = mem.u32(0x4c_ee18)?;
                push(cpu, mem, cpu.edx)?;
                put(cpu, mem, 0x10, cpu.ecx)?;
                if kind == Pickup::Weapon {
                    put16(cpu, mem, 8, cpu.ecx)?;
                }
                cpu.ecx = at(cpu, 8);
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, 0xc)?;
                cpu.edx = at(cpu, 0xc);
                for value in [cpu.edx, 1, 9] {
                    push(cpu, mem, value)?;
                }
                if kind != Pickup::Weapon {
                    put16(cpu, mem, 0x1c, kind as u32)?;
                }
                return mem.call(cpu, QUEUE_PICKUP, resume);
            }
        }
    }
    leave(cpu, mem, 0x10, 0)
}

fn pickup_equipment(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    pickup(pc, cpu, mem, Pickup::Equipment, 0x0a_8950, 0x0a_89b5)
}

fn pickup_powerup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    pickup(pc, cpu, mem, Pickup::Powerup, 0x0a_89c0, 0x0a_8a25)
}

fn pickup_weapon(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    pickup(pc, cpu, mem, Pickup::Weapon, 0x0a_8a30, 0x0a_8a93)
}

fn teleporter_blocked(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_8aa0 {
        reserve(cpu, 0x10);
        cmp(cpu, cpu.ecx, u32::MAX);
        if cpu.ecx != u32::MAX && has_player(cpu, mem, |c| &mut c.edx)? {
            cpu.edx = mem.u32(0x4c_ee18)?;
            put(cpu, mem, 0, cpu.ecx)?;
            cpu.ecx = logic(cpu, 0);
            put(cpu, mem, 8, cpu.ecx)?;
            push(cpu, mem, cpu.edx)?;
            put(cpu, mem, 0x10, cpu.ecx)?;
            cpu.ecx = at(cpu, 8);
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, 0xc)?;
            cpu.edx = at(cpu, 0xc);
            for value in [cpu.edx, 1, 9] {
                push(cpu, mem, value)?;
            }
            put(cpu, mem, 0x20, u32::MAX)?;
            put16(cpu, mem, 0x1c, 4)?;
            return mem.call(cpu, QUEUE_PICKUP, 0x0a_8b02);
        }
    }
    leave(cpu, mem, 0x10, 0)
}

// Units.

/// The unit in EDX left or boarded the seat it sits in.
fn vehicle_seat(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    (policy, action, resume): (u32, u32, u32),
) -> Step {
    if pc == entry && authority_frame(cpu, mem, 0xc)? {
        cpu.eax = cpu.edx;
        cpu.eax = index_of(cpu, cpu.eax);
        cpu.ecx = cpu.eax.wrapping_mul(3);
        cpu.eax = mem.u32(OBJECTS)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x44))?;
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.ecx * 4 + 8))?;
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(0x14))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            let seat = word(mem, cpu.ecx.wrapping_add(0x1fc))?;
            set_low_word(&mut cpu.ecx, seat);
            sub_flags(cpu, seat.into(), 0xffff, 16);
            if seat != 0xffff {
                put(cpu, mem, 4, cpu.edx)?;
                cpu.edx = mem.u32(policy)?;
                push(cpu, mem, cpu.edx)?;
                put(cpu, mem, 0xc, cpu.eax)?;
                cpu.ecx = seat as i16 as u32;
                cpu.eax = at(cpu, 4);
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, 4)?;
                put(cpu, mem, 0xc, cpu.ecx)?;
                cpu.ecx = at(cpu, 0x10);
                for value in [cpu.ecx, 2, action] {
                    push(cpu, mem, value)?;
                }
                return queue_unowned(cpu, mem, resume);
            }
        }
    }
    leave(cpu, mem, 0xc, 0)
}

fn unit_exit_vehicle(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    vehicle_seat(pc, cpu, mem, 0x0a_8b10, (0x4c_ee40, 0xb, 0x0a_8b89))
}

fn unit_board_vehicle(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    vehicle_seat(pc, cpu, mem, 0x0a_8b90, (0x4c_ee04, 8, 0x0a_8c09))
}

/// `mov cl, [unit+0xaa]`, `1 << type` in `register`, then whether the unit is a
/// biped or vehicle.
fn carries_player(
    cpu: &mut CpuAbi,
    mem: &Guest,
    unit: u32,
    register: impl FnOnce(&mut CpuAbi) -> &mut u32,
) -> Result<bool, GuestFault> {
    let kind = mem.u8(unit.wrapping_add(0xaa))?;
    set_low(&mut cpu.ecx, kind);
    let bit = shl(cpu, 1, kind.into());
    *register(cpu) = bit;
    logic8(cpu, bit as u8 & 3);
    Ok(bit & 3 != 0)
}

/// Loads the unit's player into `owner`; without one, leaves the occupant at
/// `+0x24c` in EAX and answers whether there is one.
fn needs_occupant(
    cpu: &mut CpuAbi,
    mem: &Guest,
    unit: u32,
    owner: impl FnOnce(&mut CpuAbi) -> &mut u32,
) -> Result<bool, GuestFault> {
    let player = mem.u32(unit.wrapping_add(0x13c))?;
    *owner(cpu) = player;
    cmp(cpu, player, u32::MAX);
    if player != u32::MAX {
        return Ok(false);
    }
    cpu.eax = mem.u32(unit.wrapping_add(0x24c))?;
    cmp(cpu, cpu.eax, player);
    Ok(cpu.eax != player)
}

/// The grenade's player in EDX, the headers in EDI and the unit in ESI.
fn grenade_owner(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    let unit = cpu.esi;
    if carries_player(cpu, mem, unit, |c| &mut c.eax)?
        && needs_occupant(cpu, mem, unit, |c| &mut c.edx)?
    {
        cpu.eax = index_of(cpu, cpu.eax);
        cpu.ecx = cpu.eax.wrapping_mul(3);
        cpu.edx = object(mem, cpu.edi, cpu.eax)?;
        cpu.edx = mem.u32(cpu.edx.wrapping_add(0x13c))?;
    }
    Ok(())
}

/// The player of the unit in EAX or of its occupant, into `owner`.
fn owning_player(
    cpu: &mut CpuAbi,
    mem: &Guest,
    headers: u32,
    owner: impl Fn(&mut CpuAbi) -> &mut u32,
) -> Result<(), GuestFault> {
    let unit = cpu.eax;
    if carries_player(cpu, mem, unit, |c| &mut c.edx)? && needs_occupant(cpu, mem, unit, &owner)? {
        cpu.eax = index_of(cpu, cpu.eax);
        let index = cpu.eax;
        cpu.eax = index.wrapping_mul(3);
        cpu.ecx = object(mem, headers, index)?;
        *owner(cpu) = mem.u32(cpu.ecx.wrapping_add(0x13c))?;
    }
    Ok(())
}

fn unit_grenade_initiate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_8c10 => {
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = mem.u32(GAME)?;
            cpu.ecx = mem.u8(cpu.eax.wrapping_add(0xc))? as i8 as u32;
            cmp(cpu, cpu.ecx, 4);
            cpu.edx = get(cpu, mem, 8)?;
            if !networked(cpu, cpu.ecx) {
                cpu.ecx = pop(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            cpu.eax = mem.u32(OBJECTS)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.eax = cpu.edx;
            cpu.eax = index_of(cpu, cpu.eax);
            cpu.eax = cpu.eax.wrapping_mul(3);
            cpu.esi = mem.u32(cpu.edi.wrapping_add(cpu.eax * 4 + 8))?;
            let grenade = mem.u8(cpu.esi.wrapping_add(0x23c))?;
            set_low(&mut cpu.eax, grenade);
            logic8(cpu, grenade);
            if (grenade as i8) >= 0 {
                sub_flags(cpu, grenade.into(), 2, 8);
                if (grenade as i8) < 2 {
                    cmp(cpu, cpu.ecx, 4);
                    if cpu.ecx == 4 {
                        push(cpu, mem, cpu.edx)?;
                        cpu.edx = 1;
                        return mem.call(cpu, PREDICTED, 0x0a_8cb5);
                    }
                    cpu.edx = logic(cpu, u32::MAX);
                    if networked(cpu, cpu.ecx) {
                        grenade_owner(cpu, mem)?;
                    }
                    return queue_grenade(cpu, mem);
                }
            }
        }
        0x0a_8cb5 => {
            cpu.edx = logic(cpu, u32::MAX);
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return queue_grenade(cpu, mem);
            }
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn queue_grenade(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let grenade = mem.u8(cpu.esi.wrapping_add(0x23c))? as i8 as u16;
    set_low_word(&mut cpu.eax, grenade);
    cpu.ecx = mem.u32(0x4c_ee7c)?;
    push(cpu, mem, cpu.ecx)?;
    put16(cpu, mem, 0xc, cpu.eax)?;
    cpu.eax = at(cpu, 0xc);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, 2)?;
    cpu.ecx = at(cpu, 0x1c);
    for value in [cpu.ecx, 1, 0xe] {
        push(cpu, mem, value)?;
    }
    cpu.eax = cpu.edx;
    mem.call(cpu, QUEUE, 0x0a_8ce7)
}

fn unit_melee_initiate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_8cf0 => {
            cpu.eax = mode(mem)?;
            reserve(cpu, 8);
            cmp(cpu, cpu.eax, 4);
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = get(cpu, mem, 0x10)?;
            if networked(cpu, cpu.eax) {
                cmp(cpu, cpu.eax, 4);
                push(cpu, mem, cpu.esi)?;
                if cpu.eax == 4 {
                    push(cpu, mem, cpu.ebp)?;
                    cpu.edx = 1;
                    return mem.call(cpu, PREDICTED, 0x0a_8d85);
                }
                cpu.esi = logic(cpu, u32::MAX);
                if networked(cpu, cpu.eax) {
                    cpu.ecx = mem.u32(OBJECTS)?;
                    cpu.eax = cpu.ebp;
                    cpu.eax = index_of(cpu, cpu.eax);
                    push(cpu, mem, cpu.edi)?;
                    cpu.edi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                    cpu.edx = cpu.eax.wrapping_mul(3);
                    cpu.eax = mem.u32(cpu.edi.wrapping_add(cpu.edx * 4 + 8))?;
                    let headers = cpu.edi;
                    owning_player(cpu, mem, headers, |c| &mut c.esi)?;
                    cpu.edi = pop(cpu, mem)?;
                }
                return queue_melee(cpu, mem);
            }
        }
        0x0a_8d85 => {
            cpu.esi = logic(cpu, u32::MAX);
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return queue_melee(cpu, mem);
            }
            cpu.esi = pop(cpu, mem)?;
        }
        _ => cpu.esi = pop(cpu, mem)?,
    }
    cpu.ebp = pop(cpu, mem)?;
    leave(cpu, mem, 8, 0xc)
}

fn queue_melee(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = get(cpu, mem, 0x18)?;
    cpu.ecx = mem.u32(0x4c_ee90)?;
    let value = word(mem, at(cpu, 0x1c))?;
    set_low_word(&mut cpu.eax, value);
    push(cpu, mem, cpu.ecx)?;
    put(cpu, mem, 0x10, cpu.edx)?;
    cpu.edx = at(cpu, 0x18);
    push(cpu, mem, cpu.edx)?;
    put16(cpu, mem, 0x1c, cpu.eax)?;
    push(cpu, mem, 2)?;
    cpu.eax = at(cpu, 0x14);
    for value in [cpu.eax, 2, 0xf] {
        push(cpu, mem, value)?;
    }
    cpu.eax = cpu.esi;
    put(cpu, mem, 0x20, cpu.ebp)?;
    mem.call(cpu, QUEUE, 0x0a_8dc0)
}

fn unit_reload(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_8dd0 => {
            cpu.ecx = mode(mem)?;
            cmp(cpu, cpu.ecx, 4);
            cpu.eax = get(cpu, mem, 4)?;
            if !networked(cpu, cpu.ecx) {
                return mem.ret(cpu, 4);
            }
            cmp(cpu, cpu.ecx, 4);
            push(cpu, mem, cpu.edi)?;
            if cpu.ecx == 4 {
                push(cpu, mem, cpu.eax)?;
                cpu.edx = 1;
                return mem.call(cpu, PREDICTED, 0x0a_8e60);
            }
            cpu.edi = logic(cpu, u32::MAX);
            if networked(cpu, cpu.ecx) {
                cpu.edx = mem.u32(OBJECTS)?;
                cpu.eax = index_of(cpu, cpu.eax);
                push(cpu, mem, cpu.esi)?;
                cpu.esi = mem.u32(cpu.edx.wrapping_add(0x44))?;
                cpu.eax = cpu.eax.wrapping_mul(3);
                cpu.eax = mem.u32(cpu.esi.wrapping_add(cpu.eax * 4 + 8))?;
                let headers = cpu.esi;
                owning_player(cpu, mem, headers, |c| &mut c.edi)?;
                cpu.esi = pop(cpu, mem)?;
            }
            queue_reload(cpu, mem)
        }
        0x0a_8e60 => {
            cpu.edi = logic(cpu, u32::MAX);
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return queue_reload(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn queue_reload(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(0x4c_ee68)?;
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, 0)?;
    cpu.eax = at(cpu, 0x14);
    for value in [cpu.eax, 1, 0xd] {
        push(cpu, mem, value)?;
    }
    cpu.eax = cpu.edi;
    mem.call(cpu, QUEUE, 0x0a_8e82)
}

// Breakable surfaces.

fn surface_group_create(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_8e90 => {
            cpu.eax = mode(mem)?;
            if simulating(cpu) {
                push(cpu, mem, cpu.esi)?;
                push(cpu, mem, cpu.edi)?;
                push(cpu, mem, 8)?;
                return mem.call(cpu, CREATE_ENTITY, 0x0a_8eb1);
            }
            return mem.ret(cpu, 0);
        }
        0x0a_8eb1 => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, u32::MAX);
            if cpu.esi != u32::MAX {
                cpu.ecx = mem.u32(POOL_ROOT)?;
                cpu.ecx = mem.u32(cpu.ecx.wrapping_add(4))?;
                cpu.ecx = add(cpu, cpu.ecx, 0x2098);
                return mem.call(cpu, LINK_ENTITY, 0x0a_8ecc);
            }
        }
        _ => {
            logic(cpu, cpu.edi);
            if cpu.edi as i32 >= 0 {
                cmp(cpu, cpu.edi, 8);
                if (cpu.edi as i32) < 8 {
                    let slot = SURFACE_ENTITIES.wrapping_add(cpu.edi * 4);
                    mem.set_u32(slot, cpu.esi)?;
                }
            }
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn surface_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_8ee0 => {
            cpu.eax = mode(mem)?;
            if simulating(cpu) {
                return mem.call(cpu, 0x18_4400, 0x0a_8efd);
            }
        }
        0x0a_8efd => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax != u32::MAX {
                push(cpu, mem, 1)?;
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, UPDATE_ENTITY, 0x0a_8f0a);
            }
        }
        _ => {}
    }
    mem.ret(cpu, 0)
}

// Requests from a predicting client's own unit.

fn request_pickup_weapon(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_8f10 => {
            reserve(cpu, 0x10);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            push(cpu, mem, cpu.esi)?;
            cpu.edx = 1;
            return mem.call(cpu, PREDICTED, 0x0a_8f21);
        }
        0x0a_8f21 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.eax = get(cpu, mem, 0x18)?;
                cpu.edx = mem.u32(OBJECTS)?;
                put(cpu, mem, 0x10, cpu.eax)?;
                cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
                put(cpu, mem, 0xc, cpu.esi)?;
                cpu.esi = index_of(cpu, cpu.esi);
                cpu.ecx = cpu.esi.wrapping_mul(3);
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.ecx * 4 + 8))?;
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x210))?;
                cpu.ecx = mem.u32(0x4c_eea4)?;
                cpu.eax = word(mem, at(cpu, 0x1c))? as i16 as u32;
                push(cpu, mem, cpu.ecx)?;
                put(cpu, mem, 8, cpu.edx)?;
                cpu.edx = at(cpu, 8);
                push(cpu, mem, cpu.edx)?;
                put(cpu, mem, 0x10, cpu.eax)?;
                push(cpu, mem, 8)?;
                cpu.eax = at(cpu, 0x18);
                for value in [cpu.eax, 2, 0x10] {
                    push(cpu, mem, value)?;
                }
                return queue_unowned(cpu, mem, 0x0a_8f79);
            }
        }
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 0x10, 8)
}

/// Asks to put away or drop the weapon in slot BX.
fn weapon_request(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    (policy, action, asked, resume): (u32, u32, u32, u32),
) -> Step {
    if pc == entry {
        reserve(cpu, 8);
        push(cpu, mem, cpu.esi)?;
        cpu.esi = get(cpu, mem, 0x10)?;
        push(cpu, mem, cpu.esi)?;
        cpu.edx = 1;
        return mem.call(cpu, PREDICTED, asked);
    }
    if pc == asked {
        logic8(cpu, cpu.eax as u8);
        if cpu.eax as u8 != 0 {
            if held_weapon(cpu, mem)? {
                cpu.eax = mem.u32(policy)?;
                push(cpu, mem, cpu.eax)?;
                cpu.ecx = at(cpu, 0xc);
                push(cpu, mem, cpu.ecx)?;
                push(cpu, mem, 8)?;
                put(cpu, mem, 0x18, cpu.edx)?;
                cpu.edx = at(cpu, 0x20);
                for value in [cpu.edx, 1, action] {
                    push(cpu, mem, value)?;
                }
                cpu.eax = logic(cpu, u32::MAX);
                put16(cpu, mem, 0x20, cpu.ebx)?;
                return mem.call(cpu, QUEUE, resume);
            }
            cpu.edi = pop(cpu, mem)?;
        }
    } else {
        cpu.edi = pop(cpu, mem)?;
    }
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 8, 4)
}

/// Whether slot BX of the unit in ESI holds a weapon, its tag left in EDX;
/// pushes EDI.
fn held_weapon(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x44))?;
    cpu.esi = index_of(cpu, cpu.esi);
    cpu.edx = cpu.ebx as u16 as i16 as u32;
    cpu.eax = cpu.esi.wrapping_mul(3);
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.eax * 4 + 8))?;
    cpu.ecx = cpu.edx.wrapping_add(cpu.eax);
    let slot = mem.u8(cpu.ecx.wrapping_add(0x212))? as i8 as u16;
    set_low_word(&mut cpu.edx, slot);
    sub_flags(cpu, slot.into(), 0xffff, 16);
    if slot == 0xffff {
        return Ok(false);
    }
    cpu.edx = slot as i16 as u32;
    cpu.eax = mem.u32(
        cpu.eax
            .wrapping_add(cpu.edx.wrapping_mul(4))
            .wrapping_add(0x218),
    )?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return Ok(false);
    }
    let slot = mem.u8(cpu.ecx.wrapping_add(0x212))? as i8 as u16;
    set_low_word(&mut cpu.ecx, slot);
    cpu.eax = index_of(cpu, cpu.eax);
    cpu.edx = cpu.eax.wrapping_mul(3);
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x44))?;
    put16(cpu, mem, 0xa, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(cpu.edx * 4 + 8))?;
    cpu.edx = mem.u32(cpu.ecx)?;
    Ok(true)
}

fn request_put_away_weapon(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let call = (0x4c_eeb8, 0x11, 0x0a_8f93, 0x0a_901a);
    weapon_request(pc, cpu, mem, 0x0a_8f80, call)
}

fn request_drop_weapon(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let call = (0x4c_eecc, 0x12, 0x0a_9043, 0x0a_90ca);
    weapon_request(pc, cpu, mem, 0x0a_9030, call)
}

/// Asks to use the vehicle or device named by the argument, for the unit in
/// ESI.
fn unit_request(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    (policy, action, asked, resume): (u32, u32, u32, u32),
) -> Step {
    if pc == entry {
        reserve(cpu, 8);
        push(cpu, mem, cpu.esi)?;
        cpu.edx = logic(cpu, 0);
        return mem.call(cpu, PREDICTED, asked);
    }
    if pc == asked {
        logic8(cpu, cpu.eax as u8);
        if cpu.eax as u8 != 0 {
            cpu.ecx = mem.u32(policy)?;
            cpu.eax = get(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, 0)?;
            push(cpu, mem, 0)?;
            cpu.edx = at(cpu, 0xc);
            push(cpu, mem, cpu.edx)?;
            push(cpu, mem, 2)?;
            put(cpu, mem, 0x14, cpu.eax)?;
            push(cpu, mem, action)?;
            cpu.eax = logic(cpu, u32::MAX);
            put(cpu, mem, 0x1c, cpu.esi)?;
            return mem.call(cpu, QUEUE, resume);
        }
    }
    leave(cpu, mem, 8, 4)
}

fn request_flip_vehicle(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let call = (0x4c_eee0, 0x13, 0x0a_90eb, 0x0a_9117);
    unit_request(pc, cpu, mem, 0x0a_90e0, call)
}

fn request_touch_device(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let call = (0x4c_ef08, 0x15, 0x0a_918b, 0x0a_91b7);
    unit_request(pc, cpu, mem, 0x0a_9180, call)
}

fn request_grenade_release(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_91c0 => {
            reserve(cpu, 0x1c);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = get(cpu, mem, 0x24)?;
            push(cpu, mem, cpu.esi)?;
            cpu.edx = 1;
            return mem.call(cpu, PREDICTED, 0x0a_91d3);
        }
        0x0a_91d3 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.ecx = mem.u32(OBJECTS)?;
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
                cpu.esi = index_of(cpu, cpu.esi);
                cpu.eax = cpu.esi.wrapping_mul(3);
                cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4 + 8))?;
                let grenade = mem.u8(cpu.eax.wrapping_add(0x23c))?;
                set_low(&mut cpu.eax, grenade);
                logic8(cpu, grenade);
                if (grenade as i8) >= 0 {
                    sub_flags(cpu, grenade.into(), 2, 8);
                    if (grenade as i8) < 2 {
                        return release_grenade(cpu, mem);
                    }
                }
            }
        }
        _ => {}
    }
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem, 0x1c, 8)
}

/// Queues the throw from the point at EBX towards the vector at EDI.
fn release_grenade(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(cpu.ebx)?;
    cpu.edx = mem.u32(cpu.ebx.wrapping_add(4))?;
    let value = word(mem, at(cpu, 0x28))?;
    set_low_word(&mut cpu.eax, value);
    put(cpu, mem, 8, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.edi)?;
    put16(cpu, mem, 4, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ebx.wrapping_add(8))?;
    put(cpu, mem, 0xc, cpu.edx)?;
    cpu.edx = mem.u32(cpu.edi.wrapping_add(4))?;
    put(cpu, mem, 0x14, cpu.ecx)?;
    cpu.ecx = mem.u32(0x4c_ef1c)?;
    push(cpu, mem, cpu.ecx)?;
    put(cpu, mem, 0x14, cpu.eax)?;
    cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
    put(cpu, mem, 0x1c, cpu.edx)?;
    cpu.edx = at(cpu, 8);
    push(cpu, mem, cpu.edx)?;
    put(cpu, mem, 0x24, cpu.eax)?;
    push(cpu, mem, 0x1c)?;
    cpu.eax = at(cpu, 0x30);
    for value in [cpu.eax, 1, 0x16] {
        push(cpu, mem, value)?;
    }
    queue_unowned(cpu, mem, 0x0a_924c)
}

fn request_melee_damage(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_9260 => {
            reserve(cpu, 0x24);
            push(cpu, mem, cpu.edi)?;
            cpu.edx = 1;
            return mem.call(cpu, PREDICTED, 0x0a_926e);
        }
        0x0a_926e => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 && melee_target(cpu, mem)? {
                melee_record(cpu, mem)?;
                return mem.call(cpu, QUEUE, 0x0a_932b);
            }
        }
        _ => {}
    }
    leave(cpu, mem, 0x24, 4)
}

/// Whether the hit at ESI is worth reporting: a named target without an
/// entity is not, nor an unnamed one without a surface.
fn melee_target(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = mem.u32(cpu.esi)?;
    cpu.eax = logic(cpu, u32::MAX);
    cmp(cpu, cpu.edx, cpu.eax);
    if cpu.edx == cpu.eax {
        let surface = mem.u32(cpu.esi.wrapping_add(0xc))?;
        cmp(cpu, surface, cpu.eax);
        return Ok(surface != cpu.eax);
    }
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = mem.u32(OBJECTS)?;
    cpu.ebx = mem.u32(cpu.ebx.wrapping_add(0x44))?;
    cpu.ecx = cpu.edx;
    cpu.ecx = index_of(cpu, cpu.ecx);
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(cpu.ecx * 4 + 8))?;
    let entity = mem.u32(cpu.ecx.wrapping_add(0xd4))?;
    cmp(cpu, entity, cpu.eax);
    let none = u8::from(entity == cpu.eax);
    set_low(&mut cpu.ecx, none);
    logic8(cpu, none);
    cpu.ebx = pop(cpu, mem)?;
    Ok(none == 0)
}

fn melee_record(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = get(cpu, mem, 0x28)?;
    put(cpu, mem, 4, cpu.edx)?;
    cpu.edx = logic(cpu, 0);
    for offset in [8, 0xc, 0x10, 0x14] {
        put(cpu, mem, offset, cpu.edx)?;
    }
    cpu.xmm[0] = u128::from(mem.u32(cpu.esi.wrapping_add(0x14))?).to_le_bytes();
    for offset in [0x18, 0x1c, 0x20] {
        put(cpu, mem, offset, cpu.edx)?;
    }
    cpu.edx = mem.u32(cpu.esi.wrapping_add(4))?;
    put(cpu, mem, 8, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(8))?;
    put(cpu, mem, 0xc, cpu.edx)?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0xc))?;
    put(cpu, mem, 0x10, cpu.ecx)?;
    let region = word(mem, cpu.esi.wrapping_add(0x10))?;
    set_low_word(&mut cpu.ecx, region);
    put(cpu, mem, 0x14, cpu.edx)?;
    let byte = mem.u8(cpu.esi.wrapping_add(0x18))?;
    set_low(&mut cpu.edx, byte);
    put16(cpu, mem, 0x18, cpu.ecx)?;
    cpu.ecx = mem.u32(0x4c_ef30)?;
    push(cpu, mem, cpu.ecx)?;
    put8(cpu, mem, 0x24, cpu.edx)?;
    cpu.edx = at(cpu, 0xc);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, 0x1c)?;
    cpu.ecx = at(cpu, 0xc);
    for value in [cpu.ecx, 2, 0x17] {
        push(cpu, mem, value)?;
    }
    put(cpu, mem, 0x18, cpu.edi)?;
    store(cpu, mem, 0x34)
}

fn request_enter_vehicle(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_9340 => {
            reserve(cpu, 8);
            push(cpu, mem, cpu.esi)?;
            cpu.edx = logic(cpu, 0);
            return mem.call(cpu, PREDICTED, 0x0a_934b);
        }
        0x0a_934b => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.eax = get(cpu, mem, 0xc)?;
                cpu.ecx = word(mem, at(cpu, 0x10))? as i16 as u32;
                cpu.edx = mem.u32(0x4c_ef44)?;
                push(cpu, mem, cpu.edx)?;
                put(cpu, mem, 8, cpu.eax)?;
                cpu.eax = at(cpu, 0x14);
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, 4)?;
                put(cpu, mem, 0x1c, cpu.ecx)?;
                cpu.ecx = at(cpu, 0xc);
                for value in [cpu.ecx, 2, 0x18] {
                    push(cpu, mem, value)?;
                }
                cpu.eax = logic(cpu, u32::MAX);
                put(cpu, mem, 0x18, cpu.esi)?;
                return mem.call(cpu, QUEUE, 0x0a_9383);
            }
        }
        _ => {}
    }
    leave(cpu, mem, 8, 8)
}

fn request_exit_vehicle(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_9390 => {
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            cpu.eax = cpu.esi;
            reserve(cpu, 0xc);
            cpu.eax = index_of(cpu, cpu.eax);
            push(cpu, mem, cpu.edi)?;
            cpu.eax = cpu.eax.wrapping_mul(3);
            cpu.edi = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4 + 8))?;
            push(cpu, mem, cpu.esi)?;
            cpu.edx = logic(cpu, 0);
            return mem.call(cpu, PREDICTED, 0x0a_93b3);
        }
        0x0a_93b3 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.eax = mem.u32(cpu.edi.wrapping_add(0x14))?;
                cpu.ecx = word(mem, cpu.edi.wrapping_add(0x1fc))? as i16 as u32;
                cpu.edx = mem.u32(0x4c_ee40)?;
                push(cpu, mem, cpu.edx)?;
                put(cpu, mem, 0x10, cpu.eax)?;
                cpu.eax = at(cpu, 8);
                push(cpu, mem, cpu.eax)?;
                push(cpu, mem, 4)?;
                put(cpu, mem, 0x10, cpu.ecx)?;
                cpu.ecx = at(cpu, 0x14);
                for value in [cpu.ecx, 2, 0xb] {
                    push(cpu, mem, value)?;
                }
                cpu.eax = logic(cpu, u32::MAX);
                put(cpu, mem, 0x20, cpu.esi)?;
                return mem.call(cpu, QUEUE, 0x0a_93ec);
            }
        }
        _ => {}
    }
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem, 0xc, 0)
}

#[cfg(test)]
mod tests;
