use super::*;

#[test]
fn scheduled_squad_updates_match_lifted() {
    use engine::ai_update::{GLOBALS, squads};
    let Some(ram) = image_ram() else { return };
    const HEADER: u32 = TIME + 0x300;
    const DATA: u32 = TIME + 0x1000;
    const BITMAP: u32 = TIME + 0x3000;
    const UPDATE: u32 = 0x203360;
    let stubs = [0x201df0, 0x201ea0, 0x202370, 0x2024c0, 0x202720, UPDATE];
    let f: fn(entry::Cx) -> EntryFuture = |cx| Box::pin(async move {
        squads::run(&cx, 0x40).await?;
        Ok(entry::Ret::new(0, 0))
    });
    for (tick, rate, enabled) in [(0i32, 30i16, 1), (10, 30, 1), (30, 30, 1),
                                  (-1, 31, 1), (0, 30, 0), (i32::MAX, 29, 1)] {
        let mut mem = ram.clone();
        put(&mut mem, 0x510c54, &TIME.to_le_bytes());
        put(&mut mem, TIME + 2, &rate.to_le_bytes());
        put(&mut mem, TIME + 8, &tick.to_le_bytes());
        put(&mut mem, GLOBALS, &(TIME + 0x200).to_le_bytes());
        put(&mut mem, TIME + 0x201, &[enabled]);
        put(&mut mem, 0x51e9d8, &HEADER.to_le_bytes());
        for (off, val) in [(0x20, 36u32), (0x24, 0x98), (0x38, 36),
                           (0x44, DATA), (0x48, BITMAP)] {
            put(&mut mem, HEADER + off, &val.to_le_bytes());
        }
        // Occupied indices 0, 1, 5, 15, 30 and 35. Index 15 is unflagged.
        put(&mut mem, BITMAP, &0x4000_8023u32.to_le_bytes());
        put(&mut mem, BITMAP + 4, &8u32.to_le_bytes());
        for i in [0, 1, 5, 15, 30, 35] {
            put(&mut mem, DATA + i * 0x98, &[7, 0, if i == 15 { 0 } else { 0x80 }]);
        }

        let mut g = FakeGuest::new();
        g.put(0, &mem.bytes);
        let ours = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() },
                                        |_, _| Regs::default());
        assert_eq!(ours.result, Ok(entry::Ret::new(0, 0)));
        let lifted = lifted_phase_popping(0x201c80, &stubs, &[(UPDATE, 4)], &mut mem);
        assert_eq!(ours.calls.iter().map(|c| c.target).collect::<Vec<_>>(),
                   lifted.iter().map(|c| c.0).collect::<Vec<_>>());
        let stagger = (f32::from(rate) * 0.5).round_ties_even() as i32;
        let expected: Vec<_> = [0i32, 1, 5, 30, 35].into_iter()
            .filter(|&i| enabled != 0 && tick.wrapping_add(i) % stagger == 0)
            .map(|i| vec![i as u32]).collect();
        assert_eq!(ours.calls.iter().filter(|c| c.target == UPDATE)
                       .map(|c| c.args.clone()).collect::<Vec<_>>(), expected);
        same_ram(&mem, &ours.guest, "squad schedule");
    }
}
