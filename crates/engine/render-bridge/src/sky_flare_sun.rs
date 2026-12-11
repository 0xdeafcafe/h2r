//! Which sun placed the sky's lens flares (`render.flares`' `sky_sun`): the
//! tag's own, or the live one (`one_frame::lights`, which turns the sky
//! lights that are the tag's sun to the live sun's angles for the submit).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TAG: AtomicU64 = AtomicU64::new(0);
static MOVED: AtomicU32 = AtomicU32::new(0);
static LAST_LIVE: AtomicBool = AtomicBool::new(false);
/// Bit patterns of the direction the last live submit placed them at.
static DIRECTION: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];

/// One submit of the sky's flares: with `live` the sun they were placed at
/// and `moved` the lights turned to it, or at the tag's own (`None`).
pub fn note(live: Option<[f32; 3]>, moved: u32) {
    LAST_LIVE.store(live.is_some(), Ordering::Relaxed);
    match live {
        Some(d) => {
            LIVE.fetch_add(1, Ordering::Relaxed);
            MOVED.store(moved, Ordering::Relaxed);
            for (a, c) in DIRECTION.iter().zip(d) {
                a.store(c.to_bits(), Ordering::Relaxed);
            }
        }
        None => {
            TAG.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// What the sky flares' placement has been.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    /// `live` or `tag`: what the latest submit used.
    pub source: &'static str,
    pub live_submits: u64,
    pub tag_submits: u64,
    /// The lights the last live submit turned.
    pub moved: u32,
    /// The direction the last live submit placed them at.
    pub direction: [f32; 3],
}

pub fn report() -> Report {
    Report {
        source: if LAST_LIVE.load(Ordering::Relaxed) { "live" } else { "tag" },
        live_submits: LIVE.load(Ordering::Relaxed),
        tag_submits: TAG.load(Ordering::Relaxed),
        moved: MOVED.load(Ordering::Relaxed),
        direction: [0, 1, 2].map(|i| f32::from_bits(DIRECTION[i].load(Ordering::Relaxed))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_the_latest_sun_and_keeps_the_live_direction() {
        note(Some([0.0, 1.0, 0.0]), 2);
        let r = report();
        assert_eq!((r.source, r.moved, r.direction), ("live", 2, [0.0, 1.0, 0.0]));
        note(None, 0);
        assert_eq!(report().source, "tag");
        assert!(report().live_submits >= 1 && report().tag_submits >= 1);
    }
}
