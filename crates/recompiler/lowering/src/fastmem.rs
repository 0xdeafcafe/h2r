//! Guest memory in place (docs/recompiler/lowering/lowering.md, "Guest
//! memory"): where the runtime's fast-memory view lies, and the one recipe
//! every tier's guest load and store runs before it touches RAM itself.
//!
//! The runtime lends a handler a view ([`Layout`], `runtime::ffi::FastAccess`):
//! its `MemoryShared` (the gate, the page table, the RAM base, the dirty
//! bitmap and its `lo..hi` words, the write-watch flag), an access count,
//! the slice's budget and the preempt word. An access of `n` bytes at
//! guest `addr` that needs permission `need` ([`READ`] or [`WRITE`]) is
//! made in place when ([`access`]):
//!
//! 1. the view is not 0;
//! 2. `addr`'s offset in its 4 KiB page is at most `4096 - n` (the span
//!    stays in one page);
//! 3. on a gated layout, the gate is entirely clear and is taken (held, or
//!    a Rust guard waiting for it: the helper);
//! 4. there is a page table;
//! 5. the page's entry has the permission bit (unmapped, MMIO and pages
//!    the runtime watches have it clear);
//! 6. its physical page lies wholly in RAM (at most `RAM_SIZE - 4096`).
//!
//! Then it counts one access (the count that reaches the budget sets the
//! preempt word's [`SLICE`] bit), marks a written physical page dirty while
//! the write watch is on and its bit is clear (the bit, and `lo = min(lo,
//! word)`, `hi = max(hi, word + 1)`), and answers `ram + physical + (addr &
//! 4095)`,
//! where the caller loads or stores the width ([`pieces`]); on a gated
//! layout the caller then lets the gate go ([`crate::steps::Recipe::after`]).
//! Any failed check leaves for the checked helper (`h2abi_v1_read` /
//! `h2abi_v1_write`), having changed nothing.

use crate::steps::{Bin, Builder, Cmp, Recipe, Step, Ty};

/// Permission bits of a page table entry.
pub const READ: u32 = 1;
pub const WRITE: u32 = 2;
/// The preempt word's slice bit (`runtime::preempt::SLICE`).
pub const SLICE: u32 = 1;
/// The gate's held bit; bit 1 is a Rust guard waiting.
pub const GATE_HELD: u32 = 1;
/// Guest RAM: `map::arena::RAM`, retail's 64 MiB plus the tag arena's
/// growth (`runtime::guest::RAM_SIZE`, the generated code's `H2_RAM_SIZE`).
pub const RAM_SIZE: u32 = map::arena::RAM;
/// One dirty bit per 4 KiB physical page, 64 to an `i64` word.
pub const DIRTY_WORDS: u32 = RAM_SIZE >> 18;
pub const PAGE_BITS: u32 = 12;
pub const PAGE_BYTES: u32 = 1 << PAGE_BITS;

/// The runtime's fast-memory structures on one target, byte offsets: the
/// first four from the view (`FastAccess`), the next seven from the
/// `MemoryShared` it names, the last three in a page table entry
/// (`FastPage`). `runtime::ffi::fast_layout` asserts the target's own
/// layout equal to [`Layout::HOST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The pointer size, 4 or 8.
    pub pointer: u32,
    /// Whether generated code takes the gate around an access: a runtime
    /// whose memory other threads change while a handler runs. The
    /// browser runtime runs a context on one thread and owns its view.
    pub gated: bool,
    pub view_memory: u32,
    pub view_accesses: u32,
    pub view_budget: u32,
    pub view_preempt: u32,
    pub gate: u32,
    pub pages: u32,
    pub ram: u32,
    pub dirty: u32,
    pub dirty_lo: u32,
    pub dirty_hi: u32,
    pub watching: u32,
    pub page_physical: u32,
    pub page_permissions: u32,
    pub page_size: u32,
}

const fn align(at: u32, to: u32) -> u32 {
    at.div_ceil(to) * to
}

impl Layout {
    /// The structures as `#[repr(C)]` lays them out with `pointer`-byte
    /// pointers:
    ///
    /// - `FastAccess { memory: *mut MemoryShared, accesses: u64, budget:
    ///   u64, preempt: *const AtomicU32 }`
    /// - `MemoryShared { gate: AtomicU32, data: MemoryData }`
    /// - `MemoryData { pages: *const FastPage, ram: *mut u8, dirty: [u64;
    ///   DIRTY_WORDS], dirty_lo: u32, dirty_hi: u32, watching: u32, .. }`
    /// - `FastPage { physical: u32, permissions: u32 }`
    pub const fn for_pointer(pointer: u32, gated: bool) -> Layout {
        let view_memory = 0;
        let view_accesses = align(view_memory + pointer, 8);
        let view_budget = view_accesses + 8;
        let view_preempt = view_budget + 8;
        // MemoryData holds u64s, so it is 8-aligned after the gate.
        let data = 8;
        let pages = data;
        let ram = pages + pointer;
        let dirty = align(ram + pointer, 8);
        let dirty_lo = dirty + 8 * DIRTY_WORDS;
        Layout {
            pointer,
            gated,
            view_memory,
            view_accesses,
            view_budget,
            view_preempt,
            gate: 0,
            pages,
            ram,
            dirty,
            dirty_lo,
            dirty_hi: dirty_lo + 4,
            watching: dirty_lo + 8,
            page_physical: 0,
            page_permissions: 4,
            page_size: 8,
        }
    }

    /// The browser runtime's (wasm32, one thread): `wasmgen_abi::fastmem`.
    pub const WASM32: Layout = Layout::for_pointer(4, false);
    /// A 64-bit host's, gated: the native runtime the C and Cranelift tiers
    /// run in.
    pub const NATIVE64: Layout = Layout::for_pointer(8, true);
    /// This build's target, as its runtime lays the structures out.
    pub const HOST: Layout = Layout::for_pointer(usize::BITS / 8, usize::BITS == 64);

    pub fn ptr(&self) -> Ty {
        if self.pointer == 8 { Ty::I64 } else { Ty::I32 }
    }
}

/// The permission an access needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Read,
    Write,
}

/// The widths in bytes a guest access has. Every tier makes one recipe
/// per width and direction ([`all`]) and picks it with [`recipe_index`].
pub const WIDTHS: [u32; 6] = [1, 2, 4, 8, 10, 16];

/// Where the recipe for an access of `bytes` bytes (a load, or a store
/// with `write`) is in [`all`]'s list.
pub fn recipe_index(write: bool, bytes: u32) -> usize {
    let w = WIDTHS.iter().position(|&n| n == bytes).unwrap_or_else(|| panic!("an access of {bytes} bytes"));
    usize::from(write) * WIDTHS.len() + w
}

/// Every access recipe on `layout`: the loads by [`WIDTHS`], then the
/// stores.
pub fn all(layout: &Layout) -> Vec<Recipe> {
    [Need::Read, Need::Write].into_iter().flat_map(|need| WIDTHS.map(|n| access(layout, need, n))).collect()
}

/// The recipe for one access of `bytes` bytes that needs `need` ([module
/// docs](self)). Its parameters are `view` (a pointer) and `addr` (`I32`).
/// It answers the host address to access; on a gated layout its
/// [`Recipe::after`] lets the gate go.
pub fn access(layout: &Layout, need: Need, bytes: u32) -> Recipe {
    assert!(WIDTHS.contains(&bytes), "an access of {bytes} bytes");
    let l = layout;
    let p = l.ptr();
    let mut b = Builder::new("fast access", p);
    let view = b.param("view", p);
    let addr = b.param("addr", Ty::I32);
    let last = b.konst(Ty::I32, u64::from(PAGE_BYTES - bytes));

    // 1. A view.
    let has = b.cmp_c(Cmp::Ne, view, 0);
    b.require(has);
    // 2. The span stays in its page.
    let off = b.bin_c(Bin::And, addr, u64::from(PAGE_BYTES - 1));
    let fits = b.cmp(Cmp::LeU, off, last);
    b.require(fits);
    // 3. The gate.
    let mem = b.load(p, view, l.view_memory);
    if l.gated {
        b.take_gate(mem, l.gate);
    }
    // 4. A page table.
    let pages = b.load(p, mem, l.pages);
    let table = b.cmp_c(Cmp::Ne, pages, 0);
    b.require(table);
    // 5. The page's permission.
    let page = b.bin_c(Bin::ShrU, addr, u64::from(PAGE_BITS));
    let at = b.bin_c(Bin::Shl, page, u64::from(l.page_size.trailing_zeros()));
    let at = b.zext(p, at);
    let entry = b.bin(Bin::Add, pages, at);
    let permissions = b.load(Ty::I32, entry, l.page_permissions);
    let allowed = match need {
        Need::Read => b.bin_c(Bin::And, permissions, u64::from(READ)),
        Need::Write => b.bin_c(Bin::And, permissions, u64::from(WRITE)),
    };
    let allowed = b.cmp_c(Cmp::Ne, allowed, 0);
    b.require(allowed);
    // 6. Its physical page in RAM.
    let physical = b.load(Ty::I32, entry, l.page_physical);
    let in_ram = b.cmp_c(Cmp::LeU, physical, u64::from(RAM_SIZE - PAGE_BYTES));
    b.require(in_ram);

    // Count it: the access that reaches the budget expires the slice
    // (`h2_view_spend` with n = 1). The count is the guest's clock: the
    // runtime settles it into the slice (`ExecCtx::spend_accesses`) and the
    // kernel charges it to logical time (`kernel::threads::ACCESSES_PER_TICK`),
    // so every access counts, exactly, on every tier.
    let count = b.load(Ty::I64, view, l.view_accesses);
    let count = b.bin_c(Bin::Add, count, 1);
    b.store(view, l.view_accesses, count);
    let budget = b.load(Ty::I64, view, l.view_budget);
    let spent = b.cmp(Cmp::Eq, count, budget);
    b.when(spent);
    let preempt = b.load(p, view, l.view_preempt);
    let bit = b.konst(Ty::I32, u64::from(SLICE));
    b.atomic_or(preempt, bit);
    b.end_when();

    // A write while the watch is on marks its physical page
    // (`h2_mark_dirty`): the bit, and the words the drain walks. A page
    // whose bit is set already lies within those words (the drain clears
    // the bits and the words together), so it writes nothing.
    if need == Need::Write {
        let watching = b.load(Ty::I32, mem, l.watching);
        let on = b.bin_c(Bin::And, watching, 1);
        b.when(on);
        let frame = b.bin_c(Bin::ShrU, physical, u64::from(PAGE_BITS));
        let word = b.bin_c(Bin::ShrU, frame, 6);
        let shift = b.bin_c(Bin::And, frame, 63);
        let shift = b.zext(Ty::I64, shift);
        let one = b.konst(Ty::I64, 1);
        let bit = b.bin(Bin::Shl, one, shift);
        let at = b.bin_c(Bin::Shl, word, 3);
        let at = b.zext(p, at);
        let at = b.bin(Bin::Add, mem, at);
        let old = b.load(Ty::I64, at, l.dirty);
        let marked = b.bin(Bin::And, old, bit);
        let fresh = b.cmp_c(Cmp::Eq, marked, 0);
        b.when(fresh);
        let new = b.bin(Bin::Or, old, bit);
        b.store(at, l.dirty, new);
        let lo = b.load(Ty::I32, mem, l.dirty_lo);
        let lo = b.bin(Bin::MinU, lo, word);
        b.store(mem, l.dirty_lo, lo);
        let hi = b.load(Ty::I32, mem, l.dirty_hi);
        let end = b.bin_c(Bin::Add, word, 1);
        let hi = b.bin(Bin::MaxU, hi, end);
        b.store(mem, l.dirty_hi, hi);
        b.end_when();
        b.end_when();
    }

    // ram + physical + the offset in the page.
    let ram = b.load(p, mem, l.ram);
    let physical = b.zext(p, physical);
    let host = b.bin(Bin::Add, ram, physical);
    let off = b.zext(p, off);
    let host = b.bin(Bin::Add, host, off);
    b.result(Some(host));
    if l.gated {
        b.after(Step::ReleaseGate(mem, l.gate));
    }
    b.finish()
}

/// The host loads or stores an access of `bytes` bytes is made of, as
/// `(offset, bytes)`: one for 1, 2, 4 and 8; an 80-bit value is 8 then 2,
/// a 128-bit value 8 then 8. Misaligned accesses inside a page are made as
/// they are (x86, wasm and the hosts all allow them).
pub fn pieces(bytes: u32) -> &'static [(u32, u32)] {
    match bytes {
        1 => &[(0, 1)],
        2 => &[(0, 2)],
        4 => &[(0, 4)],
        8 => &[(0, 8)],
        10 => &[(0, 8), (8, 2)],
        16 => &[(0, 8), (8, 8)],
        n => panic!("no guest access is {n} bytes"),
    }
}
