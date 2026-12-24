use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

#[test]
fn the_sites_are_ordered_and_their_callees_are_kept() {
    assert_eq!(SITES.len(), 18);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    let targets: BTreeSet<_> = targets().collect();
    assert_eq!(targets.len(), 7 + SITES.len());
    assert!(entries().all(|e| !targets.contains(&e)));
    for s in SITES {
        assert!(s.resumes.windows(2).all(|p| p[0] < p[1]), "{:#x}", s.entry);
        assert!(s.resumes[5] < s.entry + s.len as u32);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn only_the_whole_retail_body_binds() {
    let image = crate::callback_abi::image();
    for s in SITES {
        let code = image.xbe.bytes_at(s.entry, s.len).unwrap();
        assert!(s.bind(code), "{:#x}", s.entry);
        assert!(!s.bind(&code[..s.len - 1]));
        for i in 0..s.len {
            let mut bad = code.to_vec();
            bad[i] ^= 1;
            assert!(!s.bind(&bad), "{:#x} byte {i}", s.entry);
        }
        for resume in s.resumes {
            let at = (resume - s.entry) as usize - 5;
            assert_eq!(code[at], 0xe8, "{resume:#x}");
        }
    }
}

const SP: u32 = 0x610800;
const LIST: u32 = 0x611000;
const LIST_LEN: usize = 0x500;
const ARRAY: u32 = 0x612000;
const ROWS: u32 = 0x612100;

/// Registers, stack, list and rows at one call.
type Boundary = (CpuAbi, Vec<u8>, Vec<u8>, Vec<u8>);

fn view(ram: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let part = |at: u32, len: usize| ram[at as usize..at as usize + len].to_vec();
    (
        part(SP - 0x40, 0x50),
        part(LIST, LIST_LEN),
        part(ROWS, 0x40),
    )
}

fn guest_view(m: &Guest) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    (
        m.read::<0x50>(SP - 0x40).unwrap().to_vec(),
        m.read::<LIST_LEN>(LIST).unwrap().to_vec(),
        m.read::<0x40>(ROWS).unwrap().to_vec(),
    )
}

/// What a callee leaves: scratch registers, flags and its stack pop. EBX,
/// ESI, EDI and EBP are preserved.
fn effect(c: &mut CpuAbi, target: u32) -> u32 {
    c.eax = match target {
        DATA_NEW => ARRAY,
        // A handle whose index is 3.
        DATUM_NEW => 0xe174_0003,
        _ => 0xcccc_cccc,
    };
    c.ecx = 0x4444;
    c.edx = 0xdead;
    c.eflags = 0xad7;
    match target {
        VECTOR => 0x10,
        DATA_NEW => 8,
        BASE => 4,
        _ => 0,
    }
}

// Stop the original at every call, and require the same registers and memory
// there and at the return, for no rows, one and several.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_ui_list_matches_the_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(0x614000, 0);
    let mut mem = Guest::new();
    mem.map_zeroed(0x20000, 0x2e0000, Permissions::RX).unwrap();
    mem.map_zeroed(0x610000, 0x4000, Permissions::RW).unwrap();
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
    let expected: Arc<Mutex<VecDeque<(u32, Boundary)>>> = Arc::default();
    for target in [BASE, VECTOR, DATA_NEW, VALID, DATUM_NEW, ATTACH] {
        let expected = expected.clone();
        rt.edit_dispatch(|d| {
            d.register_override(target, "test callee", move |c, ctx, _| {
                let (at, (cpu, stack, list, rows)) =
                    expected.lock().unwrap().pop_front().expect("extra call");
                assert_eq!(at, target);
                assert_eq!(c, &cpu, "{target:#x}");
                let m = ctx.memory();
                assert_eq!(guest_view(&m), (stack, list, rows), "{target:#x}");
                let pops = effect(c, target);
                m.ret(c, pops)
            });
        });
    }
    for s in SITES {
        for count in [0u32, 1, 4, u32::MAX] {
            let mut fill = |at: u32, bytes: &[u8]| {
                assert!(ram.load(at, bytes));
                let mut m = rt.memory();
                for (i, b) in bytes.iter().enumerate() {
                    m.set_u8(at + i as u32, *b).unwrap();
                }
            };
            fill(SP - 0x40, &[0; 0x40]);
            fill(SP, &HARNESS_EXIT.to_le_bytes());
            fill(SP + 4, &1u32.to_le_bytes());
            fill(LIST, &[0xa5; LIST_LEN]);
            fill(ROWS, &[0xa5; 0x40]);
            fill(ARRAY + 0x20, &count.to_le_bytes());
            fill(ARRAY + 0x44, &ROWS.to_le_bytes());
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                eax: !s.entry,
                ebx: 0x5555_5555,
                ecx: 0x4444_4444,
                edx: 0x2222_2222,
                esi: LIST,
                edi: 0x1234_5678,
                ebp: 0x8765_4321,
                eflags: 0xad7,
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut calls = 0;
            loop {
                match lifted::code::segment(&mut code, &mut oracle, &mut ram, 32).unwrap() {
                    step if step == TransferAbi::ret(HARNESS_EXIT) => break,
                    step => {
                        let called = lifted::cpu::from_interp(&oracle);
                        let target = called.eip;
                        let resume = u32::from_le_bytes(
                            ram.bytes[called.esp as usize..][..4].try_into().unwrap(),
                        );
                        assert_eq!(step, TransferAbi::call(target, resume));
                        let (stack, list, rows) = view(&ram.bytes);
                        expected
                            .lock()
                            .unwrap()
                            .push_back((target, (called.clone(), stack, list, rows)));
                        let mut back = called;
                        let pops = effect(&mut back, target);
                        back.eip = resume;
                        back.esp += 4 + pops;
                        oracle = lifted::cpu::to_interp(&back);
                        calls += 1;
                    }
                }
            }
            assert_eq!(calls, 5 + (count as i32).max(0));
            let result = Runner { max_transfers: 32 }.run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{:#x}: {result:?}",
                s.entry
            );
            assert!(expected.lock().unwrap().is_empty());
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{:#x}", s.entry);
            assert_eq!(guest_view(&rt.memory()), view(&ram.bytes), "{:#x}", s.entry);
        }
    }
}
