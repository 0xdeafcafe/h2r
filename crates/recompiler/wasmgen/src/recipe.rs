//! A shared lowering recipe (`lowering::steps`) translated into one wasm
//! function of the module: the recipe's parameters are the function's, a
//! failed check returns the function's fallback answer, and the path's
//! end returns the recipe's result. Each value is a local, a constant is
//! pushed where it is used. docs/recompiler/lowering/lowering.md.

use lowering::steps::{Bin, Cmp, Env, FBin, FCmp, Recipe, Target, Ty, Walked, walk};
use wasm_encoder::{BlockType, Instruction as I, MemArg, ValType};

fn vt(t: Ty) -> ValType {
    match t {
        Ty::I32 => ValType::I32,
        Ty::I64 => ValType::I64,
        Ty::F32 => ValType::F32,
        Ty::F64 => ValType::F64,
    }
}

fn mem(offset: u32, t: Ty) -> MemArg {
    let align = if t.bits() == 64 { 3 } else { 2 };
    MemArg { offset: u64::from(offset), align, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

/// A value: a local, or a constant pushed at each use.
#[derive(Clone, Copy)]
enum W {
    Local(u32),
    Const(Ty, u64),
}

struct Wasm {
    ops: Vec<I<'static>>,
    /// Locals after the parameters, by type.
    locals: Vec<ValType>,
    n_params: u32,
    fallback: i32,
}

impl Wasm {
    fn push(&mut self, v: W) {
        self.ops.push(match v {
            W::Local(l) => I::LocalGet(l),
            W::Const(Ty::I32, c) => I::I32Const(c as u32 as i32),
            W::Const(Ty::I64, c) => I::I64Const(c as i64),
            W::Const(Ty::F32, c) => I::F32Const(wasm_encoder::Ieee32::new(c as u32)),
            W::Const(Ty::F64, c) => I::F64Const(wasm_encoder::Ieee64::new(c)),
        });
    }

    /// Set what is on the stack into a new local of type `t`.
    fn define(&mut self, t: Ty) -> W {
        let l = self.n_params + self.locals.len() as u32;
        self.locals.push(vt(t));
        self.ops.push(I::LocalSet(l));
        W::Local(l)
    }
}

impl Target for Wasm {
    type Val = W;

    fn param(&mut self, k: usize, _: Ty) -> W {
        W::Local(k as u32)
    }

    fn konst(&mut self, ty: Ty, v: u64) -> W {
        W::Const(ty, v)
    }

    fn load(&mut self, ty: Ty, base: W, off: u32) -> W {
        self.push(base);
        self.ops.push(match ty {
            Ty::I32 => I::I32Load(mem(off, ty)),
            Ty::I64 => I::I64Load(mem(off, ty)),
            Ty::F32 => I::F32Load(mem(off, ty)),
            Ty::F64 => I::F64Load(mem(off, ty)),
        });
        self.define(ty)
    }

    fn store(&mut self, ty: Ty, base: W, off: u32, value: W) {
        self.push(base);
        self.push(value);
        self.ops.push(match ty {
            Ty::I32 => I::I32Store(mem(off, ty)),
            Ty::I64 => I::I64Store(mem(off, ty)),
            Ty::F32 => I::F32Store(mem(off, ty)),
            Ty::F64 => I::F64Store(mem(off, ty)),
        });
    }

    fn bin(&mut self, op: Bin, ty: Ty, a: W, b: W) -> W {
        let wide = ty == Ty::I64;
        match op {
            Bin::MinU | Bin::MaxU => {
                // select(a, b, a < b) or select(a, b, a > b).
                self.push(a);
                self.push(b);
                self.push(a);
                self.push(b);
                self.ops.push(match (op, wide) {
                    (Bin::MinU, false) => I::I32LtU,
                    (Bin::MinU, true) => I::I64LtU,
                    (_, false) => I::I32GtU,
                    (_, true) => I::I64GtU,
                });
                self.ops.push(I::Select);
            }
            _ => {
                self.push(a);
                self.push(b);
                self.ops.push(match (op, wide) {
                    (Bin::Add, false) => I::I32Add,
                    (Bin::Add, true) => I::I64Add,
                    (Bin::Sub, false) => I::I32Sub,
                    (Bin::Sub, true) => I::I64Sub,
                    (Bin::Mul, false) => I::I32Mul,
                    (Bin::Mul, true) => I::I64Mul,
                    (Bin::And, false) => I::I32And,
                    (Bin::And, true) => I::I64And,
                    (Bin::Or, false) => I::I32Or,
                    (Bin::Or, true) => I::I64Or,
                    (Bin::Xor, false) => I::I32Xor,
                    (Bin::Xor, true) => I::I64Xor,
                    (Bin::Shl, false) => I::I32Shl,
                    (Bin::Shl, true) => I::I64Shl,
                    (Bin::ShrU, false) => I::I32ShrU,
                    (Bin::ShrU, true) => I::I64ShrU,
                    (Bin::MinU | Bin::MaxU, _) => unreachable!("above"),
                });
            }
        }
        self.define(ty)
    }

    fn cmp(&mut self, op: Cmp, ty: Ty, a: W, b: W) -> W {
        self.push(a);
        self.push(b);
        let wide = ty == Ty::I64;
        self.ops.push(match (op, wide) {
            (Cmp::Eq, false) => I::I32Eq,
            (Cmp::Eq, true) => I::I64Eq,
            (Cmp::Ne, false) => I::I32Ne,
            (Cmp::Ne, true) => I::I64Ne,
            (Cmp::LtU, false) => I::I32LtU,
            (Cmp::LtU, true) => I::I64LtU,
            (Cmp::LeU, false) => I::I32LeU,
            (Cmp::LeU, true) => I::I64LeU,
            (Cmp::GtU, false) => I::I32GtU,
            (Cmp::GtU, true) => I::I64GtU,
            (Cmp::GeU, false) => I::I32GeU,
            (Cmp::GeU, true) => I::I64GeU,
        });
        self.define(Ty::I32)
    }

    fn zext(&mut self, from: Ty, to: Ty, v: W) -> W {
        if from == to {
            return v;
        }
        self.push(v);
        self.ops.push(I::I64ExtendI32U);
        self.define(to)
    }

    fn bits(&mut self, from: Ty, to: Ty, v: W) -> W {
        self.push(v);
        self.ops.push(match from {
            Ty::I32 => I::F32ReinterpretI32,
            Ty::I64 => I::F64ReinterpretI64,
            Ty::F32 => I::I32ReinterpretF32,
            Ty::F64 => I::I64ReinterpretF64,
        });
        self.define(to)
    }

    fn float(&mut self, op: FBin, ty: Ty, a: W, b: W) -> W {
        self.push(a);
        self.push(b);
        let wide = ty == Ty::F64;
        self.ops.push(match (op, wide) {
            (FBin::Add, false) => I::F32Add,
            (FBin::Add, true) => I::F64Add,
            (FBin::Sub, false) => I::F32Sub,
            (FBin::Sub, true) => I::F64Sub,
            (FBin::Mul, false) => I::F32Mul,
            (FBin::Mul, true) => I::F64Mul,
            (FBin::Div, false) => I::F32Div,
            (FBin::Div, true) => I::F64Div,
        });
        self.define(ty)
    }

    fn sqrt(&mut self, ty: Ty, a: W) -> W {
        self.push(a);
        self.ops.push(if ty == Ty::F64 { I::F64Sqrt } else { I::F32Sqrt });
        self.define(ty)
    }

    fn promote(&mut self, a: W) -> W {
        self.push(a);
        self.ops.push(I::F64PromoteF32);
        self.define(Ty::F64)
    }

    fn from_int(&mut self, to: Ty, a: W) -> W {
        self.push(a);
        self.ops.push(if to == Ty::F64 { I::F64ConvertI32S } else { I::F32ConvertI32S });
        self.define(to)
    }

    fn fcmp(&mut self, op: FCmp, ty: Ty, a: W, b: W) -> W {
        self.push(a);
        self.push(b);
        let wide = ty == Ty::F64;
        self.ops.push(match (op, wide) {
            (FCmp::Eq, false) => I::F32Eq,
            (FCmp::Eq, true) => I::F64Eq,
            (FCmp::Lt, false) => I::F32Lt,
            (FCmp::Lt, true) => I::F64Lt,
        });
        self.define(Ty::I32)
    }

    fn select(&mut self, ty: Ty, c: W, a: W, b: W) -> W {
        self.push(a);
        self.push(b);
        self.push(c);
        self.ops.push(I::Select);
        self.define(ty)
    }

    fn require(&mut self, cond: W, holding: bool) -> bool {
        assert!(!holding, "the wasm runtime's layout takes no gate");
        self.push(cond);
        self.ops.extend([I::I32Eqz, I::If(BlockType::Empty), I::I32Const(self.fallback), I::Return, I::End]);
        true
    }

    fn take_gate(&mut self, _: W, _: u32) -> bool {
        panic!("the wasm runtime's layout takes no gate (lowering::fastmem::Layout::WASM32)")
    }

    fn release_gate(&mut self, _: W, _: u32) {
        panic!("the wasm runtime's layout takes no gate (lowering::fastmem::Layout::WASM32)")
    }

    fn atomic_or(&mut self, addr: W, value: W) {
        // One thread owns the context, and the word: a plain OR.
        self.push(addr);
        self.push(addr);
        self.ops.push(I::I32Load(mem(0, Ty::I32)));
        self.push(value);
        self.ops.push(I::I32Or);
        self.ops.push(I::I32Store(mem(0, Ty::I32)));
    }

    fn begin_when(&mut self, cond: W) -> bool {
        self.push(cond);
        self.ops.push(I::If(BlockType::Empty));
        true
    }

    fn end_when(&mut self) {
        self.ops.push(I::End);
    }
}

/// `r` as a function `(params) -> i32`: the recipe's result when every
/// check holds, `fallback` when one fails. A recipe with no result
/// answers `done`.
pub fn function(r: &Recipe, fallback: i32, done: i32) -> wasm_encoder::Function {
    assert!(r.after.is_empty(), "{}: steps after the result have no place in one function", r.name);
    let mut w = Wasm { ops: Vec::with_capacity(256), locals: Vec::new(), n_params: r.params.len() as u32, fallback };
    let mut env = Env::new(r);
    let Walked::Done(result) = walk(r, &mut w, &mut env) else { unreachable!("a code generator walks to the end") };
    match result {
        Some(v) => w.push(v),
        None => w.ops.push(I::I32Const(done)),
    }
    w.ops.push(I::End);
    let mut f = wasm_encoder::Function::new_with_locals_types(w.locals.iter().copied());
    for i in &w.ops {
        f.instruction(i);
    }
    f
}
