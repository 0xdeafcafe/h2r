//! An entity's send priority and period for one view (`0xabac0`): a type
//! with a fixed priority takes it; else relevance (`0xaa4d0`) picks the
//! period between the type's two, and the time since the view last sent the
//! entity picks one of three priority bands, each linear in relevance.

use crate::relevance::{Target, ViewerPlayer, relevance};
use crate::tuning::{NetTuning, TYPE_UNIT, TYPE_VEHICLE};

/// What the scheduler reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Priority {
    pub value: f32,
    /// -1 when the type's priority is fixed.
    pub relevance: f32,
    /// ms; -1 when the type's priority is fixed or the unit's own.
    pub period: i32,
}

/// One entity in one view, as `0xabac0` reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sending<'a> {
    /// The entity's type (`entity + 4`).
    pub kind: u16,
    pub target: Target,
    /// The view row's flags (`row + 0`); bit 0 marks a unit.
    pub flags: u32,
    /// When the view last sent the entity (`row + 4`), ms.
    pub last_sent: i32,
    /// The viewing machine's players (`row + 8`).
    pub viewer: &'a [ViewerPlayer],
    /// For a vehicle: its object has a driver (`object + 0x248` is not -1).
    pub driven: bool,
}

/// `0xabac0` at `now` (ms: the host's clock, `0x3314b0`, or the frozen
/// clock `[0x51054c]` while `[0x510548]` is set).
// The negated comparison is retail's NaN handling, kept on purpose.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn priority(t: &NetTuning, s: &Sending<'_>, now: i32) -> Priority {
    let row = &t.entities[usize::from(s.kind)];
    if row.fixed_priority > 0.0 {
        return Priority { value: row.fixed_priority, relevance: -1.0, period: -1 };
    }
    let r = relevance(t, std::slice::from_ref(&s.target), row.range, s.viewer);
    let rel = r.value;
    if s.kind == TYPE_UNIT {
        if r.own {
            return Priority { value: row.own_unit, relevance: rel, period: -1 };
        }
        if s.flags & 1 != 0 {
            return Priority { value: row.marked_unit, relevance: rel, period: -1 };
        }
    }
    let period = if rel >= row.relevance_high {
        row.period_high
    } else if !(row.relevance_low < rel) {
        row.period_low
    } else {
        let share = (rel - row.relevance_low) / (row.relevance_high - row.relevance_low);
        let span = row.period_low.wrapping_sub(row.period_high) as f32;
        (row.period_low as f32 - share * span) as i32
    };
    let elapsed = now.wrapping_sub(s.last_sent);
    let lerp = |band: [f32; 2]| (band[1] - band[0]) * rel + band[0];
    let mut value = if elapsed < period {
        lerp(row.early)
    } else if elapsed < row.overdue_after {
        lerp(row.due)
    } else {
        row.overdue
    };
    if s.kind == TYPE_VEHICLE && s.driven {
        value += row.driven_bonus;
    }
    Priority { value, relevance: rel, period }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relevance::Place;

    const T: NetTuning = NetTuning::RETAIL;

    fn sending(kind: u16, at: f32, last_sent: i32, viewer: &[ViewerPlayer]) -> Sending<'_> {
        Sending {
            kind,
            target: Target { handle: 3, place: Some(Place { position: [at, 0.0, 0.0], aimable: false }) },
            flags: 0,
            last_sent,
            viewer,
            driven: false,
        }
    }

    const VIEW: [ViewerPlayer; 1] =
        [ViewerPlayer { unit: 9, position: [0.0; 3], forward: [0.0, 0.0, 1.0], zoom: 0xff }];

    #[test]
    fn a_near_unit_is_due_every_packet_and_a_far_one_every_800_ms() {
        let near = priority(&T, &sending(TYPE_UNIT, 0.0, 0, &VIEW), 10);
        assert_eq!((near.relevance, near.period), (1.0, 0));
        let far = priority(&T, &sending(TYPE_UNIT, 90.0, 0, &VIEW), 10);
        assert_eq!(far.period, 800);
    }

    #[test]
    fn the_band_follows_time_since_the_last_send() {
        let row = T.entities[usize::from(TYPE_UNIT)];
        let early = priority(&T, &sending(TYPE_UNIT, 90.0, 0, &VIEW), 100);
        let due = priority(&T, &sending(TYPE_UNIT, 90.0, 0, &VIEW), 900);
        let late = priority(&T, &sending(TYPE_UNIT, 90.0, 0, &VIEW), 1500);
        assert!(early.value < due.value && due.value < late.value);
        assert_eq!(late.value, row.overdue);
    }

    #[test]
    fn the_viewers_unit_and_a_driven_vehicle() {
        let mut own = sending(TYPE_UNIT, 0.0, 0, &VIEW);
        own.target.handle = 9;
        assert_eq!(priority(&T, &own, 0), Priority { value: 0.9, relevance: 1.0, period: -1 });
        let mut car = sending(TYPE_VEHICLE, 50.0, 0, &VIEW);
        let still = priority(&T, &car, 2000).value;
        car.driven = true;
        assert_eq!(priority(&T, &car, 2000).value, still + 0.1);
    }
}
