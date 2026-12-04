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

use crate::domain::{DEP_ASSUMED, DEP_RESOURCES, Deps, Reason, Root, Val};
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
    /// The assumptions `esp_delta` rests on ([`crate::domain::DEP_A6`]:
    /// a call inside whose change its returns pin).
    pub esp_assumed: Deps,
    /// Each register's value at return, in terms of the entry state.
    pub exits: [Val; 8],
    /// Registers every return gives back unchanged (bit [`Gpr::index`]).
    pub preserves: u8,
    /// Entry registers and flags the function uses: in an address, a
    /// condition, a stored value, a callee's use or a changed exit value.
    /// Saving and restoring one is not a use.
    pub uses: Deps,
    /// The part of `uses` the function's own instructions read, not
    /// through a callee.
    pub own_uses: Deps,
    /// `own_uses` and the registers it passes on to a callee whose
    /// `own_deep` lists them: `uses` without what reaches a callee only
    /// through its exit values and other indirect uses.
    pub own_deep: Deps,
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
            esp_assumed: if proven.is_some() { exits[Gpr::Esp.index()].deps & DEP_ASSUMED } else { 0 },
            exits,
            preserves: if acc.exits.is_some() { preserves } else { 0 },
            uses: acc.uses & DEP_RESOURCES,
            own_uses: acc.own_uses & DEP_RESOURCES,
            own_deep: acc.own_deep & DEP_RESOURCES,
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
            esp_assumed: self.esp_assumed | new.esp_assumed,
            exits: std::array::from_fn(|i| if !self.returns { new.exits[i].clone() } else { self.exits[i].widen(&new.exits[i]) }),
            preserves: if !self.returns { new.preserves } else { self.preserves & new.preserves },
            uses: self.uses | new.uses,
            own_uses: self.own_uses | new.own_uses,
            own_deep: self.own_deep | new.own_deep,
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
    /// What the summary passes and assumption A7's check did (lane P4).
    pub passes: Passes,
    /// The summaries callers apply (a recursive group's are its widened
    /// ones).
    pub(crate) summaries: BTreeMap<u32, Summary>,
    /// Functions walked alone (not in a recursive group) in the last pass.
    solo: BTreeSet<u32>,
    /// For each function [`analyse_with`] was told does not read some
    /// entry resources: its `uses | unknown_uses` before they were taken
    /// out.
    pub raw_uses: BTreeMap<u32, Deps>,
}

/// The summary passes, and the check of assumption A7.
#[derive(Debug, Default, Clone)]
pub struct Passes {
    /// Summary passes run.
    pub passes: usize,
    /// Functions walked per pass (the rest kept the last pass's walk).
    pub walks: Vec<usize>,
    /// Seconds per pass.
    pub seconds: Vec<f64>,
    /// Transfers to a lifted function resolved, per pass.
    pub targets: Vec<usize>,
    /// The last pass resolved no call target the one before had not.
    pub settled: bool,
    /// The registers A7 keeps across an unresolved indirect call (bit
    /// [`Gpr::index`]).
    pub kept: u8,
    /// Functions an unresolved indirect call may reach (A7): an aligned
    /// data word or an instruction constant holds their entry.
    pub pointer_targets: usize,
    /// Of them, those that return.
    pub returning: usize,
    /// Pointer targets whose walk proves a register A7 keeps changed
    /// (with the value it leaves): A7's exceptions.
    pub violations: Vec<(u32, Gpr, String)>,
    /// Of the returning pointer targets, how many the walk does not prove
    /// keep EBX, ESI, EDI and EBP (nor prove change them): those rest on
    /// A7.
    pub unproven: [usize; 4],
}

/// Rounds a recursive group gets to settle.
const SCC_ROUNDS: usize = 8;
/// Summary passes before the resolved call targets must settle.
const PASSES: usize = 4;

/// Analyse every function in `functions`, callees first. `kernel` maps a
/// kernel import's ordinal to the stack bytes it pops.
///
/// A call through a constant table resolves only once the table's
/// functions have summaries, so each pass orders the call graph with the
/// targets the passes before it resolved as edges, until a pass resolves
/// no new one; a function whose callees' summaries did not change keeps
/// its last walk. An unresolved indirect call keeps the registers of
/// assumption A7; a function whose address is taken and whose walk proves
/// it changes one of them takes that register out of A7, and the passes
/// run again.
pub fn analyse(functions: &BTreeMap<u32, IrFunction>, image: &dyn Image, kernel: &BTreeMap<u32, u32>) -> Analysis {
    analyse_told(functions, image, kernel, crate::walk::CALLEE_SAVED, &BTreeMap::new())
}

/// [`analyse`], with assumption A7 keeping at most the registers in `kept`
/// (0: no A7).
pub fn analyse_keeping(functions: &BTreeMap<u32, IrFunction>, image: &dyn Image, kernel: &BTreeMap<u32, u32>, kept: u8) -> Analysis {
    analyse_told(functions, image, kernel, kept, &BTreeMap::new())
}

/// [`analyse`], told that each function of `not_read` does not read the
/// entry resources its mask names: they are taken out of its summary's
/// `uses` and `unknown_uses` in every pass, before any caller applies it,
/// so they reach no caller's live in through it. The facts come from
/// reading the guest code (the live-in check's allow-list,
/// docs/recompiler/locate/locate.md "Live-in check").
pub fn analyse_with(
    functions: &BTreeMap<u32, IrFunction>,
    image: &dyn Image,
    kernel: &BTreeMap<u32, u32>,
    not_read: &BTreeMap<u32, Deps>,
) -> Analysis {
    analyse_told(functions, image, kernel, crate::walk::CALLEE_SAVED, not_read)
}

fn analyse_told(
    functions: &BTreeMap<u32, IrFunction>,
    image: &dyn Image,
    kernel: &BTreeMap<u32, u32>,
    kept: u8,
    not_read: &BTreeMap<u32, Deps>,
) -> Analysis {
    let sigs = crate::effect::signatures(functions);
    let taken = crate::bind::address_taken(functions, image);
    let targets = crate::bind::pointer_targets(functions, image);
    let mut stats = Passes { kept, ..Passes::default() };
    let mut extra: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut prev: Option<Analysis> = None;
    let mut a = loop {
        let t0 = std::time::Instant::now();
        let a = pass(functions, sigs.clone(), image, kernel, &extra, kept, prev.take(), not_read);
        stats.passes += 1;
        stats.walks.push(a.results.values().filter(|r| r.walked).count());
        stats.seconds.push(t0.elapsed().as_secs_f64());
        let mut grown = extra.clone();
        let mut found = 0;
        for (&f, r) in &a.results {
            for s in r.sites.iter().filter(|s| matches!(s.op, crate::walk::Op::Call | crate::walk::Op::Jump)) {
                for t in s.targets.iter().flatten().filter(|t| functions.contains_key(t)) {
                    found += 1;
                    grown.entry(f).or_default().insert(*t);
                }
            }
        }
        stats.targets.push(found);
        if grown == extra {
            stats.settled = true;
            break a;
        }
        if stats.passes >= PASSES {
            break a;
        }
        extra = grown;
        prev = Some(a);
    };
    // A7's check: the pointer targets whose walks prove they change a
    // register A7 keeps are its exceptions, listed in the report.
    stats.pointer_targets = targets.len();
    for f in &targets {
        let Some(s) = a.summaries.get(f).filter(|s| s.returns) else { continue };
        stats.returning += 1;
        for (k, r) in [Gpr::Ebx, Gpr::Esi, Gpr::Edi, Gpr::Ebp].into_iter().enumerate() {
            if kept & (1 << r.index()) == 0 || s.preserves(r) {
                continue;
            }
            // A value other than the register itself or what a callee
            // left in it (which may be the register itself) is a change
            // the walk proves.
            let exit = &s.exits[r.index()];
            let proven = exit.set().is_some_and(|pairs| {
                pairs.iter().any(|(b, si)| match b {
                    crate::domain::Base::Root(Root::Entry(q)) => *q != r || si.single_value() != Some(0),
                    crate::domain::Base::Root(Root::Ret { .. }) => false,
                    _ => true,
                })
            });
            if proven {
                stats.violations.push((*f, r, exit.to_string()));
            } else {
                stats.unproven[k] += 1;
            }
        }
    }
    a.passes = stats;
    let succ = successors(functions, &extra);
    let order = sccs(&succ);
    let summaries = std::mem::take(&mut a.summaries);
    crate::bind::run(&mut a, functions, image, kernel, &order, &succ, &summaries, &taken);
    a.summaries = summaries;
    a
}

/// One summary pass over the call graph with `extra`'s edges, callees
/// first. A function walked alone in `prev` whose callees all have the
/// summaries they had there keeps that walk.
fn pass(
    functions: &BTreeMap<u32, IrFunction>,
    sigs: BTreeMap<u32, Signature>,
    image: &dyn Image,
    kernel: &BTreeMap<u32, u32>,
    extra: &BTreeMap<u32, BTreeSet<u32>>,
    kept: u8,
    mut prev: Option<Analysis>,
    not_read: &BTreeMap<u32, Deps>,
) -> Analysis {
    let mut raw_uses = BTreeMap::new();
    // The function's summary less what `not_read` says it does not read.
    let told = |raw_uses: &mut BTreeMap<u32, Deps>, f: u32, mut r: FnResult| -> FnResult {
        if let Some(&m) = not_read.get(&f) {
            raw_uses.insert(f, r.summary.uses | r.summary.unknown_uses);
            r.summary.uses &= !m;
            r.summary.own_uses &= !m;
            r.summary.own_deep &= !m;
            r.summary.unknown_uses &= !m;
            // An exit value cannot depend on a register the function does
            // not read (a `push ecx` slot a callee fills, read back as the
            // result), so no caller reading it reads the register.
            for v in &mut r.summary.exits {
                v.deps &= !m;
            }
        }
        r
    };
    let mut summaries: BTreeMap<u32, crate::summary::Summary> = BTreeMap::new();
    let mut results: BTreeMap<u32, FnResult> = BTreeMap::new();
    let mut unsettled = BTreeSet::new();
    let mut solo = BTreeSet::new();
    let none = BTreeSet::new();
    for scc in sccs(&successors(functions, extra)) {
        let recursive = scc.len() > 1 || {
            let e = crate::closure::edges(&functions[&scc[0]]);
            e.calls.contains(&scc[0]) || e.tails.contains(&scc[0]) || extra.get(&scc[0]).is_some_and(|x| x.contains(&scc[0]))
        };
        if !recursive {
            let f = scc[0];
            solo.insert(f);
            let again = prev.as_mut().and_then(|p| {
                let r = p.results.get(&f)?;
                let same = p.solo.contains(&f)
                    && r.consulted.iter().all(|(t, had)| match (summaries.get(t), *had) {
                        (Some(now), true) => p.summaries.get(t) == Some(now),
                        (None, false) => true,
                        _ => false,
                    });
                let mut r = if same { p.results.remove(&f)? } else { return None };
                r.walked = false;
                // A kept walk was told in its pass; keep what it found.
                if let Some(&raw) = p.raw_uses.get(&f) {
                    raw_uses.insert(f, raw);
                }
                Some(r)
            });
            let r = again.unwrap_or_else(|| {
                let cx = Cx { summaries: &summaries, bottom: &none, sigs: &sigs, image, kernel, entry: None, globals: None, kept };
                told(&mut raw_uses, f, analyse_function(&functions[&f], &cx))
            });
            summaries.insert(f, r.summary.clone());
            results.insert(f, r);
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
                    let cx = Cx { summaries: &summaries, bottom: &bottom, sigs: &sigs, image, kernel, entry: None, globals: None, kept };
                    told(&mut raw_uses, m, analyse_function(&functions[&m], &cx))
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
                let cx = Cx { summaries: &summaries, bottom: &none, sigs: &sigs, image, kernel, entry: None, globals: None, kept };
                for &m in &scc {
                    round.push((m, told(&mut raw_uses, m, analyse_function(&functions[&m], &cx))));
                }
            }
            for (m, r) in round {
                summaries.insert(m, r.summary.clone());
                results.insert(m, r);
            }
            unsettled.extend(members);
        }
    }
    Analysis { results, sigs, unsettled, binding: Default::default(), passes: Default::default(), summaries, solo, raw_uses }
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
                if let std::collections::btree_map::Entry::Vacant(e) = index.entry(w) {
                    e.insert(next);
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
