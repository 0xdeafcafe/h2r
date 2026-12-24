//! The player slots past the guest's two (`Limits::player_slots`): a third and a fourth player each take
//! a slot, are found, are noticed at a seat and face the actors that ride with them, and a game of one or
//! two players leaves the store's own slots empty and the guest's block as a retail store leaves it.
//! The one and two player behaviour against the lifted functions is the differential's
//! (`tests/differential/notices.rs`, `top.rs`).

use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_players::Player;
use sim_world::{Handle, Rng, Tick};

use crate::cx::{AiCx, Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::limits::Limits;
use crate::nav::Nav;
use crate::notices::{unit_seat_disallowed, ai_player_handle_vehicle_exit, ai_player_state_create, ai_globals_initialize_for_new_map, ai_player_index_get, ai_player_state_get, forget_departed_players};
use crate::records::Actor;
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

const NONE: u32 = u32::MAX;
/// Where the probe's guest keeps its block of two slots (`[0x4f55cc]`).
const GUEST_BLOCK: u32 = 0x0062_4000;

/// A host that records the calls and walks the units a vehicle carries (`d0620`, `d0690`) over `riders`.
#[derive(Default)]
struct Probe {
    calls: Vec<u32>,
    riders: Vec<u32>,
    walked: usize,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push(addr);
        let mut ret = Ret::none();
        match addr {
            0xd0620 => self.walked = 0,
            0xd0690 => {
                if let Some(&rider) = self.riders.get(self.walked) {
                    self.walked += 1;
                    args.mem[0].as_mut().expect("the walk").words[4] = rider;
                    ret = Ret::al(true);
                }
            }
            _ => {}
        }
        Box::pin(async move { ret })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        out.fill(0);
        // `[0x4f55cc]`: the guest's block of two slots.
        if addr == crate::guest::at::PLAYER_SLOTS && out.len() == 4 {
            out.copy_from_slice(&GUEST_BLOCK.to_le_bytes());
        }
    }

    fn write_mem(&mut self, _addr: u32, _bytes: &[u8]) {}
}

struct World {
    ai: Ai,
    objects: Objects,
    players: Players,
    game: Game,
    rng: Rng,
    tags: AiTags,
    nav: Nav,
    probe: Probe,
}

impl World {
    /// A store of `slots` player slots, AI on, in the campaign (engine mode 1) at 30 ticks a second.
    fn new(slots: u32) -> Self {
        let mut ai = Ai::with_limits(Limits { player_slots: slots, ..Limits::RETAIL });
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        let mut game = Game::default();
        game.inputs.engine = Some(sim_game::engine::Env { mode: 1, ..Default::default() });
        World {
            ai,
            objects: Objects::default(),
            players: Players::default(),
            game,
            rng: Rng::new(1),
            tags: AiTags::default(),
            nav: Nav::default(),
            probe: Probe::default(),
        }
    }

    /// `n` players with no unit, in the players array's order.
    fn players(&mut self, n: usize) -> Vec<u32> {
        (0..n)
            .map(|_| {
                let mut p = Player::default();
                p.set_unit(NONE);
                self.players.alloc(p).expect("room").raw()
            })
            .collect()
    }

    fn mode(&mut self, mode: u32) {
        self.game.inputs.engine = Some(sim_game::engine::Env { mode, ..Default::default() });
    }

    /// A vehicle with nothing aboard, or a biped.
    fn object(&mut self, kind: u8) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0xaa] = kind;
        for at in [0xc, 0x10, 0x14, 0x12c, 0x13c] {
            body[at..at + 4].copy_from_slice(&NONE.to_le_bytes());
        }
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn actor(&mut self, team: i16) -> Handle {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_team(team);
        a.set_o31c(-1);
        h
    }

    fn slot_players(&self) -> Vec<u32> {
        (0..self.ai.player_slot_count()).map(|i| self.ai.player_slot(i).player()).collect()
    }
}

fn drive<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Runs `$body` (an expression that may `.await`) with `$cx` an `AiCx` over the world `$w`.
macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {{
        let w = &mut $w;
        let mut $cx = AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players: &w.players,
            game: &w.game,
            rng: &mut w.rng,
            tick: Tick::new(100, 30),
            tags: &w.tags,
            nav: &w.nav,
            host: &mut w.probe,
        };
        drive(async { $body })
    }};
}

#[test]
fn three_and_four_players_each_take_a_slot_at_the_level_defaults() {
    for n in [3usize, 4] {
        let mut w = World::new(4);
        let players = w.players(n);
        with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
        let mut want = players.clone();
        want.resize(4, NONE);
        assert_eq!(w.slot_players(), want, "{n} players");
        for (i, &p) in players.iter().enumerate() {
            assert_eq!(with_cx!(w, cx, ai_player_state_get(&mut cx, p)), Some(i));
            assert_eq!(with_cx!(w, cx, ai_player_index_get(&mut cx, p)), i as i16);
            let s = w.ai.player_slot(i);
            assert_eq!((s.near_object(), s.near_word(), s.near_timer()), (NONE, -1, 0));
        }
    }
}

#[test]
fn a_player_joining_later_takes_the_first_empty_slot_past_the_guests_two() {
    let mut w = World::new(16);
    // The level defaults empty every slot, the guest's two included (the store leaves its block zero).
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    let players = w.players(4);
    for &p in &players {
        with_cx!(w, cx, ai_player_state_create(&mut cx, p));
    }
    assert_eq!(&w.slot_players()[..5], &[players[0], players[1], players[2], players[3], NONE]);
    // Outside the campaign no player takes a slot, as retail's.
    let mut w = World::new(16);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    w.mode(2);
    let p = w.players(3)[2];
    with_cx!(w, cx, ai_player_state_create(&mut cx, p));
    assert!(w.slot_players().iter().all(|&s| s == NONE));
}

#[test]
fn one_or_two_players_fill_the_guests_block_as_a_retail_store_does() {
    for n in [1usize, 2] {
        let mut game = World::new(16);
        let mut retail = World::new(2);
        let a = game.players(n);
        let b = retail.players(n);
        assert_eq!(a, b);
        with_cx!(game, cx, ai_globals_initialize_for_new_map(&mut cx));
        with_cx!(retail, cx, ai_globals_initialize_for_new_map(&mut cx));
        assert_eq!(game.ai.player_slots, retail.ai.player_slots, "{n} players: the guest's block");
        assert!(game.ai.more_player_slots.iter().all(|s| s.player() == NONE && s.near_object() == NONE));
        // A third player has no slot in the retail store, and none to be found.
        assert_eq!(with_cx!(retail, cx, ai_player_state_get(&mut cx, 0x1234_0007)), None);
        assert_eq!(with_cx!(game, cx, ai_player_state_get(&mut cx, 0x1234_0007)), None);
    }
}

#[test]
fn a_departed_player_leaves_its_slot_past_the_guests_two_and_the_guests_are_left_alone() {
    let mut w = World::new(4);
    let players = w.players(3);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    // The first and the third leave the players array; the guest's slot 0 is the players' delete's to empty.
    for &p in [players[0], players[2]].iter() {
        w.players.players.free(Handle::from_raw(p)).expect("live");
    }
    with_cx!(w, cx, forget_departed_players(&mut cx));
    assert_eq!(w.slot_players(), vec![players[0], players[1], NONE, NONE]);
    // The players' delete (`14c540`) empties the guest's slot.
    let mut s = w.ai.player_slot(0);
    s.set_player(NONE);
    w.ai.set_player_slot(0, &s);
    // A player joining takes the first empty slot; once it leaves, the update's first system (which walks
    // every slot and reads each player's unit) forgets it before it reads it.
    let p = w.players(1)[0];
    with_cx!(w, cx, ai_player_state_create(&mut cx, p));
    assert_eq!(w.slot_players(), vec![p, players[1], NONE, NONE]);
    let q = w.players(1)[0];
    with_cx!(w, cx, ai_player_state_create(&mut cx, q));
    assert_eq!(w.slot_players(), vec![p, players[1], q, NONE]);
    w.players.players.free(Handle::from_raw(q)).expect("live");
    with_cx!(w, cx, crate::update::player_slots(&mut cx).await);
    assert_eq!(w.slot_players()[2], NONE);
}

#[test]
fn a_third_and_fourth_players_seat_is_held_against_an_actor() {
    const SEAT: i16 = 2;
    let mut w = World::new(4);
    w.mode(0);
    let players = w.players(4);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    // Engine mode 0 gave none a slot; the players' slots are set by hand.
    for (i, &p) in players.iter().enumerate() {
        let mut s = w.ai.player_slot(i);
        s.set_player(p);
        w.ai.set_player_slot(i, &s);
    }
    let vehicle = w.object(1);
    let actor = w.actor(1);
    for i in [2usize, 3] {
        assert!(!with_cx!(w, cx, unit_seat_disallowed(&mut cx, actor, SEAT, vehicle, false).await));
        let mut s = w.ai.player_slot(i);
        s.set_near_object(vehicle);
        s.set_near_word(SEAT);
        s.set_near_timer(5);
        w.ai.set_player_slot(i, &s);
        assert!(with_cx!(w, cx, unit_seat_disallowed(&mut cx, actor, SEAT, vehicle, false).await), "player {}", i + 1);
        // Another seat, and an actor not of the players' team, are not held.
        assert!(!with_cx!(w, cx, unit_seat_disallowed(&mut cx, actor, SEAT + 1, vehicle, false).await));
        let other = w.actor(2);
        assert!(!with_cx!(w, cx, unit_seat_disallowed(&mut cx, other, SEAT, vehicle, false).await));
        // The ticks run out: the seat is free again.
        s.set_near_timer(0);
        w.ai.set_player_slot(i, &s);
    }
}

#[test]
fn a_third_and_fourth_player_taking_a_seat_are_noticed_and_faced_by_the_riders_actors() {
    let mut w = World::new(4);
    let players = w.players(4);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    // The level defaults zero the globals; the level's reset (`1c79f6`) enables the AI after them.
    w.ai.globals.set_enabled(1);
    let vehicle = w.object(1);
    let rider = w.object(0);
    let actor = w.actor(2);
    {
        let h = w.objects.handle_at(rider as u16).expect("live");
        w.objects.get_mut(h).expect("live").set_field(guest_layout::Off::<u32>::new(0x12c), actor.raw());
    }
    w.probe.riders = vec![rider];
    for i in [2usize, 3] {
        with_cx!(w, cx, ai_player_handle_vehicle_exit(&mut cx, vehicle, players[i], 1).await);
        let s = w.ai.player_slot(i);
        // Ten seconds of ticks at 30 a second.
        assert_eq!((s.near_object(), s.near_word(), s.near_timer()), (vehicle, 1, 300), "player {}", i + 1);
        let a = w.ai.actors.get(actor).expect("live");
        // Two seconds of facing the player's slot.
        assert_eq!((a.o31c(), a.o31e(), a.o320()), (i as i16, 60, 0));
    }
    // The guest's two are untouched.
    assert_eq!(w.ai.player_slot(0).near_object(), NONE);
    assert_eq!(w.ai.player_slot(1).near_object(), NONE);
    // A player with no slot is not noticed.
    let mut retail = World::new(2);
    let p = retail.players(3)[2];
    with_cx!(retail, cx, ai_globals_initialize_for_new_map(&mut cx));
    with_cx!(retail, cx, ai_player_handle_vehicle_exit(&mut cx, 0, p, 1).await);
    assert!(retail.probe.calls.is_empty());
}

#[test]
fn a_driver_facing_the_actor_counts_for_a_third_and_fourth_player() {
    for i in [2usize, 3] {
        let mut w = World::new(4);
        let players = w.players(4);
        with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
        let actor = w.actor(1);
        {
            let a = w.ai.actors.get_mut(actor).expect("live");
            a.set_prop_refs(NONE);
            a.set_clump(NONE);
            a.set_unit(NONE);
            a.set_o338(NONE);
            a.set_o26c(NONE);
            a.set_character(NONE);
            a.set_command_script(NONE);
            a.set_squad(NONE);
            a.set_o30c(1);
            a.set_o310(i as u16);
            a.set_o30e(89);
        }
        with_cx!(w, cx, crate::targeting::selection::actor_situation_update(&mut cx, actor).await);
        // Three seconds of ticks: the driver is told (`1fb7e0`), as retail tells slots 0 and 1.
        assert_eq!(w.ai.actors.get(actor).expect("live").o30e(), 90, "player {}", i + 1);
        assert!(w.probe.calls.contains(&0x1fb7e0), "player {}", i + 1);
        let _ = players;
    }
}

#[test]
fn the_store_saves_and_restores_the_slots_past_the_guests_two() {
    let mut w = World::new(4);
    let players = w.players(4);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    let bytes = w.ai.encode();
    let back = w.ai.decode(crate::guest::VERSION, &bytes).expect("decode");
    assert_eq!(back.slot_players_of(), players);
    // A store of another count refuses the section.
    assert!(Ai::with_limits(Limits { player_slots: 3, ..Limits::RETAIL }).decode(crate::guest::VERSION, &bytes).is_err());
}

/// The entry of `sim-ai` at `addr` in `notices`.
fn notices_entry(addr: u32) -> crate::entry::Entry {
    *crate::notices::ENTRIES.iter().find(|e| e.addr == addr).expect("an entry")
}

#[test]
fn the_slot_index_entry_answers_any_of_sixteen_players() {
    let mut w = World::new(16);
    let players = w.players(16);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    let entry = notices_entry(0x1c8150);
    for (i, &p) in players.iter().enumerate() {
        let args = Args::none().with_reg(crate::entry::Reg::Edx, p);
        let ret = with_cx!(w, cx, (entry.call)(&mut cx, &args).await);
        assert_eq!(ret.eax, i as u32, "player {}", i + 1);
    }
    // None: `mov ax, si` over the loop's count leaves `0x0000ffff`.
    let args = Args::none().with_reg(crate::entry::Reg::Edx, 0x1234_0042);
    assert_eq!(with_cx!(w, cx, (entry.call)(&mut cx, &args).await).eax, 0x0000_ffff);
}

#[test]
fn the_slot_address_entry_answers_the_guests_block_for_the_first_two_players() {
    let mut w = World::new(16);
    let players = w.players(2);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    let entry = notices_entry(0x1c8180);
    for (i, &p) in players.iter().enumerate() {
        let args = Args::none().with_reg(crate::entry::Reg::Ebx, p);
        let ret = with_cx!(w, cx, (entry.call)(&mut cx, &args).await);
        assert_eq!(ret.eax, GUEST_BLOCK + 0x1c * i as u32, "player {}", i + 1);
    }
    let args = Args::none().with_reg(crate::entry::Reg::Ebx, 0x1234_0042);
    assert_eq!(with_cx!(w, cx, (entry.call)(&mut cx, &args).await).eax, 0, "no slot");
}

/// Where the home of the slots past the guest's two sits in [`home_ram`], and the engine globals.
const HOME: u32 = 0x0010_0000;
const ENGINE: u32 = 0x0010_1000;

/// A flat memory holding the engine globals (`[0x4e6948]`) in engine mode `mode` and a zeroed home at [`HOME`].
fn home_ram(mode: u32) -> guest_layout::FlatRam {
    use guest_layout::MemMut;
    let mut ram = guest_layout::FlatRam::new(0x0010_0000, 0x0040_0000);
    ram.write_bytes(0x004e_6948, &ENGINE.to_le_bytes()).expect("the engine pointer");
    ram.write_bytes(ENGINE + 8, &mode.to_le_bytes()).expect("the mode word");
    ram
}

/// The home's slots, slot 2 first: `players` at their slots (2 to 15), the rest empty, each noticed near object 7.
fn home_slots(players: &[(usize, u32)]) -> Vec<crate::records::PlayerSlot> {
    let mut slots = vec![crate::records::PlayerSlot::empty(); crate::guest::HOME_SLOTS];
    for &(i, p) in players {
        slots[i - 2].set_player(p);
        slots[i - 2].set_near_object(7);
    }
    slots
}

#[test]
fn players_three_to_sixteen_have_a_slot_address_in_the_home() {
    use crate::guest::{HOME_BYTES, HOME_SLOTS, home_slot_at};
    assert_eq!(HOME_SLOTS, 14);
    assert_eq!(HOME_BYTES, 4 + 14 * 0x1c);
    assert_eq!(home_slot_at(HOME, 0), None, "the guest's block");
    assert_eq!(home_slot_at(HOME, 1), None, "the guest's block");
    assert_eq!(home_slot_at(HOME, 2), Some(HOME + 4));
    assert_eq!(home_slot_at(HOME, 15), Some(HOME + 4 + 13 * 0x1c));
    assert_eq!(home_slot_at(HOME, 16), None, "past sixteen");
    assert_eq!(home_slot_at(0, 5), None, "no home");
    // The entry's answer for each of players 3 to 16, over a store of sixteen slots.
    let mut w = World::new(16);
    let players = w.players(16);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    for (i, &p) in players.iter().enumerate().skip(2) {
        let at = with_cx!(w, cx, {
            let slot = ai_player_state_get(&mut cx, p);
            crate::notices::slot_address_at(&mut cx, slot, HOME)
        });
        assert_eq!(at, HOME + 4 + 0x1c * (i as u32 - 2), "player {}", i + 1);
    }
}

#[test]
fn short_home_writes_preserve_the_other_players_and_opaque_bytes() {
    use crate::guest::{HOME_SLOTS, read_home, write_home};
    let mut ram = home_ram(1);
    let mut slots = home_slots(&[(15, 0x8000_000f)]);
    for (i, slot) in slots.iter_mut().enumerate() {
        slot.bytes.fill(0x20 + i as u8);
    }
    write_home(&mut ram, HOME, &slots);
    slots[0].bytes.fill(0xe5);
    write_home(&mut ram, HOME, &slots[..1]);
    let mut back = home_slots(&[]);
    assert!(read_home(&ram, HOME, &mut back[..1]));
    assert_eq!(back[0], slots[0]);
    assert_ne!(back[HOME_SLOTS - 1], slots[HOME_SLOTS - 1]);
    assert!(read_home(&ram, HOME, &mut back));
    assert_eq!(back, slots);
}

#[test]
fn the_home_mirrors_the_stores_own_slots_both_ways() {
    use crate::guest::{HOME_MAGIC, home_slot_at, read_home, write_home};
    use guest_layout::{Mem, MemMut, RecordImage};
    let mut ram = home_ram(1);
    let mut slots = home_slots(&[(3, 0x8000_0003), (15, 0x8000_000f)]);
    // A zeroed home is no slots yet: the store keeps its own.
    let held = slots.clone();
    assert!(!read_home(&ram, HOME, &mut slots));
    assert_eq!(slots, held);
    write_home(&mut ram, HOME, &slots);
    let mut magic = [0u8; 4];
    ram.read_bytes(HOME, &mut magic).expect("the magic word");
    assert_eq!(u32::from_le_bytes(magic), HOME_MAGIC);
    let at = home_slot_at(HOME, 15).expect("slot 15");
    let mut bytes = vec![0u8; 0x1c];
    ram.read_bytes(at, &mut bytes).expect("slot 15");
    assert_eq!(bytes, slots[13].to_retail());
    // A lifted caller of `1c8180` writes the tick at `+0xc` through the address (`1fbac0`); the next crossing
    // in reads it.
    ram.write_bytes(at + 0xc, &1234u32.to_le_bytes()).expect("the tick");
    let mut back = home_slots(&[]);
    assert!(read_home(&ram, HOME, &mut back));
    assert_eq!((back[13].player(), back[13].near_object(), back[13].o0c()), (0x8000_000f, 7, 1234));
    assert_eq!(back[1].player(), 0x8000_0003);
    // A store of four slots mirrors its two past the guest's.
    let mut four = home_slots(&[]);
    four.truncate(2);
    assert!(read_home(&ram, HOME, &mut four));
    assert_eq!(four[1].player(), 0x8000_0003);
}

#[test]
fn the_players_delete_and_swap_empty_a_slot_past_the_guests_two_in_the_campaign() {
    use crate::guest::{forget_player_at_home, read_home, write_home};
    for (i, p) in [(2usize, 0x8000_0002u32), (9, 0x8000_0009), (15, 0x8000_000f)] {
        let mut ram = home_ram(1);
        let slots = home_slots(&[(2, 0x8000_0002), (9, 0x8000_0009), (15, 0x8000_000f)]);
        write_home(&mut ram, HOME, &slots);
        forget_player_at_home(&mut ram, HOME, p);
        let mut back = home_slots(&[]);
        assert!(read_home(&ram, HOME, &mut back));
        let mut want = slots.clone();
        // Only the player word: what it was last noticed near stays, as `mov dword [eax], -1` leaves it.
        want[i - 2].set_player(NONE);
        assert_eq!(back, want, "player {}", i + 1);
        assert_eq!(back[i - 2].near_object(), 7);
    }
    // Outside the campaign retail leaves the slots alone.
    let mut ram = home_ram(2);
    let slots = home_slots(&[(4, 0x8000_0004)]);
    write_home(&mut ram, HOME, &slots);
    forget_player_at_home(&mut ram, HOME, 0x8000_0004);
    let mut back = home_slots(&[]);
    assert!(read_home(&ram, HOME, &mut back));
    assert_eq!(back, slots);
    // Before any crossing wrote the home there is nothing to empty.
    let mut ram = home_ram(1);
    forget_player_at_home(&mut ram, HOME, 0x8000_0004);
    assert!(!read_home(&ram, HOME, &mut back));
}

#[test]
fn forgetting_a_player_empties_each_slot_that_holds_it() {
    use crate::notices::forget_player;
    let mut slots = home_slots(&[(2, 0x8000_0002), (5, 0x8000_0005), (6, 0x8000_0005)]);
    assert!(forget_player(&mut slots, 0x8000_0005));
    assert_eq!(slots.iter().map(|s| s.player()).filter(|&p| p != NONE).collect::<Vec<_>>(), vec![0x8000_0002]);
    assert!(!forget_player(&mut slots, 0x8000_0005), "nothing left to empty");
}

/// The players' swap of the second and fourth players (`14c320`) as the hooks, the lifted body and `1c80f0`
/// leave the store's sixteen slots: each side's hook runs over the home and the store reads it back, the guest's
/// slot is emptied as the lifted body empties it, and each new datum takes the slot its old one held.
#[test]
fn a_swap_of_players_two_and_four_gives_each_new_datum_a_slot() {
    use crate::guest::{forget_player_at_home, read_home, write_home};
    let mut w = World::new(16);
    let players = w.players(4);
    with_cx!(w, cx, ai_globals_initialize_for_new_map(&mut cx));
    // The swap: both old data go and two new ones come at the swapped indices (`16ba40`, `16b990`).
    let (old_a, old_b) = (players[1], players[3]);
    w.players.players.free(Handle::from_raw(old_a)).expect("live");
    w.players.players.free(Handle::from_raw(old_b)).expect("live");
    let new_a = w.players(1)[0];
    let new_b = w.players(1)[0];
    let mut ram = home_ram(1);
    write_home(&mut ram, HOME, &w.ai.more_player_slots);
    // Side A: `158000`'s hook (nothing past the two holds `old_a`), the lifted body empties slot 1, then `1c80f0`.
    forget_player_at_home(&mut ram, HOME, old_a);
    assert!(read_home(&ram, HOME, &mut w.ai.more_player_slots));
    let mut s = w.ai.player_slot(1);
    s.set_player(NONE);
    w.ai.set_player_slot(1, &s);
    with_cx!(w, cx, ai_player_state_create(&mut cx, new_a));
    // Side B: the hook empties slot 3, then `1c80f0`.
    write_home(&mut ram, HOME, &w.ai.more_player_slots);
    forget_player_at_home(&mut ram, HOME, old_b);
    assert!(read_home(&ram, HOME, &mut w.ai.more_player_slots));
    with_cx!(w, cx, ai_player_state_create(&mut cx, new_b));
    let mut want = vec![players[0], new_a, players[2], new_b];
    want.resize(16, NONE);
    assert_eq!(w.slot_players(), want);
}

impl Ai {
    fn slot_players_of(&self) -> Vec<u32> {
        (0..self.player_slot_count()).map(|i| self.player_slot(i).player()).collect()
    }
}
