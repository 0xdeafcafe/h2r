use super::*;

#[test]
fn actor_teardown_matches_lifted() {
    use engine::ai_update::{teardown, GLOBALS, TEARDOWN};
    use guest_layout::{datum::layout, global::ACTORS};

    let Some(ram) = image_ram() else { return };
    const G: u32 = 0x600000;
    const HEADER: u32 = G + 0x100;
    const BITS: u32 = G + 0x200;
    const DATA: u32 = G + 0x300;
    const LINK: u32 = 0x290040;
    const UNIT: u32 = 0x1e31b0;
    let f: fn(entry::Cx) -> EntryFuture = |cx| Box::pin(async move {
        teardown::run(&cx, 0x40).await?;
        Ok(entry::Ret::new(0, 0))
    });
    for seed in 0..12u32 {
        let mut mem = ram.clone();
        for (addr, value) in [
            (GLOBALS, G), (ACTORS.base, HEADER), (HEADER + layout::DATA, DATA),
            (HEADER + layout::ELEMENT_SIZE, 0x888), (HEADER + layout::BITMAP, BITS),
            (HEADER + layout::HIGH_WATER, 12), (BITS, 0xdf7 ^ seed),
        ] {
            put(&mut mem, addr, &value.to_le_bytes());
        }
        put(&mut mem, G + 1, &[u8::from(seed != 0)]);
        for index in 0..12u32 {
            let actor = DATA + index * 0x888;
            let v = index + seed;
            put(&mut mem, actor, &(0x1234 + v as u16).to_le_bytes());
            put(&mut mem, actor + 7, &[(v & 1) as u8, 0xce, u8::from(v % 5 != 0)]);
            put(&mut mem, actor + 0x18, &(0xabcd0000 + v).to_le_bytes());
            let link = if v % 3 == 0 { u32::MAX } else { 0x98760000 + v };
            put(&mut mem, actor + 0x1c, &link.to_le_bytes());
        }
        let (actual, guest) = rust_phase(f, &mem);
        let expected = lifted_phase(TEARDOWN, &[LINK, UNIT], &mut mem);
        // EDI holds the unit only on the unit-cleanup branch.
        let inputs = |v: &[Stubbed]| v.iter().map(|&(t, edi)| (t, if t == UNIT { edi } else { 0 })).collect::<Vec<_>>();
        assert_eq!(inputs(&actual), inputs(&expected), "seed {seed}");
        same_ram(&mem, &guest, &format!("teardown seed {seed}"));
    }
}
