//! Two measurements by one motion: as `content/vr` has the pacing and the
//! tuning, then as the page has them, and the second held against the first
//! (docs/apps/studio/design/vr.md, "Speed"). `play::vr_desk` keeps the game
//! at [`VrDesk::wanted`] meanwhile and tells here what came of each.

use std::time::{Duration, Instant};

use workspace::vr_tuning::{Pacing, Tuning};

use super::frames::Shown;
use super::{Ask, TuningDesk, VrDesk};

/// How long the game has to come to rest under other settings.
const SETTLES: Duration = Duration::from_millis(1500);
/// It has not taken them when they are not in force by then.
const TAKES: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The settings of this half were asked for, since then.
    Settles(Instant),
    /// Its measurement was asked for.
    Runs,
}

#[derive(Clone, Debug)]
pub struct Trial {
    saved: (Pacing, Tuning),
    /// As the page had them when it began: what is edited meanwhile waits.
    set: (Pacing, Tuning),
    /// The first half's measurement, once it is kept.
    first: Option<String>,
    stage: Stage,
}

impl Trial {
    /// Which half it is at, for "Measuring as saved, 5 s left".
    pub fn which(&self) -> &'static str {
        if self.first.is_none() { " as saved" } else { " as set" }
    }

    fn at(&self) -> (Pacing, Tuning) {
        if self.first.is_none() { self.saved } else { self.set }
    }
}

impl VrDesk {
    /// What the game is to go by: the page's, or that of a trial's half.
    pub fn wanted(&self) -> (Pacing, TuningDesk) {
        match &self.trial {
            None => (self.pacing.now, self.tuning),
            Some(trial) => {
                let (pacing, now) = trial.at();
                (pacing, TuningDesk { now, saved: self.tuning.saved })
            }
        }
    }

    /// Why there is nothing to compare.
    pub fn no_trial(&self) -> Option<String> {
        if self.frames.measuring() {
            return Some("A measurement runs already".into());
        }
        (!self.pacing_dirty() && !self.tuning.dirty()).then(|| "Nothing set here differs from what is saved".into())
    }

    pub fn begin_trial(&mut self, now: Instant) -> Result<(), String> {
        if !self.frames.paired() {
            return Err("No game is running to measure: start a VR test".into());
        }
        if let Some(why) = self.no_trial() {
            return Err(why);
        }
        self.frames.ask.check()?;
        self.trial = Some(Trial {
            saved: (self.pacing.saved, self.tuning.saved),
            set: (self.pacing.now, self.tuning.now),
            first: None,
            stage: Stage::Settles(now),
        });
        Ok(())
    }

    /// The game goes back to what the page has. What was measured is kept.
    pub fn stop_trial(&mut self) {
        self.trial = None;
    }

    /// Ask for a half's measurement once the game goes by its settings.
    pub fn trial_step(&mut self, now: Instant) -> Result<(), String> {
        let Some(trial) = &mut self.trial else { return Ok(()) };
        let Stage::Settles(since) = trial.stage else { return Ok(()) };
        let waited = now.saturating_duration_since(since);
        if self.pacing.in_force != Some(trial.at().0) {
            if waited < TAKES {
                return Ok(());
            }
            self.trial = None;
            return Err("The game did not take the settings to compare".into());
        }
        if waited >= SETTLES {
            trial.stage = Stage::Runs;
            self.asks.push(Ask::Measure(self.frames.ask));
        }
        Ok(())
    }

    /// The measurement a half asked for is kept under `id`. Whether that was
    /// the second: the two are shown, one held against the other.
    pub fn trial_kept(&mut self, id: &str, now: Instant) -> bool {
        let Some(trial) = &mut self.trial else { return false };
        let word = if trial.first.is_none() { "As saved" } else { "As set" };
        if let Some(name) = self.frames.runs.entry(id).map(|e| e.head.name.replacen("Stand-in", word, 1)) {
            // Its name says less when it cannot be written again.
            let _ = self.frames.runs.rename(id, &name);
        }
        let Some(first) = trial.first.replace(id.to_owned()) else {
            trial.stage = Stage::Settles(now);
            return false;
        };
        self.trial = None;
        self.frames.show(Shown::Kept(id.to_owned()));
        self.frames.against = Some(first);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::vr_desk::runs::sample_rows;
    use crate::play::testing::Temp;
    use agent_proto_vr::{VrStreamFramesReply, VrStreamMeasureReply};

    /// One measurement, from the ask to the id it is kept under.
    fn measured(d: &mut VrDesk, from: u64, now: Instant) -> String {
        let asks = d.take_asks();
        let [Ask::Measure(of)] = asks.as_slice() else { panic!("{asks:?}") };
        d.frames.measure(&VrStreamMeasureReply { running: true, of: Some(*of), from }, now);
        let rows: Vec<_> = sample_rows(from + 20).into_iter().filter(|r| r.n >= from).collect();
        let said = |active, frames| VrStreamFramesReply { active, stand_in: true, frames, next: from + 20, ..Default::default() };
        assert!(d.frames.take(said(true, rows), None, now).is_none());
        d.frames.take(said(false, Vec::new()), None, now).unwrap().unwrap()
    }

    #[test]
    fn a_trial_measures_what_is_saved_then_what_is_set_and_holds_one_against_the_other() {
        let t = Temp::new("vr-trial");
        let mut d = VrDesk::default();
        d.frames.runs.open(&t.0);
        let now = Instant::now();
        assert!(d.begin_trial(now).unwrap_err().contains("No game"));
        d.frames.follow(Some(1));
        assert!(d.begin_trial(now).unwrap_err().contains("differs"));
        d.edit_pacing("window", 4.0, false).unwrap();
        d.begin_trial(now).unwrap();
        assert_eq!((d.wanted().0, d.trial.as_ref().unwrap().which()), (d.pacing.saved, " as saved"));

        // Nothing is measured before the game goes by it.
        let later = now + SETTLES;
        d.trial_step(later).unwrap();
        assert!(d.take_asks().is_empty());
        d.pacing.in_force = Some(d.pacing.saved);
        d.trial_step(later).unwrap();
        let first = measured(&mut d, 1, later);
        assert!(!d.trial_kept(&first, later));
        assert_eq!((d.wanted().0, d.trial.as_ref().unwrap().which()), (d.pacing.now, " as set"));

        // An edit made meanwhile waits for the end.
        d.edit_pacing("window", 3.0, false).unwrap();
        assert_eq!(d.wanted().0.window, 4);
        d.pacing.in_force = Some(d.wanted().0);
        d.trial_step(later + SETTLES).unwrap();
        let second = measured(&mut d, 41, later);
        assert!(d.trial_kept(&second, later));
        assert_eq!((d.frames.shown.clone(), d.frames.against.clone()), (Shown::Kept(second.clone()), Some(first.clone())));
        assert!(d.trial.is_none() && d.wanted().0.window == 3);
        assert!(d.frames.runs.entry(&first).unwrap().head.name.starts_with("As saved"));
        assert!(d.frames.runs.entry(&second).unwrap().head.name.starts_with("As set"));
    }

    #[test]
    fn a_game_that_does_not_take_the_settings_ends_the_trial() {
        let mut d = VrDesk::default();
        let now = Instant::now();
        d.frames.follow(Some(1));
        d.edit_pacing("window", 4.0, false).unwrap();
        d.begin_trial(now).unwrap();
        assert!(d.trial_step(now + TAKES).unwrap_err().contains("did not take"));
        assert!(d.trial.is_none() && d.take_asks().is_empty());
    }
}
