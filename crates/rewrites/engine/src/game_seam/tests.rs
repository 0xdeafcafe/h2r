use std::sync::{Arc, Mutex};

use guest_layout::entry::{self, EntryFuture, Regs, Ret};
use guest_layout::testing::FakeGuest;
use sim_game::GameStore;
use sim_players::{Player, PlayersState};

use super::*;
use crate::sim_tick::{GUEST_RESERVE, RECORD_SIZE};

const STACK: u32 = 0x0030_0000;
const S: u32 = 0x0063_8000;
const B: u32 = 0x0065_0000;

type Shared = Arc<Mutex<GameState>>;

/// The row at `entry` on `g`, over a world holding a fresh game store, with
/// `answer` for each guest call: the run (its calls, the guest after) and
/// the store after.
fn run_with(
    g: FakeGuest,
    entry: u32,
    dt: f32,
    answer: impl FnMut(&guest_layout::entry::GuestCall, &mut dyn GuestMemory) -> Regs,
) -> (entry::testing::Run, Shared) {
    let (run, game, _) = run_world(g, entry, dt, PlayersState::default(), answer);
    (run, game)
}

/// [`run_with`] over a world that also holds `players`: the run, the game
/// store and the players store after.
fn run_world(
    g: FakeGuest,
    entry: u32,
    dt: f32,
    players: PlayersState,
    answer: impl FnMut(&guest_layout::entry::GuestCall, &mut dyn GuestMemory) -> Regs,
) -> (entry::testing::Run, Shared, PlayersState) {
    let game: Shared = Arc::default();
    let shared = Arc::clone(&game);
    let cell = Arc::new(Mutex::new(Some(players)));
    let held = Arc::clone(&cell);
    let f = move |cx: Cx| -> EntryFuture {
        let game = Arc::clone(&shared);
        let cell = Arc::clone(&held);
        Box::pin(async move {
            let mut world = World::new(1);
            world.attach(Box::new(GameStore(Arc::clone(&game)))).unwrap();
            let players = cell.lock().unwrap().take().unwrap_or_default();
            world.attach(Box::new(players)).unwrap();
            // The policy's effects query reads these two; empty here.
            world.attach(Box::new(::sim_effects::table::EffectsStore(Arc::default()))).unwrap();
            world.attach(Box::new(::sim_objects::store::ObjectStore(Arc::default()))).unwrap();
            let r = row(entry).expect("a row of the game store");
            run_row(&cx, &mut world, &game, r, &Tick { tick: 1, rate_hz: 4, dt }).await?;
            *cell.lock().unwrap() = Some(std::mem::take(world.get_mut::<PlayersState>()));
            Ok(Ret::new(0, 0))
        })
    };
    let mut g = g;
    retail_globals(&mut g);
    let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, answer);
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    let players = cell.lock().unwrap().take().expect("the row ran to its end");
    (run, game, players)
}

/// [`run_with`], every guest call answered with zeros: the calls' targets,
/// the guest after and the store after.
fn run_entry(g: FakeGuest, entry: u32, dt: f32) -> (Vec<u32>, FakeGuest, Shared) {
    let (run, game) = run_with(g, entry, dt, |_, _| Regs::default());
    (run.calls.iter().map(|c| c.target).collect(), run.guest, game)
}

fn targets(run: &entry::testing::Run) -> Vec<u32> {
    run.calls.iter().map(|c| c.target).collect()
}

/// Maps the globals every game row's import reads (the rows of the engine,
/// results, rounds and save arms import every record), as retail has them:
/// each pointer there points at a zeroed block unless the test set it. A
/// test's own pages and pointers win.
fn retail_globals(g: &mut FakeGuest) {
    const ZERO: u32 = 0x0066_0000;
    g.map(ZERO, 0x4000);
    for page in [
        0x0045_d000, 0x0045_e000, 0x0047_0000, 0x004c_f000, 0x004e_0000, 0x004e_3000, 0x004e_6000, 0x004e_8000,
        0x004e_9000, 0x004f_5000, 0x0051_0000, 0x0051_1000, 0x0051_e000, 0x0054_7000, 0x0055_e000,
    ] {
        g.map(page, 0x1000);
    }
    g.map(guest_layout::points::GAME_TIME.base & !0xfff, 0x1000);
    for at in [
        engine::GAME,
        engine::ENGINE,
        clock::BLOCK,
        clock::TABLE,
        timers::TABLE,
        save::WORLD,
        check::PLAYERS,
        engine::PLAYERS_ARRAY,
        leaves::NETWORK,
        guest_layout::points::GAME_TIME.base,
    ] {
        if g.u32(at) == Ok(0) {
            g.put_u32(at, ZERO);
        }
    }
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
    assert_eq!(ENTRIES.len(), 7, "rows 7, 17, 19, 20, 21, 22 and 23; row 6 is a Port row (game_shared)");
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
    assert!(!sim_game::lock(&game).dirty.any());
    assert_eq!(guest.u8(0x0063_4000 + check::OVER).unwrap(), 0);
}

/// The campaign after the player's death, tick by tick as the bridge runs
/// it: the tick's first read of the guest, row 20 over the World, then
/// `first_person`'s leave (a row that writes the players and makes no
/// callout while the player is dead). The countdown runs out and `0x547f6f`
/// asks for the revert. With the leave a bare import, the guest's stale
/// flag (still 0) came back every tick, row 20 started the countdown again
/// from its top, and the revert was never asked.
#[test]
fn a_death_runs_the_countdown_out_through_a_players_rows_leave_and_asks_for_the_revert() {
    const E: u32 = 0x0063_4000;
    const P: u32 = 0x0063_6000;
    const T: u32 = 0x0063_7000;
    let mut g = base();
    g.map(E, 0x2000).map(P, 0x100).map(T, 0x100);
    // A single machine (mode 1, kind 1) at 30 Hz with a 0.1 s countdown:
    // three ticks. Every player is dead (`P+4`).
    g.put_u32(check::ENGINE, E).put_u32(E + 8, 1).put_u8(E + 0xc, 1);
    g.put_u32(check::PLAYERS, P).put_u8(P + 4, 1);
    g.put_u32(check::TIME, T).put_u16(T + 2, 30).put_f32(T + 4, 1.0 / 30.0).put_u32(T + 8, 100);
    retail_globals(&mut g);
    g.put_f32(check::COUNTDOWN_SECONDS, 0.1).put_f32(check::TWO_32, 4_294_967_296.0).put_f32(check::GATE_SECONDS, 10.0);
    let first_person = SYSTEMS.iter().find(|r| r.name == "first_person").expect("the first-person row");
    assert!(first_person.writes.contains(StoreId::Players), "the row this test leaves writes the players");
    let check_row = row(check::ENTRY).expect("row 20");
    let game: Shared = Arc::default();
    let mut world = World::new(1);
    world.attach(Box::new(GameStore(Arc::clone(&game)))).unwrap();
    let mut asked = None;
    for tick in 1..=6 {
        import(&g, &game).unwrap();
        {
            let mut a = sim_world::Access::new(&mut world, check_row.name, check_row.reads, check_row.writes);
            sim_game::rows::game_over_check(&mut a, &Tick { tick, rate_hz: 30, dt: 1.0 / 30.0 });
        }
        leave(first_person.writes, &mut g, &game).unwrap();
        assert_eq!(g.u8(E + check::OVER).unwrap(), 1, "tick {tick}: the guest holds the game-over flag");
        if asked.is_none() && g.u8(check::ENDED).unwrap() == 1 {
            asked = Some(tick);
        }
    }
    assert_eq!(asked, Some(3), "the countdown of three ticks runs out and asks for the revert");
    assert!(!sim_game::lock(&game).dirty.any(), "the leave left the records clean");
}

#[test]
fn the_fade_row_runs_the_end_fade_in_rust_once_when_due_and_records_it() {
    let mut g = base();
    g.map(0x0063_4000, 0x2000).map(0x0045_d000, 0x1000).map(0x004e_3000, 0x4000);
    g.map(0x004f_5000, 0x1000).map(0x0054_7000, 0x1000);
    // The end fade reads the game's engine slot (none here: it does nothing).
    g.map(0x004e_9000, 0x1000).map(0x0055_e000, 0x1000).map(0x0064_0000, 0x1000);
    g.put_u32(engine::GAME, 0x0064_0000);
    let e = 0x0063_4000;
    g.put_u32(check::ENGINE, e).put_u32(e + 8, 1).put_u8(e + 0xc, 4);
    g.put_u8(e + fade::OVER, 1).put_u32(e + fade::LEFT, 9).put_f32(fade::FADE_AT, 2.0);
    // 0.25 s a tick: 8 ticks left is 2 s, the threshold.
    let (calls, guest, game) = run_entry(g, fade::ENTRY, 0.25);
    assert!(calls.is_empty(), "the end fade is Rust: no guest call");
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

// Row 7.

/// The results shown and opened, over the engine's game and the players.
fn results_guest() -> FakeGuest {
    let mut g = results::tests::guest();
    g.map(STACK - 0x8000, 0x10000);
    g.put_u8(engine::SHOW, 1).put_u8(results::OPENED, 1);
    g
}

#[test]
fn the_results_row_does_nothing_when_they_are_held() {
    let mut g = results_guest();
    g.put_u8(engine::HELD, 1);
    let (run, game) = run_with(g, results::ENTRY, 0.25, |_, _| Regs::default());
    assert!(run.calls.is_empty());
    assert!(!sim_game::lock(&game).dirty.any());
    assert_eq!(run.guest.u8(results::PLAYER_ROWS).unwrap(), 0);
}

#[test]
fn opening_stamps_the_time_and_the_first_open_local_machine() {
    let mut g = results_guest();
    g.put_u8(results::OPENED, 0);
    let m2 = results::BLOCK + 0xdc24 + 0xb * 2;
    g.put_u16(m2, 0x1001).put_u8(m2 + 6, 1).put_u8(m2 + 8, 1);
    // Player 0 (on machine 1, id 0x1001) is in use: step 6 clears the machine rows no used player names.
    g.put_u8(results::PLAYER_ROWS - 1, 1);
    let (run, _) = run_with(g, results::ENTRY, 0.25, |c, _| Regs {
        eax: if c.target == results::TIME { 0x1234_5678 } else { 0 },
        ..Default::default()
    });
    assert_eq!(targets(&run), [results::TIME]);
    assert_eq!((run.calls[0].args.clone(), run.calls[0].reserve), (vec![0], crate::sim_tick::below(results::OPEN_DEPTH)));
    assert_eq!((run.guest.u8(results::OPENED).unwrap(), run.guest.u32(results::OPENED_AT).unwrap()), (1, 0x1234_5678));
    assert_eq!(run.guest.u8(m2 + 9).unwrap(), 1, "the local machine row opened it");
}

#[test]
fn teams_and_players_are_copied_and_the_ranked_standings_rank_them() {
    let mut g = results_guest();
    // Team 2 plays (a mask bit, and the game has teams) and has 7 points.
    g.put_u32(engine::tests::G, 0x20).put_u16(engine::tests::G + 0xe, 0b100).put_u16(engine::tests::G + 0x4c8 + 36, 7);
    g.put_u8(engine::tests::E + 0x184, 1);
    let (run, _) = run_with(g, results::ENTRY, 0.25, |c, m| {
        if c.target == results::STANDINGS {
            let s = c.esi.unwrap();
            m.set_u16(s + 0x6a, 1).unwrap();
            m.set_u16(s + 0x40, 2).unwrap();
            m.set_u8(s + 0x60, 5).unwrap();
        }
        Regs::default()
    });
    assert_eq!(targets(&run), [results::STANDINGS]);
    let c = &run.calls[0];
    assert_eq!((c.args.clone(), c.reserve), (vec![1, 0], crate::sim_tick::below(results::FRAME)));
    assert_eq!(c.esi, Some(STACK - RECORD_SIZE - results::FRAME + results::STANDINGS_AT));
    let g = &run.guest;
    assert_eq!(g.u8(results::TEAM_ROWS + 0x18 * 2).unwrap(), 1, "team 2 is marked");
    assert_eq!((g.u8(results::TEAM_ROWS + 0x18 * 2 + 1).unwrap(), g.u16(results::TEAM_ROWS + 0x18 * 2 + 2).unwrap()), (2, 7));
    assert_eq!(g.u8(results::TEAMS_MARKED).unwrap(), 1);
}

// Row 17.

const G: u32 = engine::tests::G;
const E: u32 = engine::tests::E;

/// A host in the round with state `state`, next state `next`, countdown `left`.
fn round_guest(state: u16, next: u32, left: u32) -> FakeGuest {
    let mut g = engine::tests::guest();
    g.map(STACK - 0x8000, 0x10000);
    g.put_u16(G + 0x6c, state).put_u32(G + 0xc04, next).put_u32(G + 0xc00, left).put_u32(G + 0x24, u32::MAX);
    g
}

#[test]
fn without_an_engine_or_on_a_client_the_round_row_does_nothing() {
    let mut g = round_guest(3, 3, 1);
    g.put_u32(G + 0xc14, 0);
    let (calls, guest, _) = run_entry(g, rounds::ENTRY, 0.25);
    assert!(calls.is_empty());
    assert_eq!(guest.u32(G + 0xc00).unwrap(), 1);
    let mut g = round_guest(3, 3, 1);
    g.put_u8(E + 0xc, 4);
    assert!(run_entry(g, rounds::ENTRY, 0.25).0.is_empty());
}

#[test]
fn state_three_changes_when_its_countdown_ends_and_marks_the_game_ranked() {
    let (run, game) = run_with(round_guest(3, 3, 1), rounds::ENTRY, 0.25, |_, _| Regs::default());
    // The state change (`0x15fe50`) is the store's: the round moves to 1, so
    // the state machine runs arm 1 (the reset, the player walk, the virtual).
    assert_eq!(targets(&run), [rounds::ROUND_RESET.entry, 0x5555]);
    assert_eq!((run.guest.u32(G).unwrap() & 0x20, run.guest.u32(G + 0xc00).unwrap()), (0x20, 0));
    assert_eq!((run.guest.u32(G + 0xc04).unwrap(), run.guest.u16(G + 0x6c).unwrap()), (1, 1));
    assert!(!sim_game::lock(&game).dirty.any(), "scattered and clean");
}

#[test]
fn the_last_rounds_state_two_ends_the_game_in_the_store_with_no_call() {
    let mut g = round_guest(2, 2, 1);
    g.put_u16(G + 0x6e, 0x1f).put_f32(0x0045_dda8, 2.0);
    let (run, game) = run_with(g, rounds::ENTRY, 0.25, |_, _| Regs::default());
    assert!(run.calls.is_empty());
    // The game is over, its countdown `rate * 2.0` ticks, the fade not run.
    let g = &run.guest;
    assert_eq!((g.u8(E + 0x1128).unwrap(), g.u8(E + 0x1129).unwrap(), g.u32(E + 0x112c).unwrap()), (1, 0, 60));
    assert!(!sim_game::lock(&game).dirty.any(), "scattered and clean");
}

#[test]
fn a_new_round_seats_every_listed_player_and_flags_its_unit_with_no_iterator_call() {
    let mut g = round_guest(3, 1, 9);
    g.put_u32(E + 0x1b8, 6).put_u32(G + 0x2c, 0x77).put_u32(G + 0x2c + 4, 0x79).put_u32(G + 0x2c + 8, 0x9999_0078);
    leaves::tests::host(&mut g, 0x77);
    g.put_u8(leaves::tests::ROWS + 8 * 0x78 + 0x44, 4).put_u8(leaves::tests::ROWS + 8 * 0x79 + 0x44, 4);
    let mut players = PlayersState::default();
    let first = players.alloc(Player::default()).unwrap();
    let leaving = players.alloc(Player::default()).unwrap();
    let last = players.alloc(Player::default()).unwrap();
    players.players.get_mut(leaving).unwrap().set_u8(2, 2);
    let (run, game, players) = run_world(g, rounds::ENTRY, 0.25, players, |_, _| Regs::default());
    assert_eq!(targets(&run), [rounds::ROUND_RESET.entry, 0x5555]);
    let seat_and_flags = |h| {
        let p = players.players.get(h).unwrap();
        (p.u16_at(0x1ac), p.u8_at(2))
    };
    assert_eq!(seat_and_flags(first), (6, 8));
    assert_eq!(seat_and_flags(leaving), (0, 2), "a player who is leaving is not listed");
    assert_eq!(seat_and_flags(last), (6, 8));
    let g = &run.guest;
    assert_eq!((leaves::tests::queued(g, 0x77), leaves::tests::queued(g, 0x78), leaves::tests::queued(g, 0x79)), (0x20, 0x20, 0));
    assert!(!sim_game::lock(&game).dirty.any());
}

#[test]
fn a_new_round_gives_a_seatless_game_the_no_seat_word() {
    let mut g = round_guest(3, 1, 9);
    g.put_u32(E + 0x1b8, 0);
    let mut players = PlayersState::default();
    let only = players.alloc(Player::default()).unwrap();
    let (_, _, players) = run_world(g, rounds::ENTRY, 0.25, players, |_, _| Regs::default());
    assert_eq!(players.players.get(only).unwrap().u16_at(0x1ac), 0xffff);
}

#[test]
fn a_new_state_runs_its_arm_then_the_engines_virtual_then_is_stored() {
    let mut g = round_guest(1, 3, 9);
    g.put_u16(G + 0x6e, 4).put_u32(G + 0x24, 0x77);
    // The game object's entity replicates on a host: the end (8) and the
    // closing flag (2) are queued for it, with no call.
    leaves::tests::host(&mut g, 0x77);
    let (run, game) = run_with(g, rounds::ENTRY, 0.25, |_, _| Regs::default());
    assert_eq!(targets(&run), [0x5555]);
    let v = &run.calls[0];
    assert_eq!((v.eax, v.args.clone(), v.reserve, v.edi, v.esi), (Some(3), vec![3], GUEST_RESERVE + 0x30 + 0x20, Some(G), Some(G)));
    assert_eq!(leaves::tests::queued(&run.guest, 0x77), 0xa);
    // The round rose, the countdown is the game's rate (30), the state stored.
    let g = &run.guest;
    assert_eq!((g.u16(G + 0x6e).unwrap(), g.u32(G + 0xc00).unwrap(), g.u16(G + 0x6c).unwrap()), (5, 30, 3));
    assert!(!sim_game::lock(&game).dirty.any());
}

#[test]
fn the_end_of_the_game_runs_once_and_builds_its_request_in_the_frame() {
    let mut g = round_guest(0, 0, 0);
    g.put_u8(E + 0x1128, 1).put_u32(G + 0x24, 0x77);
    // The end (4) is queued for the game object's entity, with no call.
    leaves::tests::host(&mut g, 0x77);
    let (run, _) = run_with(g, rounds::ENTRY, 0.25, |_, _| Regs::default());
    assert_eq!(targets(&run), [rounds::REQUEST.entry]);
    assert_eq!(leaves::tests::queued(&run.guest, 0x77), 4);
    assert_eq!(run.guest.u32(G).unwrap() & 0x20, 0x20, "the finish marks the game ranked");
    let at = STACK - RECORD_SIZE - 0x30 + 8;
    assert_eq!(run.calls[0].eax, Some(at));
    assert_eq!((run.guest.u32(at + 4).unwrap(), run.guest.u32(at + 8).unwrap(), run.guest.u16(at + 0x20).unwrap()), (0x13, !0, 0xffff));
    assert_eq!(run.guest.u8(G + 0xc08).unwrap(), 1);
    // It ran: the next tick does nothing.
    let (again, _, _) = run_entry(run.guest, rounds::ENTRY, 0.25);
    assert!(again.is_empty());
}

#[test]
fn the_end_banks_the_teams_scores_in_the_store_and_the_players_in_the_block() {
    // The game is over (`E+0x1128`), so the words stay and the totals rise.
    let mut g = round_guest(0, 0, 0);
    g.put_u8(E + 0x1128, 1).put_u32(G + 0x28, 0x77);
    let b = G + 0x304;
    // Team 2's word (the store's, `G+0x4c8 + 18 * 2`) is 6 on a total of 100;
    // player 1's pending word is 3.
    g.put_u16(G + 0x4c8 + 18 * 2, 6).put_u16(b + 0x1c4 + 18 * 2 + 2, 100);
    g.put_u16(b + 0x1c + 0x1c - 0x18, 3);
    leaves::tests::host(&mut g, 0x77);
    let (run, game) = run_with(g, rounds::ENTRY, 0.25, |_, _| Regs::default());
    assert_eq!(run.guest.u16(G + 0x4c8 + 18 * 2).unwrap(), 6);
    assert_eq!(run.guest.u16(b + 0x1c4 + 18 * 2 + 2).unwrap(), 106);
    assert_eq!((run.guest.u16(b + 0x1c + 0x1c - 0x18).unwrap(), run.guest.u16(b + 0x1c + 0x1c - 0x16).unwrap()), (3, 3));
    assert_eq!(leaves::tests::queued(&run.guest, 0x77), (1 << 1) | (1 << 18));
    assert!(!sim_game::lock(&game).dirty.any());
}

#[test]
fn the_end_with_the_results_up_clears_the_flag_and_holds_the_sound_quiet_around_two_calls() {
    let mut g = round_guest(0, 0, 0);
    g.put_u8(E + 0x1128, 1).put_u8(engine::SHOW, 1);
    // `162030` names the results block, `G+0x304`, when an engine plays.
    let flag = G + 0x304;
    g.put_u8(flag, 5);
    let (run, _) = run_with(g, rounds::ENTRY, 0.25, |_, _| Regs::default());
    assert_eq!(
        targets(&run),
        [rounds::REQUEST.entry, rounds::QUIET_A.entry, rounds::QUIET_B.entry, rounds::LOUD.entry]
    );
    assert_eq!((run.guest.u8(flag).unwrap(), run.guest.u8(engine::QUIET).unwrap()), (0, 1));
}

// Row 22.

/// The save policy's guest with a stack and the request `kind`.
fn policy_guest(kind: u32) -> FakeGuest {
    let mut g = save::tests::guest(kind);
    g.map(STACK - 0x8000, 0x10000);
    g
}

fn safe_answers(t: u32) -> u32 {
    if t == save::AI_BLOCKER { u32::MAX } else { 0 }
}

fn policy_run(g: FakeGuest, answer: impl Fn(u32) -> u32) -> entry::testing::Run {
    run_with(g, save::ENTRY, 0.25, |c, _| Regs { eax: answer(c.target), ..Default::default() }).0
}

#[test]
fn no_request_does_nothing() {
    assert!(policy_run(policy_guest(0), safe_answers).calls.is_empty());
}

#[test]
fn a_load_time_request_saves_unless_the_game_is_over() {
    let mut g = policy_guest(4);
    g.put_u32(save::WORLD, 0x0064_2000).put_u8(0x0064_2005, 1);
    let r = policy_run(g, safe_answers);
    assert_eq!((targets(&r), r.guest.u32(save::KIND).unwrap()), (vec![save::SAVE], 0));
    let mut g = policy_guest(4);
    g.put_u32(save::WORLD, 0x0064_2000).put_u8(0x0064_2005, 1).put_u8(0x0064_1000 + 0x1121, 1);
    let r = policy_run(g, safe_answers);
    assert_eq!((targets(&r), r.guest.u32(save::KIND).unwrap()), (vec![], 0));
}

#[test]
fn three_safe_checks_save_and_stamp() {
    let mut g = policy_guest(1);
    g.put_u16(save::SAFE, 2);
    let r = policy_run(g, safe_answers);
    // The objects', projectiles', units' and second players' queries
    // (0, 1, 3 and 5) are Rust: over a world with no objects or players
    // they find nothing, and make no call. Nor does the effects' (2).
    let mut want = vec![save::AI_BLOCKER];
    want.extend([4, 6, 7].map(|n| save::QUERIES[n]));
    want.push(save::SAVE);
    assert_eq!(targets(&r), want, "the effects query is Rust: no guest call for 0x1778d0");
    assert_eq!(r.calls[1].args, [save::BLOCKER]);
    let g = &r.guest;
    assert_eq!((g.u32(save::KIND).unwrap(), g.u32(save::WAIT).unwrap(), g.u32(0x0064_3000).unwrap()), (0, 15, 1000));
}

#[test]
fn an_unsafe_check_resets_the_run_and_waits() {
    let mut g = policy_guest(1);
    g.put_u16(save::SAFE, 2);
    let r = policy_run(g, |t| if t == save::AI_BLOCKER { u32::MAX } else { u32::from(t == save::QUERIES[4]) });
    assert_eq!(targets(&r), [save::AI_BLOCKER, save::QUERIES[4]]);
    assert_eq!(
        (r.guest.u16(save::SAFE).unwrap(), r.guest.u32(save::WAIT).unwrap(), r.guest.u32(save::KIND).unwrap()),
        (0, 15, 1)
    );
}

#[test]
fn a_recent_save_makes_no_call_and_an_ai_actor_names_itself() {
    let mut g = policy_guest(1);
    g.put_u32(0x0064_3000, 900);
    let r = policy_run(g, safe_answers);
    assert!(r.calls.is_empty(), "100 ticks after a save, 150 needed");
    assert_eq!(r.guest.u32(save::BLOCKER).unwrap(), u32::MAX);
    let mut g = policy_guest(1);
    g.map(0x0064_5000, 0x2000).put_u32(save::ACTORS, 0x0064_5000).put_u32(0x0064_5000 + 0x44, 0x0064_5100);
    g.put_u32(0x0064_5100 + 0x888 + 0x18, 77);
    let r = policy_run(g, |t| if t == save::AI_BLOCKER { 0x8000_0001 } else { 0 });
    assert_eq!(targets(&r), [save::AI_BLOCKER]);
    assert_eq!(r.guest.u32(save::BLOCKER).unwrap(), 77);
}

#[test]
fn a_request_of_three_saves_now_and_tops_up_units_first() {
    let mut g = policy_guest(3);
    const PL: u32 = 0x0064_6000;
    const OB: u32 = 0x0064_7000;
    const UNIT: u32 = 0x0064_8000;
    g.map(PL, 0x1000).map(OB, 0x1000).map(UNIT, 0x200);
    g.put_u32(save::PLAYERS, PL).put_u32(PL + 0x24, 0x40).put_u32(PL + 0x38, 1).put_u32(PL + 0x44, PL + 0x100);
    g.put_u32(PL + 0x48, PL + 0x80).put_u32(PL + 0x80, 1).put_u32(PL + 0x100 + 0x2c, 0x8003_0002);
    g.put_u32(save::OBJECTS, OB).put_u32(OB + 0x38, 4).put_u32(OB + 0x24, 0xc).put_u32(OB + 0x44, OB + 0x100);
    g.put_u16(OB + 0x100 + 0x18, 0x8003).put_u8(OB + 0x100 + 0x18 + 3, 1).put_u32(OB + 0x100 + 0x18 + 8, UNIT);
    g.put_f32(UNIT + 0xec, 0.25).put_u16(UNIT + 0x106, 9);
    let r = policy_run(g, safe_answers);
    assert_eq!(targets(&r), [save::SAVE]);
    assert_eq!((r.guest.f32(UNIT + 0xec).unwrap(), r.guest.u16(UNIT + 0x106).unwrap()), (1.0, 0));
    assert_eq!(r.calls[0].reserve, crate::sim_tick::below(save::FRAME));
}

/// An effect near a player's unit makes the check unsafe, in the effects
/// query's place (third of the eight), with no guest call for `0x1778d0`:
/// the queries before it (0 and 1) are Rust and find nothing in this world,
/// and the queries after it are not asked.
#[test]
fn an_effect_near_a_players_unit_is_unsafe_with_no_guest_call() {
    use ::sim_effects::table::{Effect, EffectTable, EffectsStore};
    use ::sim_objects::{ObjectCore, ObjectRecord, ObjectTable};
    const TAG_TABLE: u32 = 0x0068_0000;
    const DEFINITION: u32 = 0x0068_1000;
    const LOCATION_HEADER: u32 = 0x0068_2000;
    const LOCATION_DATA: u32 = 0x0068_3000;
    let mut g = policy_guest(1);
    g.put_u16(save::SAFE, 2);
    g.map(TAG_TABLE, 0x4000).map(0x004e_a000, 0x1000);
    g.put_u32(0x0045_dbc0, 1.0f32.to_bits());
    g.put_u32(0x004e_3b44, TAG_TABLE).put_u32(TAG_TABLE + 16 + 8, DEFINITION).put_f32(DEFINITION + 8, 2.0);
    g.put_u32(0x004e_a938, LOCATION_HEADER).put_u32(LOCATION_HEADER + 0x44, LOCATION_DATA);
    g.put_u16(LOCATION_DATA + 2, 0xffff).put_u32(LOCATION_DATA + 4, u32::MAX).put_f32(LOCATION_DATA + 0x30, 2.5);

    let mut objects = ObjectTable::default();
    let mut body = ObjectRecord::with_core(0, 0, 0x400);
    body.set_field(ObjectCore::BOUND_CENTER, [0.0; 3]);
    body.set_field(ObjectCore::BOUND_RADIUS, 1.0);
    let unit = objects.alloc(body).unwrap();
    let mut players = PlayersState::default();
    let mut player = Player::default();
    player.set_unit(unit.raw());
    players.alloc(player).unwrap();
    let mut effects = EffectTable::new(0x100, 0x6566);
    let mut effect = Effect::default();
    effect.set_definition(1);
    effect.set_object(u32::MAX);
    effect.set_location_head(0, 0x8001_0000);
    effects.alloc(effect).unwrap();

    let game: Shared = Arc::default();
    let f = {
        let game = Arc::clone(&game);
        let cell = Arc::new(Mutex::new(Some((players, effects, objects))));
        move |cx: Cx| -> EntryFuture {
            let game = Arc::clone(&game);
            let cell = Arc::clone(&cell);
            Box::pin(async move {
                let (players, effects, objects) = cell.lock().unwrap().take().expect("run once");
                let mut world = World::new(1);
                world.attach(Box::new(GameStore(Arc::clone(&game)))).unwrap();
                world.attach(Box::new(players)).unwrap();
                world.attach(Box::new(EffectsStore(Arc::new(Mutex::new(effects))))).unwrap();
                world.attach(Box::new(::sim_objects::store::ObjectStore(Arc::new(Mutex::new(objects))))).unwrap();
                let r = row(save::ENTRY).expect("a row of the game store");
                run_row(&cx, &mut world, &game, r, &Tick { tick: 1, rate_hz: 4, dt: 0.25 }).await?;
                Ok(Ret::new(0, 0))
            })
        }
    };
    let mut g = g;
    retail_globals(&mut g);
    let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, _| Regs { eax: safe_answers(c.target), ..Default::default() });
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    assert_eq!(targets(&run), [save::AI_BLOCKER]);
    assert_eq!(
        (run.guest.u16(save::SAFE).unwrap(), run.guest.u32(save::WAIT).unwrap(), run.guest.u32(save::KIND).unwrap()),
        (0, 15, 1),
        "the run of safe checks is reset and the request waits"
    );
}
