//! The main view's effects update (docs/rewrites/native-render/objects/native-particles.md, "The
//! per-view update"): what the guest's visibility pass `0x00040e90` does
//! for the effects at `0x00040f18`..`0x00040f2a`, which the native views
//! no longer run. Without it no effect is prepared for the frame and no
//! particle system reaches its per-view update `0x00174420`, so the
//! particle walk `0x00175610` is never entered and nothing is published for
//! the particle stage.
//!
//! A stop (a system the selection does not read) is a gap, logged once;
//! the systems after it are not updated this view.

use std::sync::atomic::{AtomicU64, Ordering};

use engine::render::light_gather::first_person_effects::{self as fx, Stop};
use guest_layout::entry::{Cx, EntryError};

static VIEWS: AtomicU64 = AtomicU64::new(0);
static UPDATES: AtomicU64 = AtomicU64::new(0);
static STOPPED: AtomicU64 = AtomicU64::new(0);
static SYSTEMS: AtomicU64 = AtomicU64::new(0);
static UNSEEN: AtomicU64 = AtomicU64::new(0);

/// Updates the effects for the view being drawn, after its visibility has
/// marked the clusters.
pub(super) async fn update(cx: &Cx) -> Result<(), EntryError> {
    VIEWS.fetch_add(1, Ordering::Relaxed);
    match fx::main_view(cx, cx.entry().esp).await {
        Ok(walked) => {
            SYSTEMS.fetch_add(u64::from(walked.systems), Ordering::Relaxed);
            UNSEEN.fetch_add(u64::from(walked.unseen), Ordering::Relaxed);
            UPDATES.fetch_add(u64::from(walked.updates), Ordering::Relaxed);
            Ok(())
        }
        Err(Stop::Entry(e)) => Err(e),
        Err(Stop::Refused(why)) => {
            STOPPED.fetch_add(1, Ordering::Relaxed);
            crate::gap::once(format_args!("one_frame: effects update: {why:?}"));
            Ok(())
        }
    }
}

/// `render.scene`: views whose effects were updated
/// (`scene_effect_views`), the active particle systems their selection
/// walked (`scene_effect_systems`) and of those the ones its cluster test
/// passed by (`scene_effect_unseen`), particle systems given their per-view
/// update (`scene_effect_system_updates`) and views that stopped at a
/// system they do not read (`scene_effect_stopped`).
pub fn counters() -> Vec<(String, u64)> {
    [
        ("scene_effect_views", &VIEWS),
        ("scene_effect_systems", &SYSTEMS),
        ("scene_effect_unseen", &UNSEEN),
        ("scene_effect_system_updates", &UPDATES),
        ("scene_effect_stopped", &STOPPED),
    ]
    .into_iter()
    .map(|(name, n)| (name.to_owned(), n.load(Ordering::Relaxed)))
    .collect()
}
