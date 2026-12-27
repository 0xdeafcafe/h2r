//! What the superbounce simulation offers and says: how many spots its
//! choices come to, page by page, how a result reads, and where a run that
//! failed was. The Superbounce view of Bots and training shows it.

use std::collections::BTreeMap;

use scenario_edit::Session;
use scenario_edit::nav_view::NavPick;

use super::{Kind, Phase, Row, Scope, Sim, Trail};
use crate::app::frame::plural;

/// A flight's samples a second.
pub const HZ: f32 = 30.0;

/// The spots the choices come to, as they stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    /// The spots of the page chosen.
    pub spots: usize,
    /// Those of every page.
    pub total: usize,
    pub pages: usize,
    /// Why a run has nothing to try.
    pub none: Option<&'static str>,
}

/// How many pages hold `total` spots.
pub fn page_count(total: usize, capacity: usize) -> usize {
    total.div_ceil(capacity.max(1)).max(1)
}

impl Sim {
    /// What a run would try, with the page kept inside what there is.
    pub fn offer(&mut self, session: &Session) -> Offer {
        let capacity = self.capacity();
        // Live results change the unproven set. The running page stays.
        if self.phase.active() {
            let spots = self.targets.len();
            let total = if self.left_out > 0 { self.run_capacity + self.left_out } else { spots };
            return Offer { spots, total, pages: page_count(total, self.run_capacity), none: None };
        }
        let nothing = |why| Offer { none: Some(why), ..Offer::default() };
        let Some(nav) = session.bot_nav() else {
            return nothing(if session.is_open() { "The spots of this level are still being read" } else { "Open a level first" });
        };
        let selected = match session.selected_nav() {
            Some(NavPick::Spot(i)) => Some(i),
            _ => None,
        };
        let total = self.candidates(nav, selected).len();
        if total == 0 {
            self.page = 0;
            return nothing(match self.scope {
                Scope::Selected => "Pick a spot of this kind in the World first",
                Scope::Unproven => "Every spot of this kind is proven",
                Scope::All => "The level has no spot of this kind",
            });
        }
        let pages = page_count(total, capacity);
        self.page = self.page.min(pages - 1);
        Offer { spots: (total - self.page * capacity).min(capacity), total, pages, none: None }
    }

    /// Why Run is off as things stand.
    pub fn run_off(&self, offer: &Offer) -> Option<&'static str> {
        if self.phase.active() {
            Some("It is running: stop it first")
        } else if self.busy() {
            Some("The last run is still being saved")
        } else {
            offer.none
        }
    }

    /// Why Save is off.
    pub fn save_off(&self) -> Option<&'static str> {
        if self.can_save() {
            None
        } else if self.saved.is_some() {
            Some("These results are saved")
        } else if self.phase == Phase::Done {
            Some("No spot was proven or failed")
        } else {
            Some("No run has finished yet")
        }
    }

    /// The replay on by `dt` seconds.
    pub fn replay(&mut self, dt: f32) {
        let last = self.highlight.as_ref().map_or(0, |f| f.positions.len().saturating_sub(1)) as f32;
        advance(&mut self.cursor, &mut self.playing, self.replay_speed, dt, last);
    }

    /// The results in a line.
    pub fn totals(&self) -> String {
        let spots = plural(self.rows.len(), "spot", "spots");
        let mut said = format!("{} of {spots} proven", self.proven());
        if self.run_kind == Kind::Crouch {
            return said;
        }
        let stats = || self.rows.iter().map(|r| &r.stats);
        if self.run_kind == Kind::Chain {
            let whole: u32 = stats().filter_map(|s| s.stops.get("complete")).sum();
            said += &format!(", {} of {} launches", plural(whole as usize, "chain", "chains"), self.goal);
        }
        let monsters: usize = stats().map(|s| s.monsters).sum();
        if monsters > 0 {
            said += &format!(", {}", plural(monsters, "Monster", "Monsters"));
        }
        if let Some(peak) = stats().filter_map(|s| s.peak).max_by(f32::total_cmp) {
            said += &format!(", {peak:.1} units a second at best");
        }
        said
    }
}

/// Part ticks add up, so a slow replay moves though frames show one sample.
fn advance(cursor: &mut f32, playing: &mut bool, speed: u8, dt: f32, last: f32) {
    if *playing {
        *cursor += dt.max(0.0) * HZ * f32::from(speed);
    }
    *cursor = cursor.clamp(0.0, last);
    *playing &= *cursor < last;
}

/// A spot by its place on the map.
pub fn spot_label(r: &Row) -> String {
    format!("({:.1}, {:.1}, {:.1})", r.stand[0], r.stand[1], r.stand[2])
}

pub fn tries_text(r: &Row) -> String {
    format!("{} of {}", r.tries, r.planned)
}

/// Why its tries missed and what ended its chains, the most common first.
pub fn reasons(r: &Row) -> Vec<(&'static str, String)> {
    let said = |counts: &BTreeMap<String, u32>| {
        let mut all: Vec<_> = counts.iter().collect();
        all.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        all.iter().map(|(why, n)| format!("{} {n}", why.replace('_', " "))).collect::<Vec<_>>().join(", ")
    };
    [("Missed", &r.stats.why), ("Ended", &r.stats.stops)]
        .into_iter()
        .filter(|(_, counts)| !counts.is_empty())
        .map(|(what, counts)| (what, said(counts)))
        .collect()
}

/// What is known of where a failed run was, as labelled rows
/// (docs/apps/studio/playtest.md, "Where a run died"). What the trail does
/// not know is left out.
pub fn failure_details(kind: Kind, trail: &Trail) -> Vec<(&'static str, String)> {
    let mut rows = vec![("Kind", kind.label().to_owned())];
    if let Some(job) = trail.job {
        rows.push(("Job", job.to_string()));
    }
    if let Some(trial) = trail.trial {
        rows.push(("Trial", trial.to_string()));
    }
    if let Some(phase) = trail.phase.as_deref().filter(|p| !p.is_empty()) {
        rows.push(("Phase", phase.to_owned()));
    }
    if let Some(tick) = trail.tick {
        rows.push(("Tick", tick.to_string()));
    }
    if trail.total > 0 {
        rows.push(("Trials", format!("{} of {} done", trail.done, trail.total)));
    }
    if let Some(seen) = trail.seen_s {
        rows.push(("Seen", format!("{seen:.1} s into the run")));
    }
    rows
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::simulation::{Mark, wire};

    /// Drops tried at three spots: one proven, one failed, one in hand, and
    /// the first one's best flight.
    pub(crate) fn tried(sim: &mut Sim) {
        let spot = |n: usize, mark: Mark, ok: u32| Row {
            spot: n + 7,
            stand: [n as f32, 2.0 * n as f32, 0.5],
            tries: if mark == Mark::Trying { 6 } else { 15 },
            planned: 15,
            mark,
            best: String::new(),
            stats: wire::VerifySpotResult { spot: n, ok, peak: (ok > 0).then_some(11.4), best_chain: usize::from(ok > 0), ..Default::default() },
        };
        sim.rows = vec![spot(0, Mark::Proven, 4), spot(1, Mark::Failed, 0), spot(2, Mark::Trying, 0)];
        sim.rows[1].stats.why.insert("no_bounce".into(), 15);
        sim.phase = Phase::Done;
        sim.status = "Tried 3 spots: 1 proven".into();
        // Falls for a second, then is thrown up from the floor.
        let height = |n: usize| {
            let t = n as f32 / HZ;
            if t < 1.0 { 5.0 - 4.5 * t * t } else { 0.5 + 9.0 * (t - 1.0) - 4.5 * (t - 1.0) * (t - 1.0) }
        };
        sim.highlight = Some(wire::VerifyFlight {
            trial: 3,
            spot: 0,
            positions: (0..=75).map(|n| [n as f32 * 0.1, 0.0, height(n)]).collect(),
            launches: vec![wire::VerifyLaunch { tick: 30, at: [3.0, 0.0, 0.5], speed: 11.4, monster: false }],
            stop: "complete".into(),
        });
    }

    #[test]
    fn the_results_are_told_in_a_line() {
        let mut sim = Sim::default();
        tried(&mut sim);
        assert_eq!(sim.totals(), "1 of 3 spots proven, 11.4 units a second at best");
        sim.replay(1.0);
        assert_eq!(sim.cursor, 0.0, "held until it is played");
    }

    fn row() -> Row {
        Row { spot: 3, stand: [1.0, -2.26, 0.5], tries: 4, planned: 15, mark: Mark::Trying, best: String::new(), stats: Default::default() }
    }

    #[test]
    fn a_row_reads_its_place_and_its_tries() {
        assert_eq!(spot_label(&row()), "(1.0, -2.3, 0.5)");
        assert_eq!(tries_text(&row()), "4 of 15");
    }

    #[test]
    fn misses_are_told_apart_from_what_ended_a_chain() {
        let mut r = row();
        r.stats.why.insert("grounded".into(), 1);
        r.stats.why.insert("no_bounce".into(), 2);
        r.stats.stops.insert("complete".into(), 1);
        assert_eq!(reasons(&r), [("Missed", "no bounce 2, grounded 1".to_owned()), ("Ended", "complete 1".to_owned())]);
        assert!(reasons(&row()).is_empty());
    }

    #[test]
    fn a_failed_live_run_shows_its_whole_trail() {
        let trail = Trail {
            job: Some(7),
            trial: Some(9),
            tick: Some(210),
            phase: Some("fall".into()),
            done: 30,
            total: 60,
            outcome: "failed: the game was lost".into(),
            seen_s: Some(42.26),
        };
        let said = failure_details(Kind::Chain, &trail);
        let words: Vec<String> = said.iter().map(|(what, v)| format!("{what} {v}")).collect();
        assert_eq!(words, ["Kind Chains", "Job 7", "Trial 9", "Phase fall", "Tick 210", "Trials 30 of 60 done", "Seen 42.3 s into the run"]);
    }

    #[test]
    fn what_a_trail_does_not_know_is_left_out() {
        let trail = Trail { trial: Some(0), phase: Some(String::new()), outcome: "failed: no reply".into(), ..Trail::default() };
        assert_eq!(failure_details(Kind::Crouch, &trail), [("Kind", "Crouch".to_owned()), ("Trial", "0".to_owned())]);
    }

    #[test]
    fn pages_hold_every_spot() {
        for kind in Kind::ALL {
            let cap = kind.most();
            assert_eq!([0, 1, cap, cap + 1, 2 * cap, 2 * cap + 1].map(|n| page_count(n, cap)), [1, 1, 1, 2, 2, 3]);
        }
    }

    #[test]
    fn a_replay_adds_part_ticks_and_stops_at_the_last_sample() {
        let (mut cursor, mut playing) = (0.0, true);
        for (rate, expected) in [(1, 0.5), (2, 1.5), (4, 3.5)] {
            advance(&mut cursor, &mut playing, rate, 1.0 / 60.0, 30.0);
            assert_eq!(cursor, expected);
        }
        playing = false;
        advance(&mut cursor, &mut playing, 4, 1.0, 30.0);
        assert_eq!(cursor, 3.5, "held");
        playing = true;
        advance(&mut cursor, &mut playing, 1, 1.0, 30.0);
        assert!(cursor == 30.0 && !playing);
        advance(&mut cursor, &mut playing, 1, 0.0, 0.0);
        assert_eq!(cursor, 0.0, "nothing to replay");
    }

    #[test]
    fn with_no_level_there_is_nothing_to_try() {
        let mut sim = Sim::default();
        let offer = sim.offer(&Session::default());
        assert_eq!(offer.spots, 0);
        assert_eq!(sim.run_off(&offer), Some("Open a level first"));
        assert!(sim.save_off().is_some());
    }
}
