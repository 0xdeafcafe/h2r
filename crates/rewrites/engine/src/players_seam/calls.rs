//! The guest functions rows 1 and 18 call, as the callees their `World` rows
//! declare (docs/engine/sim-world.md, "World rows and callouts"). Each is
//! one callout: the seam scatters the players, the object table and the
//! stream before it and imports what it writes after it.
//!
//! Every callee reads the players, the objects and the stream. A callee
//! that can create, delete or change objects (`ALL`) writes the objects
//! too; the others write the players and the stream only.

use sim_world::{StoreId as S, StoreSet};

use crate::sim_tick::Callee;

const READS: StoreSet = StoreSet::of(&[S::Players, S::Objects, S::Rng]);
const PLAYERS: StoreSet = StoreSet::of(&[S::Players, S::Rng]);
const ALL: StoreSet = StoreSet::of(&[S::Players, S::Objects, S::Rng]);

const fn callee(entry: u32, name: &'static str, writes: StoreSet) -> Callee {
    Callee { entry, name, reads: READS, writes }
}

// Row 1, `players_before`.
pub const PROLOGUE: Callee = callee(0x0014_d2a0, "prologue", ALL);
pub const SPAWN_OK: Callee = callee(0x0015_dd40, "spawn_ok", PLAYERS);
pub const RESPAWN_A: Callee = callee(0x0014_f0f0, "respawn_a", ALL);
pub const SPAWN_AT: Callee = callee(0x0014_f2e0, "spawn_at", ALL);
pub const SPAWN_DONE: Callee = callee(0x0015_ed60, "spawn_done", ALL);
pub const COOP_WALK: Callee = callee(0x0014_cdd0, "coop_walk", ALL);
pub const DISPLAY_TEST: Callee = callee(0x0016_3b60, "display_test", PLAYERS);
pub const NO_BODY: Callee = callee(0x0015_0790, "no_body", ALL);
pub const USER_ENTRY: Callee = callee(0x001e_6b00, "user_entry", PLAYERS);
pub const REPLY_C: Callee = callee(0x0014_f820, "reply_c", ALL);
pub const REPLY_D: Callee = callee(0x0015_05f0, "reply_d", ALL);
pub const MAY_MARK: Callee = callee(0x0022_59f0, "may_mark", PLAYERS);
pub const MARK: Callee = callee(0x0022_59a0, "mark", PLAYERS);
pub const CLIENT_MARK: Callee = callee(0x000a_9400, "client_mark", PLAYERS);
pub const LOCAL_MARK: Callee = callee(0x0016_2d00, "local_mark", PLAYERS);

// Row 18, `players_after`.
pub const CONTROLS: Callee = callee(0x0017_6780, "controls", ALL);
pub const HOLDS: Callee = callee(0x000c_c460, "holds", PLAYERS);
pub const FLAG_UNIT: Callee = callee(0x000b_7360, "flag_unit", ALL);
pub const EVENT_SEND: Callee = callee(0x000a_7c50, "event_send", ALL);
pub const EVENT_QUEUE: Callee = callee(0x0019_eb30, "event_queue", ALL);
pub const REPLY_BUILD: Callee = callee(0x000d_6660, "reply_build", ALL);
pub const REPLY_UNIT: Callee = callee(0x000d_66d0, "reply_unit", ALL);
pub const REPLY_SEND: Callee = callee(0x000d_7b80, "reply_send", ALL);
pub const FADE_CLEAR: Callee = callee(0x0015_3cd0, "fade_clear", PLAYERS);
pub const FADE: Callee = callee(0x0015_3bd0, "fade", PLAYERS);
pub const ENTITY_FLAGS: Callee = callee(0x000b_58c0, "entity_flags", PLAYERS);
pub const TIMERS: Callee = callee(0x0015_21d0, "timers", ALL);
pub const INSIDE: Callee = callee(0x0011_c470, "inside", PLAYERS);
pub const SWITCH: Callee = callee(0x0012_b850, "switch", ALL);
pub const STEP: Callee = callee(0x0015_08e0, "step", ALL);
pub const SLOT_STEP: Callee = callee(0x001e_6bd0, "slot_step", ALL);

/// Row 1's callees.
pub const BEFORE: &[Callee] = &[
    PROLOGUE,
    SPAWN_OK,
    RESPAWN_A,
    SPAWN_AT,
    SPAWN_DONE,
    COOP_WALK,
    DISPLAY_TEST,
    NO_BODY,
    USER_ENTRY,
    REPLY_C,
    REPLY_D,
    MAY_MARK,
    MARK,
    CLIENT_MARK,
    LOCAL_MARK,
];

/// Row 18's callees.
pub const AFTER: &[Callee] = &[
    CONTROLS,
    HOLDS,
    FLAG_UNIT,
    EVENT_SEND,
    EVENT_QUEUE,
    REPLY_BUILD,
    REPLY_UNIT,
    REPLY_SEND,
    FADE_CLEAR,
    FADE,
    ENTITY_FLAGS,
    TIMERS,
    INSIDE,
    SWITCH,
    STEP,
    SLOT_STEP,
];

/// Every guest function the two rows call.
pub const GUEST_CALLS: &[u32] = &[
    PROLOGUE.entry,
    SPAWN_OK.entry,
    RESPAWN_A.entry,
    SPAWN_AT.entry,
    SPAWN_DONE.entry,
    COOP_WALK.entry,
    DISPLAY_TEST.entry,
    NO_BODY.entry,
    USER_ENTRY.entry,
    REPLY_C.entry,
    REPLY_D.entry,
    MAY_MARK.entry,
    MARK.entry,
    CLIENT_MARK.entry,
    LOCAL_MARK.entry,
    CONTROLS.entry,
    HOLDS.entry,
    FLAG_UNIT.entry,
    EVENT_SEND.entry,
    EVENT_QUEUE.entry,
    REPLY_BUILD.entry,
    REPLY_UNIT.entry,
    REPLY_SEND.entry,
    FADE_CLEAR.entry,
    FADE.entry,
    ENTITY_FLAGS.entry,
    TIMERS.entry,
    INSIDE.entry,
    SWITCH.entry,
    STEP.entry,
    SLOT_STEP.entry,
];
