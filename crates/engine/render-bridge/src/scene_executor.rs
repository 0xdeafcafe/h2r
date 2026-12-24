//! The scene executor: the frame step's own host thread, `scene`, running
//! guest code on a [`SecondExecutor`] against a copy-on-write view of guest
//! RAM taken when the tick ends (docs/runtime/second-executor.md, "The scene
//! thread"; docs/engine/sim-bridge/sim-render-split.md, "The scene
//! thread").
//!
//! The game thread [launches](SceneThread::launch) a frame: it checks the
//! thread is idle (never waits for it), freezes guest RAM into the
//! executor's view and hands the executor and the CPU at the frame's entry
//! to the thread. The thread runs the one call there and hands both back;
//! the game thread [polls](SceneThread::poll) for it, or
//! [joins](SceneThread::join) at a barrier.
//!
//! What runs there: generated code, the chains made only of context-only
//! hooks, and the chains [`ALLOWED`] names, by their override name
//! ([`hooks::plan::Chain::override_name`]), so a feature joining one of
//! them changes its name and refuses it. Every other HLE override and every
//! kernel import is refused by name ([`runtime::executor::Refusal`]).
//!
//! A refusal is loud ([`Policy`]): a named gap line, the frame is not
//! published, a counter by name; the third in a session turns overlap off
//! for the session with one error line, and every frame after that is
//! serial with that reason counted. Nothing falls back to serial without a
//! reason in [`SceneThread::counters`].

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::sync::mpsc;
use std::thread::JoinHandle;
use timeline::host_clock::Instant;

use guest_layout::points::{self, Point};
use runtime::executor::{CallOutcome, ExecutorError, SecondExecutor};
use runtime::{CpuAbi, Runtime};

/// The scene thread's name.
pub const THREAD: &str = "scene";

/// Refusals in a session that turn overlap off for the rest of it.
pub const SESSION_REFUSALS: u32 = 3;

/// The chains the scene executor runs besides the context-only ones: each
/// point with the features its chain may hold. The frame step's own
/// entries; the frame census (L2) grows the list.
pub const ALLOWED: &[(&Point, &[&str])] = &[
    (&points::RENDER_GAME_VIEWS, &[crate::render_frame::ID]),
    (&points::RENDER_SIDE_VIEW, &[crate::render_frame::ID]),
];

/// The override names [`ALLOWED`] stands for.
pub fn allowed_names() -> Vec<String> {
    ALLOWED
        .iter()
        .map(|(point, features)| hooks::plan::override_name(point, features.iter().copied()))
        .collect()
}

/// Whether the scene executor runs the override `name` (a chain's
/// [`override_name`](hooks::plan::Chain::override_name)). Never a kernel
/// import: their names are not a chain's.
pub fn allows(name: &str) -> bool {
    allowed_names().iter().any(|n| n == name)
}

/// What the game thread's [`SceneThread::launch`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// The frame runs on the scene thread.
    Launched,
    /// The thread still runs an earlier frame: no fork this tick, never a
    /// wait (`scene_busy_skips`).
    Busy,
    /// This frame is serial, for the named reason (counted under it).
    Serial(String),
}

/// How a frame on the scene thread ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The call returned: the frame is published.
    Published { accesses: u64 },
    /// The call reached something the executor does not run: not published.
    Refused { name: String },
    /// The call faulted, was cancelled or panicked: not published.
    Failed { why: String },
}

/// A frame the scene thread finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// The number the game thread launched it with.
    pub frame: u64,
    pub outcome: Outcome,
    /// The CPU as the call left it.
    pub cpu: CpuAbi,
    /// Wall time on the scene thread.
    pub ns: u64,
}

/// What a refusal leads to ([`Policy::refused`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// This frame is not published; overlap stays on.
    Unpublished,
    /// This frame is not published and overlap is off for the session.
    OverlapOff,
}

/// The refusal policy (P7 in the overlap design): a refusal is a named gap
/// and an unpublished frame; [`SESSION_REFUSALS`] of them in a session turn
/// overlap off until [`reset`](Self::reset).
#[derive(Debug, Default, Clone)]
pub struct Policy {
    refusals: u32,
    off: Option<String>,
}

impl Policy {
    /// Counts a refusal of `name` and says what follows.
    pub fn refused(&mut self, name: &str) -> Verdict {
        self.refusals += 1;
        if self.off.is_some() {
            return Verdict::OverlapOff;
        }
        if self.refusals >= SESSION_REFUSALS {
            self.off = Some(format!(
                "overlap off: {SESSION_REFUSALS} refusals, the last {name}"
            ));
            return Verdict::OverlapOff;
        }
        Verdict::Unpublished
    }

    /// Why overlap is off for this session, if it is.
    pub fn off(&self) -> Option<&str> {
        self.off.as_deref()
    }

    /// Refusals this session.
    pub fn refusals(&self) -> u32 {
        self.refusals
    }

    /// A new session: overlap on, no refusals.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

struct Job {
    exec: Box<SecondExecutor>,
    cpu: CpuAbi,
    entry: u32,
    args: Vec<u32>,
    frame: u64,
}

struct Done {
    exec: Box<SecondExecutor>,
    frame: u64,
    cpu: CpuAbi,
    result: Result<CallOutcome, String>,
    refused: Option<String>,
    ns: u64,
}

/// The scene thread and its executor. The executor is on the game side
/// while the thread is idle ([`executor`](Self::executor)) and on the
/// thread while a frame runs.
pub struct SceneThread {
    idle: Option<Box<SecondExecutor>>,
    in_flight: Option<u64>,
    jobs: Option<mpsc::Sender<Job>>,
    done: mpsc::Receiver<Done>,
    thread: Option<JoinHandle<()>>,
    policy: Policy,
    counts: BTreeMap<String, u64>,
    serial: BTreeMap<String, u64>,
}

impl SceneThread {
    /// The executor over `main`'s generated code with the [`ALLOWED`]
    /// chains, and the thread `scene` at user-interactive QoS.
    pub fn spawn(main: &Runtime) -> std::io::Result<Self> {
        Self::spawn_allowing(main, |_, name| allows(name))
    }

    /// [`spawn`](Self::spawn) with another allow list (tests).
    pub fn spawn_allowing(
        main: &Runtime,
        allow: impl Fn(u32, &str) -> bool,
    ) -> std::io::Result<Self> {
        let exec = Box::new(SecondExecutor::new(main, allow));
        let (jobs, rx) = mpsc::channel::<Job>();
        let (tx, done) = mpsc::channel::<Done>();
        let thread = std::thread::Builder::new()
            .name(THREAD.into())
            .spawn(move || {
                background::raise_current();
                while let Ok(job) = rx.recv() {
                    if tx.send(run(job)).is_err() {
                        return;
                    }
                }
            })?;
        Ok(Self {
            idle: Some(exec),
            in_flight: None,
            jobs: Some(jobs),
            done,
            thread: Some(thread),
            policy: Policy::default(),
            counts: BTreeMap::new(),
            serial: BTreeMap::new(),
        })
    }

    /// Run `entry(args)` for `frame` on the scene thread, from `cpu` (the
    /// CPU at the frame's entry; its stack is the view's). Freezes `main`'s
    /// guest RAM first (it reads `main`'s guest time, which takes the
    /// kernel lock, then takes `main`'s memory guard: call it with no
    /// runtime lock held). Never waits for the thread.
    // A failed send hands the job back, so its executor returns to idle.
    #[allow(clippy::result_large_err)]
    pub fn launch(
        &mut self,
        main: &Runtime,
        cpu: CpuAbi,
        entry: u32,
        args: &[u32],
        frame: u64,
    ) -> Launch {
        if let Some(why) = self.policy.off().map(str::to_string) {
            return self.serial(why);
        }
        if self.in_flight.is_some() {
            self.count("scene_busy_skips");
            return Launch::Busy;
        }
        let Some(mut exec) = self.idle.take() else {
            return self.serial("scene: no executor".into());
        };
        let t = Instant::now();
        exec.snapshot(main);
        self.add("scene_fork_ns", t.elapsed().as_nanos() as u64);
        let job = Job {
            exec,
            cpu,
            entry,
            args: args.to_vec(),
            frame,
        };
        match self.jobs.as_ref().map(|j| j.send(job)) {
            Some(Ok(())) => {
                self.in_flight = Some(frame);
                self.count("scene_launched");
                Launch::Launched
            }
            Some(Err(mpsc::SendError(job))) => {
                self.idle = Some(job.exec);
                self.serial("scene: the thread has stopped".into())
            }
            None => unreachable!("scene: jobs close only as the thread drops"),
        }
    }

    /// Whether a frame runs on the thread.
    pub fn busy(&self) -> bool {
        self.in_flight.is_some()
    }

    /// The finished frame, if the thread has one; never waits.
    pub fn poll(&mut self) -> Option<Finished> {
        self.in_flight?;
        match self.done.try_recv() {
            Ok(d) => Some(self.settle(d)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                panic!("scene: the thread died with a frame in flight")
            }
        }
    }

    /// Wait for the frame in flight (a barrier); `None` with none.
    pub fn join(&mut self) -> Option<Finished> {
        self.in_flight?;
        let d = self
            .done
            .recv()
            .expect("scene: the thread died with a frame in flight");
        Some(self.settle(d))
    }

    /// The executor, while the thread is idle: its view and what it wrote.
    pub fn executor(&mut self) -> Option<&mut SecondExecutor> {
        self.idle.as_deref_mut()
    }

    /// The session's refusal policy.
    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// A new session (a map start): overlap on again, no refusals.
    pub fn new_session(&mut self) {
        self.policy.reset();
    }

    /// Counters: `scene_*` totals, `scene_refused:<name>` and
    /// `serial_reasons:<reason>`.
    pub fn counters(&self) -> Vec<(String, u64)> {
        let serial = self
            .serial
            .iter()
            .map(|(k, v)| (format!("serial_reasons:{k}"), *v));
        self.counts
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .chain(serial)
            .collect()
    }

    /// The count of one [`counters`](Self::counters) row, 0 if none.
    pub fn counter(&self, name: &str) -> u64 {
        self.counters()
            .into_iter()
            .find(|(k, _)| k == name)
            .map_or(0, |(_, v)| v)
    }

    fn serial(&mut self, why: String) -> Launch {
        *self.serial.entry(why.clone()).or_default() += 1;
        Launch::Serial(why)
    }

    fn count(&mut self, name: &str) {
        self.add(name, 1);
    }

    fn add(&mut self, name: &str, n: u64) {
        *self.counts.entry(name.to_string()).or_default() += n;
    }

    fn settle(&mut self, d: Done) -> Finished {
        self.idle = Some(d.exec);
        self.in_flight = None;
        self.add("scene_ns", d.ns);
        let outcome = match (d.result, d.refused) {
            (Ok(o), _) => {
                self.count("scene_published");
                Outcome::Published {
                    accesses: o.accesses,
                }
            }
            (Err(_), Some(name)) => {
                self.count("scene_refused");
                self.count(&format!("scene_refused:{name}"));
                let verdict = self.policy.refused(&name);
                if logging::once::first(format_args!("gap\0scene refused {name}")) {
                    logging::error!(
                        target: "gap",
                        "scene: the frame step reached {name}, which the scene executor does not run; frame {} is not published",
                        d.frame
                    );
                }
                if verdict == Verdict::OverlapOff && self.policy.refusals() == SESSION_REFUSALS {
                    logging::error!(
                        target: "scene",
                        "scene: {}; frames run on the game thread for the rest of the session",
                        self.policy.off().unwrap_or_default()
                    );
                }
                Outcome::Refused { name }
            }
            (Err(why), None) => {
                self.count("scene_failed");
                logging::error!(target: "scene", "scene: frame {} failed: {why}; not published", d.frame);
                Outcome::Failed { why }
            }
        };
        Finished {
            frame: d.frame,
            outcome,
            cpu: d.cpu,
            ns: d.ns,
        }
    }
}

impl Drop for SceneThread {
    fn drop(&mut self) {
        // Closing the jobs ends the thread's loop once its frame is done.
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// One frame, on the scene thread.
fn run(job: Job) -> Done {
    let Job {
        mut exec,
        mut cpu,
        entry,
        args,
        frame,
    } = job;
    let t = Instant::now();
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| exec.call(&mut cpu, entry, &args)));
    let ns = t.elapsed().as_nanos() as u64;
    let (result, refused) = match result {
        Ok(Ok(o)) => (Ok(o), None),
        Ok(Err(ExecutorError::Refused(r))) => {
            let why = ExecutorError::Refused(r.clone()).to_string();
            (Err(why), Some(r.name))
        }
        Ok(Err(e)) => (Err(e.to_string()), None),
        Err(p) => {
            let why = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "a panic".into());
            (Err(format!("panicked: {why}")), None)
        }
    };
    if result.is_err() {
        // The frame is abandoned: drop what its parked continuations hold
        // (the installed frame world) on this thread.
        exec.context().clear_continuations();
    }
    Done {
        exec,
        frame,
        cpu,
        result,
        refused,
        ns,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_refusals_in_a_session_turn_overlap_off_and_a_new_session_turns_it_on() {
        let mut p = Policy::default();
        assert_eq!(p.refused("plan:X[bots]"), Verdict::Unpublished);
        assert_eq!(p.off(), None);
        assert_eq!(p.refused("KeQuerySystemTime"), Verdict::Unpublished);
        assert_eq!(p.refused("plan:Y[theater]"), Verdict::OverlapOff);
        assert_eq!(
            p.off(),
            Some("overlap off: 3 refusals, the last plan:Y[theater]")
        );
        assert_eq!(
            p.refused("plan:X[bots]"),
            Verdict::OverlapOff,
            "off stays off"
        );
        assert_eq!(p.refusals(), 4);
        p.reset();
        assert_eq!(p.off(), None);
        assert_eq!(p.refused("plan:X[bots]"), Verdict::Unpublished);
    }

    #[test]
    fn the_allow_list_names_the_frame_steps_entries_and_no_kernel_import() {
        assert!(allows("plan:RENDER_GAME_VIEWS[render-frame]"));
        assert!(allows("plan:RENDER_SIDE_VIEW[render-frame]"));
        // Another feature in the chain changes its name.
        assert!(!allows(
            "plan:RENDER_GAME_VIEWS[render-frame,render-timing]"
        ));
        assert!(!allows("plan:RENDER_FRAME[render-frame]"));
        for import in runtime::kernel::FUNCTION_IMPORTS {
            assert!(!allows(import.name), "{}", import.name);
        }
    }
}
