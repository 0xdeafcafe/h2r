use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const FS: u32 = 0x61_4000;
const OBJECT: u32 = 0x62_0000;

#[test]
fn sites_are_ordered_and_keep_no_entry_of_their_own() {
    assert_eq!(SITES.len(), 21);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    let targets: BTreeSet<_> = targets().collect();
    assert!(entries().all(|e| !targets.contains(&e)));
}

#[test]
fn encoded_bodies_have_the_retail_lengths() {
    let len = |entry| {
        let i = SITES.binary_search_by_key(&entry, |s| s.entry).unwrap();
        SITES[i].body().0.len()
    };
    assert_eq!(len(0x2da010), 0x22);
    assert_eq!(len(0x2dc0e0), 0x57);
    assert_eq!(len(0x2df380), 0x5e);
    assert_eq!(len(0x2fc640), 9);
    assert_eq!(len(0x3112a0), 14);
    assert_eq!(len(0x314140), 0x65);
    assert_eq!(len(0x3148e0), 0x6c);
}

fn window(ram: &[u8], at: u32, len: usize) -> Vec<u8> {
    ram[at as usize..at as usize + len].to_vec()
}

// Run the original to each boundary, give the callee the same effects on
// both sides, and compare every register, the stack, FS:0 and the object.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_class_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut mem = Guest::new();
    mem.map_zeroed(0x0d0000, 0x2b0000, Permissions::RX).unwrap();
    mem.map_zeroed(0x610000, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(FS, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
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
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x63_0000, 0);

    for s in SITES {
        let callee = match s.kind {
            Kind::Init { constructor, .. } => Some(constructor),
            Kind::Destroy { target, .. } => Some(target),
            Kind::Clear => None,
        };
        // Every stack alignment the realigning frame can meet.
        for sp in [0x61_0800, 0x61_0804, 0x61_0808, 0x61_080c] {
            for object in [OBJECT, 0] {
                for (a, bytes) in [
                    (sp - 0x80, [0x5a; 0x80].as_slice()),
                    (sp, &HARNESS_EXIT.to_le_bytes()),
                    (sp + 4, &object.to_le_bytes()),
                    (FS, &0x1234_5678_u32.to_le_bytes()),
                    (OBJECT, &[0xa5; 0x80]),
                ] {
                    rt.memory().write_bytes(a, bytes, 1).unwrap();
                    assert!(ram.load(a, bytes));
                }
                let mut cpu = CpuAbi {
                    eip: s.entry,
                    esp: sp,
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
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100, |c| {
                    c.eip == HARNESS_EXIT || Some(c.eip) == callee
                })
                .unwrap();
                if let Some(callee) = callee.filter(|&pc| pc == oracle.eip) {
                    let start = lifted::cpu::from_interp(&oracle);
                    let stack = window(&ram.bytes, sp - 0x80, 0x88);
                    let clobber = |c: &mut CpuAbi| {
                        c.eax = 0xcccc;
                        c.ecx = 0xdddd;
                        c.edx = 0xeeee;
                        c.eflags = 0x246;
                    };
                    // The callee takes no arguments: return as it would.
                    let mut returned = start.clone();
                    clobber(&mut returned);
                    let at = returned.esp as usize;
                    returned.eip = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
                    returned.esp += 4;
                    rt.edit_dispatch(|d| {
                        d.register_override(callee, "test callee", move |c, ctx, _| {
                            assert_eq!(c, &start, "{:#x} at the call", s.entry);
                            let m = ctx.memory();
                            for (i, &byte) in stack.iter().enumerate() {
                                assert_eq!(m.u8(sp - 0x80 + i as u32)?, byte);
                            }
                            clobber(c);
                            m.ret(c, 0)
                        });
                    });
                    oracle = lifted::cpu::to_interp(&returned);
                    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100, |c| {
                        c.eip == HARNESS_EXIT
                    })
                    .unwrap();
                }
                let result = Runner { max_transfers: 8 }.run(&mut cpu, &mut ctx, s.entry);
                assert!(
                    matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                    "{:#x}: {result:?}",
                    s.entry
                );
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{:#x}", s.entry);
                for (at, len) in [(sp - 0x80, 0x88), (FS, 4), (OBJECT, 0x80)] {
                    for i in 0..len {
                        assert_eq!(
                            rt.memory().u8(at + i).unwrap(),
                            ram.bytes[(at + i) as usize],
                            "{:#x}: byte {:#x}",
                            s.entry,
                            at + i
                        );
                    }
                }
            }
        }
    }
}
