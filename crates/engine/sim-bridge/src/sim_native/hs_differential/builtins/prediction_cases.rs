//! Capture the call the evaluator makes after unpacking its arguments.
//! The streaming system is outside this fixture. Return from its entry
//! with the callee's stack adjustment and run the real HS epilogue.
use super::{Case, Cpu, HARNESS_EXIT, Oracle, STACK, World};
use sim_script::natives::sound::{SoundCall, SoundThen};

pub(super) fn cases(w: &World, game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {
    let mut add = |evaluate, arguments: &[u32]| {
        cases.push(Case {
            evaluate,
            arguments: arguments.to_vec(),
            game,
            pokes: Vec::new(),
        });
    };
    for list in [w.lists[0], w.lists[1], u32::MAX] {
        add(0x2a23c0, &[list]);
    }
    for tag in [0, 0x1234_0001, u32::MAX] {
        add(0x2a2470, &[tag]);
        add(0x2a2910, &[tag]);
        add(0x2a2970, &[tag]);
    }
    for xyz in [
        [0, 1, 2],
        [0x8000_0000, 0x3f80_0000, 0xc000_0000],
        [0x7fc0_0001, 0, u32::MAX],
    ] {
        add(0x2a28c0, &xyz);
    }
    for bsp in [0, 3, 0xffff] {
        add(0x2ac550, &[bsp, 0x1234_5678]);
    }
}

pub(super) fn is_prediction(entry: u32) -> bool {
    matches!(entry, 0x2a23c0 | 0x2a2470 | 0x2a28c0 | 0x2a2910 | 0x2a2970 | 0x2ac550)
}

pub(super) fn capture(o: &mut Oracle, entry: u32, args: &[u32]) -> Option<SoundCall> {
    let mut cpu = Cpu {
        eip: entry,
        ..Cpu::default()
    };
    cpu.x87.control = o.x87_control;
    cpu.gpr[4] = STACK;
    for (i, word) in std::iter::once(HARNESS_EXIT).chain(args.iter().copied()).enumerate() {
        assert!(o.ram.load(STACK + 4 * i as u32, &word.to_le_bytes()));
    }
    let mut captured = None;
    for _ in 0..o.budget {
        let sp = cpu.gpr[4];
        if cpu.eip == HARNESS_EXIT {
            assert_eq!(sp, STACK + 4 + 4 * args.len() as u32);
            return captured;
        }
        let mut call = SoundCall::new(cpu.eip, SoundThen::Void);
        match cpu.eip {
            0x2a03d0 => call.ecx = Some(cpu.gpr[1]),
            0x16e5e0 => call.edi = cpu.gpr[7],
            0x2a0470 => call.xmm.push((0, cpu.xmm[0] as u32)),
            0x2a04f0 => call.eax = cpu.gpr[0],
            0x16e5a0 => {
                call.ecx = Some(cpu.gpr[1] & 0xffff);
                call.eax = cpu.gpr[0];
            }
            _ => {
                lifted::code::step_original(&mut o.code, &mut cpu, &mut o.ram).unwrap();
                continue;
            }
        }
        let pop = match cpu.eip {
            0x2a03d0 | 0x16e5e0 => 4,
            0x2a0470 => 8,
            _ => 0,
        };
        call.stack = (0..pop / 4).map(|i| o.ram.read_u32(sp + 4 + i * 4).unwrap()).collect();
        assert!(captured.replace(call).is_none(), "{entry:#x} called twice");
        cpu.eip = o.ram.read_u32(sp).unwrap();
        cpu.gpr[4] = sp + 4 + pop;
    }
    panic!("prediction evaluator {entry:#x} did not return")
}
