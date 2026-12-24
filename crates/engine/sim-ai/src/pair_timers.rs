//! The pair timers' table (`[0x4f55ec]`, `sim_game::timers::State`): the functions of
//! `1df640` to `1df950` that read and edit it. A timer holds a pair of teams, and the table's two
//! 16 x 16 bit matrices say which pairs are at war and which have made peace.
//!
//! The game store owns the table. The AI's game view is read-only, so the damage notice uses
//! `provoke_live` to restart a timer in guest memory. A fire the retail function makes
//! ends in the AI's notice `1c9830`; the port returns the notice's
//! arguments ([`AiNotice`]) in call order for the caller to hand to the AI. `1df9c0` and `1dfaa0` are
//! `State::fire` and its bit marker in `sim-game`.
//!
//! The retail table keeps the memory of a timer it removed or never used; `State` keeps only the live ones, so a
//! timer added into a slot starts with the stamp `0` and not the stale one.

use sim_game::timers::{MAX_TIMERS, Notice, State, Timer};

use crate::entry::Port;
use crate::fp;
use crate::limits::Limits;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1df640, "pair_timers::game_team_is_traitor"),
    (0x1df6c0, "pair_timers::game_allegiance_create"),
    (0x1df770, "pair_timers::game_allegiance_remove"),
    (0x1df820, "pair_timers::game_allegiance_incident"),
    (0x1df950, "pair_timers::game_allegiance_provoke"),
];

/// The campaign: the only engine mode the timers run in.
const CAMPAIGN: u32 = 1;
/// Teams a matrix row holds: the matrices are 16 x 16 bits.
const SIDE: i16 = 16;
/// `[0x45dc5c]`: seconds of a repeat's grace, as an `f32`.
const GRACE_SECONDS: f32 = 0.2;

/// The arguments of one call of the AI's notice `1c9830` (stack words, first to last): the timer's pair,
/// the value and the force flag the fire was made with. `timer` is the index (`esi` is its address).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiNotice {
    pub timer: usize,
    pub a: u32,
    pub b: u32,
    pub value: u32,
    pub force: u32,
}

impl AiNotice {
    fn of(n: Notice, value: u32, force: u32) -> Self {
        Self { timer: n.timer, a: u32::from(n.a), b: u32::from(n.b), value, force }
    }
}

/// The bit `index` of a pair matrix.
fn bit(words: &[u32; sim_game::timers::PAIR_WORDS], index: i32) -> bool {
    words[(index >> 5) as usize] >> (index & 31) & 1 != 0
}

/// The timer a pair is in, either way round.
fn find(state: &State, a: i16, b: i16) -> Option<usize> {
    state.timers.iter().position(|t| (t.a == a && t.b == b) || (t.b == a && t.a == b))
}

/// The flag for this direction is `+9` for (`a`, `b`) and `+8` for (`b`, `a`).
fn flagged(t: &Timer, a: i16, b: i16) -> bool {
    (t.a == a && t.b == b && t.ab != 0) || (t.b == a && t.a == b && t.ba != 0)
}

/// `1df640` (`cx` a team, `dx` another): whether the pair is at war: its bit is set in the first matrix
/// (`+0xa4`) and clear in the second (`+0xc4`). A team of none, the same team twice, a mode other than 1 or a team
/// outside 0 to 15 is not.
pub fn game_team_is_traitor(state: &State, mode: u32, a: i16, b: i16) -> bool {
    if a == -1 || b == -1 || a == b || mode != CAMPAIGN {
        return false;
    }
    if !(0..SIDE).contains(&a) || !(0..SIDE).contains(&b) {
        return false;
    }
    let index = i32::from(a) * i32::from(SIDE) + i32::from(b);
    bit(&state.pairs_a, index) && !bit(&state.pairs_b, index)
}

/// `1df6c0` (`di` a team, `bx` another, stack 0 the byte for (`b`, `a`) at `+8`, stack 1 the byte for (`a`, `b`) at `+9`,
/// stack 2 the repeat target at `+4`, stack 3 the period at `+6`, `ret 0x10`): adds the pair a timer, or
/// finds the one it has, and sets it up: repeats and ticks left 0, value 1, then fired with value 0 (`1df9c0`),
/// so the pair's bits are set. `limits.pair_timers` is how many timers the table holds (retail 8, `cmp bp, 8` at
/// `1df70b`); a pair that does not fit is not added. Only in mode 1. The fire's notice comes back.
#[allow(clippy::too_many_arguments)]
pub fn game_allegiance_create(state: &mut State, mode: u32, limits: &Limits, a: i16, b: i16, ba: u8, ab: u8, target: i16, period: u16) -> Option<AiNotice> {
    let limit = limits.pair_timers;
    if mode != CAMPAIGN {
        return None;
    }
    let i = match find(state, a, b) {
        Some(i) => i,
        None if state.timers.len() < limit => {
            state.timers.push(Timer::default());
            state.timers.len() - 1
        }
        None => return None,
    };
    let t = &mut state.timers[i];
    t.a = a;
    t.b = b;
    t.target = target;
    t.period = period;
    t.ba = ba;
    t.ab = ab;
    t.repeats = 0;
    t.left = 0;
    t.value = 1;
    let notice = state.fire(i, 0, 0).map(|n| AiNotice::of(n, 0, 0));
    state.timers[i].fired = 0;
    notice
}

/// `1df770` (`bx` a team, stack 0 another, `ret 4`): takes the pair's timer out of the table: it fires with value 1
/// forced (`1df9c0`), and the last timer moves into its place. Whether there was one (`al`), and the fire's notice.
/// Only in mode 1.
pub fn game_allegiance_remove(state: &mut State, mode: u32, a: i16, b: i16) -> (bool, Option<AiNotice>) {
    if mode != CAMPAIGN {
        return (false, None);
    }
    let Some(i) = find(state, a, b) else { return (false, None) };
    let notice = state.fire(i, 1, 1).map(|n| AiNotice::of(n, 1, 1));
    let last = state.timers.len() - 1;
    if last > i {
        state.timers[i] = state.timers[last];
    }
    state.timers.truncate(last);
    (true, notice)
}

/// `1df820` (stack 0 a team, stack 1 another, stack 2 a kind word, `ret 0xc`): the pair's timer that is flagged
/// for the way round is raised once the grace has passed since its last raise (the rate times `[0x45dc5c]` ticks,
/// rounded by the x87): the stamp is the game tick `now`, the repeats go up by 1, 3 or down by 1 for the kind 0, 1 or 2
/// (no change for any other), the ticks left restart from the period unless it is none, and when the repeats reach the
/// target (none never reaches it) the timer fires with value 1 (`1df9c0`) and the AI is noticed again with the same pair,
/// 1 and 0. Whether it did (`al`), and the notices in call order. `rate` is `[T+2]` and `now` `[T+8]` of the game time.
/// The first flagged timer out of its grace is the one raised. Only in mode 1.
pub fn game_allegiance_incident(state: &mut State, mode: u32, now: u32, rate: i16, a: i16, b: i16, kind: i16) -> (bool, Vec<AiNotice>) {
    if mode != CAMPAIGN {
        return (false, Vec::new());
    }
    let x = fp::x87();
    let grace = x.fist32(fp::ld(&x, f32::from(rate) * GRACE_SECONDS));
    let mut from = 0;
    let i = loop {
        let Some(at) = state.timers[from..].iter().position(|t| flagged(t, a, b)) else {
            return (false, Vec::new());
        };
        let at = from + at;
        if (now.wrapping_sub(state.timers[at].stamp) as i32) > grace {
            break at;
        }
        from = at + 1;
    };
    let t = &mut state.timers[i];
    t.stamp = now;
    let step: i16 = match kind {
        0 => 1,
        1 => 3,
        2 => -1,
        _ => 0,
    };
    t.repeats = t.repeats.wrapping_add(step as u16);
    if t.period != u16::MAX {
        t.left = t.period;
    }
    if t.target == -1 || (t.repeats as i16) < t.target {
        return (false, Vec::new());
    }
    let mut notices = Vec::new();
    if let Some(n) = state.fire(i, 1, 0) {
        notices.push(AiNotice::of(n, 1, 0));
    }
    let t = state.timers[i];
    notices.push(AiNotice { timer: i, a: t.a as u16 as u32, b: t.b as u16 as u32, value: 1, force: 0 });
    (true, notices)
}

/// Stop at the first flagged row even when it cannot restart. The key is a store index
/// or a guest address. Outside campaign the table need not exist.
fn restart<K, I: Iterator<Item = (K, Timer)>>(mode: u32, a: i16, b: i16, rows: impl FnOnce() -> I) -> Option<(K, u16)> {
    if mode != CAMPAIGN {
        return None;
    }
    let (key, t) = rows().find(|(_, t)| flagged(t, a, b))?;
    ((t.repeats as i16) > 0 && t.period != u16::MAX).then_some((key, t.period))
}

/// `1df950` (`di` a team, `bx` another): the first timer of the pair flagged for the way round, when its repeats are above
/// zero and its period is not none, starts its ticks left over from the period. Only in mode 1.
pub fn game_allegiance_provoke(state: &mut State, mode: u32, a: i16, b: i16) {
    if let Some((i, period)) = restart(mode, a, b, || state.timers.iter().copied().enumerate()) {
        state.timers[i].left = period;
    }
}

/// `1c9c80` can call out before provoking the pair. Read the live rows after those
/// calls and store just the word `1df9b2` writes, leaving every other edit intact.
pub(crate) fn provoke_live(cx: &mut crate::AiCx<'_>, a: i16, b: i16) {
    let mode = cx.engine_mode();
    let mem = &mut *cx;
    let update = restart(mode, a, b, move || {
        let table = mem.mem_u32(0x004f_55ec);
        let n = mem.mem_i16(table).max(0) as usize;
        // Same layout bound as game_seam::timers::read. The matrices begin at +0xa4.
        assert!(n <= MAX_TIMERS, "state_4f55ec: {n} timers run into the pair tables at S+0xa4");
        (0..n).map(move |i| {
            let at = table.wrapping_add(4 + 0x14 * i as u32);
            let mut row = [0; 14];
            mem.mem_read(at, &mut row);
            let word = |off: usize| u16::from_le_bytes([row[off], row[off + 1]]);
            let timer = Timer {
                a: word(0) as i16,
                b: word(2) as i16,
                period: word(6),
                ba: row[8],
                ab: row[9],
                repeats: word(0xc),
                ..Timer::default()
            };
            (at, timer)
        })
    });
    if let Some((at, period)) = update {
        cx.mem_write(at.wrapping_add(0xe), &period.to_le_bytes());
    }
}

#[cfg(test)]
mod tests;
