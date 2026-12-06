use super::*;
use engine::ai_update::{GLOBALS, slot_updates::{self, ARRAY, UPDATE_SLOT}};
use guest_layout::datum::layout;

#[test]
fn live_slot_handles_match_lifted() {
    let Some(image) = lifted::image::Image::get() else { return };
    const ENTRY: u32 = 0x0029_3830;
    const G: u32 = 0x0060_1000;
    const HEADER: u32 = G + 0x100;
    const DATA: u32 = HEADER + 0x100;
    const BITS: u32 = DATA + 0x1000;
    let mut seed = 0x293830u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for (enabled, high_water, disable_after_first) in [
        (false, 64i32, false), (true, 0, false), (true, 34, false), (true, 64, true),
    ] {
        let mut mem = image.ram.clone();
        mem.bytes.truncate(RAM);
        for (at, value) in [
            (GLOBALS, G), (ARRAY, HEADER), (HEADER + layout::ELEMENT_SIZE, 40),
            (HEADER + layout::DATA, DATA), (HEADER + layout::BITMAP, BITS),
            (HEADER + layout::HIGH_WATER, high_water as u32),
            (BITS, random() | 1 << 31), (BITS + 4, random() | 1),
            (STACK, EXIT),
        ] {
            put(&mut mem, at, &value.to_le_bytes());
        }
        put(&mut mem, G + 1, &[u8::from(enabled)]);
        for slot in 0..64 {
            put(&mut mem, DATA + 40 * slot, &(random() as u16).to_le_bytes());
        }

        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        let body = |cx: entry::Cx| -> EntryFuture {
            Box::pin(async move {
                slot_updates::run(&cx, 0).await?;
                Ok(entry::Ret::new(0, 0))
            })
        };
        let ours = entry::testing::run(&body, guest, Regs { esp: STACK, ..Default::default() }, |_, m| {
            if disable_after_first {
                m.set_u8(G + 1, 0).unwrap();
            }
            Regs::default()
        });
        assert_eq!(ours.result, Ok(entry::Ret::new(0, 0)));

        let mut code = image.original();
        code.prime(ENTRY);
        let mut cpu = Cpu { eip: ENTRY, eflags: 2, ..Default::default() };
        cpu.gpr[4] = STACK;
        let mut expected = Vec::new();
        for _ in 0..100_000 {
            match lifted::code::step(&mut code, &mut cpu, &mut mem).unwrap() {
                Flow::Call { target, .. } => {
                    expected.push((target, Some(cpu.gpr[3])));
                    assert_eq!(target, UPDATE_SLOT);
                    if disable_after_first {
                        put(&mut mem, G + 1, &[0]);
                    }
                    cpu.eip = mem.read_u32(cpu.gpr[4]).unwrap();
                    cpu.gpr[4] += 4;
                }
                Flow::Return { target } if target == EXIT => break,
                _ => {}
            }
        }
        assert_eq!(cpu.eip, EXIT);
        assert_eq!(ours.calls.iter().map(|c| (c.target, c.ebx)).collect::<Vec<_>>(), expected);
        same_ram(&mem, &ours.guest, "AI live slot iteration");
    }
}
