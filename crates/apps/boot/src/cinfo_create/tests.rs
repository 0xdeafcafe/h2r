use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

#[test]
fn every_layout_has_its_length_and_call_offsets() {
    assert_eq!(SITES.len(), 29);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    let count = |init| {
        SITES
            .iter()
            .filter(|s| (s.kind == Kind::Init) == init)
            .count()
    };
    assert_eq!((count(false), count(true)), (21, 8));
    for s in SITES {
        let body = s.body();
        let len = match s.kind {
            Kind::Init => 61,
            Kind::Create { size, .. } if size < 0x80 => 81,
            Kind::Create { .. } => 84,
        };
        assert_eq!(body.len(), len, "{:#x}", s.entry);
        for &pc in s.sites() {
            // Both kinds of call end at a resume: indirect or relative.
            let end = (pc - s.entry) as usize;
            assert!(body[end - 3..end] == [0xff, 0x50, 0x10] || body[end - 5] == 0xe8);
        }
    }
}

const SP: u32 = 0x610800;
const FS: u32 = 0x611000;
const HEAP: u32 = 0x611100;
const VTABLE: u32 = 0x611200;
const OBJECT: u32 = 0x611300;
const CINFO: u32 = 0x611400;
const ALLOCATE: u32 = 0x147320;

fn words<const N: usize>(ram: &[u8], at: u32) -> [u8; N] {
    ram[at as usize..at as usize + N].try_into().unwrap()
}

// Stop the original at each call, give both the same effects from the
// callee, and compare every register, the stack, the exception chain and
// the new object's header.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_class_constructor_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x612000, 0);
    let mut mem = Guest::new();
    mem.map_zeroed(0x0d0000, 0x2b0000, Permissions::RX).unwrap();
    mem.map_zeroed(0x480000, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(0x610000, 0x2000, Permissions::RW).unwrap();
    for (a, value) in [
        (SYSTEM, HEAP),
        (HEAP, VTABLE),
        (VTABLE + 0x10, ALLOCATE),
        (SP, HARNESS_EXIT),
    ] {
        mem.set_u32(a, value).unwrap();
        assert!(ram.load(a, &value.to_le_bytes()));
    }
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    for s in SITES {
        let args: &[u32] = if s.kind == Kind::Init {
            &[0, OBJECT]
        } else {
            &[CINFO]
        };
        for &arg in args {
            for (a, value) in [(SP + 4, arg), (FS, 0x1234_5678), (OBJECT + 4, u32::MAX)] {
                assert!(ram.load(a, &value.to_le_bytes()));
                rt.memory().set_u32(a, value).unwrap();
            }
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                fs_base: FS,
                eax: !s.entry,
                ecx: 0x3333,
                edx: 0x4444,
                ebx: 0x5555,
                ebp: 0x6666,
                esi: 0x7777,
                edi: 0x8888,
                eflags: 0xad7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 32).unwrap();
            // The callees in order: the value each returns and what it pops.
            let calls = match s.kind {
                Kind::Create { .. } => vec![(ALLOCATE, OBJECT, 8), (s.constructor, OBJECT, 4)],
                Kind::Init if arg != 0 => vec![(s.constructor, OBJECT, 0)],
                Kind::Init => vec![],
            };
            for (i, &(target, answer, pop)) in calls.iter().enumerate() {
                assert_eq!(step, TransferAbi::call(target, s.resumes[i]));
                let at_call = lifted::cpu::from_interp(&oracle);
                let stack: [u8; 32] = words(&ram.bytes, SP - 28);
                let chain: [u8; 4] = words(&ram.bytes, FS);
                let header: [u8; 4] = words(&ram.bytes, OBJECT + 4);
                let clobber = move |c: &mut CpuAbi| {
                    c.eax = answer;
                    c.ecx = 0xdddd;
                    c.edx = 0xeeee;
                    c.eflags = 0x246;
                };
                let mut returned = at_call;
                clobber(&mut returned);
                returned.eip = s.resumes[i];
                returned.esp += 4 + pop;
                rt.edit_dispatch(|d| {
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        assert_eq!(c, &at_call, "{:#x} call {target:#x}", s.entry);
                        let m = ctx.memory();
                        assert_eq!(m.read::<32>(SP - 28)?, stack);
                        assert_eq!(m.read::<4>(FS)?, chain);
                        assert_eq!(m.read::<4>(OBJECT + 4)?, header);
                        clobber(c);
                        m.ret(c, pop)
                    });
                });
                oracle = lifted::cpu::to_interp(&returned);
                step = lifted::code::segment(&mut code, &mut oracle, &mut ram, 32).unwrap();
            }
            assert_eq!(step, TransferAbi::ret(HARNESS_EXIT));
            let result = Runner { max_transfers: 10 }.run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{:#x}: {result:?}",
                s.entry
            );
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{:#x}", s.entry);
            let m = rt.memory();
            assert_eq!(m.read::<32>(SP - 28).unwrap(), words(&ram.bytes, SP - 28));
            assert_eq!(m.read::<4>(FS).unwrap(), words(&ram.bytes, FS));
            assert_eq!(
                m.read::<4>(OBJECT + 4).unwrap(),
                words(&ram.bytes, OBJECT + 4)
            );
        }
    }
}

fn scratch() -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(0x480000, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(0x610000, 0x2000, Permissions::RW).unwrap();
    for (a, value) in [
        (SYSTEM, HEAP),
        (HEAP, VTABLE),
        (VTABLE + 0x10, ALLOCATE),
        (SP, HARNESS_EXIT),
        (SP + 4, CINFO),
        (FS, 0x1234_5678),
    ] {
        mem.set_u32(a, value).unwrap();
    }
    mem
}

fn entry_state() -> CpuAbi {
    CpuAbi {
        esp: SP,
        fs_base: FS,
        eax: 0xaaaa,
        ecx: 0x3333,
        eflags: 0xad7,
        ..CpuAbi::default()
    }
}

/// The words from `esp` up to and including the caller's return address.
fn stack(mem: &Guest, esp: u32) -> Vec<u32> {
    (esp..=SP).step_by(4).map(|a| mem.u32(a).unwrap()).collect()
}

/// What a callee's `ret pop` does to the registers these paths read.
fn returned(cpu: &mut CpuAbi, pop: u32, eax: u32) {
    cpu.esp += 4 + pop;
    cpu.eax = eax;
}

#[test]
fn create_builds_the_frame_allocates_constructs_and_unlinks() {
    let s = create(0x1000, 0x2000, 0x3000, 0x22, 0x90);
    let [first, second] = s.resumes;
    let frame = [0x3333, 0x1234_5678, 0x2000, u32::MAX, HARNESS_EXIT];
    let mut mem = scratch();
    let mut cpu = entry_state();

    let step = s.enter(&mut cpu, &mut mem).unwrap();
    assert_eq!(step, TransferAbi::call(ALLOCATE, first));
    assert_eq!(stack(&mem, cpu.esp)[..3], [first, 0x90, 0x22]);
    assert_eq!(stack(&mem, cpu.esp)[3..], frame);
    assert_eq!((cpu.eax, cpu.ecx), (VTABLE, HEAP));
    assert_eq!(mem.u32(FS).unwrap(), SP - 12);
    assert_eq!(cpu.eflags, 0xad7);

    returned(&mut cpu, 8, OBJECT);
    let step = s.resume(first, &mut cpu, &mut mem).unwrap();
    assert_eq!(step, TransferAbi::call(s.constructor, second));
    assert_eq!(mem.read::<2>(OBJECT + 4).unwrap(), [0x90, 0]);
    assert_eq!(
        stack(&mem, cpu.esp),
        [second, CINFO, OBJECT, 0x1234_5678, 0x2000, 0, HARNESS_EXIT]
    );
    assert_eq!((cpu.eax, cpu.ecx), (OBJECT, OBJECT));

    returned(&mut cpu, 4, 0xbeef);
    let step = s.resume(second, &mut cpu, &mut mem).unwrap();
    assert_eq!(step, TransferAbi::ret(HARNESS_EXIT));
    assert_eq!((cpu.eax, cpu.ecx, cpu.esp), (0xbeef, 0x1234_5678, SP + 4));
    assert_eq!(mem.u32(FS).unwrap(), 0x1234_5678);
}

#[test]
fn init_constructs_only_a_pointer_that_is_not_null() {
    let s = init(0x1000, 0x2000, 0x3000);
    for object in [0, OBJECT] {
        let mut mem = scratch();
        mem.set_u32(SP + 4, object).unwrap();
        let mut cpu = entry_state();
        let mut step = s.enter(&mut cpu, &mut mem).unwrap();
        if object != 0 {
            assert_eq!(step, TransferAbi::call(s.constructor, s.resumes[0]));
            assert_eq!(cpu.ecx, object);
            assert_eq!(
                stack(&mem, cpu.esp),
                [s.resumes[0], object, 0x1234_5678, 0x2000, 0, HARNESS_EXIT]
            );
            assert_eq!(mem.u32(FS).unwrap(), SP - 12);
            returned(&mut cpu, 0, 0xbeef);
            step = s.resume(s.resumes[0], &mut cpu, &mut mem).unwrap();
        }
        assert_eq!(step, TransferAbi::ret(HARNESS_EXIT));
        assert_eq!((cpu.ecx, cpu.esp), (0x1234_5678, SP + 4));
        assert_eq!(cpu.eax, if object == 0 { 0x1234_5678 } else { 0xbeef });
        assert_eq!(mem.u32(FS).unwrap(), 0x1234_5678);
    }
}

// A fault leaves the registers and stack as the faulting instruction found
// them, with the exception frame linked once the original has linked it.
#[test]
fn faults_stop_at_the_original_instruction() {
    let s = create(0x1000, 0x2000, 0x3000, 0x22, 0x10);

    let mut mem = scratch();
    let mut cpu = entry_state();
    cpu.fs_base = 0;
    assert!(s.enter(&mut cpu, &mut mem).is_err());
    assert_eq!((cpu.esp, cpu.eax), (SP - 8, 0xaaaa));

    let mut mem = scratch();
    mem.set_u32(SYSTEM, 0).unwrap();
    let mut cpu = entry_state();
    assert!(s.enter(&mut cpu, &mut mem).is_err());
    assert_eq!((cpu.esp, cpu.eax, cpu.ecx), (SP - 16, 0x1234_5678, 0));
    assert_eq!(mem.u32(FS).unwrap(), SP - 12);

    // The allocator returns null, so stamping the size faults.
    let mut mem = scratch();
    let mut cpu = entry_state();
    s.enter(&mut cpu, &mut mem).unwrap();
    returned(&mut cpu, 8, 0);
    let before = (cpu, stack(&mem, cpu.esp));
    assert!(s.resume(s.resumes[0], &mut cpu, &mut mem).is_err());
    assert_eq!((cpu, stack(&mem, cpu.esp)), before);
    assert_eq!(mem.u32(FS).unwrap(), SP - 12);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn install_refuses_unknown_and_duplicate_roots() {
    let image = crate::callback_abi::image();
    let root = |entry, feature: &str| Root {
        entry,
        feature: feature.into(),
        point: NAME.into(),
    };
    let entry = SITES[0].entry;
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &[root(entry, "host:other")]).unwrap();
    assert!(dispatch.override_name(entry).is_none());
    assert!(install(&mut dispatch, image.xbe, &[root(entry + 1, FEATURE)]).is_err());
    install(&mut dispatch, image.xbe, &[root(entry, FEATURE)]).unwrap();
    assert_eq!(dispatch.override_name(entry), Some(NAME));
    assert!(install(&mut dispatch, image.xbe, &[root(entry, FEATURE)]).is_err());
}
