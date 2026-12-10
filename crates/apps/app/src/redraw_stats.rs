//! Where the window thread's redraws spend their time.
//!
//! `FrameStats::shown` counts frames the window took at a redraw, so a
//! window that redraws less often than the game publishes shows few frames
//! and `dropped` grows, however fast the game runs. These counters say
//! which part of a redraw is slow: waiting for the surface's next drawable
//! (`acquire`, held back by the GPU's queue and the display), the present
//! on the device's turn (`present`), or the rest (encode and overlays).
//! `h2 play` prints them with its exit report
//! (docs/apps/app/app.md, "Window redraws").

use std::time::Duration;

/// Totals over a window run. `Default` is a run with no redraws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowStats {
    /// Redraws that drew a frame.
    pub redraws: u64,
    /// Redraws that got no drawable (hidden, timed out, surface lost).
    pub misses: u64,
    /// Time waiting for drawables, over all redraws and misses.
    pub acquire: Duration,
    pub acquire_max: Duration,
    /// Time in the present, over drawn redraws.
    pub present: Duration,
    pub present_max: Duration,
    /// Whole drawn redraws, acquire to present.
    pub total: Duration,
    pub total_max: Duration,
}

impl WindowStats {
    /// A redraw that acquired no drawable after `acquire`.
    pub fn miss(&mut self, acquire: Duration) {
        self.misses += 1;
        self.acquire += acquire;
        self.acquire_max = self.acquire_max.max(acquire);
    }

    /// A redraw that drew: `acquire` waiting for the drawable, `present`
    /// handing it over, `total` the whole redraw.
    pub fn drawn(&mut self, acquire: Duration, present: Duration, total: Duration) {
        self.redraws += 1;
        self.acquire += acquire;
        self.acquire_max = self.acquire_max.max(acquire);
        self.present += present;
        self.present_max = self.present_max.max(present);
        self.total += total;
        self.total_max = self.total_max.max(total);
    }

    /// Mean whole-redraw time in ms, `None` before the first drawn redraw.
    pub fn mean_redraw_ms(&self) -> Option<f64> {
        (self.redraws > 0).then(|| self.total.as_secs_f64() * 1e3 / self.redraws as f64)
    }

    /// The exit report's line: what the window thread's redraws cost.
    pub fn line(&self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        let Some(mean) = self.mean_redraw_ms() else {
            return format!("window: no redraws drawn, {} without a drawable", self.misses);
        };
        let n = self.redraws as f64;
        format!(
            "window: {} redraws (mean {mean:.1} ms, max {:.1}; acquire mean {:.1}, max {:.1}; present mean {:.1}, max {:.1}), {} without a drawable",
            self.redraws,
            ms(self.total_max),
            ms(self.acquire) / (n + self.misses as f64),
            ms(self.acquire_max),
            ms(self.present) / n,
            ms(self.present_max),
            self.misses,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_run_with_no_redraws_says_so() {
        let s = WindowStats::default();
        assert_eq!(s.mean_redraw_ms(), None);
        assert_eq!(s.line(), "window: no redraws drawn, 0 without a drawable");
    }

    #[test]
    fn drawn_redraws_total_their_parts_and_keep_the_worst() {
        let mut s = WindowStats::default();
        s.drawn(10 * MS, 2 * MS, 14 * MS);
        s.drawn(230 * MS, 5 * MS, 240 * MS);
        assert_eq!(s.redraws, 2);
        assert_eq!(s.acquire_max, 230 * MS);
        assert_eq!(s.present_max, 5 * MS);
        assert_eq!(s.total_max, 240 * MS);
        assert_eq!(s.mean_redraw_ms(), Some(127.0));
    }

    #[test]
    fn a_miss_counts_its_wait_but_is_not_a_redraw() {
        let mut s = WindowStats::default();
        s.miss(1000 * MS);
        s.drawn(20 * MS, MS, 25 * MS);
        assert_eq!((s.redraws, s.misses), (1, 1));
        assert_eq!(s.acquire, 1020 * MS);
        // The acquire mean spreads over every acquire, misses included.
        assert!(s.line().contains("acquire mean 510.0, max 1000.0"), "{}", s.line());
        assert!(s.line().ends_with("1 without a drawable"));
    }
}
