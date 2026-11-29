use std::sync::{Arc, Mutex};

use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::testing::FakeGuest;
use sim_game::GameStore;

use super::*;

const STACK: u32 = 0x0030_0000;
const S: u32 = 0x0063_8000;
const B: u32 = 0x0065_0000;

type Shared = Arc<Mutex<GameState>>;

/// The row at `entry` on `g`, over a world holding a fresh game store: its
/// guest calls, the guest after and the store after.
fn run_entry(g: FakeGuest, entry: u32, dt: f32) -> (Vec<u32>, FakeGuest, Shared) {
    let game: Shared = Arc::default();
    let shared = Arc::clone(&game);
    let f = move |cx: Cx| -> EntryFuture {
        let game = Arc::clone(&shared);
        Box::pin(async move {
            let mut world = World::new(1);
            world.attach(Box::new(GameStore(Arc::clone(&game)))).unwrap();
            let r = row(entry).expect("a row of the game store");
            run_row(&cx, &mut world, &game, r, &Tick { tick: 1, rate_hz: 4, dt }).await?;
            Ok(Ret::new(0, 0))
        })
    };
    let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    (run.calls.iter().map(|c| c.target).collect(), run.guest, game)
}

fn base() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(STACK - 0x8000, 0x10000);
    g
}

#[test]
fn every_row_is_a_world_row_of_the_table() {
    for entry in ENTRIES {
        let r = row(*entry).expect("the entry is a row");
        assert!(matches!(r.run, Run::World(_)), "{}", r.name);
    }
    assert_eq!(ENTRIES.len(), 4);
}

#[test]
fn the_timers_row_calls_the_ai_after_each_fired_timer_and_scatters_the_table() {
    let mut g = base();
    g.map(S, 0x1000).map(timers::TABLE & !0xfff, 0x1000);
    g.put_u32(timers::TABLE, S).put_u16(S, 3);
    for i in [0u32, 2] {
        let at = S + 4 + timers::STRIDE * i;
        g.put_u16(at, 1 + i as u16).put_u16(at + 2, 2).put_u16(at + 6, 7);
        g.put_u8(at + 0xa, 1).put_u16(at + 0xc, 1).put_u16(at + 0xe, 1);
    }
    let (calls, guest, game) = run_entry(g, timers::ENTRY, 0.25);
    assert_eq!(calls, [timers::AI_NOTICE, timers::AI_NOTICE]);
    for i in [0u32, 2] {
        let at = S + 4 + timers::STRIDE * i;
        assert_eq!((guest.u8(at + 0xa).unwrap(), guest.u8(at + 0xb).unwrap(), guest.u16(at + 0xe).unwrap()), (0, 1, 0));
    }
    assert!(!sim_game::lock(&game).dirty.any(), "scattered and clean");
    assert_eq!(sim_game::lock(&game).time.tick, 1);
}

#[test]
fn the_clock_row_steps_the_block_in_the_guest_with_no_call() {
    let mut g = base();
    g.map(B, 0x100).map(clock::BLOCK & !0xfff, 0x1000).map(clock::ONE & !0xfff, 0x1000);
    g.put_u32(clock::BLOCK, B).put_f32(clock::ONE, 1.0);
    for k in 0..4 {
        g.put_u32(B + clock::SLOT_AT + 4 * k, u32::MAX);
    }
    g.put_u8(B + clock::RISING, 1).put_f32(B, 0.9);
    let (calls, guest, _) = run_entry(g, clock::ENTRY, 0.25);
    assert!(calls.is_empty());
    assert_eq!(guest.f32(B).unwrap(), 1.0);
}

#[test]
fn a_client_is_not_asked_for_the_game_over_check() {
    let mut g = base();
    g.map(0x0063_4000, 0x2000).map(0x0045_d000, 0x1000).map(0x004e_3000, 0x4000);
    g.map(0x004f_5000, 0x1000).map(0x0054_7000, 0x1000);
    g.put_u32(check::ENGINE, 0x0063_4000).put_u32(0x0063_4000 + 8, 1).put_u8(0x0063_4000 + 0xc, 4);
    g.put_u8(0x0063_4000 + check::OVER, 0);
    let (calls, guest, game) = run_entry(g, check::ENTRY, 0.25);
    assert!(calls.is_empty());
    assert!(sim_game::lock(&game).env.check.is_none());
    assert_eq!(guest.u8(0x0063_4000 + check::OVER).unwrap(), 0);
}

#[test]
fn the_fade_row_calls_the_end_fade_once_when_due_and_records_it() {
    let mut g = base();
    g.map(0x0063_4000, 0x2000).map(0x0045_d000, 0x1000).map(0x004e_3000, 0x4000);
    g.map(0x004f_5000, 0x1000).map(0x0054_7000, 0x1000);
    let e = 0x0063_4000;
    g.put_u32(check::ENGINE, e).put_u32(e + 8, 1).put_u8(e + 0xc, 4);
    g.put_u8(e + fade::OVER, 1).put_u32(e + fade::LEFT, 9).put_f32(fade::FADE_AT, 2.0);
    // 0.25 s a tick: 8 ticks left is 2 s, the threshold.
    let (calls, guest, game) = run_entry(g, fade::ENTRY, 0.25);
    assert_eq!(calls, [rows::END_FADE.entry]);
    assert_eq!((guest.u8(e + fade::FADED).unwrap(), guest.u32(e + fade::LEFT).unwrap()), (1, 8));
    assert!(!sim_game::lock(&game).dirty.any(), "scattered and clean");
}

#[test]
fn a_fault_in_scatter_leaves_the_record_dirty() {
    let game: Shared = Arc::default();
    sim_game::lock(&game).dirty.clock = true;
    let mut g = FakeGuest::new();
    assert!(scatter(&mut g, &game).is_err());
    assert!(sim_game::lock(&game).dirty.clock);
}
