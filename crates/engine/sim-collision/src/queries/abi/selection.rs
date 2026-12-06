//! The weapon selection leaves `0x0016896f` and `0x0016898b` and the slot
//! update `0x00168896`, which sit in the collision unit's address range
//! and are called from the first-person and unit updates. Each body
//! replays retail register for register, with its guest calls as call
//! transfers resumed at the retail site after each
//! (`guest_layout::points::WEAPON_SELECTION_MAP`,
//! `WEAPON_SELECTION_INDEX`, `WEAPON_SLOT_UPDATE`).
use super::regs;
use crate::glue::{Memory, add_flags, call, logic_flags, pop, push, ret, sub_flags};
use runtime::{CpuAbi, GuestFault, TransferAbi};

/// The engine globals pointer; `+8` is the game mode.
const ENGINE: u32 = 0x004e_6948;

/// `0x0016896f`: the selection the block keeps (mode 2 maps 0 to 2 and 1
/// to 3). The original's `push 2; pop eax` and `push 3; pop eax` store
/// below ESP.
pub mod map {
    use super::*;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result<TransferAbi, GuestFault> {
        assert_eq!(pc, guest_layout::points::WEAPON_SELECTION_MAP.base, "weapon selection map: entered at {pc:#x}");
        c.ecx = g.u32(ENGINE)?;
        let mode = g.u32(c.ecx.wrapping_add(8))?;
        sub_flags(c, mode, 2, 32);
        if mode == 2 {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                g.set_u32(c.esp.wrapping_sub(4), 2)?;
                c.eax = 2;
            }
            sub_flags(c, c.eax, 1, 32);
            if c.eax == 1 {
                g.set_u32(c.esp.wrapping_sub(4), 3)?;
                c.eax = 3;
            }
        }
        ret(g, c, 0)
    }
}

/// `0x0016898b`: the inverse of [`map`].
pub mod index {
    use super::*;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result<TransferAbi, GuestFault> {
        assert_eq!(pc, guest_layout::points::WEAPON_SELECTION_INDEX.base, "weapon selection index: entered at {pc:#x}");
        c.ecx = g.u32(ENGINE)?;
        let mode = g.u32(c.ecx.wrapping_add(8))?;
        sub_flags(c, mode, 2, 32);
        if mode == 2 {
            sub_flags(c, c.eax, 2, 32);
            if c.eax == 2 {
                // xor eax, eax
                c.eax = 0;
                logic_flags(c, 0);
            }
            sub_flags(c, c.eax, 3, 32);
            if c.eax == 3 {
                // xor eax, eax; inc eax: CF stays the xor's clear.
                c.eax = 0;
                logic_flags(c, 0);
                add_flags(c, 0, 1);
                c.eax = 1;
            }
        }
        ret(g, c, 0)
    }
}

/// `0x00168896`: refresh one weapon slot of a user's block (`ebx` the
/// slot kind; stack: block, flag, slot).
pub mod slot {
    use super::*;

    const ENTRY: u32 = 0x0016_8896;
    /// The status of the kind: `ecx = ebx`.
    const STATUS: u32 = 0x0016_65c2;
    /// The per-slot refresh, once or twice.
    const REFRESH: u32 = 0x0016_7e86;
    /// The slot's channel start; stack: block, slot, flag.
    const START: u32 = 0x0016_6992;
    /// The slot's channel clear; stack: flag, status.
    const CLEAR: u32 = 0x0010_5c20;
    /// The blocks base: `+ 0x20cc * block`.
    const BLOCKS: u32 = 0x004e_9bc8;
    /// Added to the slot's timer when the kind is 1.
    const TIMER_STEP: u32 = 0x0045_dc1c;

    pub const SITES: &[u32] = &[AFTER_STATUS, AFTER_REFRESH, AFTER_START, AFTER_CLEAR];
    const AFTER_STATUS: u32 = 0x0016_88a1;
    const AFTER_REFRESH: u32 = 0x0016_88f0;
    const AFTER_START: u32 = 0x0016_895a;
    const AFTER_CLEAR: u32 = 0x0016_896b;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result<TransferAbi, GuestFault> {
        match pc {
            ENTRY => entry(c, g),
            AFTER_STATUS => after_status(c, g),
            AFTER_REFRESH => after_refresh(c, g),
            AFTER_START | AFTER_CLEAR => leave_ret(c, g),
            _ => unimplemented!("collision: weapon slot update: entered at {pc:#x}"),
        }
    }

    fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
        push(c, g, c.ebp)?;
        c.ebp = c.esp;
        push(c, g, c.ecx)?;
        c.ecx = c.ebx;
        call(c, g, STATUS, AFTER_STATUS)
    }

    /// `0x1688a1`: the status is in EAX.
    fn after_status(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
        let block = g.u32(c.ebp.wrapping_add(8))?;
        sub_flags(c, block, u32::MAX, 32);
        g.set_u32(c.ebp.wrapping_sub(4), c.eax)?;
        if block == u32::MAX {
            // 0x16895c
            let flag = g.u32(c.ebp.wrapping_add(0xc))?;
            sub_flags(c, flag, u32::MAX, 32);
            if flag == u32::MAX {
                return leave_ret(c, g);
            }
            push(c, g, c.eax)?;
            push(c, g, flag)?;
            return call(c, g, CLEAR, AFTER_CLEAR);
        }
        c.eax = block;
        c.ecx = g.u32(c.ebp.wrapping_add(0x10))?;
        c.eax = c.eax.wrapping_mul(0x20cc);
        c.eax = c.eax.wrapping_add(g.u32(BLOCKS)?);
        c.ecx = c.ecx.wrapping_mul(0x1010);
        sub_flags(c, c.ebx, 1, 32);
        push(c, g, c.esi)?;
        c.esi = c.ecx.wrapping_add(c.eax).wrapping_add(0xc);
        let kind = c.ebx as i32;
        if kind == 1 {
            return timer(c, g);
        }
        // jle 0x13 skips; jle 0x15 refreshes; jle 0x17 skips; jg 0x19 skips.
        if kind <= 0x13 || (kind > 0x15 && (kind <= 0x17 || kind > 0x19)) {
            return state(c, g);
        }
        push(c, g, c.edi)?;
        c.edi = 0;
        logic_flags(c, 0);
        refresh_call(c, g)
    }

    /// `0x1688e7`: one refresh call for the index in EDI.
    fn refresh_call(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
        push(c, g, c.edi)?;
        let block = g.u32(c.ebp.wrapping_add(8))?;
        push(c, g, block)?;
        call(c, g, REFRESH, AFTER_REFRESH)
    }

    /// `0x1688f0`: `inc edi; cmp edi, 2; jl`.
    fn after_refresh(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
        c.edi = c.edi.wrapping_add(1);
        sub_flags(c, c.edi, 2, 32);
        if (c.edi as i32) < 2 {
            return refresh_call(c, g);
        }
        c.edi = pop(c, g)?;
        state(c, g)
    }

    /// `0x1688f9`: kind 1 adds the step to the slot's timer.
    fn timer(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
        c.eax = c.esi.wrapping_add(0xe8);
        let mut fp = regs::begin(c, "weapon slot update");
        let now = g.u32(c.eax)?;
        regs::load(c, 0, now);
        let sum = fp.add(now, g.u32(TIMER_STEP)?);
        regs::set_lo(c, 0, sum);
        regs::end(c, &fp, "weapon slot update");
        g.set_u16(c.esi.wrapping_add(0xf2), 4)?;
        g.set_u32(c.eax, sum)?;
        state(c, g)
    }

    /// `0x168918`: whether the slot's state names the status, then the
    /// start call.
    fn state(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
        let flag_at = c.ebp.wrapping_add(0xc);
        let held = g.u32(c.esi.wrapping_add(0x1008))?;
        sub_flags(c, held, u32::MAX, 32);
        if held == u32::MAX {
            g.set_u8(flag_at, 0)?;
        } else {
            c.eax = g.u16(c.esi.wrapping_add(0x100c))? as i16 as i32 as u32;
            let status = g.u32(c.ebp.wrapping_sub(4))?;
            sub_flags(c, c.eax, status, 32);
            g.set_u8(flag_at, 1)?;
            if c.eax == status {
                g.set_u8(flag_at, 0)?;
            }
        }
        // 0x168935
        sub_flags(c, c.ebx, 0xa, 32);
        c.esi = pop(c, g)?;
        if (c.ebx as i32) >= 0xa {
            sub_flags(c, c.ebx, 0xc, 32);
            if (c.ebx as i32) <= 0xc {
                g.set_u8(flag_at, 0)?;
            }
        }
        // 0x168944
        c.eax = g.u32(c.ebp.wrapping_sub(4))?;
        sub_flags(c, c.eax, u32::MAX, 32);
        if c.eax == u32::MAX {
            return leave_ret(c, g);
        }
        let flag = g.u32(flag_at)?;
        push(c, g, flag)?;
        let slot = g.u32(c.ebp.wrapping_add(0x10))?;
        push(c, g, slot)?;
        let block = g.u32(c.ebp.wrapping_add(8))?;
        push(c, g, block)?;
        call(c, g, START, AFTER_START)
    }

    /// `0x16896b`: `leave; ret 0Ch`.
    fn leave_ret(c: &mut CpuAbi, g: &mut impl Memory) -> Result<TransferAbi, GuestFault> {
        c.esp = c.ebp;
        c.ebp = pop(c, g)?;
        ret(g, c, 0xc)
    }
}
