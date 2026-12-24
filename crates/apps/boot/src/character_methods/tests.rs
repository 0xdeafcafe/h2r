use super::*;
use crate::callback_abi::assert_memory;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn parent_cycles_resume_without_pushing_esi_again() {
    let mut m = Guest::new();
    m.map_zeroed(TAGS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    m.map_zeroed(WORLD, SIZE - WORLD, Permissions::RW).unwrap();
    m.set_u32(TAGS, WORLD).unwrap();
    m.set_u32(WORLD + 8, WORLD + 0x100).unwrap();
    for (entry, walk) in [(0x1e4a90, 0x1e4aa0), (0x1e5160, 0x1e5170)] {
        let site = SITES.iter().find(|s| s.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            esp: SP,
            esi: 42,
            ..CpuAbi::default()
        };
        for pc in [entry, walk] {
            assert_eq!(
                (site.run)(&mut cpu, &mut m, pc).unwrap(),
                TransferAbi::resume(walk)
            );
            assert_eq!((cpu.esp, m.u32(cpu.esp).unwrap()), (SP - 4, 42));
        }
    }
}

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 4);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 418);
    for site in SITES {
        assert!(
            site.resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
}

// Above the image: the data arrays, tags, combat properties and stack.
const WORLD: u32 = 0x80_0000;
const SIZE: u32 = 0x82_0000;
const ACTOR_DATA: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x1000;
const TAG: u32 = WORLD + 0x2000;
const COMBAT: u32 = WORLD + 0x6000;
const ACTOR: u32 = WORLD + 0x8000;
const SP: u32 = WORLD + 0x1_8000;
const TAG_COUNT: u32 = 8;
const ACTOR_COUNT: u32 = 4;
/// Every body and the callee lie here.
const CODE: (u32, u32) = (0x1e_0000, 0x28_0000);
/// The image pages that hold the globals.
const DATA: [u32; 2] = [0x4e_3000, 0x4f_5000];

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn pick(&mut self, values: &[u32]) -> u32 {
        values[self.next() as usize % values.len()]
    }

    /// An index below `count` under a random salt, or none.
    fn handle(&mut self, count: u32) -> u32 {
        if self.next() % 8 == 0 {
            u32::MAX
        } else {
            (self.next() % 0x7fff) << 16 | self.next() % count
        }
    }
}

fn word(at: u32, value: u32) -> (u32, Vec<u8>) {
    (at, value.to_le_bytes().to_vec())
}

fn case_of(entry: u32, r: &mut Random) -> (Vec<(u32, Vec<u8>)>, CpuAbi) {
    let mut w = vec![
        word(TAGS, TAG_TABLE),
        word(ACTORS, ACTOR_DATA),
        word(ACTOR_DATA + 0x44, ACTOR),
        word(SP, HARNESS_EXIT),
    ];
    for i in 0..TAG_COUNT {
        let at = TAG + i * 0x200;
        w.push(word(TAG_TABLE + i * 16 + 8, at));
        // Parents only point onwards, so every chain ends.
        let parent = if i + 1 == TAG_COUNT || r.next() % 4 == 0 {
            u32::MAX
        } else {
            (r.next() % 0x7fff) << 16 | (i + 1 + r.next() % (TAG_COUNT - i - 1))
        };
        w.push(word(at + 8, parent));
        for count in [0x54, 0x84, 0xac, 0xb4] {
            w.push(word(at + count, r.pick(&[0, 0, 1, 3, 200, u32::MAX])));
            w.push(word(at + count + 4, r.next()));
        }
    }
    for i in 0..ACTOR_COUNT {
        w.push(word(ACTOR + i * 0x888 + 0x54, r.handle(TAG_COUNT)));
    }
    let cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: r.next(),
        ecx: r.handle(TAG_COUNT),
        edx: r.next(),
        ebx: (r.next() % 0x7fff) << 16 | r.next() % ACTOR_COUNT,
        esi: r.next(),
        edi: r.next(),
        ebp: r.next(),
        ..CpuAbi::default()
    };
    (w, cpu)
}

/// The combat properties fake: the block it writes and the registers it
/// leaves. Both sides run the same one.
fn combat(cpu: &mut CpuAbi, n: u32, seed: u32) -> Vec<(u32, Vec<u8>)> {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let at = COMBAT + n * 0x40;
    cpu.eax = r.pick(&[0, at, at]);
    cpu.ecx = r.next();
    cpu.edx = r.next();
    cpu.eflags = 0x2d7;
    cpu.eflags_defined = u32::MAX;
    let byte = r.pick(&[0, 1, 2, 4, 0x80, 0xff]) as u8;
    let index = r.pick(&[0, 1, 2, 3, 0x7fff, 0xffff]) as u16;
    vec![
        (at + 0x24, index.to_le_bytes().to_vec()),
        (at + 0x29, vec![byte]),
        (at + 0x30, vec![byte]),
    ]
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn matches_retail() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();

    for body in SITES {
        let entry = body.entry;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seed = Arc::new(AtomicU32::new(0));
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &pristine, 1).unwrap();
        mem.protect_range(CODE.0, CODE.1 - CODE.0, Permissions::RX)
            .unwrap();
        let mut dispatch = Dispatch::default();
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(COMBAT_PROPERTIES, "fake", move |cpu, ctx, _| {
                let n = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(*cpu);
                    calls.len() as u32 - 1
                };
                for (at, bytes) in combat(cpu, n, seed.load(Ordering::Relaxed)) {
                    ctx.memory().write_bytes(at, &bytes, 1)?;
                }
                ctx.memory().ret(cpu, 0)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        for case in 1..=512u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (writes, mut cpu) = case_of(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0x2d7 };
            ram.bytes.copy_from_slice(&pristine);
            for (at, bytes) in writes {
                assert!(at >= WORLD || DATA.contains(&(at & !0xfff)), "{at:#x}");
                assert!(ram.load(at, &bytes), "{at:#x}");
            }
            // The code pages are read-only; only data is written.
            for page in DATA {
                let range = page as usize..page as usize + 0x1000;
                rt.memory().write_bytes(page, &ram.bytes[range], 1).unwrap();
            }
            rt.memory()
                .write_bytes(WORLD, &ram.bytes[WORLD as usize..], 1)
                .unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let mut steps = 0;
            let expected = loop {
                steps += 1;
                assert!(steps < 1_000, "{entry:#x} case {case} runs on");
                let step = lifted::code::step_original(&mut code, &mut oracle, &mut ram);
                let mut at = lifted::cpu::from_interp(&oracle);
                match step {
                    Ok(ir::interp::Flow::Return { target }) if target == HARNESS_EXIT => break at,
                    Ok(ir::interp::Flow::Call { target, .. }) if target == COMBAT_PROPERTIES => {}
                    Ok(_) => continue,
                    Err(e) => panic!("{entry:#x} case {case}: {e:?}"),
                }
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                at.eip = COMBAT_PROPERTIES;
                seen.push(at);
                for (to, bytes) in combat(&mut at, seen.len() as u32 - 1, case) {
                    assert!(ram.load(to, &bytes), "{to:#x}");
                }
                at.eip = resume;
                at.esp += 4;
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 200 }.run(&mut cpu, &mut ctx, entry);
            let label = format!("{entry:#x} case {case}");
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}"
            );
            assert_eq!(*calls.lock().unwrap(), seen, "{label}");
            assert_eq!(cpu, expected, "{label}");
            assert_memory(&rt.memory(), WORLD, &ram.bytes[WORLD as usize..], &label);
        }
    }
}
