//! The unit action request `e6900` (docs/rewrites/sim-world/sim-world-design.md, slice
//! K3), over the action descriptors the action update reads too
//! ([`super::actions::DESCRIPTORS`]): the object woken, the request's
//! handler (word `+0` of the descriptor the request's kind names) run on
//! the request, and the answer logged on the object's actor (`1e77c0`,
//! `1e6980`).

use super::actions::DESCRIPTORS;
use super::{BipedHost, NONE, core};
use guest_layout::{Off, points};

/// Body `+13c`: the object's actor, none when it has none.
pub const ACTOR: Off<u32> = Off::new(0x13c);
/// The pointer `[4e8c24]` to the actors' datum array: its `+44` holds the
/// pointer to the first record, `0x21c` bytes each.
pub const ACTORS: u32 = 0x004e_8c24;
/// An actor's `+28` half-word: the index of its request log, all ones when
/// it has none.
pub const ACTOR_LOG: u32 = 0x28;
/// The pointer `[51e9c0]` to the request logs (`0x1b0` bytes each).
pub const LOGS: u32 = 0x0051_e9c0;
/// A log's four entries start at its `+150`, eight bytes each: the game tick,
/// the request's kind (half-word) and its answer (half-word).
pub const LOG_ENTRIES: u32 = 0x150;

/// `e6900 (object: eax, request: edi)`. `request` is its eight words.
///
/// The object is woken (`b7360`), then the handler runs with the object and
/// the request, which it may change. Unless the object is none, when its
/// actor is not none the answer is logged ([`log_request`]) with the
/// request's kind as the handler left it. It answers the handler's answer
/// (`e6900` ends `mov al, bl`, `bl` the handler's `al`).
pub async fn request<H: BipedHost>(host: &mut H, object: u32, request: [u32; 8]) -> u8 {
    let descriptor = host.read32(DESCRIPTORS.wrapping_add(request[0].wrapping_mul(4)));
    let handler = host.read32(descriptor);
    host.wake(object).await;
    let (answer, kind) = host.request_handler(handler, object, request).await;
    if object == NONE {
        return answer;
    }
    let actor = core(host, object, ACTOR);
    if actor != NONE {
        log_request(host, actor, kind, answer);
    }
    answer
}

/// `1e77c0 (actor: eax, kind, answer: stack)`: when the actor has a log
/// (its half-word `+28` is not all ones), `1e6980` records the request there.
pub fn log_request(host: &mut impl BipedHost, actor: u32, kind: u32, answer: u8) {
    // `1e77c0`: `mov ecx, [4e8c24]; mov edx, [ecx+44h]`, the data pointer.
    let records = host.read32(host.read32(ACTORS).wrapping_add(guest_layout::datum::layout::DATA));
    let record = records.wrapping_add((actor & 0xffff).wrapping_mul(0x21c));
    let index = host.read16(record.wrapping_add(ACTOR_LOG));
    if index == 0xffff {
        return;
    }
    let logs = host.read32(LOGS);
    let log = logs.wrapping_add((index as i16 as i32 as u32).wrapping_mul(0x1b0)).wrapping_add(LOG_ENTRIES);
    // The slot: the entry whose tick is least, the first of equals.
    let tick = |slot: u32| host.read32(log.wrapping_add(slot * 8)) as i32;
    let mut slot = 0;
    let mut least = tick(0);
    for s in 1..4 {
        if tick(s) < least {
            slot = s;
            least = tick(s);
        }
    }
    let now = host.read32(host.read32(points::GAME_TIME.base).wrapping_add(8));
    let entry = log.wrapping_add(slot * 8);
    host.write32(entry, now);
    host.write16(entry.wrapping_add(4), kind as u16);
    host.write16(entry.wrapping_add(6), u16::from(answer));
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::super::set_core;
    use super::*;

    /// An actor `3` with the log index `2`, the logs at `0x9000`.
    fn world(f: &mut Fake, o: u32) {
        f.put(ACTORS, 0x8000);
        f.put(0x8000 + 0x44, 0x8100);
        f.put(0x8100 + 3 * 0x21c + ACTOR_LOG, 2);
        f.put(LOGS, 0x9000);
        f.put(points::GAME_TIME.base, 0xa000);
        f.put(0xa000 + 8, 77);
        set_core(f, o, ACTOR, 3);
        f.put(DESCRIPTORS + 4 * 5, 0xb000);
        f.put(0xb000, 0xc000);
    }

    #[test]
    fn a_request_wakes_runs_its_handler_and_logs_the_answer_over_the_oldest_entry() {
        let mut f = Fake::default();
        let o = f.biped();
        world(&mut f, o);
        let log = 0x9000 + 2 * 0x1b0 + LOG_ENTRIES;
        for (s, t) in [(0, 9u32), (1, 4), (2, 4), (3, 8)] {
            f.put(log + s * 8, t);
        }
        let answer = block_on(request(&mut f, o, [5, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(answer, 1, "e6900 leaves the handler's al in al");
        assert_eq!(f.log[0], format!("wake({o:#x})"));
        assert!(f.log[1].starts_with("request_handler(0xc000"), "{:?}", f.log);
        assert_eq!(f.read32(log + 8), 77, "the first least entry");
        assert_eq!(f.read16(log + 8 + 4), 5);
        assert_eq!(f.read32(log + 16), 4, "the other is untouched");
    }

    #[test]
    fn no_actor_or_no_log_logs_nothing() {
        let mut f = Fake::default();
        let o = f.biped();
        world(&mut f, o);
        set_core(&mut f, o, ACTOR, NONE);
        block_on(request(&mut f, o, [5, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(f.read32(0x9000 + 2 * 0x1b0 + LOG_ENTRIES), 0);
        set_core(&mut f, o, ACTOR, 3);
        f.put(0x8100 + 3 * 0x21c + ACTOR_LOG, 0xffff);
        block_on(request(&mut f, o, [5, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(f.read32(0x9000 + 2 * 0x1b0 + LOG_ENTRIES), 0);
    }
}
