use super::*;

const ENTRY: u32 = 0x0026_8510;
const PER_ENTRY: u32 = 0x0026_8700;
const FULL_PERIOD: u32 = 0x0026_8840;
const SELECT_A: u32 = 0x0026_9870;
const SELECT_B: u32 = 0x0026_a210;
const SELECT_C: u32 = 0x0026_b290;
const HELPERS: [u32; 5] = [PER_ENTRY, FULL_PERIOD, SELECT_A, SELECT_B, SELECT_C];

fn lifted_calls(mem: &mut FlatMemory) -> Vec<(u32, Option<u32>)> {
    let image = lifted::image::Image::get().unwrap();
    let mut code = image.original();
    code.prime(ENTRY);
    put(mem, STACK, &EXIT.to_le_bytes());
    let mut cpu = Cpu {
        gpr: [0, 0, 0, 0, STACK, 0, 0, 0],
        eip: ENTRY,
        eflags: 2,
        mxcsr: 0x1fa0,
        ..Default::default()
    };
    let mut calls = Vec::new();
    for _ in 0..1_000_000 {
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap() {
            Flow::Call { target, .. } if HELPERS.contains(&target) => {
                let sp = cpu.gpr[4];
                let handle = match target {
                    FULL_PERIOD => None,
                    SELECT_C => mem.read_u32(sp + 4),
                    _ => Some(cpu.gpr[0]),
                };
                calls.push((target, handle));
                cpu.eip = mem.read_u32(sp).unwrap();
                cpu.gpr[4] = sp + if target == SELECT_C { 8 } else { 4 };
                cpu.gpr[0] = 0;
            }
            Flow::Return { target } if target == EXIT => return calls,
            _ => {}
        }
    }
    panic!("AI maintenance did not return");
}

#[test]
fn maintenance_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    const G: u32 = 0x0061_0000;
    const POOL: u32 = G + 0x1000;
    const BITS: u32 = G + 0x2000;
    const DATA: u32 = G + 0x3000;
    for (enabled, rate, tick) in [(0, 30i16, 3i32), (1, 30, 1), (1, 30, 3), (1, 30, 30), (1, 25, -2)] {
        let mut mem = ram.clone();
        put(&mut mem, engine::ai_update::GLOBALS, &G.to_le_bytes());
        put(&mut mem, G + 1, &[enabled]);
        put(&mut mem, G + 0x18, &7i32.to_le_bytes());
        put(&mut mem, 0x0051_0c54, &TIME.to_le_bytes());
        put(&mut mem, TIME + 2, &rate.to_le_bytes());
        put(&mut mem, TIME + 8, &tick.to_le_bytes());
        put(&mut mem, 0x0050_2420, &POOL.to_le_bytes());
        put(&mut mem, POOL + 0x20, &36u32.to_le_bytes());
        put(&mut mem, POOL + 0x24, &80u32.to_le_bytes());
        put(&mut mem, POOL + 0x38, &36u32.to_le_bytes());
        put(&mut mem, POOL + 0x44, &DATA.to_le_bytes());
        put(&mut mem, POOL + 0x48, &BITS.to_le_bytes());
        put(&mut mem, BITS, &0x0bu32.to_le_bytes());
        put(&mut mem, BITS + 4, &0x09u32.to_le_bytes());
        for (slot, active, age) in [(0, 1, 7i16), (1, 1, 7), (3, 0, 80), (32, 1, i16::MAX), (35, 1, -3)] {
            let addr = DATA + slot * 80;
            put(&mut mem, addr, &(0x8000 + slot as u16).to_le_bytes());
            put(&mut mem, addr + 0x1c, &[active]);
            put(&mut mem, addr + 0x1e, &age.to_le_bytes());
        }
        let mut g = FakeGuest::new();
        g.put(0, &mem.bytes);
        let f = |cx: entry::Cx| -> EntryFuture {
            Box::pin(async move {
                engine::ai_update::maintenance::run(&cx, 0x40).await?;
                Ok(entry::Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
        assert_eq!(run.result, Ok(entry::Ret::new(0, 0)));
        let calls: Vec<_> = run.calls.iter().map(|c| (c.target, c.eax.or_else(|| c.args.first().copied()))).collect();
        assert_eq!(calls, lifted_calls(&mut mem), "rate {rate}, tick {tick}");
        same_ram(&mem, &run.guest, "AI maintenance");
    }
}
