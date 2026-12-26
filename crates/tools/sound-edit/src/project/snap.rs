//! Where a dragged thing lands.
use super::Project;

/// Evenly spaced lines.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Grid {
    #[default]
    Off,
    /// A line every so many frames.
    Every { frames: u64 },
    /// A line every beat, or `per_beat` to a beat, the first beat being at
    /// frame `first` ([`crate::tempo::detect`] finds both).
    Beats { bpm: f64, first: u64, per_beat: u32 },
}

impl Grid {
    /// The line nearest `at`.
    fn nearest(&self, at: u64, rate: u32) -> Option<u64> {
        match *self {
            Grid::Off | Grid::Every { frames: 0 } => None,
            Grid::Every { frames } => Some((at + frames / 2) / frames * frames),
            Grid::Beats {
                bpm,
                first,
                per_beat,
            } => {
                let step = f64::from(rate) * 60.0 / (bpm * f64::from(per_beat.max(1)));
                if !(step.is_finite() && step >= 1.0) {
                    return None;
                }
                // Beats run back from the first one, to the start of the project.
                let earliest = -(first as f64 / step).floor();
                let n = ((at as f64 - first as f64) / step).round().max(earliest);
                Some((first as f64 + n * step).round() as u64)
            }
        }
    }
}

/// What a drag is pulled to. A clip's edge, a mark or a loop point within
/// `reach` wins over the grid, which holds everywhere.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Snap {
    pub grid: Grid,
    pub clips: bool,
    /// Markers, both ends of labels, and the loop points.
    pub marks: bool,
    /// Frames.
    pub reach: u64,
}

impl Snap {
    /// What `at` is pulled to, if anything pulls it.
    fn pull(&self, project: &Project, at: u64, moving: &[u64]) -> Option<u64> {
        let mut best: Option<u64> = None;
        let mut offer = |to: u64| {
            if to.abs_diff(at) <= self.reach
                && best.is_none_or(|b| to.abs_diff(at) < b.abs_diff(at))
            {
                best = Some(to);
            }
        };
        if self.clips {
            let clips = project.tracks.iter().flat_map(|t| &t.clips);
            for clip in clips.filter(|c| !moving.contains(&c.id)) {
                offer(clip.at);
                offer(clip.end());
            }
        }
        if self.marks {
            for mark in &project.marks {
                offer(mark.from);
                offer(mark.to);
            }
            if let Some(l) = project.loop_points {
                offer(l.from);
                offer(l.to);
            }
        }
        best.or_else(|| self.grid.nearest(at, project.rate))
    }

    /// Where `at` lands. The clips in `moving` do not pull.
    pub fn at(&self, project: &Project, at: u64, moving: &[u64]) -> u64 {
        self.pull(project, at, moving).unwrap_or(at)
    }

    /// Where a clip of `frames` dragged to `at` lands: by whichever of its
    /// two ends has less far to go, its start when they are even.
    pub fn clip(&self, project: &Project, at: u64, frames: u64, moving: &[u64]) -> u64 {
        let start = self.pull(project, at, moving);
        let end = self
            .pull(project, at + frames, moving)
            .and_then(|end| end.checked_sub(frames));
        [start, end]
            .into_iter()
            .flatten()
            .min_by_key(|to| to.abs_diff(at))
            .unwrap_or(at)
    }
}
