//! Every tier against the others with guest memory in place: the IR
//! interpreter, the C tier and the Cranelift tier with the test host's
//! paged view, and the wasm tier with its frame's view, over every
//! synthetic fixture of emit's differential test from the same random
//! states. All four end the same way with the same CPU state and memory,
//! and the Cranelift and wasm tiers, which both translate the shared
//! access recipe (`lowering::fastmem::access`), make exactly the same
//! accesses in place and charge the same total. The wasm tier runs again
//! without the shared SSE recipes (`lowering::sse`) and must end the same
//! way having called the SSE helper more often. Needs `h2abi.h` and clang
//! for the C tier; wasmi runs the wasm modules.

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
    let helpers_only = wasmgen::Options { fast_sse: false, ..Default::default() };
    let out0 = wasmgen::build(&owners, &helpers_only).unwrap_or_else(|e| panic!("{e}"));
    let mut w0 = wasm::Wasm::with_view(&out0.bytes, MEM_BASE, MEM_LEN as u32);
    let (mut sse_with, mut sse_without) = (0u64, 0u64);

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
            let mut w0_abi = start;
            w0.set_ctx(fresh(&mem));

            let want = run_interp(f, &mut cpu, &mut mem);
            let c_end = run_c(&c, f.entry, &mut c_abi, &mut c_ctx);
            let k_end = run_c(&cl, f.entry, &mut k_abi, &mut k_ctx);
            let calls = wasm::sse_helper_calls();
            let t = w.run_entry(f.entry, &mut w_abi);
            let (w_fast, _) = w.counts();
            let w_end = wasm_end(&mut w, t);
            let between = wasm::sse_helper_calls();
            let t0 = w0.run_entry(f.entry, &mut w0_abi);
            let w0_end = wasm_end(&mut w0, t0);
            sse_with += between - calls;
            sse_without += wasm::sse_helper_calls() - between;
            let kind = format!("{want:?}").split([' ', '(', '{']).next().unwrap().to_owned();
            *ends.entry(kind).or_default() += 1;

            let mut why = Vec::new();
            for (tier, end) in [("C", &c_end), ("clif", &k_end), ("wasm", &w_end), ("wasm, SSE helpers only", &w0_end)] {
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
            let w0c = ir::interp::Cpu { tsc: w0.ctx().tsc, ..w0_abi.to_interp() };
            if w0c != wc || w0.ctx().mem.bytes != w.ctx().mem.bytes {
                why.push(format!("wasm with and without the SSE recipes differ:\n  {wc:x?}\n  {w0c:x?}"));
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
    eprintln!("SSE helper calls: wasm {sse_with}, without the recipes {sse_without}");
    assert!(clif_inline > 0, "no access was made in place");
    assert!(sse_with < sse_without, "the SSE recipes took nothing: {sse_with} helper calls, {sse_without} without");
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures.join("\n"));
}

/// The operations with a shared SSE recipe (`lowering::sse`), one owner
/// each: MXCSR and both operands from memory, the operation, then MXCSR
/// and the destination back to memory.
fn sse_forms() -> Vec<(&'static str, Asm)> {
    use iced_x86::code_asm::*;
    macro_rules! form {
        ($name:literal, |$a:ident| $op:expr) => {
            ($name, |$a: &mut CodeAssembler| {
                $a.ldmxcsr(dword_ptr(esi))?;
                $a.movups(xmm0, xmmword_ptr(esi + 16))?;
                $a.movups(xmm1, xmmword_ptr(esi + 32))?;
                $op?;
                $a.stmxcsr(dword_ptr(esi + 4))?;
                $a.movups(xmmword_ptr(esi + 48), xmm0)?;
                $a.ret()
            })
        };
    }
    vec![
        form!("addss", |a| a.addss(xmm0, xmm1)),
        form!("addps", |a| a.addps(xmm0, xmm1)),
        form!("subss", |a| a.subss(xmm0, xmm1)),
        form!("subps", |a| a.subps(xmm0, xmm1)),
        form!("mulss", |a| a.mulss(xmm0, xmm1)),
        form!("mulps", |a| a.mulps(xmm0, xmm1)),
        form!("divss", |a| a.divss(xmm0, xmm1)),
        form!("divps", |a| a.divps(xmm0, xmm1)),
        form!("sqrtss", |a| a.sqrtss(xmm0, xmm1)),
        form!("sqrtps", |a| a.sqrtps(xmm0, xmm1)),
        form!("comiss", |a| a.comiss(xmm0, xmm1)),
        form!("ucomiss", |a| a.ucomiss(xmm0, xmm1)),
        form!("cvtsi2ss", |a| a.cvtsi2ss(xmm0, dword_ptr(esi + 32))),
    ]
}

/// Lanes: signed zeros, denormals, the recipes' exponent edges (66 to
/// 68, 186 to 188), infinities, quiet and signalling NaNs of both signs,
/// exact and inexact values, and integers at the exact conversion's
/// bounds (as `cvtsi2ss` reads them).
const SSE_EDGES: [u32; 26] = [
    0,
    0x8000_0000,
    1,
    0x807f_ffff,
    0x0080_0000,
    0x2100_0000,
    0x2180_0000,
    0xa200_0001,
    0x5d7f_ffff,
    0x5d80_0000,
    0xde00_0000,
    0x7f7f_ffff,
    0x7f80_0000,
    0xff80_0000,
    0x7fc0_0000,
    0xffc0_0000,
    0x7f80_0001,
    0xffa0_0000,
    0x3f80_0000,
    0xc040_0000,
    0x3eaa_aaab,
    0x4049_0fdb,
    0x0100_0000,
    0xff00_0000,
    0x0100_0001,
    0x00ff_ffff,
];

/// Nearest, every exception masked, with and without PE; FTZ; directed
/// rounding; an unmasked exception; sticky flags already set.
const SSE_MODES: [u32; 8] = [0x1f80, 0x1fa0, 0x9f80, 0x3f80, 0x7f80, 0x1f00, 0x1e80, 0x1fbf];

/// Every operation with a recipe on the Cranelift and wasm tiers against
/// the interpreter, over pairs of edge lanes under every mode and random
/// normal lanes in and around the recipes' range: the same end, CPU
/// (EFLAGS and MXCSR included) and memory. The wasm tier's recipes must
/// take at least a fifth of the records.
#[test]
fn the_sse_recipes_match_the_interpreter_on_every_tier() {
    let name = "tiers_sse";
    let forms = sse_forms();
    let funcs: Vec<(&str, IrFunction)> = forms
        .iter()
        .enumerate()
        .map(|(i, (n, body))| (*n, function(CODE_BASE + 0x1000 * i as u32, *body)))
        .collect();
    let owners = emit::plan(funcs.iter().map(|(_, f)| f.clone()).collect());
    let cl = build_clif(&owners, &format!("{name}-clif"));
    let out = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap_or_else(|e| panic!("{e}"));
    let mut w = wasm::Wasm::with_view(&out.bytes, MEM_BASE, MEM_LEN as u32);

    let at = MEM_BASE + 0x100;
    let mut rng = Rng(0x7373_655f_7265_6369);
    let mut failures = Vec::new();
    let (mut runs, calls0) = (0u64, wasm::sse_helper_calls());
    for (fname, f) in &funcs {
        let mut records: Vec<(u32, u128, u128)> = Vec::new();
        let splat = |v: u32| (0..4).fold(0u128, |acc, l| acc | u128::from(v) << (32 * l));
        for (i, &x) in SSE_EDGES.iter().enumerate() {
            for (j, &y) in SSE_EDGES.iter().enumerate() {
                let lanes = |v: u32, k: usize| {
                    (1..4).fold(u128::from(v), |acc, l| {
                        acc | u128::from(SSE_EDGES[(k + 5 * l) % SSE_EDGES.len()]) << (32 * l)
                    })
                };
                let mx = SSE_MODES[(i + j) % SSE_MODES.len()];
                records.push((mx, lanes(x, i), lanes(y, j)));
                records.push((0x1f80, splat(x), splat(y)));
            }
        }
        // Normal lanes in and around the recipes' range, every mode.
        for _ in 0..600 {
            let lane = |r: &mut Rng| {
                let e = 60 + r.next() % 136;
                (r.next() & 0x807f_ffff) | e << 23
            };
            let reg = |r: &mut Rng| (0..4).fold(0u128, |acc, l| acc | u128::from(lane(r)) << (32 * l));
            let mx = SSE_MODES[rng.next() as usize % SSE_MODES.len()];
            let (a, mut b) = (reg(&mut rng), reg(&mut rng));
            if fname.starts_with("sqrt") && rng.next().is_multiple_of(2) {
                b &= !splat(0x8000_0000);
            }
            records.push((mx, a, b));
        }
        for (s, &(mx, a, b)) in records.iter().enumerate() {
            let mut mem = ir::interp::FlatMemory::new(MEM_BASE, MEM_LEN);
            let mut cpu = ir::interp::Cpu::default();
            mem.load(at, &mx.to_le_bytes());
            mem.load(at + 16, &a.to_le_bytes());
            mem.load(at + 32, &b.to_le_bytes());
            cpu.gpr[6] = at;
            let stack_top = MEM_BASE + MEM_LEN as u32 - 0x200;
            cpu.gpr[4] = stack_top;
            mem.load(stack_top, &HARNESS_EXIT.to_le_bytes());
            let start = CpuAbi::from_interp(&cpu);
            let (mut k_abi, mut k_ctx) = (start, Ctx::new(mem.clone()));
            k_ctx.use_paged_view();
            let mut w_abi = start;
            w.set_ctx(Ctx::new(mem.clone()));

            let want = run_interp(f, &mut cpu, &mut mem);
            let k_end = run_c(&cl, f.entry, &mut k_abi, &mut k_ctx);
            let t = w.run_entry(f.entry, &mut w_abi);
            let w_end = wasm_end(&mut w, t);
            runs += 1;

            let mut why = Vec::new();
            for (tier, end) in [("clif", &k_end), ("wasm", &w_end)] {
                if *end != want {
                    why.push(format!("end: {tier} {end:x?}, interpreter {want:x?}"));
                }
            }
            let kc = ir::interp::Cpu { tsc: cpu.tsc, ..k_abi.to_interp() };
            let wc = ir::interp::Cpu { tsc: cpu.tsc, ..w_abi.to_interp() };
            for (tier, got) in [("clif", &kc), ("wasm", &wc)] {
                if *got != cpu {
                    why.push(format!("cpu:\n  {tier} {got:x?}\n  interp {cpu:x?}"));
                }
            }
            for (tier, bytes) in [("clif", &k_ctx.mem.bytes), ("wasm", &w.ctx().mem.bytes)] {
                if *bytes != mem.bytes {
                    why.push(format!("{tier} memory differs from the interpreter"));
                }
            }
            if !why.is_empty() {
                failures.push(format!("{fname} record {s} (mxcsr {mx:#x}, a {a:#x}, b {b:#x}): {}", why.join("; ")));
            }
        }
    }
    let calls = wasm::sse_helper_calls() - calls0;
    eprintln!("{runs} runs, {calls} wasm SSE helper calls");
    assert!(failures.is_empty(), "{} mismatches:\n{}", failures.len(), failures.join("\n"));
    assert!(calls * 5 < runs * 4, "the recipes took too little: {calls} helper calls in {runs} runs");
}
