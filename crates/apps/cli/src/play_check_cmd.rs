//! Own the private game process and keep the pure play check's results.

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use agent_proto::{CallError, Client, code};
use anyhow::{Context, Result, bail};
use boot::level_boot::Difficulty;
use cli_help::Help;
use play_check::{
    CheckResult, Connection, Fault, FaultKind, Game, Group, Kind, Level, LevelReport, RunReport, RunState,
    Status,
};
use serde::Serialize;
use serde_json::{Value, json};

static HELP: Help = Help {
    name: "h2 play-check",
    usage: &["h2 play-check [--game halo1|halo2|halo3] [--level NAME] [--only CHECK] [--no-hints] --out DIR"],
    summary: "Play installed levels in a private headless game and retain each check as it finishes.",
    commands: &[],
    options: &[
        ("--game <GAME>", "check only Halo 1, Halo 2 or Halo 3"),
        ("--level <NAME>", "a level stem or qualified name, repeat to select several"),
        (
            "--only <CHECK>",
            "opens, faults, spawns, walk, vehicles, weapons, grenades, devices, powerups, matches, campaign or performance",
        ),
        (
            "--physics <GAME>",
            "limit movement checks to one physics choice (default: all three)",
        ),
        (
            "--no-hints",
            "campaign: the Clanker gets no hint of where the scripts wait",
        ),
        ("--difficulty <NAME>", "campaign difficulty: easy, normal, heroic or legendary"),
        ("--out <DIR>", "reports, comparisons and logs"),
        (
            "--disc <DISC>",
            "the Halo 2 disc (default: H2_DISC or the checkout's disc)",
        ),
        (
            "--data <DIR>",
            "the installed data root (default: H2_DATA or the app data root)",
        ),
        (
            "--image <DIR>",
            "the prebuilt clang image (default: H2_IMAGE or the serve default)",
        ),
    ],
    sections: &[],
    examples: &["h2 play-check --game halo1 --level bloodgulch --only vehicles --out results"],
    see: &["docs/apps/cli/play-check.md"],
};

#[derive(Clone)]
struct Config {
    disc: PathBuf,
    data: PathBuf,
    image: PathBuf,
    out: PathBuf,
    game: Option<Game>,
    levels: Vec<String>,
    only: Option<Group>,
    physics: Option<Game>,
    hints: bool,
    difficulty: Difficulty,
}

fn options(args: Vec<String>) -> Result<Config> {
    let (mut disc, mut data, mut image, mut out) = (None, None, None, None);
    let (mut game, mut levels, mut only, mut physics) = (None, Vec::new(), None, None);
    let mut hints = true;
    let mut difficulty = Difficulty::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut next = || {
            args.next()
                .ok_or_else(|| HELP.error(format!("{arg} needs a value")))
        };
        match arg.as_str() {
            "--disc" => disc = Some(PathBuf::from(next()?)),
            "--data" => data = Some(PathBuf::from(next()?)),
            "--image" => image = Some(PathBuf::from(next()?)),
            "--out" => out = Some(PathBuf::from(next()?)),
            "--game" => game = Some(game_arg(&next()?)?),
            "--level" => levels.push(next()?),
            "--physics" => physics = Some(game_arg(&next()?)?),
            "--difficulty" => difficulty = Difficulty::parse(&next()?)?,
            "--only" => {
                let name = next()?;
                if only.is_some() {
                    return Err(HELP.error("give --only once: one check, or leave it out for all of them"));
                }
                only = Some(
                    Group::parse(&name)
                        .ok_or_else(|| HELP.error(format!("unknown check {name:?}")))?,
                );
            }
            "--no-hints" => hints = false,
            "--help" | "-h" => HELP.exit(),
            _ => return Err(HELP.unknown(&arg)),
        }
    }
    let out = out.ok_or_else(|| HELP.error("give --out DIR for the report"))?;
    let disc = disc.map_or_else(cli_common::default_disc, Ok)?;
    let data = data.unwrap_or_else(content::store::default_data_root);
    let image = image
        .or_else(|| std::env::var_os("H2_IMAGE").map(PathBuf::from))
        .unwrap_or_else(|| std::env::temp_dir().join("h2boot"));
    Ok(Config {
        disc,
        data,
        image,
        out,
        game,
        levels,
        only,
        physics,
        hints,
        difficulty,
    })
}

fn game_arg(name: &str) -> Result<Game> {
    Game::parse(name)
        .ok_or_else(|| HELP.error(format!("expected halo1, halo2 or halo3, got {name:?}")))
}

const BOOT_TIME: Duration = Duration::from_secs(75);
/// Every check of one level under each physics; [`CHECK_TIME`] catches a hang.
const LEVEL_TIME: Duration = Duration::from_secs(15 * 60);
const OPEN_TIME: Duration = Duration::from_secs(65);
const CHECK_TIME: Duration = Duration::from_secs(24);
/// A whole level. The check itself ends one after two hours of its own time
/// (`play_check::campaign`); a busy computer plays slower than that.
const CAMPAIGN_TIME: Duration = Duration::from_secs(8 * 60 * 60);
/// One answer while a level is played: longer than a load or a hang takes.
const ANSWER_TIME: Duration = Duration::from_secs(190);

pub fn run(args: Vec<String>) -> Result<()> {
    let cfg = options(args)?;
    let output = Output::open(&cfg.out)?;
    let mut report = RunReport::new(0);
    report.runner_pid = Some(std::process::id());
    output.snapshot(&report)?;
    let start = Instant::now();
    let result = execute(&cfg, &output, &mut report);
    report.finished_at_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .ok().and_then(|when| u64::try_from(when.as_millis()).ok());
    report.elapsed_ms = u64::try_from(start.elapsed().as_millis()).ok();
    report.current_level = None;
    report.state = if result.is_err() {
        RunState::Failed
    } else if output.stopped() {
        RunState::Stopped
    } else {
        RunState::Done
    };
    report.error = result.as_ref().err().map(|e| format!("{e:#}"));
    output.snapshot(&report)?;
    result?;
    if report.state == RunState::Stopped {
        bail!(
            "play check stopped. Partial results are in {}",
            cfg.out.join("report.json").display()
        );
    }
    let failures = report.failures();
    if failures > 0 {
        bail!(
            "{failures} checks failed. See {}",
            cfg.out.join("report.json").display()
        );
    }
    Ok(())
}

fn execute(cfg: &Config, output: &Output, report: &mut RunReport) -> Result<()> {
    let levels = levels(cfg)?;
    let scope = cfg.physics.map_or_else(|| Game::ALL.to_vec(), |g| vec![g]);
    report.total_levels = levels.len();
    output.snapshot(report)?;
    let mut process = None;
    println!(
        "{:<8} {:<28} {:>6} {:>6} {:>7}",
        "Game", "Level", "Passed", "Failed", "Not run"
    );
    for level in levels {
        if output.stopped() {
            break;
        }
        let paths = output.level_paths(&level)?;
        let mut baseline = read_baseline(&paths.baseline)?;
        let mut latest = read_latest(&paths.latest, &level)?;
        report.current_level = Some(level.clone());
        report.levels.push(LevelReport::new(level.clone()));
        let index = report.levels.len() - 1;
        output.snapshot(report)?;
        let mut failed_start = None;
        if process.is_none() {
            match Serve::start(cfg, output) {
                Ok(serve) => process = Some(serve),
                Err(serve) => failed_start = Some(serve),
            }
        }
        let connection = process
            .as_mut()
            .or(failed_start.as_mut())
            .context("no game connection")?;
        connection.begin_level(level.kind);
        let mut record = |check| -> Result<()> {
            let item = &mut report.levels[index];
            item.record(check, &baseline);
            let check = item.checks.last().expect("the check was just recorded");
            latest.record_latest(check, item.changes.iter().find(|change| change.id == check.id));
            write_json(&paths.latest, &latest)?;
            output.snapshot(report)
        };
        if level.kind == Some(Kind::Campaign) {
            // A selected difficulty is report context. It is not a gameplay verdict.
            let mut setting = CheckResult::new(Group::Campaign, "campaign.difficulty", Status::NotRun, cfg.difficulty.to_string());
            setting.subject = Some("Difficulty".into());
            record(setting)?;
        }
        let fault = play_check::check_level(connection, &level, cfg.only, &scope, cfg.hints, &mut record)?;
        report.levels[index].settle(&mut latest, &baseline);
        write_json(&paths.latest, &latest)?;
        output.snapshot(report)?;
        if fault.is_some() {
            process = None;
        }
        let result = &report.levels[index];
        result.remember(&mut baseline);
        write_json(&paths.baseline, &baseline)?;
        let count = |status| {
            result
                .checks
                .iter()
                .filter(|check| check.status == status)
                .count()
        };
        println!(
            "{:<8} {:<28} {:>6} {:>6} {:>7}",
            level.game.name(),
            level.name,
            count(Status::Passed),
            count(Status::Failed),
            count(Status::NotRun)
        );
    }
    Ok(())
}

fn levels(cfg: &Config) -> Result<Vec<Level>> {
    use boot::level_boot::{self, Kind as BootKind};
    let kind = |k| {
        Some(if k == BootKind::Campaign {
            Kind::Campaign
        } else {
            Kind::Multiplayer
        })
    };
    let mut levels = Vec::new();
    if cfg.game.is_none_or(|g| g == Game::Halo2) {
        for entry in level_boot::launch_levels(&cfg.disc)? {
            levels.push(Level {
                game: Game::Halo2,
                load_name: format!("halo2/{}", entry.name),
                name: entry.name,
                kind: kind(entry.kind),
            });
        }
    }
    for entry in game::sandbox::store_levels(&cfg.data) {
        let Some(game) =
            Game::parse(entry.folder).filter(|game| cfg.game.is_none_or(|g| g == *game))
        else {
            continue;
        };
        levels.push(Level {
            game,
            load_name: entry.qualified(),
            name: entry.stem,
            kind: kind(entry.kind),
        });
    }
    if !cfg.levels.is_empty() {
        let matches = |level: &Level, name: &str| {
            let name = name.trim().trim_end_matches(".map");
            level.name.eq_ignore_ascii_case(name)
                || level.load_name.eq_ignore_ascii_case(name)
                || (level.game != Game::Halo2
                    && format!("{}_{}", level.game.name(), level.name).eq_ignore_ascii_case(name))
        };
        for name in &cfg.levels {
            if !levels.iter().any(|level| matches(level, name)) {
                bail!("no installed level matches {name:?}");
            }
        }
        levels.retain(|level| cfg.levels.iter().any(|name| matches(level, name)));
    }
    levels.sort_by(|a, b| a.game.cmp(&b.game).then_with(|| a.name.cmp(&b.name)));
    if levels.is_empty() {
        bail!(
            "no installed levels match this selection in {}",
            cfg.data.display()
        );
    }
    Ok(levels)
}

struct Output {
    dir: PathBuf,
    stop: PathBuf,
    named_stop: PathBuf,
    _lock: File,
}

struct LevelPaths {
    latest: PathBuf,
    baseline: PathBuf,
}

impl Output {
    fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("run.lock"))?;
        lock.try_lock()
            .with_context(|| format!("another play check is using {}", dir.display()))?;
        let stop = dir.join("stop");
        match fs::remove_file(&stop) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        Ok(Self {
            dir: dir.to_owned(),
            stop,
            named_stop: dir.join(format!("stop.{}", std::process::id())),
            _lock: lock,
        })
    }

    fn stopped(&self) -> bool {
        self.stop.exists() || self.named_stop.exists()
    }

    fn level_paths(&self, level: &Level) -> Result<LevelPaths> {
        if level.name.is_empty()
            || matches!(level.name.as_str(), "." | "..")
            || level.name.contains(['/', '\\', ':'])
            || level.name.chars().any(char::is_control)
        {
            bail!("invalid level name {:?}", level.name);
        }
        let dir = self.dir.join("levels").join(level.game.name());
        fs::create_dir_all(&dir)?;
        Ok(LevelPaths {
            latest: dir.join(format!("{}.json", level.name)),
            baseline: dir.join(format!("{}.baseline.json", level.name)),
        })
    }

    fn snapshot(&self, report: &RunReport) -> Result<()> {
        fs::write(self.dir.join("report.html"), play_check::page(report))?;
        write_json(&self.dir.join("report.json"), report)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.stop);
        let _ = fs::remove_file(&self.named_stop);
    }
}

fn read_latest(path: &Path, level: &Level) -> Result<LevelReport> {
    match File::open(path) {
        Ok(file) => {
            let last: LevelReport = serde_json::from_reader(BufReader::new(file))
                .with_context(|| format!("reading {}", path.display()))?;
            if last.level.load_name == level.load_name {
                Ok(LevelReport { level: level.clone(), ..last })
            } else {
                bail!("{} reports a different level", path.display())
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(LevelReport::new(level.clone())),
        Err(err) => Err(err.into()),
    }
}

fn read_baseline(path: &Path) -> Result<BTreeMap<String, Status>> {
    match File::open(path) {
        Ok(file) => serde_json::from_reader(BufReader::new(file))
            .with_context(|| format!("reading {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e.into()),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let dir = path.parent().context("report path has no parent")?;
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(tmp.as_file(), value)?;
    tmp.persist(path)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

struct Serve {
    child: Option<Child>,
    client: Option<Client>,
    error: Option<Fault>,
    log: Option<PathBuf>,
    log_offset: u64,
    log_cursor: u64,
    faults: Vec<String>,
    new_process: bool,
    _scratch: Option<tempfile::TempDir>,
    stop: PathBuf,
    named_stop: PathBuf,
    level_deadline: Instant,
    check_deadline: Instant,
    /// Playing a campaign level: its own time, and one answer's limit.
    campaign: bool,
    cfg: Config,
    out: PathBuf,
    difficulty: Difficulty,
    kind: Option<Kind>,
}

impl Serve {
    fn start(cfg: &Config, output: &Output) -> std::result::Result<Self, Self> {
        let mut game = Self {
            child: None,
            client: None,
            error: None,
            log: None,
            log_offset: 0,
            log_cursor: 0,
            faults: Vec::new(),
            new_process: true,
            _scratch: None,
            stop: output.stop.clone(),
            named_stop: output.named_stop.clone(),
            level_deadline: Instant::now() + BOOT_TIME,
            check_deadline: Instant::now() + BOOT_TIME,
            campaign: false,
            cfg: cfg.clone(),
            out: output.dir.clone(),
            difficulty: cfg.difficulty,
            kind: None,
        };
        match game.connect() {
            Ok(()) => Ok(game),
            Err(error) => {
                game.error = Some(error);
                Err(game)
            }
        }
    }

    fn connect(&mut self) -> std::result::Result<(), Fault> {
        self.launch().map_err(|e| {
            Fault::new(
                FaultKind::Disconnected,
                format!("Could not start h2 serve. {e:#}"),
            )
        })?;
        let socket = self
            ._scratch
            .as_ref()
            .expect("started with scratch")
            .path()
            .join("game.sock");
        loop {
            self.remaining()?;
            if let Some(status) = self
                .child
                .as_mut()
                .and_then(|child| child.try_wait().ok())
                .flatten()
            {
                return Err(Fault::new(
                    FaultKind::Disconnected,
                    format!("h2 serve exited before its socket opened ({status})."),
                ));
            }
            if let Ok(client) = Client::connect(&socket) {
                self.client = Some(client);
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        self.call(
            "session.wait",
            json!({"until":{"phase":"menu"},"timeout_ms":70000}),
        )?;
        self.call("session.claim", json!({}))?;
        Ok(())
    }

    fn launch(&mut self) -> Result<()> {
        let cfg = self.cfg.clone();
        let scratch = tempfile::Builder::new().prefix("h2pc").tempdir()?;
        let logs = self.out.join("logs");
        fs::create_dir_all(&logs)?;
        let (log, path) = tempfile::Builder::new()
            .prefix("serve-")
            .suffix(".log")
            .tempfile_in(logs)?
            .keep()?;
        let stderr = log.try_clone()?;
        self.log = Some(path);
        let root = scratch.path();
        let data = root.join("data");
        crate::sim_cmd::link_run_data(&data, &cfg.data)?;
        let mut command = Command::new(std::env::current_exe()?);
        if cfg.only == Some(Group::Campaign) {
            // It draws, so a place and a cutscene can have a picture.
            crate::sim_cmd::link_shared(&data, &cfg.data, &crate::sim_cmd::DRAWN_DATA)?;
            command.env("H2_BOOT_GFX", root.join("frames")).env("H2_BOOT_GFX_EVERY", "never");
        } else {
            // Some levels open on minutes of cutscene; only a play-through
            // watches it.
            command.env("H2_SKIP_CUTSCENES", "1");
        }
        let child = command
            .arg("serve")
            .arg(&cfg.disc)
            .arg("--out")
            .arg(&cfg.image)
            .arg("--data")
            .arg(&data)
            .arg("--settings")
            .arg(root)
            .arg("--socket")
            .arg(root.join("game.sock"))
            .args([
                "--tier",
                "clang",
                "--no-movies",
                "--no-import",
                "--no-mappack",
                "--no-halo1",
                "--no-halo3",
            ])
            .env("H2_AGENT_OUT", root.join("agent"))
            .env("H2_SNAPSHOTS", root.join("snapshots"))
            .env_remove("H2_LEVEL")
            .env_remove("H2_SIM")
            .env_remove("H2_BOTS")
            .env_remove("H2_MAP_DIR")
            .env_remove("H2_BOOT_REALTIME")
            .env_remove("H2_HOST_AGENT_TCP")
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(stderr))
            .spawn()?;
        self.child = Some(child);
        self._scratch = Some(scratch);
        Ok(())
    }

    fn begin_level(&mut self, kind: Option<Kind>) {
        self.kind = kind;
        self.campaign = false;
        self.level_deadline = Instant::now() + LEVEL_TIME;
        self.check_deadline = self.level_deadline;
        if !self.new_process {
            self.log_offset = self
                .log
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .map_or(0, |m| m.len());
        }
        self.log_cursor = self.log_offset;
        self.faults.clear();
        self.new_process = false;
    }

    fn remaining(&self) -> std::result::Result<Duration, Fault> {
        if self.stop.exists() || self.named_stop.exists() {
            return Err(Fault::new(
                FaultKind::Stopped,
                "The play check was stopped.",
            ));
        }
        let deadline = self.check_deadline.min(self.level_deadline);
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| {
                Fault::new(
                    FaultKind::Timeout,
                    "The game did not answer before the play check's time limit.",
                )
            })
    }

    fn end_game(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// What a game that still runs and no longer answers was doing: each
    /// thread's calls, beside the logs. Nothing for one that has ended.
    fn look_at_stopped(&mut self) {
        let Some(child) = self.child.as_mut() else { return };
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        if cfg!(target_os = "macos") {
            let file = self.out.join("logs").join(format!("stopped-{}.txt", child.id()));
            let _ = Command::new("/usr/bin/sample")
                .arg(child.id().to_string())
                .args(["3", "-file"])
                .arg(file)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

impl Connection for Serve {
    fn begin(&mut self, group: Group) {
        if group == Group::Campaign {
            if !std::mem::replace(&mut self.campaign, true) {
                self.level_deadline = Instant::now() + CAMPAIGN_TIME;
            }
            self.check_deadline = self.level_deadline;
            return;
        }
        self.check_deadline = Instant::now()
            + match group {
                Group::Opens => OPEN_TIME,
                _ => CHECK_TIME,
            };
    }

    fn call(&mut self, method: &str, mut params: Value) -> std::result::Result<Value, Fault> {
        let mut remaining = self.remaining()?;
        if self.campaign {
            remaining = remaining.min(ANSWER_TIME);
        }
        if method == "game.load" && self.kind == Some(Kind::Campaign) && params["difficulty"].is_null() {
            params["difficulty"] = json!(self.difficulty.to_string());
        }
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if method == "session.wait"
            && let Some(ms) = params["timeout_ms"].as_u64()
        {
            params["timeout_ms"] = json!(
                ms.min(remaining.as_millis().saturating_sub(100) as u64)
                    .max(1)
            );
        }
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| Fault::new(FaultKind::Disconnected, "The game socket closed."))?;
        let stop = &self.stop;
        let named_stop = &self.named_stop;
        let result = client
            .shutdown_handle()
            .map_err(CallError::Io)
            .and_then(|shutdown| {
                let deadline = Instant::now() + remaining;
                let (release, watch) = std::sync::mpsc::channel::<()>();
                thread::scope(|scope| {
                    let watchdog = scope.spawn(move || {
                        loop {
                            let left = deadline.saturating_duration_since(Instant::now());
                            if stop.exists() || named_stop.exists() || left.is_zero() {
                                let _ = shutdown.shutdown();
                                return true;
                            }
                            if !matches!(
                                watch.recv_timeout(left.min(Duration::from_millis(100))),
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                            ) {
                                return false;
                            }
                        }
                    });
                    let result = client
                        .set_timeout(Some(remaining))
                        .map_err(CallError::Io)
                        .and_then(|_| client.call(method, params));
                    let _ = release.send(());
                    if watchdog.join().unwrap_or(true) {
                        return Err(CallError::Io(std::io::ErrorKind::TimedOut.into()));
                    }
                    result
                })
            });
        if self.stop.exists() || self.named_stop.exists() {
            return Err(Fault::new(
                FaultKind::Stopped,
                "The play check was stopped.",
            ));
        }
        result.map_err(|error| {
            let kind = match error {
                CallError::Rpc(ref rpc) if rpc.code == code::TIMEOUT => FaultKind::Timeout,
                CallError::Rpc(ref rpc) if rpc.code == code::METHOD_NOT_FOUND => {
                    FaultKind::Unsupported
                }
                CallError::Rpc(ref rpc) if rpc.code == code::UNAVAILABLE => FaultKind::Unavailable,
                CallError::Rpc(_) => FaultKind::Refused,
                _ if error.is_timeout() => FaultKind::Timeout,
                _ => FaultKind::Disconnected,
            };
            Fault::new(kind, format!("{method} did not complete. {error}"))
        })
    }

    fn picture(&mut self, name: &str) -> Option<String> {
        let taken = self.call("render.capture", json!({})).ok()?;
        let safe: String =
            name.chars().map(|c| if c.is_alphanumeric() || ".-_".contains(c) { c } else { '_' }).collect();
        let map = taken["at"]["map"].as_str().unwrap_or("level").replace(['/', '\\', ':'], "_");
        let dir = self.out.join("pictures").join(&map);
        fs::create_dir_all(&dir).ok()?;
        fs::copy(taken["path"].as_str()?, dir.join(format!("{safe}.png"))).ok()?;
        Some(format!("pictures/{map}/{safe}.png"))
    }

    fn restart(&mut self) -> bool {
        self.client.take();
        self.look_at_stopped();
        self.end_game();
        self.error = None;
        // Its log is read from the start.
        (self.log_offset, self.log_cursor) = (0, 0);
        self.faults.clear();
        // A busy machine can be too slow for one start.
        for _ in 0..2 {
            match self.connect() {
                Ok(()) => return true,
                Err(why) => eprintln!("the game did not start again: {}", why.message),
            }
            self.end_game();
        }
        false
    }

    fn log_cut(&mut self) -> Vec<String> {
        let Some(log) = self.log.as_deref() else {
            return Vec::new();
        };
        let _ = scan_faults(log, &mut self.log_cursor, &mut self.faults);
        let mut cut = self.faults.clone();
        for line in log_tail(log, self.log_offset).unwrap_or_default() {
            if !self.faults.contains(&line) {
                cut.push(line);
            }
        }
        cut
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        self.client.take();
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn log_tail(path: &Path, offset: u64) -> std::io::Result<Vec<String>> {
    const BYTES: u64 = 24 * 1024;
    let mut file = File::open(path)?;
    let end = file.metadata()?.len();
    let start = offset.max(end.saturating_sub(BYTES)).min(end);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(end - start).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let whole: Vec<&str> = text.lines().skip(usize::from(start > offset)).collect();
    let lines: Vec<_> = whole
        .iter()
        .rev()
        .take(24)
        .map(|line| line.chars().take(640).collect::<String>())
        .collect();
    Ok(lines.into_iter().rev().collect())
}

fn scan_faults(path: &Path, cursor: &mut u64, faults: &mut Vec<String>) -> std::io::Result<()> {
    let mut file = BufReader::new(File::open(path)?);
    file.seek(SeekFrom::Start(*cursor))?;
    let mut line = Vec::new();
    while file.read_until(b'\n', &mut line)? > 0 {
        if line.last() != Some(&b'\n') {
            break;
        }
        *cursor += line.len() as u64;
        let text = String::from_utf8_lossy(&line);
        if faults.len() < 12 && play_check::log_is_fault(&text) {
            faults.push(text.trim_end().chars().take(640).collect());
        }
        line.clear();
    }
    Ok(())
}
