//! A group receives one native order per leg. Only observed positions
//! can finish a crossing. Combat can interrupt travel for any length of time.
use super::{Intent, MAX_DEFENDERS, Point, distance2};
use serde::Serialize;

const DWELL_TICKS: u64 = 2 * 30;

/// Keep the last direction briefly through a gap in contact. The two
/// packed endpoints are the only orders available on this connected flight.
pub(super) const SEARCH_TICKS: u64 = 3 * 30;

/// A nearby player below the dispatch deck is in the disconnected stores
/// area. Do not send a column to the floor overhead to follow them.
pub(super) fn contact(intent: Intent, p: Point) -> bool {
    let [x, y, z] = intent.deck;
    let below = p[0] >= x - 4. && (p[1] - y).abs() <= 6. && p[2] < z - 2.;
    !below
        && [intent.start, intent.deck]
            .iter()
            .any(|&anchor| distance2(anchor, p) < 32. * 32.)
}

/// Measure the same surviving actors against the fixed dispatch point.
/// A player running towards them or a fallen straggler earns no travel.
#[derive(Default, Serialize)]
pub(super) struct Chase {
    pub target: Option<Area>,
    pub radioed: bool,
    pub nearest: Option<f32>,
    #[serde(skip)]
    pub range: [Option<f32>; MAX_DEFENDERS + 1],
    closed: Option<f32>,
    dispatch: Option<Point>,
    #[serde(skip)]
    last_turn: Option<f32>,
    #[serde(skip)]
    initial: [Option<f32>; MAX_DEFENDERS + 1],
}

impl Chase {
    pub(super) fn observe(
        &mut self,
        intent: Intent,
        player: Option<Point>,
        members: impl Iterator<Item = (usize, Point)>,
    ) {
        let mut total = 0.;
        let mut closed = 0.;
        let mut count = 0.;
        self.nearest = None;
        self.range.fill(None);
        if self.dispatch.is_none() {
            self.dispatch = player;
        }
        let Some(dispatch) = self.dispatch else {
            return;
        };
        for (i, p) in members {
            let gap = distance2(p, dispatch).sqrt();
            closed += *self.initial[i].get_or_insert(gap) - gap;
            count += 1.;
            total += p[0];
            if let Some(at) = player {
                let range = distance2(p, at).sqrt();
                self.range[i] = Some(range);
                self.nearest = Some(self.nearest.map_or(range, |old| old.min(range)));
            }
        }
        self.closed = (count > 0.).then(|| closed / count);
        let Some(at) = player else { return };
        if count == 0. {
            return;
        }
        // A player on the slope can be nearer the approach while still
        // uphill of the responders. Choose a direction from their actual
        // positions. Hold it in close combat to prevent order oscillation.
        let delta = at[0] - total / count;
        if self
            .last_turn
            .is_some_and(|x| (x - at[0]).abs() < 6. || delta.abs() <= 8.)
        {
            return;
        }
        let next = if at[0] >= intent.deck[0] - 10. {
            Area::Landing
        } else if at[0] <= intent.start[0] + 3. || delta < 0. {
            Area::Approach
        } else {
            Area::Landing
        };
        if self.target != Some(next) {
            self.last_turn = Some(at[0]);
            self.target = Some(next);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Area {
    Approach,
    Landing,
}

impl Area {
    fn opposite(self) -> Self {
        match self {
            Self::Approach => Self::Landing,
            Self::Landing => Self::Approach,
        }
    }

    fn contains(self, intent: Intent, [x, y, z]: Point) -> bool {
        // The lower area has only two firing positions. Allow a trailing
        // walker on its flat approach, before the slope. The landing runs
        // from the crest to three units beyond the upper anchor. Match
        // elevation too: the stores aisle overlaps it in plan.
        let ([cx, cy, cz], span) = match self {
            Self::Approach => (intent.start, -1.0..=3.0),
            Self::Landing => (intent.deck, -10.0..=3.0),
        };
        span.contains(&(x - cx)) && (y - cy).abs() <= 1.25 && (z - cz).abs() <= 0.75
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    Transit,
    Patrol,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Column {
    mode: Mode,
    target: Area,
    departed: bool,
    completed_legs: u32,
    dwell_since: Option<u64>,
    #[serde(skip)]
    last_tick: Option<u64>,
}

impl Column {
    pub(super) fn new(mode: Mode, outbound: Area) -> Self {
        Self {
            mode,
            target: outbound,
            departed: false,
            completed_legs: 0,
            dwell_since: None,
            last_tick: None,
        }
    }

    pub(super) fn target(&self) -> Area {
        self.target
    }

    pub(super) fn complete(&self) -> bool {
        self.mode == Mode::Transit && self.completed_legs > 0
    }

    // Supply the current living members of this group only. The caller
    // issues the initial target once, then only the changes returned here.
    pub(super) fn observe(
        &mut self,
        tick: u64,
        intent: Intent,
        positions: &[Point],
    ) -> Option<Area> {
        if self.complete() || self.last_tick.is_some_and(|last| tick <= last) {
            return None;
        }
        if self.last_tick.is_some_and(|last| tick - last > 1) {
            self.dwell_since = None;
        }
        self.last_tick = Some(tick);
        if positions.is_empty() || positions.iter().flatten().any(|v| !v.is_finite()) {
            self.dwell_since = None;
            return None;
        }
        let inside = positions
            .iter()
            .filter(|&&p| self.target.contains(intent, p))
            .count();
        if inside != positions.len() {
            // Losing a straggler must not complete a route for guards
            // that have been standing at the destination since spawn.
            self.departed |= inside == 0;
            self.dwell_since = None;
            return None;
        }
        if !self.departed {
            return None;
        }
        if self.mode == Mode::Transit {
            self.completed_legs = 1;
            return None;
        }
        if tick - *self.dwell_since.get_or_insert(tick) < DWELL_TICKS {
            return None;
        }
        self.completed_legs = self.completed_legs.saturating_add(1);
        self.dwell_since = None;
        self.target = self.target.opposite();
        // This same sample proves the group is outside its new target.
        Some(self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent::hot::region::{OFFSETS, profile};

    fn walk(y: i32) -> Intent {
        let (turn, floor, rise) = profile(y).unwrap();
        let x = 224. + turn;
        Intent {
            site: Some(1),
            commit: 1,
            generation: 1,
            start: [x + 1., y as f32, floor],
            deck: [x + 52., y as f32, floor + rise],
            formation: 0,
        }
    }

    #[test]
    fn pursuit_turns_on_the_flight_without_following_players_into_stores() {
        for y in OFFSETS {
            let w = walk(y);
            assert!(contact(w, w.start) && contact(w, w.deck));
            let stores = [w.deck[0] + 2., w.deck[1], w.start[2] + 0.03];
            assert!(!contact(w, stores));
            assert!(!contact(w, [w.start[0] - 33., w.start[1], w.start[2]]));

            let mut team = Chase::default();
            let ramp = |dx| [w.start[0] + dx, w.start[1], w.start[2] + 1.];
            // Both are closer to the lower end, but the actor needs to
            // travel uphill to close the gap.
            team.observe(w, Some(ramp(20.)), [(11, ramp(9.))].into_iter());
            assert_eq!(team.target, Some(Area::Landing));
            team.observe(w, Some(ramp(19.)), [(11, ramp(21.))].into_iter());
            assert_eq!(team.target, Some(Area::Landing));
            team.observe(w, Some(w.start), [(11, ramp(21.))].into_iter());
            assert_eq!(team.target, Some(Area::Approach));
            team.observe(w, None, [(11, ramp(21.))].into_iter());
            assert_eq!(team.nearest, None);
            assert_eq!(team.target, Some(Area::Approach));
        }
    }

    #[test]
    fn pursuit_measures_surviving_walkers_independently_of_player_motion() {
        let w = walk(-62);
        let mut team = Chase::default();
        let pos = |gap| [w.deck[0] - gap, w.deck[1], w.deck[2]];
        team.observe(w, Some(w.deck), [(2, pos(10.)), (3, pos(8.))].into_iter());
        team.observe(w, Some(pos(4.)), [(3, pos(8.))].into_iter());
        assert_eq!((team.nearest, team.closed), (Some(4.), Some(0.)));
        team.observe(w, Some(pos(4.)), [(3, pos(5.))].into_iter());
        assert_eq!((team.nearest, team.closed), (Some(1.), Some(3.)));
        team.observe(w, Some(pos(4.)), std::iter::empty());
        assert_eq!((team.nearest, team.closed), (None, None));
    }

    #[test]
    fn transit_needs_observed_travel_and_the_last_survivor_on_the_right_floor() {
        for y in OFFSETS {
            let w = walk(y);
            let mut c = Column::new(Mode::Transit, Area::Landing);
            c.observe(0, w, &[w.deck]);
            assert!(!c.complete());
            c.observe(1, w, &[w.start, w.start]);
            let [x, y, z] = w.deck;
            for (i, p) in [
                [x, y, w.start[2] + 0.03],
                [x, y + 3., z],
                [x - 12., y, z],
                [x, y, f32::NAN],
            ]
            .into_iter()
            .enumerate()
            {
                c.observe(20 + i as u64, w, &[w.deck, p]);
                assert!(!c.complete());
            }
            c.observe(60, w, &[]);
            assert!(!c.complete());
            assert_eq!(c.observe(61, w, &[w.deck, [x - 8.5, y, z]]), None);
            assert!(c.complete());
            assert_eq!(c.observe(900, w, &[w.start]), None);
            assert_eq!(c.completed_legs, 1);
        }
    }

    #[test]
    fn losing_the_only_moving_guard_cannot_prove_a_crossing() {
        let w = walk(23);
        let mut c = Column::new(Mode::Transit, Area::Landing);
        c.observe(0, w, &[w.deck, w.start]);
        c.observe(90, w, &[w.deck]);
        assert!(!c.complete());
    }

    #[test]
    fn patrol_dwells_at_each_end_and_emits_only_direction_changes() {
        let w = walk(-56);
        let mut c = Column::new(Mode::Patrol, Area::Approach);
        assert_eq!(c.target(), Area::Approach);
        c.observe(0, w, &[w.deck]);
        for tick in 1..=60 {
            assert_eq!(c.observe(tick, w, &[w.start]), None);
        }
        assert_eq!(c.observe(61, w, &[w.start]), Some(Area::Landing));
        assert_eq!(c.observe(61, w, &[w.start]), None);
        for tick in 62..=202 {
            assert_eq!(c.observe(tick, w, &[w.start]), None);
        }
        for tick in 203..263 {
            assert_eq!(c.observe(tick, w, &[w.deck]), None);
        }
        assert_eq!(c.observe(263, w, &[w.deck]), Some(Area::Approach));
        assert_eq!(c.completed_legs, 2);
        assert!(!c.complete());
    }

    #[test]
    fn delays_missing_samples_and_stragglers_are_not_dwell_time() {
        let w = walk(48);
        let mut c = Column::new(Mode::Patrol, Area::Landing);
        c.observe(1, w, &[w.start]);
        c.observe(2, w, &[w.deck]);
        assert_eq!(c.observe(200, w, &[w.deck]), None);
        let together = [w.deck];
        let split = [w.deck, w.start];
        for tick in 201..=320 {
            let group = match tick {
                240 => &[][..],
                280 => &split[..],
                _ => &together[..],
            };
            assert_eq!(c.observe(tick, w, group), None);
        }
        assert_eq!(c.target(), Area::Landing);
        assert_eq!(c.completed_legs, 0);
    }
}
