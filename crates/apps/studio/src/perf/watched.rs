//! What the thread that draws does while it draws, for the tests that hold
//! it to little: the files it reads through the crate's own readers
//! ([`super::reads_files`]) and the allocations it makes.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::panic::Location;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static READS: RefCell<Vec<(&'static str, &'static Location<'static>)>> = const { RefCell::new(Vec::new()) };
    static MADE: Cell<u64> = const { Cell::new(0) };
}

/// Counts this thread's allocations apart from `super::Counting`, whose
/// count is the whole process's and which a test binary does not have.
struct OfThread;

#[global_allocator]
static ALLOCATOR: OfThread = OfThread;

fn count() {
    // Not counted while the thread ends.
    let _ = MADE.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every call is forwarded unchanged to the system's allocator.
unsafe impl GlobalAlloc for OfThread {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, data: *mut u8, layout: Layout) {
        unsafe { System.dealloc(data, layout) }
    }
    unsafe fn realloc(&self, data: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(data, layout, size) }
    }
}

pub(super) fn read(what: &'static str, asked: &'static Location<'static>) {
    if ON.get() {
        READS.with_borrow_mut(|all| all.push((what, asked)));
    }
}

/// What was seen of one piece of work on this thread.
#[derive(Debug, Default)]
pub(crate) struct Watched {
    pub(crate) reads: Vec<&'static str>,
    /// The line that asked for each of `reads`: the first caller up that is
    /// not itself `#[track_caller]`.
    pub(crate) asked: Vec<&'static Location<'static>>,
    pub(crate) allocations: u64,
}

/// Runs `work` and says what it read and how much it allocated.
pub(crate) fn watch(work: impl FnOnce()) -> Watched {
    READS.with_borrow_mut(Vec::clear);
    let before = MADE.get();
    ON.set(true);
    work();
    ON.set(false);
    let allocations = MADE.get() - before;
    let (reads, asked) = READS.take().into_iter().unzip();
    Watched { reads, asked, allocations }
}
