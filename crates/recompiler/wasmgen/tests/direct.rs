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
fn what_the_entry_table_does_not_hold_goes_through_the_runner() {
    let (mut w, _) = module(false);
    w.disable_direct();
    let (want, routed, want_cpu, _) = run(&mut w, 3);
    let (b, d) = (w.entry_index(B), w.entry_index(D));
    let live = every_function_live(&w);
    // B overridden (the thunk), D not live: A still runs C itself, and C
    // leaves its tail jump to D for the runner.
    w.enable_direct(1_000, 32, move |i| if i == b { common::THUNK } else if i == d { 0 } else { live(i) });
    let (got, calls, got_cpu, _) = run(&mut w, 3);
    assert_eq!((got, got_cpu), (want, want_cpu));
    // A, B and its return three times, then C (in A) hands D's jump up,
    // D, and its return into A.
    assert_eq!(calls, 1 + 6 + 1 + 1);
    assert_eq!(1_000 - w.direct_view().budget, (routed - calls) as u64);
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
    w.enable_direct(1_000, 32, live);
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
    // A target that is no function entry is the runner's.
    w.disable_direct();
    let (want, routed, want_cpu, _) = run_from(&mut w, G, 1);
    assert_eq!((want.kind, want.target_pc, routed), (CALL, B + 1, 1), "{want:x?}");
    w.enable_direct(1_000, 32, live(&functions));
    let (got, calls, got_cpu, _) = run_from(&mut w, G, 1);
    assert_eq!((got, calls, got_cpu), (want, 1, want_cpu));
    assert_eq!(w.direct_view().budget, 1_000);
}
