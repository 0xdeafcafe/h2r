//! When a step ends. The page calls one step per animation frame; a step
//! runs scheduler slices until the guest presents, until logical time
//! reaches the frame's deadline (a guest that does not present, loading
//! say, still hands the page back its thread), or until its slice budget
//! is spent. Deadlines are on the kernel's logical clock, never the host's,
//! so where a step ends does not change what the guest does.

/// Kernel clock ticks (100 ns) a second (`kernel::clock::Clock::FREQUENCY`).
pub const TICKS_PER_SECOND: u64 = 10_000_000;

/// Frame `n` ends at `origin + ceil(n * TICKS_PER_SECOND / hz)`, as the
/// kernel's periodic sources space their periods, so frames never drift.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameClock {
    hz: u64,
    origin: Option<u64>,
    n: u64,
}

impl FrameClock {
    pub fn new(hz: u32) -> Self {
        Self {
            hz: u64::from(hz.max(1)),
            origin: None,
            n: 1,
        }
    }

    /// The tick the current frame ends at; the first call anchors frame 0
    /// at `now`.
    pub fn deadline(&mut self, now: u64) -> u64 {
        let origin = *self.origin.get_or_insert(now);
        origin + (self.n * TICKS_PER_SECOND).div_ceil(self.hz)
    }

    /// Logical time has reached the current frame's end.
    pub fn due(&mut self, now: u64) -> bool {
        now >= self.deadline(now)
    }

    /// The frame ended by its deadline at `now`: the next frame is the
    /// first whose deadline is still ahead. Returns how many deadlines
    /// `now` passed besides this frame's (an idle advance or a long slice
    /// skips them).
    pub fn end(&mut self, now: u64) -> u64 {
        let mut skipped = 0;
        loop {
            self.n += 1;
            if self.deadline(now) > now {
                return skipped;
            }
            skipped += 1;
        }
    }

    /// The guest presented at `now`: the next frame is one period on.
    pub fn restart(&mut self, now: u64) {
        self.origin = Some(now);
        self.n = 1;
    }
}

/// How a step ended. [`StepOutcome::code`] is what `h2rt_step` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    /// A frame is done: the guest presented, or logical time reached the
    /// frame's deadline without a present.
    Frame { presented: bool },
    /// The slice budget ran out first.
    Budget,
    /// Every guest thread ended.
    Exited,
    /// A fault, an unsupported instruction or a kernel call the kernel
    /// stops on; the machine stays stopped.
    Stopped,
    /// No thread can run and nothing is due.
    Deadlock,
    /// The host's between-slices hook asked to stop.
    HostStop,
    /// The kernel returned an error.
    Failed,
    /// The guest asked for another title (XLaunchNewImageA): the dashboard,
    /// or the image the step's detail names (`machine::Launch::detail`).
    /// The machine stays stopped.
    Launch,
}

impl StepOutcome {
    pub fn code(self) -> u32 {
        match self {
            StepOutcome::Frame { presented: true } => 0,
            StepOutcome::Frame { presented: false } => 1,
            StepOutcome::Budget => 2,
            StepOutcome::Exited => 3,
            StepOutcome::Stopped => 4,
            StepOutcome::Deadlock => 5,
            StepOutcome::HostStop => 6,
            StepOutcome::Failed => 7,
            StepOutcome::Launch => 8,
        }
    }
    /// Whether the page may step again.
    pub fn runnable(self) -> bool {
        matches!(self, StepOutcome::Frame { .. } | StepOutcome::Budget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_end_on_the_periodic_grid_and_skip_what_an_advance_passed() {
        let mut f = FrameClock::new(60);
        assert_eq!(f.deadline(0), 166_667);
        assert!(!f.due(166_666));
        assert!(f.due(166_667));
        assert_eq!(f.end(166_667), 0);
        assert_eq!(f.deadline(166_667), 333_334);
        // An idle advance to 100 ms ends frame 2 and passes 3 to 6.
        assert_eq!(f.end(1_000_000), 4);
        assert_eq!(f.deadline(1_000_000), 1_166_667);
        f.restart(1_100_000);
        assert_eq!(f.deadline(0), 1_266_667);
    }

    #[test]
    fn outcome_codes_are_distinct() {
        let all = [
            StepOutcome::Frame { presented: true },
            StepOutcome::Frame { presented: false },
            StepOutcome::Budget,
            StepOutcome::Exited,
            StepOutcome::Stopped,
            StepOutcome::Deadlock,
            StepOutcome::HostStop,
            StepOutcome::Failed,
            StepOutcome::Launch,
        ];
        for (i, o) in all.iter().enumerate() {
            assert_eq!(o.code(), i as u32);
            assert_eq!(o.runnable(), i < 3);
        }
    }
}
