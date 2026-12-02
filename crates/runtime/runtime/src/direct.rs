//! Direct calls between generated handlers (RUNTIME-CONTRACT.md §4,
//! "Direct calls").
//!
//! A module built with `H2_DIRECT_CALLS` (module feature
//! [`FEATURE_DIRECT_CALLS`](crate::generated::FEATURE_DIRECT_CALLS), which
//! needs [`FEATURE_ENTRY_TABLE`](crate::generated::FEATURE_ENTRY_TABLE)) may
//! invoke the handler of a function entry it calls (or tail-jumps to)
//! itself, as a C function, instead of returning `CALL` to the runner. It
//! does that only where the runner would have done exactly the same thing,
//! and two things tell it so:
//!
//! - [`Live`], the runtime's entry table: one handler pointer per entry row
//!   of the module (index = row + 1). It holds the row's generated handler
//!   while dispatch resolves the entry to it (no enabled override) and its
//!   address is lifted code ([`Guest::guard_code`]) with the execute bit,
//!   the host-call thunk ([`h2rt_thunk`]) while an enabled override takes
//!   the entry, and 0 otherwise. [`Runtime::edit_dispatch`] rewrites the
//!   overridden elements before it returns, so an override registered,
//!   enabled or disabled sends calls of that entry to the thunk, or back to
//!   the generated handler, at once. The
//!   execute bit is read when the table is checked against the guest's
//!   code identity ([`Guest::code_id`]), which moves only when lifted code
//!   can have gained or lost it: `map`, `unmap` and `protect_range` refuse
//!   to take Execute from a guarded page, so no per-call read is needed.
//! - The context's block ([`DirectState`], `H2Direct` in h2gen.h), behind
//!   the context's second word (null disables direct calls for the
//!   context). The runner owns it:
//!   - `live`, `pcmap`, `text_lo`, `text_hi`: the entry table and the
//!     module's map from a byte of its text to the entry index there, for
//!     indirect calls.
//!   - `thunk`: [`h2rt_thunk`], which an indirect call or jump outside
//!     `[text_lo, text_hi)` invokes.
//!   - `budget`: what the runner's `max_transfers` has left. Every direct
//!     CALL, JUMP and inline RETURN takes one, as the runner would have.
//!   - `depth`/`cap`: C nesting, which uses host stack. `frames[..depth]`
//!     are the direct CALL/JUMPs live now; after a hand-up the runner
//!     replays them into the shadow stack.
//!   - `view`: the inline RAM view a direct caller lends the handler it is
//!     invoking, so that handler skips `h2abi_v1_fast_acquire` and the
//!     release (module feature
//!     [`FEATURE_DIRECT_VIEW`](crate::generated::FEATURE_DIRECT_VIEW)). The
//!     callee's entry clears it; [`crate::ffi`] clears it before every
//!     native invocation from Rust.
//!
//! The quiet test is the preempt word alone: the runtime keeps
//! [`IRQ_QUEUED`](crate::preempt::IRQ_QUEUED) on it while the interrupt
//! queue is non-empty ([`Runtime::enable_leave_word`], turned on when the
//! entry table is registered).
//!
//! Host calls in place (module feature
//! [`FEATURE_HOST_CALLS`](crate::generated::FEATURE_HOST_CALLS);
//! docs/runtime/contract-thin-transfers-flat-ram.md, section 4.2). The
//! thunk has the handler signature and is called as any direct callee is,
//! after the caller's quiet test, its transfer taken and its frame
//! recorded. It does what the runner's loop would do for that transfer
//! after a safe point that found nothing to do ([`crate::runner::step`]:
//! continuation and kernel tokens, resolution, the execute check, the
//! handler, stop recovery) and returns the handler's transfer. A Rust
//! handler's callout (a CALL whose return is a live continuation token,
//! `ExecCtx::call_guest*`), the callee's RETURN to that token and a tail
//! JUMP to an entry are routed by the thunk too, one [`step`] after another, while the safe point
//! before each would find nothing to do (the word zero, no latched fault,
//! no return observer, a transfer left): the callee runs, then the
//! continuation, as the runner would have run them, and only the handler's
//! final transfer leaves the thunk. The caller continues inline only on a
//! plain return to its continuation with the word still zero; anything
//! else (a blocking call's STOP, a callout the thunk did not route, a
//! raised preemption) it hands up to the runner as before. Rust
//! code the thunk runs sees what it would under the runner: the live
//! direct frames are in the shadow stack (replayed on entry), and nesting
//! under it starts above them (`floor`), so the depth cap still bounds the
//! host stack. On the way out, if a caller will continue inline (the test
//! `h2_direct_back` makes) the shadow stack is rewound and the frames stay
//! in C for a later hand-up to replay; otherwise the result is handed up
//! past them, the shadow stack stays as the runner would have it, and
//! `depth` drops to the floor so nothing is replayed twice.
//!
//! A module registered entry by entry (the wasm tier's,
//! `wasmgen_abi::direct`) gives its rows with [`Dispatch::set_entry_rows`]:
//! the same [`Live`], with [`h2rt_original`] for a live function row and no
//! pcmap, and the module's handlers make the same tests on the same block.
//!
//! Calls in place from Rust ([`ExecCtx::call_inline`];
//! docs/runtime/sim-10x-callouts.md). A Rust handler that would return
//! `CALL target` to the runner and be entered again at the return site
//! makes the call as a generated caller does instead: the same room and
//! quiet tests, the same transfer and frame record, the entry table's
//! handler (or the thunk) invoked in place, and the same test on its
//! result. A plain return to the site comes back as
//! [`Inline::Returned`]; anything else, and anything the runner would
//! have had to look at, is an [`Inline::Leave`] named by a [`Fallback`]
//! and counted per context ([`ExecCtx::inline_census`]).
//!
//! [`Guest::guard_code`]: crate::Guest::guard_code
//! [`Guest::code_id`]: crate::Guest::code_id
//! [`Runtime::edit_dispatch`]: crate::Runtime::edit_dispatch
//! [`Runtime::enable_leave_word`]: crate::Runtime::enable_leave_word
use crate::runner::{Diag, Step, step};
use crate::{CpuAbi, Event, ExecCtx, ExecCtxOpaque, GuestFn, TransferAbi, abi, dispatch::Dispatch};
use rustc_hash::FxHashMap as HashMap;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// The deepest nesting the block has room to record.
pub const MAX_DEPTH: u32 = 64;
/// The default nesting cap: each level is one generated handler's host
/// frame on the guest thread's host stack.
pub const DEFAULT_DEPTH: u32 = 32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Frame {
    kind: u32,
    target: u32,
    resume: u32,
    slot: u32,
}

/// `H2Direct` in h2gen.h.
#[repr(C)]
pub(crate) struct DirectState {
    /// [`Live::table`], or null until the runtime has an entry table.
    live: *const AtomicUsize,
    /// The entry-table module's `pcmap`, covering `[text_lo, text_hi)`.
    pcmap: *const u16,
    /// [`h2rt_thunk`], set with `live`.
    thunk: Option<GuestFn>,
    text_lo: u32,
    text_hi: u32,
    budget: u64,
    depth: u32,
    cap: u32,
    /// A hold on the C RAM gate lent with `view`, or handed back to a
    /// direct caller (h2gen.h `H2_LEND_`, `H2_GATE_OUT_`); 0 outside
    /// generated code.
    gate: u32,
    _pad: u32,
    frames: [Frame; MAX_DEPTH as usize],
    /// The inline RAM view a direct caller lends its callee (module feature
    /// [`FEATURE_DIRECT_VIEW`](crate::generated::FEATURE_DIRECT_VIEW)):
    /// set just before the call, taken and cleared by the callee's entry.
    view: *mut crate::ffi::FastAccess,
}

/// The block is the shared direct-call layout on this host
/// (`lowering::direct::Layout::HOST`), which the wasm tier's handlers
/// (`wasmgen_abi::direct`) and h2gen.h's `H2Direct` read.
const _: () = {
    use std::mem::offset_of;
    const L: lowering::direct::Layout = lowering::direct::Layout::HOST;
    assert!(MAX_DEPTH == lowering::direct::MAX_DEPTH);
    assert!(size_of::<Frame>() == lowering::direct::FRAME_SIZE as usize);
    assert!(offset_of!(DirectState, live) == L.live as usize);
    assert!(offset_of!(DirectState, pcmap) == L.pcmap as usize);
    assert!(offset_of!(DirectState, thunk) == L.thunk as usize);
    assert!(offset_of!(DirectState, text_lo) == L.text_lo as usize);
    assert!(offset_of!(DirectState, text_hi) == L.text_hi as usize);
    assert!(offset_of!(DirectState, budget) == L.budget as usize);
    assert!(offset_of!(DirectState, depth) == L.depth as usize);
    assert!(offset_of!(DirectState, cap) == L.cap as usize);
    assert!(offset_of!(DirectState, gate) == L.gate as usize);
    assert!(offset_of!(DirectState, frames) == L.frames as usize);
    assert!(offset_of!(DirectState, view) == L.view as usize);
    assert!(size_of::<DirectState>() == L.size as usize);
};

/// The rows of the module registered with an entry table
/// ([`FEATURE_ENTRY_TABLE`](crate::generated::FEATURE_ENTRY_TABLE)), as
/// registration checked them. Row `r` has entry index `r + 1`.
pub(crate) struct EntryTable {
    addrs: Box<[u32]>,
    /// The row's handler, when the row is a function entry (kind 0); an
    /// interior entry's element of [`Live`] stays 0.
    functions: Box<[Option<GuestFn>]>,
    index: HashMap<u32, u32>,
    pcmap: *const u16,
    text: (u32, u32),
}

// SAFETY: `pcmap` points into the registered module's read-only data, which
// stays loaded while it is registered (register_generated_module's
// contract); nothing writes through it.
#[allow(unsafe_code)]
unsafe impl Send for EntryTable {}
#[allow(unsafe_code)]
unsafe impl Sync for EntryTable {}

impl EntryTable {
    /// `rows`: each row's address and its handler if it is a function
    /// entry, in table order. `pcmap` and `text` as the module exports them.
    pub(crate) fn new(rows: Vec<(u32, Option<GuestFn>)>, pcmap: *const u16, text: (u32, u32)) -> Self {
        let index = rows
            .iter()
            .enumerate()
            .map(|(i, (a, _))| (*a, i as u32 + 1))
            .collect();
        let (addrs, functions): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        Self {
            addrs: addrs.into_boxed_slice(),
            functions: functions.into_boxed_slice(),
            index,
            pcmap,
            text,
        }
    }
    /// Entry `addr`'s index, if it is a row.
    pub(crate) fn index_of(&self, addr: u32) -> Option<u32> {
        self.index.get(&addr).copied()
    }
    pub(crate) fn len(&self) -> usize {
        self.addrs.len()
    }
}

/// The runtime's entry table; see the module doc.
pub(crate) struct Live {
    rows: std::sync::Arc<EntryTable>,
    /// `live` in h2gen.h: element `i` for entry index `i`, 0 for none.
    table: Box<[AtomicUsize]>,
    /// The [`Guest::code_id`](crate::Guest::code_id) the table was last
    /// checked under (0: never).
    checked: AtomicU64,
    state: Mutex<LiveState>,
}

#[derive(Default)]
struct LiveState {
    /// The code identity `executable` was read under.
    code: u64,
    /// Per row: lifted code with the execute bit, under `code`.
    executable: Vec<bool>,
    /// Indices zeroed for an enabled override, sorted.
    overridden: Vec<u32>,
}

impl Live {
    pub(crate) fn new(rows: std::sync::Arc<EntryTable>) -> Self {
        let table = (0..=rows.len()).map(|_| AtomicUsize::new(0)).collect();
        Self {
            rows,
            table,
            checked: AtomicU64::new(0),
            state: Mutex::default(),
        }
    }
    pub(crate) fn rows(&self) -> &EntryTable {
        &self.rows
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, LiveState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// The code identity the table was last checked under.
    #[inline]
    pub(crate) fn checked(&self) -> u64 {
        self.checked.load(Ordering::Acquire)
    }
    /// What element `i` holds while overridden: the host-call thunk.
    fn overridden_value() -> usize {
        h2rt_thunk as GuestFn as usize
    }
    /// What element `i` holds when not overridden.
    fn value(&self, st: &LiveState, i: u32) -> usize {
        let row = i as usize - 1;
        match self.rows.functions[row] {
            Some(f) if st.executable.get(row).copied().unwrap_or(false) => f as usize,
            _ => 0,
        }
    }
    /// The indices of rows with an enabled override in `d`, sorted.
    fn overridden_in(&self, d: &Dispatch) -> Vec<u32> {
        let mut v: Vec<u32> = d
            .enabled_overrides()
            .chain(d.watched_entries())
            .filter_map(|a| self.rows.index_of(a))
            .collect();
        v.sort_unstable();
        v
    }
    /// The guest's lifted code read `executable` (per row) under `code`:
    /// rewrite every element.
    pub(crate) fn check_code(&self, code: u64, executable: Vec<bool>, d: &Dispatch) {
        let mut st = self.lock();
        if st.code != code {
            st.code = code;
            st.executable = executable;
            st.overridden = self.overridden_in(d);
            for i in 1..=self.rows.len() as u32 {
                let v = if st.overridden.binary_search(&i).is_ok() {
                    Self::overridden_value()
                } else {
                    self.value(&st, i)
                };
                self.table[i as usize].store(v, Ordering::Release);
            }
        }
        self.checked.store(code, Ordering::Release);
    }
    /// Dispatch was edited: bring the overridden elements in step. Called
    /// under the dispatch write lock, before the edit returns.
    pub(crate) fn sync_overrides(&self, d: &Dispatch) {
        let mut st = self.lock();
        let now = self.overridden_in(d);
        for &i in &st.overridden {
            if now.binary_search(&i).is_err() {
                self.table[i as usize].store(self.value(&st, i), Ordering::Release);
            }
        }
        for &i in &now {
            self.table[i as usize].store(Self::overridden_value(), Ordering::Release);
        }
        st.overridden = now;
    }
    /// Element `i` (0 for an index out of range).
    pub(crate) fn get(&self, i: u32) -> usize {
        self.table
            .get(i as usize)
            .map_or(0, |e| e.load(Ordering::Acquire))
    }
    /// Each row's address, in table order.
    pub(crate) fn addrs(&self) -> &[u32] {
        &self.rows.addrs
    }
}

/// The context's own block and the pointer generated code reads (the
/// block, or null while disabled).
pub(crate) struct Direct {
    owned: NonNull<DirectState>,
    configured_cap: u32,
    /// The frames below this are a host-call thunk's caller's, already in
    /// the shadow stack: a runner inside the thunk replays and drops only
    /// those above it. 0 outside a thunk.
    floor: u32,
    /// [`ExecCtx::call_inline`]'s outcomes.
    census: InlineCensus,
    /// The payload of a panic a Rust handler raised under the host-call
    /// thunk, held until the native call that entered generated code gets
    /// control back (`ffi::call_native` resumes it there). A panic cannot
    /// unwind through the generated C frames: the thunk is `extern "C"`.
    panic: Option<Box<dyn std::any::Any + Send>>,
}

/// `ExecCtx`'s second field: generated code reads
/// `*(H2Direct **)((char *)ctx + sizeof(void *))`.
#[repr(transparent)]
pub(crate) struct DirectPtr(*mut DirectState);

// SAFETY: both point into the block the same ExecCtx owns, which moves with
// it; only the thread running the context touches the block, and the
// pointers inside it target the entry table of the Arc<Runtime> the context
// holds and the registered module's read-only pcmap.
#[allow(unsafe_code)]
unsafe impl Send for Direct {}
#[allow(unsafe_code)]
unsafe impl Sync for Direct {}
#[allow(unsafe_code)]
unsafe impl Send for DirectPtr {}
#[allow(unsafe_code)]
unsafe impl Sync for DirectPtr {}

impl Drop for Direct {
    fn drop(&mut self) {
        // SAFETY: allocated by Box::new in `new`, freed only here.
        drop(unsafe { Box::from_raw(self.owned.as_ptr()) });
    }
}

impl Direct {
    pub(crate) fn new(runtime: &crate::Runtime) -> Self {
        // SAFETY: all-zero bytes are a valid DirectState (null pointers,
        // zero counts).
        let mut state: Box<DirectState> = unsafe { Box::new_zeroed().assume_init() };
        state.cap = DEFAULT_DEPTH;
        let owned = NonNull::from(Box::leak(state));
        let mut d = Self { owned, configured_cap: DEFAULT_DEPTH, floor: 0, census: InlineCensus::default(), panic: None };
        if let Some(live) = runtime.live() {
            d.install(live);
        }
        d
    }

    /// Point the block at the runtime's entry table.
    fn install(&mut self, live: &Live) {
        let s = self.state();
        s.live = live.table.as_ptr();
        s.pcmap = live.rows.pcmap;
        s.thunk = Some(h2rt_thunk as GuestFn);
        (s.text_lo, s.text_hi) = live.rows.text;
    }

    /// Reset invocation state, keeping the entry table.
    pub(crate) fn restart(&mut self) {
        self.floor = 0;
        self.configured_cap = DEFAULT_DEPTH;
        self.census = InlineCensus::default();
        let s = self.state();
        s.budget = 0;
        s.depth = 0;
        s.cap = DEFAULT_DEPTH;
        s.gate = 0;
        s.view = std::ptr::null_mut();
    }

    pub(crate) fn as_ptr(&self) -> DirectPtr {
        DirectPtr(self.owned.as_ptr())
    }

    fn state(&mut self) -> &mut DirectState {
        // SAFETY: owned by self; generated code writes it only while it runs
        // with this context, never concurrently with a Rust borrow.
        unsafe { self.owned.as_mut() }
    }
    /// The direct frames live right now and not yet in the shadow stack:
    /// while generated code runs (an event's backtrace), every level of the
    /// C nesting above the floor; after it handed a transfer up, the levels
    /// it left.
    fn frames(&self) -> &[Frame] {
        // SAFETY: as `state`.
        let s = unsafe { self.owned.as_ref() };
        let depth = (s.depth as usize).min(MAX_DEPTH as usize);
        &s.frames[(self.floor as usize).min(depth)..depth]
    }
}

/// What the entry table holds for a function row of a module that makes
/// its direct calls by entry index alone ([`Dispatch::set_entry_rows`]):
/// the generated original at `start`, run as the runner runs it. Only
/// Rust calls it through the table (none does while the module has no
/// pcmap); the module's own direct calls invoke its handlers themselves.
///
/// # Safety
/// The handler ABI's: the live, exclusive pair a handler is given.
pub(crate) unsafe extern "C" fn h2rt_original(
    cpu: *mut CpuAbi,
    exec: *mut ExecCtxOpaque,
    start: u32,
) -> TransferAbi {
    // SAFETY: the caller's contract.
    let (cpu, ctx) = unsafe { (&mut *cpu, &mut *exec.cast::<ExecCtx>()) };
    let floor = ctx.direct.floor;
    // As in h2rt_thunk: a panic must not unwind through `extern "C"`.
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        match ctx.runtime().resolve_original(start) {
            Some(original) => original.invoke(cpu, ctx, start),
            None => TransferAbi::fault(ctx.emit(Event::InvalidTransfer)),
        }
    }));
    match caught {
        Ok(transfer) => transfer,
        Err(payload) => ctx.direct_panicked(payload, floor),
    }
}

/// Record `frames` in `stack` as the runner records the transfers.
fn replay(stack: &mut crate::frames::ShadowStack, frames: &[Frame]) {
    for f in frames {
        stack.unwind(f.slot);
        if f.kind == abi::CALL {
            stack.call(f.target, f.resume, f.slot);
        }
        stack.enter(f.target);
    }
}

/// The host-call thunk (`H2Direct.thunk`, h2gen.h; see the module doc):
/// the handler a direct call invokes for an overridden entry and an
/// indirect call or jump invokes for a target outside the module's text.
/// The caller recorded the transfer as its top direct frame (its kind and
/// continuation) and took its transfer from the budget.
///
/// # Safety
/// Called only by generated code, with the live, exclusive pair it was
/// invoked with, as it invokes any handler (the handler ABI, ffi.rs), from
/// `h2_direct_enter`'s side of a direct call.
pub(crate) unsafe extern "C" fn h2rt_thunk(
    cpu: *mut CpuAbi,
    exec: *mut ExecCtxOpaque,
    target: u32,
) -> TransferAbi {
    // SAFETY: the caller's contract; generated code touches neither until
    // this returns.
    let (cpu, ctx) = unsafe { (&mut *cpu, &mut *exec.cast::<ExecCtx>()) };
    let floor = ctx.direct.floor;
    // A Rust handler under the thunk may panic. Unwinding out of this
    // `extern "C"` function through the generated frames aborts the
    // process, so the panic is held on the context and the caller gets a
    // fault; the native call that entered generated code resumes the
    // panic in Rust (`ExecCtx::resume_direct_panic`).
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if crate::runner::diagnostics(ctx) {
            host_call::<true>(cpu, ctx, target)
        } else {
            host_call::<false>(cpu, ctx, target)
        }
    }));
    match caught {
        Ok(transfer) => transfer,
        Err(payload) => ctx.direct_panicked(payload, floor),
    }
}

/// [`h2rt_thunk`] for a tier that invokes it through an adapter of its own
/// rather than through `H2Direct.thunk`: the wasm tier's `h2w_thunk_v1`
/// (`web_runtime::lifted`), which a lifted module imports and calls on its
/// frame after its enter test recorded the transfer
/// (docs/recompiler/wasmgen/wasm-tier.md, "Host calls in place").
///
/// # Safety
/// As [`h2rt_thunk`]: called only from generated code's side of a direct
/// call, with the live, exclusive pair that code was invoked with.
pub unsafe fn host_call_thunk(cpu: *mut CpuAbi, exec: *mut ExecCtxOpaque, target: u32) -> TransferAbi {
    // SAFETY: the caller's contract.
    unsafe { h2rt_thunk(cpu, exec, target) }
}

fn host_call<const DIAG: bool>(cpu: &mut CpuAbi, ctx: &mut ExecCtx, target: u32) -> TransferAbi {
    ctx.direct_take_lent();
    // The runner's checks before its safe point; the caller's quiet test
    // was the safe point.
    if let Some(id) = ctx.pending_fault.take() {
        return TransferAbi::fault(id);
    }
    if DIAG && !cpu.valid_abi() {
        return TransferAbi::fault(ctx.emit(Event::InvalidAbi));
    }
    ctx.trips.counts[crate::trips::THUNK] += 1;
    let floor = ctx.direct.floor;
    let (depth, top) = {
        let s = ctx.direct.state();
        let depth = s.depth.min(MAX_DEPTH);
        (depth, depth.checked_sub(1).map(|i| s.frames[i as usize]))
    };
    let transfer = match top {
        Some(f) if depth > floor && f.target == target && f.kind == abi::CALL => {
            TransferAbi::call(target, f.resume)
        }
        Some(f) if depth > floor && f.target == target && f.kind == abi::JUMP => TransferAbi::jump(target),
        _ => return TransferAbi::fault(ctx.emit(Event::InvalidTransfer)),
    };
    // The shadow stack as the runner would have it when it routed this
    // transfer: the frames above the floor, this one last.
    let mark = ctx.frames.mark();
    replay(&mut ctx.frames, ctx.direct.frames());
    ctx.direct.floor = depth;
    // The caller took this transfer's one; step takes it as the runner does.
    let mut remaining = ctx.direct.state().budget.saturating_add(1);
    let mut diag = Diag::thunk::<DIAG>(ctx);
    let mut transfer = transfer;
    let (out, caught) = loop {
        let out = match step::<false, DIAG, true>(cpu, ctx, transfer, (0, 0), &mut remaining, &mut diag) {
            Step::Next(t) | Step::Done(t) => t,
        };
        // The observer can have opened inside this thunk. Its generated
        // caller already entered directly and may take this RETURN inline.
        if matches!(out.kind, abi::CALL | abi::JUMP | abi::RETURN) {
            ctx.observe_transfer(cpu, out);
        }
        // Will a caller above the floor continue inline with `out`? The
        // generated callers make the same test (h2_direct_back): a JUMP's
        // caller hands up, a CALL's continues on a plain return to its
        // continuation, ESP above the slot, the word zero and a transfer
        // left.
        let caught = remaining != 0
            && ctx.leave_word() == 0
            && out.kind == abi::RETURN
            && out.route == abi::RETURN_TARGET
            && out.event_id == 0
            && ctx.direct.state().frames[floor as usize..depth as usize]
                .iter()
                .any(|f| f.kind == abi::CALL && f.resume == out.target_pc && cpu.esp > f.slot);
        if caught
            || !(callout_in_place::<DIAG>(cpu, ctx, out, remaining) || tail_jump_in_place::<DIAG>(cpu, ctx, out, remaining))
        {
            break (out, caught);
        }
        // The runner's frame record for the transfer, as its step makes it.
        ctx.frames.unwind(cpu.esp);
        match out.kind {
            abi::CALL => ctx.frames.call(out.target_pc, out.resume_pc, cpu.esp),
            abi::JUMP => ctx.frames.enter(out.target_pc),
            _ => {}
        }
        ctx.census_continue();
        ctx.trips.counts[crate::trips::THUNK] += 1;
        transfer = out;
    };
    let s = ctx.direct.state();
    s.budget = remaining;
    // Nothing lent back to the caller.
    s.view = std::ptr::null_mut();
    s.gate = 0;
    if caught {
        // The frames stay live in C and are replayed if a later transfer
        // is handed up; what this transfer recorded is popped by the
        // return, as the runner's unwind would have popped it.
        s.depth = depth;
        ctx.frames.rewind(mark);
    } else {
        // Handed up to whatever runs below the floor: the shadow stack is
        // already what the runner would have, so nothing is left to
        // replay.
        s.depth = floor;
    }
    ctx.direct.floor = floor;
    out
}

/// Does the host-call thunk route `out` itself, as the runner's loop would
/// after a safe point that finds nothing to do? Only a Rust handler's
/// callout and its return: a CALL from the entry whose return is a live
/// continuation token ([`ExecCtx::call_guest`]), or a RETURN to one. The
/// safe point must be quiet: the word zero (no interrupt queued, no slice
/// end or request), no latched fault, no return observer, a transfer left
/// and, in the diagnostic instance, a valid CPU header.
#[inline]
pub(crate) fn callout_in_place<const DIAG: bool>(cpu: &CpuAbi, ctx: &ExecCtx, out: TransferAbi, remaining: u64) -> bool {
    let token = match (out.kind, out.route) {
        (abi::CALL, abi::ENTRY) => out.resume_pc,
        (abi::RETURN, abi::RETURN_TARGET | abi::ENTRY | abi::RESUME) => out.target_pc,
        _ => return false,
    };
    crate::continuation::is_token_address(token)
        && remaining != 0
        && out.event_id == 0
        && out.valid_abi()
        && ctx.leave_word() == 0
        && ctx.pending_fault.is_none()
        && ctx.return_observers.is_empty()
        && (!DIAG || cpu.valid_abi())
        && ctx.continuation_live(token)
}

/// Does the host-call thunk route `out` itself as well: a tail jump to an
/// entry (a port that ends by jumping to another, as `ANIM_MANAGER_0x1dd840`
/// jumps to `0x1236f0`), with the same quiet safe point as
/// [`callout_in_place`]? Its target's return to the generated caller is
/// then the plain return that caller takes inline.
#[inline]
pub(crate) fn tail_jump_in_place<const DIAG: bool>(cpu: &CpuAbi, ctx: &ExecCtx, out: TransferAbi, remaining: u64) -> bool {
    out.kind == abi::JUMP
        && out.route == abi::ENTRY
        && !crate::continuation::is_token_address(out.target_pc)
        && remaining != 0
        && out.event_id == 0
        && out.valid_abi()
        && ctx.leave_word() == 0
        && ctx.pending_fault.is_none()
        && ctx.return_observers.is_empty()
        && (!DIAG || cpu.valid_abi())
}

impl DirectState {
    /// `h2_direct_indirect` without the room test: what the entry table
    /// holds for the entry at exactly `pc` (0 for none), or the host-call
    /// thunk for a target outside the module's text.
    fn handler_at(&self, pc: u32) -> usize {
        let off = pc.wrapping_sub(self.text_lo);
        if off >= self.text_hi.wrapping_sub(self.text_lo) {
            return h2rt_thunk as GuestFn as usize;
        }
        // SAFETY: `live` is set (the caller checked), so `pcmap` covers
        // `[text_lo, text_hi)` and holds only row indices (registration,
        // generated.rs), and `live` has an element for each of them and 0
        // (`Live::new`); both outlive the context (`DirectPtr`).
        unsafe {
            let i = *self.pcmap.add(off as usize);
            if i == 0 {
                return 0;
            }
            (*self.live.add(i as usize)).load(Ordering::Acquire)
        }
    }
}

/// Why [`ExecCtx::call_inline`] left a callout to the runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// Direct calls are off for the context, or the runtime has no entry
    /// table.
    Off,
    /// A return observer is open: the runner's safe points must see the
    /// call and its return.
    Observer,
    /// Direct-call nesting is at the cap ([`ExecCtx::set_direct_call_depth`]).
    Depth,
    /// The entry table holds nothing for the target: an interior entry, or
    /// code that is not lifted and executable.
    NotLive,
    /// The safe point before the call would have work (the leave word is
    /// set), no transfer is left, or a fault is latched.
    Busy,
    /// The callee stopped: a blocking call, a preemption, an exit.
    Yield,
    /// The callee faulted.
    Fault,
    /// The callee handed up a call or jump, or returned somewhere else.
    Handed,
    /// The callee returned to the site, but the safe point there would
    /// have work, no transfer is left, or a fault is latched.
    ResumeBusy,
    /// The callee returned to the site with a return observer opened under
    /// it.
    ResumeObserved,
    /// The callee returned to the site after the dispatch tables changed:
    /// the runner decides who resumes there.
    Dispatch,
}

impl Fallback {
    pub const ALL: [Fallback; 11] = [
        Fallback::Off,
        Fallback::Observer,
        Fallback::Depth,
        Fallback::NotLive,
        Fallback::Busy,
        Fallback::Yield,
        Fallback::Fault,
        Fallback::Handed,
        Fallback::ResumeBusy,
        Fallback::ResumeObserved,
        Fallback::Dispatch,
    ];
    /// The name counters and reports use.
    pub fn name(self) -> &'static str {
        match self {
            Fallback::Off => "off",
            Fallback::Observer => "observer",
            Fallback::Depth => "depth",
            Fallback::NotLive => "not_live",
            Fallback::Busy => "busy",
            Fallback::Yield => "yield",
            Fallback::Fault => "fault",
            Fallback::Handed => "handed",
            Fallback::ResumeBusy => "resume_busy",
            Fallback::ResumeObserved => "resume_observed",
            Fallback::Dispatch => "dispatch",
        }
    }
    /// The position in [`Fallback::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }
}

/// What [`ExecCtx::call_inline`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inline {
    /// The callee returned to the site: the guest state is what the
    /// runner's `RETURN` there leaves. Carry on in Rust at the site.
    Returned,
    /// Return `transfer` to the runner unchanged; when the guest later
    /// returns to the site, the runner enters the caller there through its
    /// resume registration.
    Leave { transfer: TransferAbi, why: Fallback },
}

/// One context's [`ExecCtx::call_inline`] outcomes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InlineCensus {
    /// Callouts that returned in place.
    pub returned: u64,
    /// Callouts left to the runner, by [`Fallback::index`].
    pub left: [u64; Fallback::ALL.len()],
}

impl InlineCensus {
    /// Callouts left to the runner for `why`.
    pub fn of(&self, why: Fallback) -> u64 {
        self.left[why.index()]
    }
}

impl ExecCtx {
    /// Call guest `target` in place from a Rust handler, as a generated
    /// function's direct call does (h2gen.h `H2_CALL_SLOT_`), and come back
    /// on a plain return to `site`. The caller has pushed `site` (ESP is
    /// the return slot), holds no memory guard, and is registered to resume
    /// at `site`, which is where the runner enters it after a
    /// [`Inline::Leave`].
    ///
    /// The call takes the entry table's handler for `target` (the host-call
    /// thunk for an overridden entry or a target outside the module's
    /// text), its transfer from the budget and a direct frame, exactly as a
    /// generated caller does, so the shadow stack, the budget and the
    /// frames a hand-up replays are what the runner would have. On
    /// [`Inline::Returned`] it has also taken the return's transfer and,
    /// under the block clock, charged [`crate::preempt::HLE_COST`] as the
    /// runner charges for entering the Rust handler at `site` again.
    ///
    /// It never runs a safe point: whenever one would have work, the
    /// result is [`Inline::Leave`] (see [`Fallback`]), before the call
    /// with `TransferAbi::call(target, site)` and after it with the
    /// callee's transfer.
    pub fn call_inline(&mut self, cpu: &mut CpuAbi, target: u32, site: u32) -> Inline {
        let out = self.try_inline(cpu, target, site);
        let census = &mut self.direct.census;
        match out {
            Inline::Returned => census.returned += 1,
            Inline::Leave { why, .. } => census.left[why.index()] += 1,
        }
        out
    }

    /// This context's [`call_inline`](Self::call_inline) outcomes since it
    /// was made or restarted.
    pub fn inline_census(&self) -> InlineCensus {
        self.direct.census
    }

    fn try_inline(&mut self, cpu: &mut CpuAbi, target: u32, site: u32) -> Inline {
        let before = |why| Inline::Leave { transfer: TransferAbi::call(target, site), why };
        if self.direct_ptr.0.is_null() {
            return before(Fallback::Off);
        }
        if !self.return_observers.is_empty() {
            return before(Fallback::Observer);
        }
        let word = self.leave_word();
        let latched = self.pending_fault.is_some();
        let s = self.direct.state();
        if s.live.is_null() {
            return before(Fallback::Off);
        }
        if s.depth >= s.cap || s.depth >= MAX_DEPTH {
            return before(Fallback::Depth);
        }
        let f = s.handler_at(target);
        if f == 0 {
            return before(Fallback::NotLive);
        }
        if s.budget == 0 || word != 0 || latched {
            return before(Fallback::Busy);
        }
        // h2_direct_enter.
        let (my, slot) = (s.depth, cpu.esp);
        s.frames[my as usize] = Frame { kind: abi::CALL, target, resume: site, slot };
        s.depth = my + 1;
        s.budget -= 1;
        let generation = self.runtime.dispatch_generation();
        cpu.eip = target;
        let r = if f == h2rt_thunk as GuestFn as usize {
            self.direct_clear_view();
            if crate::runner::diagnostics(self) {
                host_call::<true>(cpu, self, target)
            } else {
                host_call::<false>(cpu, self, target)
            }
        } else {
            // SAFETY: the entry table holds only generated handlers, the
            // thunk and 0 (`Live::value`, `Live::overridden_value`).
            let f = unsafe { std::mem::transmute::<usize, GuestFn>(f) };
            crate::ffi::call_native(f, cpu, self, target)
        };
        // h2_direct_back; otherwise the frame stays for the hand-up's
        // replay, as a generated caller leaves it.
        let after = |why| Inline::Leave { transfer: r, why };
        let plain = r.kind == abi::RETURN
            && r.route == abi::RETURN_TARGET
            && r.target_pc == site
            && r.event_id == 0
            && cpu.esp > slot;
        if !plain {
            return after(match r.kind {
                abi::STOP => Fallback::Yield,
                abi::FAULT => Fallback::Fault,
                _ => Fallback::Handed,
            });
        }
        let word = self.leave_word();
        let latched = self.pending_fault.is_some();
        if self.direct.state().budget == 0 || word != 0 || latched {
            return after(Fallback::ResumeBusy);
        }
        if !self.return_observers.is_empty() {
            return after(Fallback::ResumeObserved);
        }
        if self.runtime.dispatch_generation() != generation {
            return after(Fallback::Dispatch);
        }
        let s = self.direct.state();
        s.budget -= 1;
        s.depth = my;
        if self.runtime.block_clock() {
            crate::ffi::sync_accesses(self);
            self.spend_accesses(crate::preempt::HLE_COST);
        }
        Inline::Returned
    }
}

impl ExecCtx {
    /// Let generated code of a direct-call module invoke its callees
    /// directly on this context (the default), or make every call go
    /// through the runner, as a module built with `H2_DIRECT_CALLS=0` does.
    /// For comparisons and diagnostics; the result of a run is the same.
    pub fn enable_direct_calls(&mut self, enabled: bool) {
        self.direct_ptr.0 = if enabled {
            self.direct.owned.as_ptr()
        } else {
            std::ptr::null_mut()
        };
    }
    /// Route transfers from this invocation through the runner. A comparison
    /// at a generated call boundary needs the outgoing frame before the
    /// callee runs, including when its caller entered via a direct thunk.
    pub fn with_routed_calls<T>(&mut self, run: impl FnOnce(&mut ExecCtx) -> T) -> T {
        struct Restore<'a> {
            ctx: &'a mut ExecCtx,
            previous: DirectPtr,
        }

        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                std::mem::swap(&mut self.ctx.direct_ptr, &mut self.previous);
            }
        }

        let previous = std::mem::replace(&mut self.direct_ptr, DirectPtr(std::ptr::null_mut()));
        let restore = Restore { ctx: self, previous };
        run(restore.ctx)
    }

    /// Cap direct-call nesting at `depth` (at most [`MAX_DEPTH`]; default
    /// [`DEFAULT_DEPTH`]). A call past it goes through the runner.
    pub fn set_direct_call_depth(&mut self, depth: u32) {
        self.direct.configured_cap = depth.min(MAX_DEPTH);
        self.update_observed_depth();
    }

    /// New direct edges stay with the runner while a guest return is
    /// observed. The configured cap also survives a change made mid-call.
    pub(crate) fn update_observed_depth(&mut self) {
        let cap = if self.return_observers.is_empty() { self.direct.configured_cap } else { 0 };
        self.direct.state().cap = cap;
    }
    /// About to invoke a native handler from Rust: nothing lends it a view,
    /// whatever a direct call into a handler that does not take one left.
    #[inline]
    pub(crate) fn direct_clear_view(&mut self) {
        let s = self.direct.state();
        s.view = std::ptr::null_mut();
        s.gate = 0;
    }
    /// A handler under the host-call thunk panicked: hold the payload and
    /// leave the direct state as a transfer handed up past the thunk's
    /// frames does (nothing lent, nothing left to replay). The fault is
    /// what the generated caller hands up to the native call, which
    /// resumes the panic ([`ExecCtx::resume_direct_panic`]).
    pub(crate) fn direct_panicked(&mut self, payload: Box<dyn std::any::Any + Send>, floor: u32) -> TransferAbi {
        self.direct.floor = floor;
        let s = self.direct.state();
        s.depth = floor;
        s.view = std::ptr::null_mut();
        s.gate = 0;
        self.direct.panic.get_or_insert(payload);
        TransferAbi::fault(self.emit(Event::InvalidTransfer))
    }
    /// Generated code returned to Rust: resume the panic the thunk held, if
    /// any, so it unwinds the Rust frames as any handler panic does.
    #[inline]
    pub(crate) fn resume_direct_panic(&mut self) {
        if let Some(payload) = self.direct.panic.take() {
            std::panic::resume_unwind(payload);
        }
    }
    /// The runner is about to invoke a handler with `remaining` transfers
    /// left. The entry table is checked again first if the guest's lifted
    /// code may have changed since ([`crate::Runtime::live_checked`]).
    #[inline]
    pub(crate) fn direct_begin(&mut self, remaining: u64) {
        let live = self.runtime.live_checked();
        let s = self.direct.state();
        s.budget = remaining;
        if s.live.is_null()
            && let Some(live) = live
        {
            self.direct.install(live);
        }
    }
    /// The invocation returned: what is left of `remaining`. Transfers the
    /// handlers made directly count as routed ones (`count`; not inside the
    /// host-call thunk, whose caller's runner counts them), and frames they
    /// left live enter the shadow stack as the runner would have recorded
    /// them.
    #[inline]
    pub(crate) fn direct_end(&mut self, remaining: u64, count: bool) -> u64 {
        let left = self.direct.state().budget.min(remaining);
        let used = remaining - left;
        if count {
            self.trips.counts[crate::trips::DIRECT] += used;
        }
        if count
            && used != 0
            && let Some(p) = &mut self.profile
        {
            p.transfers += used;
            p.direct_transfers += used;
        }
        if !self.direct.frames().is_empty() {
            replay(&mut self.frames, self.direct.frames());
            let floor = self.direct.floor;
            self.direct.state().depth = floor;
        }
        left
    }
    /// The host-call thunk was entered: what the generated caller lent with
    /// the call belongs to a generated callee, so settle it here. The view
    /// is the context's own; its count is spent as the caller's exit would
    /// have spent it before the runner ran this transfer, and a lent hold on
    /// the RAM gate is released before any Rust code here takes a guard.
    fn direct_take_lent(&mut self) {
        let s = self.direct.state();
        let view = std::mem::replace(&mut s.view, std::ptr::null_mut());
        if std::mem::take(&mut s.gate) != 0 {
            // SAFETY: the view the caller lent with the hold, which it gave
            // up (h2gen.h H2_LEND_); it takes back only what `gate` holds,
            // and that is 0 when the thunk returns.
            unsafe { crate::ffi::release_lent_gate(view) };
        }
        crate::ffi::sync_accesses(self);
    }
    /// The shadow stack with the live direct frames on top.
    pub(crate) fn backtrace_with_direct(&self, pc: u32) -> Vec<crate::GuestFrame> {
        match self.direct.frames() {
            [] => self.frames.snapshot(pc),
            live => {
                let mut stack = self.frames.clone();
                replay(&mut stack, live);
                stack.snapshot(pc)
            }
        }
    }
    /// The budget a nested runner must give back to the one it runs inside.
    pub(crate) fn direct_budget(&mut self) -> u64 {
        self.direct.state().budget
    }
    pub(crate) fn set_direct_budget(&mut self, budget: u64) {
        self.direct.state().budget = budget;
    }
    /// What the entry table holds for entry `pc` (`H2_ENTRY_STATS`).
    pub(crate) fn live_state(&self, pc: u32) -> crate::entry_stats::Slot {
        use crate::entry_stats::Slot as S;
        let Some(live) = self.runtime().live() else {
            return S::NoEntry;
        };
        match live.rows().index_of(pc) {
            None => S::NoEntry,
            Some(i) if live.get(i) != 0 => S::Live,
            Some(_) => S::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn a(_: *mut CpuAbi, _: *mut ExecCtxOpaque, _: u32) -> TransferAbi {
        TransferAbi::stop(0)
    }
    unsafe extern "C" fn b(_: *mut CpuAbi, _: *mut ExecCtxOpaque, _: u32) -> TransferAbi {
        TransferAbi::stop(1)
    }

    fn table() -> Live {
        // Function A at 0x1000, an interior label at 0x1010, function B at
        // 0x2000.
        Live::new(std::sync::Arc::new(EntryTable::new(
            vec![(0x1000, Some(a as GuestFn)), (0x1010, None), (0x2000, Some(b as GuestFn))],
            std::ptr::null(),
            (0x1000, 0x2001),
        )))
    }

    #[test]
    fn routed_calls_restore_the_callers_mode() {
        let rt = crate::Runtime::new(crate::Guest::new(), Dispatch::default());
        let mut ctx = ExecCtx::new(rt, 1);
        for enabled in [false, true] {
            ctx.enable_direct_calls(enabled);
            let previous = ctx.direct_ptr.0;
            ctx.with_routed_calls(|ctx| {
                assert!(ctx.direct_ptr.0.is_null());
                ctx.with_routed_calls(|inner| assert!(inner.direct_ptr.0.is_null()));
                assert!(ctx.direct_ptr.0.is_null());
            });
            assert_eq!(ctx.direct_ptr.0, previous);
        }
    }

    #[test]
    fn the_thunk_observes_a_return_before_its_generated_caller_resumes_inline() {
        use crate::{Guest, Runtime, guest::Permissions};
        use std::sync::Arc;
        const TARGET: u32 = 0x1000;
        const RESUME: u32 = 0x1004;
        const SLOT: u32 = 0x2000;

        let seen = Arc::new(AtomicUsize::new(0));
        let record = Arc::clone(&seen);
        let mut d = Dispatch::default();
        d.register_override(TARGET, "observe", move |c, ctx, _| {
            let record = Arc::clone(&record);
            assert!(ctx.observe_guest_return(c, 8, move |c, _| {
                assert_eq!(c.esp, SLOT + 12);
                record.fetch_add(1, Ordering::Relaxed);
            }));
            assert_eq!(ctx.direct.state().cap, 0);
            ctx.set_direct_call_depth(7);
            assert_eq!(ctx.direct.state().cap, 0);
            ctx.memory().ret(c, 8)
        });
        let rt = Runtime::new(Guest::new(), d);
        rt.memory().map_zeroed(TARGET, 0x1000, Permissions::RX).unwrap();
        rt.memory().map_zeroed(SLOT, 0x1000, Permissions::RW).unwrap();
        rt.memory().set_u32(SLOT, RESUME).unwrap();
        let mut ctx = ExecCtx::new(rt, 1);
        let mut c = CpuAbi { esp: SLOT, ..CpuAbi::default() };
        let s = ctx.direct.state();
        s.budget = 80;
        s.depth = 1;
        s.frames[0] = Frame { kind: abi::CALL, target: TARGET, resume: RESUME, slot: SLOT };
        let returned = host_call::<false>(&mut c, &mut ctx, TARGET);
        assert_eq!(returned, TransferAbi::ret(RESUME));
        assert_eq!(ctx.direct.state().depth, 1, "C catches the return inline");
        assert_eq!(ctx.direct.state().cap, 7);
        assert_eq!(seen.load(Ordering::Relaxed), 1);
    }

    const OUT_TARGET: u32 = 0x1000;
    const OUT_CALLEE: u32 = 0x1100;
    const OUT_RESUME: u32 = 0x1004;
    const OUT_SLOT: u32 = 0x2800;

    /// A context whose direct frame is a generated caller's call of
    /// `OUT_TARGET`, an override that calls `OUT_CALLEE` through a
    /// continuation (`call_guest_named`) and, when that returns, returns to
    /// its caller with EAX doubled. `callee` answers `OUT_CALLEE`.
    fn callout_context(
        callee: impl Fn(&mut CpuAbi, &mut ExecCtx, u32) -> Result<TransferAbi, crate::GuestFault> + Send + Sync + 'static,
    ) -> (CpuAbi, ExecCtx) {
        use crate::{Guest, Runtime, guest::Permissions};
        let mut d = Dispatch::default();
        d.register_override(OUT_TARGET, "calls out", |c, ctx, _| {
            let rt = ctx.runtime().clone();
            ctx.call_guest_named(c, &mut rt.memory(), OUT_CALLEE, "direct-test", |c, ctx| {
                c.eax = c.eax.wrapping_mul(2);
                ctx.memory().ret(c, 0)
            })
        });
        d.register_override(OUT_CALLEE, "callee", callee);
        let rt = Runtime::new(Guest::new(), d);
        rt.memory().map_zeroed(OUT_TARGET, 0x1000, Permissions::RX).unwrap();
        rt.memory().map_zeroed(OUT_SLOT & !0xfff, 0x1000, Permissions::RW).unwrap();
        rt.memory().set_u32(OUT_SLOT, OUT_RESUME).unwrap();
        let mut ctx = ExecCtx::new(rt, 1);
        let c = CpuAbi { esp: OUT_SLOT, eax: 5, ..CpuAbi::default() };
        let s = ctx.direct.state();
        s.budget = 80;
        s.depth = 1;
        s.frames[0] = Frame { kind: abi::CALL, target: OUT_TARGET, resume: OUT_RESUME, slot: OUT_SLOT };
        (c, ctx)
    }

    /// A Rust handler's callout runs inside the thunk: the callee, then the
    /// continuation, and the handler's own return comes back to the
    /// generated caller inline, with each transfer the runner would have
    /// routed taken from the budget and nothing left live.
    #[test]
    fn the_thunk_routes_a_callout_and_its_return_in_place() {
        let (mut c, mut ctx) = callout_context(|c, ctx, _| {
            c.eax += 1;
            ctx.memory().ret(c, 0)
        });
        let before = ctx.frames.snapshot(0);
        let out = host_call::<false>(&mut c, &mut ctx, OUT_TARGET);
        assert_eq!(out, TransferAbi::ret(OUT_RESUME));
        assert_eq!((c.eax, c.esp), (12, OUT_SLOT + 4), "callee, then continuation, then the return");
        let s = ctx.direct.state();
        assert_eq!(s.depth, 1, "the generated caller catches the return inline");
        assert_eq!(s.budget, 80 - 2, "the callout and its return, as the runner's transfers");
        assert!(ctx.live_continuations().is_empty());
        assert_eq!(ctx.trips.counts[crate::trips::THUNK], 3);
        assert_eq!(ctx.trips.counts[..crate::trips::DIRECT].iter().sum::<u64>(), 0, "no trip");
        assert_eq!(ctx.frames.snapshot(0), before, "the shadow stack as the return leaves it");
    }

    /// A callee that blocks hands its STOP up past the frames, with the
    /// continuation still live for the runner to run when the callee
    /// returns; a callout made with the word set is handed up untouched.
    #[test]
    fn a_callout_that_stops_or_finds_the_word_set_is_handed_up() {
        let (mut c, mut ctx) = callout_context(|_, _, _| Ok(TransferAbi::stop(0)));
        let out = host_call::<false>(&mut c, &mut ctx, OUT_TARGET);
        assert_eq!(out, TransferAbi::stop(0));
        assert_eq!(ctx.direct.state().depth, 0, "handed up past the frames");
        assert_eq!(ctx.direct.state().budget, 80 - 1);
        assert_eq!(ctx.live_continuations().len(), 1, "the runner runs it when the callee returns");

        let (mut c, mut ctx) = callout_context(|c, ctx, _| ctx.memory().ret(c, 0));
        ctx.wake(crate::preempt::REQUEST);
        let out = host_call::<false>(&mut c, &mut ctx, OUT_TARGET);
        assert_eq!((out.kind, out.target_pc), (abi::CALL, OUT_CALLEE), "the callout, for the runner");
        assert_eq!((ctx.direct.state().depth, ctx.direct.state().budget), (0, 80));
        assert_eq!(c.eax, 5, "the callee has not run");
    }

    /// A Rust handler that ends with a tail jump to another (a port jumping
    /// to the next): the thunk routes the jump, and the target's return
    /// comes back to the generated caller inline. With the word set the
    /// jump is handed up.
    #[test]
    fn the_thunk_routes_a_tail_jump_in_place() {
        use crate::{Guest, Runtime, guest::Permissions};
        let context = || {
            let mut d = Dispatch::default();
            d.register_override(OUT_TARGET, "jumps on", |c, _, _| {
                c.eax += 1;
                Ok(TransferAbi::jump(OUT_CALLEE))
            });
            d.register_override(OUT_CALLEE, "tail", |c, ctx, _| {
                c.eax *= 2;
                ctx.memory().ret(c, 0)
            });
            let rt = Runtime::new(Guest::new(), d);
            rt.memory().map_zeroed(OUT_TARGET, 0x1000, Permissions::RX).unwrap();
            rt.memory().map_zeroed(OUT_SLOT & !0xfff, 0x1000, Permissions::RW).unwrap();
            rt.memory().set_u32(OUT_SLOT, OUT_RESUME).unwrap();
            let mut ctx = ExecCtx::new(rt, 1);
            let s = ctx.direct.state();
            s.budget = 80;
            s.depth = 1;
            s.frames[0] = Frame { kind: abi::CALL, target: OUT_TARGET, resume: OUT_RESUME, slot: OUT_SLOT };
            (CpuAbi { esp: OUT_SLOT, eax: 5, ..CpuAbi::default() }, ctx)
        };
        let (mut c, mut ctx) = context();
        let before = ctx.frames.snapshot(0);
        let out = host_call::<false>(&mut c, &mut ctx, OUT_TARGET);
        assert_eq!(out, TransferAbi::ret(OUT_RESUME));
        assert_eq!((c.eax, c.esp), (12, OUT_SLOT + 4));
        let s = ctx.direct.state();
        assert_eq!((s.depth, s.budget), (1, 80 - 1), "the jump, as the runner's transfer; caught inline");
        assert_eq!(ctx.trips.counts[crate::trips::THUNK], 2);
        assert_eq!(ctx.frames.snapshot(0), before);

        let (mut c, mut ctx) = context();
        ctx.wake(crate::preempt::REQUEST);
        let out = host_call::<false>(&mut c, &mut ctx, OUT_TARGET);
        assert_eq!(out, TransferAbi::jump(OUT_CALLEE), "the jump, for the runner");
        assert_eq!((ctx.direct.state().depth, ctx.direct.state().budget), (0, 80));
        assert_eq!(c.eax, 6, "the tail has not run");
    }

    const PANIC_TARGET: u32 = 0x1000;
    const PANIC_RESUME: u32 = 0x1004;
    const PANIC_SLOT: u32 = 0x2000;

    /// A context whose direct frame is a call of `PANIC_TARGET`, which an
    /// override answers by panicking, as the thunk finds it from generated
    /// code.
    fn panicking_context() -> (CpuAbi, ExecCtx) {
        use crate::{Guest, Runtime, guest::Permissions};
        let mut d = Dispatch::default();
        d.register_override(PANIC_TARGET, "panics", |_, _, _| panic!("anim stream: direct-test"));
        let rt = Runtime::new(Guest::new(), d);
        rt.memory().map_zeroed(PANIC_TARGET, 0x1000, Permissions::RX).unwrap();
        rt.memory().map_zeroed(PANIC_SLOT, 0x1000, Permissions::RW).unwrap();
        rt.memory().set_u32(PANIC_SLOT, PANIC_RESUME).unwrap();
        let mut ctx = ExecCtx::new(rt, 1);
        let c = CpuAbi { esp: PANIC_SLOT, ..CpuAbi::default() };
        let s = ctx.direct.state();
        s.budget = 80;
        s.depth = 1;
        s.frames[0] = Frame { kind: abi::CALL, target: PANIC_TARGET, resume: PANIC_RESUME, slot: PANIC_SLOT };
        (c, ctx)
    }

    #[test]
    fn a_panic_under_the_thunk_is_held_and_answered_with_a_fault() {
        let (mut c, mut ctx) = panicking_context();
        // SAFETY: the live, exclusive pair, as generated code passes it.
        let out = unsafe { h2rt_thunk(&mut c, (&mut ctx as *mut ExecCtx).cast(), PANIC_TARGET) };
        assert_eq!(out.kind, abi::FAULT, "handed up as a fault, not unwound");
        let payload = ctx.direct.panic.take().expect("the payload is held");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"anim stream: direct-test"));
        assert_eq!(ctx.direct.state().depth, 0, "nothing left to replay");
        assert_eq!(ctx.direct.floor, 0);
    }

    unsafe extern "C" fn calls_the_thunk(cpu: *mut CpuAbi, exec: *mut ExecCtxOpaque, target: u32) -> TransferAbi {
        // SAFETY: the pair `call_native` passes, handed on.
        unsafe { h2rt_thunk(cpu, exec, target) }
    }

    #[test]
    fn the_native_call_resumes_a_panic_the_thunk_held() {
        let (mut c, mut ctx) = panicking_context();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::ffi::call_native(calls_the_thunk, &mut c, &mut ctx, PANIC_TARGET)
        }));
        let payload = caught.expect_err("the panic reaches the Rust caller");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"anim stream: direct-test"));
        assert!(ctx.direct.panic.is_none(), "taken once");
    }

    #[test]
    fn indices_are_rows_plus_one_and_zero_is_none() {
        let live = table();
        assert_eq!(live.rows().index_of(0x1000), Some(1));
        assert_eq!(live.rows().index_of(0x1010), Some(2));
        assert_eq!(live.rows().index_of(0x2000), Some(3));
        assert_eq!(live.rows().index_of(0x1001), None);
        assert_eq!(live.table.len(), 4);
        assert_eq!(live.get(0), 0);
        assert_eq!(live.get(99), 0);
    }

    #[test]
    fn nothing_is_live_until_the_code_is_checked() {
        let live = table();
        live.sync_overrides(&Dispatch::default());
        assert_eq!((live.get(1), live.get(2), live.get(3)), (0, 0, 0));
        assert_eq!(live.checked(), 0);
    }

    #[test]
    fn a_checked_table_holds_executable_function_entries_only() {
        let live = table();
        live.check_code(7, vec![true, true, false], &Dispatch::default());
        assert_eq!(live.checked(), 7);
        assert_eq!(live.get(1), a as *const () as usize);
        assert_eq!(live.get(2), 0, "an interior entry is never live");
        assert_eq!(live.get(3), 0, "not lifted executable code");
        // The same identity again changes nothing; a new one re-reads.
        live.check_code(7, vec![false, false, true], &Dispatch::default());
        assert_eq!((live.get(1), live.get(3)), (a as *const () as usize, 0));
        live.check_code(8, vec![false, false, true], &Dispatch::default());
        assert_eq!((live.get(1), live.get(3)), (0, b as *const () as usize));
    }

    #[test]
    fn overrides_take_the_thunk_and_give_the_handler_back() {
        let thunk = h2rt_thunk as GuestFn as usize;
        let live = table();
        let mut d = Dispatch::default();
        live.check_code(1, vec![true, true, true], &d);
        d.register_override(0x2000, "o", |_, _, _| Ok(TransferAbi::stop(2)));
        live.sync_overrides(&d);
        assert_eq!((live.get(1), live.get(3)), (a as *const () as usize, thunk));
        d.set_enabled(0x2000, false);
        live.sync_overrides(&d);
        assert_eq!(live.get(3), b as *const () as usize);
        d.set_enabled(0x2000, true);
        live.sync_overrides(&d);
        // A re-check keeps an override's element on the thunk.
        live.check_code(2, vec![true, true, true], &d);
        assert_eq!((live.get(1), live.get(3)), (a as *const () as usize, thunk));
        // An override off the table touches nothing.
        d.register_override(0x1001, "elsewhere", |_, _, _| Ok(TransferAbi::stop(3)));
        live.sync_overrides(&d);
        assert_eq!(live.get(1), a as *const () as usize);
    }

    /// A module registered entry by entry, with function entries at 0x1000
    /// and 0x2000 and an interior one at 0x1010, its rows in that order,
    /// on lifted executable code.
    fn rows_runtime() -> std::sync::Arc<crate::Runtime> {
        use crate::{Guest, Runtime, guest::Permissions};
        let mut g = Guest::new();
        g.map_zeroed(0x1000, 0x2000, Permissions::RX).unwrap();
        g.guard_code(0x1000, 0x2000).unwrap();
        let mut d = Dispatch::default();
        for a in [0x1000, 0x1010, 0x2000] {
            d.register_generated_rust(a, |cpu, _, start| {
                cpu.eax = start;
                Ok(TransferAbi::stop(0))
            })
            .unwrap();
        }
        d.set_entry_rows(&[(0x1000, true), (0x1010, false), (0x2000, true)]).unwrap();
        Runtime::new(g, d)
    }

    #[test]
    fn entry_rows_keep_a_live_table_without_a_pcmap() {
        let original = h2rt_original as GuestFn as usize;
        let thunk = h2rt_thunk as GuestFn as usize;
        let rt = rows_runtime();
        let live = rt.live_checked().expect("the rows make an entry table");
        assert_eq!((live.get(1), live.get(2), live.get(3)), (original, 0, original));
        rt.edit_dispatch(|d| d.register_override(0x2000, "o", |_, _, _| Ok(TransferAbi::stop(2))));
        let live = rt.live_checked().unwrap();
        assert_eq!((live.get(1), live.get(3)), (original, thunk));
        // A context's block points at it, with no pcmap: every target of a
        // Rust call in place is the thunk's.
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        ctx.direct_begin(5);
        let s = ctx.direct.state();
        assert!(!s.live.is_null());
        assert_eq!(s.budget, 5);
        assert_eq!(s.handler_at(0x1000), thunk);
        rt.edit_dispatch(|d| {
            assert_eq!(d.set_entry_rows(&[(0x1000, true)]), Err(crate::dispatch::RegistrationError::SecondEntryTable));
        });
        let mut d = Dispatch::default();
        assert_eq!(
            d.set_entry_rows(&[(0x3000, true)]),
            Err(crate::dispatch::RegistrationError::MissingOwner(0x3000))
        );
    }

    #[test]
    fn the_original_adapter_runs_the_generated_handler_at_its_start() {
        let rt = rows_runtime();
        let mut ctx = ExecCtx::new(rt, 1);
        let mut c = CpuAbi::xbox_thread();
        let t = crate::ffi::call_native(h2rt_original, &mut c, &mut ctx, 0x1010);
        assert_eq!((t, c.eax), (TransferAbi::stop(0), 0x1010));
        let t = crate::ffi::call_native(h2rt_original, &mut c, &mut ctx, 0x1004);
        assert_eq!(t.kind, abi::FAULT, "no original there");
    }

    #[test]
    fn a_watched_entry_takes_the_thunk_until_the_watch_is_cleared() {
        let thunk = h2rt_thunk as GuestFn as usize;
        let live = table();
        let mut d = Dispatch::default();
        live.check_code(1, vec![true, true, true], &d);
        d.watch_entries([0x2000, 0x9999]);
        live.sync_overrides(&d);
        assert_eq!((live.get(1), live.get(3)), (a as *const () as usize, thunk));
        // A re-check keeps it on the thunk.
        live.check_code(2, vec![true, true, true], &d);
        assert_eq!(live.get(3), thunk);
        d.clear_watched_entries();
        live.sync_overrides(&d);
        assert_eq!(live.get(3), b as *const () as usize);
    }
}
