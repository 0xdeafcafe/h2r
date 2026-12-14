//! IR to C11, one owner function at a time.
//!
//! Shape of a generated handler (see `c/h2gen.h` for the macros):
//!
//! ```c
//! TransferAbi h2fn_002d21c6(CpuAbi *cpu, ExecCtxOpaque *ctx, uint32_t start) {
//!     H2_LOCALS_HOMED(0x1f3u);      // written registers and EFLAGS into locals
//!     switch (start) {              // validated entry/resume selector
//!     case 0x002d21c6u: goto L_002d21c6;
//!     case 0x002d2205u: goto L_002d2205;   // call continuation
//!     default: break;
//!     }
//!     ...stop with H2SHIM_BAD_ENTRY...
//! L_002d21c6:
//!     /* 0x002d21c6 */ { uint32_t t0 = ebp; ... }
//! }
//! ```
//!
//! Registers and flags the handler writes live in locals for the whole
//! handler. Every way out (transfer, fault, stop) sets the outgoing
//! transfer and jumps to the one shared epilogue, which spills them to
//! `CpuAbi`, so state is canonical whenever the runtime sees it. A register
//! the handler never writes has no local: it is read from `CpuAbi` where it
//! is used, and never loaded, spilled or reloaded (see [`homes`]). Written
//! XMM registers can use the same homes. Guest memory goes through the ABI's
//! checked helpers or the gated inline RAM path (`h2fastmem.h`). The gate
//! is held across consecutive accesses and dropped (`H2_GATE_DROP`) before
//! anything that takes the context, at every exit, and every few loop trips. All arithmetic is
//! unsigned and fixed-width, through the total helpers in `h2gen.h`, so no
//! IR operation can become C undefined behaviour.
//!
//! Transfers (LIFTER.md §2): a direct jump or branch side marked `tail`,
//! and any computed jump, is `JUMP`/`ENTRY`; a call is `CALL`/`ENTRY` with
//! the continuation as resume PC; a return is `RETURN`/`RETURN_TARGET`. A
//! switch compares the target the guest actually loaded against its
//! validated cases and stops on anything else. An unsupported instruction
//! stops with its mnemonic and reason.
//!
//! Atomic instructions run their pure prefix (address and operand), then
//! one runtime call (`h2abi_v1_atomic_rmw`, `xchg` or `cmpxchg`) that does
//! the whole read-modify-write, flags included, under the runtime's lock.
//! The locals are spilled to `CpuAbi` before it and reloaded after, the old
//! value comes back in a local (never a pointer into `CpuAbi`), and a
//! failing call leaves through the usual fault exit with nothing changed.
//!
//! Inside a REP loop every exit (fault or stop) first restores EFLAGS and
//! the defined mask saved when the instruction began, matching the IR's
//! `Repeat` contract: a faulting `repe cmpsb` reports its starting flags.
//!
//! `LazyFlags` statements capture their formula's inputs and are settled
//! into `fl`/`fd` only where something reads them and in the epilogue; see
//! [`crate::lazy`].
//!
//! A handler longer than [`Split`] allows is emitted as static parts behind
//! a router that has the handler's name; a local edge between parts leaves
//! one through its epilogue and the router enters the other at the block
//! (`H2_PART_GOTO`, "Handler parts" in `h2gen.h`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;


use ir::{
    Addr, Atomic, AtomicOp, BinOp, CallKind, CastOp, CmpOp, Control, Dest, Expr, Fault, Flag, FlagFormula, FlagValue, Gpr, Intrinsic,
    IrFunction, IrInsn, RepKind, Segment, Slice, Stmt, StopReason, Target, Temp, UnOp, Value, Width,
};

use crate::lazy::{self, Lazy, Pend};

mod span;

/// Everything the emitter needs to know about one owner's place in the
/// image, decided by [`crate::plan`].
pub struct OwnerShape<'a> {
    /// Start selectors the handler accepts: its entry, and the interior
    /// entries and call continuations it is the canonical owner of.
    pub selectors: &'a BTreeSet<u32>,
    /// Loops: each header polls for preemption ([`crate::backedge`]).
    pub loops: &'a crate::backedge::Loops,
    /// Count guest memory accesses in the handler ([`crate::Codegen`]).
    pub accounting: bool,
    /// Count the plan's block costs instead ([`crate::clock`]; needs
    /// `accounting`): `H2_CLOCK` at the function entry and each loop trip.
    pub block_clock: bool,
    /// Native fast paths that skip exception flags no guest code reads
    /// ([`crate::Codegen::for_image`]).
    pub fp: crate::FpForms,
    /// The module's function entries (each has a handler `h2fn_<entry>`)
    /// and their entry indices (RUNTIME-CONTRACT.md §2, the entry table;
    /// the C names an index by [`entry_index_symbol`], which the registry
    /// defines, so a shard's text does not hold the number):
    /// a call or tail jump to one may invoke it directly (`H2_DCALL`,
    /// `H2_DJUMP`; RUNTIME-CONTRACT.md §4, "Direct calls"), if the
    /// runtime's entry table holds it at that index. `None` emits every
    /// transfer for the runner.
    pub functions: Option<&'a BTreeMap<u32, u32>>,
}

/// [`homes`] bit for EFLAGS and its defined mask (bits 0-7 are the GPRs in
/// encoding order, [`Gpr::index`]).
pub const HOME_FLAGS: u32 = 1 << 8;
/// Upper home-mask bits for XMM0..7, independent of the integer homes switch.
const XMM_BASE: u8 = 9;

/// Which registers `f`'s handler keeps in C locals: those it can write,
/// as a [`Gpr::index`] bit set plus [`HOME_FLAGS`] and bits 9–16 for XMM0–7.
///
/// A register outside the set is never assigned by the handler, so
/// `CpuAbi` holds its current value at every point: on entry, across a
/// direct call (the callee writes it there) and an atomic (the runtime
/// writes it there). The handler reads it from `CpuAbi` where it is used
/// and has nothing to load, spill or reload for it. A register inside the
/// set is loaded on entry, spilled at every exit and before a direct call
/// or atomic, and reloaded after them, exactly as before.
///
/// Partial writes (`AL`, `AH`, `AX`) read the rest of the register, so
/// they count as writes of the whole register and keep it in a local.
/// ESP is always kept: the direct-call macros read the local. EFLAGS is
/// kept whenever any flag is read or written, any `Repeat` runs (it saves
/// and restores EFLAGS and reads DF) and any atomic runs (the runtime
/// writes the flags).
pub fn homes(f: &IrFunction) -> u32 {
    fn walk(list: &[Stmt], m: &mut u32) {
        for s in list {
            match s {
                Stmt::WriteReg { reg, .. } => *m |= 1 << reg.index(),
                Stmt::WriteXmm { reg, .. } => *m |= 1 << (XMM_BASE + *reg),
                Stmt::ReadFlag { .. }
                | Stmt::WriteFlag { .. }
                | Stmt::ReadEflags { .. }
                | Stmt::WriteEflags { .. }
                | Stmt::LazyFlags(_) => *m |= HOME_FLAGS,
                Stmt::If { then, otherwise, .. } => {
                    walk(then, m);
                    walk(otherwise, m);
                }
                Stmt::Repeat { body, .. } => {
                    // The C loop counts ECX and the bulk copy moves ESI/EDI.
                    *m |= HOME_FLAGS | 1 << Gpr::Ecx.index() | 1 << Gpr::Esi.index() | 1 << Gpr::Edi.index();
                    walk(body, m);
                }
                _ => {}
            }
        }
    }
    let mut m = 1 << Gpr::Esp.index();
    for i in f.insns() {
        walk(&i.stmts, &mut m);
        if let Some(a) = &i.atomic {
            m |= HOME_FLAGS;
            if let Some((g, _)) = a.old {
                m |= 1 << g.index();
            }
        }
    }
    m
}

/// Homed registers each statement list may assign (its locals change).
fn assigned(list: &[Stmt]) -> u32 {
    list.iter()
        .map(|s| match s {
            Stmt::WriteReg { reg, .. } => 1 << reg.index(),
            Stmt::WriteXmm { reg, .. } => 1 << (XMM_BASE + *reg),
            Stmt::WriteFlag { .. } | Stmt::WriteEflags { .. } | Stmt::LazyFlags(_) => HOME_FLAGS,
            Stmt::If { then, otherwise, .. } => assigned(then) | assigned(otherwise),
            Stmt::Repeat { body, .. } => {
                HOME_FLAGS | 1 << Gpr::Ecx.index() | 1 << Gpr::Esi.index() | 1 << Gpr::Edi.index() | assigned(body)
            }
            _ => 0,
        })
        .fold(0, |a, m| a | m)
}

/// The homed registers whose local may differ from `CpuAbi` just before
/// each call or tail jump (by instruction PC): what a direct call has to
/// spill before invoking its callee ([`homes`] keeps the rest in `CpuAbi`
/// already).
///
/// A local and its `CpuAbi` field agree on entry (the handler loaded it),
/// after a direct call returns inline or an atomic (both reload every
/// homed local), and after any full spill. Only the statement that assigns
/// a local makes them differ, so this is a forward union over the local
/// CFG of [`assigned`] since the last of those points. Every start
/// selector (entries, continuations, REP restarts, loop resumes) is
/// entered with them agreeing, which adds nothing to the union.
pub fn dirty_at_exits(f: &IrFunction, home: u32) -> BTreeMap<u32, u32> {
    // Dirty at the end of each block, given dirty at its start; records
    // the mask at each call or tail jump when `out` is given.
    let walk = |b: &ir::IrBlock, mut dirty: u32, mut out: Option<&mut BTreeMap<u32, u32>>| {
        for i in &b.insns {
            if let Some(a) = &i.atomic {
                // H2_ATOMIC spills and reloads every homed local; then the
                // old value merges into its register.
                dirty = a.old.map_or(0, |(g, _)| 1 << g.index());
                continue;
            }
            dirty |= assigned(&i.stmts);
            if matches!(i.control, Control::Call { .. } | Control::Jump { tail: true, .. })
                && let Some(o) = out.as_deref_mut()
            {
                o.insert(i.pc, dirty & home);
            }
        }
        dirty
    };
    let succ = |b: &ir::IrBlock| -> Vec<u32> {
        let Some(last) = b.insns.last() else { return vec![] };
        let local = |d: &Dest| (!d.tail).then_some(d.pc);
        match &last.control {
            Control::Next => vec![last.next_pc()],
            Control::Jump { target: Target::Direct(t), tail: false, .. } => vec![*t],
            Control::Branch { taken, fallthrough, .. } => local(taken).into_iter().chain(local(fallthrough)).collect(),
            Control::Switch { cases, .. } => cases.iter().filter_map(local).collect(),
            _ => vec![],
        }
    };
    let mut dirty_in: BTreeMap<u32, u32> = f.blocks.keys().map(|&k| (k, 0)).collect();
    loop {
        let mut changed = false;
        for b in f.blocks.values() {
            let out = walk(b, dirty_in[&b.start], None);
            for t in succ(b) {
                if let Some(d) = dirty_in.get_mut(&t)
                    && *d | out != *d
                {
                    *d |= out;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut masks = BTreeMap::new();
    for b in f.blocks.values() {
        walk(b, dirty_in[&b.start], Some(&mut masks));
    }
    masks
}

/// The registry's constant holding function `entry`'s entry index. A
/// direct call names the symbol instead of the number, so adding or
/// removing a function renumbers the registry's rows without touching the
/// text of any shard that calls one.
pub fn entry_index_symbol(entry: u32) -> String {
    format!("h2gen_ix_{entry:08x}")
}

/// The C symbol of an owner's handler.
pub fn symbol(entry: u32) -> String {
    format!("h2fn_{entry:08x}")
}

/// Emit one owner as a C function definition, cut into parts when it is
/// longer than [`Split::DEFAULT`] allows.
pub fn function(f: &IrFunction, shape: &OwnerShape<'_>) -> String {
    function_with(f, shape, Split::DEFAULT)
}

/// When a handler is cut into parts ("Handler parts" in `h2gen.h`).
///
/// Clang's time on a function grows about as its lines^1.4
/// (docs/recompiler/emit/notes/build-perf.md), and the few largest handlers are
/// about half of a cold build. A handler whose C is longer than `above`
/// lines is emitted as static parts of about `part` lines each, cut at
/// block starts in address order, behind a router with the handler's name.
/// A local edge between parts leaves the first through its shared
/// epilogue, exactly as an exit to the runner would, and the router enters
/// the other at the block, as a resume would. Every part is analysed as the
/// whole handler (register homes, dirty masks, lazy flags, loop headers):
/// at a part's entry those see canonical state, which is what a selector
/// already is, so the lowering inside a part is unchanged. Cuts avoid the
/// inside of a loop until a part reaches three times `part`, since every
/// trip across a cut costs a handler exit and entry. Nothing else changes:
/// the module registers the same entries and resumes against the router.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    /// Cut a handler whose C is longer than this many lines.
    pub above: usize,
    /// Aim for parts of about this many lines.
    pub part: usize,
}

impl Split {
    /// What `h2 build` uses: handlers over 3000 lines, in parts of about
    /// 1500. The 663 retail handlers of 2000 lines or more are about half
    /// of clang's time (notes/build-perf.md).
    pub const DEFAULT: Split = Split { above: 3000, part: 1500 };
    /// Never cut.
    pub const NEVER: Split = Split { above: usize::MAX, part: usize::MAX };
    /// Cut at nearly every block start, loops included: the tests' worst
    /// case.
    pub const EVERY_BLOCK: Split = Split { above: 0, part: 1 };
}

/// The bit a part's entry for a block reached from another part carries
/// in `start` (`H2_PART_CUT`): guest code is below 2 GiB, so no selector
/// has it.
pub const PART_CUT: u32 = 0x8000_0000;

/// [`function`] with an explicit [`Split`].
pub fn function_with(f: &IrFunction, shape: &OwnerShape<'_>, split: Split) -> String {
    function_emitted(f, shape, split).joined()
}

/// A handler's C, and the lazy-flag formula functions it calls
/// ([`formula_fn`]), apart so a file holding many handlers defines each
/// formula once.
#[derive(Debug, Clone, Default)]
pub struct Emitted {
    /// `(name, definition)`, in the handler's formula order. A name is a
    /// hash of its definition, so equal names are equal definitions.
    pub formulas: Vec<(String, String)>,
    /// The handler, after its formulas.
    pub text: String,
}

impl Emitted {
    /// Formulas, then the handler: one handler's C on its own.
    pub fn joined(self) -> String {
        let mut out: String = self.formulas.into_iter().map(|(_, d)| d).collect();
        out.push_str(&self.text);
        out
    }
}

/// [`function_with`], with the formula functions apart.
pub fn function_emitted(f: &IrFunction, shape: &OwnerShape<'_>, split: Split) -> Emitted {
    emit_handler(f, shape, split, |fm| formula_fn(fm))
}

/// Many owners use identical flag arithmetic. Cache the rendered function
/// per worker, keeping the file-level name and collision checks unchanged.
pub(crate) type FormulaCache = HashMap<Arc<FlagFormula>, (String, String)>;

pub(crate) fn function_cached(f: &IrFunction, shape: &OwnerShape<'_>, split: Split, cache: &mut FormulaCache) -> Emitted {
    emit_handler(f, shape, split, |fm| {
        cache.entry(fm.clone()).or_insert_with(|| formula_fn(fm)).clone()
    })
}

fn emit_handler(
    f: &IrFunction,
    shape: &OwnerShape<'_>,
    split: Split,
    mut render: impl FnMut(&Arc<FlagFormula>) -> (String, String),
) -> Emitted {
    let mut e = Emitter::new(f, shape);
    if let Some(l) = &e.lazy {
        e.formulas = l.formulas.iter().map(&mut render).collect();
        e.settle_fn(f.entry);
    }
    let body = e.out.len();
    e.handler(f, &symbol(f.entry), "", None);
    if let Some(parts) = Parts::of(f, shape, split, &e.out, body, &e.blocks_at) {
        e.out.truncate(body);
        e.split(f, &parts);
    }
    let formulas = std::mem::take(&mut e.formulas);
    Emitted { formulas, text: e.finish() }
}

/// A lazy formula as a C function of its slots: EFLAGS `fl` with the
/// formula's flags that are in `m` replaced by their computed values.
/// Always inlined, so clang sees each call with its constant mask (a
/// single-flag read keeps only that flag's arithmetic). Named by a hash of
/// the definition, so handlers in a file share one copy and a name never
/// changes while the formula does not.
fn formula_fn(fm: &FlagFormula) -> (String, String) {
    let mut body = String::new();
    for (i, w) in fm.params.iter().enumerate() {
        body.push_str(&format!("{t} t{i} = ({t})a{i};\n", t = ty(*w)));
    }
    for (t, e) in &fm.body {
        body.push_str(&format!("{} t{} = {};\n", ty(t.width), t.id, expr(*t, e)));
    }
    for (flag, v) in &fm.flags {
        let b = flag.eflags_bit();
        body.push_str(&format!("if (m & {:#x}u) fl = (fl & ~{:#x}u) | ((uint32_t)({} & 1u) << {b});\n", 1u32 << b, 1u32 << b, val(v)));
    }
    let params: String = (0..fm.params.len()).map(|i| format!("uint64_t a{i}, ")).collect();
    let tail = format!("({params}uint32_t m, uint32_t fl) {{\n{body}return fl;\n}}\n");
    let name = format!("h2lzf_{:016x}", crate::fnv64(tail.as_bytes()));
    let def = format!("static inline __attribute__((always_inline)) uint32_t {name}{tail}");
    (name, def)
}

/// A call of formula function `name` on the first `n` slots.
fn formula_call(name: &str, n: usize, mask: &str, fl: &str) -> String {
    let slots: String = (0..n).map(|i| format!("lz{i}, ")).collect();
    format!("{name}({slots}{mask}, {fl})")
}

/// A handler's parts ([`Split`]).
struct Parts {
    /// Each block start's part.
    of: BTreeMap<u32, usize>,
    /// For each part, its blocks that a block of another part branches,
    /// jumps, switches or falls through to.
    cut_ins: Vec<BTreeSet<u32>>,
}

impl Parts {
    /// Cut `f`, whose unsplit C is `text[body..]` with each block's label
    /// at `blocks_at`, or `None` to keep it whole.
    fn of(f: &IrFunction, shape: &OwnerShape<'_>, split: Split, text: &str, body: usize, blocks_at: &[(u32, usize)]) -> Option<Parts> {
        let lines = |s: &str| s.bytes().filter(|&c| c == b'\n').count();
        let total = lines(&text[body..]);
        if total <= split.above || blocks_at.len() < 2 {
            return None;
        }
        if f.blocks.keys().chain(shape.selectors).any(|&pc| pc & PART_CUT != 0) {
            return None;
        }
        // A cut at `c` is inside a loop when a back-edge spans it.
        let spans: Vec<(u32, u32)> =
            shape.loops.back_edges.iter().map(|&(from, header)| (from.min(header), from.max(header))).collect();
        let inside = |c: u32| spans.iter().any(|&(lo, hi)| lo < c && c <= hi);
        let mut of = BTreeMap::new();
        let (mut k, mut run, mut done) = (0usize, 0usize, 0usize);
        for (i, &(start, at)) in blocks_at.iter().enumerate() {
            let end = blocks_at.get(i + 1).map_or(text.len(), |n| n.1);
            let cost = lines(&text[at..end]);
            if run >= split.part
                && total - done >= split.part / 2
                && (!inside(start) || run >= split.part.saturating_mul(3))
            {
                k += 1;
                run = 0;
            }
            of.insert(start, k);
            run += cost;
            done += cost;
        }
        if k == 0 {
            return None;
        }
        let mut cut_ins = vec![BTreeSet::new(); k + 1];
        for b in f.blocks.values() {
            for t in crate::backedge::successors(b, &f.blocks) {
                if of[&t] != of[&b.start] {
                    cut_ins[of[&t]].insert(t);
                }
            }
        }
        Some(Parts { of, cut_ins })
    }
}

/// Recognize the complete flat MOVS iteration, including its address updates.
/// Never infer memory behavior from a mnemonic or an instruction byte string.
fn rep_movs_width(body: &[Stmt]) -> Option<u32> {
    let [
        Stmt::ReadFlag { dst: df, flag: Flag::Df },
        Stmt::Assign { dst: step, expr: Expr::Select { cond, a: neg, b: pos } },
        Stmt::ReadReg { dst: src, reg: Gpr::Esi, slice: Slice::Full },
        Stmt::ReadReg { dst, reg: Gpr::Edi, slice: Slice::Full },
        Stmt::Load { dst: value, addr: from },
        Stmt::Store { addr: to, value: stored },
        Stmt::Assign { dst: next_src, expr: Expr::Binary { op: BinOp::Add, a: sa, b: ss } },
        Stmt::WriteReg { reg: Gpr::Esi, slice: Slice::Full, value: new_src },
        Stmt::Assign { dst: next_dst, expr: Expr::Binary { op: BinOp::Add, a: da, b: ds } },
        Stmt::WriteReg { reg: Gpr::Edi, slice: Slice::Full, value: new_dst },
    ] = body else { return None };
    let width = value.width.bytes();
    (matches!(width, 1 | 2 | 4) && *cond == Value::Temp(*df)
        && *pos == Value::u32(width) && *neg == Value::u32(width.wrapping_neg())
        && *from == (Addr { seg: Segment::Flat, offset: Value::Temp(*src) })
        && *to == (Addr { seg: Segment::Flat, offset: Value::Temp(*dst) })
        && *stored == Value::Temp(*value)
        && *sa == Value::Temp(*src) && *ss == Value::Temp(*step)
        && *da == Value::Temp(*dst) && *ds == Value::Temp(*step)
        && *new_src == Value::Temp(*next_src) && *new_dst == Value::Temp(*next_dst))
        .then_some(width)
}

struct Emitter<'a> {
    out: String,
    shape: &'a OwnerShape<'a>,
    /// Registers kept in locals ([`homes`]); the others are read from
    /// `CpuAbi`.
    home: u32,
    /// [`dirty_at_exits`]: what each direct call or tail jump spills.
    dirty: BTreeMap<u32, u32>,
    /// Emitting a `Repeat` body: exits restore the saved EFLAGS first.
    in_repeat: bool,
    /// The handler has x87 ops: it has the x87 locals and fail block.
    x87: bool,
    /// The handler polls (loop headers, or REP loops with accounting): it
    /// has `H2_PREEMPT_LOCALS`.
    polled: bool,
    /// A host FP control sample dominates the current register-only run.
    fp_ready: bool,
    span: Option<(u32, span::Span)>,
    /// Guarded x87 TOP predictions at instruction entry.
    top: BTreeMap<u32, u8>,
    /// The handler's lazy flags, if it has any.
    lazy: Option<Lazy>,
    /// What may be pending at the statement being emitted.
    pend: Pend,
    /// `h2lz_` suffix: the handler's entry, as `%08x`.
    entry_of_settle: String,
    /// Each lazy formula's shared function ([`formula_fn`]): its name, by
    /// the handler's formula index, and its definition.
    formulas: Vec<(String, String)>,
    /// Handlers invoked directly, which need prototypes.
    direct: BTreeSet<u32>,
    /// Each block start's part ([`Parts`]); empty for a whole handler.
    part_of: BTreeMap<u32, usize>,
    /// The part being emitted.
    current: usize,
    /// Where each block's label starts in `out` (block start, offset).
    blocks_at: Vec<(u32, usize)>,
}

/// Whether `insns` hold a `Repeat` at the top level.
fn repeats<'i>(mut insns: impl Iterator<Item = &'i IrInsn>) -> bool {
    insns.any(|i| i.stmts.iter().any(|s| matches!(s, Stmt::Repeat { .. })))
}

impl<'a> Emitter<'a> {
    fn new(f: &IrFunction, shape: &'a OwnerShape<'a>) -> Emitter<'a> {
        let x87 = crate::x87::uses_x87(f);
        let home = homes(f);
        Emitter {
            out: String::new(),
            shape,
            home,
            dirty: dirty_at_exits(f, home),
            in_repeat: false,
            x87,
            polled: false,
            fp_ready: false,
            span: None,
            top: if x87 { crate::x87::top::hints(f) } else { BTreeMap::new() },
            lazy: Lazy::of(f),
            pend: Pend::default(),
            entry_of_settle: format!("{:08x}", f.entry),
            formulas: Vec::new(),
            direct: BTreeSet::new(),
            part_of: BTreeMap::new(),
            current: 0,
            blocks_at: Vec::new(),
        }
    }

    /// The C: prototypes of the handlers this one may invoke directly,
    /// then what was emitted.
    fn finish(self) -> String {
        if self.direct.is_empty() {
            return self.out;
        }
        let mut out: String = self
            .direct
            .iter()
            .map(|t| {
                format!(
                    "TransferAbi {}(CpuAbi *, ExecCtxOpaque *, uint32_t);\nextern const uint16_t {};\n",
                    symbol(*t),
                    entry_index_symbol(*t)
                )
            })
            .collect();
        out.push_str(&self.out);
        out
    }

    /// Whether the block holding `pc` is in the part being emitted (always,
    /// for a whole handler).
    fn in_part(&self, pc: u32) -> bool {
        self.part_of.is_empty() || self.part_of.range(..=pc).next_back().is_none_or(|(_, &k)| k == self.current)
    }

    /// The parts of `f`, each a static `h2fn_<entry>_p<k>`, and the router
    /// `h2fn_<entry>` that enters them ("Handler parts" in `h2gen.h`).
    fn split(&mut self, f: &IrFunction, parts: &Parts) {
        let name = symbol(f.entry);
        let count = parts.cut_ins.len();
        for k in 0..count {
            self.line(0, format!("static __attribute__((noinline)) TransferAbi {name}_p{k}(CpuAbi *, ExecCtxOpaque *, uint32_t);"));
        }
        // Each selector to the part holding its block; the rest (the
        // first part's, and any other start) to the first part, whose
        // switch stops on a bad one as a whole handler's does.
        let mut routes: Vec<Vec<u32>> = vec![Vec::new(); count];
        for &s in self.shape.selectors {
            let k = parts.of.range(..=s).next_back().map_or(0, |(_, &k)| k);
            routes[k].push(s);
        }
        self.line(0, format!("TransferAbi {name}(CpuAbi *cpu, ExecCtxOpaque *ctx, uint32_t start) {{"));
        self.line(1, "H2_PART_LENT();");
        self.line(1, "uint32_t k_ = 0u;");
        self.line(1, "switch (start) {");
        for (k, sels) in routes.iter().enumerate().skip(1) {
            for s in sels {
                self.line(1, format!("case {s:#010x}u:"));
            }
            if !sels.is_empty() {
                self.line(2, format!("k_ = {k}u; break;"));
            }
        }
        self.line(1, "default: break;");
        self.line(1, "}");
        self.line(1, "for (;;) {");
        self.line(2, "TransferAbi t_;");
        self.line(2, "switch (k_) {");
        for k in 1..count {
            self.line(2, format!("case {k}u: t_ = {name}_p{k}(cpu, ctx, start); break;"));
        }
        self.line(2, format!("default: t_ = {name}_p0(cpu, ctx, start); break;"));
        self.line(2, "}");
        self.line(2, "if (t_.kind != H2_PART) return t_;");
        self.line(2, "H2_PART_RELEND();");
        self.line(2, "k_ = t_.resume_pc;");
        self.line(2, "start = t_.target_pc | H2_PART_CUT;");
        self.line(1, "}");
        self.line(0, "}");
        self.part_of = parts.of.clone();
        for k in 0..count {
            self.current = k;
            self.handler(f, &format!("{name}_p{k}"), "static __attribute__((noinline)) ", Some(&parts.cut_ins[k]));
        }
    }
}

/// C for `reg[slice] = v` (a partial-register merge below `Full`); `v` is
/// a C expression of the slice's width or wider.
fn write_reg(g: Gpr, slice: Slice, v: &str) -> String {
    let r = reg_name(g);
    match slice {
        Slice::Full => format!("{r} = (uint32_t)({v});"),
        Slice::Low16 => format!("{r} = ({r} & 0xffff0000u) | (uint32_t)(uint16_t)({v});"),
        Slice::Low8 => format!("{r} = ({r} & 0xffffff00u) | (uint32_t)(uint8_t)({v});"),
        Slice::High8 => format!("{r} = ({r} & 0xffff00ffu) | ((uint32_t)(uint8_t)({v}) << 8);"),
    }
}

/// C storage type for a width. `W1` values are `uint8_t` holding 0 or 1.
pub(crate) fn ty(w: Width) -> &'static str {
    match w {
        Width::W1 | Width::W8 => "uint8_t",
        Width::W16 => "uint16_t",
        Width::W32 => "uint32_t",
        Width::W64 => "uint64_t",
        Width::W128 | Width::W80 => "h2u128",
    }
}

/// The unsigned type arithmetic is done in: at least `unsigned int`, so
/// narrow operands are never promoted to signed `int`.
fn uty(w: Width) -> &'static str {
    match w {
        Width::W1 | Width::W8 | Width::W16 | Width::W32 => "uint32_t",
        Width::W64 => "uint64_t",
        Width::W128 | Width::W80 => "h2u128",
    }
}

/// Helper-name suffix (`h2_shl32`).
fn n(w: Width) -> u32 {
    match w {
        Width::W1 => 8,
        w => w.bits(),
    }
}

fn lit(w: Width, bits: u128) -> String {
    match w {
        Width::W1 | Width::W8 => format!("(uint8_t){bits:#x}u"),
        Width::W16 => format!("(uint16_t){bits:#x}u"),
        Width::W32 => format!("{bits:#x}u"),
        Width::W64 => format!("UINT64_C({bits:#x})"),
        Width::W128 | Width::W80 => {
            let (hi, lo) = ((bits >> 64) as u64, bits as u64);
            if hi == 0 {
                format!("((h2u128)UINT64_C({lo:#x}))")
            } else {
                format!("(((h2u128)UINT64_C({hi:#x}) << 64) | UINT64_C({lo:#x}))")
            }
        }
    }
}

/// An unsigned constant in a wider arithmetic type (`uty`).
fn ulit(w: Width, bits: u128) -> String {
    match uty(w) {
        "uint32_t" => format!("{bits:#x}u"),
        "uint64_t" => format!("UINT64_C({bits:#x})"),
        _ => lit(Width::W128, bits),
    }
}

/// C running `arms[i]` when `lzk` is `kinds[i]`: the arm alone for one
/// kind, a `switch` for several.
fn by_kind(kinds: &[u32], arms: &[String]) -> String {
    match kinds {
        [_] => arms[0].clone(),
        _ => {
            let cases: String = kinds.iter().zip(arms).map(|(k, a)| format!("case {k}u: {{ {a}break; }} ")).collect();
            format!("switch (lzk) {{ {cases}default: break; }} ")
        }
    }
}

pub(crate) fn val(v: &Value) -> String {
    match v {
        Value::Temp(t) => format!("t{}", t.id),
        Value::Const { width, bits } => lit(*width, *bits),
    }
}

/// Cast an arithmetic-type expression back to `w`'s storage type.
fn wrap(w: Width, s: String) -> String {
    if w == Width::W1 { format!("(uint8_t)(({s}) & 1u)") } else { format!("({})({s})", ty(w)) }
}

fn reg_name(g: Gpr) -> &'static str {
    ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"][g.index()]
}

fn c_string(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_ascii_graphic() || c == ' ' => out.push(c),
            _ => out.push('?'),
        }
    }
    out.push('"');
    out
}

/// `H2_RAISE(pc, saved_eip, code, arg)` for a guest exception at `insn`.
/// Traps report the next instruction as the saved EIP, faults their own.
fn raise(f: Fault, insn: &IrInsn) -> String {
    let (code, arg) = match f {
        Fault::DivideError => ("H2SHIM_DIVIDE_ERROR", "0u".into()),
        Fault::Breakpoint => ("H2SHIM_BREAKPOINT", "0u".into()),
        Fault::InvalidOpcode => ("H2SHIM_INVALID_OPCODE", "0u".into()),
        Fault::Interrupt(v) => ("H2SHIM_INTERRUPT", format!("{v}u")),
        Fault::Overflow => ("H2SHIM_OVERFLOW", "0u".into()),
        Fault::BoundRange => ("H2SHIM_BOUND_RANGE", "0u".into()),
        Fault::GeneralProtection => ("H2SHIM_GENERAL_PROTECTION", "0u".into()),
        Fault::SimdException => ("H2SHIM_SIMD_EXCEPTION", "0u".into()),
        // #MF reports the status word as it is when raised.
        Fault::FpError => ("H2SHIM_FP_ERROR", "(uint32_t)cpu->x87.status".into()),
    };
    let trap = matches!(f, Fault::Breakpoint | Fault::Interrupt(_) | Fault::Overflow);
    let saved = if trap { insn.next_pc() } else { insn.pc };
    format!("H2_RAISE({:#x}u, {saved:#x}u, {code}, {arg});", insn.pc)
}

fn stop_code(r: StopReason) -> &'static str {
    match r {
        StopReason::Halt => "H2SHIM_HALT",
        StopReason::UnknownTarget => "H2SHIM_UNKNOWN_TARGET",
        StopReason::Unsupported => "H2SHIM_UNKNOWN_TARGET",
        StopReason::DescentError => "H2SHIM_DESCENT_ERROR",
        StopReason::Unmodelled => "H2SHIM_UNMODELLED",
    }
}

/// C for `dst = e`: the right-hand side, in `dst`'s storage type. Shared
/// with the sim tier ([`crate::sim`]), which lowers integer IR the same way.
pub(crate) fn expr(dst: Temp, e: &Expr) -> String {
    let w = dst.width;
    match e {
        Expr::Unary { op, a } => {
            let aw = a.width();
            let x = val(a);
            match op {
                UnOp::Not => wrap(w, format!("~({})({x})", uty(aw))),
                UnOp::Neg => wrap(w, format!("({u})0 - ({u})({x})", u = uty(aw))),
                UnOp::Parity => format!("h2_parity((uint8_t){x})"),
                UnOp::Ctz => format!("h2_ctz{}({x})", n(aw)),
                UnOp::Clz => format!("h2_clz{}({x})", n(aw)),
                UnOp::Bswap => format!("h2_bswap{}({x})", n(aw)),
            }
        }
        Expr::Binary { op, a, b } => {
            let aw = a.width();
            let (x, y) = (val(a), val(b));
            let u = uty(aw);
            // At a native width the operands already have the
            // arithmetic type: no casts needed, no promotion possible.
            let native = u == ty(aw) && w == aw;
            let infix = |o: &str| {
                if native { format!("{x} {o} {y}") } else { wrap(w, format!("({u})({x}) {o} ({u})({y})")) }
            };
            let call = |f: &str| format!("h2_{f}{}({x}, {y})", n(aw));
            match op {
                BinOp::Add => infix("+"),
                BinOp::Sub => infix("-"),
                BinOp::Mul => infix("*"),
                BinOp::And => infix("&"),
                BinOp::Or => infix("|"),
                BinOp::Xor => infix("^"),
                BinOp::Shl => call("shl"),
                BinOp::Shr => call("shr"),
                BinOp::Sar => call("sar"),
                BinOp::Rol => call("rol"),
                BinOp::Ror => call("ror"),
                BinOp::Udiv => call("udiv"),
                BinOp::Urem => call("urem"),
                BinOp::Sdiv => call("sdiv"),
                BinOp::Srem => call("srem"),
            }
        }
        Expr::Compare { op, a, b } => {
            let aw = a.width();
            let u = uty(aw);
            let (x, y) = (format!("({u})({})", val(a)), format!("({u})({})", val(b)));
            let sign = ulit(aw, 1u128 << (aw.bits() - 1));
            let c = match op {
                CmpOp::Eq => format!("{x} == {y}"),
                CmpOp::Ne => format!("{x} != {y}"),
                CmpOp::Ult => format!("{x} < {y}"),
                CmpOp::Ule => format!("{x} <= {y}"),
                // Signed order is unsigned order with the sign bit flipped.
                CmpOp::Slt => format!("({x} ^ {sign}) < ({y} ^ {sign})"),
                CmpOp::Sle => format!("({x} ^ {sign}) <= ({y} ^ {sign})"),
            };
            format!("(uint8_t)({c})")
        }
        Expr::Cast { op, a } => {
            let x = val(a);
            let u = uty(w);
            match op {
                CastOp::Zext | CastOp::Trunc => wrap(w, format!("({u})({x})")),
                CastOp::Sext => {
                    // (x ^ s) - s sign-extends an unsigned pattern whose
                    // sign bit is s, with no signed conversion.
                    let s = ulit(w, 1u128 << (a.width().bits() - 1));
                    wrap(w, format!("((({u})({x})) ^ {s}) - {s}"))
                }
            }
        }
        Expr::Select { cond, a, b } => format!("({} ? {} : {})", val(cond), val(a), val(b)),
    }
}

impl Emitter<'_> {
    fn line(&mut self, depth: usize, s: impl AsRef<str>) {
        // No indentation: it was an eighth of the retail image's C
        // (docs/recompiler/emit/notes/2026-12-06-c-size.md).
        let _ = depth;
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    /// One handler: the whole of `f` as `name`, or with `cut_ins` the
    /// blocks of the current part, entered also at each cut-in block with
    /// `start` = block | [`PART_CUT`].
    fn handler(&mut self, f: &IrFunction, name: &str, prefix: &str, cut_ins: Option<&BTreeSet<u32>>) {
        let split = !self.part_of.is_empty();
        self.span = None;
        let blocks: Vec<&ir::IrBlock> = f.blocks.values().filter(|b| self.in_part(b.start)).collect();
        // With accounting a REP loop polls too, so it needs the poll's locals.
        let headers = &self.shape.loops.headers;
        self.polled = blocks.iter().any(|b| headers.contains(&b.start))
            || (self.shape.accounting && repeats(blocks.iter().flat_map(|b| &b.insns)));
        self.line(0, format!("{prefix}TransferAbi {name}(CpuAbi *cpu, ExecCtxOpaque *ctx, uint32_t start) {{"));
        self.line(1, format!("H2_FLAT_OWNER({:#x}u);", f.entry));
        self.line(1, format!("H2_LOCALS_HOMED({:#x}u);", self.home));
        if let Some(l) = &self.lazy {
            let slots: Vec<String> = (0..l.slots).map(|i| format!("lz{i} = 0")).collect();
            self.line(1, format!("uint32_t lzk = 0, lzm = 0; uint64_t {};", slots.join(", ")));
        }
        let x87 = self.x87;
        if x87 {
            self.line(1, "H2X87_LOCALS();");
        }
        if self.polled {
            self.line(1, "H2_PREEMPT_LOCALS();");
        }
        self.line(1, "int h2fp_ __attribute__((unused));");
        self.line(1, "switch (start) {");
        for s in self.shape.selectors {
            if split && !self.in_part(*s) {
                continue;
            }
            // Entered from the runner, which is a safe point: skip the poll.
            let label = if headers.contains(s) { "P" } else { "L" };
            // The block clock charges entering the function (crate::clock).
            let entry = if self.shape.block_clock && *s == f.entry { crate::clock::entry_cost(f, headers) } else { 0 };
            let clock = if entry > 0 { format!("H2_CLOCK({entry}u); ") } else { String::new() };
            self.line(1, format!("case {s:#010x}u: {clock}goto {label}_{s:08x};"));
        }
        // From another part: the block's own label, a header's poll first.
        for c in cut_ins.into_iter().flatten() {
            self.line(1, format!("case {:#010x}u: goto L_{c:08x};", c | PART_CUT));
        }
        self.line(1, "default: break;");
        self.line(1, "}");
        self.line(1, "{ H2_GATE_DROP(); uint32_t e_ = h2shim_v1_event(ctx, start, start, H2SHIM_BAD_ENTRY, start); H2_STOP_EVENT(start, e_); }");
        for b in blocks {
            self.fp_ready = false;
            self.blocks_at.push((b.start, self.out.len()));
            self.line(0, format!("L_{:08x}:;", b.start));
            if let Some(l) = &self.lazy {
                self.pend = l.entry[&b.start];
            }
            if headers.contains(&b.start) {
                // Every way round the loop passes here. clang rotates the
                // poll onto the back-edge: one load and a branch per trip.
                self.line(1, format!("H2_LOOP_POLL({:#x}u);", b.start));
                self.line(0, format!("P_{:08x}:;", b.start));
                if self.shape.block_clock {
                    // One charge per trip that runs the header, resumed or not.
                    self.line(1, format!("H2_CLOCK({}u);", crate::clock::header_cost(f, b.start)));
                }
            }
            for (i, insn) in b.insns.iter().enumerate() {
                let last = i + 1 == b.insns.len();
                // A selector inside a block (a REP restart point): every
                // local is live from H2_LOCALS, so entering here is sound.
                if i > 0 && self.shape.selectors.contains(&insn.pc) {
                    self.fp_ready = false;
                    self.line(0, format!("L_{:08x}:;", insn.pc));
                }
                if self.span.is_none()
                    && let Some(span) = span::group(&b.insns[i..], self.shape.selectors) {
                        let base = span.reg.map_or_else(|| "0u".into(), |r| {
                            let name = reg_name(r);
                            if self.home & (1 << r.index()) != 0 { name.to_string() } else { format!("cpu->{name}") }
                        });
                        self.line(1, format!("{}(sp_{:08x}, (uint32_t)({base} + {:#x}u), {}u, {}u);",
                            span.prefix, insn.pc, span.start, span.len, span.rights));
                        self.span = Some((insn.pc, span));
                    }
                self.insn(insn, last);
                if self.span.as_ref().is_some_and(|(_, s)| s.offsets.is_empty()) {
                    self.span = None;
                }
            }
        }
        if x87 {
            self.line(1, "H2X87_FAIL();");
        }
        if self.lazy.is_some() {
            // The epilogue, with everything still pending settled first.
            self.line(0, "h2_exit:;");
            let call = self.settle_call("lzm");
            self.line(1, format!("if (lzm) {{ fl = {call}; fd |= lzm; }}"));
            if x87 {
                self.line(1, "H2X87_SPILL();");
            }
            self.line(1, "H2_EPILOGUE_BODY();");
        } else if x87 {
            self.line(1, "H2X87_EPILOGUE();");
        } else {
            self.line(1, "H2_EPILOGUE();");
        }
        self.line(0, "}");
    }

    /// `h2lz_<entry>(kind, mask, slots..., fl)`: EFLAGS with the flags in
    /// `mask` of formula `kind` computed from the slots.
    fn settle_fn(&mut self, entry: u32) {
        let l = self.lazy.as_ref().unwrap();
        let formulas = l.formulas.clone();
        let slots: Vec<String> = (0..l.slots).map(|i| format!("uint64_t a{i}")).collect();
        self.line(0, format!("static uint32_t h2lz_{entry:08x}(uint32_t k, uint32_t m, {}, uint32_t fl) {{", slots.join(", ")));
        self.line(1, "switch (k) {");
        for (k, fm) in formulas.iter().enumerate() {
            let args: String = (0..fm.params.len()).map(|i| format!("a{i}, ")).collect();
            let name = self.formulas[k].0.clone();
            self.line(1, format!("case {k}u: return {name}({args}m, fl);"));
        }
        self.line(1, "default: break;");
        self.line(1, "}");
        self.line(1, "return fl;");
        self.line(0, "}");
    }

    fn settle_call(&self, mask: &str) -> String {
        let l = self.lazy.as_ref().unwrap();
        let slots: Vec<String> = (0..l.slots).map(|i| format!("lz{i}")).collect();
        format!("h2lz_{}(lzk, {mask}, {}, fl)", self.entry_of_settle, slots.join(", "))
    }

    /// Settle the flags in `mask` that may be pending, before they are read
    /// or the slots change: in place when the formula is known, else
    /// through the handler's switch.
    fn settle(&mut self, mask: u32, d: usize) {
        let m = mask & self.pend.mask;
        if m == 0 {
            return;
        }
        let set = match self.pend.known() {
            Some(kinds) => {
                let arms: Vec<String> = kinds
                    .iter()
                    .map(|&k| format!("fl = {}; ", self.formula_call(k, "m_", "fl")))
                    .collect();
                by_kind(&kinds, &arms)
            }
            None => format!("fl = {}; ", self.settle_call("m_")),
        };
        self.line(d, format!("{{ uint32_t m_ = lzm & {m:#x}u; if (m_) {{ {set}fd |= m_; lzm &= ~m_; }} }}"));
        self.pend = self.pend.without(m);
    }

    /// A call of formula `k`'s function on the slots.
    fn formula_call(&self, k: u32, mask: &str, fl: &str) -> String {
        let n = self.lazy.as_ref().unwrap().formulas[k as usize].params.len();
        formula_call(&self.formulas[k as usize].0, n, mask, fl)
    }

    fn insn(&mut self, insn: &IrInsn, last: bool) {
        let pc = insn.pc;
        writeln!(self.out, "/* {pc:#010x} */ {{").unwrap();
        match &insn.atomic {
            Some(a) => {
                // The runtime reads the spilled flags.
                self.settle(lazy::ALL, 2);
                self.atomic(insn, a);
                self.fp_ready = false;
                self.pend = Pend::default();
            }
            None => self.stmts(&insn.stmts, insn, 2, self.top.get(&pc).copied()),
        }
        self.control(insn, last);
        self.line(1, "}");
    }

    /// With accounting, charge the handler's count before something that
    /// spends `extra` accesses of its own or observes the slice. Unrelated
    /// to [`Self::settle`], which materialises lazy flags.
    fn acc_settle(&mut self, d: usize, extra: u32) {
        if self.shape.accounting {
            let m = if self.polled { "H2_ACC_SETTLE_POLLED" } else { "H2_ACC_SETTLE" };
            self.line(d, format!("{m}({extra}u);"));
        }
    }

    /// An atomic instruction (validated shape: pure prefix, one load, one
    /// store): the prefix, then the runtime's operation-wide accessor in
    /// place of the load..store statements.
    fn atomic(&mut self, insn: &IrInsn, a: &Atomic) {
        let pc = insn.pc;
        let li = insn.stmts.iter().position(|s| matches!(s, Stmt::Load { .. })).expect("validated atomic shape");
        let Stmt::Load { dst, addr } = &insn.stmts[li] else { unreachable!() };
        self.stmts(&insn.stmts[..li], insn, 2, None);
        let addr = self.addr(addr);
        let n = dst.width.bytes();
        let operand = a.operand.map_or("0u".to_string(), |v| format!("(uint32_t){}", val(&v)));
        let call = match a.op {
            AtomicOp::Xchg => format!("h2abi_v1_xchg(cpu, ctx, {pc:#x}u, {addr}, {n}u, {operand}, &o_)"),
            AtomicOp::Cmpxchg => format!("h2abi_v1_cmpxchg(cpu, ctx, {pc:#x}u, {addr}, {n}u, {operand}, &o_)"),
            op => format!(
                "h2abi_v1_atomic_rmw(cpu, ctx, {pc:#x}u, {addr}, {n}u, {}u, {operand}, &o_)",
                op.rmw_tag().expect("read-modify-write op")
            ),
        };
        // The atomic spends its own access: settle the count before it.
        self.acc_settle(2, 1);
        self.line(2, format!("H2_ATOMIC({pc:#x}u, {call});"));
        if let Some((g, s)) = a.old {
            self.line(2, write_reg(g, s, "o_"));
        }
    }

    /// What every exit from inside a `Repeat` body does first.
    fn restore(&self) -> &'static str {
        if self.in_repeat { "fl = rfl_; fd = rfd_; " } else { "" }
    }

    fn addr(&self, a: &Addr) -> String {
        match a.seg {
            Segment::Flat => val(&a.offset),
            Segment::Fs => format!("(uint32_t)(cpu->fs_base + {})", val(&a.offset)),
        }
    }

    fn expr(&self, dst: Temp, e: &Expr) -> String {
        expr(dst, e)
    }

    fn stmts(&mut self, list: &[Stmt], insn: &IrInsn, d: usize, mut top: Option<u8>) {
        let pc = insn.pc;
        for s in list {
            let at = top;
            if top.is_some() {
                top = crate::x87::top::after(top, s);
            }
            // Only straight-line, register-only IR can keep the host sample.
            // In particular even a successful guest load could have called
            // a host MMIO handler, and a conditional body may never execute.
            use ir::SseOp::*;
            let native_fp = match s {
                Stmt::Intrinsic { op: Intrinsic::Sse(op @ (AddSs | AddPs | SubSs | SubPs | MulSs |
                    MulPs | DivSs | DivPs | SqrtSs | SqrtPs)), .. } if d == 2 => Some(*op),
                _ => None,
            };
            if native_fp.is_none() && !matches!(s, Stmt::Assign { .. } | Stmt::ReadReg { .. }
                | Stmt::WriteReg { .. } | Stmt::ReadXmm { .. } | Stmt::WriteXmm { .. }
                | Stmt::ReadFlag { .. } | Stmt::WriteFlag { .. } | Stmt::LazyFlags(_))
            {
                self.fp_ready = false;
            }
            // A flag read from known formulas is computed in place.
            let inline = matches!(s, Stmt::ReadFlag { .. }) && self.pend.can_inline();
            self.settle(if inline { 0 } else { lazy::reads(s) }, d);
            // An eager write takes a pending flag back from the formula.
            let taken = self.pend.mask
                & match s {
                    Stmt::WriteFlag { flag, .. } => 1 << flag.eflags_bit(),
                    Stmt::WriteEflags { mask, .. } => *mask,
                    _ => 0,
                };
            if taken != 0 {
                self.line(d, format!("lzm &= ~{taken:#x}u;"));
                self.pend = self.pend.without(taken);
            }
            match s {
                Stmt::Assign { dst, expr } => {
                    let rhs = self.expr(*dst, expr);
                    writeln!(self.out, "{} t{} = {rhs};", ty(dst.width), dst.id).unwrap();
                }
                Stmt::ReadReg { dst, reg, slice } => {
                    // A register the handler never writes is current in
                    // CpuAbi (`homes`).
                    let base = if self.home & 1 << reg.index() != 0 { "" } else { "cpu->" };
                    let (cast, tail) = match slice {
                        Slice::Full => ("", ""),
                        Slice::Low16 => ("(uint16_t)", ""),
                        Slice::Low8 => ("(uint8_t)", ""),
                        Slice::High8 => ("(uint8_t)(", " >> 8)"),
                    };
                    writeln!(self.out, "{} t{} = {cast}{base}{}{tail};", ty(dst.width), dst.id, reg_name(*reg)).unwrap();
                }
                Stmt::WriteReg { reg, slice, value } => {
                    let r = reg_name(*reg);
                    let v = val(value);
                    let s = match slice {
                        Slice::Full => format!("{r} = {v};"),
                        Slice::Low16 => format!("{r} = ({r} & 0xffff0000u) | (uint32_t){v};"),
                        Slice::Low8 => format!("{r} = ({r} & 0xffffff00u) | (uint32_t){v};"),
                        Slice::High8 => format!("{r} = ({r} & 0xffff00ffu) | ((uint32_t){v} << 8);"),
                    };
                    self.line(d, s);
                }
                Stmt::ReadFlag { dst, flag } => {
                    let b = flag.eflags_bit();
                    match self.pend.known() {
                        Some(kinds) if self.pend.mask & (1 << b) != 0 => {
                            // Pending (on some paths, at least): the
                            // formula's value, else the stored bit.
                            let id = dst.id;
                            let kinds: Vec<u32> = kinds
                                .into_iter()
                                .filter(|&k| self.lazy.as_ref().unwrap().formulas[k as usize].mask() & (1 << b) != 0)
                                .collect();
                            let arms: Vec<String> = kinds
                                .iter()
                                .map(|&k| {
                                    let call = self.formula_call(k, &format!("{:#x}u", 1u32 << b), "0u");
                                    format!("t{id} = (uint8_t)(({call} >> {b}) & 1u); ")
                                })
                                .collect();
                            self.line(
                                d,
                                format!(
                                    "uint8_t t{id} = H2_FLAG({b}); if (lzm & {:#x}u) {{ {}}}",
                                    1u32 << b,
                                    by_kind(&kinds, &arms)
                                ),
                            );
                        }
                        _ => self.line(d, format!("uint8_t t{} = H2_FLAG({b});", dst.id)),
                    }
                }
                Stmt::WriteFlag { flag, value } => match value {
                    FlagValue::Defined(v) => self.line(d, format!("H2_SETF({}, {});", flag.eflags_bit(), val(v))),
                    FlagValue::Undefined => self.line(d, format!("H2_UNDEFF({});", flag.eflags_bit())),
                },
                Stmt::ReadEflags { dst } => self.line(d, format!("uint32_t t{} = fl | 2u;", dst.id)),
                Stmt::WriteEflags { value, mask } => {
                    self.line(d, format!("fl = (fl & ~{mask:#x}u) | ({} & {mask:#x}u) | 2u; fd |= {mask:#x}u;", val(value)))
                }
                Stmt::ReadXmm { dst, reg } => self.line(d, format!("h2u128 t{} = H2_READ_XMM({reg});", dst.id)),
                Stmt::WriteXmm { reg, value } => self.line(d, format!("H2_WRITE_XMM({reg}, {});", val(value))),
                Stmt::ReadMmx { dst, reg } => self.line(d, format!("uint64_t t{} = h2_rmm(cpu, {reg});", dst.id)),
                Stmt::WriteMmx { reg, value } => self.line(d, format!("h2_wmm(cpu, {reg}, {});", val(value))),
                Stmt::Load { dst, addr } => {
                    let a = self.addr(addr);
                    let w = dst.width;
                    let args = format!("{}, {}, t{}, {pc:#x}u, {a}", ty(w), w.bytes(), dst.id);
                    if let Some((start, group)) = &mut self.span {
                        let off = group.offsets.pop_front().expect("group covers this load");
                        let call = format!("{}_LD(sp_{start:08x}, {off}u, {args});", group.prefix);
                        self.line(d, call);
                    } else {
                        let m = if self.in_repeat { "H2_LDR" } else { "H2_LD" };
                        self.line(d, format!("{m}({args});"));
                    }
                }
                Stmt::Store { addr, value } => {
                    let a = self.addr(addr);
                    let w = value.width();
                    let args = format!("{}, {}, {pc:#x}u, {a}, {}", ty(w), w.bytes(), val(value));
                    if let Some((start, group)) = &mut self.span {
                        let off = group.offsets.pop_front().expect("group covers this store");
                        let call = format!("{}_ST(sp_{start:08x}, {off}u, {args});", group.prefix);
                        self.line(d, call);
                    } else {
                        let m = if self.in_repeat { "H2_STR" } else { "H2_ST" };
                        self.line(d, format!("{m}({args});"));
                    }
                }
                Stmt::FaultIf { cond, fault } => {
                    self.line(d, format!("if ({}) {{ {}{} }}", val(cond), self.restore(), raise(*fault, insn)));
                }
                Stmt::StopIf { cond, reason } => {
                    self.line(
                        d,
                        format!("if ({}) {{ {}H2_HALT({pc:#x}u, {}, 0u); }}", val(cond), self.restore(), stop_code(*reason)),
                    );
                }
                Stmt::If { cond, then, otherwise } => {
                    self.line(d, format!("if ({}) {{", val(cond)));
                    let before = self.pend;
                    self.stmts(then, insn, d + 1, None);
                    let then_pend = std::mem::replace(&mut self.pend, before);
                    if !otherwise.is_empty() {
                        self.line(d, "} else {");
                        self.stmts(otherwise, insn, d + 1, None);
                    }
                    self.pend = self.pend.join(then_pend);
                    self.line(d, "}");
                }
                Stmt::Intrinsic { op: Intrinsic::ReadTsc, dsts, .. } => {
                    // The counter is the runtime's; it cannot fail. Guest
                    // time may follow the accesses spent: settle first.
                    self.acc_settle(d, 0);
                    self.line(d, "H2_GATE_DROP();");
                    self.line(d, format!("uint64_t t{} = h2shim_v1_rdtsc(ctx, {pc:#x}u);", dsts[0].id));
                }
                // In an x87 handler the wait shares the fail block: #MF
                // there is the same event 14 with the status word.
                Stmt::Intrinsic { op: Intrinsic::X87Wait, .. } if self.x87 && !self.in_repeat => {
                    self.line(d, format!("H2X87_WAIT({pc:#x}u);"));
                }
                Stmt::Intrinsic { op: Intrinsic::X87(op), args, dsts } => {
                    for l in crate::x87::stmt(*op, args, dsts, pc, at, self.shape.fp.x87) {
                        self.line(d, l);
                    }
                }
                Stmt::Intrinsic { op, args, dsts } => {
                    // Results are locals of the instruction; the helper
                    // writes them through pointers and works on FP state in
                    // CpuAbi directly (never cached in locals).
                    for t in dsts {
                        self.line(d, format!("{} t{} = 0;", ty(t.width), t.id));
                    }
                    // With MXCSR's flags unread (FpForms::sse) the native
                    // arithmetic takes the form that leaves PE alone; a
                    // nested one samples the host mode itself (-1).
                    use ir::SseOp::*;
                    let unread = match op {
                        Intrinsic::Sse(o @ (AddSs | AddPs | SubSs | SubPs | MulSs | MulPs | DivSs | DivPs
                            | SqrtSs | SqrtPs)) if self.shape.fp.sse => Some(*o),
                        _ => None,
                    };
                    let mut call = if let Some(sse) = native_fp {
                        if !self.fp_ready {
                            self.line(d, "h2fp_ = H2_FP_SAMPLE();");
                            self.fp_ready = true;
                        }
                        let run = if unread.is_some() { "H2_SSE_RUN_NF" } else { "H2_SSE_RUN" };
                        format!("{run}(h2fp_, {}, cpu", sse.name())
                    } else if let Some(sse) = unread {
                        format!("H2_SSE_RUN_NF(-1, {}, cpu", sse.name())
                    } else {
                        format!("h2i_{}(cpu", op.name())
                    };
                    for a in args {
                        call.push_str(&format!(", {}", val(a)));
                    }
                    for t in dsts {
                        call.push_str(&format!(", &t{}", t.id));
                    }
                    // In an x87 handler the pointer locals reach CpuAbi before
                    // the event (an #MF from emms reports the raiser).
                    let spill = if self.x87 { "H2X87_SPILL(); " } else { "" };
                    self.line(
                        d,
                        format!("{{ uint32_t s_ = {call}); if (s_) {{ {}{spill}H2_RAISE({pc:#x}u, {pc:#x}u, s_, H2_INTRINSIC_ARG(s_)); }} }}", self.restore()),
                    );
                }
                Stmt::Repeat { kind, body } => {
                    // One architectural iteration per loop trip, fully
                    // committed, matching the IR's Repeat contract; EFLAGS
                    // as the instruction began, for exits from the body.
                    self.line(d, "uint32_t rfl_ = fl, rfd_ = fd; (void)rfl_; (void)rfd_;");
                    self.line(d, "for (;;) {");
                    self.line(d + 1, "if (!ecx) break;");
                    // A long REP gives the RAM gate up every few trips.
                    self.line(d + 1, "h2_gate_tick(h2_mem_, &h2g_);");
                    if *kind == RepKind::Rep && let Some(width) = rep_movs_width(body) {
                        // The block clock does not count the copy's accesses.
                        let counted = self.shape.accounting && !self.shape.block_clock;
                        let limit = if counted { "(h2left > h2acc ? h2left - h2acc : 0u)" } else { "UINT64_MAX" };
                        // The bulk copy takes the gate itself.
                        self.line(d + 1, "H2_GATE_DROP();");
                        self.line(d + 1, format!("uint32_t n_ = h2_fast_movs(h2_mem_, esi, edi, ecx, {width}u, H2_FLAG(10), {limit});"));
                        self.line(d + 1, "if (n_) {");
                        self.line(d + 2, "H2_FLAT_NOTE(H2FC_TOTAL, 2ull * n_); H2_FLAT_NOTE(H2FC_BULK, 2ull * n_);");
                        self.line(d + 2, format!("uint32_t delta_ = n_ * {width}u; if (H2_FLAG(10)) delta_ = 0u - delta_; esi += delta_; edi += delta_; ecx -= n_;"));
                        if self.shape.accounting {
                            if counted {
                                self.line(d + 2, "h2acc += (uint64_t)n_ * 2u;");
                            }
                            self.line(d + 2, format!("if (ecx) H2_REP_POLL({pc:#x}u);"));
                        }
                        self.line(d + 2, "continue;");
                        self.line(d + 1, "}");
                    }
                    self.line(d + 1, "{");
                    self.in_repeat = true;
                    self.stmts(body, insn, d + 2, None);
                    self.in_repeat = false;
                    self.line(d + 1, "}");
                    self.line(d + 1, "ecx -= 1u;");
                    let zf = Flag::Zf.eflags_bit();
                    match kind {
                        RepKind::Rep => {}
                        RepKind::RepE => self.line(d + 1, format!("if (!H2_FLAG({zf})) break;")),
                        RepKind::RepNe => self.line(d + 1, format!("if (H2_FLAG({zf})) break;")),
                    }
                    if self.shape.accounting {
                        // A bounded poll interval: one iteration.
                        self.line(d + 1, format!("if (ecx) H2_REP_POLL({pc:#x}u);"));
                    }
                    self.line(d, "}");
                }
                Stmt::LazyFlags(l) => {
                    let m = l.formula.mask();
                    // The slots are about to change: settle what this does
                    // not rewrite.
                    self.settle(!m, d);
                    let k = self.lazy.as_ref().unwrap().kind(&l.formula);
                    let pending = Pend::of(m, k);
                    let mut line = String::new();
                    for (i, a) in l.args.iter().enumerate() {
                        line.push_str(&format!("lz{i} = (uint64_t){}; ", val(a)));
                    }
                    line.push_str(&format!("lzk = {k}u; lzm = {m:#x}u;"));
                    self.line(d, line);
                    self.pend = pending;
                }
                Stmt::Unsupported { mnemonic, detail } => {
                    self.line(
                        d,
                        format!(
                            "{{ {}H2_GATE_DROP(); uint32_t e_ = h2shim_v1_unsupported(ctx, {pc:#x}u, {}, {}); H2_STOP_EVENT({pc:#x}u, e_); }}",
                            self.restore(),
                            c_string(mnemonic),
                            c_string(detail)
                        ),
                    );
                }
            }
        }
    }

    /// The homed locals a direct call or tail jump at `pc` must spill.
    fn dirty_at(&self, pc: u32) -> u32 {
        self.dirty.get(&pc).copied().unwrap_or(self.home)
    }

    /// `t`'s entry index if it is a function entry of the module, so its
    /// handler may be invoked directly; records it for a prototype.
    fn direct_target(&mut self, t: u32) -> Option<String> {
        self.shape.functions.filter(|f| f.contains_key(&t))?;
        self.direct.insert(t);
        Some(entry_index_symbol(t))
    }

    /// `goto` a local block, or leave through an entry-routed jump so the
    /// target's dispatch (and any override) applies. A block of another
    /// part is reached through the router ([`Split`]).
    fn go(&self, d: Dest) -> String {
        if d.tail {
            format!("H2_XFER(H2_JUMP, H2_ENTRY, {:#x}u, 0);", d.pc)
        } else if let Some(&k) = self.part_of.get(&d.pc)
            && k != self.current
        {
            format!("H2_PART_GOTO({k}u, {:#x}u);", d.pc)
        } else {
            format!("goto L_{:08x};", d.pc)
        }
    }

    fn target(t: &Target) -> String {
        match t {
            Target::Direct(a) => format!("{a:#x}u"),
            Target::Dynamic(v) => val(v),
        }
    }

    fn control(&mut self, insn: &IrInsn, last: bool) {
        let pc = insn.pc;
        let d = 2;
        // The entry index of a static call's or tail jump's target, when it
        // may be invoked directly.
        let direct = match &insn.control {
            Control::Jump { target: Target::Direct(t), tail: true, .. } => self.direct_target(*t),
            Control::Call { target: Target::Direct(t), continuation, .. }
                if self.shape.selectors.contains(continuation) =>
            {
                self.direct_target(*t)
            }
            _ => None,
        };
        match &insn.control {
            Control::Next => {
                if last {
                    self.line(d, self.go(Dest::local(insn.next_pc())));
                }
            }
            Control::Jump { target: Target::Direct(t), tail: true, .. } if direct.is_some() => {
                let index = direct.unwrap_or_default();
                self.settle(lazy::ALL, d);
                let spill = if self.x87 { "H2X87_SPILL()" } else { "(void)0" };
                let dirty = self.dirty_at(pc);
                self.line(d, format!("H2_DJUMP({}, {index}, {t:#x}u, {spill}, {dirty:#x}u);", symbol(*t)));
            }
            Control::Jump { target: Target::Direct(t), tail, .. } => {
                self.line(d, self.go(Dest { pc: *t, tail: *tail }));
            }
            Control::Jump { target: Target::Dynamic(v), .. } if self.shape.functions.is_some() => {
                self.settle(lazy::ALL, d);
                let spill = if self.x87 { "H2X87_SPILL()" } else { "(void)0" };
                let dirty = self.dirty_at(pc);
                self.line(d, format!("H2_IJUMP({}, {spill}, {dirty:#x}u);", val(v)));
            }
            Control::Jump { target, .. } => {
                self.line(d, format!("H2_XFER(H2_JUMP, H2_ENTRY, {}, 0);", Self::target(target)))
            }
            Control::Branch { cond, taken, fallthrough } => {
                self.line(d, format!("if ({}) {}", val(cond), self.go(*taken)));
                self.line(d, self.go(*fallthrough));
            }
            Control::Switch { target, cases, .. } => {
                // The real guest load decides; only validated cases match.
                self.line(d, format!("switch ({}) {{", val(target)));
                let mut seen = BTreeSet::new();
                for c in cases.iter().filter(|c| seen.insert(c.pc)) {
                    self.line(d, format!("case {:#x}u: {}", c.pc, self.go(*c)));
                }
                self.line(d, format!("default: H2_HALT({pc:#x}u, H2SHIM_UNKNOWN_TARGET, {});", val(target)));
                self.line(d, "}");
            }
            Control::Call { target: Target::Direct(t), continuation, .. } if direct.is_some() && self.in_part(*continuation) => {
                let index = direct.unwrap_or_default();
                // The continuation is this handler's own selector, so a
                // return there resumes this handler with that start: going
                // on from its label is the same thing.
                self.settle(lazy::ALL, d);
                let label = if self.shape.loops.headers.contains(continuation) { "P" } else { "L" };
                let (spill, reload) =
                    if self.x87 { ("H2X87_SPILL()", "H2X87_RELOAD()") } else { ("(void)0", "(void)0") };
                let refresh = if self.polled { "H2_ACC_REFRESH()" } else { "(void)0" };
                let dirty = self.dirty_at(pc);
                self.line(
                    d,
                    format!(
                        "H2_DCALL({}, {index}, {t:#x}u, {continuation:#x}u, {label}_{continuation:08x}, {spill}, {reload}, {refresh}, {dirty:#x}u);",
                        symbol(*t)
                    ),
                );
            }
            // A static call, back to this handler, to a target that is no
            // function entry of the module (an override whose guest code
            // the lift left out, an address outside the text): H2_HCALL
            // calls the host-call thunk as H2_DCALL calls a handler, as the
            // wasm tier's `direct_enter_host` does, or leaves for the runner
            // as below.
            Control::Call { target: Target::Direct(t), continuation, .. }
                if direct.is_none()
                    && self.shape.functions.is_some()
                    && self.shape.selectors.contains(continuation)
                    && self.in_part(*continuation) =>
            {
                self.settle(lazy::ALL, d);
                let label = if self.shape.loops.headers.contains(continuation) { "P" } else { "L" };
                let (spill, reload) =
                    if self.x87 { ("H2X87_SPILL()", "H2X87_RELOAD()") } else { ("(void)0", "(void)0") };
                let refresh = if self.polled { "H2_ACC_REFRESH()" } else { "(void)0" };
                let dirty = self.dirty_at(pc);
                self.line(
                    d,
                    format!(
                        "H2_HCALL({t:#x}u, {continuation:#x}u, {label}_{continuation:08x}, {spill}, {reload}, {refresh}, {dirty:#x}u);"
                    ),
                );
            }
            // A call through a pointer or a kernel import slot, back to this
            // handler: H2_ICALL finds the target's entry index in the
            // module's pcmap and its handler in the runtime's entry table,
            // or for a target outside the module's text (a kernel import's
            // token) the host-call thunk, and calls it as H2_DCALL would,
            // or leaves for the runner as below.
            Control::Call {
                target: Target::Dynamic(v),
                continuation,
                kind: CallKind::Indirect | CallKind::Kernel { .. },
                ..
            } if self.shape.functions.is_some() && self.shape.selectors.contains(continuation) && self.in_part(*continuation) =>
            {
                self.settle(lazy::ALL, d);
                let label = if self.shape.loops.headers.contains(continuation) { "P" } else { "L" };
                let (spill, reload) =
                    if self.x87 { ("H2X87_SPILL()", "H2X87_RELOAD()") } else { ("(void)0", "(void)0") };
                let refresh = if self.polled { "H2_ACC_REFRESH()" } else { "(void)0" };
                let dirty = self.dirty_at(pc);
                self.line(
                    d,
                    format!(
                        "H2_ICALL({}, {continuation:#x}u, {label}_{continuation:08x}, {spill}, {reload}, {refresh}, {dirty:#x}u);",
                        val(v)
                    ),
                );
            }
            Control::Call { target, continuation, .. } => self.line(
                d,
                format!("H2_XFER(H2_CALL, H2_ENTRY, {}, {continuation:#x}u);", Self::target(target)),
            ),
            Control::Return { target, .. } => {
                self.line(d, format!("H2_XFER(H2_RETURN, H2_RETURN_TARGET, {}, 0);", val(target)))
            }
            Control::Fault(f) => self.line(d, raise(*f, insn)),
            // The Unsupported statement has already stopped.
            Control::Stop(StopReason::Unsupported) => {}
            Control::Stop(r) => self.line(d, format!("H2_HALT({pc:#x}u, {}, 0u);", stop_code(*r))),
        }
    }
}
