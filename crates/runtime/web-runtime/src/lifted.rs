//! The lifted module: the one `wasmgen` makes from the visitor's XBE, under
//! the contract in `wasmgen-abi` (docs/recompiler/wasmgen/wasm-tier.md, "Interfaces").
//!
//! - [`Lifted`] is what the module carries for the runtime: its
//!   `h2w.registry` (entries, resumes and owners in table indices) and its
//!   `h2w.strings` (what [`h2w_unsupported_v1`] names), after the version
//!   check against `h2w_abi_version`.
//! - [`import_table`] is what it imports from module `h2`, in
//!   `wasmgen_abi::IMPORTS` order: the runtime's own `extern "C"` helpers,
//!   which in wasm32's C ABI have the imports' signatures, and three
//!   adapters, [`h2w_unsupported_v1`], the SSE helper and the host-call
//!   thunk [`h2w_thunk_v1`].
//! - [`register`] puts each registry row into the runtime's dispatch as a
//!   generated original that runs its handler through a [`Handlers`]: on
//!   wasm32 [`TableHandlers`], a `call_indirect` into this module's function
//!   table, where the page put the module's `h2w_table`; on a host, the test
//!   harness's wasm engine (`tests/retail_boot.rs`). The entry rows also
//!   make the runtime's entry table (`Dispatch::set_entry_rows`), which the
//!   module's direct calls read through the context's second word
//!   (`wasmgen_abi::direct`).
//!
//! A handler is `(cpu, ctx, start) -> kind` over a [`Frame`]: the runtime's
//! `CpuAbi` is copied into the frame, the handler runs, and the CPU and the
//! `TransferAbi` it left are copied out. `ctx` is the runtime's `ExecCtx`,
//! whose first word is the address of its preempt word, as the contract
//! asks.

use runtime::{CpuAbi, ExecCtx, ExecCtxOpaque, Runtime, TransferAbi};
use std::ffi::CString;
use std::sync::{Arc, RwLock};
use wasmgen_abi as abi;

/// What the lifted module carries for the runtime.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lifted {
    pub registry: abi::Registry,
    pub strings: Vec<String>,
}

impl Lifted {
    /// From the module's `h2w_abi_version()` and its two custom sections
    /// (`WebAssembly.Module.customSections` on the page).
    pub fn parse(version: u32, registry: &[u8], strings: &[u8]) -> Result<Self, String> {
        if version != abi::VERSION {
            return Err(format!(
                "lifted module: contract version {version}, this runtime implements {}",
                abi::VERSION
            ));
        }
        let registry = abi::Registry::decode(registry).map_err(|e| format!("lifted module: {e}"))?;
        let strings = abi::decode_strings(strings).map_err(|e| format!("lifted module: {e}"))?;
        Ok(Self { registry, strings })
    }

    /// From the module's bytes, for a host that has no
    /// `WebAssembly.Module`: the sections found by name. The version is
    /// the registry's, which [`abi::Registry::decode`] checks.
    pub fn from_module(bytes: &[u8]) -> Result<Self, String> {
        let section = |name| abi::custom_section(bytes, name).ok_or_else(|| format!("lifted module: no {name} section"));
        Self::parse(abi::VERSION, section(abi::SECTION_REGISTRY)?, section(abi::SECTION_STRINGS)?)
    }

    /// The mnemonic and detail an [`abi::UNSUPPORTED`] call names.
    pub fn unsupported(&self, id: u32) -> (&str, &str) {
        let at = |i: usize| self.strings.get(i).map_or("", String::as_str);
        match self.strings.get(id as usize) {
            Some(m) => (m, at(id as usize + 1)),
            None => ("unsupported", "string id outside h2w.strings"),
        }
    }
}

/// Runs the lifted module's handlers.
pub trait Handlers: Send + Sync + 'static {
    /// Run handler `index` (owner `index` of the registry) from selector
    /// `start` on `cpu` and `ctx`; the transfer it left.
    fn call(&self, index: u32, cpu: &mut CpuAbi, ctx: &mut ExecCtx, start: u32) -> TransferAbi;
}

/// A handler's frame: `CpuAbi`, the `TransferAbi` it leaves, the
/// fast-memory view, its helper scratch (`wasmgen_abi::frame`).
#[repr(C, align(16))]
pub struct Frame(pub [u8; abi::frame::SIZE as usize]);

const _: () = assert!(abi::FRAME_ALIGN == 16);
const _: () = assert!(size_of::<CpuAbi>() == abi::cpu::SIZE as usize);
const _: () = assert!(size_of::<TransferAbi>() == abi::transfer::SIZE as usize);

impl Default for Frame {
    fn default() -> Self {
        Frame([0; abi::frame::SIZE as usize])
    }
}

impl Frame {
    pub fn put_cpu(&mut self, cpu: &CpuAbi) {
        // SAFETY: the frame starts with CpuAbi's 288 bytes (asserted above);
        // CpuAbi is plain old data.
        unsafe { std::ptr::write_unaligned(self.0.as_mut_ptr().cast::<CpuAbi>(), *cpu) }
    }

    pub fn cpu(&self) -> CpuAbi {
        // SAFETY: as in put_cpu; any bit pattern is a CpuAbi.
        unsafe { std::ptr::read_unaligned(self.0.as_ptr().cast::<CpuAbi>()) }
    }

    pub fn transfer(&self) -> TransferAbi {
        let at = abi::frame::TRANSFER as usize;
        // SAFETY: the transfer's 28 bytes are inside the frame; any bit
        // pattern is a TransferAbi (the runtime checks its header).
        unsafe { std::ptr::read_unaligned(self.0[at..].as_ptr().cast::<TransferAbi>()) }
    }

    /// The fast-memory view the handler reads (`abi::frame::VIEW`): the
    /// address of the context's `FastAccess` in the shared memory, or 0
    /// for none, when every access goes through the helpers.
    pub fn put_view(&mut self, view: u32) {
        let at = abi::frame::VIEW as usize;
        self.0[at..at + 4].copy_from_slice(&view.to_le_bytes());
    }

    pub fn view(&self) -> u32 {
        let at = abi::frame::VIEW as usize;
        u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }
}

// The view's layout (`wasmgen_abi::fastmem`) is
// `lowering::fastmem::Layout::WASM32`, which the runtime asserts equal to
// its own structures when built for wasm32 (`runtime::ffi::fast_layout`);
// on a 64-bit host the pointers are wider and no handler reads a view (the
// test harnesses pass 0).

/// Run `f` (one handler call on `frame`) with the context's fast-memory
/// view in the frame when `fast` (`h2abi_v1_fast_acquire`: none while
/// the context's fast memory is off), and settle what the handler counted
/// in it afterwards (`h2abi_v1_fast_release`), as `call_native` does
/// for a native handler. The handler's direct callees run on the same
/// frame and read the same view, so one acquire and one release cover a
/// whole chain of calls in place, as the C tier lends its view down a
/// direct call (`FEATURE_DIRECT_VIEW`), and the release comes before the
/// runner sees the transfer. The view is the context's own `FastAccess`:
/// the host-call thunk ([`h2w_thunk_v1`]) settles what the chain counted
/// before any Rust runs, and whatever it runs settles its own, re-arming
/// the view's budget at what the slice has left, so the chain goes on
/// counting against the same clock.
/// Only on wasm32: a view is an address in the module's 32-bit memory.
pub fn with_view<T>(fast: bool, frame: &mut Frame, ctx: &mut ExecCtx, f: impl FnOnce(&mut Frame, &mut ExecCtx) -> T) -> T {
    if !fast || cfg!(not(target_pointer_width = "32")) {
        frame.put_view(0);
        return f(frame, ctx);
    }
    let exec = std::ptr::from_mut(ctx).cast::<ExecCtxOpaque>();
    // SAFETY: `exec` is the live, exclusive context; the view lives as
    // long as the context and is used only during this call.
    let view = unsafe { runtime::ffi::h2abi_v1_fast_acquire(exec) };
    frame.put_view(view as usize as u32);
    let out = f(frame, ctx);
    let exec = std::ptr::from_mut(ctx).cast::<ExecCtxOpaque>();
    // SAFETY: as above; the handler has returned.
    unsafe { runtime::ffi::h2abi_v1_fast_release(exec) };
    out
}

/// Spare frames for handler calls, taken and given back around each call
/// with one atomic swap each (the runner makes one call per transfer).
/// Handlers nest only through Rust (a call in place under a Rust handler),
/// and a nested call takes a fresh frame; one spare is kept.
#[derive(Default)]
pub struct FramePool(std::sync::atomic::AtomicPtr<Frame>);

impl FramePool {
    pub fn take(&self) -> Box<Frame> {
        let p = self.0.swap(std::ptr::null_mut(), std::sync::atomic::Ordering::Acquire);
        if p.is_null() {
            Box::default()
        } else {
            // SAFETY: `give` stored it from Box::into_raw, and the swap
            // took it out, so this is its only owner.
            unsafe { Box::from_raw(p) }
        }
    }

    pub fn give(&self, frame: Box<Frame>) {
        use std::sync::atomic::Ordering;
        let p = Box::into_raw(frame);
        if self.0.compare_exchange(std::ptr::null_mut(), p, Ordering::Release, Ordering::Relaxed).is_err() {
            // SAFETY: `p` came from Box::into_raw just above and was not
            // stored.
            drop(unsafe { Box::from_raw(p) });
        }
    }
}

impl Drop for FramePool {
    fn drop(&mut self) {
        drop(self.take());
    }
}

/// The strings [`h2w_unsupported_v1`] reads: the registered module's.
static STRINGS: RwLock<Vec<(CString, CString)>> = RwLock::new(Vec::new());

fn c_string(s: &str) -> CString {
    CString::new(s.replace('\0', " ")).unwrap_or_default()
}

/// `h2w_unsupported_v1(ctx, pc, id) -> event id`: the runtime's
/// `h2shim_v1_unsupported` with the mnemonic and detail the registered
/// module's string `id` and `id + 1` name.
///
/// # Safety
/// `exec` is the current exclusive handle, as for every helper.
pub unsafe extern "C" fn h2w_unsupported_v1(exec: *mut ExecCtxOpaque, pc: u32, id: u32) -> u32 {
    let strings = STRINGS.read().unwrap_or_else(|e| e.into_inner());
    let fallback;
    let (m, d) = match strings.get(id as usize) {
        Some((m, d)) => (m, d),
        None => {
            fallback = (c_string("unsupported"), c_string(&format!("string id {id} outside h2w.strings")));
            (&fallback.0, &fallback.1)
        }
    };
    // SAFETY: the caller's handle; both strings are NUL-terminated and live
    // for the call.
    unsafe { runtime::generated::h2shim_v1_unsupported(exec, pc, m.as_ptr(), d.as_ptr()) }
}

/// `h2w_thunk_v1(cpu, ctx, target) -> kind`: the runtime's host-call thunk
/// (`runtime::direct::host_call_thunk`) with a handler's signature. `cpu`
/// is the calling handler's frame, whose `CpuAbi` comes first; the thunk
/// runs the transfer the caller's enter test recorded as the runner would
/// after a quiet safe point (a Rust handler, a kernel export, or a
/// generated handler through [`Handlers`] on a frame of its own), and the
/// transfer it ends with goes at the frame's `TRANSFER`, as a handler
/// leaves it.
///
/// # Safety
/// Called by the lifted module only, from a direct call's site: `cpu` is
/// the live frame of the handler making it and `exec` the live, exclusive
/// context it was given.
pub unsafe extern "C" fn h2w_thunk_v1(cpu: *mut u8, exec: *mut ExecCtxOpaque, target: u32) -> u32 {
    // SAFETY: the caller's contract; the frame starts with a CpuAbi (the
    // asserts above) and holds the transfer at TRANSFER.
    unsafe {
        let t = runtime::direct::host_call_thunk(cpu.cast::<CpuAbi>(), exec, target);
        std::ptr::write_unaligned(cpu.add(abi::frame::TRANSFER as usize).cast::<TransferAbi>(), t);
        t.kind
    }
}

/// The helpers the module imports, in `wasmgen_abi::IMPORTS` order: each
/// name and the address (on wasm32, this module's function table index) of
/// what serves it.
pub fn import_table() -> [(&'static str, usize); abi::IMPORTS.len()] {
    use runtime::ffi;
    use x87::abi::ffi as x;
    [
        ("h2abi_v1_read", ffi::h2abi_v1_read as *const () as usize),
        ("h2abi_v1_write", ffi::h2abi_v1_write as *const () as usize),
        ("h2shim_v1_event", runtime::generated::h2shim_v1_event as *const () as usize),
        (abi::UNSUPPORTED, h2w_unsupported_v1 as *const () as usize),
        ("h2shim_v1_rdtsc", runtime::generated::h2shim_v1_rdtsc as *const () as usize),
        ("h2abi_v1_atomic_rmw", ffi::h2abi_v1_atomic_rmw as *const () as usize),
        ("h2abi_v1_xchg", ffi::h2abi_v1_xchg as *const () as usize),
        ("h2abi_v1_cmpxchg", ffi::h2abi_v1_cmpxchg as *const () as usize),
        ("h2x87_v1_ld_f32", x::h2x87_v1_ld_f32 as *const () as usize),
        ("h2x87_v1_ld_f64", x::h2x87_v1_ld_f64 as *const () as usize),
        ("h2x87_v1_ld_f80", x::h2x87_v1_ld_f80 as *const () as usize),
        ("h2x87_v1_ld_i16", x::h2x87_v1_ld_i16 as *const () as usize),
        ("h2x87_v1_ld_i32", x::h2x87_v1_ld_i32 as *const () as usize),
        ("h2x87_v1_ld_i64", x::h2x87_v1_ld_i64 as *const () as usize),
        ("h2x87_v1_ld_bcd", x::h2x87_v1_ld_bcd as *const () as usize),
        ("h2x87_v1_ld_const", x::h2x87_v1_ld_const as *const () as usize),
        ("h2x87_v1_ld_st", x::h2x87_v1_ld_st as *const () as usize),
        ("h2x87_v1_st_f32", x::h2x87_v1_st_f32 as *const () as usize),
        ("h2x87_v1_st_f64", x::h2x87_v1_st_f64 as *const () as usize),
        ("h2x87_v1_st_f80", x::h2x87_v1_st_f80 as *const () as usize),
        ("h2x87_v1_st_i16", x::h2x87_v1_st_i16 as *const () as usize),
        ("h2x87_v1_st_i32", x::h2x87_v1_st_i32 as *const () as usize),
        ("h2x87_v1_st_i64", x::h2x87_v1_st_i64 as *const () as usize),
        ("h2x87_v1_st_bcd", x::h2x87_v1_st_bcd as *const () as usize),
        ("h2x87_v1_st_i32_trunc", x::h2x87_v1_st_i32_trunc as *const () as usize),
        ("h2x87_v1_store_commit", x::h2x87_v1_store_commit as *const () as usize),
        ("h2x87_v1_st_st", x::h2x87_v1_st_st as *const () as usize),
        ("h2x87_v1_ftol2", x::h2x87_v1_ftol2 as *const () as usize),
        ("h2x87_v1_arith", x::h2x87_v1_arith as *const () as usize),
        ("h2x87_v1_unary", x::h2x87_v1_unary as *const () as usize),
        ("h2x87_v1_cmp", x::h2x87_v1_cmp as *const () as usize),
        ("h2x87_v1_xam", x::h2x87_v1_xam as *const () as usize),
        ("h2x87_v1_xch", x::h2x87_v1_xch as *const () as usize),
        ("h2x87_v1_free", x::h2x87_v1_free as *const () as usize),
        ("h2x87_v1_adj_top", x::h2x87_v1_adj_top as *const () as usize),
        ("h2x87_v1_cmov", x::h2x87_v1_cmov as *const () as usize),
        ("h2x87_v1_ldcw", x::h2x87_v1_ldcw as *const () as usize),
        ("h2x87_v1_wait", x::h2x87_v1_wait as *const () as usize),
        ("h2x87_v1_clex", x::h2x87_v1_clex as *const () as usize),
        ("h2x87_v1_init", x::h2x87_v1_init as *const () as usize),
        ("h2x87_v1_save_image", x::h2x87_v1_save_image as *const () as usize),
        ("h2x87_v1_save_commit", x::h2x87_v1_save_commit as *const () as usize),
        ("h2x87_v1_load_env", x::h2x87_v1_load_env as *const () as usize),
        (abi::SSE, ir::interp::sse_helper as *const () as usize),
        (abi::THUNK, h2w_thunk_v1 as *const () as usize),
    ]
}

/// Register `lifted`'s rows with `rt`'s dispatch: every entry row (function
/// or interior) as a generated original at its address that runs handler
/// `index` with selector = address, then every resume row against its
/// owner's function entry, with its `start`. Checked first, so a malformed
/// registry changes nothing. Makes `lifted`'s strings the ones
/// [`h2w_unsupported_v1`] reads.
pub fn register(rt: &Runtime, lifted: &Lifted, handlers: Arc<dyn Handlers>) -> Result<(), String> {
    let r = &lifted.registry;
    let known = abi::FEATURE_IMPRECISE_FAULTS;
    if r.features & !known != 0 {
        return Err(format!(
            "lifted module: features {:#x} are unknown to the web runtime",
            r.features & !known
        ));
    }
    let owners = r.owners.len() as u32;
    let mut functions = std::collections::HashSet::new();
    for &(addr, kind, index) in &r.entries {
        if addr == 0 || index >= owners || kind > abi::ENTRY_INTERIOR {
            return Err(format!("lifted module: entry {addr:#010x} (kind {kind}, handler {index}) is malformed"));
        }
        if kind == abi::ENTRY_FUNCTION {
            functions.insert(addr);
        }
    }
    for &(pc, index, _) in &r.resumes {
        let owner = r.owners.get(index as usize).copied();
        if pc == 0 || !owner.is_some_and(|o| functions.contains(&o)) {
            return Err(format!("lifted module: resume {pc:#010x} (handler {index}) has no function entry"));
        }
    }
    rt.edit_dispatch(|d| -> Result<(), String> {
        for &(addr, _, index) in &r.entries {
            let h = Arc::clone(&handlers);
            d.register_generated_rust(addr, move |cpu: &mut CpuAbi, ctx: &mut ExecCtx, start: u32| {
                Ok(h.call(index, cpu, ctx, start))
            })
            .map_err(|e| format!("lifted module: entry {addr:#010x}: {e}"))?;
        }
        for &(pc, index, start) in &r.resumes {
            d.register_resume(pc, r.owners[index as usize], start)
                .map_err(|e| format!("lifted module: resume {pc:#010x}: {e}"))?;
        }
        // Row r is entry index r + 1, as the module's direct calls name it.
        let rows: Vec<(u32, bool)> = r.entries.iter().map(|&(a, kind, _)| (a, kind == abi::ENTRY_FUNCTION)).collect();
        d.set_entry_rows(&rows).map_err(|e| format!("lifted module: entry table: {e}"))
    })?;
    let strings = (0..lifted.strings.len())
        .map(|i| {
            let (m, d) = lifted.unsupported(i as u32);
            (c_string(m), c_string(d))
        })
        .collect();
    *STRINGS.write().unwrap_or_else(|e| e.into_inner()) = strings;
    Ok(())
}

/// The handlers on wasm32: the page grew this module's function table and
/// put the lifted module's `h2w_table` at `[base, base + count)`, so
/// handler `i` is the function pointer `base + i`, of the contract's type
/// `(cpu, ctx, start) -> kind`. One frame per handler in flight
/// ([`FramePool`]); a handler's direct callees share its frame.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub struct TableHandlers {
    base: u32,
    count: u32,
    /// Give handlers the context's fast-memory view (the page's
    /// `fastmem` option, [`crate::options::Options::fast_memory`]).
    fast_memory: bool,
    frames: FramePool,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type WasmHandler = unsafe extern "C" fn(*mut u8, *mut ExecCtxOpaque, u32) -> u32;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl TableHandlers {
    /// # Safety
    /// This module's function table holds the lifted module's handlers,
    /// in order, at `[base, base + count)` for as long as the runtime runs.
    pub unsafe fn new(base: u32, count: u32, fast_memory: bool) -> Self {
        Self { base, count, fast_memory, frames: FramePool::default() }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Handlers for TableHandlers {
    fn call(&self, index: u32, cpu: &mut CpuAbi, ctx: &mut ExecCtx, start: u32) -> TransferAbi {
        assert!(index < self.count, "handler {index} outside the lifted table ({})", self.count);
        let mut frame = self.frames.take();
        frame.put_cpu(cpu);
        // SAFETY: `new`'s contract: table index base + index is a handler
        // of the contract's type, and on wasm32 a function pointer is its
        // table index.
        let f = unsafe { std::mem::transmute::<usize, WasmHandler>((self.base + index) as usize) };
        with_view(self.fast_memory, &mut frame, ctx, |frame, ctx| {
            let exec = std::ptr::from_mut(ctx).cast::<ExecCtxOpaque>();
            // SAFETY: the frame is 16-aligned and ours for the call; `exec`
            // is the live, exclusive context, whose first word is its
            // preempt word's address; the view in the frame is that
            // context's, valid for the call.
            unsafe { f(frame.0.as_mut_ptr(), exec, start) };
        });
        *cpu = frame.cpu();
        let t = frame.transfer();
        self.frames.give(frame);
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_import_table_is_the_contracts_order() {
        let t = import_table();
        for (i, ((name, f), imp)) in t.iter().zip(&abi::IMPORTS).enumerate() {
            assert_eq!(*name, imp.name, "import {i}");
            assert_ne!(*f, 0, "{name}");
        }
    }

    /// The thunk's adapter leaves the runtime thunk's transfer in the frame
    /// and answers its kind: here a fault, since no direct call recorded
    /// the transfer (the runtime refuses a thunk entered any other way).
    #[test]
    fn the_thunk_adapter_leaves_its_transfer_in_the_frame() {
        let rt = runtime();
        let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
        let mut f = Frame::default();
        f.put_cpu(&CpuAbi::xbox_thread());
        let exec = std::ptr::from_mut(&mut ctx).cast::<ExecCtxOpaque>();
        // SAFETY: the frame is ours and starts with a CpuAbi; `exec` is the
        // live, exclusive context.
        let kind = unsafe { h2w_thunk_v1(f.0.as_mut_ptr(), exec, 0x1000) };
        let t = f.transfer();
        assert_eq!((kind, t.kind), (runtime::abi::FAULT, runtime::abi::FAULT));
        assert!(t.valid_abi(), "{t:?}");
        assert_ne!(t.event_id, 0);
    }

    #[test]
    fn the_cpu_and_transfer_layouts_are_the_contracts() {
        use std::mem::offset_of;
        assert_eq!(abi::H2ABI_VERSION, runtime::cpu::ABI_VERSION);
        assert_eq!(offset_of!(CpuAbi, eax) as u32, abi::cpu::GPR);
        assert_eq!(offset_of!(CpuAbi, eip) as u32, abi::cpu::EIP);
        assert_eq!(offset_of!(CpuAbi, fs_base) as u32, abi::cpu::FS_BASE);
        assert_eq!(offset_of!(CpuAbi, eflags) as u32, abi::cpu::EFLAGS);
        assert_eq!(offset_of!(CpuAbi, eflags_defined) as u32, abi::cpu::EFLAGS_DEFINED);
        assert_eq!(offset_of!(CpuAbi, x87) as u32, abi::cpu::X87);
        assert_eq!(offset_of!(CpuAbi, xmm) as u32, abi::cpu::XMM);
        assert_eq!(offset_of!(CpuAbi, mxcsr) as u32, abi::cpu::MXCSR);
        assert_eq!(offset_of!(TransferAbi, kind) as u32, abi::transfer::KIND);
        assert_eq!(offset_of!(TransferAbi, route) as u32, abi::transfer::ROUTE);
        assert_eq!(offset_of!(TransferAbi, target_pc) as u32, abi::transfer::TARGET_PC);
        assert_eq!(offset_of!(TransferAbi, resume_pc) as u32, abi::transfer::RESUME_PC);
        assert_eq!(offset_of!(TransferAbi, event_id) as u32, abi::transfer::EVENT_ID);
        use runtime::abi as r;
        assert_eq!(
            [r::CALL, r::JUMP, r::RETURN, r::FAULT, r::STOP, r::ENTRY, r::RESUME, r::RETURN_TARGET],
            [
                abi::transfer::CALL,
                abi::transfer::JUMP,
                abi::transfer::RETURN,
                abi::transfer::FAULT,
                abi::transfer::STOP,
                abi::transfer::ENTRY,
                abi::transfer::RESUME,
                abi::transfer::RETURN_TARGET
            ]
        );
        assert_eq!(abi::FEATURE_IMPRECISE_FAULTS, runtime::generated::FEATURE_IMPRECISE_FAULTS);
        assert_eq!(abi::IRQ_QUEUED, runtime::preempt::IRQ_QUEUED);
        assert_eq!(abi::direct::MAX_DEPTH, runtime::direct::MAX_DEPTH);
        assert_eq!(abi::ENTRY_FUNCTION, runtime::generated::ENTRY_FUNCTION);
        assert_eq!(abi::ENTRY_INTERIOR, runtime::generated::ENTRY_INTERIOR);
    }

    #[test]
    fn a_frame_round_trips_the_cpu_and_reads_the_transfer() {
        let mut f = Frame::default();
        let cpu = CpuAbi { eax: 7, eip: 0x1234, ..CpuAbi::xbox_thread() };
        f.put_cpu(&cpu);
        assert_eq!(f.cpu(), cpu);
        let t = TransferAbi::ret(0x5678);
        // SAFETY: TransferAbi is plain old data, 28 bytes.
        let bytes = unsafe { std::slice::from_raw_parts(std::ptr::from_ref(&t).cast::<u8>(), size_of::<TransferAbi>()) };
        let at = abi::frame::TRANSFER as usize;
        f.0[at..at + bytes.len()].copy_from_slice(bytes);
        assert_eq!(f.transfer(), t);
    }

    /// The view sits between the transfer and the scratch; a host (64-bit
    /// pointers, no handler reads it) always passes 0, and the handler
    /// still runs.
    #[test]
    fn a_frame_carries_its_view_and_a_host_passes_none() {
        let mut f = Frame::default();
        f.put_view(0x1234_5678);
        assert_eq!(f.view(), 0x1234_5678);
        assert_eq!(f.transfer(), Frame::default().transfer());
        let rt = runtime();
        let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
        let ran = with_view(true, &mut f, &mut ctx, |frame, _| frame.view());
        assert_eq!(ran, if cfg!(target_pointer_width = "32") { ran } else { 0 });
        f.put_view(7);
        assert_eq!(with_view(false, &mut f, &mut ctx, |frame, _| frame.view()), 0);
    }

    #[test]
    fn the_frame_pool_keeps_one_spare_and_hands_a_nested_call_a_new_one() {
        let pool = FramePool::default();
        let mut outer = pool.take();
        outer.0[0] = 7;
        let p = std::ptr::from_ref::<Frame>(&outer);
        pool.give(outer);
        let outer = pool.take();
        assert_eq!(std::ptr::from_ref::<Frame>(&outer), p, "the spare comes back");
        let inner = pool.take();
        assert_ne!(std::ptr::from_ref::<Frame>(&inner), p, "nested: a frame of its own");
        pool.give(inner);
        pool.give(outer);
        let again = pool.take();
        assert_ne!(std::ptr::from_ref::<Frame>(&again), p, "one spare kept");
    }

    #[test]
    fn the_version_and_sections_are_checked() {
        let reg = abi::Registry {
            features: 0,
            owners: vec![0x1000],
            entries: vec![(0x1000, abi::ENTRY_FUNCTION, 0)],
            resumes: vec![(0x1008, 0, 0x1008)],
        };
        let strings = abi::encode_strings(&["fsin".into(), "detail".into()]);
        let l = Lifted::parse(abi::VERSION, &reg.encode(), &strings).unwrap();
        assert_eq!(l.registry, reg);
        assert_eq!(l.unsupported(0), ("fsin", "detail"));
        assert_eq!(l.unsupported(9).0, "unsupported");
        assert!(Lifted::parse(abi::VERSION + 1, &reg.encode(), &strings).is_err());
        assert!(Lifted::parse(abi::VERSION, b"nope", &strings).is_err());
    }

    struct Echo;
    impl Handlers for Echo {
        fn call(&self, index: u32, cpu: &mut CpuAbi, _ctx: &mut ExecCtx, start: u32) -> TransferAbi {
            cpu.eax = index;
            cpu.ecx = start;
            TransferAbi::ret(runtime::exec::HARNESS_EXIT)
        }
    }

    fn runtime() -> Arc<Runtime> {
        let mut memory = runtime::Guest::new();
        memory.map_zeroed(0x10000, 0x10000, runtime::guest::Permissions::RW).unwrap();
        Runtime::new(memory, runtime::Dispatch::default())
    }

    #[test]
    fn rows_register_as_originals_and_malformed_ones_are_refused() {
        let reg = abi::Registry {
            features: 0,
            owners: vec![0x1000, 0x2000],
            entries: vec![(0x1000, abi::ENTRY_FUNCTION, 0), (0x1010, abi::ENTRY_INTERIOR, 0), (0x2000, abi::ENTRY_FUNCTION, 1)],
            resumes: vec![(0x2008, 1, 0x2008)],
        };
        let rt = runtime();
        let lifted = Lifted { registry: reg.clone(), strings: vec![] };
        register(&rt, &lifted, Arc::new(Echo)).unwrap();
        rt.edit_dispatch(|d| {
            for a in [0x1000, 0x1010, 0x2000] {
                assert!(d.has_generated(a), "{a:#x}");
            }
            assert!(d.has_resume(0x2008));
            // The entry rows made the entry table.
            assert_eq!(d.set_entry_rows(&[]), Err(runtime::dispatch::RegistrationError::SecondEntryTable));
        });
        let original = rt.resolve_original(0x1010).expect("an original at the interior entry");
        let mut ctx = ExecCtx::new(Arc::clone(&rt), 1);
        let mut cpu = CpuAbi::xbox_thread();
        let t = original.invoke(&mut cpu, &mut ctx, 0x1010);
        assert_eq!(t, TransferAbi::ret(runtime::exec::HARNESS_EXIT));
        assert_eq!((cpu.eax, cpu.ecx), (0, 0x1010));

        for bad in [
            abi::Registry { features: 1, ..reg.clone() },
            abi::Registry { entries: vec![(0x1000, abi::ENTRY_FUNCTION, 5)], ..reg.clone() },
            abi::Registry { resumes: vec![(0x2008, 7, 0x2008)], ..reg.clone() },
            abi::Registry {
                entries: vec![(0x1000, abi::ENTRY_FUNCTION, 0), (0x2000, abi::ENTRY_INTERIOR, 1)],
                ..reg.clone()
            },
        ] {
            let rt = runtime();
            let lifted = Lifted { registry: bad.clone(), strings: vec![] };
            assert!(register(&rt, &lifted, Arc::new(Echo)).is_err(), "{bad:?}");
            rt.edit_dispatch(|d| assert!(!d.has_generated(0x1000)));
        }
    }
}
