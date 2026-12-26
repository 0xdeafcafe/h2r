//! Where a dragged thing lands.

use crate::timeline::Sequence;

/// What a drag is pulled to. A clip's end, a key or a mark within `reach`
/// wins over the grid, which holds everywhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snap {
    /// A line every so many ticks, or none for 0.
    pub every: u32,
    /// Both ends of every clip.
    pub clips: bool,
    /// The keys of every clip.
    pub keys: bool,
    /// Marks, both ends of labels, and the work area.
    pub marks: bool,
    /// Ticks.
    pub reach: u32,
}

impl Snap {
    fn pull(&self, s: &Sequence, at: u32, moving: &[u64]) -> Option<u32> {
        let mut best: Option<u32> = None;
        let mut offer = |to: u32| {
            if to.abs_diff(at) <= self.reach
                && best.is_none_or(|b| to.abs_diff(at) < b.abs_diff(at))
            {
                best = Some(to);
            }
        };
        for clip in s
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| !moving.contains(&c.id))
        {
            if self.clips {
                offer(clip.at);
                offer(clip.end());
            }
            if self.keys {
                for time in clip.what.props().iter().flat_map(|(_, p)| p.times()) {
                    let tick = clip.track_time(time).round();
                    if tick >= f64::from(clip.at) && tick <= f64::from(clip.end()) {
                        offer(tick as u32);
                    }
                }
            }
        }
        if self.marks {
            s.marks.iter().for_each(|m| {
                offer(m.from);
                offer(m.to);
            });
            if let Some(w) = s.work {
                offer(w.from);
                offer(w.to);
            }
        }
        best.or_else(|| {
            let line = at.checked_add(self.every / 2)?.checked_div(self.every)?;
            Some(line * self.every)
        })
    }

    /// Where `at` lands. The clips in `moving` don't pull.
    pub fn at(&self, s: &Sequence, at: u32, moving: &[u64]) -> u32 {
        self.pull(s, at, moving).unwrap_or(at)
    }

    /// Where a clip of `ticks` dragged to `at` lands: by whichever of its
    /// two ends has less far to go, its start when they are even.
    pub fn clip(&self, s: &Sequence, at: u32, ticks: u32, moving: &[u64]) -> u32 {
        let start = self.pull(s, at, moving);
        let end = self
            .pull(s, at.saturating_add(ticks), moving)
            .and_then(|end| end.checked_sub(ticks));
        [start, end]
            .into_iter()
            .flatten()
            .min_by_key(|to| to.abs_diff(at))
            .unwrap_or(at)
    }
}
