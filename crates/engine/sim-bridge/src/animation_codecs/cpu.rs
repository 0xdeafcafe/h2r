//! The instruction effects the codecs share. An undefined flag reads zero
//! and loses its validity bit, as the lift has it. Every instruction naming
//! an MMX register leaves TOP 0 and every tag valid; `emms` empties the tags.

use runtime::guest::{Access, FaultReason};
use runtime::{CpuAbi, Guest, GuestFault};
pub(super) use sim_collision_bridge::glue::{add_flags, inc_flags, logic_flags, sub_flags};

pub(super) const STREAM: u32 = 0x0050_4480;
pub(super) const FRAME: u32 = 0x0050_4464;
pub(super) const NEXT_FRAME: u32 = 0x0050_4468;
pub(super) const WEIGHT: u32 = 0x0050_446c;
pub(super) const ROTATION_TRACK: u32 = 0x0050_44b4;
pub(super) const TRANSLATION_TRACK: u32 = 0x0050_44b8;
pub(super) const SCALE_TRACK: u32 = 0x0050_44bc;
/// The output record: rotation at `+0`, translation `+10`, scale `+1c`.
pub(super) const OUT: u32 = 0x0050_44c0;

/// A general register of the CPU.
pub(super) type Reg = fn(&mut CpuAbi) -> &mut u32;

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;

fn put(c: &mut CpuAbi, value: u32, written: u32, undefined: u32) {
    c.eflags = (c.eflags & !(written | undefined)) | (value & written);
    c.eflags_defined = (c.eflags_defined | written) & !undefined;
}

fn result_bits(r: u32) -> u32 {
    (u32::from(r >> 31 != 0) * SF)
        | (u32::from(r == 0) * ZF)
        | (u32::from((r as u8).count_ones() % 2 == 0) * PF)
}

pub(super) fn add(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(c, a, b);
    a.wrapping_add(b)
}

pub(super) fn sub(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(c, a, b, 32);
    a.wrapping_sub(b)
}

pub(super) fn cmp(c: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(c, a, b, 32);
}

pub(super) fn inc(c: &mut CpuAbi, a: u32) -> u32 {
    inc_flags(c, a);
    a.wrapping_add(1)
}

pub(super) fn and(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    logic_flags(c, a & b);
    a & b
}

/// `xor r, r`.
pub(super) fn zero(c: &mut CpuAbi) -> u32 {
    logic_flags(c, 0);
    0
}

/// `shr a, n` with `1 < n < 32`.
pub(super) fn shr(c: &mut CpuAbi, a: u32, n: u32) -> u32 {
    let r = a >> n;
    let carry = (a >> (n - 1)) & 1;
    put(c, result_bits(r) | carry * CF, CF | PF | ZF | SF, AF | OF);
    r
}

/// `sar a, 1`.
pub(super) fn sar1(c: &mut CpuAbi, a: u32) -> u32 {
    let r = ((a as i32) >> 1) as u32;
    put(c, result_bits(r) | (a & CF), CF | PF | ZF | SF | OF, AF);
    r
}

/// Two-operand `imul`.
pub(super) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let wide = i64::from(a as i32) * i64::from(b as i32);
    let lost = wide != i64::from(wide as i32);
    put(c, u32::from(lost) * (CF | OF), CF | OF, PF | AF | ZF | SF);
    wide as u32
}

pub(super) fn push(c: &mut CpuAbi, m: &mut Guest, value: u32) -> Result<(), GuestFault> {
    let esp = c.esp.wrapping_sub(4);
    m.set_u32(esp, value)?;
    c.esp = esp;
    Ok(())
}

pub(super) fn pop(c: &mut CpuAbi, m: &Guest) -> Result<u32, GuestFault> {
    let value = m.u32(c.esp)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(value)
}

/// `sub esp, n`.
pub(super) fn reserve(c: &mut CpuAbi, n: u32) {
    c.esp = sub(c, c.esp, n);
}

/// `add esp, n`.
pub(super) fn release(c: &mut CpuAbi, n: u32) {
    c.esp = add(c, c.esp, n);
}

/// The dword at `esp + off`.
pub(super) fn local(c: &CpuAbi, m: &Guest, off: u32) -> Result<u32, GuestFault> {
    m.u32(c.esp.wrapping_add(off))
}

pub(super) fn set_local(c: &CpuAbi, m: &mut Guest, off: u32, v: u32) -> Result<(), GuestFault> {
    m.set_u32(c.esp.wrapping_add(off), v)
}

pub(super) fn zx8(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(m.u8(at)?))
}

pub(super) fn zx16(m: &Guest, at: u32) -> Result<u32, GuestFault> {
    Ok(u32::from(m.u16(at)?))
}

/// The last key at or before the frame in a track of `count` key times: the
/// guest's bisection, its registers and the flags each step leaves. `frame`
/// is a register, or `None` to read the global at every step. `mid` ends as
/// `lo + 1`.
#[derive(Clone, Copy)]
pub(super) struct Search {
    pub lo: Reg,
    pub hi: Reg,
    pub mid: Reg,
    pub table: Reg,
    pub wide: bool,
    pub frame: Option<Reg>,
}

impl Search {
    pub(super) fn run(self, c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
        loop {
            let sum = (*(self.hi)(c)).wrapping_add(*(self.lo)(c));
            *(self.mid)(c) = sum;
            let mid = sar1(c, sum);
            *(self.mid)(c) = mid;
            let table = *(self.table)(c);
            c.ebp = if self.wide {
                zx16(m, table.wrapping_add(mid.wrapping_mul(2)))?
            } else {
                zx8(m, table.wrapping_add(mid))?
            };
            let frame = match self.frame {
                Some(register) => *register(c),
                None => m.u32(FRAME)?,
            };
            cmp(c, c.ebp, frame);
            if c.ebp <= frame {
                *(self.lo)(c) = mid;
            } else {
                *(self.hi)(c) = mid;
            }
            let after = (*(self.lo)(c)).wrapping_add(1);
            *(self.mid)(c) = after;
            let hi = *(self.hi)(c);
            cmp(c, hi, after);
            if hi as i32 <= after as i32 {
                return Ok(());
            }
        }
    }
}

// SSE. Lane 0 of the scalar forms keeps the upper lanes.

/// An unmasked SIMD exception is the guest's `#XM`.
fn xm(_: simd::Xm) -> GuestFault {
    GuestFault {
        addr: 0,
        len: 0,
        access: Access::Execute,
        reason: FaultReason::InvalidOperation,
    }
}

fn get(c: &CpuAbi, r: usize) -> u128 {
    u128::from_le_bytes(c.xmm[r])
}

fn set(c: &mut CpuAbi, r: usize, v: u128) {
    c.xmm[r] = v.to_le_bytes();
}

pub(super) fn low_ss(c: &CpuAbi, r: usize) -> u32 {
    get(c, r) as u32
}

/// `movss` from memory: the upper lanes clear.
pub(super) fn load_ss(c: &mut CpuAbi, r: usize, bits: u32) {
    set(c, r, u128::from(bits));
}

pub(super) type Scalar = fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>;

pub(super) fn ss(c: &mut CpuAbi, op: Scalar, r: usize, src: u32) -> Result<(), GuestFault> {
    let a = get(c, r);
    let v = op(&mut c.mxcsr, a, src).map_err(xm)?;
    set(c, r, v);
    Ok(())
}

pub(super) fn cvtsi2ss(c: &mut CpuAbi, r: usize, i: u32) -> Result<(), GuestFault> {
    ss(c, simd::cvtsi2ss, r, i)
}

pub(super) fn rcpss(c: &mut CpuAbi, r: usize, src: u32) {
    let v = simd::rcpss(get(c, r), src);
    set(c, r, v);
}

pub(super) type Packed = fn(&mut u32, u128, u128) -> Result<u128, simd::Xm>;

pub(super) fn ps(c: &mut CpuAbi, op: Packed, d: usize, s: usize) -> Result<(), GuestFault> {
    let (a, b) = (get(c, d), get(c, s));
    let v = op(&mut c.mxcsr, a, b).map_err(xm)?;
    set(c, d, v);
    Ok(())
}

pub(super) fn movaps(c: &mut CpuAbi, d: usize, s: usize) {
    c.xmm[d] = c.xmm[s];
}

pub(super) fn shufps(c: &mut CpuAbi, d: usize, s: usize, imm: u32) {
    let (a, b) = (get(c, d), get(c, s));
    let lane = |v: u128, i: u32| (v >> (32 * ((imm >> (2 * i)) & 3))) as u32;
    let lanes = [lane(a, 0), lane(a, 1), lane(b, 2), lane(b, 3)];
    set(
        c,
        d,
        lanes
            .iter()
            .rev()
            .fold(0, |v, &x| (v << 32) | u128::from(x)),
    );
}

pub(super) fn movlhps(c: &mut CpuAbi, d: usize, s: usize) {
    let v = (get(c, d) & u128::from(u64::MAX)) | (get(c, s) << 64);
    set(c, d, v);
}

pub(super) fn rsqrtps(c: &mut CpuAbi, d: usize, s: usize) {
    let v = simd::rsqrtps(get(c, s));
    set(c, d, v);
}

// MMX.

fn enter_mmx(c: &mut CpuAbi) {
    c.x87.status &= !0x3800;
    c.x87.tag = 0;
}

fn set_mm(c: &mut CpuAbi, r: usize, v: u64) {
    c.x87.st[r][..8].copy_from_slice(&v.to_le_bytes());
    c.x87.st[r][8..].fill(0xff);
}

/// `movq mm3, [at]`, `punpcklwd mm1, mm3`, `punpckhwd mm2, mm3`, `psrad` by
/// 16 on both: each word of the quaternion sign-extended to a dword.
pub(super) fn unpack_words(c: &mut CpuAbi, m: &Guest, at: u32) -> Result<(), GuestFault> {
    let q = u64::from_le_bytes(m.read(at)?);
    let word = |i: u32| u64::from((q >> (16 * i)) as u16 as i16 as i32 as u32);
    set_mm(c, 3, q);
    set_mm(c, 1, word(0) | word(1) << 32);
    set_mm(c, 2, word(2) | word(3) << 32);
    enter_mmx(c);
    Ok(())
}

pub(super) fn cvtpi2ps(c: &mut CpuAbi, r: usize, mm: usize) -> Result<(), GuestFault> {
    let source = u64::from_le_bytes(std::array::from_fn(|i| c.x87.st[mm][i]));
    let a = get(c, r);
    let v = simd::cvtpi2ps(&mut c.mxcsr, a, source).map_err(xm)?;
    set(c, r, v);
    enter_mmx(c);
    Ok(())
}

pub(super) fn emms(c: &mut CpuAbi) {
    c.x87.status &= !0x3800;
    c.x87.tag = 0xffff;
}
