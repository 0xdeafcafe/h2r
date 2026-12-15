//! The x87 sequences of `faa60`, one retail instruction per call, on the
//! `x87` model under the game's control word (53-bit precision): retail's
//! operand order and register stack, so the intermediates keep their extra
//! bits. The model refuses what it does not carry, by name.

use x87::abi::{self as fp, ARITH_POP, X87Abi, arith_op, src_kind, unary_op};

use crate::damage::guest::GuestMem;

/// The x87 control word the game runs under.
pub const CONTROL_WORD: u16 = 0x027f;

/// The x87 stack of one sequence.
pub struct Fpu(X87Abi);

impl Default for Fpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Fpu {
    pub fn new() -> Self {
        Fpu(X87Abi { control: CONTROL_WORD, ..X87Abi::default() })
    }

    fn ok(&self, what: &str, code: u32) -> u32 {
        if code & fp::status::MASK != fp::status::OK || self.0.status & fp::SW_ES != 0 {
            logging::gap!((), "projectile hit: the x87 model refuses the {what} ({code:#x})");
        }
        code
    }

    /// `fld dword`.
    pub fn ld(&mut self, bits: u32) {
        let c = fp::ld_f32(&mut self.0, bits);
        self.ok("fld", c);
    }

    /// `fld qword`.
    pub fn ld64(&mut self, bits: u64) {
        let c = fp::ld_f64(&mut self.0, bits);
        self.ok("fld qword", c);
    }

    /// `fld tbyte`: an 80-bit register image, such as a callee's `st(0)`.
    pub fn ld_f80(&mut self, m: [u8; 10]) {
        let c = fp::ld_f80(&mut self.0, m);
        self.ok("fld tbyte", c);
    }

    /// `fmul`/`fdiv`/... `st, qword`.
    pub fn op_mem64(&mut self, op: u32, bits: u64) {
        let c = fp::arith(&mut self.0, op, 0, src_kind::F64, bits);
        self.ok("arithmetic on a qword", c);
    }

    /// `fild dword`.
    pub fn ld_int(&mut self, v: i32) {
        let c = fp::ld_int(&mut self.0, i64::from(v));
        self.ok("fild", c);
    }

    /// `fld st(i)`.
    pub fn ld_st(&mut self, i: u32) {
        let c = fp::ld_st(&mut self.0, i);
        self.ok("fld st", c);
    }

    /// `fadd`/`fsub`/`fsubr`/`fmul`/`fdiv st, dword`.
    pub fn op_mem(&mut self, op: u32, bits: u32) {
        let c = fp::arith(&mut self.0, op, 0, src_kind::F32, u64::from(bits));
        self.ok("arithmetic", c);
    }

    /// `fiadd`/`fimul`/... `st, dword` (a signed integer in memory).
    pub fn op_i32(&mut self, op: u32, v: u32) {
        let c = fp::arith(&mut self.0, op, 0, src_kind::I32, u64::from(v));
        self.ok("arithmetic on a dword integer", c);
    }

    /// `fistp dword` (`pop`) or `fist dword`: the integer stored, under the
    /// rounding control the game runs with.
    pub fn store_i32(&mut self, pop: bool) -> u32 {
        let (code, st) = fp::st_i32(&self.0, 0);
        self.ok("integer store", code);
        fp::store_commit(&mut self.0, st.status, pop);
        st.value as u32
    }

    /// `fcomip st, st(i)`: the flags it leaves (`CF`, `ZF`, `PF`).
    pub fn comip(&mut self, i: u32) -> u32 {
        let flags = fp::cmp(&mut self.0, 0, src_kind::ST, u64::from(i), 1, true);
        self.ok("fcomip", flags)
    }

    /// `f<op> st(dst), st(src)`.
    pub fn op_st(&mut self, op: u32, dst: u32, src: u32) {
        let c = fp::arith(&mut self.0, op, dst, src_kind::ST, u64::from(src));
        self.ok("arithmetic on st", c);
    }

    /// `f<op>p st(dst), st`.
    pub fn op_pop(&mut self, op: u32, dst: u32) {
        let c = fp::arith(&mut self.0, op | ARITH_POP, dst, src_kind::ST, 0);
        self.ok("arithmetic and pop", c);
    }

    /// `faddp` (`faddp st(1), st`).
    pub fn faddp(&mut self) {
        self.op_pop(arith_op::ADD, 1);
    }

    /// `fxch st(i)`.
    pub fn xch(&mut self, i: u32) {
        let c = fp::xch(&mut self.0, i);
        self.ok("fxch", c);
    }

    fn unary(&mut self, op: u32) {
        let c = fp::unary(&mut self.0, op);
        self.ok("unary", c);
    }

    pub fn sqrt(&mut self) {
        self.unary(unary_op::SQRT);
    }

    /// `fsin`.
    pub fn sin(&mut self) {
        self.unary(unary_op::SIN);
    }

    /// `fcos`.
    pub fn cos(&mut self) {
        self.unary(unary_op::COS);
    }

    pub fn abs(&mut self) {
        self.unary(unary_op::ABS);
    }

    /// `fpatan`: `atan2(st(1), st(0))` on the x87 model's extended
    /// arithmetic, popped once (`st(1)` takes the answer).
    pub fn patan(&mut self) {
        self.unary(unary_op::PATAN);
    }

    pub fn chs(&mut self) {
        self.unary(unary_op::CHS);
    }

    /// `fst dword` (`pop` false) or `fstp dword`: the `f32` stored.
    pub fn store(&mut self, pop: bool) -> u32 {
        let (code, st) = fp::st_f32(&self.0, 0);
        self.ok("store", code);
        fp::store_commit(&mut self.0, st.status, pop);
        st.value
    }

    /// `fst st(dst)` or `fstp st(dst)`.
    pub fn store_st(&mut self, dst: u32, pop: bool) {
        let c = fp::st_st(&mut self.0, dst, pop);
        self.ok("fst st", c);
    }

    /// `fcomip st, st(1)`: whether `st(0)` is above `st(1)` (`ja`).
    pub fn above(&mut self) -> bool {
        let flags = fp::cmp(&mut self.0, 0, src_kind::ST, 1, 1, true);
        self.ok("fcomip", flags) & (fp::EFL_CF | fp::EFL_ZF) == 0
    }

    /// `fcomip st, st(1)`: whether `st(0)` is below `st(1)` (`jb`: carry set,
    /// which an unordered compare sets too).
    pub fn below(&mut self) -> bool {
        let flags = fp::cmp(&mut self.0, 0, src_kind::ST, 1, 1, true);
        self.ok("fcomip", flags) & fp::EFL_CF != 0
    }

    /// `fstp st(0)`.
    pub fn drop_top(&mut self) {
        self.store_st(0, true);
    }
}

/// The image's random generator `[[0x4e7408]]`, drawn inline by `faa60`
/// (`imul eax, 19660Dh; add eax, 3C6EF35Fh; shr eax, 10h`): the draw.
/// `state` is the address of the generator's pointer.
pub fn draw<H: GuestMem + ?Sized>(h: &mut H, state: u32) -> u32 {
    let at = h.read_u32(state);
    let v = h.read_u32(at).wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    h.write_u32(at, v);
    v >> 16
}

/// A draw through the frame slot `slot` and `fild`, as retail loads it:
/// stored, loaded as a signed dword, `[negative_fix]` added when it is
/// negative (it never is: the draw has sixteen bits).
pub fn load_draw<H: GuestMem + ?Sized>(h: &mut H, f: &mut Fpu, state: u32, slot: u32, negative_fix: u32) {
    let r = draw(h, state);
    h.write_u32(slot, r);
    f.ld_int(h.read_u32(slot) as i32);
    if (r as i32) < 0 {
        f.op_mem(arith_op::ADD, h.read_u32(negative_fix));
    }
}
