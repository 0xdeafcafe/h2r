//! The intro movie holds the main menu back, as retail's loading loop does
//! (docs/platform/bink-hle/bink-hle.md, "Intro hold").
//!
//! Retail starts `intro_60` and then loads the main menu's map in the
//! loading loop `0x163890`. The loop activates the map only after the movie
//! ends or a button skips it (`0x163a70`..`0x163ae2`), so the menu's UI
//! update, and with it the music controller (`0x147ac0` calling `0x235b9c`),
//! does not run under the movie. But the loop reaches that wait only when
//! the map's cache status (`0x213f10`, asked at `0x1638a6`) is not yet 3
//! (resident) or 4 (copy done): with either it returns at once
//! (`0x1638b0`, `0x1638b9`). Retail's `mainmenu.map` is always copied at
//! boot, so the check never meets a ready map there. Ours keeps the slots
//! across launches (`map-copy.keep`), so the map is resident at the first
//! call and the menu ran, music included, under the intro.
//!
//! The answer to that one call is 2 (queued) while a movie is live or the
//! intro is pending: the loop takes retail's copy path, whose own wait
//! holds the map until the movie ends. Every later status call is the
//! real one.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hooks::{BuildError, Builder, Flow, Manifest};

pub const FEATURE: &str = "intro-hold";
/// Where the loading loop's first status call returns (`0x1638a6`, 5 bytes).
pub const LOOP_ENTRY_RETURN: u32 = 0x0016_38ab;
/// The intro-pending byte `0x12b690` sets and the intro start clears.
pub const INTRO_PENDING: u32 = 0x0054_7f28;
/// Status 2: queued, the loop's copy path.
const QUEUED: u32 = 2;

/// The status the loop's entry check is answered with: `Some(2)` for a
/// resident or copied map (3 or 4) while a movie is live or the intro is
/// pending.
pub fn held_status(status: u32, movie_live: bool, intro_pending: bool) -> Option<u32> {
    (matches!(status, 3 | 4) && (movie_live || intro_pending)).then_some(QUEUED)
}

pub struct IntroHold;

impl hooks::Feature for IntroHold {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "Hold the main menu, and its music, until the intro movie ends",
        )
        .doc("docs/platform/bink-hle/bink-hle.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        let entry = Arc::new(AtomicBool::new(false));
        let armed = Arc::clone(&entry);
        b.raw().before(
            &guest_layout::points::MAP_STATUS,
            "note the loading loop's entry check",
            move |c| {
                let ret = c.ctx.runtime().memory().u32(c.cpu.esp)?;
                armed.store(ret == LOOP_ENTRY_RETURN, Ordering::Relaxed);
                Ok(Flow::Continue)
            },
        );
        b.raw().after(
            &guest_layout::points::MAP_STATUS,
            "answer the entry check queued under the intro",
            move |c| {
                if !entry.swap(false, Ordering::Relaxed) {
                    return Ok(());
                }
                let m = c.ctx.runtime().memory();
                let live = m.u32(bink_hle::addr::ST_BINK)? != 0
                    && m.u8(bink_hle::addr::ST_ACTIVE)? != 0;
                let pending = m.u8(INTRO_PENDING)? != 0;
                if let Some(status) = held_status(c.cpu.eax, live, pending) {
                    c.cpu.eax = status;
                }
                Ok(())
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ready_map_is_queued_while_the_intro_is_live_or_pending() {
        for status in [3, 4] {
            assert_eq!(held_status(status, true, false), Some(2));
            assert_eq!(held_status(status, false, true), Some(2));
            assert_eq!(held_status(status, false, false), None);
        }
    }

    #[test]
    fn a_map_still_copying_keeps_its_own_status() {
        for status in [0, 1, 2] {
            assert_eq!(held_status(status, true, true), None);
        }
    }
}
