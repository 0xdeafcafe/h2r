//! The biped update's four leaves as typed functions (docs/engine/
//! sim-world-design.md, slice K3): the carrier `baf40`, the animation kind
//! `dd300`, the landing test `e4050` and the seconds-to-ticks conversion
//! `1469f0`. None calls guest code. Each takes the values retail reads and
//! answers what retail's `eax` holds; the host (`sim_bridge::
//! sim_biped_leaves`) reads them from guest memory and is the entry.

use crate::unit_update::fistp;

/// The "no object" handle.
pub const NONE: u32 = u32::MAX;

/// The first object up the parent chain from `object` (itself included)
/// whose body flags word (`+4`) has bit 26 clear, or [`NONE`] when the chain
/// ends first. `read` answers an object's body flags word and its parent.
pub fn carrier(object: u32, mut read: impl FnMut(u32) -> (u32, u32)) -> u32 {
    match try_carrier(object, |id| Ok::<_, std::convert::Infallible>(read(id))) {
        Ok(answer) => answer,
        Err(never) => match never {},
    }
}

/// Resolve the carrier with an object reader that can fault.
pub fn try_carrier<E>(
    mut object: u32,
    mut read: impl FnMut(u32) -> Result<(u32, u32), E>,
) -> Result<u32, E> {
    while object != NONE {
        let (flags, parent) = read(object)?;
        if (flags >> 26) & 1 == 0 {
            break;
        }
        object = parent;
    }
    Ok(object)
}

/// The names `dd300` compares an animation name with, read from the
/// instructions that hold them: seven `imm32`, a signed `imm8` step and one
/// more `imm32`, in retail's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindIds {
    pub a: i32,
    pub b: i32,
    pub c: i32,
    pub d: i32,
    pub e: i32,
    pub f: i32,
    pub g: i32,
    pub step: i8,
    pub i: i32,
}

/// The addresses of the instruction operands [`KindIds`] holds, in field
/// order: `a` to `g`, `step` (a byte) and `i`.
pub const KIND_ADDRESSES: [u32; 9] =
    [0x000d_d302, 0x000d_d30e, 0x000d_d318, 0x000d_d320, 0x000d_d329, 0x000d_d331, 0x000d_d33d, 0x000d_d345, 0x000d_d34a];

/// The animation kind of `name`: 0, 1, or 2 when no compare matches. Signed
/// compares; the names above `a` are reduced by `g`, then by `step`, then by
/// `i`, and the kind is 1 where one of those reaches zero.
pub fn animation_kind(name: i32, k: &KindIds) -> u8 {
    const OTHER: u8 = 2;
    if name > k.a {
        let mut n = name.wrapping_sub(k.g);
        if n == 0 {
            return 1;
        }
        n = n.wrapping_sub(i32::from(k.step));
        if n == 0 {
            return 1;
        }
        n = n.wrapping_sub(k.i);
        return if n == 0 { 1 } else { OTHER };
    }
    if name == k.a {
        return 0;
    }
    if name > k.b {
        return if name < k.e {
            OTHER
        } else if name <= k.f {
            1
        } else {
            OTHER
        };
    }
    if name == k.b || name == k.c {
        return 0;
    }
    if name == k.d { 1 } else { OTHER }
}

/// What the landing test reads of a biped's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Airborne {
    /// Body `+c1`.
    pub physics_flags: u8,
    /// Body `+348`.
    pub flags_348: u8,
    /// Body `+399`, signed.
    pub counter: i8,
    /// Body `+3dc`.
    pub state: u8,
    /// Body `+14`.
    pub parent: u32,
}

/// `e4050`: the biped is airborne for the landing: body `+c1` bit 0 clear,
/// `+348` bit 0 set, the counter has reached `ticks` (signed), the state is
/// 1 or 3 and there is no parent. `ticks` is evaluated only once the first
/// two tests pass, as retail reads the game time then.
pub fn airborne(b: &Airborne, ticks: impl FnOnce() -> i32) -> bool {
    if b.physics_flags & 1 != 0 || b.flags_348 & 1 == 0 {
        return false;
    }
    i32::from(b.counter) >= ticks() && matches!(b.state, 1 | 3) && b.parent == NONE
}

/// `1469f0`: `seconds` times the tick rate, rounded as the guest rounds.
pub fn seconds_to_ticks(rate: i16, seconds: f32) -> i32 {
    fistp(f32::from(rate) * seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: KindIds = KindIds { a: 100, b: 50, c: 40, d: 30, e: 60, f: 70, g: 200, step: 4, i: 8 };

    #[test]
    fn the_carrier_is_the_first_object_up_the_chain_without_bit_26() {
        // 1 rides 2 rides 3; 1 and 2 are carried (bit 26), 3 is not.
        let chain = |o: u32| match o {
            1 => (1 << 26, 2),
            2 => (1 << 26, 3),
            3 => (0, NONE),
            4 => (1 << 26, NONE),
            _ => panic!("object {o}"),
        };
        assert_eq!(carrier(1, chain), 3);
        assert_eq!(carrier(3, chain), 3);
        assert_eq!(carrier(4, chain), NONE, "the chain ends first");
        assert_eq!(carrier(NONE, |_| panic!("no object reads nothing")), NONE);
    }

    #[test]
    fn the_animation_kind_follows_the_signed_ladder() {
        let kind = |n| animation_kind(n, &K);
        assert_eq!([kind(100), kind(50), kind(40)], [0, 0, 0]);
        assert_eq!([kind(30), kind(29), kind(31)], [1, 2, 2]);
        // Between b and a: 2 below e, 1 up to f, 2 above.
        assert_eq!([kind(55), kind(60), kind(70), kind(71), kind(99)], [2, 1, 1, 2, 2]);
        // Above a: reduced by g, then step, then i.
        assert_eq!([kind(200), kind(204), kind(212), kind(201)], [1, 1, 1, 2]);
        assert_eq!(kind(-5), 2);
    }

    #[test]
    fn the_landing_test_needs_every_part_and_reads_the_time_last() {
        let ok = Airborne { physics_flags: 0, flags_348: 1, counter: 5, state: 3, parent: NONE };
        assert!(airborne(&ok, || 5));
        assert!(!airborne(&ok, || 6));
        assert!(!airborne(&Airborne { state: 2, ..ok }, || 0));
        assert!(!airborne(&Airborne { parent: 7, ..ok }, || 0));
        assert!(airborne(&Airborne { counter: -1, ..ok }, || -1));
        for early in [Airborne { physics_flags: 1, ..ok }, Airborne { flags_348: 0, ..ok }] {
            assert!(!airborne(&early, || panic!("the time is not read")));
        }
    }

    #[test]
    fn seconds_round_to_the_nearest_tick_and_ties_to_even() {
        assert_eq!(seconds_to_ticks(30, 0.5), 15);
        assert_eq!(seconds_to_ticks(30, 0.25), 8, "7.5 ties to even");
        assert_eq!(seconds_to_ticks(30, 0.05), 2, "1.5 ties to even");
        assert_eq!(seconds_to_ticks(30, f32::NAN), i32::MIN);
    }
}
