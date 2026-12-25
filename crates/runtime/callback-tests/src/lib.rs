//! Compare complete call and return boundaries with the original. Each
//! fixture supplies only its world, callee semantics and input variants.
use guest_callback::site::{Site, install};
use lifted::memory::{assert_memory, check_snapshot, snapshot};
use runtime::{
    CpuAbi, Dispatch, Event, ExecCtx, Guest, Runner, Runtime, guest::Permissions,
    runner::HARNESS_EXIT,
};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

type World = fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32));
type Answer = fn(u32, u32, &mut CpuAbi) -> Option<(u32, u32)>;
pub struct Fixture {
    pub virtuals: &'static [(u32, u32)],
    pub regions: &'static [(u32, usize)],
    pub sp: u32,
    pub cases: u32,
    pub world: World,
    pub answer: Answer,
}

pub fn compare(
    sites: &'static [Site],
    callees: &[(u32, u32)],
    references: &[u32],
    fixture: Fixture,
) {
    let Fixture {
        virtuals,
        regions,
        sp,
        cases,
        world,
        answer,
    } = fixture;
    let image = image();
    let mut code = image.original();
    let &(base, len) = regions
        .iter()
        .max_by_key(|&&(base, len)| base + len as u32)
        .unwrap();
    let mut ram = image.fixture_ram(base..base + len as u32);
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let targets: BTreeSet<u32> = sites
        .iter()
        .map(|s| s.entry)
        .chain(callees.iter().map(|c| c.0))
        .chain(references.iter().copied())
        .collect();
    // The seeded bytes depend only on address and round, not the entry.
    // Reuse them across methods. Each oracle still starts from a fresh copy.
    let seeds: Vec<Vec<Vec<u8>>> = (0..cases)
        .map(|k| {
            regions
                .iter()
                .map(|&(start, len)| {
                    (start..start + len as u32)
                        .step_by(4)
                        .flat_map(|at| {
                            (at ^ k)
                                .wrapping_mul(0x9e37_79b9)
                                .rotate_left(k)
                                .to_le_bytes()
                        })
                        .collect()
                })
                .collect()
        })
        .collect();
    for s in sites {
        let entry = s.entry;
        assert!(graph.functions.contains_key(&entry), "{entry:#x}");
        assert!(
            graph.interior.get(&entry).is_none_or(|&o| o == entry),
            "{entry:#x}"
        );
        let node = &graph.functions[&entry];
        for &pc in node.targets.union(&node.refs) {
            assert!(targets.contains(&pc), "{entry:#x} lost target {pc:#x}");
        }
        let body = image.xbe.bytes_at(entry, s.len).unwrap();
        let returns: Vec<_> =
            iced_x86::Decoder::with_ip(32, body, entry.into(), iced_x86::DecoderOptions::NONE)
                .into_iter()
                .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
                .map(|ins| ins.next_ip32())
                .collect();
        assert_eq!(returns.as_slice(), s.resumes, "{entry:#x}");

        // The entry under test keeps its native body even when another
        // body calls it.
        let stubs: Vec<(u32, u32)> = callees
            .iter()
            .copied()
            .chain(virtuals.iter().copied())
            .filter(|&(target, _)| target != entry)
            .collect();
        let mut mem = Guest::new();
        for &(start, len) in regions {
            mem.map_zeroed(start, len as u32, Permissions::RW).unwrap();
        }
        mem.map_zeroed(0x1_0000, 0x40_0000, Permissions::RX)
            .unwrap();
        let case_number = Arc::new(Mutex::new(0));
        let expected = Arc::new(Mutex::new(VecDeque::<(CpuAbi, Vec<u8>)>::new()));
        let mut dispatch = Dispatch::default();
        install(
            &mut dispatch,
            "test callback",
            sites,
            |at, len| image.xbe.bytes_at(at, len).ok(),
            std::iter::once(entry),
        )
        .unwrap();
        for &(target, pops) in &stubs {
            let (case_number, expected) = (case_number.clone(), expected.clone());
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                let mut memory = ctx.memory();
                let (want, bytes) = expected.lock().unwrap().pop_front().expect("extra call");
                assert_eq!(
                    *c,
                    want,
                    "{entry:#x} case {} call to {target:#x}",
                    *case_number.lock().unwrap()
                );
                check_snapshot(regions, &memory, &bytes, "at a call");
                if let Some((at, value)) = answer(target, *case_number.lock().unwrap(), c) {
                    memory.set_u32(at, value)?;
                }
                memory.ret(c, pops)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut resumed = BTreeSet::new();
        for k in 0..cases {
            let case = format!("{entry:#x} case {k}");
            *case_number.lock().unwrap() = k;
            for (&(start, len), bytes) in regions.iter().zip(&seeds[k as usize]) {
                assert_eq!(len, bytes.len());
                assert!(ram.load(start, bytes));
            }
            let mut cpu = CpuAbi {
                eip: entry,
                esp: sp,
                ebp: sp + 0x100,
                eax: k,
                ebx: 0x1111,
                ecx: 0x5555,
                edx: 0x2222,
                esi: 0x3333,
                edi: 0x4444,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            world(entry, k, &mut cpu, &mut |at, value| {
                assert!(
                    regions
                        .iter()
                        .any(|&(base, len)| (at.wrapping_sub(base) as usize) + 4 <= len),
                    "{case} fixture write at {at:#x}"
                );
                assert!(ram.load(at, &value.to_le_bytes()));
            });
            for &(start, len) in regions {
                rt.memory()
                    .write_bytes(start, &ram.bytes[start as usize..][..len], 1)
                    .unwrap();
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            for n in 0.. {
                assert!(n <= 128, "{case} did not return");
                // Scanning a full 256-unit message needs about 1,800 instructions.
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 4_096, |c| {
                    c.eip == HARNESS_EXIT || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                expected
                    .lock()
                    .unwrap()
                    .push_back((at.clone(), snapshot(regions, &ram.bytes)));
                let (target, pops) = *stubs.iter().find(|&&(t, _)| t == at.eip).unwrap();
                if let Some((to, value)) = answer(target, k, &mut at) {
                    assert!(ram.load(to, &value.to_le_bytes()));
                }
                let back = ram.read_u32(at.esp).unwrap();
                if back != HARNESS_EXIT {
                    resumed.insert(back);
                }
                at.eip = back;
                at.esp = at.esp.wrapping_add(4 + pops);
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner { max_transfers: 512 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?} {:?} at {:#x}",
                ctx.event(result.event_id),
                cpu.eip
            );
            assert!(expected.lock().unwrap().is_empty(), "{case} missed a call");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for &(start, len) in regions {
                let retail = &ram.bytes[start as usize..][..len];
                assert_memory(&rt.memory(), start, retail, &case);
            }
        }
        assert_eq!(
            resumed,
            s.resumes.iter().copied().collect::<BTreeSet<_>>(),
            "{entry:#x}"
        );
    }
}

pub fn image() -> &'static lifted::image::Image {
    lifted::image::Image::get_with(|x| recomp::discover_original(x).unwrap())
        .expect("set H2_XBE to the private base image")
}
