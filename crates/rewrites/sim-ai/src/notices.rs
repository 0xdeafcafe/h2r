//! The notices (lane 1): player slots and the unit-side entries `1c9500` to `1ca9f0`,
//! and the level's init of the AI (`1c79f6`, `1c8010`).

use sim_world::Pool;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::records::{AiGlobals, PLAYER_SLOTS};

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1c79f6, "notices::f1c79f6"),
    (0x1c8010, "notices::f1c8010"),
    (0x1c80f0, "notices::f1c80f0"),
    (0x1c8150, "notices::f1c8150"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// Frees every element of `pool`, as `16b7a0` (`datum_delete_all`) leaves an array: none live.
fn delete_all<T>(pool: &mut Pool<T>) {
    for h in pool.handles() {
        let _ = pool.free(h);
    }
}

/// `1c79f6`: the AI's reset for a level: the globals are set to their level defaults (`1c8010`),
/// every array is emptied, the swarm, flock and script globals zeroed, and the AI enabled.
pub fn f1c79f6(cx: &mut AiCx) {
    f1c8010(cx);
    delete_all(&mut cx.ai.actors);
    // `13e210`: the sight cache is emptied; here it is the store's own.
    cx.ai.sight_cache = crate::records::SightCache::default();
    delete_all(&mut cx.ai.swarms);
    delete_all(&mut cx.ai.props);
    delete_all(&mut cx.ai.prop_refs);
    delete_all(&mut cx.ai.tracks);
    crate::x::ai::f200b30(cx);
    cx.ai.swarm_globals = crate::records::SwarmGlobals::default();
    delete_all(&mut cx.ai.clumps);
    delete_all(&mut cx.ai.joints);
    delete_all(&mut cx.ai.firing_sets);
    delete_all(&mut cx.ai.command_scripts);
    delete_all(&mut cx.ai.cs_records);
    cx.ai.cs_context.set_third(NONE);
    cx.ai.cs_context.set_fourth(NONE);
    crate::x::ai::f20b9b0(cx);
    cx.ai.flock_globals = crate::records::FlockGlobals::default();
    delete_all(&mut cx.ai.flocks);
    crate::flocks::f295970(cx);
    // The globals' words `+0x3c` to `+0x340` are zero, and the update is enabled.
    let g = &mut cx.ai.globals;
    for i in 0x3c..0x340 {
        g.bytes[i] = 0;
    }
    g.set_enabled(1);
}

/// `1c8010`: the AI's level defaults: the globals zero but for the flags and the none handles
/// the level starts with, the player slots empty, and each player of the players array added (`1c80f0`).
pub fn f1c8010(cx: &mut AiCx) {
    cx.ai.globals = AiGlobals::default();
    {
        let g = &mut cx.ai.globals;
        g.set_on(1);
        g.set_ran(1);
        g.set_o14(NONE);
        g.set_o340(1);
        g.set_o20(1);
        g.set_o364(NONE);
        g.set_o36c(NONE);
        g.set_pairs([NONE; 6]);
    }
    for i in 0..PLAYER_SLOTS {
        let mut s = cx.ai.player_slots.slot(i);
        s.set_player(NONE);
        s.set_near_object(NONE);
        s.set_near_timer(0);
        cx.ai.player_slots.set_slot(i, &s);
    }
    let players: Vec<sim_world::Handle> = cx.players.players.iter().map(|(h, _)| h).collect();
    for h in players {
        f1c80f0(cx, h.raw());
    }
}

/// `1c80f0` (`esi` a player handle): in a game whose engine mode is 1, the player takes the first
/// player slot that holds none, with nothing noticed near it.
pub fn f1c80f0(cx: &mut AiCx, player: u32) {
    if cx.engine_mode() != 1 {
        return;
    }
    for i in 0..PLAYER_SLOTS {
        let mut s = cx.ai.player_slots.slot(i);
        if s.player() == NONE {
            s = crate::records::PlayerSlot::default();
            s.set_player(player);
            s.set_near_object(NONE);
            s.set_near_word(-1);
            s.set_near_timer(0);
            cx.ai.player_slots.set_slot(i, &s);
            return;
        }
    }
}

/// `1c8150` (`edx` a player handle): the index of the player's slot, -1 when it has none.
pub fn f1c8150(cx: &mut AiCx, player: u32) -> i16 {
    for i in 0..PLAYER_SLOTS {
        if cx.ai.player_slots.slot(i).player() == player {
            return i as i16;
        }
    }
    -1
}
