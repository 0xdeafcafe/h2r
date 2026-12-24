use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{Arc, Mutex};

const SP: u32 = 0x61f000;
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
/// The scratch data and stack.
const DATA: (u32, u32) = (0x610000, 0x620000);
/// The image's pages holding the globals and constants the bodies use.
const GLOBALS: [(u32, u32); 4] = [
    (0x445000, 0x446000),
    (0x45d000, 0x45f000),
    (0x468000, 0x469000),
    (0x4e0000, 0x4e4000),
];

const TABLE: u32 = 0x610000;
const HEADERS: u32 = 0x610100;
const TAGDATA: u32 = 0x610200;
const DEFINITION: u32 = 0x610300;
const TYPE: u32 = 0x610500;
const FIRST: u32 = 0x610600;
const SECOND: u32 = 0x610700;
const OBJECT: u32 = 0x611000;
const ANIMATION: u32 = OBJECT + 0x400;
const CHANNELS: u32 = OBJECT + 0x500;
const HANDLE: u32 = 0xabcd_0001;
/// A type callback that is not a body of this module.
const CALLBACK: u32 = 0x12030;
const HALF: u32 = 0x3f00_0000;
const EPS: u32 = 0x38d1_b717;

struct Case {
    entry: u32,
    args: Vec<u32>,
    words: Vec<(u32, u32)>,
    /// What each external callee leaves in `eax`; `0x1d9370` in `xmm0`.
    answers: Vec<(u32, u32)>,
    /// The solver calls the whole route must make.
    solves: Option<usize>,
}

/// An object whose every guard passes.
fn world() -> Vec<(u32, u32)> {
    vec![
        (OBJECTS, TABLE),
        (TABLE + 0x44, HEADERS),
        (HEADERS + 12 + 8, OBJECT),
        (TAGS, TAGDATA),
        (TAGDATA + 2 * 16 + 8, DEFINITION),
        (DEFINITION + 0xbc, 0),
        (WEIGHT_ON, 0x3f80_0000),
        (WEIGHT_OFF, 0x3e80_0000),
        (EPSILON, EPS),
        (TYPES, TYPE),
        (TYPE + 0x84, FIRST),
        (TYPE + 0x88, SECOND),
        (TYPE + 0x8c, 0),
        (FIRST + 0x74, 0),
        (SECOND + 0x74, CALLBACK),
        (OBJECT, 0x5500_0002),
        (OBJECT + 0x14, 0x1234_5678),
        (OBJECT + 0xa8, 0),
        (OBJECT + 0x128, 0x0400_0000),
        (OBJECT + 0x210, 0x0083_0000),
        (OBJECT + 0x33c, 0x0500_0000),
        (ANIMATION, 7),
        (ANIMATION + 4, 0x0003_0000),
        (ANIMATION + 0x68, 9),
        (ANIMATION + 0x74, 1),
        (ANIMATION + 0x78, 2),
        (CHANNELS, 0xff),
        (CHANNELS + 0x80, 0x0101_0100),
        (CHANNELS + 0x84, 0x0101_0100),
    ]
}

fn cases() -> Vec<Case> {
    let case = |entry, args: &[u32]| Case {
        entry,
        args: args.to_vec(),
        words: vec![],
        answers: vec![(0x1d9370, HALF), (0x0cbd50, 5)],
        solves: None,
    };
    let mut out = vec![];

    let dispatch = || case(0x109140, &[31, 0x612000]);
    out.push(dispatch());
    for words in [
        vec![(TYPE + 0x84, 0)],
        vec![(SECOND + 0x74, 0)],
        vec![(FIRST + 0x74, CALLBACK)],
    ] {
        let mut c = dispatch();
        // The nested unit callback takes the object as its first argument.
        c.words = words;
        out.push(c);
    }

    // The whole route, through either level of the chain and through both:
    // each unit callback runs both passes.
    for (words, solves) in [
        (vec![(SECOND + 0x74, 0x1130f0)], 2),
        (vec![(FIRST + 0x74, 0x1130f0)], 2),
        (vec![(FIRST + 0x74, 0x1130f0), (SECOND + 0x74, 0x1130f0)], 4),
    ] {
        let mut c = dispatch();
        c.words = words;
        c.solves = Some(solves);
        out.push(c);
    }

    let unit = || case(0x1130f0, &[HANDLE, 31, 0x612000]);
    for gate in [
        (DEFINITION + 0xbc, 0x800),
        (ANIMATION + 0x68, u32::MAX),
        (ANIMATION, u32::MAX),
        (ANIMATION + 4, 0xffff_0000),
        (OBJECT + 0x210, 0x00ff_0000),
        (ANIMATION + 0x74, u32::MAX),
        (ANIMATION + 0x78, u32::MAX),
    ] {
        let mut c = unit();
        c.words = vec![gate];
        out.push(c);
    }
    for first in [0, 1] {
        for second in [0, 1] {
            for third in [0, 1] {
                let mut c = unit();
                c.answers
                    .extend([(0x111490, first), (0x1112f0, second), (0x0cd660, third)]);
                out.push(c);
            }
        }
    }

    for (entry, channel) in [(0x113ba0, 0x80), (0x113c60, 0x84)] {
        let pass = || case(entry, &[4, 31, 0x612000]);
        // Both signs, zero, each side of the threshold, the threshold, NaN.
        for weight in [
            HALF,
            0xbf00_0000,
            0,
            0x8000_0000,
            EPS - 1,
            EPS,
            EPS + 1,
            0x7fc0_0000,
        ] {
            let mut c = pass();
            c.answers = vec![(0x1d9370, weight)];
            out.push(c);
        }
        for gate in [
            (ANIMATION + 0x68, u32::MAX),
            (ANIMATION, u32::MAX),
            (ANIMATION + 4, 0xffff_0000),
            (CHANNELS + channel, 0),
        ] {
            let mut c = pass();
            c.words = vec![gate];
            out.push(c);
        }
        out.push(case(entry, &[u32::MAX, 31, 0x612000]));
    }
    out
}

/// The bytes a callee's `ret` pops.
fn popped(target: u32) -> u32 {
    match target {
        0x1d9240 => 4,
        CALLBACK => 12,
        0x113980 => 32,
        _ => 0,
    }
}

fn clobber(cpu: &mut CpuAbi, answers: &[(u32, u32)], target: u32) {
    // The last answer for a target wins.
    let answer = answers
        .iter()
        .rev()
        .find(|a| a.0 == target)
        .map_or(0, |a| a.1);
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    cpu.eax = answer;
    match target {
        0x1d9370 => {
            cpu.xmm[0] = [0; 16];
            cpu.xmm[0][..4].copy_from_slice(&answer.to_le_bytes());
        }
        0x1d9240 => {
            cpu.xmm[2] = [0x22; 16];
            cpu.xmm[3] = [0x33; 16];
        }
        _ => {}
    }
}

/// The callees that are not bodies of this module.
fn external() -> Vec<u32> {
    let mut out: Vec<_> = targets()
        .filter(|&t| !entries().any(|e| e == t))
        .chain([CALLBACK])
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[test]
fn entries_are_in_address_order_of_their_sites() {
    assert_eq!(SITES.len(), 4);
    assert!(entries().all(|e| site_at(e).is_some()));
    assert!(
        SITES
            .iter()
            .all(|s| s.resumes.windows(2).all(|p| p[0] < p[1]))
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_pose_callback_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut pristine = image.ram.clone();
    if pristine.bytes.len() < DATA.1 as usize {
        pristine.bytes.resize(DATA.1 as usize, 0);
    }
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
        })
        .collect();
    let external = external();
    let world = world();
    for (index, case) in cases().into_iter().enumerate() {
        let label = format!("case {index}, {:#x}", case.entry);
        let mut ram = pristine.clone();
        let mut mem = Guest::new();
        mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
            .unwrap();
        for (start, end) in GLOBALS.into_iter().chain([DATA]) {
            mem.map_zeroed(start, end - start, Permissions::RW).unwrap();
        }
        assert!(ram.load(DATA.0, &vec![0; (DATA.1 - DATA.0) as usize]));
        let args = case
            .args
            .iter()
            .enumerate()
            .map(|(i, &v)| (SP + 4 + 4 * i as u32, v));
        for (a, value) in world
            .iter()
            .copied()
            .chain(case.words.iter().copied())
            .chain([(SP, HARNESS_EXIT)])
            .chain(args)
        {
            mem.set_u32(a, value).unwrap();
            assert!(ram.load(a, &value.to_le_bytes()));
        }
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        // The registers each external callee is entered with.
        let seen = Arc::new(Mutex::new(Vec::new()));
        for &target in &external {
            let answers = case.answers.clone();
            let seen = seen.clone();
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                seen.lock().unwrap().push(CpuAbi { eip: target, ..*c });
                clobber(c, &answers, target);
                ctx.memory().ret(c, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = CpuAbi {
            eip: case.entry,
            esp: SP,
            eax: 0x1111,
            ecx: 0x2222,
            edx: 0x3333,
            // The dispatch and the two passes take the object here.
            ebx: HANDLE,
            ebp: 0x6666,
            esi: 0x7777,
            edi: 0x8888,
            eflags: 0xad7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        cpu.x87.control = 0x37f;
        cpu.x87.tag = 0xffff;
        // The dispatch passes `ebx` on, so the nested unit callback sees it.
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_seen = Vec::new();
        for calls in 0.. {
            assert!(calls < 100, "{label}: the original does not return");
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                c.eip == HARNESS_EXIT || external.contains(&c.eip)
            })
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            let mut c = lifted::cpu::from_interp(&oracle);
            let target = c.eip;
            if target == HARNESS_EXIT {
                break;
            }
            expected_seen.push(c);
            let at = c.esp as usize;
            let resume = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
            clobber(&mut c, &case.answers, target);
            c.eip = resume;
            c.esp += 4 + popped(target);
            oracle = lifted::cpu::to_interp(&c);
        }
        let result = Runner { max_transfers: 500 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{label}: {result:?}"
        );
        assert_eq!(*seen.lock().unwrap(), expected_seen, "{label}: calls");
        if let Some(solves) = case.solves {
            let made = expected_seen.iter().filter(|c| c.eip == 0x113980).count();
            assert_eq!(made, solves, "{label}: solves");
        }
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        let m = rt.memory();
        let data = &ram.bytes[DATA.0 as usize..DATA.1 as usize];
        crate::callback_abi::assert_memory(&m, DATA.0, data, &label);
    }
}

/// The dispatch is also an object type's shape, so both features install on
/// one dispatch, each entry and resume claimed once.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn installs_beside_the_object_types_in_either_order() {
    use crate::object_types;
    let image = crate::callback_abi::image();
    let roots: Vec<_> = entries()
        .map(|entry| (entry, FEATURE, NAME))
        .chain(
            object_types::entries().map(|entry| (entry, object_types::FEATURE, object_types::NAME)),
        )
        .map(|(entry, feature, point)| Root {
            entry,
            point: point.into(),
            feature: feature.into(),
        })
        .collect();
    for pose_first in [false, true] {
        let mut dispatch = Dispatch::default();
        if pose_first {
            install(&mut dispatch, image.xbe, &roots).unwrap();
            object_types::install(&mut dispatch, image.xbe, &roots).unwrap();
        } else {
            object_types::install(&mut dispatch, image.xbe, &roots).unwrap();
            install(&mut dispatch, image.xbe, &roots).unwrap();
        }
        for site in SITES {
            assert_eq!(dispatch.override_name(site.entry), Some(NAME));
            for &pc in site.resumes {
                assert!(dispatch.resume_claimed(pc), "{pc:#x}");
            }
        }
        for entry in object_types::entries() {
            assert_eq!(dispatch.override_name(entry), Some(object_types::NAME));
        }
        assert!(install(&mut dispatch, image.xbe, &roots).is_err());
        assert!(object_types::install(&mut dispatch, image.xbe, &roots).is_err());
    }
}
