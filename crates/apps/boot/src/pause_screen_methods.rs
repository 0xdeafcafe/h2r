//! The campaign pause screen (`screen_pause_game`): its loaders, constructor,
//! list and event handlers and the rows' actions. Calls stay guest calls.
//! The row text `0x231f6c` and row choice `0x231fe3` are hook points and keep
//! their lifted bodies. See docs/recompiler/emit/lift-pruning.md.
//!
//! EIP is set to the retail instruction before each access, so a fault
//! reports it.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, imul, leave, pop, push};

pub(crate) const FEATURE: &str = "host:pause_screen_methods";
pub(crate) const NAME: &str = "Pause screen method";

const ALLOCATE: u32 = 0x1a_47fd;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const CONTROLS_CTOR: u32 = 0x23_1df3;
const LIST_ITEM_CTOR: u32 = 0x24_abae;
const LIST_OWNER: u32 = 0x22_eeee;
const ANIMATE: u32 = 0x22_e957;
const LIST_EVENT: u32 = 0x24_ac05;
const LIST_CTOR: u32 = 0x24_bb00;
const BUILD_ITEMS: u32 = 0x2_0670;
const NEW_DATUMS: u32 = 0x1a_480d;
const DATUMS_VALID: u32 = 0x16_b790;
const NEW_DATUM: u32 = 0x16_b840;
const ADD_HANDLER: u32 = 0x22_f4cd;
const SCREEN_CTOR: u32 = 0x23_0451;
const SCREEN_LIST_CTOR: u32 = 0x23_1e88;
const IS_NETWORKED: u32 = 0x14_6840;
const SET_PAUSE: u32 = 0x12_5a90;
const PAUSE_CTOR: u32 = 0x23_203e;
const FIND_CHILD: u32 = 0x22_edb8;
const USER_OF: u32 = 0x1a_2c81;
const UPDATE_WIDGET: u32 = 0x22_e391;
const SET_OBJECTIVES: u32 = 0x23_223d;
const ASK_WITH_DATA: u32 = 0x19_b5af;
const ASK: u32 = 0x19_b590;
const BIND_LOADER: u32 = 0x14_9f49;
const DIFFICULTY: u32 = 0x18_f911;

/// Every fixed callee and the bytes of arguments it pops.
const CALLEES: [(u32, u32); 26] = [
    (BUILD_ITEMS, 16),
    (SET_PAUSE, 0),
    (IS_NETWORKED, 0),
    (SHOW_SCREEN, 0),
    (BIND_LOADER, 16),
    (DATUMS_VALID, 0),
    (NEW_DATUM, 0),
    (DIFFICULTY, 0),
    (ASK, 20),
    (ASK_WITH_DATA, 28),
    (USER_OF, 0),
    (ALLOCATE, 4),
    (NEW_DATUMS, 8),
    (UPDATE_WIDGET, 0),
    (ANIMATE, 4),
    (FIND_CHILD, 12),
    (LIST_OWNER, 0),
    (ADD_HANDLER, 0),
    (SCREEN_CTOR, 20),
    (CONTROLS_CTOR, 12),
    (SCREEN_LIST_CTOR, 4),
    (PAUSE_CTOR, 12),
    (SET_OBJECTIVES, 4),
    (LIST_ITEM_CTOR, 0),
    (LIST_EVENT, 4),
    (LIST_CTOR, 4),
];

/// Code the bodies hand on as callbacks: list item destructor, row choice,
/// controls loader and the two dialog answers.
const REFERENCES: [u32; 5] = [0x23_1e2e, 0x23_1fe3, 0x23_1db5, 0x23_23ab, 0x23_23b7];

const PLAYERS: u32 = 0x51_0c54;
const REVERT: u32 = 0x54_7f6f;
const RESTART: u32 = 0x54_7f6e;
const USERS: u32 = 0x54_ed4d;

type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint.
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
static SITES: [Site; 13] = [
    site(
        0x23_1db5,
        62,
        0x1d3068792cef7b5e,
        load_controls,
        &[0x23_1dc1, 0x23_1ddd, 0x23_1dec],
    ),
    site(0x23_1e2e, 18, 0x8cff4534a87ecf7b, list_item, &[0x23_1e36]),
    site(
        0x23_1e5c,
        44,
        0xcc3d144317db13ef,
        handle_event,
        &[0x23_1e74, 0x23_1e7b, 0x23_1e85],
    ),
    site(
        0x23_1e88,
        144,
        0x5962221594b474a9,
        list_screen,
        &[
            0x23_1e95, 0x23_1eb3, 0x23_1ee3, 0x23_1eeb, 0x23_1efb, 0x23_1f11,
        ],
    ),
    site(
        0x23_203e,
        83,
        0x958cf32d6cd459ab,
        pause_screen,
        &[0x23_205b, 0x23_206a, 0x23_2077, 0x23_208c],
    ),
    site(
        0x23_20c4,
        62,
        0xdf4b072068abc487,
        load_pause,
        &[0x23_20d0, 0x23_20ec, 0x23_20fb],
    ),
    site(
        0x23_212c,
        64,
        0xf9fcf21b152dd100,
        update,
        &[0x23_213b, 0x23_2148, 0x23_2163, 0x23_2169],
    ),
    site(
        0x23_216c,
        15,
        0x9831cae462e8bd5b,
        revert_to_last_save,
        &[0x23_217a],
    ),
    site(
        0x23_217b,
        48,
        0xde2284a7955ac7dc,
        restart_level,
        &[0x23_219d, 0x23_21a8],
    ),
    site(
        0x23_21ab,
        81,
        0x97feb6f52f35ab0e,
        controller_settings,
        &[0x23_21bb, 0x23_21c6, 0x23_21cf, 0x23_21f1, 0x23_21f7],
    ),
    site(
        0x23_21fc,
        65,
        0x6b4ce02352eaaecd,
        save_and_quit,
        &[0x23_2207, 0x23_222e, 0x23_2239],
    ),
    site(0x23_2371, 58, 0xa0ac40e3284813f7, objectives_string, &[]),
    site(0x23_23b7, 12, 0xf8fbfa5701c70831, confirm_restart, &[]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES
        .into_iter()
        .map(|(target, _)| target)
        .chain(REFERENCES)
}

fn push_at(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, value: u32) -> Result<(), GuestFault> {
    cpu.eip = pc;
    push(cpu, mem, value)
}

fn pop_at(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<u32, GuestFault> {
    cpu.eip = pc;
    pop(cpu, mem)
}

fn read(cpu: &mut CpuAbi, mem: &Guest, pc: u32, at: u32) -> Result<u32, GuestFault> {
    cpu.eip = pc;
    mem.u32(at)
}

fn write(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    at: u32,
    value: u32,
) -> Result<(), GuestFault> {
    cpu.eip = pc;
    mem.set_u32(at, value)
}

/// `[esp + offset]`.
fn stack(cpu: &mut CpuAbi, mem: &Guest, pc: u32, offset: u32) -> Result<u32, GuestFault> {
    let at = cpu.esp.wrapping_add(offset);
    read(cpu, mem, pc, at)
}

fn call(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    target: u32,
    resume: u32,
) -> Result<TransferAbi, GuestFault> {
    cpu.eip = pc;
    mem.call(cpu, target, resume)
}

fn ret(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, pops: u32) -> Result<TransferAbi, GuestFault> {
    cpu.eip = pc;
    mem.ret(cpu, pops)
}

/// `xor edx, edx; inc edx; shl edx, cl`: the local player's mask. CF is
/// clear for every count; OF is defined only for a count of one.
fn player_mask(cpu: &mut CpuAbi) {
    logic_flags(cpu, 0);
    inc_flags(cpu, 0);
    let count = cpu.ecx & 31;
    cpu.edx = 1 << count;
    if count != 0 {
        logic_flags(cpu, cpu.edx);
        if count != 1 {
            cpu.eflags_defined &= !0x800;
        }
    }
}

fn load_controls(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loader(0x23_1db5, 0x934, CONTROLS_CTOR, pc, cpu, mem)
}

fn load_pause(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    loader(0x23_20c4, 0xb34, PAUSE_CTOR, pc, cpu, mem)
}

/// Allocates a screen, constructs it from the load request and shows it.
/// The two loaders share one instruction layout.
fn loader(
    entry: u32,
    size: u32,
    ctor: u32,
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let offset = pc - entry;
    if offset == 0 {
        push_at(cpu, mem, entry, cpu.ebx)?;
        push_at(cpu, mem, entry + 1, cpu.edi)?;
        push_at(cpu, mem, entry + 2, size)?;
        return call(cpu, mem, entry + 7, ALLOCATE, entry + 0xc);
    }
    if offset == 0x37 {
        cpu.eax = cpu.edi;
        cpu.edi = pop_at(cpu, mem, entry + 0x39)?;
        cpu.ebx = pop_at(cpu, mem, entry + 0x3a)?;
        return ret(cpu, mem, entry + 0x3b, 4);
    }
    if offset == 0xc {
        logic_flags(cpu, cpu.eax);
        cpu.ebx = stack(cpu, mem, entry + 0xe, 0xc)?;
        if cpu.eax != 0 {
            cpu.ecx = 0;
            logic_flags(cpu, 0);
            cpu.eip = entry + 0x16;
            let word = mem.read(cpu.ebx.wrapping_add(2))?;
            cpu.ecx = u16::from_le_bytes(word).into();
            cpu.edi = cpu.eax;
            push_at(cpu, mem, entry + 0x1c, cpu.ecx)?;
            for (at, field) in [(0x1d, 8), (0x20, 4)] {
                let value = read(cpu, mem, entry + at, cpu.ebx.wrapping_add(field))?;
                push_at(cpu, mem, entry + at, value)?;
            }
            return call(cpu, mem, entry + 0x23, ctor, entry + 0x28);
        }
        cpu.edi = 0;
        logic_flags(cpu, 0);
    } else {
        cpu.edi = cpu.eax;
    }
    cpu.eip = entry + 0x2e;
    mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
    call(cpu, mem, entry + 0x32, SHOW_SCREEN, entry + 0x37)
}

/// Constructs one of the list's five items.
fn list_item(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if pc == 0x23_1e2e {
        push_at(cpu, mem, pc, cpu.esi)?;
        cpu.esi = cpu.ecx;
        return call(cpu, mem, 0x23_1e31, LIST_ITEM_CTOR, 0x23_1e36);
    }
    write(cpu, mem, 0x23_1e36, cpu.esi, 0x45_9070)?;
    cpu.eax = cpu.esi;
    cpu.esi = pop_at(cpu, mem, 0x23_1e3e)?;
    ret(cpu, mem, 0x23_1e3f, 0)
}

/// Event 5 with button 12 animates the owner; all else goes to the list.
fn handle_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x23_1e5c => {
            cpu.eax = stack(cpu, mem, pc, 4)?;
            let kind = read(cpu, mem, 0x23_1e60, cpu.eax)?;
            sub_flags(cpu, kind, 5, 32);
            if kind == 5 {
                let button = read(cpu, mem, 0x23_1e65, cpu.eax.wrapping_add(8))?;
                sub_flags(cpu, button, 0xc, 32);
                if button == 0xc {
                    push_at(cpu, mem, 0x23_1e6b, 3)?;
                    cpu.edx = cpu.ecx;
                    return call(cpu, mem, 0x23_1e6f, LIST_OWNER, 0x23_1e74);
                }
            }
            push_at(cpu, mem, 0x23_1e7f, cpu.eax)?;
            call(cpu, mem, 0x23_1e80, LIST_EVENT, 0x23_1e85)
        }
        0x23_1e74 => {
            cpu.ecx = cpu.eax;
            call(cpu, mem, 0x23_1e76, ANIMATE, 0x23_1e7b)
        }
        _ => {
            if pc == 0x23_1e7b {
                cpu.eax = cpu.eax & !0xff | 1;
            }
            ret(cpu, mem, 0x23_1e85, 4)
        }
    }
}

/// ESI the list: its items, its datum array and its row handler.
fn list_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let list = cpu.esi;
    match pc {
        0x23_1e88 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, 0x23_1e89, cpu.edi)?;
            let argument = stack(cpu, mem, 0x23_1e8a, 0xc)?;
            push_at(cpu, mem, 0x23_1e8a, argument)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x23_1e90, LIST_CTOR, 0x23_1e95)
        }
        0x23_1e95 => {
            push_at(cpu, mem, pc, 0x23_1e2e)?;
            push_at(cpu, mem, 0x23_1e9a, 5)?;
            push_at(cpu, mem, 0x23_1e9c, 0x80)?;
            cpu.eax = list.wrapping_add(0x88);
            push_at(cpu, mem, 0x23_1ea7, cpu.eax)?;
            write(cpu, mem, 0x23_1ea8, list, 0x45_9018)?;
            call(cpu, mem, 0x23_1eae, BUILD_ITEMS, 0x23_1eb3)
        }
        0x23_1eb3 => {
            push_at(cpu, mem, pc, 4)?;
            cpu.edi = list.wrapping_add(0x308);
            push_at(cpu, mem, 0x23_1ebb, 0x45_9134)?;
            cpu.ebx = 0;
            logic_flags(cpu, 0);
            for (at, field) in [(0x23_1ec2, 8), (0x23_1ec5, 4), (0x23_1ec8, 0xc)] {
                write(cpu, mem, at, cpu.edi.wrapping_add(field), 0)?;
            }
            push_at(cpu, mem, 0x23_1ecb, 5)?;
            cpu.eax = pop_at(cpu, mem, 0x23_1ecd)?;
            write(cpu, mem, 0x23_1ece, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x23_1ed4, cpu.edi.wrapping_add(0x10), list)?;
            write(cpu, mem, 0x23_1ed7, cpu.edi.wrapping_add(0x14), 0x23_1fe3)?;
            call(cpu, mem, 0x23_1ede, NEW_DATUMS, 0x23_1ee3)
        }
        0x23_1ee3 => {
            write(cpu, mem, pc, list.wrapping_add(0x70), cpu.eax)?;
            call(cpu, mem, 0x23_1ee6, DATUMS_VALID, 0x23_1eeb)
        }
        0x23_1eeb | 0x23_1efb => {
            let compare = if pc == 0x23_1eeb {
                0x23_1eee
            } else {
                0x23_1eff
            };
            cpu.eax = read(cpu, mem, pc, list.wrapping_add(0x70))?;
            if pc == 0x23_1efb {
                inc_flags(cpu, cpu.ebx);
                cpu.ebx = cpu.ebx.wrapping_add(1);
            }
            let count = read(cpu, mem, compare, cpu.eax.wrapping_add(0x20))?;
            let more = if pc == 0x23_1eeb {
                sub_flags(cpu, count, cpu.ebx, 32);
                count as i32 > cpu.ebx as i32
            } else {
                sub_flags(cpu, cpu.ebx, count, 32);
                (cpu.ebx as i32) < count as i32
            };
            if more {
                cpu.edx = read(cpu, mem, 0x23_1ef3, list.wrapping_add(0x70))?;
                return call(cpu, mem, 0x23_1ef6, NEW_DATUM, 0x23_1efb);
            }
            cpu.ecx = list.wrapping_add(0x84);
            cpu.edx = cpu.edi;
            call(cpu, mem, 0x23_1f0c, ADD_HANDLER, 0x23_1f11)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x23_1f11)?;
            cpu.eax = cpu.esi;
            cpu.ebx = pop_at(cpu, mem, 0x23_1f14)?;
            ret(cpu, mem, 0x23_1f15, 4)
        }
    }
}

/// EDI the screen: constructs screen 18 and, offline, pauses the game.
fn pause_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x23_203e => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.edi.wrapping_add(0x614);
            push_at(cpu, mem, 0x23_2045, cpu.esi)?;
            for at in [0x23_2046, 0x23_204c, 0x23_2050] {
                let value = stack(cpu, mem, at, 0x14)?;
                push_at(cpu, mem, at, value)?;
                if at == 0x23_2046 {
                    cpu.eax = cpu.edi;
                }
            }
            push_at(cpu, mem, 0x23_2054, 0x12)?;
            call(cpu, mem, 0x23_2056, SCREEN_CTOR, 0x23_205b)
        }
        0x23_205b => {
            let argument = stack(cpu, mem, pc, 0x10)?;
            push_at(cpu, mem, pc, argument)?;
            write(cpu, mem, 0x23_205f, cpu.edi, 0x45_8fa8)?;
            call(cpu, mem, 0x23_2065, SCREEN_LIST_CTOR, 0x23_206a)
        }
        0x23_206a => {
            cpu.eip = pc;
            let at = cpu.edi.wrapping_add(0x934);
            mem.read::<2>(at)?;
            mem.write(at, [0u8; 2])?;
            logic_flags(cpu, 0);
            call(cpu, mem, 0x23_2072, IS_NETWORKED, 0x23_2077)
        }
        0x23_2077 => {
            let networked = cpu.eax as u8;
            logic_flags(cpu, networked as i8 as u32);
            cpu.esi = pop_at(cpu, mem, 0x23_2079)?;
            if networked == 0 {
                cpu.eax = read(cpu, mem, 0x23_207c, PLAYERS)?;
                cpu.eip = 0x23_2081;
                mem.set_u8(cpu.eax.wrapping_add(1), 1)?;
                cpu.eax = 0;
                logic_flags(cpu, 0);
                return call(cpu, mem, 0x23_2087, SET_PAUSE, 0x23_208c);
            }
            cpu.eax = cpu.edi;
            ret(cpu, mem, 0x23_208e, 0xc)
        }
        _ => {
            cpu.eax = cpu.edi;
            ret(cpu, mem, 0x23_208e, 0xc)
        }
    }
}

/// Copies the user's byte into the objectives child, then refreshes.
fn update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x23_212c => {
            push_at(cpu, mem, pc, cpu.esi)?;
            push_at(cpu, mem, 0x23_212d, cpu.edi)?;
            push_at(cpu, mem, 0x23_212e, 0)?;
            push_at(cpu, mem, 0x23_2130, 4)?;
            push_at(cpu, mem, 0x23_2132, 8)?;
            cpu.esi = cpu.ecx;
            call(cpu, mem, 0x23_2136, FIND_CHILD, 0x23_213b)
        }
        0x23_213b | 0x23_2148 => {
            if pc == 0x23_213b {
                cpu.edi = cpu.eax;
                logic_flags(cpu, cpu.edi);
                if cpu.edi != 0 {
                    cpu.eax = cpu.esi;
                    return call(cpu, mem, 0x23_2143, USER_OF, 0x23_2148);
                }
            } else {
                sub_flags(cpu, cpu.eax, u32::MAX, 32);
                if cpu.eax != u32::MAX {
                    cpu.eax = imul(cpu, cpu.eax, 0xc70);
                    cpu.eip = 0x23_2153;
                    let byte = mem.u8(USERS.wrapping_add(cpu.eax))?;
                    cpu.eax = cpu.eax & !0xff | u32::from(byte);
                    cpu.eip = 0x23_2159;
                    mem.set_u8(cpu.edi.wrapping_add(0x6e), byte)?;
                }
            }
            cpu.ecx = cpu.esi;
            call(cpu, mem, 0x23_215e, UPDATE_WIDGET, 0x23_2163)
        }
        0x23_2163 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            call(cpu, mem, 0x23_2164, SET_OBJECTIVES, 0x23_2169)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x23_2169)?;
            cpu.esi = pop_at(cpu, mem, 0x23_216a)?;
            ret(cpu, mem, 0x23_216b, 0)
        }
    }
}

fn revert_to_last_save(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    if pc == 0x23_216c {
        push_at(cpu, mem, pc, 3)?;
        cpu.eip = 0x23_216e;
        mem.set_u8(REVERT, 1)?;
        return call(cpu, mem, 0x23_2175, ANIMATE, 0x23_217a);
    }
    ret(cpu, mem, 0x23_217a, 0)
}

/// EAX the player chain: asks before restarting.
fn restart_level(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x23_217b => {
            cpu.eax = read(cpu, mem, pc, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x23_217d, cpu.eax.wrapping_add(4))?;
            push_at(cpu, mem, 0x23_2180, 0)?;
            cpu.edx = 0;
            push_at(cpu, mem, 0x23_2184, 0)?;
            push_at(cpu, mem, 0x23_2187, 0x23_23b7)?;
            player_mask(cpu);
            push_at(cpu, mem, 0x23_218e, cpu.edx)?;
            push_at(cpu, mem, 0x23_218f, 4)?;
            push_at(cpu, mem, 0x23_2191, 0xaa)?;
            push_at(cpu, mem, 0x23_2196, 3)?;
            call(cpu, mem, 0x23_2198, ASK_WITH_DATA, 0x23_219d)
        }
        0x23_219d => {
            cpu.ecx = stack(cpu, mem, pc, 4)?;
            push_at(cpu, mem, 0x23_21a1, 3)?;
            call(cpu, mem, 0x23_21a3, ANIMATE, 0x23_21a8)
        }
        _ => ret(cpu, mem, 0x23_21a8, 4),
    }
}

/// ESI the screen: binds the controls loader and runs it for the player.
fn controller_settings(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x23_21ab => {
            push_at(cpu, mem, pc, cpu.ebp)?;
            cpu.ebp = cpu.esp;
            sub_flags(cpu, cpu.esp, 0x20, 32);
            cpu.esp = cpu.esp.wrapping_sub(0x20);
            push_at(cpu, mem, 0x23_21b1, cpu.edi)?;
            push_at(cpu, mem, 0x23_21b2, 3)?;
            cpu.ecx = cpu.esi;
            call(cpu, mem, 0x23_21b6, ANIMATE, 0x23_21bb)
        }
        0x23_21bb => {
            cpu.eax = read(cpu, mem, pc, cpu.esi)?;
            let local = cpu.ebp.wrapping_sub(0x14);
            read(cpu, mem, 0x23_21bd, local)?;
            write(cpu, mem, 0x23_21bd, local, 0)?;
            logic_flags(cpu, 0);
            cpu.ecx = cpu.esi;
            let target = read(cpu, mem, 0x23_21c3, cpu.eax.wrapping_add(0x54))?;
            call(cpu, mem, 0x23_21c3, target, 0x23_21c6)
        }
        0x23_21c6 => {
            cpu.edi = cpu.eax;
            cpu.eax = read(cpu, mem, 0x23_21c8, cpu.esi)?;
            cpu.ecx = cpu.esi;
            let target = read(cpu, mem, 0x23_21cc, cpu.eax.wrapping_add(0x50))?;
            call(cpu, mem, 0x23_21cc, target, 0x23_21cf)
        }
        0x23_21cf => {
            push_at(cpu, mem, pc, 0x23_1db5)?;
            push_at(cpu, mem, 0x23_21d4, cpu.edi)?;
            push_at(cpu, mem, 0x23_21d5, cpu.eax)?;
            cpu.eax = read(cpu, mem, 0x23_21d6, cpu.ebp.wrapping_add(8))?;
            cpu.eax = read(cpu, mem, 0x23_21d9, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x23_21db, cpu.eax.wrapping_add(4))?;
            cpu.edx = 0;
            player_mask(cpu);
            cpu.eax &= 0xffff_0000;
            logic_flags(cpu, 0);
            cpu.ecx = cpu.ebp.wrapping_sub(0x20);
            push_at(cpu, mem, 0x23_21e9, cpu.edx)?;
            cpu.edx = 0;
            logic_flags(cpu, 0);
            call(cpu, mem, 0x23_21ec, BIND_LOADER, 0x23_21f1)
        }
        0x23_21f1 => {
            cpu.eax = cpu.ecx;
            push_at(cpu, mem, 0x23_21f3, cpu.eax)?;
            let target = read(cpu, mem, 0x23_21f4, cpu.ebp.wrapping_sub(4))?;
            call(cpu, mem, 0x23_21f4, target, 0x23_21f7)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x23_21f7)?;
            cpu.eip = 0x23_21f8;
            leave(cpu, mem)?;
            ret(cpu, mem, 0x23_21f9, 4)
        }
    }
}

/// Asks before leaving; the message differs above normal difficulty one.
fn save_and_quit(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    match pc {
        0x23_21fc => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = 0xa8;
            call(cpu, mem, 0x23_2202, DIFFICULTY, 0x23_2207)
        }
        0x23_2207 => {
            let difficulty = cpu.eax as u16;
            sub_flags(cpu, difficulty.into(), 1, 16);
            if difficulty as i16 > 1 {
                add_flags(cpu, cpu.esi, 0xf);
                cpu.esi = cpu.esi.wrapping_add(0xf);
            }
            cpu.eax = stack(cpu, mem, 0x23_2210, 0xc)?;
            cpu.eax = read(cpu, mem, 0x23_2214, cpu.eax)?;
            cpu.ecx = read(cpu, mem, 0x23_2216, cpu.eax.wrapping_add(4))?;
            cpu.edx = 0;
            push_at(cpu, mem, 0x23_221b, cpu.esi)?;
            player_mask(cpu);
            push_at(cpu, mem, 0x23_221f, 0x23_23ab)?;
            push_at(cpu, mem, 0x23_2224, cpu.edx)?;
            push_at(cpu, mem, 0x23_2225, 4)?;
            push_at(cpu, mem, 0x23_2227, 3)?;
            call(cpu, mem, 0x23_2229, ASK, 0x23_222e)
        }
        0x23_222e => {
            cpu.ecx = stack(cpu, mem, pc, 8)?;
            push_at(cpu, mem, 0x23_2232, 3)?;
            call(cpu, mem, 0x23_2234, ANIMATE, 0x23_2239)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x23_2239)?;
            ret(cpu, mem, 0x23_223a, 8)
        }
    }
}

/// EAX the objective's index: its string id, or the caller's ECX past four.
fn objectives_string(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    push_at(cpu, mem, pc, cpu.ecx)?;
    let index = cpu.eax;
    sub_flags(cpu, cpu.eax, 0, 32);
    for _ in 0..4 {
        if cpu.eax == 0 {
            break;
        }
        sub_flags(cpu, cpu.eax, 1, 32);
        cpu.eax -= 1;
    }
    // Each case's `mov` and `ret`; the default reloads the pushed ECX.
    let at = if cpu.eax == 0 {
        cpu.eax = 0x100_030b + index;
        // `je` left the flags of the last `sub` or `dec`.
        [0x23_239f, 0x23_2398, 0x23_2391, 0x23_238a, 0x23_2383][index as usize]
    } else {
        cpu.eax = stack(cpu, mem, 0x23_23a6, 0)?;
        0x23_23a4
    };
    let (pop, end) = if at == 0x23_23a4 {
        (0x23_23a9, 0x23_23aa)
    } else {
        (at + 5, at + 6)
    };
    cpu.ecx = pop_at(cpu, mem, pop)?;
    ret(cpu, mem, end, 0)
}

/// The restart question's yes.
fn confirm_restart(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
    cpu.eip = pc;
    mem.set_u8(RESTART, 1)?;
    cpu.eax = cpu.eax & !0xff | 1;
    ret(cpu, mem, 0x23_23c0, 4)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let site = SITES
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown pause screen method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate pause screen method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected pause screen method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            (site.run)(entry, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
            (site.run)(pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
