//! The frame step's own copy of the sim's Rust-owned tables
//! (docs/rewrites/sim-bridge/sim-render-split.md, "The frame reads its own tables").
//!
//! The frame reads the object pool and the players, which the sim owns in
//! Rust (guest memory's copies are not kept). A frame that reads the sim's
//! tables while the tick changes them cannot run beside the tick, so the
//! frame reads a [`FrameWorld`]: tables filled once, at the `RENDER_FRAME`
//! entry ([`FrameWorld::fill`]), that nothing else writes. The frame's
//! readers (`render_bridge::sim_view`) reach it through [`with_tables`],
//! [`with_objects`] and [`with_players`] and never name `sim_bridge::world`
//! (`render_bridge::frame_world_ratchet`).
//!
//! The fill is the serial frame's import: the arena is read into the sim's
//! tables as the last tick left them and the frame's poses are built, which
//! is what the frame did before it had a `FrameWorld`; the copy is taken
//! after. A reader outside a frame step (a menu frame, a test) finds no
//! installed `FrameWorld` and reads the sim's tables under their locks, as
//! every reader did; [`live_reads`] counts those.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use guest_layout::entry::{Cx, EntryError};
use sim_objects::ObjectTable;
use sim_players::PlayersState;

/// The tables a frame reads, as they stood at its entry.
pub struct FrameWorld {
    pub objects: ObjectTable,
    pub players: PlayersState,
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<FrameWorld>>> = const { RefCell::new(None) };
}

static LIVE_READS: AtomicU64 = AtomicU64::new(0);

/// Reads of the sim's tables by a frame reader that found no [`FrameWorld`]
/// installed on its thread.
pub fn live_reads() -> u64 {
    LIVE_READS.load(Ordering::Relaxed)
}

/// What [`FrameWorld::install`] returns: the frame's world stays the thread's
/// until this drops.
pub struct Installed {
    prior: Option<Arc<FrameWorld>>,
}

impl Drop for Installed {
    fn drop(&mut self) {
        CURRENT.with(|c| *c.borrow_mut() = self.prior.take());
    }
}

impl FrameWorld {
    /// The frame's entry, first half: the arena's objects and players come into
    /// the sim's tables through the tick's watched import seam, and the poses
    /// the guest dirtied since the tick's end are built
    /// (`docs/rewrites/sim-bridge/sim-render-split.md`, "2. Node matrices").
    /// The second half is [`Self::copy_of_live`], which the frame ledger times
    /// as `frame_copy`.
    pub async fn import(cx: &Cx) -> Result<(), EntryError> {
        let objects = crate::world::objects();
        cx.write(|m| crate::world::import_frame_tables(m, &objects));
        crate::tick::build_frame_poses(cx, &objects).await?;
        Ok(())
    }

    /// The sim's tables as they stand, copied.
    pub fn copy_of_live() -> Self {
        let objects = crate::world::lock_objects(&crate::world::objects()).frame_copy();
        let players = crate::world::with_players(PlayersState::frame_copy);
        Self { objects, players }
    }

    /// [`Self::copy_of_live`] as the frame's `frame_copy` step
    /// (`engine::frame_ledger`), so the copy's cost is a row of its own.
    pub fn copy_timed() -> Arc<Self> {
        let _t = engine::frame_ledger::time(engine::frame_ledger::Step::FrameCopy);
        Arc::new(Self::copy_of_live())
    }

    /// Makes this the world the thread's frame readers see, until the
    /// returned guard drops.
    pub fn install(self: &Arc<Self>) -> Installed {
        let prior = CURRENT.with(|c| c.borrow_mut().replace(Arc::clone(self)));
        Installed { prior }
    }
}

/// The sim's process tables hold `objects` and `players`: a tick's change,
/// for a test of what a frame sees of it.
#[doc(hidden)]
pub fn put_live_for_test(objects: ObjectTable, players: PlayersState) {
    *crate::world::lock_objects(&crate::world::objects()) = objects;
    *crate::world::lock(&crate::world::WORLD).get_mut::<PlayersState>() = players;
}

fn current() -> Option<Arc<FrameWorld>> {
    CURRENT.with(|c| c.borrow().clone())
}

/// The world installed on this thread, if any: a frame step hands it to
/// the render thread with the sealed scene, so what the render thread
/// plans reads the same tables the frame step read
/// (docs/rewrites/frame-scene/frame-scene.md, "6.1 Object planning on the
/// render thread").
pub fn installed() -> Option<Arc<FrameWorld>> {
    current()
}

fn live_read() {
    LIVE_READS.fetch_add(1, Ordering::Relaxed);
}

/// Runs `f` over the frame's objects and players: the installed
/// [`FrameWorld`]'s, else the sim's under their locks (world first, then
/// the table, the order a tick's seams take them in).
pub fn with_tables<R>(f: impl FnOnce(&ObjectTable, &PlayersState) -> R) -> R {
    if let Some(w) = current() {
        return f(&w.objects, &w.players);
    }
    live_read();
    let world = crate::world::lock(&crate::world::WORLD);
    let shared = crate::world::objects();
    let objects = crate::world::lock_objects(&shared);
    f(&objects, world.get::<PlayersState>())
}

/// Runs `f` over the frame's objects ([`with_tables`]).
pub fn with_objects<R>(f: impl FnOnce(&ObjectTable) -> R) -> R {
    if let Some(w) = current() {
        return f(&w.objects);
    }
    live_read();
    f(&crate::world::lock_objects(&crate::world::objects()))
}

/// Runs `f` over the frame's players ([`with_tables`]).
pub fn with_players<R>(f: impl FnOnce(&PlayersState) -> R) -> R {
    if let Some(w) = current() {
        return f(&w.players);
    }
    live_read();
    crate::world::with_players(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_holds_what_the_save_holds() {
        let mut table = ObjectTable::default();
        for i in 0..40u32 {
            let record = sim_objects::ObjectRecord {
                flags: i as u8,
                kind: 1,
                cluster: 0,
                body_size: 3,
                body_addr: 0x1000 + 16 * i,
                body: vec![i as u8; 3],
            };
            table.alloc(record).expect("a free slot");
        }
        let copy = table.frame_copy();
        assert_eq!(copy.section_hash(), table.section_hash());
        assert_eq!(copy.encode(), table.encode());
        let players = PlayersState::default();
        assert_eq!(players.frame_copy().section_hash(), players.section_hash());
    }

    #[test]
    fn the_copy_is_charged_to_the_frame_copy_row() {
        use engine::frame_ledger::{Step, begin_frame, rows};
        begin_frame(0);
        let _ = FrameWorld::copy_timed();
        begin_frame(0);
        assert!(
            rows().step(Step::FrameCopy) > 0,
            "the closed frame holds the copy's time"
        );
    }

    #[test]
    fn an_installed_world_shows_the_copy_and_dropping_it_shows_the_sims() {
        // The process's tables are shared by this crate's tests, so the
        // test reads only what it has put there, by count.
        let before = crate::world::lock_objects(&crate::world::objects()).len();
        let world = Arc::new(FrameWorld::copy_of_live());
        let guard = world.install();
        let reads = live_reads();
        assert_eq!(with_objects(|t| t.len()), before);
        assert_eq!(live_reads(), reads, "an installed world is not a live read");
        assert!(installed().is_some_and(|w| Arc::ptr_eq(&w, &world)), "the installed world is handed on");
        drop(guard);
        assert!(installed().is_none());
        with_objects(|_| ());
        assert_eq!(
            live_reads(),
            reads + 1,
            "no world installed reads the sim's table"
        );
    }
}
