//! Where the heap's blocks come from. macOS's malloc keeps every large block
//! it is given back, dirty and in the footprint, until the whole machine runs
//! short, and `malloc_zone_pressure_relief` does not let go of them: a level
//! read through gigabytes of temporaries stays at its high-water mark. On
//! Apple's systems a block of [`LARGE`] bytes or more is therefore mapped from
//! the system itself and goes back when it is freed. Everything else, and
//! everything elsewhere, is [`System`]'s.

use std::alloc::{GlobalAlloc, Layout, System};

/// The least size that is mapped. Below it malloc's own keeping is worth more
/// than the pages.
#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
pub const LARGE: usize = 4 << 20;

/// [`System`], but for large blocks.
pub struct Blocks;

// SAFETY: which of the two a block is of follows from its layout alone, which
// a caller gives back unchanged, so each is freed as it was made.
unsafe impl GlobalAlloc for Blocks {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if maps::takes(layout) { maps::map(layout.size()) } else { unsafe { System.alloc(layout) } }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // Fresh pages are zero.
        if maps::takes(layout) { maps::map(layout.size()) } else { unsafe { System.alloc_zeroed(layout) } }
    }

    unsafe fn dealloc(&self, data: *mut u8, layout: Layout) {
        if maps::takes(layout) {
            unsafe { maps::unmap(data, layout.size()) }
        } else {
            unsafe { System.dealloc(data, layout) }
        }
    }

    unsafe fn realloc(&self, data: *mut u8, old: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller's `size`, rounded up to its alignment, is no overflow.
        let new = unsafe { Layout::from_size_align_unchecked(size, old.align()) };
        match (maps::takes(old), maps::takes(new)) {
            (false, false) => return unsafe { System.realloc(data, old, size) },
            (true, true) if unsafe { maps::resize(data, old.size(), size) } => return data,
            _ => {}
        }
        let moved = unsafe { self.alloc(new) };
        if !moved.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(data, moved, old.size().min(size));
                self.dealloc(data, old);
            }
        }
        moved
    }
}

#[cfg(target_vendor = "apple")]
mod maps {
    use std::alloc::Layout;
    use std::ptr;

    /// The largest page of any of Apple's processors: a mapping is at least so
    /// aligned on those that have it, and rounding to it is right on the rest.
    const PAGE: usize = 16 << 10;
    /// The least page, which every mapping is aligned to.
    const ALIGNED: usize = 4 << 10;
    /// `VM_MAKE_TAG(VM_MEMORY_MALLOC_LARGE)`: `footprint` and `vmmap` count it
    /// with malloc's large blocks.
    const TAG: libc::c_int = 3 << 24;

    pub fn takes(layout: Layout) -> bool {
        layout.size() >= super::LARGE && layout.align() <= ALIGNED
    }

    fn pages(size: usize) -> usize {
        size.next_multiple_of(PAGE)
    }

    fn map_at(at: *mut u8, size: usize) -> *mut u8 {
        let (protection, flags) = (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON);
        // SAFETY: with no MAP_FIXED it takes only what nothing else has.
        let got = unsafe { libc::mmap(at.cast(), size, protection, flags, TAG, 0) };
        if got == libc::MAP_FAILED { ptr::null_mut() } else { got.cast() }
    }

    pub fn map(size: usize) -> *mut u8 {
        map_at(ptr::null_mut(), pages(size))
    }

    /// # Safety
    /// `data` is a [`map`] of `size`, and nobody has it any more.
    pub unsafe fn unmap(data: *mut u8, size: usize) {
        let gone = unsafe { libc::munmap(data.cast(), pages(size)) };
        debug_assert_eq!(gone, 0);
    }

    /// Makes a mapping of `old` bytes hold `new` where it is: gives back the
    /// pages past its end, or takes those after it when they are free.
    ///
    /// # Safety
    /// `data` is a [`map`] of `old`.
    pub unsafe fn resize(data: *mut u8, old: usize, new: usize) -> bool {
        let (old, new) = (pages(old), pages(new));
        if new < old {
            unsafe { unmap(data.add(new), old - new) };
        } else if new > old {
            // SAFETY: one past the end of the mapping.
            let end = unsafe { data.add(old) };
            let got = map_at(end, new - old);
            if got != end {
                if !got.is_null() {
                    unsafe { unmap(got, new - old) };
                }
                return false;
            }
        }
        true
    }
}

#[cfg(not(target_vendor = "apple"))]
mod maps {
    use std::alloc::Layout;

    pub fn takes(_: Layout) -> bool {
        false
    }

    pub fn map(_: usize) -> *mut u8 {
        std::ptr::null_mut()
    }

    pub unsafe fn unmap(_: *mut u8, _: usize) {}

    pub unsafe fn resize(_: *mut u8, _: usize, _: usize) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(data: *mut u8, size: usize) -> bool {
        // SAFETY: the test's own block of at least `size`.
        unsafe { std::slice::from_raw_parts(data, size) }.iter().all(|&b| b == 7)
    }

    /// A block keeps what it holds over the line between the two, both ways,
    /// and as it grows and shrinks past it.
    #[test]
    fn a_block_keeps_its_bytes_over_every_change_of_size() {
        let of = |size| Layout::from_size_align(size, 16).unwrap();
        let sizes = [100, LARGE - 1, LARGE, LARGE + 1, 9 * LARGE + 5, 3 * LARGE, LARGE, 4096, 2 * LARGE];
        // SAFETY: each block is given back with the layout it was last given.
        unsafe {
            let mut size = sizes[0];
            let mut data = Blocks.alloc(of(size));
            data.write_bytes(7, size);
            for next in sizes.into_iter().skip(1) {
                data = Blocks.realloc(data, of(size), next);
                assert!(!data.is_null() && data.is_aligned_to_16() && filled(data, size.min(next)), "{size} to {next}");
                data.write_bytes(7, next);
                size = next;
            }
            Blocks.dealloc(data, of(size));
        }
    }

    trait Aligned {
        fn is_aligned_to_16(self) -> bool;
    }

    impl Aligned for *mut u8 {
        fn is_aligned_to_16(self) -> bool {
            self.addr().is_multiple_of(16)
        }
    }

    #[test]
    fn a_zeroed_block_is_zero_and_an_odd_alignment_is_kept() {
        for (size, align) in [(LARGE, 16), (LARGE, 1 << 16), (64, 1 << 12)] {
            let layout = Layout::from_size_align(size, align).unwrap();
            // SAFETY: given back with its own layout.
            unsafe {
                let data = Blocks.alloc_zeroed(layout);
                assert!(data.addr().is_multiple_of(align));
                assert!(std::slice::from_raw_parts(data, size).iter().all(|&b| b == 0));
                Blocks.dealloc(data, layout);
            }
        }
    }

    /// What is freed leaves the footprint, which malloc's own does not.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_large_block_leaves_the_footprint_when_it_is_freed() {
        let layout = Layout::from_size_align(256 << 20, 16).unwrap();
        let now = || crate::footprint(std::process::id()).unwrap();
        // SAFETY: given back with its own layout.
        let held = unsafe {
            let data = Blocks.alloc(layout);
            data.write_bytes(7, layout.size());
            let held = now();
            Blocks.dealloc(data, layout);
            held
        };
        // Other tests run beside it: half of it is enough to tell.
        assert!(now() + (128 << 20) < held);
    }
}
