//! Compare complete call and return boundaries with the original. Each
//! fixture supplies only its world, callee semantics and input variants.
use guest_callback::site::{Site, install};
use ir::interp::{Cpu, Memory};
use lifted::memory::{assert_memory, check_snapshot, snapshot};
use lifted::{Code, StepError};
use runtime::{
    CpuAbi, Dispatch, Event, ExecCtx, Guest, Runner, Runtime, TransferAbi, guest::Permissions,
    runner::HARNESS_EXIT, tsc::Tsc,
};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

#[cfg(test)]
mod tests;

/// Where each case's time-stamp counter starts: its second read carries
/// into EDX.
fn tsc_base(case: u32) -> u64 {
    (u64::from(case) << 32) + 0x1_ffff_ff80
}

/// Step the oracle over the `rdtsc` at `cpu.eip`, reading what the runtime's
/// counter reads. The interpreter's own counts by one.
fn step_tsc<M: Memory>(
    code: &mut (impl Code + ?Sized),
    cpu: &mut Cpu,
    mem: &mut M,
    clock: &Tsc,
) -> Result<(), StepError> {
    cpu.tsc = clock.read();
    lifted::code::step(code, cpu, mem).map(drop)
}

type World = fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32));
type Answer = fn(u32, u32, &mut CpuAbi) -> Option<(u32, u32)>;
const INSTRUCTION_LIMIT: u64 = 4_096;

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
    compare_with_budget(sites, callees, references, fixture, INSTRUCTION_LIMIT);
}

/// Compare callbacks whose native loop runs between guest calls.
pub fn compare_with_budget(
    sites: &'static [Site],
    callees: &[(u32, u32)],
    references: &[u32],
    fixture: Fixture,
    instruction_limit: u64,
) {
    compare_cases(sites, callees, references, fixture, None, instruction_limit);
}

/// Compare leaf callbacks at a fault on an unmapped address. Both executions
/// get one writable region and the same registers and bytes.
pub fn compare_leaf_faults(site: &Site, base: u32, bytes: &[u8], cases: &[CpuAbi]) {
    use ir::interp::{Exit, FlatMemory};
    use runtime::guest::{Access, FaultReason};

    assert!(site.resumes.is_empty());
    let mut code = image().original();
    for (index, initial) in cases.iter().enumerate() {
        let label = format!("{:#010x} fault case {index}", site.entry);
        assert_eq!(initial.eip, site.entry, "{label}");
        let mut ram = FlatMemory {
            base,
            bytes: bytes.to_vec(),
        };
        let mut oracle = lifted::cpu::to_interp(initial);
        let oracle_fault = lifted::code::segment(&mut code, &mut oracle, &mut ram, 4096);
        let Err(StepError::Exit(Exit::Memory { pc, fault })) = oracle_fault else {
            panic!("{label}: expected an oracle memory fault, got {oracle_fault:?}");
        };
        let mut guest = Guest::new();
        guest
            .map_zeroed(base, bytes.len().try_into().unwrap(), Permissions::RW)
            .unwrap();
        guest.write_bytes(base, bytes, 1).unwrap();
        let mut native = initial.clone();
        let actual = (site.run)(site.entry, &mut native, &mut guest).unwrap_err();
        let access = if fault.write {
            Access::Write
        } else {
            Access::Read
        };
        assert_eq!(
            (actual.addr, actual.access, actual.reason),
            (fault.addr, access, FaultReason::Unmapped),
            "{label}"
        );
        assert_eq!(native.eip, pc, "{label}");
        assert_eq!(native, lifted::cpu::from_interp(&oracle), "{label}");
        assert_memory(&guest, base, &ram.bytes, &label);
    }
}

/// Compare all ordinary cases, then enter one otherwise unreachable return
/// directly with its saved frame. Normal execution must reach every other
/// return, and must never reach this one.
pub fn compare_with_resume(
    sites: &'static [Site],
    callees: &[(u32, u32)],
    references: &[u32],
    fixture: Fixture,
    resume: u32,
    resume_world: World,
) {
    assert_eq!(sites.len(), 1);
    assert!(sites[0].resumes.contains(&resume));
    compare_cases(
        sites,
        callees,
        references,
        fixture,
        Some((resume, resume_world)),
        INSTRUCTION_LIMIT,
    );
}

fn compare_cases(
    sites: &'static [Site],
    callees: &[(u32, u32)],
    references: &[u32],
    fixture: Fixture,
    direct: Option<(u32, World)>,
    instruction_limit: u64,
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
        let instructions: Vec<_> =
            iced_x86::Decoder::with_ip(32, body, entry.into(), iced_x86::DecoderOptions::NONE)
                .into_iter()
                .collect();
        let returns: Vec<_> = instructions
            .iter()
            .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
            .map(|ins| ins.next_ip32())
            .collect();
        assert_eq!(returns.as_slice(), s.resumes, "{entry:#x}");
        let timers: BTreeSet<u32> = instructions
            .iter()
            .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Rdtsc)
            .map(|ins| ins.ip32())
            .collect();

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
        let mut timed = BTreeSet::new();
        let mut expected_returns: BTreeSet<_> = s.resumes.iter().copied().collect();
        if let Some((resume, _)) = direct {
            assert!(expected_returns.remove(&resume));
        }
        let ordinary = (0..cases).map(|k| (entry, world, k));
        let continuations = direct
            .into_iter()
            .flat_map(|(pc, setup)| (0..cases).map(move |k| (pc, setup, k)));
        for (start_pc, setup, k) in ordinary.chain(continuations) {
            let case = format!("{entry:#x} from {start_pc:#x} case {k}");
            if start_pc != entry && k == 0 {
                assert_eq!(resumed, expected_returns, "{entry:#x} ordinary returns");
            }
            *case_number.lock().unwrap() = k;
            for (&(start, len), bytes) in regions.iter().zip(&seeds[k as usize]) {
                assert_eq!(len, bytes.len());
                assert!(ram.load(start, bytes));
            }
            let mut cpu = CpuAbi {
                eip: start_pc,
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
            setup(entry, k, &mut cpu, &mut |at, value| {
                assert!(
                    regions
                        .iter()
                        .any(|&(base, len)| (at.wrapping_sub(base) as usize) + 4 <= len),
                    "{case} fixture write at {at:#x}"
                );
                assert!(ram.load(at, &value.to_le_bytes()));
            });
            assert_eq!(cpu.eip, start_pc, "{case} fixture PC");
            for &(start, len) in regions {
                rt.memory()
                    .write_bytes(start, &ram.bytes[start as usize..][..len], 1)
                    .unwrap();
            }

            // No guest clock is installed, so both counters only step.
            rt.restore_tsc_last(tsc_base(k));
            let clock = Tsc::default();
            clock.restore_last(tsc_base(k));
            let mut oracle = lifted::cpu::to_interp(&cpu);
            for n in 0.. {
                assert!(n <= 128, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, instruction_limit, |c| {
                    c.eip == HARNESS_EXIT
                        || timers.contains(&c.eip)
                        || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                if timers.contains(&oracle.eip) {
                    timed.insert(oracle.eip);
                    step_tsc(&mut code, &mut oracle, &mut ram, &clock)
                        .unwrap_or_else(|error| panic!("{case}: {error}"));
                    continue;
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
            let transfer = if start_pc == entry {
                TransferAbi::jump(entry)
            } else {
                TransferAbi::resume(start_pc)
            };
            let result = Runner { max_transfers: 512 }.run_from(&mut cpu, &mut ctx, transfer);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?} {:?} at {:#x}",
                ctx.event(result.event_id),
                cpu.eip
            );
            assert!(expected.lock().unwrap().is_empty(), "{case} missed a call");
            assert_eq!(rt.tsc_last(), clock.last(), "{case} clock reads");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for &(start, len) in regions {
                let retail = &ram.bytes[start as usize..][..len];
                assert_memory(&rt.memory(), start, retail, &case);
            }
        }
        assert_eq!(resumed, expected_returns, "{entry:#x} call returns");
        assert_eq!(timed, timers, "{entry:#x} rdtsc not reached");
    }
}

pub fn image() -> &'static lifted::image::Image {
    lifted::image::Image::get_with(|x| recomp::discover_original(x).unwrap())
        .expect("set H2_XBE to the private base image")
}
