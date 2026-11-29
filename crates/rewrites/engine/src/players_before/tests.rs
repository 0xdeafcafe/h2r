use super::*;
use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::testing::FakeGuest;

const STACK: u32 = 0x0030_0000;
const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0061_0000;
const BITS: u32 = 0x0062_0000;
const ENG: u32 = 0x0063_0000;
const RNG_AT: u32 = 0x0064_0000;
const CFG: u32 = 0x0065_0000;
const RECORD: u32 = 0x0066_0000;

fn guest(mode: u32, machine: u8) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000)
        .map(0x004e_0000, 0x10000)
        .map(0x0050_2000, 0x1000)
        .map(0x0051_0000, 0x1000)
        .map(0x0054_7000, 0x1000);
    g.map(ARRAY, 0x100)
        .map(DATA, 0x1000)
        .map(BITS, 0x100)
        .map(ENG, 0x2000)
        .map(RNG_AT, 0x10)
        .map(CFG, 0x10);
    g.map(RECORD, 0x400)
        .map(0x0068_0000, 0x100)
        .map(0x004c_e000, 0x2000)
        .map(0x0055_e000, 0x1000);
    g.put_u32(PLAYERS, ARRAY)
        .put_u32(ENGINE, ENG)
        .put_u32(RNG, RNG_AT)
        .put_u32(CONFIG, CFG);
    g.put_u32(ARRAY + 0x38, 2)
        .put_u32(ARRAY + 0x48, BITS)
        .put_u32(ARRAY + 0x24, PLAYER_SIZE)
        .put_u32(ARRAY + 0x44, DATA);
    g.put_u32(ENG + 8, mode)
        .put_u8(ENG + 0xc, machine)
        .put_u32(ENG + 0x1bc, 90);
    g.put_u16(CFG + 2, 30);
    g.put_u32(GLOBALS, 0x0068_0000)
        .put_u32(0x004e_9ae8, 0x006a_0000)
        .map(0x006a_0000, 0x1000);
    g
}

fn spawn_ok(c: &GuestCall, _m: &mut dyn GuestMemory) -> Regs {
    Regs {
        eax: (c.target == SPAWN_OK) as u32,
        ..Default::default()
    }
}

fn spawn_fails(_: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    Regs::default()
}

fn tick(g: FakeGuest, answer: fn(&GuestCall, &mut dyn GuestMemory) -> Regs) -> entry::testing::Run {
    let f = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            run(&cx, 0x40, RECORD).await?;
            Ok(Ret::new(0, 4))
        })
    };
    entry::testing::run(
        &f,
        g,
        Regs {
            esp: STACK,
            ..Default::default()
        },
        answer,
    )
}

fn targets(r: &entry::testing::Run) -> Vec<u32> {
    r.calls.iter().map(|c| c.target).collect()
}

#[test]
fn the_pick_follows_the_generator() {
    assert_eq!(pick(0, 1), (LCG_ADD, 0));
    let next = 5u32.wrapping_mul(LCG_MUL).wrapping_add(LCG_ADD);
    assert_eq!(pick(5, 3), (next, (next >> 16) % 3));
}

#[test]
fn the_respawn_timer_rounds_to_nearest_even() {
    assert_eq!(respawn_timer(90, 30), 2700);
    assert_eq!(fistp(2.5), 2);
    assert_eq!(fistp(3.5), 4);
    assert_eq!(fistp(f32::INFINITY), i32::MIN);
}

#[test]
fn an_empty_array_runs_the_prologue_and_tail_only() {
    let r = tick(guest(2, 0), spawn_ok);
    assert!(r.result.is_ok());
    assert!(
        targets(&r).is_empty(),
        "the prologue, the co-op walk and the leaves are Rust"
    );
}

#[test]
fn a_waiting_player_joins_the_pick_and_spawns() {
    let mut g = guest(2, 0);
    g.put_u32(BITS, 0b10)
        .put_u16(DATA + PLAYER_SIZE + 2, 1)
        .put_u32(DATA + PLAYER_SIZE + 0x2c, u32::MAX);
    g.put_u16(DATA + PLAYER_SIZE, 0x7fff);
    let r = tick(g, spawn_ok);
    assert_eq!(targets(&r), [SPAWN_OK, SPAWN_OK, SPAWN_AT, SPAWN_DONE]);
    assert_eq!(r.calls[2].args, vec![0x7fff_0001]);
}

#[test]
fn a_client_machine_respawns_instead() {
    let mut g = guest(2, 4);
    g.put_u32(BITS, 0b1)
        .put_u16(DATA + 2, 1)
        .put_u32(DATA + 0x2c, u32::MAX);
    let r = tick(g, spawn_ok);
    assert_eq!(targets(&r), [RESPAWN_A]);
}

static SPAWN_CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The scan's `15dd40` says yes, the pick's says no.
fn first_yes(c: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    let n = if c.target == SPAWN_OK {
        SPAWN_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    } else {
        9
    };
    Regs {
        eax: (n == 0) as u32,
        ..Default::default()
    }
}

#[test]
fn a_spawn_refused_at_the_pick_sets_the_respawn_timer() {
    let mut g = guest(2, 0);
    // Flags 9: alive, spawns (bit 3); no unit, no spare unit.
    g.put_u32(BITS, 0b1)
        .put_u16(DATA + 2, 9)
        .put_u32(DATA + 0x2c, u32::MAX)
        .put_u32(DATA + 0x30, u32::MAX);
    let r = tick(g, first_yes);
    assert!(r.result.is_ok());
    assert_eq!(targets(&r), [SPAWN_OK, SPAWN_OK]);
    assert_eq!(r.guest.u32(DATA + 0x164).unwrap(), 2700);
}

#[test]
fn a_client_scan_without_the_spawn_flag_does_nothing() {
    let mut g = guest(1, 0);
    g.put_u32(BITS, 0b1)
        .put_u16(DATA + 2, 1)
        .put_u32(DATA + 0x2c, u32::MAX)
        .put_u32(DATA + 0x30, u32::MAX);
    let r = tick(g, spawn_fails);
    // Mode 1, no flag 8: `138820` says no (`[E+0x134]` clear), so the
    // co-op respawn does not start.
    assert!(targets(&r).is_empty());
    assert_eq!(r.guest.u8(0x0068_0000 + 0x9e).unwrap(), 0);
}

#[test]
fn a_campaign_scan_starts_the_coop_respawn() {
    let mut g = guest(1, 0);
    g.put_u8(ENG + 0x134, 1)
        .put_f32(0x0045_dbd4, 2.0)
        .put_u8(0x004f_55e7, 0);
    g.put_u32(BITS, 0b1)
        .put_u16(DATA + 2, 1)
        .put_u32(DATA + 0x2c, u32::MAX)
        .put_u32(DATA + 0x30, u32::MAX);
    let r = tick(g, spawn_fails);
    assert!(r.result.is_ok(), "{:?}", r.result);
    // 30 * 2.0 = 60 ticks, then the walk's countdown takes one.
    let gl = 0x0068_0000;
    assert_eq!(
        (
            r.guest.u8(gl + 0x9e).unwrap(),
            r.guest.u32(gl + 0xa0).unwrap()
        ),
        (1, 59)
    );
    // Waiting: the reason is 3 and nothing is called.
    assert_eq!(r.guest.u16(gl + 0x9c).unwrap(), 3);
    assert!(targets(&r).is_empty());
}

/// The co-op checks say no; the spawn and the placing say yes.
fn spawn_and_place(c: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    let yes = matches!(c.target, SPAWN_AT | COOP_PLACE);
    Regs {
        eax: yes as u32,
        ..Default::default()
    }
}

#[test]
fn the_coop_walk_spawns_waiting_players_at_a_live_unit() {
    let mut g = guest(1, 0);
    let gl = 0x0068_0000;
    g.put_u8(gl + 0x9e, 1);
    // Player 0 waits; player 1 has a unit (object 2) standing at (1, 2, 3).
    g.put_u32(BITS, 0b11)
        .put_u16(DATA, 0x7000)
        .put_u16(DATA + 2, 1)
        .put_u32(DATA + 0x2c, u32::MAX);
    g.put_u16(DATA + PLAYER_SIZE, 0x7001)
        .put_u16(DATA + PLAYER_SIZE + 2, 1)
        .put_u32(DATA + PLAYER_SIZE + 0x2c, 0x8000_0002);
    g.put_u32(DATA + PLAYER_SIZE + 0x30, u32::MAX)
        .put_u32(DATA + 0x30, u32::MAX);
    let (table, slots, obj) = (0x0069_0000, 0x0069_1000, 0x0069_8000);
    g.put_u32(0x004e_0300, table)
        .put_u32(table + 0x44, slots)
        .put_u32(slots + 2 * 12 + 8, obj)
        .map(obj, 0x400);
    g.put_u32(obj + 0x14, u32::MAX)
        .put_f32(obj + 0x30, 1.0)
        .put_f32(obj + 0x34, 2.0)
        .put_f32(obj + 0x38, 3.0);
    let r = tick(g, spawn_and_place);
    assert!(r.result.is_ok(), "{:?}", r.result);
    // Mode 1: player 0 has no flag 8 and `138820` says no; then the walk.
    assert_eq!(
        targets(&r),
        [COOP_BLOCKER, COOP_AI_NEAR, SPAWN_AT, COOP_PLACE]
    );
    let (spawn, place) = (&r.calls[2], &r.calls[3]);
    assert_eq!(
        (spawn.args.clone(), spawn.ebx),
        (vec![0x7000_0000], Some(0x7000_0000))
    );
    assert_eq!(place.args, vec![0x8000_0002]);
    let at = place.esi.unwrap();
    assert_eq!(r.guest.vec3(at).unwrap(), [1.0, 2.0, 3.0]);
    assert_eq!(
        r.guest.u8(gl + 0x9e).unwrap(),
        0,
        "every waiting player went in"
    );
}

#[test]
fn the_prologue_clears_a_machine_that_left() {
    let mut g = guest(2, 0);
    // Networked, the network up; the player's machine is not the local one
    // and no slot has it.
    let net = 0x004c_e800;
    g.put_u8(0x004c_f770, 1)
        .put_u32(0x004c_f77c, net)
        .put_u32(net + 8, 1);
    g.put_u32(BITS, 0b1)
        .put_u16(DATA + 2, 1)
        .put_u32(DATA + 0x2c, u32::MAX)
        .put_u32(DATA + 0x30, u32::MAX);
    g.put(DATA + 0x14, &[1, 2, 3, 4, 5, 6]);
    let r = tick(g, spawn_fails);
    assert!(r.result.is_ok(), "{:?}", r.result);
    assert_eq!(r.guest.u16(DATA + 2).unwrap(), 0, "bit 0 clears");
    assert!(
        targets(&r).is_empty(),
        "no engine: no virtual, no entity mark"
    );
}

#[test]
fn the_prologue_tells_the_engine_of_a_machine_that_came() {
    let mut g = guest(2, 0);
    let (game, engine, vtable, virt) = (0x0073_0000, 0x0074_0000, 0x0074_0100, 0x0075_0000);
    g.put_u32(0x004e_9ae8, game)
        .put_u32(game + 0xc14, 0)
        .put_u32(0x0055_e4d0, engine);
    g.put_u32(engine, vtable)
        .put_u32(vtable + PRESENCE_VIRTUAL, virt)
        .put_u32(game + 0x2c, u32::MAX);
    // Off the network every machine is present; `+2` bit 0 is clear.
    g.put_u32(BITS, 0b1)
        .put_u16(DATA, 0x7000)
        .put_u16(DATA + 2, 0)
        .put_u32(DATA + 0x2c, u32::MAX);
    g.put_u32(DATA + 0x30, u32::MAX);
    let r = tick(g, spawn_fails);
    assert!(r.result.is_ok(), "{:?}", r.result);
    // Then step 1 sees it waiting: the gate says no, so `14f0f0`.
    assert_eq!(targets(&r), [virt, SPAWN_OK, RESPAWN_A]);
    assert_eq!(
        (r.calls[0].ecx, r.calls[0].args.clone()),
        (Some(engine), vec![0x7000_0000])
    );
    assert_eq!(r.guest.u16(DATA + 2).unwrap(), 1);
}

#[test]
fn a_machine_found_in_a_slot_answers_its_byte() {
    let mut g = FakeGuest::new();
    let (net, m1, id) = (0x0070_0000, 0x0071_0000, 0x0072_0000);
    g.put_u8(0x004c_f770, 1)
        .put_u32(0x004c_f77c, net)
        .put_u32(net + 8, 1)
        .map(net, 0x100);
    g.put(id, &[9, 8, 7, 6, 5, 4])
        .put_u32(net + 0x40 + 4 * 3, m1)
        .put_u8(m1 + 2, 4)
        .put(m1 + 0x14, &[9, 8, 7, 6, 5, 4]);
    g.put_u8(m1 + 0x78, 0x42);
    assert_eq!(calls::machine_present(&g, id).unwrap(), 0x42);
    // State 3 is not in the mask `0x14`.
    g.put_u8(m1 + 2, 3);
    assert_eq!(calls::machine_present(&g, id).unwrap(), 0);
    // The local machine's id.
    g.put(net + 0xd, &[9, 8, 7, 6, 5, 4]);
    assert_eq!(calls::machine_present(&g, id).unwrap(), 1);
    // Off the network.
    g.put_u8(0x004c_f770, 0).put(net + 0xd, &[0; 6]);
    assert_eq!(calls::machine_present(&g, id).unwrap(), 1);
}

/// Player 0 spectates player 1: no unit, a local user, a camera, `+2`
/// bits 1 (so the scans skip it) and 10, and the entry asks (`+0x1c`
/// bit 1).
fn spectator(g: &mut FakeGuest) {
    let p1 = DATA + PLAYER_SIZE;
    g.put_u32(BITS, 0b1)
        .put_u16(DATA, 0x7000)
        .put_u16(DATA + 2, 0x0402)
        .put_u32(DATA + 0x2c, u32::MAX);
    g.put_u32(DATA + 0x30, u32::MAX)
        .put_u16(DATA + 0x28, 0)
        .put_u32(DATA + 0x1b0, 0x7001_0001)
        .put_u32(DATA + 0x24, 0);
    g.put_u16(p1, 0x7001)
        .put_u16(p1 + 2, 0)
        .put_u8(p1 + 0xc4, 1)
        .put_u16(p1 + 0x28, 0xffff)
        .put_u8(p1 + 0xc0, 0xfe);
    g.put_u32(RECORD + 8, 1);
    let e = RECORD + 0xc;
    g.put_u8(e + 0x20, 0xff)
        .put_u8(e + 0x21, 0xff)
        .put_u16(e + 0x22, 0xffff)
        .put_u16(e + 0x24, 0xffff)
        .put_u8(e + 0x1c, 2);
    g.put_f32(0x0045_dbc0, 1.0).put_f32(0x0045_dbcc, -1.0);
    g.put_u32(0x0041_1690, 0x0041_16a0)
        .put_u32(0x0041_16a0, 99)
        .put_u32(0x004c_f758, 5);
}

fn peer_three(c: &GuestCall, _: &mut dyn GuestMemory) -> Regs {
    Regs {
        eax: if c.target == PEER_FIND { 3 } else { 0 },
        ..Default::default()
    }
}

#[test]
fn a_spectator_mark_builds_the_event_on_the_stack() {
    let mut g = guest(2, 0);
    spectator(&mut g);
    g.put_u32(0x004c_f780, 0x004c_e900)
        .put_u32(0x004c_e90c, 0x0077_0000);
    let r = tick(g, peer_three);
    assert!(r.result.is_ok(), "{:?}", r.result);
    assert_eq!(targets(&r), [EVENT_SEND, EVENT_QUEUE, PEER_FIND, PEER_DROP]);
    let ev = r.calls[0].edx.unwrap();
    assert_eq!(r.calls[1].edi, Some(ev));
    let words: Vec<u32> = (0..8).map(|k| r.guest.u32(ev + 4 * k).unwrap()).collect();
    assert_eq!(
        words,
        [
            0,
            0x26,
            u32::MAX,
            u32::MAX,
            u32::MAX,
            0x7001_0001,
            (-2i32) as u32,
            0
        ]
    );
    assert_eq!(r.guest.u16(ev + 0x20).unwrap(), 0xffff);
    assert_eq!(r.calls[2].args, vec![DATA + PLAYER_SIZE + 0x14]);
    assert_eq!(
        (r.calls[3].eax, r.calls[3].edx),
        (Some(0x0077_0000), Some(3))
    );
    // `+2` bit 9 set (with bit 12 from the spectate wait), `+3` bit 2
    // cleared; the mark counted.
    assert_eq!(r.guest.u16(DATA + 2).unwrap(), 0x1202);
    assert_eq!(
        (
            r.guest.u32(0x0051_0a10).unwrap(),
            r.guest.u32(0x0050_2128).unwrap()
        ),
        (1, 99)
    );
}

#[test]
fn a_client_spectator_mark_sends_the_message() {
    let mut g = guest(2, 4);
    spectator(&mut g);
    g.put_u32(0x004c_ef58, 0x55);
    let r = tick(g, spawn_fails);
    assert!(r.result.is_ok(), "{:?}", r.result);
    assert_eq!(targets(&r), [MESSAGE]);
    let c = &r.calls[0];
    let body = c.ecx.unwrap();
    assert_eq!(c.eax, Some(u32::MAX));
    assert_eq!(c.args, vec![0x19, 0, 0, 8, body, 0x55]);
    assert_eq!(
        (r.guest.u32(body).unwrap(), r.guest.u32(body + 4).unwrap()),
        (1, 0)
    );
}
