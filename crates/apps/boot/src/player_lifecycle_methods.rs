//! Player lifecycle: adding and removing players, respawn bookkeeping, unit
//! assignment, input gathering and the player's effects on its unit. Each
//! routine runs from its entry, or a return to it, up to the next call,
//! leaving retail's registers, flags, stack and memory.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, inc_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:player_lifecycle";
pub(crate) const NAME: &str = "Player lifecycle";

/// The players' data array, its globals and the object headers' array.
const PLAYERS: u32 = 0x4e_8c24;
const PLAYER_GLOBALS: u32 = 0x4e_8c20;
const OBJECTS: u32 = 0x4e_0300;
const GAME: u32 = 0x4e_6948;
const RECORD: u32 = 0x21c;

/// Every direct callee with the bytes of arguments it pops.
const CALLEES: &[(u32, u32)] = &[
    (0x06_86e0, 0),
    (0x06_94c0, 8),
    (0x06_9580, 0),
    (0x0a_8f10, 8),
    (0x0a_8f80, 4),
    (0x0b_58c0, 8),
    (0x0b_7300, 0),
    (0x0b_7360, 0),
    (0x0b_8540, 4),
    (0x0b_8b70, 0),
    (0x0b_9a50, 0),
    (0x0b_9d20, 0),
    (0x0b_9ef0, 0),
    (0x0b_acc0, 4),
    (0x0b_ae20, 4),
    (0x0b_aeb0, 4),
    (0x0b_af80, 0),
    (0x0b_e240, 12),
    (0x0b_ef30, 20),
    (0x0c_afc0, 0),
    (0x0c_cff0, 4),
    (0x0c_d0c0, 12),
    (0x0c_d4e0, 8),
    (0x0c_d7b0, 12),
    (0x0e_5470, 4),
    (0x0e_5bc0, 8),
    (0x0e_68c0, 4),
    (0x0e_6900, 0),
    (0x0f_12e0, 0),
    (0x12_b980, 0),
    (0x13_8880, 0),
    (0x14_bc80, 0),
    (0x14_bfc0, 0),
    (0x14_c090, 12),
    (0x14_cad0, 4),
    (0x14_e200, 16),
    (0x14_f190, 8),
    (0x15_1320, 4),
    (0x15_2340, 0),
    (0x15_2a50, 8),
    (0x15_2df0, 4),
    (0x15_7de0, 0),
    (0x15_7ed0, 0),
    (0x15_8090, 8),
    (0x15_82d0, 4),
    (0x15_83d0, 0),
    (0x15_f330, 0),
    (0x16_82bf, 8),
    (0x16_de20, 8),
    (0x18_72d0, 0),
    (0x18_7a60, 0),
    (0x18_fcc4, 12),
    (0x1d_f560, 0),
    (0x32_1ce4, 0),
];

type Step = Result<TransferAbi, GuestFault>;
type Fault<T = ()> = Result<T, GuestFault>;
/// Runs from `pc`, the entry or a resume, to the next call or the return.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

struct Method {
    entry: u32,
    len: usize,
    /// FNV-1a of the retail body.
    hash: u64,
    /// The addresses its calls return to.
    resumes: &'static [u32],
    run: Run,
}

const fn method(entry: u32, len: usize, hash: u64, resumes: &'static [u32], run: Run) -> Method {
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
    method(0x14_bac0, 307, 0x6d35_da41_988a_914c, &[0x14_bba0, 0x14_bbad, 0x14_bbd2, 0x14_bbd9], add_players),
    method(0x14_be90, 240, 0xc64c_98e3_eb7f_3945, &[0x14_bef1, 0x14_bf04, 0x14_bf25, 0x14_bf46, 0x14_bf67, 0x14_bf77], reconfigure),
    method(0x14_bfc0, 196, 0xd04d_4cdf_0d99_113e, &[0x14_c033, 0x14_c041, 0x14_c050, 0x14_c05f, 0x14_c06e, 0x14_c07e], apply_appearance),
    method(0x14_d2a0, 249, 0x3777_b5ef_97f6_28ae, &[0x14_d318, 0x14_d34e, 0x14_d388], update_presence),
    method(0x14_e0f0, 259, 0x9a71_8c49_7d0e_8a58, &[0x14_e143, 0x14_e14e, 0x14_e159, 0x14_e183, 0x14_e196, 0x14_e1a8, 0x14_e1cc], move_to_bsp),
    method(0x14_ee20, 214, 0x86af_55e9_bbb2_2d0b, &[0x14_ee75, 0x14_ee7a, 0x14_ee81, 0x14_eea0, 0x14_eeb1, 0x14_eeb9, 0x14_eee5], detach_unit),
    method(0x14_f190, 215, 0x19fb_77b5_4a1c_552a, &[0x14_f1cc, 0x14_f1d9, 0x14_f1fc, 0x14_f219, 0x14_f243, 0x14_f261], assign_controller),
    method(0x15_0820, 192, 0x6bb2_1982_2821_3918, &[0x15_08af], gather_clusters),
    method(0x15_15e0, 209, 0xf434_d035_51d6_bcef, &[0x15_1656, 0x15_166b, 0x15_1680, 0x15_16a7], touch_weapon),
    method(0x15_1940, 345, 0x28cd_874b_8589_a7e8, &[0x15_197d, 0x15_19db, 0x15_1a2f, 0x15_1a3d, 0x15_1a87], interact_with_vehicle),
    method(0x15_1aa0, 210, 0x569a_b6c8_5807_e061, &[0x15_1b1b, 0x15_1b3e, 0x15_1b52], board_seat),
    method(0x15_2bf0, 251, 0x19cb_9d55_3664_4135, &[0x15_2c21, 0x15_2c34, 0x15_2c46, 0x15_2c58, 0x15_2c91, 0x15_2c9b, 0x15_2cae, 0x15_2cb8, 0x15_2cd1, 0x15_2cdb], starting_equipment),
    method(0x15_2cf0, 242, 0xeacf_6efa_7a00_9fbd, &[0x15_2d66, 0x15_2db2, 0x15_2db7], release_unit),
    method(0x15_2df0, 398, 0xe48e_1344_e7c7_ac95, &[0x15_2e48, 0x15_2e7d, 0x15_2e9d, 0x15_2eab, 0x15_2ecd, 0x15_2f02, 0x15_2f0f, 0x15_2f74], reset_player),
    method(0x18_71e0, 233, 0x00f6_54fc_de41_d0dc, &[0x18_722d], zoom_source),
    method(0x18_7df0, 208, 0x1b82_fba1_8036_7128, &[0x18_7eb3, 0x18_7eb8], set_input_flag),
];

// Operands.

fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// `[base + offset]`.
fn get(m: &Guest, base: u32, offset: u32) -> Fault<u32> {
    m.u32(at(base, offset))
}

fn get16(m: &Guest, base: u32, offset: u32) -> Fault<u16> {
    m.read(at(base, offset)).map(u16::from_le_bytes)
}

fn get8(m: &Guest, base: u32, offset: u32) -> Fault<u8> {
    m.u8(at(base, offset))
}

fn put(m: &mut Guest, base: u32, offset: u32, value: u32) -> Fault {
    m.set_u32(at(base, offset), value)
}

fn put16(m: &mut Guest, base: u32, offset: u32, value: u16) -> Fault {
    m.write(at(base, offset), value.to_le_bytes())
}

fn put8(m: &mut Guest, base: u32, offset: u32, value: u8) -> Fault {
    m.set_u8(at(base, offset), value)
}

/// `movsx r32, byte`.
fn sx8(value: u8) -> u32 {
    value as i8 as u32
}

/// `movsx r32, word`.
fn sx16(value: u16) -> u32 {
    value as i16 as u32
}

fn low8(reg: &mut u32, value: u8) {
    *reg = *reg & !0xff | u32::from(value);
}

fn low16(reg: &mut u32, value: u16) {
    *reg = *reg & !0xffff | u32::from(value);
}

/// An object handle's datum, from the header array.
fn object(m: &Guest, headers: u32, index: u32) -> Fault<u32> {
    get(m, headers, index.wrapping_mul(12).wrapping_add(8))
}

/// Pushes `words` in order, then calls `target`.
fn call(c: &mut CpuAbi, m: &mut Guest, words: &[u32], target: u32, resume: u32) -> Step {
    for &word in words {
        push(c, m, word)?;
    }
    m.call(c, target, resume)
}

/// `rep movsd`.
fn movs(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let step = if c.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while c.ecx != 0 {
        let word = m.u32(c.esi)?;
        m.set_u32(c.edi, word)?;
        c.esi = at(c.esi, step);
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    Ok(())
}

/// `rep stosd`.
fn stos(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let step = if c.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    };
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, step);
        c.ecx -= 1;
    }
    Ok(())
}

// Flags.

const CF: u32 = 1;
const OF: u32 = 0x800;
const STATUS: u32 = 0x8d5;

fn logic(c: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(c, value);
    value
}

fn test8(c: &mut CpuAbi, value: u8) {
    logic_flags(c, sx8(value));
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

fn cmp16(c: &mut CpuAbi, a: u16, b: u16) {
    sub_flags(c, a.into(), b.into(), 16);
}

fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    sub_flags(c, a.into(), b.into(), 8);
}

fn inc(c: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(c, value);
    value.wrapping_add(1)
}

/// Runs `op`, keeping CF, as `dec` does.
fn keeping_carry(c: &mut CpuAbi, op: impl FnOnce(&mut CpuAbi)) {
    let (carry, defined) = (c.eflags & CF, c.eflags_defined & CF);
    op(c);
    c.eflags = c.eflags & !CF | carry;
    c.eflags_defined = c.eflags_defined & !CF | defined;
}

fn dec(c: &mut CpuAbi, value: u32) -> u32 {
    keeping_carry(c, |c| cmp(c, value, 1));
    value.wrapping_sub(1)
}

/// `dec word`.
fn dec16(c: &mut CpuAbi, value: u16) -> u16 {
    keeping_carry(c, |c| cmp16(c, value, 1));
    value.wrapping_sub(1)
}

/// `inc word`.
fn inc16(c: &mut CpuAbi, value: u16) -> u16 {
    let result = value.wrapping_add(1);
    let flags = u32::from((result as u8).count_ones() % 2 == 0) << 2
        | u32::from((value ^ 1 ^ result) & 0x10)
        | u32::from(result == 0) << 6
        | u32::from(result >> 15) << 7
        | u32::from(result == 0x8000) << 11;
    c.eflags = c.eflags & !(STATUS & !CF) | flags;
    c.eflags_defined |= STATUS & !CF;
    result
}

/// `shl value, count`: CF is the last bit out, OF is defined for one bit only,
/// and a zero count leaves the flags.
fn shl(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return value;
    }
    let result = logic(c, value << count);
    let carry = value >> (32 - count) & 1;
    c.eflags |= carry;
    if count == 1 {
        c.eflags |= (result >> 31 ^ carry) << 11;
    } else {
        c.eflags_defined &= !OF;
    }
    result
}

/// `shr` or `sar` by more than one bit; `result` is the shifted value.
fn shifted_right(c: &mut CpuAbi, value: u32, result: u32, count: u32) -> u32 {
    logic(c, result);
    c.eflags |= value >> (count - 1) & 1;
    c.eflags_defined &= !OF;
    result
}

fn shr(c: &mut CpuAbi, value: u32, count: u32) -> u32 {
    shifted_right(c, value, value >> count, count)
}

/// `sar value, 5`: a bit index's word index.
fn word_of(c: &mut CpuAbi, value: u32) -> u32 {
    shifted_right(c, value, (value as i32 >> 5) as u32, 5)
}

/// Two- or three-operand `imul`.
fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    c.eflags = c.eflags & !STATUS | if lost { CF | OF } else { 0 };
    c.eflags_defined = c.eflags_defined & !STATUS | CF | OF;
    wide as u32
}

/// The data array walk four routines inline: from the slot in EAX to the next
/// one in use, with the in-use words in EDX. `size` and `mask` are the
/// registers each gives the array's size and the last bit tried.
fn next_used(c: &mut CpuAbi, m: &Guest, array: u32, size: &mut u32, mask: &mut u32) -> Fault<bool> {
    *size = get(m, array, 0x38)?;
    cmp(c, c.eax, *size);
    if c.eax as i32 >= *size as i32 {
        return Ok(false);
    }
    c.edx = get(m, array, 0x48)?;
    loop {
        c.ecx = logic(c, c.eax & 0x1f);
        *mask = shl(c, 1, c.ecx);
        c.ecx = word_of(c, c.eax);
        let word = m.u32(at(c.edx, c.ecx.wrapping_mul(4)))?;
        if logic(c, word & *mask) != 0 {
            return Ok(true);
        }
        c.eax = inc(c, c.eax);
        cmp(c, c.eax, *size);
        if c.eax as i32 >= *size as i32 {
            return Ok(false);
        }
    }
}

// Joining.

/// `0x14bac0`: adds every player not yet added.
fn add_players(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_bba0 => {
            c.edx = at(c.esp, 0x20);
            call(c, m, &[c.edx, 0, c.ebx], 0x14_c090, 0x14_bbad)
        }
        0x14_bbad => {
            c.eax = m.u32(PLAYER_GLOBALS)?;
            let count = m.u32(c.eax)?;
            m.set_u32(c.eax, count.wrapping_add(1))?;
            inc(c, count);
            let on = m.u8(0x4c_f770)?;
            low8(&mut c.eax, on);
            test8(c, on);
            if on != 0 {
                let off = m.u8(0x4c_f77b)?;
                low8(&mut c.eax, off);
                test8(c, off);
                if off == 0 {
                    c.eax = m.u32(0x4c_f77c)?;
                    return call(c, m, &[c.ebx, c.eax], 0x06_94c0, 0x14_bbd2);
                }
            }
            finish_adding(c, m)
        }
        0x14_bbd2 => finish_adding(c, m),
        0x14_bbd9 => {
            c.esi = get(m, c.esp, 0x14)?;
            mark_added(c, m)?;
            add_next(c, m)
        }
        _ => {
            push(c, m, c.ebp)?;
            c.ebp = c.esp;
            c.esp = logic(c, c.esp & !7);
            c.esp = sub(c, c.esp, 0xf8);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = m.u32(PLAYERS)?;
            push(c, m, c.edi)?;
            put(m, c.esp, 0x14, c.esi)?;
            put(m, c.esp, 0x1c, u32::MAX)?;
            add_next(c, m)
        }
    }
}

fn finish_adding(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = c.ebx;
    m.call(c, 0x15_7ed0, 0x14_bbd9)
}

fn mark_added(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let skip = m.u8(0x4c_f77a)?;
    low8(&mut c.eax, skip);
    test8(c, skip);
    if skip == 0 {
        let flags = get8(m, c.ebp, 2)? | 8;
        put8(m, c.ebp, 2, flags)?;
        test8(c, flags);
    }
    Ok(())
}

fn add_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = get(m, c.esp, 0x1c)?;
        c.eax = inc(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        let (mut size, mut mask) = (c.edi, c.ebx);
        let found = next_used(c, m, c.esi, &mut size, &mut mask);
        (c.edi, c.ebx) = (size, mask);
        if !found? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            break;
        }
        c.ebp = get(m, c.esi, 0x24)?;
        c.edi = get(m, c.esi, 0x44)?;
        c.ebp = imul(c, c.ebp, c.eax);
        c.ebx = sx16(get16(m, c.ebp, c.edi)?);
        c.ebp = add(c, c.ebp, c.edi);
        c.ebx = shl(c, c.ebx, 16);
        c.ebx = logic(c, c.ebx | c.eax);
        put(m, c.esp, 0x1c, c.eax)?;
        let added = get8(m, c.ebp, 2)? & 2;
        test8(c, added);
        if added != 0 {
            mark_added(c, m)?;
            continue;
        }
        c.eax = logic(c, 0);
        c.ecx = 0x39;
        c.edi = at(c.esp, 0x20);
        stos(c, m)?;
        c.edx = at(c.ebp, 0x14);
        c.eax = m.u32(c.edx)?;
        let word = get16(m, c.edx, 4)?;
        low16(&mut c.ecx, word);
        let word = get16(m, c.ebp, 0x1c)?;
        low16(&mut c.edx, word);
        put16(m, c.esp, 0x2c, c.ecx as u16)?;
        put(m, c.esp, 0x28, c.eax)?;
        c.eax = get(m, c.ebp, 0x20)?;
        put16(m, c.esp, 0x22, c.edx as u16)?;
        c.ecx = at(c.ebp, 4);
        c.edx = m.u32(c.ecx)?;
        put(m, c.esp, 0x24, c.eax)?;
        c.eax = get(m, c.ecx, 4)?;
        c.ecx = get(m, c.ecx, 8)?;
        put(m, c.esp, 0x36, c.ecx)?;
        put(m, c.esp, 0x2e, c.edx)?;
        put(m, c.esp, 0x32, c.eax)?;
        c.esi = at(c.ebp, 0xd4);
        c.ecx = 0x24;
        c.edi = at(c.esp, 0x3c);
        put8(m, c.esp, 0x20, 1)?;
        push(c, m, c.ebx)?;
        movs(c, m)?;
        return m.call(c, 0x15_2df0, 0x14_bba0);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x14be90(player)`: replaces a player's configuration with the one at EAX
/// and applies what changed.
fn reconfigure(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_bef1 => {
            let team = sx8(get8(m, c.esp, 0x8c)?);
            low16(&mut c.edx, team as u16);
            c.eax = get(m, c.ebp, 8)?;
            call(c, m, &[c.edx, c.eax], 0x15_8090, 0x14_bf04)
        }
        0x14_bf04 => {
            c.eax = get(m, c.esp, 0xc)?;
            c.edi = c.eax;
            c.ecx = 0x24;
            c.esi = at(c.esp, 0x10);
            push(c, m, 0x20)?;
            movs(c, m)?;
            push(c, m, c.eax)?;
            c.ecx = at(c.esp, 0xa8);
            call(c, m, &[c.ecx], 0x32_1ce4, 0x14_bf25)
        }
        0x14_bf25 => {
            let old = get8(m, c.ebx, 0xc0)?;
            low8(&mut c.eax, old);
            let new = get8(m, c.esp, 0x128)?;
            low8(&mut c.ecx, new);
            c.esp = add(c, c.esp, 0xc);
            cmp8(c, new, old);
            if new != old {
                low16(&mut c.edx, sx8(old) as u16);
                c.eax = get(m, c.ebp, 8)?;
                return call(c, m, &[c.edx], 0x15_82d0, 0x14_bf46);
            }
            second_change(c, m)
        }
        0x14_bf46 => second_change(c, m),
        0x14_bf67 => unit_change(c, m),
        0x14_bf77 => reconfigured(c, m),
        _ => {
            push(c, m, c.ebp)?;
            c.ebp = c.esp;
            c.esp = logic(c, c.esp & !7);
            c.esp = sub(c, c.esp, 0x124);
            c.ecx = m.u32(PLAYERS)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.ebp, 8)?;
            c.ebx = logic(c, c.ebx & 0xffff);
            push(c, m, c.esi)?;
            c.ebx = imul(c, c.ebx, RECORD);
            push(c, m, c.edi)?;
            let data = get(m, c.ecx, 0x44)?;
            c.ebx = add(c, c.ebx, data);
            c.esi = at(c.ebx, 0x44);
            put(m, c.esp, 0xc, c.esi)?;
            c.ecx = 0x24;
            c.edi = at(c.esp, 0xa0);
            movs(c, m)?;
            c.esi = c.eax;
            c.edi = at(c.ebx, 0xd4);
            c.ecx = 0x24;
            movs(c, m)?;
            c.esi = c.eax;
            c.ecx = 0x24;
            c.edi = at(c.esp, 0x10);
            c.eax = at(c.esp, 0x10);
            movs(c, m)?;
            m.call(c, 0x14_bc80, 0x14_bef1)
        }
    }
}

fn second_change(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let old = get8(m, c.ebx, 0xc1)?;
    low8(&mut c.eax, old);
    let new = get8(m, c.esp, 0x11d)?;
    low8(&mut c.ecx, new);
    cmp8(c, new, old);
    if new == old {
        return unit_change(c, m);
    }
    low16(&mut c.edx, sx8(new) as u16);
    c.ecx = get(m, c.ebp, 8)?;
    low16(&mut c.eax, sx8(old) as u16);
    m.call(c, 0x15_83d0, 0x14_bf67)
}

fn unit_change(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = get(m, c.ebx, 0x2c)?;
    cmp(c, c.ebx, u32::MAX);
    if c.ebx == u32::MAX {
        return reconfigured(c, m);
    }
    c.eax = get(m, c.ebp, 8)?;
    m.call(c, 0x14_bfc0, 0x14_bf77)
}

fn reconfigured(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x14bfc0`: dresses the unit in EBX as the player in EAX.
fn apply_appearance(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_c033 => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return call(c, m, &[0, 0, c.ebx], 0x0b_e240, 0x14_c07e);
            }
            c.edi = c.esi;
            push(c, m, c.ebx)?;
            c.esi = logic(c, 0);
            m.call(c, 0x0b_acc0, 0x14_c041)
        }
        0x14_c041 => next_color(c, m, 0x18, 1, 0x14_c050),
        0x14_c050 => next_color(c, m, 0x24, 2, 0x14_c05f),
        0x14_c05f => next_color(c, m, 0x30, 3, 0x14_c06e),
        0x14_c06e | 0x14_c07e => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.esp = add(c, c.esp, 0x30);
            m.ret(c, 0)
        }
        _ => {
            c.ecx = m.u32(PLAYERS)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, RECORD);
            c.esp = sub(c, c.esp, 0x30);
            push(c, m, c.esi)?;
            let data = get(m, c.ecx, 0x44)?;
            c.eax = add(c, c.eax, data);
            c.ecx = logic(c, c.ebx & 0xffff);
            push(c, m, c.edi)?;
            c.edx = c.ecx.wrapping_mul(3);
            c.edi = c.eax;
            c.eax = m.u32(OBJECTS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.esi = get(m, c.ecx, c.edx.wrapping_mul(4).wrapping_add(8))?;
            let kind = get8(m, c.esi, 0xaa)?;
            low8(&mut c.ecx, kind);
            c.edx = shl(c, 1, c.ecx);
            let biped = c.edx as u8 & 3;
            test8(c, biped);
            if biped != 0 {
                low16(&mut c.eax, sx8(get8(m, c.edi, 0xc0)?) as u16);
                put16(m, c.esi, 0x138, c.eax as u16)?;
            }
            c.ecx = get(m, c.edi, 0x89)?;
            put(m, c.esi, 0x24, c.ecx)?;
            low16(&mut c.ecx, sx8(get8(m, c.edi, 0xc0)?) as u16);
            c.eax = at(c.edi, 0x84);
            c.esi = at(c.esp, 8);
            m.call(c, 0x15_f330, 0x14_c033)
        }
    }
}

fn next_color(c: &mut CpuAbi, m: &mut Guest, slot: u32, index: u32, resume: u32) -> Step {
    push(c, m, c.ebx)?;
    c.edi = at(c.esp, slot);
    c.esi = index;
    m.call(c, 0x0b_acc0, resume)
}

/// `0x14d2a0`: brings each unadded player's presence flag up to date.
fn update_presence(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_d318 => {
            c.ecx = logic(c, 0);
            let flags = get16(m, c.esi, 2)?;
            low16(&mut c.ecx, flags);
            let was = c.ecx as u8 & 1;
            low8(&mut c.edx, was);
            test8(c, was);
            cmp8(c, was, c.eax as u8);
            if was == c.eax as u8 {
                return presence_next(c, m);
            }
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.ecx = logic(c, c.ecx & 0xfffe);
                put16(m, c.esi, 2, c.ecx as u16)?;
                return presence_changed(c, m);
            }
            c.eax = m.u32(0x4e_9ae8)?;
            c.ecx = logic(c, c.ecx | 1);
            put16(m, c.esi, 2, c.ecx as u16)?;
            c.ecx = get(m, c.eax, 0xc14)?;
            c.ecx = get(m, c.ecx.wrapping_mul(4), 0x55_e4d0)?;
            logic(c, c.ecx);
            if c.ecx == 0 {
                return presence_changed(c, m);
            }
            c.edx = m.u32(c.ecx)?;
            push(c, m, c.edi)?;
            let target = get(m, c.edx, 0x18)?;
            m.call(c, target, 0x14_d34e)
        }
        0x14_d34e => presence_changed(c, m),
        0x14_d388 => presence_next(c, m),
        _ => {
            c.eax = m.u32(GAME)?;
            let mode = get8(m, c.eax, 0xc)?;
            cmp8(c, mode, 4);
            if mode == 4 {
                return m.ret(c, 0);
            }
            push(c, m, c.ebx)?;
            c.ebx = m.u32(PLAYERS)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.ebp = logic(c, u32::MAX);
            push(c, m, c.edi)?;
            presence_next(c, m)
        }
    }
}

fn presence_changed(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(0x4e_9ae8)?;
    c.ecx = get(m, c.eax, 0xc14)?;
    c.eax = get(m, c.ecx.wrapping_mul(4), 0x55_e4d0)?;
    logic(c, c.eax);
    if c.eax == 0 {
        return presence_next(c, m);
    }
    c.eax = m.u32(0x4e_9ae8)?;
    c.edx = sx16(c.edi as u16);
    c.eax = get(m, c.eax, c.edx.wrapping_mul(4).wrapping_add(0x2c))?;
    cmp(c, c.eax, u32::MAX);
    if c.eax == u32::MAX {
        return presence_next(c, m);
    }
    call(c, m, &[0x200, c.eax], 0x0b_58c0, 0x14_d388)
}

fn presence_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = at(c.ebp, 1);
        logic(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        let (mut size, mut mask) = (c.esi, c.edi);
        let found = next_used(c, m, c.ebx, &mut size, &mut mask);
        (c.esi, c.edi) = (size, mask);
        if !found? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            break;
        }
        c.esi = get(m, c.ebx, 0x24)?;
        c.edi = get(m, c.ebx, 0x44)?;
        c.esi = imul(c, c.esi, c.eax);
        c.esi = add(c, c.esi, c.edi);
        c.edi = sx16(get16(m, c.esi, 0)?);
        c.edi = shl(c, c.edi, 16);
        c.edi = logic(c, c.edi | c.eax);
        c.ebp = c.eax;
        let added = get8(m, c.esi, 2)? & 2;
        test8(c, added);
        if added == 0 {
            c.eax = at(c.esi, 0x14);
            return m.call(c, 0x06_86e0, 0x14_d318);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

// Moving and leaving.

/// `0x14e0f0(player, source, object, mode)`: moves a player's unit after a
/// BSP switch.
fn move_to_bsp(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_e143 => {
            c.ecx = get(m, c.esp, 0x1c)?;
            c.ebx = c.eax;
            m.call(c, 0x0b_af80, 0x14_e14e)
        }
        0x14_e14e => {
            cmp(c, c.ebx, c.eax);
            if c.ebx == c.eax {
                return check_parent(c, m);
            }
            c.ecx = c.edi;
            m.call(c, 0x0b_af80, 0x14_e159)
        }
        0x14_e159 => {
            c.edi = get(m, c.esp, 0x24)?;
            logic(c, c.edi);
            if c.edi == 0 {
                return leave_vehicle(c, m);
            }
            c.ecx = logic(c, c.eax & 0xffff);
            c.ecx = c.ecx.wrapping_mul(3);
            let kind = get8(m, c.ebp, c.ecx.wrapping_mul(4).wrapping_add(3))?;
            low8(&mut c.ecx, kind);
            c.edx = shl(c, 1, c.ecx);
            let vehicle = c.edx as u8 & 2;
            test8(c, vehicle);
            if vehicle == 0 {
                return leave_vehicle(c, m);
            }
            c.ecx = c.eax;
            m.call(c, 0x0f_12e0, 0x14_e183)
        }
        0x14_e183 => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return leave_vehicle(c, m);
            }
            c.eax = get(m, c.esp, 0x18)?;
            call(c, m, &[1, c.edi, u32::MAX, c.eax], 0x14_e200, 0x14_e196)
        }
        0x14_e196 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return moved(c, m);
            }
            leave_vehicle(c, m)
        }
        0x14_e1a8 => check_parent(c, m),
        0x14_e1cc => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.eax = m.u32(PLAYER_GLOBALS)?;
                put8(m, c.eax, 0x9e, c.ebx as u8)?;
                put8(m, c.eax, 0x9f, c.ebx as u8)?;
                put(m, c.eax, 0xa0, 0)?;
            }
            moved(c, m)
        }
        _ => {
            push(c, m, c.ecx)?;
            c.eax = m.u32(PLAYERS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.esp, 0xc)?;
            c.esi = logic(c, c.esi & 0xffff);
            c.esi = imul(c, c.esi, RECORD);
            c.esi = add(c, c.esi, c.ecx);
            push(c, m, c.edi)?;
            c.edi = get(m, c.esi, 0x2c)?;
            cmp(c, c.edi, u32::MAX);
            if c.edi == u32::MAX {
                return moved_without_unit(c, m);
            }
            c.ecx = m.u32(OBJECTS)?;
            c.eax = c.edi;
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.ecx, 0x44)?;
            c.edx = c.eax.wrapping_mul(3);
            c.eax = object(m, c.ebp, c.eax)?;
            c.ecx = get(m, c.eax, 0x14)?;
            cmp(c, c.ecx, u32::MAX);
            put(m, c.esp, 0x10, c.eax)?;
            if c.ecx == u32::MAX {
                return check_parent(c, m);
            }
            m.call(c, 0x0b_af80, 0x14_e143)
        }
    }
}

fn leave_vehicle(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esi, 0x2c)?;
    push(c, m, c.ecx)?;
    c.ecx = 0x1e;
    m.call(c, 0x0e_68c0, 0x14_e1a8)
}

fn check_parent(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 0x10)?;
    let parent = get(m, c.edx, 0x14)?;
    cmp(c, parent, u32::MAX);
    if parent != u32::MAX {
        return moved(c, m);
    }
    c.eax = get(m, c.esp, 0x20)?;
    c.ecx = get(m, c.esp, 0x1c)?;
    c.edx = get(m, c.esp, 0x18)?;
    c.ebx = 1;
    call(c, m, &[c.ebx, c.eax, c.ecx, c.edx], 0x14_e200, 0x14_e1cc)
}

fn moved(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    moved_without_unit(c, m)
}

fn moved_without_unit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 16)
}

/// `0x14ee20(unit)`: takes the unit from the player in ECX.
fn detach_unit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_ee75 => m.call(c, 0x15_2340, 0x14_ee7a),
        0x14_ee7a => {
            c.edx = c.esi;
            m.call(c, 0x0b_7300, 0x14_ee81)
        }
        0x14_ee81 => {
            c.eax = m.u32(OBJECTS)?;
            c.ecx = get(m, c.eax, 0x44)?;
            c.edi = get(m, c.ecx, c.edi.wrapping_add(8))?;
            let flags = get8(m, c.edi, 4)?;
            low8(&mut c.eax, flags);
            c.ebx = 1;
            test8(c, flags & 1);
            if flags & 1 != 0 {
                return detached(c, m);
            }
            c.eax = c.esi;
            m.call(c, 0x0b_9d20, 0x14_eea0)
        }
        0x14_eea0 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return call(c, m, &[0, 0, 0, c.ebx, c.esi], 0x0b_ef30, 0x14_eeb1);
            }
            delete_unit(c, m)
        }
        0x14_eeb1 => delete_unit(c, m),
        0x14_eeb9 => detached(c, m),
        0x14_eee5 => {
            c.eax = m.u32(PLAYER_GLOBALS)?;
            detach_done(c, m)
        }
        _ => {
            push(c, m, c.ecx)?;
            c.edx = m.u32(PLAYERS)?;
            c.edx = get(m, c.edx, 0x44)?;
            c.eax = c.ecx;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, RECORD);
            push(c, m, c.ebp)?;
            c.ebp = at(c.eax, c.edx);
            push(c, m, c.esi)?;
            c.esi = get(m, c.ebp, 0x2c)?;
            cmp(c, c.esi, u32::MAX);
            if c.esi == u32::MAX {
                return detach_leave(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            c.eax = c.esi;
            c.eax = logic(c, c.eax & 0xffff);
            c.edi = c.eax.wrapping_mul(3);
            c.eax = m.u32(OBJECTS)?;
            c.edx = get(m, c.eax, 0x44)?;
            c.edi = shl(c, c.edi, 2);
            c.eax = get(m, c.edx, c.edi.wrapping_add(8))?;
            c.edx = c.esi;
            push(c, m, c.ecx)?;
            c.ebx = logic(c, u32::MAX);
            put(m, c.esp, 0x14, c.eax)?;
            put(m, c.ebp, 0x30, c.edx)?;
            m.call(c, 0x14_cad0, 0x14_ee75)
        }
    }
}

fn delete_unit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let flags = get(m, c.edi, 4)? | c.ebx;
    put(m, c.edi, 4, flags)?;
    logic(c, flags);
    m.call(c, 0x0b_8b70, 0x14_eeb9)
}

fn detached(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 0x18)?;
    cmp(c, c.eax, u32::MAX);
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    if c.eax != u32::MAX {
        put(m, c.ebp, 0x30, c.eax)?;
    }
    c.eax = m.u32(PLAYER_GLOBALS)?;
    c.edx = get(m, c.esp, 8)?;
    put8(m, c.eax, 4, 0)?;
    put8(m, c.eax, 5, 0)?;
    let parent = get(m, c.edx, 0x14)?;
    cmp(c, parent, u32::MAX);
    if parent != u32::MAX {
        c.eax = c.esi;
        return m.call(c, 0x0b_9a50, 0x14_eee5);
    }
    detach_done(c, m)
}

fn detach_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put(m, c.eax, 0xac, c.esi)?;
    detach_leave(c, m)
}

fn detach_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x14f190(player, controller)`: moves a player to a controller, first
/// displacing whoever holds it.
fn assign_controller(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x14_f1cc => {
            c.ecx = sx16(get16(m, c.esi, 0x28)?);
            push(c, m, c.edi)?;
            push(c, m, c.ecx)?;
            c.eax = logic(c, c.eax | c.edi);
            m.call(c, 0x16_82bf, 0x14_f1d9)
        }
        0x14_f1d9 => {
            c.edx = sx16(get16(m, c.esi, 0x28)?);
            c.eax = m.u32(PLAYER_GLOBALS)?;
            put(m, c.eax, c.edx.wrapping_mul(4).wrapping_add(0xc), c.edi)?;
            let count = get16(m, c.eax, 8)?;
            put16(m, c.eax, 8, count.wrapping_sub(1))?;
            dec16(c, count);
            put16(m, c.esi, 0x28, c.edi as u16)?;
            assigned(c, m)
        }
        0x14_f1fc => {
            c.eax = m.u32(PLAYER_GLOBALS)?;
            put16(m, c.esi, 0x28, c.edi as u16)?;
            put(m, c.eax, c.edi.wrapping_mul(4).wrapping_add(0xc), c.ebx)?;
            let count = get16(m, c.eax, 8)?;
            put16(m, c.eax, 8, count.wrapping_add(1))?;
            inc16(c, count);
            c.eax = sx16(get16(m, c.esi, 0x28)?);
            c.ecx = get(m, c.esi, 0x2c)?;
            m.call(c, 0x18_72d0, 0x14_f219)
        }
        0x14_f219 => {
            c.ecx = m.u32(GAME)?;
            let kind = get(m, c.ecx, 8)?;
            cmp(c, kind, 2);
            c.eax = sx8(get8(m, c.esi, 0x88)?);
            if kind == 2 {
                logic(c, c.eax);
                if c.eax == 0 {
                    c.edx = sx16(get16(m, c.esi, 0x28)?);
                    c.eax = 2;
                    push(c, m, c.eax)?;
                    c.eax = get(m, c.esi, 0x2c)?;
                    push(c, m, c.edx)?;
                    return m.call(c, 0x16_82bf, 0x14_f243);
                }
                cmp(c, c.eax, 1);
                if c.eax == 1 {
                    c.eax = 3;
                }
            }
            c.edx = sx16(get16(m, c.esi, 0x28)?);
            push(c, m, c.eax)?;
            c.eax = get(m, c.esi, 0x2c)?;
            push(c, m, c.edx)?;
            m.call(c, 0x16_82bf, 0x14_f261)
        }
        0x14_f243 | 0x14_f261 => assigned(c, m),
        _ => {
            c.eax = m.u32(PLAYERS)?;
            c.edx = get(m, c.eax, 0x44)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 8)?;
            push(c, m, c.esi)?;
            c.esi = c.ebx;
            c.esi = logic(c, c.esi & 0xffff);
            c.esi = imul(c, c.esi, RECORD);
            c.eax = sx16(get16(m, at(c.esi, c.edx), 0x28)?);
            c.esi = add(c, c.esi, c.edx);
            push(c, m, c.edi)?;
            c.edi = get(m, c.esp, 0x14)?;
            cmp(c, c.eax, c.edi);
            if c.eax == c.edi {
                return assigned(c, m);
            }
            cmp(c, c.edi, u32::MAX);
            if c.edi == u32::MAX {
                c.ecx = logic(c, c.ecx | c.edi);
                return m.call(c, 0x18_72d0, 0x14_f1cc);
            }
            call(c, m, &[u32::MAX, c.ebx], 0x14_f190, 0x14_f1fc)
        }
    }
}

fn assigned(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x150820(bits, unassigned_only)`: ORs together the cluster bits of every
/// player's cluster.
fn gather_clusters(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_08af => {
            c.ecx = get(m, c.ebp, 0x9c)?;
            c.ecx = add(c, c.ecx, 0x1f);
            c.ecx = word_of(c, c.ecx);
            c.ecx = dec(c, c.ecx);
            if (c.ecx as i32) >= 0 {
                c.ebx = get(m, c.esp, 0x54)?;
                c.edx = at(c.esp, 0x10);
                c.eax = at(c.ebx, c.ecx.wrapping_mul(4));
                c.edx = sub(c, c.edx, c.ebx);
                c.ecx = inc(c, c.ecx);
                loop {
                    c.ebx = m.u32(at(c.edx, c.eax))?;
                    let merged = m.u32(c.eax)? | c.ebx;
                    m.set_u32(c.eax, merged)?;
                    logic(c, merged);
                    c.eax = sub(c, c.eax, 4);
                    c.ecx = dec(c, c.ecx);
                    if c.ecx == 0 {
                        break;
                    }
                }
            }
            gather_next(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0x40);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(0x4e_0348)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(PLAYERS)?;
            c.esi = logic(c, u32::MAX);
            gather_next(c, m)
        }
    }
}

fn gather_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = at(c.esi, 1);
        logic(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        let (mut size, mut mask) = (c.esi, c.ebx);
        let found = next_used(c, m, c.edi, &mut size, &mut mask);
        (c.esi, c.ebx) = (size, mask);
        if !found? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            break;
        }
        c.ecx = get(m, c.edi, 0x24)?;
        c.edx = get(m, c.edi, 0x44)?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        c.esi = c.eax;
        if c.ecx == 0 {
            break;
        }
        let only = get8(m, c.esp, 0x58)?;
        low8(&mut c.eax, only);
        test8(c, only);
        if only != 0 {
            let controller = get16(m, c.ecx, 0x28)?;
            cmp16(c, controller, 0xffff);
            if controller == 0xffff {
                continue;
            }
        }
        c.eax = logic(c, 0);
        let cluster = get16(m, c.ecx, 0x2a)?;
        low16(&mut c.eax, cluster);
        cmp16(c, cluster, 0xffff);
        if cluster == 0xffff {
            continue;
        }
        c.edx = at(c.esp, 0x10);
        return call(c, m, &[c.edx, c.ebp], 0x16_de20, 0x15_08af);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x40);
    m.ret(c, 8)
}

// Interaction.

/// `0x1515e0(player, action)`: what walking over the weapon in EAX does.
fn touch_weapon(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_1656 => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                push(c, m, c.ebx)?;
                c.eax = c.ebp;
                return m.call(c, 0x0e_5470, 0x15_1680);
            }
            c.esi = get(m, c.esp, 0x20)?;
            c.ecx = get(m, c.esi, 8)?;
            c.edi = get(m, c.edi, 0x2c)?;
            call(c, m, &[c.ecx, c.ebx], 0x0e_5bc0, 0x15_166b)
        }
        0x15_166b => {
            c.edi = pop(c, m)?;
            put(m, c.esi, 8, c.eax)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 8);
            m.ret(c, 8)
        }
        0x15_1680 => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return touched(c, m);
            }
            c.edi = get(m, c.esp, 0x20)?;
            c.edx = logic(c, 0);
            put(m, c.esp, 0x10, c.edx)?;
            put(m, c.esp, 0x14, c.edx)?;
            put(m, c.esp, 0x14, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebx = at(c.esp, 0x14);
            put16(m, c.esp, 0x14, 2)?;
            m.call(c, 0x15_1320, 0x15_16a7)
        }
        0x15_16a7 => touched(c, m),
        _ => {
            c.esp = sub(c, c.esp, 8);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x14)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.ebp;
            c.edi = logic(c, c.edi & 0xffff);
            c.ebx = c.eax;
            c.edi = imul(c, c.edi, RECORD);
            c.eax = m.u32(PLAYERS)?;
            let data = get(m, c.eax, 0x44)?;
            c.edi = add(c, c.edi, data);
            c.ecx = m.u32(OBJECTS)?;
            c.ecx = get(m, c.ecx, 0x44)?;
            c.eax = c.ebx;
            c.eax = logic(c, c.eax & 0xffff);
            c.edx = c.eax.wrapping_mul(3);
            c.eax = get(m, c.edi, 0x2c)?;
            c.esi = get(m, c.ecx, c.edx.wrapping_mul(4).wrapping_add(8))?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            let kind = get8(m, c.ecx, c.eax.wrapping_mul(4).wrapping_add(3))?;
            low8(&mut c.ecx, kind);
            c.edx = shl(c, 1, c.ecx);
            let biped = c.edx as u8 & 1;
            test8(c, biped);
            if biped == 0 {
                return touched(c, m);
            }
            let flags = get8(m, c.esi, 0x10a)?;
            let shifted = shr(c, flags.into(), 2) as u8;
            low8(&mut c.eax, shifted);
            test8(c, shifted & 1);
            if shifted & 1 != 0 {
                return touched(c, m);
            }
            low16(&mut c.ecx, sx8(get8(m, c.edi, 0xc0)?) as u16);
            let word = get16(m, c.esi, 0x138)?;
            low16(&mut c.esi, word);
            m.call(c, 0x1d_f560, 0x15_1656)
        }
    }
}

fn touched(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 8);
    m.ret(c, 8)
}

/// `0x151940(automatic)`: the player in EAX uses the vehicle named by the
/// action at ECX.
fn interact_with_vehicle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_197d => {
            logic(c, c.eax);
            if c.eax == 0 {
                return interaction_done(c, m);
            }
            c.eax = m.u32(OBJECTS)?;
            c.edx = get(m, c.eax, 0x44)?;
            c.eax = c.esi;
            c.eax = logic(c, c.eax & 0xffff);
            c.ecx = c.eax.wrapping_mul(3);
            let kind = get8(m, c.edx, c.ecx.wrapping_mul(4).wrapping_add(3))?;
            low8(&mut c.ecx, kind);
            c.eax = shl(c, 1, c.ecx);
            c.eax = shr(c, c.eax, 2);
            let vehicle = c.eax as u8 & 1;
            low8(&mut c.eax, vehicle);
            test8(c, vehicle);
            put8(m, c.esp, 0xf, vehicle)?;
            if vehicle == 0 {
                return interaction_done(c, m);
            }
            c.eax = c.esi;
            c.eax = logic(c, c.eax & 0xffff);
            c.ecx = c.eax.wrapping_mul(3);
            c.edx = get(m, c.edx, c.ecx.wrapping_mul(4).wrapping_add(8))?;
            let held = get(m, c.edx, 0x154)?;
            cmp(c, held, u32::MAX);
            if held != u32::MAX {
                return interaction_done(c, m);
            }
            c.ecx = get(m, c.ebp, 0x2c)?;
            c.eax = at(c.esp, 0x10);
            call(c, m, &[c.eax, c.esi, c.ecx], 0x0c_d7b0, 0x15_19db)
        }
        0x15_19db => choose_seat(c, m),
        0x15_1a2f => {
            test8(c, c.eax as u8);
            let has = c.eax as u8 != 0;
            c.eax = get(m, c.ebp, 0x2c)?;
            if has {
                return call(c, m, &[c.edi, c.esi], 0x0a_8f10, 0x15_1a3d);
            }
            c.edx = logic(c, 0);
            for slot in (0x18..=0x30).step_by(4) {
                put(m, c.esp, slot, c.edx)?;
            }
            put16(m, c.esp, 0x20, c.edi as u16)?;
            c.edi = at(c.esp, 0x18);
            put(m, c.esp, 0x34, c.edx)?;
            put(m, c.esp, 0x18, 0x14)?;
            put(m, c.esp, 0x1c, c.esi)?;
            m.call(c, 0x0e_6900, 0x15_1a87)
        }
        0x15_1a3d => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            low8(&mut c.ebx, 1);
            c.ebp = pop(c, m)?;
            low8(&mut c.eax, c.ebx as u8);
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x28);
            m.ret(c, 4)
        }
        0x15_1a87 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                low8(&mut c.ebx, 1);
            }
            c.edi = pop(c, m)?;
            interaction_done(c, m)
        }
        _ => {
            c.edx = m.u32(PLAYERS)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, RECORD);
            c.esp = sub(c, c.esp, 0x28);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            let data = get(m, c.edx, 0x44)?;
            c.eax = add(c, c.eax, data);
            c.ebp = c.eax;
            let kind = get16(m, c.ecx, 0)?;
            low16(&mut c.eax, kind);
            low8(&mut c.ebx, 0);
            test8(c, 0);
            cmp16(c, kind, 1);
            if kind != 1 {
                cmp16(c, kind, 7);
                if kind != 7 {
                    return interaction_done(c, m);
                }
            }
            c.esi = get(m, c.ecx, 4)?;
            push(c, m, u32::MAX)?;
            c.eax = c.esi;
            m.call(c, 0x0b_ae20, 0x15_197d)
        }
    }
}

fn choose_seat(c: &mut CpuAbi, m: &mut Guest) -> Step {
    test8(c, c.eax as u8);
    if c.eax as u8 == 0 {
        return interaction_done(c, m);
    }
    let automatic = get8(m, c.esp, 0x38)?;
    low8(&mut c.eax, automatic);
    test8(c, automatic);
    push(c, m, c.edi)?;
    // The two seats to try, with the request each one makes.
    let seats = if automatic == 0 {
        [(0x15, 5), (0x17, 6)]
    } else {
        [(0x14, 3), (0x16, 4)]
    };
    for (slot, request) in seats {
        let open = get8(m, c.esp, slot)?;
        low8(&mut c.eax, open);
        test8(c, open);
        if open != 0 {
            c.edi = request;
            return m.call(c, 0x13_8880, 0x15_1a2f);
        }
    }
    c.edi = pop(c, m)?;
    interaction_done(c, m)
}

fn interaction_done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 0x28);
    m.ret(c, 4)
}

/// `0x151aa0(flip)`: the player in EAX takes the seat its unit's vehicle
/// offers.
fn board_seat(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_1b1b => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return seat_refused(c, m);
            }
            let open = get8(m, c.esp, c.edi.wrapping_add(0x14))?;
            low8(&mut c.eax, open);
            test8(c, open);
            if open == 0 {
                return seat_refused(c, m);
            }
            c.edx = m.u32(GAME)?;
            let mode = get8(m, c.edx, 0xc)?;
            cmp8(c, mode, 4);
            if mode == 4 {
                c.eax = get(m, c.esi, 0x2c)?;
                push(c, m, c.eax)?;
                c.ebx = c.edi;
                return m.call(c, 0x0a_8f80, 0x15_1b3e);
            }
            c.ebx = get(m, c.esi, 0x2c)?;
            call(c, m, &[0, c.edi], 0x0c_d4e0, 0x15_1b52)
        }
        0x15_1b3e => seat_taken(c, m),
        0x15_1b52 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return seat_taken(c, m);
            }
            let result = get8(m, c.esp, 0xf)?;
            low8(&mut c.eax, result);
            c.edi = pop(c, m)?;
            seat_leave(c, m)
        }
        _ => {
            push(c, m, c.ecx)?;
            c.ecx = m.u32(PLAYERS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, RECORD);
            push(c, m, c.ebx)?;
            c.eax = add(c, c.eax, c.edx);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.edx = get(m, c.esi, 0x2c)?;
            low8(&mut c.ebx, 0);
            test8(c, 0);
            cmp(c, c.edx, u32::MAX);
            put8(m, c.esp, 0xb, 0)?;
            if c.edx == u32::MAX {
                c.esi = pop(c, m)?;
                low8(&mut c.eax, c.ebx as u8);
                c.ebx = pop(c, m)?;
                c.ecx = pop(c, m)?;
                return m.ret(c, 4);
            }
            let flip = get8(m, c.esp, 0x10)?;
            low8(&mut c.ecx, flip);
            c.eax = logic(c, 0);
            test8(c, flip);
            low8(&mut c.eax, u8::from(flip == 0));
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = c.edx;
            c.eax = logic(c, c.eax & 0xffff);
            c.ecx = c.eax.wrapping_mul(3);
            c.eax = m.u32(OBJECTS)?;
            c.eax = get(m, c.eax, 0x44)?;
            c.eax = get(m, c.eax, c.ecx.wrapping_mul(4).wrapping_add(8))?;
            let seat = sx8(get8(m, at(c.eax, c.edi), 0x212)?) as u16;
            low16(&mut c.ecx, seat);
            cmp16(c, seat, 0xffff);
            if seat == 0xffff {
                return seat_refused(c, m);
            }
            c.ecx = sx16(seat);
            c.eax = get(m, c.eax, c.ecx.wrapping_mul(4).wrapping_add(0x218))?;
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return seat_refused(c, m);
            }
            c.ecx = at(c.esp, 0x14);
            call(c, m, &[c.ecx, c.eax, c.edx], 0x0c_d7b0, 0x15_1b1b)
        }
    }
}

fn seat_taken(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, 1);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

fn seat_refused(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low8(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

fn seat_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

// Spawning and release.

/// `0x152bf0`: gives the unit in ESI the starting equipment at EAX.
fn starting_equipment(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_2c21 => {
            c.eax = at(c.esp, 0xf);
            push(c, m, c.eax)?;
            push(c, m, c.esi)?;
            c.ebx = at(c.edi, 2);
            put8(m, c.esp, 0x17, 0)?;
            m.call(c, 0x15_2a50, 0x15_2c34)
        }
        0x15_2c34 => {
            c.ecx = at(c.esp, 0xf);
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            c.ebx = at(c.edi, 0x12);
            put(m, c.esp, 0x18, c.eax)?;
            m.call(c, 0x15_2a50, 0x15_2c46)
        }
        0x15_2c46 => {
            c.edx = at(c.esp, 0xf);
            push(c, m, c.edx)?;
            push(c, m, c.esi)?;
            c.ebx = at(c.edi, 0xa);
            put(m, c.esp, 0x1c, c.eax)?;
            m.call(c, 0x15_2a50, 0x15_2c58)
        }
        0x15_2c58 => {
            c.ebx = c.eax;
            let failed = get8(m, c.esp, 0xf)?;
            low8(&mut c.eax, failed);
            test8(c, failed);
            c.ecx = at(c.edi, 0x1a);
            put8(m, c.esp, 0xf, u8::from(failed == 0))?;
            c.eax = at(c.ebp, 0x23e);
            c.edi = 2;
            loop {
                put8(m, c.eax, 0, 0)?;
                let byte = m.u8(c.ecx)?;
                low8(&mut c.edx, byte);
                c.ecx = inc(c, c.ecx);
                put8(m, c.eax, 0, byte)?;
                c.eax = inc(c, c.eax);
                c.edi = dec(c, c.edi);
                if c.edi == 0 {
                    break;
                }
            }
            c.edi = get(m, c.esp, 0x10)?;
            cmp(c, c.edi, u32::MAX);
            if c.edi == u32::MAX {
                return second_weapon(c, m);
            }
            call(c, m, &[1, c.edi, c.esi], 0x0c_d0c0, 0x15_2c91)
        }
        0x15_2c91 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return second_weapon(c, m);
            }
            call(c, m, &[c.edi], 0x0b_8540, 0x15_2c9b)
        }
        0x15_2c9b => {
            put8(m, c.esp, 0xf, 0)?;
            second_weapon(c, m)
        }
        0x15_2cae => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return third_weapon(c, m);
            }
            call(c, m, &[c.ebx], 0x0b_8540, 0x15_2cb8)
        }
        0x15_2cb8 => {
            put8(m, c.esp, 0xf, 0)?;
            third_weapon(c, m)
        }
        0x15_2cd1 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return equipped(c, m);
            }
            call(c, m, &[c.edi], 0x0b_8540, 0x15_2cdb)
        }
        0x15_2cdb => {
            low8(&mut c.eax, 0);
            test8(c, 0);
            equipment_leave(c, m)
        }
        _ => {
            c.esp = sub(c, c.esp, 0xc);
            push(c, m, c.edi)?;
            c.edi = c.eax;
            let present = m.u8(c.edi)?;
            low8(&mut c.ecx, present);
            low8(&mut c.eax, 0);
            test8(c, 0);
            test8(c, present);
            if present == 0 {
                return equipment_leave(c, m);
            }
            c.ecx = m.u32(OBJECTS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            push(c, m, c.ebx)?;
            c.eax = c.esi;
            push(c, m, c.ebp)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            c.ebp = get(m, c.edx, c.eax.wrapping_mul(4).wrapping_add(8))?;
            call(c, m, &[c.esi], 0x0c_cff0, 0x15_2c21)
        }
    }
}

fn second_weapon(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.ebx, u32::MAX);
    if c.ebx == u32::MAX {
        return third_weapon(c, m);
    }
    call(c, m, &[1, c.ebx, c.esi], 0x0c_d0c0, 0x15_2cae)
}

fn third_weapon(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = get(m, c.esp, 0x14)?;
    cmp(c, c.edi, u32::MAX);
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    if c.edi == u32::MAX {
        return equipped(c, m);
    }
    call(c, m, &[7, c.edi, c.esi], 0x0c_d0c0, 0x15_2cd1)
}

fn equipped(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let result = get8(m, c.esp, 7)?;
    low8(&mut c.eax, result);
    equipment_leave(c, m)
}

fn equipment_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esp = add(c, c.esp, 0xc);
    m.ret(c, 0)
}

/// `0x152cf0(unit)`: makes every player forget a unit that is going away.
fn release_unit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_2d66 => {
            c.ebx = pop(c, m)?;
            m.ret(c, 4)
        }
        0x15_2db2 => m.call(c, 0x15_2340, 0x15_2db7),
        0x15_2db7 => {
            c.ebx = get(m, c.esp, 0x14)?;
            forget_unit(c, m)?;
            release_next(c, m)
        }
        _ => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 8)?;
            c.eax = c.ebx;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            c.eax = get(m, c.edx, c.eax.wrapping_mul(4).wrapping_add(8))?;
            let kind = get8(m, c.eax, 0xaa)?;
            low8(&mut c.ecx, kind);
            c.edx = shl(c, 1, c.ecx);
            let biped = c.edx as u8 & 3;
            test8(c, biped);
            if biped == 0 {
                return released(c, m);
            }
            push(c, m, c.ebp)?;
            c.ebp = m.u32(PLAYERS)?;
            push(c, m, c.edi)?;
            c.edi = logic(c, u32::MAX);
            push(c, m, c.esi)?;
            release_next(c, m)
        }
    }
}

fn forget_unit(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let previous = get(m, c.esi, 0x174)?;
    cmp(c, previous, c.ebx);
    if previous == c.ebx {
        put(m, c.esi, 0x174, u32::MAX)?;
    }
    let dead = get(m, c.esi, 0x30)?;
    cmp(c, dead, c.ebx);
    if dead == c.ebx {
        put(m, c.esi, 0x30, u32::MAX)?;
    }
    Ok(())
}

fn release_next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = at(c.edi, 1);
        logic(c, c.eax);
        if (c.eax as i32) < 0 {
            break;
        }
        let (mut size, mut mask) = (c.esi, c.edi);
        let found = next_used(c, m, c.ebp, &mut size, &mut mask);
        (c.esi, c.edi) = (size, mask);
        if !found? {
            break;
        }
        cmp(c, c.eax, u32::MAX);
        if c.eax == u32::MAX {
            break;
        }
        c.esi = get(m, c.ebp, 0x24)?;
        c.edi = get(m, c.ebp, 0x44)?;
        c.esi = imul(c, c.esi, c.eax);
        c.ecx = sx16(get16(m, c.esi, c.edi)?);
        c.esi = add(c, c.esi, c.edi);
        c.ecx = shl(c, c.ecx, 16);
        c.ecx = logic(c, c.ecx | c.eax);
        c.edi = c.eax;
        let unit = get(m, c.esi, 0x2c)?;
        cmp(c, unit, c.ebx);
        if unit == c.ebx {
            c.edx = m.u32(PLAYERS)?;
            c.ebx = get(m, c.edx, 0x44)?;
            c.eax = c.ecx;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, RECORD);
            c.edx = get(m, at(c.eax, c.ebx), 0x2c)?;
            c.eax = add(c, c.eax, c.ebx);
            push(c, m, c.ecx)?;
            c.ebx = logic(c, u32::MAX);
            put(m, c.eax, 0x30, c.edx)?;
            return m.call(c, 0x14_cad0, 0x15_2db2);
        }
        forget_unit(c, m)?;
    }
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    released(c, m)
}

fn released(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = c.ebx;
    m.call(c, 0x18_7a60, 0x15_2d66)
}

/// `0x152df0(player)`: strips a player of its unit, controller and user
/// before it is added again.
fn reset_player(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x15_2e48 => clear_orders(c, m),
        0x15_2e7d => {
            logic(c, c.eax);
            put(m, c.esp, 0x10, c.eax)?;
            if c.eax == 0 {
                return reset_weapons(c, m);
            }
            next_order(c, m)
        }
        0x15_2e9d => {
            logic(c, c.eax);
            put(m, c.esp, 0x10, c.eax)?;
            if c.eax != 0 {
                return next_order(c, m);
            }
            reset_weapons(c, m)
        }
        0x15_2eab => {
            put(m, c.edi, 0x30, c.ebx)?;
            let on = m.u8(0x4c_f770)?;
            low8(&mut c.eax, on);
            test8(c, on);
            if on != 0 {
                let off = m.u8(0x4c_f77b)?;
                low8(&mut c.eax, off);
                test8(c, off);
                if off == 0 {
                    c.ecx = m.u32(0x4c_f77c)?;
                    c.eax = c.ebp;
                    return m.call(c, 0x06_9580, 0x15_2ecd);
                }
            }
            reset_fields(c, m)
        }
        0x15_2ecd => reset_fields(c, m),
        0x15_2f02 => {
            c.eax = sx16(get16(m, c.ebp, 0x28)?);
            push(c, m, c.ebx)?;
            push(c, m, c.eax)?;
            c.eax = c.ebx;
            m.call(c, 0x16_82bf, 0x15_2f0f)
        }
        0x15_2f0f => {
            c.ecx = sx16(get16(m, c.ebp, 0x28)?);
            c.eax = m.u32(PLAYER_GLOBALS)?;
            put(m, c.eax, c.ecx.wrapping_mul(4).wrapping_add(0xc), c.ebx)?;
            let count = get16(m, c.eax, 8)?;
            put16(m, c.eax, 8, count.wrapping_sub(1))?;
            dec16(c, count);
            put16(m, c.ebp, 0x28, c.ebx as u16)?;
            reset_user(c, m)
        }
        0x15_2f74 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.esp = add(c, c.esp, 0x14);
            m.ret(c, 4)
        }
        _ => {
            c.eax = m.u32(PLAYERS)?;
            c.esp = sub(c, c.esp, 0x14);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x20)?;
            push(c, m, c.esi)?;
            c.esi = c.ebp;
            c.esi = logic(c, c.esi & 0xffff);
            c.esi = imul(c, c.esi, RECORD);
            push(c, m, c.edi)?;
            c.edi = get(m, c.eax, 0x44)?;
            c.eax = get(m, at(c.edi, c.esi), 0x2c)?;
            c.edi = add(c, c.edi, c.esi);
            c.ebx = logic(c, u32::MAX);
            cmp(c, c.eax, c.ebx);
            if c.eax == c.ebx {
                return clear_orders(c, m);
            }
            c.edx = m.u32(OBJECTS)?;
            c.edx = get(m, c.edx, 0x44)?;
            c.ecx = c.eax;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx = c.ecx.wrapping_mul(3);
            c.ecx = get(m, c.edx, c.ecx.wrapping_mul(4).wrapping_add(8))?;
            let flags = get8(m, c.ecx, 0x10b)? | 4;
            put8(m, c.ecx, 0x10b, flags)?;
            test8(c, flags);
            c.ecx = add(c, c.ecx, 0x10a);
            m.call(c, 0x0b_7360, 0x15_2e48)
        }
    }
}

/// In one game mode, starts an object walk to drop references to the player.
fn clear_orders(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(GAME)?;
    let mode = get8(m, c.eax, 0xc)?;
    cmp8(c, mode, 4);
    if mode != 4 {
        return reset_weapons(c, m);
    }
    c.ecx = at(c.esp, 0x14);
    push(c, m, c.ecx)?;
    put(m, c.esp, 0x24, 0x8686_8686)?;
    put(m, c.esp, 0x18, 3)?;
    put8(m, c.esp, 0x1c, 0)?;
    put16(m, c.esp, 0x1e, 0)?;
    put(m, c.esp, 0x20, c.ebx)?;
    m.call(c, 0x0b_aeb0, 0x15_2e7d)
}

fn next_order(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let target = get(m, c.eax, 0x2a8)?;
    cmp(c, target, c.ebp);
    if target == c.ebp {
        put(m, c.eax, 0x2a8, c.ebx)?;
    }
    c.edx = at(c.esp, 0x14);
    push(c, m, c.edx)?;
    m.call(c, 0x0b_aeb0, 0x15_2e9d)
}

fn reset_weapons(c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebp)?;
    m.call(c, 0x14_cad0, 0x15_2eab)
}

fn reset_fields(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(PLAYERS)?;
    put16(m, c.edi, 0x1a, c.ebx as u16)?;
    c.eax = logic(c, 0);
    c.ecx = at(c.edi, 0x14);
    m.set_u32(c.ecx, c.eax)?;
    put16(m, c.ecx, 4, c.eax as u16)?;
    put16(m, c.edi, 0x1c, c.ebx as u16)?;
    put(m, c.edi, 0x20, c.ebx)?;
    c.ebp = get(m, c.edx, 0x44)?;
    let controller = get16(m, at(c.ebp, c.esi), 0x28)?;
    low16(&mut c.eax, controller);
    c.ebp = add(c, c.ebp, c.esi);
    cmp16(c, controller, c.ebx as u16);
    if controller == c.ebx as u16 {
        c.eax = m.u32(PLAYER_GLOBALS)?;
        return reset_user(c, m);
    }
    c.eax = sx16(controller);
    c.ecx = c.ebx;
    m.call(c, 0x18_72d0, 0x15_2f02)
}

fn reset_user(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(PLAYERS)?;
    c.ecx = get(m, c.edx, 0x44)?;
    c.edx = get(m, at(c.ecx, c.esi), 0x24)?;
    c.ecx = add(c, c.ecx, c.esi);
    cmp(c, c.edx, c.ebx);
    if c.edx != c.ebx {
        put(m, c.eax, c.edx.wrapping_mul(4).wrapping_add(0x1c), c.ebx)?;
        let count = get16(m, c.eax, 0xa)?;
        put16(m, c.eax, 0xa, count.wrapping_sub(1))?;
        dec16(c, count);
        put(m, c.ecx, 0x24, c.ebx)?;
    }
    let flags = get8(m, c.edi, 2)? | 2;
    put8(m, c.edi, 2, flags)?;
    test8(c, flags);
    c.edx = m.u32(0x51_0c54)?;
    c.edx = get(m, c.edx, 8)?;
    c.esi = get(m, c.esp, 0x28)?;
    c.ecx = logic(c, 0);
    let flags = get16(m, c.edi, 2)?;
    low16(&mut c.ecx, flags);
    put(m, c.edi, 0x10, c.edx)?;
    c.ecx = logic(c, c.ecx & 0xfffe);
    put16(m, c.edi, 2, c.ecx as u16)?;
    let count = m.u32(c.eax)?;
    m.set_u32(c.eax, count.wrapping_sub(1))?;
    dec(c, count);
    m.call(c, 0x15_7de0, 0x15_2f74)
}

// Zoom and input.

/// `0x1871e0`: describes, at ESI, what user EAX is zooming through.
fn zoom_source(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x18_722d => {
            let zoom = get16(m, c.edi, 0x1fc)?;
            cmp16(c, zoom, 0xffff);
            if zoom == 0xffff {
                c.edx = m.u32(c.edi)?;
                c.eax = m.u32(0x4e_3b44)?;
                c.edx = logic(c, c.edx & 0xffff);
                c.edx = shl(c, c.edx, 4);
                c.ecx = get(m, at(c.edx, c.eax), 8)?;
                c.ecx = add(c, c.ecx, 0xd4);
                put(m, c.esi, 8, c.ecx)?;
                return zoom_leave(c, m);
            }
            c.ecx = get(m, c.edi, 0x14)?;
            c.edx = m.u32(OBJECTS)?;
            c.edx = get(m, c.edx, 0x44)?;
            c.eax = c.ecx;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = c.eax.wrapping_mul(3);
            c.eax = get(m, c.edx, c.eax.wrapping_mul(4).wrapping_add(8))?;
            c.edx = m.u32(c.eax)?;
            c.eax = m.u32(0x4e_3b44)?;
            c.edx = logic(c, c.edx & 0xffff);
            c.edx = shl(c, c.edx, 4);
            c.edx = get(m, at(c.edx, c.eax), 8)?;
            c.eax = sx16(get16(m, c.edi, 0x1fc)?);
            c.eax = imul(c, c.eax, 0xb0);
            let seats = get(m, c.edx, 0x1cc)?;
            c.eax = add(c, c.eax, seats);
            m.set_u32(c.esi, c.ecx)?;
            c.ecx = at(c.eax, 0x60);
            put(m, c.esi, 8, c.ecx)?;
            let seat = get16(m, c.edi, 0x1fc)?;
            low16(&mut c.edx, seat);
            put16(m, c.esi, 4, c.edx as u16)?;
            c.eax = m.u32(c.eax)?;
            c.ecx = c.eax;
            c.ecx = shr(c, c.ecx, 4);
            let first = c.ecx as u8 & 1;
            test8(c, first);
            if first == 0 {
                return zoom_leave(c, m);
            }
            c.eax = shr(c, c.eax, 2);
            let second = c.eax as u8 & 1;
            test8(c, second);
            if second == 0 {
                return zoom_leave(c, m);
            }
            c.eax = m.u32(c.esi)?;
            c.edi = pop(c, m)?;
            c.ecx = c.ebx;
            c.ebx = pop(c, m)?;
            Ok(TransferAbi::jump(0x0b_9ef0))
        }
        _ => {
            c.ecx = m.u32(0x4e_d284)?;
            c.eax = imul(c, c.eax, 0x94);
            put(m, c.esi, 8, 0)?;
            c.edx = get(m, at(c.eax, c.ecx), 0x14)?;
            c.ecx = c.edx;
            cmp(c, c.ecx, u32::MAX);
            m.set_u32(c.esi, c.edx)?;
            put16(m, c.esi, 4, 0xffff)?;
            if c.ecx == u32::MAX {
                return m.ret(c, 0);
            }
            c.edx = m.u32(OBJECTS)?;
            c.edx = get(m, c.edx, 0x44)?;
            c.eax = c.ecx;
            c.eax = logic(c, c.eax & 0xffff);
            push(c, m, c.ebx)?;
            c.eax = c.eax.wrapping_mul(3);
            push(c, m, c.edi)?;
            c.edi = get(m, c.edx, c.eax.wrapping_mul(4).wrapping_add(8))?;
            c.ebx = at(c.esi, 0xc);
            c.eax = c.ebx;
            m.call(c, 0x0c_afc0, 0x18_722d)
        }
    }
}

fn zoom_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x187df0(on)`: sets one bit of the first joined user's input settings.
fn set_input_flag(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x18_7eb3 => m.call(c, 0x12_b980, 0x18_7eb8),
        0x18_7eb8 => input_leave(c, m),
        _ => {
            push(c, m, c.ebp)?;
            c.ebp = c.esp;
            c.esp = logic(c, c.esp & !7);
            c.esp = sub(c, c.esp, 0x1e0);
            c.edx = m.u32(PLAYER_GLOBALS)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.eax = logic(c, 0);
            c.ecx = at(c.edx, 0xc);
            loop {
                let player = m.u32(c.ecx)?;
                cmp(c, player, u32::MAX);
                if player != u32::MAX {
                    break;
                }
                c.eax = inc(c, c.eax);
                c.ecx = add(c, c.ecx, 4);
                cmp(c, c.eax, 4);
                if c.eax as i32 >= 4 {
                    c.edi = pop(c, m)?;
                    c.esi = pop(c, m)?;
                    c.esp = c.ebp;
                    c.ebp = pop(c, m)?;
                    return m.ret(c, 4);
                }
            }
            cmp(c, c.eax, u32::MAX);
            if c.eax == u32::MAX {
                return input_leave(c, m);
            }
            c.eax = get(m, c.edx, c.eax.wrapping_mul(4).wrapping_add(0xc))?;
            c.ecx = m.u32(PLAYERS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.eax = imul(c, c.eax, RECORD);
            c.edx = get(m, at(c.eax, c.edx), 0x24)?;
            cmp(c, c.edx, u32::MAX);
            if c.edx == u32::MAX {
                return input_leave(c, m);
            }
            c.eax = c.edx;
            c.eax = imul(c, c.eax, 0xc70);
            c.eax = add(c, c.eax, 0x54_e8e0);
            let mut valid = false;
            if c.eax != 0 {
                let flags = m.u8(c.eax)? & 0x10;
                test8(c, flags);
                valid = flags != 0;
            }
            if valid {
                c.esi = at(c.eax, 0x18);
                c.eax = get(m, c.eax, 0x1f8)?;
                c.ecx = 0x78;
                c.edi = at(c.esp, 8);
                movs(c, m)?;
            } else {
                c.eax = logic(c, 0);
                c.ecx = 0x78;
                c.edi = at(c.esp, 8);
                stos(c, m)?;
                c.eax = logic(c, u32::MAX);
            }
            let on = get8(m, c.ebp, 8)?;
            low8(&mut c.ecx, on);
            test8(c, on);
            c.ecx = get(m, c.esp, 0x104)?;
            c.ecx = logic(c, if on != 0 { c.ecx | 1 } else { c.ecx & !1 });
            push(c, m, c.eax)?;
            c.eax = at(c.esp, 0xc);
            push(c, m, c.eax)?;
            push(c, m, c.edx)?;
            put(m, c.esp, 0x110, c.ecx)?;
            m.call(c, 0x18_fcc4, 0x18_7eb3)
        }
    }
}

fn input_leave(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    METHODS.iter().map(|m| m.entry)
}

/// The direct callees the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let index = METHODS
            .binary_search_by_key(&entry, |m| m.entry)
            .map_err(|_| anyhow::anyhow!("unknown player lifecycle method at {entry:#x}"))?;
        let method = &METHODS[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !method.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate player lifecycle method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, method.len)?) == method.hash,
            "unexpected player lifecycle method at {entry:#x}"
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
