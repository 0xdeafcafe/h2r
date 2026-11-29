//! `c6740 (unit) -> al`: the unit's timers.

use guest_layout::Datum;

use super::{UnitHost, leaves, rec, rec_mut};
use crate::unit_part::UnitPart;

/// Counts down the timed ticks (zeroing the timed value when they reach 0)
/// and the deferred injury notice's ticks (calling the notice when they
/// reach 0, then clearing it), then the delayed effect's byte (calling the
/// effect when it reaches 0). A counter at or under 0 is not running. The
/// answer is whether a timed counter, the injury's or the delayed effect's
/// byte was running.
pub async fn timers<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let mut running = false;
    {
        let r = rec_mut(h.table_mut(), "timers", unit.raw());
        let n = r.unit_field(UnitPart::TIMED_TICKS);
        if n > 0 {
            let n = n - 1;
            r.set_unit_field(UnitPart::TIMED_TICKS, n);
            if n == 0 {
                r.set_unit_field(UnitPart::TIMED_VALUE, 0);
            }
            running = true;
        }
    }
    let notice = {
        let r = rec_mut(h.table_mut(), "timers", unit.raw());
        let n = r.unit_field(UnitPart::INJURY_TICKS);
        if n > 0 {
            let n = n - 1;
            r.set_unit_field(UnitPart::INJURY_TICKS, n);
            running = true;
            (n == 0).then(|| {
                (
                    r.unit_field(UnitPart::INJURY_WORD),
                    r.unit_field(UnitPart::INJURY_AMOUNT),
                    r.unit_field(UnitPart::INJURY_SOURCE),
                )
            })
        } else {
            None
        }
    };
    if let Some((word, amount, source)) = notice {
        h.injury(unit, word, amount, source).await;
        let r = rec_mut(h.table_mut(), "timers", unit.raw());
        r.set_unit_field(UnitPart::INJURY_WORD, 0);
        r.set_unit_field(UnitPart::INJURY_SOURCE, Datum::NONE);
        r.set_unit_field(UnitPart::INJURY_AMOUNT, 0);
    }
    let delay = rec(h.table(), "timers", unit.raw()).unit_field(UnitPart::DELAY_TICKS);
    if delay == 0 {
        return running;
    }
    let delay = delay - 1;
    rec_mut(h.table_mut(), "timers", unit.raw()).set_unit_field(UnitPart::DELAY_TICKS, delay);
    if delay == 0 {
        leaves::delay_ended(h, unit).await;
    }
    true
}
