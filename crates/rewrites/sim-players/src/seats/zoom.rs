//! The zoom leaves of the local action builder `0x186ab0`, over typed
//! inputs the caller reads from the object and tag stores: whether the
//! player's unit may zoom (`0xc85c0`, with the unit state bit test
//! `0xe6fe0`), the next zoom level (`0xc8960`, tail-calling `0x101010`) and
//! the test for a weapon with a busy trigger (`0x100880`).

/// The unit state bits (`[unit + [unit+0x346] + 4]`, bit `n` at word
/// `n >> 5`) that forbid a zoom, in the order `0xc85c0` tests them:
/// the two the function reads in place (`0x1a`, `0x1b`) and the seven it
/// asks `0xe6fe0` about.
pub const BLOCKING_STATE_BITS: [u32; 9] = [0x1a, 0x1b, 0x16, 0x08, 0x12, 0x00, 0x01, 0x0a, 0x0b];

/// A trigger state above 0 and up to this one is a busy one (`0x100880`).
pub const TRIGGER_BUSY_MAX: i16 = 6;

/// `0x100880` for every trigger (`ebx == -1`): some trigger's state word
/// (`+0x224` of the weapon object's 16-byte trigger record) is positive and
/// at most [`TRIGGER_BUSY_MAX`].
pub fn trigger_busy(states: impl IntoIterator<Item = i16>) -> bool {
    states
        .into_iter()
        .any(|state| state > 0 && state <= TRIGGER_BUSY_MAX)
}

/// `0xc85c0`: whether the unit may zoom. Queries stay lazy and in the
/// original's order, so a read that faults does so where the original's did.
///
/// - `has_parent`: `[unit+0x14] != -1`.
/// - `state_bit(n)`: bit `n` of the unit's state set.
/// - `hand_busy(i)`: hand `i` (0 or 1) holds a weapon with a busy trigger.
pub fn zoom_allowed<E>(
    has_parent: bool,
    mut state_bit: impl FnMut(u32) -> Result<bool, E>,
    mut hand_busy: impl FnMut(usize) -> Result<bool, E>,
) -> Result<bool, E> {
    if has_parent {
        return Ok(false);
    }
    for bit in BLOCKING_STATE_BITS {
        if state_bit(bit)? {
            return Ok(false);
        }
    }
    for hand in 0..2 {
        if hand_busy(hand)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The held weapon's fields `0xc8960` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldZoom {
    /// The number of zoom levels, `i16` at definition `+0x1fe`.
    pub levels: i16,
    /// Definition `+0x12e` bit 0: with no zoom levels the weapon still
    /// owns the view, so the zoom is none.
    pub holds_view: bool,
    /// [`trigger_busy`] on the weapon.
    pub busy: bool,
}

/// `0x101010(weapon, level)`: the level after `level` on a weapon with
/// `levels`. A busy trigger keeps the level; below the last level it steps
/// (from `-1` to 0); on the last it is `-1` (no zoom); anything else is 0.
pub fn step_level(held: HeldZoom, level: i16) -> i16 {
    if held.busy {
        return level;
    }
    let last = i32::from(held.levels) - 1;
    let at = i32::from(level);
    if at >= 0 && at < last {
        return level + 1;
    }
    if at == last { -1 } else { 0 }
}

/// `0xc8960(unit; previous level)`: the level a zoom press selects.
///
/// - `held`: the unit's current-hand weapon (hand at `+0x212`, handle at
///   `+0x218 + hand * 4`), `None` when it holds none.
/// - `scope_levels`: `[[[0x4e034c]+0x134]+0xb8]`, the stages a unit with no
///   zooming weapon steps through, read only when it is needed.
pub fn zoom_next<E>(
    held: Option<HeldZoom>,
    previous: i16,
    scope_levels: impl FnOnce() -> Result<i32, E>,
) -> Result<i16, E> {
    if let Some(held) = held {
        if held.levels > 0 {
            return Ok(step_level(held, previous));
        }
        if held.holds_view {
            return Ok(-1);
        }
    }
    let scope_levels = scope_levels()?;
    if scope_levels > 0 && i32::from(previous) + 1 < scope_levels {
        return Ok(previous.wrapping_add(1));
    }
    Ok(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(levels: i16, busy: bool) -> HeldZoom {
        HeldZoom { levels, holds_view: false, busy }
    }

    #[test]
    fn trigger_states_one_to_six_are_busy() {
        assert!(!trigger_busy([]));
        assert!(!trigger_busy([0, -1, 7, 100]));
        assert!(trigger_busy([0, 1]));
        assert!(trigger_busy([6]));
    }

    #[test]
    fn a_parent_or_a_state_bit_or_a_busy_hand_stops_the_zoom() {
        let allowed = |parent, bit: u32, hand: usize| {
            zoom_allowed::<()>(parent, |b| Ok(b == bit), |h| Ok(h == hand)).unwrap()
        };
        assert!(!allowed(true, 99, 9));
        assert!(allowed(false, 99, 9));
        for bit in BLOCKING_STATE_BITS {
            assert!(!allowed(false, bit, 9), "{bit:#x}");
        }
        assert!(!allowed(false, 99, 0));
        assert!(!allowed(false, 99, 1));
    }

    #[test]
    fn the_queries_stop_at_the_first_refusal() {
        let mut asked = Vec::new();
        let r = zoom_allowed::<()>(
            false,
            |b| {
                asked.push(b);
                Ok(b == 0x16)
            },
            |_| panic!("hand asked"),
        )
        .unwrap();
        assert!(!r);
        assert_eq!(asked, [0x1a, 0x1b, 0x16]);
    }

    #[test]
    fn levels_step_up_then_drop_to_none() {
        let w = held(3, false);
        assert_eq!(step_level(w, -1), 0);
        assert_eq!(step_level(w, 0), 1);
        assert_eq!(step_level(w, 1), 2);
        assert_eq!(step_level(w, 2), -1);
        assert_eq!(step_level(w, 5), 0);
        assert_eq!(step_level(w, -4), 0);
        assert_eq!(step_level(held(3, true), 1), 1);
    }

    #[test]
    fn a_weapon_with_no_levels_holds_or_falls_back_to_the_stages() {
        let none = HeldZoom { levels: 0, holds_view: true, busy: false };
        let next = |held, previous, stages| zoom_next::<()>(held, previous, || Ok(stages)).unwrap();
        assert_eq!(next(Some(none), 0, 5), -1);
        let bare = HeldZoom { holds_view: false, ..none };
        assert_eq!(next(Some(bare), 0, 5), 1);
        assert_eq!(next(None, 3, 5), 4);
        assert_eq!(next(None, 4, 5), -1);
        assert_eq!(next(None, -1, 5), 0);
        assert_eq!(next(None, 0, 0), -1);
        assert_eq!(next(Some(held(3, false)), 0, 0), 1);
        // The stages are not read when the weapon answers.
        let r = zoom_next::<()>(Some(held(3, false)), 0, || panic!("read")).unwrap();
        assert_eq!(r, 1);
    }
}
