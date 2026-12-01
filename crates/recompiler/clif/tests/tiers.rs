//! Every tier against the others with guest memory in place: the IR
//! interpreter, the C tier and the Cranelift tier with the test host's
//! paged view, and the wasm tier with its frame's view, over every
//! synthetic fixture of emit's differential test from the same random
//! states. All four end the same way with the same CPU state and memory,
//! and the Cranelift and wasm tiers, which both translate the shared
//! access recipe (`lowering::fastmem::access`), make exactly the same
//! accesses in place and charge the same total. Needs `h2abi.h` and clang
//! for the C tier; wasmi runs the wasm module.

#[path = "../../emit/tests/common/mod.rs"]
mod common;
#[path = "../../emit/tests/differential_harness/mod.rs"]
mod differential_harness;
#[path = "../../wasmgen/tests/common/mod.rs"]
mod wasm;

use std::collections::BTreeMap;
use std::path::Path;

use differential_harness::*;
use emit::host::{CpuAbi, Ctx, FAULT, Generated, HARNESS_EXIT, HostEvent, RETURN, STOP, TransferAbi};
use ir::IrFunction;

fn build_clif(owners: &[emit::Owner], name: &str) -> Generated {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let dylib = dir.join(emit::compile::Arch::host().module_file_name());
    // SAFETY: this binary's only test; nothing reads the environment
    // concurrently.
    unsafe { std::env::set_var("H2_CLIF_VERIFY", "1") };
    let jobs = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    clif::build_dylib(owners, &dir, &dylib, jobs).unwrap_or_else(|e| panic!("{e}"));
    // SAFETY: linked just now from this crate's objects for this host.
    unsafe { Generated::load(&dylib) }.unwrap()
}

fn wasm_end(w: &mut wasm::Wasm, t: TransferAbi) -> End {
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

#[test]
fn every_tier_in_place_agrees_with_the_interpreter_and_each_other() {
    let name = "tiers_in_place";
    let Some(header) = common::abi_header() else {
        common::skip(name, "needs h2abi.h (H2ABI_HEADER)");
        return;
    };
    let fixtures = fixtures();
    let funcs: Vec<(&str, IrFunction)> = fixtures
        .iter()
        .enumerate()
        .map(|(i, (n, body))| (*n, function(CODE_BASE + 0x1000 * i as u32, *body)))
        .collect();
    let owners = emit::plan(funcs.iter().map(|(_, f)| f.clone()).collect());
    let imprecise = imprecise(&owners);
    let c = common::build(&owners, &header, &format!("{name}-c"));
    let cl = build_clif(&owners, &format!("{name}-clif"));
    let out = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap_or_else(|e| panic!("{e}"));
    let mut w = wasm::Wasm::with_view(&out.bytes, MEM_BASE, MEM_LEN as u32);

    let mut failures = Vec::new();
    let mut ends: BTreeMap<String, usize> = BTreeMap::new();
    let (mut clif_inline, mut wasm_inline) = (0u64, 0u64);
    for (k, (fname, f)) in funcs.iter().enumerate() {
        let mut rng = Rng(0x4832_7265_636f_6d70 ^ (k as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        for s in 0..STATES {
            let (mut cpu, mut mem) = random_state(&mut rng);
            let start = CpuAbi::from_interp(&cpu);
            let fresh = |mem: &ir::interp::FlatMemory| {
                let mut x = Ctx::new(mem.clone());
                x.tsc = cpu.tsc;
                x
            };
            let (mut c_abi, mut c_ctx) = (start, fresh(&mem));
            let (mut k_abi, mut k_ctx) = (start, fresh(&mem));
            c_ctx.use_paged_view();
            k_ctx.use_paged_view();
            let mut w_abi = start;
            w.set_ctx(fresh(&mem));

            let want = run_interp(f, &mut cpu, &mut mem);
            let c_end = run_c(&c, f.entry, &mut c_abi, &mut c_ctx);
            let k_end = run_c(&cl, f.entry, &mut k_abi, &mut k_ctx);
            let t = w.run_entry(f.entry, &mut w_abi);
            let (w_fast, _) = w.counts();
            let w_end = wasm_end(&mut w, t);
            let kind = format!("{want:?}").split([' ', '(', '{']).next().unwrap().to_owned();
            *ends.entry(kind).or_default() += 1;

            let mut why = Vec::new();
            for (tier, end) in [("C", &c_end), ("clif", &k_end), ("wasm", &w_end)] {
                if *end != want {
                    why.push(format!("end: {tier} {end:x?}, interpreter {want:x?}"));
                }
            }
            let cc = ir::interp::Cpu { tsc: c_ctx.tsc, ..c_abi.to_interp() };
            let kc = ir::interp::Cpu { tsc: k_ctx.tsc, ..k_abi.to_interp() };
            let wc = ir::interp::Cpu { tsc: w.ctx().tsc, ..w_abi.to_interp() };
            for (tier, got) in [("C", &cc), ("clif", &kc), ("wasm", &wc)] {
                if comparable(got.clone(), &want, &cpu, imprecise) != cpu {
                    why.push(format!("cpu:\n  {tier} {got:x?}\n  interp {cpu:x?}"));
                }
            }
            if kc != cc {
                why.push(format!("cpu:\n  clif {kc:x?}\n  C    {cc:x?}"));
            }
            for (tier, bytes) in [("C", &c_ctx.mem.bytes), ("clif", &k_ctx.mem.bytes), ("wasm", &w.ctx().mem.bytes)] {
                if *bytes != mem.bytes {
                    why.push(format!("{tier} memory differs from the interpreter"));
                }
            }
            // The two tiers on the shared recipe decide every access alike.
            let k_fast = k_ctx.inline_accesses();
            if k_fast != w_fast {
                why.push(format!("accesses in place: clif {k_fast}, wasm {w_fast}"));
            }
            if k_ctx.charged != c_ctx.charged || w.ctx().charged != k_ctx.charged {
                why.push(format!("charged: C {}, clif {}, wasm {}", c_ctx.charged, k_ctx.charged, w.ctx().charged));
            }
            clif_inline += k_fast;
            wasm_inline += w_fast;
            if !why.is_empty() {
                failures.push(format!("{fname} state {s}: {}", why.join("; ")));
            }
        }
    }
    eprintln!("outcomes: {ends:?}; in place: clif {clif_inline}, wasm {wasm_inline}");
    assert!(clif_inline > 0, "no access was made in place");
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures.join("\n"));
}
