//! Player table, profile and action leaves, run natively with retail's
//! registers, flags, SSE lanes and stack bytes.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32 as fnv1a, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use ir::SseOp::{self, Comiss, Ucomiss};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:player_query";
pub(crate) const NAME: &str = "Player query";

/// `[0x4e8c20]`: the players globals; `[0x4e8c24]`: the player data array.
const PLAYERS_GLOBALS: u32 = 0x004e_8c20;
const PLAYER_DATA: u32 = 0x004e_8c24;
const GAME_OPTIONS: u32 = 0x004e_6948;
const SCENARIO: u32 = 0x004e_0350;
const GLOBALS: u32 = 0x004e_034c;
const PLAYER_SIZE: u32 = 0x21c;
const NONE: u32 = u32::MAX;
const ONE: u32 = 0x0045_dbc0;
const MINUS_ONE: u32 = 0x0045_dbcc;

type Body = fn(&mut CpuAbi, &mut Guest) -> Result<TransferAbi, GuestFault>;

/// Entry, retail length, FNV-1a of those bytes, body.
#[rustfmt::skip]
const PORTS: &[(u32, usize, u32, Body)] = &[
    (0x0014_b410, 154, 0x5807_cd47, build_fake_xuid),
    (0x0014_b560,  31, 0x8eff_3864, dispose),
    (0x0014_bc80, 518, 0x48f2_414c, validate_configuration),
    (0x0014_cca0,  72, 0x0a5b_4152, emblem_value),
    (0x0014_ccf0, 141, 0xf59c_8c94, appearance_emblem_value),
    (0x0014_d040,  89, 0x68c8_49f9, clear_action),
    (0x0014_d0a0, 510, 0x8e0f_e337, action_valid),
    (0x0014_dde0,  33, 0xabc4_e3cc, first_active_user),
    (0x0014_de10,  52, 0x89a9_7d14, next_active_user),
    (0x0014_de50,  32, 0x9ad3_4665, player_from_absolute_index),
    (0x0014_f040, 165, 0x67b6_6f6b, character_info),
    (0x0015_2450, 297, 0xb95f_c95a, build_persistent_options),
    (0x0015_3750,  70, 0xf038_616d, appearance_valid),
    (0x0015_37f0,  82, 0x60b3_0b1a, initialize_configuration),
    (0x0015_3850,  19, 0x81f6_7ce3, in_range),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    PORTS.iter().map(|port| port.0)
}

/// Every body returns to its caller; the one call among them runs inline.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        let &(_, len, hash, body) = PORTS
            .iter()
            .find(|port| port.0 == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown player query at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate player query at {entry:#x}"
        );
        ensure!(
            fnv1a(x.bytes_at(entry, len)?) == hash,
            "unexpected player query at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let transfer = body(cpu, &mut ctx.memory())?;
            Ok(crate::callback_abi::finish_simd(cpu, ctx, transfer))
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

/// An 8-bit `and`, `or`, `xor` or `test`.
fn logic8(c: &mut CpuAbi, v: u8) {
    logic_flags(c, v as i8 as u32);
}

/// `dec` of `a`, which keeps CF.
fn dec_flags(c: &mut CpuAbi, a: u32) {
    let carry = c.eflags & 1;
    sub_flags(c, a, 1, 32);
    c.eflags = (c.eflags & !1) | carry;
}

fn set_al(c: &mut CpuAbi, v: u8) {
    c.eax = (c.eax & !0xff) | u32::from(v);
}

/// A `movss` from memory: the upper lanes clear.
fn load_ss(c: &mut CpuAbi, register: usize, bits: u32) {
    c.xmm[register] = u128::from(bits).to_le_bytes();
}

/// `comiss` or `ucomiss` at `pc`, of the low lane of `register` against
/// `source`: the status flags, with retail's MXCSR bits. An unmasked exception
/// leaves EFLAGS untouched and EIP at the instruction.
fn compare_ss(c: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Option<u32> {
    let args = [u128::from_le_bytes(c.xmm[register]), source.into()];
    let Ok(flags) = ir::interp::sse_op(&mut c.mxcsr, op, &args) else {
        c.eip = pc;
        return None;
    };
    let flags = flags as u32;
    c.eflags = (c.eflags & !0x8d5) | flags;
    c.eflags_defined |= 0x8d5;
    Some(flags)
}

/// The dword string step: down with DF set.
fn step(c: &CpuAbi) -> u32 {
    if c.eflags & 0x400 != 0 {
        4_u32.wrapping_neg()
    } else {
        4
    }
}

/// `rep stosd` of EAX, `count` dwords from EDI.
fn fill(c: &mut CpuAbi, m: &mut Guest, count: u32) -> Result<(), GuestFault> {
    let step = step(c);
    c.ecx = count;
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        (c.edi, c.ecx) = (c.edi.wrapping_add(step), c.ecx - 1);
    }
    Ok(())
}

/// `rep movsd`, `count` dwords from ESI to EDI.
fn copy(c: &mut CpuAbi, m: &mut Guest, count: u32) -> Result<(), GuestFault> {
    let step = step(c);
    c.ecx = count;
    while c.ecx != 0 {
        let value = m.u32(c.esi)?;
        m.set_u32(c.edi, value)?;
        (c.esi, c.edi, c.ecx) = (
            c.esi.wrapping_add(step),
            c.edi.wrapping_add(step),
            c.ecx - 1,
        );
    }
    Ok(())
}

/// `0x14b410(ecx = xuid, salt)`: the console's MAC over a sign-extended salt.
fn build_fake_xuid(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let xuid = c.ecx;
    for offset in [0, 4, 8] {
        m.set_u32(xuid.wrapping_add(offset), 0)?;
    }
    let (esi, edi) = (c.esi, c.edi);
    let top = m.u8(0x004c_f7d1)?;
    push(c, m, esi)?;
    let next = m.u8(0x004c_f7d0)?;
    push(c, m, edi)?;
    let mut mac = u64::from(top) << 8 | u64::from(next);
    for at in [0x004c_f7cf, 0x004c_f7ce, 0x004c_f7cd, 0x004c_f7cc] {
        mac = mac << 8 | u64::from(m.u8(at)?);
    }
    let salt = m.u32(c.esp.wrapping_add(0xc))?;
    let value = mac << 16 | i64::from(salt as i32) as u64;
    logic_flags(c, value as u32);
    m.set_u32(xuid.wrapping_add(4), (value >> 32) as u32)?;
    c.edi = pop(c, m)?;
    m.set_u32(xuid, value as u32)?;
    m.set_u32(xuid.wrapping_add(8), 0xbad0_0000)?;
    c.esi = pop(c, m)?;
    (c.eax, c.edx) = (salt, ((salt as i32) >> 31) as u32);
    m.ret(c, 4)
}

/// `0x14b560`: forgets the player tables.
fn dispose(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.ecx = m.u32(PLAYER_DATA)?;
    c.eax = 0;
    if c.ecx != 0 {
        m.set_u32(PLAYER_DATA, 0)?;
    }
    let globals = m.u32(PLAYERS_GLOBALS)?;
    sub_flags(c, globals, 0, 32);
    if globals != 0 {
        m.set_u32(PLAYERS_GLOBALS, 0)?;
    }
    m.ret(c, 0)
}

/// A byte that is `-1` or clamped up to zero.
fn clamp_optional_byte(m: &mut Guest, at: u32) -> Result<(), GuestFault> {
    let value = m.u8(at)? as i8;
    if value != -1 {
        m.set_u8(at, value.max(0) as u8)?;
    }
    Ok(())
}

/// `0x14bc80(eax = configuration)`: clamps every field of a player profile.
fn validate_configuration(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let config = c.eax;
    let at = |offset: u32| config.wrapping_add(offset);
    let saved = c.ecx;
    push(c, m, saved)?;
    let options = m.u32(GAME_OPTIONS)?;
    c.edx = m.u32(SCENARIO)?;
    let esi = c.esi;
    push(c, m, esi)?;
    let kind = m.u32(options.wrapping_add(8))?;
    let edi = c.edi;
    push(c, m, edi)?;
    let globals = m.u32(GLOBALS)?;
    if kind == 1 {
        let count = m.u32(c.edx.wrapping_add(0x100))? as i32;
        let ebx = c.ebx;
        push(c, m, ebx)?;
        let mut found = 0;
        if count > 0 {
            c.edx = m.u32(c.edx.wrapping_add(0x104))?;
            let mut index = 0;
            while index < count {
                let team = m.u16(c.edx.wrapping_add(0x2c))? as i16;
                if team != -1 {
                    found = i32::from(team);
                    break;
                }
                index += 1;
                c.edx = c.edx.wrapping_add(0x34);
            }
        }
        m.set_u8(at(0x7c), 1)?;
        m.set_u8(at(0x44), found as u8)?;
        c.ebx = pop(c, m)?;
    }
    let mut character = m.u8(at(0x44))? as i8;
    if character != -1 {
        if character < 0 {
            character = 0;
        } else {
            c.edx = m.u32(globals.wrapping_add(0x138))?.wrapping_sub(1);
            if i32::from(character) > c.edx as i32 {
                character = c.edx as i8;
            }
        }
        m.set_u8(at(0x44), character as u8)?;
    }
    clamp_optional_byte(m, at(0x7e))?;
    clamp_optional_byte(m, at(0x7f))?;
    let identity = m.u32(at(0x84))?;
    if identity < 0x10 {
        let score = (m.u32(at(0x8c))? as i32).clamp(0, 0x3fff_ffff);
        m.set_u32(at(0x8c), score as u32)?;
        for offset in [0x88, 0x8a] {
            let level = (m.u16(at(offset))? as i16).clamp(0, 0x7f);
            m.set_u16(at(offset), level as u16)?;
        }
    } else {
        m.set_u32(at(0x84), NONE)?;
        m.set_u32(at(0x8c), NONE)?;
        m.set_u16(at(0x8a), 0xffff)?;
        m.set_u16(at(0x88), 0xffff)?;
    }
    let speaker = (m.u8(at(0x7d))? as i8).clamp(0, 3);
    m.set_u8(at(0x7d), speaker as u8)?;
    if !(0..=7).contains(&(m.u8(at(0x81))? as i8)) {
        m.set_u8(at(0x81), 0)?;
    }
    c.edx = m.u32(0x004e_9ae8)?;
    let slot = m.u32(c.edx.wrapping_add(0xc14))?;
    let enabled = m.u32(0x0055_e4d0_u32.wrapping_add(slot.wrapping_mul(4)))?;
    logic_flags(c, enabled);
    if enabled != 0 {
        let options = m.u32(GAME_OPTIONS)?;
        let flag = m.u8(options.wrapping_add(0x184))? & 1;
        logic8(c, flag);
        m.set_u8(c.esp.wrapping_add(0xb), flag)?;
        if flag != 0 {
            let team = m.u8(at(0x7c))?;
            sub_flags(c, u32::from(team), 0xff, 8);
            if team != 0xff {
                c.edx = u32::from(m.u16(c.edx.wrapping_add(0xa))?);
                let mask = 1_u32.wrapping_shl(u32::from(team));
                logic_flags(c, c.edx & mask);
                if c.edx & mask == 0 {
                    m.set_u8(at(0x7c), 0xff)?;
                }
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x14ccf0(eax = function, ecx = emblem, edx = out)` from the body of a
/// call.
fn emblem_function(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let function = c.eax;
    sub_flags(c, function, 0x1800_05fc, 32);
    c.xmm[0] = [0; 16];
    // The colour and pattern functions read a byte; the rest choose 0 or 1.
    let mut channel = None;
    let mut toggle = None;
    let mut one = false;
    if function as i32 > 0x1800_05fc {
        c.eax = function.wrapping_sub(0x1d00_05fd);
        sub_flags(c, function, 0x1d00_05fd, 32);
        if c.eax == 0 {
            toggle = Some(2);
        } else {
            dec_flags(c, c.eax);
            c.eax = c.eax.wrapping_sub(1);
            if c.eax == 0 {
                toggle = Some(4);
            }
        }
    } else if function == 0x1800_05fc {
        let hidden = m.u8(c.ecx.wrapping_add(7))? & 1;
        logic8(c, hidden);
        one = hidden == 0;
    } else {
        c.eax = function.wrapping_sub(0x0d00_05ff);
        sub_flags(c, function, 0x0d00_05ff, 32);
        if c.eax == 0 {
            one = true;
        } else {
            let before = c.eax;
            c.eax = before.wrapping_sub(0x09ff_fffb);
            sub_flags(c, before, 0x09ff_fffb, 32);
            if c.eax == 0 {
                channel = Some((5, 0x0045_de4c));
            } else {
                dec_flags(c, c.eax);
                c.eax = c.eax.wrapping_sub(1);
                if c.eax == 0 {
                    channel = Some((6, 0x0045_de50));
                }
            }
        }
    }
    if let Some((offset, scale)) = channel {
        let byte = m.u8(c.ecx.wrapping_add(offset))?;
        if offset == 5 {
            c.ecx = u32::from(byte);
        } else {
            c.eax = u32::from(byte);
        }
        let value = f32::from(byte) * f32::from_bits(m.u32(scale)?);
        load_ss(c, 0, value.to_bits());
    } else if let Some(bit) = toggle {
        let set = m.u8(c.ecx.wrapping_add(7))? & bit;
        logic8(c, set);
        load_ss(c, 0, m.u32(ONE)?);
        if set == 0 {
            load_ss(c, 0, m.u32(MINUS_ONE)?);
        }
    } else if one {
        load_ss(c, 0, m.u32(ONE)?);
    }
    let value = u32::from_le_bytes([c.xmm[0][0], c.xmm[0][1], c.xmm[0][2], c.xmm[0][3]]);
    m.set_u32(c.edx, value)?;
    set_al(c, 1);
    Ok(())
}

/// `0x14ccf0`.
fn appearance_emblem_value(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    emblem_function(c, m)?;
    m.ret(c, 0)
}

/// `0x14cca0(ecx = player, function, out) -> al`.
fn emblem_value(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let player = c.ecx;
    push(c, m, player)?;
    c.xmm[0] = [0; 16];
    set_al(c, 0);
    sub_flags(c, player, NONE, 32);
    m.set_u32(c.esp, 0)?;
    if player != NONE {
        let data = m.u32(PLAYER_DATA)?;
        c.edx = m.u32(data.wrapping_add(0x44))?;
        c.eax = m.u32(c.esp.wrapping_add(8))?;
        c.ecx = ((player & 0xffff) * PLAYER_SIZE)
            .wrapping_add(c.edx)
            .wrapping_add(0x84);
        c.edx = c.esp;
        push(c, m, 0x0014_ccd7)?;
        emblem_function(c, m)?;
        c.esp = c.esp.wrapping_add(4);
    }
    c.ecx = m.u32(c.esp.wrapping_add(0xc))?;
    let value = m.u32(c.esp)?;
    load_ss(c, 0, value);
    m.set_u32(c.ecx, value)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

/// `0x14d040(edx = action)`: the empty player action.
fn clear_action(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let action = c.edx;
    let at = |offset: u32| action.wrapping_add(offset);
    c.xmm[0] = [0; 16];
    let (esi, edi) = (c.esi, c.edi);
    push(c, m, esi)?;
    push(c, m, edi)?;
    (c.edi, c.eax) = (action, 0);
    fill(c, m, 0x17)?;
    c.ecx = NONE;
    m.set_u16(at(0x1e), 0xffff)?;
    m.set_u8(at(0x20), 0xff)?;
    m.set_u8(at(0x21), 0xff)?;
    m.set_u16(at(0x22), 0xffff)?;
    m.set_u16(at(0x24), 0xffff)?;
    m.set_u16(at(0x4c), 0)?;
    m.set_u32(at(0x50), 0)?;
    m.set_u32(at(0x54), 0)?;
    for offset in [0x34, 0x38, 0x3c] {
        m.set_u32(at(offset), NONE)?;
    }
    for offset in [0x28, 0x2c, 0x30, 0x28, 0x2c] {
        m.set_u32(at(offset), 0)?;
    }
    c.eax = at(0x28);
    c.edx = 0;
    logic_flags(c, 0);
    c.edi = pop(c, m)?;
    m.set_u32(at(0x2c), NONE)?;
    m.set_u32(at(0x30), NONE)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// The checks of `0x14d0a0`, with the action in ECX and one stack slot at
/// ESP for the finiteness tests. `None` is an unmasked SIMD exception.
fn check_action(c: &mut CpuAbi, m: &mut Guest) -> Result<Option<bool>, GuestFault> {
    let action = c.ecx;
    let at = |offset: u32| action.wrapping_add(offset);
    logic_flags(c, action);
    if action == 0 {
        return Ok(Some(false));
    }
    // Loads `offset` into a register through the slot and tests its exponent.
    let finite = |c: &mut CpuAbi, m: &mut Guest, offset: u32, xmm: usize, edx: bool| {
        load_ss(c, xmm, m.u32(at(offset))?);
        m.set_u32(c.esp, m.u32(at(offset))?)?;
        let exponent = m.u32(c.esp)? & 0x7f80_0000;
        if edx {
            c.edx = exponent;
        } else {
            c.eax = exponent;
        }
        sub_flags(c, exponent, 0x7f80_0000, 32);
        Ok::<_, GuestFault>(exponent != 0x7f80_0000)
    };
    for (offset, edx) in [(8, false), (4, true), (0x14, false), (0x18, true)] {
        if !finite(c, m, offset, 0, edx)? {
            return Ok(Some(false));
        }
    }
    // Every `jb` below leaves on CF: below, or unordered.
    load_ss(c, 0, m.u32(at(0x14))?);
    c.xmm[2] = [0; 16];
    let Some(flags) = compare_ss(c, 0x0014_d129, Comiss, 0, 0) else {
        return Ok(None);
    };
    if flags & 1 != 0 {
        return Ok(Some(false));
    }
    load_ss(c, 0, m.u32(ONE)?);
    let scale = m.u32(at(0x14))?;
    let Some(flags) = compare_ss(c, 0x0014_d13a, Comiss, 0, scale) else {
        return Ok(None);
    };
    if flags & 1 != 0 {
        return Ok(Some(false));
    }
    for (offset, edx) in [(0xc, false), (0x10, true)] {
        if !finite(c, m, offset, 1, edx)? {
            return Ok(Some(false));
        }
    }
    for (offset, above, below) in [
        (0xc, 0x0014_d18d, 0x0014_d196),
        (0x10, 0x0014_d1a4, 0x0014_d1ad),
    ] {
        let value = m.u32(at(offset))?;
        load_ss(c, 3, value);
        let low = m.u32(MINUS_ONE)?;
        load_ss(c, 1, low);
        for (pc, register, source) in [(above, 3, low), (below, 0, value)] {
            let Some(flags) = compare_ss(c, pc, Comiss, register, source) else {
                return Ok(None);
            };
            if flags & 1 != 0 {
                return Ok(Some(false));
            }
        }
    }
    let primary = m.u8(at(0x20))? as i8;
    set_al(c, primary as u8);
    if primary != -1 && !(0..4).contains(&primary) {
        return Ok(Some(false));
    }
    let secondary = m.u8(at(0x21))? as i8;
    c.edx = (c.edx & !0xff) | u32::from(secondary as u8);
    if secondary != -1 && !(0..4).contains(&secondary) {
        return Ok(Some(false));
    }
    if primary != -1 && primary == secondary {
        return Ok(Some(false));
    }
    for (offset, end) in [(0x22, 2), (0x24, 4)] {
        let index = m.u16(at(offset))? as i16;
        c.eax = (c.eax & !0xffff) | u32::from(index as u16);
        if index != -1 && !(0..end).contains(&index) {
            return Ok(Some(false));
        }
    }
    if m.u8(at(0x1d))? & 0xfe != 0 {
        return Ok(Some(false));
    }
    let mut in_unit = true;
    'unit: for (offset, above, below) in [
        (0x50, 0x0014_d227, 0x0014_d22c),
        (0x54, 0x0014_d236, 0x0014_d23b),
    ] {
        let value = m.u32(at(offset))?;
        load_ss(c, 1, value);
        for (pc, register, source) in [(above, 1, 0), (below, 0, value)] {
            let Some(flags) = compare_ss(c, pc, Comiss, register, source) else {
                return Ok(None);
            };
            if flags & 1 != 0 {
                in_unit = false;
                // `xor dl, dl`.
                logic_flags(c, 0);
                break 'unit;
            }
        }
    }
    c.edx = (c.edx & !0xff) | u32::from(in_unit);
    let mut nonzero = false;
    for (offset, pc) in [(0x50, 0x0014_d24b), (0x54, 0x0014_d259)] {
        load_ss(c, 0, m.u32(at(offset))?);
        // `lahf`: ZF, PF and CF above bit 1; `test ah, 0x44` leaves on
        // anything but equality.
        let Some(flags) = compare_ss(c, pc, Ucomiss, 0, 0) else {
            return Ok(None);
        };
        let ah = (flags & 0x45) | 2;
        c.eax = (c.eax & !0xff00) | ah << 8;
        nonzero = ah & 0x44 != 0x40;
        if nonzero {
            break;
        }
    }
    let armed = nonzero || m.u8(at(0x4c))? & 1 != 0;
    if !in_unit {
        return Ok(Some(false));
    }
    if armed {
        let target = m.u32(at(0x34))?;
        sub_flags(c, target, NONE, 32);
        if target == NONE {
            return Ok(Some(false));
        }
    }
    c.eax = at(0x28);
    if c.eax == 0 {
        return Ok(Some(false));
    }
    let kind = m.u16(c.eax)? as i16;
    c.ecx = (c.ecx & !0xffff) | u32::from(kind as u16);
    if !(0..9).contains(&kind) {
        return Ok(Some(false));
    }
    // `test cx, cx`.
    logic_flags(c, kind as u32);
    if kind != 0 {
        let datum = m.u32(c.eax.wrapping_add(4))?;
        sub_flags(c, datum, NONE, 32);
        if datum == NONE {
            return Ok(Some(false));
        }
    }
    Ok(Some(true))
}

/// `0x14d0a0(ecx = action) -> al`.
fn action_valid(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let saved = c.ecx;
    push(c, m, saved)?;
    match check_action(c, m)? {
        Some(true) => set_al(c, 1),
        Some(false) => {
            set_al(c, 0);
            logic_flags(c, 0);
        }
        // The slot stays pushed.
        None => return Ok(TransferAbi::fault(0)),
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x14dde0 -> eax`: the first local user with a player, else -1.
fn first_active_user(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.ecx = m.u32(PLAYERS_GLOBALS)?.wrapping_add(0xc);
    (c.edx, c.eax) = (NONE, 0);
    loop {
        let player = m.u32(c.ecx)?;
        sub_flags(c, player, NONE, 32);
        if player != NONE {
            break;
        }
        c.eax += 1;
        c.ecx = c.ecx.wrapping_add(4);
        sub_flags(c, c.eax, 4, 32);
        if c.eax >= 4 {
            c.eax = c.edx;
            break;
        }
    }
    m.ret(c, 0)
}

/// `0x14de10(ecx = user or -1) -> eax`: the next local user with a player.
fn next_active_user(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = NONE;
    c.ecx = if c.ecx == NONE {
        0
    } else {
        c.ecx.wrapping_add(1)
    };
    sub_flags(c, c.ecx, 4, 32);
    c.edx = c.ecx;
    if (c.ecx as i32) < 4 {
        let esi = c.esi;
        push(c, m, esi)?;
        c.esi = m.u32(PLAYERS_GLOBALS)?;
        c.ecx = c.esi.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0xc);
        loop {
            let player = m.u32(c.ecx)?;
            sub_flags(c, player, NONE, 32);
            if player != NONE {
                c.eax = c.edx;
                break;
            }
            c.edx = c.edx.wrapping_add(1);
            c.ecx = c.ecx.wrapping_add(4);
            sub_flags(c, c.edx, 4, 32);
            if (c.edx as i32) >= 4 {
                break;
            }
        }
        c.esi = pop(c, m)?;
    }
    m.ret(c, 0)
}

/// `0x14de50(ecx = absolute index) -> eax`: its datum, salt above index.
fn player_from_absolute_index(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    c.eax = NONE;
    sub_flags(c, c.ecx, NONE, 32);
    if c.ecx != NONE {
        let data = m.u32(PLAYER_DATA)?;
        let size = m.u32(data.wrapping_add(0x24))?;
        let rows = m.u32(data.wrapping_add(0x44))?;
        c.edx = size.wrapping_mul(c.ecx);
        c.eax = u32::from(m.u16(c.edx.wrapping_add(rows))?) << 16 | c.ecx;
        logic_flags(c, c.eax);
    }
    m.ret(c, 0)
}

/// `0x14f040(eax = player, ebx = out model, out variant)`: the player's
/// character from the globals.
fn character_info(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let data = m.u32(PLAYER_DATA)?;
    let rows = m.u32(data.wrapping_add(0x44))?;
    let player = ((c.eax & 0xffff) * PLAYER_SIZE).wrapping_add(rows);
    let ebp = c.ebp;
    push(c, m, ebp)?;
    c.ebp = m.u32(c.esp.wrapping_add(8))?;
    let character = m.u8(player.wrapping_add(0x88))? as i8;
    let esi = c.esi;
    push(c, m, esi)?;
    c.esi = m.u32(GLOBALS)?;
    let edi = c.edi;
    push(c, m, edi)?;
    (c.edx, c.edi) = (NONE, NONE);
    c.eax = 0;
    if character >= 0 {
        let last = m.u32(c.esi.wrapping_add(0x138))?.wrapping_sub(1) as i32;
        c.eax = i32::from(character).min(last) as u32;
    }
    c.ecx = m.u32(GAME_OPTIONS)?;
    let multiplayer = m.u32(c.ecx.wrapping_add(8))? == 2;
    let mapped = match c.eax {
        0 if multiplayer => {
            c.eax = 2;
            true
        }
        1 if multiplayer => {
            c.eax = 3;
            true
        }
        index => index as i32 >= 0,
    };
    if mapped && (c.eax as i32) < m.u32(c.esi.wrapping_add(0x138))? as i32 {
        c.ecx = m.u32(c.esi.wrapping_add(0x13c))?;
        c.eax = c.eax.wrapping_mul(0xbc);
        let row = c.eax.wrapping_add(c.ecx);
        c.edx = m.u32(row.wrapping_add(0xb4))?;
        c.edi = m.u32(row.wrapping_add(0xb8))?;
        c.eax = row;
    }
    if c.ebx != 0 {
        m.set_u32(c.ebx, c.edx)?;
    }
    logic_flags(c, c.ebp);
    if c.ebp != 0 {
        m.set_u32(c.ebp, c.edi)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

/// `0x152450(eax = out)`: the options and up to 16 players that persist.
fn build_persistent_options(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let out = c.eax;
    let ecx = c.ecx;
    push(c, m, ecx)?;
    c.edx = m.u32(PLAYERS_GLOBALS)?;
    c.ecx = m.u32(c.edx.wrapping_add(0x2c))?;
    let ebx = c.ebx;
    push(c, m, ebx)?;
    m.set_u32(out.wrapping_add(0x268), c.ecx)?;
    for saved in [c.ebp, c.esi, c.edi] {
        push(c, m, saved)?;
    }
    (c.esi, c.edi) = (c.edx.wrapping_add(0x30), out.wrapping_add(0x26c));
    copy(c, m, 0x18)?;
    let byte = m.u8(c.edx.wrapping_add(0x90))?;
    m.set_u8(out.wrapping_add(0x2cc), byte)?;
    c.edx = c.edx.wrapping_add(0x91);
    c.esi = m.u32(c.edx)?;
    let tail = out.wrapping_add(0x2cd);
    m.set_u32(tail, c.esi)?;
    let word = m.u16(c.edx.wrapping_add(4))?;
    c.esi = out.wrapping_add(0x2d4);
    m.set_u16(tail.wrapping_add(4), word)?;
    (c.eax, c.edi) = (0, c.esi);
    let count = c.esp.wrapping_add(0x10);
    m.set_u32(count, 0)?;
    fill(c, m, 0x390)?;
    c.ebp = NONE;
    c.ebx = c.esi;
    loop {
        c.edx = c.ebp.wrapping_add(1);
        logic_flags(c, c.edx);
        if (c.edx as i32) < 0 {
            break;
        }
        c.eax = m.u32(PLAYER_DATA)?;
        c.esi = m.u32(c.eax.wrapping_add(0x38))?;
        sub_flags(c, c.edx, c.esi, 32);
        if c.edx as i32 >= c.esi as i32 {
            break;
        }
        c.eax = m.u32(c.eax.wrapping_add(0x48))?;
        let found = loop {
            c.ecx = ((c.edx as i32) >> 5) as u32;
            c.edi = 1 << (c.edx & 0x1f);
            let live = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)))? & c.edi;
            logic_flags(c, live);
            if live != 0 {
                break true;
            }
            c.edx = c.edx.wrapping_add(1);
            sub_flags(c, c.edx, c.esi, 32);
            if c.edx as i32 >= c.esi as i32 {
                break false;
            }
        };
        if !found {
            break;
        }
        sub_flags(c, c.edx, NONE, 32);
        if c.edx == NONE {
            break;
        }
        c.ecx = m.u32(PLAYER_DATA)?;
        let size = m.u32(c.ecx.wrapping_add(0x24))?;
        c.esi = m.u32(c.ecx.wrapping_add(0x44))?;
        let offset = size.wrapping_mul(c.edx);
        add_flags(c, offset, c.esi);
        c.eax = offset.wrapping_add(c.esi);
        c.ebp = c.edx;
        if c.eax == 0 {
            break;
        }
        let used = m.u32(count)?;
        sub_flags(c, used, 0x10, 32);
        if used >= 0x10 {
            break;
        }
        let player = c.eax;
        let from = |offset: u32| player.wrapping_add(offset);
        let record = c.ebx;
        let to = |offset: u32| record.wrapping_add(offset);
        m.set_u8(record, 1)?;
        let flag = (m.u8(from(2))? >> 1) & 1;
        m.set_u32(count, used + 1)?;
        c.ebx = c.ebx.wrapping_add(0xe4);
        m.set_u8(to(1), flag)?;
        for offset in [0, 4, 8] {
            let value = m.u32(from(4 + offset))?;
            m.set_u32(to(0xe + offset), value)?;
        }
        let value = m.u32(from(0x14))?;
        m.set_u32(to(8), value)?;
        let value = m.u16(from(0x18))?;
        m.set_u16(to(0xc), value)?;
        let value = m.u16(from(0x1c))?;
        m.set_u16(to(2), value)?;
        c.edx = m.u32(from(0x20))?;
        m.set_u32(to(4), c.edx)?;
        (c.edi, c.esi) = (to(0x1c), from(0x44));
        copy(c, m, 0x24)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    // The count of players written.
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x153750(edx = appearance) -> al`: colours and emblem in range.
fn appearance_valid(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let at = |offset: u32| c.edx.wrapping_add(offset);
    let mut valid = true;
    for offset in 0..4 {
        let colour = m.u8(at(offset))? as i8;
        valid = (-1..0x12).contains(&colour);
        if !valid {
            break;
        }
    }
    valid = valid
        && (-1..4).contains(&(m.u8(at(4))? as i8))
        && m.u8(at(5))? < 0x40
        && m.u8(at(6))? < 0x20
        && m.u8(at(7))? & 0xf0 == 0;
    c.ecx = 4;
    set_al(c, u8::from(valid));
    logic_flags(c, 0);
    m.ret(c, 0)
}

/// `0x1537f0(edx = configuration)`: the default player profile.
fn initialize_configuration(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let config = c.edx;
    let at = |offset: u32| config.wrapping_add(offset);
    c.eax = 0;
    let edi = c.edi;
    push(c, m, edi)?;
    c.edi = config;
    fill(c, m, 0x24)?;
    for offset in [0x40, 0x44, 0x48, 0x4c, 0x70, 0x74, 0x78] {
        m.set_u32(at(offset), 0)?;
    }
    c.eax = NONE;
    c.ecx = at(0x70) & !0xff;
    logic_flags(c, 0);
    m.set_u8(at(0x7c), 0)?;
    m.set_u8(at(0x7e), 0xff)?;
    m.set_u8(at(0x7f), 0xff)?;
    m.set_u32(at(0x84), NONE)?;
    m.set_u32(at(0x8c), NONE)?;
    m.set_u16(at(0x88), 0xffff)?;
    m.set_u16(at(0x8a), 0xffff)?;
    m.set_u8(at(0x7d), 0)?;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}

/// `0x153850(eax = byte pointer) -> eax`: whether it is in `-1..4`.
fn in_range(c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let value = m.u8(c.eax)?;
    if (-1..4).contains(&(value as i8)) {
        sub_flags(c, u32::from(value), 4, 8);
        c.eax = 1;
    } else {
        c.eax = 0;
        logic_flags(c, 0);
    }
    m.ret(c, 0)
}

#[cfg(test)]
mod tests;
