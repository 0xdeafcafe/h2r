//! Where a level is drawn before anyone sees it: a thread of its own, so
//! that what a first frame costs (the renderer, the sun's shadow maps, the
//! programs that compile as they are met) is never paid by the frame on show
//! (docs/apps/studio/level-view.md, "The order of the pictures").
//!
//! ```text
//!  a new world ─> its own copy, without what is on show ─> frames nobody sees
//!                                                               │ clear
//!  the level on show <── the world and the easel it was drawn on ┘
//!          └── the last easel and all it drew ─> let go of here
//! ```

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use level_picture::LevelPicture;
use scenario_edit::render::lock;

use super::{Loaded, SharedBodies, SharedGround, Warming};
use crate::bodies::Bodies;
use crate::ground::Ground;
use crate::opaque::Opaque;
use crate::state::{DEFAULT_SIZE, Shared, Wanted};

/// Between the frames nobody sees: the graphics chip is the frame on show's.
const BETWEEN: Duration = Duration::from_millis(50);

/// What a level is drawn on. It goes on show with the level first drawn on
/// it, for the renderer keeps that level's shadow maps and textures.
pub(super) struct Easel {
    /// The camera's and the left eye's, and the right eye's.
    pub pictures: [LevelPicture; 2],
    /// Makes each picture of what the renderer drew.
    pub opaque: Opaque,
}

impl Easel {
    fn new(ctx: &gfx::GfxContext) -> Self {
        let started = Instant::now();
        let mut pictures: [LevelPicture; 2] = Default::default();
        pictures[0].prepare(ctx, [DEFAULT_SIZE.0, DEFAULT_SIZE.1]);
        let opaque = Opaque::new(&ctx.device);
        eprintln!("level-view: the renderer: {} ms", started.elapsed().as_millis());
        Self { pictures, opaque }
    }

    fn unseen(&mut self, unseen: bool) {
        self.pictures.iter_mut().for_each(|p| p.out_of_sight(unseen));
    }
}

/// A world to draw until it can be shown. The same `token` again is the same
/// world with more of its layers.
struct Job {
    token: u64,
    loaded: Loaded,
    whole: bool,
}

/// What the thread says.
pub(super) enum Word {
    /// World `token` can go on show, on the easel it was drawn on.
    Ready { token: u64, drawn: Loaded, easel: Easel, took: Duration },
    /// The renderer of the single structures' pictures.
    Postcard(LevelPicture),
    /// Drawing panicked, with this.
    Broke(Box<dyn Any + Send>),
}

#[derive(Default)]
struct Slot {
    job: Option<Job>,
    /// The job in hand is not wanted any more.
    stop: bool,
    /// The newest camera, look and edits to draw with.
    wanted: Option<Wanted>,
    /// The last easel, and what was drawn on it.
    back: Vec<(Option<Easel>, Loaded)>,
    /// No other world is on its way: a second easel is only memory.
    rest: bool,
    postcard: bool,
    end: bool,
}

type Shelf = Arc<(Mutex<Slot>, Condvar)>;

/// The thread, as the level on show has it. It ends with this.
pub(super) struct Backstage {
    shelf: Shelf,
    words: mpsc::Receiver<Word>,
}

impl Backstage {
    pub fn new(ctx: gfx::GfxContext, shared: Arc<Shared>) -> Self {
        let shelf = Shelf::default();
        let (say, words) = mpsc::channel();
        let (own, broke) = (Arc::clone(&shelf), say.clone());
        let started = std::thread::Builder::new().name("level-view backstage".into()).spawn(move || {
            background::load_current();
            let told = Arc::clone(&shared);
            // What it holds may be half done, and goes with the panic.
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| run(&ctx, &shared, &own, &say))) {
                let _ = say.send(Word::Broke(panic));
                told.poke();
            }
        });
        if let Err(e) = started {
            let _ = broke.send(Word::Broke(Box::new(format!("starting the level's second thread: {e}"))));
        }
        Self { shelf, words }
    }

    fn put(&self, with: impl FnOnce(&mut Slot)) {
        with(&mut lock(&self.shelf.0));
        self.shelf.1.notify_all();
    }

    /// Draws `loaded` until it can be shown, in place of any other.
    pub fn warm(&self, token: u64, loaded: Loaded, whole: bool) {
        self.put(|s| {
            s.job = Some(Job { token, loaded, whole });
            (s.stop, s.rest) = (false, false);
        });
    }

    /// The camera, the look and the edits to draw it with.
    pub fn look(&self, wanted: &Wanted) {
        self.put(|s| s.wanted = Some(wanted.clone()));
    }

    /// What it draws is not wanted any more.
    pub fn stop(&self) {
        self.put(|s| (s.job, s.stop, s.rest) = (None, true, false));
    }

    /// Lets go of a level and of the easel it was drawn on, here and not in
    /// the frame that has another.
    pub fn take_back(&self, easel: Option<Easel>, loaded: Loaded) {
        self.put(|s| {
            s.back.push((easel, loaded));
            s.rest = false;
        });
    }

    /// Nothing more comes for the level on show.
    pub fn rest(&self) {
        self.put(|s| s.rest = true);
    }

    /// Asks for [`Word::Postcard`].
    pub fn make_postcard(&self) {
        self.put(|s| s.postcard = true);
    }

    pub fn word(&self) -> Option<Word> {
        self.words.try_recv().ok()
    }
}

impl Drop for Backstage {
    fn drop(&mut self) {
        self.put(|s| s.end = true);
    }
}

fn run(ctx: &gfx::GfxContext, shared: &Arc<Shared>, shelf: &Shelf, say: &mpsc::Sender<Word>) {
    // Before the first level, which does not wait for it then.
    let mut spare = Some(Easel::new(ctx));
    // The ground and a run's bodies are the frame's on show.
    let ground: SharedGround = Arc::new(Mutex::new(Ground::new(Arc::clone(shared))));
    let bodies: SharedBodies = Arc::new(Mutex::new(Bodies::new(ctx.clone(), Arc::clone(shared))));
    let mut hand: Option<(Job, Warming)> = None;
    let mut wanted: Option<Wanted> = None;
    loop {
        let (back, new, rest, postcard) = {
            let mut slot = lock(&shelf.0);
            if hand.is_some() {
                slot = shelf.1.wait_timeout(slot, BETWEEN).unwrap_or_else(|e| e.into_inner()).0;
            }
            while hand.is_none()
                && slot.job.is_none()
                && slot.back.is_empty()
                && !(slot.end || slot.postcard || slot.rest && spare.is_some())
            {
                slot = shelf.1.wait(slot).unwrap_or_else(|e| e.into_inner());
            }
            if slot.end {
                return;
            }
            if std::mem::take(&mut slot.stop) {
                hand = None;
            }
            if let Some(newer) = slot.wanted.take() {
                wanted = Some(Wanted { ground: None, bodies: None, ..newer });
            }
            (
                std::mem::take(&mut slot.back),
                slot.job.take(),
                slot.rest,
                std::mem::take(&mut slot.postcard),
            )
        };
        for (easel, loaded) in back {
            drop(loaded);
            if let Some(mut easel) = easel {
                easel.pictures.iter_mut().for_each(LevelPicture::level_changed);
                spare = Some(easel);
            }
        }
        if postcard {
            let mut picture = LevelPicture::default();
            picture.prepare(ctx, [192, 108]);
            let _ = say.send(Word::Postcard(picture));
            shared.poke();
        }
        if let Some(mut job) = new {
            let mut warming = Warming::default();
            if let Some((before, so_far)) = hand.take().filter(|(before, _)| before.token == job.token) {
                job.loaded.carry(&before.loaded);
                warming = Warming { clear: None, ..so_far };
            }
            hand = Some((job, warming));
        }
        let (Some((job, warming)), Some(wanted)) = (&mut hand, &wanted) else {
            if rest && hand.is_none() {
                spare = None;
            }
            continue;
        };
        let easel = spare.get_or_insert_with(|| Easel::new(ctx));
        easel.unseen(true);
        let started = Instant::now();
        job.loaded.paint(&ctx.queue, &wanted.images);
        if job.loaded.draw(ctx, &mut easel.pictures, &ground, &bodies, wanted).is_none() {
            // The level's own view is still worked out.
            continue;
        }
        let since = warming.since.unwrap_or(started);
        let queued = if wanted.look.view.draws_world() {
            gfx::compile::Compiler::global().queued()
        } else {
            0
        };
        // A sketch is worth showing with what it has.
        if !warming.drew(Instant::now(), queued) && job.whole {
            continue;
        }
        if let (Some((job, _)), Some(mut easel)) = (hand.take(), spare.take()) {
            easel.unseen(false);
            let _ = say.send(Word::Ready { token: job.token, drawn: job.loaded, easel, took: since.elapsed() });
            shared.poke();
        }
    }
}
