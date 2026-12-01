//! What a call does, as its callers see it ([`Summary`]), and the driver
//! that analyses an image's functions callees first ([`analyse`]).
//!
//! Summaries are built bottom-up over the direct call graph's strongly
//! connected components. A recursive component starts from "never
//! returns" and is iterated until its summaries stop changing; one that
//! does not settle gets the summaries its members have when every call
//! inside it is unknown, which is sound.

use std::collections::{BTreeMap, BTreeSet};

use ir::{Gpr, IrFunction};

use crate::domain::{DEP_RESOURCES, Deps, Reason, Root, Val};
use crate::effect::{FLAGS, Signature};
use crate::walk::{Acc, Cx, FnResult, Image, analyse_function};

/// A function's effect on its caller.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// Some path returns.
    pub returns: bool,
    /// ESP after return minus ESP at entry (4 plus `ret n`), when every
    /// return agrees.
    pub esp_delta: Option<i32>,
    /// `esp_delta` is proven: ESP is entry ESP at every `ret`. When it is
    /// not, `esp_delta` is the `ret n` immediate's, assumed (assumption A1
    /// in `docs/recompiler/locate/locate.md`; each such `ret` is a residue
    /// site).
    pub esp_proven: bool,
    /// Each register's value at return, in terms of the entry state.
    pub exits: [Val; 8],
    /// Registers every return gives back unchanged (bit [`Gpr::index`]).
    pub preserves: u8,
    /// Entry registers and flags the function uses: in an address, a
    /// condition, a stored value, a callee's use or a changed exit value.
    /// Saving and restoring one is not a use.
    pub uses: Deps,
    /// Entry resources that reach only an unresolved callee.
    pub unknown_uses: Deps,
    /// Entry resources whose pointed-to memory the function may write.
    pub wt: Deps,
    /// It may write through a pointer loaded from memory (or unknown).
    pub wt_any: bool,
    /// Entry resources whose values it may store into memory.
    pub esc: Deps,
    /// One past the highest stack-argument byte it may write (0: none).
    pub arg_writes: i32,
    /// One past the highest stack-argument byte it may read.
    pub arg_reads: i32,
    /// It may write its frame at an unknown offset.
    pub frame_wild: bool,
    /// Flags it may write ([`crate::effect`] resource bits).
    pub flag_writes: u32,
}

impl Summary {
    pub(crate) fn from_walk(acc: &Acc, sig: &Signature) -> Summary {
        let (exits, proven) = match &acc.exits {
            Some((regs, esp)) => (regs.clone(), if acc.open_exit { None } else { *esp }),
            None => (std::array::from_fn(|_| Val::top(Reason::CalleeClobbered)), None),
        };
        let assumed = if acc.exits.is_some() { sig.cleanup.map(|n| 4 + i32::from(n)) } else { None };
        let preserves = Gpr::ALL.iter().filter(|r| **r != Gpr::Esp && exits[r.index()].is_root(Root::Entry(**r))).fold(0u8, |m, r| m | (1 << r.index()));
        Summary {
            returns: acc.exits.is_some(),
            esp_delta: proven.or(assumed),
            esp_proven: proven.is_some(),
            exits,
            preserves: if acc.exits.is_some() { preserves } else { 0 },
            uses: acc.uses & DEP_RESOURCES,
            unknown_uses: acc.unknown_uses & !acc.uses & DEP_RESOURCES,
            wt: acc.wt & DEP_RESOURCES,
            wt_any: acc.wt_any,
            esc: acc.esc & DEP_RESOURCES,
            arg_writes: acc.arg_writes,
            arg_reads: acc.arg_reads,
            frame_wild: acc.frame_wild,
            flag_writes: sig.writes & FLAGS,
        }
    }

    /// The summary that covers both `self` (the last round's) and `new`,
    /// widened so a recursive group's rounds settle.
    fn widen(&self, new: &Summary) -> Summary {
        Summary {
            returns: self.returns || new.returns,
            esp_delta: if !self.returns {
                new.esp_delta
            } else if !new.returns || self.esp_delta == new.esp_delta {
                self.esp_delta
            } else {
                None
            },
            esp_proven: self.esp_proven && new.esp_proven,
            exits: std::array::from_fn(|i| if !self.returns { new.exits[i].clone() } else { self.exits[i].widen(&new.exits[i]) }),
            preserves: if !self.returns { new.preserves } else { self.preserves & new.preserves },
            uses: self.uses | new.uses,
            unknown_uses: (self.unknown_uses | new.unknown_uses) & !(self.uses | new.uses),
            wt: self.wt | new.wt,
            wt_any: self.wt_any || new.wt_any,
            esc: self.esc | new.esc,
            arg_writes: self.arg_writes.max(new.arg_writes),
            arg_reads: self.arg_reads.max(new.arg_reads),
            frame_wild: self.frame_wild || new.frame_wild,
            flag_writes: self.flag_writes | new.flag_writes,
        }
    }

    pub fn preserves(&self, r: Gpr) -> bool {
        self.preserves & (1 << r.index()) != 0
    }
}

/// Every function's result, and the signatures the walk read.
#[derive(Debug, Default)]
pub struct Analysis {
    pub results: BTreeMap<u32, FnResult>,
    pub sigs: BTreeMap<u32, Signature>,
    /// Functions in a recursive group whose summaries did not settle.
    pub unsettled: BTreeSet<u32>,
    /// What the binding rounds (lane P2) did.
    pub binding: crate::bind::Binding,
    /// The summaries callers apply (a recursive group's are its widened
    /// ones).
    pub(crate) summaries: BTreeMap<u32, Summary>,
}

/// Rounds a recursive group gets to settle.
const SCC_ROUNDS: usize = 8;

/// Analyse every function in `functions`, callees first. `kernel` maps a
/// kernel import's ordinal to the stack bytes it pops.
///
/// A call through a constant table resolves only once the table's
/// functions have summaries, so a first pass over the direct call graph
/// finds the resolved targets and a second pass, ordered with them as
/// edges, applies their summaries (P4 iterates this to a fixpoint).
pub fn analyse(functions: &BTreeMap<u32, IrFunction>, image: &dyn Image, kernel: &BTreeMap<u32, u32>) -> Analysis {
    let sigs = crate::effect::signatures(functions);
    let first = pass(functions, sigs, image, kernel, &BTreeMap::new());
    let mut extra: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for (&f, r) in &first.results {
        for s in r.sites.iter().filter(|s| matches!(s.op, crate::walk::Op::Call | crate::walk::Op::Jump)) {
            for t in s.targets.iter().flatten().filter(|t| functions.contains_key(t)) {
                extra.entry(f).or_default().insert(*t);
            }
        }
    }
    let mut a = if extra.is_empty() { first } else { pass(functions, first.sigs, image, kernel, &extra) };
    let succ = successors(functions, &extra);
    let order = sccs(&succ);
    let summaries = std::mem::take(&mut a.summaries);
    crate::bind::run(&mut a, functions, image, kernel, &order, &succ, &summaries);
    a.summaries = summaries;
    a
}

fn pass(
    functions: &BTreeMap<u32, IrFunction>,
    sigs: BTreeMap<u32, Signature>,
    image: &dyn Image,
    kernel: &BTreeMap<u32, u32>,
    extra: &BTreeMap<u32, BTreeSet<u32>>,
) -> Analysis {
    let mut summaries: BTreeMap<u32, crate::summary::Summary> = BTreeMap::new();
    let mut results: BTreeMap<u32, FnResult> = BTreeMap::new();
    let mut unsettled = BTreeSet::new();
    let none = BTreeSet::new();
    for scc in sccs(&successors(functions, extra)) {
        let recursive = scc.len() > 1 || {
            let e = crate::closure::edges(&functions[&scc[0]]);
            e.calls.contains(&scc[0]) || e.tails.contains(&scc[0]) || extra.get(&scc[0]).is_some_and(|x| x.contains(&scc[0]))
        };
        if !recursive {
            let cx = Cx { summaries: &summaries, bottom: &none, sigs: &sigs, image, kernel, entry: None, globals: None };
            let r = analyse_function(&functions[&scc[0]], &cx);
            summaries.insert(scc[0], r.summary.clone());
            results.insert(scc[0], r);
            continue;
        }
        let members: BTreeSet<u32> = scc.iter().copied().collect();
        let mut settled = false;
        for round_no in 0..SCC_ROUNDS {
            // Each member sees the summaries its group has so far,
            // including this round's (members not yet summarised never
            // return).
            let mut changed = false;
            for &m in &scc {
                let bottom: BTreeSet<u32> = members.iter().copied().filter(|m| !summaries.contains_key(m)).collect();
                let r = {
                    let cx = Cx { summaries: &summaries, bottom: &bottom, sigs: &sigs, image, kernel, entry: None, globals: None };
                    analyse_function(&functions[&m], &cx)
                };
                let next = match summaries.get(&m) {
                    Some(old) if round_no > 0 => old.widen(&r.summary),
                    _ => r.summary.clone(),
                };
                if summaries.get(&m) != Some(&next) {
                    changed = true;
                    summaries.insert(m, next);
                }
                results.insert(m, r);
            }
            if !changed {
                settled = true;
                break;
            }
        }
        if !settled {
            for m in &scc {
                summaries.remove(m);
            }
            let mut round = Vec::new();
            {
                let cx = Cx { summaries: &summaries, bottom: &none, sigs: &sigs, image, kernel, entry: None, globals: None };
                for &m in &scc {
                    round.push((m, analyse_function(&functions[&m], &cx)));
                }
            }
            for (m, r) in round {
                summaries.insert(m, r.summary.clone());
                results.insert(m, r);
            }
            unsettled.extend(members);
        }
    }
    Analysis { results, sigs, unsettled, binding: Default::default(), summaries }
}

/// Each function's direct callees and tail targets, and `extra`'s.
fn successors(functions: &BTreeMap<u32, IrFunction>, extra: &BTreeMap<u32, BTreeSet<u32>>) -> BTreeMap<u32, Vec<u32>> {
    functions
        .iter()
        .map(|(&pc, f)| {
            let e = crate::closure::edges(f);
            let more = extra.get(&pc).into_iter().flatten().copied();
            let mut v: Vec<u32> = e.calls.into_iter().chain(e.tails).chain(more).filter(|t| functions.contains_key(t)).collect();
            v.sort_unstable();
            v.dedup();
            (pc, v)
        })
        .collect()
}

/// Strongly connected components of the call graph `succ`, callees first
/// (Tarjan's order).
fn sccs(succ: &BTreeMap<u32, Vec<u32>>) -> Vec<Vec<u32>> {
    let mut index: BTreeMap<u32, usize> = BTreeMap::new();
    let mut low: BTreeMap<u32, usize> = BTreeMap::new();
    let mut on: BTreeSet<u32> = BTreeSet::new();
    let mut stack: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    let mut next = 0usize;
    for &root in succ.keys() {
        if index.contains_key(&root) {
            continue;
        }
        // (node, next successor to visit)
        let mut call: Vec<(u32, usize)> = vec![(root, 0)];
        index.insert(root, next);
        low.insert(root, next);
        next += 1;
        stack.push(root);
        on.insert(root);
        while let Some(&mut (v, ref mut i)) = call.last_mut() {
            let s = &succ[&v];
            if *i < s.len() {
                let w = s[*i];
                *i += 1;
                if !index.contains_key(&w) {
                    index.insert(w, next);
                    low.insert(w, next);
                    next += 1;
                    stack.push(w);
                    on.insert(w);
                    call.push((w, 0));
                } else if on.contains(&w) {
                    let lw = index[&w];
                    let lv = low.get_mut(&v).unwrap();
                    *lv = (*lv).min(lw);
                }
                continue;
            }
            call.pop();
            if let Some(&(p, _)) = call.last() {
                let lv = low[&v];
                let lp = low.get_mut(&p).unwrap();
                *lp = (*lp).min(lv);
            }
            if low[&v] == index[&v] {
                let mut comp = Vec::new();
                loop {
                    let w = stack.pop().unwrap();
                    on.remove(&w);
                    comp.push(w);
                    if w == v {
                        break;
                    }
                }
                comp.sort_unstable();
                out.push(comp);
            }
        }
    }
    out
}
