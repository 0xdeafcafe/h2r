//! A session's builds made in another place (docs/apps/web-runtime/web-forge.md,
//! "The builds of a session"): the browser's game has one thread and no disc
//! to build from, so **Rebuild map**, **Build AI ground**, **Test waves** and
//! **Generate nav** are asked of the page, which answers frames later.
//!
//! One build is under way at a time, as the editor has one file job. The
//! editor's work for it is the same as natively, and is run from the start
//! each time an answer has come ([`run`]): a step whose answer is not here
//! asks for it and stops with [`WAITING`]. The builders are
//! [`super::ground`]'s and [`super::nav`]'s, put in by [`install`].
//!
//! The map a build makes stays with the host, which hands it to the reload
//! (`super::reload::Reloader`): it is not written and not held here.
use std::collections::BTreeMap;
use std::mem::{Discriminant, discriminant};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use background::Flow;
use bots::cache::MapData;
use forge::jobs::{Made, Work};
use forge::{BlockKind, GroundBuilder, GroundClass, GroundRecipe, GroundReport, NavBuilder, NavReport};
use forge_doc::ForgeDoc;

/// What a step stops with when it has asked and has no answer. The player
/// never sees it.
const WAITING: &str = "The build is being made.";

/// How often a build looks for its answer.
const LOOK: Duration = Duration::from_millis(100);

/// An answer to a [`Work`], with the mesh of a nav generation.
type Answer = (Made, Option<MapData>);

/// The build under way.
struct State {
    /// Its number; 0 before the first.
    job: u64,
    /// What it asks, until the host takes it.
    ask: Option<Work>,
    /// The kind of work it waits for an answer to.
    waits: Option<Discriminant<Work>>,
    /// The answers so far: a build asks each kind once.
    answers: Vec<(Discriminant<Work>, Result<Answer, String>)>,
    /// What the host says it is doing, until the editor shows it.
    doing: Option<String>,
}

impl State {
    const fn new(job: u64) -> Self {
        Self { job, ask: None, waits: None, answers: Vec::new(), doing: None }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new(0));
static INSTALLED: AtomicBool = AtomicBool::new(false);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The builds are the host's from here on: it takes each ask ([`take_ask`])
/// and answers it ([`answered`]).
pub fn install() {
    INSTALLED.store(true, Ordering::Release);
    super::ground::install(Box::new(Ground));
    super::nav::install(Box::new(Nav));
}

#[cfg(test)]
fn uninstall() {
    INSTALLED.store(false, Ordering::Release);
    super::ground::uninstall();
    super::nav::uninstall();
    let mut state = state();
    // The number goes on, so a build a test left ends.
    *state = State::new(state.job + 1);
}

/// Whether the builds are the host's.
pub fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

/// What the build under way asks next, with its number.
pub fn take_ask() -> Option<(u64, Work)> {
    let mut state = state();
    let work = state.ask.take()?;
    Some((state.job, work))
}

/// The host is at `doing` for build `job`.
pub fn says(job: u64, doing: &str) {
    let mut state = state();
    if state.job == job {
        state.doing = Some(doing.to_owned());
    }
}

/// What the host says it is doing, once.
pub(super) fn doing() -> Option<String> {
    if !installed() {
        return None;
    }
    state().doing.take()
}

/// The host's answer for build `job`: what it made, or the sentence that says
/// why not. False when that build is no longer the one under way.
pub fn answered(job: u64, answer: Result<Made, String>, mesh: Option<MapData>) -> bool {
    let mut state = state();
    if state.job != job {
        return false;
    }
    let Some(kind) = state.waits.take() else {
        return false;
    };
    state.answers.push((kind, answer.map(|made| (made, mesh))));
    true
}

/// The answer to `work` when it is here; else it is asked for and the step
/// stops.
fn ask(work: Work) -> Result<Answer, String> {
    let mut state = state();
    let kind = discriminant(&work);
    if let Some((_, answer)) = state.answers.iter().find(|(of, _)| *of == kind) {
        return answer.clone();
    }
    state.waits = Some(kind);
    state.ask = Some(work);
    Err(WAITING.into())
}

/// Runs `work` until its answers are all here, and sends what it ends with.
/// A build started after it takes its place, and this one ends.
pub(super) fn run<T: Send + 'static>(
    mut work: impl FnMut() -> Result<T, String> + Send + 'static,
    done: mpsc::SyncSender<Result<T, String>>,
) -> std::io::Result<()> {
    let job = {
        let mut state = state();
        *state = State::new(state.job + 1);
        state.job
    };
    background::every("forge-build", LOOK, move || {
        let (now, waits) = {
            let state = state();
            (state.job, state.waits.is_some())
        };
        if now != job {
            return Flow::Stop;
        }
        if waits {
            return Flow::Continue;
        }
        match work() {
            Err(why) if why == WAITING => Flow::Continue,
            // The editor may be gone, and its session with it.
            ended => {
                let _ = done.try_send(ended);
                Flow::Stop
            }
        }
    })
}

fn document(doc: &ForgeDoc) -> Result<String, String> {
    doc.canonical_json().map_err(|e| e.to_string())
}

const OTHER: &str = "The build answered something else.";

/// The play copy of `doc`, which the host keeps.
pub(super) fn copy(doc: &ForgeDoc) -> Result<(), String> {
    match ask(Work::Copy { document: document(doc)? })? {
        (Made::Copy, _) => Ok(()),
        _ => Err(OTHER.into()),
    }
}

struct Ground;

impl GroundBuilder for Ground {
    fn recipe(&self) -> GroundRecipe {
        GroundRecipe { kit_version: ::firefight::KIT_VERSION, home: 0, probe: false, classes: Vec::new() }
    }

    fn classes(&mut self, names: &[String]) -> Result<Vec<GroundClass>, String> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        match ask(Work::Donors { classes: names.to_vec() })? {
            (Made::Donors { classes }, _) => Ok(classes.into_iter().map(GroundClass::from).collect()),
            _ => Err(OTHER.into()),
        }
    }

    fn build(&mut self, play: &ForgeDoc) -> Result<GroundReport, String> {
        match ask(Work::Ground { document: document(play)? })? {
            (Made::Ground { report }, _) => Ok(report),
            _ => Err(OTHER.into()),
        }
    }
}

struct Nav;

impl NavBuilder for Nav {
    fn generate(&mut self, play: &ForgeDoc, base_counts: &BTreeMap<BlockKind, u32>) -> Result<NavReport, String> {
        let base = base_counts.iter().map(|(block, &count)| (block.name().to_owned(), count)).collect();
        match ask(Work::Nav { document: document(play)?, base })? {
            (Made::Nav { report }, Some(mesh)) => {
                super::nav::stage(&play.base.map, mesh);
                Ok(report)
            }
            _ => Err(OTHER.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge_glue::ground::TEST_GUARD;
    use forge::jobs::Donor;
    use forge_doc::{MapRef, Sha256};

    /// Lets the builds of a test have the state to themselves.
    fn alone() -> MutexGuard<'static, ()> {
        let guard = TEST_GUARD.lock().unwrap_or_else(|e| e.into_inner());
        uninstall();
        guard
    }

    fn wait_for_ask() -> (u64, Work) {
        for _ in 0..200 {
            if let Some(ask) = take_ask() {
                return ask;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("nothing was asked");
    }

    fn donors(names: &[String]) -> Result<Vec<GroundClass>, String> {
        Ground.classes(names)
    }

    #[test]
    fn a_build_asks_in_steps_and_ends_with_the_last_answer() {
        let _alone = alone();
        let names = ["grunt".to_owned()];
        let (send, recv) = mpsc::sync_channel(1);
        run(move || {
            let classes = donors(&names)?;
            match ask(Work::Copy { document: classes[0].donor.map.clone() })? {
                (Made::Copy, _) => Ok(classes.len()),
                _ => Err(OTHER.into()),
            }
        }, send).unwrap();

        let (job, work) = wait_for_ask();
        assert_eq!(work, Work::Donors { classes: vec!["grunt".into()] });
        says(job, "Finding the enemies");
        let donor = MapRef { map: "03a_oldmombasa".into(), sha256: Sha256::of(b"a level") };
        assert!(!answered(job + 1, Ok(Made::Copy), None), "another build's answer is not this one's");
        assert!(answered(job, Ok(Made::Donors { classes: vec![Donor { name: "grunt".into(), donor }] }), None));

        let (job, work) = wait_for_ask();
        assert_eq!(work, Work::Copy { document: "03a_oldmombasa".into() });
        assert!(answered(job, Ok(Made::Copy), None));
        assert_eq!(recv.recv_timeout(Duration::from_secs(5)).unwrap(), Ok(1));
        uninstall();
    }

    #[test]
    fn a_build_that_fails_ends_with_the_hosts_sentence() {
        let _alone = alone();
        let (send, recv) = mpsc::sync_channel::<Result<(), String>>(1);
        run(|| ask(Work::Copy { document: "{}".into() }).map(drop), send).unwrap();
        let (job, _) = wait_for_ask();
        assert!(answered(job, Err("The disc has no lockout.".into()), None));
        assert_eq!(recv.recv_timeout(Duration::from_secs(5)).unwrap(), Err("The disc has no lockout.".into()));
        assert!(!answered(job, Ok(Made::Copy), None), "it is answered once");
        uninstall();
    }
}
