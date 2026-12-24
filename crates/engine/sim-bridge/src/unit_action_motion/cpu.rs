//! The instructions these ports are written in: one method for each effect
//! retail uses. Memory is read before a register or flag changes, a
//! read-modify-write commits its flags after the store, and an exception
//! leaves its destination alone, so a fault stops with retail's state.

use runtime::events::{GuestException, StopReason};
use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Event, ExecCtx, Guest, GuestFault, TransferAbi};
use sim_collision_bridge::glue::{add_flags, logic_flags, pop, push, sub_flags};
use x87::abi::{self as fp, arith_op, src_kind, status, unary_op};

pub(super) type Fault<T = ()> = Result<T, GuestFault>;
pub(super) type Exit = Fault<TransferAbi>;
pub(super) type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

pub(super) const OBJECTS: u32 = 0x004e_0300;
pub(super) const TAGS: u32 = 0x004e_3b44;
pub(super) const GAME_TIME: u32 = 0x0051_0c54;
pub(super) const NONE: u32 = u32::MAX;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const DF: u32 = 1 << 10;
const OF: u32 = 1 << 11;

/// `[base+index*scale+offset]`.
pub(super) fn ix(base: u32, index: u32, scale: u32, offset: u32) -> u32 {
    base.wrapping_add(index.wrapping_mul(scale))
        .wrapping_add(offset)
}

pub(super) fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

pub(super) fn sx8(v: u32) -> u32 {
    v as u8 as i8 as u32
}

pub(super) fn sx16(v: u32) -> u32 {
    v as u16 as i16 as u32
}

pub(super) fn low8(old: u32, v: u32) -> u32 {
    old & !0xff | v & 0xff
}

pub(super) fn low16(old: u32, v: u32) -> u32 {
    old & !0xffff | v & 0xffff
}

// What an instruction raises other than a memory fault travels as a
// zero-length fetch at it, which no memory access makes, until `finish`
// reports it.

/// `#XM`: an unmasked SSE exception.
pub(super) const SIMD: FaultReason = FaultReason::InvalidOperation;
/// `#MF`: a waiting x87 instruction with an unmasked exception pending.
pub(super) const PENDING: FaultReason = FaultReason::UnsupportedDevice;
/// An unmasked x87 overflow, underflow or precision case, not modelled.
pub(super) const UNMODELLED: FaultReason = FaultReason::InvalidBuffer;

pub(super) fn raise(pc: u32, reason: FaultReason) -> GuestFault {
    GuestFault {
        addr: pc,
        len: 0,
        access: Access::Execute,
        reason,
    }
}

/// Turns what an instruction raised into the guest's exception or stop, with
/// `eip` at it. Memory faults pass through. Call with no memory guard held.
pub(super) fn finish(c: &mut CpuAbi, ctx: &mut ExecCtx, step: Exit) -> Exit {
    let Err(fault) = &step else {
        return step;
    };
    if fault.len != 0 || fault.access != Access::Execute {
        return step;
    }
    let (pc, reason) = (fault.addr, fault.reason);
    let exception = match reason {
        SIMD => GuestException::SimdException,
        PENDING => GuestException::FpError {
            status: c.x87.status,
        },
        UNMODELLED => {
            c.eip = pc;
            return Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })));
        }
        _ => return step,
    };
    c.eip = pc;
    Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
        pc,
        saved_eip: pc,
        exception,
        backtrace: ctx.backtrace(pc),
    })))
}

/// The registers and memory a port runs on.
pub(super) struct Op<'a> {
    pub c: &'a mut CpuAbi,
    pub m: &'a mut Guest,
}

impl Op<'_> {
    pub fn r8(&self, a: u32) -> Fault<u32> {
        self.m.u8(a).map(u32::from)
    }

    pub fn r16(&self, a: u32) -> Fault<u32> {
        Ok(u32::from(u16::from_le_bytes(self.m.read(a)?)))
    }

    pub fn r32(&self, a: u32) -> Fault<u32> {
        self.m.u32(a)
    }

    pub fn w8(&mut self, a: u32, v: u32) -> Fault {
        self.m.set_u8(a, v as u8)
    }

    pub fn w16(&mut self, a: u32, v: u32) -> Fault {
        self.m.write(a, (v as u16).to_le_bytes())
    }

    pub fn w32(&mut self, a: u32, v: u32) -> Fault {
        self.m.set_u32(a, v)
    }

    /// The address `offset` bytes above `esp`.
    pub fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
    }

    pub fn push(&mut self, v: u32) -> Fault {
        push(self.c, self.m, v)
    }

    pub fn pushes(&mut self, words: &[u32]) -> Fault {
        words.iter().try_for_each(|&v| self.push(v))
    }

    pub fn pop(&mut self) -> Fault<u32> {
        pop(self.c, self.m)
    }

    pub fn call(&mut self, target: u32, resume: u32) -> Exit {
        self.m.call(self.c, target, resume)
    }

    pub fn ret(&mut self, cleanup: u32) -> Exit {
        self.m.ret(self.c, cleanup)
    }

    /// `and`, `or`, `xor` and `test` at 32 bits.
    pub fn logic(&mut self, v: u32) -> u32 {
        logic_flags(self.c, v);
        v
    }

    fn put_flags(&mut self, value: u32, written: u32, undefined: u32) {
        self.c.eflags = (self.c.eflags & !(written | undefined)) | (value & written);
        self.c.eflags_defined = (self.c.eflags_defined | written) & !undefined;
    }

    fn szp(v: u32, bits: u32) -> u32 {
        (u32::from(v >> (bits - 1) & 1 != 0) * SF)
            | (u32::from(v == 0) * ZF)
            | (u32::from((v as u8).count_ones() % 2 == 0) * PF)
    }

    /// The same at `bits`.
    pub fn test(&mut self, v: u32, bits: u32) -> u32 {
        let v = v & (NONE >> (32 - bits));
        self.put_flags(Self::szp(v, bits), CF | PF | ZF | SF | OF, AF);
        v
    }

    pub fn cmp(&mut self, a: u32, b: u32, bits: u32) {
        sub_flags(self.c, a, b, bits);
    }

    pub fn add(&mut self, a: u32, b: u32) -> u32 {
        add_flags(self.c, a, b);
        a.wrapping_add(b)
    }

    pub fn sub(&mut self, a: u32, b: u32) -> u32 {
        sub_flags(self.c, a, b, 32);
        a.wrapping_sub(b)
    }

    /// `add esp,n`.
    pub fn release(&mut self, n: u32) {
        self.c.esp = self.add(self.c.esp, n);
    }

    /// `sub esp,n`.
    pub fn reserve(&mut self, n: u32) {
        self.c.esp = self.sub(self.c.esp, n);
    }

    /// `inc` or `dec`, which keeps CF.
    pub fn step(&mut self, a: u32, down: bool, bits: u32) -> u32 {
        let (carry, known) = (self.c.eflags & CF, self.c.eflags_defined & CF);
        if down {
            sub_flags(self.c, a, 1, bits);
        } else {
            let r = a.wrapping_add(1) & (NONE >> (32 - bits));
            let over = r == 1 << (bits - 1);
            let set = Self::szp(r, bits) | (u32::from(over) * OF) | ((a ^ r ^ 1) & AF);
            self.put_flags(set, CF | PF | AF | ZF | SF | OF, 0);
        }
        self.c.eflags = self.c.eflags & !CF | carry;
        self.c.eflags_defined = self.c.eflags_defined & !CF | known;
        let r = if down {
            a.wrapping_sub(1)
        } else {
            a.wrapping_add(1)
        };
        r & (NONE >> (32 - bits))
    }

    /// `shl` of a dword. A count of zero keeps the flags and only a count of
    /// one defines OF.
    pub fn shl(&mut self, a: u32, count: u32) -> u32 {
        let n = count & 31;
        if n == 0 {
            return a;
        }
        let r = a << n;
        let carry = a >> (32 - n) & 1;
        let one = if n == 1 { OF } else { 0 };
        self.put_flags(
            Self::szp(r, 32) | carry | (u32::from(r >> 31 != carry) * OF),
            CF | PF | ZF | SF | one,
            AF | (OF & !one),
        );
        r
    }

    /// `shr` of a `bits` wide operand by `0 < n < bits`.
    pub fn shr(&mut self, a: u32, n: u32, bits: u32) -> u32 {
        let a = a & (NONE >> (32 - bits));
        let r = a >> n;
        let one = if n == 1 { OF } else { 0 };
        self.put_flags(
            Self::szp(r, bits) | (a >> (n - 1) & 1) | ((a >> (bits - 1) & 1) * OF),
            CF | PF | ZF | SF | one,
            AF | (OF & !one),
        );
        r
    }

    /// `sar` of a dword by `1 < n < 32`.
    pub fn sar(&mut self, a: u32, n: u32) -> u32 {
        let r = (a as i32 >> n) as u32;
        let carry = (a as i32 >> (n - 1)) as u32 & 1;
        self.put_flags(Self::szp(r, 32) | carry, CF | PF | ZF | SF, AF | OF);
        r
    }

    /// Two- and three-operand `imul`.
    pub fn imul(&mut self, a: u32, b: u32) -> u32 {
        let wide = i64::from(a as i32) * i64::from(b as i32);
        let lost = wide != i64::from(wide as i32);
        self.put_flags(u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
        wide as u32
    }

    // Conditions.

    pub fn zero(&self) -> bool {
        self.c.eflags & ZF != 0
    }

    pub fn below(&self) -> bool {
        self.c.eflags & CF != 0
    }

    pub fn above(&self) -> bool {
        self.c.eflags & (CF | ZF) == 0
    }

    pub fn sign(&self) -> bool {
        self.c.eflags & SF != 0
    }

    pub fn less(&self) -> bool {
        self.sign() != (self.c.eflags & OF != 0)
    }

    pub fn greater(&self) -> bool {
        !self.zero() && !self.less()
    }

    /// `rep movsd`, a fault leaving the count and pointers where it stopped.
    pub fn rep_movsd(&mut self) -> Fault {
        let step = if self.c.eflags & DF == 0 {
            4
        } else {
            4u32.wrapping_neg()
        };
        while self.c.ecx != 0 {
            let v = self.r32(self.c.esi)?;
            self.w32(self.c.edi, v)?;
            self.c.esi = self.c.esi.wrapping_add(step);
            self.c.edi = self.c.edi.wrapping_add(step);
            self.c.ecx -= 1;
        }
        Ok(())
    }

    // SSE.

    pub fn low(&self, x: usize) -> u32 {
        u128::from_le_bytes(self.c.xmm[x]) as u32
    }

    /// `movss` from memory: the upper lanes clear.
    pub fn load(&mut self, x: usize, a: u32) -> Fault {
        self.c.xmm[x] = u128::from(self.r32(a)?).to_le_bytes();
        Ok(())
    }

    /// `movss` to memory.
    pub fn store(&mut self, a: u32, x: usize) -> Fault {
        self.w32(a, self.low(x))
    }

    pub fn ss(&mut self, pc: u32, op: Scalar, x: usize, source: u32) -> Fault {
        let value = op(
            &mut self.c.mxcsr,
            u128::from_le_bytes(self.c.xmm[x]),
            source,
        )
        .map_err(|_| raise(pc, SIMD))?;
        self.c.xmm[x] = value.to_le_bytes();
        Ok(())
    }

    pub fn comiss(&mut self, pc: u32, x: usize, source: u32) -> Fault {
        let lhs = self.low(x);
        let set = simd::comiss(&mut self.c.mxcsr, lhs, source).map_err(|_| raise(pc, SIMD))?;
        self.put_flags(set, CF | PF | AF | ZF | SF | OF, 0);
        Ok(())
    }

    // x87.

    /// Runs `body` on the x87 state as the helpers hold it.
    fn x87<T>(&mut self, body: impl FnOnce(&mut fp::X87Abi) -> T) -> T {
        let r = &mut self.c.x87;
        let mut x = fp::X87Abi {
            st: r.st,
            control: r.control,
            status: r.status,
            tag: r.tag,
            opcode: r.opcode,
            instruction_pointer: r.instruction_pointer,
            data_pointer: r.data_pointer,
            instruction_selector: r.instruction_selector,
            data_selector: r.data_selector,
        };
        let result = body(&mut x);
        (r.st, r.control, r.status, r.tag, r.opcode) = (x.st, x.control, x.status, x.tag, x.opcode);
        (r.instruction_pointer, r.data_pointer) = (x.instruction_pointer, x.data_pointer);
        (r.instruction_selector, r.data_selector) = (x.instruction_selector, x.data_selector);
        result
    }

    /// The last-instruction pointers (`ir::x87`): FIP, FCS and FOP, and FDP
    /// and FDS for a memory operand.
    fn mark(&mut self, pc: u32, fop: u16, address: Option<u32>) {
        let x = &mut self.c.x87;
        (x.instruction_pointer, x.instruction_selector) = (pc, 0x0008);
        x.opcode = fop;
        if let Some(address) = address {
            (x.data_pointer, x.data_selector) = (address, 0x0010);
        }
    }

    /// A pending unmasked exception faults before memory is touched.
    fn wait(&self, pc: u32) -> Fault {
        // ES, the error summary.
        if self.c.x87.status & 0x80 == 0 {
            Ok(())
        } else {
            Err(raise(pc, PENDING))
        }
    }

    fn refused(code: u32, pc: u32) -> GuestFault {
        let reason = if code & status::MASK == status::MF {
            PENDING
        } else {
            UNMODELLED
        };
        raise(pc, reason)
    }

    /// Sets the action stop's inputs and calls it: `mov edi,action` (or
    /// `xor edi,edi`), `mov ecx,unit`, `call e69c0`.
    pub fn stop_action(&mut self, action: u32, unit: u32, resume: u32) -> Exit {
        self.c.edi = if action == 0 { self.logic(0) } else { action };
        self.c.ecx = unit;
        self.call(0x000e_69c0, resume)
    }

    /// The mount point's row sums, from the first `mulss` at `pc`: the
    /// matrix at `eax` applied to the offset in `xmm0..2`, stored at
    /// `out..out+12`.
    pub fn transform(&mut self, pc: u32, out: u32) -> Fault {
        let (x, y, z) = (self.low(0), self.low(1), self.low(2));
        let m = self.c.eax;
        self.ss(pc, simd::mulss, 3, z)?;
        self.ss(pc + 4, simd::mulss, 4, y)?;
        self.ss(pc + 8, simd::addss, 3, self.low(4))?;
        self.load(4, m.wrapping_add(4))?;
        self.ss(pc + 0x11, simd::mulss, 4, x)?;
        self.ss(pc + 0x15, simd::addss, 3, self.low(4))?;
        self.load(4, m.wrapping_add(0x14))?;
        self.store(out, 3)?;
        self.load(3, m.wrapping_add(0x20))?;
        self.ss(pc + 0x29, simd::mulss, 3, z)?;
        self.ss(pc + 0x2d, simd::mulss, 4, y)?;
        self.ss(pc + 0x31, simd::addss, 3, self.low(4))?;
        self.load(4, m.wrapping_add(8))?;
        self.ss(pc + 0x3a, simd::mulss, 4, x)?;
        self.ss(pc + 0x3e, simd::addss, 3, self.low(4))?;
        self.store(out.wrapping_add(4), 3)?;
        self.load(3, m.wrapping_add(0x24))?;
        self.ss(pc + 0x4d, simd::mulss, 3, z)?;
        self.load(2, m.wrapping_add(0x18))?;
        self.ss(pc + 0x56, simd::mulss, 2, y)?;
        self.load(1, m.wrapping_add(0x0c))?;
        self.ss(pc + 0x5f, simd::addss, 3, self.low(2))?;
        self.ss(pc + 0x63, simd::mulss, 1, x)?;
        self.ss(pc + 0x67, simd::addss, 3, self.low(1))?;
        self.store(out.wrapping_add(8), 3)
    }

    /// `ucomiss`, which only a signalling NaN makes invalid.
    pub fn ucomiss(&mut self, pc: u32, x: usize, source: u32) -> Fault {
        let lhs = self.low(x);
        let set = simd::ucomiss(&mut self.c.mxcsr, lhs, source).map_err(|_| raise(pc, SIMD))?;
        self.put_flags(set, CF | PF | AF | ZF | SF | OF, 0);
        Ok(())
    }

    /// `lahf`.
    pub fn lahf(&mut self) {
        let ah = self.c.eflags & (CF | PF | AF | ZF | SF) | 2;
        self.c.eax = self.c.eax & !0xff00 | ah << 8;
    }

    /// An 8-bit `add`.
    pub fn add8(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (a & 0xff, b & 0xff);
        let r = (a + b) & 0xff;
        let set = Self::szp(r, 8)
            | (u32::from(a + b > 0xff) * CF)
            | ((a ^ b ^ r) & AF)
            | ((!(a ^ b) & (a ^ r) & 0x80) << 4);
        self.put_flags(set, CF | PF | AF | ZF | SF | OF, 0);
        r
    }

    /// The 16-bit `imul`, which defines only CF and OF.
    pub fn imul16(&mut self, a: u32, b: u32) -> u32 {
        let wide = i32::from(a as u16 as i16) * i32::from(b as u16 as i16);
        let lost = wide != i32::from(wide as i16);
        self.put_flags(u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
        wide as u32 & 0xffff
    }

    /// A read-modify-write of a byte: the flags commit once the store has.
    pub fn modify8(&mut self, a: u32, op: impl FnOnce(u32) -> u32) -> Fault {
        let value = op(self.r8(a)?) & 0xff;
        self.w8(a, value)?;
        self.test(value, 8);
        Ok(())
    }

    /// The same for a dword.
    pub fn modify32(&mut self, a: u32, op: impl FnOnce(u32) -> u32) -> Fault {
        let value = op(self.r32(a)?);
        self.w32(a, value)?;
        self.logic(value);
        Ok(())
    }

    /// An x87 instruction with a dword operand at `address`: `body` gets the
    /// dword, `fop` is its opcode record.
    fn x87_load(
        &mut self,
        pc: u32,
        fop: u16,
        address: u32,
        body: impl FnOnce(&mut fp::X87Abi, u32) -> u32,
    ) -> Fault {
        self.wait(pc)?;
        let bits = self.r32(address)?;
        let code = self.x87(|x| body(x, bits));
        if code != status::OK {
            return Err(Self::refused(code, pc));
        }
        self.mark(pc, fop, Some(address));
        Ok(())
    }

    /// `fld dword`.
    pub fn fld(&mut self, pc: u32, fop: u16, address: u32) -> Fault {
        self.x87_load(pc, fop, address, fp::ld_f32)
    }

    /// `fadd dword`.
    pub fn fadd(&mut self, pc: u32, fop: u16, address: u32) -> Fault {
        self.x87_load(pc, fop, address, |x, bits| {
            fp::arith(x, arith_op::ADD, 0, src_kind::F32, u64::from(bits))
        })
    }

    /// An x87 instruction on the stack registers alone.
    fn x87_reg(&mut self, pc: u32, fop: u16, body: impl FnOnce(&mut fp::X87Abi) -> u32) -> Fault {
        let code = self.x87(body);
        if code != status::OK {
            return Err(Self::refused(code, pc));
        }
        self.mark(pc, fop, None);
        Ok(())
    }

    pub fn fabs(&mut self, pc: u32) -> Fault {
        self.x87_reg(pc, 0x1e1, |x| fp::unary(x, unary_op::ABS))
    }

    /// `fxch st(1)`.
    pub fn fxch(&mut self, pc: u32) -> Fault {
        self.x87_reg(pc, 0x1c9, |x| fp::xch(x, 1))
    }

    /// `fstp st(0)`.
    pub fn fdrop(&mut self, pc: u32) -> Fault {
        self.x87_reg(pc, 0x5d8, |x| fp::st_st(x, 0, true))
    }

    /// `fcomip st,st(1)`. A compare an unmasked exception suppresses keeps
    /// ZF, PF and CF and goes on.
    pub fn fcomip(&mut self, pc: u32) -> Fault {
        let result = self.x87(|x| fp::cmp(x, 0, src_kind::ST, 1, 1, true));
        let set = match result & status::MASK {
            status::OK => result,
            status::SUPPRESS => self.c.eflags & (ZF | PF | CF),
            _ => return Err(Self::refused(result, pc)),
        };
        self.put_flags(set, CF | PF | AF | ZF | SF | OF, 0);
        self.mark(pc, 0x7f1, None);
        Ok(())
    }

    /// Stores ST(0) as a float or a whole number, then pops: a faulting
    /// write leaves the x87 state untouched.
    fn x87_store(&mut self, pc: u32, fop: u16, address: u32, integer: bool) -> Fault {
        self.wait(pc)?;
        let (code, value, word) = self.x87(|x| {
            if integer {
                let (code, store) = fp::st_i32(x, 0);
                (code, store.value as u32, store.status)
            } else {
                let (code, store) = fp::st_f32(x, 0);
                (code, store.value, store.status)
            }
        });
        match code {
            status::OK => {
                self.w32(address, value)?;
                self.x87(|x| fp::store_commit(x, word, true));
            }
            status::SUPPRESS => self.x87(|x| fp::store_commit(x, word, false)),
            _ => return Err(Self::refused(code, pc)),
        }
        self.mark(pc, fop, Some(address));
        Ok(())
    }

    /// `fstp dword`.
    pub fn fstp(&mut self, pc: u32, fop: u16, address: u32) -> Fault {
        self.x87_store(pc, fop, address, false)
    }

    /// `movss [from],xmm; fld [from]; fistp [to]` with `fld` at `pc` and
    /// `fistp` 4 bytes on: retail's rounding to a whole number. Both are
    /// `esp`-relative with a byte displacement.
    pub fn round_through(&mut self, pc: u32, x: usize, from: u32, to: u32) -> Fault {
        self.store(from, x)?;
        self.fld(pc, 0x144, from)?;
        self.x87_store(pc + 4, 0x35c, to, true)
    }
}
