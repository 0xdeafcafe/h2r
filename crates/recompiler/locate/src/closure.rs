//! A set of lifted functions closed under direct calls and tail transfers
//! ([`Closure`]), and the edges that leave a function ([`edges`]). The sim
//! tier (`emit::sim`), its census and this crate's analysis all walk the
//! same closure.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use ir::{Control, Dest, IrBlock, IrFunction, Target};

/// The functions reached from some roots through direct calls and tail
/// transfers.
#[derive(Debug, Default)]
pub struct Closure {
    pub functions: BTreeMap<u32, IrFunction>,
    /// Direct targets discovery has no function for.
    pub missing: BTreeSet<u32>,
    /// The walk stopped at its limit.
    pub truncated: bool,
}

/// Where control can leave a function for another.
#[derive(Debug, Default)]
pub struct Edges {
    pub calls: BTreeSet<u32>,
    pub tails: BTreeSet<u32>,
    /// Calls and jumps through a register or memory (switches excluded).
    pub indirect: Vec<u32>,
}

/// [`Edges`] of `f`.
pub fn edges(f: &IrFunction) -> Edges {
    let mut e = Edges::default();
    for i in f.insns() {
        match &i.control {
            Control::Call { target, continuation, .. } => {
                match target {
                    Target::Direct(t) => {
                        e.calls.insert(*t);
                    }
                    Target::Dynamic(_) => e.indirect.push(i.pc),
                }
                // A continuation that is another function's entry runs as a
                // tail transfer into that function (`emit::plan`).
                if !f.blocks.contains_key(continuation) {
                    e.tails.insert(*continuation);
                }
            }
            Control::Jump { target: Target::Direct(t), tail: true, .. } => {
                e.tails.insert(*t);
            }
            Control::Jump { target: Target::Dynamic(_), .. } => e.indirect.push(i.pc),
            Control::Branch { taken, fallthrough, .. } => {
                for d in [taken, fallthrough] {
                    if d.tail {
                        e.tails.insert(d.pc);
                    }
                }
            }
            Control::Switch { cases, .. } => {
                for d in cases.iter().filter(|d| d.tail) {
                    e.tails.insert(d.pc);
                }
            }
            _ => {}
        }
    }
    e
}

impl Closure {
    /// Lift `roots` and everything they reach by direct calls and tail
    /// transfers, up to `limit` functions.
    pub fn build(roots: &[u32], limit: usize, mut lift: impl FnMut(u32) -> Option<IrFunction>) -> Closure {
        let mut c = Closure::default();
        let mut seen: BTreeSet<u32> = roots.iter().copied().collect();
        let mut work: VecDeque<u32> = roots.iter().copied().collect();
        while let Some(pc) = work.pop_front() {
            if c.functions.len() >= limit {
                c.truncated = true;
                break;
            }
            let Some(f) = lift(pc) else {
                c.missing.insert(pc);
                continue;
            };
            let e = edges(&f);
            for t in e.calls.into_iter().chain(e.tails) {
                if seen.insert(t) {
                    work.push_back(t);
                }
            }
            c.functions.insert(pc, f);
        }
        c
    }
}

/// Local successors of a block: the targets its last instruction can reach
/// without leaving the function. A call's continuation is not among them
/// ([`successors_with_calls`]).
pub fn successors(b: &IrBlock, blocks: &BTreeMap<u32, IrBlock>) -> Vec<u32> {
    let Some(last) = b.insns.last() else {
        return Vec::new();
    };
    let local = |d: &Dest| (!d.tail).then_some(d.pc);
    let out: Vec<u32> = match &last.control {
        Control::Next => vec![last.next_pc()],
        Control::Jump { target: Target::Direct(t), tail: false, .. } => vec![*t],
        Control::Branch { taken, fallthrough, .. } => [local(taken), local(fallthrough)].into_iter().flatten().collect(),
        Control::Switch { cases, .. } => cases.iter().filter_map(local).collect(),
        _ => Vec::new(),
    };
    out.into_iter().filter(|t| blocks.contains_key(t)).collect()
}

/// [`successors`], and a call's continuation when it is a local block.
pub fn successors_with_calls(f: &IrFunction, b: &IrBlock) -> Vec<u32> {
    let mut out = successors(b, &f.blocks);
    if let Some(Control::Call { continuation, .. }) = b.insns.last().map(|i| &i.control)
        && f.blocks.contains_key(continuation)
    {
        out.push(*continuation);
    }
    out
}
