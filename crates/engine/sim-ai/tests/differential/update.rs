//! Differential cases for `update`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::Args;

/// AI on and enabled, the player slots empty, the globals as the level init `1c8010` leaves
/// them: the handles are none (a zero handle is actor 0, which `201ea0` then walks), the flags
/// at `+2`, `+0x20` and `+0x340` set.
fn ai_on(f: &mut Fixture) {
    let g = &mut f.ai.globals;
    g.set_on(1);
    g.set_enabled(1);
    g.set_ran(1);
    g.set_o14(u32::MAX);
    g.set_pairs([u32::MAX; 6]);
    g.set_o364(u32::MAX);
    g.set_o36c(u32::MAX);
    g.set_o20(1);
    g.set_o340(1);
    // A scenario with no AI block (`2959c0` finds the counts at `+0xc8` and `+0x120` not above zero).
    f.tags = std::mem::take(&mut f.tags).with_scenario_ai(None);
    // The slots as `1c8010` leaves them: no player, nothing noticed near.
    for i in 0..sim_ai::records::GUEST_PLAYER_SLOTS {
        let mut s = f.ai.player_slots.slot(i);
        s.set_player(u32::MAX);
        s.set_near_object(u32::MAX);
        f.ai.player_slots.set_slot(i, &s);
    }
    // The dialogue init `20b9b0`: two rosters, each with its handles (`+0x7d0`, `+0x7d8` and the
    // second's at `+0xfac`, `+0xfb0`) none; a zero handle is vocalisation 0, which `20fb30` walks.
    for at in [0x7d0, 0x7d8, 0xfac, 0xfb0] {
        f.ai.dialogue.bytes[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    }
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1c81c0, "player slots, nobody near", seed: ai_on, args: Args::none(), compare: [PlayerSlots, Objects]),
        sim_ai::case!(0x1c83c0, "the update, AI on", seed: ai_on, args: Args::none(), compare: [Globals, Actors, PlayerSlots, Rng]),
    ]
}
