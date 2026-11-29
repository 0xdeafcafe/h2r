//! A view: the host's stream to one machine, a row per entity slot of what
//! that machine has (`0x85650`, rows from `0x97f60`). A packet takes
//! entities in priority order until it is full (`0x78ac0` sets the
//! budget, [`crate::rate`] the rate).

use crate::limits::NetLimits;
use crate::priority::Priority;

/// One entity slot in one view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewRow {
    /// The machine holds a creation for the slot.
    pub created: bool,
    /// Row flags; bit 0 marks a unit for its own priority (`0xabac0`).
    pub flags: u32,
    /// When the slot was last sent, ms.
    pub last_sent: i32,
}

/// One machine's view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub rows: Vec<ViewRow>,
}

/// An entity that wants a place in the next packet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub slot: usize,
    pub priority: Priority,
    /// The bits its update takes.
    pub bits: u32,
}

impl View {
    pub fn new(limits: &NetLimits) -> Self {
        Self { rows: vec![ViewRow::default(); limits.entities] }
    }

    /// The slots that go in a packet of `budget` bits: highest priority
    /// first; one that does not fit is passed over for a smaller one after
    /// it. Ties keep slot order. Which of the two retail does on a tie and
    /// on a misfit is not yet read; the paired packet differential decides.
    pub fn fill(&self, candidates: &[Candidate], budget: u32) -> Vec<usize> {
        let mut order: Vec<&Candidate> = candidates.iter().collect();
        order.sort_by(|a, b| b.priority.value.total_cmp(&a.priority.value).then(a.slot.cmp(&b.slot)));
        let mut left = budget;
        let mut out = Vec::new();
        for c in order {
            if c.bits <= left {
                left -= c.bits;
                out.push(c.slot);
            }
        }
        out
    }

    /// The slots a packet carried were sent at `now`.
    pub fn sent(&mut self, slots: &[usize], now: i32) {
        for &s in slots {
            let row = &mut self.rows[s];
            row.created = true;
            row.last_sent = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(slot: usize, value: f32, bits: u32) -> Candidate {
        Candidate { slot, priority: Priority { value, relevance: 1.0, period: 0 }, bits }
    }

    #[test]
    fn a_view_has_a_row_per_entity_slot() {
        assert_eq!(View::new(&NetLimits::RETAIL).rows.len(), 1024);
        assert_eq!(View::new(&NetLimits { entities: 8192, ..NetLimits::RETAIL }).rows.len(), 8192);
    }

    #[test]
    fn the_packet_fills_in_priority_order() {
        let view = View::new(&NetLimits::RETAIL);
        let got = view.fill(&[c(1, 0.2, 100), c(2, 0.9, 300), c(3, 0.5, 300), c(4, 0.5, 50)], 400);
        assert_eq!(got, vec![2, 4]);
    }

    #[test]
    fn sending_marks_the_row() {
        let mut view = View::new(&NetLimits::RETAIL);
        view.sent(&[5], 1200);
        assert_eq!(view.rows[5], ViewRow { created: true, flags: 0, last_sent: 1200 });
    }
}
