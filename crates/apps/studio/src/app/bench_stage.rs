//! The stage's Draft, Game and Diff switch (docs/apps/studio/benches.md,
//! "One shape" and slice B1).
//!
//! Draft is Studio's own render and needs no game. Game is the capture
//! `game.preview` took, and Diff is the two side by side
//! (`bench.compare`). Game and Diff share one capture: a press that finds
//! one for the same preview, or a job for it in flight, asks for nothing, so
//! a switch from Game to Diff and back is one job. A press for another
//! preview (another target or another state) drops the old capture and asks
//! for one job.
//!
//! The provider that owns the jobs (`api::preview`) runs the ask and reports
//! the job's end here; nothing in this module touches the game.
use std::path::PathBuf;

/// What the stage draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StageView {
    #[default]
    Draft,
    Game,
    Diff,
}

impl StageView {
    pub fn id(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Game => "game",
            Self::Diff => "diff",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        [Self::Draft, Self::Game, Self::Diff].into_iter().find(|v| v.id() == id)
    }
}

/// What a press needs of the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// The view has what it draws, or it is on its way.
    Nothing,
    /// One `game.preview` job, and [`BenchStage::started`] with its id.
    Job,
}

/// The switch and the one capture behind Game and Diff.
#[derive(Debug, Default)]
pub struct BenchStage {
    pub view: StageView,
    /// What the capture is of: the preview's params as text.
    key: Option<String>,
    /// The job in flight for `key`.
    pub job: Option<u64>,
    /// The capture, once the job is done.
    pub capture: Option<PathBuf>,
    /// Jobs asked since the app started.
    pub asked: u64,
}

impl BenchStage {
    /// Selects `view` for the preview `key`.
    pub fn select(&mut self, view: StageView, key: &str) -> Need {
        self.view = view;
        if view == StageView::Draft {
            return Need::Nothing;
        }
        if self.key.as_deref() != Some(key) {
            self.key = Some(key.to_owned());
            self.job = None;
            self.capture = None;
        }
        if self.capture.is_some() || self.job.is_some() {
            Need::Nothing
        } else {
            Need::Job
        }
    }

    /// The job a [`Need::Job`] press started.
    pub fn started(&mut self, job: u64) {
        self.asked += 1;
        self.job = Some(job);
    }

    /// The end of `job`: its capture, or none when it failed (the next
    /// press asks again). A job that is not the current one is ignored.
    pub fn finished(&mut self, job: u64, capture: Option<PathBuf>) {
        if self.job == Some(job) {
            self.job = None;
            self.capture = capture;
        }
    }

    /// Drops the capture: the document the preview shows has changed.
    pub fn stale(&mut self) {
        self.key = None;
        self.job = None;
        self.capture = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_is_one_job_however_the_view_is_switched() {
        let mut s = BenchStage::default();
        assert_eq!(s.view, StageView::Draft);
        assert_eq!(s.select(StageView::Draft, "a"), Need::Nothing);

        assert_eq!(s.select(StageView::Game, "a"), Need::Job);
        s.started(1);
        // Pressing again while the job runs, or on Diff, asks for nothing.
        assert_eq!(s.select(StageView::Game, "a"), Need::Nothing);
        assert_eq!(s.select(StageView::Diff, "a"), Need::Nothing);
        s.finished(1, Some("shot.png".into()));
        assert_eq!(s.select(StageView::Game, "a"), Need::Nothing);
        assert_eq!(s.select(StageView::Draft, "a"), Need::Nothing);
        assert_eq!(s.select(StageView::Diff, "a"), Need::Nothing);
        assert_eq!((s.asked, s.capture.as_deref()), (1, Some(std::path::Path::new("shot.png"))));

        // Another preview drops the capture and asks again, once.
        assert_eq!(s.select(StageView::Game, "b"), Need::Job);
        assert_eq!(s.capture, None);
        s.started(2);
        assert_eq!(s.select(StageView::Diff, "b"), Need::Nothing);
        assert_eq!(s.asked, 2);
    }

    #[test]
    fn a_failed_job_is_asked_again_by_the_next_press_and_a_stale_end_is_ignored() {
        let mut s = BenchStage::default();
        assert_eq!(s.select(StageView::Game, "a"), Need::Job);
        s.started(1);
        s.finished(1, None);
        assert_eq!(s.select(StageView::Game, "a"), Need::Job);
        s.started(2);
        // An end for a job that is no longer the current one changes nothing.
        s.finished(1, Some("old.png".into()));
        assert_eq!((s.job, s.capture.clone()), (Some(2), None));
        s.finished(2, Some("new.png".into()));
        s.stale();
        assert_eq!(s.select(StageView::Game, "a"), Need::Job);
    }

    #[test]
    fn a_view_has_one_id() {
        for v in [StageView::Draft, StageView::Game, StageView::Diff] {
            assert_eq!(StageView::parse(v.id()), Some(v));
        }
        assert_eq!(StageView::parse("split"), None);
    }
}
