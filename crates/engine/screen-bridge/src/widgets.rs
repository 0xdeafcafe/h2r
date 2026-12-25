//! Screen widgets: construction and destruction, the list layout and item
//! bounds, event fan-out, button focus, text assignment and the objects a
//! model scene places. Calls stay guest calls. EIP is set to the retail
//! instruction before each access, so a fault reports it.
//!
//! The bitmap, button, list, shader and model draws stay with the native
//! overlay and their hooks, as do item text lookup, the back event and pane
//! setup.

macro_rules! stop_on {
    ($step:expr) => {
        if let Some(stop) = $step? {
            return Ok(stop);
        }
    };
}

macro_rules! compare_floats {
    ($cpu:expr, $pc:expr, $left:expr, $right:expr) => {{
        let (left, right) = ($left, $right);
        if let Some(stop) = comiss($cpu, $pc, left, right) {
            return Ok(stop);
        }
        above($cpu)
    }};
}

mod bitmap;
mod bounds;
mod construction;
mod events;
mod layout;
mod scenes;
mod shaders;
mod text;

use events::compare_byte;
use scenes::shift4;
use bitmap::{pending, store_float, x87_done};

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use x87::abi::{self as fp, arith_op, src_kind, status};

use crate::callback_abi::{
    DIVIDE_ERROR, SIMD_EXCEPTION, Site, X87_EXCEPTION, X87_UNMODELLED, byte, call, dec, imul,
    inc_flags, leave, logic_flags, pop_at, push_at, read, ret, set_al, set_byte, set_word, site,
    stack, sub_flags, test, word, write, zero,
};

#[cfg(test)]
mod tests;

type Out = Result<TransferAbi, GuestFault>;
type Step = Result<(), GuestFault>;

const ALLOCATE: u32 = 0x1a_47fd;
const FREE: u32 = 0x32_1379;
const DISPOSE_WIDGET: u32 = 0x22_e34b;
const CONSTRUCT_WIDGET: u32 = 0x22_e27b;
const INITIALIZE_WIDGET: u32 = 0x22_e315;
const ATTACH: u32 = 0x22_eb18;
const BOUNDS: u32 = 0x22_e9c6;
const FIND_MARKER: u32 = 0x11_c0b0;
const PLACED_OBJECT: u32 = 0xb_b760;
const PLACE_OBJECTS: u32 = 0x2b_0f76;

const TAGS: u32 = 0x4e_3b44;
const OBJECT_TABLE: u32 = 0x4e_0300;
const SCENARIO: u32 = 0x4e_0350;

const STATUS: u32 = 0x8d5;
const DIRECTION: u32 = 0x400;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 49] = [
    (0x7_f790, 8),
    (0xb_acc0, 4),
    (PLACED_OBJECT, 0),
    (0x10_f5c0, 12),
    (FIND_MARKER, 4),
    (0x1_2360, 0),
    (0x32_2b0c, 0),
    (0x13_7550, 0),
    (0x14_837a, 4),
    (0x16_e5e0, 4),
    (0x1a_2c81, 0),
    (ALLOCATE, 4),
    (CONSTRUCT_WIDGET, 4),
    (INITIALIZE_WIDGET, 0),
    (DISPOSE_WIDGET, 0),
    (0x22_e391, 0),
    (BOUNDS, 0),
    (ATTACH, 0),
    (0x22_ec73, 4),
    (0x22_eeee, 0),
    (0x22_f4fa, 0),
    (0x22_f532, 0),
    (0x22_fa30, 4),
    (0x23_0134, 0),
    (0x23_625d, 0),
    (0x23_6299, 0),
    (0x24_bbf3, 0),
    (0x24_c102, 0),
    (0x25_371e, 0),
    (0x25_3765, 12),
    (0x2a_fd97, 8),
    (0x2a_fdbc, 4),
    (0x2b_01eb, 4),
    (0x2b_0a48, 0),
    (0x2b_0a68, 0),
    (0x2b_0b19, 0),
    (0x2b_0eeb, 4),
    (PLACE_OBJECTS, 12),
    (0x2b_102f, 4),
    (0x2b_1111, 0),
    (0x2b_12ba, 0),
    (0x2b_ac52, 0),
    (0x2b_ac6a, 0),
    (0x2b_acbc, 8),
    (0x2b_aeb1, 8),
    (0x2b_af38, 0),
    (0x2b_af5d, 16),
    (0x2b_afa4, 0),
    (FREE, 0),
];

/// The bodies hand on no code pointers.
pub(crate) const REFERENCES: [u32; 0] = [];

/// In address order.
pub(crate) const SITES: [Site; 32] = [
    site(
        0x22_cced,
        29,
        0x0c48c521d3139d1c,
        construction::delete_window,
        &[0x22_cd03],
    ),
    site(
        0x22_f5a1,
        41,
        0x11d148ff8bcd8610,
        construction::delete_pane,
        &[0x22_f5b6, 0x22_f5c3],
    ),
    site(
        0x22_fa30,
        43,
        0x01693941980591dc,
        construction::add_bitmap,
        &[0x22_fa3a, 0x22_fa47, 0x22_fa58],
    ),
    site(
        0x23_0374,
        179,
        0x46247ccde6e92784,
        bitmap::fade_progress,
        &[],
    ),
    site(
        0x24_bc12,
        297,
        0x72a575ccb6e920f8,
        layout::lay_out_list,
        &[
            0x24_bc21, 0x24_bc28, 0x24_bc79, 0x24_bca1, 0x24_bcba, 0x24_bd2e,
        ],
    ),
    site(
        0x24_c7c1,
        35,
        0xa652da4b1b1434e9,
        events::broadcast_one,
        &[0x24_c7d9],
    ),
    site(
        0x24_c7e4,
        39,
        0xeb183e3ee6ae73de,
        events::broadcast_two,
        &[0x24_c800],
    ),
    site(
        0x25_3b1a,
        75,
        0x3b9a8f8747733718,
        text::set_text,
        &[0x25_3b30, 0x25_3b4b, 0x25_3b52, 0x25_3b60],
    ),
    site(
        0x2b_0328,
        536,
        0xa53aa121ad0dcfdf,
        bitmap::update_bitmap,
        &[0x2b_033f, 0x2b_0378, 0x2b_03b9, 0x2b_044d, 0x2b_046a],
    ),
    site(
        0x2b_0b5e,
        56,
        0x0e98676ccc3aa8b6,
        construction::construct_scene,
        &[0x2b_0b6b],
    ),
    site(
        0x2b_0b96,
        20,
        0x600d1ca7264258ac,
        scenes::initialize_scene,
        &[0x2b_0b9e, 0x2b_0ba8],
    ),
    site(
        0x2b_0eeb,
        139,
        0xa67de5e485096fc7,
        scenes::animate_objects,
        &[0x2b_0f23, 0x2b_0f2e, 0x2b_0f64],
    ),
    site(
        0x2b_0f76,
        185,
        0xc859d96644b9838b,
        scenes::place_objects,
        &[0x2b_0fb4, 0x2b_0fbf, 0x2b_0fea],
    ),
    site(
        0x2b_102f,
        116,
        0x3c62b7f64ea8609e,
        scenes::position_objects,
        &[0x2b_105b, 0x2b_1066],
    ),
    site(
        0x2b_10a3,
        110,
        0x5936c7b2f8db81b6,
        scenes::update_scene,
        &[
            0x2b_10d0, 0x2b_10db, 0x2b_10e7, 0x2b_10f3, 0x2b_10ff, 0x2b_110b,
        ],
    ),
    site(
        0x2b_1111,
        89,
        0x7ea0ba82e2b897f6,
        construction::construct_shader,
        &[0x2b_111f, 0x2b_1165],
    ),
    site(
        0x2b_116a,
        15,
        0x45e42fd5c7130f42,
        shaders::shader_layer,
        &[],
    ),
    site(
        0x2b_1179,
        80,
        0xcaab0fc3b29c306a,
        shaders::update_shader,
        &[0x2b_1181, 0x2b_1190, 0x2b_119c, 0x2b_11c7],
    ),
    site(
        0x2b_12ba,
        16,
        0x781c8be9880310bf,
        shaders::shader_hidden,
        &[],
    ),
    site(0x2b_12ca, 64, 0x44902bff25830f33, shaders::set_emblem, &[]),
    site(
        0x2b_41bc,
        31,
        0x851fc7320ce0c195,
        construction::construct_tabs,
        &[0x2b_41cb],
    ),
    site(
        0x2b_41db,
        15,
        0xcad1563b88a3abfc,
        construction::initialize_tabs,
        &[],
    ),
    site(
        0x2b_41ea,
        138,
        0x091c9e7d85364f64,
        events::tab_event,
        &[0x2b_422f, 0x2b_423a, 0x2b_426f],
    ),
    site(
        0x2b_ac52,
        24,
        0x3aace69a4376a342,
        construction::player_item,
        &[0x2b_ac59, 0x2b_ac67],
    ),
    site(
        0x2b_ac6a,
        24,
        0xe51af8f89a5e28fa,
        construction::profile_item,
        &[0x2b_ac71, 0x2b_ac7f],
    ),
    site(
        0x2b_ac82,
        24,
        0x20ccf8bc1ec5ccd7,
        construction::construct_group,
        &[0x2b_ac8e],
    ),
    site(
        0x2b_ac9a,
        34,
        0xf3873682d029dd67,
        construction::delete_group,
        &[0x2b_aca8, 0x2b_acb5],
    ),
    site(
        0x2b_acbc,
        501,
        0x6a1e81b9e2ebc34d,
        layout::build_item,
        &[
            0x2b_ace3, 0x2b_acf3, 0x2b_ad64, 0x2b_ad74, 0x2b_adf8, 0x2b_ae09, 0x2b_ae6b, 0x2b_ae7b,
        ],
    ),
    site(
        0x2b_aeb1,
        135,
        0xec373fd87258d28f,
        construction::add_player,
        &[
            0x2b_aec2, 0x2b_aed1, 0x2b_aed8, 0x2b_aee4, 0x2b_aef3, 0x2b_aefa, 0x2b_af13, 0x2b_af1e,
            0x2b_af25, 0x2b_af31,
        ],
    ),
    site(
        0x2b_af38,
        37,
        0x0e4f56b94b70ad24,
        construction::add_shader,
        &[0x2b_af42, 0x2b_af4b],
    ),
    site(
        0x2b_af5d,
        71,
        0x617762717e6e683a,
        construction::add_model,
        &[0x2b_af66, 0x2b_af79, 0x2b_af92, 0x2b_af9d],
    ),
    site(
        0x2b_afa4,
        170,
        0x77f794c36ece01a4,
        bounds::item_bounds,
        &[0x2b_afd8, 0x2b_afe6, 0x2b_aff8],
    ),
];

// ---- flags ----

/// The flags of a byte result.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

/// The flags of a word result.
fn logic16(cpu: &mut CpuAbi, value: u16) {
    logic_flags(cpu, value as i16 as u32);
}

fn compare(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn compare16(cpu: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(cpu, a.into(), b.into(), 16);
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    crate::callback_abi::add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn add16(cpu: &mut CpuAbi, a: u16, b: u16) -> u16 {
    let (result, carry) = a.overflowing_add(b);
    let flags = u32::from(carry)
        | u32::from((result as u8).count_ones() % 2 == 0) << 2
        | u32::from((a ^ b ^ result) & 0x10)
        | u32::from(result == 0) << 6
        | u32::from(result >> 15) << 7
        | u32::from(!(a ^ b) & (a ^ result) & 0x8000 != 0) << 11;
    cpu.eflags = cpu.eflags & !STATUS | flags;
    cpu.eflags_defined |= STATUS;
    result
}

/// `jle` after `cmp a, b`.
fn le(a: u32, b: u32) -> bool {
    a as i32 <= b as i32
}

// ---- operands ----

fn set_low(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

fn pushes(cpu: &mut CpuAbi, mem: &mut Guest, values: &[(u32, u32)]) -> Step {
    for &(pc, value) in values {
        push_at(cpu, mem, pc, value)?;
    }
    Ok(())
}

/// `push dword [at]`.
fn push_word(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32) -> Step {
    let value = read(cpu, mem, pc, at)?;
    push_at(cpu, mem, pc, value)
}

/// `inc dword [at]`.
fn count_up(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32) -> Step {
    let value = read(cpu, mem, pc, at)?;
    let value = inc(cpu, value);
    write(cpu, mem, pc, at, value)
}

/// `add dword [at], step`.
fn advance(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32, step: u32) -> Step {
    let value = read(cpu, mem, pc, at)?;
    let value = add(cpu, value, step);
    write(cpu, mem, pc, at, value)
}

/// `add word [at], value`.
fn add_to_word(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32, value: u16) -> Step {
    let old = word(cpu, mem, pc, at)?;
    let new = add16(cpu, old, value);
    set_word(cpu, mem, pc, at, new)
}

/// `movsd`.
fn copy_word(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Step {
    let value = read(cpu, mem, pc, cpu.esi)?;
    write(cpu, mem, pc, cpu.edi, value)?;
    let step = string_step(cpu);
    cpu.esi = cpu.esi.wrapping_add(step);
    cpu.edi = cpu.edi.wrapping_add(step);
    Ok(())
}

/// `stosd`.
fn store_word(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Step {
    write(cpu, mem, pc, cpu.edi, cpu.eax)?;
    cpu.edi = cpu.edi.wrapping_add(string_step(cpu));
    Ok(())
}

fn string_step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & DIRECTION != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

/// `push ebp; mov ebp, esp; sub esp, size`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, size: u32) -> Step {
    push_at(cpu, mem, pc, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    compare(cpu, cpu.esp, size);
    cpu.esp = cpu.esp.wrapping_sub(size);
    Ok(())
}

fn leave_ret(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, pops: u32) -> Out {
    cpu.eip = pc;
    leave(cpu, mem)?;
    ret(cpu, mem, pc + 1, pops)
}

fn jump(cpu: &mut CpuAbi, pc: u32, target: u32) -> Out {
    cpu.eip = pc;
    Ok(TransferAbi::jump(target))
}
