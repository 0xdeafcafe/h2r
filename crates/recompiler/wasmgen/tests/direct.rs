//! Direct calls between the handlers of one module (`wasmgen_abi::direct`):
//! a run with them on ends exactly as the run through the runner does, in
//! fewer handler calls, and the calls it did not make are the transfers it
//! took from the budget. Each condition that keeps a call with the runner
//! is held to it. wasmi runs the module (`tests/common`).

#[path = "../../emit/tests/differential_harness/mod.rs"]
mod differential_harness;
mod common;

use differential_harness::*;
use emit::host::{CALL, CpuAbi, Ctx, ENTRY, HARNESS_EXIT, JUMP, RETURN, TransferAbi};
use iced_x86::code_asm::*;
use ir::{Control, IrFunction};

const A: u32 = CODE_BASE;
const B: u32 = CODE_BASE + 0x1000;
const C: u32 = CODE_BASE + 0x2000;
const D: u32 = CODE_BASE + 0x3000;
/// A function outside the module.
const OUTSIDE: u32 = 0x0090_0000;

/// A calls B three times in a loop (each continuation inside the loop's
/// body), then C, then returns; C tail-jumps to D; D returns. With
/// `outside`, B first calls a function the module does not have.
fn functions(outside: bool) -> Vec<IrFunction> {
    let a = function(A, |a| {
        let mut top = a.create_label();
        a.mov(ecx, 3)?;
        a.set_label(&mut top)?;
        a.push(ecx)?;
        a.call(B as u64)?;
        a.pop(ecx)?;
        a.add(eax, ecx)?;
        a.dec(ecx)?;
        a.jnz(top)?;
        a.call(C as u64)?;
        a.add(eax, 1)?;
        a.ret()
    });
    fn b_body(a: &mut CodeAssembler) -> Result<(), IcedError> {
        a.add(eax, 7)?;
        a.push(ebx)?;
        a.mov(ebx, 0x55)?;
        a.add(eax, ebx)?;
        a.pop(ebx)?;
        a.ret()
    }
    let b = if outside {
        function(B, |a| {
            a.call(OUTSIDE as u64)?;
            b_body(a)
        })
    } else {
        function(B, b_body)
    };
    // The harness lowers every jump as local, to a block of the function:
    // this one becomes the tail jump to D.
    let mut c = function(C, |a| {
        let mut next = a.create_label();
        a.imul_3(eax, eax, 3)?;
        a.jmp(next)?;
        a.set_label(&mut next)?;
        a.ret()
    });
    for insn in c.blocks.values_mut().flat_map(|b| b.insns.iter_mut()) {
        if let Control::Jump { target, tail, .. } = &mut insn.control {
            *target = ir::Target::Direct(D);
            *tail = true;
        }
    }
    let d = function(D, |a| {
        a.xor(eax, 0x1234)?;
        a.ret()
    });
    vec![a, b, c, d]
}

fn module(outside: bool) -> (common::Wasm, Vec<emit::Owner>) {
    let owners = emit::plan(functions(outside));
    let out = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap_or_else(|e| panic!("{e}"));
    wasmgen::validate(&out.bytes).unwrap_or_else(|e| panic!("invalid module: {e}"));
    (common::Wasm::new(&out.bytes), owners)
}

/// One run from A on a fresh state: its last transfer, the handler calls
/// and the final CPU.
fn run(w: &mut common::Wasm, seed: u64) -> (TransferAbi, usize, CpuAbi, Vec<u8>) {
    let (cpu, mem) = random_state(&mut Rng(seed));
    let mut abi = CpuAbi::from_interp(&cpu);
    w.set_ctx(Ctx::new(mem));
    let (t, calls) = w.run(&mut abi, TransferAbi::new(JUMP, ENTRY, A), 1000);
    let bytes = w.ctx().mem.bytes.clone();
    (t, calls, abi, bytes)
}

fn every_function_live(w: &common::Wasm) -> impl Fn(u32) -> u32 + use<> {
    let functions: Vec<u32> = [A, B, C, D].iter().map(|&f| w.entry_index(f)).collect();
    move |i| if functions.contains(&i) { 0x100 + i } else { 0 }
}

#[test]
fn a_direct_run_ends_as_the_runners_in_fewer_handler_calls() {
    let (mut w, owners) = module(false);
    for o in &owners {
        assert_eq!(o.func.entry == A, !o.resumes.is_empty(), "only A's continuations are resumes");
    }
    for seed in 1..=8 {
        w.disable_direct();
        let (want, routed, want_cpu, want_mem) = run(&mut w, seed);
        assert_eq!((want.kind, want.target_pc), (RETURN, HARNESS_EXIT), "{want:x?}");
        // A, three B and their returns into A, C, D, the return into A.
        assert_eq!(routed, 10);

        let live = every_function_live(&w);
        w.enable_direct(1_000, 32, live);
        let (got, calls, got_cpu, got_mem) = run(&mut w, seed);
        assert_eq!(got, want);
        assert_eq!(got_cpu, want_cpu, "seed {seed}");
        assert!(got_mem == want_mem, "seed {seed}: memory differs");
        assert_eq!(calls, 1, "A runs B, C and D itself");
        let v = w.direct_view();
        assert_eq!(1_000 - v.budget, (routed - calls) as u64, "a transfer taken for each one the runner did not make");
        assert_eq!(w.handed, 0, "nothing handed up");
    }
}

#[test]
fn an_overridden_entry_runs_in_place_through_the_thunk_and_a_dead_one_goes_through_the_runner() {
    let (mut w, _) = module(false);
    // B overridden: a Rust handler at B, which the runner runs too.
    w.set_host(B, common::host_add);
    w.disable_direct();
    let (want, _, want_cpu, _) = run(&mut w, 3);
    let routed = w.trips;
    // A, B (the host) and the return into A three times, C, D, the return
    // into A.
    assert_eq!(routed, 1 + 6 + 1 + 1 + 1);
    let (b, d) = (w.entry_index(B), w.entry_index(D));
    let live = every_function_live(&w);
    // B the thunk, D not live: A runs B's host function in place through
    // the thunk and C itself, and C leaves its tail jump to D for the
    // runner.
    w.enable_direct(1_000, 32, move |i| if i == b { common::THUNK } else if i == d { 0 } else { live(i) });
    w.store.data_mut().thunks = 0;
    let (got, _, got_cpu, _) = run(&mut w, 3);
    assert_eq!((got, got_cpu), (want, want_cpu));
    // A (B three times and C in place) hands D's jump up, D, and its
    // return into A.
    assert_eq!(w.trips, 3);
    assert_eq!(w.store.data().thunks, 3, "each call of B through the thunk");
    assert_eq!(1_000 - w.direct_view().budget, (routed - w.trips) as u64);
    assert_eq!(w.handed, 1, "C's frame, handed up with its jump");
}

#[test]
fn a_set_word_no_budget_or_no_room_keeps_every_call_with_the_runner() {
    let (mut w, _) = module(false);
    w.disable_direct();
    let (want, routed, want_cpu, _) = run(&mut w, 5);
    for (word, budget, cap) in [(abi_irq_queued(), 1_000, 32), (4, 1_000, 32), (0, 0, 32), (0, 1_000, 0)] {
        let live = every_function_live(&w);
        w.enable_direct(budget, cap, live);
        w.set_preempt(word);
        let (got, calls, got_cpu, _) = run(&mut w, 5);
        // A queued interrupt alone does not end the loop's trips: the
        // header's poll masks it out, so the runs match call for call.
        assert_eq!((got, got_cpu), (want, want_cpu), "word {word} budget {budget} cap {cap}");
        if word != 4 {
            assert_eq!(calls, routed, "word {word} budget {budget} cap {cap}");
        }
        assert_eq!(w.direct_view().budget, budget);
        w.set_preempt(0);
    }
}

fn abi_irq_queued() -> u32 {
    wasmgen_abi::IRQ_QUEUED
}

#[test]
fn a_call_the_callee_does_not_return_from_is_handed_up_with_its_frame() {
    let (mut w, _) = module(true);
    let live = every_function_live(&w);
    // B's call to OUTSIDE is a direct call no more: no room for it.
    w.enable_direct(1_000, 1, live);
    let (cpu, mem) = random_state(&mut Rng(9));
    let mut abi = CpuAbi::from_interp(&cpu);
    w.set_ctx(Ctx::new(mem));
    let stack = abi.gpr[4];
    // One handler call: A enters B directly, which leaves for OUTSIDE.
    w.disable_direct_bookkeeping();
    let (t, calls) = w.run(&mut abi, TransferAbi::new(JUMP, ENTRY, A), 1);
    assert_eq!(calls, 1);
    assert_eq!((t.kind, t.target_pc), (CALL, OUTSIDE), "{t:x?}");
    let v = w.direct_view();
    assert_eq!(v.depth, 1);
    // A pushed ECX, then the return address: the slot is 8 below entry.
    let cont = v.frames[0][2];
    assert_eq!(v.frames[0], [CALL, B, cont, stack - 8]);
    assert!(w.resumes.contains_key(&cont), "the continuation is A's resume");
    assert_eq!(v.budget, 999);
    // B's own call is in the transfer, from B's state: its return slot is
    // below A's.
    assert_eq!(abi.gpr[4], stack - 12);
    assert_eq!(w.store.data().thunks, 0);
}

/// A target with no function entry (here, nothing this host can run) goes
/// to the host-call thunk after the enter test, with its frame recorded;
/// the thunk hands what it could not take up past the frames, as the
/// runner would have stopped with it.
#[test]
fn a_call_to_no_entry_goes_through_the_thunk() {
    let (mut w, _) = module(true);
    let live = every_function_live(&w);
    w.enable_direct(1_000, 32, live);
    let (cpu, mem) = random_state(&mut Rng(9));
    let mut abi = CpuAbi::from_interp(&cpu);
    w.set_ctx(Ctx::new(mem));
    w.disable_direct_bookkeeping();
    w.store.data_mut().thunks = 0;
    w.store.data_mut().thunk_handed = 0;
    let (t, calls) = w.run(&mut abi, TransferAbi::new(JUMP, ENTRY, A), 1);
    assert_eq!(calls, 1);
    assert_eq!((t.kind, t.target_pc), (CALL, OUTSIDE), "{t:x?}");
    assert_eq!(w.store.data().thunks, 1);
    assert_eq!(w.store.data().thunk_handed, 2, "A's call of B and B's of OUTSIDE");
    let v = w.direct_view();
    assert_eq!((v.depth, v.budget), (0, 998));
}

const E: u32 = CODE_BASE + 0x4000;
const F: u32 = CODE_BASE + 0x5000;
const G: u32 = CODE_BASE + 0x6000;

/// The same functions, and E, which calls B and then F through EDX; F
/// jumps to D through EDX; G calls into the middle of B through EDX.
fn indirect_module() -> common::Wasm {
    let mut all = functions(false);
    all.push(function(E, |a| {
        a.mov(edx, B)?;
        a.call(edx)?;
        a.mov(edx, F)?;
        a.call(edx)?;
        a.ret()
    }));
    all.push(function(F, |a| {
        a.imul_3(eax, eax, 5)?;
        a.mov(edx, D)?;
        a.jmp(edx)
    }));
    all.push(function(G, |a| {
        a.mov(edx, B + 1)?;
        a.call(edx)?;
        a.ret()
    }));
    let owners = emit::plan(all);
    let out = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap_or_else(|e| panic!("{e}"));
    wasmgen::validate(&out.bytes).unwrap_or_else(|e| panic!("invalid module: {e}"));
    common::Wasm::new(&out.bytes)
}

fn run_from(w: &mut common::Wasm, entry: u32, seed: u64) -> (TransferAbi, usize, CpuAbi, Vec<u8>) {
    let (cpu, mem) = random_state(&mut Rng(seed));
    let mut abi = CpuAbi::from_interp(&cpu);
    w.set_ctx(Ctx::new(mem));
    let (t, calls) = w.run(&mut abi, TransferAbi::new(JUMP, ENTRY, entry), 1000);
    let bytes = w.ctx().mem.bytes.clone();
    (t, calls, abi, bytes)
}

#[test]
fn indirect_calls_and_jumps_find_their_target_among_the_entries() {
    let mut w = indirect_module();
    let functions: Vec<u32> = [A, B, C, D, E, F, G].iter().map(|&f| w.entry_index(f)).collect();
    let live = |functions: &Vec<u32>| {
        let functions = functions.clone();
        move |i| if functions.contains(&i) { 0x100 + i } else { 0 }
    };
    for seed in 1..=4 {
        w.disable_direct();
        let (want, routed, want_cpu, want_mem) = run_from(&mut w, E, seed);
        assert_eq!((want.kind, want.target_pc), (RETURN, HARNESS_EXIT), "{want:x?}");
        // E, B, back into E, F, D, back into E.
        assert_eq!(routed, 6);
        w.enable_direct(1_000, 32, live(&functions));
        let (got, calls, got_cpu, got_mem) = run_from(&mut w, E, seed);
        assert_eq!((got, got_cpu), (want, want_cpu), "seed {seed}");
        assert!(got_mem == want_mem, "seed {seed}: memory differs");
        assert_eq!(calls, 1, "E runs B, F and D itself");
        assert_eq!(1_000 - w.direct_view().budget, 5);
        assert_eq!(w.handed, 0);
    }
    // A target that is no function entry is the thunk's, which hands up
    // what this host cannot run, as the runner stops with it.
    w.disable_direct();
    let (want, routed, want_cpu, _) = run_from(&mut w, G, 1);
    assert_eq!((want.kind, want.target_pc, routed), (CALL, B + 1, 1), "{want:x?}");
    w.enable_direct(1_000, 32, live(&functions));
    w.store.data_mut().thunks = 0;
    let (got, calls, got_cpu, _) = run_from(&mut w, G, 1);
    assert_eq!((got, calls, got_cpu), (want, 1, want_cpu));
    assert_eq!(w.store.data().thunks, 1);
    assert_eq!(w.direct_view().budget, 999);
}

const H: u32 = CODE_BASE;
const I: u32 = CODE_BASE + 0x1000;
const J: u32 = CODE_BASE + 0x2000;
const K: u32 = CODE_BASE + 0x3000;
/// EBX's page is plain RAM in the view; ESI's has no permission bit, as
/// the runtime leaves a trapped or journalled page.
const FAST_AT: u32 = MEM_BASE + 0x1010;
const SLOW_AT: u32 = MEM_BASE + 0x2020;

/// H calls I three times in a loop, then J; J tail-jumps to K. I and K
/// load and store through EBX (in place) and ESI (through the helpers).
fn memory_functions() -> Vec<IrFunction> {
    let h = function(H, |a| {
        let mut top = a.create_label();
        a.mov(ecx, 3)?;
        a.set_label(&mut top)?;
        a.push(ecx)?;
        a.call(I as u64)?;
        a.pop(ecx)?;
        a.dec(ecx)?;
        a.jnz(top)?;
        a.call(J as u64)?;
        a.add(eax, 1)?;
        a.ret()
    });
    let i = function(I, |a| {
        a.mov(eax, dword_ptr(ebx))?;
        a.add(eax, ecx)?;
        a.mov(dword_ptr(ebx), eax)?;
        a.mov(edx, dword_ptr(esi))?;
        a.add(edx, eax)?;
        a.mov(dword_ptr(esi + 4), edx)?;
        a.ret()
    });
    let mut j = function(J, |a| {
        let mut next = a.create_label();
        a.imul_3(eax, eax, 3)?;
        a.jmp(next)?;
        a.set_label(&mut next)?;
        a.ret()
    });
    for insn in j.blocks.values_mut().flat_map(|b| b.insns.iter_mut()) {
        if let Control::Jump { target, tail, .. } = &mut insn.control {
            *target = ir::Target::Direct(K);
            *tail = true;
        }
    }
    let k = function(K, |a| {
        a.mov(dword_ptr(ebx + 8), eax)?;
        a.mov(eax, dword_ptr(esi + 8))?;
        a.ret()
    });
    vec![h, i, j, k]
}

/// One run from H: its end, handler calls, CPU, memory and (in place,
/// through the helpers) access counts.
struct MemRun {
    end: TransferAbi,
    calls: usize,
    cpu: CpuAbi,
    mem: Vec<u8>,
    counts: (u64, u64),
}

fn run_memory(w: &mut common::Wasm, seed: u64, slice: Option<u64>) -> MemRun {
    let (mut cpu, mem) = random_state(&mut Rng(seed));
    (cpu.gpr[3], cpu.gpr[6]) = (FAST_AT, SLOW_AT);
    let mut abi = CpuAbi::from_interp(&cpu);
    let mut ctx = Ctx::new(mem);
    ctx.slice = slice;
    w.set_ctx(ctx);
    w.reset_counts();
    w.set_preempt(0);
    let (end, calls) = w.run(&mut abi, TransferAbi::new(JUMP, ENTRY, H), 1000);
    let mem = w.ctx().mem.bytes.clone();
    MemRun { end, calls, cpu: abi, mem, counts: w.counts() }
}

fn live_functions(w: &common::Wasm, list: &[u32]) -> impl Fn(u32) -> u32 + use<> {
    let functions: Vec<u32> = list.iter().map(|&f| w.entry_index(f)).collect();
    move |i| if functions.contains(&i) { 0x100 + i } else { 0 }
}

/// Direct calls and in-place accesses together: callees entered in place
/// read the view their caller was given, so a direct run with the view
/// ends as the runner's and the helper-only module's do, with the same
/// accesses charged, the stores in place marking the same dirty pages and
/// the trapped page's accesses still the helpers'. A slice that expires
/// on an access in place stops the direct calls (the word is no longer 0)
/// and the chain is handed up, ending the same.
#[test]
fn direct_callees_make_their_accesses_through_the_callers_view() {
    let owners = emit::plan(memory_functions());
    let fast = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap_or_else(|e| panic!("{e}"));
    wasmgen::validate(&fast.bytes).unwrap();
    let slow = wasmgen::build(&owners, &wasmgen::Options { fast_memory: false, ..Default::default() }).unwrap();
    wasmgen::validate(&slow.bytes).unwrap();
    let mut helpers = common::Wasm::new(&slow.bytes);
    let mut view = common::Wasm::with_view(&fast.bytes, MEM_BASE, MEM_LEN as u32);
    view.set_page(SLOW_AT >> 12, (SLOW_AT - MEM_BASE) & !0xfff, 0);
    view.set_watching(true);
    let all = [H, I, J, K];
    for seed in 1..=6 {
        helpers.disable_direct();
        let want = run_memory(&mut helpers, seed, None);
        assert_eq!((want.end.kind, want.end.target_pc), (RETURN, HARNESS_EXIT), "{:x?}", want.end);
        // H, three I and their returns into H, J, K, the return into H.
        assert_eq!(want.calls, 10);
        assert_eq!(want.counts.0, 0);
        let total = want.counts.1;

        let l = live_functions(&helpers, &all);
        helpers.enable_direct(1_000, 32, l);
        let direct_helpers = run_memory(&mut helpers, seed, None);

        view.disable_direct();
        view.clear_dirty();
        let routed = run_memory(&mut view, seed, None);
        let routed_dirty = view.dirty();

        let l = live_functions(&view, &all);
        view.enable_direct(1_000, 32, l);
        view.clear_dirty();
        let direct = run_memory(&mut view, seed, None);
        assert_eq!(view.dirty(), routed_dirty, "seed {seed}: the same pages marked");
        assert_ne!(routed_dirty.2, 0, "seed {seed}: the stores in place marked their page");

        for (how, r) in [("direct, helpers", &direct_helpers), ("runner, view", &routed), ("direct, view", &direct)] {
            assert_eq!((r.end, r.cpu), (want.end, want.cpu), "seed {seed}: {how}");
            assert!(r.mem == want.mem, "seed {seed}: {how}: memory differs");
            assert_eq!(r.counts.0 + r.counts.1, total, "seed {seed}: {how}: charged accesses");
        }
        assert_eq!((direct_helpers.calls, direct.calls, routed.calls), (1, 1, 10), "seed {seed}");
        // ESI's accesses: two in each I, one in K.
        assert_eq!(direct.counts.1, 7, "seed {seed}: the trapped page's accesses through the helpers");
        assert_eq!(direct.counts, routed.counts, "seed {seed}");
        assert_eq!(view.handed, 0);

        // A slice that runs out on an access in place, part way through.
        let l = live_functions(&view, &all);
        view.enable_direct(1_000, 32, l);
        let cut = run_memory(&mut view, seed, Some(direct.counts.0 / 2));
        assert_eq!((cut.end, cut.cpu), (want.end, want.cpu), "seed {seed}: slice");
        assert!(cut.mem == want.mem, "seed {seed}: slice: memory differs");
        assert_eq!(cut.counts.0 + cut.counts.1, total, "seed {seed}: slice: charged accesses");
        assert_ne!(view.preempt() & wasmgen_abi::fastmem::SLICE, 0, "seed {seed}: the slice expired");
        assert!(cut.calls > 1, "seed {seed}: the runner took over");
        assert!(view.handed > 0, "seed {seed}: the chain was handed up");
        assert_eq!(1_000 - view.direct_view().budget, (want.calls - cut.calls) as u64, "seed {seed}");
    }
}

/// A function at `X` calling the host function at `OUTSIDE` through EDX
/// and directly, then tail-jumping to it through EDX: three host calls,
/// the last one's return the run's.
const X: u32 = CODE_BASE + 0x7000;

fn host_module() -> common::Wasm {
    let mut all = functions(true);
    all.push(function(X, |a| {
        a.mov(edx, OUTSIDE)?;
        a.call(edx)?;
        a.call(OUTSIDE as u64)?;
        a.add(eax, 2)?;
        a.mov(edx, OUTSIDE)?;
        a.jmp(edx)
    }));
    let owners = emit::plan(all);
    let out = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap_or_else(|e| panic!("{e}"));
    wasmgen::validate(&out.bytes).unwrap_or_else(|e| panic!("invalid module: {e}"));
    let mut w = common::Wasm::new(&out.bytes);
    w.set_host(OUTSIDE, common::host_add);
    w
}

/// Host calls in place: a call to a host function (a kernel import, an
/// override), static, through a register or as a tail jump, runs through
/// the thunk inside the module, so the chain of callers is not handed up
/// and their returns stay in the module. The run ends as the runner's,
/// in one trip instead of many, the transfers it did not route taken
/// from the budget.
#[test]
fn host_calls_run_in_place_and_end_as_the_runners() {
    let mut w = host_module();
    let all: Vec<u32> = [A, B, C, D, X].iter().map(|&f| w.entry_index(f)).collect();
    let live = move |i| if all.contains(&i) { 0x100 + i } else { 0 };
    for (entry, want_trips, want_thunks) in [(A, 16, 3), (X, 6, 3)] {
        for seed in 1..=4 {
            w.disable_direct();
            let (want, _, want_cpu, want_mem) = run_from(&mut w, entry, seed);
            assert_eq!((want.kind, want.target_pc), (RETURN, HARNESS_EXIT), "{want:x?}");
            let routed = w.trips;
            assert_eq!(routed, want_trips, "{entry:#x}");
            w.enable_direct(1_000, 32, live.clone());
            w.store.data_mut().thunks = 0;
            let (got, _, got_cpu, got_mem) = run_from(&mut w, entry, seed);
            assert_eq!((got, got_cpu), (want, want_cpu), "{entry:#x} seed {seed}");
            assert!(got_mem == want_mem, "{entry:#x} seed {seed}: memory differs");
            assert_eq!(w.trips, 1, "{entry:#x}: one trip through the runner");
            assert_eq!(w.store.data().thunks, want_thunks);
            assert_eq!(1_000 - w.direct_view().budget, (routed - 1) as u64);
        }
    }
}

/// Each condition that keeps a direct call with the runner keeps a host
/// call there too: a set word, no budget, no room. The run is the
/// runner's, trip for trip, and the thunk never runs.
#[test]
fn a_set_word_no_budget_or_no_room_keeps_host_calls_with_the_runner() {
    let mut w = host_module();
    w.disable_direct();
    let (want, _, want_cpu, _) = run_from(&mut w, X, 2);
    let routed = w.trips;
    let all: Vec<u32> = [A, B, C, D, X].iter().map(|&f| w.entry_index(f)).collect();
    for (word, budget, cap) in [(abi_irq_queued(), 1_000, 32), (0, 0, 32), (0, 1_000, 0)] {
        let all = all.clone();
        w.enable_direct(budget, cap, move |i| if all.contains(&i) { 0x100 + i } else { 0 });
        w.set_preempt(word);
        w.store.data_mut().thunks = 0;
        let (got, _, got_cpu, _) = run_from(&mut w, X, 2);
        assert_eq!((got, got_cpu), (want, want_cpu), "word {word} budget {budget} cap {cap}");
        assert_eq!(w.trips, routed, "word {word} budget {budget} cap {cap}");
        assert_eq!(w.store.data().thunks, 0);
        w.set_preempt(0);
    }
}

/// A host function that stops (a blocking call): the thunk hands the
/// stop up past every frame, and the run ends with it as the runner's.
#[test]
fn a_host_call_that_stops_is_handed_up() {
    fn blocks(cpu: &mut CpuAbi, _: &mut Ctx) -> TransferAbi {
        cpu.gpr[0] ^= 0x5a5a;
        TransferAbi::new(emit::host::STOP, ENTRY, 0)
    }
    let mut w = host_module();
    w.set_host(OUTSIDE, blocks);
    w.disable_direct();
    let (want, _, want_cpu, _) = run_from(&mut w, A, 6);
    assert_eq!(want.kind, emit::host::STOP);
    let all: Vec<u32> = [A, B, C, D, X].iter().map(|&f| w.entry_index(f)).collect();
    w.enable_direct(1_000, 32, move |i| if all.contains(&i) { 0x100 + i } else { 0 });
    w.store.data_mut().thunk_handed = 0;
    let (got, _, got_cpu, _) = run_from(&mut w, A, 6);
    assert_eq!((got, got_cpu), (want, want_cpu));
    assert_eq!(w.trips, 1);
    assert_eq!(w.store.data().thunk_handed, 2, "A's call of B and B's of OUTSIDE, past the thunk");
    assert_eq!(w.direct_view().depth, 0);
}

/// A host function that spends one access of the slice, as a Rust handler
/// charges what it reads, then returns as `host_add` does.
fn host_charged(cpu: &mut CpuAbi, ctx: &mut Ctx) -> TransferAbi {
    ctx.charged += 1;
    if let Some(left) = ctx.slice.filter(|&l| l > 0) {
        if left == 1 {
            ctx.slice = Some(0);
            ctx.preempt.fetch_or(wasmgen_abi::fastmem::SLICE, std::sync::atomic::Ordering::Relaxed);
        } else {
            ctx.slice = Some(left - 1);
        }
    }
    common::host_add(cpu, ctx)
}

/// The guest's clock is exact with host calls in place: for a slice that
/// ends at every access of the run in turn (in place, through the
/// helpers or in a host function), the runner stops at the same
/// transfers with the same CPU, and the run ends the same, with and
/// without direct calls and host calls in place.
#[test]
fn a_slice_ending_at_every_access_stops_where_the_runners_does() {
    let mut fns = memory_functions();
    // I calls the host function first.
    fns[1] = function(I, |a| {
        a.call(OUTSIDE as u64)?;
        a.mov(eax, dword_ptr(ebx))?;
        a.add(eax, ecx)?;
        a.mov(dword_ptr(ebx), eax)?;
        a.mov(edx, dword_ptr(esi))?;
        a.add(edx, eax)?;
        a.mov(dword_ptr(esi + 4), edx)?;
        a.ret()
    });
    let owners = emit::plan(fns);
    let fast = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap_or_else(|e| panic!("{e}"));
    let mut w = common::Wasm::with_view(&fast.bytes, MEM_BASE, MEM_LEN as u32);
    w.set_page(SLOW_AT >> 12, (SLOW_AT - MEM_BASE) & !0xfff, 0);
    w.set_host(OUTSIDE, host_charged);
    w.preempt_stops = true;
    let all = [H, I, J, K];
    let seed = 3;
    w.disable_direct();
    let whole = run_memory(&mut w, seed, None);
    assert_eq!((whole.end.kind, whole.end.target_pc), (RETURN, HARNESS_EXIT), "{:x?}", whole.end);
    let total = whole.counts.0 + whole.counts.1;
    assert!(total > 20, "{total} accesses");
    let mut stopped = 0;
    for k in 1..=total {
        w.disable_direct();
        let want = run_memory(&mut w, seed, Some(k));
        let want_stops = w.stops.clone();
        // The last accesses are the final return's: the run ends before a
        // safe point sees the bit.
        assert!(want_stops.len() <= 1, "slice {k}: at most one stop");
        stopped += want_stops.len();
        let l = live_functions(&w, &all);
        w.enable_direct(1_000, 32, l);
        let got = run_memory(&mut w, seed, Some(k));
        assert_eq!(w.stops.len(), want_stops.len(), "slice {k}");
        for (g, s) in w.stops.iter().zip(&want_stops) {
            assert_eq!(g.0, s.0, "slice {k}: the transfer it stops with");
            assert_eq!(g.1, s.1, "slice {k}: the CPU it stops with");
        }
        assert_eq!((got.end, got.cpu), (want.end, want.cpu), "slice {k}");
        assert!(got.mem == want.mem, "slice {k}: memory differs");
        assert_eq!(got.counts.0 + got.counts.1, want.counts.0 + want.counts.1, "slice {k}: charged");
        assert_eq!((got.end, got.cpu), (whole.end, whole.cpu), "slice {k}: the run ends as the whole one");
    }
    assert!(stopped as u64 + 3 >= total, "{stopped} of {total} slices stopped the run");
}
