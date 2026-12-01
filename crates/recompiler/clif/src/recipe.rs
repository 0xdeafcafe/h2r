//! A shared lowering recipe (`lowering::steps`) translated into the
//! function being built: each step is the Cranelift instruction it names.
//! A failed check branches to the caller's cold fallback block (through a
//! block that lets the gate go, once a recipe holds it); a `When` body is
//! a cold block of its own. docs/recompiler/lowering/lowering.md.

use std::sync::OnceLock;

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self as cir, AtomicRmwOp, Block, InstBuilder, MemFlagsData, Type, types};
use cranelift_frontend::FunctionBuilder;
use lowering::fastmem::{self, Need, Span};
use lowering::steps::{Bin, Cmp, Recipe, Target, Ty};

/// The access recipe for `bytes` bytes, a load or a store, on the native
/// layout: built once per process.
pub fn access(write: bool, bytes: u32) -> &'static Recipe {
    const WIDTHS: [u32; 6] = [1, 2, 4, 8, 10, 16];
    static ALL: OnceLock<Vec<Recipe>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        [Need::Read, Need::Write]
            .into_iter()
            .flat_map(|need| WIDTHS.map(|n| fastmem::access(&crate::abi::FAST_LAYOUT, need, Span::Bytes(n))))
            .collect()
    });
    let w = WIDTHS.iter().position(|&n| n == bytes).unwrap_or_else(|| panic!("an access of {bytes} bytes"));
    &all[usize::from(write) * WIDTHS.len() + w]
}

fn mf() -> MemFlagsData {
    MemFlagsData::new().with_notrap()
}

fn cty(t: Ty) -> Type {
    match t {
        Ty::I32 => types::I32,
        Ty::I64 => types::I64,
    }
}

/// The function being built as a recipe's [`Target`]: `params` are the
/// recipe's parameters, `fallback` the block a failed check goes to.
pub struct Clif<'f, 'b> {
    pub b: &'f mut FunctionBuilder<'b>,
    pub params: &'f [cir::Value],
    pub fallback: Block,
    /// Once the gate is held: the block that lets it go, then falls back.
    release: Option<Block>,
    /// Each open `When`'s continuation.
    whens: Vec<Block>,
}

impl<'f, 'b> Clif<'f, 'b> {
    pub fn new(b: &'f mut FunctionBuilder<'b>, params: &'f [cir::Value], fallback: Block) -> Self {
        Clif { b, params, fallback, release: None, whens: Vec::new() }
    }

    /// `v` as type `t`: a comparison's `i8` widened.
    fn fit(&mut self, v: cir::Value, t: Ty) -> cir::Value {
        let want = cty(t);
        if self.b.func.dfg.value_type(v) == want { v } else { self.b.ins().uextend(want, v) }
    }

    /// Go on in a new block when `ok`, else to `bad`.
    fn next(&mut self, ok: cir::Value, bad: Block) {
        let go = self.b.create_block();
        self.b.ins().brif(ok, go, &[], bad, &[]);
        self.b.switch_to_block(go);
    }

    fn release(&mut self, gate: cir::Value) {
        let keep = self.b.ins().iconst(types::I32, i64::from(!fastmem::GATE_HELD));
        self.b.ins().atomic_rmw(types::I32, mf(), AtomicRmwOp::And, gate, keep);
    }
}

impl Target for Clif<'_, '_> {
    type Val = cir::Value;

    fn param(&mut self, k: usize, _: Ty) -> cir::Value {
        self.params[k]
    }

    fn konst(&mut self, ty: Ty, v: u64) -> cir::Value {
        self.b.ins().iconst(cty(ty), v as i64)
    }

    fn load(&mut self, ty: Ty, base: cir::Value, off: u32) -> cir::Value {
        self.b.ins().load(cty(ty), mf(), base, off as i32)
    }

    fn store(&mut self, ty: Ty, base: cir::Value, off: u32, value: cir::Value) {
        let v = self.fit(value, ty);
        self.b.ins().store(mf(), v, base, off as i32);
    }

    fn bin(&mut self, op: Bin, ty: Ty, a: cir::Value, b: cir::Value) -> cir::Value {
        let (a, b) = (self.fit(a, ty), self.fit(b, ty));
        let i = self.b.ins();
        match op {
            Bin::Add => i.iadd(a, b),
            Bin::Sub => i.isub(a, b),
            Bin::Mul => i.imul(a, b),
            Bin::And => i.band(a, b),
            Bin::Or => i.bor(a, b),
            Bin::Shl => i.ishl(a, b),
            Bin::ShrU => i.ushr(a, b),
            Bin::MinU => i.umin(a, b),
            Bin::MaxU => i.umax(a, b),
        }
    }

    fn cmp(&mut self, op: Cmp, ty: Ty, a: cir::Value, b: cir::Value) -> cir::Value {
        let (a, b) = (self.fit(a, ty), self.fit(b, ty));
        let cc = match op {
            Cmp::Eq => IntCC::Equal,
            Cmp::Ne => IntCC::NotEqual,
            Cmp::LtU => IntCC::UnsignedLessThan,
            Cmp::LeU => IntCC::UnsignedLessThanOrEqual,
            Cmp::GtU => IntCC::UnsignedGreaterThan,
            Cmp::GeU => IntCC::UnsignedGreaterThanOrEqual,
        };
        self.b.ins().icmp(cc, a, b)
    }

    fn zext(&mut self, from: Ty, to: Ty, v: cir::Value) -> cir::Value {
        let v = self.fit(v, from);
        self.b.ins().uextend(cty(to), v)
    }

    fn require(&mut self, cond: cir::Value, holding: bool) -> bool {
        let bad = if holding { self.release.expect("a release block once the gate is held") } else { self.fallback };
        self.next(cond, bad);
        true
    }

    fn take_gate(&mut self, base: cir::Value, off: u32) -> bool {
        let gate = self.b.ins().iadd_imm_u(base, i64::from(off));
        let zero = self.b.ins().iconst(types::I32, 0);
        let held = self.b.ins().iconst(types::I32, i64::from(fastmem::GATE_HELD));
        let was = self.b.ins().atomic_cas(mf(), gate, zero, held);
        let taken = self.b.ins().icmp_imm_u(IntCC::Equal, was, 0i64);
        self.next(taken, self.fallback);
        // Holding the gate: every way to the fallback lets it go first.
        let here = self.b.current_block().expect("in a block");
        let release = self.b.create_block();
        self.b.set_cold_block(release);
        self.b.switch_to_block(release);
        self.release(gate);
        self.b.ins().jump(self.fallback, &[]);
        self.b.switch_to_block(here);
        self.release = Some(release);
        true
    }

    fn release_gate(&mut self, base: cir::Value, off: u32) {
        let gate = self.b.ins().iadd_imm_u(base, i64::from(off));
        self.release(gate);
    }

    fn atomic_or(&mut self, addr: cir::Value, value: cir::Value) {
        let v = self.fit(value, Ty::I32);
        self.b.ins().atomic_rmw(types::I32, mf(), AtomicRmwOp::Or, addr, v);
    }

    fn begin_when(&mut self, cond: cir::Value) -> bool {
        let (body, cont) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(body);
        self.b.ins().brif(cond, body, &[], cont, &[]);
        self.b.switch_to_block(body);
        self.whens.push(cont);
        true
    }

    fn end_when(&mut self) {
        let cont = self.whens.pop().expect("an open When");
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }
}
