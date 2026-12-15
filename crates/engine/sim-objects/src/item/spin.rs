//! The item spin `0x10d5f0` (`ITEM_SPIN`) as a typed kernel over guest
//! memory (docs/engine/sim-objects/object-update.md, "The item follow"):
//! the turn the follow applies next tick, from the angular velocity.
//!
//! The angular velocity `+94` is copied to the frame (`0x10` bytes below
//! the entry's `ESP`: the length at `+0`, the vector at `+4`), its length
//! taken on the x87 stack (53-bit sums, `fsqrt`). Not shorter than
//! `[45dbdc]` (`1e-4`): the vector is divided by the length (`divss`
//! once, then three `mulss`); longer than `[45dc70]` (`0.001`) and not held
//! by physics (`+c1` bit 0): body `+12c` bit 4 is set, the unit axis goes
//! to `+158`, and `fsin`/`fcos` of length times the step to `+164` and
//! `+168`. Otherwise bit 4 is cleared, `+164` is 0 and `+168` is 1.
//!
//! Called by the item update, the follow (both Rust, at retail's `ESP`)
//! and the impulse `0x10cf80` (a guest call into its entry). Nothing
//! reads its `eax` (the body). An x87 step the model refuses is logged as
//! a gap once and the step's result stands.

use x87::abi::{self as fp, ARITH_POP, X87Abi, arith_op, src_kind, unary_op};

use crate::damage::guest::GuestMem;
use crate::projectile_hit::fpu::CONTROL_WORD;
use crate::sse::Sse;

/// The frame below the entry's `ESP`.
pub const FRAME: u32 = 0x10;

const OBJECTS: u32 = 0x004e_0300;
const GAME_TIME: u32 = 0x0051_0c54;
/// `[45dbdc]`, `1e-4`.
const SMALL: u32 = 0x38d1_b717;
/// `[45dc70]`, `0.001`: the slowest spin that turns.
const TURNING: u32 = 0x3a83_126f;

/// The x87 stack of the length and the angle. A refusal is a named gap.
struct X87(X87Abi);

impl X87 {
    fn new() -> Self {
        X87(X87Abi { control: CONTROL_WORD, ..X87Abi::default() })
    }
    fn ok(&self, what: &str, code: u32) {
        if code & fp::status::MASK != fp::status::OK || self.0.status & fp::SW_ES != 0 {
            logging::gap!((), "item spin: the x87 model refuses the {what} ({code:#x}); its result stands");
        }
    }
    fn ld(&mut self, bits: u32) {
        let c = fp::ld_f32(&mut self.0, bits);
        self.ok("fld", c);
    }
    fn mul(&mut self, bits: u32) {
        let c = fp::arith(&mut self.0, arith_op::MUL, 0, src_kind::F32, u64::from(bits));
        self.ok("fmul", c);
    }
    fn faddp(&mut self) {
        let c = fp::arith(&mut self.0, arith_op::ADD | ARITH_POP, 1, src_kind::ST, 0);
        self.ok("faddp", c);
    }
    fn unary(&mut self, what: &str, op: u32) {
        let c = fp::unary(&mut self.0, op);
        self.ok(what, c);
    }
    fn dup(&mut self) {
        let c = fp::ld_st(&mut self.0, 0);
        self.ok("fld st", c);
    }
    /// `fst dword` (`pop` false) or `fstp dword`.
    fn store(&mut self, pop: bool) -> u32 {
        let (c, st) = fp::st_f32(&self.0, 0);
        self.ok("fst", c);
        fp::store_commit(&mut self.0, st.status, pop);
        st.value
    }
    /// `fcompi st, st(1)`: `st(0)` above `st(1)` (`ja`).
    fn above_pop(&mut self) -> bool {
        let flags = fp::cmp(&mut self.0, 0, src_kind::ST, 1, 1, true);
        self.ok("fcomip", flags);
        flags & (fp::EFL_CF | fp::EFL_ZF) == 0
    }
    /// `fstp st(0)`.
    fn drop_top(&mut self) {
        let c = fp::st_st(&mut self.0, 0, true);
        self.ok("fstp st", c);
    }
}

/// `0x10d5f0 (object: eax)`; `ret`. `esp` is the entry's. Its `eax`, the
/// body.
pub fn spin<H: GuestMem + ?Sized>(h: &mut H, esp: u32, object: u32) -> u32 {
    let l = esp.wrapping_sub(FRAME);
    let headers = h.read_u32(h.read_u32(OBJECTS).wrapping_add(0x44));
    let body = h.read_u32(headers.wrapping_add((object & 0xffff).wrapping_mul(12)).wrapping_add(8));
    let angular = body.wrapping_add(0x94);
    let x = h.read_u32(angular);
    h.write_u32(l + 4, x);
    let y = h.read_u32(angular + 4);
    let z = h.read_u32(angular + 8);
    h.write_u32(l + 0xc, z);
    let mut f = X87::new();
    f.ld(h.read_u32(l + 0xc));
    f.mul(h.read_u32(l + 0xc));
    h.write_u32(l + 8, y);
    f.ld(h.read_u32(l + 8));
    f.mul(h.read_u32(l + 8));
    f.faddp();
    f.ld(h.read_u32(l + 4));
    f.mul(h.read_u32(l + 4));
    f.faddp();
    f.unary("fsqrt", unary_op::SQRT);
    let length = f.store(false);
    h.write_u32(l, length);
    f.unary("fabs", unary_op::ABS);
    f.ld(SMALL);
    let short = f.above_pop();
    f.drop_top();
    let one = 1.0f32;
    if !short {
        let length = h.f32_at(l);
        let turning = Sse::new().above(length, f32::from_bits(TURNING));
        let inverse = Sse::new().div(one, length);
        let v = Sse::new().mul(inverse, h.f32_at(l + 4));
        h.put_f32(l + 4, v);
        let v = Sse::new().mul(h.f32_at(l + 8), inverse);
        h.put_f32(l + 8, v);
        let v = Sse::new().mul(h.f32_at(l + 0xc), inverse);
        h.put_f32(l + 0xc, v);
        if turning && h.read_u8(body.wrapping_add(0xc1)) & 1 == 0 {
            let time = h.read_u32(GAME_TIME);
            f.ld(h.read_u32(l));
            f.mul(h.read_u32(time.wrapping_add(4)));
            let flags = h.read_u8(body.wrapping_add(0x12c)) | 0x10;
            h.write_u8(body.wrapping_add(0x12c), flags);
            let a = h.read_u32(l + 4);
            f.dup();
            h.write_u32(body.wrapping_add(0x158), a);
            f.unary("fsin", unary_op::SIN);
            let a = h.read_u32(l + 8);
            h.write_u32(body.wrapping_add(0x15c), a);
            let a = h.read_u32(l + 0xc);
            h.write_u32(body.wrapping_add(0x160), a);
            let sin = f.store(true);
            h.write_u32(body.wrapping_add(0x164), sin);
            f.unary("fcos", unary_op::COS);
            let cos = f.store(true);
            h.write_u32(body.wrapping_add(0x168), cos);
            return body;
        }
    }
    let flags = h.read_u8(body.wrapping_add(0x12c)) & !0x10;
    h.write_u8(body.wrapping_add(0x12c), flags);
    h.put_f32(body.wrapping_add(0x164), 0.0);
    h.put_f32(body.wrapping_add(0x168), one);
    body
}
