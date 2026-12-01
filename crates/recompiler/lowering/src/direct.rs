//! Direct calls between lifted handlers (docs/recompiler/lowering/lowering.md,
//! "Direct calls"; RUNTIME-CONTRACT.md §4): which calls and jumps may go
//! direct ([`site`], [`tail`]), the callees a module offers ([`Callees`],
//! [`search`]), the runtime's direct-call block ([`Layout`]) and the two
//! tests a site makes on it, as recipes ([`enter`], [`back`]).
//!
//! A handler may invoke another handler of its module itself, on the same
//! frame and context, where the runner would have done exactly that. The
//! decision has three parts:
//!
//! 1. **The site.** A call whose continuation is a selector of the caller
//!    (a return there enters the caller again with that start), and a
//!    tail jump. Its callee is a static address or known only at run time.
//! 2. **The callee.** A static callee must be a function entry of the
//!    module ([`Callees::get`]); a dynamic one is looked up among them at
//!    run time ([`search`]); anything else leaves for the runner.
//! 3. **The tests**, on the runtime's block: [`enter`] before the call,
//!    [`back`] after a call returns. Either failing leaves the transfer for
//!    the runner, which replays the frames left live.

use crate::steps::{Bin, Builder, Cmp, Recipe, Ty};

/// The deepest nesting the block records (`runtime::direct::MAX_DEPTH`,
/// `H2_DIRECT_MAX_DEPTH`).
pub const MAX_DEPTH: u32 = 64;
/// One live frame: kind, target, resume, slot (`u32`s).
pub const FRAME_SIZE: u32 = 16;
/// The preempt word's sticky bit for a non-empty interrupt queue
/// (`runtime::preempt::IRQ_QUEUED`): no reason to leave at a loop header,
/// but a reason not to call direct (the whole word must be 0).
pub const IRQ_QUEUED: u32 = 16;

/// `TransferAbi` and `CpuAbi` (`h2abi.h` v2) fields the tests read, byte
/// offsets, and the transfer values they compare with.
pub mod abi {
    pub const TRANSFER_KIND: u32 = 8;
    pub const TRANSFER_ROUTE: u32 = 12;
    pub const TRANSFER_TARGET_PC: u32 = 16;
    pub const TRANSFER_EVENT_ID: u32 = 24;
    /// `CpuAbi.esp`: the GPRs from 8, ESP fifth.
    pub const CPU_ESP: u32 = 8 + 4 * 4;
    pub const CALL: u32 = 1;
    pub const JUMP: u32 = 2;
    pub const RETURN: u32 = 3;
    pub const RETURN_TARGET: u32 = 2;
}

/// The execution context's first two words and the direct-call block
/// (`H2Direct` in h2gen.h, `runtime::direct::DirectState`) on one target,
/// byte offsets. `runtime::direct` asserts its own equal to
/// [`Layout::HOST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub pointer: u32,
    /// In the context: the address of the `u32` preempt word, then of the
    /// block (0: every call through the runner).
    pub ctx_preempt: u32,
    pub ctx_direct: u32,
    /// `live`: the runtime's entry table, one pointer-sized handler per
    /// entry index (0 until there is one).
    pub live: u32,
    pub pcmap: u32,
    /// The host-call thunk, which `live` holds for an overridden entry.
    pub thunk: u32,
    pub text_lo: u32,
    pub text_hi: u32,
    /// `u64`: transfers the runner has left.
    pub budget: u32,
    pub depth: u32,
    pub cap: u32,
    pub gate: u32,
    /// `frames[MAX_DEPTH]`, [`FRAME_SIZE`] bytes each.
    pub frames: u32,
    /// The view a direct caller lends its callee.
    pub view: u32,
    pub size: u32,
}

const fn align(at: u32, to: u32) -> u32 {
    at.div_ceil(to) * to
}

impl Layout {
    /// `H2Direct { live, pcmap, thunk: pointers; text_lo, text_hi: u32;
    /// budget: u64; depth, cap, gate, pad: u32; frames[64]: 16 bytes;
    /// view: pointer }` with `pointer`-byte pointers.
    pub const fn for_pointer(pointer: u32) -> Layout {
        let live = 0;
        let pcmap = live + pointer;
        let thunk = pcmap + pointer;
        let text_lo = thunk + pointer;
        let text_hi = text_lo + 4;
        let budget = align(text_hi + 4, 8);
        let depth = budget + 8;
        let cap = depth + 4;
        let gate = cap + 4;
        let frames = gate + 8;
        let view = frames + FRAME_SIZE * MAX_DEPTH;
        Layout {
            pointer,
            ctx_preempt: 0,
            ctx_direct: pointer,
            live,
            pcmap,
            thunk,
            text_lo,
            text_hi,
            budget,
            depth,
            cap,
            gate,
            frames,
            view,
            size: align(view + pointer, 8),
        }
    }

    pub const WASM32: Layout = Layout::for_pointer(4);
    pub const NATIVE64: Layout = Layout::for_pointer(8);
    pub const HOST: Layout = Layout::for_pointer(usize::BITS / 8);

    pub fn ptr(&self) -> Ty {
        if self.pointer == 8 { Ty::I64 } else { Ty::I32 }
    }
}

/// What a direct-call site transfers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callee {
    /// A static address: direct only if it is a function entry of the
    /// module ([`Callees::get`]).
    Static(u32),
    /// Known at run time: looked up among the module's function entries
    /// ([`search`]).
    Dynamic,
}

/// A site that may go direct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    /// A call; a return to `continuation` enters the caller there again.
    Call { callee: Callee, continuation: u32 },
    /// A tail jump.
    Jump { callee: Callee },
}

impl Site {
    pub fn callee(self) -> Callee {
        match self {
            Site::Call { callee, .. } | Site::Jump { callee } => callee,
        }
    }

    /// The transfer kind ([`abi::CALL`] or [`abi::JUMP`]).
    pub fn kind(self) -> u32 {
        match self {
            Site::Call { .. } => abi::CALL,
            Site::Jump { .. } => abi::JUMP,
        }
    }
}

/// The site an instruction's control transfer makes, if it may go direct:
/// a call whose continuation is one of the handler's `selectors`, a static
/// tail jump, an indirect jump. Local jumps and branches are not sites
/// themselves; each tail destination of one is ([`tail`]).
#[cfg(feature = "ir")]
pub fn site(control: &ir::Control, selectors: &std::collections::BTreeSet<u32>) -> Option<Site> {
    use ir::{Control, Target};
    let callee = |t: &Target| match t {
        Target::Direct(a) => Callee::Static(*a),
        Target::Dynamic(_) => Callee::Dynamic,
    };
    match control {
        Control::Jump { target: Target::Direct(_), tail: false, .. } => None,
        Control::Jump { target, .. } => Some(Site::Jump { callee: callee(target) }),
        Control::Call { target, continuation, .. } if selectors.contains(continuation) => {
            Some(Site::Call { callee: callee(target), continuation: *continuation })
        }
        _ => None,
    }
}

/// A branch, switch or fall-through destination that leaves the handler
/// (a tail destination) is a static tail jump.
#[cfg(feature = "ir")]
pub fn tail(dest: ir::Dest) -> Option<Site> {
    dest.tail.then_some(Site::Jump { callee: Callee::Static(dest.pc) })
}

/// A function entry of the module, as a direct call names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its entry index: its row in the module's sorted entry rows, plus
    /// one (`live[index]`; 0 is never an entry).
    pub index: u32,
    /// Its owner's handler (the backend's handle for it).
    pub owner: u32,
}

/// The module's function entries a direct call may invoke.
#[derive(Clone, Debug, Default)]
pub struct Callees {
    /// By address, sorted.
    rows: Vec<(u32, Entry)>,
}

impl Callees {
    /// From the module's entry rows `(address, is a function entry,
    /// owner)`, sorted by address as the registry has them: row `r` has
    /// entry index `r + 1`; interior entries are never callees.
    pub fn new(rows: impl IntoIterator<Item = (u32, bool, u32)>) -> Callees {
        let mut v: Vec<(u32, Entry)> = rows
            .into_iter()
            .enumerate()
            .filter(|(_, (_, function, _))| *function)
            .map(|(r, (addr, _, owner))| (addr, Entry { index: r as u32 + 1, owner }))
            .collect();
        v.sort_by_key(|(a, _)| *a);
        Callees { rows: v }
    }

    pub fn get(&self, addr: u32) -> Option<Entry> {
        self.rows.binary_search_by_key(&addr, |(a, _)| *a).ok().map(|i| self.rows[i].1)
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn rows(&self) -> &[(u32, Entry)] {
        &self.rows
    }
}

/// A run-time lookup of a dynamic callee, as a backend compiles it: a
/// binary search over the callees' addresses with leaves of at most
/// [`LEAF`] equality tests. A target that is no function entry finds
/// nothing and leaves for the runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Search {
    /// Compare with each in turn.
    Leaf(Vec<(u32, Entry)>),
    /// `target < pivot` searches `lo`, else `hi`.
    Split { pivot: u32, lo: Box<Search>, hi: Box<Search> },
}

/// The most equality tests in one [`Search::Leaf`].
pub const LEAF: usize = 4;

/// The lookup over `c`.
pub fn search(c: &Callees) -> Search {
    fn build(rows: &[(u32, Entry)]) -> Search {
        if rows.len() <= LEAF {
            return Search::Leaf(rows.to_vec());
        }
        let (lo, hi) = rows.split_at(rows.len() / 2);
        Search::Split { pivot: hi[0].0, lo: Box::new(build(lo)), hi: Box::new(build(hi)) }
    }
    build(c.rows())
}

impl Search {
    /// What the compiled lookup answers for `pc`.
    pub fn find(&self, pc: u32) -> Option<Entry> {
        match self {
            Search::Leaf(rows) => rows.iter().find(|(a, _)| *a == pc).map(|(_, e)| *e),
            Search::Split { pivot, lo, hi } => {
                if pc < *pivot {
                    lo.find(pc)
                } else {
                    hi.find(pc)
                }
            }
        }
    }
}

/// How a callee the entry table holds as the host-call thunk is treated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thunk {
    /// Refused: the call leaves for the runner (a tier without host calls
    /// in place).
    Refused,
    /// Invoked as any callee (host calls in place: the C tier's
    /// `FEATURE_HOST_CALLS`, the wasm tier's `h2w_thunk_v1` import).
    Callee,
}

/// The test before a direct call or jump, `(ctx, index, kind, target,
/// resume, slot) -> depth`: `h2_direct_static` and `h2_direct_enter` in
/// h2gen.h. It holds when the context has a block, the block has an entry
/// table, `depth < cap` and `depth < MAX_DEPTH`, `live[index]` is not 0
/// (nor the thunk, when [`Thunk::Refused`]), a transfer is left and the
/// whole preempt word is 0. Then it records `{kind, target, resume, slot}`
/// at `frames[depth]`, adds one to `depth`, takes one transfer from the
/// budget and answers the depth it took; the site invokes `live[index]`'s
/// handler with `target` as its start ([`is_host`] tells a tier that
/// cannot call `live[index]` itself whether that is the thunk). Otherwise
/// nothing changes.
pub fn enter(l: &Layout, thunk: Thunk) -> Recipe {
    let p = l.ptr();
    let mut b = Builder::new("direct enter", p);
    let ctx = b.param("ctx", p);
    let index = b.param("index", Ty::I32);
    enter_body(&mut b, l, ctx, Some((index, thunk)));
    b.finish()
}

/// The test before a call or jump whose target is no function entry of the
/// module (a kernel import, an interior entry, code the module does not
/// have), `(ctx, kind, target, resume, slot) -> depth`: [`enter`]'s tests
/// but the entry table's element, which there is none of. The site then
/// invokes the host-call thunk with `target`, which does what the runner
/// would do for the transfer after a safe point that found nothing to do,
/// as the C tier's `H2_ICALL` does for a target outside its text.
pub fn enter_host(l: &Layout) -> Recipe {
    let p = l.ptr();
    let mut b = Builder::new("direct enter host", p);
    let ctx = b.param("ctx", p);
    enter_body(&mut b, l, ctx, None);
    b.finish()
}

/// After a passing [`enter`] with [`Thunk::Callee`], `(ctx, index) -> 1 or
/// 0`: whether `live[index]` is the host-call thunk (an overridden entry),
/// for a tier whose site invokes its own handler for the entry and the
/// thunk otherwise. No test: [`enter`] has made them.
pub fn is_host(l: &Layout) -> Recipe {
    let p = l.ptr();
    let mut b = Builder::new("direct is host", p);
    let ctx = b.param("ctx", p);
    let index = b.param("index", Ty::I32);
    let blk = b.load(p, ctx, l.ctx_direct);
    let live = b.load(p, blk, l.live);
    let handler = element(&mut b, l, live, index);
    let t = b.load(p, blk, l.thunk);
    let host = b.cmp(Cmp::Eq, handler, t);
    b.result(Some(host));
    b.finish()
}

/// `live[index]`.
fn element(b: &mut Builder, l: &Layout, live: crate::steps::V, index: crate::steps::V) -> crate::steps::V {
    let p = l.ptr();
    let at = b.bin_c(Bin::Shl, index, u64::from(l.pointer.trailing_zeros()));
    let at = b.zext(p, at);
    let at = b.bin(Bin::Add, live, at);
    b.load(p, at, 0)
}

/// [`enter`]'s and [`enter_host`]'s tests and records after `ctx` (and the
/// index, for [`enter`]): the parameters `kind, target, resume, slot`
/// follow.
fn enter_body(b: &mut Builder, l: &Layout, ctx: crate::steps::V, index: Option<(crate::steps::V, Thunk)>) {
    let p = l.ptr();
    let kind = b.param("kind", Ty::I32);
    let target = b.param("target", Ty::I32);
    let resume = b.param("resume", Ty::I32);
    let slot = b.param("slot", Ty::I32);

    let blk = b.load(p, ctx, l.ctx_direct);
    let has = b.cmp_c(Cmp::Ne, blk, 0);
    b.require(has);
    let live = b.load(p, blk, l.live);
    let table = b.cmp_c(Cmp::Ne, live, 0);
    b.require(table);
    let depth = b.load(Ty::I32, blk, l.depth);
    let cap = b.load(Ty::I32, blk, l.cap);
    let room = b.cmp(Cmp::LtU, depth, cap);
    b.require(room);
    let room = b.cmp_c(Cmp::LtU, depth, u64::from(MAX_DEPTH));
    b.require(room);
    if let Some((index, thunk)) = index {
        let handler = element(b, l, live, index);
        let held = b.cmp_c(Cmp::Ne, handler, 0);
        b.require(held);
        if thunk == Thunk::Refused {
            let t = b.load(p, blk, l.thunk);
            let not_thunk = b.cmp(Cmp::Ne, handler, t);
            b.require(not_thunk);
        }
    }
    quiet(b, l, ctx, blk);

    let at = b.bin_c(Bin::Mul, depth, u64::from(FRAME_SIZE));
    let at = b.zext(p, at);
    let frame = b.bin(Bin::Add, blk, at);
    for (k, v) in [kind, target, resume, slot].into_iter().enumerate() {
        b.store(frame, l.frames + 4 * k as u32, v);
    }
    let next = b.bin_c(Bin::Add, depth, 1);
    b.store(blk, l.depth, next);
    take_transfer(b, l, blk);
    b.result(Some(depth));
}

/// The test after a direct call returns, `(cpu, ctx, cont, slot, depth)`,
/// with the callee's transfer at `cpu + transfer_at`: `h2_direct_back`.
/// It holds when the transfer is a plain return to `cont` (`RETURN`,
/// `RETURN_TARGET`, target `cont`, event 0), ESP is above `slot` (the
/// return popped the slot), the context still has a block, a transfer is
/// left and the whole preempt word is 0. Then it takes one transfer and
/// sets `depth` back to the caller's; the caller goes on at `cont` as if
/// entered there. Otherwise nothing changes and the caller hands the
/// callee's transfer up.
pub fn back(l: &Layout, transfer_at: u32) -> Recipe {
    let p = l.ptr();
    let mut b = Builder::new("direct back", p);
    let cpu = b.param("cpu", p);
    let ctx = b.param("ctx", p);
    let cont = b.param("cont", Ty::I32);
    let slot = b.param("slot", Ty::I32);
    let depth = b.param("depth", Ty::I32);

    let want = [
        (abi::TRANSFER_KIND, None, abi::RETURN),
        (abi::TRANSFER_ROUTE, None, abi::RETURN_TARGET),
        (abi::TRANSFER_TARGET_PC, Some(cont), 0),
        (abi::TRANSFER_EVENT_ID, None, 0),
    ];
    for (off, param, c) in want {
        let v = b.load(Ty::I32, cpu, transfer_at + off);
        let ok = match param {
            Some(x) => b.cmp(Cmp::Eq, v, x),
            None => b.cmp_c(Cmp::Eq, v, u64::from(c)),
        };
        b.require(ok);
    }
    let esp = b.load(Ty::I32, cpu, abi::CPU_ESP);
    let popped = b.cmp(Cmp::GtU, esp, slot);
    b.require(popped);
    let blk = b.load(p, ctx, l.ctx_direct);
    let has = b.cmp_c(Cmp::Ne, blk, 0);
    b.require(has);
    quiet(&mut b, l, ctx, blk);
    take_transfer(&mut b, l, blk);
    b.store(blk, l.depth, depth);
    b.result(None);
    b.finish()
}

/// `h2_direct_quiet`: a transfer left, and the runner's safe point would do
/// nothing (the whole preempt word, `IRQ_QUEUED` included, is 0).
fn quiet(b: &mut Builder, l: &Layout, ctx: crate::steps::V, blk: crate::steps::V) {
    let p = l.ptr();
    let budget = b.load(Ty::I64, blk, l.budget);
    let left = b.cmp_c(Cmp::Ne, budget, 0);
    b.require(left);
    let word = b.load(p, ctx, l.ctx_preempt);
    let word = b.load(Ty::I32, word, 0);
    let zero = b.cmp_c(Cmp::Eq, word, 0);
    b.require(zero);
}

/// One transfer from the budget, as the runner would have taken.
fn take_transfer(b: &mut Builder, l: &Layout, blk: crate::steps::V) {
    let budget = b.load(Ty::I64, blk, l.budget);
    let budget = b.bin_c(Bin::Sub, budget, 1);
    b.store(blk, l.budget, budget);
}
