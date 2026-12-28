//! Studio's job forms, runners and retained output (docs/apps/studio/studio-console.md).
mod catalog;
mod h2;
mod install;
mod log;
mod task;

use std::{
    collections::VecDeque,
    sync::Arc,
    fs::{self, File},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use super::{App, problems::Problem};
pub use catalog::{BAKE_LIGHTMAPS, CATALOG, INSTALL_CONTENT, JobSpec, Param, catalog_json};
use log::Log;
pub(crate) use task::ChildJob;
use task::{Job, StudioJob};

const MAX_JOBS: usize = 50;
/// A background bake's niceness and the program that applies it (the game's rebake, `rebake_job::NICE`).
const NICE: &str = "10";
const NICE_BIN: &str = "/usr/bin/nice";

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

struct Entry {
    id: u64,
    spec: &'static JobSpec,
    /// What it was started with, to start it again.
    params: Value,
    started: u64,
    /// When it stopped running, milliseconds; 0 while it runs.
    ended: u64,
    path: PathBuf,
    log: Log,
    state: &'static str,
    task: Option<Box<dyn Job>>,
    stopping: bool,
    tour_progress: Option<f32>,
}

/// A job that failed: Home offers to start it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub id: u64,
    /// The last line of its log, for [`Jobs::reveal`].
    pub seq: u64,
    pub label: &'static str,
    pub reason: String,
}

impl Entry {
    fn summary(&self) -> Value {
        let failed = self.state == "failed";
        json!({"id":self.id,"key":self.spec.key,"label":self.spec.label,"started_at":self.started,"ended_at":self.ended,
            "log_path":self.path,"state":self.state,"last_seq":self.log.ring.last,
            "reason":failed.then(|| self.log.reason()).flatten()})
    }

    fn poll(&mut self, app: &mut App) {
        let Some(task) = &mut self.task else { return };
        let outcome = task.poll(app, &mut self.log);
        self.log.flush();
        let end = match (&self.log.disk_error, outcome) {
            (Some(_), _) => "failed",
            (None, Ok(None)) => return,
            (None, _) if self.stopping => "stopped",
            (None, Ok(Some(()))) => "success",
            (None, Err(e)) => {
                self.log.line("system", format!("error: {e}"));
                "failed"
            }
        };
        self.task = None;
        // A finished job may have written a package (`app::package_set`).
        app.packages_changed();
        self.log.line("system", end.into());
        self.log.flush();
        self.ended = now_ms();
        self.state = if self.log.disk_error.is_some() {
            "failed"
        } else {
            end
        };
    }
}

#[derive(Default)]
pub struct Jobs {
    entries: VecDeque<Entry>,
    last_id: u64,
    /// A Problems row opened by the user: bring this console line into view.
    pub reveal: Option<(u64, u64)>,
    /// A running task picked in the footer (`app::activity::Task::key`):
    /// the Output pane shows it (its job, or its row under Running).
    pub focus: Option<String>,
    refresh_findings: bool,
    #[cfg(test)]
    program: Option<PathBuf>,
    /// Tests run fake programs that answer no `--help`; one that wants the
    /// check turns it on.
    #[cfg(test)]
    verify_help: bool,
}

pub(crate) use log::BakePage;

impl Jobs {
    /// Put a recorded row in the job list without creating a job task.
    pub(crate) fn tour_entry(
        &mut self,
        dir: &Path,
        key: &str,
        state: &'static str,
        line: &str,
        progress: Option<f32>,
    ) -> Result<(), String> {
        let spec = CATALOG.iter().find(|spec| spec.key == key).ok_or("Unknown stand-in job")?;
        let started = now_ms();
        let (path, file) = self.open_log(dir, started)?;
        let mut log = Log::new(file);
        log.line("stdout", line.to_owned());
        log.flush();
        self.entries.push_back(Entry {
            id: self.last_id,
            spec,
            params: json!({"stand_in": true, "row": self.last_id}),
            started,
            ended: if state == "running" { 0 } else { started + 1 },
            path,
            log,
            state,
            task: None,
            stopping: false,
            tour_progress: progress,
        });
        Ok(())
    }

    pub(crate) fn bake_pages(&self, id: u64) -> impl DoubleEndedIterator<Item = &BakePage> {
        self.entries.iter().find(|e| e.id == id).into_iter()
            .flat_map(|e| &e.log.ring.lines).filter_map(|line| line.page.as_ref())
    }

    #[cfg(test)]
    pub fn set_program(&mut self, path: PathBuf) {
        self.program = Some(path);
    }

    #[cfg(test)]
    pub fn verify_help(&mut self) {
        self.verify_help = true;
    }

    fn checks_help(&self) -> bool {
        #[cfg(test)]
        return self.verify_help;
        #[cfg(not(test))]
        true
    }

    /// The `h2` the child jobs run, with the dangling links passed over.
    fn program(&self) -> Result<h2::Program, String> {
        #[cfg(test)]
        if let Some(path) = &self.program {
            return Ok(h2::Program { path: path.clone(), skipped: Vec::new() });
        }
        crate::play::launch::locate_h2_from(None, std::env::current_exe().ok().as_deref())
            .map(|f| h2::Program { path: f.path, skipped: f.skipped })
            .ok_or_else(|| "cannot find the h2 executable".into())
    }

    /// What job `id` is, as the catalogue calls it.
    pub(super) fn key_of(&self, id: u64) -> Option<&'static str> {
        self.entries.iter().find(|e| e.id == id).map(|e| e.spec.key)
    }

    /// Whether job `id` ended well. None while it runs, and when it was
    /// stopped.
    pub(super) fn went(&self, id: u64) -> Option<bool> {
        match self.entries.iter().find(|e| e.id == id)?.state {
            "success" => Some(true),
            "failed" => Some(false),
            _ => None,
        }
    }

    /// The path of job `id`'s log file.
    pub fn log_path(&self, id: u64) -> Option<&Path> {
        self.entries.iter().find(|e| e.id == id).map(|e| e.path.as_path())
    }

    /// The running jobs, oldest first: id, label, when it started (ms)
    /// and the last line its own output printed (`app::activity`).
    pub fn running(&self) -> impl Iterator<Item = (u64, &'static str, u64, Option<&str>)> {
        self.entries.iter().filter(|e| e.state == "running").map(|e| {
            let last = e.log.ring.lines.iter().rev().find(|l| l.stream != "system").map(|l| l.text.as_str());
            (e.id, e.spec.label, e.started, last)
        })
    }

    pub(crate) fn tour_progress(&self, id: u64) -> Option<f32> {
        self.entries.iter().find(|job| job.id == id)?.tour_progress
    }

    pub fn list(&self) -> Value {
        Value::Array(self.entries.iter().map(Entry::summary).collect())
    }

    /// The jobs that failed and were not started again since, the newest
    /// first.
    pub fn failed(&self) -> Vec<Failed> {
        let again = |e: &Entry| self.entries.iter().any(|later| later.id > e.id && later.spec.key == e.spec.key && later.params == e.params);
        let failed = self.entries.iter().rev().filter(|e| e.state == "failed" && !again(e));
        failed.map(|e| Failed { id: e.id, seq: e.log.ring.last, label: e.spec.label, reason: e.log.reason().unwrap_or_default().to_owned() }).collect()
    }

    pub fn log(&self, id: u64, after: u64) -> Result<Value, String> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| format!("unknown job {id}"))?;
        Ok(entry.log.ring.json(after))
    }

    /// The original diagnostic and up to 15 following lines from its saved log.
    pub fn saved_context(&self, id: u64, seq: u64) -> Result<Vec<Value>, String> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| format!("unknown job {id}"))?;
        let file = File::open(&entry.path).map_err(|e| format!("{}: {e}", entry.path.display()))?;
        entry.log.saved_context(file, seq)
    }

    pub fn stop(&mut self, id: u64) -> Result<(), String> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| format!("unknown job {id}"))?;
        if !entry.stopping
            && let Some(task) = &mut entry.task
        {
            task.stop()?;
            entry.stopping = true;
        }
        Ok(())
    }

    fn problem_rows(&self) -> Vec<Problem> {
        self.entries
            .iter()
            .flat_map(|entry| {
                entry.log.diagnostics.iter().map(move |d| Problem {
                    source: "build",
                    area: "jobs".into(),
                    code: format!("job.{}.{}", entry.id, d.seq),
                    severity: d.severity,
                    message: d.text.clone(),
                    target: format!("{} #{}", entry.spec.label, entry.id),
                    path: Some(entry.path.display().to_string()),
                    asset: None,
                    tool: None,
                    field: None,
                    at: None,
                })
            })
            .collect()
    }

    fn open_log(&mut self, dir: &Path, at: u64) -> Result<(PathBuf, File), String> {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        loop {
            self.last_id += 1;
            let path = dir.join(format!(
                "{at}-{}-{}.jsonl",
                std::process::id(),
                self.last_id
            ));
            match File::create_new(&path) {
                Ok(file) => return Ok((path, file)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Start job `id` again, with what it was started with.
    pub fn job_again(&mut self, id: u64) -> Result<u64, String> {
        let entry = self.jobs.entries.iter().find(|e| e.id == id).ok_or_else(|| format!("unknown job {id}"))?;
        if entry.params["stand_in"] == true {
            return Err("The job is a stand-in".into());
        }
        let (key, params) = (entry.spec.key, entry.params.clone());
        self.start_job(key, &params)
    }

    pub fn start_job(&mut self, key: &str, params: &Value) -> Result<u64, String> {
        self.start_job_from(key, params, false)
    }

    /// Only a press on the asset's Model page can grant this use of its pictures.
    pub(super) fn start_asset_model_in_window(&mut self, params: &Value) -> Result<u64, String> {
        self.start_job_from("asset-model", params, true)
    }

    fn start_job_from(&mut self, key: &str, params: &Value, window: bool) -> Result<u64, String> {
        let spec = CATALOG
            .iter()
            .find(|spec| spec.key == key)
            .ok_or_else(|| format!("unknown job {key}"))?;
        spec.validate(params)?;
        if key == BAKE_LIGHTMAPS {
            // Only a level made in ick bakes, whoever starts the job
            // (docs/apps/studio/light-bake-background.md, "Which maps bake").
            let map = params["map"].as_str().ok_or("a lightmap bake names its map")?;
            self.light_bake_verdict(map)?;
        }
        let victim = if self.jobs.entries.len() == MAX_JOBS {
            Some(
                self.jobs
                    .entries
                    .iter()
                    .position(|e| e.task.is_none())
                    .ok_or_else(|| format!("all {MAX_JOBS} jobs are running"))?,
            )
        } else {
            None
        };
        let started = now_ms();
        let data = self.data_root();
        let (path, file) = self.jobs.open_log(&data.join("jobs"), started)?;
        let mut log = Log::new(file);
        let task: Result<Box<dyn Job>, String> = match spec.action {
            catalog::Action::Child(prefix) => {
                let mut words = spec.words(prefix, params);
                if key == BAKE_LIGHTMAPS {
                    words.push("--page-progress".into());
                }
                if key == "build-project" {
                    words.push("--repo".into());
                    words.push(self.tags_root().to_string_lossy().into_owned());
                }
                // The bake writes `<data>/lightmaps`, the data root the
                // paired game reads (`lighting.reload`).
                if key == "build-project" || key == BAKE_LIGHTMAPS {
                    words.push("--data".into());
                    words.push(data.to_string_lossy().into_owned());
                }
                // Only `h2 lighting`'s commands: its help lists them (`HELP` in
                // `cmd-live/src/lighting.rs`), which not every command's does.
                let verify = self.jobs.checks_help() && prefix.first() == Some(&"lighting");
                // A background bake (`--gpu-share low`) runs niced, below the
                // editor's own threads, as the game's rebake does.
                let niced = key == BAKE_LIGHTMAPS && params["gpu_share"] == "low" && Path::new(NICE_BIN).is_file();
                self.jobs.program().and_then(|program| {
                    // The first lines say which h2 runs and what was passed over.
                    log.line("system", format!("using the h2 at {}", program.path.display()));
                    for gap in &program.skipped {
                        log.line("system", crate::play::launch::skipped_line(gap));
                    }
                    log.line("system", format!("h2 {}", json!(words)));
                    if verify {
                        h2::check_subcommand(&program.path, prefix)?;
                    }
                    let bin = program.path;
                    if niced {
                        let mut nice = vec!["-n".to_owned(), NICE.to_owned(), bin.to_string_lossy().into_owned()];
                        nice.extend(words.iter().cloned());
                        ChildJob::spawn(Path::new(NICE_BIN), &nice, &data)
                    } else {
                        ChildJob::spawn(&bin, &words, &data)
                    }
                })
                .map(|child| Box::new(child) as Box<dyn Job>)
            }
            catalog::Action::Model => {
                let id = self.jobs.last_id;
                let task = super::asset_model_ai::Work::start(self, id, params, window)?;
                Ok(Box::new(task))
            }
            catalog::Action::Studio(method) => {
                log.line("system", format!("{method} {params}"));
                Ok(Box::new(StudioJob::new(method, params.clone())))
            }
            catalog::Action::Install => {
                let source = params["source"].as_str().unwrap_or_default();
                log.line("system", format!("install {source}"));
                let job = self.jobs.last_id;
                let levels = params["levels"].as_str().unwrap_or_default().split(',').map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty());
                let what = crate::app::games::What { levels: levels.collect(), again: params["force"].as_str() == Some("true") };
                self.begin_content_install(source, job, &what).and_then(|(picked, snapshot, data, progress)| {
                    install::InstallJob::spawn(picked, snapshot, data, Arc::clone(&progress), what)
                        .map(|j| Box::new(j) as Box<dyn Job>)
                        .inspect_err(|e| {
                            progress.lock().unwrap_or_else(|p| p.into_inner()).finished = Some(Err(e.clone()));
                        })
                })
            }
        };
        let (task, state) = match task {
            Ok(task) => (Some(task), "running"),
            Err(e) => {
                log.line("system", format!("error: {e}"));
                (None, "failed")
            }
        };
        if let Some(victim) = victim {
            self.jobs.entries.remove(victim);
            self.jobs.refresh_findings = true;
        }
        log.flush();
        let id = self.jobs.last_id;
        self.jobs.entries.push_back(Entry {
            id,
            spec,
            params: params.clone(),
            started,
            ended: 0,
            path,
            log,
            state,
            task,
            stopping: false,
            tour_progress: None,
        });
        Ok(id)
    }

    /// Called by the frame and the headless API pump. Studio method jobs own
    /// the editor for their operation; child jobs only drain ready output.
    pub fn poll_jobs(&mut self) {
        self.device_build.poll();
        self.poll_devices();
        self.poll_rebuild();
        self.poll_palettes();
        self.poll_script_names();
        self.poll_other_games();
        self.poll_building();
        let mut jobs = std::mem::take(&mut self.jobs);
        for entry in &mut jobs.entries {
            entry.poll(self);
            jobs.refresh_findings |= std::mem::take(&mut entry.log.diagnostics_changed);
        }
        if jobs.refresh_findings {
            jobs.refresh_findings = false;
            self.problems.replace_job_rows(jobs.problem_rows());
        }
        self.jobs = jobs;
    }

    /// Show `path` in the file manager; a failure is the editor's error line.
    pub(crate) fn reveal_path(&mut self, path: &str) {
        if let Err(why) = host_shell::files::reveal(Path::new(path)) {
            self.error(format!("{}: {why}", host_shell::words::show_in_manager()));
        }
    }

    pub(super) fn job_problem_rows(&self) -> Vec<Problem> {
        self.jobs.problem_rows()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_stale_h2_fails_the_job_in_one_line_and_never_runs() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let ran = root.path().join("ran");
        let old = root.path().join("old-h2");
        // Prints its old usage for --help; any other run leaves `ran`.
        fs::write(
            &old,
            format!(
                "#!/bin/sh\ncase \"$*\" in *--help*) echo 'usage: h2 lighting <map>' >&2; exit 1;; esac\ntouch {}\n",
                ran.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o755)).unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().into());
        app.jobs.set_program(old.clone());
        app.jobs.verify_help();
        crate::app::light_bake::gate::studio_map(root.path(), "courtyard");
        let id = app
            .start_job(BAKE_LIGHTMAPS, &json!({"map": "courtyard", "all": "true"}))
            .unwrap();
        assert_eq!(app.jobs.list()[0]["state"], "failed");
        let lines = app.jobs.log(id, 0).unwrap()["lines"].to_string();
        assert!(lines.contains(&format!("using the h2 at {}", old.display())), "{lines}");
        assert!(lines.contains("is older than this ick: it has no `h2 lighting lightmaps`"), "{lines}");
        assert!(!ran.exists());
        assert!(app.jobs.log_path(id).is_some_and(Path::is_file));
    }

    #[test]
    fn a_bake_job_of_a_map_that_is_not_custom_never_starts() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().into());
        app.jobs.set_program(root.path().join("absent-h2"));
        let why = app
            .start_job(BAKE_LIGHTMAPS, &json!({"map": "ascension", "all": "true"}))
            .unwrap_err();
        assert!(why.contains("ascension is not a level made in ick"), "{why}");
        assert_eq!(app.jobs.list(), json!([]), "no job, no log");
    }

    /// One that failed is offered until it is started again, whatever comes
    /// of that.
    #[test]
    fn a_failed_job_is_started_again_with_what_it_had() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().into());
        app.jobs.set_program(root.path().join("absent-h2"));
        let first = app.start_job("h2-help", &json!({})).unwrap();
        let failed = app.jobs.failed();
        assert_eq!(failed.iter().map(|f| f.id).collect::<Vec<_>>(), [first]);
        assert!(!failed[0].reason.is_empty());
        let second = app.job_again(first).unwrap();
        assert_eq!(app.jobs.failed().iter().map(|f| f.id).collect::<Vec<_>>(), [second], "the first is not offered twice");
        assert!(app.job_again(999).is_err());
    }

    #[test]
    fn history_preserves_active_jobs_and_replaces_finished_jobs() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().into());
        app.jobs.set_program(root.path().join("absent-h2"));
        let running = app.start_job("check-package", &json!({})).unwrap();
        let first_failed = app.start_job("h2-help", &json!({})).unwrap();
        for _ in 2..=MAX_JOBS {
            app.start_job("h2-help", &json!({})).unwrap();
        }
        assert_eq!(app.jobs.entries.len(), MAX_JOBS);
        assert!(app.jobs.log(first_failed, 0).is_err());
        assert!(app.jobs.log(running, 0).is_ok());
        app.jobs.stop(running).unwrap();
        app.poll_jobs();
        assert_eq!(app.jobs.list()[0]["state"], "stopped");
        // Cancelling the queued Studio operation must leave its target alone.
        let prefix = format!("job.{running}.");
        assert!(
            app.problems
                .rows
                .iter()
                .all(|p| !p.code.starts_with(&prefix))
        );
    }
}

impl Job for super::asset_model_ai::Work {
    fn poll(&mut self, app: &mut App, log: &mut Log) -> Result<Option<()>, String> {
        self.advance(app, |line| log.line("stdout", line))
    }

    fn stop(&mut self) -> Result<(), String> {
        self.cancel();
        Ok(())
    }
}
