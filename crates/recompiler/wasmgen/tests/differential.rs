//! The wasm tier against the IR interpreter: every synthetic fixture of
//! emit's differential test (shared source, no game data, the same cases
//! the Cranelift tier's differential test runs) from the same random
//! states, ending the same way with the same CPU state and memory. The
//! module is validated with wasmparser and run by wasmi, its imports
//! served by emit's test-host callbacks (`tests/common`). Needs no clang,
//! no header and no game data.

#[path = "../../emit/tests/differential_harness/mod.rs"]
mod differential_harness;
mod common;

use std::collections::BTreeMap;

use differential_harness::*;
use emit::host::{CpuAbi, Ctx, FAULT, HARNESS_EXIT, HostEvent, RETURN, STOP};
use ir::IrFunction;

fn end_of(w: &mut common::Wasm, t: emit::host::TransferAbi) -> End {
    match t.kind {
        RETURN if t.target_pc == HARNESS_EXIT => End::Returned,
        FAULT | STOP => match w.event(t.event_id) {
            Some(HostEvent::Memory { pc, fault }) => End::Memory { pc, addr: fault.addr, write: fault.write },
            Some(HostEvent::Guest { pc, saved_eip, code, .. }) if t.kind == FAULT => End::Fault { pc, code, saved_eip },
            Some(HostEvent::Guest { pc, code, .. }) => End::Stop { pc, code },
            Some(HostEvent::Unsupported { pc, .. }) => End::Unsupported { pc },
            None => panic!("transfer without an event: {t:x?}"),
        },
        _ => End::Left(t.target_pc),
    }
}

/// How the fixtures run: the module's fast-memory path, and whether the
/// frame carries a view of the test memory.
#[derive(Clone, Copy, Debug)]
enum Mode {
    /// Built with fast memory, no view: every access through the helpers.
    NoView,
    /// Built with fast memory and a view: accesses in place where allowed.
    View,
    /// Built without fast memory.
    Helpers,
}

#[test]
fn wasm_matches_the_interpreter() {
    matches_the_interpreter(Mode::NoView);
}

#[test]
fn wasm_with_a_fast_memory_view_matches_the_interpreter() {
    let (fast, helpers) = matches_the_interpreter(Mode::View);
    assert!(fast > 0, "no access was made in place");
    eprintln!("in place {fast}, through the helpers {helpers}");
}

#[test]
fn wasm_without_fast_memory_matches_the_interpreter() {
    matches_the_interpreter(Mode::Helpers);
}

/// Accesses made in place and through the helpers over every run.
fn matches_the_interpreter(mode: Mode) -> (u64, u64) {
    let fixtures = fixtures();
    let funcs: Vec<(&str, IrFunction)> = fixtures
        .iter()
        .enumerate()
        .map(|(i, (n, body))| (*n, function(CODE_BASE + 0x1000 * i as u32, *body)))
        .collect();
    // The image's passes: with imprecise faults a memory fault's flags are
    // not compared with the interpreter's (`comparable`).
    let owners = emit::plan(funcs.iter().map(|(_, f)| f.clone()).collect());
    let imprecise = imprecise(&owners);
    let opts = wasmgen::Options { fast_memory: !matches!(mode, Mode::Helpers), ..Default::default() };
    let out = wasmgen::build(&owners, &opts).unwrap_or_else(|e| panic!("{e}"));
    wasmgen::validate(&out.bytes).unwrap_or_else(|e| panic!("invalid module: {e}"));
    eprintln!("wasm ({mode:?}): {} owners, {} bytes", owners.len(), out.bytes.len());
    let mut w = match mode {
        Mode::View => common::Wasm::with_view(&out.bytes, MEM_BASE, MEM_LEN as u32),
        _ => common::Wasm::new(&out.bytes),
    };
    let (mut fast, mut helpers) = (0, 0);

    let mut ends: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
    let mut failures = Vec::new();
    for (k, (fname, f)) in funcs.iter().enumerate() {
        let mut rng = Rng(0x4832_7265_636f_6d70 ^ (k as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        for s in 0..STATES {
            let (mut cpu, mut mem) = random_state(&mut rng);
            let mut abi = CpuAbi::from_interp(&cpu);
            let mut ctx = Ctx::new(mem.clone());
            ctx.tsc = cpu.tsc;
            w.set_ctx(ctx);
            let want = run_interp(f, &mut cpu, &mut mem);
            let t = w.run_entry(f.entry, &mut abi);
            let (f_n, h_n) = w.counts();
            fast += f_n;
            helpers += h_n;
            let got = end_of(&mut w, t);
            let kind = format!("{want:?}").split([' ', '(', '{']).next().unwrap().to_owned();
            *ends.entry(fname).or_default().entry(kind).or_default() += 1;
            let mut why = Vec::new();
            if got != want {
                why.push(format!("end: wasm {got:x?}, interpreter {want:x?}"));
            }
            let wc = ir::interp::Cpu { tsc: w.ctx().tsc, ..abi.to_interp() };
            if comparable(wc.clone(), &want, &cpu, imprecise) != cpu {
                why.push(format!("cpu:\n  wasm   {wc:x?}\n  interp {cpu:x?}"));
            }
            if let Some(i) = w.ctx().mem.bytes.iter().zip(&mem.bytes).position(|(a, b)| a != b) {
                why.push(format!("memory differs from the interpreter first at {:#x}", MEM_BASE + i as u32));
            }
            if !why.is_empty() {
                failures.push(format!("{fname} state {s}: {}", why.join("; ")));
            }
        }
    }
    eprintln!("outcomes: {ends:#?}");
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures.join("\n"));
    let all: std::collections::BTreeSet<&String> = ends.values().flat_map(|m| m.keys()).collect();
    for k in ["Returned", "Left", "Memory", "Fault", "Stop"] {
        assert!(all.contains(&k.to_string()), "no fixture ended with {k}: {ends:?}");
    }
    (fast, helpers)
}

/// A loop header polls the context's preempt word: set, the loop leaves
/// with JUMP/RESUME to its header and resumes there to the same end.
#[test]
fn a_set_preempt_word_leaves_at_the_loop_header_and_resumes() {
    use iced_x86::code_asm::*;
    let f = function(CODE_BASE, |a| {
        let mut top = a.create_label();
        a.mov(ecx, 5)?;
        a.set_label(&mut top)?;
        a.add(eax, 3)?;
        a.dec(ecx)?;
        a.jnz(top)?;
        a.ret()
    });
    let owners = emit::plan(vec![f.clone()]);
    assert!(!owners[0].loops.headers.is_empty(), "the fixture has a loop");
    let out = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap();
    wasmgen::validate(&out.bytes).unwrap();
    let mut w = common::Wasm::new(&out.bytes);
    let mut rng = Rng(7);
    let (mut cpu, mut mem) = random_state(&mut rng);
    let mut abi = CpuAbi::from_interp(&cpu);
    w.set_ctx(Ctx::new(mem.clone()));
    let want = run_interp(&f, &mut cpu, &mut mem);
    assert_eq!(want, End::Returned);

    // Preempted: the first header poll leaves.
    w.set_preempt(1);
    let start = emit::host::TransferAbi::new(emit::host::JUMP, emit::host::ENTRY, f.entry);
    let (t, calls) = w.run(&mut abi, start, 1);
    assert_eq!(calls, 1);
    assert_eq!((t.kind, t.route), (emit::host::JUMP, emit::host::RESUME), "{t:x?}");
    let header = t.target_pc;
    assert!(owners[0].loops.headers.contains(&header));
    w.set_preempt(0);
    let (t, _) = w.run(&mut abi, t, 100_000);
    assert_eq!(end_of(&mut w, t), End::Returned);
    assert_eq!(abi.to_interp().gpr, cpu.gpr);
}
