//! Differential cases for `notices`: the level's init, the player slot lookups, and the two functions
//! that walk the slots for the units and the behaviours (`1b8d80`, `1bbcc0`). The harness's store is
//! retail's (`Ai::new`): two slots, the guest's block, so each case is one or two players.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::Actor;

const NONE: u32 = u32::MAX;
/// The seat the seat cases name.
const SEAT: u32 = 2;
const SOURCE: u32 = 0xe26f_0000;

/// Hurt team 1 (BX) by team 2 (DI). Only the reverse flag of (1, 2) is set.
fn hurt_pair(f: &mut Fixture) {
    f.ai.globals.set_enabled(1);
    let source = seed::object(f, 0, 0);
    assert_eq!(source.raw(), SOURCE);
    for at in [0x12c, 0x248, 0x24c] {
        seed::set_u32(f, source, at, NONE);
    }
    seed::set_i16(f, source, 0x138, 2);
    let hurt = seed::object(f, 0, 0);
    let actor = f.ai.actors.alloc(Actor::default()).unwrap();
    seed::set_u32(f, hurt, 0x12c, actor.raw());
    seed::set_i16(f, hurt, 0x138, 1);

    let mut table = vec![0; 0xe4];
    table[0] = 1;
    let row = &mut table[4..0x18];
    row[0] = 1;
    row[2] = 2;
    row[6..8].copy_from_slice(&0x80abu16.to_le_bytes());
    row[8] = 1;
    row[0xc] = 3;
    row[0xe..0x10].copy_from_slice(&0x1234u16.to_le_bytes());
    f.raw.push((0x004f_55ec, RAW_BASE.to_le_bytes().to_vec()));
    f.raw.push((RAW_BASE, table));
}

/// A store with an actor and set globals, so the reset has something to clear.
fn dirty(f: &mut Fixture) {
    f.ai.globals.set_enabled(1);
    f.ai.actors.alloc(Actor::default()).expect("room");
}

/// Slot 0 holds a player, slot 1 none.
fn one_player(f: &mut Fixture) {
    let mut s = f.ai.player_slots.slot(0);
    s.set_player(0x8000_0001);
    f.ai.player_slots.set_slot(0, &s);
    let mut s = f.ai.player_slots.slot(1);
    s.set_player(NONE);
    f.ai.player_slots.set_slot(1, &s);
}

/// Both slots hold a player, nothing near either.
fn two_players(f: &mut Fixture) {
    for (i, p) in [0x8000_0001u32, 0x8000_0002].into_iter().enumerate() {
        let mut s = f.ai.player_slots.slot(i);
        s.set_player(p);
        s.set_near_object(NONE);
        s.set_near_word(-1);
        f.ai.player_slots.set_slot(i, &s);
    }
}

/// AI on, an actor in slot 0 of `team`, and a vehicle in object slot 0 with nothing aboard; the engine
/// mode 0, where the players' side is team 1.
fn seat_scene(f: &mut Fixture, team: i16) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    f.engine_mode = 0;
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    f.ai.actors.get_mut(h).expect("live").set_team(team);
    let vehicle = seed::object(f, 1, 0);
    for at in [0xc, 0x10, 0x12c, 0x13c] {
        seed::set_u32(f, vehicle, at, NONE);
    }
}

/// Slot `i` was last noticed near seat [`SEAT`] of object 0 with `ticks` left.
fn noticed_at_seat(f: &mut Fixture, i: usize, ticks: i16) {
    let mut s = f.ai.player_slots.slot(i);
    s.set_near_object(0);
    s.set_near_word(SEAT as i16);
    s.set_near_timer(ticks);
    f.ai.player_slots.set_slot(i, &s);
}

/// The players' actor and one player, noticed at the seat.
fn one_player_at_seat(f: &mut Fixture) {
    seat_scene(f, 1);
    one_player(f);
    noticed_at_seat(f, 0, 5);
}

/// The players' actor and two players, the second noticed at the seat.
fn second_player_at_seat(f: &mut Fixture) {
    seat_scene(f, 1);
    two_players(f);
    noticed_at_seat(f, 1, 5);
}

/// A vehicle carrying a biped (object 1, its child) whose actor is actor 0.
fn rider(f: &mut Fixture) {
    seat_scene(f, 1);
    two_players(f);
    let vehicle = f.objects.handle_at(0).expect("seeded");
    let biped = seed::object(f, 0, 0);
    seed::set_u32(f, vehicle, 0x10, u32::from(biped.index()));
    for at in [0xc, 0x10, 0x13c] {
        seed::set_u32(f, biped, at, NONE);
    }
    seed::set_u32(f, biped, 0x14, u32::from(vehicle.index()));
    seed::set_u32(f, biped, 0x12c, 0);
}

/// `1b8d80`'s arguments: actor 0, seat [`SEAT`], object 0 and the flag.
fn seat(flag: u32) -> Args {
    Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ebx, SEAT).with_stack(0, 0).with_stack(1, flag)
}

/// `1bbcc0`'s arguments: object 0, the player, seat [`SEAT`].
fn took_seat(player: u32) -> Args {
    Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, player).with_stack(0, SEAT)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1c79f6, "reset the AI for a level", seed: dirty, args: Args::none(), compare: [Globals, PlayerSlots, Actors, Swarms, Props, PropRefs, Tracks, Clumps, Joints, FiringSets, Flocks, CommandScripts, CsRecords, CsContext, ScriptGlobals, SwarmGlobals, FlockGlobals]),
        sim_ai::case!(0x1c8010, "level defaults", seed: dirty, args: Args::none(), compare: [Globals, PlayerSlots]),
        sim_ai::case!(0x1c8010, "level defaults over two players", seed: two_players, args: Args::none(), compare: [Globals, PlayerSlots]),
        sim_ai::case!(0x1c80f0, "add a player to the first free slot", seed: one_player, args: Args::none().with_reg(Reg::Esi, 0x8000_0002), compare: [PlayerSlots]),
        sim_ai::case!(0x1c80f0, "both slots taken: a third player has none", seed: two_players, args: Args::none().with_reg(Reg::Esi, 0x8000_0003), compare: [PlayerSlots]),
        sim_ai::case!(0x1c9500, "unit of another team", seed: dirty, args: Args::none().with_reg(Reg::Ecx, u32::MAX).with_stack(0, 0).with_stack(1, 1), compare: [Ret, Actors, Objects]),
        sim_ai::case!(0x1c95d0, "damage notice, AI off", seed: |_| {}, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 3).with_stack(3, 0.5f32.to_bits()), compare: [Actors, Props, Objects]),
        sim_ai::case!(0x1c9a00, "refresh the props of each actor", seed: dirty, args: Args::none(), compare: [Props, PropRefs, Tracks]),
        sim_ai::case!(0x1c9580, "carrier of an object", seed: dirty, args: Args::none().with_reg(Reg::Edi, u32::MAX).with_stack(0, 1), compare: [Ret]),
        sim_ai::case!(0x1c8180, "find a player's slot by handle", seed: one_player, args: Args::none().with_reg(Reg::Ebx, 0x8000_0001), compare: [Ret]),
        sim_ai::case!(0x1c8180, "find the second player's slot", seed: two_players, args: Args::none().with_reg(Reg::Ebx, 0x8000_0002), compare: [Ret]),
        sim_ai::case!(0x1c8180, "a player with no slot: 0", seed: two_players, args: Args::none().with_reg(Reg::Ebx, 0x8000_0003), compare: [Ret]),
        sim_ai::case!(0x1c9c80, "hurt notice, AI off", seed: |_| {}, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edx, 0).with_stack(0, 3).with_stack(1, 0.5f32.to_bits()).with_stack(2, 0).with_stack(3, 0), compare: [Props, PropRefs, Tracks, PlayerSlots, Objects]),
        sim_ai::case!(0x1c9c80, "hurt notice restarts the carrier-to-victim timer", seed: hurt_pair, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Edx, SOURCE).with_stack(0, 1).with_stack(1, 0.5f32.to_bits()).with_stack(2, 0).with_stack(3, 0), compare: [Raw, Actors, Props, PropRefs, Tracks, PlayerSlots, Objects]),
        // No prop references: the walk of `1ca2d0` ends at once, with none (the holder's handle).
        sim_ai::case!(0x1ca2d0, "no prop references, flag clear", seed: dirty, args: Args::none().with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x1ca2d0, "no prop references, flag set", seed: dirty, args: Args::none().with_stack(0, 1), compare: [Ret]),
        sim_ai::case!(0x1ca630, "no holder: false, the out word kept", seed: dirty, args: Args::none().with_mem(Slot::Stack(0), &[0x1234_5678]), compare: [Ret, Mem]),
        sim_ai::case!(0x1ca670, "no holder with the flag", seed: dirty, args: Args::none(), compare: [Ret]),
        sim_ai::case!(0x1c8150, "find a player's slot", seed: one_player, args: Args::none().with_reg(Reg::Edx, 0x8000_0001), compare: [Ret]),
        sim_ai::case!(0x1c8150, "find the second player's slot", seed: two_players, args: Args::none().with_reg(Reg::Edx, 0x8000_0002), compare: [Ret]),
        sim_ai::case!(0x1c8150, "a player with no slot", seed: two_players, args: Args::none().with_reg(Reg::Edx, 0x8000_0003), compare: [Ret]),
        // `1b8d80`: whether a seat is held against an actor.
        sim_ai::case!(0x1b8d80, "nobody holds the seat", seed: |f| seat_scene(f, 1), args: seat(0), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "the vehicle's seat bit", seed: |f| { seat_scene(f, 1); let v = f.objects.handle_at(0).expect("seeded"); seed::set_u32(f, v, 0x3b0, 1 << SEAT) }, args: seat(1), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "the second seat word, flag clear", seed: |f| { seat_scene(f, 1); let v = f.objects.handle_at(0).expect("seeded"); seed::set_u32(f, v, 0x3b4, 1 << SEAT) }, args: seat(0), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "the second seat word, flag set", seed: |f| { seat_scene(f, 1); let v = f.objects.handle_at(0).expect("seeded"); seed::set_u32(f, v, 0x3b4, 1 << SEAT) }, args: seat(1), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "one player noticed at the seat", seed: one_player_at_seat, args: seat(0), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "two players, the second noticed at the seat", seed: second_player_at_seat, args: seat(0), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "the player's ticks have run out", seed: |f| { second_player_at_seat(f); noticed_at_seat(f, 1, 0) }, args: seat(0), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "another seat of the vehicle", seed: second_player_at_seat, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ebx, SEAT + 1).with_stack(0, 0).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "an actor not of the players' team", seed: |f| { second_player_at_seat(f); let a = f.ai.actors.handle_at(0).expect("seeded"); f.ai.actors.get_mut(a).expect("live").set_team(2) }, args: seat(0), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "campaign: the team's pair bit is clear", seed: |f| { second_player_at_seat(f); f.engine_mode = 1 }, args: seat(0), compare: [Ret]),
        sim_ai::case!(0x1b8d80, "the actor holds the seat itself", seed: |f| { seat_scene(f, 2); let a = f.ai.actors.handle_at(0).expect("seeded"); let a = f.ai.actors.get_mut(a).expect("live"); a.set_o2f2(30); a.set_o2e8(0); a.set_o2ec(SEAT as i16) }, args: seat(0), compare: [Ret]),
        // `1bbcc0`: a player took a seat.
        sim_ai::case!(0x1bbcc0, "AI disabled", seed: |f| { second_player_at_seat(f); f.ai.globals.set_enabled(0) }, args: took_seat(0x8000_0002), compare: [PlayerSlots, Actors]),
        sim_ai::case!(0x1bbcc0, "a player with no slot", seed: |f| { seat_scene(f, 1); two_players(f) }, args: took_seat(0x8000_0003), compare: [PlayerSlots, Actors]),
        sim_ai::case!(0x1bbcc0, "the second player's slot notes the seat", seed: |f| { seat_scene(f, 1); two_players(f) }, args: took_seat(0x8000_0002), compare: [PlayerSlots, Actors, Objects]),
        sim_ai::case!(0x1bbcc0, "a rider's actor faces the player", seed: rider, args: took_seat(0x8000_0001), compare: [PlayerSlots, Actors, Objects]),
    ]
}
