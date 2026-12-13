//! Common gameplay handoff for the retail, non-playtest mission exit.
//! The caller has already evaluated its own source win predicate.
use super::{fade, opening_threads::delay};

pub(super) fn call(
    n: &mut fade::Syntax,
    tail: usize,
    op: u16,
    name: &str,
    args: &[(u16, u32)],
) -> usize {
    let (call, mut head) = n.typed_call(op, name, 4);
    n.link(tail, call);
    for &(ty, value) in args {
        let next = n.push(ty, ty, 9, u32::MAX, value);
        n.link(head, next);
        head = next;
    }
    call
}

pub(super) fn fade_out(n: &mut fade::Syntax, tail: usize, ticks: i16) -> usize {
    call(
        n,
        tail,
        553,
        "fade_out",
        &[(6, 0), (6, 0), (6, 0), (7, ticks as u32)],
    )
}

pub(super) fn black(
    n: &mut fade::Syntax,
    mut tail: usize,
    ticks: i16,
    hold: i16,
    settle: i16,
) -> usize {
    tail = fade_out(n, tail, ticks);
    tail = delay(n, tail, hold);
    tail = call(n, tail, 554, "cinematic_start", &[]);
    tail = call(n, tail, 449, "camera_control", &[(5, 1)]);
    tail = call(n, tail, 474, "player_enable_input", &[(5, 0)]);
    tail = call(n, tail, 475, "player_disable_movement", &[(5, 0)]);
    tail = delay(n, tail, settle);
    tail = call(n, tail, 298, "ai_erase_all", &[]);
    tail
}

pub(super) fn finish(n: &mut fade::Syntax, mut tail: usize) {
    tail = fade_out(n, tail, 0);
    tail = call(n, tail, 555, "cinematic_stop", &[]);
    tail = call(n, tail, 449, "camera_control", &[(5, 0)]);
    call(n, tail, 566, "game_won", &[]);
}
