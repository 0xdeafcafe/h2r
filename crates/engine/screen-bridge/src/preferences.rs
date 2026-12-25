//! Settings and lobby preference screens: controller settings, change teams,
//! squad privacy and settings, the gameshell background pane, voice mask and
//! voice through TV, multiplayer settings, subtitles, emblem and player model.
//! Calls stay guest calls. EIP is set to the retail instruction before each
//! access, so a fault reports it.
//! The team change at 0x2b4e5a and the privacy change at 0x2b5324 alter the
//! session, so they stay in the image. So do the hooked squad settings
//! constructor, row text, row choice and update at 0x2bb4d2, 0x2bb74f,
//! 0x2bb801 and 0x2bbbf6.

mod controllers;
mod emblems;
mod models;
mod panes;
mod privacy;
mod teams;
mod voice;

use panes::focus_saved;
use voice::label_done;
use emblems::item_label;

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    Site, add_flags, byte, call, dec, inc_flags, leave, logic_flags, pop_at, push_at, read, ret,
    set_al, set_byte, set_word, site, stack, sub_flags, word, write,
};

type Out = Result<TransferAbi, GuestFault>;

const ALLOCATE: u32 = 0x1a_47fd;
const BUILD_ITEMS: u32 = 0x2_0670;
const BASE_LIST: u32 = 0x24_bb00;
const NEW_DATA: u32 = 0x1a_480d;
const VALIDATE: u32 = 0x16_b790;
const ADD_ROW: u32 = 0x16_b840;
const ADD_LIST: u32 = 0x22_f4cd;
const FOCUS_ITEM: u32 = 0x24_c591;
const INITIALIZE_LIST: u32 = 0x24_bb9c;
const FORMAT_ITEMS: u32 = 0x24_c75c;
const FIND_CHILD: u32 = 0x22_edb8;
const SET_LABEL: u32 = 0x25_3b1a;
const POST_UPDATE: u32 = 0x22_e391;
const POST_INITIALIZE: u32 = 0x22_f672;
const CLOSE: u32 = 0x22_e957;
const PARENT: u32 = 0x22_eeee;
const GO_BACK: u32 = 0x14_800c;
const BIND_LOADER: u32 = 0x14_9f49;
const PLAY_ACCEPT: u32 = 0x14_8b8c;
const FOCUSED_ITEM: u32 = 0x24_c447;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 57] = [
    (BUILD_ITEMS, 16),
    (0x5_3810, 4),
    (0x5_4fc0, 4),
    (0x6_49c0, 0),
    (0x6_c7e0, 0),
    (0xb_fe60, 4),
    (GO_BACK, 0),
    (0x14_80ff, 0),
    (PLAY_ACCEPT, 0),
    (0x14_8ada, 4),
    (0x14_8bff, 0),
    (0x14_990f, 4),
    (0x14_9ef3, 8),
    (BIND_LOADER, 16),
    (0x15_3850, 0),
    (0x15_7a40, 0),
    (0x16_b790, 0),
    (ADD_ROW, 0),
    (0x16_b990, 0),
    (0x16_bae0, 0),
    (0x18_fc44, 0),
    (0x19_a161, 0),
    (0x1a_2c81, 0),
    (ALLOCATE, 4),
    (NEW_DATA, 8),
    (0x22_e315, 0),
    (POST_UPDATE, 0),
    (CLOSE, 4),
    (FIND_CHILD, 12),
    (PARENT, 0),
    (ADD_LIST, 0),
    (0x22_f5ca, 16),
    (POST_INITIALIZE, 0),
    (0x22_f8df, 0),
    (0x23_65e0, 0),
    (BASE_LIST, 4),
    (INITIALIZE_LIST, 0),
    (FOCUSED_ITEM, 0),
    (0x24_c515, 4),
    (FOCUS_ITEM, 4),
    (FORMAT_ITEMS, 12),
    (SET_LABEL, 4),
    (0x2b_12ca, 4),
    (0x2b_2327, 0),
    (0x2b_42b6, 4),
    (0x2b_43d5, 4),
    (0x2b_44c3, 4),
    (0x2b_45a7, 4),
    (0x2b_46e4, 4),
    (0x2b_47e5, 4),
    (0x2b_5361, 0),
    (0x2b_7269, 8),
    (0x2b_730e, 4),
    (0x2b_bf06, 4),
    (0x2c_87fe, 4),
    (0x2c_b200, 4),
    (0x2c_b220, 0),
];

/// Code the bodies hand on as callbacks and do not own.
pub(crate) const REFERENCES: [u32; 10] = [
    0x24_abae, 0x2b_4e5a, 0x2b_5324, 0x2c_8858, 0x2c_8896, 0x2c_8998, 0x2c_89a8, 0x2c_89b9,
    0x2c_89ca, 0x2c_8a8f,
];

const PENDING_DIALOG: u32 = 0x54_e5d4;
const STICK_PRESET: u32 = 0x54_e6d8;
const EMBLEM_PICK: u32 = 0x54_e6f0;
const MODEL_PICK: u32 = 0x54_e6f4;
const EMBLEM_FOREGROUND: u32 = 0x54_e6f5;
const EMBLEM_BACKGROUND: u32 = 0x54_e6f6;
const EMBLEM_TOGGLE: u32 = 0x54_e6f7;
const VOICE_MASK: u32 = 0x54_e720;
const VOICE_TV: u32 = 0x54_e724;
const SUBTITLES: u32 = 0x54_e729;

/// In address order.
pub(crate) const SITES: [Site; 37] = [
    site(
        0x2b_463d,
        69,
        0x5ebf2dd646c0aa02,
        controllers::controller_initialize,
        &[0x2b_467a],
    ),
    site(
        0x2b_48c2,
        262,
        0x364457b8f396fe5c,
        controllers::controller_list,
        &[
            0x2b_48cf, 0x2b_48ed, 0x2b_491e, 0x2b_4926, 0x2b_492e, 0x2b_4949, 0x2b_4960, 0x2b_4977,
            0x2b_498e, 0x2b_49a5, 0x2b_49c1,
        ],
    ),
    site(
        0x2b_49e6,
        103,
        0xaceb698996008967,
        controllers::controller_items,
        &[0x2b_4a49],
    ),
    site(
        0x2b_4a4d,
        246,
        0xbbea52c3b29cf9db,
        controllers::controller_select,
        &[
            0x2b_4a82, 0x2b_4a8b, 0x2b_4aaa, 0x2b_4b09, 0x2b_4b10, 0x2b_4b20, 0x2b_4b2a, 0x2b_4b35,
            0x2b_4b3c,
        ],
    ),
    site(
        0x2b_4ce1,
        236,
        0x4b002d45d18704a4,
        teams::teams_list,
        &[
            0x2b_4cef, 0x2b_4d0d, 0x2b_4d33, 0x2b_4d44, 0x2b_4d4c, 0x2b_4d57, 0x2b_4d75, 0x2b_4da2,
            0x2b_4dc5,
        ],
    ),
    site(
        0x2b_4dcd,
        141,
        0x8618476927ecc520,
        controllers::team_items,
        &[0x2b_4e56],
    ),
    site(
        0x2b_51ee,
        201,
        0x333b84919c2e3f64,
        privacy::privacy_list,
        &[
            0x2b_51fb, 0x2b_5219, 0x2b_5249, 0x2b_5251, 0x2b_5259, 0x2b_5271, 0x2b_527d, 0x2b_5294,
            0x2b_52b0,
        ],
    ),
    site(
        0x2b_52d5,
        15,
        0x7ecd4fe889b4a32c,
        privacy::privacy_initialize,
        &[0x2b_52dd, 0x2b_52e2],
    ),
    site(
        0x2b_52e4,
        64,
        0x181a9c3c4f8995db,
        controllers::privacy_items,
        &[0x2b_5320],
    ),
    site(
        0x2b_5361,
        70,
        0x8b597c70c450424f,
        privacy::privacy_focus,
        &[0x2b_536e, 0x2b_5393, 0x2b_53a3],
    ),
    site(
        0x2b_7269,
        32,
        0xe0c0138dc2492880,
        panes::pane_construct,
        &[0x2b_727d],
    ),
    site(
        0x2b_7289,
        93,
        0xa11ee43a018e0184,
        panes::pane_initialize,
        &[0x2b_729c, 0x2b_72c9, 0x2b_72d0, 0x2b_72d9, 0x2b_72df],
    ),
    site(
        0x2b_72e6,
        40,
        0xf184f0951201fe87,
        panes::pane_load,
        &[0x2b_72f0, 0x2b_7303],
    ),
    site(
        0x2b_730e,
        31,
        0x35b31f1e513a0a62,
        panes::pane_mark,
        &[0x2b_7322],
    ),
    site(
        0x2b_ba8c,
        33,
        0x5a5bf224e25a3827,
        panes::squad_browse,
        &[0x2b_ba98, 0x2b_baa3, 0x2b_baaa],
    ),
    site(
        0x2c_5de8,
        26,
        0x4eece3544f433103,
        voice::mask_initialize,
        &[0x2c_5df0, 0x2c_5e00],
    ),
    site(
        0x2c_5e02,
        64,
        0x826a82f3105c7de0,
        voice::mask_label,
        &[0x2c_5e15, 0x2c_5e3d],
    ),
    site(
        0x2c_5e42,
        101,
        0xd3aa38ebc31ab1dc,
        voice::mask_select,
        &[0x2c_5e75, 0x2c_5e89, 0x2c_5e90, 0x2c_5e99, 0x2c_5ea2],
    ),
    site(
        0x2c_5f3c,
        26,
        0x8d4f832aea9e6b53,
        voice::tv_initialize,
        &[0x2c_5f44, 0x2c_5f54],
    ),
    site(
        0x2c_5f56,
        85,
        0xa5452cfe425af4b3,
        voice::tv_label,
        &[0x2c_5f68, 0x2c_5fa6],
    ),
    site(
        0x2c_5fab,
        131,
        0x24f36fab1da96bc6,
        voice::tv_select,
        &[0x2c_5ffc, 0x2c_6010, 0x2c_6017, 0x2c_6020, 0x2c_6029],
    ),
    site(
        0x2c_8cfc,
        128,
        0x82f17baf2266b321,
        voice::multiplayer_select,
        &[0x2c_8d0e, 0x2c_8d76],
    ),
    site(
        0x2c_8e7d,
        45,
        0x2a9565c5528aa276,
        voice::subtitle_initialize,
        &[0x2c_8e85, 0x2c_8ea8],
    ),
    site(
        0x2c_8eaa,
        75,
        0x47d6fb9cc55247e7,
        voice::subtitle_label,
        &[0x2c_8ebc, 0x2c_8ef0],
    ),
    site(
        0x2c_8ef5,
        65,
        0x2dbac54d94920e0c,
        voice::subtitle_select,
        &[0x2c_8f1f, 0x2c_8f28, 0x2c_8f31],
    ),
    site(
        0x2c_b018,
        187,
        0x555cc5ff8f6607d7,
        emblems::emblem_list,
        &[
            0x2c_b029, 0x2c_b047, 0x2c_b080, 0x2c_b088, 0x2c_b096, 0x2c_b0a9, 0x2c_b0b5, 0x2c_b0cb,
        ],
    ),
    site(
        0x2c_b0d3,
        47,
        0xfd86576d46d4e5ad,
        emblems::emblem_label,
        &[0x2c_b0e6, 0x2c_b0f7, 0x2c_b0fd],
    ),
    site(
        0x2c_b102,
        66,
        0xb313ec0a4a839cce,
        emblems::emblem_select,
        &[0x2c_b12d, 0x2c_b136, 0x2c_b13f],
    ),
    site(
        0x2c_b144,
        48,
        0x8b9d87795ef088a4,
        emblems::emblem_initialize,
        &[0x2c_b16c],
    ),
    site(
        0x2c_b174,
        96,
        0x581a0e58c7628c61,
        emblems::emblem_update,
        &[0x2c_b18d, 0x2c_b1b6, 0x2c_b1cc],
    ),
    site(
        0x2c_b1d4,
        44,
        0xdd756f1f6fa9ff9a,
        emblems::emblem_event,
        &[0x2c_b1fd],
    ),
    site(
        0x2c_b200,
        32,
        0x1217c5b19af02a1a,
        emblems::emblem_mask,
        &[0x2c_b21d],
    ),
    site(0x2c_b220, 31, 0x33aade24a3a330ca, emblems::fill_bits, &[]),
    site(
        0x2c_b3e0,
        144,
        0x17b4b76d20606aaa,
        models::model_list,
        &[
            0x2c_b3ed, 0x2c_b40b, 0x2c_b43b, 0x2c_b443, 0x2c_b453, 0x2c_b469,
        ],
    ),
    site(
        0x2c_b470,
        50,
        0xc91775cec6476f23,
        models::model_label,
        &[0x2c_b483, 0x2c_b497, 0x2c_b49d],
    ),
    site(
        0x2c_b4a2,
        64,
        0x54c80fca39fd98dd,
        models::model_select,
        &[0x2c_b4bb, 0x2c_b4cb, 0x2c_b4d4, 0x2c_b4dd],
    ),
    site(
        0x2c_b4e2,
        38,
        0x045b270c33e5f06d,
        models::model_update,
        &[0x2c_b4fb],
    ),
];

/// The flags of a byte result.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

/// `xor reg, reg`: zero's flags.
fn zero_flags(cpu: &mut CpuAbi) {
    logic_flags(cpu, 0);
}

/// `push dword [esp + 10h]` and its like.
fn push_stack(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, offset: u32) -> Result<(), GuestFault> {
    let value = stack(cpu, mem, pc, offset)?;
    push_at(cpu, mem, pc, value)
}

/// `push ebp; mov ebp, esp`.
fn enter(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Result<(), GuestFault> {
    push_at(cpu, mem, pc, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

/// `push ebp; mov ebp, esp; sub esp, size`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, size: u32) -> Result<(), GuestFault> {
    enter(cpu, mem, pc)?;
    sub_flags(cpu, cpu.esp, size, 32);
    cpu.esp = cpu.esp.wrapping_sub(size);
    Ok(())
}

fn leave_ret(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, pops: u32) -> Out {
    cpu.eip = pc;
    leave(cpu, mem)?;
    ret(cpu, mem, pc + 1, pops)
}

/// A tail jump.
fn jump(cpu: &mut CpuAbi, pc: u32, target: u32) -> Out {
    cpu.eip = pc;
    Ok(TransferAbi::jump(target))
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

/// `mov reg, [reg]` then `call [vtable + slot]` on the screen in `this`.
fn virtual_call(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    pc: u32,
    this: u32,
    slot: u32,
    resume: u32,
) -> Out {
    cpu.eax = read(cpu, mem, pc, this)?;
    cpu.ecx = this;
    let target = read(cpu, mem, resume - 3, cpu.eax.wrapping_add(slot))?;
    call(cpu, mem, resume - 3, target, resume)
}

/// The shared tail from `at`: asks the screen in ESI for its controller and
/// channel, returns to the previous screen, then `pop edi; pop esi; ret 8`.
fn return_to_previous(at: u32, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Out {
    match pc.wrapping_sub(at) {
        7 => {
            cpu.edi = cpu.eax;
            virtual_call(cpu, mem, at + 9, cpu.esi, 0x2c, at + 0x10)
        }
        0x10 => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.edi;
            call(cpu, mem, at + 0x14, GO_BACK, at + 0x19)
        }
        0x19 => {
            cpu.edi = pop_at(cpu, mem, at + 0x19)?;
            cpu.esi = pop_at(cpu, mem, at + 0x1a)?;
            ret(cpu, mem, at + 0x1b, 8)
        }
        _ => virtual_call(cpu, mem, at, cpu.esi, 0x30, at + 7),
    }
}

/// `push 24abaeh; push count; push 80h; lea eax, [esi + 88h]; push eax;
/// mov [esi], vtable; call` the vector constructor.
fn build_items(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, count: u32, vtable: u32) -> Out {
    push_at(cpu, mem, at, 0x24_abae)?;
    push_at(cpu, mem, at + 5, count)?;
    push_at(cpu, mem, at + 7, 0x80)?;
    cpu.eax = cpu.esi.wrapping_add(0x88);
    push_at(cpu, mem, at + 0x12, cpu.eax)?;
    write(cpu, mem, at + 0x13, cpu.esi, vtable)?;
    call(cpu, mem, at + 0x19, BUILD_ITEMS, at + 0x1e)
}

/// `push ebx; push edi; push [esp + 0ch]; mov eax, esi; call` the list base.
fn list_base(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Out {
    push_at(cpu, mem, entry, cpu.ebx)?;
    push_at(cpu, mem, entry + 1, cpu.edi)?;
    push_stack(cpu, mem, entry + 2, 0xc)?;
    cpu.eax = cpu.esi;
    call(cpu, mem, entry + 8, BASE_LIST, entry + 0xd)
}

/// `mov edx, [esi + 70h]; call` the row adder.
fn add_row(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Out {
    cpu.edx = read(cpu, mem, at, cpu.esi.wrapping_add(0x70))?;
    call(cpu, mem, at + 3, ADD_ROW, at + 8)
}

/// `mov ecx, [esi + 70h]; mov ecx, [ecx + 44h]; and eax, 0ffffh`, then writes
/// the row's item word at `pc`. No value is `and word, 0`.
fn set_row(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    after: u32,
    pc: u32,
    value: Option<u16>,
) -> Result<(), GuestFault> {
    cpu.ecx = read(cpu, mem, after, cpu.esi.wrapping_add(0x70))?;
    cpu.ecx = read(cpu, mem, after + 3, cpu.ecx.wrapping_add(0x44))?;
    cpu.eax &= 0xffff;
    logic_flags(cpu, cpu.eax);
    let at = cpu
        .ecx
        .wrapping_add(cpu.eax.wrapping_mul(4))
        .wrapping_add(2);
    match value {
        Some(value) => set_word(cpu, mem, pc, at, value),
        None => {
            word(cpu, mem, pc, at)?;
            set_word(cpu, mem, pc, at, 0)?;
            zero_flags(cpu);
            Ok(())
        }
    }
}

/// `lea ecx, [esi + 84h]; mov edx, list; call` the list adder.
fn add_list(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, list: u32) -> Out {
    cpu.ecx = cpu.esi.wrapping_add(0x84);
    cpu.edx = list;
    call(cpu, mem, at, ADD_LIST, at + 5)
}

#[cfg(test)]
mod tests;
