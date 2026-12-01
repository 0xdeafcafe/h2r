//! A recipe evaluated over a byte memory: the reference every backend's
//! translation is tested against, and how the recipes themselves are
//! tested (`tests/fastmem.rs`, `tests/direct.rs`). Addresses are plain
//! `u64`s into a sparse little-endian memory; a pointer of the recipe's
//! layout is one of them.

use std::collections::HashMap;

use crate::steps::{Bin, Cmp, Env, FBin, FCmp, Recipe, Target, Ty, Walked, walk, walk_after};

/// A sparse little-endian byte memory, every byte 0 until written.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    bytes: HashMap<u64, u8>,
}

impl Memory {
    pub fn read(&self, at: u64, n: u32) -> u64 {
        (0..n).fold(0, |v, i| v | u64::from(*self.bytes.get(&(at + u64::from(i))).unwrap_or(&0)) << (8 * i))
    }

    pub fn write(&mut self, at: u64, n: u32, v: u64) {
        for i in 0..n {
            self.bytes.insert(at + u64::from(i), (v >> (8 * i)) as u8);
        }
    }

    pub fn u32(&self, at: u64) -> u32 {
        self.read(at, 4) as u32
    }

    pub fn u64(&self, at: u64) -> u64 {
        self.read(at, 8)
    }

    pub fn set_u32(&mut self, at: u64, v: u32) {
        self.write(at, 4, u64::from(v));
    }

    pub fn set_u64(&mut self, at: u64, v: u64) {
        self.write(at, 8, v);
    }

    /// The bytes that are not 0, sorted: two memories compare by these.
    pub fn snapshot(&self) -> Vec<(u64, u8)> {
        let mut v: Vec<_> = self.bytes.iter().filter(|(_, b)| **b != 0).map(|(a, b)| (*a, *b)).collect();
        v.sort();
        v
    }
}

/// How a recipe ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ran {
    /// Every check held: the result (0 for none). [`Recipe::after`] has
    /// run too.
    Done(u64),
    /// A check failed; the fallback's turn.
    Fallback,
}

struct Eval<'a> {
    mem: &'a mut Memory,
    params: &'a [u64],
    /// The gate, while the walk holds it: where it is.
    held: Option<u64>,
}

fn bin(op: Bin, ty: Ty, a: u64, b: u64) -> u64 {
    ty.wrap(match op {
        Bin::Add => a.wrapping_add(b),
        Bin::Sub => a.wrapping_sub(b),
        Bin::Mul => a.wrapping_mul(b),
        Bin::And => a & b,
        Bin::Or => a | b,
        Bin::Xor => a ^ b,
        Bin::Shl => {
            assert!(b < u64::from(ty.bits()), "shift by {b}");
            a << b
        }
        Bin::ShrU => {
            assert!(b < u64::from(ty.bits()), "shift by {b}");
            a >> b
        }
        Bin::MinU => a.min(b),
        Bin::MaxU => a.max(b),
    })
}

/// A float value's bits as `f64` (an `F32`'s widened, which is exact).
fn fval(ty: Ty, v: u64) -> f64 {
    match ty {
        Ty::F32 => f64::from(f32::from_bits(v as u32)),
        Ty::F64 => f64::from_bits(v),
        _ => panic!("{ty:?} is not a float"),
    }
}

/// `x` as `ty`'s bits; a NaN is refused (a recipe never makes one).
fn fbits(ty: Ty, x: f64) -> u64 {
    assert!(!x.is_nan(), "a recipe made a NaN");
    match ty {
        Ty::F32 => u64::from((x as f32).to_bits()),
        _ => x.to_bits(),
    }
}

/// A float operation on `ty` rounded once to it, as the host does it.
fn float(op: FBin, ty: Ty, a: u64, b: u64) -> u64 {
    if ty == Ty::F32 {
        let (x, y) = (f32::from_bits(a as u32), f32::from_bits(b as u32));
        let r = match op {
            FBin::Add => x + y,
            FBin::Sub => x - y,
            FBin::Mul => x * y,
            FBin::Div => x / y,
        };
        return fbits(ty, f64::from(r));
    }
    let (x, y) = (f64::from_bits(a), f64::from_bits(b));
    fbits(
        ty,
        match op {
            FBin::Add => x + y,
            FBin::Sub => x - y,
            FBin::Mul => x * y,
            FBin::Div => x / y,
        },
    )
}

impl Target for Eval<'_> {
    type Val = u64;
    fn param(&mut self, k: usize, ty: Ty) -> u64 {
        ty.wrap(self.params[k])
    }
    fn konst(&mut self, ty: Ty, v: u64) -> u64 {
        ty.wrap(v)
    }
    fn load(&mut self, ty: Ty, base: u64, off: u32) -> u64 {
        self.mem.read(base + u64::from(off), ty.bits() / 8)
    }
    fn store(&mut self, ty: Ty, base: u64, off: u32, value: u64) {
        self.mem.write(base + u64::from(off), ty.bits() / 8, value);
    }
    fn bin(&mut self, op: Bin, ty: Ty, a: u64, b: u64) -> u64 {
        bin(op, ty, a, b)
    }
    fn cmp(&mut self, op: Cmp, _: Ty, a: u64, b: u64) -> u64 {
        u64::from(match op {
            Cmp::Eq => a == b,
            Cmp::Ne => a != b,
            Cmp::LtU => a < b,
            Cmp::LeU => a <= b,
            Cmp::GtU => a > b,
            Cmp::GeU => a >= b,
        })
    }
    fn zext(&mut self, _: Ty, to: Ty, v: u64) -> u64 {
        to.wrap(v)
    }
    fn bits(&mut self, _: Ty, _: Ty, v: u64) -> u64 {
        v
    }
    fn float(&mut self, op: FBin, ty: Ty, a: u64, b: u64) -> u64 {
        float(op, ty, a, b)
    }
    fn sqrt(&mut self, ty: Ty, a: u64) -> u64 {
        match ty {
            Ty::F32 => fbits(ty, f64::from(f32::from_bits(a as u32).sqrt())),
            _ => fbits(ty, f64::from_bits(a).sqrt()),
        }
    }
    fn promote(&mut self, a: u64) -> u64 {
        fval(Ty::F32, a).to_bits()
    }
    fn from_int(&mut self, to: Ty, a: u64) -> u64 {
        let i = a as u32 as i32;
        match to {
            Ty::F32 => u64::from((i as f32).to_bits()),
            _ => f64::from(i).to_bits(),
        }
    }
    fn fcmp(&mut self, op: FCmp, ty: Ty, a: u64, b: u64) -> u64 {
        let (x, y) = (fval(ty, a), fval(ty, b));
        u64::from(match op {
            FCmp::Eq => x == y,
            FCmp::Lt => x < y,
        })
    }
    fn select(&mut self, _: Ty, c: u64, a: u64, b: u64) -> u64 {
        if c != 0 { a } else { b }
    }
    fn require(&mut self, cond: u64, holding: bool) -> bool {
        if cond == 0 && holding {
            let at = self.held.take().expect("holding the gate");
            self.release(at);
        }
        cond != 0
    }
    fn take_gate(&mut self, base: u64, off: u32) -> bool {
        let at = base + u64::from(off);
        if self.mem.u32(at) != 0 {
            return false;
        }
        self.mem.set_u32(at, crate::fastmem::GATE_HELD);
        self.held = Some(at);
        true
    }
    fn release_gate(&mut self, base: u64, off: u32) {
        self.held = None;
        self.release(base + u64::from(off));
    }
    fn atomic_or(&mut self, addr: u64, value: u64) {
        let v = self.mem.u32(addr) | value as u32;
        self.mem.set_u32(addr, v);
    }
    fn begin_when(&mut self, cond: u64) -> bool {
        cond != 0
    }
    fn end_when(&mut self) {}
}

impl Eval<'_> {
    fn release(&mut self, at: u64) {
        let v = self.mem.u32(at) & !crate::fastmem::GATE_HELD;
        self.mem.set_u32(at, v);
    }
}

/// Run `r` on `mem` with `params`: its path, then (when it got to the end)
/// `between` (what the caller does with the result: the access itself),
/// then its [`Recipe::after`].
pub fn run_with(r: &Recipe, mem: &mut Memory, params: &[u64], between: impl FnOnce(&mut Memory, u64)) -> Ran {
    assert_eq!(params.len(), r.params.len(), "{}: parameters", r.name);
    let mut e = Eval { mem, params, held: None };
    let mut env = Env::new(r);
    match walk(r, &mut e, &mut env) {
        Walked::Fallback => {
            assert!(e.held.is_none(), "{}: left for the fallback holding the gate", r.name);
            Ran::Fallback
        }
        Walked::Done(v) => {
            let v = v.unwrap_or(0);
            between(e.mem, v);
            walk_after(r, &mut e, &mut env);
            assert!(e.held.is_none(), "{}: ended holding the gate", r.name);
            Ran::Done(v)
        }
    }
}

/// [`run_with`] with nothing between the path and its after-steps.
pub fn run(r: &Recipe, mem: &mut Memory, params: &[u64]) -> Ran {
    run_with(r, mem, params, |_, _| {})
}
