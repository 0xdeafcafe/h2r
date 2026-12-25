//! Havok's Windows clock. Calibration retains the guest's counter and
//! frequency calls, signed deltas and x87 rounding.

use crate::callback_abi::{READ_TSC, Site, X87_EXCEPTION, logic_flags, site};
use crate::shape_math::{M, R, Step, Trap};
use x87::abi::{self as fp, ARITH_POP, arith_op as arith, src_kind, status, unary_op as unary};

const MEMORY: u32 = 0x48_0118;
const CLOCK_VTABLE: u32 = 0x41_2248;
const CALIBRATION_CAP: u32 = 0x41_2258;
const TICKS_PER_SECOND: u32 = 0x48_01d8;
const SINGLETON_HEAD: u32 = 0x48_0174;
const CLOCK_REGISTRATION: u32 = 0x46_1e7c;
const QUERY_COUNTER: u32 = 0x33_1d2b;
const QUERY_FREQUENCY: u32 = 0x33_1d3c;
const FTOL: u32 = 0x32_2b0c;

pub(crate) const CALLEES: [(u32, u32); 3] = [(FTOL, 0), (QUERY_COUNTER, 4), (QUERY_FREQUENCY, 4)];
pub(crate) const REFERENCES: [u32; 0] = [];

macro_rules! body {
    ($handler:path) => {
        |pc, cpu, mem| crate::shape_math::run($handler, pc, cpu, mem)
    };
}

pub(crate) static SITES: [Site; 4] = [
    site(
        0x2d_a0d0,
        29,
        0x777e_01e5_2f25_a874,
        body!(tick_counter),
        &[],
    ),
    site(
        0x2d_a0f0,
        372,
        0x1429_2609_78c9_95c1,
        body!(ticks_per_second),
        &[
            0x2d_a12d, 0x2d_a13d, 0x2d_a16d, 0x2d_a17b, 0x2d_a185, 0x2d_a251,
        ],
    ),
    site(
        0x2d_a2a0,
        34,
        0xc10d_ad0b_766d_6680,
        body!(create_clock),
        &[0x2d_a2af],
    ),
    site(
        0x37_8ba0,
        21,
        0x69fe_7ef0_6a19_0b4c,
        body!(register_clock),
        &[],
    ),
];

#[cfg(test)]
mod tests;

fn tick_counter(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_a0d0 {
        m.c.esp = m.sub(m.c.esp, 8);
        m.push(0x2d_a0d3, m.c.ebx)?;
        m.push(0x2d_a0d4, m.c.ebx)?;
        m.c.ebx = m.pop(0x2d_a0d5)?;
        m.c.eip = 0x2d_a0d6;
        return Err(Trap::Signal(READ_TSC));
    }

    m.w32(pc, m.sp(4), m.c.eax)?;
    m.w32(0x2d_a0dc, m.sp(8), m.c.edx)?;
    m.c.eax = m.stack(0x2d_a0e0, 4)?;
    m.c.edx = m.stack(0x2d_a0e4, 8)?;
    m.c.ebx = m.pop(0x2d_a0e8)?;
    m.c.esp = m.add(m.c.esp, 8);
    m.ret(0x2d_a0ec, 0)
}

fn create_clock(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_a2a0 {
        m.c.ecx = m.r32(pc, MEMORY)?;
        m.c.eax = m.r32(0x2d_a2a6, m.c.ecx)?;
        m.push(0x2d_a2a8, 0x13)?;
        m.push(0x2d_a2aa, 8)?;
        return m.call_slot(0x2d_a2ac, m.c.eax, 0x10, 0x2d_a2af);
    }

    m.w16(pc, m.c.eax.wrapping_add(4), 8)?;
    m.w16(0x2d_a2b5, m.c.eax.wrapping_add(6), 1)?;
    m.w32(0x2d_a2bb, m.c.eax, CLOCK_VTABLE)?;
    m.ret(0x2d_a2c1, 0)
}

fn register_clock(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.r32(pc, SINGLETON_HEAD)?;
    m.w32(0x37_8ba5, CLOCK_REGISTRATION + 4, m.c.eax)?;
    m.w32(0x37_8baa, SINGLETON_HEAD, CLOCK_REGISTRATION)?;
    m.ret(0x37_8bb4, 0)
}

fn ticks_per_second(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_a0f0 => start_calibration(m),
        0x2d_a12d => {
            m.c.ebp = m.c.eax;
            m.c.eax = m.sp(0x38);
            m.push(0x2d_a133, m.c.eax)?;
            m.w32(0x2d_a134, m.sp(0x58), m.c.edx)?;
            m.call(0x2d_a138, QUERY_COUNTER, 0x2d_a13d)
        }
        0x2d_a13d => spin_then_read(m),
        0x2d_a16d => {
            m.c.ecx = m.sp(0x30);
            m.push(0x2d_a171, m.c.ecx)?;
            m.c.esi = m.c.eax;
            m.c.edi = m.c.edx;
            m.call(0x2d_a176, QUERY_COUNTER, 0x2d_a17b)
        }
        0x2d_a17b => {
            m.push(pc, TICKS_PER_SECOND)?;
            m.call(0x2d_a180, QUERY_FREQUENCY, 0x2d_a185)
        }
        0x2d_a185 => finish_sample(m),
        0x2d_a251 => {
            m.w32(pc, TICKS_PER_SECOND, m.c.eax)?;
            m.w32(0x2d_a256, TICKS_PER_SECOND + 4, m.c.edx)?;
            calibration_return(m)
        }
        _ => unreachable!("clock calibration dispatch at {pc:#x}"),
    }
}

fn start_calibration(m: &mut M) -> Step {
    m.push(0x2d_a0f0, m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.c.esp = m.and(m.c.esp, !7);
    m.c.esp = m.sub(m.c.esp, 0x48);
    m.c.eax = m.r32(0x2d_a0f9, TICKS_PER_SECOND)?;
    m.c.edx = m.r32(0x2d_a0fe, TICKS_PER_SECOND + 4)?;
    m.push(0x2d_a104, m.c.ebx)?;
    m.push(0x2d_a105, m.c.ebp)?;
    m.c.ebx = m.c.ecx;
    m.c.ecx = m.or(m.c.eax, m.c.edx);
    m.push(0x2d_a10c, m.c.esi)?;
    m.push(0x2d_a10d, m.c.edi)?;
    if !m.zero_flag() {
        return calibration_return(m);
    }

    let cap = m.fpu_read64(0x2d_a114, CALIBRATION_CAP)?;
    let code = fp::ld_f64(&mut m.c.x87, cap);
    m.mark(0x2d_a114, 0x505, Some(CALIBRATION_CAP), code)?;
    m.w32(0x2d_a11a, m.sp(0x14), 10)?;
    m.fstp64(0x2d_a122, m.sp(0x18))?;
    read_first_tick(m)
}

fn read_first_tick(m: &mut M) -> Step {
    m.c.edx = m.r32(0x2d_a126, m.c.ebx)?;
    m.c.ecx = m.c.ebx;
    m.call_slot(0x2d_a12a, m.c.edx, 4, 0x2d_a12d)
}

fn spin_then_read(m: &mut M) -> Step {
    m.w32(0x2d_a13d, m.sp(0x10), 1)?;
    m.c.eax = 5_000;
    // The guest times this workload. Keep its writes and leave the same
    // scratch registers and flags for the second virtual clock call.
    for _ in 0..5_000 {
        m.c.ecx = m.stack(0x2d_a150, 0x10)?;
        m.c.edx = m.stack(0x2d_a154, 0x10)?;
        m.c.ecx = m.imul(m.c.ecx, m.c.edx);
        let addend = m.stack(0x2d_a15b, 0x10)?;
        m.c.ecx = m.add(m.c.ecx, addend);
        m.c.eax = m.dec(m.c.eax);
        m.w32(0x2d_a160, m.sp(0x10), m.c.ecx)?;
    }
    m.c.eax = m.r32(0x2d_a166, m.c.ebx)?;
    m.c.ecx = m.c.ebx;
    m.call_slot(0x2d_a16a, m.c.eax, 4, 0x2d_a16d)
}

fn finish_sample(m: &mut M) -> Step {
    m.c.ecx = m.stack(0x2d_a185, 0x30)?;
    m.c.esi = m.sub(m.c.esi, m.c.ebp);
    let first_tick_hi = m.stack(0x2d_a18b, 0x54)?;
    let last_tick_hi = m.c.edi;
    m.c.edi = subtract_with_borrow(m, last_tick_hi, first_tick_hi);
    m.c.ebp = m.stack(0x2d_a18f, 0x38)?;
    m.c.eax = m.and(m.c.edi, 0x8000_0000);
    m.c.edi = m.and(m.c.edi, 0x7fff_ffff);
    m.w32(0x2d_a1a0, m.sp(0x2c), m.c.eax)?;
    m.c.eax = m.stack(0x2d_a1a4, 0x34)?;
    m.c.edx = 0;
    m.test(0);
    m.c.ecx = m.sub(m.c.ecx, m.c.ebp);
    m.w32(0x2d_a1ac, m.sp(0x24), m.c.edi)?;
    let first_counter_hi = m.stack(0x2d_a1b0, 0x3c)?;
    let last_counter_hi = m.c.eax;
    m.c.eax = subtract_with_borrow(m, last_counter_hi, first_counter_hi);

    // Reconstruct each unsigned 64-bit delta in x87: load the low 63 bits
    // and subtract the sign bit loaded alone as a signed qword.
    m.w32(0x2d_a1b4, m.sp(0x20), m.c.esi)?;
    m.fild64(0x2d_a1b8, m.sp(0x20))?;
    m.w32(0x2d_a1bc, m.sp(0x28), m.c.edx)?;
    m.fild64(0x2d_a1c0, m.sp(0x28))?;
    m.w32(0x2d_a1c4, m.sp(0x40), m.c.ecx)?;
    m.c.ecx = m.c.eax;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.funary(0x2d_a1cf, 0x1e0, unary::CHS)?;
    m.c.ecx = m.and(m.c.ecx, 0x8000_0000);
    m.freg(0x2d_a1d7, 0x6c1, arith::ADD | ARITH_POP, 1, 0)?;

    m.w32(0x2d_a1d9, m.sp(0x44), m.c.eax)?;
    m.fild64(0x2d_a1dd, m.sp(0x40))?;
    m.w32(0x2d_a1e1, m.sp(0x4c), m.c.ecx)?;
    m.w32(0x2d_a1e5, m.sp(0x48), m.c.edx)?;
    m.fild64(0x2d_a1e9, m.sp(0x48))?;
    m.funary(0x2d_a1ed, 0x1e0, unary::CHS)?;
    m.freg(0x2d_a1ef, 0x6c1, arith::ADD | ARITH_POP, 1, 0)?;
    m.freg(0x2d_a1f1, 0x6f9, arith::DIV | ARITH_POP, 1, 0)?;

    // Keep the smallest ratio from the ten samples, bounded initially by
    // the retail cap. An unordered comparison keeps the prior sample.
    let best_at = m.sp(0x18);
    let best = m.fpu_read64(0x2d_a1f3, best_at)?;
    let code = fp::cmp(&mut m.c.x87, 0, src_kind::F64, best, 0, false);
    m.mark(0x2d_a1f3, 0x454, Some(best_at), code)?;
    m.fnstsw();
    m.test_ah(5);
    if m.parity() {
        m.fdrop(0x2d_a204)?;
    } else {
        m.fstp64(0x2d_a1fe, best_at)?;
    }
    let left = m.stack(0x2d_a206, 0x14)?;
    let left = m.dec(left);
    m.w32(0x2d_a206, m.sp(0x14), left)?;
    if left != 0 {
        read_first_tick(m)
    } else {
        scale_frequency(m)
    }
}

fn scale_frequency(m: &mut M) -> Step {
    m.c.eax = m.r32(0x2d_a210, TICKS_PER_SECOND + 4)?;
    m.c.edx = m.r32(0x2d_a215, TICKS_PER_SECOND)?;
    m.c.ecx = m.c.eax;
    m.w32(0x2d_a21d, m.sp(0x48), m.c.edx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.w32(0x2d_a226, m.sp(0x4c), m.c.eax)?;
    m.fild64(0x2d_a22a, m.sp(0x48))?;
    m.c.ecx = m.and(m.c.ecx, 0x8000_0000);
    m.w32(0x2d_a234, m.sp(0x4c), m.c.ecx)?;
    m.w32(0x2d_a238, m.sp(0x48), 0)?;
    m.fild64(0x2d_a240, m.sp(0x48))?;
    m.funary(0x2d_a244, 0x1e0, unary::CHS)?;
    m.freg(0x2d_a246, 0x6c1, arith::ADD | ARITH_POP, 1, 0)?;
    let at = m.sp(0x18);
    let ratio = m.fpu_read64(0x2d_a248, at)?;
    let code = fp::arith(&mut m.c.x87, arith::MUL, 0, src_kind::F64, ratio);
    m.mark(0x2d_a248, 0x44c, Some(at), code)?;
    m.call(0x2d_a24c, FTOL, 0x2d_a251)
}

fn calibration_return(m: &mut M) -> Step {
    m.c.edi = m.pop(0x2d_a25c)?;
    m.c.esi = m.pop(0x2d_a25d)?;
    m.c.ebp = m.pop(0x2d_a25e)?;
    m.c.ebx = m.pop(0x2d_a25f)?;
    m.leave(0x2d_a260, 0)
}

fn subtract_with_borrow(m: &mut M, lhs: u32, rhs: u32) -> u32 {
    let borrow = m.c.eflags & 1;
    let (difference, first) = lhs.overflowing_sub(rhs);
    let (difference, second) = difference.overflowing_sub(borrow);
    let overflow = ((lhs ^ rhs) & (lhs ^ difference)) >> 31;
    logic_flags(m.c, difference);
    m.c.eflags |= u32::from(first || second) | ((lhs ^ rhs ^ difference) & 0x10) | (overflow << 11);
    m.c.eflags_defined |= 0x10;
    difference
}

impl M<'_> {
    fn fpu_read64(&mut self, pc: u32, at: u32) -> R<u64> {
        self.c.eip = pc;
        if fp::wait(&self.c.x87) == status::MF {
            return Err(Trap::Signal(X87_EXCEPTION));
        }
        Ok(u64::from_le_bytes(self.g.read(at)?))
    }

    fn fild64(&mut self, pc: u32, at: u32) -> R {
        let bits = self.fpu_read64(pc, at)?;
        let code = fp::ld_int(&mut self.c.x87, bits as i64);
        self.mark(pc, 0x76c, Some(at), code)
    }

    fn fstp64(&mut self, pc: u32, at: u32) -> R {
        let (code, store) = fp::st_f64(&self.c.x87, 0);
        match code {
            status::OK => {
                self.c.eip = pc;
                self.g.write(at, store.value.to_le_bytes())?;
                fp::store_commit(&mut self.c.x87, store.status, true);
            }
            status::SUPPRESS => fp::store_commit(&mut self.c.x87, store.status, false),
            _ => {}
        }
        self.mark(pc, 0x55c, Some(at), code)
    }
}
