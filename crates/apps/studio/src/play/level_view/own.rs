//! The level drawn by ick itself (docs/apps/studio/level-view.md, "Who
//! draws"): on ick's own device, into a texture of the pane's own pixels, by
//! the camera of the very frame it is shown in.
//!
//! ```text
//!  a UI frame ─> its camera, its pane ─> Own::frame ─> submitted ─> the same UI frame shows it
//!  the calls ─────────────> Shared ─────────┘
//!  reading, decoding, compiling, first frames: level_view's threads
//! ```
//!
//! What it draws with may panic: that is caught here, and the level is
//! drawn again from the start.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ::level_view::desk::{Desk, Seen};
use ::level_view::level::Level;
use ::level_view::state::Shared;
use ::level_view::wire::Status;

use super::pace::Pace;
use crate::play::picture::Picture;

/// A frame of the level that held the window longer than this is named in
/// the log, the first of each level.
const SLOW: Duration = Duration::from_millis(50);

pub(super) struct Own {
    pub shared: Arc<Shared>,
    pub ctx: gfx::GfxContext,
    /// None once it broke.
    desk: Option<Desk>,
    broke: Option<String>,
    pace: Pace,
    /// What the last frame was drawn from.
    from: Option<Seen>,
    /// When it was drawn.
    at: Option<Instant>,
    slow_said: bool,
}

impl std::fmt::Debug for Own {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Own").field("broke", &self.broke).finish_non_exhaustive()
    }
}

impl Own {
    /// Returns at once: the renderer is made on a thread of its own.
    pub fn start(ctx: gfx::GfxContext) -> Self {
        let shared = Arc::new(Shared::default());
        let desk = Desk::new(Arc::clone(&shared), Box::new(Level::new(ctx.clone(), Arc::clone(&shared))));
        Self::with(ctx, shared, desk)
    }

    pub(super) fn with(ctx: gfx::GfxContext, shared: Arc<Shared>, desk: Desk) -> Self {
        Self { shared, ctx, desk: Some(desk), broke: None, pace: Pace::default(), from: None, at: None, slow_said: false }
    }

    /// Why it draws no more.
    pub fn broke(&self) -> Option<&String> {
        self.broke.as_ref()
    }

    pub fn status(&self) -> Status {
        self.shared.status()
    }

    /// The last frame is through a headset's lenses.
    pub fn is_through_lenses(&self) -> bool {
        self.from.as_ref().is_some_and(|from| !from.eyes.is_empty())
    }

    /// How long drawing the last frame held the window.
    pub fn took(&self) -> Option<Duration> {
        self.at?;
        self.desk.as_ref().map(Desk::took)
    }

    /// Has the window draw on while the picture does with nothing asked for.
    pub fn keep_drawing(&self) {
        let Some(desk) = self.desk.as_ref().filter(|desk| desk.goes_on()) else { return };
        if desk.only_drifts() {
            crate::perf::keep_slow();
        } else {
            crate::perf::keep_animating("level");
        }
    }

    /// Follows what was asked for and what was read. With `draws` it is
    /// drawn from `seen` too, when that changes the picture, into `picture`.
    pub fn frame(&mut self, seen: Seen, draws: bool, picture: &mut Picture, now: Instant) {
        let Some(mut desk) = self.desk.take() else { return };
        // A frame that is not drawn looks from nowhere new.
        let seen = self.from.clone().filter(|_| !draws).unwrap_or(seen);
        self.shared.framed(seen.pose);
        let shared = Arc::clone(&self.shared);
        // What is half done goes with the desk.
        let done = catch_unwind(AssertUnwindSafe(|| {
            desk.follow(shared.wanted(), Some(seen.clone()), now);
            let new = draws && desk.draw(now);
            desk.say(now);
            new
        }));
        match done {
            Ok(new) => {
                if new && let Some(frame) = desk.frame() {
                    picture.take_own(frame, &self.ctx, now);
                    (self.from, self.at) = (Some(seen), Some(now));
                    if desk.took() >= SLOW && !std::mem::replace(&mut self.slow_said, true) {
                        eprintln!("studio: a frame of the level held the window for {} ms", desk.took().as_millis());
                    }
                }
                self.desk = Some(desk);
            }
            Err(panic) => {
                self.broke = Some(words(panic.as_ref()));
                let_go(desk);
            }
        }
    }

    /// `seen` as large as this frame is drawn: smaller while the camera of a
    /// heavy level moves ([`Pace`]).
    pub fn paced(&mut self, seen: Seen, now: Instant) -> Seen {
        let moves = self.from.as_ref().is_some_and(|from| from.pose != seen.pose);
        let side = self.pace.side(moves, now);
        let of = |v: u32| ((v as f32 * side).round() as u32).max(1);
        Seen { size: (of(seen.size.0), of(seen.size.1)), ..seen }
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        self.shared.end();
        if let Some(desk) = self.desk.take() {
            let_go(desk);
        }
    }
}

/// Lets go of a level's textures where the window does not wait for it, and
/// where another panic of theirs goes no further.
fn let_go(desk: Desk) {
    let drops = move || drop(catch_unwind(AssertUnwindSafe(|| drop(desk))));
    if let Err(e) = std::thread::Builder::new().name("h2studio-level-end".into()).spawn(drops) {
        eprintln!("studio: a thread to let go of a level: {e}");
    }
}

fn words(panic: &(dyn std::any::Any + Send)) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    text.or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_else(|| "it gave no reason".into())
}
