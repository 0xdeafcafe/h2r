//! Four answers to one question: each asked for its own way, checked as it
//! comes, and asked for once more when it does not pass.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use join_pieces::{APPROACHES, Join, Made, Ticked};

use super::sides::{Looked, Side, Thing};
use super::picture_off;
use crate::ai::{AiError, budget};
use crate::app::App;
use crate::app::rush_session::new_session_id;
use crate::asset_maker::references::{Media, Origin, Send as Press, access};
use crate::assistant::conversation::{Choice, Way};
use crate::assistant::once::{Once, Over};
use crate::assistant::wire::Message;

/// How many are asked for.
pub(crate) const TURNS: usize = APPROACHES.len();
/// How many are asked for at once. A model on this computer does one.
const AT_ONCE: usize = 2;
/// The most letters of what a person asks for.
const WORDS: usize = 4000;
/// What they are in the ledger.
const KIND: &str = "join";

/// What is asked for.
#[derive(Clone, Debug, Default)]
pub(crate) struct Asked {
    pub sides: [Side; 2],
    pub words: String,
    /// The rows that go with it.
    pub ticked: Ticked,
    /// The view, as a PNG.
    pub picture: Option<Vec<u8>>,
    /// None for the one new conversations are with.
    pub choice: Option<Choice>,
    /// Go on past the month's limit.
    pub confirm: bool,
}

/// How one of the four stands.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Turn {
    Waiting,
    Making,
    In(Box<Made>),
    /// Why there is none.
    Not(String),
    Stopped,
}

impl Turn {
    fn is_open(&self) -> bool {
        matches!(self, Turn::Waiting | Turn::Making)
    }
}

/// Four, under way or in.
pub(crate) struct Run {
    pub id: u64,
    pub looked: Arc<Looked>,
    pub choice: Choice,
    /// What went along: of what was asked for, what the choice can be given.
    pub ticked: Ticked,
    pub turns: [Turn; TURNS],
    stop: Arc<AtomicBool>,
    came: Receiver<(usize, Turn)>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Run {
    pub fn is_working(&self) -> bool {
        self.turns.iter().any(Turn::is_open)
    }

    pub(super) fn poll(&mut self) {
        loop {
            match self.came.try_recv() {
                // One that was stopped stays so.
                Ok((n, turn)) if self.turns[n].is_open() => self.turns[n] = turn,
                Ok(_) => {}
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    for turn in self.turns.iter_mut().filter(|t| t.is_open()) {
                        *turn = Turn::Not("It ended before it answered".into());
                    }
                    return;
                }
            }
        }
    }

    pub(super) fn stop(&mut self) {
        // What came before the press is in.
        self.poll();
        self.stop.store(true, Ordering::Relaxed);
        for turn in self.turns.iter_mut().filter(|t| t.is_open()) {
            *turn = Turn::Stopped;
        }
    }
}

/// The picture as a file, for as long as somebody reads it.
struct Shot(PathBuf);

impl Shot {
    fn new(data: &Path, png: &[u8]) -> Result<Shot, String> {
        let dir = data.join("studio").join("join");
        let at = dir.join(format!("view-{}.png", new_session_id()));
        std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&at, png)).map_err(|e| format!("{}: {e}", at.display()))?;
        Ok(Shot(at))
    }
}

impl Drop for Shot {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What the threads that ask share.
struct Work {
    once: Once,
    looked: Arc<Looked>,
    words: String,
    ticked: Ticked,
    shot: Option<Shot>,
    next: AtomicUsize,
    stop: Arc<AtomicBool>,
    /// Where the ledger is, and what an answer costs.
    root: PathBuf,
    usd: f64,
    run: u64,
}

impl Work {
    fn run(&self, tx: &Sender<(usize, Turn)>) {
        loop {
            let n = self.next.fetch_add(1, Ordering::Relaxed);
            if n >= TURNS || self.stop.load(Ordering::Relaxed) {
                return;
            }
            let say = |turn: Turn| {
                let _ = tx.send((n, turn));
                crate::app::new_map::wake();
            };
            say(Turn::Making);
            say(self.one(n));
        }
    }

    fn one(&self, n: usize) -> Turn {
        let join = &self.looked.join;
        let answers = Cell::new(0);
        let check = |text: &str| {
            answers.set(answers.get() + 1);
            join.read(text, &self.ticked)
        };
        let mut message = Message::text(join.question(&self.words, n, &self.ticked));
        message.pictures = self.shot.iter().map(|s| s.0.clone()).collect();
        let went = self.once.ask(&message, check, Join::again, &self.stop);
        self.count(answers.get(), &went);
        match went {
            Ok(made) => Turn::In(Box::new(made)),
            Err(Over::Stopped) => Turn::Stopped,
            Err(Over::Failed(why)) => Turn::Not(why),
        }
    }

    /// Puts what it cost in the ledger, the retry too. One that was stopped
    /// may have been paid for.
    fn count(&self, answers: u32, went: &Result<Made, Over>) {
        let asked = if *went == Err(Over::Stopped) { answers + 1 } else { answers };
        for _ in 0..asked {
            let entry = budget::Entry {
                t: budget::now(),
                day: budget::today(),
                provider: self.once.choice.id().to_owned(),
                kind: KIND.to_owned(),
                usd: self.usd,
                job: self.run,
            };
            let _ = budget::record(&self.root, &entry);
        }
    }
}

fn kept_here(why: &str) -> AiError {
    AiError::DiscUpload(why.trim_start_matches("ai.disc_upload: ").to_owned())
}

/// Whether what goes along may, on `press`. The sizes in the question are
/// those of the edges, so the sides are asked about whichever rows are
/// ticked.
fn may_go(things: &[Arc<Thing>; 2], picture: Option<&[u8]>, press: Press) -> Result<(), AiError> {
    for thing in things {
        access(thing.origin, &[], Media::JoinPoints, press).map_err(kept_here)?;
    }
    if let Some(png) = picture {
        // It shows the map, and what of a disc's stands in it.
        access(Origin::Disc, png, Media::Picture, press).map_err(kept_here)?;
    }
    Ok(())
}

impl App {
    /// Make, pressed by a person in the Join window: the one way anything of
    /// a disc goes along.
    #[cfg_attr(not(test), allow(dead_code, reason = "the window of it calls this"))]
    pub(crate) fn join_make_window(&mut self, asked: Asked) -> Result<u64, AiError> {
        self.join_make(asked, Press::WindowJoin)
    }

    /// The same for a tool. It is refused when a side is of a disc.
    pub(crate) fn join_make_api(&mut self, asked: Asked) -> Result<u64, AiError> {
        self.join_make(asked, Press::Api)
    }

    fn join_make(&mut self, asked: Asked, press: Press) -> Result<u64, AiError> {
        self.poll_join();
        if self.join_run().is_some_and(Run::is_working) {
            return Err(AiError::BadRequest("Four are being made. Stop them first".into()));
        }
        if asked.words.chars().count() > WORDS {
            return Err(AiError::BadRequest(format!("Say it in {WORDS} letters or fewer")));
        }
        self.assistant_open();
        self.ai.default_root(self.data_root().join("ai"));
        let choice = asked.choice.unwrap_or_else(|| self.assistant.settings().choice);
        let looked = self.join_looked(&asked.sides).map_err(|why| AiError::BadRequest(why.to_string()))?;
        let picture = asked.picture.filter(|_| asked.ticked.picture && picture_off(choice).is_none());
        let ticked = Ticked { picture: picture.is_some(), ..asked.ticked };
        may_go(&looked.things, picture.as_deref(), press)?;

        let root = self.ai.root();
        let price = budget::price(choice.runs.id(), KIND, "key").unwrap_or(0.0);
        // A sign-in of the owner's own is paid for already.
        let usd = if self.is_keyed(choice) { price } else { 0.0 };
        budget::gate(&root, choice.id(), usd * TURNS as f64, asked.confirm, &budget::today())?;

        let once = self.once(choice, looked.join.schema(&ticked)).map_err(AiError::Failed)?;
        let shot = picture.map(|png| Shot::new(&self.data_root(), &png)).transpose().map_err(AiError::Failed)?;
        self.join.runs += 1;
        let id = self.join.runs;
        let stop = Arc::new(AtomicBool::new(false));
        let work = Arc::new(Work {
            once,
            looked: looked.clone(),
            words: asked.words,
            ticked,
            shot,
            next: AtomicUsize::new(0),
            stop: stop.clone(),
            root,
            usd,
            run: id,
        });
        let (tx, came) = mpsc::channel();
        let at_once = if choice.way == Way::Ollama { 1 } else { AT_ONCE };
        for _ in 0..at_once {
            let (work, tx) = (work.clone(), tx.clone());
            let asks = move || work.run(&tx);
            std::thread::Builder::new().name("join".into()).spawn(asks).map_err(|e| AiError::Failed(e.to_string()))?;
        }
        let turns = std::array::from_fn(|_| Turn::Waiting);
        self.join.run = Some(Run { id, looked, choice, ticked, turns, stop, came });
        Ok(id)
    }
}
