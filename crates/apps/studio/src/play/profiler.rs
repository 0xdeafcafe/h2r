//! Reading the running game for the Profiler
//! (docs/apps/studio/design/profiler.md). What is read means what
//! `app::profiler` says it does.
//!
//! ```text
//!  profile.capture ── a thread ─┐
//!  profile.gpu ────── a thread ─┼─> Said ─> the pump ─> App::profiler
//!  totals, memory ─── a thread ─┘
//! ```
//!
//! Each thread has a connection of its own: a window of frames holds its
//! connection for as long as it lasts. They read only while
//! [`Profiler::wants`](crate::app::profiler::Profiler::wants) it, and end
//! some seconds after.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use agent_proto::{Endpoint, host_threads};
use perf_recording::read::{every_frame, every_gpu_frame};
use serde_json::{Value, json};

use super::Play;
use super::engine::live::Conn;
use super::link::Purpose;
use crate::app::App;
use crate::app::profiler::{Jump, Process, Reader, Said};

/// A window of frames. The frames between two windows are missed, so a
/// longer one misses fewer and answers later.
const WINDOW_MS: u64 = 500;
/// A sampled window: naming the functions takes the game most of a second.
const SAMPLED_MS: u64 = 4_000;
/// A failed read is tried again after this.
const AGAIN: Duration = Duration::from_millis(300);
/// How often a thread with nothing to read looks for something.
const REST: Duration = Duration::from_millis(50);
/// The threads end this long after the last read.
const IDLE: Duration = Duration::from_secs(5);
/// How long one frame's drawing is waited for.
const DRAWING: Duration = Duration::from_secs(4);
/// More than this in a row is told: one can be another's capture ending.
const PATIENCE: u32 = 2;

/// What the threads are asked for.
#[derive(Default)]
struct Asked {
    /// Read the game.
    on: AtomicBool,
    /// End.
    end: AtomicBool,
    /// Sample functions too.
    sample: AtomicBool,
    /// Look at one frame's drawing.
    draw: AtomicBool,
}

/// The threads of one session.
struct Threads {
    session: u64,
    asked: Arc<Asked>,
    said: Receiver<Said>,
    /// When something was last wanted.
    wanted: Instant,
}

impl Drop for Threads {
    fn drop(&mut self) {
        self.asked.end.store(true, Relaxed);
    }
}

/// [`Play`]'s part of the Profiler.
#[derive(Default)]
pub struct Profiling {
    threads: Option<Threads>,
    /// Studio's own threads at the last measure.
    studio: Option<host_threads::Snapshot>,
    /// The level renderer's process, its frames and when.
    renderer: Option<(u64, u64, Instant)>,
}

/// One thread: its connection, and what it says.
struct Line {
    endpoint: Endpoint,
    asked: Arc<Asked>,
    said: Sender<Said>,
    what: Reader,
    conn: Option<Conn>,
    /// Reads in a row that gave nothing.
    failed: u32,
}

impl Line {
    fn tell(&self, said: Said) {
        // The pump is gone: the end is on its way.
        let _ = self.said.send(said);
        crate::api::server::wake();
    }

    /// One call, connecting first if need be.
    fn call(&mut self, method: &str, params: Value, time: Duration) -> Result<Value, String> {
        let mut conn = match self.conn.take() {
            Some(conn) => conn,
            None => Conn::open(&self.endpoint)?,
        };
        conn.patience(time)?;
        let mut broken = false;
        let got = conn.call(method, params, &mut broken);
        if !broken {
            self.conn = Some(conn);
        }
        got.map_err(|e| e.message)
    }

    /// Say `got`, or why there is nothing once that has gone on.
    fn say(&mut self, got: Result<Said, String>) {
        match got {
            Ok(said) => {
                self.failed = 0;
                self.tell(said);
            }
            Err(why) => {
                self.failed += 1;
                if self.failed == PATIENCE {
                    self.tell(Said::Failed { what: self.what, why });
                }
                std::thread::sleep(AGAIN);
            }
        }
    }

    /// Run until the end is asked for, reading while it is on.
    fn run(mut self, mut read: impl FnMut(&mut Line)) {
        while !self.asked.end.load(Relaxed) {
            if self.asked.on.load(Relaxed) || (self.what == Reader::Moment && self.asked.draw.load(Relaxed)) {
                read(&mut self);
            } else {
                std::thread::sleep(REST);
            }
        }
    }

    fn frames(&mut self) {
        let sample = self.asked.sample.load(Relaxed);
        let ms = if sample { SAMPLED_MS } else { WINDOW_MS };
        let time = Duration::from_millis(ms) + if sample { Duration::from_secs(30) } else { Duration::from_secs(5) };
        let got = self.call("profile.capture", every_frame(ms, sample), time);
        if let Ok(v) = &got {
            tidy(&self.endpoint, v, "capture-");
        }
        self.say(got.map(Said::Frames));
    }

    fn gpu(&mut self) {
        let got = self.call("profile.gpu", every_gpu_frame(WINDOW_MS), Duration::from_secs(5));
        if let Ok(v) = &got {
            tidy(&self.endpoint, v, "gpu-");
        }
        self.say(got.map(Said::Gpu));
    }

    /// The totals and what the game holds, then a second of its threads,
    /// which paces it.
    fn moment(&mut self, build: &mut Option<Value>) {
        if self.asked.draw.swap(false, Relaxed) {
            let got = self.drawing();
            self.tell(match got {
                Ok(v) => Said::Drawing(v),
                Err(why) => Said::Failed { what: Reader::Drawing, why },
            });
        }
        if !self.asked.on.load(Relaxed) {
            return;
        }
        let quick = Duration::from_secs(5);
        let mut answers = Vec::new();
        let mut why = None;
        let calls = [
            ("profile.counters", json!({})),
            ("sim.ledger", json!({})),
            (agent_proto::method::HOST_MEMORY, json!({})),
            ("host.memory.gpu", json!({})),
            ("render.stats", json!({})),
            ("host.threads", json!({"window_ms": 1000})),
        ];
        for (method, params) in calls {
            // A headless game has no renderer: the rest still answers.
            match self.call(method, params, quick) {
                Ok(v) => answers.push((method, v)),
                Err(e) => why = Some(e),
            }
        }
        if build.is_none() {
            *build = self.call("game.code", json!({}), quick).ok();
        }
        answers.extend(build.clone().map(|v| ("game.code", v)));
        let paced = answers.iter().any(|(m, _)| *m == "host.threads");
        self.say(match why {
            Some(why) if answers.is_empty() => Err(why),
            _ => Ok(Said::Moment(answers)),
        });
        if !paced {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// Arm one frame and wait until the game has drawn it.
    fn drawing(&mut self) -> Result<Value, String> {
        let quick = Duration::from_secs(5);
        let mut v = self.call("render.frame", json!({"arm": true, "draws": true, "max_draws": 20_000}), quick)?;
        let end = Instant::now() + DRAWING;
        while v["armed"] != json!(false) || v["frame"].is_null() {
            if Instant::now() >= end {
                return Err("the game drew no frame: it is held, or its window is hidden".into());
            }
            std::thread::sleep(REST);
            v = self.call("render.frame", json!({}), quick)?;
        }
        Ok(v)
    }
}

/// Take away the table the game wrote for this window: one every half a
/// second fills its folder. Only of a game on this computer, and only a file
/// that is named as those are.
fn tidy(endpoint: &Endpoint, v: &Value, starts: &str) {
    let (Endpoint::Unix(_), Some(csv)) = (endpoint, v["csv"].as_str()) else { return };
    if a_window_s_table(Path::new(csv), starts) {
        let _ = std::fs::remove_file(csv);
    }
}

fn a_window_s_table(path: &Path, starts: &str) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let folder = path.parent().and_then(Path::file_name).is_some_and(|d| d == "captures");
    let number = name.strip_prefix(starts).and_then(|n| n.strip_suffix(".csv"));
    path.is_absolute() && folder && number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Threads {
    fn start(session: u64, endpoint: &Endpoint, now: Instant) -> Threads {
        let asked = Arc::new(Asked::default());
        let (tx, said) = mpsc::channel();
        for what in [Reader::Frames, Reader::Gpu, Reader::Moment] {
            let line = Line { endpoint: endpoint.clone(), asked: asked.clone(), said: tx.clone(), what, conn: None, failed: 0 };
            let work = move || match what {
                Reader::Frames => line.run(Line::frames),
                Reader::Gpu => line.run(Line::gpu),
                _ => {
                    let mut build = None;
                    line.run(|l| l.moment(&mut build));
                }
            };
            if let Err(e) = std::thread::Builder::new().name("profiler-read".into()).spawn(work) {
                let _ = tx.send(Said::Failed { what, why: format!("the read could not start: {e}") });
            }
        }
        Threads { session, asked, said, wanted: now }
    }
}

impl Play {
    /// Once a frame: the game followed, its answers taken, and what the
    /// page or a recording wants asked for.
    pub(super) fn profiler_pump(&mut self, app: &mut App, now: Instant) {
        if crate::api::tour_state::profiler_readings() {
            return;
        }
        let dir = app.data_root().join("studio").join("profiler");
        app.profiler.open_files(dir);
        let session = self.is_paired().then(|| app.pairing.resolver.current()).flatten().map(|s| (s.nonce, s.endpoint.clone()));
        app.profiler.follow(session.as_ref().map(|s| s.0));

        let on = app.profiler.wants(now) && session.is_some();
        self.profiler_threads(app, session, on, now);
        if !on {
            app.profiler.pause();
        }
        app.profiler.turn(now);
        if let Some(why) = app.profiler.files.trouble() {
            app.error(why);
        }
        #[cfg(test)]
        if app.pairing.engine_live.posed() {
            return;
        }
        if let Some(jump) = app.profiler.jump.take() {
            if self.is_paired() {
                self.call("world.object", json!({"id": jump.object}), Purpose::Profiler(jump));
            } else {
                app.info("No game is running: its objects went with it");
            }
        }
        if app.profiler.wants(now) && app.profiler.beside_due(now) {
            self.profiler_beside(app, now);
        }
    }

    fn profiler_threads(&mut self, app: &mut App, session: Option<(u64, Endpoint)>, on: bool, now: Instant) {
        let slot = &mut self.profiling.threads;
        let key = session.as_ref().map(|s| s.0);
        slot.take_if(|t| Some(t.session) != key);
        let draw = app.profiler.take_drawing_ask();
        if let Some((nonce, endpoint)) = &session
            && (on || draw)
        {
            let t = slot.get_or_insert_with(|| Threads::start(*nonce, endpoint, now));
            t.wanted = now;
            t.asked.sample.store(app.profiler.sampling(), Relaxed);
            if draw {
                t.asked.draw.store(true, Relaxed);
            }
        }
        let Some(t) = slot else { return };
        t.asked.on.store(on, Relaxed);
        for said in t.said.try_iter() {
            // What was under way when the strip was held is not put on it.
            if on || matches!(said, Said::Drawing(_) | Said::Failed { what: Reader::Drawing, .. }) {
                app.profiler.take(said);
            }
        }
        if now.saturating_duration_since(t.wanted) > IDLE {
            *slot = None;
        }
    }

    /// The object a costly call was given: go to it, or open its tag.
    pub(super) fn profiler_answer(&mut self, app: &mut App, jump: &Jump, result: Result<Value, agent_proto::RpcError>) {
        let found = match result {
            Ok(v) => v["object"].clone(),
            Err(e) => {
                let why = if e.code == agent_proto::code::GONE { "it is no longer in the level".to_owned() } else { e.message };
                return app.info(format!("{}: {why}", jump.object));
            }
        };
        if let Err(why) = arrive(app, jump, &found) {
            app.info(why);
        }
    }

    /// What Studio, the game and the level renderer take, once a second.
    fn profiler_beside(&mut self, app: &mut App, now: Instant) {
        // Under a test nothing but a press changes a page.
        #[cfg(test)]
        if app.no_window {
            let does = "This window. Its frames are drawn when something changes";
            app.profiler.beside = vec![Process { name: "ick", does, frame_ms: Some(10.0), fps: Some(60.0), cpu: Some(5.0), bytes: Some(200 << 20) }];
            return;
        }
        let own = crate::perf::stats(None, 0);
        let threads = host_threads::snapshot();
        let was = std::mem::replace(&mut self.profiling.studio, threads);
        let cpu = was.zip(self.profiling.studio.as_ref()).and_then(|(a, b)| host_threads::Report::between(&a, b).process_cpu_percent);
        let drawn = own.frames > 0;
        let studio = Process {
            name: "ick",
            does: "This window. Its frames are drawn when something changes",
            frame_ms: drawn.then_some(f64::from(own.mean_ms)),
            fps: own.fps.map(f64::from),
            cpu,
            bytes: mem_watch::footprint(std::process::id()),
        };

        let view = app.pairing.level_view.json(app.session.world_rev());
        let renderer = view["pid"].as_u64().zip(view["frames"].as_u64()).map(|(pid, frames)| {
            let before = self.profiling.renderer.replace((pid, frames, now)).filter(|(p, n, _)| *p == pid && *n <= frames);
            let fps = before.map(|(_, n, at)| (frames - n) as f64 / now.saturating_duration_since(at).as_secs_f64().max(0.001));
            Process {
                name: "Level renderer",
                does: "The process that draws the open level in the World",
                // Its process says neither.
                frame_ms: None,
                fps,
                cpu: None,
                bytes: u32::try_from(pid).ok().and_then(mem_watch::footprint),
            }
        });

        let live = app.profiler.live();
        let spread = live.spread();
        let game = app.profiler.paired().then(|| Process {
            name: "Game",
            does: "The game Studio is paired with",
            frame_ms: spread.map(|s| s.mean),
            fps: spread.map(|s| s.fps()),
            cpu: live.cpu,
            bytes: live.memory.last().map(|m| m.bytes),
        });
        app.profiler.beside = [game, renderer, Some(studio)].into_iter().flatten().collect();
    }
}

/// Show `object` in the World, or its tag.
fn arrive(app: &mut App, jump: &Jump, object: &Value) -> Result<(), String> {
    let called = object["tag_name"].as_str().map_or_else(|| jump.object.clone(), |n| n.rsplit(['\\', '/']).next().unwrap_or(n).to_owned());
    if jump.tag {
        let path = object["tag_name"].as_str().ok_or_else(|| format!("The game does not say what tag {called} is of"))?;
        let tag = app.tag_named(path, None).ok_or_else(|| format!("{path} is not a tag of the open level"))?;
        return app.perform(crate::app::Action::OpenDoc(crate::app::Doc::Tag(tag)), false).map(drop).map_err(|e| e.to_string());
    }
    // The mirror shows the game only over the level it plays.
    if app.pairing.shown.is_none() {
        return Err(format!("Open the level the game plays to go to {called}"));
    }
    let at = object["pos"].as_array().filter(|p| p.len() == 3).map(|p| [0, 1, 2].map(|n| p[n].as_f64().unwrap_or(0.0) as f32));
    let at = at.ok_or_else(|| format!("The game does not say where {called} is"))?;
    app.open_page("world")?;
    let camera = app.session.camera_mut();
    camera.exact = None;
    (camera.target, camera.distance) = (at, 5.0);
    app.info(format!("{called}, as the game has it"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_window_s_own_table_is_taken_away() {
        let root = std::env::current_dir().unwrap().join("cache/h2");
        let is = |p: &str| a_window_s_table(&root.join(p), "capture-");
        assert!(is("captures/capture-1766000000000.csv"));
        assert!(!is("captures/bench.csv"));
        assert!(!is("captures/capture-mine.csv"));
        assert!(!is("capture-1766000000000.csv"));
        assert!(!a_window_s_table(Path::new("captures/capture-1.csv"), "capture-"));
        assert!(!is("captures/gpu-1766000000000.csv"));
    }
}
