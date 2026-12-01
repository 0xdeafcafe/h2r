//! The value-set analysis of one function (lane P1): an abstract
//! interpretation over the lifted IR's blocks, joined at merges and widened
//! at loop heads. Registers, frame slots and flags hold [`Val`]s; every
//! memory operand and every indirect call or jump becomes a [`Site`].
//!
//! A call changes a register only as the callee's [`Summary`] says: a
//! register the callee is proven to leave alone keeps its value, any other
//! takes the callee's exit value translated to the caller, or the call's
//! register return ([`Root::Ret`]). No calling convention is assumed.
//! `docs/recompiler/locate/locate.md` ("Calls") has the rules.

use std::collections::{BTreeMap, BTreeSet};

use ir::{BinOp, CallKind, CastOp, Control, Expr, Flag, FlagValue, Gpr, IrFunction, RepKind, Segment, Slice, Stmt, SwitchShape, Target, UnOp, Value, Width};

use crate::bind::{Entry, Globals};
use crate::domain::{ALIGNED, Base, DEP_A4, DEP_A5, DEP_A6, DEP_A7, DEP_ARGS, DEP_ASSUMED, DEP_FLAGS, DEP_RESOURCES, Deps, INF, Reason, Root, Si, V, Val, dep_reg};
use crate::effect::{Signature, flag_bit, flag_index};
use crate::pin::CallEsp;
use crate::summary::Summary;

/// Bytes of the image that never change: constant tables and code
/// pointers in read-only sections.
pub trait Image {
    /// The little-endian value of `bytes` (1, 2 or 4) at `addr`, if every
    /// byte lies in a section the guest cannot write.
    fn read_only(&self, addr: u32, bytes: u32) -> Option<u32>;

    /// The word at `addr` as the loader leaves it, if `addr` lies in a
    /// writable section the loader fills before the game runs (none of
    /// the loader's own words: the kernel import slots, the TLS index).
    fn initial(&self, _addr: u32) -> Option<u32> {
        None
    }

    /// Which of `words` the image's bytes hold anywhere (a code pointer in
    /// a table, an immediate operand): a function whose entry is held may
    /// be called through a pointer. All of them unless the image says.
    fn holds(&self, words: &BTreeSet<u32>) -> BTreeSet<u32> {
        words.clone()
    }

    /// The words of the image's data sections, 4-aligned, that may be
    /// pointers into its writable sections (an initialised pointer lets a
    /// store through it reach that global).
    fn data_pointers(&self) -> Vec<u32> {
        Vec::new()
    }

    /// Which of `words` an aligned word of a data (not executable)
    /// section holds: a function pointer in a table or a global. Those
    /// [`Image::holds`] gives when the image does not say.
    fn data_holds(&self, words: &BTreeSet<u32>) -> BTreeSet<u32> {
        self.holds(words)
    }
}

/// No image: nothing is read-only, no section holds a word.
pub struct NoImage;

impl Image for NoImage {
    fn read_only(&self, _: u32, _: u32) -> Option<u32> {
        None
    }

    fn holds(&self, _: &BTreeSet<u32>) -> BTreeSet<u32> {
        BTreeSet::new()
    }
}

/// What an access or a transfer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Op {
    Load,
    Store,
    /// An indirect call's target.
    Call,
    /// An indirect jump's target (not a table jump).
    Jump,
    /// A table jump ([`ir::Control::Switch`]).
    Switch,
    /// A `ret`: `addr` is ESP before it. Anywhere but entry ESP, the
    /// return pops something other than the return address its caller
    /// pushed.
    Return,
}

impl Op {
    pub fn name(self) -> &'static str {
        match self {
            Op::Load => "load",
            Op::Store => "store",
            Op::Call => "call",
            Op::Jump => "jump",
            Op::Switch => "switch",
            Op::Return => "return",
        }
    }
}

/// One memory operand, or one indirect transfer.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub function: u32,
    pub pc: u32,
    pub op: Op,
    /// Bytes accessed (0 for a transfer).
    pub bytes: u32,
    /// Inside a `rep` string instruction: `addr` already spans the count.
    pub repeat: bool,
    /// The address is an offset in the fs segment.
    pub fs: bool,
    /// The address (or the transfer's target value).
    pub addr: Val,
    /// ESP was one known offset from entry here.
    pub esp_exact: bool,
    /// A transfer's resolved targets, when finite.
    pub targets: Option<Vec<u32>>,
    /// A call through a kernel import slot (resolved by its ordinal).
    pub kernel: Option<u32>,
    /// A store's value.
    pub value: Option<Val>,
}

/// A caller reading a register a callee wrote: the data flows the image's
/// custom conventions make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Relation {
    pub function: u32,
    /// The call that left the value.
    pub call: u32,
    /// The callee, when direct.
    pub callee: Option<u32>,
    pub reg: Gpr,
    /// The instruction that reads it.
    pub use_pc: u32,
    /// The value reached an address.
    pub as_pointer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Reg(Gpr),
    Slot(i32),
}

/// What a flag was last set from: `place - rhs` (a `cmp` or `sub`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cmp {
    place: Place,
    rhs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Flg {
    deps: Deps,
    cmp: Option<Cmp>,
    /// The flag's value when known (DF).
    known: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Slot {
    bytes: u8,
    val: Val,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct State {
    regs: [Val; 8],
    flags: [Flg; 7],
    slots: BTreeMap<i32, Slot>,
    /// Absent slots at or above this offset may have been written by
    /// someone else.
    wild_from: Option<i32>,
    /// A pointer into this frame was stored outside it.
    escaped: bool,
    /// The call that last wrote each register, when no instruction of this
    /// function has written it since.
    set_by: [Option<(u32, Option<u32>)>; 8],
    /// Slots written since the last call: an unresolved callee's arguments.
    pushed: BTreeSet<i32>,
    /// After a write to a register's low 8 or 16 bits: those bits, the
    /// dependencies of the value written, and the whole register it left.
    /// A read of the low bits while the register is still that value
    /// depends only on what was written (`mov bl, [m]` then `test bl, bl`
    /// does not read EBX).
    low: [Option<(u32, Deps, Val)>; 8],
}

fn esp() -> usize {
    Gpr::Esp.index()
}

impl State {
    /// The state at entry: each register and stack argument its own root,
    /// or the value its callers bind it to.
    fn entry(bind: Option<&Entry>) -> State {
        let regs = std::array::from_fn(|i| {
            let g = Gpr::ALL[i];
            if g == Gpr::Esp {
                return Val::of(Base::Frame, Si::single(0));
            }
            match bind.and_then(|b| b.regs[i].as_ref()) {
                Some(v) => v.clone().with_deps(dep_reg(g) | DEP_A4),
                None => Val::of(Base::Root(Root::Entry(g)), Si::single(0)).with_deps(dep_reg(g)),
            }
        });
        let flags = std::array::from_fn(|i| Flg {
            deps: 1 << (8 + i),
            cmp: None,
            // DF is clear at every entry (the Microsoft conventions all
            // require it); `docs/recompiler/locate/locate.md`, "Assumptions".
            known: (Flag::ALL[i] == Flag::Df).then_some(false),
        });
        let mut slots = BTreeMap::new();
        for (i, v) in bind.map_or(&[][..], |b| &b.args[..]).iter().enumerate() {
            if let Some(v) = v {
                slots.insert(4 + 4 * i as i32, Slot { bytes: 4, val: v.clone().with_deps(DEP_ARGS | DEP_A4) });
            }
        }
        State { regs, flags, slots, wild_from: None, escaped: false, set_by: [None; 8], pushed: BTreeSet::new(), low: Default::default() }
    }

    fn esp_offset(&self) -> Option<i32> {
        self.regs[esp()].frame_offset()
    }

    /// What reading an absent slot gives.
    fn implicit(&self, k: i32, bytes: u32) -> Val {
        if self.wild_from.is_some_and(|w| k >= w) {
            return Val::top(Reason::FrameClobbered);
        }
        if k >= 4 {
            return if bytes == 4 && k % 4 == 0 {
                Val::of(Base::Root(Root::Arg(k)), Si::single(0)).with_deps(DEP_ARGS)
            } else {
                Val::ints(Si::unsigned(bytes * 8)).with_deps(DEP_ARGS)
            };
        }
        if k == 0 && bytes == 4 {
            return Val::of(Base::Root(Root::Arg(0)), Si::single(0));
        }
        Val::top(Reason::Uninitialised)
    }

    fn read_slot(&self, k: i32, bytes: u32) -> Val {
        if let Some(s) = self.slots.get(&k)
            && u32::from(s.bytes) == bytes
        {
            return s.val.clone();
        }
        let end = k + bytes as i32;
        let overlaps = self.slots.range((k - 16)..end).any(|(&o, s)| o + i32::from(s.bytes) > k);
        if overlaps {
            let deps = self.slots.range((k - 16)..end).filter(|(o, s)| **o + i32::from(s.bytes) > k).fold(0, |d, (_, s)| d | s.val.deps);
            if bytes < 4 {
                // Part of a word: an integer that wide, whatever the word
                // held; the low part of a known constant is known.
                let mask = (1u32 << (bytes * 8)) - 1;
                return match self.slots.get(&k).filter(|s| u32::from(s.bytes) >= bytes).and_then(|s| s.val.as_const()) {
                    Some(c) => Val::konst(c & mask),
                    None => Val::ints(Si::unsigned(bytes * 8)),
                }
                .with_deps(deps);
            }
            return Val::top(Reason::PartialSlot).with_deps(deps);
        }
        self.implicit(k, bytes)
    }

    fn kill_overlapping(&mut self, k: i32, bytes: u32) {
        let end = k + bytes as i32;
        let gone: Vec<i32> = self.slots.range((k - 16)..end).filter(|(o, s)| **o + i32::from(s.bytes) > k).map(|(o, _)| *o).collect();
        for o in gone {
            self.slots.remove(&o);
        }
    }

    fn write_slot(&mut self, k: i32, bytes: u32, val: Val) {
        self.kill_overlapping(k, bytes);
        self.slots.insert(k, Slot { bytes: bytes.min(255) as u8, val });
        self.pushed.insert(k);
        self.forget_cmp_slots();
    }

    /// A slot narrowed by a branch: the same word, nothing else changes.
    fn write_slot_quiet(&mut self, k: i32, val: Val) {
        if self.slots.get(&k).is_none_or(|s| s.bytes == 4) {
            self.slots.insert(k, Slot { bytes: 4, val });
        }
    }

    /// `val` may or may not have been written at `k`.
    fn weak_slot(&mut self, k: i32, bytes: u32, val: &Val) {
        let old = self.read_slot(k, bytes);
        self.kill_overlapping(k, bytes);
        self.slots.insert(k, Slot { bytes: bytes.min(255) as u8, val: old.join(val) });
        self.forget_cmp_slots();
    }

    /// Every slot at or above `from` (all when `None`) may have changed.
    fn clobber_from(&mut self, from: Option<i32>, why: Reason) {
        for (o, s) in self.slots.iter_mut() {
            if from.is_none_or(|f| *o >= f) {
                s.val = Val::top(why).with_deps(s.val.deps);
            }
        }
        let f = from.unwrap_or(-(INF as i32 / 2));
        self.wild_from = Some(self.wild_from.map_or(f, |w| w.min(f)));
        self.forget_cmp_slots();
    }

    fn forget_cmp_slots(&mut self) {
        for f in &mut self.flags {
            if matches!(f.cmp, Some(Cmp { place: Place::Slot(_), .. })) {
                f.cmp = None;
            }
        }
    }

    fn forget_cmp_reg(&mut self, r: Gpr) {
        for f in &mut self.flags {
            if f.cmp.is_some_and(|c| c.place == Place::Reg(r)) {
                f.cmp = None;
            }
        }
    }

    fn join(&self, o: &State, widen: bool) -> State {
        let j = |a: &Val, b: &Val| if widen { a.widen(b) } else { a.join(b) };
        let regs = std::array::from_fn(|i| j(&self.regs[i], &o.regs[i]));
        let flags = std::array::from_fn(|i| {
            let (a, b) = (&self.flags[i], &o.flags[i]);
            Flg { deps: a.deps | b.deps, cmp: if a.cmp == b.cmp { a.cmp } else { None }, known: if a.known == b.known { a.known } else { None } }
        });
        let mut slots = BTreeMap::new();
        let keys: BTreeSet<i32> = self.slots.keys().chain(o.slots.keys()).copied().collect();
        for k in keys {
            let bytes = self.slots.get(&k).or(o.slots.get(&k)).map_or(4, |s| u32::from(s.bytes));
            let a = self.read_slot(k, bytes);
            let b = o.read_slot(k, bytes);
            slots.insert(k, Slot { bytes: bytes as u8, val: j(&a, &b) });
        }
        let wild_from = match (self.wild_from, o.wild_from) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let set_by = std::array::from_fn(|i| match (self.set_by[i], o.set_by[i]) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        });
        let low = std::array::from_fn(|i| if self.low[i] == o.low[i] { self.low[i].clone() } else { None });
        State { regs, flags, slots, wild_from, escaped: self.escaped || o.escaped, set_by, pushed: self.pushed.union(&o.pushed).copied().collect(), low }
    }

    /// Every value unknown: the state past the widening limit.
    fn give_up(&self) -> State {
        let mut s = self.clone();
        for (i, r) in s.regs.iter_mut().enumerate() {
            if i != esp() || r.frame_offset().is_none() {
                *r = Val::top(Reason::Widened).with_deps(r.deps);
            }
        }
        s.clobber_from(None, Reason::Widened);
        s
    }
}

/// How a branch's condition reads the flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Flag(Flag),
    /// CF or ZF (`jbe`).
    Be,
    /// SF xor OF (`jl`).
    L,
    /// ZF or (SF xor OF) (`jle`).
    Le,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cond {
    form: Form,
    neg: bool,
}

#[derive(Debug, Clone)]
struct T {
    val: Val,
    place: Option<Place>,
    cond: Option<Cond>,
    /// Loaded from a read-only table: (addresses, bytes).
    table: Option<(Si, u32)>,
    /// Read from a register a callee wrote: (call, callee, register).
    ret: Option<(u32, Option<u32>, Gpr)>,
}

impl T {
    fn of(val: Val) -> T {
        T { val, place: None, cond: None, table: None, ret: None }
    }
}

/// The callees summaries are read from, and what the image holds.
pub struct Cx<'a> {
    pub summaries: &'a BTreeMap<u32, Summary>,
    /// Functions of a recursive group still being settled: a call to one
    /// does not return yet.
    pub bottom: &'a BTreeSet<u32>,
    pub sigs: &'a BTreeMap<u32, Signature>,
    pub image: &'a dyn Image,
    /// Kernel ordinal to its stack cleanup in bytes.
    pub kernel: &'a BTreeMap<u32, u32>,
    /// What the function's callers bind its entry to (assumption A4).
    pub entry: Option<&'a Entry>,
    /// The globals with a value set (assumption A5).
    pub globals: Option<&'a Globals<'a>>,
    /// Registers (bit [`Gpr::index`]) an unresolved indirect call keeps
    /// and does not read (assumption A7); 0 assumes nothing.
    pub kept: u8,
}

/// The registers assumption A7 says an unresolved indirect call keeps:
/// EBX, ESI, EDI and EBP, which every Microsoft x86 convention preserves.
pub const CALLEE_SAVED: u8 = (1 << 3) | (1 << 5) | (1 << 6) | (1 << 7);

/// What call `c` does to ESP, from the callees and kernel exports `cx`
/// gives (the input of [`crate::pin::pins`]).
fn call_esp(cx: &Cx, c: &Control) -> CallEsp {
    match c {
        Control::Call { target: Target::Direct(t), .. } => match cx.summaries.get(t) {
            Some(s) if !s.returns => CallEsp::NoReturn,
            // A change only A1 gives (`ret n`, ESP at the return not
            // proven), or none, may be anything: a stack probe moves ESP
            // by EAX.
            Some(s) if s.esp_proven => s.esp_delta.map_or(CallEsp::Any, |d| CallEsp::Fixed(i64::from(d))),
            Some(_) => CallEsp::Any,
            None if cx.bottom.contains(t) => CallEsp::NoReturn,
            None => CallEsp::Unknown,
        },
        Control::Call { kind: CallKind::Kernel { ordinal, .. }, .. } => cx.kernel.get(ordinal).map_or(CallEsp::Unknown, |n| CallEsp::Fixed(4 + i64::from(*n))),
        _ => CallEsp::Unknown,
    }
}

/// What a call reaches.
enum Callee<'a> {
    Known(u32, &'a Summary),
    /// A recursive callee not settled yet: it does not return.
    Bottom(u32),
    Kernel(u32),
    Unknown(Reason, Option<u32>),
}

impl Acc {
    /// A use by this function's own instructions.
    fn own(&mut self, d: Deps) {
        self.uses |= d;
        self.own_uses |= d;
        self.own_deep |= d;
    }
    /// A use through a callee's summary.
    fn callee_uses(&mut self, d: Deps) {
        self.uses |= d;
    }
}

/// The function-wide facts every visit adds to.
#[derive(Debug, Default, Clone)]
pub(crate) struct Acc {
    pub uses: Deps,
    /// The part of `uses` this function's own instructions read, not
    /// through a callee's summary.
    pub own_uses: Deps,
    /// `own_uses` and what reaches a callee's `own_deep` (a register
    /// passed on to a callee whose own code reads it), not a callee's
    /// other uses.
    pub own_deep: Deps,
    pub unknown_uses: Deps,
    pub wt: Deps,
    pub wt_any: bool,
    pub esc: Deps,
    pub arg_writes: i32,
    pub arg_reads: i32,
    pub frame_wild: bool,
    pub exits: Option<([Val; 8], Option<i32>)>,
    /// A path leaves through an unresolved transfer.
    pub open_exit: bool,
}

/// Why ESP stopped being one offset from entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EspLoss {
    /// An instruction aligned it (`and esp, -16`): a bounded range.
    Aligned,
    /// An instruction computed it otherwise (`sub esp, eax`).
    Arithmetic,
    /// A callee whose summary gives no stack change (its returns disagree,
    /// or its own ESP is not static).
    Callee(u32),
    /// A kernel call whose cleanup is unknown.
    Kernel,
    /// An indirect call or jump the analysis could not resolve.
    Indirect,
    /// A direct callee with no summary (not lifted, or recursive and
    /// unsettled).
    NoSummary,
    /// Two paths met with different offsets, or a loop widened it.
    Join,
}

/// The result of one function.
#[derive(Debug, Clone)]
pub struct FnResult {
    pub sites: Vec<Site>,
    pub relations: Vec<Relation>,
    pub summary: Summary,
    /// The entry it was walked from: what its callers bind (A4).
    pub entry: Option<Entry>,
    /// Per direct callee, the join of what this function hands it at its
    /// calls and tail transfers, in the callee's terms.
    pub captures: BTreeMap<u32, Entry>,
    /// Addresses outside the function that a block runs on into (not a
    /// call or a tail transfer): another function entered that way has a
    /// caller the call graph does not show.
    pub(crate) outside: BTreeSet<u32>,
    /// Integer ranges that reached a register or memory: addresses that
    /// may be stored through elsewhere ([`crate::bind::Globals`]).
    pub(crate) escapes: Vec<(i64, i64)>,
    /// Global words a load looked up, with the value set it found.
    pub(crate) globals_read: BTreeMap<u32, Option<Si>>,
    /// Where ESP stopped being one offset from entry, and why.
    pub esp_lost: BTreeMap<u32, EspLoss>,
    /// The aligned frame, if the function has one: (the frame offset
    /// `and esp, -n` rounds down, n). Offset [`ALIGNED`] + j lies in
    /// frame + [offset + j - (n - 1), offset + j].
    pub align: Option<(i32, i32)>,
    /// Calls whose ESP change the function's returns pin (A6) and the walk
    /// applied: call pc to ESP after return minus the callee's entry ESP.
    pub pinned: BTreeMap<u32, i64>,
    /// Of those, the calls whose callee's change A1 assumed (`ret n`) and
    /// the pin replaced: a stack probe, which moves ESP down.
    pub over_a1: BTreeSet<u32>,
    /// Unresolved indirect calls across which A7 kept a register.
    pub kept_across: usize,
    /// Every callee whose summary the walk looked up, and whether it had
    /// one: a later pass whose summaries for them are the same gives the
    /// same result.
    pub(crate) consulted: BTreeMap<u32, bool>,
    /// Walked in the pass that produced it (not kept from the last).
    pub walked: bool,
}

pub(crate) struct Walk<'a> {
    f: &'a IrFunction,
    cx: &'a Cx<'a>,
    temps: Vec<Option<T>>,
    sites: Vec<Site>,
    rels: Vec<Relation>,
    cmp_cand: Option<Cmp>,
    rep: Option<Val>,
    acc: Acc,
    /// The function's aligned frame: (the frame offset it rounds down, the
    /// alignment). Set by the first `and` of an exact frame offset.
    align: std::cell::Cell<Option<(i32, i32)>>,
    captures: BTreeMap<u32, Entry>,
    outside: BTreeSet<u32>,
    escapes: Vec<(i64, i64)>,
    globals_read: BTreeMap<u32, Option<Si>>,
    esp_lost: BTreeMap<u32, EspLoss>,
    pins: BTreeMap<u32, i64>,
    pinned: BTreeMap<u32, i64>,
    over_a1: BTreeSet<u32>,
    kept_across: BTreeSet<u32>,
    consulted: std::cell::RefCell<BTreeMap<u32, bool>>,
}

/// Visits of a block before its input is widened.
const WIDEN_AFTER: u32 = 3;
/// Visits of a block before every value in its input is given up.
const GIVE_UP_AFTER: u32 = 16;
/// The most entries read from one constant table.
const MAX_TABLE: u64 = 256;
/// Stack words handed to a callee with no summary.
const ARG_WORDS: usize = 16;
/// The most stack words bound for one callee.
const MAX_ARG_WORDS: usize = 32;
/// Words of an object in the caller's frame, from the address a register
/// hands, bound for the callee (its vtable pointer and first fields).
const OBJECT_WORDS: i64 = 4;
/// The most words read from one writable table's value sets.
const MAX_GLOBAL_TABLE: u64 = 64;

fn width_bits(w: Width) -> u32 {
    match w {
        Width::W1 => 1,
        w => w.bits(),
    }
}

fn ints_of(w: Width) -> Si {
    Si::unsigned(width_bits(w).min(32))
}

/// Analyse `f` with the callees' summaries in `cx`.
pub fn analyse_function(f: &IrFunction, cx: &Cx) -> FnResult {
    let mut w = Walk {
        f,
        cx,
        temps: Vec::new(),
        sites: Vec::new(),
        rels: Vec::new(),
        cmp_cand: None,
        rep: None,
        acc: Acc::default(),
        align: std::cell::Cell::new(None),
        captures: BTreeMap::new(),
        outside: BTreeSet::new(),
        escapes: Vec::new(),
        globals_read: BTreeMap::new(),
        esp_lost: BTreeMap::new(),
        pins: BTreeMap::new(),
        pinned: BTreeMap::new(),
        over_a1: BTreeSet::new(),
        kept_across: BTreeSet::new(),
        consulted: std::cell::RefCell::new(BTreeMap::new()),
    };
    w.pins = crate::pin::pins(f, |c| {
        if let Control::Call { target: Target::Direct(t), .. } = c {
            w.consulted.borrow_mut().insert(*t, cx.summaries.contains_key(t));
        }
        call_esp(cx, c)
    });
    let mut input: BTreeMap<u32, State> = BTreeMap::from([(f.entry, State::entry(cx.entry))]);
    let mut work: BTreeSet<u32> = BTreeSet::from([f.entry]);
    let mut visits: BTreeMap<u32, u32> = BTreeMap::new();
    let mut done: BTreeMap<u32, (Vec<Site>, Vec<Relation>)> = BTreeMap::new();
    while let Some(pc) = work.pop_first() {
        let Some(b) = f.blocks.get(&pc) else { continue };
        let n = visits.entry(pc).or_default();
        *n += 1;
        let given_up = *n > GIVE_UP_AFTER;
        let mut st = input[&pc].clone();
        if given_up {
            st = st.give_up();
            input.insert(pc, st.clone());
        }
        w.sites.clear();
        w.rels.clear();
        let mut out: Vec<(u32, State)> = Vec::new();
        let mut alive = true;
        for i in &b.insns {
            w.temps.clear();
            w.cmp_cand = None;
            let ret_esp = matches!(i.control, Control::Return { .. }).then(|| st.regs[esp()].clone());
            w.stmts(&i.stmts, &mut st, i.pc);
            if let Some(e) = ret_esp {
                w.record(&st, i.pc, Op::Return, e, 4, false);
            }
            if matches!(i.control, Control::Next) {
                continue;
            }
            out = w.control(i, &mut st);
            alive = false;
            break;
        }
        if alive {
            // A block that runs off its end into the next.
            if let Some(last) = b.insns.last() {
                out.push((last.next_pc(), st.clone()));
            }
        }
        done.insert(pc, (std::mem::take(&mut w.sites), std::mem::take(&mut w.rels)));
        let widen = *n >= WIDEN_AFTER;
        for (s, t) in out {
            if !f.blocks.contains_key(&s) {
                w.outside.insert(s);
                continue;
            }
            let merged = match input.get(&s) {
                None => t,
                Some(prev) => {
                    let after = visits.get(&s).copied().unwrap_or(0);
                    if after > GIVE_UP_AFTER {
                        continue;
                    }
                    let j = prev.join(&t, widen || after >= WIDEN_AFTER);
                    if prev.esp_offset().is_some() && t.esp_offset().is_some() && j.esp_offset().is_none() {
                        w.esp_lost.entry(s).or_insert(EspLoss::Join);
                    }
                    j
                }
            };
            if input.get(&s) != Some(&merged) {
                input.insert(s, merged);
                work.insert(s);
            }
        }
    }
    let mut sites = Vec::new();
    let mut relations = Vec::new();
    for (s, r) in done.into_values() {
        sites.extend(s);
        relations.extend(r);
    }
    let sig = cx.sigs.get(&f.entry).copied().unwrap_or_default();
    w.escapes.sort_unstable();
    w.escapes.dedup();
    FnResult {
        sites,
        relations,
        summary: Summary::from_walk(&w.acc, &sig),
        entry: cx.entry.cloned(),
        captures: w.captures,
        outside: w.outside,
        escapes: w.escapes,
        globals_read: w.globals_read,
        esp_lost: w.esp_lost,
        align: w.align.get(),
        pinned: w.pinned,
        over_a1: w.over_a1,
        kept_across: w.kept_across.len(),
        consulted: w.consulted.into_inner(),
        walked: true,
    }
}

impl<'a> Walk<'a> {
    fn t(&self, v: &Value) -> Option<&T> {
        match v {
            Value::Temp(t) => self.temps.get(t.id as usize).and_then(|x| x.as_ref()),
            Value::Const { .. } => None,
        }
    }

    fn value(&self, v: &Value) -> Val {
        match v {
            Value::Const { bits, .. } => Val::konst(*bits as u32),
            Value::Temp(_) => self.t(v).map_or(Val::top(Reason::Arithmetic), |t| t.val.clone()),
        }
    }

    fn set(&mut self, id: u32, t: T) {
        let i = id as usize;
        if self.temps.len() <= i {
            self.temps.resize(i + 1, None);
        }
        self.temps[i] = Some(t);
    }

    fn ret_of(&self, vals: &[&Value]) -> Option<(u32, Option<u32>, Gpr)> {
        vals.iter().find_map(|v| self.t(v).and_then(|t| t.ret))
    }

    /// `a` and `b` are the same value: one temp, or two reads of one
    /// register.
    fn same(&self, a: &Value, b: &Value) -> bool {
        a == b
            || matches!(
                (self.t(a).and_then(|t| t.place), self.t(b).and_then(|t| t.place)),
                (Some(Place::Reg(p)), Some(Place::Reg(q))) if p == q
            )
    }

    fn expr(&self, w: Width, e: &Expr) -> T {
        if let Some(c) = e.fold(w) {
            return T::of(Val::konst(c as u32));
        }
        // `xor r, r` and `sub r, r`: zero, whatever `r` held.
        if let Expr::Binary { op: BinOp::Xor | BinOp::Sub, a, b } = e
            && w != Width::W1
            && self.same(a, b)
        {
            return T::of(Val::konst(0));
        }
        // `or r, -1` and `and r, 0`: all ones or zero, whatever `r` held
        // (`or esi, 0FFFFFFFFh` is how MSVC loads -1).
        if let Expr::Binary { op: op @ (BinOp::Or | BinOp::And), a, b } = e
            && w != Width::W1
            && width_bits(w) <= 32
        {
            let all = w.mask();
            let k = |v: &Value| match v {
                Value::Const { bits, .. } => Some(*bits & all),
                Value::Temp(_) => None,
            };
            for c in [k(a), k(b)].into_iter().flatten() {
                match op {
                    BinOp::Or if c == all => return T::of(Val::konst(all as u32)),
                    BinOp::And if c == 0 => return T::of(Val::konst(0)),
                    _ => {}
                }
            }
        }
        let deps = e.operands().fold(0, |d, v| d | self.value(v).deps);
        let ret = self.ret_of(&e.operands().collect::<Vec<_>>());
        let mut t = match e {
            Expr::Binary { op, a, b } => T::of(self.binary(*op, w, a, b)),
            Expr::Unary { op: UnOp::Not, a } if w == Width::W1 => {
                let mut t = T::of(Val::ints(Si::range(0, 1, 1)));
                t.cond = self.t(a).and_then(|x| x.cond).map(|c| Cond { neg: !c.neg, ..c });
                t
            }
            Expr::Unary { op, a } => {
                let v = self.value(a);
                T::of(match op {
                    UnOp::Neg => v.int_op(|s| Some(s.neg())),
                    UnOp::Parity => Val::ints(Si::range(0, 1, 1)),
                    UnOp::Ctz | UnOp::Clz => Val::ints(Si::range(0, i64::from(width_bits(w)), 1)),
                    _ => v.int_op(|_| Some(ints_of(w))),
                })
            }
            Expr::Compare { .. } => T::of(Val::ints(Si::range(0, 1, 1))),
            Expr::Cast { op, a } => {
                let v = self.value(a);
                let from = width_bits(a.width());
                let to = width_bits(w);
                let mut t = T::of(match op {
                    _ if to > 32 => Val::top(Reason::Arithmetic),
                    CastOp::Zext => v.int_op(|s| Some(if s.in_u32() && s.hi < (1i64 << from.min(32)) { s } else { Si::unsigned(from) })),
                    CastOp::Sext => v.int_op(|s| {
                        let half = 1i64 << (from - 1).min(31);
                        Some(if s.lo >= 0 && s.hi < half { s } else { Si::range(-half, half - 1, 1) })
                    }),
                    CastOp::Trunc if to == 32 && from > 32 => v.int_op(|s| Some(if s.in_u32() { s } else { Si::unsigned(32) })),
                    CastOp::Trunc if to == 32 => v,
                    CastOp::Trunc => v.int_op(|s| Some(if s.in_u32() && s.hi < (1i64 << to) { s } else { Si::unsigned(to) })),
                });
                if *op == CastOp::Trunc && to == 1 {
                    t.cond = self.t(a).and_then(|x| x.cond);
                }
                t
            }
            Expr::Select { cond, a, b } => match self.value(cond).as_const() {
                Some(c) => T::of(if c != 0 { self.value(a) } else { self.value(b) }),
                None => T::of(self.value(a).join(&self.value(b))),
            },
        };
        if w == Width::W1
            && let Expr::Binary { op, a, b } = e
            && let (Some(x), Some(y)) = (self.t(a).and_then(|t| t.cond), self.t(b).and_then(|t| t.cond))
            && !x.neg
            && !y.neg
        {
            use Form::*;
            let pair = |p: Form, q: Form| (x.form == p && y.form == q) || (x.form == q && y.form == p);
            t.cond = match op {
                BinOp::Or if pair(Flag(ir::Flag::Cf), Flag(ir::Flag::Zf)) => Some(Cond { form: Be, neg: false }),
                BinOp::Xor if pair(Flag(ir::Flag::Sf), Flag(ir::Flag::Of)) => Some(Cond { form: L, neg: false }),
                BinOp::Or if pair(Flag(ir::Flag::Zf), L) => Some(Cond { form: Le, neg: false }),
                _ => None,
            };
        }
        t.val.deps |= deps;
        t.ret = ret;
        t
    }

    fn binary(&self, op: BinOp, w: Width, a: &Value, b: &Value) -> Val {
        let (x, y) = (self.value(a), self.value(b));
        let deps = x.deps | y.deps;
        if width_bits(w) > 32 {
            return Val::top(Reason::Arithmetic).with_deps(deps);
        }
        let k = y.as_const().map(i64::from);
        let r = match op {
            BinOp::Add => x.add(&y),
            BinOp::Sub => x.sub(&y),
            BinOp::Mul => match (x.as_const(), y.as_const()) {
                (_, Some(c)) => x.int_op(|s| Some(s.scale(i64::from(c as i32)))),
                (Some(c), _) => y.int_op(|s| Some(s.scale(i64::from(c as i32)))),
                _ => match (x.as_ints(), y.as_ints()) {
                    (Some(p), Some(q)) if p.bounded() && q.bounded() => {
                        let c = [p.lo * q.lo, p.lo * q.hi, p.hi * q.lo, p.hi * q.hi];
                        Val::ints(Si::range(*c.iter().min().unwrap(), *c.iter().max().unwrap(), 1))
                    }
                    _ => Val::top(Reason::Arithmetic),
                },
            },
            BinOp::Shl => match k {
                Some(k) if k < 32 => x.int_op(|s| Some(s.scale(1i64 << k))),
                _ => x.int_op(|_| Some(ints_of(w))),
            },
            BinOp::Shr | BinOp::Sar => match k {
                Some(k) if k < 32 => x.int_op(|s| if s.in_u32() { Some(Si::range(s.lo >> k, s.hi >> k, 1)) } else { Some(ints_of(w)) }),
                _ => x.int_op(|_| Some(ints_of(w))),
            },
            BinOp::And => {
                if a == b {
                    x.clone()
                } else {
                    match k {
                        // The frame rounded down to 2^n (`and esp, -16`): the
                        // aligned frame, where offsets are exact again.
                        Some(m) if self.aligned(&x, m as u32).is_some() => self.aligned(&x, m as u32).unwrap(),
                        // A pointer rounded down to 2^n.
                        Some(m)
                            if x.as_ints().is_none() && (m as u32).leading_ones() + (m as u32).trailing_zeros() == 32 && (m as u32).trailing_zeros() > 0 =>
                        {
                            let low = (1i64 << (m as u32).trailing_zeros()) - 1;
                            x.map(|b, s| Some((b, s.add(&Si::range(-low, 0, 1)))), Reason::Arithmetic)
                        }
                        Some(m) => match x.as_ints() {
                            Some(s) if s.in_u32() => Val::ints(Si::range(0, s.hi.min(m), 1)),
                            _ => Val::ints(Si::range(0, m, 1)),
                        },
                        None => match (x.as_ints(), y.as_ints()) {
                            (Some(p), Some(q)) if p.in_u32() || q.in_u32() => {
                                let hi = if p.in_u32() && q.in_u32() {
                                    p.hi.min(q.hi)
                                } else if p.in_u32() {
                                    p.hi
                                } else {
                                    q.hi
                                };
                                Val::ints(Si::range(0, hi, 1))
                            }
                            (Some(_), Some(_)) => Val::ints(ints_of(w)),
                            _ => Val::top(Reason::Arithmetic),
                        },
                    }
                }
            }
            BinOp::Or | BinOp::Xor => match (x.as_ints(), y.as_ints()) {
                (Some(p), Some(q)) if p.in_u32() && q.in_u32() => {
                    let m = p.hi.max(q.hi) as u64;
                    let top = if m == 0 { 0 } else { (m + 1).next_power_of_two() - 1 };
                    Val::ints(Si::range(0, (top as i64).min((1i64 << 32) - 1), 1))
                }
                (Some(_), Some(_)) => Val::ints(ints_of(w)),
                _ => Val::top(Reason::Arithmetic),
            },
            BinOp::Urem => match k {
                Some(k) if k > 0 => Val::ints(Si::range(0, k - 1, 1)),
                _ => x.int_op(|_| Some(ints_of(w))),
            },
            BinOp::Udiv => match k {
                Some(k) if k > 0 => x.int_op(|s| if s.in_u32() { Some(Si::range(s.lo / k, s.hi / k, 1)) } else { Some(ints_of(w)) }),
                _ => x.int_op(|_| Some(ints_of(w))),
            },
            _ => match (x.as_ints(), y.as_ints()) {
                (Some(_), Some(_)) => Val::ints(ints_of(w)),
                _ => Val::top(Reason::Arithmetic),
            },
        };
        r.with_deps(deps)
    }

    // ---- memory -------------------------------------------------------------

    /// The value a load of `bytes` at `addr` gives.
    fn load_value(&mut self, st: &State, addr: &Val, seg: Segment, bytes: u32) -> Val {
        let deps = addr.deps;
        let small = || {
            if bytes <= 4 { Val::ints(Si::unsigned(bytes * 8)) } else { Val::top(Reason::FloatOrVector) }
        };
        let Some(pairs) = addr.set() else {
            return if bytes == 4 { Val::top(Reason::LoadedFromUnknown) } else { small() }.with_deps(deps);
        };
        if seg == Segment::Fs {
            return match addr.as_const() {
                Some(k) if bytes == 4 => Val::of(Base::Root(Root::Tls(k)), Si::single(0)),
                _ => small(),
            }
            .with_deps(deps);
        }
        let mut out: Option<Val> = None;
        for &(b, si) in pairs {
            let v = match b {
                Base::Frame => match si.single_value() {
                    Some(k) => st.read_slot(k as i32, bytes),
                    None if si.bounded() && si.count() <= 16 => {
                        let mut v: Option<Val> = None;
                        let mut k = si.lo;
                        while k <= si.hi {
                            let r = st.read_slot(k as i32, bytes);
                            v = Some(v.map_or(r.clone(), |a| a.join(&r)));
                            k += i64::from(si.stride.max(1));
                        }
                        v.unwrap_or_else(|| Val::top(Reason::PartialSlot))
                    }
                    None => Val::top(Reason::PartialSlot),
                },
                Base::Abs => match si.single_value() {
                    Some(a) => match self.cx.image.read_only(a as u32, bytes) {
                        Some(c) => Val::konst(c),
                        None if bytes == 4 => self.global_word(a as u32),
                        None => small(),
                    },
                    None => match self.table(&si, bytes) {
                        Some(vals) => vals.iter().fold(None, |acc: Option<Val>, &c| Some(acc.map_or(Val::konst(c), |a| a.join(&Val::konst(c))))).unwrap(),
                        None if bytes == 4 => self
                            .global_table(&si)
                            .unwrap_or_else(|| Val::of(Base::Deep(Root::Global(si.lo.clamp(0, i64::from(u32::MAX)) as u32)), Si::single(0))),
                        None => small(),
                    },
                },
                Base::Near(c) if bytes == 4 => Val::of(Base::Deep(Root::Global(c)), Si::single(0)),
                Base::Root(r) if bytes == 4 => match si.single_value() {
                    Some(k) => Val::of(Base::Field(r, k as i32), Si::single(0)),
                    None => Val::of(Base::Deep(r), Si::single(0)),
                },
                Base::Field(r, _) | Base::Deep(r) if bytes == 4 => Val::of(Base::Deep(r), Si::single(0)),
                _ => small(),
            };
            out = Some(match out {
                None => v,
                Some(a) => a.join(&v),
            });
        }
        out.unwrap_or_else(|| Val::top(Reason::LoadedFromUnknown)).with_deps(deps)
    }

    /// The word held at global `a`: its value set when it has one (A5),
    /// else the global's root.
    fn global_word(&mut self, a: u32) -> Val {
        let set = self.cx.globals.and_then(|g| g.get(a));
        self.globals_read.insert(a, set);
        match set {
            Some(si) => Val::ints(si).with_deps(DEP_A5),
            None => Val::of(Base::Root(Root::Global(a)), Si::single(0)),
        }
    }

    /// The words of a writable table at `si`, when every one has a value
    /// set and there are few (A5).
    fn global_table(&mut self, si: &Si) -> Option<Val> {
        if !si.bounded() || si.count() > MAX_GLOBAL_TABLE || !si.in_u32() {
            return None;
        }
        let mut out: Option<Val> = None;
        let mut a = si.lo;
        loop {
            let set = self.cx.globals.and_then(|g| g.get(a as u32));
            self.globals_read.insert(a as u32, set);
            let v = Val::ints(set?);
            out = Some(out.map_or(v.clone(), |o| o.join(&v)));
            if a >= si.hi || si.stride == 0 {
                break;
            }
            a += i64::from(si.stride);
        }
        out.map(|v| v.with_deps(DEP_A5))
    }

    /// `x & m` when `x` is one frame offset and `m` is `-2^n`: an offset in
    /// the aligned frame ([`ALIGNED`]). The function's first such rounding
    /// fixes the aligned frame; another rounding is in it only when it
    /// lies a multiple of the alignment away.
    fn aligned(&self, x: &Val, m: u32) -> Option<Val> {
        let size = m.wrapping_neg();
        if !size.is_power_of_two() || !(2..=0x1000).contains(&size) {
            return None;
        }
        let size = size as i32;
        let k = x.frame_offset()?;
        let deps = x.deps;
        if k < ALIGNED / 2 {
            // Already in the aligned frame: a coarser or equal rounding of
            // an offset it divides changes nothing.
            let (_, s) = self.align.get()?;
            return (size <= s && (k - ALIGNED).rem_euclid(size) == 0).then(|| x.clone());
        }
        let (k0, s) = match self.align.get() {
            None => {
                self.align.set(Some((k, size)));
                (k, size)
            }
            Some(a) => a,
        };
        (s == size && (k - k0).rem_euclid(size) == 0).then(|| Val::of(Base::Frame, Si::single(i64::from(ALIGNED + (k - k0)))).with_deps(deps))
    }

    /// A store at frame key `k` of `bytes` may also have written the
    /// slots of the other frame (plain or aligned) that overlap it: they
    /// may have changed.
    fn alias(&self, st: &mut State, k: i32, bytes: u32) {
        let Some((k0, size)) = self.align.get() else { return };
        let b = bytes as i32;
        // aligned + j lies in [frame + k0 + j - (size - 1), frame + k0 + j].
        let (lo, hi) = if k < ALIGNED / 2 {
            let j = k - ALIGNED;
            (k0 + j - (size - 1) - 16, k0 + j + b)
        } else {
            (ALIGNED + k - k0 - 16, ALIGNED + k + b - k0 + size - 1)
        };
        let hit: Vec<i32> = st.slots.range(lo + 1..hi).map(|(o, _)| *o).collect();
        for o in hit {
            if let Some(s) = st.slots.get_mut(&o) {
                s.val = Val::top(Reason::FrameClobbered).with_deps(s.val.deps);
            }
        }
    }

    /// `v` reached a register or memory: a known address in it may be
    /// stored through by code that cannot name it.
    fn escape(&mut self, v: &Val) {
        let Some(pairs) = v.set() else { return };
        for (b, si) in pairs {
            match b {
                Base::Abs if si.bounded() && si.hi >= 0x1_0000 && si.hi - si.lo <= crate::report::TIGHT => self.escapes.push((si.lo, si.hi)),
                Base::Near(c) => self.escapes.push((i64::from(*c), i64::from(*c))),
                _ => {}
            }
        }
    }

    /// The entries of a read-only table at `si`, when there are few.
    fn table(&self, si: &Si, bytes: u32) -> Option<Vec<u32>> {
        if !si.bounded() || si.count() > MAX_TABLE || !si.in_u32() {
            return None;
        }
        let mut out = Vec::new();
        let mut a = si.lo;
        loop {
            out.push(self.cx.image.read_only(a as u32, bytes)?);
            if a >= si.hi || si.stride == 0 {
                break;
            }
            a += i64::from(si.stride);
        }
        Some(out)
    }

    /// A store's effect on the frame and on the function's write facts.
    fn store_effect(&mut self, st: &mut State, addr: &Val, seg: Segment, val: &Val, bytes: u32) {
        let own_frame = addr.set().is_some_and(|s| s.iter().all(|(b, _)| *b == Base::Frame));
        if !own_frame {
            if val.has_frame() {
                st.escaped = true;
            }
            self.acc.esc |= val.deps;
            self.acc.own(val.deps);
            self.acc.wt |= addr.deps;
            let reachable = match addr.set() {
                None => true,
                Some(s) => s.iter().any(|(b, _)| {
                    matches!(b, Base::Field(..) | Base::Deep(_) | Base::Root(Root::Global(_) | Root::Tls(_) | Root::Ret { .. } | Root::Alloc(_)))
                }),
            };
            self.acc.wt_any |= reachable || seg == Segment::Fs;
            // A store through a pointer that may be this frame's.
            if st.escaped && reachable {
                st.clobber_from(None, Reason::FrameClobbered);
            }
        }
        if seg == Segment::Fs {
            return;
        }
        let Some(pairs) = addr.set() else { return };
        let single = pairs.len() == 1;
        for &(b, si) in pairs {
            if b != Base::Frame {
                continue;
            }
            if si.hi + i64::from(bytes) > 4 {
                if si.hi >= INF {
                    self.acc.frame_wild = true;
                } else {
                    self.acc.arg_writes = self.acc.arg_writes.max((si.hi + i64::from(bytes)) as i32);
                }
            }
            match si.single_value() {
                Some(k) if single => {
                    st.write_slot(k as i32, bytes, val.clone());
                    self.alias(st, k as i32, bytes);
                }
                Some(k) => {
                    st.weak_slot(k as i32, bytes, val);
                    self.alias(st, k as i32, bytes);
                }
                None if si.bounded() && si.count() <= 64 => {
                    let mut k = si.lo;
                    while k <= si.hi {
                        st.weak_slot(k as i32, bytes, val);
                        self.alias(st, k as i32, bytes);
                        k += i64::from(si.stride.max(1));
                    }
                }
                None => st.clobber_from(if si.lo > -INF { Some(si.lo as i32) } else { None }, Reason::FrameClobbered),
            }
        }
    }

    fn record(&mut self, st: &State, pc: u32, op: Op, addr: Val, bytes: u32, fs: bool) {
        self.sites.push(Site {
            function: self.f.entry,
            pc,
            op,
            bytes,
            repeat: self.rep.is_some(),
            fs,
            addr,
            esp_exact: st.esp_offset().is_some(),
            targets: None,
            kernel: None,
            value: None,
        });
    }

    fn pointer_use(&mut self, addr: &Value, pc: u32) {
        if let Some((call, callee, reg)) = self.t(addr).and_then(|t| t.ret) {
            self.rels.push(Relation { function: self.f.entry, call, callee, reg, use_pc: pc, as_pointer: true });
        }
    }

    // ---- statements ---------------------------------------------------------

    fn stmts(&mut self, list: &[Stmt], st: &mut State, pc: u32) {
        for s in list {
            match s {
                Stmt::Assign { dst, expr } => {
                    let t = self.expr(dst.width, expr);
                    if let Expr::Binary { op: BinOp::Sub, a, b } = expr
                        && dst.width == Width::W32
                        && let (Some(place), Some(c)) = (self.t(a).and_then(|t| t.place), self.value(b).as_const())
                    {
                        self.cmp_cand = Some(Cmp { place, rhs: i64::from(c) });
                    }
                    self.set(dst.id, t);
                }
                Stmt::ReadReg { dst, reg, slice } => {
                    let r = &st.regs[reg.index()];
                    let v = match slice {
                        Slice::Full => r.clone(),
                        Slice::Low8 | Slice::Low16 => {
                            let bits = slice.width().bits();
                            let mask = (1i64 << bits) - 1;
                            // The low bits a partial write left depend only
                            // on what it wrote; the value is the one the
                            // whole register gives.
                            let deps = match &st.low[reg.index()] {
                                Some((b, d, whole)) if *b >= bits && whole == r => *d,
                                _ => r.deps,
                            };
                            match r.as_ints() {
                                Some(s) if s.is_single() => Val::konst((s.lo & mask) as u32),
                                Some(s) if s.lo >= 0 && s.hi <= mask => Val::ints(s),
                                _ => Val::ints(Si::unsigned(bits)),
                            }
                            .with_deps(deps)
                        }
                        Slice::High8 => match r.as_const() {
                            Some(c) => Val::konst((c >> 8) & 0xff),
                            None => Val::ints(Si::unsigned(8)),
                        }
                        .with_deps(r.deps),
                    };
                    let mut t = T::of(v);
                    if *slice == Slice::Full {
                        t.place = Some(Place::Reg(*reg));
                    }
                    if let Some((call, callee)) = st.set_by[reg.index()]
                        && !matches!(reg, Gpr::Esp)
                    {
                        t.ret = Some((call, callee, *reg));
                        self.rels.push(Relation { function: self.f.entry, call, callee, reg: *reg, use_pc: pc, as_pointer: false });
                    }
                    self.set(dst.id, t);
                }
                Stmt::WriteReg { reg, slice, value } => {
                    let v = self.value(value);
                    if *slice == Slice::Full && *reg != Gpr::Esp {
                        self.escape(&v);
                    }
                    if *reg == Gpr::Esp && st.esp_offset().is_some() && (*slice != Slice::Full || v.frame_offset().is_none()) {
                        let aligned = *slice == Slice::Full && matches!(v.set(), Some([(Base::Frame, si)]) if si.bounded());
                        self.esp_lost.entry(pc).or_insert(if aligned { EspLoss::Aligned } else { EspLoss::Arithmetic });
                    }
                    let i = reg.index();
                    st.regs[i] = match slice {
                        Slice::Full => v.clone(),
                        _ => {
                            let old = &st.regs[i];
                            let bits = slice.width().bits() + slice.shift();
                            let deps = old.deps | v.deps;
                            match (old.as_ints(), v.as_ints()) {
                                (Some(o), Some(n)) if o.is_single() && n.is_single() => {
                                    let m = ((1i64 << slice.width().bits()) - 1) << slice.shift();
                                    Val::konst((((o.lo & !m) | ((n.lo << slice.shift()) & m)) & 0xffff_ffff) as u32)
                                }
                                (Some(o), Some(n)) if o.lo >= 0 && o.hi < (1i64 << bits) && slice.shift() == 0 => {
                                    Val::ints(n.join(&Si::range(0, (1i64 << bits) - 1, 1)).meet(0, (1i64 << bits) - 1).unwrap_or(n))
                                }
                                (Some(_), Some(_)) => Val::ints(Si::unsigned(32)),
                                _ => Val::top(Reason::PartialRegister),
                            }
                            .with_deps(deps)
                        }
                    };
                    let bits = slice.width().bits();
                    st.low[i] = match slice {
                        Slice::Full => None,
                        Slice::Low8 | Slice::Low16 => Some((bits, v.deps, st.regs[i].clone())),
                        // A write to bits 8 to 15 leaves bits 0 to 7.
                        Slice::High8 => match st.low[i].take() {
                            Some((b, lv, _)) if b == 8 => Some((8, lv, st.regs[i].clone())),
                            _ => None,
                        },
                    };
                    st.set_by[i] = None;
                    st.forget_cmp_reg(*reg);
                }
                Stmt::ReadFlag { dst, flag } => {
                    let fl = &st.flags[flag_index(*flag)];
                    let v = match fl.known {
                        Some(b) => Val::konst(u32::from(b)),
                        None => Val::ints(Si::range(0, 1, 1)),
                    };
                    let mut t = T::of(v.with_deps(fl.deps));
                    t.cond = Some(Cond { form: Form::Flag(*flag), neg: false });
                    self.set(dst.id, t);
                }
                Stmt::WriteFlag { flag, value } => {
                    let i = flag_index(*flag);
                    let (deps, known) = match value {
                        FlagValue::Defined(v) => {
                            let x = self.value(v);
                            (x.deps, x.as_const().map(|c| c != 0))
                        }
                        FlagValue::Undefined => (0, Some(false)),
                    };
                    let cmp = if matches!(flag, Flag::Cf | Flag::Zf | Flag::Sf | Flag::Of) { self.cmp_cand } else { None };
                    st.flags[i] = Flg { deps, cmp, known };
                }
                Stmt::ReadEflags { dst } => {
                    let deps = st.flags.iter().fold(0, |d, f| d | f.deps);
                    self.set(dst.id, T::of(Val::top(Reason::Flags).with_deps(deps)));
                }
                Stmt::WriteEflags { value, mask } => {
                    let v = self.value(value);
                    for (i, f) in Flag::ALL.iter().enumerate() {
                        if mask & (1 << f.eflags_bit()) != 0 {
                            st.flags[i] = Flg { deps: v.deps, cmp: None, known: v.as_const().map(|c| c & (1 << f.eflags_bit()) != 0) };
                        }
                    }
                }
                Stmt::ReadXmm { dst, .. } | Stmt::ReadMmx { dst, .. } => self.set(dst.id, T::of(Val::top(Reason::FloatOrVector))),
                Stmt::WriteXmm { .. } | Stmt::WriteMmx { .. } => {}
                Stmt::Load { dst, addr } => {
                    let a = self.value(&addr.offset);
                    let a = self.extend(a, dst.width.bytes());
                    self.acc.own(a.deps);
                    self.pointer_use(&addr.offset, pc);
                    if addr.seg == Segment::Flat
                        && let Some(pairs) = a.set()
                    {
                        for (b, si) in pairs {
                            if *b == Base::Frame && si.hi >= 4 {
                                self.acc.arg_reads = self.acc.arg_reads.max((si.hi.min(1 << 20) + i64::from(dst.width.bytes())) as i32);
                            }
                        }
                    }
                    let bytes = dst.width.bytes();
                    let v = self.load_value(st, &a, addr.seg, bytes);
                    let mut t = T::of(v);
                    if dst.width == Width::W32
                        && let Some(k) = a.frame_offset()
                        && self.rep.is_none()
                    {
                        t.place = Some(Place::Slot(k));
                    }
                    if addr.seg == Segment::Flat
                        && let Some(si) = a.as_ints()
                        && !si.is_single()
                        && self.table(&si, bytes).is_some()
                    {
                        t.table = Some((si, bytes));
                    }
                    self.record(st, pc, Op::Load, a, bytes, addr.seg == Segment::Fs);
                    self.set(dst.id, t);
                }
                Stmt::Store { addr, value } => {
                    let a = self.value(&addr.offset);
                    let bytes = value.width().bytes();
                    let a = self.extend(a, bytes);
                    let v = if value.width().bits() > 32 { Val::top(Reason::FloatOrVector) } else { self.value(value) };
                    self.acc.own(a.deps);
                    self.pointer_use(&addr.offset, pc);
                    self.store_effect(st, &a, addr.seg, &v, bytes);
                    self.escape(&v);
                    self.record(st, pc, Op::Store, a, bytes, addr.seg == Segment::Fs);
                    if let Some(s) = self.sites.last_mut() {
                        s.value = Some(v);
                    }
                }
                Stmt::FaultIf { cond, .. } | Stmt::StopIf { cond, .. } => {
                    self.acc.own(self.value(cond).deps);
                }
                Stmt::If { cond, then, otherwise } => {
                    let c = self.value(cond);
                    self.acc.own(c.deps);
                    match c.as_const() {
                        Some(1) => self.stmts(then, st, pc),
                        Some(_) => self.stmts(otherwise, st, pc),
                        None => {
                            let mut a = st.clone();
                            let mut b = st.clone();
                            self.stmts(then, &mut a, pc);
                            self.stmts(otherwise, &mut b, pc);
                            *st = a.join(&b, false);
                        }
                    }
                }
                Stmt::Intrinsic { args, dsts, .. } => {
                    for a in args {
                        self.acc.own(self.value(a).deps);
                    }
                    for d in dsts {
                        let r = if d.width.bits() <= 32 { Reason::Intrinsic } else { Reason::FloatOrVector };
                        self.set(d.id, T::of(Val::top(r)));
                    }
                }
                Stmt::Repeat { kind, body } => self.repeat(*kind, body, st, pc),
                Stmt::LazyFlags(l) => {
                    let deps = l.args.iter().fold(0, |d, v| d | self.value(v).deps);
                    for (f, _) in &l.formula.flags {
                        st.flags[flag_index(*f)] = Flg { deps, cmp: None, known: None };
                    }
                }
                Stmt::Unsupported { .. } => {}
            }
        }
    }

    /// Inside a `rep`, an access at `a` covers every iteration.
    fn extend(&self, a: Val, bytes: u32) -> Val {
        match &self.rep {
            None => a,
            Some(n) => match n.as_ints() {
                Some(s) if s.bounded() && s.in_u32() => {
                    let last = (s.hi - 1).max(0) * i64::from(bytes);
                    a.add(&Val::ints(Si::range(0, last, u64::from(bytes))))
                }
                _ => a.add(&Val::top(Reason::UnboundedIndex)),
            },
        }
    }

    fn repeat(&mut self, kind: RepKind, body: &[Stmt], st: &mut State, pc: u32) {
        let ecx = st.regs[Gpr::Ecx.index()].clone();
        self.acc.own(ecx.deps);
        let count = ecx.as_ints().filter(|s| s.in_u32()).map_or(Val::top(Reason::UnboundedIndex), Val::ints);
        let before = st.clone();
        self.rep = Some(count.clone());
        let mut after = st.clone();
        self.stmts(body, &mut after, pc);
        self.rep = None;
        let n = count.as_ints().filter(|s| s.bounded());
        for g in [Gpr::Esi, Gpr::Edi, Gpr::Eax] {
            let i = g.index();
            if after.regs[i] == before.regs[i] {
                continue;
            }
            let step = after.regs[i].sub(&before.regs[i]).as_const().map(|c| i64::from(c as i32));
            after.regs[i] = match (step, n) {
                (Some(d), Some(n)) => before.regs[i].add(&Val::ints(Si::range((n.hi * d).min(0), (n.hi * d).max(0), d.unsigned_abs()))),
                _ => before.regs[i].join(&after.regs[i]).add(&Val::top(Reason::UnboundedIndex)),
            }
            .with_deps(after.regs[i].deps);
        }
        after.regs[Gpr::Ecx.index()] = match (kind, n) {
            (RepKind::Rep, _) => Val::konst(0),
            (_, Some(n)) => Val::ints(Si::range(0, n.hi, 1)),
            _ => Val::ints(Si::unsigned(32)),
        }
        .with_deps(ecx.deps);
        // Zero iterations leave the flags and memory as they were.
        *st = before.join(&after, false);
        st.regs = after.regs;
    }

    // ---- transfers ----------------------------------------------------------

    /// The successors of the instruction that ends a block, with their states.
    fn control(&mut self, i: &ir::IrInsn, st: &mut State) -> Vec<(u32, State)> {
        let pc = i.pc;
        match &i.control {
            Control::Next => vec![(i.next_pc(), st.clone())],
            Control::Jump { target: Target::Direct(t), tail: false, .. } => vec![(*t, st.clone())],
            Control::Jump { target: Target::Direct(t), tail: true, .. } => {
                self.tail(st, pc, *t);
                Vec::new()
            }
            Control::Jump { target: Target::Dynamic(v), kind, .. } => {
                let callees = self.transfer_site(st, pc, Op::Jump, v, *kind);
                for c in callees {
                    let mut s = st.clone();
                    if self.apply(&mut s, pc, &c) {
                        self.exit(&s);
                    }
                }
                Vec::new()
            }
            Control::Branch { cond, taken, fallthrough } => {
                let c = self.value(cond);
                self.acc.own(c.deps);
                let form = self.t(cond).and_then(|t| t.cond);
                let mut out = Vec::new();
                for (d, truth) in [(taken, true), (fallthrough, false)] {
                    if c.as_const().is_some_and(|k| (k != 0) != truth) {
                        continue;
                    }
                    let mut s = st.clone();
                    if let Some(f) = form
                        && !refine(&mut s, f, truth)
                    {
                        continue;
                    }
                    if d.tail {
                        self.tail(&mut s, pc, d.pc);
                    } else {
                        out.push((d.pc, s));
                    }
                }
                out
            }
            Control::Switch { target, shape, cases, .. } => {
                let v = self.value(target);
                self.acc.own(v.deps);
                let mut targets: Vec<u32> = cases.iter().map(|d| d.pc).collect();
                targets.sort_unstable();
                targets.dedup();
                let resolved = !matches!(shape, SwitchShape::Unbounded);
                self.sites.push(Site {
                    function: self.f.entry,
                    pc,
                    op: Op::Switch,
                    bytes: 0,
                    repeat: false,
                    fs: false,
                    addr: v,
                    esp_exact: st.esp_offset().is_some(),
                    targets: resolved.then_some(targets),
                    kernel: None,
                    value: None,
                });
                let mut out = Vec::new();
                for d in cases {
                    if d.tail {
                        let mut s = st.clone();
                        self.tail(&mut s, pc, d.pc);
                    } else {
                        out.push((d.pc, st.clone()));
                    }
                }
                out
            }
            Control::Call { target, continuation, kind, .. } => {
                let callees = match target {
                    Target::Direct(t) => vec![self.callee(*t)],
                    Target::Dynamic(v) => self.transfer_site(st, pc, Op::Call, v, *kind),
                };
                let mut after: Option<State> = None;
                for c in &callees {
                    let mut s = st.clone();
                    if self.apply(&mut s, pc, c) {
                        after = Some(match after {
                            None => s,
                            Some(a) => a.join(&s, false),
                        });
                    }
                }
                let Some(mut after) = after else {
                    return Vec::new();
                };
                if self.f.blocks.contains_key(continuation) {
                    vec![(*continuation, after)]
                } else {
                    self.tail(&mut after, pc, *continuation);
                    Vec::new()
                }
            }
            Control::Return { target, .. } => {
                self.acc.own(self.value(target).deps & !DEP_ARGS);
                self.exit(st);
                Vec::new()
            }
            Control::Fault(_) | Control::Stop(_) => Vec::new(),
        }
    }

    /// Record an indirect transfer and resolve its targets.
    fn transfer_site(&mut self, st: &State, pc: u32, op: Op, v: &Value, kind: CallKind) -> Vec<Callee<'a>> {
        let val = self.value(v);
        self.acc.own(val.deps);
        let mut targets = match kind {
            CallKind::Kernel { .. } => None,
            _ => self.t(v).and_then(|t| t.table).and_then(|(si, bytes)| self.table(&si, bytes)).or_else(|| {
                let s = val.as_ints()?;
                (s.bounded() && s.count() <= MAX_TABLE).then(|| {
                    let mut out = Vec::new();
                    let mut a = s.lo;
                    loop {
                        out.push(a as u32);
                        if a >= s.hi || s.stride == 0 {
                            break;
                        }
                        a += i64::from(s.stride);
                    }
                    out
                })
            }),
        };
        if let Some(t) = &mut targets {
            t.sort_unstable();
            t.dedup();
        }
        let ordinal = match kind {
            CallKind::Kernel { ordinal, .. } => Some(ordinal),
            _ => None,
        };
        self.sites.push(Site {
            function: self.f.entry,
            pc,
            op,
            bytes: 0,
            repeat: false,
            fs: false,
            addr: val,
            esp_exact: st.esp_offset().is_some(),
            targets: targets.clone(),
            kernel: ordinal,
            value: None,
        });
        let callees = match (ordinal, targets) {
            (Some(o), _) => vec![Callee::Kernel(o)],
            (None, Some(ts)) => ts.into_iter().map(|t| self.callee(t)).collect(),
            (None, None) => vec![Callee::Unknown(Reason::IndirectCallee, None)],
        };
        callees
    }

    fn callee(&self, t: u32) -> Callee<'a> {
        let cx: &'a Cx<'a> = self.cx;
        self.consulted.borrow_mut().insert(t, cx.summaries.contains_key(&t));
        match cx.summaries.get(&t) {
            Some(s) => Callee::Known(t, s),
            None if cx.bottom.contains(&t) => Callee::Bottom(t),
            None => Callee::Unknown(Reason::CalleeClobbered, Some(t)),
        }
    }

    /// Leave for function `t`, which returns to this function's caller.
    fn tail(&mut self, st: &mut State, pc: u32, t: u32) {
        let c = self.callee(t);
        if self.apply(st, pc, &c) {
            self.exit(st);
        }
    }

    /// A way out of the function with state `st`.
    fn exit(&mut self, st: &State) {
        for r in Gpr::ALL {
            let v = &st.regs[r.index()];
            // An unresolved callee's register is charged at the call. A
            // restore from a frame the walk lost may be the saved value:
            // a may-use, not a use.
            if r == Gpr::Esp || v.is_root(Root::Entry(r)) || tainted(v) {
                continue;
            }
            // Its own entry value on some path is not a read of it.
            let deps = v.deps & !dep_reg(r);
            // An exit value is a use for the caller that reads it, which
            // may be none: not one of the function's own reads.
            if writes(v) {
                self.acc.callee_uses(deps);
            } else {
                self.acc.unknown_uses |= deps;
            }
        }
        let esp = st.esp_offset();
        self.acc.exits = Some(match self.acc.exits.take() {
            None => (st.regs.clone(), esp),
            Some((regs, e)) => (std::array::from_fn(|i| regs[i].join(&st.regs[i])), if e == esp { e } else { None }),
        });
        if esp.is_none() {
            self.acc.open_exit = true;
        }
    }

    /// The deps of `d` (a callee's entry resources) in the caller's state.
    /// `d`, a callee's entry dependencies, as the caller's. Its stack
    /// arguments are the slots from the callee's entry ESP up to `span`
    /// (its `arg_reads`), or every slot above that ESP when either is
    /// unknown.
    fn caller_deps(st: &State, d: Deps, esp_off: Option<i32>, span: i32) -> Deps {
        let mut out = 0;
        for r in Gpr::ALL {
            if d & dep_reg(r) != 0 {
                out |= st.regs[r.index()].deps;
            }
        }
        for (i, f) in st.flags.iter().enumerate() {
            if d & (1 << (8 + i)) != 0 {
                out |= f.deps;
            }
        }
        if d & DEP_ARGS != 0 {
            match esp_off {
                Some(e) if span > 4 => {
                    for (_, s) in st.slots.range(e + 4..e + span) {
                        out |= s.val.deps;
                    }
                }
                _ => {
                    for (o, s) in &st.slots {
                        if esp_off.is_none_or(|e| *o >= e) {
                            out |= s.val.deps;
                        }
                    }
                    out |= DEP_ARGS;
                }
            }
        }
        out
    }

    /// A callee's exit value of `reg`, in the caller's terms.
    fn translate(&mut self, pre: &State, s: &Summary, site: u32, reg: Gpr, esp_off: Option<i32>) -> Val {
        let ev = &s.exits[reg.index()];
        if tainted(ev) {
            return ev.clone();
        }
        let deps = Self::caller_deps(pre, ev.deps & DEP_RESOURCES, esp_off, s.arg_reads) | (ev.deps & DEP_ASSUMED);
        let ret = Val::of(Base::Root(Root::Ret { site, reg }), Si::single(0));
        let V::Set(pairs) = &ev.v else {
            return ret.with_deps(deps);
        };
        let mut acc: Option<Val> = None;
        for &(b, si) in pairs {
            let free = |r: Root| matches!(r, Root::Global(_) | Root::Tls(_));
            let part = match b {
                Base::Abs | Base::Near(_) => Some(Val::of(b, si)),
                Base::Root(r) | Base::Field(r, _) | Base::Deep(r) if free(r) => Some(Val::of(b, si)),
                Base::Root(Root::Entry(q)) if q != Gpr::Esp => Some(pre.regs[q.index()].add(&Val::ints(si))),
                Base::Root(Root::Arg(k)) if k >= 4 => esp_off.map(|o| pre.read_slot(o + k, 4).add(&Val::ints(si))),
                // A pointer into the caller's part of the stack; one into
                // the callee's aligned frame is no fixed distance away.
                Base::Frame if si.lo > i64::from(ALIGNED / 2) => esp_off.map(|o| Val::of(Base::Frame, Si::single(i64::from(o))).add(&Val::ints(si))),
                // A word the callee loaded through what it was handed: the
                // same load through the caller's value (not through the
                // caller's frame, which the callee may have changed first).
                Base::Field(r, k) => self.entry_value(pre, r, esp_off).filter(|p| !p.has_frame()).map(|p| {
                    let w = self.load_value(pre, &p.add(&Val::konst(k as u32)), Segment::Flat, 4);
                    w.add(&Val::ints(si))
                }),
                Base::Deep(r) => self.entry_value(pre, r, esp_off).and_then(|p| deep(&p)).map(|d| d.add(&Val::ints(si))),
                _ => None,
            };
            let part = part.unwrap_or_else(|| ret.clone());
            acc = Some(match acc {
                None => part,
                Some(a) => a.join(&part),
            });
        }
        acc.unwrap_or(ret).with_deps(deps)
    }

    /// What this transfer hands callee `t`, in `t`'s terms, joined into
    /// the function's captures: each register, and the stack words up to
    /// `arg_reads` (or [`ARG_WORDS`] words when `t` has no summary). A value
    /// that names something of this function's own (an argument, an entry
    /// register, a callee's return) is not bound.
    fn capture(&mut self, pre: &State, esp_off: Option<i32>, t: u32, arg_reads: Option<i32>) {
        let shift = |v: &Val| -> Option<Val> {
            if !v.context_free(esp_off.is_some()) {
                return None;
            }
            let e = i64::from(esp_off.unwrap_or(0));
            // A pointer into the other frame (plain or aligned) than ESP's
            // is no fixed distance from the callee's entry.
            let aligned = |o: i64| o < i64::from(ALIGNED / 2);
            if v.set().is_some_and(|s| s.iter().any(|(b, si)| *b == Base::Frame && (aligned(si.lo) != aligned(e) || aligned(si.hi) != aligned(e)))) {
                return None;
            }
            let v = v.map(|b, si| Some(if b == Base::Frame { (b, si.add(&Si::single(-e))) } else { (b, si) }), Reason::Arithmetic);
            // Only the assumptions travel; the resources are the callee's.
            Some(Val { v: v.v, deps: v.deps & DEP_ASSUMED })
        };
        let regs: [Option<Val>; 8] = std::array::from_fn(|i| if i == esp() { None } else { shift(&pre.regs[i]) });
        // A register pointing into this frame above the callee's entry (an
        // object built here): the words of the object's start are handed
        // too, so a vtable stored in it reaches the callee.
        let object_end = regs
            .iter()
            .flatten()
            .flat_map(|v| v.set().unwrap_or(&[]).iter())
            .filter(|(b, si)| *b == Base::Frame && si.lo >= 4 && si.hi < i64::from(4 * MAX_ARG_WORDS as i32))
            .map(|(_, si)| (si.hi + OBJECT_WORDS * 4) as usize)
            .max()
            .unwrap_or(0);
        let words = match arg_reads {
            Some(r) => ((r - 4).max(0) as usize).div_ceil(4),
            None => ARG_WORDS,
        }
        .max(object_end.saturating_sub(4).div_ceil(4))
        .min(MAX_ARG_WORDS);
        let args = match esp_off {
            Some(e) => (0..words).map(|i| shift(&pre.read_slot(e + 4 + 4 * i as i32, 4))).collect(),
            None => Vec::new(),
        };
        let cap = Entry { regs, args };
        let joined = match self.captures.remove(&t) {
            None => cap,
            Some(old) => old.join(&cap),
        };
        self.captures.insert(t, joined);
    }

    /// ESP after a call whose callee does not give its change: the change
    /// the function's returns pin (A6), or unknown.
    fn pinned_esp(&mut self, pre: &State, site: u32) -> Val {
        match self.pins.get(&site) {
            Some(&d) => {
                self.pinned.insert(site, d);
                moved(&pre.regs[esp()], d).with_deps((pre.regs[esp()].deps & DEP_ASSUMED) | DEP_A6)
            }
            None => Val::of(Base::Frame, Si::FULL),
        }
    }

    /// The caller's value of a callee's entry root.
    fn entry_value(&self, pre: &State, r: Root, esp_off: Option<i32>) -> Option<Val> {
        match r {
            Root::Entry(q) if q != Gpr::Esp => Some(pre.regs[q.index()].clone()),
            Root::Arg(k) if k >= 4 => esp_off.map(|o| pre.read_slot(o + k, 4)),
            _ => None,
        }
    }

    /// Apply a call's effect to `st` (ESP is the callee's entry ESP).
    /// Returns false when the callee never returns here.
    fn apply(&mut self, st: &mut State, site: u32, c: &Callee) -> bool {
        let pre = st.clone();
        let esp_off = pre.esp_offset();
        let frame_regs: Vec<Gpr> = Gpr::ALL.into_iter().filter(|r| *r != Gpr::Esp && pre.regs[r.index()].has_frame()).collect();
        let arg_slots = |span: i32| -> Vec<i32> {
            match esp_off {
                Some(e) if span > 4 => pre.slots.range(e + 4..e + span).map(|(o, _)| *o).collect(),
                Some(_) => Vec::new(),
                // ESP is one of a range (or unknown): the callee's
                // arguments may be any slot from the lowest it can be.
                None => match pre.regs[esp()].set() {
                    Some([(Base::Frame, si)]) if si.lo > -INF => pre.slots.range(si.lo as i32 + 4..).map(|(o, _)| *o).collect(),
                    _ => pre.slots.keys().copied().collect(),
                },
            }
        };
        match c {
            Callee::Known(t, s) => self.capture(&pre, esp_off, *t, Some(s.arg_reads)),
            Callee::Bottom(t) | Callee::Unknown(_, Some(t)) => self.capture(&pre, esp_off, *t, None),
            _ => {}
        }
        match c {
            Callee::Bottom(_) => return false,
            Callee::Known(t, s) => {
                if !s.returns {
                    return false;
                }
                // What the callee reads of ours.
                let args = arg_slots(s.arg_reads);
                self.acc.callee_uses(Self::caller_deps(&pre, s.uses & !DEP_ARGS, esp_off, 0));
                self.acc.own_deep |= Self::caller_deps(&pre, s.own_deep & !DEP_ARGS, esp_off, 0);
                self.acc.unknown_uses |= Self::caller_deps(&pre, s.unknown_uses & !DEP_ARGS, esp_off, 0);
                if s.uses & DEP_ARGS != 0 {
                    for o in &args {
                        self.acc.callee_uses(pre.slots[o].val.deps);
                    }
                }
                if s.own_deep & DEP_ARGS != 0 {
                    for o in &args {
                        self.acc.own_deep |= pre.slots[o].val.deps;
                    }
                }
                if let Some(e) = esp_off
                    && s.arg_reads > 4
                {
                    self.acc.arg_reads = self.acc.arg_reads.max(e + s.arg_reads);
                }
                // What it writes through what we hand it.
                self.acc.wt |= Self::caller_deps(&pre, s.wt, esp_off, s.arg_reads.max(s.arg_writes));
                self.acc.wt_any |= s.wt_any;
                self.acc.esc |= Self::caller_deps(&pre, s.esc, esp_off, s.arg_reads);
                let exposed = frame_regs.iter().any(|r| s.wt & dep_reg(*r) != 0)
                    || (s.wt & DEP_ARGS != 0 && args.iter().any(|o| pre.slots[o].val.has_frame()))
                    || (pre.escaped && s.wt_any);
                if s.frame_wild || exposed {
                    st.clobber_from(esp_off, Reason::FrameClobbered);
                    if esp_off.is_none() {
                        self.acc.frame_wild = true;
                    }
                } else if s.arg_writes > 4
                    && let Some(e) = esp_off
                {
                    for k in (e + 4..e + s.arg_writes).step_by(4) {
                        st.write_slot(k, 4, Val::top(Reason::FrameClobbered).with_deps(pre.read_slot(k, 4).deps));
                    }
                    if e + s.arg_writes > 4 {
                        self.acc.arg_writes = self.acc.arg_writes.max(e + s.arg_writes);
                    }
                }
                if frame_regs.iter().any(|r| s.esc & dep_reg(*r) != 0) || (s.esc & DEP_ARGS != 0 && args.iter().any(|o| pre.slots[o].val.has_frame())) {
                    st.escaped = true;
                }
                for r in Gpr::ALL {
                    let i = r.index();
                    if r == Gpr::Esp {
                        continue;
                    }
                    if s.preserves & (1 << i) != 0 {
                        // Kept, on whatever the callee's walk assumed.
                        st.regs[i].deps |= s.exits[i].deps & DEP_ASSUMED;
                        continue;
                    }
                    st.regs[i] = self.translate(&pre, s, site, r, esp_off);
                    // A register the callee writes (not one only an
                    // unresolved callee inside it may change) is a register
                    // return.
                    st.set_by[i] = writes(&s.exits[i]).then_some((site, Some(*t)));
                    st.forget_cmp_reg(r);
                }
                for (i, f) in Flag::ALL.iter().enumerate() {
                    if s.flag_writes & flag_bit(*f) != 0 {
                        st.flags[i] = Flg { deps: 0, cmp: None, known: None };
                    }
                }
                st.regs[esp()] = match s.esp_delta {
                    // A change only A1 assumes gives way to the one the
                    // function's returns pin (a stack probe's).
                    Some(_) if !s.esp_proven && self.pins.contains_key(&site) => {
                        self.over_a1.insert(site);
                        self.pinned_esp(&pre, site)
                    }
                    Some(d) => moved(&pre.regs[esp()], i64::from(d)).with_deps((pre.regs[esp()].deps & DEP_ASSUMED) | s.esp_assumed),
                    None => self.pinned_esp(&pre, site),
                };
            }
            Callee::Kernel(ordinal) => {
                // The kernel keeps the Microsoft convention: EAX, ECX, EDX
                // and the flags change, EBX, ESI, EDI and EBP do not.
                self.acc.unknown_uses |= Self::caller_deps(&pre, dep_reg(Gpr::Ecx) | dep_reg(Gpr::Edx), esp_off, 0);
                self.acc.wt_any = true;
                if !frame_regs.is_empty() || pre.slots.range(esp_off.unwrap_or(i32::MIN)..).any(|(_, s)| s.val.has_frame()) {
                    // A kernel call handed a pointer into the frame writes it.
                    st.clobber_from(esp_off, Reason::FrameClobbered);
                }
                for r in [Gpr::Eax, Gpr::Ecx, Gpr::Edx] {
                    st.regs[r.index()] =
                        if r == Gpr::Eax { Val::of(Base::Root(Root::Ret { site, reg: r }), Si::single(0)) } else { Val::top(Reason::CalleeClobbered) };
                    st.set_by[r.index()] = (r == Gpr::Eax).then_some((site, None));
                    st.forget_cmp_reg(r);
                }
                for f in &mut st.flags {
                    *f = Flg { deps: 0, cmp: None, known: None };
                }
                st.regs[esp()] = match self.cx.kernel.get(ordinal) {
                    Some(&n) => moved(&pre.regs[esp()], 4 + i64::from(n)).with_deps(pre.regs[esp()].deps & DEP_ASSUMED),
                    None => self.pinned_esp(&pre, site),
                };
            }
            Callee::Unknown(why, t) => {
                // An unresolved indirect call keeps and does not read the
                // registers A7 names.
                let kept = if *why == Reason::IndirectCallee { self.cx.kept } else { 0 };
                let read = |i: usize| i != esp() && kept & (1 << i) == 0;
                let all: Deps = pre.regs.iter().enumerate().filter(|(i, _)| read(*i)).fold(0, |d, (_, v)| d | v.deps)
                    | pre.flags.iter().fold(0, |d, f| d | f.deps)
                    | pre.slots.range(esp_off.unwrap_or(i32::MIN)..).fold(0, |d, (_, s)| d | s.val.deps);
                self.acc.unknown_uses |= all;
                self.acc.wt |= all & !DEP_FLAGS;
                self.acc.esc |= all & !DEP_FLAGS;
                self.acc.wt_any = true;
                let in_slots = pre.escaped || pre.slots.range(esp_off.unwrap_or(i32::MIN)..).any(|(_, s)| s.val.has_frame());
                let exposed = in_slots || frame_regs.iter().any(|r| read(r.index()));
                if exposed {
                    st.clobber_from(esp_off, Reason::FrameClobbered);
                    st.escaped = true;
                } else {
                    if !frame_regs.is_empty() {
                        // Only a kept register points into the frame: the
                        // slots stay on A7.
                        for (o, s) in st.slots.iter_mut() {
                            if esp_off.is_none_or(|e| *o > e) {
                                s.val.deps |= DEP_A7;
                            }
                        }
                    }
                    // Its own arguments: the slots written since the last
                    // call ("Assumptions" in the design page); a callee
                    // whose pinned change pops `n > 0` bytes besides its
                    // return address takes those `n` bytes (A6).
                    let top = match (esp_off, self.pins.get(&site)) {
                        (Some(e), Some(&d)) if d > 4 => i64::from(e) + d,
                        _ => i64::MAX,
                    };
                    for &k in pre.pushed.iter().filter(|k| esp_off.is_none_or(|e| **k > e) && i64::from(**k) < top) {
                        let b = pre.slots.get(&k).map_or(4, |s| u32::from(s.bytes));
                        // A save of a register A7 keeps is not an
                        // argument: the callee leaves it.
                        if let Some(s) = st.slots.get_mut(&k)
                            && s.bytes == 4
                            && Gpr::ALL.iter().any(|r| kept & (1 << r.index()) != 0 && s.val.is_root(Root::Entry(*r)))
                        {
                            s.val.deps |= DEP_A7;
                            continue;
                        }
                        st.write_slot(k, b, Val::top(*why).with_deps(pre.read_slot(k, b).deps));
                    }
                }
                for r in Gpr::ALL {
                    if r == Gpr::Esp {
                        continue;
                    }
                    if !read(r.index()) {
                        st.regs[r.index()] = pre.regs[r.index()].clone().with_deps(DEP_A7);
                        self.kept_across.insert(site);
                        continue;
                    }
                    // Unknown, but it may be the register it was: a later
                    // use may be a use of the caller's value, so it keeps
                    // that value's deps (live in over-approximates).
                    st.regs[r.index()] = Val::top(*why).with_deps(pre.regs[r.index()].deps);
                    st.set_by[r.index()] = None;
                    let _ = t;
                    st.forget_cmp_reg(r);
                }
                for (f, p) in st.flags.iter_mut().zip(&pre.flags) {
                    *f = Flg { deps: p.deps, cmp: None, known: None };
                }
                st.regs[esp()] = self.pinned_esp(&pre, site);
            }
        }
        if esp_off.is_some() && st.esp_offset().is_none() {
            let why = match c {
                Callee::Known(t, _) => EspLoss::Callee(*t),
                Callee::Kernel(_) => EspLoss::Kernel,
                Callee::Unknown(Reason::IndirectCallee, _) => EspLoss::Indirect,
                _ => EspLoss::NoSummary,
            };
            self.esp_lost.entry(site).or_insert(why);
        }
        // DF is clear again after any call (the convention).
        st.flags[flag_index(Flag::Df)].known = Some(false);
        // The callee's frame is gone.
        if let Some(new) = st.esp_offset() {
            let dead: Vec<i32> = st.slots.range(..new).map(|(o, _)| *o).collect();
            for o in dead {
                st.slots.remove(&o);
            }
        }
        st.pushed.clear();
        true
    }
}

/// ESP `esp` moved by a callee's stack change `d`: exact stays exact, and a
/// bounded range (an aligned frame) stays that range.
fn moved(esp: &Val, d: i64) -> Val {
    match esp.set() {
        Some([(Base::Frame, si)]) if si.bounded() => Val::of(Base::Frame, si.add(&Si::single(d))),
        _ => Val::of(Base::Frame, Si::FULL),
    }
}

/// A word loaded through two or more pointers from what `p` names.
fn deep(p: &Val) -> Option<Val> {
    let pairs = p.set()?;
    let root = match pairs {
        [(Base::Root(r) | Base::Field(r, _) | Base::Deep(r), _)] => *r,
        [(Base::Abs | Base::Near(_), si)] if si.lo > -INF => Root::Global(si.lo.clamp(0, i64::from(u32::MAX)) as u32),
        _ => return None,
    };
    Some(Val::of(Base::Deep(root), Si::single(0)))
}

/// An unresolved callee's result: its reason is the callee, not this code.
fn tainted(v: &Val) -> bool {
    matches!(v.v, V::Top(Reason::IndirectCallee | Reason::CalleeClobbered))
}

/// A callee exit value the callee itself computed, not one whose
/// preservation it merely could not prove (an unresolved callee inside it,
/// or a restore from a frame it lost track of).
fn writes(v: &Val) -> bool {
    !tainted(v) && !matches!(v.v, V::Top(Reason::EspNotStatic | Reason::FrameClobbered))
}

/// Narrow the register or slot a branch compared, on the side where the
/// condition is `truth`. False when that side cannot run.
fn refine(st: &mut State, c: Cond, truth: bool) -> bool {
    let flags: &[Flag] = match c.form {
        Form::Flag(f) => match f {
            Flag::Cf | Flag::Zf => &[f][..],
            _ => return true,
        },
        Form::Be => &[Flag::Cf, Flag::Zf],
        Form::L => &[Flag::Sf, Flag::Of],
        Form::Le => &[Flag::Zf, Flag::Sf, Flag::Of],
    };
    let cmps: Vec<Option<Cmp>> = flags.iter().map(|f| st.flags[flag_index(*f)].cmp).collect();
    let Some(Some(cmp)) = cmps.first().copied() else {
        return true;
    };
    if cmps.iter().any(|c| *c != Some(cmp)) {
        return true;
    }
    let holds = truth != c.neg;
    let current = match cmp.place {
        Place::Reg(r) => st.regs[r.index()].clone(),
        Place::Slot(k) => st.read_slot(k, 4),
    };
    let u = cmp.rhs;
    let Some(si) = current.as_ints() else {
        // A pointer or symbol compared below a constant is that integer.
        let v = match (c.form, holds) {
            (Form::Flag(Flag::Cf), true) if u == 0 => return false,
            (Form::Flag(Flag::Cf), true) => Si::range(0, u - 1, 1),
            (Form::Be, true) => Si::range(0, u, 1),
            (Form::Flag(Flag::Zf), true) => Si::single(u),
            _ => return true,
        };
        let v = Val::ints(v).with_deps(current.deps);
        match cmp.place {
            Place::Reg(r) => st.regs[r.index()] = v,
            Place::Slot(k) => st.write_slot_quiet(k, v),
        }
        return true;
    };
    let s = (u as u32 as i32) as i64;
    const U32: i64 = (1i64 << 32) - 1;
    let unsigned = |lo: i64, hi: i64| -> Option<Si> { if si.in_u32() { si.meet(lo, hi) } else { Si::range(lo, hi, 1).meet(lo, hi) } };
    let signed = |lo: i64, hi: i64| -> Option<Si> { if si.in_i32() || si.lo <= -INF { si.meet(lo, hi) } else { Some(si) } };
    let new = match (c.form, holds) {
        (Form::Flag(Flag::Cf), true) => {
            if u == 0 {
                None
            } else {
                unsigned(0, u - 1)
            }
        }
        (Form::Flag(Flag::Cf), false) => {
            if si.in_u32() {
                si.meet(u, U32)
            } else {
                Some(si)
            }
        }
        (Form::Be, true) => unsigned(0, u),
        (Form::Be, false) => {
            if si.in_u32() {
                si.meet(u + 1, U32)
            } else {
                Some(si)
            }
        }
        (Form::Flag(Flag::Zf), true) => {
            if si.in_u32() || si.in_i32() {
                si.meet(u, u).or_else(|| si.meet(s, s))
            } else {
                Some(Si::single(u))
            }
        }
        (Form::Flag(Flag::Zf), false) => Some(si),
        (Form::L, true) => signed(-INF, s - 1),
        (Form::L, false) => signed(s, INF),
        (Form::Le, true) => signed(-INF, s),
        (Form::Le, false) => signed(s + 1, INF),
        _ => Some(si),
    };
    let Some(new) = new else { return false };
    let v = Val::ints(new).with_deps(current.deps);
    match cmp.place {
        Place::Reg(r) => st.regs[r.index()] = v,
        Place::Slot(k) => st.write_slot_quiet(k, v),
    }
    true
}
