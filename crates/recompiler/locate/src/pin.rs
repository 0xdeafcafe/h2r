//! Lane P4: the stack cleanup of a call whose callee does not give one (an
//! unresolved indirect call, a kernel export of unknown cleanup, a callee
//! with no summary or no stack change), pinned by where the function's
//! own returns need ESP (assumption A6 in
//! `docs/recompiler/locate/locate.md`).
//!
//! Each block's ESP at entry, as an offset from the function's entry ESP,
//! and each such call's change of ESP (4 plus the bytes its callee pops)
//! are unknowns in intervals. The constraints: ESP is 0 at entry, at every
//! `ret` and at every tail transfer; every edge carries the block's ESP
//! plus the instructions' known changes to its successor (the stack depth
//! is static: one offset per block on every path); a call adds its
//! callee's change, which is at least 4 when the callee gives none (it
//! pops its return address and `n >= 0` bytes), and unbounded when its
//! summary's change is only assumed (A1) or missing. Narrowing every interval against every
//! constraint until nothing changes leaves each unknown a superset of its
//! values in any run that keeps those rules; a call whose interval is one
//! value is pinned. A function whose constraints contradict each other
//! gets no pins.

use std::collections::{BTreeMap, HashMap};

use ir::{BinOp, CallKind, Control, Expr, Gpr, IrFunction, Slice, Stmt, Target, Value, Width};

/// What a call does to ESP, as the walk's callees give it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallEsp {
    /// ESP after return minus the callee's entry ESP.
    Fixed(i64),
    /// Not known, a callee that gives none (an unresolved call, a
    /// kernel export of unknown cleanup, a function not lifted): at least
    /// 4, its return address (A6).
    Unknown,
    /// Not known, and not bounded: a summarised callee whose change its
    /// walk does not prove (a stack probe moves ESP down by EAX).
    Any,
    /// The callee never returns here.
    NoReturn,
}

const NEG: i64 = i64::MIN / 4;
const POS: i64 = i64::MAX / 4;
/// The most a pinned cleanup may be (`ret n` takes 16 bits).
const MAX_DELTA: i64 = 4 + 0xffff;
/// The most a pinned change of a summarised callee may be either way (a
/// stack probe moves ESP down by its frame's size).
const MAX_PROBE: i64 = 0x10_0000;
/// Sweeps over the blocks before giving up.
const SWEEPS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Iv {
    lo: i64,
    hi: i64,
}

impl Iv {
    const ALL: Iv = Iv { lo: NEG, hi: POS };

    fn single(v: i64) -> Iv {
        Iv { lo: v, hi: v }
    }

    fn add(self, o: Iv) -> Iv {
        let lo = if self.lo <= NEG || o.lo <= NEG { NEG } else { (self.lo + o.lo).clamp(NEG, POS) };
        let hi = if self.hi >= POS || o.hi >= POS { POS } else { (self.hi + o.hi).clamp(NEG, POS) };
        Iv { lo, hi }
    }

    fn neg(self) -> Iv {
        let f = |v: i64| if v <= NEG { POS } else if v >= POS { NEG } else { -v };
        Iv { lo: f(self.hi), hi: f(self.lo) }
    }

    fn sub(self, o: Iv) -> Iv {
        self.add(o.neg())
    }

    /// `self` narrowed to `o`; `None` when they do not meet.
    fn meet(self, o: Iv) -> Option<Iv> {
        let (lo, hi) = (self.lo.max(o.lo), self.hi.min(o.hi));
        (lo <= hi).then_some(Iv { lo, hi })
    }
}

/// ESP after `list` minus ESP before it, or `None` when they set ESP from
/// something other than ESP plus a constant (`mov esp, ebp`, `and esp,
/// -16`, a conditional write).
pub(crate) fn stmts_delta(list: &[Stmt]) -> Option<i64> {
    let mut temps: HashMap<u32, i64> = HashMap::new();
    let mut cur = 0i64;
    let konst = |v: &Value| match v {
        Value::Const { bits, .. } => Some(i64::from(*bits as u32 as i32)),
        Value::Temp(_) => None,
    };
    for s in list {
        match s {
            Stmt::ReadReg { dst, reg: Gpr::Esp, slice: Slice::Full } => {
                temps.insert(dst.id, cur);
            }
            Stmt::Assign { dst, expr } => {
                let off = |v: &Value| match v {
                    Value::Temp(t) => temps.get(&t.id).copied(),
                    Value::Const { .. } => None,
                };
                let r = match expr {
                    Expr::Binary { op: BinOp::Add, a, b } if dst.width == Width::W32 => off(a).zip(konst(b)).or_else(|| off(b).zip(konst(a))).map(|(x, c)| x + c),
                    Expr::Binary { op: BinOp::Sub, a, b } if dst.width == Width::W32 => off(a).zip(konst(b)).map(|(x, c)| x - c),
                    _ => None,
                };
                match r {
                    Some(v) => temps.insert(dst.id, v),
                    None => temps.remove(&dst.id),
                };
            }
            Stmt::WriteReg { reg: Gpr::Esp, slice, value } => match (slice, value) {
                (Slice::Full, Value::Temp(t)) if temps.contains_key(&t.id) => cur = temps[&t.id],
                _ => return None,
            },
            Stmt::If { then, otherwise, .. } if writes_esp(then) || writes_esp(otherwise) => return None,
            Stmt::Repeat { body, .. } if writes_esp(body) => return None,
            _ => {}
        }
    }
    Some(cur)
}

fn writes_esp(list: &[Stmt]) -> bool {
    list.iter().any(|s| match s {
        Stmt::WriteReg { reg: Gpr::Esp, .. } => true,
        Stmt::If { then, otherwise, .. } => writes_esp(then) || writes_esp(otherwise),
        Stmt::Repeat { body, .. } => writes_esp(body),
        _ => false,
    })
}

/// Where a block leaves to.
enum Out {
    /// A `ret`: ESP before it is 0.
    Ret,
    /// Nothing to constrain (a fault, a stop, an indirect jump, a callee
    /// that never returns).
    Free,
    /// Local successors, and whether a tail transfer leaves at ESP 0; a
    /// call's change applies first.
    To { local: Vec<usize>, tail: bool, call: Option<Call> },
}

#[derive(Clone, Copy)]
enum Call {
    Fixed(i64),
    Var(usize),
}

struct Block {
    /// ESP change of every instruction but the last.
    pre: Option<i64>,
    /// ESP change of the last instruction's statements.
    last: Option<i64>,
    out: Out,
}

/// The pinned calls of `f`: call pc to ESP after return minus the callee's
/// entry ESP. `esp` gives what each call does to ESP as the walk sees it.
pub(crate) fn pins(f: &IrFunction, mut esp: impl FnMut(&Control) -> CallEsp) -> BTreeMap<u32, i64> {
    let index: BTreeMap<u32, usize> = f.blocks.keys().enumerate().map(|(i, pc)| (*pc, i)).collect();
    let mut calls: Vec<(u32, Iv)> = Vec::new();
    let mut blocks: Vec<Block> = Vec::with_capacity(f.blocks.len());
    for b in f.blocks.values() {
        let Some((last, rest)) = b.insns.split_last() else {
            blocks.push(Block { pre: Some(0), last: Some(0), out: Out::Free });
            continue;
        };
        let pre = rest.iter().try_fold(0i64, |acc, i| stmts_delta(&i.stmts).map(|d| acc + d));
        let local = |pcs: &mut dyn Iterator<Item = u32>| -> Vec<usize> { pcs.filter_map(|p| index.get(&p).copied()).collect() };
        let out = match &last.control {
            Control::Return { .. } => Out::Ret,
            Control::Next => Out::To { local: local(&mut std::iter::once(last.next_pc())), tail: false, call: None },
            Control::Jump { target: Target::Direct(t), tail: false, .. } => Out::To { local: local(&mut std::iter::once(*t)), tail: false, call: None },
            Control::Jump { target: Target::Direct(_), tail: true, .. } | Control::Jump { kind: CallKind::Kernel { .. }, .. } => {
                Out::To { local: Vec::new(), tail: true, call: None }
            }
            Control::Jump { .. } => Out::Free,
            Control::Branch { taken, fallthrough, .. } => {
                let ds = [taken, fallthrough];
                Out::To { local: local(&mut ds.iter().filter(|d| !d.tail).map(|d| d.pc)), tail: ds.iter().any(|d| d.tail), call: None }
            }
            Control::Switch { cases, .. } => Out::To { local: local(&mut cases.iter().filter(|d| !d.tail).map(|d| d.pc)), tail: cases.iter().any(|d| d.tail), call: None },
            Control::Call { continuation, .. } => match esp(&last.control) {
                CallEsp::NoReturn => Out::Free,
                e => {
                    let call = match e {
                        CallEsp::Fixed(d) => Call::Fixed(d),
                        _ => {
                            calls.push((last.pc, if e == CallEsp::Any { Iv::ALL } else { Iv { lo: 4, hi: POS } }));
                            Call::Var(calls.len() - 1)
                        }
                    };
                    match index.get(continuation) {
                        Some(&s) => Out::To { local: vec![s], tail: false, call: Some(call) },
                        None => Out::To { local: Vec::new(), tail: true, call: Some(call) },
                    }
                }
            },
            Control::Fault(_) | Control::Stop(_) => Out::Free,
        };
        blocks.push(Block { pre, last: stmts_delta(&last.stmts), out });
    }
    if calls.is_empty() {
        return BTreeMap::new();
    }
    let Some(&entry) = index.get(&f.entry) else { return BTreeMap::new() };
    let mut e = vec![Iv::ALL; blocks.len()];
    e[entry] = Iv::single(0);
    let mut vars: Vec<Iv> = calls.iter().map(|(_, iv)| *iv).collect();
    let mut settled = false;
    for _ in 0..SWEEPS {
        let mut changed = false;
        macro_rules! narrow {
            ($slot:expr, $to:expr) => {{
                let Some(n) = $slot.meet($to) else { return BTreeMap::new() };
                if n != $slot {
                    $slot = n;
                    changed = true;
                }
            }};
        }
        for (i, b) in blocks.iter().enumerate() {
            let Some(pre) = b.pre else { continue };
            match &b.out {
                Out::Free => {}
                Out::Ret => narrow!(e[i], Iv::single(-pre)),
                Out::To { local, tail, call } => {
                    let Some(last) = b.last else { continue };
                    let base = Iv::single(pre + last);
                    let mut targets: Vec<Option<usize>> = local.iter().map(|s| Some(*s)).collect();
                    if *tail {
                        targets.push(None);
                    }
                    for t in targets {
                        let c = match call {
                            None => Iv::single(0),
                            Some(Call::Fixed(d)) => Iv::single(*d),
                            Some(Call::Var(v)) => vars[*v],
                        };
                        let out = e[i].add(base).add(c);
                        let to = match t {
                            Some(s) => {
                                narrow!(e[s], out);
                                e[s]
                            }
                            None => {
                                if out.meet(Iv::single(0)).is_none() {
                                    return BTreeMap::new();
                                }
                                Iv::single(0)
                            }
                        };
                        narrow!(e[i], to.sub(base).sub(c));
                        if let Some(Call::Var(v)) = call {
                            narrow!(vars[*v], to.sub(e[i].add(base)));
                        }
                    }
                }
            }
        }
        if !changed {
            settled = true;
            break;
        }
    }
    if !settled {
        return BTreeMap::new();
    }
    calls
        .iter()
        .zip(&vars)
        .filter(|((_, init), v)| v.lo == v.hi && if init.lo == 4 { v.lo <= MAX_DELTA } else { v.lo.abs() <= MAX_PROBE })
        .map(|((pc, _), v)| (*pc, v.lo))
        .collect()
}
