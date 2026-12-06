use super::*;
use engine::ai_update::{actors, GLOBALS};
use guest_layout::global::ACTORS;

const ACTOR_UPDATE: u32 = 0x001e_2f50;
const G: u32 = 0x0060_0000;
const HEADER: u32 = G + 0x1000;
const BITS: u32 = HEADER + 0x100;
const DATA: u32 = HEADER + 0x1000;

fn argument_kind(target: u32) -> Option<(bool, u32)> {
    match target {
        0x0029_59c0 => Some((false, 0)),
        0x001e_35f0 | 0x001e_34e0 => Some((true, 0)),
        0x001e_2a90 | 0x000b_8540 | 0x0028_e200 | 0x001e_3b60 => Some((false, 4)),
        _ => None,
    }
}

fn actor_lifted(mem: &mut FlatMemory, accepted: u32) -> Vec<(u32, u32)> {
    let mut code = lifted::image::Image::get().unwrap().original();
    code.prime(ACTOR_UPDATE);
    put(mem, STACK, &EXIT.to_le_bytes());
    let mut cpu = Cpu {
        eip: ACTOR_UPDATE, gpr: [0, 0, 0, 0, STACK, 0, 0, 0], eflags: 2,
        mxcsr: 0x1fa0, ..Default::default()
    };
    let mut calls = Vec::new();
    for _ in 0..200_000 {
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap() {
            Flow::Call { target, .. } => {
                if let Some((eax, pop)) = argument_kind(target) {
                    let sp = cpu.gpr[4];
                    let arg = if eax { cpu.gpr[0] } else if pop == 4 {
                        mem.read_u32(sp + 4).unwrap()
                    } else { 0 };
                    calls.push((target, arg));
                    cpu.eip = mem.read_u32(sp).unwrap();
                    cpu.gpr[4] = sp + 4 + pop;
                    cpu.gpr[0] = accepted;
                }
            }
            Flow::Return { target: EXIT } => return calls,
            _ => {}
        }
    }
    panic!("actor update did not return");
}

#[test]
fn actor_update_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    for (mask, cursor, accepted) in [
        (0u32, -1i16, 0u32), (0x55, 1, 0), (0x3ff, -1, 1),
        (0x3ff, 7, 0x100), (0x3ff, 9, 0x101), (0x1f, 2, 1),
    ] {
        let mut mem = ram.clone();
        put(&mut mem, GLOBALS, &G.to_le_bytes());
        put(&mut mem, G, &[0xaf; 0x400]);
        put(&mut mem, G + 0x368, &cursor.to_le_bytes());
        put(&mut mem, ACTORS.base, &HEADER.to_le_bytes());
        for (offset, value) in [(0x20, 16u32), (0x24, 0x888), (0x38, 10), (0x44, DATA), (0x48, BITS)] {
            put(&mut mem, HEADER + offset, &value.to_le_bytes());
        }
        put(&mut mem, BITS, &mask.to_le_bytes());
        for i in 0..10u32 {
            let actor = DATA + i * 0x888;
            put(&mut mem, actor, &(0x8900 + i as u16).to_le_bytes());
            // `1e46c0` passes over an actor whose byte `+9` is clear.
            put(&mut mem, actor + 9, &[u8::from(i % 3 != 1)]);
            put(&mut mem, actor + 0xd, &[u8::from(i % 2 == 0)]);
            put(&mut mem, actor + 0x18, &(if i % 4 == 0 { u32::MAX } else { i + 20 }).to_le_bytes());
            put(&mut mem, actor + 0x1c, &(i + 40).to_le_bytes());
            put(&mut mem, actor + 0x48, &[0x5a]);
            put(&mut mem, actor + 0x84, &((i as i16 % 4) - 1).to_le_bytes());
        }
        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        let f = |cx: entry::Cx| -> EntryFuture {
            Box::pin(async move {
                actors::run(&cx, 0x40).await?;
                Ok(entry::Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&f, guest, Regs { esp: STACK, ..Default::default() },
            |_, _| Regs { eax: accepted, ..Default::default() });
        assert_eq!(run.result, Ok(entry::Ret::new(0, 0)));
        let calls: Vec<_> = run.calls.iter().map(|c| {
            (c.target, c.eax.or(c.args.first().copied()).unwrap_or(0))
        }).collect();
        assert_eq!(calls, actor_lifted(&mut mem, accepted), "mask {mask:#x} cursor {cursor}");
        same_ram(&mem, &run.guest, "actor update");
    }
}
