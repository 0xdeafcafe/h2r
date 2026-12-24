//! Differential cases for `top` (`1c79c0` to `1c9f30`). Seeds are small: the AI on and enabled, a
//! few records, no objects (the harness adds the objects a case names). Pointer blocks hold at most
//! 48 words, so the sweep's list (`1c8700`, `1c88c0`) is seeded with a handful of elements.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Squad};

use crate::seed;

fn off(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(0);
}

fn on(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
}

/// The first object of the table, as a raw handle.
const OBJECT0: u32 = 0xe26f_0000;

/// The AI on, the first object a biped that names no actor.
fn no_actor(f: &mut Fixture) {
    on(f);
    let o = seed::object(f, 0, 0);
    seed::set_u32(f, o, 0x12c, u32::MAX);
}

/// `stunnable` with the AI disabled.
fn off_with_actor(f: &mut Fixture) {
    crate::actor_helpers::stunnable(f);
    f.ai.globals.set_enabled(0);
}

/// One squad that holds one actor, and one detached inactive actor on the globals' list.
fn sweep(f: &mut Fixture) {
    on(f);
    let actor = f.ai.actors.alloc(Actor::default()).expect("room");
    let detached = f.ai.actors.alloc(Actor::default()).expect("room");
    let squad = f.ai.squads.alloc(Squad::default()).expect("room");
    {
        let s = f.ai.squads.get_mut(squad).expect("live");
        s.set_o0a(1);
        s.set_o78(5);
        s.set_first_actor(actor.raw());
    }
    f.ai.actors.get_mut(actor).expect("live").set_next_in_squad(u32::MAX);
    {
        let a = f.ai.actors.get_mut(detached).expect("live");
        a.set_next_in_squad(u32::MAX);
        a.set_inactive_since(3);
    }
    f.ai.globals.set_o14(detached.raw());
}

/// Two players, the first near object 5, the second near object 7, each with ticks left.
fn two_players_near(f: &mut Fixture) {
    on(f);
    for (i, (player, object)) in [(0x8000_0001u32, 5u32), (0x8000_0002, 7)].into_iter().enumerate() {
        let mut s = f.ai.player_slots.slot(i);
        s.set_player(player);
        s.set_near_object(object);
        s.set_near_word(1);
        s.set_near_timer(9);
        f.ai.player_slots.set_slot(i, &s);
    }
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1c79c0, "dispose the sight cache", seed: on, args: Args::none(), compare: [Valid]),
        sim_ai::case!(0x1c7bb0, "disabled", seed: off, args: Args::none(), compare: [Valid]),
        sim_ai::case!(0x1c7bb0, "an empty AI", seed: on, args: Args::none(), compare: [Valid]),
        // eax: the player; edi: the bsp word.
        sim_ai::case!(0x1c7e70, "a player with no unit", seed: on, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 0), compare: [Valid]),
        sim_ai::case!(0x1c7f60, "disabled", seed: off, args: Args::none(), compare: [Valid]),
        sim_ai::case!(0x1c7f60, "enabled", seed: on, args: Args::none(), compare: [Valid]),
        sim_ai::case!(0x1c7f80, "the cache's function words", seed: on, args: Args::none().with_stack(0, 0), compare: [Valid]),
        sim_ai::case!(0x1c7fe0, "empty the player slots", seed: on, args: Args::none(), compare: [Valid]),
        sim_ai::case!(0x1c7fe0, "empty two players' slots", seed: two_players_near, args: Args::none(), compare: [PlayerSlots]),
        // edi: the object.
        sim_ai::case!(0x1c8390, "forget an object", seed: on, args: Args::none().with_reg(Reg::Edi, 0), compare: [Valid]),
        sim_ai::case!(0x1c8390, "the second player forgets the object", seed: two_players_near, args: Args::none().with_reg(Reg::Edi, 7), compare: [PlayerSlots]),
        // ecx: the actor; edx: the damage; stack 0: the damage record (flags byte at +4).
        sim_ai::case!(0x1c8440, "no actor", seed: on, args: Args::none().with_reg(Reg::Ecx, u32::MAX).with_mem(Slot::Reg(Reg::Edx), &[1.0f32.to_bits()]).with_mem(Slot::Stack(0), &[0, 8]), compare: [Ret, Mem]),
        sim_ai::case!(0x1c8440, "a damage without the bit", seed: sweep, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Reg(Reg::Edx), &[1.0f32.to_bits()]).with_mem(Slot::Stack(0), &[0, 0]), compare: [Ret, Mem]),
        sim_ai::case!(0x1c8440, "a scale of zero", seed: sweep, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Reg(Reg::Edx), &[2.0f32.to_bits()]).with_mem(Slot::Stack(0), &[0, 8]), compare: [Ret, Mem]),
        // eax: a squad or none; stack 0: the flag.
        sim_ai::case!(0x1c84a0, "disabled", seed: off, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_stack(0, 1), compare: [Valid]),
        sim_ai::case!(0x1c84a0, "every actor", seed: sweep, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_stack(0, 1), compare: [Valid]),
        // stack 3: the out byte.
        sim_ai::case!(0x1c8560, "no swarms", seed: on, args: Args::none().with_mem(Slot::Stack(3), &[0]), compare: [Ret, Mem]),
        // stack 0 and 1: two elements (kind, handle, key).
        sim_ai::case!(0x1c86d0, "the later key sorts first", seed: on, args: Args::none().with_mem(Slot::Stack(0), &[1, 0, 5]).with_mem(Slot::Stack(1), &[1, 0, 9]), compare: [Ret]),
        sim_ai::case!(0x1c86d0, "equal keys, kind decides", seed: on, args: Args::none().with_mem(Slot::Stack(0), &[0, 0, 5]).with_mem(Slot::Stack(1), &[1, 0, 5]), compare: [Ret]),
        // stack 1: the list (count and cursor, then elements of three words).
        sim_ai::case!(0x1c8700, "an empty AI", seed: on, args: Args::none().with_mem(Slot::Stack(1), &[0; 48]), compare: [Mem]),
        sim_ai::case!(0x1c8700, "a squad and a detached actor", seed: sweep, args: Args::none().with_mem(Slot::Stack(1), &[0; 48]), compare: [Mem]),
        // stack 1: the list; stack 3: the out byte.
        sim_ai::case!(0x1c88c0, "an empty list", seed: on, args: Args::none().with_mem(Slot::Stack(1), &[0; 48]).with_mem(Slot::Stack(3), &[0]), compare: [Ret, Mem]),
        // esi: a; stack 0: b; ebx: the object to pass; cx, dx: the clusters; stack 1: the mode,
        // 2 to 4: the flags, 5: the out word.
        sim_ai::case!(0x1c8df0, "clusters that do not see each other", seed: on, args: Args::none().with_reg(Reg::Ebx, u32::MAX).with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, 1).with_stack(1, 0).with_stack(2, 0).with_stack(3, 0).with_stack(4, 0).with_mem(Slot::Reg(Reg::Esi), &[0, 0, 0]).with_mem(Slot::Stack(0), &[0x3f80_0000, 0, 0]), compare: [Ret, Mem]),
        // stack 0 and 1: the teams; 2: noticed; 3: quiet.
        sim_ai::case!(0x1c9830, "disabled", seed: off, args: Args::none().with_stack(0, 0).with_stack(1, 1).with_stack(2, 1).with_stack(3, 0), compare: [Valid]),
        sim_ai::case!(0x1c9830, "no clumps", seed: on, args: Args::none().with_stack(0, 0).with_stack(1, 1).with_stack(2, 1).with_stack(3, 0), compare: [Valid]),
        // ebx: the set; stack 0: the bit count.
        sim_ai::case!(0x1c9b50, "no actors", seed: on, args: Args::none().with_stack(0, 40).with_mem(Slot::Reg(Reg::Ebx), &[u32::MAX; 2]), compare: [Ret, Mem]),
        sim_ai::case!(0x1c9b50, "disabled", seed: off, args: Args::none().with_stack(0, 64).with_mem(Slot::Reg(Reg::Ebx), &[u32::MAX; 2]), compare: [Ret, Mem]),
        // eax: an object; edi: the other.
        sim_ai::case!(0x1c9c00, "disabled", seed: off, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 0), compare: [Valid]),
        sim_ai::case!(0x1c9c00, "no object", seed: on, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_reg(Reg::Edi, 0), compare: [Valid]),
        sim_ai::case!(0x1c9e10, "disabled", seed: off, args: Args::none().with_reg(Reg::Eax, 0), compare: [Valid]),
        // eax: an object, edi: a pointer to a direction, xmm0: the amount. `stunnable` is the actor_helpers seed:
        // the object names the actor, whose character has a limit of 1.0.
        sim_ai::case!(0x1c9e10, "an object whose actor takes the stun", seed: crate::actor_helpers::stunnable, args: crate::actor_helpers::stun_args(OBJECT0, Some([0.0, 3.0, 4.0]), 2.0), compare: [Actors]),
        sim_ai::case!(0x1c9e10, "an amount at the limit, edi unmapped", seed: crate::actor_helpers::stunnable, args: crate::actor_helpers::stun_args(OBJECT0, None, 1.0), compare: [Actors]),
        sim_ai::case!(0x1c9e10, "an object with no actor, edi unmapped", seed: no_actor, args: crate::actor_helpers::stun_args(OBJECT0, None, 2.0), compare: [Actors]),
        sim_ai::case!(0x1c9e10, "disabled, edi unmapped", seed: off_with_actor, args: crate::actor_helpers::stun_args(OBJECT0, None, 2.0), compare: [Actors]),
        // stack 0: the index.
        sim_ai::case!(0x1c9e50, "no globals tag", seed: on, args: Args::none().with_stack(0, 1), compare: [Ret]),
        sim_ai::case!(0x1c9e50, "an index out of range", seed: on, args: Args::none().with_stack(0, 9), compare: [Ret]),
        // stack 0: the fraction.
        sim_ai::case!(0x1c9ee0, "a fraction of nothing", seed: on, args: Args::none().with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x1c9ee0, "a fraction above one", seed: on, args: Args::none().with_stack(0, 2.0f32.to_bits()), compare: [Ret]),
        // stack 0: the object.
        sim_ai::case!(0x1c9f30, "disabled", seed: off, args: Args::none().with_stack(0, 0), compare: [Valid]),
    ]
}
