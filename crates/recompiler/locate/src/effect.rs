//! Register, flag, XMM and x87 effects of a function: which resources it
//! may read before writing (live in at entry) and which it may write,
//! callees included. A backward liveness per function inside a fixpoint
//! over the call graph ([`signatures`]); the image is link-time optimised,
//! so nothing here assumes a calling convention.
//!
//! The sim tier (`emit::sim`) adds its x87 depth to these; the value-set
//! analysis ([`crate::walk`]) reads [`Signature::writes`] for the flags,
//! XMM and x87 state a callee may change.

use std::collections::BTreeMap;

use ir::{Control, Flag, Gpr, Intrinsic, IrFunction, IrInsn, RepKind, Slice, Stmt, Target};

use crate::closure::successors_with_calls;

/// Resource bits: GPRs are bits 0-7 ([`Gpr::index`]).
pub const FLAG_SHIFT: u32 = 8;
/// The seven modelled flags, in [`Flag::ALL`] order, start at bit 8.
pub const FLAGS: u32 = 0x7f << FLAG_SHIFT;
/// EFLAGS bits outside the seven modelled flags (IF, bit 1, ...).
pub const EFLAGS_REST: u32 = 1 << 15;
pub const XMM_SHIFT: u32 = 16;
/// XMM0-7.
pub const XMMS: u32 = 0xff << XMM_SHIFT;
/// The whole x87 state: registers, TOP, status, last-instruction pointers.
pub const X87: u32 = 1 << 24;
/// Every resource.
pub const ALL: u32 = 0xff | FLAGS | EFLAGS_REST | XMMS | X87;

pub fn gpr(g: Gpr) -> u32 {
    1 << g.index()
}

pub fn flag_index(f: Flag) -> usize {
    Flag::ALL.iter().position(|&x| x == f).expect("flag in Flag::ALL")
}

pub fn flag_bit(f: Flag) -> u32 {
    1 << (FLAG_SHIFT + flag_index(f) as u32)
}

pub fn xmm(r: u8) -> u32 {
    1 << (XMM_SHIFT + u32::from(r & 7))
}

/// The modelled flags an EFLAGS mask covers, as resource bits.
pub fn modelled(mask: u32) -> u32 {
    Flag::ALL.iter().filter(|f| mask & (1 << f.eflags_bit()) != 0).fold(0, |m, &f| m | flag_bit(f))
}

/// A recovered signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Signature {
    /// Resources the function may read before writing them, callees
    /// included (live in at entry).
    pub reads: u32,
    /// Resources it or a callee may write.
    pub writes: u32,
    /// Resources its own statements write (what it spills at an exit).
    pub own: u32,
    /// x87 TOP change from entry to every return (mod 8), `None` if the
    /// returns disagree or a callee's is unknown.
    pub x87_delta: Option<u8>,
    /// The `ret n` immediate, when every return agrees.
    pub cleanup: Option<u16>,
    /// The function's own statements touch x87 state.
    pub uses_x87: bool,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Effect {
    pub uses: u32,
    pub kills: u32,
    pub writes: u32,
}

impl Effect {
    pub fn read(&mut self, m: u32) {
        self.uses |= m & !self.kills;
    }
    pub fn write(&mut self, m: u32, sure: bool) {
        if sure {
            self.kills |= m;
        }
        self.writes |= m;
    }
    pub fn then(&mut self, next: Effect) {
        self.uses |= next.uses & !self.kills;
        self.kills |= next.kills;
        self.writes |= next.writes;
    }
}

pub fn touches_x87(op: Intrinsic) -> bool {
    matches!(op, Intrinsic::X87(_) | Intrinsic::X87ReadControl | Intrinsic::X87ReadStatus | Intrinsic::X87Wait | Intrinsic::MmxEnter | Intrinsic::Emms)
}

/// `sure` is false inside `If` and `Repeat` bodies: a write there may not
/// happen, so it does not end a register's liveness.
pub fn stmts_effect(list: &[Stmt], e: &mut Effect, sure: bool) {
    for s in list {
        match s {
            Stmt::ReadReg { reg, .. } => e.read(gpr(*reg)),
            Stmt::WriteReg { reg, slice, .. } => {
                // A partial write keeps the other bits: it reads them.
                if *slice != Slice::Full {
                    e.read(gpr(*reg));
                }
                e.write(gpr(*reg), sure && *slice == Slice::Full);
            }
            Stmt::ReadFlag { flag, .. } => e.read(flag_bit(*flag)),
            Stmt::WriteFlag { flag, .. } => e.write(flag_bit(*flag), sure),
            Stmt::ReadEflags { .. } => e.read(FLAGS | EFLAGS_REST),
            Stmt::WriteEflags { mask, .. } => {
                e.write(modelled(*mask), sure);
                e.read(EFLAGS_REST);
                e.write(EFLAGS_REST, false);
            }
            Stmt::ReadXmm { reg, .. } => e.read(xmm(*reg)),
            Stmt::WriteXmm { reg, .. } => e.write(xmm(*reg), sure),
            Stmt::ReadMmx { .. } | Stmt::WriteMmx { .. } => {
                e.read(X87);
                e.write(X87, false);
            }
            Stmt::If { then, otherwise, .. } => {
                stmts_effect(then, e, false);
                stmts_effect(otherwise, e, false);
            }
            Stmt::Repeat { kind, body } => {
                e.read(gpr(Gpr::Ecx));
                stmts_effect(body, e, false);
                if *kind != RepKind::Rep {
                    e.read(flag_bit(Flag::Zf));
                }
                e.write(gpr(Gpr::Ecx), false);
            }
            Stmt::Intrinsic { op, .. } if touches_x87(*op) => {
                e.read(X87);
                e.write(X87, false);
            }
            Stmt::LazyFlags(l) => {
                for (f, _) in &l.formula.flags {
                    e.write(flag_bit(*f), sure);
                }
            }
            _ => {}
        }
    }
}

/// A callee's effect: what its signature reads and may write. A callee with
/// no signature adds nothing (the sim tier never runs past a call to one).
pub fn callee_effect(e: &mut Effect, sigs: &BTreeMap<u32, Signature>, t: u32) {
    if let Some(s) = sigs.get(&t) {
        e.read(s.reads);
        e.write(s.writes, false);
    }
}

pub fn insn_effect(i: &IrInsn, f: &IrFunction, sigs: &BTreeMap<u32, Signature>) -> Effect {
    let mut e = Effect::default();
    stmts_effect(&i.stmts, &mut e, true);
    match &i.control {
        Control::Call { target, continuation, .. } => {
            match target {
                Target::Direct(t) => callee_effect(&mut e, sigs, *t),
                Target::Dynamic(_) => {
                    e.read(ALL);
                    e.write(ALL, false);
                }
            }
            if !f.blocks.contains_key(continuation) {
                callee_effect(&mut e, sigs, *continuation);
            }
        }
        Control::Jump { target: Target::Direct(t), tail: true, .. } => callee_effect(&mut e, sigs, *t),
        Control::Jump { target: Target::Dynamic(_), .. } => {
            e.read(ALL);
            e.write(ALL, false);
        }
        Control::Branch { taken, fallthrough, .. } => {
            for d in [taken, fallthrough] {
                if d.tail {
                    callee_effect(&mut e, sigs, d.pc);
                }
            }
        }
        Control::Switch { cases, .. } => {
            for d in cases.iter().filter(|d| d.tail) {
                callee_effect(&mut e, sigs, d.pc);
            }
        }
        _ => {}
    }
    e
}

/// (live in at entry, everything written, written by own statements).
pub fn liveness(f: &IrFunction, sigs: &BTreeMap<u32, Signature>) -> (u32, u32, u32) {
    let mut own = Effect::default();
    for i in f.insns() {
        stmts_effect(&i.stmts, &mut own, true);
    }
    let effects: BTreeMap<u32, Effect> = f
        .blocks
        .iter()
        .map(|(&pc, b)| {
            let mut e = Effect::default();
            for i in &b.insns {
                e.then(insn_effect(i, f, sigs));
            }
            (pc, e)
        })
        .collect();
    let succ: BTreeMap<u32, Vec<u32>> = f.blocks.iter().map(|(&pc, b)| (pc, successors_with_calls(f, b))).collect();
    let mut live: BTreeMap<u32, u32> = effects.iter().map(|(&pc, e)| (pc, e.uses)).collect();
    loop {
        let mut changed = false;
        for (&pc, e) in effects.iter().rev() {
            let out = succ[&pc].iter().map(|s| live.get(s).copied().unwrap_or(0)).fold(0, |a, b| a | b);
            let inn = e.uses | (out & !e.kills);
            if live[&pc] != inn {
                live.insert(pc, inn);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let writes = effects.values().fold(0, |a, e| a | e.writes);
    (live.get(&f.entry).copied().unwrap_or(0), writes, own.writes)
}

/// The `ret n` immediate, when every return of `f` agrees.
pub fn cleanup(f: &IrFunction) -> Option<u16> {
    let mut seen = f.insns().filter_map(|i| match &i.control {
        Control::Return { cleanup, .. } => Some(*cleanup),
        _ => None,
    });
    let first = seen.next()?;
    seen.all(|c| c == first).then_some(first)
}

/// Reads and writes of every function in `functions`, a fixpoint over the
/// call graph (x87 depth left at its default: the sim tier settles that).
/// A callee outside `functions` reads and writes everything.
pub fn signatures(functions: &BTreeMap<u32, IrFunction>) -> BTreeMap<u32, Signature> {
    let mut sigs: BTreeMap<u32, Signature> = functions.iter().map(|(&pc, f)| (pc, Signature { cleanup: cleanup(f), ..Signature::default() })).collect();
    // Callees discovery has no function for: everything, so a caller's
    // live-in and writes stay sound.
    let mut outside = BTreeMap::new();
    for f in functions.values() {
        let e = crate::closure::edges(f);
        for t in e.calls.into_iter().chain(e.tails) {
            if !functions.contains_key(&t) {
                outside.insert(t, Signature { reads: ALL, writes: ALL, ..Signature::default() });
            }
        }
    }
    sigs.extend(outside);
    for _ in 0..64 {
        let mut changed = false;
        for (&pc, f) in functions {
            let (reads, writes, own) = liveness(f, &sigs);
            let old = sigs[&pc];
            let new = Signature { reads: reads | old.reads, writes: writes | old.writes, own, ..old };
            if new != old {
                sigs.insert(pc, new);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    sigs
}
