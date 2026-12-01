//! The WebAssembly tier: planned IR (`emit::Owner`) to one wasm module per
//! image, so a browser can lift the visitor's own XBE and run it
//! (docs/recompiler/wasmgen/wasm-tier.md). The third backend beside the C tier
//! (`crates/recompiler/emit`) and the Cranelift tier (`crates/recompiler/clif`).
//!
//! The module's imports, frame, exports and sections are the contract in
//! `wasmgen-abi`. [`build`] lowers owners; [`lift_xbe`] runs the whole
//! pipeline (analyse, lift, plan, lower) from the XBE's bytes, on the host
//! or on wasm32.

pub mod lower;
mod recipe;
mod x87;

use emit::{EntryKind, Owner};
use wasm_encoder::{
    CodeSection, ConstExpr, CustomSection, ElementSection, Elements, EntityType, ExportKind, ExportSection,
    FunctionSection, ImportSection, MemoryType, Module, RefType, TableSection, TableType, TypeSection, ValType,
};
use wasmgen_abi as abi;

pub use lower::Unsupported;

/// The contract version the modules follow (`wasmgen_abi::VERSION`), which
/// their `h2w_abi_version` export answers.
pub const ABI_VERSION: u32 = abi::VERSION;

/// How to build a module.
#[derive(Debug, Clone)]
pub struct Options {
    /// Import the memory as shared, with this maximum in 64 KiB pages (a
    /// runtime on threads with a `SharedArrayBuffer`). `None`: unshared,
    /// no maximum.
    pub shared_memory: Option<u64>,
    /// Lower an owner the backend cannot lower as a handler that stops
    /// with `H2SHIM_UNMODELLED` ([`lower::stub`]) and list it in
    /// [`Output::stubbed`], instead of failing the build.
    pub lenient: bool,
    /// Make a guest load or store in place when the frame's fast-memory
    /// view allows it (`wasmgen_abi::fastmem`), through the module's own
    /// [`lower::fast_access`] function; off, every access calls
    /// `h2abi_v1_read`/`write`. On by default.
    pub fast_memory: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { shared_memory: None, lenient: false, fast_memory: true }
    }
}

/// A built module.
#[derive(Debug, Clone)]
pub struct Output {
    /// The module's bytes.
    pub bytes: Vec<u8>,
    /// What its `h2w.registry` section holds.
    pub registry: abi::Registry,
    /// What its `h2w.strings` section holds.
    pub strings: Vec<String>,
    /// Owners lowered as stubs (`Options::lenient`), with why.
    pub stubbed: Vec<(u32, String)>,
    /// Where the module's bytes go.
    pub sizes: Sizes,
}

/// The module's bytes by section, and its largest handler: what to shrink
/// first (docs/recompiler/emit/notes/2026-11-29-perf-drive.md).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sizes {
    /// The code section: every handler's body.
    pub code: usize,
    /// The `h2w.registry` and `h2w.strings` custom sections.
    pub registry: usize,
    pub strings: usize,
    /// Everything else: types, imports, functions, table, exports, elements.
    pub other: usize,
    /// The largest handler body, in bytes, and its owner's entry.
    pub largest_body: usize,
    pub largest_entry: u32,
}

/// What went wrong building a module.
#[derive(Debug)]
pub struct Error {
    pub entry: Option<u32>,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.entry {
            Some(e) => write!(f, "{}: {}", emit::c::symbol(e), self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for Error {}

/// Type indices: the handler's, the version export's, `h2w_call`'s, the
/// two direct-call helpers', then one per distinct import signature.
const T_HANDLER: u32 = lower::T_HANDLER;
const T_VERSION: u32 = 1;
const T_CALL: u32 = 2;
const T_ENTER: u32 = 3;
const T_BACK: u32 = 4;
const T_LOOKUP: u32 = 5;
const T_FIRST_IMPORT: u32 = 6;

fn val(t: abi::Ty) -> ValType {
    match t {
        abi::Ty::I32 => ValType::I32,
        abi::Ty::I64 => ValType::I64,
    }
}

/// The module for `owners`, in their order: handler `i` is table index `i`.
pub fn build(owners: &[Owner], opts: &Options) -> Result<Output, Error> {
    let mut strings = lower::Strings::default();
    for o in owners {
        strings.add(&o.func);
    }
    let registry = registry(owners);
    let functions = callees(&registry);
    // The module's own functions after the imports: the version export,
    // `h2w_call`, the three direct-call helpers, the handlers, then the
    // fast-memory access.
    let n_imports = abi::IMPORTS.len() as u32;
    let f_fast = n_imports + 5 + owners.len() as u32;
    let fast = opts.fast_memory.then_some(f_fast);
    let bodies = emit::par::map(owners, |o| {
        let shape =
            lower::Shape { selectors: &o.selectors, headers: &o.loops.headers, functions: Some(&functions), fast };
        lower::function(&o.func, &shape, &strings)
    });
    drop(functions);
    let mut stubbed = Vec::new();
    let mut sizes = Sizes::default();
    let mut funcs = Vec::with_capacity(owners.len());
    for (o, b) in owners.iter().zip(bodies) {
        match b {
            Ok(f) => funcs.push(f),
            Err(u) if opts.lenient => {
                stubbed.push((o.func.entry, u.0));
                funcs.push(lower::stub());
            }
            Err(u) => return Err(Error { entry: Some(o.func.entry), message: u.0 }),
        }
    }

    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32; 3], [ValType::I32]);
    types.ty().function([], [ValType::I32]);
    types.ty().function([ValType::I32; 4], [ValType::I32]);
    types.ty().function([ValType::I32; 6], [ValType::I32]);
    types.ty().function([ValType::I32; 5], [ValType::I32]);
    types.ty().function([ValType::I32], [ValType::I32; 2]);
    let mut sigs: Vec<(Vec<ValType>, Vec<ValType>)> = Vec::new();
    let mut import_types = Vec::with_capacity(abi::IMPORTS.len());
    for imp in &abi::IMPORTS {
        let sig: (Vec<ValType>, Vec<ValType>) =
            (imp.params.iter().map(|t| val(*t)).collect(), imp.result.iter().map(|t| val(*t)).collect());
        let k = match sigs.iter().position(|s| *s == sig) {
            Some(k) => k,
            None => {
                types.ty().function(sig.0.iter().copied(), sig.1.iter().copied());
                sigs.push(sig);
                sigs.len() - 1
            }
        };
        import_types.push(T_FIRST_IMPORT + k as u32);
    }
    m.section(&types);

    let mut imports = ImportSection::new();
    for (imp, t) in abi::IMPORTS.iter().zip(&import_types) {
        imports.import(abi::IMPORT_MODULE, imp.name, EntityType::Function(*t));
    }
    imports.import(
        abi::IMPORT_MODULE,
        abi::MEMORY,
        MemoryType {
            minimum: abi::MEMORY_MIN_PAGES,
            maximum: opts.shared_memory,
            memory64: false,
            shared: opts.shared_memory.is_some(),
            page_size_log2: None,
        },
    );
    m.section(&imports);

    let f_version = n_imports;
    let f_call = n_imports + 1;
    debug_assert_eq!(
        (lower::F_DIRECT_ENTER, lower::F_DIRECT_BACK, lower::F_DIRECT_LOOKUP),
        (n_imports + 2, n_imports + 3, n_imports + 4)
    );
    let f_first = n_imports + 5;
    let mut fs = FunctionSection::new();
    fs.function(T_VERSION);
    fs.function(T_CALL);
    fs.function(T_ENTER);
    fs.function(T_BACK);
    fs.function(T_LOOKUP);
    for _ in owners {
        fs.function(T_HANDLER);
    }
    if fast.is_some() {
        // (view, addr, need, last) -> host address or 0: T_CALL's type.
        fs.function(T_CALL);
    }
    m.section(&fs);

    let n = owners.len() as u64;
    let mut tables = TableSection::new();
    tables.table(TableType { element_type: RefType::FUNCREF, table64: false, minimum: n, maximum: Some(n), shared: false });
    m.section(&tables);

    let mut exports = ExportSection::new();
    exports.export(abi::EXPORT_VERSION, ExportKind::Func, f_version);
    exports.export(abi::EXPORT_CALL, ExportKind::Func, f_call);
    exports.export(abi::EXPORT_TABLE, ExportKind::Table, 0);
    m.section(&exports);

    if !owners.is_empty() {
        let mut elems = ElementSection::new();
        let indices: Vec<u32> = (0..owners.len() as u32).map(|i| f_first + i).collect();
        elems.active(None, &ConstExpr::i32_const(0), Elements::Functions(indices.into()));
        m.section(&elems);
    }

    sizes.other = m.len();
    let mut code = CodeSection::new();
    {
        use wasm_encoder::Instruction as I;
        let mut v = wasm_encoder::Function::new([]);
        v.instruction(&I::I32Const(abi::VERSION as i32));
        v.instruction(&I::End);
        code.function(&v);
        // h2w_call(index, cpu, ctx, start) = table[index](cpu, ctx, start)
        let mut c = wasm_encoder::Function::new([]);
        for i in [1, 2, 3, 0] {
            c.instruction(&I::LocalGet(i));
        }
        c.instruction(&I::CallIndirect { type_index: T_HANDLER, table_index: 0 });
        c.instruction(&I::End);
        code.function(&c);
        code.function(&direct_enter());
        code.function(&direct_back());
        code.function(&direct_lookup(&registry));
    }
    for (o, f) in owners.iter().zip(&funcs) {
        if f.byte_len() > sizes.largest_body {
            (sizes.largest_body, sizes.largest_entry) = (f.byte_len(), o.func.entry);
        }
        code.function(f);
    }
    if fast.is_some() {
        code.function(&lower::fast_access());
    }
    drop(funcs);
    let before = m.len();
    m.section(&code);
    sizes.code = m.len() - before;

    let before = m.len();
    m.section(&CustomSection { name: abi::SECTION_REGISTRY.into(), data: registry.encode().into() });
    sizes.registry = m.len() - before;
    let before = m.len();
    m.section(&CustomSection { name: abi::SECTION_STRINGS.into(), data: abi::encode_strings(&strings.list).into() });
    sizes.strings = m.len() - before;
    Ok(Output { bytes: m.finish(), registry, strings: strings.list, stubbed, sizes })
}

/// Each function entry of `r` as a direct call names it: entry index (row
/// plus one) and owner.
fn callees(r: &abi::Registry) -> std::collections::HashMap<u32, lower::Callee> {
    r.entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.1 == abi::ENTRY_FUNCTION)
        .map(|(row, &(addr, _, owner))| (addr, lower::Callee { entry: row as u32 + 1, owner }))
        .collect()
}

fn mem32(offset: u32) -> wasm_encoder::MemArg {
    wasm_encoder::MemArg { offset: offset as u64, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

fn mem64(offset: u32) -> wasm_encoder::MemArg {
    wasm_encoder::MemArg { offset: offset as u64, align: 3, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

/// `direct_enter(ctx, index, kind, target, resume, slot) -> depth or -1`:
/// `h2_direct_static` and `h2_direct_enter` (h2gen.h). With the context's
/// direct block present, its entry table set, nesting under the cap,
/// `live[index]` neither 0 nor the thunk, a transfer left and the whole
/// preempt word 0, it records the frame at `frames[depth]`, takes a
/// nesting level and a transfer, and answers the depth it took; else -1
/// and nothing changes (`wasmgen_abi::direct`).
fn direct_enter() -> wasm_encoder::Function {
    use abi::direct as d;
    use wasm_encoder::Instruction as I;
    let (ctx, index, kind, target, resume, slot) = (0, 1, 2, 3, 4, 5);
    let (blk, depth, f) = (6, 7, 8);
    let mut c = wasm_encoder::Function::new([(3, ValType::I32)]);
    let bail = |c: &mut wasm_encoder::Function| {
        c.instruction(&I::If(wasm_encoder::BlockType::Empty));
        c.instruction(&I::I32Const(-1));
        c.instruction(&I::Return);
        c.instruction(&I::End);
    };
    for i in [I::LocalGet(ctx), I::I32Load(mem32(abi::ctx::DIRECT)), I::LocalTee(blk), I::I32Eqz] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(blk), I::I32Load(mem32(d::LIVE)), I::I32Eqz] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(blk), I::I32Load(mem32(d::DEPTH)), I::LocalTee(depth), I::LocalGet(blk), I::I32Load(mem32(d::CAP)), I::I32GeU] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(depth), I::I32Const(d::MAX_DEPTH as i32), I::I32GeU] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [
        I::LocalGet(blk),
        I::I32Load(mem32(d::LIVE)),
        I::LocalGet(index),
        I::I32Const(2),
        I::I32Shl,
        I::I32Add,
        I::I32Load(mem32(0)),
        I::LocalTee(f),
        I::I32Eqz,
    ] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(f), I::LocalGet(blk), I::I32Load(mem32(d::THUNK)), I::I32Eq] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(blk), I::I64Load(mem64(d::BUDGET)), I::I64Eqz] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(ctx), I::I32Load(mem32(abi::ctx::PREEMPT)), I::I32Load(mem32(0))] {
        c.instruction(&i);
    }
    bail(&mut c);
    // The frame: blk + FRAMES + FRAME_SIZE * depth.
    for i in [I::LocalGet(blk), I::LocalGet(depth), I::I32Const(d::FRAME_SIZE as i32), I::I32Mul, I::I32Add, I::LocalSet(f)] {
        c.instruction(&i);
    }
    for (k, v) in [kind, target, resume, slot].into_iter().enumerate() {
        for i in [I::LocalGet(f), I::LocalGet(v), I::I32Store(mem32(d::FRAMES + 4 * k as u32))] {
            c.instruction(&i);
        }
    }
    for i in [
        I::LocalGet(blk),
        I::LocalGet(depth),
        I::I32Const(1),
        I::I32Add,
        I::I32Store(mem32(d::DEPTH)),
        I::LocalGet(blk),
        I::LocalGet(blk),
        I::I64Load(mem64(d::BUDGET)),
        I::I64Const(1),
        I::I64Sub,
        I::I64Store(mem64(d::BUDGET)),
        I::LocalGet(depth),
        I::End,
    ] {
        c.instruction(&i);
    }
    c
}

/// `direct_lookup(pc) -> (entry index, owner)`: the function entry of the
/// module at exactly `pc`, through a binary search compiled over their
/// addresses, or (0, 0). What an indirect call or jump looks its target up
/// with, as the C tier looks in its pcmap.
fn direct_lookup(r: &abi::Registry) -> wasm_encoder::Function {
    use wasm_encoder::Instruction as I;
    let rows: Vec<(u32, lower::Callee)> = {
        let mut v: Vec<_> = callees(r).into_iter().collect();
        v.sort_by_key(|(a, _)| *a);
        v
    };
    fn search(c: &mut wasm_encoder::Function, rows: &[(u32, lower::Callee)]) {
        if rows.len() <= 4 {
            for (a, k) in rows {
                for i in [
                    I::LocalGet(0),
                    I::I32Const(*a as i32),
                    I::I32Eq,
                    I::If(wasm_encoder::BlockType::Empty),
                    I::I32Const(k.entry as i32),
                    I::I32Const(k.owner as i32),
                    I::Return,
                    I::End,
                ] {
                    c.instruction(&i);
                }
            }
            return;
        }
        let (lo, hi) = rows.split_at(rows.len() / 2);
        for i in [I::LocalGet(0), I::I32Const(hi[0].0 as i32), I::I32LtU, I::If(wasm_encoder::BlockType::Empty)] {
            c.instruction(&i);
        }
        search(c, lo);
        c.instruction(&I::Else);
        search(c, hi);
        c.instruction(&I::End);
    }
    let mut c = wasm_encoder::Function::new([]);
    search(&mut c, &rows);
    for i in [I::I32Const(0), I::I32Const(0), I::End] {
        c.instruction(&i);
    }
    c
}

/// `direct_back(cpu, ctx, cont, slot, depth) -> 0 or 1`: `h2_direct_back`
/// (h2gen.h). 1, with a transfer taken and the nesting back at `depth`,
/// when the callee's transfer is a plain return to `cont` with ESP above
/// `slot`, the block still present, a transfer left and the whole preempt
/// word 0; else 0 and nothing changes.
fn direct_back() -> wasm_encoder::Function {
    use abi::{direct as d, frame::TRANSFER, transfer as t};
    use wasm_encoder::Instruction as I;
    let (cpu, ctx, cont, slot, depth) = (0, 1, 2, 3, 4);
    let blk = 5;
    let mut c = wasm_encoder::Function::new([(1, ValType::I32)]);
    let bail = |c: &mut wasm_encoder::Function| {
        c.instruction(&I::If(wasm_encoder::BlockType::Empty));
        c.instruction(&I::I32Const(0));
        c.instruction(&I::Return);
        c.instruction(&I::End);
    };
    for (off, want) in [(t::KIND, I::I32Const(t::RETURN as i32)), (t::ROUTE, I::I32Const(t::RETURN_TARGET as i32)), (t::TARGET_PC, I::LocalGet(cont)), (t::EVENT_ID, I::I32Const(0))] {
        for i in [I::LocalGet(cpu), I::I32Load(mem32(TRANSFER + off)), want, I::I32Ne] {
            c.instruction(&i);
        }
        bail(&mut c);
    }
    for i in [I::LocalGet(cpu), I::I32Load(mem32(abi::cpu::GPR + 4 * 4)), I::LocalGet(slot), I::I32LeU] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(ctx), I::I32Load(mem32(abi::ctx::DIRECT)), I::LocalTee(blk), I::I32Eqz] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(blk), I::I64Load(mem64(d::BUDGET)), I::I64Eqz] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [I::LocalGet(ctx), I::I32Load(mem32(abi::ctx::PREEMPT)), I::I32Load(mem32(0))] {
        c.instruction(&i);
    }
    bail(&mut c);
    for i in [
        I::LocalGet(blk),
        I::LocalGet(blk),
        I::I64Load(mem64(d::BUDGET)),
        I::I64Const(1),
        I::I64Sub,
        I::I64Store(mem64(d::BUDGET)),
        I::LocalGet(blk),
        I::LocalGet(depth),
        I::I32Store(mem32(d::DEPTH)),
        I::I32Const(1),
        I::End,
    ] {
        c.instruction(&i);
    }
    c
}

/// The `h2gen_module` tables for `owners`, in table indices: every entry
/// row sorted by address, every resume (pc, owner, start = pc) by pc.
pub fn registry(owners: &[Owner]) -> abi::Registry {
    let mut entries: Vec<(u32, u32, u32)> = owners
        .iter()
        .enumerate()
        .flat_map(|(i, o)| {
            o.entries.iter().map(move |(a, k)| {
                let kind = match k {
                    EntryKind::Function => abi::ENTRY_FUNCTION,
                    EntryKind::Interior => abi::ENTRY_INTERIOR,
                };
                (*a, kind, i as u32)
            })
        })
        .collect();
    entries.sort();
    let mut resumes: Vec<(u32, u32, u32)> =
        owners.iter().enumerate().flat_map(|(i, o)| o.resumes.iter().map(move |pc| (*pc, i as u32, *pc))).collect();
    resumes.sort();
    let features = if owners.iter().any(|o| o.opt.imprecise_faults) { abi::FEATURE_IMPRECISE_FAULTS } else { 0 };
    abi::Registry { features, owners: owners.iter().map(|o| o.func.entry).collect(), entries, resumes }
}

/// Check `bytes` against the wasm features the browsers this tier targets
/// ship: the default set of `wasmparser` (multi-value, bulk memory,
/// sign extension, reference types, threads for a shared memory).
#[cfg(feature = "validate")]
pub fn validate(bytes: &[u8]) -> Result<(), String> {
    wasmparser::Validator::new().validate_all(bytes).map(|_| ()).map_err(|e| e.to_string())
}

/// What [`lift_xbe`] did, with its stage times in seconds (0 where the
/// target has no clock) and the process's peak memory in bytes after each
/// stage (`emit::usage`: the peak resident set on the host, the linear
/// memory's size on wasm32, which only grows). A stage raised the peak
/// when its number is above the one before.
#[derive(Debug, Clone, Default)]
pub struct LiftReport {
    pub functions: usize,
    /// Discovery's rounds (`analyze::Analysis::rounds`): each one after
    /// the first is a whole analysis again, with more losers blacklisted.
    pub analyze_rounds: usize,
    pub lifted: usize,
    pub owners: usize,
    pub analyze_secs: f64,
    pub lift_secs: f64,
    pub plan_secs: f64,
    pub lower_secs: f64,
    pub analyze_peak_bytes: u64,
    pub lift_peak_bytes: u64,
    pub plan_peak_bytes: u64,
    pub lower_peak_bytes: u64,
}

/// [`lift_xbe`]'s four stages, in the order it runs them. `number` is the
/// stage's place, 1 to 4: what the browser's lifter hands the page
/// (`h2lift_stage`, crates/apps/lift-web).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiftStage {
    Analyse = 1,
    Lift = 2,
    Plan = 3,
    Lower = 4,
}

impl LiftStage {
    pub const ALL: [LiftStage; 4] = [LiftStage::Analyse, LiftStage::Lift, LiftStage::Plan, LiftStage::Lower];

    pub fn number(self) -> u32 {
        self as u32
    }
}

/// What [`lift_xbe`] takes besides the XBE.
#[derive(Debug, Clone, Default)]
pub struct LiftOptions {
    pub module: Options,
    /// Instructions the runtime hooks, exposed as entries before lifting
    /// (`analyze::Analysis::expose_instructions`), as recomp's analysis
    /// does with the retail render entries (`recomp::retail_entries`).
    pub expose: Vec<u32>,
    /// Called as each stage starts, after the XBE parses: analyse, lift,
    /// plan, lower. A stage that fails ends the lift without calling the
    /// next.
    pub on_stage: Option<fn(LiftStage)>,
}

/// The one entry point: the XBE's bytes in, the module (bytes, registry,
/// strings) out. Analyses, lifts every discovered function, plans with the
/// default passes and lowers, calling `opts.on_stage` as each begins.
/// Needs nothing but the XBE: no cache, no files, no threads on wasm32.
pub fn lift_xbe(xbe_bytes: &[u8], opts: &LiftOptions) -> Result<(Output, LiftReport), String> {
    use emit::usage::{Stage, sample};
    let stage = |s: LiftStage| {
        if let Some(f) = opts.on_stage {
            f(s);
        }
    };
    let x = xbe::Xbe::parse(xbe_bytes).map_err(|e| format!("xbe: {e}"))?;
    stage(LiftStage::Analyse);
    let t = Stage::start();
    let mut a = analyze::analyze(&x).map_err(|e| format!("analyze: {e}"))?;
    if !opts.expose.is_empty() {
        a.expose_instructions(opts.expose.iter().copied());
    }
    let mut r = LiftReport {
        functions: a.functions.len(),
        analyze_rounds: a.rounds,
        analyze_secs: t.secs(),
        analyze_peak_bytes: sample().peak_bytes,
        ..Default::default()
    };
    stage(LiftStage::Lift);
    let t = Stage::start();
    let lifter = lift::Lifter::new(&a, &x).map_err(|e| format!("lift: {e}"))?;
    let entries = emit::lifted_entries(&a, None);
    let funcs: Vec<_> = emit::par::map(&entries, |&e| lifter.lift(e)).into_iter().flatten().collect();
    r.lifted = funcs.len();
    r.lift_secs = t.secs();
    r.lift_peak_bytes = sample().peak_bytes;
    stage(LiftStage::Plan);
    let t = Stage::start();
    let owners = emit::plan_with(funcs, emit::opt::Passes::DEFAULT);
    r.owners = owners.len();
    r.plan_secs = t.secs();
    r.plan_peak_bytes = sample().peak_bytes;
    stage(LiftStage::Lower);
    let t = Stage::start();
    let out = build(&owners, &opts.module).map_err(|e| e.to_string())?;
    r.lower_secs = t.secs();
    r.lower_peak_bytes = sample().peak_bytes;
    Ok((out, r))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(entry: u32) -> Owner {
        Owner {
            func: ir::IrFunction {
                entry,
                blocks: std::collections::BTreeMap::new(),
                interior_entries: Vec::new(),
                errors: Vec::new(),
            },
            selectors: std::collections::BTreeSet::from([entry]),
            entries: vec![(entry, EntryKind::Function)],
            resumes: vec![entry + 4],
            entry_exits: 0,
            loops: Default::default(),
            opt: emit::opt::Report::default(),
        }
    }

    #[test]
    fn an_empty_module_validates_and_carries_its_sections() {
        let out = build(&[], &Options::default()).unwrap();
        validate(&out.bytes).unwrap();
        assert!(out.registry.owners.is_empty());
    }

    #[test]
    fn a_stubbed_owner_still_makes_a_valid_module() {
        // No blocks: its selector is not a block, so it cannot be lowered.
        let owners = [owner(0x1000), owner(0x2000)];
        assert!(build(&owners, &Options::default()).is_err());
        let out = build(&owners, &Options { lenient: true, ..Default::default() }).unwrap();
        validate(&out.bytes).unwrap();
        assert_eq!(out.stubbed.len(), 2);
        assert_eq!(out.registry.entries, vec![(0x1000, abi::ENTRY_FUNCTION, 0), (0x2000, abi::ENTRY_FUNCTION, 1)]);
        assert_eq!(out.registry.resumes, vec![(0x1004, 0, 0x1004), (0x2004, 1, 0x2004)]);
        let shared = build(&owners, &Options { lenient: true, shared_memory: Some(1024), ..Default::default() }).unwrap();
        validate(&shared.bytes).unwrap();
        let slow = build(&owners, &Options { lenient: true, fast_memory: false, ..Default::default() }).unwrap();
        validate(&slow.bytes).unwrap();
    }

    #[test]
    fn the_sizes_add_up_to_the_module() {
        let owners = [owner(0x1000), owner(0x2000)];
        let out = build(&owners, &Options { lenient: true, ..Default::default() }).unwrap();
        let s = out.sizes;
        assert_eq!(s.code + s.registry + s.strings + s.other, out.bytes.len(), "{s:?}");
        assert!(s.code > 0 && s.registry > 0 && s.largest_body > 0, "{s:?}");
        assert!([0x1000, 0x2000].contains(&s.largest_entry), "{s:?}");
    }

    /// A minimal XBE: `.text` at 0x11000 holding `code` (int3-filled to
    /// 0x100 bytes), and `.rdata` at 0x12000 holding a kernel thunk table
    /// importing KeBugCheck. Synthetic bytes, as recomp's tests make them.
    fn synthetic_xbe(code: &[u8]) -> Vec<u8> {
        const BASE: u32 = 0x10000;
        let mut d = vec![0u8; 0x1200];
        let put = |d: &mut Vec<u8>, o: usize, v: u32| d[o..o + 4].copy_from_slice(&v.to_le_bytes());
        d[..4].copy_from_slice(b"XBEH");
        put(&mut d, 0x104, BASE);
        put(&mut d, 0x108, 0x1000);
        put(&mut d, 0x10C, 0x3000);
        put(&mut d, 0x118, BASE + 0x400);
        put(&mut d, 0x11C, 2);
        put(&mut d, 0x120, BASE + 0x200);
        put(&mut d, 0x128, 0x11000 ^ 0xA8FC_57AB);
        put(&mut d, 0x158, 0x12000 ^ 0x5B6D_40B6);
        for (o, flags, va, raw_at, name_at, name) in [
            (0x200, 0x06, 0x11000, 0x1000, 0x280, &b".text\0"[..]),
            (0x238, 0x02, 0x12000, 0x1100, 0x290, b".rdata\0"),
        ] {
            put(&mut d, o, flags);
            put(&mut d, o + 4, va);
            put(&mut d, o + 8, 0x100);
            put(&mut d, o + 12, raw_at);
            put(&mut d, o + 16, 0x100);
            put(&mut d, o + 20, BASE + name_at as u32);
            d[name_at..name_at + name.len()].copy_from_slice(name);
        }
        d[0x1000..0x1100].fill(0xCC);
        d[0x1000..0x1000 + code.len()].copy_from_slice(code);
        put(&mut d, 0x1100, 0x8000_0000 | 95);
        d
    }

    thread_local! {
        static SEEN: std::cell::RefCell<Vec<LiftStage>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn record(s: LiftStage) {
        SEEN.with(|v| v.borrow_mut().push(s));
    }

    fn lift_seeing(xbe: &[u8]) -> (Result<(Output, LiftReport), String>, Vec<LiftStage>) {
        SEEN.with(|v| v.borrow_mut().clear());
        let opts = LiftOptions {
            module: Options { lenient: true, ..Default::default() },
            on_stage: Some(record),
            ..Default::default()
        };
        let r = lift_xbe(xbe, &opts);
        (r, SEEN.with(|v| v.borrow().clone()))
    }

    #[test]
    fn the_stages_are_numbered_one_to_four_in_order() {
        let n: Vec<u32> = LiftStage::ALL.iter().map(|s| s.number()).collect();
        assert_eq!(n, [1, 2, 3, 4]);
    }

    #[test]
    fn each_stage_is_reported_as_it_starts() {
        // ret
        let (r, seen) = lift_seeing(&synthetic_xbe(&[0xC3]));
        let (out, _) = r.unwrap_or_else(|e| panic!("{e}"));
        validate(&out.bytes).unwrap();
        assert_eq!(seen, LiftStage::ALL);
    }

    #[test]
    fn an_xbe_that_does_not_parse_reports_no_stage() {
        let (r, seen) = lift_seeing(b"not an xbe");
        assert!(r.is_err());
        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn the_x87_imports_are_the_bridge_symbols_in_order() {
        let x87 = &abi::IMPORTS[abi::X87_FIRST..abi::X87_FIRST + abi::X87_COUNT];
        let names: Vec<&str> = x87.iter().map(|i| i.name).collect();
        assert_eq!(names, emit::host::X87_BRIDGE_SYMBOLS.to_vec());
    }
}
