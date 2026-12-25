//! Press Start, main menu and Settings screens: loaders, constructors,
//! handlers and row actions. Calls stay guest calls. EIP is set to the retail
//! instruction before each access, so a fault reports it.
//! The split-screen row stays in the image for the sign-out hook at 0x230a22.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    Site, add_flags, byte, call, imul, inc_flags, leave, logic_flags, pop_at, push_at, read, ret,
    set_al, set_byte, site, stack, sub_flags, write,
};

type Out = Result<TransferAbi, GuestFault>;

const ALLOCATE: u32 = 0x1a_47fd;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const SCREEN_CTOR: u32 = 0x23_0451;
const BIND_LOADER: u32 = 0x14_9f49;
const ASK: u32 = 0x19_b527;
const BUILD_ITEMS: u32 = 0x2_0670;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 53] = [
    (0x1_2360, 0),
    (BUILD_ITEMS, 16),
    (0x3_18d0, 16),
    (0x6_cb60, 0),
    (0x14_73b6, 0),
    (0x14_73d0, 0),
    (SHOW_SCREEN, 0),
    (0x14_80ff, 0),
    (0x14_8823, 0),
    (0x14_8a58, 0),
    (0x14_8bff, 0),
    (BIND_LOADER, 16),
    (0x14_a1c3, 0),
    (0x16_b790, 0),
    (0x16_b840, 0),
    (0x18_f1c0, 4),
    (0x18_f3f0, 0),
    (0x18_f911, 0),
    (0x19_0262, 0),
    (0x19_06b4, 0),
    (0x19_01fc, 0),
    (0x19_9a03, 4),
    (ASK, 24),
    (0x19_b8b1, 0),
    (ALLOCATE, 4),
    (0x1a_480d, 8),
    (0x22_e315, 0),
    (0x22_e391, 0),
    (0x22_ee92, 4),
    (0x22_f092, 0),
    (0x22_f0ff, 0),
    (0x22_f15d, 12),
    (0x22_f4cd, 0),
    (0x22_f5ca, 16),
    (0x22_f672, 0),
    (0x22_f871, 0),
    (0x22_f8df, 0),
    (0x23_00ea, 4),
    (SCREEN_CTOR, 20),
    (0x23_0656, 12),
    (0x23_06cf, 12),
    (0x23_6299, 0),
    (0x24_9f0d, 4),
    (0x24_b6ea, 4),
    (0x24_bb00, 4),
    (0x24_c591, 4),
    (0x25_3c8b, 8),
    (0x2b_14dc, 4),
    (0x2b_1942, 4),
    (0x2b_19bd, 0),
    (0x2b_1a1c, 12),
    (0x2b_1ab3, 28),
    (0x2b_1cca, 4),
];

/// Code the bodies hand on as callbacks and do not own.
pub(crate) const REFERENCES: [u32; 7] = [
    0x14_750b, 0x14_752c, 0x18_f35e, 0x23_0c7d, 0x24_abae, 0x22_f3b5, 0x2b_1da9,
];

const TAGS: u32 = 0x4e_3b44;
const MENU_ROW: u32 = 0x51_0a14;
const SEEN_TIME: u32 = 0x51_ebec;
const GUEST_MODE: u32 = 0x54_d5a0;
const TIME: u32 = 0x54_d5b8;
const PENDING_DIALOG: u32 = 0x54_e5d4;
const USERS: u32 = 0x54_e8e0;

/// In address order.
pub(crate) const SITES: [Site; 29] = [
    site(0x22_f0ff, 25, 0x1c4b33d1aa57a75c, transitioning, &[]),
    site(
        0x22_f11e,
        63,
        0x9fc577acc2613551,
        load_start,
        &[0x22_f131, 0x22_f147, 0x22_f156],
    ),
    site(
        0x22_f15d,
        85,
        0x3938c1bd26b1fd77,
        start_screen,
        &[0x22_f173, 0x22_f18a],
    ),
    site(
        0x22_f1ce,
        41,
        0xae6c697175e8ff8f,
        dispose_start,
        &[0x22_f1e3, 0x22_f1ee, 0x22_f1f5],
    ),
    site(
        0x22_f1f7,
        149,
        0x97d026be08310b29,
        initialize_start,
        &[
            0x22_f20a, 0x22_f244, 0x22_f255, 0x22_f25c, 0x22_f26c, 0x22_f271, 0x22_f276, 0x22_f285,
        ],
    ),
    site(
        0x22_f28c,
        227,
        0x491b204fdb968ce7,
        update_start,
        &[
            0x22_f29f, 0x22_f2ab, 0x22_f2cc, 0x22_f2f5, 0x22_f2fb, 0x22_f303, 0x22_f30d, 0x22_f353,
            0x22_f36b,
        ],
    ),
    site(
        0x23_0616,
        64,
        0xaff7012c42d0458e,
        load_options,
        &[0x23_0622, 0x23_063f, 0x23_064f],
    ),
    site(
        0x23_0656,
        53,
        0xd9c4e710ff698614,
        options_screen,
        &[0x23_0676, 0x23_0685],
    ),
    site(
        0x23_0691,
        62,
        0x39037bfab3eeb18f,
        load_settings,
        &[0x23_069d, 0x23_06b9, 0x23_06c8],
    ),
    site(
        0x23_06cf,
        49,
        0xef84fb7d1a8bd5a8,
        settings_screen,
        &[0x23_06ec, 0x23_06fb, 0x23_0700],
    ),
    site(0x23_0700, 20, 0xe58802001891a489, settings_screen, &[]),
    site(
        0x23_0888,
        88,
        0xad3669b7ebb581f6,
        campaign,
        &[0x23_08b0, 0x23_08d1, 0x23_08d7],
    ),
    site(
        0x23_0aff,
        51,
        0x2f169753a8b79ba8,
        settings_row,
        &[0x23_0b2a, 0x23_0b30],
    ),
    site(
        0x23_0b32,
        116,
        0xcb6e838f57cbebfc,
        post_initialize_menu,
        &[
            0x23_0b43, 0x23_0b4a, 0x23_0b5d, 0x23_0b65, 0x23_0b6c, 0x23_0b71, 0x23_0b7c, 0x23_0b83,
            0x23_0b9d,
        ],
    ),
    site(
        0x23_0c2b,
        82,
        0x642199fec47d1d02,
        menu_event,
        &[0x23_0c6c, 0x23_0c78],
    ),
    site(
        0x2b_1942,
        72,
        0xa2148ac79deed599,
        settings_list,
        &[0x2b_194e, 0x2b_196c, 0x2b_1984],
    ),
    site(0x2b_198e, 19, 0xf9a13c53daf9012a, cached_profiles, &[]),
    site(
        0x2b_19bd,
        31,
        0xf88de70c13a702c5,
        dispose_items,
        &[0x2b_19d5],
    ),
    site(
        0x2b_19dc,
        64,
        0xb986e67642bb907f,
        load_game_settings,
        &[0x2b_19e8, 0x2b_1a05, 0x2b_1a15],
    ),
    site(
        0x2b_1a1c,
        96,
        0x8a8349108c22b444,
        game_settings_screen,
        &[0x2b_1a3c, 0x2b_1a4d],
    ),
    site(
        0x2b_1a9e,
        21,
        0x0b11c1fb8f655e1e,
        dispose_game_settings,
        &[0x2b_1aaa, 0x2b_1ab1],
    ),
    site(
        0x2b_1b01,
        66,
        0x932443aa50d96fa3,
        load_editing,
        &[0x2b_1b0d, 0x2b_1b31, 0x2b_1b3c],
    ),
    site(
        0x2b_1b43,
        66,
        0xf18424c25e2d18f8,
        load_creating,
        &[0x2b_1b4f, 0x2b_1b73, 0x2b_1b7e],
    ),
    site(
        0x2b_1b85,
        68,
        0x2a3a96ffc64f052a,
        load_play,
        &[0x2b_1b91, 0x2b_1bb7, 0x2b_1bc2],
    ),
    site(
        0x2b_1bc9,
        66,
        0x84920826d404ff5b,
        load_playlist,
        &[0x2b_1bd5, 0x2b_1bf9, 0x2b_1c04],
    ),
    site(0x2b_1c0b, 37, 0x43ee054996043ec4, pre_initialize, &[]),
    site(0x2b_1c30, 49, 0x257c4c16c8199b51, load_function, &[]),
    site(
        0x2b_1cca,
        150,
        0x7e3d46f5e69cb1c0,
        settings_rows,
        &[
            0x2b_1cd7, 0x2b_1cf5, 0x2b_1d2b, 0x2b_1d33, 0x2b_1d43, 0x2b_1d59,
        ],
    ),
    site(0x2b_1d60, 14, 0xfaeb399ece29cdae, settings_row_count, &[]),
];

/// The flags of a byte result.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

/// `push dword [esp + 14h]` and its like.
fn push_stack(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, offset: u32) -> Result<(), GuestFault> {
    let value = stack(cpu, mem, pc, offset)?;
    push_at(cpu, mem, pc, value)
}

/// `push ebp; mov ebp, esp; sub esp, size`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, size: u32) -> Result<(), GuestFault> {
    push_at(cpu, mem, pc, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    sub_flags(cpu, cpu.esp, size, 32);
    cpu.esp = cpu.esp.wrapping_sub(size);
    Ok(())
}

fn leave_ret(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, pops: u32) -> Out {
    cpu.eip = pc;
    leave(cpu, mem)?;
    ret(cpu, mem, pc + 1, pops)
}

/// `shl edx, cl`: a zero count leaves the flags. CF is the last bit shifted
/// out and OF is defined only for a count of one.
fn shift_edx(cpu: &mut CpuAbi) {
    let count = cpu.ecx & 31;
    if count == 0 {
        return;
    }
    let carry = cpu.edx >> (32 - count) & 1;
    cpu.edx <<= count;
    logic_flags(cpu, cpu.edx);
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= (cpu.edx >> 31 ^ carry) << 11;
    } else {
        cpu.eflags_defined &= !0x800;
    }
}

/// `shl edx, cl` with EDX one: the controller's mask.
fn shift_mask(cpu: &mut CpuAbi) {
    cpu.edx = 1;
    shift_edx(cpu);
}

/// `xor edx, edx` (or `xor eax, eax`), leaving zero's flags.
fn zero_flags(cpu: &mut CpuAbi) {
    logic_flags(cpu, 0);
}

/// `rep stosd`, one store at a time so a fault leaves the progress made.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Result<(), GuestFault> {
    let step = if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    };
    while cpu.ecx != 0 {
        write(cpu, mem, pc, cpu.edi, cpu.eax)?;
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// EAX one when bit 1 or bit 0 of the widget's byte at `+42h` is set.
fn transitioning(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    zero_flags(cpu);
    let state = byte(cpu, mem, pc + 2, cpu.eax.wrapping_add(0x42))?;
    cpu.ecx = u32::from(state >> 1);
    let set = state & 3 != 0;
    logic8(cpu, state >> 1 & 1);
    if state & 2 == 0 {
        logic8(cpu, state & 1);
    }
    cpu.eax = 0;
    zero_flags(cpu);
    if set {
        inc_flags(cpu, 0);
        cpu.eax = 1;
        return ret(cpu, mem, 0x22_f117, 0);
    }
    ret(cpu, mem, 0x22_f113, 0)
}

/// Marks the request, then allocates, constructs and shows the screen.
fn load_start(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const E: u32 = 0x22_f11e;
    match pc - E {
        0 => {
            push_at(cpu, mem, E, cpu.ebx)?;
            cpu.ebx = stack(cpu, mem, E + 1, 8)?;
            let flags = byte(cpu, mem, E + 5, cpu.ebx)? | 4;
            set_byte(cpu, mem, E + 5, cpu.ebx, flags)?;
            logic8(cpu, flags);
            push_at(cpu, mem, E + 8, cpu.edi)?;
            push_at(cpu, mem, E + 9, 0x728)?;
            call(cpu, mem, E + 0xe, ALLOCATE, E + 0x13)
        }
        0x38 => {
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, E + 0x3a)?;
            cpu.ebx = pop_at(cpu, mem, E + 0x3b)?;
            ret(cpu, mem, E + 0x3c, 4)
        }
        offset => {
            if offset == 0x13 {
                logic_flags(cpu, cpu.eax);
                if cpu.eax != 0 {
                    cpu.ecx = 0;
                    zero_flags(cpu);
                    cpu.eip = E + 0x19;
                    cpu.ecx = u16::from_le_bytes(mem.read(cpu.ebx.wrapping_add(2))?).into();
                    push_at(cpu, mem, E + 0x1d, cpu.ecx)?;
                    for (at, field) in [(0x1e, 8), (0x21, 4)] {
                        let value = read(cpu, mem, E + at, cpu.ebx.wrapping_add(field))?;
                        push_at(cpu, mem, E + at, value)?;
                    }
                    return call(cpu, mem, E + 0x24, 0x22_f15d, E + 0x29);
                }
                cpu.edi = 0;
                zero_flags(cpu);
            } else {
                cpu.edi = cpu.eax;
            }
            set_byte(cpu, mem, E + 0x2f, cpu.edi.wrapping_add(0x6c), 1)?;
            call(cpu, mem, E + 0x33, SHOW_SCREEN, E + 0x38)
        }
    }
}

/// A loader whose constructor takes the screen in EDI, or in a saved ESI.
fn loader(
    entry: u32,
    size: u32,
    ctor: u32,
    in_esi: bool,
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Out {
    let extra = if in_esi { 1 } else { 0 };
    let shown = if in_esi { 0x39 } else { 0x37 };
    let offset = pc - entry;
    if offset == 0 {
        push_at(cpu, mem, entry, cpu.ebx)?;
        push_at(cpu, mem, entry + 1, cpu.edi)?;
        push_at(cpu, mem, entry + 2, size)?;
        return call(cpu, mem, entry + 7, ALLOCATE, entry + 0xc);
    }
    if offset == shown {
        cpu.eax = cpu.edi;
        cpu.edi = pop_at(cpu, mem, pc + 2)?;
        cpu.ebx = pop_at(cpu, mem, pc + 3)?;
        return ret(cpu, mem, pc + 4, 4);
    }
    if offset == 0xc {
        logic_flags(cpu, cpu.eax);
        cpu.ebx = stack(cpu, mem, entry + 0xe, 0xc)?;
        if cpu.eax != 0 {
            cpu.ecx = 0;
            zero_flags(cpu);
            cpu.eip = entry + 0x16;
            cpu.ecx = u16::from_le_bytes(mem.read(cpu.ebx.wrapping_add(2))?).into();
            let mut at = entry + 0x1a;
            if in_esi {
                push_at(cpu, mem, at, cpu.esi)?;
                cpu.esi = cpu.eax;
                at += 3;
            } else {
                cpu.edi = cpu.eax;
                at += 2;
            }
            push_at(cpu, mem, at, cpu.ecx)?;
            for (skip, field) in [(1, 8), (4, 4)] {
                let value = read(cpu, mem, at + skip, cpu.ebx.wrapping_add(field))?;
                push_at(cpu, mem, at + skip, value)?;
            }
            return call(cpu, mem, at + 7, ctor, at + 0xc);
        }
        cpu.edi = 0;
        zero_flags(cpu);
    } else {
        cpu.edi = cpu.eax;
        if in_esi {
            cpu.esi = pop_at(cpu, mem, entry + 0x2b)?;
        }
    }
    let show = entry + 0x2e + 2 * extra;
    set_byte(cpu, mem, show, cpu.edi.wrapping_add(0x6c), 1)?;
    call(cpu, mem, show + 4, SHOW_SCREEN, entry + shown)
}

fn load_options(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loader(0x23_0616, 0x1d44, 0x23_0656, true, pc, cpu, mem)
}

fn load_settings(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loader(0x23_0691, 0x838, 0x23_06cf, false, pc, cpu, mem)
}

fn load_game_settings(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loader(0x2b_19dc, 0x19b8, 0x2b_1a1c, true, pc, cpu, mem)
}

fn start_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x22_f15d => {
            push_at(cpu, mem, pc, cpu.edi)?;
            push_stack(cpu, mem, 0x22_f15e, 0x10)?;
            cpu.edi = cpu.eax;
            push_stack(cpu, mem, 0x22_f164, 0x10)?;
            push_stack(cpu, mem, 0x22_f168, 0x10)?;
            push_at(cpu, mem, 0x22_f16c, 9)?;
            call(cpu, mem, 0x22_f16e, 0x22_f5ca, 0x22_f173)
        }
        0x22_f173 => {
            push_stack(cpu, mem, pc, 0x10)?;
            cpu.eax = cpu.edi.wrapping_add(0x610);
            push_at(cpu, mem, 0x22_f17d, 0)?;
            write(cpu, mem, 0x22_f17f, cpu.edi, 0x45_87d0)?;
            call(cpu, mem, 0x22_f185, 0x25_3c8b, 0x22_f18a)
        }
        _ => {
            cpu.eax = cpu.edi.wrapping_add(0x710);
            for (at, field) in [(0x22_f190, 8), (0x22_f194, 4), (0x22_f198, 0xc)] {
                let slot = cpu.eax.wrapping_add(field);
                read(cpu, mem, at, slot)?;
                write(cpu, mem, at, slot, 0)?;
                zero_flags(cpu);
            }
            write(cpu, mem, 0x22_f19c, cpu.eax.wrapping_add(0x10), cpu.edi)?;
            write(cpu, mem, 0x22_f19f, cpu.eax, 0x45_bdb0)?;
            write(cpu, mem, 0x22_f1a5, cpu.eax.wrapping_add(0x14), 0x22_f3b5)?;
            cpu.eax = cpu.edi;
            cpu.edi = pop_at(cpu, mem, 0x22_f1ae)?;
            ret(cpu, mem, 0x22_f1af, 0xc)
        }
    }
}

fn dispose_start(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x22_f1ce => {
            cpu.eax = cpu.edi.wrapping_add(0x710);
            cpu.ecx = cpu.eax.wrapping_add(4);
            let mask = if cpu.eax != 0 { u32::MAX } else { 0 };
            push_at(cpu, mem, 0x22_f1db, cpu.esi)?;
            cpu.eax = mask & cpu.ecx;
            logic_flags(cpu, cpu.eax);
            call(cpu, mem, 0x22_f1de, 0x22_f092, 0x22_f1e3)
        }
        0x22_f1e3 => {
            cpu.esi = cpu.edi.wrapping_add(0x610);
            call(cpu, mem, 0x22_f1e9, 0x19_b8b1, 0x22_f1ee)
        }
        0x22_f1ee => {
            cpu.esi = cpu.edi;
            call(cpu, mem, 0x22_f1f0, 0x14_73d0, 0x22_f1f5)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x22_f1f5)?;
            ret(cpu, mem, 0x22_f1f6, 0)
        }
    }
}

fn initialize_start(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let local = |cpu: &CpuAbi, down: u32| cpu.ebp.wrapping_sub(down);
    match pc {
        0x22_f1f7 => {
            frame(cpu, mem, pc, 0x6c)?;
            push_at(cpu, mem, 0x22_f1fd, cpu.ebx)?;
            push_at(cpu, mem, 0x22_f1fe, cpu.esi)?;
            cpu.ebx = cpu.ecx;
            cpu.esi = read(cpu, mem, 0x22_f201, cpu.ebx.wrapping_add(0x70))?;
            push_at(cpu, mem, 0x22_f204, cpu.edi)?;
            call(cpu, mem, 0x22_f205, 0x14_80ff, 0x22_f20a)
        }
        0x22_f20a => {
            write(cpu, mem, pc, local(cpu, 4), cpu.eax)?;
            cpu.eax = 1;
            zero_flags(cpu);
            inc_flags(cpu, 0);
            cpu.ecx = 0;
            zero_flags(cpu);
            write(cpu, mem, 0x22_f212, local(cpu, 0x68), 1)?;
            write(cpu, mem, 0x22_f215, local(cpu, 0x64), 1)?;
            write(cpu, mem, 0x22_f218, local(cpu, 0x6c), 0)?;
            cpu.eax = local(cpu, 4);
            write(cpu, mem, 0x22_f21e, local(cpu, 0x60), cpu.eax)?;
            write(cpu, mem, 0x22_f221, local(cpu, 0x5c), 0)?;
            write(cpu, mem, 0x22_f224, local(cpu, 0x58), 0)?;
            push_at(cpu, mem, 0x22_f227, 0x14)?;
            cpu.eax = 0;
            zero_flags(cpu);
            cpu.ecx = pop_at(cpu, mem, 0x22_f22b)?;
            cpu.edi = local(cpu, 0x54);
            fill(cpu, mem, 0x22_f22f)?;
            cpu.esi = cpu.ebx.wrapping_add(0x610);
            cpu.eax = local(cpu, 0x6c);
            cpu.ecx = cpu.ebx;
            write(cpu, mem, 0x22_f23c, local(cpu, 4), cpu.esi)?;
            call(cpu, mem, 0x22_f23f, 0x22_f8df, 0x22_f244)
        }
        0x22_f244 => {
            cpu.edx = cpu.ebx.wrapping_add(0x710);
            cpu.ecx = cpu.ebx.wrapping_add(0x70c);
            call(cpu, mem, 0x22_f250, 0x22_f4cd, 0x22_f255)
        }
        0x22_f255 => {
            cpu.ecx = cpu.ebx;
            call(cpu, mem, 0x22_f257, 0x22_e315, 0x22_f25c)
        }
        0x22_f25c => {
            let owner = read(cpu, mem, pc, cpu.ebx.wrapping_add(0x620))?;
            sub_flags(cpu, owner, cpu.ebx, 32);
            if owner != cpu.ebx {
                return call(cpu, mem, 0x22_f26c, 0x6_cb60, 0x22_f271);
            }
            cpu.eax = read(cpu, mem, 0x22_f264, cpu.ebx)?;
            push_at(cpu, mem, 0x22_f266, cpu.esi)?;
            cpu.ecx = cpu.ebx;
            let target = read(cpu, mem, 0x22_f269, cpu.eax.wrapping_add(0x1c))?;
            call(cpu, mem, 0x22_f269, target, 0x22_f26c)
        }
        0x22_f26c => call(cpu, mem, pc, 0x6_cb60, 0x22_f271),
        0x22_f271 => call(cpu, mem, pc, 0x19_06b4, 0x22_f276),
        0x22_f276 => {
            cpu.eax = read(cpu, mem, pc, TIME)?;
            write(cpu, mem, 0x22_f27b, SEEN_TIME, cpu.eax)?;
            call(cpu, mem, 0x22_f280, 0x14_a1c3, 0x22_f285)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x22_f285)?;
            cpu.esi = pop_at(cpu, mem, 0x22_f286)?;
            cpu.ebx = pop_at(cpu, mem, 0x22_f287)?;
            leave_ret(cpu, mem, 0x22_f288, 4)
        }
    }
}

/// EBP-relative: `-8` the screen, `-4` and `-0ch` the sprite walk.
fn update_start(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x22_f28c => {
            frame(cpu, mem, pc, 0x2c)?;
            cpu.eax = 0x54_d84c;
            write(cpu, mem, 0x22_f297, cpu.ebp.wrapping_sub(8), cpu.ecx)?;
            call(cpu, mem, 0x22_f29a, 0x14_73b6, 0x22_f29f)
        }
        0x22_f29f => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return preload(cpu, mem);
            }
            cpu.eax = read(cpu, mem, 0x22_f2a3, cpu.ebp.wrapping_sub(8))?;
            call(cpu, mem, 0x22_f2a6, 0x22_f0ff, 0x22_f2ab)
        }
        0x22_f2ab => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                return preload(cpu, mem);
            }
            cpu.eax = 0;
            zero_flags(cpu);
            next_user(cpu, mem)
        }
        0x22_f2cc => {
            sub_flags(cpu, cpu.eax, u32::MAX, 32);
            if cpu.eax != u32::MAX {
                return next_user(cpu, mem);
            }
            preload(cpu, mem)
        }
        0x22_f2f5 => {
            cpu.eax = cpu.ecx;
            push_at(cpu, mem, 0x22_f2f7, cpu.eax)?;
            let target = read(cpu, mem, 0x22_f2f8, cpu.ebp.wrapping_sub(0x10))?;
            call(cpu, mem, 0x22_f2f8, target, 0x22_f2fb)
        }
        0x22_f2fb => {
            push_at(cpu, mem, pc, 5)?;
            cpu.eax = pop_at(cpu, mem, 0x22_f2fd)?;
            call(cpu, mem, 0x22_f2fe, 0x23_6299, 0x22_f303)
        }
        0x22_f303 => preload(cpu, mem),
        0x22_f30d => {
            cpu.edi = cpu.eax;
            cpu.ebx = 0;
            zero_flags(cpu);
            let count = read(cpu, mem, 0x22_f311, cpu.edi.wrapping_add(0x38))?;
            sub_flags(cpu, count, 0, 32);
            if count as i32 <= 0 {
                return finish_update(cpu, mem);
            }
            push_at(cpu, mem, 0x22_f316, cpu.esi)?;
            bitmaps(cpu, mem)
        }
        0x22_f353 => {
            let offset = cpu.ebp.wrapping_sub(4);
            let value = read(cpu, mem, pc, offset)?;
            write(cpu, mem, pc, offset, value.wrapping_add(0x74))?;
            add_flags(cpu, value, 0x74);
            let counter = cpu.ebp.wrapping_sub(0xc);
            let left = read(cpu, mem, 0x22_f357, counter)?;
            write(cpu, mem, 0x22_f357, counter, left.wrapping_sub(1))?;
            let carry = cpu.eflags & 1;
            sub_flags(cpu, left, 1, 32);
            cpu.eflags = cpu.eflags & !1 | carry;
            if left != 1 {
                return sprite(cpu, mem);
            }
            if next_bitmap(cpu, mem)? {
                return bitmaps(cpu, mem);
            }
            cpu.esi = pop_at(cpu, mem, 0x22_f362)?;
            finish_update(cpu, mem)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x22_f36b)?;
            cpu.ebx = pop_at(cpu, mem, 0x22_f36c)?;
            leave_ret(cpu, mem, 0x22_f36d, 0)
        }
    }
}

/// From `0x22f2b1`: the first controller with its flag set opens the dialog.
fn next_user(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ecx = cpu.eax;
    cpu.ecx = imul(cpu, cpu.ecx, 0xc70);
    cpu.ecx = read(cpu, mem, 0x22_f2b9, USERS.wrapping_add(cpu.ecx))?;
    cpu.ecx >>= 4;
    logic8(cpu, cpu.ecx as u8 & 1);
    if cpu.ecx & 1 == 0 {
        return call(cpu, mem, 0x22_f2c7, 0x19_0262, 0x22_f2cc);
    }
    let slot = cpu.ebp.wrapping_sub(0x20);
    read(cpu, mem, 0x22_f2d3, slot)?;
    write(cpu, mem, 0x22_f2d3, slot, 0)?;
    cpu.edx = 0;
    zero_flags(cpu);
    cpu.ecx = cpu.eax;
    push_at(cpu, mem, 0x22_f2db, 0x14_752c)?;
    inc_flags(cpu, 0);
    shift_mask(cpu);
    push_at(cpu, mem, 0x22_f2e3, 4)?;
    push_at(cpu, mem, 0x22_f2e5, 5)?;
    cpu.eax &= 0xffff_0000;
    zero_flags(cpu);
    push_at(cpu, mem, 0x22_f2ea, cpu.edx)?;
    cpu.edx = 0;
    zero_flags(cpu);
    cpu.ecx = cpu.ebp.wrapping_sub(0x2c);
    call(cpu, mem, 0x22_f2f0, BIND_LOADER, 0x22_f2f5)
}

/// From `0x22f303`: asks for the screen's bitmap list.
fn preload(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x22_f303, cpu.ebp.wrapping_sub(8))?;
    push_at(cpu, mem, 0x22_f306, cpu.ebx)?;
    push_at(cpu, mem, 0x22_f307, cpu.edi)?;
    call(cpu, mem, 0x22_f308, 0x22_f871, 0x22_f30d)
}

/// `inc ebx; cmp ebx, [edi+38h]; jl`.
fn next_bitmap(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    inc_flags(cpu, cpu.ebx);
    cpu.ebx = cpu.ebx.wrapping_add(1);
    let count = read(cpu, mem, 0x22_f35d, cpu.edi.wrapping_add(0x38))?;
    sub_flags(cpu, cpu.ebx, count, 32);
    Ok((cpu.ebx as i32) < count as i32)
}

/// From `0x22f317`: the next bitmap tag with sprites to touch.
fn bitmaps(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    loop {
        cpu.eax = read(cpu, mem, 0x22_f317, cpu.edi.wrapping_add(0x3c))?;
        cpu.eax = cpu.eax.wrapping_add(cpu.ebx.wrapping_mul(8));
        cpu.eax = read(cpu, mem, 0x22_f31d, cpu.eax.wrapping_add(4))?;
        sub_flags(cpu, cpu.eax, u32::MAX, 32);
        if cpu.eax != u32::MAX {
            cpu.ecx = read(cpu, mem, 0x22_f325, TAGS)?;
            cpu.eax = (cpu.eax & 0xffff) << 4;
            logic_flags(cpu, cpu.eax);
            let at = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8);
            cpu.esi = read(cpu, mem, 0x22_f333, at)?;
            cpu.eax = read(cpu, mem, 0x22_f337, cpu.esi.wrapping_add(0x44))?;
            logic_flags(cpu, cpu.eax);
            if cpu.eax as i32 > 0 {
                let offset = cpu.ebp.wrapping_sub(4);
                read(cpu, mem, 0x22_f33e, offset)?;
                write(cpu, mem, 0x22_f33e, offset, 0)?;
                zero_flags(cpu);
                write(cpu, mem, 0x22_f342, cpu.ebp.wrapping_sub(0xc), cpu.eax)?;
                return sprite(cpu, mem);
            }
        }
        if !next_bitmap(cpu, mem)? {
            break;
        }
    }
    cpu.esi = pop_at(cpu, mem, 0x22_f362)?;
    finish_update(cpu, mem)
}

fn sprite(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x22_f345, cpu.esi.wrapping_add(0x48))?;
    let offset = read(cpu, mem, 0x22_f348, cpu.ebp.wrapping_sub(4))?;
    add_flags(cpu, cpu.eax, offset);
    cpu.eax = cpu.eax.wrapping_add(offset);
    cpu.xmm[2] = [0; 16];
    call(cpu, mem, 0x22_f34e, 0x1_2360, 0x22_f353)
}

fn finish_update(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.ecx = read(cpu, mem, 0x22_f363, cpu.ebp.wrapping_sub(8))?;
    call(cpu, mem, 0x22_f366, 0x22_e391, 0x22_f36b)
}

/// The shared head of a screen constructor: the base screen with its list at
/// `+614h` (in `list`), from the object in `object`.
fn base_screen(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    entry: u32,
    object: u32,
    list: u32,
    id: u32,
    call_at: u32,
) -> Out {
    push_at(cpu, mem, entry + 7, list)?;
    push_stack(cpu, mem, entry + 8, 0x14)?;
    cpu.eax = object;
    push_stack(cpu, mem, entry + 0xe, 0x14)?;
    push_stack(cpu, mem, entry + 0x12, 0x14)?;
    push_at(cpu, mem, entry + 0x16, id)?;
    call(cpu, mem, entry + call_at, SCREEN_CTOR, entry + call_at + 5)
}

fn options_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x23_0656 => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            cpu.ebx = cpu.esi.wrapping_add(0x614);
            base_screen(cpu, mem, pc, cpu.esi, cpu.ebx, 0xda, 0x1b)
        }
        0x23_0676 => {
            push_stack(cpu, mem, pc, 0x10)?;
            write(cpu, mem, 0x23_067a, cpu.esi, 0x45_8a00)?;
            call(cpu, mem, 0x23_0680, 0x2b_14dc, 0x23_0685)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.ebx = pop_at(cpu, mem, 0x23_0687)?;
            ret(cpu, mem, 0x23_0688, 0xc)
        }
    }
}

fn settings_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x23_06cf => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.edi.wrapping_add(0x614);
            base_screen(cpu, mem, pc, cpu.edi, cpu.esi, 0x13, 0x18)
        }
        0x23_06ec => {
            push_stack(cpu, mem, pc, 0x10)?;
            write(cpu, mem, 0x23_06f0, cpu.edi, 0x45_8ac8)?;
            call(cpu, mem, 0x23_06f6, 0x2b_1cca, 0x23_06fb)
        }
        0x23_06fb => call(cpu, mem, pc, 0x14_8a58, 0x23_0700),
        _ => {
            read(cpu, mem, 0x23_0700, 0x54_e7bc)?;
            write(cpu, mem, 0x23_0700, 0x54_e7bc, u32::MAX)?;
            logic_flags(cpu, u32::MAX);
            set_byte(cpu, mem, 0x23_0707, 0x54_e7b8, 0)?;
            cpu.eax = cpu.edi;
            cpu.esi = pop_at(cpu, mem, 0x23_0710)?;
            ret(cpu, mem, 0x23_0711, 0xc)
        }
    }
}

/// Main menu row zero: asks first in guest mode, else loads Campaign Options.
fn campaign(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x23_0888 => {
            frame(cpu, mem, pc, 0x20)?;
            cpu.eax = read(cpu, mem, 0x23_088e, cpu.eax)?;
            cpu.edx = 0;
            cpu.ecx = 0;
            zero_flags(cpu);
            inc_flags(cpu, 0);
            cpu.edx = 1;
            let guest = byte(cpu, mem, 0x23_0895, GUEST_MODE)?;
            sub_flags(cpu, guest.into(), 0, 8);
            if guest != 0 {
                push_at(cpu, mem, 0x23_089d, cpu.ecx)?;
                push_at(cpu, mem, 0x23_089e, cpu.ecx)?;
                cpu.ecx = read(cpu, mem, 0x23_089f, cpu.eax.wrapping_add(4))?;
                shift_mask(cpu);
                push_at(cpu, mem, 0x23_08a4, cpu.edx)?;
                push_at(cpu, mem, 0x23_08a5, 4)?;
                push_at(cpu, mem, 0x23_08a7, 0x32)?;
                push_at(cpu, mem, 0x23_08a9, 1)?;
                return call(cpu, mem, 0x23_08ab, ASK, 0x23_08b0);
            }
            write(cpu, mem, 0x23_08b2, cpu.ebp.wrapping_sub(0x14), cpu.ecx)?;
            cpu.ecx = read(cpu, mem, 0x23_08b5, cpu.eax.wrapping_add(4))?;
            push_at(cpu, mem, 0x23_08b8, 0x23_0616)?;
            shift_mask(cpu);
            push_at(cpu, mem, 0x23_08bf, 4)?;
            push_at(cpu, mem, 0x23_08c1, 3)?;
            cpu.eax &= 0xffff_0000;
            zero_flags(cpu);
            push_at(cpu, mem, 0x23_08c6, cpu.edx)?;
            cpu.edx = 0;
            zero_flags(cpu);
            cpu.ecx = cpu.ebp.wrapping_sub(0x20);
            call(cpu, mem, 0x23_08cc, BIND_LOADER, 0x23_08d1)
        }
        0x23_08b0 => leave_ret(cpu, mem, pc, 0),
        0x23_08d1 => {
            cpu.eax = cpu.ecx;
            push_at(cpu, mem, 0x23_08d3, cpu.eax)?;
            let target = read(cpu, mem, 0x23_08d4, cpu.ebp.wrapping_sub(4))?;
            call(cpu, mem, 0x23_08d4, target, 0x23_08d7)
        }
        _ => {
            set_byte(cpu, mem, 0x23_08d7, 0x54_e7cd, 1)?;
            leave_ret(cpu, mem, 0x23_08de, 0)
        }
    }
}

fn settings_row(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x23_0aff => {
            frame(cpu, mem, pc, 0x20)?;
            cpu.eax = read(cpu, mem, 0x23_0b05, cpu.eax)?;
            let slot = cpu.ebp.wrapping_sub(0x14);
            read(cpu, mem, 0x23_0b07, slot)?;
            write(cpu, mem, 0x23_0b07, slot, 0)?;
            zero_flags(cpu);
            cpu.ecx = read(cpu, mem, 0x23_0b0b, cpu.eax.wrapping_add(4))?;
            cpu.edx = 0;
            zero_flags(cpu);
            push_at(cpu, mem, 0x23_0b10, 0x23_0691)?;
            inc_flags(cpu, 0);
            shift_mask(cpu);
            push_at(cpu, mem, 0x23_0b18, 4)?;
            push_at(cpu, mem, 0x23_0b1a, 5)?;
            cpu.eax &= 0xffff_0000;
            zero_flags(cpu);
            push_at(cpu, mem, 0x23_0b1f, cpu.edx)?;
            cpu.edx = 0;
            zero_flags(cpu);
            cpu.ecx = cpu.ebp.wrapping_sub(0x20);
            call(cpu, mem, 0x23_0b25, BIND_LOADER, 0x23_0b2a)
        }
        0x23_0b2a => {
            cpu.eax = cpu.ecx;
            push_at(cpu, mem, 0x23_0b2c, cpu.eax)?;
            let target = read(cpu, mem, 0x23_0b2d, cpu.ebp.wrapping_sub(4))?;
            call(cpu, mem, 0x23_0b2d, target, 0x23_0b30)
        }
        _ => leave_ret(cpu, mem, 0x23_0b30, 0),
    }
}

fn post_initialize_menu(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x23_0b32 => {
            let pending = read(cpu, mem, pc, PENDING_DIALOG)?;
            sub_flags(cpu, pending, u32::MAX, 32);
            push_at(cpu, mem, 0x23_0b39, cpu.esi)?;
            cpu.esi = cpu.ecx;
            if pending != u32::MAX {
                return call(cpu, mem, 0x23_0b3e, 0x14_8bff, 0x23_0b43);
            }
            menu_reset(cpu, mem)
        }
        0x23_0b43 => menu_reset(cpu, mem),
        0x23_0b4a => {
            for (at, global) in [(0x23_0b4a, 0x54_e7c0), (0x23_0b51, 0x54_e7c4)] {
                read(cpu, mem, at, global)?;
                write(cpu, mem, at, global, u32::MAX)?;
                logic_flags(cpu, u32::MAX);
            }
            call(cpu, mem, 0x23_0b58, 0x19_01fc, 0x23_0b5d)
        }
        0x23_0b5d => {
            cpu.ecx = cpu.esi;
            push_at(cpu, mem, 0x23_0b5f, cpu.eax)?;
            call(cpu, mem, 0x23_0b60, 0x22_ee92, 0x23_0b65)
        }
        0x23_0b65 => {
            cpu.ecx = cpu.esi;
            call(cpu, mem, 0x23_0b67, 0x22_f672, 0x23_0b6c)
        }
        0x23_0b6c => call(cpu, mem, pc, 0x18_f911, 0x23_0b71),
        0x23_0b71 => {
            sub_flags(cpu, cpu.eax & 0xffff, 1, 16);
            if cpu.eax as u16 != 1 {
                return call(cpu, mem, 0x23_0b77, 0x14_8823, 0x23_0b7c);
            }
            menu_focus(cpu, mem)
        }
        0x23_0b7c => {
            push_at(cpu, mem, pc, 0)?;
            call(cpu, mem, 0x23_0b7e, 0x18_f1c0, 0x23_0b83)
        }
        0x23_0b83 => menu_focus(cpu, mem),
        _ => menu_done(cpu, mem),
    }
}

/// From `0x230b43`.
fn menu_reset(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    push_at(cpu, mem, 0x23_0b43, u32::MAX)?;
    call(cpu, mem, 0x23_0b45, 0x19_9a03, 0x23_0b4a)
}

/// From `0x230b83`: focuses the remembered row when it is one of five.
fn menu_focus(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = read(cpu, mem, 0x23_0b83, MENU_ROW)?;
    logic_flags(cpu, cpu.eax);
    if cpu.eax as i32 >= 0 {
        sub_flags(cpu, cpu.eax, 5, 32);
        if (cpu.eax as i32) < 5 {
            push_at(cpu, mem, 0x23_0b91, cpu.eax)?;
            cpu.eax = cpu.esi.wrapping_add(0x614);
            return call(cpu, mem, 0x23_0b98, 0x24_c591, 0x23_0b9d);
        }
    }
    menu_done(cpu, mem)
}

fn menu_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    set_byte(cpu, mem, 0x23_0b9d, 0x54_e7cd, 0)?;
    cpu.esi = pop_at(cpu, mem, 0x23_0ba4)?;
    ret(cpu, mem, 0x23_0ba5, 0)
}

/// Button 1 or 13 from a flagged controller opens its dialog.
fn menu_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x23_0c2b => {
            cpu.edx = stack(cpu, mem, pc, 4)?;
            cpu.eax = read(cpu, mem, 0x23_0c2f, cpu.edx.wrapping_add(4))?;
            cpu.eax = imul(cpu, cpu.eax, 0xc70);
            push_at(cpu, mem, 0x23_0c38, cpu.esi)?;
            push_at(cpu, mem, 0x23_0c39, cpu.edi)?;
            cpu.edi = cpu.ecx;
            cpu.ecx = read(cpu, mem, 0x23_0c3c, USERS.wrapping_add(cpu.eax))?;
            cpu.ecx >>= 4;
            logic8(cpu, cpu.ecx as u8 & 1);
            if cpu.ecx & 1 != 0 {
                let kind = read(cpu, mem, 0x23_0c4a, cpu.edx)?;
                sub_flags(cpu, kind, 5, 32);
                if kind == 5 {
                    cpu.esi = read(cpu, mem, 0x23_0c4f, cpu.edx.wrapping_add(8))?;
                    sub_flags(cpu, cpu.esi, 1, 32);
                    cpu.esi = cpu.esi.wrapping_sub(1);
                    let mut accept = cpu.esi == 0;
                    if !accept {
                        sub_flags(cpu, cpu.esi, 0xc, 32);
                        cpu.esi = cpu.esi.wrapping_sub(0xc);
                        accept = cpu.esi == 0;
                    }
                    if accept {
                        push_at(cpu, mem, 0x23_0c5a, 0x30)?;
                        cpu.eax = cpu.eax.wrapping_add(0x54_eae8);
                        cpu.ecx = 0x23_0c7d;
                        return call(cpu, mem, 0x23_0c67, 0x24_b6ea, 0x23_0c6c);
                    }
                }
            }
            push_at(cpu, mem, 0x23_0c70, cpu.edx)?;
            cpu.ecx = cpu.edi;
            call(cpu, mem, 0x23_0c73, 0x23_00ea, 0x23_0c78)
        }
        _ => {
            if pc == 0x23_0c6c {
                set_al(cpu, 1);
            }
            cpu.edi = pop_at(cpu, mem, 0x23_0c78)?;
            cpu.esi = pop_at(cpu, mem, 0x23_0c79)?;
            ret(cpu, mem, 0x23_0c7a, 4)
        }
    }
}

/// EAX the list: six items and their second array.
fn settings_list(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_1942 => {
            push_at(cpu, mem, pc, cpu.esi)?;
            push_stack(cpu, mem, 0x2b_1943, 8)?;
            cpu.esi = cpu.eax;
            call(cpu, mem, 0x2b_1949, 0x24_9f0d, 0x2b_194e)
        }
        0x2b_194e => {
            push_at(cpu, mem, pc, 0x24_abae)?;
            push_at(cpu, mem, 0x2b_1953, 6)?;
            push_at(cpu, mem, 0x2b_1955, 0x80)?;
            cpu.eax = cpu.esi.wrapping_add(0xa8);
            push_at(cpu, mem, 0x2b_1960, cpu.eax)?;
            write(cpu, mem, 0x2b_1961, cpu.esi, 0x45_af88)?;
            call(cpu, mem, 0x2b_1967, BUILD_ITEMS, 0x2b_196c)
        }
        0x2b_196c => {
            push_at(cpu, mem, pc, 0x18_f35e)?;
            push_at(cpu, mem, 0x2b_1971, 6)?;
            push_at(cpu, mem, 0x2b_1973, 0x248)?;
            cpu.eax = cpu.esi.wrapping_add(0x3a8);
            push_at(cpu, mem, 0x2b_197e, cpu.eax)?;
            call(cpu, mem, 0x2b_197f, BUILD_ITEMS, 0x2b_1984)
        }
        _ => {
            cpu.eax = cpu.esi;
            cpu.esi = pop_at(cpu, mem, 0x2b_1986)?;
            ret(cpu, mem, 0x2b_1987, 4)
        }
    }
}

fn cached_profiles(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    cpu.eax = stack(cpu, mem, pc, 4)?;
    write(cpu, mem, 0x2b_1992, cpu.eax, 6)?;
    cpu.eax = cpu.ecx.wrapping_add(0x3a8);
    ret(cpu, mem, 0x2b_199e, 4)
}

/// ESI the list: destroys its items, then tail-calls the base.
fn dispose_items(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    if pc == 0x2b_19bd {
        push_at(cpu, mem, pc, 0x14_750b)?;
        push_at(cpu, mem, 0x2b_19c2, 6)?;
        push_at(cpu, mem, 0x2b_19c4, 0x80)?;
        cpu.eax = cpu.esi.wrapping_add(0xa8);
        push_at(cpu, mem, 0x2b_19cf, cpu.eax)?;
        return call(cpu, mem, 0x2b_19d0, 0x3_18d0, 0x2b_19d5);
    }
    cpu.eax = cpu.esi;
    cpu.eip = 0x2b_19d7;
    Ok(TransferAbi::jump(0x18_f3f0))
}

fn game_settings_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_1a1c => {
            push_at(cpu, mem, pc, cpu.edi)?;
            cpu.edi = cpu.esi.wrapping_add(0x614);
            base_screen(cpu, mem, pc, cpu.esi, cpu.edi, 0xc1, 0x1b)
        }
        0x2b_1a3c => {
            push_stack(cpu, mem, pc, 0x10)?;
            cpu.eax = cpu.edi;
            write(cpu, mem, 0x2b_1a42, cpu.esi, 0x45_b0b8)?;
            call(cpu, mem, 0x2b_1a48, 0x2b_1942, 0x2b_1a4d)
        }
        _ => {
            cpu.edx = cpu.esi.wrapping_add(0x176c);
            read(cpu, mem, 0x2b_1a53, cpu.edx)?;
            write(cpu, mem, 0x2b_1a53, cpu.edx, u32::MAX)?;
            logic_flags(cpu, u32::MAX);
            push_at(cpu, mem, 0x2b_1a56, 0x78)?;
            cpu.eax = 0;
            zero_flags(cpu);
            cpu.ecx = pop_at(cpu, mem, 0x2b_1a5a)?;
            cpu.edi = cpu.edx.wrapping_add(4);
            fill(cpu, mem, 0x2b_1a5e)?;
            set_byte(cpu, mem, 0x2b_1a60, cpu.esi.wrapping_add(0x19b4), 0)?;
            cpu.ecx = 0x92;
            cpu.edi = cpu.edx;
            set_byte(cpu, mem, 0x2b_1a6d, cpu.esi.wrapping_add(0x69d), 1)?;
            fill(cpu, mem, 0x2b_1a74)?;
            cpu.eax = cpu.esi;
            cpu.edi = pop_at(cpu, mem, 0x2b_1a78)?;
            ret(cpu, mem, 0x2b_1a79, 0xc)
        }
    }
}

fn dispose_game_settings(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc {
        0x2b_1a9e => {
            push_at(cpu, mem, pc, cpu.esi)?;
            cpu.esi = cpu.edi.wrapping_add(0x614);
            call(cpu, mem, 0x2b_1aa5, 0x2b_19bd, 0x2b_1aaa)
        }
        0x2b_1aaa => {
            cpu.esi = cpu.edi;
            call(cpu, mem, 0x2b_1aac, 0x14_73d0, 0x2b_1ab1)
        }
        _ => {
            cpu.esi = pop_at(cpu, mem, 0x2b_1ab1)?;
            ret(cpu, mem, 0x2b_1ab2, 0)
        }
    }
}

/// A variant settings loader. The four differ only in the constructor's mode
/// pushes and where they sit; `None` pushes EDI, which is zero.
struct Variant {
    entry: u32,
    before: &'static [(u32, Option<u32>)],
    word: u32,
    after: &'static [(u32, Option<u32>)],
    keep: u32,
}

fn variant(v: &Variant, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let entry = v.entry;
    // The constructor call; the tail is at fixed offsets from it.
    let built = entry + v.keep + 9;
    if pc == entry {
        push_at(cpu, mem, entry, cpu.ebx)?;
        push_at(cpu, mem, entry + 1, cpu.edi)?;
        push_at(cpu, mem, entry + 2, 0xb3c)?;
        return call(cpu, mem, entry + 7, ALLOCATE, entry + 0xc);
    }
    if pc == built + 0x10 {
        cpu.eax = cpu.edi;
        cpu.edi = pop_at(cpu, mem, pc + 2)?;
        cpu.ebx = pop_at(cpu, mem, pc + 3)?;
        return ret(cpu, mem, pc + 4, 4);
    }
    if pc == entry + 0xc {
        cpu.ebx = stack(cpu, mem, pc, 0xc)?;
        cpu.edi = 0;
        zero_flags(cpu);
        sub_flags(cpu, cpu.eax, 0, 32);
        if cpu.eax != 0 {
            for &(at, value) in v.before {
                push_at(cpu, mem, entry + at, value.unwrap_or(0))?;
            }
            cpu.ecx = 0;
            zero_flags(cpu);
            cpu.eip = entry + v.word;
            cpu.ecx = u16::from_le_bytes(mem.read(cpu.ebx.wrapping_add(2))?).into();
            for &(at, value) in v.after {
                push_at(cpu, mem, entry + at, value.unwrap_or(0))?;
            }
            cpu.edi = cpu.eax;
            let at = entry + v.keep + 2;
            push_at(cpu, mem, at, cpu.ecx)?;
            for (skip, field) in [(1, 8), (4, 4)] {
                let value = read(cpu, mem, at + skip, cpu.ebx.wrapping_add(field))?;
                push_at(cpu, mem, at + skip, value)?;
            }
            return call(cpu, mem, built, 0x2b_1ab3, built + 5);
        }
    } else {
        cpu.edi = cpu.eax;
    }
    set_byte(cpu, mem, built + 7, cpu.edi.wrapping_add(0x6c), 1)?;
    call(cpu, mem, built + 0xb, SHOW_SCREEN, built + 0x10)
}

fn load_editing(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const V: Variant = Variant {
        entry: 0x2b_1b01,
        before: &[(0x16, None), (0x17, None)],
        word: 0x1a,
        after: &[(0x1e, Some(1)), (0x20, Some(0x3c))],
        keep: 0x22,
    };
    variant(&V, pc, cpu, mem)
}

fn load_creating(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const V: Variant = Variant {
        entry: 0x2b_1b43,
        before: &[(0x16, None), (0x17, Some(1))],
        word: 0x1b,
        after: &[(0x1f, None), (0x20, Some(0x3c))],
        keep: 0x22,
    };
    variant(&V, pc, cpu, mem)
}

fn load_play(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const V: Variant = Variant {
        entry: 0x2b_1b85,
        before: &[(0x16, None), (0x17, None)],
        word: 0x1a,
        after: &[(0x1e, None), (0x1f, Some(0xcf))],
        keep: 0x24,
    };
    variant(&V, pc, cpu, mem)
}

fn load_playlist(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    const V: Variant = Variant {
        entry: 0x2b_1bc9,
        before: &[(0x16, Some(1)), (0x18, None)],
        word: 0x1b,
        after: &[(0x1f, None), (0x20, Some(0x3c))],
        keep: 0x22,
    };
    variant(&V, pc, cpu, mem)
}

fn pre_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    for (at, from, to) in [(0, 0xb38, 0xb1c), (0xc, 0xb39, 0xb1d), (0x18, 0xb3a, 0xb1e)] {
        let value = byte(cpu, mem, pc + at, cpu.ecx.wrapping_add(from))?;
        set_al(cpu, value);
        set_byte(cpu, mem, pc + at + 6, cpu.ecx.wrapping_add(to), value)?;
    }
    ret(cpu, mem, 0x2b_1c2f, 0)
}

/// The loader matching the screen's three mode bytes.
fn load_function(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    set_al(cpu, 0);
    zero_flags(cpu);
    for (at, field, loader, end) in [
        (pc + 2, 0xb39, 0x2b_1b43, 0x2b_1c3f),
        (0x2b_1c40, 0xb38, 0x2b_1b01, 0x2b_1c4d),
    ] {
        let mode = byte(cpu, mem, at, cpu.ecx.wrapping_add(field))?;
        sub_flags(cpu, mode.into(), 0, 8);
        if mode != 0 {
            cpu.eax = loader;
            return ret(cpu, mem, end, 0);
        }
    }
    let mode = byte(cpu, mem, 0x2b_1c4e, cpu.ecx.wrapping_add(0xb3a))?;
    sub_flags(cpu, mode.into(), 0, 8);
    cpu.eax = if mode != 0 { 0x2b_1bc9 } else { 0x2b_1b85 };
    ret(cpu, mem, 0x2b_1c60, 0)
}

/// ESI the list: its three items, its datum array and its row handler.
fn settings_rows(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    let list = cpu.esi;
    match pc {
        0x2b_1cca => {
            push_at(cpu, mem, pc, cpu.ebx)?;
            push_at(cpu, mem, 0x2b_1ccb, cpu.edi)?;
            push_stack(cpu, mem, 0x2b_1ccc, 0xc)?;
            cpu.eax = cpu.esi;
            call(cpu, mem, 0x2b_1cd2, 0x24_bb00, 0x2b_1cd7)
        }
        0x2b_1cd7 => {
            push_at(cpu, mem, pc, 0x24_abae)?;
            push_at(cpu, mem, 0x2b_1cdc, 3)?;
            push_at(cpu, mem, 0x2b_1cde, 0x80)?;
            cpu.eax = list.wrapping_add(0x88);
            push_at(cpu, mem, 0x2b_1ce9, cpu.eax)?;
            write(cpu, mem, 0x2b_1cea, list, 0x45_b060)?;
            call(cpu, mem, 0x2b_1cf0, BUILD_ITEMS, 0x2b_1cf5)
        }
        0x2b_1cf5 => {
            push_at(cpu, mem, pc, 4)?;
            cpu.edi = list.wrapping_add(0x208);
            cpu.ebx = 0;
            zero_flags(cpu);
            push_at(cpu, mem, 0x2b_1cff, 0x45_b128)?;
            for (at, field) in [(0x2b_1d04, 8), (0x2b_1d07, 4), (0x2b_1d0a, 0xc)] {
                write(cpu, mem, at, cpu.edi.wrapping_add(field), 0)?;
            }
            push_at(cpu, mem, 0x2b_1d0d, 2)?;
            write(cpu, mem, 0x2b_1d0f, cpu.edi, 0x45_bdb0)?;
            write(cpu, mem, 0x2b_1d15, cpu.edi.wrapping_add(0x10), list)?;
            write(cpu, mem, 0x2b_1d18, cpu.edi.wrapping_add(0x14), 0x2b_1da9)?;
            cpu.eax = pop_at(cpu, mem, 0x2b_1d1f)?;
            set_byte(cpu, mem, 0x2b_1d20, list.wrapping_add(0x220), 0)?;
            call(cpu, mem, 0x2b_1d26, 0x1a_480d, 0x2b_1d2b)
        }
        0x2b_1d2b => {
            write(cpu, mem, pc, list.wrapping_add(0x70), cpu.eax)?;
            call(cpu, mem, 0x2b_1d2e, 0x16_b790, 0x2b_1d33)
        }
        0x2b_1d33 | 0x2b_1d43 => {
            cpu.eax = read(cpu, mem, pc, list.wrapping_add(0x70))?;
            let first = pc == 0x2b_1d33;
            if !first {
                inc_flags(cpu, cpu.ebx);
                cpu.ebx = cpu.ebx.wrapping_add(1);
            }
            let compare = if first { 0x2b_1d36 } else { 0x2b_1d47 };
            let count = read(cpu, mem, compare, cpu.eax.wrapping_add(0x20))?;
            let more = if first {
                sub_flags(cpu, count, cpu.ebx, 32);
                count as i32 > cpu.ebx as i32
            } else {
                sub_flags(cpu, cpu.ebx, count, 32);
                (cpu.ebx as i32) < count as i32
            };
            if more {
                cpu.edx = read(cpu, mem, 0x2b_1d3b, list.wrapping_add(0x70))?;
                return call(cpu, mem, 0x2b_1d3e, 0x16_b840, 0x2b_1d43);
            }
            cpu.ecx = list.wrapping_add(0x84);
            cpu.edx = cpu.edi;
            call(cpu, mem, 0x2b_1d54, 0x22_f4cd, 0x2b_1d59)
        }
        _ => {
            cpu.edi = pop_at(cpu, mem, 0x2b_1d59)?;
            cpu.eax = cpu.esi;
            cpu.ebx = pop_at(cpu, mem, 0x2b_1d5c)?;
            ret(cpu, mem, 0x2b_1d5d, 4)
        }
    }
}

/// Two rows, or three with the byte at `+220h` set.
fn settings_row_count(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    zero_flags(cpu);
    cpu.eax = 0;
    let extra = byte(cpu, mem, pc + 2, cpu.ecx.wrapping_add(0x220))?;
    sub_flags(cpu, extra.into(), 0, 8);
    cpu.eax = u32::from(extra != 0);
    for _ in 0..2 {
        inc_flags(cpu, cpu.eax);
        cpu.eax += 1;
    }
    ret(cpu, mem, 0x2b_1d6d, 0)
}

#[cfg(test)]
mod tests;
