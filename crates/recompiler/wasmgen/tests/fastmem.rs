//! The wasm tier's in-place guest accesses (`wasmgen::lower::fast_access`,
//! docs/recompiler/wasmgen/wasm-tier.md, "Guest memory"): a load or store
//! of every width, at every edge of a page, ends as the interpreter's and
//! as the helper-only module's do, with the same number of accesses
//! charged; a span past its page, an unmapped page and a page whose table
//! entry lacks the permission (a page the runtime watches) take the
//! helpers; a store while the write watch is on marks its physical page
//! dirty; the access that reaches the budget sets the slice bit.

#[path = "../../emit/tests/differential_harness/mod.rs"]
mod differential_harness;
mod common;

use differential_harness::*;
use emit::host::{CpuAbi, Ctx, FAULT, HARNESS_EXIT, HostEvent, RETURN, STOP};
use iced_x86::code_asm::*;
use ir::IrFunction;
use ir::interp::{Cpu, FlatMemory};
use wasmgen_abi::fastmem;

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

struct Built {
    f: IrFunction,
    imprecise: bool,
    view: common::Wasm,
    helpers: common::Wasm,
}

fn build(body: Asm) -> Built {
    let f = function(CODE_BASE, body);
    let owners = emit::plan(vec![f.clone()]);
    let imprecise = imprecise(&owners);
    let fast = wasmgen::build(&owners, &wasmgen::Options::default()).unwrap_or_else(|e| panic!("{e}"));
    wasmgen::validate(&fast.bytes).unwrap();
    let slow = wasmgen::build(&owners, &wasmgen::Options { fast_memory: false, ..Default::default() }).unwrap();
    wasmgen::validate(&slow.bytes).unwrap();
    Built {
        f,
        imprecise,
        view: common::Wasm::with_view(&fast.bytes, MEM_BASE, MEM_LEN as u32),
        helpers: common::Wasm::new(&slow.bytes),
    }
}

/// A run's end, CPU and memory, and its (in place, through the helpers)
/// access counts.
struct Run {
    end: End,
    cpu: Cpu,
    mem: Vec<u8>,
    counts: (u64, u64),
}

fn run(w: &mut common::Wasm, f: &IrFunction, cpu: &Cpu, mem: &FlatMemory, slice: Option<u64>) -> Run {
    let mut abi = CpuAbi::from_interp(cpu);
    let mut ctx = Ctx::new(mem.clone());
    ctx.tsc = cpu.tsc;
    ctx.slice = slice;
    w.set_ctx(ctx);
    let t = w.run_entry(f.entry, &mut abi);
    let end = end_of(w, t);
    let counts = w.counts();
    Run { end, cpu: ir::interp::Cpu { tsc: w.ctx().tsc, ..abi.to_interp() }, mem: w.ctx().mem.bytes.clone(), counts }
}

/// Run `b` from a random state with EBX at `addr`, in place and through
/// the helpers; both must end as the interpreter does. The in-place run's
/// counts.
fn check(b: &mut Built, seed: u64, addr: u32, what: &str) -> (u64, u64) {
    let mut rng = Rng(seed);
    let (mut cpu, mut mem) = random_state(&mut rng);
    cpu.gpr[3] = addr;
    // The x87 as FNINIT leaves it, so a load or store raises nothing.
    (cpu.x87.control, cpu.x87.status, cpu.x87.tag) = (0x037f, 0, 0xffff);
    let (start_cpu, start_mem) = (cpu.clone(), mem.clone());
    let want = run_interp(&b.f, &mut cpu, &mut mem);
    let fast = run(&mut b.view, &b.f, &start_cpu, &start_mem, None);
    let slow = run(&mut b.helpers, &b.f, &start_cpu, &start_mem, None);
    for (how, r) in [("in place", &fast), ("helpers", &slow)] {
        assert_eq!(r.end, want, "{what} {how}: end");
        assert_eq!(comparable(r.cpu.clone(), &want, &cpu, b.imprecise), cpu, "{what} {how}: cpu");
        assert!(r.mem == mem.bytes, "{what} {how}: memory differs from the interpreter");
    }
    // The same accesses are charged either way.
    assert_eq!(fast.counts.0 + fast.counts.1, slow.counts.1, "{what}: charged accesses");
    assert_eq!(slow.counts.0, 0, "{what}: the helper module made an access in place");
    fast.counts
}

#[test]
fn every_width_at_every_page_edge_matches_the_interpreter_and_the_helpers() {
    for (name, body, n, _) in accesses() {
        let mut b = build(body);
        let page = MEM_BASE + 0x1000;
        let offsets: std::collections::BTreeSet<u32> =
            [0, 1, 3, 7, 4096 - n - 1, 4096 - n, 4096 - n + 1, 4095].into_iter().filter(|&o| o < 4096).collect();
        for off in offsets {
            let what = format!("{name} at +{off:#x}");
            let (fast, helpers) = check(&mut b, 0x5eed ^ off as u64, page + off, &what);
            assert_eq!(b.view.ctx().events.len(), 0, "{what}: ended with an event");
            if off <= 4096 - n {
                // The access and the return's stack read, both in place.
                assert_eq!((fast, helpers), (2, 0), "{name} at +{off:#x}");
            } else {
                // Past the page: the helper's; the return's read in place.
                assert_eq!((fast, helpers), (1, 1), "{name} at +{off:#x}");
            }
        }
    }
}

#[test]
fn an_unmapped_address_faults_through_the_helper() {
    for (name, body, _, _) in accesses() {
        let mut b = build(body);
        for addr in [0x5000_0000, MEM_BASE - 4, 0] {
            let (fast, helpers) = check(&mut b, 9, addr, &format!("{name} at {addr:#x}"));
            assert_eq!((fast, helpers), (0, 1), "{name} at {addr:#x}");
        }
    }
}

/// A page whose entry lacks the bit, as the runtime leaves a page that an
/// access trap, a journal or a watcher owns: the helper makes the access
/// (and here allows it), with the same result.
#[test]
fn a_page_without_the_permission_bit_takes_the_helper() {
    for (name, body, _, write) in accesses() {
        let mut b = build(body);
        let page = (MEM_BASE >> 12) + 2;
        let addr = MEM_BASE + 0x2010;
        for (bits, fast_ok) in [
            (0, false),
            (fastmem::READ, !write),
            (fastmem::WRITE, write),
            (fastmem::READ | fastmem::WRITE, true),
        ] {
            b.view.set_page(page, 0x2000, bits);
            let counts = check(&mut b, 11, addr, &format!("{name} with bits {bits}"));
            let want = if fast_ok { (2, 0) } else { (1, 1) };
            assert_eq!(counts, want, "{name} with bits {bits}");
        }
    }
}

/// The table names the physical page: a guest page may sit anywhere in RAM.
#[test]
fn the_access_lands_at_the_entrys_physical_page() {
    let mut b = build(|a| {
        a.mov(dword_ptr(ebx), ecx)?;
        a.mov(eax, dword_ptr(ebx + 0x1000))?;
        a.ret()
    });
    // Guest pages 1 and 2 of the memory share physical page 5: the store
    // through one is the load through the other.
    let base = MEM_BASE >> 12;
    b.view.set_page(base + 1, 0x5000, fastmem::READ | fastmem::WRITE);
    b.view.set_page(base + 2, 0x5000, fastmem::READ | fastmem::WRITE);
    let mut rng = Rng(3);
    let (mut cpu, mem) = random_state(&mut rng);
    cpu.gpr[3] = MEM_BASE + 0x1040;
    cpu.gpr[1] = 0x1234_5678;
    let r = run(&mut b.view, &b.f, &cpu, &mem, None);
    assert_eq!(r.end, End::Returned);
    assert_eq!(r.cpu.gpr[0], 0x1234_5678);
    assert_eq!(r.counts, (3, 0));
    assert_eq!(&r.mem[0x5040..0x5044], &0x1234_5678u32.to_le_bytes());
}

#[test]
fn a_store_while_watching_marks_its_physical_page_dirty() {
    let mut store = build(|a| {
        a.mov(dword_ptr(ebx), ecx)?;
        a.ret()
    });
    let mut load = build(|a| {
        a.mov(eax, dword_ptr(ebx))?;
        a.ret()
    });
    let mut rng = Rng(5);
    let (mut cpu, mem) = random_state(&mut rng);
    cpu.gpr[3] = MEM_BASE + 0x3008;
    let dirty_bits = |w: &common::Wasm| {
        let (words, lo, hi) = w.dirty();
        (words.iter().enumerate().filter(|(_, v)| **v != 0).map(|(i, v)| (i, *v)).collect::<Vec<_>>(), lo, hi)
    };
    // Not watching: nothing marked.
    let r = run(&mut store.view, &store.f, &cpu, &mem, None);
    assert_eq!((r.end, r.counts), (End::Returned, (2, 0)));
    assert_eq!(dirty_bits(&store.view), (vec![], fastmem::DIRTY_WORDS, 0));
    // Watching: physical page 3 (word 0, bit 3), and only the store's.
    store.view.set_watching(true);
    run(&mut store.view, &store.f, &cpu, &mem, None);
    assert_eq!(dirty_bits(&store.view), (vec![(0, 1 << 3)], 0, 1));
    // Another guest page on the same physical page changes nothing.
    let mut other = cpu.clone();
    other.gpr[3] = MEM_BASE + 0x4008;
    store.view.set_page((MEM_BASE >> 12) + 4, 0x3000, fastmem::READ | fastmem::WRITE);
    run(&mut store.view, &store.f, &other, &mem, None);
    assert_eq!(dirty_bits(&store.view), (vec![(0, 1 << 3)], 0, 1));
    // One on physical page 0xe0 (word 3, bit 32; outside the test
    // memory, in unused linear memory) widens the words.
    store.view.set_page((MEM_BASE >> 12) + 4, 0xe_0000, fastmem::READ | fastmem::WRITE);
    let r = run(&mut store.view, &store.f, &other, &mem, None);
    assert_eq!(r.counts, (2, 0));
    assert_eq!(dirty_bits(&store.view), (vec![(0, 1 << 3), (3, 1 << 32)], 0, 4));
    store.view.clear_dirty();
    assert_eq!(dirty_bits(&store.view), (vec![], fastmem::DIRTY_WORDS, 0));
    // A load marks nothing.
    load.view.set_watching(true);
    run(&mut load.view, &load.f, &cpu, &mem, None);
    assert_eq!(dirty_bits(&load.view), (vec![], fastmem::DIRTY_WORDS, 0));
}

/// A page whose physical page is not wholly in RAM is the helper's.
#[test]
fn a_physical_page_past_ram_takes_the_helper() {
    let mut b = build(|a| {
        a.mov(dword_ptr(ebx), ecx)?;
        a.ret()
    });
    b.view.set_watching(true);
    let mut rng = Rng(8);
    let (mut cpu, mem) = random_state(&mut rng);
    cpu.gpr[3] = MEM_BASE + 0x3008;
    let page = (MEM_BASE >> 12) + 3;
    for physical in [fastmem::RAM_SIZE - 4096 + 1, fastmem::RAM_SIZE, u32::MAX & !0xfff] {
        b.view.set_page(page, physical, fastmem::READ | fastmem::WRITE);
        let r = run(&mut b.view, &b.f, &cpu, &mem, None);
        assert_eq!((r.end, r.counts), (End::Returned, (1, 1)), "physical {physical:#x}");
        assert_eq!(b.view.dirty().1, fastmem::DIRTY_WORDS, "physical {physical:#x}");
    }
}

#[test]
fn the_access_that_reaches_the_budget_sets_the_slice_bit() {
    let mut b = build(|a| {
        a.mov(eax, dword_ptr(ebx))?;
        a.mov(dword_ptr(ebx + 4), eax)?;
        a.ret()
    });
    let mut rng = Rng(4);
    let (mut cpu, mem) = random_state(&mut rng);
    cpu.gpr[3] = MEM_BASE + 0x2000;
    for (slice, set) in [(None, false), (Some(4), false), (Some(3), true), (Some(2), true), (Some(1), true)] {
        b.view.set_preempt(0);
        let r = run(&mut b.view, &b.f, &cpu, &mem, slice);
        assert_eq!((r.end, r.counts), (End::Returned, (3, 0)), "slice {slice:?}");
        assert_eq!(b.view.preempt() & fastmem::SLICE != 0, set, "slice {slice:?}");
    }
}
