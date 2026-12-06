//! SSE register and float-environment helpers for the register-level
//! wrappers (`wrappers`, `selection`): each does what the named
//! instruction does to the guest's register file.
use runtime::CpuAbi;
use sim_core::det::{self, Fp};

/// The low lane of `xmm[r]`.
pub fn lo(c: &CpuAbi, r: usize) -> u32 {
    u32::from_le_bytes([c.xmm[r][0], c.xmm[r][1], c.xmm[r][2], c.xmm[r][3]])
}

/// An arithmetic result: the low lane changes, the upper three stay.
pub fn set_lo(c: &mut CpuAbi, r: usize, v: u32) {
    c.xmm[r][..4].copy_from_slice(&v.to_le_bytes());
}

/// `movss xmm, [mem]`: the low lane loads and the upper three clear.
pub fn load(c: &mut CpuAbi, r: usize, v: u32) {
    c.xmm[r] = u128::from(v).to_le_bytes();
}

/// The float environment these wrappers run under: the guest's MXCSR
/// with masked exceptions on the host's fast path. Anything else is a
/// named gap, not a silent answer.
pub fn begin(c: &CpuAbi, who: &str) -> Fp {
    if !det::guest_env(c.mxcsr) || !det::host_fast_env() {
        unimplemented!(
            "collision: {who}: env (mxcsr {:#x}, x87 control {:#x})",
            c.mxcsr,
            c.x87.control
        );
    }
    Fp::guest(c.mxcsr)
}

/// Publish the MXCSR the arithmetic left.
pub fn end(c: &mut CpuAbi, fp: &Fp, who: &str) {
    if !fp.exact() {
        unimplemented!("collision: {who}: an operand left the exact float model");
    }
    c.mxcsr = fp.mxcsr().unwrap_or(c.mxcsr);
}

/// The low byte of a register replaced.
pub fn low8(reg: u32, v: u8) -> u32 {
    (reg & !0xff) | u32::from(v)
}

/// The low word of a register replaced.
pub fn low16(reg: u32, v: u16) -> u32 {
    (reg & !0xffff) | u32::from(v)
}

/// `movaps xmm[d], xmm[s]`.
pub fn movaps(c: &mut CpuAbi, d: usize, s: usize) {
    c.xmm[d] = c.xmm[s];
}

/// `mulss xmm[d], src`.
pub fn mulss(c: &mut CpuAbi, fp: &mut Fp, d: usize, src: u32) {
    let r = fp.mul(lo(c, d), src);
    set_lo(c, d, r);
}

/// `addss xmm[d], src`.
pub fn addss(c: &mut CpuAbi, fp: &mut Fp, d: usize, src: u32) {
    let r = fp.add(lo(c, d), src);
    set_lo(c, d, r);
}

/// `mulss xmm[d], xmm[s]`.
pub fn mulr(c: &mut CpuAbi, fp: &mut Fp, d: usize, s: usize) {
    let src = lo(c, s);
    mulss(c, fp, d, src);
}

/// `addss xmm[d], xmm[s]`.
pub fn addr(c: &mut CpuAbi, fp: &mut Fp, d: usize, s: usize) {
    let src = lo(c, s);
    addss(c, fp, d, src);
}

/// `subss xmm[d], src`.
pub fn subss(c: &mut CpuAbi, fp: &mut Fp, d: usize, src: u32) {
    let r = fp.sub(lo(c, d), src);
    set_lo(c, d, r);
}
