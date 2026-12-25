//! Saved game screens: the storage work behind a save, the objective states,
//! the profile and variant file actions and the game type list. Calls stay
//! guest calls. EIP is set to the retail instruction before each access, so a
//! fault reports it.
//! The variant option rows, the game type row text and press, and the variant
//! list's constructor, loader and update stay in the image for their hooks.

mod files;
mod objectives;
mod pool;
mod storage;
mod variants;

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use crate::callback_abi::{
    Site, add_flags, byte, call, dec, inc_flags, leave, logic_flags, pop_at, push_at, read, ret,
    set_al, set_byte, set_word, site, stack, sub_flags, test, word, write, zero,
};

#[cfg(test)]
mod tests;

type Out = Result<TransferAbi, GuestFault>;
type Step = Result<(), GuestFault>;

const ALLOCATE: u32 = 0x1a_47fd;
const FREE: u32 = 0x1a_4826;
const SHOW_SCREEN: u32 = 0x14_7f6d;
const BLOCK_SAVING: u32 = 0x21_5454;
const RELEASE: u32 = 0x21_54b4;
const START_WORK: u32 = 0x21_54cd;
const PENDING: u32 = 0x21_5651;
const ERROR: u32 = 0x23_6299;
const ASK: u32 = 0x19_b5af;
const BIND_LOADER: u32 = 0x14_9f49;
const SET_TEXT: u32 = 0x25_3b1a;
const NEXT_ROW: u32 = 0x2b_2327;
const NEW_ITERATOR: u32 = 0x12_0e70;
const ADD_DATUM: u32 = 0x16_b840;

/// Every fixed callee and the bytes of arguments it pops.
pub(crate) const CALLEES: [(u32, u32); 61] = [
    (NEW_ITERATOR, 4),
    (0x12_0d50, 0),
    (0x12_3d40, 0),
    (0x13_8800, 0),
    (SHOW_SCREEN, 0),
    (0x14_8a2c, 0),
    (0x14_8a8d, 0),
    (0x14_8afb, 0),
    (0x14_8c21, 0),
    (BIND_LOADER, 16),
    (0x16_b790, 0),
    (ADD_DATUM, 0),
    (0x18_fc75, 4),
    (0x19_10b8, 0),
    (0x19_b527, 24),
    (0x19_b590, 20),
    (ASK, 28),
    (0x1a_0660, 0),
    (0x1a_0680, 0),
    (ALLOCATE, 4),
    (0x1a_480d, 8),
    (FREE, 4),
    (0x2_0670, 16),
    (0x21_2ec0, 4),
    (0x21_2f10, 4),
    (BLOCK_SAVING, 8),
    (RELEASE, 4),
    (START_WORK, 4),
    (0x21_5513, 0),
    (0x21_5541, 4),
    (0x21_5561, 0),
    (PENDING, 4),
    (0x21_566f, 8),
    (0x21_6a50, 0),
    (0x21_6c40, 0),
    (0x21_6ce0, 0),
    (0x22_e957, 4),
    (0x22_edb8, 12),
    (0x22_eeee, 0),
    (0x22_f4cd, 0),
    (0x22_f672, 0),
    (0x23_00ea, 4),
    (ERROR, 0),
    (0x23_7758, 12),
    (0x23_8c21, 12),
    (0x23_8c69, 16),
    (0x24_bb00, 4),
    (0x24_bb9c, 0),
    (0x24_c515, 4),
    (SET_TEXT, 4),
    (0x2a_cab4, 24),
    (NEXT_ROW, 0),
    (0x2b_a8a0, 4),
    (0x2b_a8e9, 4),
    (0x2b_a953, 0),
    (0x2b_a9ab, 4),
    (0x2b_a9f4, 4),
    (0x2b_aa60, 4),
    (0x2b_ab33, 12),
    (0x2c_5782, 0),
    (0x32_1379, 0),
];

/// Code the bodies hand on as callbacks and do not own.
pub(crate) const REFERENCES: [u32; 6] = [
    0x23_6973, 0x23_6989, 0x23_764f, 0x24_abae, 0x25_23b7, 0x2c_5897,
];

const GAME: u32 = 0x4e_6948;
const OBJECTIVES: u32 = 0x50_2248;
const SAVES_IN_FLIGHT: u32 = 0x51_ea10;
const GUEST_MODE: u32 = 0x54_d5a0;
const TIME: u32 = 0x54_d5b8;
const VARIANT_FILE: u32 = 0x54_e49c;
const PROFILE_FILE: u32 = 0x54_e5d4;

/// In address order.
pub(crate) const SITES: [Site; 37] = [
    site(
        0x21_5367,
        118,
        0x1588dd678fb19263,
        storage::save_variant,
        &[0x21_5376, 0x21_539a, 0x21_53b3, 0x21_53c1, 0x21_53d8],
    ),
    site(
        0x21_53dd,
        119,
        0xf58a815a16666197,
        storage::save_profile,
        &[0x21_53ec, 0x21_5411, 0x21_542a, 0x21_5438, 0x21_544f],
    ),
    site(
        0x21_5454,
        96,
        0xc54c932cfc5199c2,
        pool::allocate_work,
        &[0x21_545c, 0x21_546a, 0x21_54ae],
    ),
    site(
        0x21_54b4,
        25,
        0x75f37b7ffa7482a9,
        pool::free_work,
        &[0x21_54c4],
    ),
    site(
        0x21_54cd,
        70,
        0x135f28a186c67058,
        pool::start_work,
        &[0x21_54d8, 0x21_54f3, 0x21_5510],
    ),
    site(
        0x21_5513,
        46,
        0x4a4801e76ce12108,
        pool::free_all,
        &[0x21_552c, 0x21_5533],
    ),
    site(0x21_5541, 32, 0x3c47600e4cb413f0, pool::add_work, &[]),
    site(
        0x21_5561,
        50,
        0x97c10ac6d5f4fca1,
        pool::reap_work,
        &[0x21_5580],
    ),
    site(
        0x21_5593,
        73,
        0xe1d6632b0624272e,
        pool::update_work,
        &[0x21_55ae],
    ),
    site(
        0x21_55dc,
        24,
        0xca208408a44a6cf4,
        pool::finish_work,
        &[0x21_55e9, 0x21_55ef],
    ),
    site(
        0x21_55f4,
        77,
        0x8ab3cbee2cbe2c18,
        pool::update_pool,
        &[0x21_5603, 0x21_561c],
    ),
    site(
        0x21_5641,
        16,
        0x9c36ea679d6a8a45,
        pool::finish_pool,
        &[0x21_564c],
    ),
    site(0x21_5651, 30, 0xd7c527deb61b44d0, pool::keep_waiting, &[]),
    site(
        0x21_566f,
        33,
        0x81e11968f113e74e,
        pool::destroy_pool,
        &[0x21_5678, 0x21_5688],
    ),
    site(
        0x22_c033,
        14,
        0xb1ad8bebec11821f,
        objectives::new_objectives,
        &[0x22_c03b],
    ),
    site(
        0x22_c041,
        52,
        0xe6fe760039226a14,
        objectives::show_objectives,
        &[],
    ),
    site(
        0x22_c075,
        32,
        0x061a4b9c12ccfed2,
        objectives::objective_state,
        &[],
    ),
    site(
        0x2b_a666,
        62,
        0x1a0b73f6f389fd86,
        files::edit_load,
        &[0x2b_a672, 0x2b_a68e, 0x2b_a69d],
    ),
    site(
        0x2b_a6a4,
        10,
        0x170c9b28f72e312f,
        files::delete_variant_ok,
        &[0x2b_a6a9],
    ),
    site(
        0x2b_a798,
        75,
        0x1a2cb036c9a0384e,
        files::action_text,
        &[0x2b_a7aa, 0x2b_a7de],
    ),
    site(
        0x2b_a7e3,
        189,
        0xb198e9e9ab8f4fce,
        files::action_chosen,
        &[
            0x2b_a824, 0x2b_a834, 0x2b_a851, 0x2b_a860, 0x2b_a87c, 0x2b_a88b, 0x2b_a894, 0x2b_a89b,
        ],
    ),
    site(
        0x2b_a8a0,
        73,
        0xd675a44dd4b39033,
        files::edit_profile,
        &[0x2b_a8ba, 0x2b_a8df, 0x2b_a8e5],
    ),
    site(
        0x2b_a8e9,
        96,
        0xfafd7fefa7250277,
        files::rename_profile,
        &[0x2b_a8f7, 0x2b_a90a, 0x2b_a911, 0x2b_a927, 0x2b_a946],
    ),
    site(
        0x2b_a949,
        10,
        0x187e9784b7c7ac3f,
        files::delete_profile_ok,
        &[0x2b_a94e],
    ),
    site(
        0x2b_a953,
        88,
        0x56cdbfb66f251e6f,
        files::delete_profile,
        &[0x2b_a97a, 0x2b_a982, 0x2b_a9a9],
    ),
    site(
        0x2b_a9ab,
        73,
        0xbb25c8a325dafa13,
        files::edit_variant,
        &[0x2b_a9c5, 0x2b_a9ea, 0x2b_a9f0],
    ),
    site(
        0x2b_a9f4,
        108,
        0xcae7ac9f2bc228dd,
        files::rename_variant,
        &[
            0x2b_a9fc, 0x2b_aa12, 0x2b_aa19, 0x2b_aa2e, 0x2b_aa3a, 0x2b_aa5d,
        ],
    ),
    site(
        0x2b_aa60,
        59,
        0xc9f473262b004ee4,
        files::delete_variant,
        &[0x2b_aa76, 0x2b_aa90, 0x2b_aa98],
    ),
    site(
        0x2b_aa9b,
        76,
        0x0f2ab3facbf32089,
        files::load_profile,
        &[0x2b_aaa7, 0x2b_aac3, 0x2b_aae0],
    ),
    site(
        0x2b_aae7,
        76,
        0x9f747e2da5957ea1,
        files::load_variant,
        &[0x2b_aaf3, 0x2b_ab0f, 0x2b_ab2c],
    ),
    site(
        0x2b_aba2,
        96,
        0x0f02c77efbc2336d,
        files::post_initialize,
        &[0x2b_abb0, 0x2b_abec, 0x2b_abf8],
    ),
    site(0x2b_ac02, 22, 0x328d380d66455897, files::load_function, &[]),
    site(
        0x2b_ac18,
        58,
        0x43bad8269915edb8,
        files::handle_event,
        &[0x2b_ac3f, 0x2b_ac46, 0x2b_ac4e],
    ),
    site(
        0x2c_55f8,
        323,
        0x75af61aaedd1207a,
        variants::game_types,
        &[
            0x2c_5605, 0x2c_5623, 0x2c_5668, 0x2c_5670, 0x2c_5678, 0x2c_5693, 0x2c_56aa, 0x2c_56ca,
            0x2c_56e1, 0x2c_56f8, 0x2c_5718, 0x2c_5734,
        ],
    ),
    site(
        0x2c_5759,
        41,
        0xfd5903c6379953db,
        variants::initialize_types,
        &[0x2c_5761, 0x2c_5780],
    ),
    site(
        0x2c_5782,
        161,
        0xb48e391a9244db5d,
        variants::last_type,
        &[0x2c_5797, 0x2c_57b7, 0x2c_580f, 0x2c_581f],
    ),
    site(
        0x2c_9fa2,
        82,
        0xf0a7c265c30db0d4,
        variants::last_variant,
        &[0x2c_9fb8, 0x2c_9fe0, 0x2c_9ff0],
    ),
];

/// The flags of a byte result.
fn logic8(cpu: &mut CpuAbi, value: u8) {
    logic_flags(cpu, value as i8 as u32);
}

/// The flags of `cmp byte, byte`.
fn compare8(cpu: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(cpu, a.into(), b.into(), 8);
}

fn compare(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// `shl value, cl`: a zero count leaves the flags. CF is the last bit shifted
/// out and OF is defined only for a count of one.
fn shl(cpu: &mut CpuAbi, value: u32) -> u32 {
    let count = cpu.ecx & 31;
    if count == 0 {
        return value;
    }
    let carry = value >> (32 - count) & 1;
    let result = value << count;
    logic_flags(cpu, result);
    cpu.eflags |= carry;
    if count == 1 {
        cpu.eflags |= (result >> 31 ^ carry) << 11;
    } else {
        cpu.eflags_defined &= !0x800;
    }
    result
}

/// `shr ecx, 15h; test cl, 1` and its like: bit 21 marks a file that cannot
/// be changed. The test rewrites every flag the shift leaves.
fn read_only(cpu: &mut CpuAbi, value: u32) -> u32 {
    let shifted = value >> 21;
    logic8(cpu, shifted as u8 & 1);
    shifted
}

/// `push` with each instruction's own address.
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

/// `and dword [at], 0`.
fn clear(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32) -> Step {
    read(cpu, mem, pc, at)?;
    write(cpu, mem, pc, at, 0)?;
    zero(cpu);
    Ok(())
}

/// `or dword [at], -1`.
fn all_ones(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, at: u32) -> Step {
    read(cpu, mem, pc, at)?;
    write(cpu, mem, pc, at, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    Ok(())
}

/// `rep movsd`, one store at a time so a fault leaves the progress made.
fn copy(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Step {
    let step = if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    };
    while cpu.ecx != 0 {
        let value = read(cpu, mem, pc, cpu.esi)?;
        write(cpu, mem, pc, cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

/// `push ebp; mov ebp, esp`.
fn enter(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Step {
    push_at(cpu, mem, pc, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

/// `sub esp, size`.
fn reserve(cpu: &mut CpuAbi, size: u32) {
    compare(cpu, cpu.esp, size);
    cpu.esp = cpu.esp.wrapping_sub(size);
}

fn leave_ret(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32, pops: u32) -> Out {
    cpu.eip = pc;
    leave(cpu, mem)?;
    ret(cpu, mem, pc + 1, pops)
}
