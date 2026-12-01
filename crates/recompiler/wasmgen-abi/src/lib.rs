//! The contract between a module `wasmgen` makes and the runtime that runs
//! it in the browser (docs/recompiler/wasmgen/wasm-tier.md, "Interfaces"). Both sides
//! depend on this crate; nothing here depends on the lifter.
//!
//! A generated module:
//!
//! - imports one 32-bit linear memory, [`IMPORT_MODULE`].[`MEMORY`], which
//!   the runtime module owns and exports. Every pointer below is an
//!   offset into it.
//! - imports [`IMPORTS`] from [`IMPORT_MODULE`], in that order, as function
//!   imports `0..IMPORTS.len()`. The signatures are the `h2abi.h`,
//!   `h2gen.h` and `h2x87.h` prototypes in the wasm32 C ABI (a pointer,
//!   `uint32_t`, `int32_t`, `uint16_t` and `int16_t` are `i32`, a 64-bit
//!   integer is `i64`), so a runtime built for `wasm32-unknown-unknown` can
//!   export its `extern "C"` functions as they are. Two differ from the C
//!   prototypes: [`UNSUPPORTED`] takes a string id instead of two C
//!   strings, [`SSE`] is the SSE helper the Cranelift tier installs, and
//!   [`THUNK`] is the host-call thunk with a handler's signature.
//! - exports a funcref table [`EXPORT_TABLE`] of handlers, one per owner in
//!   entry order, [`EXPORT_CALL`] to call one, [`EXPORT_VERSION`], and the
//!   custom sections [`SECTION_REGISTRY`] and [`SECTION_STRINGS`].
//!
//! A handler is `(cpu: i32, ctx: i32, start: i32) -> i32`. `cpu` is a
//! [`frame`]: `CpuAbi`, then the `TransferAbi` the handler leaves, the
//! fast-memory view, then its helper scratch. The result is the
//! transfer's kind; the whole transfer is at `cpu + frame::TRANSFER`.
//!
//! Guest memory: a handler built with fast memory reads the view the
//! runtime put at `cpu + frame::VIEW` ([`fastmem`]) and makes an access
//! that the view's page table allows in place, in the shared memory, by
//! the access recipe every tier shares (`lowering::fastmem`); everything
//! else, and every access while the view is 0, goes through
//! `h2abi_v1_read`/`h2abi_v1_write`.
//!
//! A handler may invoke another handler of its module itself, on the same
//! frame and context, where the runner would have done exactly that: a
//! direct call (the context's [`direct`] block; RUNTIME-CONTRACT.md §4,
//! "Direct calls", as the C tier does it).
//!
//! Bump [`VERSION`] on any change to a name, a signature, an offset or a
//! section format.

/// The contract's version, which [`EXPORT_VERSION`] answers.
pub const VERSION: u32 = 4;
/// The `h2abi.h` version the `CpuAbi` and `TransferAbi` fields follow
/// (`H2_ABI_VERSION`), written into every `TransferAbi`.
pub const H2ABI_VERSION: u32 = 2;

/// The import module of the memory and every function.
pub const IMPORT_MODULE: &str = "h2";
/// The imported memory: 32-bit, at least [`MEMORY_MIN_PAGES`], unshared
/// unless the module was built with a shared memory (then its maximum is
/// the build's).
pub const MEMORY: &str = "memory";
/// The smallest memory the module declares it needs.
pub const MEMORY_MIN_PAGES: u64 = 1;

/// A value type of an import's signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    I32,
    I64,
}

use Ty::{I32, I64};
/// A pointer into the memory: an `i32`, named apart from plain `i32`s.
const P: Ty = I32;

/// One imported function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Import {
    pub name: &'static str,
    pub params: &'static [Ty],
    pub result: Option<Ty>,
}

const fn f(name: &'static str, params: &'static [Ty], result: Option<Ty>) -> Import {
    Import { name, params, result }
}

const fn x87(name: &'static str, params: &'static [Ty]) -> Import {
    Import { name, params, result: Some(I32) }
}

/// `h2w_unsupported_v1(ctx, pc, string id) -> event id`: the stop an
/// unsupported instruction makes. The id indexes [`SECTION_STRINGS`]: the
/// mnemonic is string `id`, the detail string `id + 1`.
pub const UNSUPPORTED: &str = "h2w_unsupported_v1";
/// `h2w_sse_v1(mxcsr *, op, args *, out *) -> status`:
/// `ir::interp::sse_helper`, the interpreter's SSE operations, as the
/// Cranelift tier calls it. `args` holds 16 bytes per operand, `out` 16
/// bytes; the status is 0 or `H2SHIM_SIMD_EXCEPTION`.
pub const SSE: &str = "h2w_sse_v1";
/// `h2w_thunk_v1(cpu, ctx, target) -> kind`: the host-call thunk
/// (`runtime::direct`, `h2rt_thunk`) with a handler's signature, on the
/// caller's frame. A direct call invokes it for an entry the entry table
/// holds as the thunk (an override) and for a target with no function
/// entry of the module (a kernel import, an interior entry), after the
/// enter test recorded its frame: it does what the runner would do for the
/// transfer after a safe point that found nothing to do, and leaves the
/// transfer of the handler it ran at `cpu + frame::TRANSFER`
/// (docs/recompiler/wasmgen/wasm-tier.md, "Host calls in place").
pub const THUNK: &str = "h2w_thunk_v1";

/// Every function import, in import-index order. The runtime must provide
/// all of them; a helper it does not implement answers
/// [`X87_UNMODELLED`] (x87) or [`SHIM_UNMODELLED`] (the others).
pub const IMPORTS: [Import; 45] = [
    // h2abi.h: guest memory through the runtime. (ctx, pc, addr, width,
    // alignment, buf) -> 0 or an event id.
    f("h2abi_v1_read", &[P, I32, I32, I32, I32, P], Some(I32)),
    f("h2abi_v1_write", &[P, I32, I32, I32, I32, P], Some(I32)),
    // h2gen.h shims.
    f("h2shim_v1_event", &[P, I32, I32, I32, I32], Some(I32)),
    f(UNSUPPORTED, &[P, I32, I32], Some(I32)),
    f("h2shim_v1_rdtsc", &[P, I32], Some(I64)),
    // h2abi.h atomics: (cpu, ctx, pc, addr, width, ...) -> 0 or an event id.
    f("h2abi_v1_atomic_rmw", &[P, P, I32, I32, I32, I32, I32, P], Some(I32)),
    f("h2abi_v1_xchg", &[P, P, I32, I32, I32, I32, P], Some(I32)),
    f("h2abi_v1_cmpxchg", &[P, P, I32, I32, I32, I32, P], Some(I32)),
    // h2x87.h, declaration order; the first parameter is the X87Abi, at
    // cpu + cpu::X87.
    x87("h2x87_v1_ld_f32", &[P, I32]),
    x87("h2x87_v1_ld_f64", &[P, I64]),
    x87("h2x87_v1_ld_f80", &[P, P]),
    x87("h2x87_v1_ld_i16", &[P, I32]),
    x87("h2x87_v1_ld_i32", &[P, I32]),
    x87("h2x87_v1_ld_i64", &[P, I64]),
    x87("h2x87_v1_ld_bcd", &[P, P]),
    x87("h2x87_v1_ld_const", &[P, I32]),
    x87("h2x87_v1_ld_st", &[P, I32]),
    x87("h2x87_v1_st_f32", &[P, I32, P, P]),
    x87("h2x87_v1_st_f64", &[P, I32, P, P]),
    x87("h2x87_v1_st_f80", &[P, I32, P, P]),
    x87("h2x87_v1_st_i16", &[P, I32, P, P]),
    x87("h2x87_v1_st_i32", &[P, I32, P, P]),
    x87("h2x87_v1_st_i64", &[P, I32, P, P]),
    x87("h2x87_v1_st_bcd", &[P, I32, P, P]),
    x87("h2x87_v1_st_i32_trunc", &[P, I32, P, P]),
    x87("h2x87_v1_store_commit", &[P, I32, I32]),
    x87("h2x87_v1_st_st", &[P, I32, I32]),
    x87("h2x87_v1_ftol2", &[P, P]),
    x87("h2x87_v1_arith", &[P, I32, I32, I32, I64]),
    x87("h2x87_v1_unary", &[P, I32]),
    x87("h2x87_v1_cmp", &[P, I32, I32, I64, I32, I32]),
    x87("h2x87_v1_xam", &[P]),
    x87("h2x87_v1_xch", &[P, I32]),
    x87("h2x87_v1_free", &[P, I32, I32]),
    x87("h2x87_v1_adj_top", &[P, I32]),
    x87("h2x87_v1_cmov", &[P, I32, I32]),
    x87("h2x87_v1_ldcw", &[P, I32]),
    x87("h2x87_v1_wait", &[P]),
    x87("h2x87_v1_clex", &[P]),
    x87("h2x87_v1_init", &[P]),
    x87("h2x87_v1_save_image", &[P, I32, P]),
    x87("h2x87_v1_save_commit", &[P, I32]),
    x87("h2x87_v1_load_env", &[P, I32, P]),
    // The SSE helper.
    f(SSE, &[P, I32, P, P], Some(I32)),
    // The host-call thunk: a handler's signature.
    f(THUNK, &[P, P, I32], Some(I32)),
];

/// The index of the first x87 helper in [`IMPORTS`].
pub const X87_FIRST: usize = 8;
/// How many x87 helpers there are.
pub const X87_COUNT: usize = 35;

/// The function import index of `name`.
pub fn import_index(name: &str) -> Option<u32> {
    IMPORTS.iter().position(|i| i.name == name).map(|i| i as u32)
}

/// `CpuAbi` (`h2abi.h` v2), at the frame's start: byte offsets.
pub mod cpu {
    pub const ABI_VERSION: u32 = 0;
    pub const STRUCT_SIZE: u32 = 4;
    /// EAX, ECX, EDX, EBX, ESP, EBP, ESI, EDI: 4 bytes each.
    pub const GPR: u32 = 8;
    pub const EIP: u32 = 40;
    pub const FS_BASE: u32 = 44;
    pub const EFLAGS: u32 = 48;
    pub const EFLAGS_DEFINED: u32 = 52;
    /// `X87Abi`, 100 bytes: ST0..ST7 (10 bytes each), then the fields below.
    pub const X87: u32 = 56;
    pub const X87_CONTROL: u32 = X87 + 80;
    pub const X87_STATUS: u32 = X87 + 82;
    pub const X87_TAG: u32 = X87 + 84;
    pub const X87_FOP: u32 = X87 + 86;
    pub const X87_FIP: u32 = X87 + 88;
    pub const X87_FDP: u32 = X87 + 92;
    pub const X87_FCS: u32 = X87 + 96;
    pub const X87_FDS: u32 = X87 + 98;
    /// XMM0..XMM7, 16 bytes each, 4-aligned.
    pub const XMM: u32 = 156;
    pub const MXCSR: u32 = 284;
    /// `sizeof(CpuAbi)`.
    pub const SIZE: u32 = 288;
}

/// `TransferAbi` (`h2abi.h` v2): byte offsets from its start.
pub mod transfer {
    pub const ABI_VERSION: u32 = 0;
    pub const STRUCT_SIZE: u32 = 4;
    pub const KIND: u32 = 8;
    pub const ROUTE: u32 = 12;
    pub const TARGET_PC: u32 = 16;
    pub const RESUME_PC: u32 = 20;
    pub const EVENT_ID: u32 = 24;
    /// `sizeof(TransferAbi)`.
    pub const SIZE: u32 = 28;

    // Kinds.
    pub const CALL: u32 = 1;
    pub const JUMP: u32 = 2;
    pub const RETURN: u32 = 3;
    pub const FAULT: u32 = 4;
    pub const STOP: u32 = 5;
    // Routes.
    pub const ENTRY: u32 = 0;
    pub const RESUME: u32 = 1;
    pub const RETURN_TARGET: u32 = 2;
}

/// The frame a handler's `cpu` points at: [`FRAME_ALIGN`]-aligned,
/// [`SIZE`](frame::SIZE) bytes, one per guest thread the runtime runs. The
/// handler reads and writes `CpuAbi`, writes the transfer, and uses the
/// scratch for helper arguments and results; the runtime owns the frame
/// between calls. Nothing in it may overlap guest memory or the context.
pub mod frame {
    /// `CpuAbi`.
    pub const CPU: u32 = 0;
    /// The `TransferAbi` the handler leaves.
    pub const TRANSFER: u32 = 288;
    /// An `i32`: the runtime's fast-memory view ([`crate::fastmem`]) for
    /// this call, or 0 for none (every access through the helpers). The
    /// runtime writes it before each call; the handler only reads it.
    pub const VIEW: u32 = 316;
    /// 128 bytes of scratch: helper buffers, valid only during a call.
    pub const SCRATCH: u32 = 320;
    pub const SCRATCH_SIZE: u32 = 128;
    pub const SIZE: u32 = SCRATCH + SCRATCH_SIZE;
}

/// The frame's alignment.
pub const FRAME_ALIGN: u32 = 16;

/// The fast-memory view at `cpu + frame::VIEW`: the runtime's
/// `FastAccess`, `MemoryShared` and page table as wasm32 lays them out,
/// byte offsets. They are [`lowering::fastmem::Layout::WASM32`], the one
/// description of the runtime's structures every tier reads
/// (docs/recompiler/lowering/lowering.md); the runtime asserts its own
/// layout equal to it (`runtime::ffi::fast_layout`).
///
/// When an access of `n` bytes at guest `addr` is made in place, and what
/// it then counts and marks, is the access recipe
/// ([`lowering::fastmem::access`]); the module's access functions, one per
/// width and direction, are those recipes translated. Anything else is the
/// helper's.
pub mod fastmem {
    use lowering::fastmem::Layout;
    const L: Layout = Layout::WASM32;

    /// `FastAccess.memory`: the `MemoryShared` (`i32`).
    pub const VIEW_MEMORY: u32 = L.view_memory;
    /// `FastAccess.accesses`: accesses made in place since the runtime
    /// last settled them (`i64`).
    pub const VIEW_ACCESSES: u32 = L.view_accesses;
    /// `FastAccess.budget`: the count at which the slice expires (`i64`;
    /// all ones: never).
    pub const VIEW_BUDGET: u32 = L.view_budget;
    /// `FastAccess.preempt`: the address of the preempt word (`i32`).
    pub const VIEW_PREEMPT: u32 = L.view_preempt;
    /// The preempt word's slice bit (`runtime::preempt::SLICE`).
    pub const SLICE: u32 = lowering::fastmem::SLICE;

    /// `MemoryData.pages`, from the `MemoryShared`: the page table, one
    /// [`PAGE_SIZE`] entry per 4 KiB virtual page; 0 while there is none
    /// (`i32`).
    pub const PAGES: u32 = L.pages;
    /// `MemoryData.ram`: guest physical address 0 (`i32`).
    pub const RAM: u32 = L.ram;
    /// `MemoryData.dirty`: one bit per 4 KiB physical page, 64 to an
    /// `i64` word.
    pub const DIRTY: u32 = L.dirty;
    /// `runtime::guest::RAM_SIZE` (`H2_RAM_SIZE`).
    pub const RAM_SIZE: u32 = lowering::fastmem::RAM_SIZE;
    /// Words of [`DIRTY`].
    pub const DIRTY_WORDS: u32 = lowering::fastmem::DIRTY_WORDS;
    /// `MemoryData.dirty_lo` and `dirty_hi`: the words of [`DIRTY`] that
    /// may be non-zero, `lo..hi` (`i32`s).
    pub const DIRTY_LO: u32 = L.dirty_lo;
    pub const DIRTY_HI: u32 = L.dirty_hi;
    /// `MemoryData.watching`: bit 0 set while the write watch is on.
    pub const WATCHING: u32 = L.watching;

    /// `FastPage`: the physical address, then the permission bits.
    pub const PAGE_PHYSICAL: u32 = L.page_physical;
    pub const PAGE_PERMISSIONS: u32 = L.page_permissions;
    pub const PAGE_SIZE: u32 = L.page_size;
    pub const READ: u32 = lowering::fastmem::READ;
    pub const WRITE: u32 = lowering::fastmem::WRITE;
}

/// The execution context `ctx` points at: the runtime's, opaque to the
/// handler but for its first two words
/// (`lowering::direct::Layout::WASM32`).
pub mod ctx {
    use lowering::direct::Layout;
    /// An `i32` holding the address of the `u32` preempt word. A loop
    /// header polls the word; set bits other than [`IRQ_QUEUED`](super::IRQ_QUEUED)
    /// leave with `JUMP`/`RESUME` to the header (RUNTIME-CONTRACT.md, "Loop
    /// safe points").
    pub const PREEMPT: u32 = Layout::WASM32.ctx_preempt;
    /// An `i32` holding the address of the context's [`direct`](super::direct)
    /// block, or 0: then every call and jump leaves for the runner.
    pub const DIRECT: u32 = Layout::WASM32.ctx_direct;
}

/// The preempt word's sticky bit for a non-empty interrupt queue
/// (`runtime::preempt::IRQ_QUEUED`): not a reason to leave at a loop
/// header, but a reason not to make a direct call.
pub const IRQ_QUEUED: u32 = lowering::direct::IRQ_QUEUED;

/// The direct-call block (`H2Direct` in h2gen.h, the runtime's
/// `direct::DirectState`) as the wasm32 runtime lays it out: byte offsets
/// from the address at [`ctx::DIRECT`], which are
/// `lowering::direct::Layout::WASM32` (the runtime asserts its own equal
/// to it). The runtime owns it; a handler reads `live`, `thunk`,
/// `budget`, `depth` and `cap` and writes `budget`, `depth` and `frames`.
///
/// Which calls and tail jumps may go direct, and the tests a handler makes
/// on this block before the call and after the callee returns, are the
/// shared direct-call recipes (`lowering::direct`: `site`, `Callees`,
/// `enter`, `back`); the module's `direct_enter` and `direct_back`
/// functions are those recipes translated. Anything the tests refuse is
/// handed up: the handler returns the callee's kind, with `CpuAbi` and the
/// transfer as the callee left them, and the runner replays the live
/// frames.
pub mod direct {
    use lowering::direct::Layout;
    const L: Layout = Layout::WASM32;
    /// `uintptr_t *live`: the runtime's entry table, 0 until there is one.
    pub const LIVE: u32 = L.live;
    /// The host-call thunk's table index, which `live` holds for an
    /// overridden entry.
    pub const THUNK: u32 = L.thunk;
    /// `uint64_t budget`: transfers the runner has left.
    pub const BUDGET: u32 = L.budget;
    pub const DEPTH: u32 = L.depth;
    pub const CAP: u32 = L.cap;
    /// `frames[MAX_DEPTH]`, [`FRAME_SIZE`] bytes each: kind, target,
    /// resume, slot.
    pub const FRAMES: u32 = L.frames;
    pub const FRAME_SIZE: u32 = lowering::direct::FRAME_SIZE;
    pub const MAX_DEPTH: u32 = lowering::direct::MAX_DEPTH;
    /// The block's size on wasm32.
    pub const SIZE: u32 = L.size;
}

/// The `TransferAbi` and `CpuAbi` fields the shared direct-call recipes
/// read are this contract's.
const _: () = {
    use lowering::direct::abi as d;
    assert!(d::TRANSFER_KIND == transfer::KIND && d::TRANSFER_ROUTE == transfer::ROUTE);
    assert!(d::TRANSFER_TARGET_PC == transfer::TARGET_PC && d::TRANSFER_EVENT_ID == transfer::EVENT_ID);
    assert!(d::CPU_ESP == cpu::GPR + 4 * 4);
    assert!(d::CALL == transfer::CALL && d::JUMP == transfer::JUMP && d::RETURN == transfer::RETURN);
    assert!(d::RETURN_TARGET == transfer::RETURN_TARGET);
};

// h2gen.h / h2abi.h constants the handlers use.
pub const SHIM_HALT: u32 = 8;
pub const SHIM_BAD_ENTRY: u32 = 9;
pub const SHIM_UNKNOWN_TARGET: u32 = 10;
pub const SHIM_DESCENT_ERROR: u32 = 11;
pub const SHIM_UNMODELLED: u32 = 12;
pub const SHIM_FP_ERROR: u32 = 14;
/// `H2X87_UNMODELLED`: what a missing x87 helper answers.
pub const X87_UNMODELLED: u32 = 0x0200_0000;
/// `h2x87.h` statuses: the top byte of an x87 helper's result (0 is OK).
pub const X87_MF: u32 = 0x0100_0000;
pub const X87_SUPPRESS: u32 = 0x0300_0000;
pub const X87_STATUS_MASK: u32 = 0xff00_0000;

// Exports.
/// `() -> i32`: [`VERSION`].
pub const EXPORT_VERSION: &str = "h2w_abi_version";
/// The handlers, a funcref table: owner `i` (in entry order) at index `i`.
pub const EXPORT_TABLE: &str = "h2w_table";
/// `(index, cpu, ctx, start) -> i32`: `call_indirect` of handler `index`.
/// An index outside the table traps.
pub const EXPORT_CALL: &str = "h2w_call";

/// The registry: what [`Registry::encode`] writes.
pub const SECTION_REGISTRY: &str = "h2w.registry";
/// The strings [`UNSUPPORTED`] names: what [`encode_strings`] writes.
pub const SECTION_STRINGS: &str = "h2w.strings";

/// How an entry registers (`H2GenEntry.kind`).
pub const ENTRY_FUNCTION: u32 = 0;
pub const ENTRY_INTERIOR: u32 = 1;

/// `H2GEN_FEATURE_IMPRECISE_FAULTS`: memory faults leave EFLAGS as they
/// happen to be (docs/runtime/block-clock-imprecise-faults.md).
pub const FEATURE_IMPRECISE_FAULTS: u32 = 128;

/// The module's registry, the `h2gen_module` tables in table indices: an
/// entry address runs handler `index` with selector = address; a resume pc
/// runs handler `index` with selector `start`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    /// `H2GEN_FEATURE_*` bits.
    pub features: u32,
    /// Each handler's owner entry, by table index.
    pub owners: Vec<u32>,
    /// `(address, ENTRY_*, table index)`, sorted by address.
    pub entries: Vec<(u32, u32, u32)>,
    /// `(pc, table index, start)`, sorted by pc.
    pub resumes: Vec<(u32, u32, u32)>,
}

/// The registry section's magic, then [`VERSION`].
const REGISTRY_MAGIC: &[u8; 4] = b"h2wr";

impl Registry {
    /// Little-endian `u32`s: magic, version, features, then three counted
    /// arrays: owners (1 word each), entries (3 words), resumes (3 words).
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + 4 * (self.owners.len() + 3 * (self.entries.len() + self.resumes.len())));
        out.extend_from_slice(REGISTRY_MAGIC);
        let mut w = |v: u32| out.extend_from_slice(&v.to_le_bytes());
        w(VERSION);
        w(self.features);
        w(self.owners.len() as u32);
        self.owners.iter().for_each(|&o| w(o));
        for rows in [&self.entries, &self.resumes] {
            w(rows.len() as u32);
            for &(a, b, c) in rows {
                w(a);
                w(b);
                w(c);
            }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Registry, String> {
        if bytes.get(..4) != Some(REGISTRY_MAGIC) {
            return Err("registry: bad magic".into());
        }
        let mut words = bytes[4..].chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        let mut next = || words.next().ok_or_else(|| "registry: truncated".to_string());
        let v = next()?;
        if v != VERSION {
            return Err(format!("registry: version {v}, contract {VERSION}"));
        }
        let features = next()?;
        let n = next()? as usize;
        let owners = (0..n).map(|_| next()).collect::<Result<Vec<_>, _>>()?;
        let mut rows = || -> Result<Vec<(u32, u32, u32)>, String> {
            let n = next()? as usize;
            (0..n).map(|_| Ok((next()?, next()?, next()?))).collect()
        };
        let entries = rows()?;
        let resumes = rows()?;
        Ok(Registry { features, owners, entries, resumes })
    }
}

/// The strings section: a `u32` count, then each string as a `u32` byte
/// length and its UTF-8 bytes.
pub fn encode_strings(strings: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(strings.len() as u32).to_le_bytes());
    for s in strings {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    out
}

pub fn decode_strings(bytes: &[u8]) -> Result<Vec<String>, String> {
    let word = |at: usize| -> Result<u32, String> {
        let b = bytes.get(at..at + 4).ok_or("strings: truncated")?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let n = word(0)? as usize;
    let mut at = 4;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let len = word(at)? as usize;
        at += 4;
        let s = bytes.get(at..at + len).ok_or("strings: truncated")?;
        out.push(String::from_utf8_lossy(s).into_owned());
        at += len;
    }
    Ok(out)
}

/// The payload of the first custom section `name` in the module `bytes`:
/// what `WebAssembly.Module.customSections` gives a page, for a host that
/// has only the bytes. `None` when there is none or the module is malformed.
pub fn custom_section<'a>(bytes: &'a [u8], name: &str) -> Option<&'a [u8]> {
    if bytes.get(..4)? != b"\0asm" {
        return None;
    }
    let mut at = 8;
    while at < bytes.len() {
        let id = bytes[at];
        at += 1;
        let (size, n) = leb_u32(bytes.get(at..)?)?;
        at += n;
        let end = at.checked_add(size as usize)?;
        let body = bytes.get(at..end)?;
        if id == 0 {
            let (len, n) = leb_u32(body)?;
            let after = n.checked_add(len as usize)?;
            if body.get(n..after)? == name.as_bytes() {
                return body.get(after..);
            }
        }
        at = end;
    }
    None
}

/// An unsigned LEB128 `u32` and how many bytes it took.
fn leb_u32(b: &[u8]) -> Option<(u32, usize)> {
    let mut v = 0u32;
    for (i, &byte) in b.iter().enumerate().take(5) {
        v |= u32::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_custom_section_is_found_by_name() {
        let mut m = b"\0asm\x01\0\0\0".to_vec();
        // A type section (id 1) with no types, then two custom sections.
        m.extend_from_slice(&[1, 1, 0]);
        for (name, data) in [("other", &b"xy"[..]), (SECTION_REGISTRY, &b"h2wr"[..])] {
            m.push(0);
            m.push((1 + name.len() + data.len()) as u8);
            m.push(name.len() as u8);
            m.extend_from_slice(name.as_bytes());
            m.extend_from_slice(data);
        }
        assert_eq!(custom_section(&m, SECTION_REGISTRY), Some(&b"h2wr"[..]));
        assert_eq!(custom_section(&m, "other"), Some(&b"xy"[..]));
        assert_eq!(custom_section(&m, SECTION_STRINGS), None);
        assert_eq!(custom_section(&m[..m.len() - 1], SECTION_REGISTRY), None);
        assert_eq!(custom_section(b"nope", SECTION_REGISTRY), None);
    }

    #[test]
    fn import_names_are_unique_and_the_x87_block_is_where_it_says() {
        for (i, a) in IMPORTS.iter().enumerate() {
            assert_eq!(import_index(a.name), Some(i as u32), "{}", a.name);
        }
        assert!(IMPORTS[X87_FIRST].name.starts_with("h2x87_v1_"));
        assert!(IMPORTS[X87_FIRST + X87_COUNT - 1].name.starts_with("h2x87_v1_"));
        assert!(!IMPORTS[X87_FIRST + X87_COUNT].name.starts_with("h2x87_v1_"));
        assert!(!IMPORTS[X87_FIRST - 1].name.starts_with("h2x87_v1_"));
    }

    #[test]
    fn the_frame_holds_cpu_transfer_and_scratch_in_order() {
        assert!(frame::TRANSFER >= cpu::SIZE);
        assert!(frame::VIEW >= frame::TRANSFER + transfer::SIZE);
        assert!(frame::SCRATCH >= frame::VIEW + 4);
        assert_eq!(frame::SCRATCH % 16, 0);
        assert_eq!(frame::SIZE % FRAME_ALIGN, 0);
    }

    #[test]
    fn registry_and_strings_round_trip() {
        let r = Registry {
            features: FEATURE_IMPRECISE_FAULTS,
            owners: vec![0x1000, 0x2000],
            entries: vec![(0x1000, ENTRY_FUNCTION, 0), (0x1010, ENTRY_INTERIOR, 0), (0x2000, ENTRY_FUNCTION, 1)],
            resumes: vec![(0x1020, 0, 0x1020)],
        };
        assert_eq!(Registry::decode(&r.encode()).unwrap(), r);
        let s = vec!["fsin".to_string(), "".to_string(), "détail".to_string()];
        assert_eq!(decode_strings(&encode_strings(&s)).unwrap(), s);
    }
}
