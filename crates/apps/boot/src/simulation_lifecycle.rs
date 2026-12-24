//! The simulation world's lifecycle: start and teardown, its views and
//! players, the state machine, authority changes, the update queue, view
//! lookups and creating a collection of entities. Each leaves retail's
//! registers and stack writes, and the status flags as they stand at every
//! call and return. String instructions run forwards.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:simulation_lifecycle";
pub(crate) const NAME: &str = "Simulation lifecycle";

// Globals.
/// Netgame tables by the engine's variant.
const NETGAME_TABLE: u32 = 0x55_e4d0;
/// Four functions run before reading game state.
const READ_HOOKS: u32 = 0x46_e320;
const VIEW_HEAP: u32 = 0x4d_87ec;
const CHANNEL_HEAP: u32 = 0x4d_87f0;
const ALLOCATOR: u32 = 0x4d_87f8;
const FLUSHING: u32 = 0x4c_f778;
const CLAIMING: u32 = 0x4c_f779;
const LOAD_REQUEST: u32 = 0x4c_f784;
const GAME_OPTIONS: u32 = 0x4e_6948;
const PLAYERS: u32 = 0x4e_8c24;
const ENGINE: u32 = 0x4e_9ae8;
const FIXED_TIME_SET: u32 = 0x51_0548;
const FIXED_TIME: u32 = 0x51_054c;
const GAME_LOADED: u32 = 0x51_0ca0;
/// The jump tables of [`initialize_world`] and [`create_player`], by game
/// type from one.
const WORLD_KINDS: u32 = 0x06_8da8;
const SLOT_KINDS: u32 = 0x06_9560;

const INITIALIZE_WORLD: u32 = 0x06_8c00;
const DESTROY_WORLD: u32 = 0x06_8e20;
const REMOVE_VIEWS: u32 = 0x06_93a0;
const CREATE_PLAYER: u32 = 0x06_94c0;
const RECREATE_PLAYERS: u32 = 0x06_a770;
const RESET_QUEUE: u32 = 0x06_ab10;
const DISCONNECT: u32 = 0x06_b040;
const CHANGE_STATE: u32 = 0x06_b160;
const JOINING: u32 = 0x06_b1f0;
const ACTIVE: u32 = 0x06_b2a0;
const HANDOFF: u32 = 0x06_b310;
const LEAVING: u32 = 0x06_b350;
const RELINQUISH: u32 = 0x06_ae20;
const CLAIM: u32 = 0x06_aee0;
const STATE_READ_BEGIN: u32 = 0x06_a860;
const STATE_WRITE_END: u32 = 0x06_aae0;
const CREATE_COLLECTION: u32 = 0x08_a210;
const AUTHORITY_VIEW: u32 = 0x06_acb0;
const CLIENT_VIEW: u32 = 0x06_ace0;
const VIEW_BY_IDENTIFIER: u32 = 0x06_ad40;
const VIEW_BY_CHANNEL: u32 = 0x06_adc0;

// Retail functions the methods call that are not above.
const ITERATOR_NEXT: u32 = 0x06_9470;
const DELETE_PLAYERS: u32 = 0x06_a600;
const DELETE_ACTORS: u32 = 0x06_a6f0;
const RESET_DATABASE: u32 = 0x08_a030;
const ALLOCATE_CREATION: u32 = 0x08_af70;
const ALLOCATE_STATE: u32 = 0x08_b010;
const RESET_EVENTS: u32 = 0x08_93c0;
const RESERVE_ENTITIES: u32 = 0x08_9470;
const PROMOTE_ENTITIES: u32 = 0x08_9a20;
const RELEASE_VIEW_SESSION: u32 = 0x08_5880;
const CLOSE_VIEW: u32 = 0x08_5600;
const FREE_BLOCK: u32 = 0x16_ba40;
const PLAYER_JOINED: u32 = 0x15_5710;
const NEW_PLAYER: u32 = 0x08_4750;
const MILLISECONDS: u32 = 0x33_14b0;
const START_ENGINE: u32 = 0x0d_5560;
const ENGINE_STARTED: u32 = 0x0d_5640;
const RESPAWN_START: u32 = 0x18_5a30;
const NUMBER_PANES: u32 = 0x18_5630;
const NETGAME_START: u32 = 0x16_2060;
const LOAD_SCRIPTS: u32 = 0x19_6470;
const RUN_SCRIPTS: u32 = 0x19_6780;
const FREE_STATE: u32 = 0x12_d520;

const NONE: u32 = u32::MAX;

type Step = Result<TransferAbi, GuestFault>;
type Done = Result<(), GuestFault>;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The offsets after its calls.
    resumes: &'static [u32],
    /// Runs from `pc`, the entry or a resume, to the next call or return.
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
}

const fn method(
    entry: u32,
    len: usize,
    hash: u64,
    resumes: &'static [u32],
    run: fn(u32, &mut CpuAbi, &mut Guest) -> Step,
) -> Method {
    Method {
        entry,
        len,
        hash,
        resumes,
        run,
    }
}

#[rustfmt::skip]
static METHODS: &[Method] = &[
    method(INITIALIZE_WORLD, 421, 0x918e_ae9b_ecb8_65b2,
        &[0x06_8c7b, 0x06_8c9c, 0x06_8cec, 0x06_8d57, 0x06_8d7f, 0x06_8d9b], initialize_world),
    method(DESTROY_WORLD, 258, 0x6cc1_8aa1_5e52_d01e,
        &[0x06_8e2e, 0x06_8e5e, 0x06_8e68, 0x06_8e7f, 0x06_8eb2, 0x06_8ebf, 0x06_8ec6,
          0x06_8efe], destroy_world),
    method(REMOVE_VIEWS, 199, 0xfb20_642b_c36a_6089,
        &[0x06_93c7, 0x06_93ea, 0x06_93f8, 0x06_9411, 0x06_9444, 0x06_9456], remove_views),
    method(CREATE_PLAYER, 160, 0x07f1_94fc_6f5c_faaa,
        &[0x06_9539, 0x06_9559], create_player),
    method(RECREATE_PLAYERS, 116, 0x2b61_55d3_50e6_42e2,
        &[0x06_a77c, 0x06_a7e2], recreate_players),
    method(STATE_READ_BEGIN, 52, 0xc18c_e641_f425_02b1, &[0x06_a874], state_read_begin),
    method(STATE_WRITE_END, 34, 0x959e_235c_5fb1_61fe, &[0x06_aaec], state_write_end),
    method(RESET_QUEUE, 127, 0xf919_34b0_8bc8_479c,
        &[0x06_ab3c, 0x06_ab57], reset_queue),
    method(AUTHORITY_VIEW, 45, 0xbadf_3baf_702a_02b4, &[0x06_acd4], authority_view),
    method(CLIENT_VIEW, 84, 0x86fb_f5c0_5c5c_3b3f,
        &[0x06_ad04, 0x06_ad27], client_view),
    method(VIEW_BY_IDENTIFIER, 119, 0x9d34_5e5a_9fef_c48f,
        &[0x06_ad6a, 0x06_ada8], view_by_identifier),
    method(VIEW_BY_CHANNEL, 84, 0x5df9_a9ec_68a8_0ced,
        &[0x06_ade4, 0x06_ae07], view_by_channel),
    method(RELINQUISH, 177, 0x9f03_e189_15e0_d155,
        &[0x06_ae6b, 0x06_ae9c, 0x06_aebd], relinquish),
    method(CLAIM, 342, 0x30f8_adf0_bcee_8874,
        &[0x06_aefd, 0x06_af15, 0x06_af1b, 0x06_af26, 0x06_af2b, 0x06_af30, 0x06_af35,
          0x06_af51, 0x06_af79, 0x06_af7e, 0x06_afce, 0x06_afe8, 0x06_b00c, 0x06_b028,
          0x06_b02d], claim),
    method(DISCONNECT, 70, 0xefae_8abb_3d65_e0dc,
        &[0x06_b046, 0x06_b06a, 0x06_b082], disconnect),
    method(CHANGE_STATE, 140, 0xe350_c372_1555_72ef,
        &[0x06_b183, 0x06_b1a9, 0x06_b1e4], change_state),
    method(JOINING, 172, 0x96ce_15f5_eb4d_5f4c,
        &[0x06_b213, 0x06_b236, 0x06_b269, 0x06_b291], joining),
    method(ACTIVE, 108, 0x4ad5_6107_ed9d_775d, &[0x06_b2c4, 0x06_b301], active),
    method(HANDOFF, 50, 0xa732_90fe_a2c4_576f, &[0x06_b323, 0x06_b340], handoff),
    method(LEAVING, 36, 0x39f5_4f49_5593_6c52, &[0x06_b372], leaving),
    method(CREATE_COLLECTION, 493, 0x70a8_e5c2_5bd1_48a4,
        &[0x08_a28a, 0x08_a2a6, 0x08_a2c4, 0x08_a39c, 0x08_a3b2, 0x08_a3cf, 0x08_a3e5],
        create_collection),
];

fn set_low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn set_low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// `test` or `cmp` with zero of a byte.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `dec`, which keeps CF.
fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let carry = cpu.eflags & 1;
    let defined = cpu.eflags_defined & 1;
    sub_flags(cpu, a, 1, 32);
    cpu.eflags = cpu.eflags & !1 | carry;
    cpu.eflags_defined = cpu.eflags_defined & !1 | defined;
    a.wrapping_sub(1)
}

/// `imul` that cannot overflow: CF and OF clear, the rest undefined.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    cpu.eflags &= !0x8d5;
    cpu.eflags_defined = cpu.eflags_defined & !0x8d5 | 0x801;
    a.wrapping_mul(b)
}

/// The stack word `at` bytes above ESP.
fn local(cpu: &CpuAbi, at: u32) -> u32 {
    cpu.esp.wrapping_add(at)
}

/// The stack word `at` bytes above ESP, read.
fn arg(cpu: &CpuAbi, mem: &Guest, at: u32) -> Result<u32, GuestFault> {
    mem.u32(local(cpu, at))
}

fn zero_words(mem: &mut Guest, base: u32, offsets: &[u32]) -> Done {
    for &at in offsets {
        mem.set_u32(base.wrapping_add(at), 0)?;
    }
    Ok(())
}

/// Calls `[table + at]`.
fn call_slot(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, at: u32, resume: u32) -> Step {
    let target = mem.u32(table.wrapping_add(at))?;
    mem.call(cpu, target, resume)
}

/// ECX the entity database's memory, EDX the replication manager, EAX a
/// session, the world on the stack. The world's kind follows the game type.
fn initialize_world(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        INITIALIZE_WORLD => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 8)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.ecx = mem.u32(GAME_OPTIONS)?;
            cpu.esi = cpu.edx;
            mem.set_u32(cpu.ebp, cpu.eax)?;
            let game = mem.u8(cpu.ecx.wrapping_add(0xc))? as i8 as u32;
            cpu.edx = dec(cpu, game);
            let kind = match cpu.edx {
                0 => 1,
                1 => 3,
                2 => 2,
                3 => 5,
                4 => 4,
                // Retail jumps unchecked to whatever follows its table.
                index => {
                    let at = WORLD_KINDS.wrapping_add(index.wrapping_mul(4));
                    return Ok(TransferAbi::jump(mem.u32(at)?));
                }
            };
            mem.set_u32(cpu.ebp.wrapping_add(8), kind)?;
            let fixed = mem.u8(FIXED_TIME_SET)?;
            set_low8(&mut cpu.eax, fixed);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = 0;
            sub_flags(cpu, u32::from(fixed), 0, 8);
            let world = cpu.ebp;
            mem.set_u32(world.wrapping_add(0x18), 0)?;
            for byte in [0x24, 0x25, 0x2f, 0x2c] {
                mem.set_u8(world.wrapping_add(byte), 0)?;
            }
            mem.set_u32(world.wrapping_add(0x28), 0)?;
            mem.set_u8(world.wrapping_add(0x2e), 0)?;
            mem.set_u32(world.wrapping_add(0x30), 0)?;
            if fixed == 0 {
                return mem.call(cpu, MILLISECONDS, 0x06_8c7b);
            }
            cpu.eax = mem.u32(FIXED_TIME)?;
            build_world(cpu, mem)
        }
        0x06_8c7b => build_world(cpu, mem),
        0x06_8c9c => build_database(cpu, mem),
        0x06_8cec => {
            set_low8(&mut cpu.ebx, 1);
            mem.set_u8(cpu.edi.wrapping_add(4), 1)?;
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(4))?;
            cpu.ecx = cpu.eax.wrapping_add(0x2048);
            cpu.edx = cpu.eax.wrapping_add(0x2098);
            cpu.eax = add(cpu, cpu.eax, 0xa0ac);
            mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.esi)?;
            mem.set_u32(cpu.eax.wrapping_add(8), cpu.ebp)?;
            mem.set_u32(cpu.eax.wrapping_add(0xc), cpu.ecx)?;
            mem.set_u32(cpu.eax.wrapping_add(0x14), cpu.edx)?;
            mem.set_u32(cpu.ecx.wrapping_add(4), cpu.eax)?;
            mem.set_u8(cpu.eax.wrapping_add(4), 1)?;
            cpu.ebx = 0;
            logic_flags(cpu, 0);
            cpu.esi = NONE;
            logic_flags(cpu, NONE);
            start_queue(cpu, mem)
        }
        0x06_8d57 => clear_world(cpu, mem),
        0x06_8d7f => {
            let fixed = mem.u8(FIXED_TIME_SET)?;
            sub_flags(cpu, u32::from(fixed), cpu.ebx, 8);
            if fixed == cpu.ebx as u8 {
                return mem.call(cpu, MILLISECONDS, 0x06_8d9b);
            }
            cpu.eax = mem.u32(FIXED_TIME)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.set_u32(cpu.ebp.wrapping_add(0x1c), cpu.eax)?;
            cpu.ebp = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
        _ => {
            mem.set_u32(cpu.ebp.wrapping_add(0x1c), cpu.eax)?;
            leave_initialize(cpu, mem)
        }
    }
}

fn build_world(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.ebp.wrapping_add(0x34), cpu.eax)?;
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
    sub_flags(cpu, cpu.eax, 4, 32);
    mem.set_u32(cpu.ebp.wrapping_add(0x38), cpu.ebx)?;
    let mut distributed = cpu.eax == 4;
    if !distributed {
        sub_flags(cpu, cpu.eax, 5, 32);
        distributed = cpu.eax == 5;
    }
    if distributed {
        cpu.ebx = cpu.edi;
        mem.set_u32(cpu.ebp.wrapping_add(4), cpu.edi)?;
        return mem.call(cpu, RESET_EVENTS, 0x06_8c9c);
    }
    cpu.esi = NONE;
    logic_flags(cpu, NONE);
    mem.set_u8(cpu.ebp.wrapping_add(0x11fc), cpu.ebx as u8)?;
    mem.set_u32(cpu.ebp.wrapping_add(0x1200), cpu.esi)?;
    mem.set_u32(cpu.ebp.wrapping_add(0x1204), cpu.ebx)?;
    mem.set_u32(cpu.ebp.wrapping_add(0x1208), cpu.esi)?;
    start_queue(cpu, mem)
}

/// Lays out the event manager and entity database in the block at `+4`.
fn build_database(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = mem.u32(cpu.ebp.wrapping_add(4))?;
    mem.set_u32(cpu.edx.wrapping_add(0x2048), cpu.edx)?;
    cpu.ebx = 0;
    zero_words(mem, cpu.edx, &[0x204c, 0x2050])?;
    cpu.eax = 0;
    logic_flags(cpu, 0);
    cpu.edi = cpu.edx.wrapping_add(0x2054);
    cpu.ecx = 0xf;
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, 0)?;
        cpu.edi = cpu.edi.wrapping_add(4);
        cpu.ecx -= 1;
    }
    zero_words(mem, cpu.edx, &[0x2090, 0x2094])?;
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(4))?;
    cpu.edi = cpu.eax.wrapping_add(0x2098);
    mem.set_u8(cpu.edi.wrapping_add(5), 0)?;
    mem.set_u32(cpu.edi.wrapping_add(8), cpu.ebp)?;
    mem.set_u32(cpu.edi.wrapping_add(0xc), cpu.eax)?;
    mem.set_u32(cpu.edi.wrapping_add(0x10), cpu.esi)?;
    cpu.ebx = cpu.edi;
    mem.set_u32(cpu.eax, cpu.edi)?;
    mem.call(cpu, RESET_DATABASE, 0x06_8cec)
}

fn start_queue(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let kind = mem.u32(cpu.ebp.wrapping_add(8))?;
    sub_flags(cpu, kind, 3, 32);
    if kind != 3 {
        return clear_world(cpu, mem);
    }
    push(cpu, mem, cpu.ebp)?;
    for field in [0x1214, 0x1218, 0x121c] {
        mem.set_u32(cpu.ebp.wrapping_add(field), cpu.ebx)?;
    }
    mem.call(cpu, RESET_QUEUE, 0x06_8d57)
}

/// Empties the views and moves to the first state.
fn clear_world(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = 0;
    cpu.ecx = 0xf;
    cpu.edi = cpu.ebp.wrapping_add(0x40);
    mem.set_u32(cpu.ebp.wrapping_add(0x3c), cpu.ebx)?;
    while cpu.ecx != 0 {
        mem.set_u32(cpu.edi, 0)?;
        cpu.edi = cpu.edi.wrapping_add(4);
        cpu.ecx -= 1;
    }
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x18))?;
    mem.set_u32(cpu.ebp.wrapping_add(0x14), cpu.esi)?;
    cpu.esi = 2;
    sub_flags(cpu, cpu.eax, cpu.esi, 32);
    mem.set_u8(cpu.ebp.wrapping_add(0xc), cpu.ebx as u8)?;
    if cpu.eax == cpu.esi {
        return leave_initialize(cpu, mem);
    }
    cpu.eax = cpu.ebp;
    mem.call(cpu, CHANGE_STATE, 0x06_8d7f)
}

fn leave_initialize(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = pop(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// Puts a channel object's vtables back to its bases' before its free.
fn restore_vtables(mem: &mut Guest, object: u32) -> Done {
    for (at, table) in [
        (0x5098, 0x45_0c94),
        (0x5070, 0x45_0d1c),
        (0x30, 0x45_0cd0),
        (4, 0x45_0cf4),
    ] {
        mem.set_u32(object.wrapping_add(at), table)?;
    }
    Ok(())
}

/// The world on the stack.
fn destroy_world(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        DESTROY_WORLD => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.ebp;
            mem.call(cpu, DISCONNECT, 0x06_8e2e)
        }
        0x06_8e2e => {
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x3c))?;
            cpu.ebx = 0;
            sub_flags(cpu, cpu.eax, 0, 32);
            if cpu.eax as i32 <= 0 {
                return destroy_records(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            destroy_next(cpu, mem)
        }
        0x06_8e5e => destroy_close(cpu, mem),
        0x06_8e68 => destroy_cleared(cpu, mem),
        0x06_8e7f => {
            sub_flags(cpu, cpu.esi, cpu.ebx, 32);
            if cpu.esi == cpu.ebx {
                return destroy_after(cpu, mem);
            }
            cpu.edx = mem.u32(CHANNEL_HEAP)?;
            cpu.eax = cpu.edi;
            restore_vtables(mem, cpu.esi)?;
            mem.call(cpu, FREE_BLOCK, 0x06_8eb2)
        }
        0x06_8eb2 => destroy_after(cpu, mem),
        0x06_8ebf => {
            cpu.eax = cpu.ebp;
            mem.call(cpu, DELETE_ACTORS, 0x06_8ec6)
        }
        0x06_8ec6 => {
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(8))?;
            sub_flags(cpu, cpu.eax, 4, 32);
            if cpu.eax != 4 {
                sub_flags(cpu, cpu.eax, 5, 32);
                if cpu.eax != 5 {
                    return leave_destroy(cpu, mem);
                }
            }
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(4))?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xa0b8))?;
            cpu.eax = add(cpu, cpu.eax, 0xa0ac);
            mem.set_u32(cpu.ecx.wrapping_add(4), cpu.ebx)?;
            for field in [8, 0xc, 0x10] {
                mem.set_u32(cpu.eax.wrapping_add(field), cpu.ebx)?;
            }
            mem.set_u8(cpu.eax.wrapping_add(4), cpu.ebx as u8)?;
            cpu.ebx = mem.u32(cpu.ebp.wrapping_add(4))?;
            cpu.ebx = add(cpu, cpu.ebx, 0x2098);
            mem.call(cpu, RESET_DATABASE, 0x06_8efe)
        }
        _ => {
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(0xc))?;
            cpu.eax = 0;
            mem.set_u32(cpu.edx, 0)?;
            mem.set_u8(cpu.ebx.wrapping_add(4), 0)?;
            zero_words(mem, cpu.ebx, &[8, 0xc, 0x10])?;
            cpu.ebx = 0;
            logic_flags(cpu, 0);
            leave_destroy(cpu, mem)
        }
    }
}

/// Takes the last view in the count at `+0x3c`.
fn destroy_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x3c))?;
    let slot = cpu
        .ebp
        .wrapping_add(cpu.eax.wrapping_mul(4))
        .wrapping_add(0x3c);
    cpu.edi = mem.u32(slot)?;
    sub_flags(cpu, cpu.edi, cpu.ebx, 32);
    if cpu.edi == cpu.ebx {
        return destroy_after(cpu, mem);
    }
    let kind = mem.u16(cpu.edi.wrapping_add(2))?;
    sub_flags(cpu, u32::from(kind), cpu.ebx, 16);
    if kind == cpu.ebx as u16 {
        return destroy_release(cpu, mem);
    }
    let session = mem.u32(cpu.edi.wrapping_add(0x24))?;
    sub_flags(cpu, session, NONE, 32);
    if session != NONE {
        cpu.esi = cpu.edi;
        return mem.call(cpu, RELEASE_VIEW_SESSION, 0x06_8e5e);
    }
    destroy_close(cpu, mem)
}

fn destroy_close(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let channel = mem.u32(cpu.edi.wrapping_add(0xc))?;
    sub_flags(cpu, channel, cpu.ebx, 32);
    if channel != cpu.ebx {
        return mem.call(cpu, CLOSE_VIEW, 0x06_8e68);
    }
    destroy_cleared(cpu, mem)
}

fn destroy_cleared(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u16(cpu.edi.wrapping_add(2), cpu.ebx as u16)?;
    destroy_release(cpu, mem)
}

fn destroy_release(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = mem.u32(cpu.edi.wrapping_add(8))?;
    cpu.edi = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.edx = mem.u32(VIEW_HEAP)?;
    cpu.eax = cpu.edi;
    mem.call(cpu, FREE_BLOCK, 0x06_8e7f)
}

fn destroy_after(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let count = mem.u32(cpu.ebp.wrapping_add(0x3c))?;
    sub_flags(cpu, count, cpu.ebx, 32);
    if count as i32 > cpu.ebx as i32 {
        return destroy_next(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    destroy_records(cpu, mem)
}

fn destroy_records(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = cpu.ebp;
    mem.call(cpu, DELETE_PLAYERS, 0x06_8ebf)
}

fn leave_destroy(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    for field in [0, 4, 8] {
        mem.set_u32(cpu.ebp.wrapping_add(field), cpu.ebx)?;
    }
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The world on the stack: closes every view.
fn remove_views(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        REMOVE_VIEWS => {
            sub_flags(cpu, cpu.esp, 0xc, 32);
            cpu.esp = cpu.esp.wrapping_sub(0xc);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = arg(cpu, mem, 0x18)?;
            cpu.eax = local(cpu, 8);
            push(cpu, mem, cpu.eax)?;
            cpu.esi = local(cpu, 0x10);
            mem.set_u32(local(cpu, 0x10), NONE)?;
            mem.set_u32(local(cpu, 0x14), 0)?;
            mem.call(cpu, ITERATOR_NEXT, 0x06_93c7)
        }
        0x06_93c7 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return leave_removal(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            remove_view(cpu, mem)
        }
        0x06_93ea => remove_close(cpu, mem),
        0x06_93f8 => remove_cleared(cpu, mem),
        0x06_9411 => {
            logic_flags(cpu, cpu.ebx);
            if cpu.ebx == 0 {
                return remove_next(cpu, mem);
            }
            cpu.edx = mem.u32(CHANNEL_HEAP)?;
            cpu.eax = cpu.esi;
            restore_vtables(mem, cpu.ebx)?;
            mem.call(cpu, FREE_BLOCK, 0x06_9444)
        }
        0x06_9444 => remove_next(cpu, mem),
        _ => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff != 0 {
                return remove_view(cpu, mem);
            }
            cpu.ebx = pop(cpu, mem)?;
            leave_removal(cpu, mem)
        }
    }
}

fn remove_view(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = arg(cpu, mem, 0xc)?;
    logic_flags(cpu, cpu.esi);
    if cpu.esi == 0 {
        return remove_next(cpu, mem);
    }
    let kind = mem.u16(cpu.esi.wrapping_add(2))?;
    sub_flags(cpu, u32::from(kind), 0, 16);
    if kind == 0 {
        return remove_release(cpu, mem);
    }
    let session = mem.u32(cpu.esi.wrapping_add(0x24))?;
    sub_flags(cpu, session, NONE, 32);
    if session != NONE {
        return mem.call(cpu, RELEASE_VIEW_SESSION, 0x06_93ea);
    }
    remove_close(cpu, mem)
}

fn remove_close(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0xc))?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        cpu.edi = cpu.esi;
        return mem.call(cpu, CLOSE_VIEW, 0x06_93f8);
    }
    remove_cleared(cpu, mem)
}

fn remove_cleared(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u16(cpu.esi.wrapping_add(2), 0)?;
    remove_release(cpu, mem)
}

fn remove_release(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = mem.u32(cpu.esi.wrapping_add(8))?;
    cpu.esi = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.edx = mem.u32(VIEW_HEAP)?;
    cpu.eax = cpu.esi;
    mem.call(cpu, FREE_BLOCK, 0x06_9411)
}

fn remove_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = arg(cpu, mem, 0x1c)?;
    cpu.ecx = local(cpu, 0xc);
    push(cpu, mem, cpu.ecx)?;
    cpu.esi = local(cpu, 0x14);
    mem.call(cpu, ITERATOR_NEXT, 0x06_9456)
}

fn leave_removal(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 4)
}

/// The world and a player datum on the stack: fills the player's slot, its
/// flags by game type and controller.
fn create_player(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CREATE_PLAYER => {
            cpu.eax = mem.u32(PLAYERS)?;
            cpu.ecx = mem.u32(GAME_OPTIONS)?;
            cpu.edx = mem.u8(cpu.ecx.wrapping_add(0xc))? as i8 as u32;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = arg(cpu, mem, 0xc)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.eax.wrapping_add(0x44))?;
            cpu.ebx &= 0xffff;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = (cpu.ebx * 0x21c).wrapping_add(cpu.esi);
            let controller = mem.u16(cpu.edi.wrapping_add(0x28))?;
            set_low16(&mut cpu.esi, controller);
            sub_flags(cpu, cpu.esi, NONE, 16);
            let local_player = controller != 0xffff;
            set_low8(&mut cpu.eax, u8::from(local_player));
            cpu.edx = dec(cpu, cpu.edx);
            match cpu.edx {
                0 => cpu.ebp = 0,
                1 | 2 => {
                    cpu.ecx = if local_player { 0 } else { 3 };
                    cpu.ebp = cpu.ecx;
                }
                3 => {
                    cpu.edx = if local_player { 1 } else { 5 };
                    cpu.ebp = cpu.edx;
                }
                4 => {
                    cpu.ecx = if local_player { 0 } else { 4 };
                    cpu.ebp = cpu.ecx;
                }
                // Retail jumps unchecked past its table.
                index => {
                    let at = SLOT_KINDS.wrapping_add(index.wrapping_mul(4));
                    return Ok(TransferAbi::jump(mem.u32(at)?));
                }
            }
            logic8(cpu, u8::from(local_player));
            if local_player {
                cpu.eax = cpu.esi as u16 as i16 as u32;
                return mem.call(cpu, PLAYER_JOINED, 0x06_9539);
            }
            fill_player(cpu, mem)
        }
        0x06_9539 => fill_player(cpu, mem),
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 8)
        }
    }
}

fn fill_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, 0x18)?;
    cpu.esi = arg(cpu, mem, 0x14)?;
    push(cpu, mem, cpu.ebp)?;
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = imul(cpu, cpu.ebx, 0x88);
    cpu.edx = cpu.edi.wrapping_add(0x14);
    cpu.ecx = cpu.edi.wrapping_add(4);
    cpu.eax = cpu.ebx.wrapping_add(cpu.esi).wrapping_add(0x7c);
    mem.call(cpu, NEW_PLAYER, 0x06_9559)
}

/// The world on the stack: creates each live player again.
fn recreate_players(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == RECREATE_PLAYERS {
        cpu.eax = arg(cpu, mem, 4)?;
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        return mem.call(cpu, DELETE_PLAYERS, 0x06_a77c);
    }
    if pc == 0x06_a77c {
        cpu.edi = mem.u32(PLAYERS)?;
        cpu.esi = NONE;
    }
    loop {
        cpu.eax = cpu.esi.wrapping_add(1);
        logic_flags(cpu, cpu.eax);
        if (cpu.eax as i32) < 0 {
            break;
        }
        cpu.esi = mem.u32(cpu.edi.wrapping_add(0x38))?;
        sub_flags(cpu, cpu.eax, cpu.esi, 32);
        if cpu.eax as i32 >= cpu.esi as i32 {
            break;
        }
        if !next_live(cpu, mem)? {
            break;
        }
        sub_flags(cpu, cpu.eax, NONE, 32);
        if cpu.eax == NONE {
            break;
        }
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x24))?;
        cpu.edx = mem.u32(cpu.edi.wrapping_add(0x44))?;
        cpu.ecx = cpu.ecx.wrapping_mul(cpu.eax).wrapping_add(cpu.edx);
        cpu.edx = mem.u16(cpu.ecx)? as i16 as u32;
        cpu.edx = cpu.edx << 0x10 | cpu.eax;
        cpu.esi = cpu.eax;
        let skip = mem.u8(cpu.ecx.wrapping_add(2))? & 2;
        logic8(cpu, skip);
        if skip == 0 {
            push(cpu, mem, cpu.edx)?;
            cpu.edx = arg(cpu, mem, 0x14)?;
            push(cpu, mem, cpu.edx)?;
            return mem.call(cpu, CREATE_PLAYER, 0x06_a7e2);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// The next index from EAX set in the bit vector, below ESI.
fn next_live(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.edx = mem.u32(cpu.edi.wrapping_add(0x48))?;
    loop {
        cpu.ecx = cpu.eax & 0x1f;
        cpu.ebp = 1 << cpu.ecx;
        cpu.ecx = (cpu.eax as i32 >> 5) as u32;
        let at = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
        let bit = mem.u32(at)? & cpu.ebp;
        logic_flags(cpu, bit);
        if bit != 0 {
            return Ok(true);
        }
        cpu.eax = cpu.eax.wrapping_add(1);
        sub_flags(cpu, cpu.eax, cpu.esi, 32);
        if cpu.eax as i32 >= cpu.esi as i32 {
            return Ok(false);
        }
    }
}

/// The world and a size out pointer on the stack.
fn state_read_begin(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == STATE_READ_BEGIN {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.esi = READ_HOOKS;
        cpu.edi = 4;
    } else {
        cpu.esi = add(cpu, cpu.esi, 4);
        cpu.edi = dec(cpu, cpu.edi);
    }
    if pc == STATE_READ_BEGIN || cpu.edi != 0 {
        push(cpu, mem, 0)?;
        return call_slot(cpu, mem, cpu.esi, 0, 0x06_a874);
    }
    cpu.eax = arg(cpu, mem, 0xc)?;
    cpu.ecx = arg(cpu, mem, 0x10)?;
    cpu.edi = pop(cpu, mem)?;
    mem.set_u8(cpu.eax.wrapping_add(0x11fc), 1)?;
    mem.set_u32(cpu.ecx, 0x3f_e000)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

/// EDI the world: frees the state buffer.
fn state_write_end(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == STATE_WRITE_END {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.edi.wrapping_add(0x1204))?;
        return mem.call(cpu, FREE_STATE, 0x06_aaec);
    }
    mem.set_u32(cpu.edi.wrapping_add(0x1204), 0)?;
    mem.set_u32(cpu.edi.wrapping_add(0x1200), NONE)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// The world on the stack: frees the queued updates.
fn reset_queue(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        RESET_QUEUE => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 8)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.ebp.wrapping_add(0x1218))?;
            cpu.eax = 0;
            sub_flags(cpu, cpu.esi, 0, 32);
            if cpu.esi == 0 {
                return empty_queue(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            free_update(cpu, mem)
        }
        0x06_ab3c => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                mem.set_u32(local(cpu, 0x14), NONE)?;
            }
            cpu.edi = mem.u32(ALLOCATOR)?;
            cpu.ecx = mem.u32(cpu.edi)?;
            cpu.edx = mem.u32(cpu.ecx)?;
            push(cpu, mem, NONE)?;
            push(cpu, mem, cpu.esi)?;
            call_slot(cpu, mem, cpu.edx, 0, 0x06_ab57)
        }
        _ => {
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.ecx = dec(cpu, cpu.ecx);
            logic_flags(cpu, cpu.ebx);
            mem.set_u32(cpu.edi.wrapping_add(4), cpu.ecx)?;
            cpu.esi = cpu.ebx;
            if cpu.ebx != 0 {
                return free_update(cpu, mem);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.eax = 0;
            logic_flags(cpu, 0);
            cpu.ebx = pop(cpu, mem)?;
            empty_queue(cpu, mem)
        }
    }
}

fn free_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(ALLOCATOR)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.ebx = mem.u32(cpu.esi.wrapping_add(0x4048))?;
    cpu.eax = local(cpu, 0x14);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.esi)?;
    call_slot(cpu, mem, cpu.edx, 4, 0x06_ab3c)
}

fn empty_queue(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    for field in [0x1218, 0x121c, 0x1214] {
        mem.set_u32(cpu.ebp.wrapping_add(field), cpu.eax)?;
    }
    mem.set_u32(cpu.ebp.wrapping_add(0x1210), NONE)?;
    mem.set_u32(cpu.ebp.wrapping_add(0x120c), cpu.eax)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// EAX the world: EAX its first view of type 1 or 3.
fn authority_view(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == AUTHORITY_VIEW {
        cpu.esp = cpu.esp.wrapping_sub(0xc);
        cpu.eax = 0;
        logic_flags(cpu, 0);
        push(cpu, mem, cpu.esi)?;
        mem.set_u32(local(cpu, 4), 0)?;
        mem.set_u32(local(cpu, 0xc), 0)?;
        cpu.eax = local(cpu, 4);
        push(cpu, mem, cpu.eax)?;
        cpu.esi = local(cpu, 0xc);
        mem.set_u32(local(cpu, 0xc), 0xa)?;
        return mem.call(cpu, ITERATOR_NEXT, 0x06_acd4);
    }
    cpu.eax = arg(cpu, mem, 4)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// EAX the world, EBX the value at `field`: EAX the matching view of a type
/// in `mask`, or zero.
fn view_where(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    start: bool,
    mask: u32,
    field: u32,
    resumes: [u32; 2],
) -> Step {
    if start {
        cpu.esp = cpu.esp.wrapping_sub(0xc);
        push(cpu, mem, cpu.ebp)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = cpu.eax;
        cpu.eax = local(cpu, 0xc);
        cpu.ebp = 0;
        logic_flags(cpu, 0);
        push(cpu, mem, cpu.eax)?;
        cpu.esi = local(cpu, 0x14);
        mem.set_u32(local(cpu, 0x14), mask)?;
        mem.set_u32(local(cpu, 0x18), 0)?;
        return mem.call(cpu, ITERATOR_NEXT, resumes[0]);
    }
    logic8(cpu, cpu.eax as u8);
    let mut found = false;
    if cpu.eax & 0xff != 0 {
        cpu.eax = arg(cpu, mem, 0xc)?;
        let value = mem.u32(cpu.eax.wrapping_add(field))?;
        sub_flags(cpu, value, cpu.ebx, 32);
        found = value == cpu.ebx;
        if !found {
            cpu.ecx = local(cpu, 0xc);
            push(cpu, mem, cpu.ecx)?;
            cpu.esi = local(cpu, 0x14);
            return mem.call(cpu, ITERATOR_NEXT, resumes[1]);
        }
    }
    if !found {
        cpu.eax = cpu.ebp;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0xc);
    mem.ret(cpu, 0)
}

/// EAX the world, EBX a machine index.
fn client_view(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let resumes = [0x06_ad04, 0x06_ad27];
    view_where(cpu, mem, pc == CLIENT_VIEW, 0x14, 0x1c, resumes)
}

/// EAX the world, EBX a channel.
fn view_by_channel(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let resumes = [0x06_ade4, 0x06_ae07];
    view_where(cpu, mem, pc == VIEW_BY_CHANNEL, NONE, 0x3c, resumes)
}

/// The world on the stack, EBX a six-byte identifier.
fn view_by_identifier(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == VIEW_BY_IDENTIFIER {
        sub_flags(cpu, cpu.esp, 0x10, 32);
        cpu.esp = cpu.esp.wrapping_sub(0x10);
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = arg(cpu, mem, 0x18)?;
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, cpu.edi)?;
        cpu.eax = local(cpu, 0x20);
        push(cpu, mem, cpu.eax)?;
        cpu.esi = local(cpu, 0x18);
        cpu.edi = cpu.ebp;
        mem.set_u32(local(cpu, 0x18), 0x14)?;
        mem.set_u32(local(cpu, 0x1c), 0)?;
        return mem.call(cpu, ITERATOR_NEXT, 0x06_ad6a);
    }
    logic8(cpu, cpu.eax as u8);
    let mut found = false;
    if cpu.eax & 0xff != 0 {
        cpu.eax = arg(cpu, mem, 0x20)?;
        cpu.ecx = cpu.eax.wrapping_add(0x14);
        cpu.edx = mem.u32(cpu.ecx)?;
        let tail = mem.u16(cpu.ecx.wrapping_add(4))?;
        set_low16(&mut cpu.ecx, tail);
        mem.set_u32(local(cpu, 0xc), cpu.edx)?;
        mem.set_u16(local(cpu, 0x10), tail)?;
        cpu.ecx = 3;
        cpu.edi = cpu.ebx;
        cpu.esi = local(cpu, 0xc);
        cpu.edx = 0;
        logic_flags(cpu, 0);
        found = true;
        while found && cpu.ecx != 0 {
            let (a, b) = (mem.u16(cpu.esi)?, mem.u16(cpu.edi)?);
            cpu.esi = cpu.esi.wrapping_add(2);
            cpu.edi = cpu.edi.wrapping_add(2);
            cpu.ecx -= 1;
            sub_flags(cpu, u32::from(a), u32::from(b), 16);
            found = a == b;
        }
        if !found {
            cpu.eax = local(cpu, 0x20);
            push(cpu, mem, cpu.eax)?;
            cpu.esi = local(cpu, 0x18);
            cpu.edi = cpu.ebp;
            return mem.call(cpu, ITERATOR_NEXT, 0x06_ada8);
        }
    }
    if !found {
        cpu.eax = 0;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 4)
}

/// ESI the world: rebuilds it as a client of another authority.
fn relinquish(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        RELINQUISH => {
            cpu.esp = cpu.esp.wrapping_sub(0x14);
            cpu.eax = mem.u32(cpu.esi.wrapping_add(8))?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(cpu.esi)?;
            let kind = cpu.eax;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x14))?;
            sub_flags(cpu, kind, 2, 32);
            cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
            push(cpu, mem, cpu.edi)?;
            cpu.ebx = u32::from(kind != 2);
            cpu.edi = cpu.esi.wrapping_add(0xd);
            mem.set_u32(local(cpu, 0x10), cpu.eax)?;
            cpu.edx = cpu.edi;
            cpu.eax = mem.u32(cpu.edx)?;
            mem.set_u32(local(cpu, 0x14), cpu.ecx)?;
            let tail = mem.u16(cpu.edx.wrapping_add(4))?;
            set_low16(&mut cpu.ecx, tail);
            let flag = mem.u8(cpu.esi.wrapping_add(0x2f))?;
            set_low8(&mut cpu.edx, flag);
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = cpu.ebx * 2 + 2;
            mem.set_u32(local(cpu, 0x1c), cpu.eax)?;
            mem.set_u16(local(cpu, 0x20), tail)?;
            mem.set_u8(local(cpu, 0x13), flag)?;
            mem.call(cpu, DESTROY_WORLD, 0x06_ae6b)
        }
        0x06_ae6b => {
            let loaded = mem.u8(GAME_LOADED)?;
            set_low8(&mut cpu.eax, loaded);
            logic8(cpu, loaded);
            if loaded != 0 {
                mem.set_u8(GAME_LOADED, 0)?;
            }
            cpu.eax = mem.u32(GAME_OPTIONS)?;
            cpu.ecx = arg(cpu, mem, 0x10)?;
            mem.set_u8(cpu.eax.wrapping_add(0xc), cpu.ebx as u8)?;
            cpu.edx = mem.u32(LOAD_REQUEST)?;
            push(cpu, mem, cpu.esi)?;
            cpu.eax = cpu.ebp;
            mem.set_u8(FLUSHING, 0)?;
            mem.call(cpu, INITIALIZE_WORLD, 0x06_ae9c)
        }
        0x06_ae9c => {
            cpu.ecx = arg(cpu, mem, 0x18)?;
            let tail = mem.u16(local(cpu, 0x1c))?;
            set_low16(&mut cpu.edx, tail);
            cpu.eax = arg(cpu, mem, 0x14)?;
            mem.set_u32(cpu.edi, cpu.ecx)?;
            set_low8(&mut cpu.ebx, 1);
            push(cpu, mem, cpu.esi)?;
            mem.set_u16(cpu.edi.wrapping_add(4), tail)?;
            mem.set_u8(cpu.esi.wrapping_add(0xc), 1)?;
            mem.set_u32(cpu.esi.wrapping_add(0x14), cpu.eax)?;
            mem.call(cpu, RECREATE_PLAYERS, 0x06_aebd)
        }
        _ => {
            let flag = mem.u8(local(cpu, 0xf))?;
            set_low8(&mut cpu.eax, flag);
            logic8(cpu, flag);
            set_low8(&mut cpu.eax, cpu.ebx as u8);
            if flag != 0 {
                mem.set_u8(cpu.esi.wrapping_add(0x2f), cpu.ebx as u8)?;
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            cpu.esp = add(cpu, cpu.esp, 0x14);
            mem.ret(cpu, 0)
        }
    }
}

/// EAX the world: takes over as the simulation's authority.
fn claim(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CLAIM => {
            cpu.esp = cpu.esp.wrapping_sub(0x10);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(8))?;
            set_low8(&mut cpu.eax, 0);
            sub_flags(cpu, cpu.ecx, 3, 32);
            cpu.ecx = cpu.ecx.wrapping_sub(3);
            push(cpu, mem, cpu.edi)?;
            if cpu.ecx == 0 {
                return claim_synchronous(cpu, mem);
            }
            cpu.edi = cpu.esi;
            mem.call(cpu, DISCONNECT, 0x06_aefd)
        }
        0x06_aefd => {
            cpu.eax = mem.u32(GAME_OPTIONS)?;
            mem.set_u32(cpu.esi.wrapping_add(8), 4)?;
            mem.set_u8(cpu.eax.wrapping_add(0xc), 5)?;
            cpu.ebx = mem.u32(cpu.esi.wrapping_add(4))?;
            mem.call(cpu, PROMOTE_ENTITIES, 0x06_af15)
        }
        0x06_af15 => {
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, RECREATE_PLAYERS, 0x06_af1b)
        }
        0x06_af1b => {
            cpu.ebx = 1;
            push(cpu, mem, cpu.ebx)?;
            mem.call(cpu, START_ENGINE, 0x06_af26)
        }
        0x06_af26 => mem.call(cpu, ENGINE_STARTED, 0x06_af2b),
        0x06_af2b => mem.call(cpu, RESPAWN_START, 0x06_af30),
        0x06_af30 => mem.call(cpu, NUMBER_PANES, 0x06_af35),
        0x06_af35 => {
            cpu.ecx = mem.u32(ENGINE)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xc14))?;
            cpu.eax = mem.u32(NETGAME_TABLE.wrapping_add(cpu.edx.wrapping_mul(4)))?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax != 0 {
                return mem.call(cpu, NETGAME_START, 0x06_af51);
            }
            claim_scripts(cpu, mem)
        }
        0x06_af51 => claim_scripts(cpu, mem),
        0x06_af79 => mem.call(cpu, RUN_SCRIPTS, 0x06_af7e),
        0x06_af7e => claimed(cpu, mem),
        0x06_afce => {
            cpu.ecx = mem.u32(GAME_OPTIONS)?;
            mem.set_u8(cpu.ecx.wrapping_add(0xc), 3)?;
            cpu.edx = mem.u32(LOAD_REQUEST)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.ebx;
            cpu.eax = cpu.ebp;
            mem.call(cpu, INITIALIZE_WORLD, 0x06_afe8)
        }
        0x06_afe8 => {
            cpu.edx = arg(cpu, mem, 0x18)?;
            let tail = mem.u16(local(cpu, 0x1c))?;
            set_low16(&mut cpu.eax, tail);
            cpu.ecx = arg(cpu, mem, 0x14)?;
            mem.set_u32(cpu.edi, cpu.edx)?;
            cpu.ebx = 1;
            push(cpu, mem, cpu.esi)?;
            mem.set_u16(cpu.edi.wrapping_add(4), tail)?;
            mem.set_u8(cpu.esi.wrapping_add(0xc), 1)?;
            mem.set_u32(cpu.esi.wrapping_add(0x14), cpu.ecx)?;
            mem.call(cpu, RECREATE_PLAYERS, 0x06_b00c)
        }
        0x06_b00c => {
            let flag = mem.u8(local(cpu, 0x13))?;
            set_low8(&mut cpu.eax, flag);
            logic8(cpu, flag);
            cpu.ebp = pop(cpu, mem)?;
            if flag != 0 {
                mem.set_u8(cpu.esi.wrapping_add(0x2f), cpu.ebx as u8)?;
            }
            push(cpu, mem, 0)?;
            cpu.eax = cpu.esi;
            mem.set_u8(CLAIMING, 0)?;
            mem.call(cpu, JOINING, 0x06_b028)
        }
        0x06_b028 => mem.call(cpu, ACTIVE, 0x06_b02d),
        _ => {
            set_low8(&mut cpu.eax, cpu.ebx as u8);
            leave_claim(cpu, mem)
        }
    }
}

fn claim_scripts(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(ENGINE)?;
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xc14))?;
    cpu.eax = mem.u32(NETGAME_TABLE.wrapping_add(cpu.ecx.wrapping_mul(4)))?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax != 0 {
        mem.set_u8(GAME_LOADED, cpu.ebx as u8)?;
        mem.set_u8(GAME_LOADED + 1, 0)?;
        return mem.call(cpu, LOAD_SCRIPTS, 0x06_af79);
    }
    claimed(cpu, mem)
}

fn claimed(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low8(&mut cpu.eax, cpu.ebx as u8);
    mem.set_u8(CLAIMING, 0)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 0)
}

/// A synchronous world claims by rebuilding itself, unless it is reading
/// state.
fn claim_synchronous(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let reading = mem.u32(cpu.esi.wrapping_add(0x1200))? != NONE;
    set_low8(&mut cpu.ecx, u8::from(reading));
    logic8(cpu, u8::from(reading));
    if reading {
        return leave_claim(cpu, mem);
    }
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x14))?;
    cpu.ebx = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.edi = cpu.esi.wrapping_add(0xd);
    cpu.eax = cpu.edi;
    cpu.ecx = mem.u32(cpu.eax)?;
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(cpu.esi)?;
    mem.set_u32(local(cpu, 0x14), cpu.edx)?;
    let tail = mem.u16(cpu.eax.wrapping_add(4))?;
    set_low16(&mut cpu.edx, tail);
    let flag = mem.u8(cpu.esi.wrapping_add(0x2f))?;
    set_low8(&mut cpu.eax, flag);
    push(cpu, mem, cpu.esi)?;
    mem.set_u32(local(cpu, 0x1c), cpu.ecx)?;
    mem.set_u16(local(cpu, 0x20), tail)?;
    mem.set_u8(local(cpu, 0x17), flag)?;
    mem.call(cpu, DESTROY_WORLD, 0x06_afce)
}

fn leave_claim(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x10);
    mem.ret(cpu, 0)
}

/// EDI the world.
fn disconnect(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        DISCONNECT => {
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, REMOVE_VIEWS, 0x06_b046)
        }
        0x06_b046 => {
            cpu.eax = mem.u32(cpu.edi.wrapping_add(0x18))?;
            sub_flags(cpu, cpu.eax, 4, 32);
            let mut live = false;
            if cpu.eax as i32 >= 4 {
                sub_flags(cpu, cpu.eax, 6, 32);
                live = cpu.eax as i32 <= 6;
            }
            if !live {
                sub_flags(cpu, cpu.eax, 3, 32);
                live = cpu.eax == 3;
            }
            if live {
                sub_flags(cpu, cpu.eax, 2, 32);
                if cpu.eax != 2 {
                    push(cpu, mem, cpu.esi)?;
                    cpu.esi = 2;
                    cpu.eax = cpu.edi;
                    return mem.call(cpu, CHANGE_STATE, 0x06_b06a);
                }
            }
            mem.ret(cpu, 0)
        }
        0x06_b06a => {
            let fixed = mem.u8(FIXED_TIME_SET)?;
            set_low8(&mut cpu.eax, fixed);
            logic8(cpu, fixed);
            cpu.esi = pop(cpu, mem)?;
            if fixed == 0 {
                return mem.call(cpu, MILLISECONDS, 0x06_b082);
            }
            cpu.eax = mem.u32(FIXED_TIME)?;
            mem.set_u32(cpu.edi.wrapping_add(0x1c), cpu.eax)?;
            mem.ret(cpu, 0)
        }
        _ => {
            mem.set_u32(cpu.edi.wrapping_add(0x1c), cpu.eax)?;
            mem.ret(cpu, 0)
        }
    }
}

/// Whether the world at EDI is writing state to a joining machine.
fn writing_state(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax == 0 {
        return Ok(false);
    }
    sub_flags(cpu, cpu.eax, 3, 32);
    if cpu.eax != 3 {
        sub_flags(cpu, cpu.eax, 5, 32);
        if cpu.eax != 5 {
            return Ok(false);
        }
    }
    sub_flags(cpu, cpu.eax, 4, 32);
    sub_flags(cpu, cpu.eax, 5, 32);
    if cpu.eax == 4 || cpu.eax == 5 {
        return Ok(false);
    }
    let writing = mem.u32(cpu.edi.wrapping_add(0x1200))? != NONE;
    set_low8(&mut cpu.eax, u8::from(writing));
    logic8(cpu, u8::from(writing));
    Ok(writing)
}

fn count_departure(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    let at = cpu.edi.wrapping_add(0x30);
    let count = mem.u32(at)?;
    inc_flags(cpu, count);
    mem.set_u32(at, count.wrapping_add(1))
}

/// Ends a synchronous world's queueing when it leaves the active state.
fn drop_queue(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let queueing = mem.u8(cpu.edi.wrapping_add(0x24))?;
    set_low8(&mut cpu.eax, queueing);
    logic8(cpu, queueing);
    mem.set_u8(cpu.edi.wrapping_add(0x25), 0)?;
    if queueing == 0 {
        return Ok(false);
    }
    let kind = mem.u32(cpu.edi.wrapping_add(8))?;
    sub_flags(cpu, kind, 3, 32);
    mem.set_u8(cpu.edi.wrapping_add(0x24), 0)?;
    if kind != 3 {
        return Ok(false);
    }
    push(cpu, mem, cpu.edi)?;
    Ok(true)
}

/// EAX the world, ESI its new state.
fn change_state(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CHANGE_STATE => {
            sub_flags(cpu, cpu.esi, 4, 32);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            if cpu.esi != 4 && drop_queue(cpu, mem)? {
                return mem.call(cpu, RESET_QUEUE, 0x06_b183);
            }
            leave_state(cpu, mem)
        }
        0x06_b183 => leave_state(cpu, mem),
        0x06_b1a9 => {
            mem.set_u32(cpu.edi.wrapping_add(0x34), cpu.eax)?;
            enter_state(cpu, mem)
        }
        _ => {
            count_departure(cpu, mem)?;
            enter_state(cpu, mem)
        }
    }
}

fn leave_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x18))?;
    sub_flags(cpu, cpu.eax, 3, 32);
    cpu.eax = cpu.eax.wrapping_sub(3);
    if cpu.eax != 0 {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            let fixed = mem.u8(FIXED_TIME_SET)?;
            set_low8(&mut cpu.eax, fixed);
            logic8(cpu, fixed);
            if fixed == 0 {
                return mem.call(cpu, MILLISECONDS, 0x06_b1a9);
            }
            cpu.eax = mem.u32(FIXED_TIME)?;
            mem.set_u32(cpu.edi.wrapping_add(0x34), cpu.eax)?;
        }
        return enter_state(cpu, mem);
    }
    sub_flags(cpu, cpu.esi, 4, 32);
    if cpu.esi != 4 {
        if writing_state(cpu, mem)? {
            return mem.call(cpu, STATE_WRITE_END, 0x06_b1e4);
        }
        count_departure(cpu, mem)?;
    }
    enter_state(cpu, mem)
}

fn enter_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.edi.wrapping_add(0x18), cpu.esi)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX the world, the machine mask on the stack.
fn joining(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        JOINING => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 8)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            if drop_queue(cpu, mem)? {
                return mem.call(cpu, RESET_QUEUE, 0x06_b213);
            }
            join_from(cpu, mem)
        }
        0x06_b213 => join_from(cpu, mem),
        0x06_b236 => {
            mem.set_u32(cpu.edi.wrapping_add(0x34), cpu.eax)?;
            start_joining(cpu, mem)
        }
        0x06_b269 => {
            count_departure(cpu, mem)?;
            start_joining(cpu, mem)
        }
        _ => joined(cpu, mem),
    }
}

fn join_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x18))?;
    sub_flags(cpu, cpu.eax, 3, 32);
    cpu.eax = cpu.eax.wrapping_sub(3);
    if cpu.eax != 0 {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            let fixed = mem.u8(FIXED_TIME_SET)?;
            set_low8(&mut cpu.eax, fixed);
            logic8(cpu, fixed);
            if fixed == 0 {
                return mem.call(cpu, MILLISECONDS, 0x06_b236);
            }
            cpu.eax = mem.u32(FIXED_TIME)?;
            mem.set_u32(cpu.edi.wrapping_add(0x34), cpu.eax)?;
        }
    } else {
        if writing_state(cpu, mem)? {
            return mem.call(cpu, STATE_WRITE_END, 0x06_b269);
        }
        count_departure(cpu, mem)?;
    }
    start_joining(cpu, mem)
}

fn start_joining(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let fixed = mem.u8(FIXED_TIME_SET)?;
    set_low8(&mut cpu.eax, fixed);
    logic8(cpu, fixed);
    mem.set_u32(cpu.edi.wrapping_add(0x18), 3)?;
    if fixed == 0 {
        return mem.call(cpu, MILLISECONDS, 0x06_b291);
    }
    cpu.eax = mem.u32(FIXED_TIME)?;
    joined(cpu, mem)
}

fn joined(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u32(cpu.edi.wrapping_add(0x20), cpu.ebp)?;
    mem.set_u32(cpu.edi.wrapping_add(0x1c), cpu.eax)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ESI the world.
fn active(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        ACTIVE => {
            let queueing = mem.u8(cpu.esi.wrapping_add(0x24))?;
            set_low8(&mut cpu.eax, queueing);
            logic8(cpu, queueing);
            mem.set_u32(cpu.esi.wrapping_add(0x30), 0)?;
            if queueing != 0 {
                mem.set_u8(cpu.esi.wrapping_add(0x25), 0)?;
                return activate(cpu, mem);
            }
            let kind = mem.u32(cpu.esi.wrapping_add(8))?;
            sub_flags(cpu, kind, 3, 32);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.esi.wrapping_add(0x28))?;
            if kind == 3 {
                push(cpu, mem, cpu.esi)?;
                return mem.call(cpu, RESET_QUEUE, 0x06_b2c4);
            }
            queue_updates(cpu, mem)
        }
        0x06_b2c4 => {
            cpu.eax = cpu.edi.wrapping_sub(1);
            mem.set_u32(cpu.esi.wrapping_add(0x1210), cpu.eax)?;
            mem.set_u32(cpu.esi.wrapping_add(0x120c), cpu.edi)?;
            queue_updates(cpu, mem)
        }
        _ => {
            mem.set_u32(cpu.esi.wrapping_add(0x34), cpu.eax)?;
            mem.set_u32(cpu.esi.wrapping_add(0x18), 4)?;
            mem.ret(cpu, 0)
        }
    }
}

fn queue_updates(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    mem.set_u8(cpu.esi.wrapping_add(0x24), 1)?;
    cpu.edi = pop(cpu, mem)?;
    activate(cpu, mem)
}

fn activate(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x18))?;
    sub_flags(cpu, cpu.eax, 3, 32);
    cpu.eax = cpu.eax.wrapping_sub(3);
    if cpu.eax != 0 {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            let fixed = mem.u8(FIXED_TIME_SET)?;
            set_low8(&mut cpu.eax, fixed);
            logic8(cpu, fixed);
            if fixed == 0 {
                return mem.call(cpu, MILLISECONDS, 0x06_b301);
            }
            cpu.eax = mem.u32(FIXED_TIME)?;
            mem.set_u32(cpu.esi.wrapping_add(0x34), cpu.eax)?;
        }
    }
    mem.set_u32(cpu.esi.wrapping_add(0x18), 4)?;
    mem.ret(cpu, 0)
}

/// Whether the state in ECX is 3, 4 or 5, with the flags of the last compare.
fn settled(cpu: &mut CpuAbi) -> bool {
    if cpu.ecx as i32 >= 4 {
        sub_flags(cpu, cpu.ecx, 6, 32);
        if cpu.ecx as i32 <= 6 {
            return cpu.ecx != 6;
        }
    }
    sub_flags(cpu, cpu.ecx, 3, 32);
    if cpu.ecx != 3 {
        return false;
    }
    sub_flags(cpu, cpu.ecx, 6, 32);
    true
}

/// ESI the new state, through [`change_state`].
fn to_state(cpu: &mut CpuAbi, mem: &mut Guest, state: u32, resume: u32) -> Step {
    cpu.esi = state;
    mem.call(cpu, CHANGE_STATE, resume)
}

/// EAX the world.
fn handoff(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == HANDOFF {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x18))?;
        sub_flags(cpu, cpu.ecx, 4, 32);
        push(cpu, mem, cpu.esi)?;
        if cpu.ecx == 4 {
            return to_state(cpu, mem, 5, 0x06_b323);
        }
        if settled(cpu) {
            return to_state(cpu, mem, 6, 0x06_b340);
        }
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EAX the world.
fn leaving(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == LEAVING {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x18))?;
        sub_flags(cpu, cpu.ecx, 4, 32);
        if settled(cpu) {
            push(cpu, mem, cpu.esi)?;
            return to_state(cpu, mem, 6, 0x06_b372);
        }
        return mem.ret(cpu, 0);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// The collection's frame after its pushes: four entries each of buffers and
// sizes, then the arguments.
const CREATION: u32 = 0x18;
const STATE: u32 = 0x28;
const CREATION_SIZE: u32 = 0x38;
const STATE_SIZE: u32 = 0x48;
const MADE: u32 = 0x5c;
const COUNT: u32 = 0x60;
const TYPES: u32 = 0x64;

/// EAX up to four handles; a database, a count and their types on the stack:
/// AL says whether every entity was made.
fn create_collection(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        CREATE_COLLECTION => {
            cpu.esp = cpu.esp.wrapping_sub(0x48);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = arg(cpu, mem, 0x54)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            cpu.eax = arg(cpu, mem, 0x5c)?;
            push(cpu, mem, cpu.edi)?;
            for slot in 0..16 {
                mem.set_u32(local(cpu, CREATION + 4 * slot), 0)?;
            }
            cpu.ecx = 0;
            cpu.edx = 0;
            cpu.edi = 0;
            logic_flags(cpu, cpu.eax);
            mem.set_u8(local(cpu, MADE), 1)?;
            if cpu.eax as i32 <= 0 {
                return reserve(cpu, mem);
            }
            ask_creation(cpu, mem)
        }
        0x08_a28a => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return abandon(cpu, mem);
            }
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(cpu.edi.wrapping_mul(4)))?;
            let slot = cpu.edi.wrapping_mul(4);
            cpu.eax = local(cpu, STATE.wrapping_add(slot));
            push(cpu, mem, cpu.eax)?;
            cpu.ecx = local(cpu, (STATE_SIZE + 4).wrapping_add(slot));
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.ebp;
            mem.call(cpu, ALLOCATE_STATE, 0x08_a2a6)
        }
        0x08_a2a6 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return abandon(cpu, mem);
            }
            cpu.eax = arg(cpu, mem, COUNT)?;
            cpu.edi = cpu.edi.wrapping_add(1);
            sub_flags(cpu, cpu.edi, cpu.eax, 32);
            if (cpu.edi as i32) < cpu.eax as i32 {
                return ask_creation(cpu, mem);
            }
            reserve(cpu, mem)
        }
        0x08_a2c4 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                return abandon(cpu, mem);
            }
            fill_collection(cpu, mem)
        }
        0x08_a39c => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                mem.set_u32(local(cpu, TYPES), cpu.ebx)?;
            }
            free(cpu, mem, 0x08_a3b2)
        }
        0x08_a3cf => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax & 0xff == 0 {
                mem.set_u32(local(cpu, MADE), cpu.ebx)?;
            }
            free(cpu, mem, 0x08_a3e5)
        }
        0x08_a3b2 => {
            count_free(cpu, mem)?;
            free_state(cpu, mem)
        }
        _ => {
            count_free(cpu, mem)?;
            next_abandoned(cpu, mem)
        }
    }
}

/// Allocates the creation data of entity EDI.
fn ask_creation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let slot = cpu.edi.wrapping_mul(4);
    cpu.ebx = arg(cpu, mem, TYPES)?;
    cpu.ecx = local(cpu, CREATION.wrapping_add(slot));
    push(cpu, mem, cpu.ecx)?;
    cpu.edx = local(cpu, (CREATION_SIZE + 4).wrapping_add(slot));
    push(cpu, mem, cpu.edx)?;
    cpu.edx = mem.u32(cpu.ebx.wrapping_add(slot))?;
    cpu.eax = cpu.ebp;
    mem.call(cpu, ALLOCATE_CREATION, 0x08_a28a)
}

fn reserve(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ebx = arg(cpu, mem, COUNT)?;
    cpu.eax = mem.u32(cpu.ebp.wrapping_add(0xc))?;
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, RESERVE_ENTITIES, 0x08_a2c4)
}

fn fill_collection(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edx = cpu.ebx;
    logic_flags(cpu, cpu.edx);
    if cpu.edx as i32 > 0 {
        cpu.edi = arg(cpu, mem, TYPES)?;
        let creation = local(cpu, CREATION).wrapping_sub(cpu.esi);
        mem.set_u32(local(cpu, TYPES), creation)?;
        let state_size = local(cpu, STATE_SIZE).wrapping_sub(cpu.esi);
        mem.set_u32(local(cpu, 0x10), state_size)?;
        cpu.ebx = local(cpu, CREATION_SIZE).wrapping_sub(cpu.esi);
        cpu.edi = cpu.edi.wrapping_sub(cpu.esi);
        let state = local(cpu, STATE).wrapping_sub(cpu.esi);
        cpu.ecx = cpu.esi;
        mem.set_u32(local(cpu, 0x14), state)?;
        mem.set_u32(local(cpu, COUNT), cpu.edx)?;
        loop {
            cpu.edx = mem.u32(cpu.ecx)?;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(cpu.ecx))?;
            cpu.eax = (cpu.edx & 0x3ff) << 5;
            cpu.eax = cpu.eax.wrapping_add(cpu.ebp).wrapping_add(0x14);
            let entry = cpu.eax;
            mem.set_u32(entry, cpu.edx)?;
            cpu.edx = mem.u32(cpu.ebx.wrapping_add(cpu.ecx))?;
            mem.set_u32(entry.wrapping_add(0x10), cpu.edx)?;
            for (at, field) in [(TYPES, 0x14), (0x10, 0x18)] {
                cpu.edx = arg(cpu, mem, at)?;
                cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.ecx))?;
                mem.set_u32(entry.wrapping_add(field), cpu.edx)?;
            }
            cpu.edx = arg(cpu, mem, 0x14)?;
            cpu.edx = mem.u32(cpu.edx.wrapping_add(cpu.ecx))?;
            mem.set_u16(entry.wrapping_add(4), cpu.esi as u16)?;
            mem.set_u8(entry.wrapping_add(6), 0)?;
            mem.set_u32(entry.wrapping_add(8), NONE)?;
            mem.set_u32(entry.wrapping_add(0xc), 0)?;
            mem.set_u8(entry.wrapping_add(7), 0)?;
            mem.set_u32(entry.wrapping_add(0x1c), cpu.edx)?;
            cpu.eax = arg(cpu, mem, COUNT)?;
            cpu.ecx = cpu.ecx.wrapping_add(4);
            cpu.eax = dec(cpu, cpu.eax);
            mem.set_u32(local(cpu, COUNT), cpu.eax)?;
            if cpu.eax == 0 {
                break;
            }
        }
    }
    let made = mem.u8(local(cpu, MADE))?;
    set_low8(&mut cpu.eax, made);
    leave_collection(cpu, mem)
}

/// Frees whatever was allocated.
fn abandon(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, COUNT)?;
    cpu.ebp = 0;
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 <= 0 {
        return abandoned(cpu, mem);
    }
    cpu.ebx = NONE;
    free_creation(cpu, mem)
}

/// Buffer EBP at `buffers`, queried before its free.
fn ask_free(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    buffers: u32,
    scratch: u32,
    resume: u32,
) -> Result<Option<TransferAbi>, GuestFault> {
    cpu.edi = arg(cpu, mem, buffers.wrapping_add(cpu.ebp.wrapping_mul(4)))?;
    logic_flags(cpu, cpu.edi);
    if cpu.edi == 0 {
        return Ok(None);
    }
    cpu.eax = mem.u32(ALLOCATOR)?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.eax = local(cpu, scratch);
    push(cpu, mem, cpu.eax)?;
    push(cpu, mem, cpu.edi)?;
    call_slot(cpu, mem, cpu.edx, 4, resume).map(Some)
}

fn free_creation(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match ask_free(cpu, mem, CREATION, TYPES, 0x08_a39c)? {
        Some(call) => Ok(call),
        None => free_state(cpu, mem),
    }
}

fn free_state(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match ask_free(cpu, mem, STATE, MADE, 0x08_a3cf)? {
        Some(call) => Ok(call),
        None => next_abandoned(cpu, mem),
    }
}

fn free(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.esi = mem.u32(ALLOCATOR)?;
    cpu.ecx = mem.u32(cpu.esi)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.edi)?;
    call_slot(cpu, mem, cpu.edx, 0, resume)
}

/// `dec` of the allocator's live count at ESI.
fn count_free(cpu: &mut CpuAbi, mem: &mut Guest) -> Done {
    let at = cpu.esi.wrapping_add(4);
    let count = mem.u32(at)?;
    mem.set_u32(at, dec(cpu, count))
}

fn next_abandoned(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = arg(cpu, mem, COUNT)?;
    cpu.ebp = cpu.ebp.wrapping_add(1);
    sub_flags(cpu, cpu.ebp, cpu.eax, 32);
    if (cpu.ebp as i32) < cpu.eax as i32 {
        return free_creation(cpu, mem);
    }
    abandoned(cpu, mem)
}

fn abandoned(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low8(&mut cpu.eax, 0);
    leave_collection(cpu, mem)
}

fn leave_collection(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.esp = add(cpu, cpu.esp, 0x48);
    mem.ret(cpu, 0xc)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The callees the lift must keep, besides these methods. Heap calls are
/// through vtables.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        ITERATOR_NEXT,
        DELETE_PLAYERS,
        DELETE_ACTORS,
        RESET_DATABASE,
        ALLOCATE_CREATION,
        ALLOCATE_STATE,
        RESET_EVENTS,
        RESERVE_ENTITIES,
        PROMOTE_ENTITIES,
        RELEASE_VIEW_SESSION,
        CLOSE_VIEW,
        FREE_BLOCK,
        PLAYER_JOINED,
        NEW_PLAYER,
        MILLISECONDS,
        START_ENGINE,
        ENGINE_STARTED,
        RESPAWN_START,
        NUMBER_PANES,
        NETGAME_START,
        LOAD_SCRIPTS,
        RUN_SCRIPTS,
        FREE_STATE,
    ]
    .into_iter()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let method = METHODS
            .iter()
            .find(|m| m.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown simulation lifecycle at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && method
                    .resumes
                    .iter()
                    .all(|&pc| !dispatch.resume_claimed(pc)),
            "duplicate simulation lifecycle or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected simulation lifecycle at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (method.run)(method.entry, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, method.resumes, move |cpu, ctx, pc| {
            (method.run)(pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
