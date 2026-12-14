//! C11 backend: semantic IR (`crates/recompiler/ir`) to disposable C against the
//! runtime's versioned ABI (`crates/runtime/runtime/include/h2abi.h`).
//!
//! Pipeline (LIFTER.md §1, §2, §7):
//!
//! 1. [`plan`] decides each owner's shape: which blocks its handler holds,
//!    which start selectors it accepts, and which continuation PCs and
//!    interior entries it registers.
//! 2. [`c::function`] writes one handler per owner.
//! 3. [`write_module`] groups handlers into 4 KiB entry-VA shards
//!    (`entry >> 14`), isolates oversized owners in their own file, adds a
//!    registration object, and rewrites only files whose content changed.
//! 4. [`compile`] builds the shards with clang into per-architecture static
//!    libraries (and, for tests, a host dylib), caching objects by content
//!    hash.
//!
//! # Code shared between owners
//!
//! The CFG never absorbs another function's entry: any branch, jump,
//! fall-through or switch case that lands on one is a tail transfer in the
//! IR ([`ir::Dest::tail`]), emitted as an entry-routed `JUMP`, so it goes
//! through dispatch and an override of the inner function is honoured even
//! when the outer one runs into it. On the retail image that covers the
//! 125 nested entries discovery's reachability CFGs used to contain.
//!
//! Code shared without an entry (two functions jumping into a common
//! tail) is still duplicated: each owner's handler holds its own copy, used
//! only by its own internal control flow. Every address the runtime can
//! enter from outside, call continuations and interior entries, is
//! registered once, against its canonical owner ([`ir::canonical_owner`]:
//! the containing function with the greatest entry at or below the
//! address, else the lowest), and only that owner accepts it as a start
//! selector. All copies are the same lowering of the same instructions, so
//! which copy runs is unobservable. A call continuation that is itself
//! another function's entry (A calls, B starts right after the call) is
//! not a block of A at all; it is registered as a resume of B's handler,
//! so the return resumes B's code directly rather than going through entry
//! dispatch, where an override of B would run in place of A's
//! continuation.
//!
//! What the runtime must provide for generated modules (imports, the
//! atomic contract, a registration adapter) is in `RUNTIME-CONTRACT.md`.

pub mod backedge;
pub mod budget;
pub mod c;
pub mod clock;
pub mod compile;
#[cfg(test)]
mod fp_unread_tests;
// Loading generated dylibs is a host service: none on wasm32.
#[cfg(all(feature = "host", not(target_arch = "wasm32")))]
pub mod host;
mod lazy;
pub mod output;
pub mod par;
pub mod pruned;
pub mod sim;
pub mod usage;
mod x87;

/// The IR passes [`plan`] runs, re-exported for callers choosing them.
pub use opt;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use ir::{Control, IrFunction, Target};

/// The support header, copied next to the generated files.
pub const PRELUDE: &str = include_str!("../c/h2gen.h");
pub const FAST_MEMORY_HEADER: &str = include_str!("../c/h2fastmem.h");
/// Guarded native SSE arithmetic; enabled unless `H2_SSE_NATIVE=0`.
pub const SSE_NATIVE_HEADER: &str = include_str!("../c/h2sse_native.h");
/// The SSE reference semantics in C (`h2s_*`), included by [`PRELUDE`].
pub const SIMD_HEADER: &str = include_str!("../../simd/c/h2simd.h");
/// The x87 helper declarations (`h2x87_v1_*`), included by [`PRELUDE`].
/// The x87 helper declarations (`h2x87_v1_*`), from `crates/recompiler/x87`.
pub const X87_HEADER: &str = include_str!("../../x87/include/h2x87.h");
/// Guarded native x87 operations; enabled unless `H2_X87_NATIVE=0`.
pub const X87_NATIVE_HEADER: &str = include_str!("../c/h2x87_native.h");

/// Entry-VA bucket size for shards (LIFTER.md §1): 4 KiB buckets. The
/// bucket is a pure function of the entry address, so editing, adding or
/// removing a function never moves another into a different shard, and a
/// change rebuilds one ~0.5 MB shard (about 1.5 s of clang) instead of a
/// ~2 MB one (6 s). A compile has no per-file cost worth avoiding: the
/// support headers parse in 40 ms, so a precompiled header buys nothing.
pub const SHARD_SHIFT: u32 = 12;
/// An owner whose C is larger than this gets a file of its own, so one
/// huge function doesn't serialise a whole shard's compile.
pub const OVERSIZED: usize = 1 << 20;

/// How an owner registers an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    Function = 0,
    /// An address-taken label inside the owner, entered with its own
    /// selector.
    Interior = 1,
}

/// One generated handler and everything it registers.
pub struct Owner {
    pub func: IrFunction,
    /// Accepted start selectors.
    pub selectors: BTreeSet<u32>,
    /// Addresses registered as generated entries that resolve to this
    /// handler (with selector = address).
    pub entries: Vec<(u32, EntryKind)>,
    /// Continuation PCs registered as resumes of this handler.
    pub resumes: Vec<u32>,
    /// Direct exits to other functions' entries that are not `jmp`s
    /// (branch sides, fall-throughs, switch cases): code the CFG keeps out
    /// of this handler so it runs, once, in the target's.
    pub entry_exits: usize,
    /// Loop back-edges, each a preemption safe point, and their headers,
    /// which are registered as resumes ([`backedge`]).
    pub loops: backedge::Loops,
    /// What the IR passes did to `func` ([`opt::optimize`]).
    pub opt: opt::Report,
}

/// Branch sides, switch cases and fall-throughs of a block's last
/// instruction that leave for another entry.
fn entry_exits(insn: &ir::IrInsn) -> usize {
    match &insn.control {
        Control::Branch { taken, fallthrough, .. } => taken.tail as usize + fallthrough.tail as usize,
        Control::Switch { cases, .. } => cases.iter().filter(|c| c.tail).count(),
        Control::Jump { target: Target::Direct(t), tail: true, .. } if *t == insn.next_pc() => 1,
        _ => 0,
    }
}

/// Decide every owner's shape and registrations, and run the IR passes
/// `H2_PASSES` selects ([`opt::Passes::DEFAULT`], every pass with
/// imprecise memory faults, when it is unset; see [`opt::Passes`]).
/// `funcs` are validated lifted functions, one per discovered entry.
///
/// # Panics
///
/// If `H2_PASSES` is set to something [`opt::Passes::parse`] rejects.
pub fn plan(funcs: Vec<IrFunction>) -> Vec<Owner> {
    plan_with(funcs, opt::Passes::from_env().unwrap_or_else(|e| panic!("{e}")))
}

/// [`plan`] with an explicit pass selection.
pub fn plan_with(funcs: Vec<IrFunction>, passes: opt::Passes) -> Vec<Owner> {
    let mut owners: Vec<Owner> = funcs
        .into_iter()
        .map(|f| {
            let entry_exits = f.blocks.values().filter_map(|b| b.insns.last()).map(entry_exits).sum();
            let selectors = BTreeSet::from([f.entry]);
            let loops = backedge::find(&f);
            let opt = opt::Report::default();
            Owner { func: f, selectors, entries: Vec::new(), resumes: Vec::new(), entry_exits, loops, opt }
        })
        .collect();
    owners.sort_by_key(|o| o.func.entry);

    // Every externally enterable address, with the owners that hold it.
    let mut interior: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut continuations: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for o in &owners {
        let f = &o.func;
        for &l in &f.interior_entries {
            interior.entry(l).or_default().push(f.entry);
        }
        for b in f.blocks.values() {
            if let Some(Control::Call { continuation, .. }) = b.insns.last().map(|i| &i.control)
                && f.blocks.contains_key(continuation)
            {
                continuations.entry(*continuation).or_default().push(f.entry);
            }
        }
    }
    let index: BTreeMap<u32, usize> = owners.iter().enumerate().map(|(i, o)| (o.func.entry, i)).collect();
    // A continuation that is another function's entry is not a block of
    // the caller (the CFG never absorbs an entry), but a return still lands
    // there: register it as a resume of the function that starts there.
    // The return then resumes that handler directly, like any return,
    // instead of being dispatched (and possibly overridden) as an entry;
    // calls and jumps to the entry keep entry dispatch.
    for o in &owners {
        for b in o.func.blocks.values() {
            if let Some(Control::Call { continuation, .. }) = b.insns.last().map(|i| &i.control)
                && !o.func.blocks.contains_key(continuation)
                && index.contains_key(continuation)
            {
                continuations.entry(*continuation).or_default().push(*continuation);
            }
        }
    }
    // A REP string instruction that faults part-way leaves EIP on itself
    // with its progress in ESI/EDI/ECX; restarting there continues it. Each
    // one is a resume of its owner so the runtime can re-enter at that PC
    // (RUNTIME-CONTRACT.md, "Restarting after a fault").
    for o in &owners {
        for b in o.func.blocks.values() {
            for i in &b.insns {
                if i.stmts.iter().any(|s| matches!(s, ir::Stmt::Repeat { .. })) {
                    let holders = continuations.entry(i.pc).or_default();
                    if !holders.contains(&o.func.entry) {
                        holders.push(o.func.entry);
                    }
                }
            }
        }
    }
    // A loop header is where a preempted loop resumes (`backedge`): a
    // resume of every owner that holds the loop, registered once against
    // the canonical one like any continuation.
    for o in &owners {
        for &h in &o.loops.headers {
            let holders = continuations.entry(h).or_default();
            if !holders.contains(&o.func.entry) {
                holders.push(o.func.entry);
            }
        }
    }
    for o in &mut owners {
        o.entries.push((o.func.entry, EntryKind::Function));
    }
    for (pc, holders) in interior {
        // A function entry is registered as itself, never as an interior.
        if index.contains_key(&pc) {
            continue;
        }
        let o = &mut owners[index[&ir::canonical_owner(pc, holders).unwrap()]];
        o.entries.push((pc, EntryKind::Interior));
        o.selectors.insert(pc);
    }
    for (pc, holders) in continuations {
        let o = &mut owners[index[&ir::canonical_owner(pc, holders).unwrap()]];
        o.resumes.push(pc);
        o.selectors.insert(pc);
    }
    // The passes need the final shape: every selector (an entry point
    // whose state comes from CpuAbi) and every polled header (an exit).
    // Each owner on its own: spread over the cores.
    par::for_each_mut(&mut owners, |o| {
        let shape = opt::Shape { selectors: &o.selectors, polled: &o.loops.headers };
        o.opt = opt::optimize(&mut o.func, &shape, passes);
    });
    owners
}

/// Lift every discovered function `keep` does not drop and plan its
/// owner, running `passes`. `None` lifts everything
/// (docs/recompiler/emit/lift-pruning.md). A kept call of a dropped entry has no
/// handler to call directly, so it is emitted as a dispatched call.
pub fn plan_image(
    analysis: &analyze::Analysis,
    xbe: &xbe::Xbe,
    passes: opt::Passes,
    keep: Option<&analyze::prune::Keep>,
) -> Result<Vec<Owner>, xbe::Error> {
    let lifter = lift::Lifter::new(analysis, xbe)?;
    let entries = lifted_entries(analysis, keep);
    let funcs = par::map(&entries, |&e| lifter.lift(e)).into_iter().flatten().collect();
    Ok(plan_with(funcs, passes))
}

/// The entries a lift lifts: every discovered function, less those `keep`
/// drops.
pub fn lifted_entries(analysis: &analyze::Analysis, keep: Option<&analyze::prune::Keep>) -> Vec<u32> {
    analysis
        .functions
        .keys()
        .copied()
        .filter(|e| keep.is_none_or(|k| !k.dropped.contains_key(e)))
        .collect()
}

/// FNV-1a, 64-bit: stable across Rust versions, which a cache key needs.
pub fn fnv64(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

/// What [`write_module`] did.
#[derive(Debug, Default, Clone)]
pub struct WriteReport {
    /// Generated files, with their content hash.
    pub files: BTreeMap<String, u64>,
    /// Files whose content changed (and were rewritten).
    pub written: usize,
    pub bytes: usize,
    pub owners: usize,
    pub entries: usize,
    pub resumes: usize,
    /// Branch sides, fall-throughs and switch cases emitted as entry-routed
    /// transfers because they land on another function's entry.
    pub entry_exits: usize,
    /// Loop back-edges, each with a preemption check ([`backedge`]).
    pub back_edges: usize,
    /// What the IR passes did, summed over owners.
    pub opt: opt::Report,
    /// Handlers cut into parts ([`c::Split`]).
    pub split: usize,
}

/// Write `content` unless the file already holds exactly that, so build
/// tools see unchanged shards as unchanged.
fn write_if_changed(path: &Path, content: &str) -> io::Result<bool> {
    if std::fs::read(path).is_ok_and(|old| old == content.as_bytes()) {
        return Ok(false);
    }
    output::replace(path, content.as_bytes())?;
    Ok(true)
}

const BANNER: &str = "/* Generated by crates/emit from a user-supplied game image.\n * Derived from the disc: never edit, never commit. */\n";

/// Code generation choices. `accounting` changes the C but not what it
/// means; `block_clock` changes what the scheduler's clock counts.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Codegen {
    /// Access accounting (module feature `H2GEN_FEATURE_ACCOUNTING`; on in
    /// [`Codegen::from_env`] unless `H2_ACCESS_COUNT=0`, off in
    /// `Codegen::default()`): handlers count in a local and charge in bulk,
    /// instead of the runtime charging each accessor call. See h2gen.h,
    /// "Access accounting".
    pub accounting: bool,
    /// The block clock (module feature `H2GEN_FEATURE_BLOCK_CLOCK`; on in
    /// [`Codegen::from_env`] unless `H2_ACCESS_COUNT` is `access` or `0`;
    /// implies `accounting`): the handler's count is the plan's block costs
    /// ([`clock`]), not its accesses. See h2gen.h, "Block clock".
    pub block_clock: bool,
    /// Drop floating-point exception flags no guest code reads
    /// (`H2_FP_DEAD_FLAGS`; on in [`Codegen::from_env`] and the
    /// constructors unless set to `0`, off in `Codegen::default()`). It
    /// only permits: [`Codegen::for_image`] decides [`Codegen::fp`] from the
    /// image (docs/recompiler/emit/fp-unread-flags.md).
    pub fp_dead_flags: bool,
    /// Which native fast paths skip their exception flags in this module.
    pub fp: FpForms,
}

/// The native fast paths whose exception flags no live guest code reads,
/// so the generated C stops computing them (module features
/// `H2GEN_FEATURE_SSE_FLAGS_UNREAD` and `H2GEN_FEATURE_X87_FLAGS_UNREAD`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FpForms {
    /// Native SSE arithmetic leaves MXCSR's PE alone (`H2_SSE_RUN_NF`).
    pub sse: bool,
    /// Native x87 arithmetic and `fsqrt` leave PE and C1 alone
    /// (`h2x87n_arith_nf`, `h2x87n_unary_nf`).
    pub x87: bool,
}

/// `Codegen { accounting: .. }` for the access clock, with `block_clock`,
/// `fp_dead_flags: false` and decided [`FpForms`] added only when they
/// apply: the dylib stamp and emit cache key name them.
impl std::fmt::Debug for Codegen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut d = f.debug_struct("Codegen");
        d.field("accounting", &self.accounting);
        if self.block_clock {
            d.field("block_clock", &self.block_clock);
        }
        if !self.fp_dead_flags {
            d.field("fp_dead_flags", &self.fp_dead_flags);
        }
        if self.fp != FpForms::default() {
            d.field("fp", &self.fp);
        }
        d.finish()
    }
}

impl Codegen {
    /// The block clock unless `H2_ACCESS_COUNT` says otherwise: `access`
    /// is the access clock, counted by the handler, and `0` the access
    /// clock charged by the runtime per accessor call.
    /// `H2_FP_DEAD_FLAGS=0` keeps every floating-point exception flag exact.
    pub fn from_env() -> Result<Codegen, String> {
        let mut c = Codegen::parse(std::env::var("H2_ACCESS_COUNT").ok().as_deref())?;
        c.fp_dead_flags = switch("H2_FP_DEAD_FLAGS", std::env::var("H2_FP_DEAD_FLAGS").ok().as_deref())?;
        Ok(c)
    }

    /// [`Codegen::from_env`] for a given `H2_ACCESS_COUNT` value: unset,
    /// empty or `block` is [`Codegen::BLOCK_CLOCK`], `access` is
    /// `Codegen::accesses(true)` and `0` is `Codegen::accesses(false)`.
    pub fn parse(access_count: Option<&str>) -> Result<Codegen, String> {
        match access_count {
            None | Some("") | Some("block") => Ok(Codegen::BLOCK_CLOCK),
            Some("access") => Ok(Codegen::accesses(true)),
            Some("0") => Ok(Codegen::accesses(false)),
            Some(v) => Err(format!("H2_ACCESS_COUNT={v}: expected block (the default), access or 0")),
        }
    }

    /// The access clock, counting or not.
    pub const fn accesses(accounting: bool) -> Codegen {
        Codegen { accounting, block_clock: false, fp_dead_flags: true, fp: FpForms { sse: false, x87: false } }
    }

    /// The block clock.
    pub const BLOCK_CLOCK: Codegen =
        Codegen { accounting: true, block_clock: true, fp_dead_flags: true, fp: FpForms { sse: false, x87: false } };

    /// Decide [`Codegen::fp`] for one image from its census
    /// ([`analyze::fpfacts`]): a group's fast path skips its flags only
    /// when the switch allows it and no live code reads them. It is a pure
    /// function of the image and the switch, which the image's build stamp
    /// and emit receipt already cover.
    pub fn for_image(mut self, facts: &analyze::fpfacts::FpFacts) -> Codegen {
        self.fp = if self.fp_dead_flags {
            FpForms { sse: facts.mxcsr_flags_unread(), x87: facts.x87_flags_unread() }
        } else {
            FpForms::default()
        };
        self
    }

    /// What the generated files define ahead of `h2gen.h`.
    fn defines(&self) -> &'static str {
        match (self.accounting, self.block_clock) {
            (_, true) => "#define H2_ACCOUNTING 1\n#define H2_BLOCK_CLOCK 1\n",
            (true, false) => "#define H2_ACCOUNTING 1\n",
            (false, false) => "",
        }
    }

    /// The registry's `features` expression.
    fn features(&self) -> String {
        let mut s = match (self.accounting, self.block_clock) {
            (_, true) => "H2GEN_FEATURE_ACCOUNTING | H2GEN_FEATURE_BLOCK_CLOCK | H2GEN_FEATURE_DIRECT",
            (true, false) => "H2GEN_FEATURE_ACCOUNTING | H2GEN_FEATURE_DIRECT",
            (false, false) => "H2GEN_FEATURE_DIRECT",
        }
        .to_owned();
        // Each expands to 0 when the build turns that native fast path off
        // (h2gen.h): the module then computes every flag.
        if self.fp.sse {
            s.push_str(" | H2GEN_FEATURE_SSE_FLAGS_UNREAD");
        }
        if self.fp.x87 {
            s.push_str(" | H2GEN_FEATURE_X87_FLAGS_UNREAD");
        }
        s
    }
}

/// A `0`/`1` switch: unset, empty or `1` is on, `0` off.
fn switch(name: &str, value: Option<&str>) -> Result<bool, String> {
    match value {
        Some("0") => Ok(false),
        None | Some("") | Some("1") => Ok(true),
        Some(v) => Err(format!("{name}={v}: expected 0 or 1")),
    }
}

/// Emit every owner into `dir`, with [`Codegen::from_env`].
pub fn write_module(owners: &[Owner], dir: &Path) -> io::Result<WriteReport> {
    let codegen = Codegen::from_env().map_err(io::Error::other)?;
    write_module_with(owners, dir, codegen)
}

/// Emit every owner into `dir`.
pub fn write_module_with(owners: &[Owner], dir: &Path, codegen: Codegen) -> io::Result<WriteReport> {
    write_module_with_hot(owners, dir, codegen, None)
}

/// [`write_module_with`], cutting handlers into parts by `split` instead
/// of [`c::Split::DEFAULT`].
pub fn write_module_split(owners: &[Owner], dir: &Path, codegen: Codegen, split: c::Split) -> io::Result<WriteReport> {
    write_selected(owners, dir, codegen, None, None, split)
}

/// Keep all entry and resume records. Owners outside an audited allowlist
/// are replaced by a faulting ABI body rather than leaving stale pointers.
pub fn write_module_with_hot(
    owners: &[Owner],
    dir: &Path,
    codegen: Codegen,
    hot: Option<&BTreeSet<u32>>,
) -> io::Result<WriteReport> {
    write_selected(owners, dir, codegen, hot, None, c::Split::DEFAULT)
}

/// Emit native bodies only for the selected owners, keeping exact entry
/// and resume routes for the interpreter in a separate address table.
pub fn write_slim_module(
    owners: &[Owner],
    dir: &Path,
    codegen: Codegen,
    native: &BTreeSet<u32>,
) -> io::Result<WriteReport> {
    write_selected(owners, dir, codegen, None, Some(native), c::Split::DEFAULT)
}

fn write_selected(
    owners: &[Owner],
    dir: &Path,
    codegen: Codegen,
    strict_hot: Option<&BTreeSet<u32>>,
    slim_native: Option<&BTreeSet<u32>>,
    split: c::Split,
) -> io::Result<WriteReport> {
    std::fs::create_dir_all(dir)?;
    // Defined ahead of the header in every generated file, so all of a
    // module's objects agree.
    let banner = format!("{BANNER}{}", codegen.defines());
    let (native, cold): (Vec<_>, Vec<_>) = owners.iter().partition(|o| {
        slim_native.is_none_or(|selected| selected.contains(&o.func.entry))
    });
    let mut report = WriteReport { owners: native.len(), ..Default::default() };
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    files.insert("h2gen.h".into(), PRELUDE.to_owned());
    files.insert("h2fastmem.h".into(), FAST_MEMORY_HEADER.to_owned());
    files.insert("h2simd.h".into(), SIMD_HEADER.to_owned());
    files.insert("h2x87.h".into(), X87_HEADER.to_owned());
    files.insert("h2sse_native.h".into(), SSE_NATIVE_HEADER.to_owned());
    files.insert("h2x87_native.h".into(), X87_NATIVE_HEADER.to_owned());

    // Which file (stem) defines each owner's handler.
    let mut home: BTreeMap<u32, String> = BTreeMap::new();
    // The registry's rows, and each function entry's index in it, which a
    // static direct call names (RUNTIME-CONTRACT.md §2, the entry table).
    let rows = entry_rows(&native)?;
    let functions = function_indices(&native, &rows);
    // Each owner's C is independent of the others': generate it on every
    // core, then lay it out in owner order as before.
    let texts = par::map_init(&native, c::FormulaCache::default, |cache, o| {
        if strict_hot.is_some_and(|hot| !hot.contains(&o.func.entry)) {
            return c::Emitted { formulas: Vec::new(), text: cold_owner(o.func.entry) };
        }
        let shape = c::OwnerShape {
            selectors: &o.selectors,
            loops: &o.loops,
            accounting: codegen.accounting,
            block_clock: codegen.block_clock,
            fp: codegen.fp,
            functions: Some(&functions),
        };
        c::function_cached(&o.func, &shape, split, cache)
    });
    // The lazy-flag formula functions each file defines, by name.
    let mut defined: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (o, emitted) in native.iter().zip(texts) {
        let text = emitted.text;
        let size = text.len() + emitted.formulas.iter().map(|(_, d)| d.len()).sum::<usize>();
        let stem = if size > OVERSIZED {
            format!("fn_{:08x}", o.func.entry)
        } else {
            format!("shard_{:05x}", o.func.entry >> SHARD_SHIFT)
        };
        // Each object carries its own version probe, so the runtime can
        // check every handler's object (register_generated_object).
        let file = files.entry(format!("{stem}.c")).or_insert_with(|| {
            format!("{banner}#include \"h2gen.h\"\n\nH2_DEFINE_GENERATED_ABI_NAMED(h2gen_abi_version_{stem})\n\n")
        });
        let have = defined.entry(stem.clone()).or_default();
        for (name, def) in emitted.formulas {
            match have.get(&name) {
                Some(d) => assert_eq!(*d, def, "two lazy-flag formulas hash to {name}"),
                None => {
                    file.push_str(&def);
                    have.insert(name, def);
                }
            }
        }
        file.push_str(&text);
        file.push('\n');
        report.split += text.contains("H2_PART_LENT();") as usize;
        home.insert(o.func.entry, stem);
        report.entries += o.entries.len();
        report.resumes += o.resumes.len();
        report.entry_exits += o.entry_exits;
        report.back_edges += o.loops.back_edges.len();
        report.opt += o.opt;
    }
    let mut table = registry(&native, &rows, &home, &functions, &banner, codegen);
    if slim_native.is_some() {
        write_cold_table(&mut table, &cold);
    }
    files.insert("h2gen_registry.c".into(), table);

    // Drop generated sources from a previous run that no longer exist.
    for e in std::fs::read_dir(dir)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let generated = name.ends_with(".c") && (name.starts_with("shard_") || name.starts_with("fn_"));
        if generated && !files.contains_key(&name) {
            std::fs::remove_file(e.path())?;
        }
    }
    let mut manifest = String::new();
    let files_list: Vec<(&String, &String)> = files.iter().collect();
    let written = par::map(&files_list, |(name, text)| {
        write_if_changed(&dir.join(name), text).map(|w| (w, fnv64(text.as_bytes())))
    });
    for ((name, text), w) in files_list.into_iter().zip(written) {
        let (changed, h) = w?;
        if changed {
            report.written += 1;
        }
        manifest.push_str(&format!("{name}\t{h:016x}\n"));
        report.bytes += text.len();
        report.files.insert(name.clone(), h);
    }
    write_if_changed(&dir.join("manifest.tsv"), &manifest)?;
    Ok(report)
}

/// Code 15 is diagnosed by boot's shim. It is a fault, so the interpreter's
/// STOP recovery cannot turn a coverage miss into a plausible match.
fn cold_owner(owner: u32) -> String {
    format!(
        "TransferAbi {}(CpuAbi *cpu, ExecCtxOpaque *ctx, uint32_t start) {{\n\
             cpu->eip = start;\n\
             uint32_t event = h2shim_v1_event(ctx, start, start, 15u, {owner:#x}u);\n\
             return (TransferAbi){{H2_ABI_VERSION, sizeof(TransferAbi), H2_FAULT, H2_ENTRY, 0u, 0u, event}};\n\
         }}\n",
        c::symbol(owner),
    )
}

/// The registry's entry rows, sorted by address: (address, kind, owner).
/// Row `r` has entry index `r + 1`; index 0 is no entry. The indices are
/// 16-bit (`pcmap`), so a module has at most [`MAX_ENTRY_ROWS`] rows.
fn entry_rows(owners: &[&Owner]) -> io::Result<Vec<(u32, EntryKind, u32)>> {
    let mut rows: Vec<(u32, EntryKind, u32)> =
        owners.iter().flat_map(|o| o.entries.iter().map(move |(a, k)| (*a, *k, o.func.entry))).collect();
    rows.sort();
    if rows.len() > MAX_ENTRY_ROWS {
        return Err(io::Error::other(format!(
            "{} entry rows: the entry table's 16-bit indices take at most {MAX_ENTRY_ROWS}",
            rows.len()
        )));
    }
    Ok(rows)
}

/// The most entry rows a module can have: indices 1..=65535 fit `pcmap`'s
/// 16 bits, and 0 is no entry.
pub const MAX_ENTRY_ROWS: usize = u16::MAX as usize;

/// Each owner's function entry and its entry index: what a static direct
/// call or tail jump names (`H2_DCALL`, `H2_DJUMP`).
fn function_indices(owners: &[&Owner], rows: &[(u32, EntryKind, u32)]) -> BTreeMap<u32, u32> {
    let index: BTreeMap<u32, u32> = rows
        .iter()
        .enumerate()
        .filter(|(_, (_, k, _))| *k == EntryKind::Function)
        .map(|(i, (a, _, _))| (*a, i as u32 + 1))
        .collect();
    owners.iter().filter_map(|o| Some((o.func.entry, *index.get(&o.func.entry)?))).collect()
}

/// The registration object: ABI version export, the entry/resume tables
/// and the entry table's `pcmap`.
fn registry(
    owners: &[&Owner],
    entries: &[(u32, EntryKind, u32)],
    home: &BTreeMap<u32, String>,
    functions: &BTreeMap<u32, u32>,
    banner: &str,
    codegen: Codegen,
) -> String {
    let mut s = format!("{banner}#define H2_FLAT_STATS_REGISTRY 1\n#include \"h2gen.h\"\n\nH2_EXPORT H2_DEFINE_GENERATED_ABI_NAMED(h2gen_module_abi_version)\n\n");
    let stems: BTreeSet<&String> = home.values().collect();
    for stem in stems {
        s.push_str(&format!("uint32_t h2gen_abi_version_{stem}(void);\n"));
    }
    for o in owners {
        s.push_str(&format!("TransferAbi {}(CpuAbi *, ExecCtxOpaque *, uint32_t);\n", c::symbol(o.func.entry)));
    }
    // Each function's entry index, named by the shards' direct calls.
    for (entry, index) in functions {
        s.push_str(&format!("const uint16_t {} = {index}u;\n", c::entry_index_symbol(*entry)));
    }
    s.push_str("\nstatic const H2GenEntry entries[] = {\n");
    for (a, k, owner) in entries {
        let probe = format!("h2gen_abi_version_{}", home[owner]);
        s.push_str(&format!("    {{{a:#010x}u, {}u, {}, {probe}}},\n", *k as u32, c::symbol(*owner)));
    }
    s.push_str("    {0u, 0u, 0, 0},\n};\n\nstatic const H2GenResume resumes[] = {\n");
    let mut resumes: Vec<(u32, u32)> =
        owners.iter().flat_map(|o| o.resumes.iter().map(move |pc| (*pc, o.func.entry))).collect();
    resumes.sort();
    for (pc, owner) in &resumes {
        s.push_str(&format!("    {{{pc:#010x}u, {owner:#010x}u, {pc:#010x}u}},\n"));
    }
    s.push_str("    {0u, 0u, 0u},\n};\n\n");
    // Faults may leave EFLAGS inexact when the passes ran with
    // imprecise-faults (opt::Passes::imprecise_faults): the module says so.
    let features = if owners.iter().any(|o| o.opt.imprecise_faults) {
        format!("{} | H2GEN_FEATURE_IMPRECISE_FAULTS", codegen.features())
    } else {
        codegen.features()
    };
    // pcmap: the entry index of the entry at each byte of [lo, hi), as
    // designated initialisers, so the source lists only the entries.
    let (pcmap, lo, hi) = match (entries.first(), entries.last()) {
        (Some(first), Some(last)) => {
            let (lo, hi) = (first.0, last.0 as u64 + 1);
            s.push_str(&format!("static const uint16_t pcmap[{:#x}] = {{\n", hi - lo as u64));
            for (i, (a, _, _)) in entries.iter().enumerate() {
                s.push_str(&format!("    [{:#x}] = {}u,\n", a - lo, i + 1));
            }
            s.push_str("};\n\n");
            // An entry at 0xffffffff would end the range at 2^32, which a
            // uint32_t cannot hold: the range then stops short of it, and
            // calls to it take the runner.
            ("pcmap", lo, hi.min(u32::MAX as u64) as u32)
        }
        _ => ("0", 0, 0),
    };
    s.push_str(&format!(
        // H2GEN_FEATURE_FLAT is the flat model's bit when the build selects
        // it (h2gen.h), with the fixup table's bounds after pcmap.
        "H2_EXPORT const H2GenModule h2gen_module = {{H2_ABI_VERSION, {}u, {}u, {features} | H2GEN_FEATURE_FLAT, entries, resumes, {pcmap}, {lo:#010x}u, {hi:#010x}u, H2_FIX_BOUNDS, 0u}};\n",
        entries.len(),
        resumes.len(),
    ));
    s
}

/// Optional boot extension. The header is two row counts, followed by
/// (selector, owner) pairs for entries and then resumes.
fn write_cold_table(out: &mut String, cold: &[&Owner]) {
    use std::fmt::Write as _;

    let entries: usize = cold.iter().map(|o| o.entries.len()).sum();
    let resumes: usize = cold.iter().map(|o| o.resumes.len()).sum();
    writeln!(out, "\nH2_EXPORT const uint32_t h2gen_cold_v1[] = {{\n    {entries}u, {resumes}u,").unwrap();
    for o in cold {
        for &(pc, _) in &o.entries {
            writeln!(out, "    {pc:#010x}u, {:#010x}u,", o.func.entry).unwrap();
        }
    }
    for o in cold {
        for pc in &o.resumes {
            writeln!(out, "    {pc:#010x}u, {:#010x}u,", o.func.entry).unwrap();
        }
    }
    out.push_str("};\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slim_registry_keeps_cold_routes_without_cold_bodies() {
        fn owner(entry: u32) -> Owner {
            Owner {
                func: IrFunction {
                    entry,
                    blocks: BTreeMap::new(),
                    interior_entries: Vec::new(),
                    errors: Vec::new(),
                },
                selectors: BTreeSet::from([entry]),
                entries: vec![(entry, EntryKind::Function)],
                resumes: Vec::new(),
                entry_exits: 0,
                loops: Default::default(),
                opt: Default::default(),
            }
        }

        let hot = owner(0x1000);
        let mut cold = owner(0x2000);
        cold.entries.push((0x2020, EntryKind::Interior));
        cold.resumes.push(0x2030);
        let mut table = registry(
            &[&hot],
            &entry_rows(&[&hot]).unwrap(),
            &BTreeMap::from([(0x1000, "shard_00001".to_owned())]),
            &BTreeMap::new(),
            "",
            Codegen::default(),
        );
        write_cold_table(&mut table, &[&cold]);
        assert!(table.contains("h2fn_00001000"));
        assert!(!table.contains("h2fn_00002000"));
        assert!(table.contains(concat!(
            "h2gen_cold_v1[] = {\n",
            "    2u, 1u,\n",
            "    0x00002000u, 0x00002000u,\n",
            "    0x00002020u, 0x00002000u,\n",
            "    0x00002030u, 0x00002000u,",
        )));
    }

    #[test]
    fn registry_numbers_rows_and_maps_each_entry_byte() {
        fn owner(entry: u32, interior: &[u32]) -> Owner {
            let mut entries = vec![(entry, EntryKind::Function)];
            entries.extend(interior.iter().map(|&a| (a, EntryKind::Interior)));
            Owner {
                func: IrFunction {
                    entry,
                    blocks: BTreeMap::new(),
                    interior_entries: Vec::new(),
                    errors: Vec::new(),
                },
                selectors: BTreeSet::from([entry]),
                entries,
                resumes: Vec::new(),
                entry_exits: 0,
                loops: Default::default(),
                opt: Default::default(),
            }
        }
        // Out of address order on purpose: rows are sorted by address.
        let (b, a) = (owner(0x2000, &[]), owner(0x1000, &[0x1008]));
        let owners = [&b, &a];
        let rows = entry_rows(&owners).unwrap();
        assert_eq!(
            rows,
            vec![(0x1000, EntryKind::Function, 0x1000), (0x1008, EntryKind::Interior, 0x1000), (0x2000, EntryKind::Function, 0x2000)]
        );
        // Static calls name function entries by index; interior ones never.
        assert_eq!(function_indices(&owners, &rows), BTreeMap::from([(0x1000, 1), (0x2000, 3)]));
        let home = BTreeMap::from([(0x1000, "shard_a".to_owned()), (0x2000, "shard_b".to_owned())]);
        let table = registry(&owners, &rows, &home, &BTreeMap::new(), "", Codegen::default());
        assert!(table.contains(concat!(
            "static const uint16_t pcmap[0x1001] = {\n",
            "    [0x0] = 1u,\n",
            "    [0x8] = 2u,\n",
            "    [0x1000] = 3u,\n",
            "};\n",
        )), "{table}");
        assert!(table.contains("entries, resumes, pcmap, 0x00001000u, 0x00002001u, H2_FIX_BOUNDS, 0u};"), "{table}");
        // No entries: no map.
        let none = registry(&[], &[], &BTreeMap::new(), &BTreeMap::new(), "", Codegen::default());
        assert!(none.contains("entries, resumes, 0, 0x00000000u, 0x00000000u, H2_FIX_BOUNDS, 0u};"), "{none}");
    }

    #[test]
    fn a_module_has_at_most_65535_entry_rows() {
        let mut o = Owner {
            func: IrFunction { entry: 0, blocks: BTreeMap::new(), interior_entries: Vec::new(), errors: Vec::new() },
            selectors: BTreeSet::new(),
            entries: (1..=MAX_ENTRY_ROWS as u32).map(|a| (a, EntryKind::Interior)).collect(),
            resumes: Vec::new(),
            entry_exits: 0,
            loops: Default::default(),
            opt: Default::default(),
        };
        assert_eq!(entry_rows(&[&o]).unwrap().len(), MAX_ENTRY_ROWS);
        o.entries.push((0x10_0000, EntryKind::Interior));
        assert!(entry_rows(&[&o]).is_err());
    }

    #[test]
    fn the_block_clock_is_the_default_and_access_or_zero_turn_it_off() {
        assert_eq!(Codegen::parse(None), Ok(Codegen::BLOCK_CLOCK));
        assert_eq!(Codegen::parse(Some("")), Ok(Codegen::BLOCK_CLOCK));
        assert_eq!(Codegen::parse(Some("block")), Ok(Codegen::BLOCK_CLOCK));
        assert_eq!(Codegen::parse(Some("access")), Ok(Codegen::accesses(true)));
        assert_eq!(Codegen::parse(Some("0")), Ok(Codegen::accesses(false)));
        assert!(Codegen::parse(Some("1")).is_err());
        assert!(Codegen::parse(Some("on")).is_err());
        let mut want = match std::env::var("H2_ACCESS_COUNT").as_deref() {
            Ok("0") => Codegen::accesses(false),
            Ok("access") => Codegen::accesses(true),
            _ => Codegen::BLOCK_CLOCK,
        };
        want.fp_dead_flags = std::env::var("H2_FP_DEAD_FLAGS").as_deref() != Ok("0");
        assert_eq!(Codegen::from_env(), Ok(want));
    }

    /// The switch only permits: each group's form follows the image's
    /// census, and the module declares the forms it uses.
    #[test]
    fn unread_fp_flags_follow_the_census_and_the_switch() {
        use analyze::fpfacts::{FpFacts, Observer, Why};
        let unread = FpFacts::default();
        let x87_read = FpFacts { x87: vec![Observer { va: 0x1000, why: Why::Read }], ..Default::default() };
        let on = Codegen::accesses(true);
        assert_eq!(on.for_image(&unread).fp, FpForms { sse: true, x87: true });
        assert_eq!(on.for_image(&x87_read).fp, FpForms { sse: true, x87: false });
        let off = Codegen { fp_dead_flags: false, ..on };
        assert_eq!(off.for_image(&unread).fp, FpForms::default());
        assert_eq!(format!("{off:?}"), "Codegen { accounting: true, fp_dead_flags: false }");
        assert_eq!(
            format!("{:?}", on.for_image(&x87_read)),
            "Codegen { accounting: true, fp: FpForms { sse: true, x87: false } }"
        );
        let table = |c: Codegen| registry(&[], &[], &BTreeMap::new(), &BTreeMap::new(), "", c);
        let both = table(on.for_image(&unread));
        assert!(both.contains("H2GEN_FEATURE_DIRECT | H2GEN_FEATURE_SSE_FLAGS_UNREAD | H2GEN_FEATURE_X87_FLAGS_UNREAD"), "{both}");
        let sse = table(on.for_image(&x87_read));
        assert!(sse.contains("H2GEN_FEATURE_SSE_FLAGS_UNREAD") && !sse.contains("X87_FLAGS"), "{sse}");
        assert!(!table(off.for_image(&unread)).contains("FLAGS_UNREAD"));
    }

    /// The stamp text of access-clock images is what it was before the
    /// block clock existed; the block clock's differs.
    #[test]
    fn the_codegen_debug_text_names_the_block_clock_only_when_on() {
        assert_eq!(format!("{:?}", Codegen::accesses(true)), "Codegen { accounting: true }");
        assert_eq!(format!("{:?}", Codegen::accesses(false)), "Codegen { accounting: false }");
        assert_eq!(format!("{:?}", Codegen::BLOCK_CLOCK), "Codegen { accounting: true, block_clock: true }");
    }

    #[test]
    fn a_module_planned_with_imprecise_faults_declares_them() {
        let owner = |entry| Owner {
            func: IrFunction { entry, blocks: BTreeMap::new(), interior_entries: Vec::new(), errors: Vec::new() },
            selectors: BTreeSet::from([entry]),
            entries: vec![(entry, EntryKind::Function)],
            resumes: Vec::new(),
            entry_exits: 0,
            loops: Default::default(),
            opt: Default::default(),
        };
        let mut owners = [owner(0x1000), owner(0x2000)];
        let home: BTreeMap<u32, String> = owners.iter().map(|o| (o.func.entry, "shard_00001".to_owned())).collect();
        let table_of = |owners: &[Owner]| {
            let refs: Vec<&Owner> = owners.iter().collect();
            let rows = entry_rows(&refs).unwrap();
            registry(&refs, &rows, &home, &BTreeMap::new(), "", Codegen::accesses(true))
        };
        let table = table_of(&owners);
        assert!(!table.contains("IMPRECISE"), "{table}");
        owners[1].opt.imprecise_faults = true;
        let table = table_of(&owners);
        assert!(table.contains("H2GEN_FEATURE_ACCOUNTING | H2GEN_FEATURE_DIRECT | H2GEN_FEATURE_IMPRECISE_FAULTS"), "{table}");
    }

    #[test]
    fn the_block_clock_declares_its_feature_and_its_defines() {
        let table = registry(&[], &[], &BTreeMap::new(), &BTreeMap::new(), "", Codegen::BLOCK_CLOCK);
        assert!(table.contains("H2GEN_FEATURE_ACCOUNTING | H2GEN_FEATURE_BLOCK_CLOCK | H2GEN_FEATURE_DIRECT"), "{table}");
        let table = registry(&[], &[], &BTreeMap::new(), &BTreeMap::new(), "", Codegen::accesses(true));
        assert!(!table.contains("BLOCK_CLOCK"), "{table}");
        assert!(Codegen::BLOCK_CLOCK.defines().contains("#define H2_BLOCK_CLOCK 1"));
        assert!(Codegen::BLOCK_CLOCK.defines().contains("#define H2_ACCOUNTING 1"));
    }
}
