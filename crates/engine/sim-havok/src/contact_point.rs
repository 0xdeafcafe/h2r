//! The add-point call `0x00302c70` as the game calls it
//! (docs/engine/sim-havok/havok-convex.md, "The add-point arm").
//!
//! [`answer_all`] runs [`manifold::add_point`] in every way the call ends:
//! a point that moves the slot it matches, one that takes a new slot, one
//! the manager refuses, and one that cuts the manifold back to four. The
//! manager's add (`vt[+0x04]`, the contact commit with Halo's contact
//! callback) and removal (`vt[+0x08]`) run in Rust ([`Halo`]); a manager
//! past its property limit refuses as the commit's first exit does
//! (`Halo`'s add answers `commit::Committed::Full`). eax is
//! [`Added::eax`]; ecx and edx are known only where the call sets them
//! itself ([`Added::ecx_edx`]).
//!
//! [`answer`] is the arm's entry: [`answer_all`], every end. On a
//! [`Fallback`] the journal is discarded and nothing has been written.
use crate::convex;
use crate::jacobian::Fpu;
use crate::halo::calls::Halo;
use crate::manifold::{self, Added, PointArgs, PointCalls};
use crate::mem::Journal;
use std::sync::atomic::{AtomicU64, Ordering};

/// Why an add-point call runs the guest. Each is counted ([`fallbacks`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// A word the call reads is unmapped or unaligned, a vector is not
    /// 16-byte aligned, a store is not plain writable memory, or the count
    /// is past 256.
    Memory,
    /// The manager's add or removal declined: a manager whose `vt[+0x04]`
    /// is not the contact commit or whose `vt[+0x08]` is not the removal,
    /// or a commit that needs a guest call (`commit::Fallback::First`). The
    /// lifted call then makes the add, whose own arm answers it.
    Commit,
    /// An unmasked float exception or an x87 stack not empty at the entry.
    Float,
    /// The guest answered an audited call whose return could not be
    /// observed, so it went uncompared.
    Unobserved,
}

impl Fallback {
    pub const ALL: [Fallback; 4] = [Self::Memory, Self::Commit, Self::Float, Self::Unobserved];

    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Commit => "commit",
            Self::Float => "float",
            Self::Unobserved => "unobserved",
        }
    }
}

static FALLBACKS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Count a call sent to the guest.
pub fn count(reason: Fallback) {
    FALLBACKS[reason as usize].fetch_add(1, Ordering::Relaxed);
}

/// The add-point call's declines since start, by reason, in [`Fallback::ALL`] order.
pub fn fallbacks() -> [(&'static str, u64); 4] {
    Fallback::ALL.map(|f| (f.name(), FALLBACKS[f as usize].load(Ordering::Relaxed)))
}

/// `calls` with a note of whether the manager's add or removal was
/// called, so that a decline of either is told from the call's own.
struct Noted<'a> {
    inner: &'a mut dyn PointCalls,
    called: bool,
}

impl PointCalls for Noted<'_> {
    fn add(&mut self, j: &mut Journal, manager: u32, args: [u32; 4], esp: u32) -> Result<u32, convex::Fallback> {
        self.called = true;
        self.inner.add(j, manager, args, esp)
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(), convex::Fallback> {
        self.called = true;
        self.inner.remove(j, manager, id, esp)
    }

    fn remove_regs(&mut self, j: &mut Journal, manager: u32, id: u32, esp: u32) -> Result<(u32, u32), convex::Fallback> {
        self.called = true;
        self.inner.remove_regs(j, manager, id, esp)
    }
}

/// `0x00302c70` with the manager's add and removal through `calls`, in
/// every way it ends, or the reason it declines. A call out that declines
/// is [`Fallback::Commit`].
pub fn answer_with(j: &mut Journal, args: &PointArgs, fpu: Fpu, calls: &mut dyn PointCalls) -> Result<Added, Fallback> {
    let mut calls = Noted { inner: calls, called: false };
    match manifold::add_point(j, args, fpu, &mut calls) {
        Ok(added) => Ok(added),
        Err(_) if calls.called => Err(Fallback::Commit),
        Err(convex::Fallback::Float) => Err(Fallback::Float),
        Err(_) => Err(Fallback::Memory),
    }
}

/// `0x00302c70` in every way it ends, the manager's add and removal run
/// in Rust ([`Halo`]): eax is [`Added::eax`], and the slots, the count and
/// what the manager's calls write are left in the journal as the lifted
/// call leaves them.
pub fn answer_all(j: &mut Journal, args: &PointArgs, fpu: Fpu) -> Result<Added, Fallback> {
    answer_with(j, args, fpu, &mut Halo::new(fpu))
}

/// The arm's entry: [`answer_all`], every end. A point that moves its slot
/// or takes a new one sets ecx and edx itself ([`Added::ecx_edx`]); after
/// a refusal or a cut they are scratch, which both callers (`0x002eede4`,
/// `0x002fa965`) write before they read.
pub fn answer(j: &mut Journal, args: &PointArgs, fpu: Fpu) -> Result<Added, Fallback> {
    answer_all(j, args, fpu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commit;
    use crate::mem::Words;
    use std::collections::HashMap;

    #[test]
    fn declines_are_counted_by_reason_in_order() {
        let before = fallbacks();
        count(Fallback::Commit);
        let after = fallbacks();
        assert_eq!(after.map(|f| f.0), ["memory", "commit", "float", "unobserved"]);
        assert!(after[1].1 > before[1].1);
    }

    #[derive(Default)]
    struct Heap(HashMap<u32, u32>);

    impl Words for Heap {
        fn get(&self, addr: u32) -> Option<u32> {
            self.0.get(&addr).copied().or(Some(0))
        }
    }

    const A: u32 = 0x1000;
    const B: u32 = 0x1100;
    const INPUT: u32 = 0x3000;
    const TOLERANCES: u32 = 0x3100;
    const POINT: u32 = 0x3200;
    const SLOTS: u32 = 0x4000;
    const COUNT: u32 = 0x4200;
    const MANAGER: u32 = 0x6000;
    const VTABLE: u32 = 0x6100;
    const FPU: Fpu = Fpu { mxcsr: 0x1f80, control: 0x027f };

    /// One slot, a match radius of zero (no slot matches), a manager whose
    /// add is the contact commit holding `properties`; every other word 0.
    fn full_heap(properties: u32) -> Heap {
        let mut h = Heap::default();
        h.0.insert(INPUT + manifold::INPUT_TOLERANCES, TOLERANCES);
        h.0.insert(COUNT, 1);
        h.0.insert(MANAGER, VTABLE);
        h.0.insert(VTABLE + 4, commit::ADD);
        h.0.insert(MANAGER + commit::manager::PROPERTIES, properties);
        h
    }

    fn args() -> PointArgs {
        PointArgs { a: A, b: B, input: INPUT, point: POINT, manager: MANAGER, slots: SLOTS, count: COUNT, esp: 0x7_0000 }
    }

    #[test]
    fn a_full_manager_refuses_with_b_in_eax() {
        let h = full_heap(251);
        let mut j = Journal::new(&h);
        let added = answer_all(&mut j, &args(), FPU);
        assert_eq!(added, Ok(Added::Refused { eax: B | 0xffff }));
        assert!(!j.finish().contains_key(&COUNT));
        // The arm's entry answers it too; ecx and edx are scratch.
        assert_eq!(answer(&mut Journal::new(&h), &args(), FPU), Ok(Added::Refused { eax: B | 0xffff }));
    }

    #[test]
    fn a_full_manager_whose_add_is_not_the_commit_goes_to_its_add() {
        // Halo's add declines a `vt[+0x04]` that is not the commit.
        let mut h = full_heap(251);
        h.0.insert(VTABLE + 4, 0x0060_0f80);
        assert_eq!(answer_all(&mut Journal::new(&h), &args(), FPU), Err(Fallback::Commit));
    }
}
