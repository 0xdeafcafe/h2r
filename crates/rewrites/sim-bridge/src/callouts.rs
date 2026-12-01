//! Typed guest callouts (docs/rewrites/sim-objects/object-update.md, "Typed guest
//! callouts"): the one mechanism by which a typed Rust kernel (an `async`
//! fn over the sim crates' types) calls the guest functions it still needs.
//!
//! A kernel is generic over a host trait whose methods are `async`; the
//! live host holds the entry's [`Cx`] and answers each method with one
//! awaited [`GuestCall`], so the kernel is an async entry
//! (`Builder::implement_async`) that suspends at each callout and resumes
//! with the callee's registers. Tests answer the same trait with a fake
//! host, or the same calls with `guest_layout::entry::testing::run`.
//!
//! What the callee sees is the caller's CPU, so a callout states every
//! register its callee reads. The registers a [`GuestCall`] can set are
//! EAX, ECX, EDX, EBX, ESI, EDI, XMM0 to XMM7 and the stack arguments; the
//! callee's EBX, ESI, EDI, EBP and ESP are the caller's again after it
//! (the body returns them), its EAX, ECX, EDX and XMM registers are
//! whatever it left, read from the returned [`Regs`]. What is live across
//! a callout is none of those: a kernel keeps its state in Rust, so
//! nothing but the arguments goes in and nothing but the result comes out.
//!
//! **x87.** The stack is empty at every callout but for a callee's own
//! operands: [`GuestCall::x87`] loads them (a CRT helper such as
//! `_CIfmod` takes both there), and a callee that returns in `st(0)`
//! (`24590`'s vector length) leaves it in [`Regs::st0`], popped by the
//! driver. The typed kernels do their own x87-width arithmetic
//! ([`sim_objects::lights::record::channel`]) and leave the x87 status
//! word as it was.
//!
//! **MXCSR.** The kernels compute binary32 on the host in round-to-nearest
//! with no flush; a callout runs under whatever MXCSR the guest holds, as
//! the lifted callee does. [`default_float_env`] is the check an entry
//! makes at its start.
//!
//! **Scratch.** A callee that takes a pointer to a block the caller built
//! gets it from [`Scratch`]: a block below the entry's `ESP`, with every
//! call reserving it so the callee's frame lies beneath.

use guest_layout::entry::{Cx, EntryError, GuestCall, Regs};

/// MXCSR with every exception masked, round to nearest, no flush to zero
/// and no denormals-are-zero: the environment the typed kernels' `f32`
/// arithmetic is exact in. Sticky flag bits are not part of it.
pub const MXCSR_DEFAULT_MASK: u32 = 0xe040 | 0x1f80;
pub const MXCSR_DEFAULT: u32 = 0x1f80;

/// Whether `mxcsr` is the environment the typed kernels assume.
pub fn default_float_env(mxcsr: u32) -> bool {
    mxcsr & MXCSR_DEFAULT_MASK == MXCSR_DEFAULT
}

/// A callout that faulted or stalled. Kernel host methods answer a value,
/// not a result, so a failed callout stops the game with the callee named.
pub fn failed(what: &str, e: EntryError) -> ! {
    panic!("{what}: the guest call failed: {e}")
}

/// One awaited guest call, a fault named by `what`.
pub async fn call(cx: &Cx, what: &str, call: GuestCall) -> Regs {
    match cx.call_as(what, call).await {
        Ok(r) => r,
        Err(e) => failed(what, e),
    }
}

/// A block of the guest stack below an entry's `ESP`, for the structures a
/// callee reads or writes through pointers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scratch {
    pub base: u32,
    pub bytes: u32,
}

impl Scratch {
    /// `bytes` (rounded up to 16) below the entry's `ESP`.
    pub fn new(cx: &Cx, bytes: u32) -> Self {
        let bytes = bytes.next_multiple_of(16);
        Scratch { base: cx.entry().esp.wrapping_sub(bytes), bytes }
    }

    /// `call` made below the block.
    pub fn below(&self, call: GuestCall) -> GuestCall {
        call.reserve(self.bytes)
    }

    pub fn at(&self, offset: u32) -> u32 {
        self.base.wrapping_add(offset)
    }
}
