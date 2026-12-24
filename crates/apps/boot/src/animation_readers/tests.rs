use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

#[test]
fn sites_are_ordered_and_disjoint() {
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 195);
    assert_eq!(targets().count(), 0);
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x61_0000;
const BLOB: u32 = WORLD;
const RECORD: u32 = WORLD + 0x4000;
const SP: u32 = WORLD + 0x8000;

fn next(seed: &mut u32) -> u32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    *seed
}

// Every register, flag and byte against the lifted original, run through the
// installed overrides. The output also lands on the source and on the stream
// header, where the order of loads and stores shows.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_animation_reader_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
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
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; (SIZE - WORLD) as usize];
    for site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        for case in 1..=64u32 {
            let mut seed = entry ^ case.wrapping_mul(0x9e37_79b9) | 1;
            let mut world = vec![0; (SIZE - WORLD) as usize];
            for word in world.chunks_exact_mut(4) {
                word.copy_from_slice(&next(&mut seed).to_le_bytes());
            }
            // Small bases, strides, tracks and frames keep reads in the blob.
            for off in [0x0c, 0x10, 0x14, 0x18] {
                let v = (next(&mut seed) % 16) * 4;
                world[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }
            assert!(ram.load(WORLD, &world));
            rt.memory().write_bytes(WORLD, &world, 1).unwrap();
            let out = match case % 4 {
                0 => BLOB,
                1 => BLOB + 0x40,
                _ => RECORD,
            };
            let globals = [
                (STREAM, BLOB),
                (FRAME, next(&mut seed) % 8),
                (ROTATION_TRACK, next(&mut seed) % 8),
                (TRANSLATION_TRACK, next(&mut seed) % 8),
                (SCALE_TRACK, next(&mut seed) % 8),
                (OUT, out),
                (SP, HARNESS_EXIT),
            ];
            for (at, v) in globals {
                assert!(ram.load(at, &v.to_le_bytes()));
                rt.memory().write_bytes(at, &v.to_le_bytes(), 1).unwrap();
            }
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: next(&mut seed),
                ecx: next(&mut seed),
                edx: next(&mut seed),
                ebx: 0x5555,
                ebp: 0x6666,
                esi: 0x7777,
                edi: 0x8888,
                eflags: if case & 1 == 0 { 2 } else { 0xad7 },
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let ret = lifted::code::segment(&mut code, &mut oracle, &mut ram, 64).unwrap();
            assert_eq!(ret, TransferAbi::ret(HARNESS_EXIT), "{entry:#x} {case}");
            let result = Runner { max_transfers: 2 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{entry:#x} case {case}: {result:?}"
            );
            assert_eq!(
                cpu,
                lifted::cpu::from_interp(&oracle),
                "{entry:#x} case {case}"
            );
            rt.memory().read_bytes(WORLD, &mut actual, 1).unwrap();
            assert!(
                actual == ram.bytes[WORLD as usize..],
                "{entry:#x} case {case} memory"
            );
        }
    }
}
