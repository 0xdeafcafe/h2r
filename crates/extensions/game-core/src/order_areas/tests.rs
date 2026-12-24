use super::*;
use guest_layout::{
    entry::{EntryFuture, Regs, testing},
    testing::FakeGuest,
    view::fake,
};
use super::rules::{DESCRIPTOR, FIRST, GUARD, MARKER, PURSUIT, SEARCH};

guest_layout::record! {
    pub struct Squad: 0x98 {
        order @ 0x2a: u16,
    }
}

const SCNR: u32 = 0x30000;
const ORDERS: u32 = 0x40000;
const REFS: u32 = 0x50000;
const ZONE: u32 = 0x60000;
const AREAS: u32 = 0x70000;

fn fixture() -> (FakeGuest, u32, Actor, u32, Actor, u32) {
    let mut m = FakeGuest::new();
    let actors = fake::datums::<Actor>(&mut m, 0x10000, 2);
    let squads = fake::datums::<Squad>(&mut m, 0x20000, 1);
    let (one, a) = fake::push(&mut m, &actors);
    let (two, b) = fake::push(&mut m, &actors);
    let (squad, s) = fake::push(&mut m, &squads);
    m.put_u32(ACTORS.base, actors.array.addr)
        .put_u32(SQUADS, squads.array.addr)
        .put_u32(SCENARIO.base, SCNR)
        .put_u32(SCNR + 0x240, 5)
        .put_u32(SCNR + 0x244, ORDERS)
        .put_u32(SCNR + 0x168, 1)
        .put_u32(SCNR + 0x16c, ZONE)
        .put_u32(ZONE + 0x30, 3)
        .put_u32(ZONE + 0x34, AREAS)
        .put_u16(s.addr + 0x2a, 0)
        .put_u8(s.addr + 0x60, 0)
        .put_u32(s.addr + 0x80, u32::MAX);
    m.map(ORDERS, 5 * 0x7c);
    m.map(AREAS, 3 * 0x88);
    m.map(REFS, 3 * 8);
    m.put_u16(
        ORDERS + DESCRIPTOR as u32,
        MARKER | SEARCH | GUARD | PURSUIT,
    )
    .put_u16(ORDERS + FIRST as u32, 2);
    for i in 0..3 {
        let order = ORDERS + (i + 2) * 0x7c;
        m.put_u32(order + 0x54, 1)
            .put_u32(order + 0x58, REFS + 8 * i)
            .put_u16(REFS + 8 * i + 6, i as u16)
            .put_u16(AREAS + i * 0x88 + 0x38, 10 * i as u16)
            .put_u16(AREAS + i * 0x88 + 0x3a, 5);
    }
    for actor in [a, b] {
        m.put_u32(actor.addr + 0x30, squad.raw())
            .put_u8(actor.addr + 0x3f2, 0)
            .put_u32(actor.addr + 0x858, u32::MAX)
            .put_u32(actor.addr + 0x26c, u32::MAX)
            .put_u16(actor.addr + 0x190, 1)
            .put_u16(actor.addr + 0x90, 34);
    }
    m.put_u16(a.addr + 0xd0, 5).put_u16(b.addr + 0xd0, 38);
    (m, one.raw(), a, two.raw(), b, s.addr)
}

#[test]
fn task_areas_are_per_actor_and_track_current_order() {
    let (mut m, one, a, two, _, squad) = fixture();
    let guard = select(&m, one, None).unwrap();
    let pursuit = select(&m, two, None).unwrap();
    assert_eq!(guard.list.areas[0].index, 1);
    assert_eq!(pursuit.list.areas[0].index, 2);
    assert!(guard.contains(&m, 14, true).unwrap());
    assert!(!guard.contains(&m, 15, false).unwrap());
    assert!(!guard.contains(&m, 24, false).unwrap());
    assert!(pursuit.contains(&m, 24, false).unwrap());
    assert!(!pursuit.contains(&m, 0x10018, false).unwrap());
    m.put_u16(a.addr + 0xd0, 35);
    assert_eq!(select(&m, one, None).unwrap().list.areas[0].index, 0);
    assert_eq!(m.u16(squad + 0x2a), Ok(0));
    // The other posture has just a pursuit list.
    m.put_u16(squad + 0x2a, 1)
        .put_u16(ORDERS + 0x7c + DESCRIPTOR as u32, MARKER | PURSUIT)
        .put_u16(ORDERS + 0x7c + FIRST as u32, 3);
    assert!(select(&m, one, None).is_none());
    assert_eq!(select(&m, two, None).unwrap().list.areas[0].index, 1);
}

#[test]
fn stock_orders_commands_and_explicit_areas_bypass_the_extension() {
    let (mut m, one, a, _, _, squad) = fixture();
    assert!(select(&m, one, Some(a.squad(&m).unwrap())).is_some());
    assert!(select(&m, one, Some(555)).is_none());
    m.put_u16(a.addr + 0xd0, 15); // fight
    assert!(select(&m, one, None).is_none());
    m.put_u16(a.addr + 0xd0, 5).put_u32(a.addr + 0x858, 123);
    assert!(select(&m, one, None).is_none());
    m.put_u32(a.addr + 0x858, u32::MAX).put_u32(squad + 0x80, 2);
    assert!(select(&m, one, None).is_none());
    m.put_u32(squad + 0x80, u32::MAX).put_u8(squad + 0x60, 1);
    assert!(select(&m, one, None).is_none());
    m.put_u8(squad + 0x60, 0).put_u8(ORDERS + 0x24, 0x20);
    assert!(select(&m, one, None).is_none());
    m.put_u8(ORDERS + 0x24, 0).put_u16(REFS + 8 + 6, 3);
    assert!(select(&m, one, None).is_none());
    m.put_u16(REFS + 8 + 6, 1)
        .put_u32(ORDERS + 3 * 0x7c + 0x54, 0);
    assert!(select(&m, one, None).is_none());
    m.put_u32(ORDERS + 3 * 0x7c + 0x54, 1);
    assert!(select(&m, one, None).is_some());
    m.put_u16(ORDERS + DESCRIPTOR as u32, 0);
    assert!(select(&m, one, None).is_none());
}

#[test]
fn candidate_walk_uses_native_placement_and_target_flag_membership() {
    let (mut m, one, a, _, _, _) = fixture();
    let esp = 0x80000;
    let query = 0x90000;
    m.put_u32(esp + 12, 0x91000)
        .put_u32(esp + 16, 0x92000)
        .put_u32(esp + 20, 512)
        .put_u32(esp + 24, query)
        .put_u8(query + 0x69c, 1)
        .put_u16(query + 0x69e, 0)
        .put_u8(AREAS + 0x88 + 0x20, 1);
    let selected = select(&m, one, None).unwrap();
    assert!(!selected.contains(&m, 12, true).unwrap());
    m.put_u32(a.addr + 0x26c, 88);
    // The actor's fields are read when the list is selected.
    let selected = select(&m, one, None).unwrap();
    assert!(selected.contains(&m, 12, true).unwrap());
    let run = testing::run(
        &move |cx| -> EntryFuture {
            let selected = cx.read(|m| select(m, one, None)).unwrap();
            Box::pin(walk(cx, one, selected))
        },
        m,
        Regs {
            esp,
            ..Default::default()
        },
        |call, m| {
            assert_eq!(call.target, PLACE_AREA);
            assert_eq!(call.args, [one, 0, 1, 0x91000, 0x92000, 512, query, 0]);
            assert_eq!(m.u16(query + 0x69e), Ok(5));
            Regs::default()
        },
    );
    assert_eq!(run.result, Ok(Ret::new(1, 24)));
    assert_eq!(run.calls.len(), 1);
}
