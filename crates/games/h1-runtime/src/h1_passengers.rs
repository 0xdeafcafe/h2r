//! Halo 1 riders stay seated until a script or the seat lets them out
//! (docs/games/h1-runtime/ai-control.md, "Passengers").
//!
//! Halo 2's behaviour 91 (`0x1bbf40`) has a passenger whose vehicle has no
//! one in charge (`0x1b8d40` answers none: no pilot actor) count
//! `actor+0x2f4` down and then ask to leave (`0xe68c0`, action 0x1d, at
//! `0x1bc288`). Halo 2's own Pelicans always carry a pilot. Halo 1's fly
//! from a recording with the driver seat empty, so on a converted level
//! every marine `vehicle_load_magic` seats steps out on landing, hundreds
//! of ticks before the script's `vehicle_unload` (b30's insertion). Halo 1
//! has no such rule. On a converted Halo 1 level, for an actor with no exit
//! order (`actor+0x268`, which a scripted `vehicle_unload` sets), the
//! behaviour returns as its own first early-out does (`0x1bbf70` to
//! `0x1bc28f`): AX the word at `0x46fbe4`, nothing else touched. An
//! ordered actor runs the behaviour, which takes it out.

use guest_layout::memory::GuestMemory;
use guest_layout::points::AI_PASSENGER_DISMOUNT;
use hooks::{BuildError, Builder, Feature, Flow, Manifest, SnapshotPolicy};

/// The word every path of `0x1bbf40` returns in AX (`0x1bc28f`).
pub const RESULT_WORD: u32 = 0x0046_fbe4;
/// `ret 8`: the actor and the behaviour record.
const ARGUMENT_BYTES: u32 = 8;
/// The actor array's data pointer: `[0x4f55f0] + 0x44` (`0x1bbf43`).
const ACTORS: u32 = 0x004f_55f0;
const ACTOR_SIZE: u32 = 0x888;
/// The exit order a scripted unload leaves (`vehicle_unload`: `0x11b326`,
/// `0xe6900`, the actor's notice `0x1e77c0`); `0x1bbfc8` and `0x1bc173`
/// count down to the exit only for it.
const ORDERED_OUT: u32 = 0x268;

/// Whether the behaviour may run for `actor` (its handle; the index is
/// the low word): only when the actor holds an exit order.
pub fn ordered_out(m: &dyn GuestMemory, actor: u32) -> Result<bool, guest_layout::memory::MemFault> {
    let base = m.u32(m.u32(ACTORS)?.wrapping_add(0x44))?;
    let record = base.wrapping_add((actor & 0xffff).wrapping_mul(ACTOR_SIZE));
    Ok(m.u8(record.wrapping_add(ORDERED_OUT))? != 0)
}

pub struct Passengers;

/// Whether the loaded level is a converted Halo 1 campaign level.
pub fn converted_level(m: &dyn GuestMemory) -> bool {
    crate::health::loaded_map_name(m)
        .is_ok_and(|name| crate::health::HALO1_LEVELS.contains(&name.as_str()))
}

impl Feature for Passengers {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            "h1-passengers",
            "Halo 1 riders leave a vehicle only when told",
        )
        .doc("docs/games/h1-runtime/ai-control.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.raw().before(
            &AI_PASSENGER_DISMOUNT,
            "keep a Halo 1 rider seated",
            |c| {
                let actor = c.arg_u32("actor");
                let word = {
                    let m = c.ctx.runtime().memory();
                    if !converted_level(&*m) {
                        return Ok(Flow::Continue);
                    }
                    if actor.is_none_or(|a| ordered_out(&*m, a).unwrap_or(true)) {
                        return Ok(Flow::Continue);
                    }
                    m.u16(RESULT_WORD)?
                };
                c.cpu.eax = (c.cpu.eax & !0xffff) | u32::from(word);
                c.ret(ARGUMENT_BYTES).map(Flow::Return)
            },
        );
        b.snapshot(SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn the_answer_word_is_the_behaviours_own() {
        let mut g = FakeGuest::new();
        g.map(RESULT_WORD, 2).put(RESULT_WORD, &0x1234u16.to_le_bytes());
        assert_eq!(g.u16(RESULT_WORD).unwrap(), 0x1234);
        assert!(!converted_level(&g));
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn only_an_ordered_actor_runs_the_behaviour() {
        let array = 0x0090_0000;
        let mut g = FakeGuest::new();
        g.map(ACTORS, 4).put_u32(ACTORS, 0x0080_0000);
        g.map(0x0080_0044, 4).put_u32(0x0080_0044, array);
        g.map(array, ACTOR_SIZE * 3);
        g.put(array + 2 * ACTOR_SIZE + ORDERED_OUT, &[1]);
        assert!(!ordered_out(&g, 0xe361_0001).unwrap());
        assert!(ordered_out(&g, 0xe362_0002).unwrap());
    }
}
