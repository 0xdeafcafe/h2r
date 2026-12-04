//! The step language a recipe is written in (docs/recompiler/lowering/lowering.md,
//! "Recipes"): straight-line host operations on 32- and 64-bit integers
//! and on binary32 and binary64 floats, loads and stores at a host address plus a constant offset, checks that
//! leave for the recipe's fallback, rarely-taken blocks, and the three
//! atomic operations the runtime's structures need. Every value is
//! defined once ([`V`]) and has one type ([`Ty`]); a pointer is the
//! layout's pointer type, chosen when the recipe is built, so a backend
//! never decides a width.
//!
//! A backend translates a recipe by implementing [`Target`] and calling
//! [`walk`]: one call per step, in order. [`crate::model`] is the same
//! walk evaluated over a byte memory, which is how the recipes are tested
//! without a code generator.

/// A value: the index of the step that defines it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct V(pub u32);

/// A value's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    I32,
    I64,
    /// IEEE 754 binary32 and binary64. A backend carries them as the
    /// host's floats; the model as their bits.
    F32,
    F64,
}

impl Ty {
    pub fn bits(self) -> u32 {
        match self {
            Ty::I32 | Ty::F32 => 32,
            Ty::I64 | Ty::F64 => 64,
        }
    }

    pub fn is_float(self) -> bool {
        matches!(self, Ty::F32 | Ty::F64)
    }

    /// The integer type of the same width.
    pub fn int(self) -> Ty {
        if self.bits() == 32 { Ty::I32 } else { Ty::I64 }
    }

    /// The float type of the same width.
    pub fn float(self) -> Ty {
        if self.bits() == 32 { Ty::F32 } else { Ty::F64 }
    }

    /// A value of this type from `v`, truncated.
    pub fn wrap(self, v: u64) -> u64 {
        match self {
            Ty::I32 | Ty::F32 => v & 0xffff_ffff,
            Ty::I64 | Ty::F64 => v,
        }
    }
}

/// A two-operand operation; both operands and the result have one type.
/// Shifts take their amount in the same type and use it unmasked: every
/// recipe shifts by less than the width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    And,
    Or,
    Xor,
    Shl,
    ShrU,
    MinU,
    MaxU,
}

/// An unsigned or equality comparison: an `I32` of 0 or 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    LtU,
    LeU,
    GtU,
    GeU,
}

/// A float operation: both operands and the result have one float type,
/// rounded to nearest even with subnormals kept, as IEEE 754 has it. A
/// recipe only uses one where no NaN can come out (which NaN a host makes
/// is its own), and the model refuses a NaN result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FBin {
    Add,
    Sub,
    Mul,
    Div,
}

/// An ordered float comparison: an `I32` of 0 or 1. -0 equals +0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FCmp {
    Eq,
    Lt,
}

/// What defines a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// The recipe's parameter `k` ([`Recipe::params`]).
    Param(usize),
    Const(Ty, u64),
    /// A host load of the type at the pointer plus the offset.
    Load(Ty, V, u32),
    Bin(Bin, V, V),
    Cmp(Cmp, V, V),
    /// Zero-extend to the type (the same type: the value itself).
    Zext(Ty, V),
    /// The value's bits as the other type of its width (`I32` and `F32`,
    /// `I64` and `F64`).
    Bits(Ty, V),
    Float(FBin, V, V),
    /// The square root, rounded as [`FBin`]'s operations are.
    Sqrt(V),
    /// `F32` to `F64`, which is exact.
    Promote(V),
    /// A signed `I32` to the float type, rounded to nearest even.
    FromInt(Ty, V),
    FCmp(FCmp, V, V),
    /// The second value when the first (an `I32`) is not 0, else the
    /// third; the two have one type.
    Select(V, V, V),
}

/// One step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Let(V, Op),
    /// A host store of the value (its own type) at the pointer plus the
    /// offset.
    Store(V, u32, V),
    /// Go on only when the value is not 0; otherwise leave for the
    /// fallback, having changed nothing the fallback can see (after
    /// [`Step::TakeGate`], the gate is let go first).
    Require(V),
    /// Take the gate, the `u32` at the pointer plus the offset, from
    /// entirely clear: compare-and-swap 0 to [`crate::fastmem::GATE_HELD`].
    /// A [`Step::Require`] of the swap having succeeded; from here every
    /// way to the fallback, and the recipe's [`Recipe::after`], let it go.
    TakeGate(V, u32),
    /// Let the gate go: atomically clear its held bit alone, so a waiting
    /// guard is next.
    ReleaseGate(V, u32),
    /// Atomically OR the value (an `I32`) into the `u32` at the pointer.
    AtomicOr(V, V),
    /// Run the steps only when the value is not 0: a block the fast path
    /// rarely takes. Values defined inside are not used after it.
    When(V, Vec<Step>),
}

/// A recipe: what one lowering decision does, as steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// What the recipe is for, for messages and dumps.
    pub name: &'static str,
    /// Its parameters, in order: a name and a type.
    pub params: Vec<(&'static str, Ty)>,
    /// The pointer type of the layout it was built for.
    pub ptr: Ty,
    /// Every value's type, by index.
    pub types: Vec<Ty>,
    /// The path when every check holds.
    pub steps: Vec<Step>,
    /// What the path answers when it gets to the end.
    pub result: Option<V>,
    /// What the caller runs after using the result (the access itself),
    /// on the path that got to the end.
    pub after: Vec<Step>,
}

impl Recipe {
    pub fn ty(&self, v: V) -> Ty {
        self.types[v.0 as usize]
    }

    /// Whether any step takes the gate.
    pub fn gated(&self) -> bool {
        fn any(s: &[Step]) -> bool {
            s.iter().any(|s| match s {
                Step::TakeGate(..) => true,
                Step::When(_, b) => any(b),
                _ => false,
            })
        }
        any(&self.steps)
    }
}

/// Builds a recipe, typing each value as it is defined.
pub struct Builder {
    r: Recipe,
    /// Open [`Step::When`] bodies.
    open: Vec<(V, Vec<Step>)>,
}

impl Builder {
    pub fn new(name: &'static str, ptr: Ty) -> Builder {
        Builder {
            r: Recipe { name, params: Vec::new(), ptr, types: Vec::new(), steps: Vec::new(), result: None, after: Vec::new() },
            open: Vec::new(),
        }
    }

    fn push(&mut self, s: Step) {
        match self.open.last_mut() {
            Some((_, body)) => body.push(s),
            None => self.r.steps.push(s),
        }
    }

    fn def(&mut self, ty: Ty, op: Op) -> V {
        let v = V(self.r.types.len() as u32);
        self.r.types.push(ty);
        self.push(Step::Let(v, op));
        v
    }

    pub fn ty(&self, v: V) -> Ty {
        self.r.types[v.0 as usize]
    }

    pub fn ptr(&self) -> Ty {
        self.r.ptr
    }

    pub fn param(&mut self, name: &'static str, ty: Ty) -> V {
        let k = self.r.params.len();
        self.r.params.push((name, ty));
        self.def(ty, Op::Param(k))
    }

    pub fn konst(&mut self, ty: Ty, v: u64) -> V {
        self.def(ty, Op::Const(ty, ty.wrap(v)))
    }

    pub fn load(&mut self, ty: Ty, base: V, off: u32) -> V {
        debug_assert_eq!(self.ty(base), self.r.ptr, "{}: a load's base is a pointer", self.r.name);
        self.def(ty, Op::Load(ty, base, off))
    }

    pub fn store(&mut self, base: V, off: u32, value: V) {
        debug_assert_eq!(self.ty(base), self.r.ptr, "{}: a store's base is a pointer", self.r.name);
        self.push(Step::Store(base, off, value));
    }

    pub fn bin(&mut self, op: Bin, a: V, b: V) -> V {
        let t = self.ty(a);
        debug_assert_eq!(t, self.ty(b), "{}: {op:?} of two types", self.r.name);
        self.def(t, Op::Bin(op, a, b))
    }

    /// `op` with a constant of `a`'s type.
    pub fn bin_c(&mut self, op: Bin, a: V, c: u64) -> V {
        let k = self.konst(self.ty(a), c);
        self.bin(op, a, k)
    }

    pub fn cmp(&mut self, op: Cmp, a: V, b: V) -> V {
        debug_assert_eq!(self.ty(a), self.ty(b), "{}: {op:?} of two types", self.r.name);
        self.def(Ty::I32, Op::Cmp(op, a, b))
    }

    pub fn cmp_c(&mut self, op: Cmp, a: V, c: u64) -> V {
        let k = self.konst(self.ty(a), c);
        self.cmp(op, a, k)
    }

    pub fn zext(&mut self, to: Ty, v: V) -> V {
        if self.ty(v) == to {
            return v;
        }
        debug_assert_eq!((self.ty(v), to), (Ty::I32, Ty::I64));
        self.def(to, Op::Zext(to, v))
    }

    /// `v`'s bits as the other type of its width.
    pub fn bits(&mut self, v: V) -> V {
        let t = self.ty(v);
        let to = if t.is_float() { t.int() } else { t.float() };
        self.def(to, Op::Bits(to, v))
    }

    pub fn float(&mut self, op: FBin, a: V, b: V) -> V {
        let t = self.ty(a);
        debug_assert!(t.is_float() && t == self.ty(b), "{}: {op:?} of {t:?} and {:?}", self.r.name, self.ty(b));
        self.def(t, Op::Float(op, a, b))
    }

    pub fn sqrt(&mut self, a: V) -> V {
        let t = self.ty(a);
        debug_assert!(t.is_float(), "{}: sqrt of {t:?}", self.r.name);
        self.def(t, Op::Sqrt(a))
    }

    pub fn promote(&mut self, a: V) -> V {
        debug_assert_eq!(self.ty(a), Ty::F32, "{}: promote", self.r.name);
        self.def(Ty::F64, Op::Promote(a))
    }

    pub fn from_int(&mut self, to: Ty, a: V) -> V {
        debug_assert!(to.is_float() && self.ty(a) == Ty::I32, "{}: from_int", self.r.name);
        self.def(to, Op::FromInt(to, a))
    }

    pub fn fcmp(&mut self, op: FCmp, a: V, b: V) -> V {
        let t = self.ty(a);
        debug_assert!(t.is_float() && t == self.ty(b), "{}: {op:?} of two types", self.r.name);
        self.def(Ty::I32, Op::FCmp(op, a, b))
    }

    pub fn select(&mut self, c: V, a: V, b: V) -> V {
        let t = self.ty(a);
        debug_assert!(self.ty(c) == Ty::I32 && t == self.ty(b), "{}: select", self.r.name);
        self.def(t, Op::Select(c, a, b))
    }

    pub fn require(&mut self, cond: V) {
        self.push(Step::Require(cond));
    }

    pub fn take_gate(&mut self, base: V, off: u32) {
        self.push(Step::TakeGate(base, off));
    }

    pub fn release_gate(&mut self, base: V, off: u32) {
        self.push(Step::ReleaseGate(base, off));
    }

    pub fn atomic_or(&mut self, addr: V, value: V) {
        debug_assert_eq!(self.ty(value), Ty::I32);
        self.push(Step::AtomicOr(addr, value));
    }

    /// Open a [`Step::When`] on `cond`; [`Builder::end_when`] closes it.
    pub fn when(&mut self, cond: V) {
        self.open.push((cond, Vec::new()));
    }

    pub fn end_when(&mut self) {
        let (c, body) = self.open.pop().expect("an open When");
        self.push(Step::When(c, body));
    }

    /// End the path with `result`; the steps from here on are
    /// [`Recipe::after`].
    pub fn result(&mut self, v: Option<V>) {
        assert!(self.open.is_empty(), "{}: a When left open", self.r.name);
        self.r.result = v;
    }

    /// A step of [`Recipe::after`].
    pub fn after(&mut self, s: Step) {
        self.r.after.push(s);
    }

    pub fn finish(self) -> Recipe {
        assert!(self.open.is_empty(), "{}: a When left open", self.r.name);
        self.r
    }
}

/// What a backend provides to translate a recipe ([`walk`]). A code
/// generator emits each operation and always goes on; the model
/// ([`crate::model`]) evaluates them and stops at a failed check.
pub trait Target {
    type Val: Copy;
    fn param(&mut self, k: usize, ty: Ty) -> Self::Val;
    fn konst(&mut self, ty: Ty, v: u64) -> Self::Val;
    fn load(&mut self, ty: Ty, base: Self::Val, off: u32) -> Self::Val;
    fn store(&mut self, ty: Ty, base: Self::Val, off: u32, value: Self::Val);
    fn bin(&mut self, op: Bin, ty: Ty, a: Self::Val, b: Self::Val) -> Self::Val;
    fn cmp(&mut self, op: Cmp, ty: Ty, a: Self::Val, b: Self::Val) -> Self::Val;
    fn zext(&mut self, from: Ty, to: Ty, v: Self::Val) -> Self::Val;
    /// [`Op::Bits`]: `v` of type `from` as `to`.
    fn bits(&mut self, from: Ty, to: Ty, v: Self::Val) -> Self::Val;
    fn float(&mut self, op: FBin, ty: Ty, a: Self::Val, b: Self::Val) -> Self::Val;
    fn sqrt(&mut self, ty: Ty, a: Self::Val) -> Self::Val;
    fn promote(&mut self, a: Self::Val) -> Self::Val;
    /// An integer converted to the float type `to` (cvtsi2sd and kin): an
    /// emitted instruction, so it takes the builder.
    #[allow(clippy::wrong_self_convention)]
    fn from_int(&mut self, to: Ty, a: Self::Val) -> Self::Val;
    fn fcmp(&mut self, op: FCmp, ty: Ty, a: Self::Val, b: Self::Val) -> Self::Val;
    fn select(&mut self, ty: Ty, c: Self::Val, a: Self::Val, b: Self::Val) -> Self::Val;
    /// [`Step::Require`]; `holding` after a [`Step::TakeGate`] (the way
    /// to the fallback lets the gate go). `false` stops the walk.
    fn require(&mut self, cond: Self::Val, holding: bool) -> bool;
    /// [`Step::TakeGate`]; `false` stops the walk.
    fn take_gate(&mut self, base: Self::Val, off: u32) -> bool;
    fn release_gate(&mut self, base: Self::Val, off: u32);
    fn atomic_or(&mut self, addr: Self::Val, value: Self::Val);
    /// Open a [`Step::When`]: `true` walks its body (a code generator
    /// always does), then [`Target::end_when`] is called.
    fn begin_when(&mut self, cond: Self::Val) -> bool;
    fn end_when(&mut self);
}

/// Where a [`walk`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walked<T> {
    /// Every check held: the result, if the recipe has one.
    Done(Option<T>),
    /// A check failed ([`Target::require`] or [`Target::take_gate`]
    /// answered `false`).
    Fallback,
}

/// Translate `r`'s path ([`Recipe::steps`]) into `t`, in order. The
/// values stay with the caller in `env` for [`walk_after`].
pub fn walk<T: Target>(r: &Recipe, t: &mut T, env: &mut Env<T::Val>) -> Walked<T::Val> {
    let mut holding = false;
    if !steps(r, t, env, &r.steps, &mut holding) {
        return Walked::Fallback;
    }
    Walked::Done(r.result.map(|v| env.get(v)))
}

/// Translate [`Recipe::after`], with the values [`walk`] defined.
pub fn walk_after<T: Target>(r: &Recipe, t: &mut T, env: &mut Env<T::Val>) {
    let mut holding = r.gated();
    let ok = steps(r, t, env, &r.after, &mut holding);
    debug_assert!(ok, "{}: a check in after", r.name);
}

/// The values a walk has defined.
pub struct Env<T>(Vec<Option<T>>);

impl<T: Copy> Env<T> {
    pub fn new(r: &Recipe) -> Env<T> {
        Env(vec![None; r.types.len()])
    }

    pub fn get(&self, v: V) -> T {
        self.0[v.0 as usize].expect("a value used before its definition")
    }

    fn set(&mut self, v: V, x: T) {
        self.0[v.0 as usize] = Some(x);
    }
}

fn steps<T: Target>(r: &Recipe, t: &mut T, env: &mut Env<T::Val>, list: &[Step], holding: &mut bool) -> bool {
    for s in list {
        match s {
            Step::Let(v, op) => {
                let x = match *op {
                    Op::Param(k) => t.param(k, r.params[k].1),
                    Op::Const(ty, c) => t.konst(ty, c),
                    Op::Load(ty, b, off) => {
                        let b = env.get(b);
                        t.load(ty, b, off)
                    }
                    Op::Bin(op, a, b) => {
                        let (ty, a, b) = (r.ty(a), env.get(a), env.get(b));
                        t.bin(op, ty, a, b)
                    }
                    Op::Cmp(op, a, b) => {
                        let (ty, a, b) = (r.ty(a), env.get(a), env.get(b));
                        t.cmp(op, ty, a, b)
                    }
                    Op::Zext(to, a) => {
                        let (from, a) = (r.ty(a), env.get(a));
                        t.zext(from, to, a)
                    }
                    Op::Bits(to, a) => {
                        let (from, a) = (r.ty(a), env.get(a));
                        t.bits(from, to, a)
                    }
                    Op::Float(op, a, b) => {
                        let (ty, a, b) = (r.ty(a), env.get(a), env.get(b));
                        t.float(op, ty, a, b)
                    }
                    Op::Sqrt(a) => {
                        let (ty, a) = (r.ty(a), env.get(a));
                        t.sqrt(ty, a)
                    }
                    Op::Promote(a) => {
                        let a = env.get(a);
                        t.promote(a)
                    }
                    Op::FromInt(to, a) => {
                        let a = env.get(a);
                        t.from_int(to, a)
                    }
                    Op::FCmp(op, a, b) => {
                        let (ty, a, b) = (r.ty(a), env.get(a), env.get(b));
                        t.fcmp(op, ty, a, b)
                    }
                    Op::Select(c, a, b) => {
                        let (ty, c, a, b) = (r.ty(a), env.get(c), env.get(a), env.get(b));
                        t.select(ty, c, a, b)
                    }
                };
                env.set(*v, x);
            }
            Step::Store(b, off, v) => {
                let (ty, b, x) = (r.ty(*v), env.get(*b), env.get(*v));
                t.store(ty, b, *off, x);
            }
            Step::Require(c) => {
                if !t.require(env.get(*c), *holding) {
                    return false;
                }
            }
            Step::TakeGate(b, off) => {
                if !t.take_gate(env.get(*b), *off) {
                    return false;
                }
                *holding = true;
            }
            Step::ReleaseGate(b, off) => {
                t.release_gate(env.get(*b), *off);
                *holding = false;
            }
            Step::AtomicOr(a, v) => {
                let (a, v) = (env.get(*a), env.get(*v));
                t.atomic_or(a, v);
            }
            Step::When(c, body) => {
                if t.begin_when(env.get(*c)) {
                    let mut inner = *holding;
                    let ok = steps(r, t, env, body, &mut inner);
                    debug_assert!(ok, "{}: a check inside a When", r.name);
                }
                t.end_when();
            }
        }
    }
    true
}
