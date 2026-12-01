//! Each site's verdict ([`verdict`]): a finite set of known locations, or
//! the residue with its [`Reason`]. The residue report and the live-in
//! table the disc tests print.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ir::{Flag, Gpr};

use crate::domain::{Base, DEP_ARGS, Deps, Reason, Root, Si, V, reg_name};
use crate::effect::{Signature, X87, XMMS};
use crate::summary::Analysis;
use crate::walk::{Op, Relation, Site};

/// An offset range wider than this is not a useful location (16 MiB).
pub const TIGHT: i64 = 0x100_0000;

/// What a resolved site's locations are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    /// One absolute address.
    Absolute,
    /// A bounded range of absolute addresses (an indexed global).
    Indexed,
    /// The function's own frame, or its arguments.
    Frame,
    /// Thread-local storage at known offsets.
    Tls,
    /// A transfer with a finite set of targets.
    Code,
    /// A call through a kernel import.
    Kernel,
    /// Several of the above.
    Mixed,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Absolute => "absolute",
            Class::Indexed => "indexed",
            Class::Frame => "frame",
            Class::Tls => "tls",
            Class::Code => "code",
            Class::Kernel => "kernel",
            Class::Mixed => "mixed",
        }
    }
}

/// A site's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Verdict {
    Resolved(Class),
    Residue(Reason),
}

fn tight(si: &Si) -> bool {
    si.bounded() && si.hi - si.lo <= TIGHT
}

/// Why a symbolic base is not yet a known region.
pub fn base_reason(b: Base) -> Option<Reason> {
    Some(match b {
        Base::Abs | Base::Frame | Base::Fs => return None,
        Base::Near(_) => Reason::UnboundedIndex,
        Base::Root(Root::Entry(_) | Root::Arg(_)) => Reason::SymbolicArgument,
        Base::Root(Root::Ret { .. }) => Reason::RegisterReturn,
        Base::Root(Root::Alloc(_)) => Reason::AllocatorReturn,
        Base::Root(Root::Global(_)) => Reason::PointerInGlobal,
        Base::Root(Root::Tls(_)) => Reason::PointerInTls,
        Base::Field(..) | Base::Deep(_) => Reason::PointerInMemory,
    })
}

/// The verdict on `site`.
pub fn verdict(site: &Site) -> Verdict {
    match site.op {
        Op::Return => {
            return if site.addr.frame_offset() == Some(0) { Verdict::Resolved(Class::Frame) } else { Verdict::Residue(Reason::EspNotStatic) };
        }
        Op::Call | Op::Jump if site.kernel.is_some() => return Verdict::Resolved(Class::Kernel),
        Op::Call | Op::Jump | Op::Switch => {
            return match &site.targets {
                Some(_) => Verdict::Resolved(Class::Code),
                None if site.op == Op::Switch => Verdict::Residue(Reason::SwitchUnbounded),
                None => Verdict::Residue(Reason::IndirectTargetUnknown),
            };
        }
        _ => {}
    }
    let pairs = match &site.addr.v {
        V::Top(r) => return Verdict::Residue(*r),
        V::Set(p) => p,
    };
    let mut classes = BTreeSet::new();
    for (b, si) in pairs {
        let c = match b {
            Base::Abs if site.fs => {
                if !tight(si) {
                    return Verdict::Residue(Reason::UnboundedIndex);
                }
                Class::Tls
            }
            Base::Abs => {
                if !tight(si) {
                    return Verdict::Residue(Reason::UnboundedIndex);
                }
                if si.is_single() { Class::Absolute } else { Class::Indexed }
            }
            Base::Frame => {
                if !tight(si) {
                    return Verdict::Residue(if site.esp_exact { Reason::UnboundedIndex } else { Reason::EspNotStatic });
                }
                Class::Frame
            }
            b => return Verdict::Residue(base_reason(*b).unwrap_or(Reason::Arithmetic)),
        };
        classes.insert(c);
    }
    match classes.len() {
        1 => Verdict::Resolved(*classes.iter().next().unwrap()),
        _ => Verdict::Resolved(Class::Mixed),
    }
}

/// For an unresolved transfer: why its target value is unknown.
pub fn target_reason(site: &Site) -> Reason {
    match &site.addr.v {
        V::Top(r) => *r,
        V::Set(p) => p.iter().find_map(|(b, _)| base_reason(*b)).unwrap_or(Reason::UnboundedIndex),
    }
}

/// Counts for one set of functions.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    pub functions: usize,
    pub by_op: BTreeMap<Op, (usize, usize)>,
    pub classes: BTreeMap<(Op, Class), usize>,
    pub reasons: BTreeMap<(Op, Reason), usize>,
    /// Unresolved transfers by why their target is unknown.
    pub transfer_reasons: BTreeMap<(Op, Reason), usize>,
    pub examples: BTreeMap<Reason, Vec<u32>>,
    pub per_function: BTreeMap<u32, usize>,
    pub relations: RelationTally,
}

/// The register-return relations.
#[derive(Debug, Default, Clone)]
pub struct RelationTally {
    /// Reads of a callee-set register, all registers.
    pub reads: usize,
    /// Reads of a callee-set register other than EAX.
    pub non_eax_reads: usize,
    /// Distinct calls whose non-EAX register a caller reads.
    pub non_eax_calls: usize,
    /// Of those reads, how many reach an address.
    pub non_eax_pointer: usize,
    pub by_reg: BTreeMap<Gpr, usize>,
    /// (call site, register) examples.
    pub examples: Vec<Relation>,
}

/// Count the sites and relations of the functions `keep` accepts.
pub fn tally(a: &Analysis, keep: impl Fn(u32) -> bool) -> Tally {
    let mut t = Tally::default();
    let mut calls: BTreeSet<(u32, Gpr)> = BTreeSet::new();
    let mut seen_rel: BTreeSet<(u32, Gpr, u32)> = BTreeSet::new();
    for (&f, r) in a.results.iter().filter(|(f, _)| keep(**f)) {
        t.functions += 1;
        for s in &r.sites {
            let e = t.by_op.entry(s.op).or_default();
            e.0 += 1;
            match verdict(s) {
                Verdict::Resolved(c) => *t.classes.entry((s.op, c)).or_default() += 1,
                Verdict::Residue(why) => {
                    e.1 += 1;
                    *t.reasons.entry((s.op, why)).or_default() += 1;
                    *t.per_function.entry(f).or_default() += 1;
                    let ex = t.examples.entry(why).or_default();
                    if ex.len() < 3 {
                        ex.push(s.pc);
                    }
                    if matches!(s.op, Op::Call | Op::Jump) {
                        *t.transfer_reasons.entry((s.op, target_reason(s))).or_default() += 1;
                    }
                }
            }
        }
        for rel in &r.relations {
            // A read counts once per instruction, whatever reached an address.
            if !rel.as_pointer {
                if !seen_rel.insert((rel.call, rel.reg, rel.use_pc)) {
                    continue;
                }
                t.relations.reads += 1;
                if rel.reg != Gpr::Eax {
                    t.relations.non_eax_reads += 1;
                    *t.relations.by_reg.entry(rel.reg).or_default() += 1;
                    calls.insert((rel.call, rel.reg));
                    if t.relations.examples.len() < 8 && rel.callee.is_some() {
                        t.relations.examples.push(*rel);
                    }
                }
            } else if rel.reg != Gpr::Eax {
                t.relations.non_eax_pointer += 1;
            }
        }
    }
    t.relations.non_eax_calls = calls.len();
    t
}

fn pct(a: usize, b: usize) -> String {
    if b == 0 { "-".into() } else { format!("{:.1}%", 100.0 * a as f64 / b as f64) }
}

/// The residue report for one tally, as markdown.
pub fn markdown(title: &str, t: &Tally) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "## {title}\n\n{} functions.\n", t.functions);
    let _ = writeln!(s, "| sites | all | resolved | residue | residue share |\n|---|---|---|---|---|");
    for (op, (all, res)) in &t.by_op {
        let _ = writeln!(s, "| {} | {all} | {} | {res} | {} |", op.name(), all - res, pct(*res, *all));
    }
    let _ = writeln!(s, "\n### Resolved, by class\n\n| sites | class | count |\n|---|---|---|");
    for ((op, c), n) in &t.classes {
        let _ = writeln!(s, "| {} | {} | {n} |", op.name(), c.name());
    }
    let _ = writeln!(
        s,
        "\n### Residue, by reason\n\n| reason | lane | loads | stores | calls | jumps | switches | returns | examples |\n|---|---|---|---|---|---|---|---|---|"
    );
    for why in Reason::ALL {
        let n = |op| t.reasons.get(&(op, why)).copied().unwrap_or(0);
        let total = n(Op::Load) + n(Op::Store) + n(Op::Call) + n(Op::Jump) + n(Op::Switch) + n(Op::Return);
        if total == 0 {
            continue;
        }
        let ex: Vec<String> = t.examples.get(&why).map(|v| v.iter().map(|p| format!("{p:#010x}")).collect()).unwrap_or_default();
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            why.name(),
            why.lane(),
            n(Op::Load),
            n(Op::Store),
            n(Op::Call),
            n(Op::Jump),
            n(Op::Switch),
            n(Op::Return),
            ex.join(" ")
        );
    }
    if !t.transfer_reasons.is_empty() {
        let _ = writeln!(s, "\n### Unresolved indirect transfers, by why the target is unknown\n\n| transfer | reason | count |\n|---|---|---|");
        for ((op, why), n) in &t.transfer_reasons {
            let _ = writeln!(s, "| {} | {} | {n} |", op.name(), why.name());
        }
    }
    let r = &t.relations;
    let _ = writeln!(
        s,
        "\n### Register returns\n\n{} reads of a register a callee wrote; {} of them read a register other than EAX, after {} distinct (call, register) pairs; {} of those values reach an address.\n",
        r.reads, r.non_eax_reads, r.non_eax_calls, r.non_eax_pointer
    );
    let _ = writeln!(s, "| register | reads |\n|---|---|");
    for (g, n) in &r.by_reg {
        let _ = writeln!(s, "| {} | {n} |", reg_name(*g));
    }
    if !r.examples.is_empty() {
        let _ = writeln!(s, "\n| caller | call | callee | register | read at |\n|---|---|---|---|---|");
        for e in &r.examples {
            let _ = writeln!(s, "| {:#010x} | {:#010x} | {:#010x} | {} | {:#010x} |", e.function, e.call, e.callee.unwrap_or(0), reg_name(e.reg), e.use_pc);
        }
    }
    let mut top: Vec<(&u32, &usize)> = t.per_function.iter().collect();
    top.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let _ = writeln!(s, "\n### Functions with the most residue\n\n| function | residue sites |\n|---|---|");
    for (f, n) in top.into_iter().take(20) {
        let _ = writeln!(s, "| {f:#010x} | {n} |");
    }
    s
}

/// One function's proven live-in: entry registers and flags it uses,
/// those that reach only an unresolved callee, and the XMM and x87 state
/// its liveness reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveIn {
    pub regs: Vec<Gpr>,
    pub flags: Vec<Flag>,
    /// Reaches only an unresolved callee: may be read.
    pub maybe_regs: Vec<Gpr>,
    pub xmm: Vec<u8>,
    pub x87: bool,
    /// Reads its stack arguments.
    pub args: bool,
}

fn regs_of(d: Deps) -> Vec<Gpr> {
    Gpr::ALL.into_iter().filter(|r| *r != Gpr::Esp && d & (1 << r.index()) != 0).collect()
}

/// The live-in of `f`, or `None` if the analysis has no result for it.
pub fn live_in(a: &Analysis, f: u32) -> Option<LiveIn> {
    let r = a.results.get(&f)?;
    let s = &r.summary;
    let sig: Signature = a.sigs.get(&f).copied().unwrap_or_default();
    Some(LiveIn {
        regs: regs_of(s.uses),
        flags: Flag::ALL.iter().enumerate().filter(|(i, _)| s.uses & (1 << (8 + i)) != 0).map(|(_, f)| *f).collect(),
        maybe_regs: regs_of(s.unknown_uses),
        xmm: (0..8u8).filter(|i| sig.reads & XMMS & (1 << (16 + u32::from(*i))) != 0).collect(),
        x87: sig.reads & X87 != 0,
        args: s.uses & DEP_ARGS != 0 || s.arg_reads > 4,
    })
}

fn flag_name(f: Flag) -> &'static str {
    match f {
        Flag::Cf => "cf",
        Flag::Pf => "pf",
        Flag::Af => "af",
        Flag::Zf => "zf",
        Flag::Sf => "sf",
        Flag::Df => "df",
        Flag::Of => "of",
    }
}

impl LiveIn {
    pub fn describe(&self) -> (String, String, String) {
        let regs: Vec<&str> = self.regs.iter().map(|r| reg_name(*r)).collect();
        let mut other: Vec<String> = self.flags.iter().map(|f| flag_name(*f).to_string()).collect();
        other.extend(self.xmm.iter().map(|i| format!("xmm{i}")));
        if self.x87 {
            other.push("x87".into());
        }
        let maybe: Vec<&str> = self.maybe_regs.iter().map(|r| reg_name(*r)).collect();
        (regs.join(" "), other.join(" "), maybe.join(" "))
    }
}

/// The live-in table for `callees` (address, name), as markdown.
pub fn live_in_markdown(a: &Analysis, callees: &[(u32, String)]) -> String {
    let mut s = String::from("| callee | name | registers used | flags, xmm, x87 | may reach an unresolved callee | stack args |\n|---|---|---|---|---|---|\n");
    for (f, name) in callees {
        match live_in(a, *f) {
            Some(l) => {
                let (r, o, m) = l.describe();
                let _ = writeln!(s, "| {f:#010x} | {name} | {r} | {o} | {m} | {} |", if l.args { "yes" } else { "" });
            }
            None => {
                let _ = writeln!(s, "| {f:#010x} | {name} | (not lifted) | | | |");
            }
        }
    }
    s
}
