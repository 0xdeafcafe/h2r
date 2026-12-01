//! One owner's IR to one wasm function (docs/recompiler/wasmgen/wasm-tier.md, "How it
//! works"), construct by construct after `crates/recompiler/clif/src/lower.rs`:
//! registers and flags in locals, one shared exit that spills them and
//! writes the transfer, a selector dispatch on entry, polls at loop
//! headers.
//!
//! Wasm has no goto, so the owner's blocks are cases of one dispatch loop:
//! `block $exit (loop $top (block ... (block (br_table label)) case 0 ...)
//! case N-1))`. A local edge sets `label` and branches to `$top`, or falls
//! into the next case; every exit sets the six exit locals and branches to
//! `$exit`. Statement-level structure (`If`, `Repeat`, the cold exits) is
//! wasm `if` and `loop`.
//!
//! Values follow Cranelift's types: an IR value of up to 32 bits is an
//! `i32` holding its type's bits zero-extended (W1 and W8 are 8-bit, as
//! clif's `ty` has them), W64 an `i64`, W80 and W128 a pair of `i64`s.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ir::{
    Addr, Atomic, AtomicOp, BinOp, CastOp, CmpOp, Control, Dest, Expr, Fault, Flag, FlagValue, Gpr, Intrinsic,
    IrFunction, IrInsn, RepKind, Segment, Slice, Stmt, StopReason, Target, Temp, UnOp, Value, Width,
};
use wasm_encoder::{BlockType, Instruction as I, MemArg, ValType};
use wasmgen_abi::{self as abi, cpu, frame, transfer};

/// Why a function could not be lowered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported(pub String);

pub(crate) type R<T> = Result<T, Unsupported>;

pub(crate) fn unsupported<T>(what: impl Into<String>) -> R<T> {
    Err(Unsupported(what.into()))
}

/// What lowering an owner needs to know besides its IR.
pub struct Shape<'a> {
    pub selectors: &'a BTreeSet<u32>,
    pub headers: &'a BTreeSet<u32>,
    /// The module's function entries a call or tail jump may invoke
    /// directly (`wasmgen_abi::direct`). `None` leaves every transfer for
    /// the runner.
    pub functions: Option<&'a HashMap<u32, Callee>>,
    /// The function index of the module's [`fast_access`], when guest
    /// accesses try it first; `None`, every access calls the helpers.
    pub fast: Option<u32>,
}

/// A function entry of the module, as a direct call names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Callee {
    /// Its entry index: its row in the registry's entries, plus one.
    pub entry: u32,
    /// Its owner's handler: an index into the module's table.
    pub owner: u32,
}

/// The module's function indices of the direct-call helpers (`lib.rs`,
/// `direct_enter`, `direct_back` and `direct_lookup`): after the imports,
/// the version export and `h2w_call`.
pub(crate) const F_DIRECT_ENTER: u32 = abi::IMPORTS.len() as u32 + 2;
pub(crate) const F_DIRECT_BACK: u32 = abi::IMPORTS.len() as u32 + 3;
pub(crate) const F_DIRECT_LOOKUP: u32 = abi::IMPORTS.len() as u32 + 4;
/// `dx` at an indirect site: look the exit's target up
/// (`direct_lookup`).
const LOOKUP: i32 = -1;
/// The handler type's index (lib.rs, `T_HANDLER`).
pub(crate) const T_HANDLER: u32 = 0;

/// The module's strings for [`abi::UNSUPPORTED`]: `(mnemonic, detail)` to
/// the mnemonic's id; the detail is the next one.
#[derive(Default)]
pub struct Strings {
    pub ids: HashMap<(String, String), u32>,
    pub list: Vec<String>,
}

impl Strings {
    /// Every `Unsupported` statement of `f`, added once.
    pub fn add(&mut self, f: &IrFunction) {
        fn walk(s: &mut Strings, list: &[Stmt]) {
            for st in list {
                match st {
                    Stmt::Unsupported { mnemonic, detail } => {
                        let key = (sanitize(mnemonic), sanitize(detail));
                        if !s.ids.contains_key(&key) {
                            let id = s.list.len() as u32;
                            s.list.push(key.0.clone());
                            s.list.push(key.1.clone());
                            s.ids.insert(key, id);
                        }
                    }
                    Stmt::If { then, otherwise, .. } => {
                        walk(s, then);
                        walk(s, otherwise);
                    }
                    Stmt::Repeat { body, .. } => walk(s, body),
                    _ => {}
                }
            }
        }
        for b in f.blocks.values() {
            for i in &b.insns {
                walk(self, &i.stmts);
            }
        }
    }
}

/// The bytes clif's `cstring` keeps: printable ASCII and space, else `?`.
pub fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' }).collect()
}

/// A local: a handler parameter, an `i32` or an `i64` (numbered apart,
/// placed when the function is finished).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Loc {
    P(u32),
    A(u32),
    B(u32),
}

const CPU: Loc = Loc::P(0);
const CTX: Loc = Loc::P(1);
const START: Loc = Loc::P(2);

pub(crate) enum Op {
    I(I<'static>),
    Get(Loc),
    Set(Loc),
    Tee(Loc),
}

/// A scalar: a constant or a local.
#[derive(Clone, Copy, Debug)]
pub(crate) enum S {
    C(u64),
    L(Loc),
}

/// A value at Cranelift type `bits` (8, 16, 32, 64 or 128): `lo` alone
/// up to 64 bits, `lo` and `hi` at 128.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Val {
    pub bits: u32,
    pub lo: S,
    pub hi: S,
}

impl Val {
    fn c32(bits: u32, v: u32) -> Val {
        Val { bits, lo: S::C(v as u64), hi: S::C(0) }
    }
}

/// Cranelift's type of an IR width, in bits.
pub(crate) fn tybits(w: Width) -> u32 {
    match w {
        Width::W1 | Width::W8 => 8,
        Width::W16 => 16,
        Width::W32 => 32,
        Width::W64 => 64,
        Width::W80 | Width::W128 => 128,
    }
}

fn mask32(bits: u32) -> u32 {
    if bits >= 32 { u32::MAX } else { (1 << bits) - 1 }
}

/// Index of a flag in the per-flag locals.
fn fi(f: Flag) -> usize {
    match f {
        Flag::Cf => 0,
        Flag::Pf => 1,
        Flag::Af => 2,
        Flag::Zf => 3,
        Flag::Sf => 4,
        Flag::Df => 5,
        Flag::Of => 6,
    }
}

/// EFLAGS bits with a local of their own.
const FLAG_BITS: u32 = 0x0cd5;

/// `label` before the selector dispatch matched.
const BAD: u32 = u32::MAX;

pub fn shim_code(f: Fault) -> (u32, bool) {
    // (H2SHIM code, trap: saved EIP is the next instruction)
    match f {
        Fault::DivideError => (1, false),
        Fault::Breakpoint => (2, true),
        Fault::InvalidOpcode => (3, false),
        Fault::Interrupt(_) => (4, true),
        Fault::Overflow => (5, true),
        Fault::BoundRange => (6, false),
        Fault::GeneralProtection => (7, false),
        Fault::SimdException => (13, false),
        Fault::FpError => (14, false),
    }
}

fn stop_code(r: StopReason) -> u32 {
    match r {
        StopReason::Halt => abi::SHIM_HALT,
        StopReason::UnknownTarget | StopReason::Unsupported => abi::SHIM_UNKNOWN_TARGET,
        StopReason::DescentError => abi::SHIM_DESCENT_ERROR,
        StopReason::Unmodelled => abi::SHIM_UNMODELLED,
    }
}

/// A branch target in the label stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Label {
    /// Around the whole body: a direct call that returned inline enters
    /// the handler again at its continuation.
    Reenter,
    Exit,
    Top,
    Case(usize),
    Other,
}

fn mem(offset: u32, align: u32) -> MemArg {
    MemArg { offset: offset as u64, align, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub(crate) struct Lower<'a> {
    ops: Vec<Op>,
    n32: u32,
    n64: u32,
    /// Instruction-scoped locals, reused from one instruction to the next.
    pool32: Vec<Loc>,
    pool64: Vec<Loc>,
    used32: usize,
    used64: usize,
    labels: Vec<Label>,
    gpr: [Loc; 8],
    flag: [Loc; 7],
    def: [Loc; 7],
    /// EFLAGS bits outside [`FLAG_BITS`], and their defined bits.
    other: Loc,
    other_def: Loc,
    /// The exit's operands: kind, route, target, resume, event, eip.
    x: [Loc; 6],
    label: Loc,
    /// The x87 failure case's operands: status, pc.
    x87_status: Loc,
    x87_pc: Loc,
    /// Guest address to case: IR block starts and interior selectors.
    cases: HashMap<u32, usize>,
    /// Loop header to its poll case, which local edges go through.
    polls: BTreeMap<u32, usize>,
    x87_case: Option<usize>,
    n_cases: usize,
    /// The case being emitted.
    cur: usize,
    pub(crate) temps: HashMap<u32, Val>,
    /// In a `Repeat` body: the flag locals' values when it began, which
    /// every exit from the body restores.
    rep: Vec<[Loc; 16]>,
    strings: &'a Strings,
    /// The direct-call exit's operands: the callee's entry index (0: none,
    /// the exit leaves for the runner) and its owner; the depth the call
    /// took and the kind it returned.
    dx: Loc,
    ox: Loc,
    my: Loc,
    dk: Loc,
    /// Some exit sets `dx`.
    direct_sites: bool,
    selectors: &'a BTreeSet<u32>,
    functions: Option<&'a HashMap<u32, Callee>>,
    /// [`Shape::fast`], and the local holding the frame's view.
    fast: Option<u32>,
    view: Loc,
}

/// Whether `f` makes any x87 helper call (a failure case is needed).
fn uses_x87(f: &IrFunction) -> bool {
    fn walk(list: &[Stmt]) -> bool {
        list.iter().any(|s| match s {
            Stmt::Intrinsic { op: Intrinsic::X87(x), .. } => !matches!(x, ir::x87::X87Op::Mark { .. }),
            Stmt::If { then, otherwise, .. } => walk(then) || walk(otherwise),
            Stmt::Repeat { body, .. } => walk(body),
            _ => false,
        })
    }
    f.blocks.values().flat_map(|b| &b.insns).any(|i| walk(&i.stmts))
}

/// The handler for `f`: its locals and body, ready for the code section.
pub fn function(f: &IrFunction, shape: &Shape<'_>, strings: &Strings) -> R<wasm_encoder::Function> {
    let mut l = Lower {
        ops: Vec::with_capacity(1024),
        n32: 0,
        n64: 0,
        pool32: Vec::new(),
        pool64: Vec::new(),
        used32: 0,
        used64: 0,
        labels: Vec::new(),
        gpr: [Loc::A(0); 8],
        flag: [Loc::A(0); 7],
        def: [Loc::A(0); 7],
        other: Loc::A(0),
        other_def: Loc::A(0),
        x: [Loc::A(0); 6],
        label: Loc::A(0),
        x87_status: Loc::A(0),
        x87_pc: Loc::A(0),
        cases: HashMap::new(),
        polls: BTreeMap::new(),
        x87_case: None,
        n_cases: 0,
        cur: 0,
        temps: HashMap::new(),
        rep: Vec::new(),
        strings,
        dx: Loc::A(0),
        ox: Loc::A(0),
        my: Loc::A(0),
        dk: Loc::A(0),
        direct_sites: false,
        selectors: shape.selectors,
        functions: shape.functions,
        fast: shape.fast,
        view: Loc::A(0),
    };
    l.gpr = std::array::from_fn(|_| l.fixed32());
    l.flag = std::array::from_fn(|_| l.fixed32());
    l.def = std::array::from_fn(|_| l.fixed32());
    l.other = l.fixed32();
    l.other_def = l.fixed32();
    l.x = std::array::from_fn(|_| l.fixed32());
    l.label = l.fixed32();
    l.x87_status = l.fixed32();
    l.x87_pc = l.fixed32();
    l.dx = l.fixed32();
    l.ox = l.fixed32();
    l.my = l.fixed32();
    l.dk = l.fixed32();
    if l.fast.is_some() {
        l.view = l.fixed32();
    }

    // Cases: every IR block, and every selector inside one, in order, so
    // a block runs into its interior selectors by falling through; then
    // the polls and the x87 failure case.
    for blk in f.blocks.values() {
        l.cases.insert(blk.start, l.n_cases);
        l.n_cases += 1;
        for (i, insn) in blk.insns.iter().enumerate() {
            if i > 0 && shape.selectors.contains(&insn.pc) {
                l.cases.insert(insn.pc, l.n_cases);
                l.n_cases += 1;
            }
        }
    }
    for blk in f.blocks.values() {
        if shape.headers.contains(&blk.start) {
            l.polls.insert(blk.start, l.n_cases);
            l.n_cases += 1;
        }
    }
    if uses_x87(f) {
        l.x87_case = Some(l.n_cases);
        l.n_cases += 1;
    }

    l.i(I::Loop(BlockType::Empty));
    l.labels.push(Label::Reenter);
    l.block(Label::Exit);
    l.reload_all();
    if l.fast.is_some() {
        // The runtime's view for this call (0: none), read once.
        l.get(CPU);
        l.i(I::I32Load(mem(frame::VIEW, 2)));
        l.set(l.view);
    }

    // The selector dispatch; a selector for a header enters past its poll.
    let mut keys = Vec::with_capacity(shape.selectors.len());
    for s in shape.selectors {
        let Some(&k) = l.cases.get(s) else { return unsupported(format!("selector {s:#x} is not a block")) };
        keys.push((*s, k));
    }
    l.i(I::I32Const(BAD as i32));
    l.set(l.label);
    l.bsearch(START, &keys, &mut |l, k| {
        l.i(I::I32Const(k as i32));
        l.set(l.label);
        Ok(())
    })?;
    l.get(l.label);
    l.i(I::I32Const(BAD as i32));
    l.i(I::I32Eq);
    l.if_(|l| {
        let ev = l.event(S::L(START), S::L(START), abi::SHIM_BAD_ENTRY, S::L(START));
        l.exit_now(transfer::STOP, transfer::ENTRY, S::C(0), S::C(0), ev, S::L(START));
        Ok(())
    })?;

    l.i(I::Loop(BlockType::Empty));
    l.labels.push(Label::Top);
    for k in (0..l.n_cases).rev() {
        l.block(Label::Case(k));
    }
    l.get(l.label);
    l.i(I::BrTable((0..l.n_cases as u32).collect::<Vec<_>>().into(), 0));

    let mut case = 0;
    for blk in f.blocks.values() {
        for (i, insn) in blk.insns.iter().enumerate() {
            if i == 0 || l.cases.get(&insn.pc).is_some_and(|&c| c != l.cur) {
                l.start_case(case);
                case += 1;
            }
            l.insn(insn, i + 1 == blk.insns.len())?;
        }
    }
    for (&h, &p) in &l.polls.clone() {
        debug_assert_eq!(p, case);
        l.start_case(case);
        case += 1;
        // One load of the context's preempt word; a queued interrupt alone
        // is no reason to leave (the runtime's IRQ_QUEUED).
        l.get(CTX);
        l.i(I::I32Load(mem(abi::ctx::PREEMPT, 2)));
        l.i(I::I32Load(mem(0, 2)));
        l.i(I::I32Const(!abi::IRQ_QUEUED as i32));
        l.i(I::I32And);
        l.if_(|l| {
            l.exit_now(transfer::JUMP, transfer::RESUME, S::C(h as u64), S::C(0), S::C(0), S::C(h as u64));
            Ok(())
        })?;
        let body = l.cases[&h];
        l.goto_case(body);
        l.i(I::Unreachable);
    }
    if let Some(x) = l.x87_case {
        debug_assert_eq!(x, case);
        l.start_case(case);
        l.x87_fail_body();
        l.i(I::Unreachable);
    }
    // The loop, then the exit block.
    l.end();
    l.end();

    // The exit: spill, EIP, the transfer; the kind is the result.
    l.spill_all();
    l.get(CPU);
    l.get(l.x[5]);
    l.i(I::I32Store(mem(cpu::EIP, 2)));
    let t = frame::TRANSFER;
    let stc = |l: &mut Lower, off: u32, v: u32| {
        l.get(CPU);
        l.i(I::I32Const(v as i32));
        l.i(I::I32Store(mem(t + off, 2)));
    };
    stc(&mut l, transfer::ABI_VERSION, abi::H2ABI_VERSION);
    stc(&mut l, transfer::STRUCT_SIZE, transfer::SIZE);
    for (k, off) in [transfer::KIND, transfer::ROUTE, transfer::TARGET_PC, transfer::RESUME_PC, transfer::EVENT_ID]
        .into_iter()
        .enumerate()
    {
        l.get(CPU);
        l.get(l.x[k]);
        l.i(I::I32Store(mem(t + off, 2)));
    }
    if l.direct_sites {
        l.direct_exit();
    }
    l.get(l.x[0]);
    l.i(I::Return);
    l.end();
    l.i(I::Unreachable);
    l.i(I::End);
    Ok(l.finish())
}

/// A handler that only stops: `H2SHIM_UNMODELLED` at its selector, for an
/// owner [`function`] could not lower (`Options::lenient`).
pub fn stub() -> wasm_encoder::Function {
    let mut f = wasm_encoder::Function::new([(1, ValType::I32)]);
    let ev = 3;
    let import = |n: &str| abi::import_index(n).expect("ABI import");
    for i in [
        I::LocalGet(1),
        I::LocalGet(2),
        I::LocalGet(2),
        I::I32Const(abi::SHIM_UNMODELLED as i32),
        I::I32Const(0),
        I::Call(import("h2shim_v1_event")),
        I::LocalSet(ev),
        I::LocalGet(0),
        I::LocalGet(2),
        I::I32Store(mem(cpu::EIP, 2)),
    ] {
        f.instruction(&i);
    }
    let t = frame::TRANSFER;
    for (off, v) in [
        (transfer::ABI_VERSION, abi::H2ABI_VERSION),
        (transfer::STRUCT_SIZE, transfer::SIZE),
        (transfer::KIND, transfer::STOP),
        (transfer::ROUTE, transfer::ENTRY),
        (transfer::TARGET_PC, 0),
        (transfer::RESUME_PC, 0),
    ] {
        f.instruction(&I::LocalGet(0));
        f.instruction(&I::I32Const(v as i32));
        f.instruction(&I::I32Store(mem(t + off, 2)));
    }
    f.instruction(&I::LocalGet(0));
    f.instruction(&I::LocalGet(ev));
    f.instruction(&I::I32Store(mem(t + transfer::EVENT_ID, 2)));
    f.instruction(&I::I32Const(transfer::STOP as i32));
    f.instruction(&I::End);
    f
}

/// The module's fast-memory access, `(view, addr, need, last) -> host`:
/// the host address (an offset into the shared memory) at which a guest
/// access of `addr` may be made in place, or 0 when the helper must make
/// it (`wasmgen_abi::fastmem` has the rules). `need` is the permission bit
/// (`READ` or `WRITE`), `last` is `4096 - n` for an access of `n` bytes.
/// A non-zero answer has counted the access and, for a write while the
/// write watch is on, marked its physical page dirty, as `H2_HELD_TRY`
/// in `h2fastmem.h` does; 0 has changed nothing. Every site passes
/// constants for `need` and `last`, so an engine that inlines it folds
/// them.
pub fn fast_access() -> wasm_encoder::Function {
    use abi::fastmem as fm;
    // Parameters: view 0, addr 1, need 2, last 3. Locals: memory 4, the
    // page entry 5, physical 6, a scratch i32 7; the count 8, a dirty bit 9.
    let (view, addr, need, last) = (0, 1, 2, 3);
    let (m, e, phys, t, count, bit) = (4, 5, 6, 7, 8, 9);
    let mut f = wasm_encoder::Function::new([(4, ValType::I32), (2, ValType::I64)]);
    let mut i = |x: I<'static>| {
        f.instruction(&x);
    };
    let none = |i: &mut dyn FnMut(I<'static>)| {
        i(I::If(BlockType::Empty));
        i(I::I32Const(0));
        i(I::Return);
        i(I::End);
    };
    // No view.
    i(I::LocalGet(view));
    i(I::I32Eqz);
    none(&mut i);
    // A span past its page.
    i(I::LocalGet(addr));
    i(I::I32Const(0xfff));
    i(I::I32And);
    i(I::LocalGet(last));
    i(I::I32GtU);
    none(&mut i);
    // No page table yet.
    i(I::LocalGet(view));
    i(I::I32Load(mem(fm::VIEW_MEMORY, 2)));
    i(I::LocalTee(m));
    i(I::I32Load(mem(fm::PAGES, 2)));
    i(I::LocalTee(e));
    i(I::I32Eqz);
    none(&mut i);
    // The page's entry: the permission, then a physical page in RAM.
    i(I::LocalGet(e));
    i(I::LocalGet(addr));
    i(I::I32Const(12));
    i(I::I32ShrU);
    i(I::I32Const(fm::PAGE_SIZE.trailing_zeros() as i32));
    i(I::I32Shl);
    i(I::I32Add);
    i(I::LocalTee(e));
    i(I::I32Load(mem(fm::PAGE_PERMISSIONS, 2)));
    i(I::LocalGet(need));
    i(I::I32And);
    i(I::I32Eqz);
    none(&mut i);
    i(I::LocalGet(e));
    i(I::I32Load(mem(fm::PAGE_PHYSICAL, 2)));
    i(I::LocalTee(phys));
    i(I::I32Const((fm::RAM_SIZE - 4096) as i32));
    i(I::I32GtU);
    none(&mut i);
    // Count it: the slice expires at the access that reaches the budget
    // (`h2_view_spend` with n = 1).
    i(I::LocalGet(view));
    i(I::LocalGet(view));
    i(I::I64Load(mem(fm::VIEW_ACCESSES, 3)));
    i(I::I64Const(1));
    i(I::I64Add);
    i(I::LocalTee(count));
    i(I::I64Store(mem(fm::VIEW_ACCESSES, 3)));
    i(I::LocalGet(count));
    i(I::LocalGet(view));
    i(I::I64Load(mem(fm::VIEW_BUDGET, 3)));
    i(I::I64Eq);
    i(I::If(BlockType::Empty));
    i(I::LocalGet(view));
    i(I::I32Load(mem(fm::VIEW_PREEMPT, 2)));
    i(I::LocalTee(t));
    i(I::LocalGet(t));
    i(I::I32Load(mem(0, 2)));
    i(I::I32Const(fm::SLICE as i32));
    i(I::I32Or);
    i(I::I32Store(mem(0, 2)));
    i(I::End);
    // A write while the watch is on marks its physical page
    // (`h2_mark_dirty`): the bit, and the words the drain walks.
    const _: () = assert!(abi::fastmem::WRITE == 2);
    i(I::LocalGet(need));
    i(I::I32Const(1));
    i(I::I32ShrU);
    i(I::LocalGet(m));
    i(I::I32Load(mem(fm::WATCHING, 2)));
    i(I::I32And);
    i(I::I32Const(1));
    i(I::I32And);
    i(I::If(BlockType::Empty));
    {
        // t = the word's address, bit = its bit.
        i(I::LocalGet(phys));
        i(I::I32Const(18));
        i(I::I32ShrU);
        i(I::LocalTee(t));
        i(I::I32Const(3));
        i(I::I32Shl);
        i(I::LocalGet(m));
        i(I::I32Add);
        i(I::LocalSet(e));
        i(I::I64Const(1));
        i(I::LocalGet(phys));
        i(I::I32Const(12));
        i(I::I32ShrU);
        i(I::I64ExtendI32U);
        i(I::I64Shl);
        i(I::LocalTee(bit));
        i(I::LocalGet(e));
        i(I::I64Load(mem(fm::DIRTY, 3)));
        i(I::I64And);
        i(I::I64Eqz);
        i(I::If(BlockType::Empty));
        i(I::LocalGet(e));
        i(I::LocalGet(e));
        i(I::I64Load(mem(fm::DIRTY, 3)));
        i(I::LocalGet(bit));
        i(I::I64Or);
        i(I::I64Store(mem(fm::DIRTY, 3)));
        // lo = min(lo, word); hi = max(hi, word + 1)
        i(I::LocalGet(t));
        i(I::LocalGet(m));
        i(I::I32Load(mem(fm::DIRTY_LO, 2)));
        i(I::I32LtU);
        i(I::If(BlockType::Empty));
        i(I::LocalGet(m));
        i(I::LocalGet(t));
        i(I::I32Store(mem(fm::DIRTY_LO, 2)));
        i(I::End);
        i(I::LocalGet(t));
        i(I::I32Const(1));
        i(I::I32Add);
        i(I::LocalTee(t));
        i(I::LocalGet(m));
        i(I::I32Load(mem(fm::DIRTY_HI, 2)));
        i(I::I32GtU);
        i(I::If(BlockType::Empty));
        i(I::LocalGet(m));
        i(I::LocalGet(t));
        i(I::I32Store(mem(fm::DIRTY_HI, 2)));
        i(I::End);
        i(I::End);
    }
    i(I::End);
    // ram + physical + the offset in the page.
    i(I::LocalGet(m));
    i(I::I32Load(mem(fm::RAM, 2)));
    i(I::LocalGet(phys));
    i(I::I32Add);
    i(I::LocalGet(addr));
    i(I::I32Const(0xfff));
    i(I::I32And);
    i(I::I32Add);
    i(I::End);
    f
}

impl Lower<'_> {
    // ---- emission ------------------------------------------------------

    fn finish(self) -> wasm_encoder::Function {
        let (n32, n64) = (self.n32, self.n64);
        let mut locals = Vec::new();
        if n32 > 0 {
            locals.push((n32, ValType::I32));
        }
        if n64 > 0 {
            locals.push((n64, ValType::I64));
        }
        let mut f = wasm_encoder::Function::new(locals);
        let idx = |l: Loc| match l {
            Loc::P(i) => i,
            Loc::A(i) => 3 + i,
            Loc::B(i) => 3 + n32 + i,
        };
        for op in self.ops {
            match op {
                Op::I(i) => f.instruction(&i),
                Op::Get(l) => f.instruction(&I::LocalGet(idx(l))),
                Op::Set(l) => f.instruction(&I::LocalSet(idx(l))),
                Op::Tee(l) => f.instruction(&I::LocalTee(idx(l))),
            };
        }
        f
    }

    pub(crate) fn i(&mut self, i: I<'static>) {
        self.ops.push(Op::I(i));
    }

    pub(crate) fn get(&mut self, l: Loc) {
        self.ops.push(Op::Get(l));
    }

    pub(crate) fn set(&mut self, l: Loc) {
        self.ops.push(Op::Set(l));
    }

    fn tee(&mut self, l: Loc) {
        self.ops.push(Op::Tee(l));
    }

    fn fixed32(&mut self) -> Loc {
        self.n32 += 1;
        Loc::A(self.n32 - 1)
    }

    fn fixed64(&mut self) -> Loc {
        self.n64 += 1;
        Loc::B(self.n64 - 1)
    }

    /// A fresh instruction-scoped `i32` local.
    pub(crate) fn t32(&mut self) -> Loc {
        if self.used32 == self.pool32.len() {
            let l = self.fixed32();
            self.pool32.push(l);
        }
        self.used32 += 1;
        self.pool32[self.used32 - 1]
    }

    /// A fresh instruction-scoped `i64` local.
    pub(crate) fn t64(&mut self) -> Loc {
        if self.used64 == self.pool64.len() {
            let l = self.fixed64();
            self.pool64.push(l);
        }
        self.used64 += 1;
        self.pool64[self.used64 - 1]
    }

    fn block(&mut self, l: Label) {
        self.i(I::Block(BlockType::Empty));
        self.labels.push(l);
    }

    fn end(&mut self) {
        self.i(I::End);
        self.labels.pop();
    }

    fn depth(&self, l: Label) -> u32 {
        let p = self.labels.iter().rposition(|x| *x == l).expect("label in scope");
        (self.labels.len() - 1 - p) as u32
    }

    /// Close the block before case `k`: what follows is its code.
    fn start_case(&mut self, k: usize) {
        debug_assert_eq!(self.labels.last(), Some(&Label::Case(k)));
        self.end();
        self.cur = k;
    }

    /// At a case's own level, where falling off the end runs the next case.
    fn at_case_level(&self) -> bool {
        match self.labels.last() {
            Some(Label::Case(k)) => *k == self.cur + 1,
            Some(Label::Top) => self.cur + 1 == self.n_cases,
            _ => false,
        }
    }

    /// `if` on the `i32` on the stack, with `body` inside.
    pub(crate) fn if_(&mut self, body: impl FnOnce(&mut Self) -> R<()>) -> R<()> {
        self.i(I::If(BlockType::Empty));
        self.labels.push(Label::Other);
        body(self)?;
        self.end();
        Ok(())
    }

    fn if_else(&mut self, then: impl FnOnce(&mut Self) -> R<()>, otherwise: impl FnOnce(&mut Self) -> R<()>) -> R<()> {
        self.i(I::If(BlockType::Empty));
        self.labels.push(Label::Other);
        then(self)?;
        self.i(I::Else);
        otherwise(self)?;
        self.end();
        Ok(())
    }

    /// Run `leaf(index)` where `key` (an `i32`) equals `keys[i].0`, through a
    /// binary search over the sorted `keys`; falls out when none does.
    fn bsearch(
        &mut self,
        key: Loc,
        keys: &[(u32, usize)],
        leaf: &mut dyn FnMut(&mut Self, usize) -> R<()>,
    ) -> R<()> {
        if keys.len() <= 3 {
            for &(k, v) in keys {
                self.get(key);
                self.i(I::I32Const(k as i32));
                self.i(I::I32Eq);
                self.if_(|l| leaf(l, v))?;
            }
            return Ok(());
        }
        let mid = keys.len() / 2;
        self.get(key);
        self.i(I::I32Const(keys[mid].0 as i32));
        self.i(I::I32LtU);
        let (lo, hi) = keys.split_at(mid);
        self.i(I::If(BlockType::Empty));
        self.labels.push(Label::Other);
        self.bsearch(key, lo, leaf)?;
        self.i(I::Else);
        self.bsearch(key, hi, leaf)?;
        self.end();
        Ok(())
    }

    // ---- values ------------------------------------------------------

    pub(crate) fn push32(&mut self, s: S) {
        match s {
            S::C(c) => self.i(I::I32Const(c as u32 as i32)),
            S::L(l) => self.get(l),
        }
    }

    pub(crate) fn push64(&mut self, s: S) {
        match s {
            S::C(c) => self.i(I::I64Const(c as i64)),
            S::L(l) => self.get(l),
        }
    }

    /// The `i32` on the stack as a value of `bits`.
    pub(crate) fn def32(&mut self, bits: u32) -> Val {
        let l = self.t32();
        self.set(l);
        Val { bits, lo: S::L(l), hi: S::C(0) }
    }

    /// The `i64` on the stack.
    pub(crate) fn def64(&mut self) -> Val {
        let l = self.t64();
        self.set(l);
        Val { bits: 64, lo: S::L(l), hi: S::C(0) }
    }

    /// The `lo`, `hi` pair on the stack (`hi` on top) as a 128-bit value.
    fn def128(&mut self) -> Val {
        let (lo, hi) = (self.t64(), self.t64());
        self.set(hi);
        self.set(lo);
        Val { bits: 128, lo: S::L(lo), hi: S::L(hi) }
    }

    /// A constant of Cranelift type `bits`, masked as `iconst` masks it.
    fn konst(bits: u32, v: u128) -> Val {
        match bits {
            128 => Val { bits, lo: S::C(v as u64), hi: S::C((v >> 64) as u64) },
            64 => Val { bits, lo: S::C(v as u64), hi: S::C(0) },
            b => Val::c32(b, v as u32 & mask32(b)),
        }
    }

    pub(crate) fn val(&mut self, v: &Value) -> R<Val> {
        match v {
            Value::Const { width, bits } => Ok(Self::konst(tybits(*width), *bits)),
            Value::Temp(t) => match self.temps.get(&t.id) {
                Some(v) => Ok(*v),
                None => unsupported(format!("temp t{} used before definition", t.id)),
            },
        }
    }

    pub(crate) fn set_temp(&mut self, t: Temp, v: Val) {
        self.temps.insert(t.id, v);
    }

    /// `v` as an `i32` (zero-extended, or the low 32 bits of a wider value).
    pub(crate) fn as32(&mut self, v: Val) -> S {
        match v.bits {
            b if b <= 32 => v.lo,
            _ => {
                if let S::C(c) = v.lo {
                    return S::C(c as u32 as u64);
                }
                self.push64(v.lo);
                self.i(I::I32WrapI64);
                let l = self.t32();
                self.set(l);
                S::L(l)
            }
        }
    }

    /// `v` as an `i64`, zero-extended (`uextend` to `i64`), or its low half.
    pub(crate) fn as64(&mut self, v: Val) -> S {
        match v.bits {
            b if b <= 32 => {
                if let S::C(c) = v.lo {
                    return S::C(c);
                }
                self.push32(v.lo);
                self.i(I::I64ExtendI32U);
                let l = self.t64();
                self.set(l);
                S::L(l)
            }
            _ => v.lo,
        }
    }

    /// Mask the `i32` on the stack to `bits`.
    fn mask_top(&mut self, bits: u32) {
        if bits < 32 {
            self.i(I::I32Const(mask32(bits) as i32));
            self.i(I::I32And);
        }
    }

    /// Sign-extend the `i32` on the stack from `bits`.
    fn sext_top(&mut self, bits: u32) {
        match bits {
            8 => self.i(I::I32Extend8S),
            16 => self.i(I::I32Extend16S),
            32 => {}
            b => {
                self.i(I::I32Const(32 - b as i32));
                self.i(I::I32Shl);
                self.i(I::I32Const(32 - b as i32));
                self.i(I::I32ShrS);
            }
        }
    }

    /// Mask a computed value to `w`'s significant bits (W1, W80).
    fn fix(&mut self, w: Width, v: Val) -> Val {
        match w {
            Width::W1 => {
                self.push32(v.lo);
                self.i(I::I32Const(1));
                self.i(I::I32And);
                self.def32(v.bits)
            }
            Width::W80 => {
                self.push64(v.hi);
                self.i(I::I64Const(0xffff));
                self.i(I::I64And);
                let h = self.t64();
                self.set(h);
                Val { bits: 128, lo: v.lo, hi: S::L(h) }
            }
            _ => v,
        }
    }

    // ---- calls and frame access ---------------------------------------

    /// Call the import `name` with the values on the stack.
    pub(crate) fn call(&mut self, name: &str) {
        let i = abi::import_index(name).unwrap_or_else(|| panic!("{name}: not in the wasm tier's imports"));
        self.i(I::Call(i));
    }

    /// Push `cpu + off`.
    pub(crate) fn cpu_addr(&mut self, off: u32) {
        self.get(CPU);
        if off != 0 {
            self.i(I::I32Const(off as i32));
            self.i(I::I32Add);
        }
    }

    /// Push the frame scratch's address plus `off`.
    pub(crate) fn slot_addr(&mut self, off: u32) {
        self.cpu_addr(frame::SCRATCH + off);
    }

    pub(crate) fn ctx(&mut self) {
        self.get(CTX);
    }

    /// Load a `CpuAbi` field of type `bits` (16 is zero-extended).
    pub(crate) fn load_cpu(&mut self, bits: u32, off: u32) -> Val {
        self.get(CPU);
        match bits {
            8 => {
                self.i(I::I32Load8U(mem(off, 0)));
                self.def32(8)
            }
            16 => {
                self.i(I::I32Load16U(mem(off, 1)));
                self.def32(16)
            }
            32 => {
                self.i(I::I32Load(mem(off, 2)));
                self.def32(32)
            }
            64 => {
                self.i(I::I64Load(mem(off, 2)));
                self.def64()
            }
            _ => {
                self.i(I::I64Load(mem(off, 2)));
                self.get(CPU);
                self.i(I::I64Load(mem(off + 8, 2)));
                self.def128()
            }
        }
    }

    /// Store `v` (its type's bytes) at `cpu + off`.
    pub(crate) fn store_cpu(&mut self, off: u32, v: Val) {
        self.get(CPU);
        match v.bits {
            8 => {
                self.push32(v.lo);
                self.i(I::I32Store8(mem(off, 0)));
            }
            16 => {
                self.push32(v.lo);
                self.i(I::I32Store16(mem(off, 1)));
            }
            32 => {
                self.push32(v.lo);
                self.i(I::I32Store(mem(off, 2)));
            }
            64 => {
                self.push64(v.lo);
                self.i(I::I64Store(mem(off, 2)));
            }
            _ => {
                self.push64(v.lo);
                self.i(I::I64Store(mem(off, 2)));
                self.get(CPU);
                self.push64(v.hi);
                self.i(I::I64Store(mem(off + 8, 2)));
            }
        }
    }

    pub(crate) fn store_cpu32(&mut self, off: u32, v: S) {
        self.store_cpu(off, Val { bits: 32, lo: v, hi: S::C(0) });
    }

    pub(crate) fn slot_store(&mut self, off: u32, v: Val) {
        self.store_cpu(frame::SCRATCH + off, v);
    }

    pub(crate) fn slot_load(&mut self, bits: u32, off: u32) -> Val {
        self.load_cpu(bits, frame::SCRATCH + off)
    }

    /// The `i32` on the stack in a fresh local.
    pub(crate) fn hold(&mut self) -> S {
        let l = self.t32();
        self.set(l);
        S::L(l)
    }

    /// `h2shim_v1_event(ctx, pc, saved, code, arg)`, its id in a local.
    pub(crate) fn event(&mut self, pc: S, saved: S, code: u32, arg: S) -> S {
        self.ctx();
        self.push32(pc);
        self.push32(saved);
        self.i(I::I32Const(code as i32));
        self.push32(arg);
        self.call("h2shim_v1_event");
        self.hold()
    }

    /// Leave through the exit (code after it is unreachable).
    pub(crate) fn exit_now(&mut self, kind: u32, route: u32, target: S, resume: S, event: S, eip: S) {
        self.restore_rep();
        for (k, v) in [S::C(kind as u64), S::C(route as u64), target, resume, event, eip].into_iter().enumerate() {
            self.push32(v);
            self.set(self.x[k]);
        }
        let d = self.depth(Label::Exit);
        self.i(I::Br(d));
    }

    /// Run `body` (which must leave) when the `i32` `cond` is non-zero.
    pub(crate) fn if_leave(&mut self, cond: S, body: impl FnOnce(&mut Self)) {
        self.push32(cond);
        self.if_(|l| {
            body(l);
            Ok(())
        })
        .expect("if_leave bodies do not fail");
    }

    fn restore_rep(&mut self) {
        if let Some(saved) = self.rep.last().copied() {
            for i in 0..7 {
                self.get(saved[i]);
                self.set(self.flag[i]);
                self.get(saved[7 + i]);
                self.set(self.def[i]);
            }
            self.get(saved[14]);
            self.set(self.other);
            self.get(saved[15]);
            self.set(self.other_def);
        }
    }

    /// A guest exception at `insn`: event, then FAULT with EIP = pc.
    pub(crate) fn raise(&mut self, f: Fault, insn: &IrInsn) {
        let (code, trap) = shim_code(f);
        let arg = match f {
            Fault::Interrupt(v) => S::C(v as u64),
            Fault::FpError => self.load_cpu(16, cpu::X87_STATUS).lo,
            _ => S::C(0),
        };
        let saved = if trap { insn.next_pc() } else { insn.pc };
        let ev = self.event(S::C(insn.pc as u64), S::C(saved as u64), code, arg);
        self.exit_now(transfer::FAULT, transfer::ENTRY, S::C(0), S::C(0), ev, S::C(insn.pc as u64));
    }

    fn halt(&mut self, pc: u32, code: u32, arg: S) {
        let ev = self.event(S::C(pc as u64), S::C(pc as u64), code, arg);
        self.exit_now(transfer::STOP, transfer::ENTRY, S::C(0), S::C(0), ev, S::C(pc as u64));
    }

    // ---- architectural state -------------------------------------------

    /// Locals from `CpuAbi`.
    pub(crate) fn reload_all(&mut self) {
        for g in 0..8 {
            self.get(CPU);
            self.i(I::I32Load(mem(cpu::GPR + 4 * g as u32, 2)));
            self.set(self.gpr[g]);
        }
        let fl = self.t32();
        let fd = self.t32();
        self.get(CPU);
        self.i(I::I32Load(mem(cpu::EFLAGS, 2)));
        self.set(fl);
        self.get(CPU);
        self.i(I::I32Load(mem(cpu::EFLAGS_DEFINED, 2)));
        self.set(fd);
        for f in Flag::ALL {
            let i = fi(f);
            let bit = f.eflags_bit() as i32;
            for (var, word) in [(self.flag[i], fl), (self.def[i], fd)] {
                self.get(word);
                self.i(I::I32Const(bit));
                self.i(I::I32ShrU);
                self.i(I::I32Const(1));
                self.i(I::I32And);
                self.set(var);
            }
        }
        for (var, word) in [(self.other, fl), (self.other_def, fd)] {
            self.get(word);
            self.i(I::I32Const(!FLAG_BITS as i32));
            self.i(I::I32And);
            self.set(var);
        }
        self.used32 -= 2;
    }

    /// Push EFLAGS (with bit 1 set) and the defined mask, from the locals.
    fn push_eflags(&mut self, defined: bool) {
        let (vars, base) = if defined { (self.def, self.other_def) } else { (self.flag, self.other) };
        self.get(base);
        for f in Flag::ALL {
            self.get(vars[fi(f)]);
            self.i(I::I32Const(f.eflags_bit() as i32));
            self.i(I::I32Shl);
            self.i(I::I32Or);
        }
        if !defined {
            self.i(I::I32Const(2));
            self.i(I::I32Or);
        }
    }

    /// Locals to `CpuAbi`.
    pub(crate) fn spill_all(&mut self) {
        for g in 0..8 {
            self.get(CPU);
            self.get(self.gpr[g]);
            self.i(I::I32Store(mem(cpu::GPR + 4 * g as u32, 2)));
        }
        self.get(CPU);
        self.push_eflags(false);
        self.i(I::I32Store(mem(cpu::EFLAGS, 2)));
        self.get(CPU);
        self.push_eflags(true);
        self.i(I::I32Store(mem(cpu::EFLAGS_DEFINED, 2)));
    }

    fn read_reg(&mut self, g: Gpr, s: Slice) -> Val {
        self.get(self.gpr[g.index()]);
        match s {
            Slice::Full => self.def32(32),
            Slice::Low16 => {
                self.mask_top(16);
                self.def32(16)
            }
            Slice::Low8 => {
                self.mask_top(8);
                self.def32(8)
            }
            Slice::High8 => {
                self.i(I::I32Const(8));
                self.i(I::I32ShrU);
                self.mask_top(8);
                self.def32(8)
            }
        }
    }

    pub(crate) fn write_reg(&mut self, g: Gpr, s: Slice, v: Val) {
        let var = self.gpr[g.index()];
        let v32 = self.as32(v);
        match s {
            Slice::Full => self.push32(v32),
            _ => {
                let (keep, low_mask, shift) = match s {
                    Slice::Low16 => (0xffff_0000u32, 0xffffu32, 0),
                    Slice::Low8 => (0xffff_ff00, 0xff, 0),
                    Slice::High8 => (0xffff_00ff, 0xff, 8),
                    Slice::Full => unreachable!(),
                };
                self.get(var);
                self.i(I::I32Const(keep as i32));
                self.i(I::I32And);
                self.push32(v32);
                self.i(I::I32Const(low_mask as i32));
                self.i(I::I32And);
                if shift != 0 {
                    self.i(I::I32Const(shift));
                    self.i(I::I32Shl);
                }
                self.i(I::I32Or);
            }
        }
        self.set(var);
    }

    fn write_flag(&mut self, f: Flag, v: Option<Val>) {
        let i = fi(f);
        let (v, d) = match v {
            Some(v) => (self.as32(v), 1),
            None => (S::C(0), 0),
        };
        self.push32(v);
        self.set(self.flag[i]);
        self.i(I::I32Const(d));
        self.set(self.def[i]);
    }

    fn write_eflags(&mut self, value: Val, mask: u32) {
        let value = self.as32(value);
        for f in Flag::ALL {
            if mask & (1 << f.eflags_bit()) != 0 {
                self.push32(value);
                self.i(I::I32Const(f.eflags_bit() as i32));
                self.i(I::I32ShrU);
                self.i(I::I32Const(1));
                self.i(I::I32And);
                let s = self.def32(8);
                self.write_flag(f, Some(s));
            }
        }
        let m = mask & !FLAG_BITS;
        if m != 0 {
            self.get(self.other);
            self.i(I::I32Const(!m as i32));
            self.i(I::I32And);
            self.push32(value);
            self.i(I::I32Const(m as i32));
            self.i(I::I32And);
            self.i(I::I32Or);
            self.set(self.other);
            self.get(self.other_def);
            self.i(I::I32Const(m as i32));
            self.i(I::I32Or);
            self.set(self.other_def);
        }
    }

    /// The flag locals' values, copied (for a `Repeat`'s restore).
    fn save_flags(&mut self) -> [Loc; 16] {
        let mut saved = [Loc::A(0); 16];
        for (k, s) in saved.iter_mut().enumerate() {
            let src = match k {
                0..7 => self.flag[k],
                7..14 => self.def[k - 7],
                14 => self.other,
                _ => self.other_def,
            };
            *s = self.t32();
            self.get(src);
            self.set(*s);
        }
        saved
    }

    fn addr(&mut self, a: &Addr) -> R<S> {
        let off = self.val(&a.offset)?;
        let off = self.as32(off);
        Ok(match a.seg {
            Segment::Flat => off,
            Segment::Fs => {
                self.get(CPU);
                self.i(I::I32Load(mem(cpu::FS_BASE, 2)));
                self.push32(off);
                self.i(I::I32Add);
                self.hold()
            }
        })
    }

    // ---- expressions ---------------------------------------------------

    fn expr(&mut self, dst: Temp, e: &Expr) -> R<Val> {
        let w = dst.width;
        let tb = tybits(w);
        Ok(match e {
            Expr::Unary { op, a } => {
                let x = self.val(a)?;
                let aw = a.width();
                match op {
                    UnOp::Not => {
                        let r = self.not(x);
                        self.fix(w, r)
                    }
                    UnOp::Neg => {
                        let z = Self::konst(x.bits, 0);
                        let r = self.add_sub(z, x, true);
                        self.fix(w, r)
                    }
                    UnOp::Parity => {
                        let x8 = self.as32(x);
                        self.push32(x8);
                        self.mask_top(8);
                        self.i(I::I32Popcnt);
                        self.i(I::I32Const(1));
                        self.i(I::I32Xor);
                        self.i(I::I32Const(1));
                        self.i(I::I32And);
                        self.def32(8)
                    }
                    UnOp::Ctz | UnOp::Clz => {
                        let ctz = *op == UnOp::Ctz;
                        match x.bits {
                            64 => {
                                self.push64(x.lo);
                                self.i(if ctz { I::I64Ctz } else { I::I64Clz });
                                self.def64()
                            }
                            128 => return unsupported("128-bit ctz/clz"),
                            b => {
                                self.push32(x.lo);
                                if ctz {
                                    if b < 32 {
                                        self.i(I::I32Const(1 << b));
                                        self.i(I::I32Or);
                                    }
                                    self.i(I::I32Ctz);
                                } else {
                                    self.i(I::I32Clz);
                                    if b < 32 {
                                        self.i(I::I32Const(32 - b as i32));
                                        self.i(I::I32Sub);
                                    }
                                }
                                self.def32(b)
                            }
                        }
                    }
                    UnOp::Bswap => match aw {
                        Width::W8 | Width::W1 => x,
                        Width::W16 | Width::W32 => {
                            self.push32(x.lo);
                            self.bswap32();
                            if aw == Width::W16 {
                                self.i(I::I32Const(16));
                                self.i(I::I32ShrU);
                            }
                            self.def32(x.bits)
                        }
                        Width::W64 => {
                            self.bswap64(x.lo);
                            self.def64()
                        }
                        Width::W128 => {
                            // Each half swapped, then the halves.
                            self.bswap64(x.hi);
                            self.bswap64(x.lo);
                            self.def128()
                        }
                        Width::W80 => return unsupported("bswap of an 80-bit value"),
                    },
                }
            }
            Expr::Binary { op, a, b } => {
                let x = self.val(a)?;
                let y = self.val(b)?;
                let bits = a.width().bits();
                match op {
                    BinOp::Add | BinOp::Sub => {
                        let r = self.add_sub(x, y, *op == BinOp::Sub);
                        self.fix(w, r)
                    }
                    BinOp::Mul => {
                        let r = match x.bits {
                            128 => return unsupported("128-bit multiply"),
                            64 => {
                                self.push64(x.lo);
                                self.push64(y.lo);
                                self.i(I::I64Mul);
                                self.def64()
                            }
                            b => {
                                self.push32(x.lo);
                                self.push32(y.lo);
                                self.i(I::I32Mul);
                                self.mask_top(b);
                                self.def32(b)
                            }
                        };
                        self.fix(w, r)
                    }
                    BinOp::And | BinOp::Or | BinOp::Xor => self.bitwise(*op, x, y),
                    BinOp::Shl | BinOp::Shr => {
                        let big = self.ge_const(y, bits);
                        let r = self.shift(x, y, if *op == BinOp::Shl { Sh::Shl } else { Sh::ShrU });
                        let z = Self::konst(x.bits, 0);
                        let r = self.select(big, z, r);
                        self.fix(w, r)
                    }
                    BinOp::Sar => {
                        let big = self.ge_const(y, bits);
                        let top = Self::konst(y.bits, bits as u128 - 1);
                        let k = self.select(big, top, y);
                        if w == Width::W80 {
                            return unsupported("80-bit arithmetic shift");
                        }
                        self.shift(x, k, Sh::ShrS)
                    }
                    BinOp::Rol | BinOp::Ror => {
                        if !bits.is_power_of_two() || bits < 8 {
                            return unsupported(format!("rotate at {bits} bits"));
                        }
                        self.rotate(x, y, *op == BinOp::Rol)?
                    }
                    BinOp::Udiv | BinOp::Urem | BinOp::Sdiv | BinOp::Srem => {
                        if x.bits == 128 {
                            return unsupported("128-bit division");
                        }
                        self.div(*op, x, y)
                    }
                }
            }
            Expr::Compare { op, a, b } => {
                let x = self.val(a)?;
                let y = self.val(b)?;
                if a.width() == Width::W1 && matches!(op, CmpOp::Slt | CmpOp::Sle) {
                    return unsupported("signed compare of W1 values");
                }
                self.compare(*op, x, y);
                self.def32(8)
            }
            Expr::Cast { op, a } => {
                let x = self.val(a)?;
                let aw = a.width();
                let ab = tybits(aw);
                match op {
                    CastOp::Zext => {
                        if ab == tb {
                            x
                        } else {
                            self.zext(x, tb)
                        }
                    }
                    CastOp::Sext => {
                        if aw == Width::W1 {
                            let z = Self::konst(8, 0);
                            let n = self.add_sub(z, x, true);
                            if tb == 8 { n } else { self.sext(n, tb) }
                        } else if aw == Width::W80 {
                            // From bit 79 into the pair.
                            self.push64(x.lo);
                            self.push64(x.hi);
                            self.i(I::I64Const(48));
                            self.i(I::I64Shl);
                            self.i(I::I64Const(48));
                            self.i(I::I64ShrS);
                            self.def128()
                        } else if ab == tb {
                            x
                        } else {
                            let r = self.sext(x, tb);
                            self.fix(w, r)
                        }
                    }
                    CastOp::Trunc => {
                        let r = if ab == tb { x } else { self.trunc(x, tb) };
                        self.fix(w, r)
                    }
                }
            }
            Expr::Select { cond, a, b } => {
                let c = self.val(cond)?;
                let x = self.val(a)?;
                let y = self.val(b)?;
                self.select(c, x, y)
            }
        })
    }

    /// Byte-swap the `i32` on the stack.
    fn bswap32(&mut self) {
        let t = self.t32();
        self.set(t);
        // (x >> 24) | ((x >> 8) & 0xff00) | ((x << 8) & 0xff0000) | (x << 24)
        self.get(t);
        self.i(I::I32Const(24));
        self.i(I::I32ShrU);
        self.get(t);
        self.i(I::I32Const(8));
        self.i(I::I32ShrU);
        self.i(I::I32Const(0xff00));
        self.i(I::I32And);
        self.i(I::I32Or);
        self.get(t);
        self.i(I::I32Const(8));
        self.i(I::I32Shl);
        self.i(I::I32Const(0x00ff_0000));
        self.i(I::I32And);
        self.i(I::I32Or);
        self.get(t);
        self.i(I::I32Const(24));
        self.i(I::I32Shl);
        self.i(I::I32Or);
    }

    /// Push `x` (an `i64`) byte-swapped.
    fn bswap64(&mut self, x: S) {
        // Low word swapped into the high half, high word into the low.
        self.push64(x);
        self.i(I::I32WrapI64);
        self.bswap32();
        self.i(I::I64ExtendI32U);
        self.i(I::I64Const(32));
        self.i(I::I64Shl);
        self.push64(x);
        self.i(I::I64Const(32));
        self.i(I::I64ShrU);
        self.i(I::I32WrapI64);
        self.bswap32();
        self.i(I::I64ExtendI32U);
        self.i(I::I64Or);
    }

    fn not(&mut self, x: Val) -> Val {
        match x.bits {
            128 => {
                self.push64(x.lo);
                self.i(I::I64Const(-1));
                self.i(I::I64Xor);
                self.push64(x.hi);
                self.i(I::I64Const(-1));
                self.i(I::I64Xor);
                self.def128()
            }
            64 => {
                self.push64(x.lo);
                self.i(I::I64Const(-1));
                self.i(I::I64Xor);
                self.def64()
            }
            b => {
                self.push32(x.lo);
                self.i(I::I32Const(mask32(b) as i32));
                self.i(I::I32Xor);
                self.def32(b)
            }
        }
    }

    /// `x + y` or `x - y` at `x`'s type.
    fn add_sub(&mut self, x: Val, y: Val, sub: bool) -> Val {
        match x.bits {
            128 => {
                let lo = self.t64();
                self.push64(x.lo);
                self.push64(y.lo);
                self.i(if sub { I::I64Sub } else { I::I64Add });
                self.set(lo);
                self.push64(x.hi);
                self.push64(y.hi);
                self.i(if sub { I::I64Sub } else { I::I64Add });
                // The carry out of the low half, or the borrow into it.
                if sub {
                    self.push64(x.lo);
                    self.push64(y.lo);
                } else {
                    self.get(lo);
                    self.push64(x.lo);
                }
                self.i(I::I64LtU);
                self.i(I::I64ExtendI32U);
                self.i(if sub { I::I64Sub } else { I::I64Add });
                let hi = self.t64();
                self.set(hi);
                Val { bits: 128, lo: S::L(lo), hi: S::L(hi) }
            }
            64 => {
                self.push64(x.lo);
                self.push64(y.lo);
                self.i(if sub { I::I64Sub } else { I::I64Add });
                self.def64()
            }
            b => {
                self.push32(x.lo);
                self.push32(y.lo);
                self.i(if sub { I::I32Sub } else { I::I32Add });
                self.mask_top(b);
                self.def32(b)
            }
        }
    }

    fn bitwise(&mut self, op: BinOp, x: Val, y: Val) -> Val {
        let (i32op, i64op) = match op {
            BinOp::And => (I::I32And, I::I64And),
            BinOp::Or => (I::I32Or, I::I64Or),
            _ => (I::I32Xor, I::I64Xor),
        };
        match x.bits {
            128 => {
                self.push64(x.lo);
                self.push64(y.lo);
                self.i(i64op.clone());
                self.push64(x.hi);
                self.push64(y.hi);
                self.i(i64op);
                self.def128()
            }
            64 => {
                self.push64(x.lo);
                self.push64(y.lo);
                self.i(i64op);
                self.def64()
            }
            b => {
                self.push32(x.lo);
                self.push32(y.lo);
                self.i(i32op);
                self.def32(b)
            }
        }
    }

    /// `v >= n` (unsigned) at `v`'s type, as an `i32` 0 or 1.
    fn ge_const(&mut self, v: Val, n: u32) -> Val {
        if v.bits < 64 && n as u64 >= 1u64 << v.bits {
            return Val::c32(8, 0);
        }
        match v.bits {
            128 => {
                // hi != 0 || lo >= n
                self.push64(v.hi);
                self.i(I::I64Const(0));
                self.i(I::I64Ne);
                self.push64(v.lo);
                self.i(I::I64Const(n as i64));
                self.i(I::I64GeU);
                self.i(I::I32Or);
            }
            64 => {
                self.push64(v.lo);
                self.i(I::I64Const(n as i64));
                self.i(I::I64GeU);
            }
            _ => {
                self.push32(v.lo);
                self.i(I::I32Const(n as i32));
                self.i(I::I32GeU);
            }
        }
        self.def32(8)
    }

    /// `x` shifted by `y` at `x`'s type (amount modulo the type's bits, as
    /// Cranelift's shifts take it).
    fn shift(&mut self, x: Val, y: Val, sh: Sh) -> Val {
        match x.bits {
            128 => {
                // n = y mod 128, m = n mod 64; the halves shifted by m, and
                // swapped when n >= 64. `(v >> 1) >> (63 - m)` is the bits
                // crossing over, 0 when m is 0.
                let y = self.as64(y);
                let (m, big) = (self.t64(), self.t32());
                self.push64(y);
                self.i(I::I64Const(63));
                self.i(I::I64And);
                self.set(m);
                self.push64(y);
                self.i(I::I64Const(64));
                self.i(I::I64And);
                self.i(I::I64Const(0));
                self.i(I::I64Ne);
                self.set(big);
                let (a, b) = (self.t64(), self.t64());
                if sh == Sh::Shl {
                    // a = lo << m; b = hi << m | (lo >> 1) >> (63 - m)
                    self.push64(x.lo);
                    self.get(m);
                    self.i(I::I64Shl);
                    self.set(a);
                    self.push64(x.hi);
                    self.get(m);
                    self.i(I::I64Shl);
                    self.push64(x.lo);
                    self.i(I::I64Const(1));
                    self.i(I::I64ShrU);
                    self.i(I::I64Const(63));
                    self.get(m);
                    self.i(I::I64Sub);
                    self.i(I::I64ShrU);
                    self.i(I::I64Or);
                    self.set(b);
                    // lo = big ? 0 : a; hi = big ? a : b
                    self.i(I::I64Const(0));
                    self.get(a);
                    self.get(big);
                    self.i(I::Select);
                    self.get(a);
                    self.get(b);
                    self.get(big);
                    self.i(I::Select);
                } else {
                    // a = hi >> m; b = lo >>u m | (hi << 1) << (63 - m)
                    self.push64(x.hi);
                    self.get(m);
                    self.i(if sh == Sh::ShrS { I::I64ShrS } else { I::I64ShrU });
                    self.set(a);
                    self.push64(x.lo);
                    self.get(m);
                    self.i(I::I64ShrU);
                    self.push64(x.hi);
                    self.i(I::I64Const(1));
                    self.i(I::I64Shl);
                    self.i(I::I64Const(63));
                    self.get(m);
                    self.i(I::I64Sub);
                    self.i(I::I64Shl);
                    self.i(I::I64Or);
                    self.set(b);
                    // lo = big ? a : b; hi = big ? fill : a
                    self.get(a);
                    self.get(b);
                    self.get(big);
                    self.i(I::Select);
                    if sh == Sh::ShrS {
                        self.push64(x.hi);
                        self.i(I::I64Const(63));
                        self.i(I::I64ShrS);
                    } else {
                        self.i(I::I64Const(0));
                    }
                    self.get(a);
                    self.get(big);
                    self.i(I::Select);
                }
                self.def128()
            }
            64 => {
                let y = self.as64(y);
                self.push64(x.lo);
                self.push64(y);
                self.i(match sh {
                    Sh::Shl => I::I64Shl,
                    Sh::ShrU => I::I64ShrU,
                    Sh::ShrS => I::I64ShrS,
                });
                self.def64()
            }
            b => {
                let y = self.as32(y);
                self.push32(x.lo);
                if sh == Sh::ShrS {
                    self.sext_top(b);
                }
                self.push32(y);
                if b < 32 {
                    self.i(I::I32Const(b as i32 - 1));
                    self.i(I::I32And);
                }
                self.i(match sh {
                    Sh::Shl => I::I32Shl,
                    Sh::ShrU => I::I32ShrU,
                    Sh::ShrS => I::I32ShrS,
                });
                self.mask_top(b);
                self.def32(b)
            }
        }
    }

    fn rotate(&mut self, x: Val, y: Val, left: bool) -> R<Val> {
        Ok(match x.bits {
            128 => return unsupported("128-bit rotate"),
            64 => {
                let y = self.as64(y);
                self.push64(x.lo);
                self.push64(y);
                self.i(if left { I::I64Rotl } else { I::I64Rotr });
                self.def64()
            }
            32 => {
                let y = self.as32(y);
                self.push32(x.lo);
                self.push32(y);
                self.i(if left { I::I32Rotl } else { I::I32Rotr });
                self.def32(32)
            }
            b => {
                // n = y mod b; (x << n | x >> (b - n)) for rotl.
                let y = self.as32(y);
                let n = self.t32();
                self.push32(y);
                self.i(I::I32Const(b as i32 - 1));
                self.i(I::I32And);
                self.set(n);
                let (first, second) = if left { (I::I32Shl, I::I32ShrU) } else { (I::I32ShrU, I::I32Shl) };
                self.push32(x.lo);
                self.get(n);
                self.i(first);
                self.push32(x.lo);
                self.i(I::I32Const(b as i32));
                self.get(n);
                self.i(I::I32Sub);
                self.i(second);
                self.i(I::I32Or);
                self.mask_top(b);
                self.def32(b)
            }
        })
    }

    /// `select(c, x, y)`: `x` when `c` is non-zero.
    fn select(&mut self, c: Val, x: Val, y: Val) -> Val {
        let c = self.as32(c);
        match x.bits {
            128 => {
                self.push64(x.lo);
                self.push64(y.lo);
                self.push32(c);
                self.i(I::Select);
                self.push64(x.hi);
                self.push64(y.hi);
                self.push32(c);
                self.i(I::Select);
                self.def128()
            }
            64 => {
                self.push64(x.lo);
                self.push64(y.lo);
                self.push32(c);
                self.i(I::Select);
                self.def64()
            }
            b => {
                self.push32(x.lo);
                self.push32(y.lo);
                self.push32(c);
                self.i(I::Select);
                self.def32(b)
            }
        }
    }

    /// Push the `i32` comparison `x op y` at their type.
    fn compare(&mut self, op: CmpOp, x: Val, y: Val) {
        let signed = matches!(op, CmpOp::Slt | CmpOp::Sle);
        match x.bits {
            128 => {
                match op {
                    CmpOp::Eq | CmpOp::Ne => {
                        self.push64(x.lo);
                        self.push64(y.lo);
                        self.i(I::I64Eq);
                        self.push64(x.hi);
                        self.push64(y.hi);
                        self.i(I::I64Eq);
                        self.i(I::I32And);
                        if op == CmpOp::Ne {
                            self.i(I::I32Eqz);
                        }
                    }
                    _ => {
                        // x < y: hi < hi, or hi == hi and lo < lo (unsigned);
                        // x <= y is !(y < x).
                        let strict = matches!(op, CmpOp::Ult | CmpOp::Slt);
                        let (a, b) = if strict { (x, y) } else { (y, x) };
                        self.push64(a.hi);
                        self.push64(b.hi);
                        self.i(if signed { I::I64LtS } else { I::I64LtU });
                        self.push64(a.hi);
                        self.push64(b.hi);
                        self.i(I::I64Eq);
                        self.push64(a.lo);
                        self.push64(b.lo);
                        self.i(I::I64LtU);
                        self.i(I::I32And);
                        self.i(I::I32Or);
                        if !strict {
                            self.i(I::I32Eqz);
                        }
                    }
                }
            }
            64 => {
                self.push64(x.lo);
                self.push64(y.lo);
                self.i(match op {
                    CmpOp::Eq => I::I64Eq,
                    CmpOp::Ne => I::I64Ne,
                    CmpOp::Ult => I::I64LtU,
                    CmpOp::Ule => I::I64LeU,
                    CmpOp::Slt => I::I64LtS,
                    CmpOp::Sle => I::I64LeS,
                });
            }
            b => {
                self.push32(x.lo);
                if signed {
                    self.sext_top(b);
                }
                self.push32(y.lo);
                if signed {
                    self.sext_top(b);
                }
                self.i(match op {
                    CmpOp::Eq => I::I32Eq,
                    CmpOp::Ne => I::I32Ne,
                    CmpOp::Ult => I::I32LtU,
                    CmpOp::Ule => I::I32LeU,
                    CmpOp::Slt => I::I32LtS,
                    CmpOp::Sle => I::I32LeS,
                });
            }
        }
    }

    /// `uextend` of `x` to type `to` (wider).
    fn zext(&mut self, x: Val, to: u32) -> Val {
        match (x.bits, to) {
            (_, 128) => {
                let lo = self.as64(x);
                Val { bits: 128, lo, hi: S::C(0) }
            }
            (_, 64) => {
                let lo = self.as64(x);
                Val { bits: 64, lo, hi: S::C(0) }
            }
            // Narrow values are already zero-extended.
            (_, b) => Val { bits: b, ..x },
        }
    }

    /// `sextend` of `x` to type `to` (wider).
    fn sext(&mut self, x: Val, to: u32) -> Val {
        match x.bits {
            64 => {
                // to 128
                self.push64(x.lo);
                self.push64(x.lo);
                self.i(I::I64Const(63));
                self.i(I::I64ShrS);
                self.def128()
            }
            b => {
                self.push32(x.lo);
                self.sext_top(b);
                match to {
                    128 => {
                        self.i(I::I64ExtendI32S);
                        let lo = self.t64();
                        self.tee(lo);
                        self.i(I::I64Const(63));
                        self.i(I::I64ShrS);
                        let hi = self.t64();
                        self.set(hi);
                        Val { bits: 128, lo: S::L(lo), hi: S::L(hi) }
                    }
                    64 => {
                        self.i(I::I64ExtendI32S);
                        self.def64()
                    }
                    t => {
                        self.mask_top(t);
                        self.def32(t)
                    }
                }
            }
        }
    }

    /// `ireduce` of `x` to type `to` (narrower).
    fn trunc(&mut self, x: Val, to: u32) -> Val {
        match to {
            64 => Val { bits: 64, lo: x.lo, hi: S::C(0) },
            t => {
                let lo = self.as32(x);
                self.push32(lo);
                self.mask_top(t);
                self.def32(t)
            }
        }
    }

    /// The IR's total division: no wasm trap is reachable.
    fn div(&mut self, op: BinOp, x: Val, y: Val) -> Val {
        let signed = matches!(op, BinOp::Sdiv | BinOp::Srem);
        let quotient = matches!(op, BinOp::Udiv | BinOp::Sdiv);
        let b = x.bits;
        let wide = b == 64;
        // Operands in wasm's type: narrow signed ones sign-extended.
        let (xs, ys) = if wide {
            (x.lo, y.lo)
        } else {
            let ext = |l: &mut Self, v: S| {
                l.push32(v);
                if signed {
                    l.sext_top(b);
                }
                l.hold()
            };
            (ext(self, x.lo), ext(self, y.lo))
        };
        let push = |l: &mut Self, s: S| if wide { l.push64(s) } else { l.push32(s) };
        let k = |l: &mut Self, v: i64| if wide { l.i(I::I64Const(v)) } else { l.i(I::I32Const(v as i32)) };
        // zero = y == 0; m1 = signed && y == -1
        push(self, ys);
        self.i(if wide { I::I64Eqz } else { I::I32Eqz });
        let zero = self.hold();
        let m1 = if signed {
            push(self, ys);
            k(self, -1);
            self.i(if wide { I::I64Eq } else { I::I32Eq });
            Some(self.hold())
        } else {
            None
        };
        // d = (zero || m1) ? 1 : y
        k(self, 1);
        push(self, ys);
        self.push32(zero);
        if let Some(m) = m1 {
            self.push32(m);
            self.i(I::I32Or);
        }
        self.i(I::Select);
        let d = if wide { self.def64().lo } else { self.def32(32).lo };
        push(self, xs);
        push(self, d);
        self.i(match (wide, signed, quotient) {
            (false, false, true) => I::I32DivU,
            (false, false, false) => I::I32RemU,
            (false, true, true) => I::I32DivS,
            (false, true, false) => I::I32RemS,
            (true, false, true) => I::I64DivU,
            (true, false, false) => I::I64RemU,
            (true, true, true) => I::I64DivS,
            (true, true, false) => I::I64RemS,
        });
        let r = if wide { self.def64().lo } else { self.def32(32).lo };
        // m1: the quotient is -x (wrapping), the remainder 0.
        let r = if let Some(m) = m1 {
            if quotient {
                k(self, 0);
                push(self, xs);
                self.i(if wide { I::I64Sub } else { I::I32Sub });
            } else {
                k(self, 0);
            }
            push(self, r);
            self.push32(m);
            self.i(I::Select);
            if wide { self.def64().lo } else { self.def32(32).lo }
        } else {
            r
        };
        // zero: the quotient is 0, the remainder x.
        if quotient {
            k(self, 0);
        } else {
            push(self, xs);
        }
        push(self, r);
        self.push32(zero);
        self.i(I::Select);
        if wide {
            self.def64()
        } else {
            self.mask_top(b);
            self.def32(b)
        }
    }

    // ---- statements ----------------------------------------------------

    fn insn(&mut self, insn: &IrInsn, last: bool) -> R<()> {
        self.temps.clear();
        self.used32 = 0;
        self.used64 = 0;
        match &insn.atomic {
            Some(a) => self.atomic(insn, a)?,
            None => self.stmts(&insn.stmts, insn)?,
        }
        self.control(insn, last)
    }

    fn stmts(&mut self, list: &[Stmt], insn: &IrInsn) -> R<()> {
        for s in list {
            self.stmt(s, insn)?;
        }
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt, insn: &IrInsn) -> R<()> {
        let pc = insn.pc;
        match s {
            Stmt::Assign { dst, expr } => {
                let v = self.expr(*dst, expr)?;
                self.set_temp(*dst, v);
            }
            Stmt::ReadReg { dst, reg, slice } => {
                let v = self.read_reg(*reg, *slice);
                self.set_temp(*dst, v);
            }
            Stmt::WriteReg { reg, slice, value } => {
                let v = self.val(value)?;
                self.write_reg(*reg, *slice, v);
            }
            Stmt::ReadFlag { dst, flag } => {
                self.get(self.flag[fi(*flag)]);
                let v = self.def32(8);
                self.set_temp(*dst, v);
            }
            Stmt::WriteFlag { flag, value } => match value {
                FlagValue::Defined(v) => {
                    let v = self.val(v)?;
                    self.write_flag(*flag, Some(v));
                }
                FlagValue::Undefined => self.write_flag(*flag, None),
            },
            Stmt::ReadEflags { dst } => {
                self.push_eflags(false);
                let v = self.def32(32);
                self.set_temp(*dst, v);
            }
            Stmt::WriteEflags { value, mask } => {
                let v = self.val(value)?;
                self.write_eflags(v, *mask);
            }
            Stmt::ReadXmm { dst, reg } => {
                let v = self.load_cpu(128, cpu::XMM + 16 * *reg as u32);
                self.set_temp(*dst, v);
            }
            Stmt::WriteXmm { reg, value } => {
                let v = self.val(value)?;
                self.store_cpu(cpu::XMM + 16 * *reg as u32, v);
            }
            Stmt::ReadMmx { dst, reg } => {
                let v = self.load_cpu(64, cpu::X87 + 10 * *reg as u32);
                self.set_temp(*dst, v);
            }
            Stmt::WriteMmx { reg, value } => {
                let v = self.val(value)?;
                let off = cpu::X87 + 10 * *reg as u32;
                self.store_cpu(off, v);
                self.store_cpu(off + 8, Val::c32(16, 0xffff));
            }
            Stmt::Load { dst, addr } => {
                let a = self.addr(addr)?;
                let v = self.guest_load(pc, a, dst.width)?;
                self.set_temp(*dst, v);
            }
            Stmt::Store { addr, value } => {
                let a = self.addr(addr)?;
                let v = self.val(value)?;
                self.guest_store(pc, a, value.width(), v)?;
            }
            Stmt::FaultIf { cond, fault } => {
                let c = self.val(cond)?;
                let c = self.as32(c);
                let fault = *fault;
                self.if_leave(c, |l| l.raise(fault, insn));
            }
            Stmt::StopIf { cond, reason } => {
                let c = self.val(cond)?;
                let c = self.as32(c);
                let code = stop_code(*reason);
                self.if_leave(c, |l| l.halt(pc, code, S::C(0)));
            }
            Stmt::If { cond, then, otherwise } => {
                let c = self.val(cond)?;
                let c = self.as32(c);
                self.push32(c);
                self.if_else(|l| l.stmts(then, insn), |l| l.stmts(otherwise, insn))?;
            }
            Stmt::Intrinsic { op, args, dsts } => self.intrinsic(*op, args, dsts, insn)?,
            Stmt::Repeat { kind, body } => {
                let saved = self.save_flags();
                let ecx = self.gpr[Gpr::Ecx.index()];
                let zf = self.flag[fi(Flag::Zf)];
                // block $after (loop $head (br_if $after (ecx == 0)) body ...)
                self.block(Label::Other);
                self.i(I::Loop(BlockType::Empty));
                self.labels.push(Label::Other);
                self.get(ecx);
                self.i(I::I32Eqz);
                self.i(I::BrIf(1));
                self.rep.push(saved);
                let r = self.stmts(body, insn);
                self.rep.pop();
                r?;
                self.get(ecx);
                self.i(I::I32Const(1));
                self.i(I::I32Sub);
                self.set(ecx);
                match kind {
                    RepKind::Rep => self.i(I::Br(0)),
                    // REPE stops when ZF is clear, REPNE when it is set.
                    RepKind::RepE => {
                        self.get(zf);
                        self.i(I::BrIf(0));
                    }
                    RepKind::RepNe => {
                        self.get(zf);
                        self.i(I::I32Eqz);
                        self.i(I::BrIf(0));
                    }
                }
                self.end();
                self.end();
            }
            Stmt::LazyFlags(lz) => {
                // Eager: the formula's flags, here.
                let args = lz.args.iter().map(|a| self.val(a)).collect::<R<Vec<_>>>()?;
                let outer = std::mem::take(&mut self.temps);
                for (i, a) in args.into_iter().enumerate() {
                    self.temps.insert(i as u32, a);
                }
                let mut values = Vec::new();
                let fm = lz.formula.clone();
                for (t, e) in &fm.body {
                    let v = self.expr(*t, e)?;
                    self.set_temp(*t, v);
                }
                for (f, v) in &fm.flags {
                    values.push((*f, self.val(v)?));
                }
                self.temps = outer;
                for (f, v) in values {
                    self.write_flag(f, Some(v));
                }
            }
            Stmt::Unsupported { mnemonic, detail } => {
                let id = self.strings.ids[&(sanitize(mnemonic), sanitize(detail))];
                self.ctx();
                self.i(I::I32Const(pc as i32));
                self.i(I::I32Const(id as i32));
                self.call(abi::UNSUPPORTED);
                let ev = self.hold();
                self.exit_now(transfer::STOP, transfer::ENTRY, S::C(0), S::C(0), ev, S::C(pc as u64));
            }
        }
        Ok(())
    }

    /// Call a memory accessor; leave with FAULT unless its status is 0.
    fn checked(&mut self, pc: u32, name: &str) {
        self.call(name);
        let st = self.hold();
        self.if_leave(st, |l| l.exit_now(transfer::FAULT, transfer::ENTRY, S::C(0), S::C(0), st, S::C(pc as u64)));
    }

    /// Ask [`fast_access`] where an `n`-byte access of `a` that needs
    /// `need` may be made in place; the answer (0: the helper's) in a
    /// fresh local.
    fn fast_host(&mut self, f: u32, a: S, n: u32, need: u32) -> Loc {
        self.get(self.view);
        self.push32(a);
        self.i(I::I32Const(need as i32));
        self.i(I::I32Const(4096 - n as i32));
        self.i(I::Call(f));
        let h = self.t32();
        self.set(h);
        h
    }

    /// A guest load: in place where [`fast_access`] allows it, else
    /// through `h2abi_v1_read`.
    fn guest_load(&mut self, pc: u32, a: S, w: Width) -> R<Val> {
        let n = w.bytes();
        if n == 0 {
            return unsupported("load of a W1 value");
        }
        let Some(f) = self.fast else { return self.helper_load(pc, a, w) };
        let h = self.fast_host(f, a, n, abi::fastmem::READ);
        let dst = match tybits(w) {
            b if b <= 32 => Val { bits: b, lo: S::L(self.t32()), hi: S::C(0) },
            64 => Val { bits: 64, lo: S::L(self.t64()), hi: S::C(0) },
            b => Val { bits: b, lo: S::L(self.t64()), hi: S::L(self.t64()) },
        };
        let (S::L(lo), hi) = (dst.lo, dst.hi) else { unreachable!("locals") };
        self.get(h);
        self.if_else(
            |l| {
                let at = |l: &mut Self, op: I<'static>, to: Loc| {
                    l.get(h);
                    l.i(op);
                    l.set(to);
                };
                match w {
                    Width::W1 | Width::W8 => at(l, I::I32Load8U(mem(0, 0)), lo),
                    Width::W16 => at(l, I::I32Load16U(mem(0, 1)), lo),
                    Width::W32 => at(l, I::I32Load(mem(0, 2)), lo),
                    Width::W64 => at(l, I::I64Load(mem(0, 3)), lo),
                    Width::W80 | Width::W128 => {
                        let S::L(hi) = hi else { unreachable!("a 128-bit value has a high local") };
                        at(l, I::I64Load(mem(0, 3)), lo);
                        let top = if w == Width::W80 { I::I64Load16U(mem(8, 1)) } else { I::I64Load(mem(8, 3)) };
                        at(l, top, hi);
                    }
                }
                Ok(())
            },
            |l| {
                let v = l.helper_load(pc, a, w)?;
                if dst.bits <= 32 {
                    l.push32(v.lo);
                } else {
                    l.push64(v.lo);
                }
                l.set(lo);
                if let S::L(hi) = hi {
                    l.push64(v.hi);
                    l.set(hi);
                }
                Ok(())
            },
        )?;
        Ok(dst)
    }

    /// A checked guest load through `h2abi_v1_read`.
    fn helper_load(&mut self, pc: u32, a: S, w: Width) -> R<Val> {
        let n = w.bytes();
        if w == Width::W80 {
            self.slot_store(0, Self::konst(128, 0));
        }
        self.ctx();
        self.i(I::I32Const(pc as i32));
        self.push32(a);
        self.i(I::I32Const(n as i32));
        self.i(I::I32Const(1));
        self.slot_addr(0);
        self.checked(pc, "h2abi_v1_read");
        Ok(self.slot_load(tybits(w), 0))
    }

    /// A guest store: in place where [`fast_access`] allows it, else
    /// through `h2abi_v1_write`. Exactly `w`'s bytes are written.
    fn guest_store(&mut self, pc: u32, a: S, w: Width, v: Val) -> R<()> {
        let n = w.bytes();
        if n == 0 {
            return unsupported("store of a W1 value");
        }
        let Some(f) = self.fast else { return self.helper_store(pc, a, w, v) };
        let h = self.fast_host(f, a, n, abi::fastmem::WRITE);
        self.get(h);
        self.if_else(
            |l| {
                match w {
                    Width::W1 | Width::W8 | Width::W16 | Width::W32 => {
                        let x = l.as32(v);
                        l.get(h);
                        l.push32(x);
                        l.i(match w {
                            Width::W32 => I::I32Store(mem(0, 2)),
                            Width::W16 => I::I32Store16(mem(0, 1)),
                            _ => I::I32Store8(mem(0, 0)),
                        });
                    }
                    Width::W64 => {
                        let x = l.as64(v);
                        l.get(h);
                        l.push64(x);
                        l.i(I::I64Store(mem(0, 3)));
                    }
                    Width::W80 | Width::W128 => {
                        let hi = if v.bits > 64 { v.hi } else { S::C(0) };
                        let lo = l.as64(v);
                        l.get(h);
                        l.push64(lo);
                        l.i(I::I64Store(mem(0, 3)));
                        l.get(h);
                        l.push64(hi);
                        l.i(if w == Width::W80 { I::I64Store16(mem(8, 1)) } else { I::I64Store(mem(8, 3)) });
                    }
                }
                Ok(())
            },
            |l| l.helper_store(pc, a, w, v),
        )
    }

    /// A checked guest store through `h2abi_v1_write`.
    fn helper_store(&mut self, pc: u32, a: S, w: Width, v: Val) -> R<()> {
        let n = w.bytes();
        self.slot_store(0, v);
        self.ctx();
        self.i(I::I32Const(pc as i32));
        self.push32(a);
        self.i(I::I32Const(n as i32));
        self.i(I::I32Const(1));
        self.slot_addr(0);
        self.checked(pc, "h2abi_v1_write");
        Ok(())
    }

    fn atomic(&mut self, insn: &IrInsn, a: &Atomic) -> R<()> {
        let pc = insn.pc;
        let li = insn.stmts.iter().position(|s| matches!(s, Stmt::Load { .. })).expect("validated atomic shape");
        let Stmt::Load { dst, addr } = &insn.stmts[li] else { unreachable!() };
        self.stmts(&insn.stmts[..li], insn)?;
        let addr = self.addr(addr)?;
        let n = dst.width.bytes();
        let operand = match a.operand {
            Some(v) => {
                let x = self.val(&v)?;
                if x.bits > 32 {
                    return unsupported("atomic operand wider than 32 bits");
                }
                x.lo
            }
            None => S::C(0),
        };
        self.spill_all();
        self.get(CPU);
        self.ctx();
        self.i(I::I32Const(pc as i32));
        self.push32(addr);
        self.i(I::I32Const(n as i32));
        let name = match a.op {
            AtomicOp::Xchg => "h2abi_v1_xchg",
            AtomicOp::Cmpxchg => "h2abi_v1_cmpxchg",
            op => {
                self.i(I::I32Const(op.rmw_tag().expect("read-modify-write op") as i32));
                "h2abi_v1_atomic_rmw"
            }
        };
        self.push32(operand);
        self.slot_addr(0);
        self.checked(pc, name);
        self.reload_all();
        if let Some((g, s)) = a.old {
            let old = self.slot_load(32, 0);
            self.write_reg(g, s, old);
        }
        Ok(())
    }

    fn intrinsic(&mut self, op: Intrinsic, args: &[Value], dsts: &[Temp], insn: &IrInsn) -> R<()> {
        let pc = insn.pc;
        match op {
            Intrinsic::X87ReadControl => {
                let v = self.load_cpu(16, cpu::X87_CONTROL);
                self.set_temp(dsts[0], v);
            }
            Intrinsic::X87ReadStatus => {
                let v = self.load_cpu(16, cpu::X87_STATUS);
                self.set_temp(dsts[0], v);
            }
            Intrinsic::MxcsrRead => {
                let v = self.load_cpu(32, cpu::MXCSR);
                self.set_temp(dsts[0], v);
            }
            Intrinsic::MxcsrWrite => {
                let v = self.val(&args[0])?;
                let v = self.as32(v);
                self.push32(v);
                self.i(I::I32Const(!MXCSR_MASK as i32));
                self.i(I::I32And);
                let bad = self.hold();
                self.if_leave(bad, |l| l.raise(Fault::GeneralProtection, insn));
                self.store_cpu32(cpu::MXCSR, v);
            }
            Intrinsic::MmxEnter => {
                let s = self.load_cpu(16, cpu::X87_STATUS);
                self.push32(s.lo);
                self.i(I::I32Const(!0x3800 & 0xffff));
                self.i(I::I32And);
                let s = self.def32(16);
                self.store_cpu(cpu::X87_STATUS, s);
                self.store_cpu(cpu::X87_TAG, Val::c32(16, 0));
            }
            Intrinsic::Emms | Intrinsic::X87Wait => {
                self.fp_wait(insn);
                if op == Intrinsic::Emms {
                    self.store_cpu(cpu::X87_TAG, Val::c32(16, 0xffff));
                }
            }
            Intrinsic::ReadTsc => {
                self.ctx();
                self.i(I::I32Const(pc as i32));
                self.call("h2shim_v1_rdtsc");
                let v = self.def64();
                self.set_temp(dsts[0], v);
            }
            Intrinsic::Sse(s) => {
                for (k, a) in args.iter().enumerate() {
                    let v = self.val(a)?;
                    self.slot_store(16 + 16 * k as u32, v);
                }
                // ir::interp::sse_helper(&cpu->mxcsr, op, args, out): the
                // interpreter's own SSE code, 0 or H2SHIM_SIMD_EXCEPTION.
                self.cpu_addr(cpu::MXCSR);
                self.i(I::I32Const(s as u32 as i32));
                self.slot_addr(16);
                self.slot_addr(0);
                self.call(abi::SSE);
                let st = self.hold();
                // A non-zero status is the H2SHIM fault to raise, with
                // argument 0 (SSE never raises #MF).
                self.if_leave(st, |l| {
                    l.ctx();
                    l.i(I::I32Const(pc as i32));
                    l.i(I::I32Const(pc as i32));
                    l.push32(st);
                    l.i(I::I32Const(0));
                    l.call("h2shim_v1_event");
                    let ev = l.hold();
                    l.exit_now(transfer::FAULT, transfer::ENTRY, S::C(0), S::C(0), ev, S::C(pc as u64));
                });
                let v = self.slot_load(tybits(dsts[0].width), 0);
                self.set_temp(dsts[0], v);
            }
            Intrinsic::X87(x) => self.x87(x, args, dsts, insn)?,
        }
        Ok(())
    }

    /// `fwait`: #MF with the status word when an exception is pending.
    fn fp_wait(&mut self, insn: &IrInsn) {
        let s = self.load_cpu(16, cpu::X87_STATUS);
        self.push32(s.lo);
        self.i(I::I32Const(0x80));
        self.i(I::I32And);
        let es = self.hold();
        self.if_leave(es, |l| l.raise(Fault::FpError, insn));
    }

    /// `H2X87(pc, status)`: to the failure case unless the status's top
    /// byte is clear.
    pub(crate) fn x87_fail_if(&mut self, bad: S, status: S, pc: u32) {
        let case = self.x87_case.expect("x87 failure case planned");
        self.push32(bad);
        self.if_(|l| {
            l.push32(status);
            l.set(l.x87_status);
            l.i(I::I32Const(pc as i32));
            l.set(l.x87_pc);
            l.goto_case(case);
            Ok(())
        })
        .expect("no failure");
    }

    /// `h2_x87_fail`: #MF as event 14 with the status word, anything else
    /// a stop with code 12.
    fn x87_fail_body(&mut self) {
        let (status, pc) = (self.x87_status, self.x87_pc);
        self.get(status);
        self.i(I::I32Const(abi::X87_STATUS_MASK as i32));
        self.i(I::I32And);
        self.i(I::I32Const(abi::X87_MF as i32));
        self.i(I::I32Eq);
        self.if_(|l| {
            let sw = l.load_cpu(16, cpu::X87_STATUS).lo;
            let ev = l.event(S::L(pc), S::L(pc), abi::SHIM_FP_ERROR, sw);
            l.exit_now(transfer::FAULT, transfer::ENTRY, S::C(0), S::C(0), ev, S::L(pc));
            Ok(())
        })
        .expect("no failure");
        let ev = self.event(S::L(pc), S::L(pc), abi::SHIM_UNMODELLED, S::C(0));
        self.exit_now(transfer::STOP, transfer::ENTRY, S::C(0), S::C(0), ev, S::L(pc));
    }

    // ---- control -------------------------------------------------------

    /// Set `label` and go round the dispatch loop.
    fn goto_case(&mut self, case: usize) {
        self.i(I::I32Const(case as i32));
        self.set(self.label);
        let d = self.depth(Label::Top);
        self.i(I::Br(d));
    }

    /// Go to `d`: a local block (a header's poll), or leave for a tail
    /// destination. `Ok(true)` when it falls into the next case instead.
    fn goto(&mut self, d: Dest) -> R<bool> {
        if d.tail {
            self.direct_site(d.pc);
            self.exit_now(transfer::JUMP, transfer::ENTRY, S::C(d.pc as u64), S::C(0), S::C(0), S::C(d.pc as u64));
            return Ok(false);
        }
        let case = match self.polls.get(&d.pc).or_else(|| self.cases.get(&d.pc)) {
            Some(c) => *c,
            None => return unsupported(format!("local destination {:#x} is not a block", d.pc)),
        };
        if case == self.cur + 1 && self.at_case_level() {
            return Ok(true);
        }
        self.goto_case(case);
        Ok(false)
    }

    /// The case `d` enters, if it is local.
    fn local_case(&self, d: Dest) -> Option<usize> {
        if d.tail { None } else { self.polls.get(&d.pc).or_else(|| self.cases.get(&d.pc)).copied() }
    }

    fn target(&mut self, t: &Target) -> R<S> {
        Ok(match t {
            Target::Direct(a) => S::C(*a as u64),
            Target::Dynamic(v) => {
                let v = self.val(v)?;
                self.as32(v)
            }
        })
    }

    /// The exit about to be made goes to `target`: when that is a function
    /// entry of the module, name it in `dx`/`ox`, so the shared exit may
    /// invoke it directly ([`Self::direct_exit`]).
    fn direct_site(&mut self, target: u32) {
        let Some(c) = self.functions.and_then(|f| f.get(&target)).copied() else { return };
        self.i(I::I32Const(c.entry as i32));
        self.set(self.dx);
        self.i(I::I32Const(c.owner as i32));
        self.set(self.ox);
        self.direct_sites = true;
    }

    /// The exit about to be made goes to a target known only at run time:
    /// the shared exit looks it up among the module's function entries.
    fn indirect_site(&mut self) {
        if self.functions.is_none_or(|f| f.is_empty()) {
            return;
        }
        self.i(I::I32Const(LOOKUP));
        self.set(self.dx);
        self.direct_sites = true;
    }

    /// After the shared exit has spilled the state and written the
    /// transfer: when the exit named a callee (`dx`), try the direct call
    /// (`wasmgen_abi::direct`). `direct_enter` makes the tests the runner's
    /// safe point and dispatch would make and takes the transfer; the
    /// callee runs on this frame; a call it returns from exactly to the
    /// continuation (`direct_back`) enters this handler again there, with
    /// the state the callee left in `CpuAbi`. Anything else returns the
    /// callee's kind with its `CpuAbi` and transfer: this handler's locals
    /// are stale then and are not spilled again.
    fn direct_exit(&mut self) {
        let esp = self.gpr[Gpr::Esp.index()];
        // An indirect site: the entry index and owner of the target, or 0.
        self.get(self.dx);
        self.i(I::I32Const(LOOKUP));
        self.i(I::I32Eq);
        self.i(I::If(BlockType::Empty));
        self.labels.push(Label::Other);
        self.get(self.x[2]);
        self.i(I::Call(F_DIRECT_LOOKUP));
        self.set(self.ox);
        self.set(self.dx);
        self.end();
        self.get(self.dx);
        self.i(I::If(BlockType::Empty));
        self.labels.push(Label::Other);
        self.get(CTX);
        self.get(self.dx);
        self.get(self.x[0]);
        self.get(self.x[2]);
        self.get(self.x[3]);
        self.get(esp);
        self.i(I::Call(F_DIRECT_ENTER));
        self.tee(self.my);
        self.i(I::I32Const(0));
        self.i(I::I32GeS);
        self.i(I::If(BlockType::Empty));
        self.labels.push(Label::Other);
        self.get(CPU);
        self.get(CTX);
        self.get(self.x[2]);
        self.get(self.ox);
        self.i(I::CallIndirect { type_index: T_HANDLER, table_index: 0 });
        self.set(self.dk);
        self.get(self.x[0]);
        self.i(I::I32Const(transfer::CALL as i32));
        self.i(I::I32Eq);
        self.i(I::If(BlockType::Empty));
        self.labels.push(Label::Other);
        self.get(CPU);
        self.get(CTX);
        self.get(self.x[3]);
        self.get(esp);
        self.get(self.my);
        self.i(I::Call(F_DIRECT_BACK));
        self.i(I::If(BlockType::Empty));
        self.labels.push(Label::Other);
        self.get(self.x[3]);
        self.set(START);
        self.i(I::I32Const(0));
        self.set(self.dx);
        let d = self.depth(Label::Reenter);
        self.i(I::Br(d));
        self.end();
        self.end();
        self.get(self.dk);
        self.i(I::Return);
        self.end();
        self.end();
    }

    fn xfer(&mut self, kind: u32, route: u32, target: S, resume: u32) {
        // The transfer's EIP is its target.
        self.exit_now(kind, route, target, S::C(resume as u64), S::C(0), target);
    }

    fn control(&mut self, insn: &IrInsn, last: bool) -> R<()> {
        let pc = insn.pc;
        let mut falls = false;
        match &insn.control {
            Control::Next => {
                if !last {
                    return Ok(());
                }
                falls = self.goto(Dest::local(insn.next_pc()))?;
            }
            Control::Jump { target: Target::Direct(t), tail: false, .. } => {
                falls = self.goto(Dest::local(*t))?;
            }
            Control::Jump { target, .. } => {
                match target {
                    Target::Direct(t) => self.direct_site(*t),
                    Target::Dynamic(_) => self.indirect_site(),
                }
                let t = self.target(target)?;
                self.xfer(transfer::JUMP, transfer::ENTRY, t, 0);
            }
            Control::Branch { cond, taken, fallthrough } => {
                let c = self.val(cond)?;
                let c = self.as32(c);
                let next = self.cur + 1;
                if last && self.at_case_level() && self.local_case(*fallthrough) == Some(next) {
                    self.push32(c);
                    self.if_(|l| l.goto(*taken).map(|_| ()))?;
                    falls = true;
                } else {
                    self.push32(c);
                    self.if_else(|l| l.goto(*taken).map(|_| ()), |l| l.goto(*fallthrough).map(|_| ()))?;
                }
            }
            Control::Switch { target, cases, .. } => {
                let v = self.val(target)?;
                let v = self.as32(v);
                let key = match v {
                    S::L(l) => l,
                    S::C(_) => {
                        self.push32(v);
                        let l = self.t32();
                        self.set(l);
                        l
                    }
                };
                let mut seen = BTreeSet::new();
                let mut keys: Vec<(u32, usize)> = Vec::new();
                let mut dests = Vec::new();
                for c in cases {
                    if seen.insert(c.pc) {
                        keys.push((c.pc, dests.len()));
                        dests.push(*c);
                    }
                }
                keys.sort();
                self.bsearch(key, &keys, &mut |l, i| l.goto(dests[i]).map(|_| ()))?;
                self.halt(pc, abi::SHIM_UNKNOWN_TARGET, S::L(key));
            }
            Control::Call { target, continuation, .. } => {
                // A static call whose continuation is this handler's own
                // selector may invoke its callee directly: a return there
                // enters this handler again with that start.
                if self.selectors.contains(continuation) {
                    match target {
                        Target::Direct(t) => self.direct_site(*t),
                        Target::Dynamic(_) => self.indirect_site(),
                    }
                }
                let t = self.target(target)?;
                self.xfer(transfer::CALL, transfer::ENTRY, t, *continuation);
            }
            Control::Return { target, .. } => {
                let t = self.val(target)?;
                let t = self.as32(t);
                self.xfer(transfer::RETURN, transfer::RETURN_TARGET, t, 0);
            }
            Control::Fault(f) => self.raise(*f, insn),
            // The Unsupported statement has already stopped.
            Control::Stop(StopReason::Unsupported) => {}
            Control::Stop(r) => self.halt(pc, stop_code(*r), S::C(0)),
        }
        // Whatever follows a transfer is unreachable.
        if last && !falls {
            self.i(I::Unreachable);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sh {
    Shl,
    ShrU,
    ShrS,
}

/// MXCSR bits the guest's Pentium III implements (`H2_MXCSR_MASK`).
const MXCSR_MASK: u32 = 0x0000_ffbf;
