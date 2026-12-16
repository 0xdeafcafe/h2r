//! Bank one award per verified objective. Intel pickups can repeat after death.
use super::Sequence;

#[derive(Default, Clone, Copy)]
pub(super) struct Expedition {
    pub total: i32,
    pub streak: i32,
    pub last: i32,
    paid: u32,
}

impl Expedition {
    // Keep the paid encounter serial across a return. An unplayed
    // challenge must never report the previous site's award as its own.
    pub fn revisit(mut self) -> Self {
        self.last = 0;
        self
    }

    pub fn finish(&mut self, index: u32, kind: Sequence, defenders: u8, marine: bool) -> i32 {
        if index <= self.paid {
            return 0;
        }
        let base = match kind {
            Sequence::Single => 200,
            Sequence::Either => 250,
            Sequence::Relay => 300,
        };
        // Reward consecutive rescues. A skipped site breaks the chain.
        self.streak = if !marine {
            0
        } else if index == self.paid + 1 {
            self.streak.saturating_add(1)
        } else {
            1
        };
        self.paid = index;
        self.last = (base + 25 * i32::from(defenders))
            .saturating_add(self.streak.saturating_mul(50))
            .min(i32::MAX - self.total);
        self.total += self.last;
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completion_is_idempotent_and_rescues_chain() {
        let mut s = Expedition::default();
        assert_eq!(s.finish(1, Sequence::Single, 2, true), 300);
        assert_eq!(s.finish(1, Sequence::Relay, 3, true), 0);
        assert_eq!(s.finish(2, Sequence::Relay, 3, true), 475);
        assert_eq!(s.finish(3, Sequence::Either, 1, false), 275);
        assert_eq!(s.finish(4, Sequence::Single, 2, true), 300);
        assert_eq!(s.total, 1350);
    }
    #[test]
    fn a_gap_breaks_the_chain() {
        let mut s = Expedition::default();
        s.finish(1, Sequence::Single, 1, true);
        s.finish(3, Sequence::Single, 1, true);
        assert_eq!(s.streak, 1);
    }

    #[test]
    fn a_revisit_earns_merit_once_per_new_success() {
        let mut s = Expedition::default();
        assert_eq!(s.finish(4, Sequence::Single, 2, true), 300);
        s = s.revisit();
        assert_eq!((s.last, s.total), (0, 300));
        assert_eq!(s.finish(4, Sequence::Single, 2, true), 0);
        assert_eq!(s.finish(5, Sequence::Single, 2, true), 350);
        assert_eq!(s.finish(5, Sequence::Relay, 9, true), 0);
        // Skip encounter six. This breaks the rescue streak.
        s = s.revisit().revisit();
        assert_eq!(s.finish(7, Sequence::Single, 2, true), 300);
        assert_eq!((s.streak, s.total), (1, 950));
        s.total = i32::MAX - 15;
        assert_eq!(s.finish(8, Sequence::Single, 2, true), 15);
        assert_eq!(s.finish(9, Sequence::Single, 2, true), 0);
        assert_eq!(s.total, i32::MAX);
    }
}
