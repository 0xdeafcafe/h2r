//! The Cranelift tier's in-place guest accesses (`clif::lower`'s
//! `fast_host`, docs/recompiler/clif/cranelift-tier.md section 3.5) in
//! emit's test host with its paged view (`emit::host::paged`): a load or
//! store of every width, at every edge of a page, ends as the interpreter
//! does and as the same module does without a view, with the same
//! accesses charged; a span past its page, an unmapped page, a page whose
//! entry lacks the permission (a page the runtime watches), a physical
//! page past RAM and a gate that is not clear take the helpers; a store
//! while the write watch is on marks its physical page dirty; the access
//! that reaches the budget sets the slice bit.

#[path = "../../emit/tests/differential_harness/mod.rs"]
mod differential_harness;

use std::path::Path;

use differential_harness::*;
use emit::host::paged::{RAM_SIZE, READ, WRITE};
use emit::host::{CpuAbi, Ctx, Generated};
use iced_x86::code_asm::*;
use ir::IrFunction;
use ir::interp::{Cpu, FlatMemory};

/// One load or store through EBX, then `ret`: its name, width in bytes,
/// whether it writes.
fn accesses() -> Vec<(&'static str, Asm, u32, bool)> {
    vec![
        ("load8", |a| { a.movzx(eax, byte_ptr(ebx))?; a.ret() }, 1, false),
        ("load16", |a| { a.movzx(eax, word_ptr(ebx))?; a.ret() }, 2, false),
        ("load32", |a| { a.mov(eax, dword_ptr(ebx))?; a.ret() }, 4, false),
        ("load64", |a| { a.fld(qword_ptr(ebx))?; a.ret() }, 8, false),
        ("load80", |a| { a.fld(tword_ptr(ebx))?; a.ret() }, 10, false),
        ("load128", |a| { a.movups(xmm0, xmmword_ptr(ebx))?; a.ret() }, 16, false),
        ("store8", |a| { a.mov(byte_ptr(ebx), cl)?; a.ret() }, 1, true),
        ("store16", |a| { a.mov(word_ptr(ebx), cx)?; a.ret() }, 2, true),
        ("store32", |a| { a.mov(dword_ptr(ebx), ecx)?; a.ret() }, 4, true),
        ("store64", |a| { a.fld1()?; a.fstp(qword_ptr(ebx))?; a.ret() }, 8, true),
        ("store80", |a| { a.fld1()?; a.fstp(tword_ptr(ebx))?; a.ret() }, 10, true),
        ("store128", |a| { a.movups(xmmword_ptr(ebx), xmm1)?; a.ret() }, 16, true),
    ]
}

/// Every access body in one module, a function apiece.
struct Built {
    funcs: Vec<IrFunction>,
    imprecise: bool,
    g: Generated,
}

fn build(name: &str, bodies: &[Asm]) -> Built {
    let funcs: Vec<IrFunction> =
        bodies.iter().enumerate().map(|(i, body)| function(CODE_BASE + 0x1000 * i as u32, *body)).collect();
    let owners = emit::plan(funcs.clone());
    let imprecise = imprecise(&owners);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let dylib = dir.join(emit::compile::Arch::host().module_file_name());
    // SAFETY: set before any build in this binary reads it, to the same
    // value by every test.
    unsafe { std::env::set_var("H2_CLIF_VERIFY", "1") };
    clif::build_dylib(&owners, &dir, &dylib, 2).unwrap_or_else(|e| panic!("{e}"));
    // SAFETY: linked just now from this crate's objects for this host.
    let g = unsafe { Generated::load(&dylib) }.unwrap();
    Built { funcs, imprecise, g }
}

/// A run's end, CPU, memory and context (its counts, its view).
struct Run {
    end: End,
    cpu: Cpu,
    ctx: Ctx,
}

impl Run {
    /// Accesses made (in place, through the helpers).
    fn counts(&self) -> (u64, u64) {
        let inline = self.ctx.inline_accesses();
        (inline, self.ctx.charged - inline)
    }
}

fn run(b: &Built, f: usize, cpu: &Cpu, ctx: Ctx) -> Run {
    let mut ctx = ctx;
    let mut abi = CpuAbi::from_interp(cpu);
    ctx.tsc = cpu.tsc;
    let end = run_c(&b.g, b.funcs[f].entry, &mut abi, &mut ctx);
    Run { end, cpu: Cpu { tsc: ctx.tsc, ..abi.to_interp() }, ctx }
}

fn paged(mem: &FlatMemory) -> Ctx {
    let mut ctx = Ctx::new(mem.clone());
    ctx.use_paged_view();
    ctx
}

/// A random state with EBX at `addr` and the x87 as FNINIT leaves it, so a
/// load or store raises nothing.
fn state(seed: u64, addr: u32) -> (Cpu, FlatMemory) {
    let mut rng = Rng(seed);
    let (mut cpu, mem) = random_state(&mut rng);
    cpu.gpr[3] = addr;
    (cpu.x87.control, cpu.x87.status, cpu.x87.tag) = (0x037f, 0, 0xffff);
    (cpu, mem)
}

/// Run function `f` from `state` with the view `with` made (`paged`, or a
/// variation) and without one; both must end as the interpreter does,
/// with the same accesses charged. The in-place run's counts.
fn check(b: &Built, f: usize, (cpu, mem): (Cpu, FlatMemory), with: impl Fn(&FlatMemory) -> Ctx, what: &str) -> (u64, u64) {
    let (mut want_cpu, mut want_mem) = (cpu.clone(), mem.clone());
    let want = run_interp(&b.funcs[f], &mut want_cpu, &mut want_mem);
    let fast = run(b, f, &cpu, with(&mem));
    let slow = run(b, f, &cpu, Ctx::new(mem.clone()));
    for (how, r) in [("in place", &fast), ("helpers", &slow)] {
        assert_eq!(r.end, want, "{what} {how}: end");
        assert_eq!(comparable(r.cpu.clone(), &want, &want_cpu, b.imprecise), want_cpu, "{what} {how}: cpu");
        assert!(r.ctx.mem.bytes == want_mem.bytes, "{what} {how}: memory differs from the interpreter");
    }
    assert_eq!(fast.ctx.charged, slow.ctx.charged, "{what}: charged accesses");
    assert_eq!(slow.counts().0, 0, "{what}: an access in place without a view");
    assert_eq!(fast.ctx.paged_view().gate(), 0, "{what}: the gate is left held");
    fast.counts()
}

#[test]
fn every_width_at_every_page_edge_matches_the_interpreter_and_the_helpers() {
    let all = accesses();
    let b = build("clif_fastmem_widths", &all.iter().map(|a| a.1).collect::<Vec<_>>());
    for (f, (name, _, n, _)) in all.iter().enumerate() {
        let page = MEM_BASE + 0x1000;
        let offsets: std::collections::BTreeSet<u32> =
            [0, 1, 3, 7, 4096 - n - 1, 4096 - n, 4096 - n + 1, 4095].into_iter().filter(|&o| o < 4096).collect();
        for off in offsets {
            let what = format!("{name} at +{off:#x}");
            let counts = check(&b, f, state(0x5eed ^ off as u64, page + off), paged, &what);
            if off <= 4096 - n {
                // The access and the return's stack read, both in place.
                assert_eq!(counts, (2, 0), "{what}");
            } else {
                // Past the page: the helper's; the return's read in place.
                assert_eq!(counts, (1, 1), "{what}");
            }
        }
    }
}

#[test]
fn an_unmapped_address_faults_through_the_helper() {
    let all = accesses();
    let b = build("clif_fastmem_unmapped", &all.iter().map(|a| a.1).collect::<Vec<_>>());
    for (f, (name, ..)) in all.iter().enumerate() {
        for addr in [0x5000_0000, MEM_BASE - 4, 0] {
            let counts = check(&b, f, state(9, addr), paged, &format!("{name} at {addr:#x}"));
            assert_eq!(counts, (0, 1), "{name} at {addr:#x}");
        }
    }
}

/// A page whose entry lacks the bit, as the runtime leaves a page that an
/// access trap, a journal or a watcher owns: the helper makes the access
/// (here it allows it), with the same result.
#[test]
fn a_page_without_the_permission_bit_takes_the_helper() {
    let all = accesses();
    let b = build("clif_fastmem_permissions", &all.iter().map(|a| a.1).collect::<Vec<_>>());
    for (f, (name, _, _, write)) in all.iter().enumerate() {
        for (bits, fast_ok) in [(0, false), (READ, !write), (WRITE, *write), (READ | WRITE, true)] {
            let with = |mem: &FlatMemory| {
                let mut ctx = paged(mem);
                ctx.set_page((MEM_BASE >> 12) + 2, 0x2000, bits);
                ctx
            };
            let counts = check(&b, f, state(11, MEM_BASE + 0x2010), with, &format!("{name} with bits {bits}"));
            assert_eq!(counts, if fast_ok { (2, 0) } else { (1, 1) }, "{name} with bits {bits}");
        }
    }
}

/// A gate held by a Rust guard, or wanted by one: no access in place; the
/// handler leaves it as it found it.
#[test]
fn a_gate_that_is_not_clear_takes_the_helper() {
    let b = build("clif_fastmem_gate", &[|a| {
        a.mov(dword_ptr(ebx), ecx)?;
        a.ret()
    }]);
    let (cpu, mem) = state(12, MEM_BASE + 0x2000);
    for gate in [1, 2, 3] {
        let mut ctx = paged(&mem);
        ctx.paged().set_gate(gate);
        let r = run(&b, 0, &cpu, ctx);
        assert_eq!((r.end.clone(), r.counts()), (End::Returned, (0, 2)), "gate {gate}");
        assert_eq!(r.ctx.paged_view().gate(), gate, "gate {gate}");
    }
}

/// The table names the physical page: a guest page may sit anywhere in RAM.
#[test]
fn the_access_lands_at_the_entrys_physical_page() {
    let b = build("clif_fastmem_physical", &[|a| {
        a.mov(dword_ptr(ebx), ecx)?;
        a.mov(eax, dword_ptr(ebx + 0x1000))?;
        a.ret()
    }]);
    // Guest pages 1 and 2 of the memory share physical page 5: the store
    // through one is the load through the other.
    let (mut cpu, mem) = state(3, MEM_BASE + 0x1040);
    cpu.gpr[1] = 0x1234_5678;
    let mut ctx = paged(&mem);
    let base = MEM_BASE >> 12;
    ctx.set_page(base + 1, 0x5000, READ | WRITE);
    ctx.set_page(base + 2, 0x5000, READ | WRITE);
    let r = run(&b, 0, &cpu, ctx);
    assert_eq!((r.end.clone(), r.counts()), (End::Returned, (3, 0)));
    assert_eq!(r.cpu.gpr[0], 0x1234_5678);
    assert_eq!(&r.ctx.mem.bytes[0x5040..0x5044], &0x1234_5678u32.to_le_bytes());
}

#[test]
fn a_store_while_watching_marks_its_physical_page_dirty() {
    let b = build("clif_fastmem_dirty", &[
        |a| {
            a.mov(dword_ptr(ebx), ecx)?;
            a.ret()
        },
        |a| {
            a.mov(eax, dword_ptr(ebx))?;
            a.ret()
        },
    ]);
    let (cpu, mem) = state(5, MEM_BASE + 0x3008);
    let none = (vec![], RAM_SIZE >> 18, 0);
    // Not watching: nothing marked.
    let r = run(&b, 0, &cpu, paged(&mem));
    assert_eq!((r.end.clone(), r.counts()), (End::Returned, (2, 0)));
    assert_eq!(r.ctx.paged_view().dirty(), none);
    // Watching: physical page 3 (word 0, bit 3), and only the store's.
    let mut ctx = paged(&mem);
    ctx.paged().set_watching(true);
    let r = run(&b, 0, &cpu, ctx);
    assert_eq!(r.ctx.paged_view().dirty(), (vec![(0, 1 << 3)], 0, 1));
    // Another guest page on another physical page adds its bit.
    let mut ctx = r.ctx;
    let mut other = cpu.clone();
    other.gpr[3] = MEM_BASE + 0xe008;
    ctx.set_page((MEM_BASE >> 12) + 0xe, 0xc000, READ | WRITE);
    let mut r = run(&b, 0, &other, ctx);
    assert_eq!(r.ctx.paged_view().dirty(), (vec![(0, (1 << 3) | (1 << 0xc))], 0, 1));
    r.ctx.paged().clear_dirty();
    assert_eq!(r.ctx.paged_view().dirty(), none);
    // A load marks nothing.
    let mut ctx = paged(&mem);
    ctx.paged().set_watching(true);
    let r = run(&b, 1, &cpu, ctx);
    assert_eq!((r.end.clone(), r.counts()), (End::Returned, (2, 0)));
    assert_eq!(r.ctx.paged_view().dirty(), none);
}

/// A page whose physical page is not wholly in RAM is the helper's.
#[test]
fn a_physical_page_past_ram_takes_the_helper() {
    let b = build("clif_fastmem_past_ram", &[|a| {
        a.mov(dword_ptr(ebx), ecx)?;
        a.ret()
    }]);
    let (cpu, mem) = state(8, MEM_BASE + 0x3008);
    for physical in [RAM_SIZE - 4096 + 1, RAM_SIZE, u32::MAX & !0xfff] {
        let mut ctx = paged(&mem);
        ctx.paged().set_watching(true);
        ctx.set_page((MEM_BASE >> 12) + 3, physical, READ | WRITE);
        let r = run(&b, 0, &cpu, ctx);
        assert_eq!((r.end.clone(), r.counts()), (End::Returned, (1, 1)), "physical {physical:#x}");
        assert_eq!(r.ctx.paged_view().dirty().0, vec![], "physical {physical:#x}");
    }
}

#[test]
fn the_access_that_reaches_the_budget_sets_the_slice_bit() {
    let b = build("clif_fastmem_budget", &[|a| {
        a.mov(eax, dword_ptr(ebx))?;
        a.mov(dword_ptr(ebx + 4), eax)?;
        a.ret()
    }]);
    let (cpu, mem) = state(4, MEM_BASE + 0x2000);
    for (slice, set) in [(None, false), (Some(4), false), (Some(3), true), (Some(2), true), (Some(1), true)] {
        let mut ctx = paged(&mem);
        ctx.slice = slice;
        let r = run(&b, 0, &cpu, ctx);
        assert_eq!((r.end.clone(), r.counts()), (End::Returned, (3, 0)), "slice {slice:?}");
        let bit = r.ctx.preempt.load(std::sync::atomic::Ordering::Relaxed) & 1 != 0;
        assert_eq!(bit, set, "slice {slice:?}");
    }
}
