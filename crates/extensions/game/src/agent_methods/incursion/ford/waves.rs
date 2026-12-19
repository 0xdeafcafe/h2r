//! The ford gets two flights, each with a bounded manifest. The second
//! waits for a kill from the first flight and at most one survivor.
use super::*;

pub(super) const WAVES: u8 = 2;

/// A Phantom's troop bay: two Elite-led halves of three.
pub(in super::super) const FULL_LOAD: u8 = 6;

#[derive(Clone, Copy, Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in super::super) enum Troop {
    Elite,
    Grunt,
}

#[derive(Serialize)]
pub(in super::super) struct Wave {
    pub number: u8,
    requested: u64,
    pub launch_at: u64,
    pub tier: Tier,
    pub sent: u8,
    pub launched: bool,
    pub landed: bool,
    pub grounded: bool,
    pub next_at: u64,
    pub last_post: Option<Point>,
    /// Troops aboard: two for a ford flight, a full Phantom load for an
    /// Incursion drop ([`Self::loaded`]).
    pub manifest: u8,
}

fn delay(tier: Tier) -> u64 {
    match tier {
        Tier::Hard => 30,
        Tier::Normal => 90,
        Tier::Easy => 210,
    }
}

impl Wave {
    pub fn new(number: u8, tick: u64, tier: Tier) -> Self {
        Self {
            number,
            requested: tick,
            launch_at: tick + delay(tier),
            tier,
            sent: 0,
            launched: false,
            landed: false,
            grounded: false,
            next_at: tick,
            last_post: None,
            manifest: 2,
        }
    }

    /// The same wave with `manifest` troops aboard (at most [`FULL_LOAD`]).
    pub fn loaded(mut self, manifest: u8) -> Self {
        self.manifest = manifest.min(FULL_LOAD);
        self
    }

    pub fn adapt(&mut self, tier: Tier) {
        // Keep a reprieve even if the player's shield recharges as the
        // ship approaches. New injuries still soften the remaining seats.
        if self.tier != Tier::Easy {
            self.tier = tier;
            if !self.launched {
                self.launch_at = self.requested + delay(tier);
            }
        }
    }

    pub fn next(&self, grunts: bool) -> Option<Troop> {
        use Troop::*;
        if self.manifest > 2 {
            // A full Phantom keeps the pair's character at its head (two
            // Elites when the player is strong, a Grunt then an Elite in a
            // mixed fight, Grunts in relief) and fills the bay behind it.
            // Relief carries four. An old package with no Grunts sends
            // its Elites alone.
            const HARD: [Troop; 6] = [Elite, Elite, Grunt, Grunt, Elite, Grunt];
            const NORMAL: [Troop; 6] = [Grunt, Elite, Grunt, Grunt, Elite, Grunt];
            const EASY: [Troop; 6] = [Grunt; 6];
            let (crew, seats) = match self.tier {
                Tier::Hard => (HARD, self.manifest),
                Tier::Normal => (NORMAL, self.manifest),
                Tier::Easy => (EASY, self.manifest.min(4)),
            };
            let troop = *crew.get(usize::from(self.sent)).filter(|_| self.sent < seats)?;
            return Some(if grunts { troop } else { Elite });
        }
        // Older packages only carry the original Elite squad. Keep one
        // delayed opponent there instead of silently losing the wave.
        match (self.tier, self.sent, grunts) {
            (Tier::Hard, 0 | 1, _) => Some(Elite),
            (_, 0, false) => Some(Elite),
            (_, 0, true) => Some(Grunt),
            (Tier::Easy, 1, true) => Some(Grunt),
            (Tier::Normal, 1, true) => Some(Elite),
            _ => None,
        }
    }

    pub fn deployed(&mut self, tick: u64, at: Point) {
        self.sent += 1;
        self.last_post = Some(at);
        self.next_at = tick
            + match self.tier {
                Tier::Easy => 40,
                Tier::Normal => 24,
                Tier::Hard => 15,
            };
        // A full bay empties in a quick stream, as retail Phantoms drop.
        if self.manifest > 2 {
            self.next_at = tick + 10;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lower_pressure_changes_composition_and_interval_without_losing_a_drop() {
        for (tier, first, second, interval) in [
            (Tier::Easy, Troop::Grunt, Troop::Grunt, 40),
            (Tier::Normal, Troop::Grunt, Troop::Elite, 24),
            (Tier::Hard, Troop::Elite, Troop::Elite, 15),
        ] {
            let mut w = Wave::new(1, 100, tier);
            assert_eq!(w.next(true), Some(first));
            w.deployed(400, [0.; 3]);
            assert_eq!(w.next_at, 400 + interval);
            assert_eq!(w.next(true), Some(second));
            w.deployed(460, [1.; 3]);
            assert_eq!(w.next(true), None);
        }
        let mut w = Wave::new(1, 100, Tier::Hard);
        w.adapt(Tier::Easy);
        w.adapt(Tier::Hard);
        assert_eq!(w.launch_at, 310);
        assert_eq!(w.next(true), Some(Troop::Grunt));
        assert_eq!(w.next(false), Some(Troop::Elite));
    }

    #[test]
    fn a_full_phantom_bay_keeps_the_pairs_character_in_a_quick_stream() {
        use Troop::{Elite as E, Grunt as G};
        for (tier, want) in [
            (Tier::Hard, vec![E, E, G, G, E, G]),
            (Tier::Normal, vec![G, E, G, G, E, G]),
            (Tier::Easy, vec![G, G, G, G]),
        ] {
            let mut w = Wave::new(1, 0, tier).loaded(FULL_LOAD);
            let mut got = Vec::new();
            while let Some(t) = w.next(true) {
                got.push(t);
                w.deployed(100, [0.; 3]);
                assert_eq!(w.next_at, 110);
            }
            assert_eq!(got, want, "{tier:?}");
        }
        let old = Wave::new(1, 0, Tier::Normal).loaded(FULL_LOAD);
        assert_eq!(old.next(false), Some(Troop::Elite), "no Grunts: Elites alone");
        assert_eq!(Wave::new(1, 0, Tier::Hard).loaded(9).manifest, FULL_LOAD);
    }

    #[test]
    fn blocked_bank_post_cannot_win() {
        let p = [[0.; 3], [0., 6., 0.], [0., 7., 0.]];
        assert_eq!(
            super::super::post::landing(&p, p[0], None, |x| x != p[2]),
            Some(p[1])
        );
        assert_eq!(super::super::post::landing(&p, p[0], None, |_| false), None);
    }
}
