use super::*;
use engine::ai_update::player_slots;
use engine::players_phases::{OBJECTS, PLAYERS};

#[test]
fn player_ai_slots_match_lifted() {
    let Some(ram) = image_ram() else { return };
    const SLOT: u32 = 0x600000;
    const PLAYER: u32 = 0x601000;
    const HEADERS: u32 = 0x602000;
    const UNIT: u32 = 0x603000;
    const VEHICLE: u32 = 0x604000;
    const TARGET: u32 = 0x605000;
    const PLAYER_ID: u32 = 0x1357_0001;
    const UNIT_ID: u32 = 0x2468_0003;
    const VEHICLE_ID: u32 = 0x1122_0002;
    const TARGET_ID: u32 = 0x3344_0001;
    let basis = points::OBJECT_WORLD_BASIS.base;
    let dialogue = points::AI_DIALOGUE_STIMULUS.base;
    let mut seed = 0x1c81c0u32;
    for case in 0..12 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut mem = ram.clone();
        let slot = SLOT + 0x1c * (case % 2);
        let up = if case % 2 == 0 { -1.0f32 } else { 1.0 };
        for (at, value) in [
            (0x4f55cc, SLOT), (SLOT, u32::MAX), (SLOT + 0x1c, u32::MAX),
            (slot, PLAYER_ID), (PLAYERS, PLAYER - 0x100), (PLAYER - 0x100 + 0x44, PLAYER),
            (PLAYER + 0x21c + 0x2c, if case == 0 { u32::MAX } else { UNIT_ID }),
            (OBJECTS, HEADERS - 0x100), (HEADERS - 0x100 + 0x44, HEADERS),
            (HEADERS + 12 * 3 + 8, UNIT), (HEADERS + 12 * 2 + 8, VEHICLE),
            (HEADERS + 12 + 8, TARGET), (UNIT + 0x14, VEHICLE_ID),
            (slot + 4, if case == 1 { u32::MAX } else { TARGET_ID }),
            (VEHICLE + 0x248, if case == 6 { u32::MAX } else { UNIT_ID }),
            (0x510c54, TARGET + 0x100), (0x45e22c, 0.25f32.to_bits()),
            (0x45dbd4, 3.0f32.to_bits()), (TARGET + 0x3c, 1.0f32.to_bits()),
            (STACK - 0x34 + 0x24, up.to_bits()),
        ] {
            put(&mut mem, at, &value.to_le_bytes());
        }
        for offset in [0x30, 0x34, 0x38] {
            put(&mut mem, UNIT + offset, &0f32.to_le_bytes());
            let delta = if case == 3 { 0.0 } else { (seed % 20 + 8) as f32 };
            put(&mut mem, TARGET + offset, &delta.to_le_bytes());
        }
        let ticks = [0i16, -1, 1, 3, 8][case as usize % 5];
        put(&mut mem, slot + 10, &ticks.to_le_bytes());
        put(&mut mem, slot + 8, &(seed as u16).to_le_bytes());
        put(&mut mem, slot + 0x18, &[4, u8::from(case == 8 || case == 10)]);
        put(&mut mem, VEHICLE + 0x34c, &[seed as u8]);
        put(&mut mem, VEHICLE + 0x34f, &[1]);
        put(&mut mem, TARGET + 0x102, &1i16.to_le_bytes());
        put(&mut mem, UNIT + 0x1fc, &(if case == 4 { -1i16 } else { 0 }).to_le_bytes());
        put(&mut mem, HEADERS + 12 * 2 + 3, &[u8::from(case != 2)]);

        let mut guest = FakeGuest::new();
        guest.put(0, &mem.bytes);
        let body = |cx: entry::Cx| -> EntryFuture {
            Box::pin(async move {
                player_slots::run(&cx, 0).await?;
                Ok(entry::Ret::new(0, 0))
            })
        };
        let ours = entry::testing::run(&body, guest, Regs { esp: STACK, ..Default::default() }, |call, _| {
            if call.target == basis {
                assert_eq!(call.eax, Some(VEHICLE_ID));
                assert_eq!(call.esi, Some(STACK - 0x34 + 0x28));
                assert_eq!(call.edi, Some(STACK - 0x34 + 0x1c));
            } else {
                assert_eq!(call.target, dialogue);
                let event = if up > 0.0 { 0x55 } else { 0x57 };
                assert_eq!(call.args, [event, UNIT_ID, u32::MAX, u32::MAX, u32::MAX, 0]);
            }
            Regs::default()
        });
        assert_eq!(ours.result, Ok(entry::Ret::new(0, 0)));
        let lifted = lifted_phase_popping(0x1c81c0, &[basis, dialogue], &[(dialogue, 24)], &mut mem);
        assert_eq!(ours.calls.iter().map(|c| c.target).collect::<Vec<_>>(),
                   lifted.iter().map(|c| c.0).collect::<Vec<_>>(), "case {case}");
        same_ram(&mem, &ours.guest, &format!("player AI slot {case}"));
    }
}
