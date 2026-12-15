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
            self.streak + 1
        } else {
            1
        };
        self.paid = index;
        self.last = base + 25 * i32::from(defenders) + 50 * self.streak;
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
}
