//! The runner's real [`Source`] (docs/apps/studio/playtest.md, "The real
//! source"): a headless `h2 sim batch` child of the open map, run from the
//! files the runner wrote.
//!
//! A playtest is headless on purpose. Studio's World is the game's one
//! picture and a launched game owns it; a batch of bot matches at many
//! times real speed would have to replace that game, so they run in `h2 sim`
//! processes with no window, beside it. The game in the World is never
//! touched.
//!
//! The child plays the map by name from the disc and the data root (the
//! bots' mesh is made there by the sim itself, `bots_nav::ensure`). What the
//! open document has unsaved is not in it, so [`SimSource::prepare`] refuses
//! until the edits are saved. Each match leaves its `runs/<id>/spatial.bin`
//! and `report.json`; [`SimSource::poll`] hands a match over once both are
//! whole.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use sim_bench::bounce::BounceReport;
use sim_bench::spatial::{self, Trace};

use super::playtest::{Batch, Built, Died, Finished, JobId, Outcome, SUPERBOUNCE, Source, Versions, alone};
use crate::App;
use host_shell::process::Tree;

/// What the open project gave the run.
struct Prepared {
    map: String,
}

/// A batch started and not yet ended.
struct Running {
    batch: Batch,
    child: Child,
    tree: Tree,
    seen: BTreeSet<JobId>,
    started: Instant,
    log: PathBuf,
}

/// `h2 sim batch` on the open map.
pub struct SimSource {
    h2: PathBuf,
    disc: PathBuf,
    data: PathBuf,
    root: PathBuf,
    prepared: Option<Prepared>,
    running: Option<Running>,
    /// The most memory a match of this session has said it held.
    held: Option<u64>,
}

impl SimSource {
    /// The source for the open project, or why there is none: no `h2`
    /// beside the editor, no disc.
    pub fn open(app: &App) -> Result<SimSource, String> {
        let h2 = crate::play::launch::find_h2(None).ok_or(
            "no h2 binary: build it beside the editor (cargo build --release -p cli --bin h2), or install it",
        )?;
        let disc = app.play_disc()
            .ok_or("the sim needs the disc: open its image or its extracted maps folder, or set H2_DISC")?;
        Ok(SimSource {
            h2,
            disc,
            data: app.data_root(),
            // One folder a session: a run's id restarts at r1.
            root: agent_proto::cache_dir()
                .join("studio")
                .join("playtest")
                .join(std::process::id().to_string()),
            prepared: None,
            running: None,
            held: None,
        })
    }

    fn stop(&mut self) {
        if let Some(mut r) = self.running.take() {
            // The child and the matches it started.
            r.tree.stop(&mut r.child);
            let _ = r.child.wait();
        }
    }
}

/// Where the matches of this session open their sockets. Not beside the
/// games', which are offered for pairing.
fn sockets() -> PathBuf {
    agent_proto::cache_dir().join("matches").join(std::process::id().to_string())
}

impl Drop for SimSource {
    fn drop(&mut self) {
        self.stop();
        // Only when nothing is left in it.
        let _ = std::fs::remove_dir(sockets());
    }
}

/// The directory a sim run is written to: `<map>[-<game type>]-s<seed>`,
/// with `-swapped` on a second leg (`sim_bench::config`, "Run").
pub fn run_id(map: &str, job: &JobId) -> String {
    let map = sim_bench::config::safe(map);
    let mut id = if alone(&job.game_type) {
        format!("{map}-s{}", job.seed)
    } else {
        format!("{map}-{}-s{}", job.game_type, job.seed)
    };
    if job.swapped {
        id.push_str("-swapped");
    }
    id
}

/// The film a match leaves when it is asked to, and the file that names the
/// socket it answers on while it is played (`h2 sim batch`'s
/// `H2_SIM_FILMS` and `H2_SIM_SOCKETS`).
pub const FILM: &str = "match.h2film";
pub const SOCKET: &str = "socket";

/// Where `h2 sim batch` puts what the match `job` of the run at `dir` leaves.
pub fn run_dir(dir: &Path, map: &str, job: &JobId) -> PathBuf {
    dir.join("results").join("runs").join(run_id(map, job))
}

/// What a run directory holds when its match is over.
enum Ended {
    /// Not yet, or a file being written.
    No,
    Yes(Box<Trace>, Option<BounceReport>, Option<Outcome>),
    Failed(String, &'static str),
}

/// The match of `dir`: its trace and report whole, or why not.
fn read_run(dir: &Path, bounce: bool) -> Ended {
    let (trace, report) = (dir.join(spatial::FILE_NAME), dir.join("report.json"));
    let (Ok(report_bytes), true) = (std::fs::read(&report), trace.is_file()) else {
        return Ended::No;
    };
    // A file being written reads short: try again at the next poll.
    let Ok(trace) = Trace::read(&trace) else {
        return Ended::No;
    };
    let Ok(report) = serde_json::from_slice::<serde_json::Value>(&report_bytes) else {
        return Ended::No;
    };
    // The trace alone is a result: a report that says no more is no failure.
    let outcome = Outcome::read(&report).ok();
    if !bounce {
        return Ended::Yes(Box::new(trace), None, outcome);
    }
    match report.get("bounce").cloned().map(serde_json::from_value) {
        Some(Ok(b)) => Ended::Yes(Box::new(trace), Some(b), outcome),
        Some(Err(e)) => Ended::Failed(format!("the report's bounce block: {e}"), "bounce block"),
        None => Ended::Failed("the match's report has no bounce block".into(), "bounce block"),
    }
}

/// How far a match got, by what its directory holds.
fn how_far(dir: &Path) -> &'static str {
    if !dir.is_dir() {
        "not started"
    } else if !dir.join(spatial::FILE_NAME).is_file() {
        "playing"
    } else if Trace::read(&dir.join(spatial::FILE_NAME)).is_err() {
        "writing"
    } else {
        "report"
    }
}

/// Where a match died: its directory, trial, last traced tick and how far
/// it got.
fn died_at(dir: &Path, job: &JobId, wall_s: f32, phase: &str, outcome: String) -> Died {
    let tick = Trace::read(&dir.join(spatial::FILE_NAME))
        .ok()
        .and_then(|t| t.events.last().map(|e| e.tick()));
    Died {
        run: dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        trial: Died::trial_name(job),
        tick,
        phase: phase.to_owned(),
        outcome,
        wall_s,
    }
}

/// The last lines of a log, for a failure.
fn tail(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().rev().take(6).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join(" | ")
}

impl Source for SimSource {
    fn prepare(&mut self, app: &mut App) -> Result<(), String> {
        let map = app
            .session
            .map_name()
            .ok_or("open a map to playtest it")?
            .to_owned();
        if app.session.is_dirty() {
            return Err(format!(
                "{map} has unsaved edits and the sim plays the saved map: save it first"
            ));
        }
        self.prepared = Some(Prepared { map });
        Ok(())
    }

    fn dir(&self) -> PathBuf {
        self.root.clone()
    }

    fn versions(&self) -> Versions {
        let stamp = std::fs::metadata(&self.h2)
            .ok()
            .and_then(|m| {
                let age = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
                Some(format!("{}:{}", age.as_secs(), m.len()))
            })
            .unwrap_or_default();
        Versions {
            bots: format!("trace {}", spatial::VERSION),
            image: format!("{} {stamp}", self.h2.display()),
        }
    }

    /// As many as the machine has room for now (`play::room::matches`).
    fn parallel(&self) -> usize {
        crate::play::room::matches(&host_shell::machine(), self.held)
    }

    fn build(&mut self) -> Result<Built, String> {
        let p = self
            .prepared
            .as_ref()
            .ok_or("no map was read for the run (prepare)")?;
        Ok(Built {
            key: p.map.clone(),
            map: p.map.clone(),
        })
    }

    /// The sim makes the bots' mesh for the map itself when a match starts.
    fn nav(&mut self, _build: &str) -> Result<(), String> {
        Ok(())
    }

    fn start(&mut self, batch: &Batch) -> Result<(), String> {
        self.stop();
        let results = batch.dir.join("results");
        let _ = std::fs::remove_dir_all(&results);
        let log = batch.dir.join("batch.log");
        let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let program = crate::play::running_copy::of(&self.h2).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(program);
        cmd.arg("sim")
            .arg("batch")
            .arg(&batch.batch_file)
            .arg("--disc")
            .arg(&self.disc)
            .arg("--data")
            .arg(&self.data)
            .arg("--parallel")
            .arg(batch.parallel.to_string())
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        // An `h2` that knows neither plays the matches all the same.
        let map = self.prepared.as_ref().map_or("", |p| p.map.as_str());
        let films: Vec<String> = batch.films.iter().map(|job| run_id(map, job)).collect();
        cmd.env("H2_SIM_FILMS", films.join(","));
        cmd.env("H2_SIM_SOCKETS", sockets());
        crate::play::room::politely(&mut cmd);
        let (child, tree) = Tree::spawn(&mut cmd)
            .map_err(|e| format!("starting {}: {e}", self.h2.display()))?;
        self.running = Some(Running {
            batch: batch.clone(),
            child,
            tree,
            seen: BTreeSet::new(),
            started: Instant::now(),
            log,
        });
        Ok(())
    }

    fn poll(&mut self) -> Vec<Finished> {
        let (Some(map), Some(r)) = (
            self.prepared.as_ref().map(|p| p.map.clone()),
            self.running.as_mut(),
        ) else {
            return Vec::new();
        };
        // The batch ended before this look: what is not whole now never will be.
        let exited = r.child.try_wait().ok().flatten();
        let mut out = Vec::new();
        for job in &r.batch.jobs {
            if r.seen.contains(job) {
                continue;
            }
            let dir = run_dir(&r.batch.dir, &map, job);
            let wall_s = r.started.elapsed().as_secs_f32();
            let mut died = None;
            let ended = match read_run(&dir, job.game_type == SUPERBOUNCE) {
                Ended::Yes(t, b, o) => Some((Ok(*t), b, o)),
                Ended::Failed(why, phase) => {
                    died = Some(died_at(&dir, job, wall_s, phase, why.clone()));
                    Some((Err(why), None, None))
                }
                Ended::No => exited.map(|status| {
                    let why = format!(
                        "no result ({status}): {}",
                        [tail(&dir.join("log.txt")), tail(&r.log)]
                            .into_iter()
                            .find(|t| !t.is_empty())
                            .unwrap_or_default()
                    );
                    died = Some(died_at(&dir, job, wall_s, how_far(&dir), status.to_string()));
                    (Err(why), None, None)
                }),
            };
            if let Some((trace, bounce, outcome)) = ended {
                r.seen.insert(job.clone());
                self.held = self.held.max(outcome.as_ref().and_then(Outcome::footprint));
                out.push(Finished {
                    job: job.clone(),
                    wall_s,
                    trace,
                    bounce,
                    outcome,
                    died,
                });
            }
        }
        if r.seen.len() >= r.batch.jobs.len() || exited.is_some() {
            self.running = None;
        }
        out
    }

    fn cancel(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(g: &str, seed: u64, swapped: bool) -> JobId {
        JobId {
            game_type: g.into(),
            seed,
            swapped,
        }
    }

    #[test]
    fn run_ids_are_the_batchs_own() {
        assert_eq!(run_id("lockout", &job("slayer", 3, false)), "lockout-slayer-s3");
        assert_eq!(run_id("lockout", &job("ctf", 1, true)), "lockout-ctf-s1-swapped");
        assert_eq!(run_id("lockout", &job(SUPERBOUNCE, 2, false)), "lockout-s2");
        assert_eq!(run_id("lockout", &job(crate::app::playtest::SCRIPT, 2, false)), "lockout-s2");
        assert_eq!(run_id("a b", &job("slayer", 1, false)), "a_b-slayer-s1");
    }

    #[test]
    fn a_run_is_over_when_its_trace_and_report_are_whole() {
        let dir = std::env::temp_dir().join(format!("h2-playtest-sim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(matches!(read_run(&dir, false), Ended::No));
        // A trace being written is not one yet.
        std::fs::write(dir.join(spatial::FILE_NAME), b"H2SP").unwrap();
        std::fs::write(dir.join("report.json"), b"{}").unwrap();
        assert!(matches!(read_run(&dir, false), Ended::No));
        Trace::default().write(&dir.join(spatial::FILE_NAME)).unwrap();
        assert!(matches!(read_run(&dir, false), Ended::Yes(_, None, None)));
        // A superbounce match needs its bounce block.
        assert!(matches!(read_run(&dir, true), Ended::Failed(..)));
        std::fs::write(
            dir.join("report.json"),
            br#"{"bounce":{"format":"h2-sim-bounce/1","totals":{"attempts":3,"primes":0,"primes_read":0,"practice_bounces":0,"bounced_tries":2,"bounce_rate":0.5,"chain_bounces":2,"best_chain":1,"bounced_deaths":0},"players":[],"sites":[]}}"#,
        )
        .unwrap();
        match read_run(&dir, true) {
            Ended::Yes(_, Some(b), None) => assert_eq!(b.totals.bounced_tries, 2),
            _ => panic!("the bounce block reads"),
        }
        std::fs::write(dir.join("report.json"), crate::app::playtest::fake::report().to_string()).unwrap();
        assert!(matches!(read_run(&dir, false), Ended::Yes(_, None, Some(o)) if o.score() == "25 to 18"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
