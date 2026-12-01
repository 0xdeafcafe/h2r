//! The test host's paged fast-memory view: the runtime's `FastAccess`,
//! `MemoryShared` and page table (`runtime::ffi::memory`, laid out as
//! `h2fastmem.h`'s `H2FastAccess`, `H2MemoryShared` and `H2FastPage`)
//! over a context's [`FlatMemory`] bytes, so a module's inline RAM path
//! (C's `H2_FASTMEM`, the Cranelift tier's `clif::lower` fast path) runs
//! in this host as it does in the runtime. Off unless a test turns it on
//! ([`Ctx::use_paged_view`](super::Ctx::use_paged_view)); then
//! `h2abi_v1_fast_acquire` lends it.

use std::sync::atomic::AtomicU32;

use ir::interp::FlatMemory;

/// `H2_RAM_SIZE`: a page's physical address is in place only up to
/// `RAM_SIZE - 4096`.
pub const RAM_SIZE: u32 = lowering::fastmem::RAM_SIZE;
/// One dirty bit per 4 KiB physical page, 64 to a word.
pub const DIRTY_WORDS: usize = lowering::fastmem::DIRTY_WORDS as usize;
/// A page table entry's permission bits.
pub const READ: u32 = lowering::fastmem::READ;
pub const WRITE: u32 = lowering::fastmem::WRITE;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct FastPage {
    physical: u32,
    permissions: u32,
}

#[repr(C)]
pub(super) struct MemoryData {
    pages: *const FastPage,
    ram: *mut u8,
    dirty: [u64; DIRTY_WORDS],
    dirty_lo: u32,
    dirty_hi: u32,
    watching: u32,
}

#[repr(C)]
pub(super) struct MemoryShared {
    gate: AtomicU32,
    data: MemoryData,
}

#[repr(C)]
pub(super) struct FastAccess {
    memory: *mut MemoryShared,
    accesses: u64,
    budget: u64,
    preempt: *const AtomicU32,
}

/// The structures are the runtime's, as every tier reads them
/// (`lowering::fastmem::Layout::HOST`).
const _: () = {
    use std::mem::offset_of;
    const L: lowering::fastmem::Layout = lowering::fastmem::Layout::HOST;
    assert!(offset_of!(FastAccess, memory) == L.view_memory as usize);
    assert!(offset_of!(FastAccess, accesses) == L.view_accesses as usize);
    assert!(offset_of!(FastAccess, budget) == L.view_budget as usize);
    assert!(offset_of!(FastAccess, preempt) == L.view_preempt as usize);
    assert!(offset_of!(MemoryShared, gate) == L.gate as usize);
    let data = offset_of!(MemoryShared, data);
    assert!(data + offset_of!(MemoryData, pages) == L.pages as usize);
    assert!(data + offset_of!(MemoryData, ram) == L.ram as usize);
    assert!(data + offset_of!(MemoryData, dirty) == L.dirty as usize);
    assert!(data + offset_of!(MemoryData, dirty_lo) == L.dirty_lo as usize);
    assert!(data + offset_of!(MemoryData, dirty_hi) == L.dirty_hi as usize);
    assert!(data + offset_of!(MemoryData, watching) == L.watching as usize);
    assert!(offset_of!(FastPage, physical) == L.page_physical as usize);
    assert!(offset_of!(FastPage, permissions) == L.page_permissions as usize);
    assert!(size_of::<FastPage>() == L.page_size as usize);
};

/// The view and what it points at. Boxed parts keep their addresses while
/// the context moves.
pub struct Paged {
    shared: Box<MemoryShared>,
    pages: Vec<FastPage>,
    access: Box<FastAccess>,
    /// Accesses the generated code made in place, over all runs.
    pub inline: u64,
}

impl Paged {
    /// Every page of `mem` mapped readable and writable at its own offset
    /// in the bytes, the rest of the 4 GiB unmapped.
    pub(super) fn new(mem: &FlatMemory) -> Paged {
        assert!(mem.base.is_multiple_of(4096) && mem.bytes.len().is_multiple_of(4096), "page-aligned test memory");
        assert!(mem.bytes.len() as u64 <= u64::from(RAM_SIZE), "test memory larger than guest RAM");
        let mut pages = vec![FastPage::default(); 1 << 20];
        for k in 0..mem.bytes.len() / 4096 {
            pages[(mem.base >> 12) as usize + k] = FastPage { physical: (k * 4096) as u32, permissions: READ | WRITE };
        }
        let shared = Box::new(MemoryShared {
            gate: AtomicU32::new(0),
            data: MemoryData {
                pages: std::ptr::null(),
                ram: std::ptr::null_mut(),
                dirty: [0; DIRTY_WORDS],
                dirty_lo: DIRTY_WORDS as u32,
                dirty_hi: 0,
                watching: 0,
            },
        });
        let access = Box::new(FastAccess { memory: std::ptr::null_mut(), accesses: 0, budget: u64::MAX, preempt: std::ptr::null() });
        Paged { shared, pages, access, inline: 0 }
    }

    /// Point the view at `mem`'s bytes as they are now (the vector may
    /// have been replaced) and lend it with `budget`.
    pub(super) fn lend(&mut self, mem: &mut FlatMemory, budget: u64, preempt: *const AtomicU32) -> *mut FastAccess {
        self.shared.data.pages = self.pages.as_ptr();
        self.shared.data.ram = mem.bytes.as_mut_ptr();
        self.access.memory = &mut *self.shared;
        self.access.budget = budget;
        self.access.preempt = preempt;
        &mut *self.access
    }

    /// What the generated code counted since the last take.
    pub(super) fn take(&mut self) -> u64 {
        let n = std::mem::take(&mut self.access.accesses);
        self.inline += n;
        n
    }

    /// What remains of the slice after a settle.
    pub(super) fn set_budget(&mut self, budget: u64) {
        self.access.budget = budget;
    }

    /// Guest page `page` (an address >> 12) at byte `physical` of the
    /// memory with `permissions`; 0 unmaps it. A physical page past the
    /// test memory must be past RAM too, where generated code never
    /// touches it.
    pub fn set_page(&mut self, page: u32, physical: u32, permissions: u32, mem_len: usize) {
        assert!(
            physical as usize + 4096 <= mem_len || physical > RAM_SIZE - 4096,
            "physical page {physical:#x} is neither in the test memory nor past RAM"
        );
        self.pages[page as usize] = FastPage { physical, permissions };
    }

    /// The runtime's write watch (`MemoryData::watching` bit 0).
    pub fn set_watching(&mut self, on: bool) {
        self.shared.data.watching = u32::from(on);
    }

    /// The gate word, as a Rust guard holding (1) or wanting (2) it leaves it.
    pub fn set_gate(&mut self, v: u32) {
        self.shared.gate = AtomicU32::new(v);
    }

    pub fn gate(&self) -> u32 {
        self.shared.gate.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The dirty bitmap's non-zero words `(index, bits)`, and its lo and hi.
    pub fn dirty(&self) -> (Vec<(usize, u64)>, u32, u32) {
        let d = &self.shared.data;
        let words = d.dirty.iter().enumerate().filter(|(_, w)| **w != 0).map(|(i, w)| (i, *w)).collect();
        (words, d.dirty_lo, d.dirty_hi)
    }

    /// Drain the bitmap, as a memory guard does.
    pub fn clear_dirty(&mut self) {
        let d = &mut self.shared.data;
        d.dirty = [0; DIRTY_WORDS];
        (d.dirty_lo, d.dirty_hi) = (DIRTY_WORDS as u32, 0);
    }
}
