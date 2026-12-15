//! `106d70 (object: stack 0, name: stack 1, value out: stack 2, active out:
//! stack 3) -> al`; `ret 10`: the `devi` level's function import (slot
//! `+4c`), as retail computes it (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Type function imports").
//!
//! Seven names, compared signed against the string IDs in the instruction
//! bytes (read from the loaded image), answer from the device's body (`+12c`
//! flags, `+134`..`+164`, the power group `+13c` in the array at
//! `[4e0328]`, `+1cc` flags) and definition (`+c0`, `+c8`, `+10c`). Most
//! values are clamped to `[0, 1]`. A recognised name stores the value at
//! `[stack 2]` and "value above zero" at `[stack 3]` and answers `eax` 1;
//! an unknown name answers the name with `al` 0 and stores nothing. No
//! guest calls.
//!
//! The three magnitudes (`|a| / b`) are x87 under the game's control word
//! (53-bit precision), each quotient stored as binary32 over the object's
//! argument slot (`E+4`) and read back, as retail does; retail's one push
//! (`ebx`, at `E-4`) is written as it leaves it. A step the x87 model does
//! not take logs a gap and carries on with what the model left.

use guest_layout::Datum;
use x87::abi::{self, X87Abi, arith_op, src_kind, unary_op};

use crate::damage::guest::GuestMem;
use crate::sse::Sse;

/// The image's globals and constants.
pub mod addr {
    /// One (f32).
    pub const ONE: u32 = 0x0045_dbc0;
    /// Game time: `+4` seconds per tick (f32).
    pub const GAME_TIME: u32 = 0x0051_0c54;
    /// The device power groups' array global; data at `+44`, `0c` bytes each.
    pub const GROUPS: u32 = 0x004e_0328;
    /// The compare at `106e1c` (f32).
    pub const THRESHOLD: u32 = 0x0045_dc84;
    /// The small-magnitude floor at `106f1f` and `106f4f` (f32).
    pub const EPSILON: u32 = 0x0045_dbdc;
}

/// The imm32 of each `cmp eax, imm32` (the instruction address + 1).
pub mod name {
    pub const N106DAC: u32 = 0x0010_6dad;
    pub const N106DC3: u32 = 0x0010_6dc4;
    pub const N106DCA: u32 = 0x0010_6dcb;
    pub const N106DD1: u32 = 0x0010_6dd2;
    pub const N106EC8: u32 = 0x0010_6ec9;
    pub const N106ED3: u32 = 0x0010_6ed4;
    pub const N106EDE: u32 = 0x0010_6edf;
    pub const ALL: [u32; 7] = [N106DAC, N106DC3, N106DCA, N106DD1, N106EC8, N106ED3, N106EDE];
}

/// What a name computes, before the store at `106fd2`.
enum Out {
    /// Stored as it is.
    Value(f32),
    /// `106fbc`: clamped to `[0, 1]` first.
    Clamp(f32),
}

/// `106d70`. `esp` is the entry `ESP`; `ebx` the caller's, which retail
/// pushes. Answers `eax`.
pub fn device_import<H: GuestMem>(h: &mut H, esp: u32, ebx: u32) -> u32 {
    let e = |x: u32| esp.wrapping_add(x);
    let object = h.read_u32(e(4));
    let one = h.f32_at(addr::ONE);
    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(body));
    let name = h.read_u32(e(8));
    h.write_u32(esp.wrapping_sub(4), ebx);
    let mut s = Sse::new();
    let mut d = D { esp, body, def, name, one };
    let v = match d.value(h, &mut s) {
        None => return name & !0xff,
        Some(Out::Value(v)) => v,
        Some(Out::Clamp(v)) => {
            if s.above(0.0, v) {
                0.0
            } else if s.above(v, one) {
                one
            } else {
                v
            }
        }
    };
    let positive = s.above(v, 0.0);
    let value_out = h.read_u32(e(0xc));
    h.put_f32(value_out, v);
    let active_out = h.read_u32(e(0x10));
    h.write_u8(active_out, u8::from(positive));
    1
}

struct D {
    esp: u32,
    body: u32,
    def: u32,
    name: u32,
    one: f32,
}

impl D {
    fn b<H: GuestMem>(&self, h: &H, off: u32) -> f32 {
        h.f32_at(self.body.wrapping_add(off))
    }

    fn d<H: GuestMem>(&self, h: &H, off: u32) -> f32 {
        h.f32_at(self.def.wrapping_add(off))
    }

    /// The value a name computes, or none for an unknown name.
    fn value<H: GuestMem>(&mut self, h: &mut H, s: &mut Sse) -> Option<Out> {
        let n = self.name as i32;
        let a = h.read_u32(name::N106DAC) as i32;
        if n > a {
            return self.high(h, s);
        }
        if n == a {
            return Some(self.powered(h, s));
        }
        if self.name == h.read_u32(name::N106DC3) {
            // `106e1c`: one unless the threshold is below body `+140`
            // (`comiss; setae`; unordered is below).
            let up = s.at_least(h.f32_at(addr::THRESHOLD), self.b(h, 0x140));
            return Some(Out::Clamp(if up { 1.0 } else { 0.0 }));
        }
        if self.name == h.read_u32(name::N106DCA) {
            // `106e0f`.
            return Some(Out::Clamp(self.b(h, 0x134)));
        }
        if self.name != h.read_u32(name::N106DD1) {
            return None;
        }
        // `106ddc`: game seconds over definition `+10c`, times body `+148`
        // (a signed word, exact as `f32`).
        let period = self.d(h, 0x10c);
        if !s.above(period, 0.0) {
            return Some(Out::Value(0.0));
        }
        let seconds = h.f32_at(h.read_u32(addr::GAME_TIME).wrapping_add(4));
        let count = h.read_u16(self.body.wrapping_add(0x148)) as i16;
        let v = s.div(seconds, period);
        Some(Out::Clamp(s.mul(v, f32::from(count))))
    }

    /// `106e46`: one while body `+134` is zero; then, with the body's type
    /// byte 7 and a power group, one for the body's `+1cc` flags or the
    /// group's state, and zero once body `+140` is one or `+1cc` bit 4 is set.
    fn powered<H: GuestMem>(&mut self, h: &mut H, s: &mut Sse) -> Out {
        let one = self.one;
        let mut v = if s.differs(self.b(h, 0x134), 0.0) { 0.0 } else { one };
        // `106e5a`.
        if h.read_u8(self.body.wrapping_add(0xaa)) != 7 {
            return Out::Clamp(v);
        }
        let group = h.read_u32(self.body.wrapping_add(0x13c));
        if group == u32::MAX {
            return Out::Clamp(v);
        }
        let data = h.read_u32(h.read_u32(addr::GROUPS).wrapping_add(0x44));
        let record = data.wrapping_add((group & 0xffff).wrapping_mul(12));
        let flags = h.read_u32(self.body.wrapping_add(0x1cc));
        if flags & 0x0d != 0 {
            v = one;
        }
        let state = h.read_u16(record.wrapping_add(2));
        if state & 1 != 0 && state & 2 != 0 {
            v = one;
        }
        // `106ea6`.
        if s.differs(self.b(h, 0x140), one) && flags & 0x10 == 0 {
            return Out::Clamp(v);
        }
        // `106ec0`.
        Out::Value(0.0)
    }

    /// `106ec8`: the names above `106dac`'s.
    fn high<H: GuestMem>(&mut self, h: &mut H, s: &mut Sse) -> Option<Out> {
        if self.name == h.read_u32(name::N106EC8) {
            // `106fb4`.
            return Some(Out::Clamp(self.b(h, 0x140)));
        }
        if self.name == h.read_u32(name::N106ED3) {
            // `106f75`: `|body +138| / definition +c0`, zero when either is
            // zero.
            if !s.differs(self.b(h, 0x138), 0.0) || !s.differs(self.d(h, 0xc0), 0.0) {
                return Some(Out::Value(0.0));
            }
            let mut x = X::new();
            x.fld(self.b(h, 0x138));
            x.fabs();
            x.fdiv(self.d(h, 0xc0));
            return Some(Out::Clamp(self.spill(h, &mut x)));
        }
        if self.name != h.read_u32(name::N106EDE) {
            return None;
        }
        // `106eeb`: `|body +144|` over a body or definition magnitude.
        if !s.differs(self.b(h, 0x144), 0.0) {
            return Some(Out::Value(0.0));
        }
        let flags = h.read_u32(self.body.wrapping_add(0x12c));
        let mut x = X::new();
        if flags & 8 == 0 {
            // `106f47`: over definition `+c8`, zero when `|+c8|` is below
            // the floor.
            x.fld(self.d(h, 0xc8));
            x.fabs();
            x.fld(h.f32_at(addr::EPSILON));
            let f = x.fcomip(1);
            x.fstp_st(0);
            if f & 0x41 == 0 {
                return Some(Out::Value(0.0));
            }
            x.fld(self.b(h, 0x144));
            x.fabs();
            x.fdiv(self.d(h, 0xc8));
            return Some(Out::Clamp(self.spill(h, &mut x)));
        }
        if flags & 0x20 != 0 {
            return Some(Out::Value(0.0));
        }
        // `106f15`: over `|body +164|`, zero when it is below the floor.
        x.fld(self.b(h, 0x164));
        x.fabs();
        x.fld_st(0);
        x.fld(h.f32_at(addr::EPSILON));
        let f = x.fcomip(1);
        x.fstp_st(0);
        if f & 0x41 == 0 {
            // `106fd0`.
            x.fstp_st(0);
            return Some(Out::Value(0.0));
        }
        x.fld(self.b(h, 0x144));
        x.fabs();
        x.div_st(1);
        let v = self.spill(h, &mut x);
        x.fstp_st(0);
        Some(Out::Clamp(v))
    }

    /// `fstp dword [esp+8]` (the object's argument slot) and `movss xmm0`
    /// from it.
    fn spill<H: GuestMem>(&self, h: &mut H, x: &mut X) -> f32 {
        let at = self.esp.wrapping_add(4);
        let v = x.fstp_f32();
        h.put_f32(at, v);
        h.f32_at(at)
    }
}

/// The game thread's x87 control word: 53-bit precision, round to
/// nearest, every exception masked.
const CONTROL: u16 = 0x027f;

/// An x87 stack over the `x87` crate's model.
struct X(X87Abi);

impl X {
    fn new() -> Self {
        X(X87Abi { control: CONTROL, ..Default::default() })
    }
    fn ok(code: u32) {
        if code & abi::status::MASK != abi::status::OK {
            logging::gap!((), "device import 106d70: the x87 model does not take a step ({code:#x})");
        }
    }
    /// `fld dword`.
    fn fld(&mut self, v: f32) {
        Self::ok(abi::ld_f32(&mut self.0, v.to_bits()));
    }
    /// `fld st(i)`.
    fn fld_st(&mut self, i: u32) {
        Self::ok(abi::ld_st(&mut self.0, i));
    }
    /// `fstp st(i)`.
    fn fstp_st(&mut self, i: u32) {
        Self::ok(abi::st_st(&mut self.0, i, true));
    }
    fn fabs(&mut self) {
        Self::ok(abi::unary(&mut self.0, unary_op::ABS));
    }
    /// `fdiv dword`.
    fn fdiv(&mut self, v: f32) {
        Self::ok(abi::arith(&mut self.0, arith_op::DIV, 0, src_kind::F32, u64::from(v.to_bits())));
    }
    /// `fdiv st, st(i)`.
    fn div_st(&mut self, i: u32) {
        Self::ok(abi::arith(&mut self.0, arith_op::DIV, 0, src_kind::ST, u64::from(i)));
    }
    /// `fcomip st, st(i)`: the EFLAGS bits (ZF `0x40`, PF `0x04`, CF `0x01`).
    fn fcomip(&mut self, i: u32) -> u32 {
        let r = abi::cmp(&mut self.0, 0, src_kind::ST, u64::from(i), 1, true);
        Self::ok(r);
        r & 0x45
    }
    /// `fstp dword`.
    fn fstp_f32(&mut self) -> f32 {
        let (code, store) = abi::st_f32(&self.0, 0);
        Self::ok(code);
        abi::store_commit(&mut self.0, store.status, true);
        f32::from_bits(store.value)
    }
}
