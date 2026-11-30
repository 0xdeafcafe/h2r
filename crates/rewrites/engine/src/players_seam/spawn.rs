//! The spawn gate `15dd40` (docs/rewrites/sim-rewrite.md, "Seats and rules
//! (phase 7)") as typed decisions over the players store: row 1's `spawn_ok`
//! seam composes them. `eax` is a player's handle; the answer says whether
//! `players_before` may spawn it now.
//!
//! The gate takes part in three ways, in order: the player takes part in the
//! round (`158a50`, with the out-of-lives test `15db30`), a local user can
//! spawn (`15b2f0`), and the respawn timer (`+0x164`) has run out. A timer
//! above zero counts down (the death event on the ticks at three, two and one
//! seconds and at the last tick, the fade `+0x170`, the entity mark `a7840`),
//! and a timer at zero waits for the slot's turn (the staggered check).
//! Only the event post still reaches the guest (`19eb30`, through the seam's
//! `EVENT_QUEUE` callout, and the network message `b5a70`).

use sim_players::Player;

/// The globals the gate reads outside the players store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Globals {
    /// The machine's mode, `[[4e6948] + 0xc]`; 4 is a client.
    pub machine: u8,
    /// `[game + 0x6c]`, the mapped users' count.
    pub mapped: u16,
    /// `[game + 0xc04]`.
    pub flag: u32,
    /// `[game + 0x70]`, the tick of the last staggered spawn.
    pub since: u32,
    /// `[[4e6948] + 0x1b8]`, the lives setting.
    pub lives: i32,
    /// `[[510c54] + 2]`, the ticks per second (`i16`, sign-extended).
    pub rate: i32,
    /// `[[510c54] + 8]`, the tick.
    pub tick: u32,
}

const NONE: u32 = u32::MAX;

/// `15db30`: a positive lives setting, no unit, no lives left.
fn out_of_lives(p: &Player, g: &Globals) -> bool {
    g.lives > 0 && p.u32_at(0x2c) == NONE && p.u16_at(0x1ac) == 0
}

/// `158a50`: the player takes part in the round.
pub fn takes_part(p: &Player, g: &Globals) -> bool {
    let flags = p.u16_at(2);
    if flags & 1 == 0 || flags & 2 != 0 || p.u8_at(0xc0) == 0xff {
        return false;
    }
    if p.u32_at(0x2c) != NONE {
        return true;
    }
    if flags & 0x4000 != 0 {
        return false;
    }
    !out_of_lives(p, g)
}

/// `15b2f0`: a local user is mapped and the machine is a client or the
/// game's `+0xc04` is 1.
pub fn user_ready(g: &Globals) -> bool {
    g.mapped == 1 && (g.machine == 4 || g.flag == 1)
}

/// The gate before its timer: false when the player may not spawn at all.
pub fn eligible(p: &Player, g: &Globals) -> bool {
    takes_part(p, g) && user_ready(g)
}

/// `15ddaa..15ddd5`: the kind of the death event a counting timer posts.
pub fn death_kind(timer: i32, rate: i32) -> Option<u32> {
    if timer == rate.wrapping_mul(3) || timer == rate.wrapping_mul(2) || timer == rate {
        Some(0x14)
    } else if timer == 1 {
        Some(0x15)
    } else {
        None
    }
}

/// The event the gate builds on its stack, the nine words `19eb90` takes:
/// the player twice, nobody for the rest, `+0x20` a halfword of `0xffff`.
pub fn death_event(raw: u32, kind: u32) -> [u32; 9] {
    [0, kind, raw, raw, NONE, NONE, NONE, 0, 0xffff]
}

/// `15de0a..15de51`: the timer one lower and the fade (the seconds left, held
/// to `0..=0x3ff`). `None` is `idiv`'s divide error, a zero rate.
pub fn count_down(timer: i32, rate: i32) -> Option<(i32, u32)> {
    let left = timer.wrapping_sub(1);
    let seconds = left.checked_div(rate)?;
    Some((left, seconds.clamp(0, 0x3ff) as u32))
}

/// `15de51..15de97`: whether the gate says yes, once the timer is as the
/// countdown left it. A timer left above zero says no; at zero the player
/// waits for its slot's turn once more than three ticks have passed since
/// the last staggered spawn.
pub fn finished(timer: i32, g: &Globals, slot: u32) -> bool {
    if timer != 0 {
        return false;
    }
    let since = g.tick.wrapping_sub(g.since) as i32;
    if since < 0 || since <= 3 {
        return true;
    }
    (slot & 0x1f) == (since as u32 & 0x1f)
}

/// What the gate does to a player, and its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub ready: bool,
    /// The death event's kind, posted before the countdown's writes.
    pub event: Option<u32>,
    /// The timer and the fade as the countdown writes them (`+0x164`,
    /// `+0x170`), and the entity mark `a7840 (slot, 0x80)` that follows.
    pub counted: Option<(i32, u32)>,
}

/// The gate for the player in `slot` (the handle's low half), from the
/// players store and the globals. `None` is a zero ticks per second, `idiv`'s
/// divide error at `15de24`.
pub fn judge(p: &Player, g: &Globals, slot: u32) -> Option<Verdict> {
    if !eligible(p, g) {
        return Some(Verdict { ready: false, event: None, counted: None });
    }
    let timer = p.u32_at(0x164) as i32;
    if timer <= 0 {
        return Some(Verdict { ready: finished(timer, g, slot), event: None, counted: None });
    }
    let event = death_kind(timer, g.rate).filter(|_| g.machine != 4);
    let (left, fade) = count_down(timer, g.rate)?;
    Some(Verdict { ready: finished(left, g, slot), event, counted: Some((left, fade)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn globals() -> Globals {
        Globals { machine: 5, mapped: 1, flag: 1, since: 100, lives: 0, rate: 30, tick: 200 }
    }

    #[test]
    fn the_event_ticks_are_the_third_second_and_first_and_the_last() {
        assert_eq!(death_kind(90, 30), Some(0x14));
        assert_eq!(death_kind(60, 30), Some(0x14));
        assert_eq!(death_kind(30, 30), Some(0x14));
        assert_eq!(death_kind(1, 30), Some(0x15));
        assert_eq!(death_kind(1, 1), Some(0x14), "one tick a second: the second check wins");
        assert_eq!(death_kind(45, 30), None);
    }

    #[test]
    fn the_countdown_holds_the_fade_to_its_range() {
        assert_eq!(count_down(61, 30), Some((60, 2)));
        assert_eq!(count_down(1, 30), Some((0, 0)));
        assert_eq!(count_down(0x7fff, 1), Some((0x7ffe, 0x3ff)));
        assert_eq!(count_down(5, 0), None);
    }

    #[test]
    fn a_zero_timer_waits_for_the_slots_turn() {
        let g = globals();
        assert!(!finished(2, &g, 0), "a running timer says no");
        assert!(finished(0, &Globals { tick: 102, ..g }, 7), "within three ticks");
        assert!(finished(0, &Globals { tick: 99, ..g }, 7), "a negative difference");
        assert!(!finished(0, &Globals { tick: 110, ..g }, 7));
        assert!(finished(0, &Globals { tick: 100 + 32 + 7, ..g }, 7));
    }

    #[test]
    fn a_remote_machine_needs_the_flag() {
        assert!(user_ready(&globals()));
        assert!(!user_ready(&Globals { flag: 0, ..globals() }));
        assert!(user_ready(&Globals { flag: 0, machine: 4, ..globals() }));
        assert!(!user_ready(&Globals { mapped: 2, ..globals() }));
    }
}
