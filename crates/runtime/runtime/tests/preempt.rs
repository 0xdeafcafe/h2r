//! The runner's preemption safe point (src/preempt.rs): the word generated
//! loops poll, the access-counted slice, and what armed and unarmed
//! contexts do when the word is set.
use runtime::{
    CpuAbi, Dispatch, ExecCtx, ExecCtxOpaque, Runner, Runtime, TransferAbi, abi, ffi,
    guest::{Guest, Permissions},
    preempt,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

const LOOP: u32 = 0x40_1000;
const DATA: u32 = 0x50_0000;

/// A loop made of transfers: LOOP jumps to itself until [DATA] is set,
/// then returns to the harness. Each trip passes the runner's safe point.
fn setup() -> (Arc<Runtime>, CpuAbi) {
    let mut guest = Guest::new();
    guest
        .map_zeroed(0x40_0000, 0x1_0000, Permissions::RX)
        .unwrap();
    guest
        .map_zeroed(0x10_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    guest.map_zeroed(DATA, 0x1000, Permissions::RW).unwrap();
    guest
        .set_u32(0x11_0000 - 4, runtime::runner::HARNESS_EXIT)
        .unwrap();
    let mut dispatch = Dispatch::default();
    dispatch.register_override(LOOP, "loop", |cpu, ctx, _| {
        if ctx.memory().u32(DATA)? != 0 {
            return ctx.memory().ret(cpu, 0);
        }
        cpu.eax += 1;
        Ok(TransferAbi::jump(LOOP))
    });
    let cpu = CpuAbi {
        esp: 0x11_0000 - 4,
        ..CpuAbi::default()
    };
    (Runtime::new(guest, dispatch), cpu)
}

/// `*(const uint32_t *const *)ctx`, as `h2_preempt_word` reads it.
fn word_seen_by_c(ctx: &mut ExecCtx) -> u32 {
    let p = (ctx as *mut ExecCtx).cast::<*const AtomicU32>();
    // SAFETY: the context's first field is that pointer (ExecCtx is
    // repr(C) and asserts the offset), valid while the context lives.
    unsafe { (**p).load(Ordering::Relaxed) }
}

#[test]
fn the_first_field_of_a_context_points_at_its_runtimes_word() {
    let (rt, _) = setup();
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    assert_eq!(word_seen_by_c(&mut ctx), 0);
    rt.request_preempt(preempt::REQUEST | preempt::INTERRUPT);
    assert_eq!(word_seen_by_c(&mut ctx), 6);
    assert_eq!(rt.preempt_pending(), 6);
    // Another runtime's word is its own.
    let (other, _) = setup();
    assert_eq!(word_seen_by_c(&mut ExecCtx::new(other, 1)), 0);
}

#[test]
fn an_armed_context_stops_at_the_safe_point_and_resumes_with_the_same_transfer() {
    let (rt, mut cpu) = setup();
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    ctx.arm_preemption(0);
    rt.request_preempt(preempt::REQUEST);
    let runner = Runner { max_transfers: 100 };
    let t = runner.run(&mut cpu, &mut ctx, LOOP);
    assert_eq!((t.kind, t.event_id), (abi::STOP, 0));
    let resume = ctx.take_preempted().expect("a stashed transfer");
    assert_eq!(resume, TransferAbi::jump(LOOP), "nothing ran yet");
    assert_eq!(rt.preempt_pending(), 0, "the request was taken");
    assert_eq!(cpu.eax, 0);
    // Without a new request it simply carries on.
    rt.memory().set_u32(DATA, 1).unwrap();
    let t = runner.run_from(&mut cpu, &mut ctx, resume);
    assert_eq!(t.kind, abi::STOP);
    assert!(ctx.take_preempted().is_none());
    assert_eq!(cpu.eip, runtime::runner::HARNESS_EXIT);
}

#[test]
fn an_unarmed_context_drops_the_request_and_carries_on() {
    let (rt, mut cpu) = setup();
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    rt.request_preempt(preempt::REQUEST | preempt::SLICE);
    let t = Runner { max_transfers: 5 }.run(&mut cpu, &mut ctx, LOOP);
    // It ran into the transfer limit instead of stopping for preemption.
    assert_eq!(t.kind, abi::FAULT);
    assert!(ctx.take_preempted().is_none());
    assert_eq!(rt.preempt_pending(), 0);
    assert_eq!(cpu.eax, 5);
}

#[test]
fn an_interrupt_alone_does_not_take_the_thread_away() {
    let (rt, mut cpu) = setup();
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    ctx.arm_preemption(0);
    rt.request_preempt(preempt::INTERRUPT);
    rt.memory().set_u32(DATA, 1).unwrap();
    let t = Runner::default().run(&mut cpu, &mut ctx, LOOP);
    assert_eq!(t.kind, abi::STOP);
    assert!(ctx.take_preempted().is_none());
    assert_eq!(cpu.eip, runtime::runner::HARNESS_EXIT);
    assert_eq!(rt.preempt_pending(), 0);
}

#[test]
fn the_slice_is_spent_by_generated_memory_accesses() {
    let (rt, _) = setup();
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let read = |ctx: &mut ExecCtx| {
        let mut out = [0u8; 4];
        // SAFETY: an exclusive live context and a 4-byte output buffer.
        let st = unsafe {
            ffi::h2abi_v1_read(
                (ctx as *mut ExecCtx).cast::<ExecCtxOpaque>(),
                0,
                DATA,
                4,
                1,
                out.as_mut_ptr(),
            )
        };
        assert_eq!(st, 0);
    };
    // Unarmed: nothing is counted.
    for _ in 0..10 {
        read(&mut ctx);
    }
    assert_eq!(rt.preempt_pending(), 0);
    ctx.arm_preemption(3);
    read(&mut ctx);
    read(&mut ctx);
    assert_eq!(rt.preempt_pending(), 0);
    read(&mut ctx);
    assert_eq!(
        rt.preempt_pending(),
        preempt::SLICE,
        "the third access ends it"
    );
    ctx.disarm_preemption();
    assert!(!ctx.preemption_armed());
}

#[test]
fn raising_an_interrupt_asks_generated_loops_for_a_safe_point() {
    let (rt, _) = setup();
    let ctx = ExecCtx::new(rt.clone(), 1);
    assert_eq!(ctx.preempt_pending(), 0);
    let raise = rt.raise_interrupt(runtime::GuestInterrupt {
        target: LOOP,
        args: vec![],
        convention: runtime::CallConvention::Cdecl,
        thread: None,
        coalesce: false,
        name: "vblank",
    });
    assert_eq!(raise, runtime::Raise::Queued);
    assert_eq!(ctx.preempt_pending(), preempt::INTERRUPT);
}

#[test]
fn one_contexts_slice_expiry_cannot_be_taken_by_another() {
    let (rt, mut cpu) = setup();
    let mut a = ExecCtx::new(rt.clone(), 1);
    a.arm_preemption(1);
    let mut out = [0u8; 4];
    // SAFETY: an exclusive live context and a 4-byte output buffer.
    let st = unsafe {
        ffi::h2abi_v1_read(
            (&mut a as *mut ExecCtx).cast::<ExecCtxOpaque>(),
            0,
            DATA,
            4,
            1,
            out.as_mut_ptr(),
        )
    };
    assert_eq!(st, 0);
    assert_eq!(a.preempt_pending(), preempt::SLICE);
    // An unarmed context on the same runtime passes safe points meanwhile.
    let mut b = ExecCtx::new(rt.clone(), 2);
    let mut b_cpu = cpu;
    let t = Runner { max_transfers: 3 }.run(&mut b_cpu, &mut b, LOOP);
    assert_eq!(t.kind, abi::FAULT, "B ran to its transfer limit");
    assert_eq!(a.preempt_pending(), preempt::SLICE, "A's bit is A's");
    // A still gives up its thread at its next safe point.
    let t = Runner { max_transfers: 10 }.run(&mut cpu, &mut a, LOOP);
    assert_eq!((t.kind, t.event_id), (abi::STOP, 0));
    assert_eq!(a.take_preempted(), Some(TransferAbi::jump(LOOP)));
}

#[test]
fn an_interrupt_another_context_cannot_take_still_wakes_its_target() {
    let (rt, mut cpu) = setup();
    let a = ExecCtx::new(rt.clone(), 1);
    let mut b = ExecCtx::new(rt.clone(), 2);
    let raise = || {
        rt.raise_interrupt(runtime::GuestInterrupt {
            target: LOOP,
            args: vec![],
            convention: runtime::CallConvention::Cdecl,
            thread: Some(1),
            coalesce: true,
            name: "vblank",
        })
    };
    assert_eq!(raise(), runtime::Raise::Queued);
    assert_eq!(a.preempt_pending(), preempt::INTERRUPT);
    // B takes its own bit at a safe point and cannot deliver.
    rt.memory().set_u32(DATA, 1).unwrap();
    let t = Runner::default().run(&mut cpu, &mut b, LOOP);
    assert_eq!(t.kind, abi::STOP);
    assert_eq!(b.preempt_pending(), 0);
    assert_eq!(rt.pending_interrupts(), 1);
    assert_eq!(a.preempt_pending(), preempt::INTERRUPT, "A is still woken");
    // A coalesced raise wakes again rather than returning silently.
    assert_eq!(raise(), runtime::Raise::Coalesced);
    assert_eq!(b.preempt_pending(), preempt::INTERRUPT);
}

#[test]
fn unmasking_with_an_interrupt_queued_wakes_the_context() {
    let (rt, mut cpu) = setup();
    let mut a = ExecCtx::new(rt.clone(), 1);
    a.set_interrupts_masked(true);
    rt.raise_interrupt(runtime::GuestInterrupt {
        target: LOOP,
        args: vec![],
        convention: runtime::CallConvention::Cdecl,
        thread: None,
        coalesce: false,
        name: "vblank",
    });
    // Its bit is consumed at a safe point while it cannot deliver.
    rt.memory().set_u32(DATA, 1).unwrap();
    let t = Runner::default().run(&mut cpu, &mut a, LOOP);
    assert_eq!(t.kind, abi::STOP);
    assert_eq!((a.preempt_pending(), rt.pending_interrupts()), (0, 1));
    a.set_interrupts_masked(false);
    assert_eq!(a.preempt_pending(), preempt::INTERRUPT);
}

#[test]
fn objects_with_older_context_or_memory_layouts_are_rejected() {
    assert_eq!(runtime::cpu::ABI_VERSION, 4);
    unsafe extern "C" fn never(_: *mut CpuAbi, _: *mut ExecCtxOpaque, _: u32) -> TransferAbi {
        unreachable!()
    }
    let mut d = Dispatch::default();
    for version in [1, 2, 3] {
        // SAFETY: rejected before the handler could ever be called.
        assert!(unsafe { d.register_generated(LOOP, version, never) }.is_err());
        assert!(!d.has_generated(LOOP));
    }
}

/// What one context's slice looks like from outside: word bits, accesses
/// spent and the budget a counting module would see.
fn slice_state(ctx: &mut ExecCtx) -> (u32, u64, u64) {
    let exec = (ctx as *mut ExecCtx).cast::<ExecCtxOpaque>();
    // SAFETY: the context is live and nothing else uses it.
    let budget = unsafe { ffi::h2abi_v1_budget(exec) };
    (word_seen_by_c(ctx), ctx.slice_spent(), budget)
}

#[test]
fn charging_n_accesses_is_n_charged_accesses() {
    let (rt, _) = setup();
    for n in [0u64, 1, 2, 4, 5, 9] {
        // One context spends through the charged accessor, one at a time;
        // the other through the uncharged one, settling with one charge.
        let mut one = ExecCtx::new(rt.clone(), 1);
        let mut counted = ExecCtx::new(rt.clone(), 2);
        one.arm_preemption(5);
        counted.arm_preemption(5);
        assert_eq!(slice_state(&mut counted).2, 5);
        let mut b = [0u8; 4];
        for _ in 0..n {
            let e = (&mut one as *mut ExecCtx).cast::<ExecCtxOpaque>();
            let c = (&mut counted as *mut ExecCtx).cast::<ExecCtxOpaque>();
            // SAFETY: live contexts; the buffer is valid for 4 bytes.
            unsafe {
                assert_eq!(ffi::h2abi_v1_read(e, LOOP, DATA, 4, 1, b.as_mut_ptr()), 0);
                assert_eq!(ffi::h2abi_v1_read_counted(c, LOOP, DATA, 4, 1, b.as_mut_ptr()), 0);
            }
        }
        assert_eq!(counted.slice_spent(), 0, "the counted accessor spends nothing");
        let c = (&mut counted as *mut ExecCtx).cast::<ExecCtxOpaque>();
        // SAFETY: as above.
        unsafe { ffi::h2abi_v1_charge(c, n) };
        let (word, spent, budget) = slice_state(&mut counted);
        assert_eq!((word, spent, budget), slice_state(&mut one), "{n} accesses");
        assert_eq!(word & preempt::SLICE != 0, n >= 5, "{n} accesses");
        assert_eq!(budget, if n >= 5 { u64::MAX } else { 5 - n });
    }
    // Not armed, or armed for host requests only: nothing expires.
    let mut ctx = ExecCtx::new(rt.clone(), 3);
    assert_eq!(slice_state(&mut ctx), (0, 0, u64::MAX));
    ctx.arm_preemption(0);
    let e = (&mut ctx as *mut ExecCtx).cast::<ExecCtxOpaque>();
    // SAFETY: as above.
    unsafe { ffi::h2abi_v1_charge(e, 1000) };
    assert_eq!(slice_state(&mut ctx), (0, 1000, u64::MAX));
}

const BODY: u32 = 0x40_2000;
const CALLEE: u32 = 0x40_3000;
const AFTER: u32 = 0x40_4000;

type Words = Arc<std::sync::Mutex<Vec<u32>>>;

/// BODY waits on a guest call to CALLEE from an atomic continuation, as an
/// async hook body does, then jumps to AFTER, which returns to the harness.
/// CALLEE jumps to itself, one transfer a trip, noting the word at each
/// trip's start; `trip(n, ctx)` runs on the `n`th and says whether to
/// return.
fn atomic_body(trip: impl Fn(usize, &mut ExecCtx) -> bool + Send + Sync + 'static) -> (Arc<Runtime>, CpuAbi, Words) {
    let mut guest = Guest::new();
    guest.map_zeroed(0x40_0000, 0x1_0000, Permissions::RX).unwrap();
    guest.map_zeroed(0x10_0000, 0x1_0000, Permissions::RW).unwrap();
    guest.set_u32(0x11_0000 - 4, runtime::runner::HARNESS_EXIT).unwrap();
    let words: Words = Arc::default();
    let seen = words.clone();
    let mut dispatch = Dispatch::default();
    dispatch.register_override(BODY, "body", |cpu, ctx, _| {
        let rt = ctx.runtime().clone();
        ctx.call_guest_atomic(cpu, &mut rt.memory(), CALLEE, "body", |_, _| Ok(TransferAbi::jump(AFTER)))
    });
    dispatch.register_override(CALLEE, "callee", move |cpu, ctx, _| {
        let n = {
            let mut words = seen.lock().unwrap();
            words.push(ctx.leave_word());
            words.len()
        };
        if trip(n, ctx) {
            return ctx.memory().ret(cpu, 0);
        }
        Ok(TransferAbi::jump(CALLEE))
    });
    dispatch.register_override(AFTER, "after", |cpu, ctx, _| ctx.memory().ret(cpu, 0));
    let cpu = CpuAbi { esp: 0x11_0000 - 4, ..CpuAbi::default() };
    (Runtime::new(guest, dispatch), cpu, words)
}

/// The run stopped for the slice's end right after the body, and the next
/// slice carries on to the end.
fn ends_after_the_body(rt: &Runtime, cpu: &mut CpuAbi, ctx: &mut ExecCtx, t: TransferAbi) {
    assert_eq!((t.kind, t.event_id), (abi::STOP, 0));
    assert_eq!(ctx.take_preempted(), Some(TransferAbi::jump(AFTER)), "the slice ends right after the body");
    assert!(ctx.live_continuations().is_empty());
    assert_eq!(rt.preempt_pending(), 0, "the held reasons were taken");
    ctx.arm_preemption(10);
    let t = Runner::default().run_from(cpu, ctx, TransferAbi::jump(AFTER));
    assert_eq!(t.kind, abi::STOP);
    assert!(ctx.take_preempted().is_none());
    assert_eq!(cpu.eip, runtime::runner::HARNESS_EXIT);
}

#[test]
fn an_atomic_body_holds_the_slice_end_with_the_word_clear_and_ends_it_after() {
    // The guest call spends the slice on its first trip, the host asks for
    // a preemption on its second, and it returns on its fourth.
    let (rt, mut cpu, words) = atomic_body(|n, ctx| {
        if n == 1 {
            ctx.charge_accesses(10);
        }
        if n == 2 {
            ctx.runtime().request_preempt(preempt::REQUEST);
        }
        n == 4
    });
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    ctx.arm_preemption(10);
    let t = Runner::default().run(&mut cpu, &mut ctx, BODY);
    // Both waited for the body with the word clear.
    assert_eq!(*words.lock().unwrap(), [0, 0, 0, 0]);
    ends_after_the_body(&rt, &mut cpu, &mut ctx, t);
}

#[test]
fn a_body_that_spends_its_grace_comes_back_at_every_safe_point() {
    // Every trip spends a whole slice, as a spin on work only the host does
    // would: the first HOLD_GRACE expiries give it another budget with the
    // word clear; after the next, every trip finds the word set, so a
    // generated loop leaves at every header and spends transfers.
    let grace = preempt::HOLD_GRACE as usize;
    let trips = grace + 4;
    let (rt, mut cpu, words) = atomic_body(move |n, ctx| {
        ctx.charge_accesses(10);
        n == trips
    });
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    ctx.arm_preemption(10);
    let t = Runner::default().run(&mut cpu, &mut ctx, BODY);
    // Trips 1 to HOLD_GRACE + 1 start with the word clear; the expiry on
    // the last of them finds no grace left.
    let mut want = vec![0; grace + 1];
    want.resize(trips, preempt::SLICE);
    assert_eq!(*words.lock().unwrap(), want);
    ends_after_the_body(&rt, &mut cpu, &mut ctx, t);
}
