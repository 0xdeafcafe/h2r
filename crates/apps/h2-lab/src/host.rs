//! `h2 lab host`: the lab's side on the machine that plays. One job at a
//! time (a build, or a run that may build first), each in `runs/<id>/` with
//! its log and metadata; later jobs wait in a FIFO. See docs/apps/cli/lab.md.

mod buildtime;
mod dedicated;
mod memory;
mod player;
mod studio;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_proto::takeover::{Operation, Request as TakeoverRequest, Source as TakeoverSource};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::proto::{self, BakeReq, BuildSpec, BuildtimeReq, INPUT_FILE, Manifest, Request, RunReq, SimArm, SimReq};
use super::forensics::Summary;
use super::transfer::Artifacts;
use super::transfers::Transfers;
use super::{advertise, build_cache, lan, service, simbench, takeover, testrun, transfer, watch};

/// Where the host keeps everything, and what it runs.
#[derive(Clone, Debug)]
pub struct HostConfig {
    pub root: PathBuf,
    pub socket: PathBuf,
    /// The checkout builds come from (git worktrees of its commits).
    pub repo: PathBuf,
    pub disc: PathBuf,
    /// The `h2` for `--current` runs (default: this one).
    pub h2: PathBuf,
    /// The image directory for `--current` runs (default: `h2 play`'s).
    pub out: Option<PathBuf>,
    /// The data root runs share (default: `<root>/data`).
    pub data: PathBuf,
    pub cargo: PathBuf,
    pub obj_cache_limit: u64,
    pub target_limit: u64,
    /// Free bytes the lab disk keeps; zero turns the floor off.
    pub disk_floor: u64,
    /// Always 1: the lab runs one build or game at a time. Kept so
    /// `--max-jobs 1` and status's `max_jobs` keep their meaning.
    pub max_jobs: usize,
    pub lan: Option<lan::Listen>,
    pub managed: bool,
    pub explicit_h2: bool,
    /// SIGTERM to SIGKILL on stop.
    pub grace: Duration,
    pub takeover: takeover::Config,
    /// Where the player's games publish their sockets
    /// ([`agent_proto::discover::dir`] in production). Tests point it at a
    /// temp directory so they never see a real game.
    pub agents: PathBuf,
}

impl HostConfig {
    pub fn dir(&self, sub: &str) -> PathBuf {
        self.root.join(sub)
    }
}

/// A job's metadata, `runs/<id>/meta.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The job type, including `build` for an image and `check` for Cargo.
    pub kind: String,
    /// queued, awaiting_consent, awaiting_quit, building, running, then
    /// done, failed, stopped or skipped.
    pub state: String,
    pub request: Value,
    pub commit: Option<String>,
    /// The build key stamped in `variants/<variant>/image.json`.
    pub image: Option<String>,
    /// The image was already built.
    pub cached: Option<bool>,
    pub build_env: BTreeMap<String, String>,
    pub level: Option<String>,
    pub created: u64,
    /// Persist phase times so file readers can see transitions between polls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_elapsed_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_elapsed_s: Option<f64>,
    pub duration_s: Option<f64>,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub peak_footprint_bytes: Option<u64>,
    pub last_footprint_bytes: Option<u64>,
    /// Free bytes on the lab disk when the job started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_free_bytes_at_start: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) postmortem: Option<Summary>,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_reason: Option<String>,
    /// The frame stats report lines from the log.
    pub summary: Vec<String>,
    pub notes: Vec<String>,
    /// The game's agent API socket, for `h2 lab agent` (runs only).
    pub agent_socket: Option<String>,
    /// The `h2` that runs it, which also makes the agent calls.
    pub h2: Option<String>,
    /// The header ID of the film a `--film` run recorded: the ID
    /// `theater.play {"id"}` takes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub film_id: Option<String>,
    /// A dedicated host's XNet address and base port (`IPv4:port`), what a
    /// joiner on another Mac needs (`h2 lab run --dedicated`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_link: Option<String>,
    /// What the player chose when they opened a game during the job
    /// (`host/player.rs`); also the summary's last lines.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub player: Vec<String>,
    /// A test job's counts and failures, read from its `test.log`
    /// (`h2 lab test`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tests: Option<testrun::TestSummary>,
}

pub(super) fn is_final(state: &str) -> bool {
    matches!(state, "done" | "failed" | "stopped" | "skipped")
}

struct Active {
    id: String,
    pgid: Option<i32>,
    memory_wake: Option<std::sync::mpsc::Sender<memory::Event>>,
    stop: bool,
    /// The player chose Stop and pause: the stopped job goes back to the
    /// front of the queue.
    pause: bool,
}

#[derive(Default)]
struct Inner {
    active: Option<Active>,
    queue: VecDeque<Pending>,
    /// Held from admission of the first job until the FIFO is empty.
    activity: Option<File>,
    jobs: HashMap<String, Meta>,
}

struct Shared {
    cfg: HostConfig,
    listen_addr: Option<SocketAddr>,
    service_name: Option<String>,
    /// The TLS key fingerprint the LAN listener presents (`lan::Server::pin`):
    /// `host pair-code` checks a code pins it.
    lan_pin: Option<String>,
    inner: Mutex<Inner>,
    cv: Condvar,
    transfers: Transfers,
    checkout: Mutex<()>,
    takeover: takeover::Gate,
    /// The player's games and their answers while jobs run. Never locked
    /// while taking `inner`.
    player: Mutex<takeover::PlayerGames>,
}

/// A job ended because it was asked to stop.
#[derive(Debug)]
struct Stopped;
impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stopped")
    }
}
impl std::error::Error for Stopped {}

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Serves the private socket and, when configured, the paired LAN listener.
pub fn serve(cfg: HostConfig) -> Result<()> {
    for d in ["runs", "recordings", "pgo", "scratch", "a"] {
        fs::create_dir_all(cfg.dir(d))
            .with_context(|| format!("creating {}", cfg.dir(d).display()))?;
    }
    fs::create_dir_all(&cfg.data)?;
    mem_watch::start(&cfg.data, Some(app::BuildInfo::baked().sha));
    let lan = cfg.lan.as_ref().map(open_lan).transpose()?;
    let authority = lan
        .as_ref()
        .map(|_| lan::Server::new(&cfg.root))
        .transpose()?;
    let listen_addr = lan.as_ref().map(|(addr, _, _)| *addr);
    let service_name = lan.as_ref().and_then(|(_, name, _)| name.clone());
    let lan_pin = authority.as_ref().map(lan::Server::pin);
    let listener = bind(&cfg.socket)?;
    let _advertisement = match (&service_name, listen_addr) {
        (Some(name), Some(addr)) => Some(advertise::advertise(name, addr.port())?),
        _ => None,
    };
    let takeover = takeover::Gate::new(cfg.takeover, &cfg.root, &cfg.h2, &cfg.agents);
    let shared = Arc::new(Shared {
        cfg,
        listen_addr,
        service_name,
        lan_pin,
        inner: Mutex::new(Inner::default()),
        cv: Condvar::new(),
        transfers: Transfers::default(),
        checkout: Mutex::new(()),
        takeover,
        player: Mutex::default(),
    });
    // Install/update may hold the activity lock across starting this service.
    // Verify an interrupted host has no children still writing job logs.
    {
        let lock = open_activity_lock(&shared.cfg.root)?;
        lock.lock()?;
        let unfinished: Vec<_> = disk_metas(&shared.cfg)
            .into_iter()
            .filter(|m| !is_final(&m.state))
            .collect();
        for job in &unfinished {
            build_cache::check_abandoned(&shared.cfg.dir("runs").join(&job.id))?;
        }
        recover(&shared, unfinished);
    }
    eprintln!(
        "lab: listening on {} (root {}, repo {}, disc {})",
        shared.cfg.socket.display(),
        shared.cfg.root.display(),
        shared.cfg.repo.display(),
        shared.cfg.disc.display()
    );
    if let (Some((addr, name, listener)), Some(authority)) = (lan, authority) {
        eprintln!("lab: paired LAN listener on {addr} (Bonjour name {name:?})");
        let sh = Arc::clone(&shared);
        std::thread::spawn(move || serve_lan(sh, listener, authority));
    }
    if shared.cfg.managed {
        let sh = Arc::clone(&shared);
        std::thread::spawn(move || refresh_when_idle(&sh));
    }
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let sh = Arc::clone(&shared);
        std::thread::spawn(move || {
            let timeout = Some(Duration::from_secs(120));
            if conn.set_read_timeout(timeout).is_ok() && conn.set_write_timeout(timeout).is_ok() {
                let _ = connection(&sh, conn, "Local lab", |_| Ok(true));
            }
        });
    }
    Ok(())
}

fn open_lan(listen: &lan::Listen) -> Result<(SocketAddr, Option<String>, TcpListener)> {
    let listener = TcpListener::bind(listen.addr)
        .with_context(|| format!("binding LAN address {}", listen.addr))?;
    let addr = listener.local_addr()?;
    let name = match &listen.name {
        Some(name) => Some(name.clone()),
        None if cfg!(target_os = "macos") && !addr.ip().is_loopback() => {
            Some(advertise::default_name()?)
        }
        None => None,
    };
    ensure!(
        name.is_none() || !addr.ip().is_loopback(),
        "Bonjour advertisement requires a non-loopback --listen address"
    );
    ensure!(
        !name
            .as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case("local")),
        "local is reserved for the Unix-socket target; choose another Bonjour name"
    );
    Ok((addr, name, listener))
}

fn serve_lan(sh: Arc<Shared>, listener: TcpListener, authority: lan::Server) {
    const MIN_DELAY: Duration = Duration::from_millis(50);
    const MAX_DELAY: Duration = Duration::from_secs(2);
    let authority = Arc::new(authority);
    let mut retry_delay = MIN_DELAY;
    loop {
        let (conn, peer) = match listener.accept() {
            Ok(connected) => connected,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => {
                if retry_delay == MIN_DELAY {
                    eprintln!("lab: accepting LAN connections: {err}");
                }
                std::thread::sleep(retry_delay);
                retry_delay = (retry_delay * 2).min(MAX_DELAY);
                continue;
            }
        };
        retry_delay = MIN_DELAY;
        let Some(reservation) = authority.reserve_handshake(peer.ip()) else {
            continue;
        };
        let authority = Arc::clone(&authority);
        let sh = Arc::clone(&sh);
        std::thread::spawn(move || {
            let authenticated = authority.authenticate(conn);
            drop(reservation);
            if let Ok(Some(conn)) = authenticated {
                let requester = format!("Lab {}", peer.ip().to_canonical());
                let _ = connection(&sh, conn, &requester, |conn: &lan::Authenticated| {
                    conn.is_authorized()
                });
            }
        });
    }
}

fn open_activity_lock(root: &Path) -> Result<File> {
    fs::create_dir_all(root)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(root.join("activity.lock"))?;
    Ok(lock)
}

fn try_activity_lock(root: &Path) -> Result<Option<File>> {
    let lock = open_activity_lock(root)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(err.into()),
    }
}

/// Holds job admission closed across a local or remote service restart.
pub(super) fn activity_lock(root: &Path) -> Result<File> {
    try_activity_lock(root)?.context("busy: a lab job or host maintenance is active")
}

fn refresh_when_idle(sh: &Shared) {
    let cfg = &sh.cfg;
    let mut updates = service::AutoUpdate::default();
    loop {
        std::thread::sleep(Duration::from_secs(15));
        let result = (|| -> Result<()> {
            let Some(_lock) = try_activity_lock(&cfg.root)? else {
                return Ok(());
            };
            if updates.adopt_newer(cfg)? {
                sh.transfers.drain();
                // KeepAlive starts the stable copy. Hold the lock until we exit.
                std::process::exit(0);
            }
            Ok(())
        })();
        if let Err(err) = result {
            eprintln!("lab: checking for a newer host: {err:#}");
        }
    }
}

/// Binds `path` with mode 0600, replacing a stale socket but never a live
/// host's.
pub fn bind(path: &Path) -> Result<UnixListener> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            bail!("a lab host is already listening on {}", path.display());
        }
        fs::remove_file(path).with_context(|| format!("removing stale {}", path.display()))?;
    }
    let l = UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(l)
}

/// Jobs a previous host left unfinished are failed: nothing watches them now.
fn recover(sh: &Shared, unfinished: Vec<Meta>) {
    for mut job in unfinished {
        if job.state == "running" {
            job.postmortem = Some(Summary::read(&sh.cfg.dir("runs").join(&job.id).join("mem")));
        }
        job.state = "failed".into();
        job.error = Some("the host stopped while this job was pending or running".into());
        let _ = write_meta(&sh.cfg, &job);
    }
}

fn reply(w: &mut impl Write, result: Result<Value>) -> Result<()> {
    let value = match result {
        Ok(mut v) => {
            v["ok"] = Value::Bool(true);
            v
        }
        Err(e) => json!({ "ok": false, "error": format!("{e:#}") }),
    };
    writeln!(w, "{value}")?;
    w.flush()?;
    Ok(())
}

pub(super) fn local_status(path: &Path) -> Result<Value> {
    let mut socket = UnixStream::connect(path)?;
    let timeout = Some(Duration::from_secs(2));
    socket.set_read_timeout(timeout)?;
    socket.set_write_timeout(timeout)?;
    writeln!(socket, r#"{{"cmd":"status"}}"#)?;
    let mut line = String::new();
    BufReader::new(socket).read_line(&mut line)?;
    let value: Value = serde_json::from_str(&line)?;
    ensure!(value["ok"] == true, "lab host status failed");
    Ok(value)
}

fn connection<S: Read + Write>(
    sh: &Arc<Shared>,
    conn: S,
    requester: &str,
    authorized: impl Fn(&S) -> Result<bool>,
) -> Result<()> {
    let mut conn = BufReader::new(conn);
    let mut line = String::new();
    loop {
        // Put carries its bytes in the JSON line. Admit the transfer before
        // reading the rest of that line, without counting idle connections.
        if conn.fill_buf()?.is_empty() {
            return Ok(());
        }
        let transfer = match sh.transfers.begin() {
            Ok(transfer) => transfer,
            Err(error) => return reply(conn.get_mut(), Err(error)),
        };
        line.clear();
        (&mut conn)
            .take(proto::REQUEST_MAX + 1)
            .read_line(&mut line)?;
        ensure!(
            line.len() as u64 <= proto::REQUEST_MAX,
            "lab request too large"
        );
        ensure!(line.ends_with('\n'), "unterminated lab request");
        ensure!(authorized(conn.get_ref())?, "the lab pairing was revoked");
        let r = match proto::parse(&line) {
            Ok(req) => req,
            Err(e) => {
                reply(conn.get_mut(), Err(e))?;
                continue;
            }
        };
        match r {
            Request::Fetch { id } => {
                fetch(sh, &mut conn, &id, Artifacts::Run)?;
                return Ok(());
            }
            Request::Mem { id } => {
                fetch(sh, &mut conn, &id, Artifacts::Memory)?;
                return Ok(());
            }
            Request::PlayerData { last } => {
                player_data(sh, &mut conn, last.unwrap_or(proto::PLAYER_DATA_LAST))?;
                return Ok(());
            }
            Request::Logs { id, follow } => {
                // A continuous feed must let an idle host restart.
                drop(transfer);
                return logs(sh, &mut conn, &id, follow, &authorized);
            }
            Request::Studio { target, pid, act } => {
                // A session lasts as long as Studio does.
                drop(transfer);
                return studio::serve(sh, &mut conn, &target, pid, act, &authorized);
            }
            Request::Sync {
                branch,
                commit,
                bytes,
            } => {
                sync(sh, &mut conn, &branch, &commit, bytes, &authorized)?;
                return Ok(());
            }
            Request::Put { .. } => reply(conn.get_mut(), handle(sh, r, requester))?,
            Request::Update => {
                drop(transfer);
                let staged = (|| {
                    ensure!(
                        sh.cfg.managed,
                        "install the lab LaunchAgent before updating it"
                    );
                    let lock = activity_lock(&sh.cfg.root)?;
                    let _checkout = sh.checkout.lock().unwrap();
                    service::stage_update(&sh.cfg)?;
                    Ok(lock)
                })();
                match staged {
                    Ok(_lock) => {
                        sh.transfers.drain();
                        let _ = reply(conn.get_mut(), Ok(json!({ "restarting": true })));
                        if let Err(e) = service::restart() {
                            eprintln!("lab: kickstart failed, exiting for KeepAlive: {e:#}");
                        }
                        std::process::exit(0);
                    }
                    Err(e) => reply(conn.get_mut(), Err(e))?,
                }
            }
            _ => {
                drop(transfer);
                reply(conn.get_mut(), handle(sh, r, requester))?;
            }
        }
    }
}

fn fetch(sh: &Shared, conn: &mut BufReader<impl Read + Write>, id: &str, artifacts: Artifacts) -> Result<()> {
    let runs = sh.cfg.dir("runs");
    let child = (|| {
        ensure!(runs.join(id).join("meta.json").is_file(), "no job {id}");
        let member = artifacts.member(id);
        ensure!(runs.join(&member).is_dir(), "no {} artifacts for job {id}", artifacts.command());
        Command::new("tar")
            .arg("-C")
            .arg(&runs)
            .args(["-cf", "-", "--"])
            .arg(member)
            .stdout(Stdio::piped())
            .spawn()
            .context("starting host tar")
    })();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return reply(conn.get_mut(), Err(e)),
    };
    let sent = reply(conn.get_mut(), Ok(json!({})))
        .and_then(|()| transfer::send_archive(child.stdout.take().unwrap(), conn.get_mut()));
    if let Err(e) = sent {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    let result = child
        .wait()
        .map_err(anyhow::Error::from)
        .and_then(|status| {
            ensure!(status.success(), "host tar exited with {status}");
            Ok(json!({}))
        });
    reply(conn.get_mut(), result)
}

/// `player_data`: the newest sessions of the player's own `h2 play` under
/// the host's default data root (`<data>/logs/play`, and the memory
/// recorder's files for each pid), copied into a scratch directory laid out
/// as `<unix>-<pid>/{play.log,summary.json,mem/}` and sent as a tar. No job,
/// no consent: the player's own files, read only.
fn player_data(sh: &Shared, conn: &mut BufReader<impl Read + Write>, last: usize) -> Result<()> {
    let stage = sh.cfg.dir("scratch").join(format!("player-data-{}", live_proto::sign::random_id()));
    let child = (|| {
        let data = content::store::default_data_root();
        stage_player_data(&data, &stage, last)?;
        Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            .arg("-C")
            .arg(&stage)
            .args(["-cf", "-", "."])
            .stdout(Stdio::piped())
            .spawn()
            .context("starting host tar")
    })();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            let _ = fs::remove_dir_all(&stage);
            return reply(conn.get_mut(), Err(e));
        }
    };
    let sent = reply(conn.get_mut(), Ok(json!({})))
        .and_then(|()| transfer::send_archive(child.stdout.take().unwrap(), conn.get_mut()));
    if let Err(e) = sent {
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_dir_all(&stage);
        return Err(e);
    }
    let result = child.wait().map_err(anyhow::Error::from).and_then(|status| {
        ensure!(status.success(), "host tar exited with {status}");
        Ok(json!({}))
    });
    let _ = fs::remove_dir_all(&stage);
    reply(conn.get_mut(), result)
}

/// Copies the newest `last` sessions of `data` into `stage` (see
/// [`player_data`]); errors when there are none.
fn stage_player_data(data: &Path, stage: &Path, last: usize) -> Result<()> {
    let play = cmd::play_session::dir(data);
    let sessions = cmd::play_session::newest(&play, last);
    ensure!(!sessions.is_empty(), "no h2 play session in {}", play.display());
    let mem = mem_watch::report_dir(data);
    fs::create_dir_all(stage)?;
    for (unix, pid) in sessions {
        let stem = cmd::play_session::stem(unix, pid);
        let to = stage.join(&stem);
        fs::create_dir(&to)?;
        for (from, name) in [(format!("{stem}.log"), "play.log"), (format!("{stem}.summary.json"), "summary.json")] {
            // A session may have a log and no summary yet (or the reverse).
            if let Err(e) = fs::copy(play.join(&from), to.join(name))
                && e.kind() != io::ErrorKind::NotFound
            {
                return Err(e).with_context(|| format!("copying {from}"));
            }
        }
        // mem-<pid>.ndjson and its rotated parts, mem-<pid>.ndjson.N.
        let prefix = format!("mem-{pid}.ndjson");
        for e in fs::read_dir(&mem).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let part = name.strip_prefix(&prefix).is_some_and(|r| {
                r.is_empty() || r.strip_prefix('.').is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            });
            if part && e.file_type().is_ok_and(|t| t.is_file()) {
                fs::create_dir_all(to.join("mem"))?;
                fs::copy(e.path(), to.join("mem").join(&name))?;
            }
        }
    }
    Ok(())
}

fn logs<S: Read + Write>(
    sh: &Shared,
    conn: &mut BufReader<S>,
    id: &str,
    follow: bool,
    authorized: &impl Fn(&S) -> Result<bool>,
) -> Result<()> {
    let id = (id != proto::CURRENT_JOB).then_some(id);
    let mut feed = match watch::Watch::new(&sh.cfg.root, id) {
        Ok(feed) => feed,
        Err(error) => return reply(conn.get_mut(), Err(error)),
    };
    reply(conn.get_mut(), Ok(json!({})))?;

    // Check revocation while idle and when a large tail takes multiple
    // frames to send. Heartbeats notice clients that close an idle feed.
    let mut last_write = Instant::now();
    let mut wire_failed = false;
    let result = (|| {
        loop {
            // Keep checking the driver even if there is nothing to send.
            ensure!(authorized(conn.get_ref())?, "the lab pairing was revoked");
            let mut checked_at = Instant::now();
            let finished = feed.poll(!follow, &mut |line| {
                if checked_at.elapsed() >= watch::POLL_INTERVAL {
                    ensure!(authorized(conn.get_ref())?, "the lab pairing was revoked");
                    checked_at = Instant::now();
                }
                let mut frame = line.as_bytes().to_vec();
                frame.push(b'\n');
                let sent = transfer::send_log_frame(conn.get_mut(), &frame);
                wire_failed = sent.is_err();
                last_write = Instant::now();
                sent
            })?;
            if finished || !follow {
                return Ok(json!({}));
            }
            if last_write.elapsed() >= Duration::from_secs(5) {
                let sent = transfer::send_log_frame(conn.get_mut(), transfer::LOG_HEARTBEAT);
                wire_failed = sent.is_err();
                sent?;
                last_write = Instant::now();
            }
            std::thread::sleep(watch::POLL_INTERVAL);
        }
    })();
    if wire_failed {
        return result.map(|_| ());
    }
    transfer::send_log_frame(conn.get_mut(), b"")?;
    reply(conn.get_mut(), result)
}

fn sync<S: Read + Write>(
    sh: &Shared,
    conn: &mut BufReader<S>,
    branch: &str,
    commit: &str,
    bytes: u64,
    authorized: &impl Fn(&S) -> Result<bool>,
) -> Result<()> {
    let prepared = (|| {
        let refs = transfer::branch_refs(branch)?;
        let bundle = if bytes == 0 {
            None
        } else {
            Some(transfer::TempFile::new(&sh.cfg.dir("scratch"))?)
        };
        Ok((refs, bundle))
    })();
    let ((source, dest), mut bundle) = match prepared {
        Ok(prepared) => prepared,
        Err(e) => return reply(conn.get_mut(), Err(e)),
    };
    reply(conn.get_mut(), Ok(json!({})))?;
    let result = (|| {
        if let Some(bundle) = &mut bundle {
            let actual = io::copy(&mut (&mut *conn).take(bytes), &mut bundle.file)?;
            ensure!(actual == bytes, "truncated git bundle");
        }
        // Jobs use immutable commits in detached worktrees. Serialize only
        // mutations to the checkout, and leave the upload outside this lock.
        let _checkout = sh.checkout.lock().unwrap();
        ensure!(authorized(conn.get_ref())?, "the lab pairing was revoked");
        let repo = &sh.cfg.repo;
        transfer::ensure_unchecked(repo, &dest)?;
        if let Some(bundle) = &bundle {
            transfer::import_bundle(repo, &bundle.path, &source, commit)?;
        }
        let out = transfer::git(repo)
            .args(["update-ref", &dest, commit])
            .output()?;
        ensure!(
            out.status.success(),
            "updating {dest}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(json!({ "commit": commit }))
    })();
    reply(conn.get_mut(), result)
}

fn handle(sh: &Arc<Shared>, r: Request, requester: &str) -> Result<Value> {
    let cfg = &sh.cfg;
    match r {
        Request::Status => {
            let wrapper = build_cache::rustc_wrapper(&cfg.dir("src/current"), |k| std::env::var(k).ok());
            let memory = mem_watch::snapshot();
            let pressure = mem_watch::pressure();
            let held = sh.player.lock().unwrap().holds();
            let inner = sh.inner.lock().unwrap();
            let active = inner.active.as_ref().and_then(|a| inner.jobs.get(&a.id));
            // One job at a time: `jobs_active` holds at most the active job.
            let jobs_active: Vec<_> = active.into_iter().collect();
            Ok(json!({
                "version": proto::VERSION,
                "build_version": env!("CARGO_PKG_VERSION"),
                "build_commit": app::BuildInfo::baked().sha,
                "pid": std::process::id(),
                "footprint_bytes": memory.footprint_bytes,
                "peak_footprint_bytes": memory.peak_bytes,
                "memory_pressure": pressure,
                "listen": sh.listen_addr,
                "name": sh.service_name,
                "lan_pin": sh.lan_pin,
                "root": cfg.root,
                "repo": cfg.repo,
                "disc": cfg.disc,
                // What the disc's folder holds (the sources `h2 import` reads).
                "disc_folder": disc_folder(&cfg.disc),
                "h2": cfg.h2,
                "active": active,
                "jobs_active": jobs_active,
                "max_jobs": cfg.max_jobs,
                // The lab root's volume; null when it can't be read.
                "disk": build_cache::disk(&cfg.root),
                "disk_floor_bytes": cfg.disk_floor,
                "rustc_wrapper": wrapper.map(|(name, source)| json!({"name": name, "source": source})),
                "target_limit_bytes": cfg.target_limit,
                "object_limit_bytes": cfg.obj_cache_limit,
                "queued": inner.queue.iter().map(|p| &p.id).collect::<Vec<_>>(),
                // The queue waits while the player's game is open.
                "held_for_player": held,
            }))
        }
        Request::SyncBases { branch, commit } => {
            let (_, dest) = transfer::branch_refs(&branch)?;
            let known = transfer::resolve_commit(&cfg.repo, &commit)?.is_some();
            let mut bases = Vec::new();
            for rev in [dest.as_str(), "HEAD"] {
                if let Some(base) = transfer::resolve_commit(&cfg.repo, rev)? {
                    if !bases.contains(&base) {
                        bases.push(base);
                    }
                }
            }
            Ok(json!({ "known": known, "bases": bases }))
        }
        Request::Fetch { .. }
        | Request::PlayerData { .. }
        | Request::Mem { .. }
        | Request::Logs { .. }
        | Request::Studio { .. }
        | Request::Sync { .. }
        | Request::Update => unreachable!(),
        Request::Run(run) => start(sh, Job::Run(run), requester),
        Request::Sim(sim) => start(sh, Job::Sim(sim), requester),
        Request::Buildtime(b) => start(sh, Job::Buildtime(b), requester),
        Request::Bake(b) => start(sh, Job::Bake(b), requester),
        Request::Build(b) => start(sh, Job::Build(BuildJob::Image(b)), requester),
        Request::Check(c) => start(sh, Job::Build(BuildJob::Check(c)), requester),
        Request::Test(t) => start(sh, Job::Build(BuildJob::Test(t)), requester),
        Request::Wait { id, timeout, until } => {
            let timeout = timeout.map(Duration::from_secs_f64);
            match until {
                Some(_) => wait_running(sh, &id, timeout),
                None => wait(sh, &id, timeout),
            }
        }
        Request::Stop { id } => stop(sh, &id),
        Request::Clean { all } => clean(sh, all),
        Request::KacheStatus {} => Ok(super::kache::status()),
        Request::KacheUpdate {} | Request::KacheLimit { .. } => {
            ensure!(cfg.managed, "cache maintenance requires an installed lab LaunchAgent");
            let _lock = activity_lock(&cfg.root)?;
            ensure!(!sh.player.lock().unwrap().holds(), "busy: lab held for the player");
            match r {
                Request::KacheLimit { gib } => super::kache::set_limit(gib),
                _ => super::kache::update(cfg.disk_floor),
            }
        }
        Request::Agent {
            id,
            args,
            timeout,
            stdin,
        } => agent_call(sh, &id, &args, timeout, stdin),
        Request::Games => player_games(sh),
        Request::PlayerAgent {
            pid,
            act: _,
            args,
            timeout,
            stdin,
        } => player_agent(sh, pid, &args, timeout, stdin),
        Request::Runs { limit } => {
            let mut all = disk_metas(cfg);
            let inner = sh.inner.lock().unwrap();
            for m in &mut all {
                if let Some(live) = inner.jobs.get(&m.id) {
                    *m = live.clone();
                }
            }
            let skip = limit.map_or(0, |n| all.len().saturating_sub(n));
            Ok(json!({ "runs": &all[skip..] }))
        }
        Request::Recordings => {
            let mut v = Vec::new();
            for e in fs::read_dir(cfg.dir("recordings"))?.flatten() {
                if let Ok(m) = read_manifest(&e.path()) {
                    v.push(m);
                }
            }
            v.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(json!({ "recordings": v }))
        }
        Request::Put {
            name,
            kind,
            hex,
            level,
            difficulty,
            commit,
        } => {
            let bytes = proto::from_hex(&hex)?;
            if kind.as_deref() == Some("pgo") {
                let p = cfg.dir("pgo").join(&name);
                ensure!(!p.exists(), "pgo/{name} exists; put it under another name");
                fs::write(&p, &bytes)?;
                return Ok(json!({ "path": p, "bytes": bytes.len() }));
            }
            let dir = cfg.dir("recordings").join(&name);
            ensure!(
                !dir.exists(),
                "recording {name} exists; put it under another name"
            );
            fs::create_dir(&dir)?;
            fs::write(dir.join(INPUT_FILE), &bytes)?;
            let m = Manifest {
                name: name.clone(),
                level,
                difficulty,
                commit,
                input: INPUT_FILE.into(),
                snapshot: None,
                created: now(),
                run: None,
            };
            fs::write(dir.join("manifest.json"), serde_json::to_vec_pretty(&m)?)?;
            Ok(json!({ "recording": m, "bytes": bytes.len() }))
        }
    }
}

struct Pending {
    id: String,
    job: Job,
    commit: Option<String>,
    requester: String,
}

enum Job {
    Run(RunReq),
    /// `h2 lab sim`: headless matches on the image, no game window.
    Sim(SimReq),
    /// `h2 lab buildtime`: timed Cargo builds in the lab's checkout; no
    /// game image.
    Buildtime(BuildtimeReq),
    /// `h2 lab bake`: lightmap bakes on the image into the host Mac's own
    /// data root, no game window.
    Bake(BakeReq),
    Build(BuildJob),
}

enum BuildJob {
    Image(BuildSpec),
    Check(proto::CheckReq),
    /// `h2 lab test`: `cargo xtask test` in the checkout; no image.
    Test(proto::TestReq),
}

/// What a job that builds no image builds: nothing, the host's own `h2`.
static NO_BUILD: BuildSpec = BuildSpec {
    rev: None,
    branch: None,
    features: Vec::new(),
    env: BTreeMap::new(),
};

impl Job {
    fn spec(&self) -> &BuildSpec {
        match self {
            Job::Run(r) => &r.build,
            Job::Sim(s) => &s.build,
            Job::Buildtime(_) => &NO_BUILD,
            Job::Bake(b) => &b.build,
            Job::Build(BuildJob::Image(b)) => b,
            Job::Build(BuildJob::Check(c)) => &c.build,
            Job::Build(BuildJob::Test(t)) => &t.build,
        }
    }
}

fn start(sh: &Arc<Shared>, mut job: Job, requester: &str) -> Result<Value> {
    let cfg = &sh.cfg;
    // A build-time job's revisions become commits now, so a branch that
    // moves while it queues doesn't change what it times.
    if let Job::Buildtime(b) = &mut job {
        for arm in &mut b.arms {
            arm.rev = resolve_rev(&cfg.repo, &arm.rev)?;
        }
    }
    // Everything that can be refused is refused before a job exists.
    let commit = match &job.spec().rev {
        Some(rev) => Some(resolve_rev(&cfg.repo, rev)?),
        None => None,
    };
    if let Some(name) = proto::pgo_from(&job.spec().env)? {
        ensure!(
            cfg.dir("pgo").join(name).is_file(),
            "no PGO profile pgo/{name} (h2 lab put --pgo FILE)"
        );
    }
    let mut level = None;
    if let Job::Run(r) = &job {
        level = r.level.clone();
        if let Some(d) = &r.dedicated {
            level = d.map.clone();
        }
        if let Some(b) = &r.bots {
            level = Some(b.map.clone());
        }
        if let Some(name) = &r.replay {
            let m = read_manifest(&cfg.dir("recordings").join(name))
                .with_context(|| format!("no recording {name} (h2 lab recordings)"))?;
            ensure!(
                m.snapshot.is_none(),
                "recording {name} starts from a snapshot, which this host can't restore yet"
            );
            level = level.or(m.level);
        }
        if let Some(name) = &r.record {
            ensure!(
                !cfg.dir("recordings").join(name).exists(),
                "recording {name} exists; pick another name"
            );
        }
        ensure!(
            level.is_some() || r.replay.is_none(),
            "replaying needs a level (the recording names none)"
        );
        if let Some(name) = &r.film {
            ensure!(
                !film_library(cfg, "", r).join(proto::film_file(name)).exists(),
                "film {name} exists in the host's film library; pick another name"
            );
        }
    }
    let mut inner = sh.inner.lock().unwrap();
    if let Job::Run(run) = &job && let Some(name) = &run.record {
        ensure!(
            !inner.jobs.values().any(|m| !is_final(&m.state) && m.request["record"].as_str() == Some(name.as_str())),
            "recording {name} already has a pending job"
        );
    }
    if let Job::Run(run) = &job && let Some(name) = &run.film {
        ensure!(
            !inner.jobs.values().any(|m| !is_final(&m.state)
                && m.request["film"].as_str() == Some(name.as_str())
                && !m.request["fresh_data"].as_bool().unwrap_or(false)
                && !run.fresh_data),
            "film {name} already has a pending job"
        );
    }
    let lock = if inner.activity.is_none() {
        Some(activity_lock(&cfg.root)?)
    } else {
        None
    };
    let id = next_id(cfg, &inner);
    fs::create_dir_all(cfg.dir("runs").join(&id))?;
    let (kind, name, request) = match &job {
        Job::Run(r) => ("run", Some(r.name.clone()), serde_json::to_value(r)?),
        Job::Sim(s) => {
            // The uploaded files are in the run's `sim/*/in/`, not in every
            // metadata write and listing.
            let mut request = serde_json::to_value(s)?;
            request["files"] = json!(s.files.keys().collect::<Vec<_>>());
            ("sim", Some(s.name.clone()), request)
        }
        Job::Buildtime(b) => ("buildtime", Some(b.name.clone()), serde_json::to_value(b)?),
        Job::Bake(b) => ("bake", Some(b.name.clone()), serde_json::to_value(b)?),
        Job::Build(BuildJob::Image(b)) => ("build", None, serde_json::to_value(b)?),
        Job::Build(BuildJob::Check(c)) => ("check", None, serde_json::to_value(c)?),
        Job::Build(BuildJob::Test(t)) => ("test", Some(t.name.clone()), serde_json::to_value(t)?),
    };
    let m = Meta {
        id: id.clone(),
        kind: kind.into(),
        name,
        state: "queued".into(),
        request,
        commit: commit.clone(),
        build_env: job.spec().env.clone(),
        level,
        created: now(),
        ..Meta::default()
    };
    write_meta(cfg, &m)?;
    inner.jobs.insert(id.clone(), m.clone());
    inner.queue.push_back(Pending {
        id: id.clone(),
        job,
        commit,
        requester: requester.to_owned(),
    });
    if let Some(lock) = lock {
        inner.activity = Some(lock);
        let sh = Arc::clone(sh);
        std::thread::spawn(move || drain_queue(&sh));
    }
    drop(inner);
    sh.cv.notify_all();
    Ok(json!({ "id": id, "job": m }))
}

fn drain_queue(sh: &Arc<Shared>) {
    loop {
        let inner = sh.inner.lock().unwrap();
        if inner.queue.is_empty() {
            let mut inner = inner;
            inner.activity = None;
            return;
        }
        if mem_watch::pressure() == Some(true) {
            drop(sh.cv.wait_timeout(inner, Duration::from_secs(2)).unwrap());
            continue;
        }
        drop(inner);
        // The player's game comes first: the queue waits while one is open
        // that didn't answer Keep running (host/player.rs).
        if player::holds(sh) {
            let inner = sh.inner.lock().unwrap();
            drop(sh.cv.wait_timeout(inner, player::INTERVAL).unwrap());
            continue;
        }
        let mut inner = sh.inner.lock().unwrap();
        let Some(pending) = inner.queue.pop_front() else {
            continue;
        };
        inner.active = Some(Active {
            id: pending.id.clone(),
            pgid: None,
            stop: false,
            pause: false,
            memory_wake: None,
        });
        drop(inner);
        execute(sh, pending);
    }
}

fn next_id(cfg: &HostConfig, inner: &Inner) -> String {
    let on_disk = fs::read_dir(cfg.dir("runs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|s| s.parse::<u64>().ok()));
    let in_mem = inner.jobs.keys().filter_map(|k| k.parse::<u64>().ok());
    format!("{:04}", on_disk.chain(in_mem).max().map_or(1, |n| n + 1))
}

fn resolve_rev(repo: &Path, rev: &str) -> Result<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("{rev}^{{commit}}"))
        .output()
        .context("running git")?;
    ensure!(
        o.status.success(),
        "{rev} is not a commit in {} (h2 lab sync imports branches as lab/<name>)",
        repo.display()
    );
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

impl Shared {
    fn update(&self, id: &str, f: impl FnOnce(&mut Meta)) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(m) = inner.jobs.get_mut(id) {
            f(m);
            let _ = write_meta(&self.cfg, m);
        }
        drop(inner);
        self.cv.notify_all();
    }

    fn stop_requested(&self, id: &str) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.active.as_ref().is_some_and(|a| a.id == id && a.stop)
    }

    /// Whether a game the consent check found is this host's running job.
    fn owns_game(&self, socket: Option<&Path>, pid: Option<u32>) -> bool {
        let inner = self.inner.lock().unwrap();
        let group = pid
            .and_then(|pid| i32::try_from(pid).ok())
            .filter(|&pid| pid > 0)
            .map(|pid| {
                // SAFETY: getpgid only queries the process group of a positive PID.
                unsafe { libc::getpgid(pid) }
            });
        inner.active.as_ref().is_some_and(|active| {
            inner.jobs.get(&active.id).is_some_and(|m| m.state == "running")
                && ((group.is_some() && group == active.pgid)
                    || socket.is_some_and(|path| {
                        path == agent_socket_path(&self.cfg, &active.id).as_path()
                    }))
        })
    }

    /// Runs one step of job `id` in its own process group, so stop reaches
    /// what it starts (cargo's rustc, the game's helpers) too.
    fn step(&self, id: &str, cmd: Command, log: &File) -> Result<std::process::ExitStatus> {
        self.step_with(id, cmd, log, |child| Ok(child.wait()?))
    }

    /// [`Self::step`], waiting for the child with `wait`.
    fn step_with(
        &self,
        id: &str,
        mut cmd: Command,
        log: &File,
        wait: impl FnOnce(&mut std::process::Child) -> Result<std::process::ExitStatus>,
    ) -> Result<std::process::ExitStatus> {
        cmd.stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?)
            .process_group(0);
        // Publish the process group before a stop can observe this spawn. A
        // stop between steps must prevent the next child from starting at all.
        let mut inner = self.inner.lock().unwrap();
        let Some(active) = inner.active.as_mut().filter(|a| a.id == id && !a.stop) else {
            return Err(Stopped.into());
        };
        let mut child = cmd
            .spawn()
            .with_context(|| format!("starting {:?}", cmd.get_program()))?;
        let pgid = child.id() as i32;
        active.pgid = Some(pgid);
        if let Some(wake) = &active.memory_wake {
            let _ = wake.send(memory::Event::Step);
        }
        drop(inner);
        let status = wait(&mut child)?;
        let stopped = {
            let mut inner = self.inner.lock().unwrap();
            match inner.active.as_mut() {
                Some(a) if a.id == id => {
                    a.pgid = None;
                    a.stop
                }
                _ => false,
            }
        };
        // Whatever the group left behind goes with it.
        // SAFETY: as above; the group may be gone already.
        unsafe { libc::kill(-pgid, libc::SIGKILL) };
        if stopped {
            return Err(Stopped.into());
        }
        Ok(status)
    }
}

/// A built image: the `h2` to run it with and its environment.
struct Image {
    h2: PathBuf,
    out: Option<PathBuf>,
    env: BTreeMap<String, String>,
}

enum JobOutcome {
    Finished(Option<std::process::ExitStatus>),
    Skipped(&'static str),
    /// The player allowed the job but the lab couldn't close their game:
    /// the job goes back to the front of the queue, held until the game
    /// closes. The note says why.
    Held(String),
}

/// Runs the active job `pending` and records how it ended. A job the
/// player paused, or allowed while the lab couldn't close their game, goes
/// back to the front of the queue instead.
fn execute(sh: &Arc<Shared>, pending: Pending) {
    let Pending {
        id,
        job,
        commit,
        requester,
    } = &pending;
    let id = id.as_str();
    let t = Instant::now();
    sh.update(id, |m| {
        m.disk_free_bytes_at_start = build_cache::disk(&sh.cfg.root).map(|d| d.free_bytes);
    });
    let watch = player::Watch::new(takeover_request(
        job,
        commit.as_deref(),
        requester,
        false,
        sh.cfg.takeover.timeout_seconds,
    ));
    let (outcome, memory_error) = memory::supervise(sh, id, job, watch, || {
        run_job(sh, id, job, commit.as_deref(), requester, t)
    });
    let (state, error) = match &outcome {
        Ok(JobOutcome::Finished(Some(st))) if st.success() => ("done", None),
        Ok(JobOutcome::Finished(Some(st))) => (
            "failed",
            Some(match (st.code(), st.signal()) {
                (Some(mem_watch::MEMORY_LIMIT_EXIT), _) => {
                    format!("memory limit: game watchdog exited; see runs/{id}/mem/")
                }
                (Some(c), _) => format!("exit {c}"),
                (_, Some(s)) => format!("signal {s}"),
                _ => "failed".into(),
            }),
        ),
        Ok(JobOutcome::Finished(None)) => ("done", None),
        Ok(JobOutcome::Skipped(_)) => ("skipped", None),
        Ok(JobOutcome::Held(_)) => ("queued", None),
        Err(e) if e.is::<Stopped>() => ("stopped", None),
        Err(e) => ("failed", Some(format!("{e:#}"))),
    };
    let run_dir = sh.cfg.dir("runs").join(id);
    // A test job's counts and failures, from its log (none before the
    // checkout started it).
    let tests = matches!(job, Job::Build(BuildJob::Test(_)))
        .then(|| fs::read(run_dir.join(testrun::LOG)).ok())
        .flatten()
        .map(|log| testrun::TestSummary::parse(&String::from_utf8_lossy(&log)));
    let summary = if let Some(t) = &tests {
        t.lines()
    } else if matches!(job, Job::Buildtime(_)) {
        // The table without its crates column.
        fs::read_to_string(run_dir.join(super::buildtime::TSV))
            .map(|t| super::buildtime::summary_lines(&t))
            .unwrap_or_default()
    } else if matches!(job, Job::Sim(_)) {
        // The benchmark's table and hash verdict, not frame stats.
        fs::read_to_string(run_dir.join(simbench::SUMMARY_TEXT))
            .map(|t| t.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    } else if matches!(job, Job::Bake(_)) {
        // The counts of the bake's statuses and the BSPs that failed.
        fs::read_to_string(run_dir.join(super::bake::TSV))
            .map(|t| super::bake::summary_lines(&t))
            .unwrap_or_default()
    } else {
        File::open(run_dir.join("run.log"))
            .and_then(|log| summarize(BufReader::new(log)))
            .unwrap_or_default()
    };
    let mut held = None;
    let (status, skip_reason) = match outcome {
        Ok(JobOutcome::Finished(status)) => (status, None),
        Ok(JobOutcome::Skipped(reason)) => (None, Some(reason.to_owned())),
        Ok(JobOutcome::Held(note)) => {
            held = Some(note);
            (None, None)
        }
        Err(_) => (None, None),
    };
    // A stopped game exits through its SIGTERM handler or the signal.
    let state = if state == "failed" && sh.stop_requested(id) {
        "stopped"
    } else {
        state
    };
    let postmortem = (memory_error.is_some() || (state == "failed" && status.is_some()))
        .then(|| Summary::read(&run_dir.join("mem")));
    let _ = fs::remove_dir_all(sh.cfg.dir("scratch").join(id));
    let _ = fs::remove_file(agent_socket_path(&sh.cfg, id));
    let mut inner = sh.inner.lock().unwrap();
    let paused = state == "stopped"
        && memory_error.is_none()
        && inner.active.as_ref().is_some_and(|a| a.id == id && a.pause);
    if paused || held.is_some() {
        if let Some(m) = inner.jobs.get_mut(id) {
            m.player.extend(held);
            *m = requeued(m);
            let _ = write_meta(&sh.cfg, m);
        }
        inner.active = None;
        inner.queue.push_front(pending);
        drop(inner);
        sh.cv.notify_all();
        return;
    }
    if let Some(m) = inner.jobs.get_mut(id) {
        m.state = if memory_error.is_some() { "failed" } else { state }.into();
        m.error = memory_error.or(error);
        m.skip_reason = skip_reason;
        m.duration_s = Some(t.elapsed().as_secs_f64());
        m.exit_code = status.and_then(|s| s.code());
        m.signal = status.and_then(|s| s.signal());
        m.summary = summary;
        m.summary.extend(m.player.iter().cloned());
        m.tests = tests;
        m.postmortem = postmortem;
        if write_meta(&sh.cfg, m).is_ok() {
            inner.jobs.remove(id);
        }
    }
    if inner.active.as_ref().is_some_and(|a| a.id == id) {
        inner.active = None;
    }
    drop(inner);
    sh.cv.notify_all();
}

/// Job `m` back in the queue after the player paused it: its request and
/// notes, none of the stopped attempt's progress.
fn requeued(m: &Meta) -> Meta {
    Meta {
        id: m.id.clone(),
        name: m.name.clone(),
        kind: m.kind.clone(),
        state: "queued".into(),
        request: m.request.clone(),
        commit: m.commit.clone(),
        build_env: m.build_env.clone(),
        level: m.level.clone(),
        created: m.created,
        notes: m.notes.clone(),
        player: m.player.clone(),
        ..Meta::default()
    }
}

/// A coarse estimate for the player. A run without a frame limit can
/// continue until the driver stops it.
fn takeover_request(
    job: &Job,
    commit: Option<&str>,
    requester: &str,
    builds_image: bool,
    timeout_seconds: u32,
) -> TakeoverRequest {
    const BUILD_SECONDS: u32 = 20 * 60;
    let build_seconds = if builds_image { BUILD_SECONDS } else { 0 };
    let (operation, estimate_seconds) = match job {
        Job::Build(_) => (Operation::Build, build_seconds),
        // A sim has no frame limit to estimate from.
        Job::Sim(_) => (Operation::Sim, 0),
        // Revisions times cases of builds: no estimate.
        Job::Buildtime(_) => (Operation::Build, 0),
        // BSPs times their trace and tier: no estimate.
        Job::Bake(_) => (Operation::Bake, 0),
        Job::Run(run) => {
            let frames = run
                .env
                .get("H2_BOOT_STOP_AT_PRESENT")
                .and_then(|n| n.parse::<u64>().ok())
                .or(run.frames);
            let seconds = frames.map_or(0, |frames| {
                let fps = run.args.windows(2).rev().find_map(|pair| {
                    (pair[0] == "--fps").then_some(&pair[1])
                });
                let fps = fps
                    .or_else(|| run.env.get("H2_FPS"))
                    .and_then(|fps| fps.parse::<u64>().ok())
                    .filter(|&fps| fps > 0)
                    .unwrap_or(30);
                let run_seconds = frames.div_ceil(fps).saturating_add(30);
                u32::try_from(run_seconds).unwrap_or(u32::MAX).saturating_add(build_seconds)
            });
            (Operation::Run, seconds)
        }
    };
    // Builds carry no name of their own.
    let name = match job {
        Job::Run(run) => run.name.clone(),
        Job::Sim(sim) => sim.name.clone(),
        Job::Buildtime(b) => b.name.clone(),
        Job::Bake(b) => b.name.clone(),
        Job::Build(BuildJob::Image(_)) => "Image build".into(),
        Job::Build(BuildJob::Check(_)) => "Cargo check".into(),
        Job::Build(BuildJob::Test(t)) => t.name.clone(),
    };
    let spec = job.spec();
    let source = match (commit, &spec.rev) {
        (Some(commit), Some(rev)) => match &spec.branch {
            Some(branch) => TakeoverSource::Branch {
                name: branch.clone(),
                commit: commit.chars().take(12).collect(),
            },
            None => TakeoverSource::Rev {
                rev: rev.clone(),
                commit: commit.chars().take(12).collect(),
            },
        },
        // The host's own image, as installed. Its checkout's commit is
        // known only when this binary was built with one.
        _ => TakeoverSource::Current {
            commit: option_env!("H2_BUILD_SHA").map(str::to_owned),
        },
    };
    let (level, own_data) = match job {
        Job::Run(run) => (run.level.clone(), run.own_data),
        // A bake writes into the player's own data root.
        Job::Bake(_) => (None, true),
        _ => (None, false),
    };
    TakeoverRequest {
        ask: Default::default(),
        requester: requester.to_owned(),
        name,
        operation,
        builds_image,
        source,
        level,
        own_data,
        estimate_seconds,
        timeout_seconds,
        alongside: offers_alongside(job),
    }
}

/// Whether the player may start `job` next to their open game. A job whose
/// numbers need a quiet machine (a sim benchmark, `h2 lab bench`, a
/// profiled run) may not.
fn offers_alongside(job: &Job) -> bool {
    match job {
        Job::Sim(_) | Job::Buildtime(_) => false,
        // A bake takes the GPU and gigabytes of memory for minutes a BSP.
        Job::Bake(_) => false,
        Job::Run(run) => !(run.bench || run.perf),
        Job::Build(_) => true,
    }
}

/// The note a job gets when the player starts it next to their game.
const ALONGSIDE_NOTE: &str = "player: kept their game open; the job ran alongside it";

/// `kept`: the games this job already runs alongside, so its second consent
/// doesn't ask about them again.
fn request_takeover(
    sh: &Shared,
    id: &str,
    request: TakeoverRequest,
    kept: &Mutex<Vec<takeover::GameKey>>,
) -> Result<Option<JobOutcome>> {
    let name = request.name.clone();
    let before = kept.lock().unwrap().clone();
    let outcome = sh.takeover.admit(
        request,
        &before,
        |phase| sh.update(id, |m| m.state = phase.into()),
        || sh.stop_requested(id),
        |socket, pid| sh.owns_game(socket, pid),
    );
    match outcome {
        _ if sh.stop_requested(id) => Err(Stopped.into()),
        takeover::Outcome::Proceed => Ok(None),
        takeover::Outcome::Alongside(games) => {
            let fresh = games.iter().any(|g| !before.contains(g));
            {
                // The game counts as already asked: Keep running.
                let mut player = sh.player.lock().unwrap();
                for game in &games {
                    player.keep_running(game.clone());
                }
            }
            *kept.lock().unwrap() = games;
            if fresh {
                eprintln!("lab: job {id}: {ALONGSIDE_NOTE}");
                sh.update(id, |m| m.player.push(ALONGSIDE_NOTE.into()));
            }
            Ok(None)
        }
        takeover::Outcome::Skipped(reason) => Ok(Some(JobOutcome::Skipped(reason))),
        takeover::Outcome::Stopped => Err(Stopped.into()),
        takeover::Outcome::Held { reason, game } => {
            // The queue waits for that game to close (host/player.rs).
            sh.player.lock().unwrap().hold(game);
            let note = format!("player: {reason}");
            eprintln!("lab: job {id}: {note}");
            // The installed host tells the player on the Mac; a host run
            // by hand (and the tests') has only its log.
            if sh.cfg.managed {
                player::tell(&name, &reason);
            }
            Ok(Some(JobOutcome::Held(note)))
        }
    }
}

fn run_job(
    sh: &Arc<Shared>,
    id: &str,
    job: &Job,
    commit: Option<&str>,
    requester: &str,
    started: Instant,
) -> Result<JobOutcome> {
    let cfg = &sh.cfg;
    let run_dir = cfg.dir("runs").join(id);
    let kept = Mutex::new(Vec::new());
    let consent = |builds_image| {
        request_takeover(
            sh,
            id,
            takeover_request(job, commit, requester, builds_image, cfg.takeover.timeout_seconds),
            &kept,
        )
    };
    // Checks always run, including at a commit with a cached image. Keep
    // them out of image planning, variant locking and receipt updates.
    if let Job::Build(BuildJob::Check(c)) = job {
        if let Some(skipped) = consent(false)? {
            return Ok(skipped);
        }
        let commit = commit.context("Cargo check needs a resolved commit")?;
        sh.update(id, |m| {
            m.state = "building".into();
            m.build_elapsed_s = Some(started.elapsed().as_secs_f64());
        });
        let log = File::create(run_dir.join("build.log"))?;
        check_packages(sh, id, commit, &c.packages, &log)?;
        return Ok(JobOutcome::Finished(None));
    }
    // Tests too: the checkout at the commit, the one target, no image.
    if let Job::Build(BuildJob::Test(t)) = job {
        if let Some(skipped) = consent(false)? {
            return Ok(skipped);
        }
        let commit = commit.context("a test job needs a resolved commit")?;
        sh.update(id, |m| {
            m.state = "running".into();
            m.run_elapsed_s = Some(started.elapsed().as_secs_f64());
        });
        let log = File::create(run_dir.join(testrun::LOG))?;
        let status = test_packages(sh, id, commit, t, &log)?;
        return Ok(JobOutcome::Finished(Some(status)));
    }
    let planned = commit.map(|c| plan_image(cfg, job.spec(), c)).transpose()?;
    let builds_image = planned.as_ref().is_some_and(|p| !p.cached);
    if (builds_image || !matches!(job, Job::Build(_))) && let Some(skipped) = consent(builds_image)? {
        return Ok(skipped);
    }
    let image = match (commit, planned) {
        (Some(c), Some(planned)) => {
            sh.update(id, |m| {
                m.state = "building".into();
                m.build_elapsed_s = Some(started.elapsed().as_secs_f64());
            });
            let log = File::create(run_dir.join("build.log"))?;
            ensure_image(sh, id, job.spec(), c, planned, &log)?
        }
        _ => Image {
            h2: cfg.h2.clone(),
            out: cfg.out.clone(),
            env: BTreeMap::new(),
        },
    };
    if matches!(job, Job::Build(_)) {
        return Ok(JobOutcome::Finished(None));
    }
    // A player can open the game during a long build. Ask before starting
    // the run too if there was an uncached build in between.
    if builds_image && let Some(skipped) = consent(false)? {
        return Ok(skipped);
    }
    let run = match job {
        Job::Run(run) => run,
        Job::Sim(sim) => return run_sim(sh, id, sim, &image, started),
        Job::Buildtime(b) => return buildtime::run(sh, id, b, started),
        Job::Bake(b) => return run_bake(sh, id, b, &image, started),
        Job::Build(_) => unreachable!("builds returned above"),
    };
    if let Some(d) = &run.dedicated {
        return dedicated::run(sh, id, run, d, &image, started);
    }
    let mut log = File::create(run_dir.join("run.log"))?;
    writeln!(log, "lab job {id} · {}", run.name)?;
    if run.own_data || run.serve || run.bench {
        install_sources(sh, id, &image, &log)?;
    }
    let cmd = match &run.bots {
        Some(b) => bots_command(cfg, id, run, b, &image, commit)?,
        None => play_command(cfg, id, run, &image, commit)?,
    };
    let sock = agent_socket_path(cfg, id);
    sh.update(id, |m| {
        m.state = "running".into();
        m.run_elapsed_s = Some(started.elapsed().as_secs_f64());
        m.agent_socket = Some(sock.display().to_string());
        m.h2 = Some(image.h2.display().to_string());
    });
    let run_log = run_dir.join("run.log");
    let mut lingered = None;
    let stepped = sh.step_with(id, cmd, &log, |child| {
        keep_display_awake(child.id());
        let (st, outcome) = wait_game(child, &run_log, GAME_EXIT_GRACE, sh.cfg.grace)?;
        lingered = outcome;
        Ok(st)
    });
    // Keep the film however the game ended: `h2 lab stop` is the usual end
    // of a `--serve` recording, and a `--fresh-data` root is removed next.
    if run.film.is_some() {
        let (film_id, notes) = keep_film(cfg, id, run);
        sh.update(id, |m| {
            m.film_id = film_id;
            m.notes.extend(notes);
        });
    }
    let st = stepped?;
    if let Some(outcome) = lingered {
        let note = format!(
            "the game reported its outcome ({outcome}) but had not exited {} s later; \
             the lab stopped it",
            GAME_EXIT_GRACE.as_secs()
        );
        let _ = writeln!(log, "lab: {note}");
        sh.update(id, |m| m.notes.push(note));
    }
    if let Some(name) = &run.record {
        let input = cfg.dir("recordings").join(name).join(INPUT_FILE);
        if !input.is_file() {
            sh.update(id, |m| {
                m.notes
                    .push(format!("recording {name}: the game wrote no input log"))
            });
        }
    }
    Ok(JobOutcome::Finished(Some(st)))
}

/// A sim benchmark: `h2 sim run` (or `batch`) of the uploaded file once per
/// arm and repeat, one after another in the order [`simbench::schedule`]
/// gives, each in `runs/<id>/sim/<arm>-r<N>/`. Per-run data directories go
/// as each step ends; the reports, logs and the summary stay
/// (docs/apps/cli/lab.md, "Sim benchmarks").
fn run_sim(
    sh: &Arc<Shared>,
    id: &str,
    sim: &SimReq,
    image: &Image,
    started: Instant,
) -> Result<JobOutcome> {
    let cfg = &sh.cfg;
    let run_dir = cfg.dir("runs").join(id);
    let mut log = File::create(run_dir.join("run.log"))?;
    writeln!(log, "lab job {id} · {}", sim.name)?;
    simbench::check_entry(sim)?;
    // The driver's bot meshes, in a data root of the job's own.
    let job_data = run_dir.join("sim-data");
    let data = if sim.data.is_empty() {
        cfg.data.clone()
    } else {
        simbench::stage_data(&job_data, &cfg.data, &sim.data)?;
        job_data.clone()
    };
    // A sweep is one step: the sweep itself plays every match.
    let plan = simbench::schedule(sim.arms.len(), if sim.sweep { 1 } else { sim.repeat });
    sh.update(id, |m| {
        m.state = "running".into();
        m.run_elapsed_s = Some(started.elapsed().as_secs_f64());
        m.h2 = Some(image.h2.display().to_string());
    });
    let mut steps = Vec::new();
    let mut stopped = None;
    for (n, &(arm, repeat)) in plan.iter().enumerate() {
        let name = simbench::step_name(&sim.arms[arm].name, repeat);
        let dir = run_dir.join("sim").join(&name);
        writeln!(log, "lab: sim run {}/{}: {name}", n + 1, plan.len())?;
        let t = Instant::now();
        let ran = sim_command(cfg, id, sim, &sim.arms[arm], image, &data, &dir).and_then(|cmd| {
            let step_log = File::create(dir.join("sim.log"))?;
            sh.step(id, cmd, &step_log)
        });
        // The 1.3 GB data directories go whether or not the run finished.
        simbench::remove_run_data(&dir);
        let mut error = match ran {
            Err(e) if e.is::<Stopped>() => {
                stopped = Some(e);
                break;
            }
            Err(e) => Some(format!("{e:#}")),
            Ok(st) if !st.success() => Some(match (st.code(), st.signal()) {
                (Some(c), _) => format!("exit {c}"),
                (_, Some(s)) => format!("signal {s}"),
                _ => "failed".into(),
            }),
            Ok(_) => None,
        };
        let (reports, bad) = simbench::collect_reports(&dir);
        if error.is_none() && !bad.is_empty() {
            error = Some(format!("unreadable report: {}", bad.join("; ")));
        } else if error.is_none() && reports.is_empty() {
            error = Some("no report.json".into());
        }
        // A match without the nav mesh ran, but not as a bot match: the
        // bots stood still and its speed means nothing.
        if error.is_none() {
            let log_text = fs::read(dir.join("sim.log")).unwrap_or_default();
            error = simbench::nav_problem(&reports, &String::from_utf8_lossy(&log_text));
        }
        writeln!(
            log,
            "lab: sim run {name}: {} in {:.1} s ({} report(s))",
            error.as_deref().map_or("ok".to_owned(), |e| format!("failed, {e}")),
            t.elapsed().as_secs_f64(),
            reports.len()
        )?;
        steps.push(simbench::StepResult {
            arm,
            repeat,
            ok: error.is_none(),
            error,
            reports,
        });
    }
    let _ = fs::remove_dir_all(&job_data);
    let (text, json) = if let (true, Some(step)) = (sim.sweep, steps.first()) {
        // A sweep's winners, not a hash comparison of unlike matches.
        let step_dir = run_dir.join("sim").join(simbench::step_name(&sim.arms[step.arm].name, step.repeat));
        let out = simbench::sweep_out_dir(sim, &step_dir.join("in")).unwrap_or(step_dir);
        let (text, json) = simbench::sweep_summary(sim, step, &out);
        (text, serde_json::to_value(json)?)
    } else {
        let summary = simbench::summarize(sim, &steps);
        (summary.render(), serde_json::to_value(&summary)?)
    };
    fs::write(run_dir.join(simbench::SUMMARY_TEXT), &text)?;
    fs::write(run_dir.join(simbench::SUMMARY_JSON), serde_json::to_vec_pretty(&json)?)?;
    write!(log, "{text}")?;
    if let Some(e) = stopped {
        return Err(e);
    }
    let failed = steps.iter().filter(|s| !s.ok).count();
    if failed > 0 {
        let note = format!(
            "{failed} of {} sim runs failed (runs/{id}/sim/<arm>-r<N>/sim.log)",
            steps.len()
        );
        sh.update(id, |m| m.notes.push(note));
    }
    Ok(JobOutcome::Finished(Some(status_for_outcome(if failed == 0 {
        "Returned"
    } else {
        "Failed"
    }))))
}

/// `h2 sim run <file> --report <dir>/report.json` (or `h2 sim batch <file>`)
/// on the lab's image and data, with the arm's `H2_FEATURES`, cleaned of the
/// host's own `H2_*` variables like a game run. Writes the step's input
/// files first; the sim never builds, so the image must be the one the job
/// built (`H2_OPT` and the rest of the build environment come with it).
fn sim_command(
    cfg: &HostConfig,
    id: &str,
    sim: &SimReq,
    arm: &SimArm,
    image: &Image,
    data: &Path,
    dir: &Path,
) -> Result<Command> {
    let inputs = dir.join("in");
    simbench::write_inputs(&inputs, &sim.files)?;
    let mut cmd = Command::new(&image.h2);
    cmd.arg("sim")
        .arg(if sim.sweep {
            "sweep"
        } else if sim.batch {
            "batch"
        } else {
            "run"
        })
        .arg(inputs.join(&sim.file))
        .arg("--disc")
        .arg(&cfg.disc);
    if let Some(out) = &image.out {
        cmd.arg("--out").arg(out);
    }
    cmd.arg("--data").arg(data);
    if sim.batch || sim.sweep {
        // One at a time unless asked: these are benchmarks.
        cmd.arg("--parallel").arg(sim.parallel.unwrap_or(1).to_string());
        if simbench::sweep_is_bot(sim) {
            // Beside the run's reports, where the fetch brings it back
            // (the sweep also writes <out>/best-params.toml).
            let run_dir = dir.parent().and_then(Path::parent).unwrap_or(dir);
            cmd.arg("--out-params").arg(run_dir.join("best-params.toml"));
        }
    } else {
        cmd.arg("--report").arg(dir.join("report.json"));
    }
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(|k| k.starts_with("H2_")) {
            cmd.env_remove(k);
        }
    }
    cmd.envs(&image.env).envs(&sim.env);
    if let Some(f) = &arm.features {
        cmd.env("H2_FEATURES", f);
    }
    cmd.env("H2_LAB_JOB_ID", id).env("H2_LAB_JOB_NAME", &sim.name);
    cmd.current_dir(dir);
    Ok(cmd)
}

/// A lightmap bake (`h2 lab bake`, docs/apps/cli/lab-bakes.md): one
/// `h2 lighting lightmaps` on the job's image at nice +15, its progress in
/// `run.log` and a row a BSP in `runs/<id>/bake.tsv`. The
/// bake goes into the host Mac's own data root (no `--data`), where its
/// `h2 play` reads `lightmaps/`; `h2 lab stop` ends it like a run, and the
/// job run again keeps every bundle it wrote.
fn run_bake(
    sh: &Arc<Shared>,
    id: &str,
    bake: &BakeReq,
    image: &Image,
    started: Instant,
) -> Result<JobOutcome> {
    let cfg = &sh.cfg;
    let run_dir = cfg.dir("runs").join(id);
    let log = File::create(run_dir.join("run.log"))?;
    writeln!(&log, "lab job {id} · {}", bake.name)?;
    install_sources(sh, id, image, &log)?;
    let cmd = bake_command(cfg, id, bake, image, &run_dir);
    sh.update(id, |m| {
        m.state = "running".into();
        m.run_elapsed_s = Some(started.elapsed().as_secs_f64());
        m.h2 = Some(image.h2.display().to_string());
    });
    let st = sh.step(id, cmd, &log)?;
    Ok(JobOutcome::Finished(Some(st)))
}

/// `h2 lighting lightmaps` for `bake` ([`super::bake::verb_args`]) on the
/// job's image, niced, with the disc and the image the build made, cleaned
/// of the host's own `H2_*` variables but those an own-data run keeps
/// ([`proto::OWN_DATA_ENV`]: `H2_DATA` names the data root the player's
/// game reads).
fn bake_command(cfg: &HostConfig, id: &str, bake: &BakeReq, image: &Image, run_dir: &Path) -> Command {
    let mut cmd = cmd_drive::follow::niced(&image.h2);
    cmd.args(super::bake::verb_args(bake, &run_dir.join(super::bake::TSV)));
    cmd.arg("--disc").arg(&cfg.disc);
    if let Some(out) = &image.out {
        cmd.arg("--out").arg(out);
    }
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(|k| k.starts_with("H2_") && !proto::OWN_DATA_ENV.contains(&k)) {
            cmd.env_remove(k);
        }
    }
    cmd.envs(&image.env);
    cmd.env("H2_LAB_JOB_ID", id).env("H2_LAB_JOB_NAME", &bake.name);
    cmd.current_dir(run_dir);
    cmd
}

/// The disc folder `h2 import` reads: the one holding the Halo 2 disc image.
fn disc_dir(cfg: &HostConfig) -> PathBuf {
    cfg.disc.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The names in `disc`'s folder (a folder ends in `/`), sorted; empty when
/// it can't be read.
fn disc_folder(disc: &Path) -> Vec<String> {
    let Some(dir) = disc.parent() else { return vec![] };
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() { format!("{name}/") } else { name }
        })
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// `h2 import --disc <the disc's folder> --yes` on the job's image, niced,
/// with the environment of an own-data run ([`proto::OWN_DATA_ENV`]) so it
/// installs into the player's data root, like a bake. `--yes` installs only
/// what is new or stale, so a no-op is a dry look at each source.
fn import_command(cfg: &HostConfig, id: &str, image: &Image, run_dir: &Path) -> Command {
    let mut cmd = cmd_drive::follow::niced(&image.h2);
    cmd.arg("import").arg("--disc").arg(disc_dir(cfg)).arg("--yes");
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(|k| k.starts_with("H2_") && !proto::OWN_DATA_ENV.contains(&k)) {
            cmd.env_remove(k);
        }
    }
    cmd.envs(&image.env);
    cmd.env("H2_LAB_JOB_ID", id);
    cmd.current_dir(run_dir);
    cmd
}

/// Installs every new or stale source in the disc's folder before a job
/// that reads the player's maps, its output in the job log after an
/// `import |` prefix. A failure is a note on the job; only a stop ends it.
fn install_sources(sh: &Arc<Shared>, id: &str, image: &Image, log: &File) -> Result<()> {
    let run_dir = sh.cfg.dir("runs").join(id);
    let import_log = run_dir.join("import.log");
    let result = File::create(&import_log)
        .map_err(anyhow::Error::from)
        .and_then(|f| sh.step(id, import_command(&sh.cfg, id, image, &run_dir), &f));
    let mut log = log;
    for line in fs::read_to_string(&import_log).unwrap_or_default().lines() {
        let _ = writeln!(log, "import | {line}");
    }
    let _ = fs::remove_file(&import_log);
    let note = match result {
        Err(e) if e.is::<Stopped>() => return Err(e),
        Err(e) => format!("h2 import could not run: {e:#}; maps from the disc folder may be missing"),
        Ok(st) if !st.success() => {
            format!("h2 import failed ({st}); maps from the disc folder may be missing (see the import | lines of run.log)")
        }
        Ok(_) => return Ok(()),
    };
    let _ = writeln!(log, "lab: {note}");
    sh.update(id, |m| m.notes.push(note));
    Ok(())
}

/// How long a game may outlive its guest thread's exit before the lab stops
/// it. `h2 play` closes its window when a lab job's guest returns and exits
/// within its shutdown timeout; this is the backstop for a process that
/// still lingers.
const GAME_EXIT_GRACE: Duration = Duration::from_secs(60);

/// What the app shell logs when the guest thread ends
/// (`crates/apps/app/src/shell.rs`, `UserEvent::GuestExited`), followed by
/// the `GuestExit` in Debug form.
const GUEST_EXITED: &str = "app: guest thread exited: ";

/// The guest's outcome from one run log line, if it is the shell's
/// guest-exit line.
fn guest_exit_outcome(line: &str) -> Option<&str> {
    line.trim_end().strip_prefix(GUEST_EXITED)
}

/// The exit status a game that reported `outcome` would have had: success
/// for a guest that returned, exit 1 for one that failed or panicked.
fn status_for_outcome(outcome: &str) -> std::process::ExitStatus {
    // A wait status: the exit code sits in the second byte.
    std::process::ExitStatus::from_raw(if outcome == "Returned" { 0 } else { 1 << 8 })
}

/// Waits for the game `child` (its own process group leader) to exit,
/// watching `log` for the guest's outcome. A game still alive `grace` after
/// its guest thread exited is stopped (SIGTERM to the group, SIGKILL after
/// `kill_grace`) and finishes with the status that outcome implies; the
/// outcome is returned with it. A game that exits by itself returns its
/// own status and no outcome.
fn wait_game(
    child: &mut std::process::Child,
    log: &Path,
    grace: Duration,
    kill_grace: Duration,
) -> Result<(std::process::ExitStatus, Option<String>)> {
    let pgid = child.id() as i32;
    let mut reader = File::open(log).ok().map(BufReader::new);
    let mut line = Vec::new();
    let mut exited: Option<(String, Instant)> = None;
    loop {
        if let Some(st) = child.try_wait()? {
            return Ok((st, None));
        }
        if exited.is_none()
            && let Some(r) = reader.as_mut()
        {
            // Whole lines only: a partial one waits for its newline.
            loop {
                match r.read_until(b'\n', &mut line) {
                    Ok(n) if n > 0 && line.ends_with(b"\n") => {
                        if let Some(o) = guest_exit_outcome(&String::from_utf8_lossy(&line)) {
                            exited = Some((o.to_owned(), Instant::now()));
                            break;
                        }
                        line.clear();
                    }
                    _ => break,
                }
            }
        }
        if let Some((outcome, at)) = &exited
            && at.elapsed() >= grace
        {
            // SAFETY: the game's own process group.
            unsafe { libc::kill(-pgid, libc::SIGTERM) };
            let deadline = Instant::now() + kill_grace;
            while child.try_wait()?.is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            // SAFETY: as above; the group may be gone already.
            unsafe { libc::kill(-pgid, libc::SIGKILL) };
            child.wait()?;
            return Ok((status_for_outcome(outcome), Some(outcome.clone())));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Where a windowed lab game binds XNet: this Mac's LAN IPv4 (loopback
/// without a route, as the XNet HLE picks) at [`proto::LAB_BASE_PORT`], off
/// the ports of a game the player opens here.
fn lab_xnet_addr() -> SocketAddrV4 {
    SocketAddrV4::new(
        dedicated::route_ipv4().unwrap_or(Ipv4Addr::LOCALHOST),
        proto::LAB_BASE_PORT,
    )
}

/// The run's frame statistics (`frames.csv` in its directory), the frame
/// limit and the first present counted: set on the game's environment, which
/// `h2 bots test` passes on to its game.
fn frame_stats_env(cmd: &mut Command, run: &RunReq, run_dir: &Path) {
    if run.stats != Some(false) {
        cmd.env("H2_FRAME_STATS", "1")
            .env("H2_FRAME_STATS_CSV", run_dir.join("frames.csv"));
    }
    if let Some(n) = run.frames {
        cmd.env("H2_BOOT_STOP_AT_PRESENT", n.to_string());
    }
    if let Some(n) = run.stats_from {
        cmd.env("H2_FRAME_STATS_FROM", n.to_string());
    }
}

/// `h2 bots test --count N --map M` for a `--bots` run
/// (docs/apps/cli/lab.md, "Bot games"): the same flow as on a developer's Mac,
/// on the lab's image, with the run's frame CSV, agent socket, artifacts
/// and window title. Its logs and `progress.json` go to `runs/<id>/bots/`.
/// The game takes the graphics settings of the lab's data root. `--serve`
/// keeps the game open after the verdict until `h2 lab stop`.
fn bots_command(
    cfg: &HostConfig,
    id: &str,
    run: &RunReq,
    bots: &proto::Bots,
    image: &Image,
    commit: Option<&str>,
) -> Result<Command> {
    let run_dir = cfg.dir("runs").join(id);
    let logs = run_dir.join("bots");
    fs::create_dir_all(&logs)?;
    let revision = commit.unwrap_or(if cfg.explicit_h2 { "unknown" } else { app::BuildInfo::baked().sha });
    let sock = agent_socket_path(cfg, id);
    if let Some(dir) = sock.parent() {
        fs::create_dir_all(dir)?;
    }
    let _ = fs::remove_file(&sock);
    let mut cmd = Command::new(&image.h2);
    cmd.arg("bots")
        .arg("test")
        .arg("--disc")
        .arg(&cfg.disc)
        .args(["--count", bots.count.to_string().as_str(), "--map", bots.map.as_str()])
        .arg("--root")
        .arg(cfg.dir("scratch").join(id).join("bots"))
        .arg("--logs")
        .arg(&logs)
        .arg("--agent-socket")
        .arg(&sock)
        .arg("--title")
        .arg(proto::window_title(id, &run.name, revision))
        .arg("--settings-from")
        .arg(&cfg.data);
    if let Some(out) = &image.out {
        cmd.arg("--out").arg(out);
    }
    if run.serve {
        cmd.arg("--keep");
    }
    if !run.args.is_empty() {
        cmd.arg("--").args(&run.args);
    }
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(|k| k.starts_with("H2_")) {
            cmd.env_remove(k);
        }
    }
    cmd.envs(&image.env);
    frame_stats_env(&mut cmd, run, &run_dir);
    if run.perf {
        cmd.env("H2_PROFILE", run_dir.join("profile"));
        cmd.env("H2_PERF_FROM", "level");
    }
    cmd.envs(&run.env);
    cmd.env("H2_LAB_JOB_ID", id)
        .env("H2_LAB_JOB_NAME", &run.name)
        .env(agent_proto::OUT_ENV, &run_dir)
        .env("H2_MEM_REPORT_DIR", run_dir.join("mem"));
    cmd.current_dir(&run_dir);
    Ok(cmd)
}

/// `h2 play` for `run` with `image`, its environment cleaned of the host's
/// own `H2_*` variables so a run means the same whatever terminal the host
/// started in. Writes the recording's manifest when it records.
fn play_command(
    cfg: &HostConfig,
    id: &str,
    run: &RunReq,
    image: &Image,
    commit: Option<&str>,
) -> Result<Command> {
    let run_dir = cfg.dir("runs").join(id);
    let mut cmd = Command::new(&image.h2);
    cmd.arg("play").arg(&cfg.disc);
    // Earlier revisions also accept this flag. A current game supplies its
    // own baked SHA for --current, even when --h2 selects another binary.
    let revision = commit.unwrap_or_else(|| {
        if cfg.explicit_h2 {
            "unknown"
        } else {
            app::BuildInfo::baked().sha
        }
    });
    cmd.arg("--title")
        .arg(proto::window_title(id, &run.name, revision));
    if let Some(out) = &image.out {
        cmd.arg("--out").arg(out);
    }
    // `--own-data`: no `--data`, so the game takes its default data root
    // (and settings, Live accounts) like `h2 play` on this Mac.
    if let Some(data) = run_data_root(cfg, id, run) {
        if run.fresh_data {
            fs::create_dir_all(&data)?;
        }
        cmd.arg("--data").arg(data);
    }
    let mut level = run.level.clone();
    let mut difficulty = run.difficulty.clone();
    for (k, _) in std::env::vars_os() {
        let kept = |k: &str| run.own_data && proto::OWN_DATA_ENV.contains(&k);
        if k.to_str().is_some_and(|k| k.starts_with("H2_") && !kept(k)) {
            cmd.env_remove(k);
        }
    }
    cmd.envs(&image.env);
    if let Some(name) = &run.film {
        // The game records into the library its own `theater.play` reads
        // (the data root's films/, since H2_FILM_DIR is cleaned above).
        let dir = film_library(cfg, id, run);
        fs::create_dir_all(&dir)?;
        let path = dir.join(proto::film_file(name));
        ensure!(
            !path.exists(),
            "film {name} exists in the host's film library; pick another name"
        );
        cmd.arg("--film").arg(path);
    }
    frame_stats_env(&mut cmd, run, &run_dir);
    if let Some(name) = &run.replay {
        let dir = cfg.dir("recordings").join(name);
        let m = read_manifest(&dir)?;
        if level.is_none() {
            level = m.level.clone();
            difficulty = difficulty.or(m.difficulty.clone());
        }
        proto::check_name("input", &m.input)?;
        cmd.env("H2_INPUT_REPLAY", dir.join(&m.input));
    }
    if let Some(name) = &run.record {
        let dir = cfg.dir("recordings").join(name);
        fs::create_dir(&dir).with_context(|| format!("creating recording {name}"))?;
        let m = Manifest {
            name: name.clone(),
            level: level.clone(),
            difficulty: difficulty.clone(),
            commit: commit.map(Into::into),
            input: INPUT_FILE.into(),
            snapshot: None,
            created: now(),
            run: Some(id.into()),
        };
        fs::write(dir.join("manifest.json"), serde_json::to_vec_pretty(&m)?)?;
        cmd.env("H2_INPUT_RECORD", dir.join(INPUT_FILE));
    }
    if run.perf {
        cmd.env("H2_PROFILE", run_dir.join("profile"));
        cmd.env("H2_PERF_FROM", "level");
    }
    cmd.envs(&run.env);
    // `fresh`: an empty pipeline cache of the run's own, beside its logs.
    if run.env.get("H2_PIPELINE_CACHE").map(String::as_str) == Some(proto::PIPELINE_CACHE_FRESH) {
        cmd.env("H2_PIPELINE_CACHE", run_dir.join("pipeline-cache.jsonl"));
    }
    // The host owns the agent socket, the output root and the memory
    // report directory (proto::RUN_ENV).
    let sock = agent_socket_path(cfg, id);
    if let Some(dir) = sock.parent() {
        fs::create_dir_all(dir)?;
    }
    let _ = fs::remove_file(&sock);
    cmd.env("H2_LAB_JOB_ID", id)
        .env("H2_LAB_JOB_NAME", &run.name)
        .env(agent_proto::ENV, &sock)
        .env(agent_proto::OUT_ENV, &run_dir)
        .env("H2_MEM_REPORT_DIR", run_dir.join("mem"))
        .env("H2_XNET_ADDR", lab_xnet_addr().to_string());
    if let Some(l) = &level {
        cmd.arg("--level").arg(l);
        if let Some(d) = &difficulty {
            cmd.arg("--difficulty").arg(d);
        }
    }
    cmd.args(proto::variant_args(run));
    cmd.args(&run.args);
    cmd.current_dir(&run_dir);
    Ok(cmd)
}

/// The film library the run's game reads and records into: `films/` under
/// the data root it plays with (`h2 play --data`), which is the run's own
/// scratch root for `--fresh-data`.
fn film_library(cfg: &HostConfig, id: &str, run: &RunReq) -> PathBuf {
    run_data_root(cfg, id, run)
        .unwrap_or_else(content::store::default_data_root)
        .join("films")
}

/// The `--data` a run's game gets: the run's scratch root for
/// `--fresh-data`, none for `--own-data` (the game's default root), else the
/// lab's `data/`.
fn run_data_root(cfg: &HostConfig, id: &str, run: &RunReq) -> Option<PathBuf> {
    if run.own_data {
        None
    } else if run.fresh_data {
        Some(cfg.dir("scratch").join(id).join("data"))
    } else {
        Some(cfg.data.clone())
    }
}

/// Keeps the film a `--film` run recorded: a link or copy in `runs/<id>/`
/// (so `fetch` brings it back and a `--fresh-data` run's film survives its
/// scratch root), and its header ID read through the `film` crate. Returns
/// the ID and the notes for the job.
fn keep_film(cfg: &HostConfig, id: &str, run: &RunReq) -> (Option<String>, Vec<String>) {
    let Some(name) = &run.film else {
        return (None, vec![]);
    };
    let file = proto::film_file(name);
    let src = film_library(cfg, id, run).join(&file);
    let dest = cfg.dir("runs").join(id).join(&file);
    if !src.is_file() {
        return (None, vec![format!("film {name}: the game wrote no film")]);
    }
    // The film file and its stats container beside it.
    let keep = |src: &Path, dest: &Path| {
        fs::hard_link(src, dest).or_else(|_| fs::copy(src, dest).map(|_| ()))
    };
    let kept = keep(&src, &dest).and_then(|()| {
        let stats = film::file::stats_of(&src);
        if stats.is_file() { keep(&stats, &film::file::stats_of(&dest)) } else { Ok(()) }
    });
    if let Err(e) = kept {
        return (None, vec![format!("film {name}: keeping a copy in the run failed: {e}")]);
    }
    match film::LibraryEntry::read(&dest) {
        Ok(e) => (
            Some(e.meta.id.clone()),
            vec![format!(
                "film {name}: id {} ({} ticks); h2 lab run --serve, then theater.play {{\"id\":\"{}\"}}",
                e.meta.id, e.meta.length_ticks, e.meta.id
            )],
        ),
        Err(e) => (None, vec![format!("film {name}: header unreadable: {e:#}")]),
    }
}

/// Where run `id`'s game listens for the agent API: `<root>/a/<id>.sock`,
/// outside `runs/<id>` so a fetch never tars a socket, and short because a
/// Unix socket path is limited to about 100 bytes. A root too deep for that
/// gets `/tmp/h2lab-<hash of root>-<id>.sock` instead.
pub fn agent_socket_path(cfg: &HostConfig, id: &str) -> PathBuf {
    let p = cfg.dir("a").join(format!("{id}.sock"));
    if p.as_os_str().len() <= 100 {
        return p;
    }
    let h = hex_sha(cfg.root.as_os_str().as_encoded_bytes());
    PathBuf::from(format!("/tmp/h2lab-{}-{id}.sock", &h[..8]))
}

/// What `h2 lab games` lists and `h2 lab agent player` picks from: the
/// games listening in the host's agents directory, other than the lab's own
/// running job's. Read only; nothing is claimed and no stale socket removed.
fn player_found(sh: &Arc<Shared>) -> Vec<agent_proto::discover::Found> {
    let paths: Vec<PathBuf> = fs::read_dir(&sh.cfg.agents)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "sock") && agent_proto::discover::is_socket(p)
        })
        .collect();
    let mut found =
        agent_proto::discover::scan_paths(&paths, agent_proto::discover::PROBE_TIMEOUT, false);
    found.retain(|f| !sh.owns_game(Some(&f.path), f.pid));
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// `games`: pid, map and phase of each game the player has open.
fn player_games(sh: &Arc<Shared>) -> Result<Value> {
    let games: Vec<Value> = player_found(sh)
        .into_iter()
        .map(|f| {
            let at = f.status.as_ref().map(|s| &s.at);
            json!({
                "pid": f.pid,
                "socket": f.path,
                "map": f.map(),
                "phase": at.map(|a| format!("{:?}", a.phase).to_lowercase()),
                "paused": at.map(|a| a.paused),
                "tick": at.map(|a| a.tick.unwrap_or(a.ticks)),
                "note": f.note,
            })
        })
        .collect();
    Ok(json!({ "games": games }))
}

/// `player_agent`: the same `h2 agent` call as `agent`, on the one game the
/// player started (`pid` picks among several). It is no job: no queue, no
/// consent and no disk or player hold applies, because the player asked.
fn player_agent(
    sh: &Arc<Shared>,
    pid: Option<u32>,
    args: &[String],
    timeout: Option<f64>,
    stdin: Option<String>,
) -> Result<Value> {
    let game = player_pick(sh, pid)?;
    run_agent(
        &sh.cfg.h2,
        &game.path,
        args,
        timeout.unwrap_or(proto::AGENT_TIMEOUT),
        stdin,
    )
}

/// The one game the player started, or the one `pid` names.
fn player_pick(sh: &Arc<Shared>, pid: Option<u32>) -> Result<agent_proto::discover::Found> {
    let mut found = player_found(sh);
    let at = match (pid, found.as_slice()) {
        (_, []) => bail!("no game the player started is listening on this host (h2 lab games)"),
        (Some(p), _) => found
            .iter()
            .position(|f| f.pid == Some(p))
            .with_context(|| format!("no game with pid {p} (h2 lab games)"))?,
        (None, [_]) => 0,
        (None, many) => bail!(
            "{} games are open: {} (pick one with --pid N)",
            many.len(),
            many.iter()
                .map(|f| format!(
                    "pid {} map {}",
                    f.pid.map_or("?".into(), |p| p.to_string()),
                    f.map().unwrap_or("-")
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    Ok(found.swap_remove(at))
}

/// `agent`: runs `h2 agent ARGS --socket <the run's socket>` and answers
/// with its exit code and output, so every `h2 agent` call works as it does
/// on this machine and nothing is special-cased here. The `h2` is the
/// run's own image's, so a short form that branch knows is understood.
fn agent_call(
    sh: &Arc<Shared>,
    id: &str,
    args: &[String],
    timeout: Option<f64>,
    stdin: Option<String>,
) -> Result<Value> {
    let secs = timeout.unwrap_or(proto::AGENT_TIMEOUT);
    let (sock, h2) = run_socket(sh, id)?;
    let mut out = run_agent(&h2, &sock, args, secs, stdin)?;
    relay_shots(&sh.cfg, id, &mut out);
    Ok(out)
}

/// The agent socket of running run `id` and its image's `h2`. A run still
/// queued, waiting for the player or building is waited for until it runs
/// or ends, so a driver needn't poll `wait` first.
fn run_socket(sh: &Arc<Shared>, id: &str) -> Result<(PathBuf, PathBuf)> {
    // Up to two minutes for a just-started game to open its socket.
    let mut ready = Instant::now() + Duration::from_secs(120);
    loop {
        let m = {
            let inner = sh.inner.lock().unwrap();
            inner.jobs.get(id).cloned()
        };
        let m = match m {
            Some(m) => m,
            None => read_meta(&sh.cfg, id)?,
        };
        ensure!(m.kind == "run", "job {id} is a {}, not a run", m.kind);
        match m.state.as_str() {
            // Also a run the player paused, which is queued again.
            "queued" | "awaiting_consent" | "awaiting_quit" | "building" => {
                until_running(sh, id, None, false)?;
                ready = Instant::now() + Duration::from_secs(120);
                continue;
            }
            "running" => {}
            "skipped" => bail!("run {id} was skipped: {}", m.skip_reason.as_deref().unwrap_or("?")),
            s => bail!("run {id} is {s}: its game has exited"),
        }
        let Some(sock) = m.agent_socket.as_deref().map(PathBuf::from) else {
            bail!("run {id} has no agent socket recorded");
        };
        if sock.exists() {
            let h2 = m.h2.map_or_else(|| sh.cfg.h2.clone(), PathBuf::from);
            return Ok((sock, h2));
        }
        ensure!(
            Instant::now() < ready,
            "run {id}'s game opened no agent socket at {} in 120 s (see runs/{id}/run.log)",
            sock.display()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Most bytes one relayed file or folder copy into `runs/<id>/shots/` may hold.
const SHOT_MAX: u64 = 512 << 20;

/// The result fields a relay copies, each with the field it adds: a
/// screenshot's or clip's `path`, and `render.scene`'s `dump`.
const RELAYED: [(&str, &str); 2] = [("path", "lab_path"), ("dump", "lab_dump")];

/// When a relayed call's JSON result (or its `result`) names a `path` or a
/// scene `dump` of a file or folder inside the lab's data root, the run's
/// scratch directory, the run's own directory, the game's scene dump
/// directory (`agent_proto::cache_dir()/scenes`) or its frames directory
/// (`agent_proto::cache_dir()/frames`, where `render.capture` writes), copies it into
/// `runs/<id>/shots/` under its own name and adds `"lab_path"` or
/// `"lab_dump": "shots/<name>"` to the result in `stdout`, so `h2 lab
/// fetch` brings it. Anything else is left as the game said it.
fn relay_shots(cfg: &HostConfig, id: &str, out: &mut Value) {
    let cache = agent_proto::cache_dir();
    relay_shots_in(cfg, id, out, &[cache.join("scenes"), cache.join("frames")])
}

fn relay_shots_in(cfg: &HostConfig, id: &str, out: &mut Value, game_dirs: &[PathBuf]) {
    let Some(text) = out.get("stdout").and_then(Value::as_str) else {
        return;
    };
    let Ok(mut result) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let named = |v: &Value| RELAYED.iter().any(|(k, _)| v.get(*k).is_some());
    let target = if named(&result) {
        &mut result
    } else if let Some(r) = result.get_mut("result").filter(|r| named(r)) {
        r
    } else {
        return;
    };
    let run_dir = cfg.dir("runs").join(id);
    let mut allowed = vec![cfg.data.clone(), cfg.dir("scratch").join(id), run_dir.clone()];
    allowed.extend(game_dirs.iter().cloned());
    let mut changed = false;
    for (key, lab_key) in RELAYED {
        let Some(path) = target.get(key).and_then(Value::as_str).map(PathBuf::from) else {
            continue;
        };
        if let Some(name) = copy_shot(&path, &allowed, &run_dir.join("shots")) {
            target[lab_key] = json!(format!("shots/{name}"));
            changed = true;
        }
    }
    if !changed {
        return;
    }
    if let Ok(mut s) = serde_json::to_string_pretty(&result) {
        s.push('\n');
        out["stdout"] = json!(s);
    }
}

/// Copies `path` (a file, or a folder of files) into `shots` when it lies
/// inside one of `allowed` once symlinks and `..` are resolved, and holds at
/// most [`SHOT_MAX`] bytes. Returns its name there.
fn copy_shot(path: &Path, allowed: &[PathBuf], shots: &Path) -> Option<String> {
    let real = fs::canonicalize(path).ok()?;
    let inside = allowed
        .iter()
        .filter_map(|a| fs::canonicalize(a).ok())
        .any(|a| real.starts_with(&a));
    if !inside || real.starts_with(shots) {
        return None;
    }
    let name = real.file_name()?.to_str()?.to_owned();
    let mut files = Vec::new();
    let mut total = 0u64;
    let mut pending = vec![PathBuf::new()];
    // `real.join("")` would end in a slash, which a file refuses.
    let at = |rel: &Path| if rel.as_os_str().is_empty() { real.clone() } else { real.join(rel) };
    while let Some(rel) = pending.pop() {
        let meta = fs::symlink_metadata(at(&rel)).ok()?;
        if meta.is_dir() {
            for item in fs::read_dir(at(&rel)).ok()? {
                pending.push(rel.join(item.ok()?.file_name()));
            }
        } else if meta.is_file() {
            total += meta.len();
            if total > SHOT_MAX {
                return None;
            }
            files.push(rel);
        }
    }
    let dest = shots.join(&name);
    fs::create_dir_all(dest.parent()?).ok()?;
    if real.is_dir() {
        fs::create_dir_all(&dest).ok()?;
    }
    for rel in files {
        let to = if rel.as_os_str().is_empty() { dest.clone() } else { dest.join(&rel) };
        fs::create_dir_all(to.parent()?).ok()?;
        fs::copy(at(&rel), to).ok()?;
    }
    Some(name)
}

/// Wakes the host's display and holds it (and the Mac) awake for as long
/// as the game `pid` runs. A sleeping display gives the game's window no
/// drawables: every frame is dropped unpresented, so `host.screenshot`
/// returns the last image and `render.capture` fails with "replaced by a
/// newer one". `caffeinate -w` ends with the game, whoever stops it.
fn keep_display_awake(pid: u32) {
    let pid = pid.to_string();
    for args in [&["-u", "-t", "2"][..], &["-d", "-i", "-w", &pid][..]] {
        let spawned = Command::new("/usr/bin/caffeinate")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            // Reaped when it ends, so the long-lived host keeps no zombies.
            Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
            Err(e) => eprintln!("lab: caffeinate {}: {e}", args.join(" ")),
        }
    }
}

/// `<h2> agent ARGS --socket <sock> --timeout SECS` and its exit code and
/// output, as `agent` and `player_agent` answer.
fn run_agent(
    h2: &Path,
    sock: &Path,
    args: &[String],
    secs: f64,
    stdin: Option<String>,
) -> Result<Value> {
    let mut cmd = Command::new(h2);
    cmd.arg("agent");
    if let [domain, verb, rest @ ..] = args
        && domain == "flight"
        && verb == "show"
    {
        cmd.args(["flight", "show", "--remote"]).args(rest);
    } else {
        cmd.args(args);
    }
    cmd.arg("--socket")
        .arg(sock)
        .arg("--timeout")
        .arg(secs.to_string());
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(|k| k.starts_with("H2_")) {
            cmd.env_remove(k);
        }
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .with_context(|| format!("starting {}", h2.display()))?;
    if let (Some(text), Some(mut w)) = (stdin, child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = w.write_all(text.as_bytes());
        });
    }
    let out = drain(child.stdout.take().context("no stdout")?);
    let err = drain(child.stderr.take().context("no stderr")?);
    // The call has its own socket timeout; this is the backstop.
    let deadline = Instant::now() + Duration::from_secs_f64(secs) + Duration::from_secs(15);
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("h2 agent {} did not finish in {secs} s", args.join(" "));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Ok(json!({
        "exit": status.code().unwrap_or(1),
        "stdout": out.join().unwrap_or_default(),
        "stderr": err.join().unwrap_or_default(),
    }))
}

fn drain(r: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = r.take(AGENT_OUT_MAX).read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    })
}

/// Most output of one `agent` call kept, in bytes.
const AGENT_OUT_MAX: u64 = 64 << 20;

/// `h2 lab record` with no host running: the same `h2 play` as a host run
/// with the host's own image, in this terminal, kept in `runs/<id>`.
pub fn run_direct(cfg: &HostConfig, run: &RunReq) -> Result<std::process::ExitStatus> {
    let _lock = activity_lock(&cfg.root)?;
    for d in ["runs", "recordings"] {
        fs::create_dir_all(cfg.dir(d))?;
    }
    fs::create_dir_all(&cfg.data)?;
    if let Some(name) = &run.record {
        ensure!(
            !cfg.dir("recordings").join(name).exists(),
            "recording {name} exists; pick another name"
        );
    }
    let id = next_id(cfg, &Inner::default());
    fs::create_dir_all(cfg.dir("runs").join(&id))?;
    let image = Image {
        h2: cfg.h2.clone(),
        out: cfg.out.clone(),
        env: BTreeMap::new(),
    };
    let mut cmd = play_command(cfg, &id, run, &image, None)?;
    let mut log = File::create(cfg.dir("runs").join(&id).join("run.log"))?;
    writeln!(log, "lab job {id} · {}", run.name)?;
    let t = Instant::now();
    let st = cmd
        .status()
        .with_context(|| format!("starting {}", cfg.h2.display()))?;
    let m = Meta {
        id,
        kind: "run".into(),
        name: Some(run.name.clone()),
        state: if st.success() { "done" } else { "failed" }.into(),
        request: serde_json::to_value(run)?,
        level: run.level.clone(),
        created: now(),
        duration_s: Some(t.elapsed().as_secs_f64()),
        exit_code: st.code(),
        signal: st.signal(),
        ..Meta::default()
    };
    write_meta(cfg, &m)?;
    let _ = fs::remove_dir_all(cfg.dir("scratch").join(&m.id));
    Ok(st)
}

/// Resolve the cache key once so admission and the builder agree about
/// whether a job will start an expensive compile.
struct ImagePlan {
    image: Image,
    key: String,
    dir: PathBuf,
    features: Vec<String>,
    pgo_hash: String,
    cached: bool,
}

fn plan_image(cfg: &HostConfig, spec: &BuildSpec, commit: &str) -> Result<ImagePlan> {
    let mut env = spec.env.clone();
    let mut pgo_hash = String::new();
    if let Some(name) = proto::pgo_from(&spec.env)? {
        let p = cfg.dir("pgo").join(name);
        pgo_hash = hex_sha(&fs::read(&p).with_context(|| format!("reading {}", p.display()))?);
        env.insert("H2_PGO".into(), format!("use:{}", p.display()));
    }
    let mut features = spec.features.clone();
    features.sort();
    features.dedup();
    let key = image_key(commit, &features, &spec.env, &pgo_hash);
    build_cache::ensure_dir(&cfg.dir("variants"))?;
    let dir = build_cache::variant_dir(cfg, &build_cache::variant_key(&features, &spec.env, &pgo_hash));
    build_cache::ensure_dir(&dir)?;
    let image = Image {
        h2: dir.join("h2"),
        out: Some(dir.clone()),
        env,
    };
    let cached = build_cache::matches_stamp(&dir, &key)?;
    Ok(ImagePlan { image, key, dir, features, pgo_hash, cached })
}

/// Git LFS content for the checked-out commit. A failure is logged, not
/// fatal: a commit with no LFS files needs nothing, and one that does stops
/// at `boot`'s `build.rs` naming the pointer file.
fn lfs_step(sh: &Shared, id: &str, log: &File, w: &mut File) -> Result<()> {
    let st = sh.step(id, build_cache::lfs_command(&sh.cfg), log)?;
    if !st.success() {
        writeln!(w, "lab: git lfs pull failed ({st}); LFS files stay pointers (build.log)")?;
    }
    Ok(())
}

fn checkout_commit(sh: &Shared, id: &str, commit: &str, log: &File, w: &mut File) -> Result<()> {
    let git = build_cache::checkout_command(&sh.cfg, commit)?;
    let status = sh.step(id, git, log)?;
    ensure!(status.success(), "checking out {commit} failed (build.log)");
    lfs_step(sh, id, log, w)
}

/// Check the pinned checkout using the same target and worker limit as
/// image builds. Cargo writes debug metadata even when the check fails.
fn check_packages(sh: &Shared, id: &str, commit: &str, packages: &[String], log: &File) -> Result<()> {
    let cfg = &sh.cfg;
    let mut w = log.try_clone()?;
    let src = cfg.dir("src/current");
    let target = build_cache::target_dir(cfg);
    build_cache::ensure_dir(&target)?;
    build_cache::ensure_free_for_profile(
        cfg,
        None,
        "debug",
        &mut || build_cache::disk(&cfg.root).map(|d| d.free_bytes),
        &mut w,
    )?;
    checkout_commit(sh, id, commit, log, &mut w)?;
    writeln!(
        w,
        "lab: cargo check --locked --tests -p {} at {commit} into {}, {} workers",
        packages.join(" -p "),
        target.display(),
        build_cache::workers()
    )?;
    let cargo = build_cache::check_cargo_command(cfg, &src, packages);
    let checked = sh.step(id, cargo, log).and_then(|st| {
        ensure!(st.success(), "cargo check failed ({st}, build.log)");
        Ok(())
    });
    let prune = build_cache::prune_target(cfg, "debug", &mut w);
    if let Err(err) = checked {
        if let Err(prune) = prune {
            writeln!(w, "lab: target cleanup failed: {prune:#}")?;
        }
        return Err(err);
    }
    prune
}

/// Run `cargo xtask test` on the pinned checkout, in the target and with the
/// worker limit of image builds and checks; `--disc` gets the host's disc
/// ([`testrun::disc_env`]). The runner's status is the job's: a failed test
/// fails the job, with its summary read from the log afterwards.
fn test_packages(
    sh: &Shared,
    id: &str,
    commit: &str,
    req: &proto::TestReq,
    log: &File,
) -> Result<std::process::ExitStatus> {
    let cfg = &sh.cfg;
    let mut w = log.try_clone()?;
    let src = cfg.dir("src/current");
    let target = build_cache::target_dir(cfg);
    build_cache::ensure_dir(&target)?;
    build_cache::ensure_free_for_profile(
        cfg,
        None,
        "debug",
        &mut || build_cache::disk(&cfg.root).map(|d| d.free_bytes),
        &mut w,
    )?;
    checkout_commit(sh, id, commit, log, &mut w)?;
    let args = testrun::xtask_args(req);
    let mut cargo = build_cache::test_cargo_command(cfg, &src, &args);
    if req.disc {
        let env = testrun::disc_env(&cfg.disc, Path::exists, &testrun::oracle_fixtures(&cfg.disc));
        if env.is_empty() {
            writeln!(w, "lab: no disc at {}; the disc tier will fail", cfg.disc.display())?;
        }
        for (k, v) in &env {
            writeln!(w, "lab: {k}={v}")?;
        }
        cargo.envs(&env);
    }
    writeln!(
        w,
        "lab: cargo {} at {commit} into {}, {} workers",
        args.join(" "),
        target.display(),
        build_cache::workers()
    )?;
    let tested = sh.step(id, cargo, log);
    let prune = build_cache::prune_target(cfg, "debug", &mut w);
    let status = match tested {
        Ok(status) => status,
        Err(err) => {
            if let Err(prune) = prune {
                writeln!(w, "lab: target cleanup failed: {prune:#}")?;
            }
            return Err(err);
        }
    };
    writeln!(w, "lab: cargo xtask test exited {status}")?;
    prune?;
    Ok(status)
}

/// From the image cache when built before, else build a detached checkout
/// with the requested features into the lab's one Cargo target, then the
/// image in its variant's work directory with the shared object cache.
fn ensure_image(
    sh: &Shared,
    id: &str,
    spec: &BuildSpec,
    commit: &str,
    plan: ImagePlan,
    log: &File,
) -> Result<Image> {
    let cfg = &sh.cfg;
    let ImagePlan { image, key, dir, features, pgo_hash, cached } = plan;
    let mut w = log.try_clone()?;
    // What the lab's games leave in its cache and data dirs (captures,
    // auto films, old bakes), at most every six hours.
    host_dirs::tidy::run_due(std::slice::from_ref(&cfg.data));
    if cached {
        writeln!(w, "lab: image {key} for {commit} is built in {}", dir.display())?;
        build_cache::touch(&dir);
        sh.update(id, |m| {
            m.image = Some(key);
            m.cached = Some(true);
        });
        return Ok(image);
    }
    sh.update(id, |m| {
        m.image = Some(key.clone());
        m.cached = Some(false);
    });
    let src = cfg.dir("src/current");
    build_cache::ensure_dir(&build_cache::target_dir(cfg))?;
    build_cache::ensure_obj_cache(&build_cache::obj_cache_dir(cfg))?;
    build_cache::ensure_free(
        cfg,
        Some(&dir),
        &mut || build_cache::disk(&cfg.root).map(|d| d.free_bytes),
        &mut w,
    )?;
    let _building = build_cache::lock_variant(&dir)?;
    match build_cache::stamped_commit(&dir) {
        Some(last) => writeln!(
            w,
            "lab: image work directory {} last built {last}; only changed C is rewritten and recompiled",
            dir.display()
        )?,
        None => writeln!(w, "lab: image work directory {} is new", dir.display())?,
    }
    let stamp = dir.join("image.json");
    if stamp.try_exists()? {
        fs::remove_file(&stamp)?;
    }
    let log_path = cfg.dir("runs").join(id).join("build.log");
    let build = (|| -> Result<()> {
        checkout_commit(sh, id, commit, log, &mut w)?;

        let jobs = build_cache::workers().to_string();
        writeln!(
            w,
            "lab: cargo build at {commit} into {}, {jobs} workers",
            build_cache::target_dir(cfg).display()
        )?;
        let wrapper = build_cache::rustc_wrapper(&src, |k| std::env::var(k).ok());
        let from = log.metadata()?.len();
        let cargo = build_cache::cargo_command(cfg, &src, &features);
        let st = sh.step(id, cargo, log)?;
        let cargo_out = build_cache::log_since(&log_path, from);
        writeln!(w, "{}", build_cache::cargo_summary(&cargo_out, wrapper.as_ref()))?;
        ensure!(st.success(), "cargo build failed (build.log)");
        fs::copy(build_cache::built_h2(cfg), dir.join("h2.tmp")).context("copying the built h2")?;
        fs::rename(dir.join("h2.tmp"), &image.h2)?;
        writeln!(w, "lab: h2 build into {}", dir.display())?;
        let mut build = cmd_drive::follow::niced(&image.h2);
        build.arg("build").arg(&cfg.disc).arg("--out").arg(&dir).arg("--jobs").arg(&jobs);
        for (k, _) in std::env::vars_os() {
            if k.to_str().is_some_and(|k| k.starts_with("H2_")) {
                build.env_remove(k);
            }
        }
        build.envs(&image.env).env("H2_OBJ_CACHE", build_cache::obj_cache_dir(cfg)).current_dir(&dir);
        let from = log.metadata()?.len();
        let st = sh.step(id, build, log)?;
        ensure!(st.success(), "h2 build failed (build.log)");
        writeln!(w, "{}", build_cache::image_summary(&build_cache::log_since(&log_path, from)))?;
        Ok(())
    })();
    let prune = build_cache::prune(cfg, &mut w)
        .and_then(|()| build_cache::prune_variants(cfg, &dir, &mut w));
    if let Err(err) = build {
        if let Err(prune) = prune {
            writeln!(w, "lab: cache cleanup failed: {prune:#}")?;
        }
        return Err(err);
    }
    prune?;
    let info = json!({ "key": key, "commit": commit, "features": features, "env": spec.env, "pgo_sha256": pgo_hash, "built": now() });
    let tmp = dir.join("image.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(&info)?)?;
    fs::rename(tmp, stamp)?;
    Ok(image)
}

/// The image cache key: commit, features and build environment (with the
/// PGO profile's contents, not its name).
pub fn image_key(
    commit: &str,
    features: &[String],
    env: &BTreeMap<String, String>,
    pgo_hash: &str,
) -> String {
    let mut s = format!("commit {commit}\n");
    for f in features {
        s += &format!("feature {f}\n");
    }
    for (k, v) in env {
        s += &format!("env {k}={v}\n");
    }
    s += &format!("pgo {pgo_hash}\n");
    hex_sha(s.as_bytes())[..16].to_string()
}

fn hex_sha(b: &[u8]) -> String {
    proto::to_hex(&Sha256::digest(b))
}

fn wait(sh: &Shared, id: &str, timeout: Option<Duration>) -> Result<Value> {
    let deadline = timeout.map(|t| Instant::now() + t);
    let mut inner = sh.inner.lock().unwrap();
    loop {
        let m = match inner.jobs.get(id) {
            Some(m) => m.clone(),
            None => read_meta(&sh.cfg, id)?,
        };
        if is_final(&m.state) {
            return Ok(json!({ "job": m, "finished": true }));
        }
        let left = match deadline {
            Some(d) => match d.checked_duration_since(Instant::now()) {
                Some(l) if !l.is_zero() => l,
                _ => return Ok(json!({ "job": m, "finished": false })),
            },
            None => Duration::from_secs(3600),
        };
        inner = sh.cv.wait_timeout(inner, left).unwrap().0;
    }
}

/// `h2 lab wait <id> --until running`: [`until_running`] with `answers`,
/// as `wait`'s answer plus `running`.
fn wait_running(sh: &Shared, id: &str, timeout: Option<Duration>) -> Result<Value> {
    let (m, reached) = until_running(sh, id, timeout.map(|t| Instant::now() + t), true)?;
    Ok(json!({ "finished": is_final(&m.state), "running": reached == Some(true), "job": m }))
}

/// Blocks until job `id` is `running`, ends, or `deadline` passes: the job
/// and `Some(true)`, `Some(false)` or `None`. With `answers`, a running job
/// that recorded an agent socket counts once its game accepts a
/// connection there, so a driver's next `h2 lab agent` call reaches it.
fn until_running(
    sh: &Shared,
    id: &str,
    deadline: Option<Instant>,
    answers: bool,
) -> Result<(Meta, Option<bool>)> {
    loop {
        let inner = sh.inner.lock().unwrap();
        let m = match inner.jobs.get(id) {
            Some(m) => m.clone(),
            None => read_meta(&sh.cfg, id)?,
        };
        if is_final(&m.state) {
            return Ok((m, Some(false)));
        }
        let left = match deadline {
            Some(d) => match d.checked_duration_since(Instant::now()) {
                Some(l) if !l.is_zero() => Some(l),
                _ => return Ok((m, None)),
            },
            None => None,
        };
        if m.state == "running" {
            drop(inner);
            let socket = m.agent_socket.as_deref().filter(|_| answers);
            if socket.is_none_or(|s| UnixStream::connect(s).is_ok()) {
                return Ok((m, Some(true)));
            }
            // The game is still opening its socket, which wakes nothing.
            std::thread::sleep(left.map_or(SOCKET_POLL, |l| l.min(SOCKET_POLL)));
            continue;
        }
        // Every state change notifies the condition variable.
        let wait = left.map_or(Duration::from_secs(3600), |l| l.min(Duration::from_secs(3600)));
        drop(sh.cv.wait_timeout(inner, wait).unwrap());
    }
}

/// How often [`until_running`] looks for a running game's agent socket.
const SOCKET_POLL: Duration = Duration::from_millis(100);

/// `h2 lab clean`: the disk floor's prune run on request, or with `all`
/// everything but a running job's files and the host's own binary. While a
/// job is active only finished runs go: its image, caches and checkout are
/// in use.
fn clean(sh: &Arc<Shared>, all: bool) -> Result<Value> {
    let cfg = &sh.cfg;
    let before = build_cache::disk(&cfg.root);
    let lock = {
        let inner = sh.inner.lock().unwrap();
        if inner.activity.is_none() {
            // Held to the end: a job admitted meanwhile is refused as busy.
            Some(activity_lock(&cfg.root)?)
        } else {
            None
        }
    };
    let goal = match (&lock, all) {
        (None, _) => build_cache::Goal::Runs,
        (Some(_), false) => build_cache::Goal::Default,
        (Some(_), true) => build_cache::Goal::All,
    };
    let mut log = Vec::new();
    let freed = build_cache::reclaim(
        cfg,
        goal,
        None,
        &mut || build_cache::disk(&cfg.root).map(|d| d.free_bytes),
        &mut log,
    )?;
    drop(lock);
    Ok(json!({
        "all": all,
        "freed_bytes": freed.total(),
        "freed": freed,
        "skipped": lock_skipped(goal),
        "disk_before": before,
        "disk_after": build_cache::disk(&cfg.root),
        "log": String::from_utf8_lossy(&log).lines().collect::<Vec<_>>(),
    }))
}

fn lock_skipped(goal: build_cache::Goal) -> Option<&'static str> {
    (goal == build_cache::Goal::Runs)
        .then_some("a job is active: only finished runs were removed; its image, caches and checkout are in use")
}

fn stop(sh: &Arc<Shared>, id: &str) -> Result<Value> {
    let mut inner = sh.inner.lock().unwrap();
    if let Some(index) = inner.queue.iter().position(|pending| pending.id == id) {
        let m = inner.jobs.get_mut(id).context("missing queued job")?;
        let mut stopped = m.clone();
        stopped.state = "stopped".into();
        write_meta(&sh.cfg, &stopped)?;
        inner.jobs.remove(id);
        inner.queue.remove(index);
        sh.cv.notify_all();
        return Ok(json!({ "id": id, "stopping": true }));
    }
    let Some(a) = inner.active.as_mut().filter(|a| a.id == id) else {
        let m = inner
            .jobs
            .get(id)
            .cloned()
            .map_or_else(|| read_meta(&sh.cfg, id), Ok)?;
        bail!("job {id} is not running ({})", m.state);
    };
    a.stop = true;
    // A stop from the driver ends the job even if the player paused it.
    a.pause = false;
    if let Some(pgid) = a.pgid {
        // SAFETY: the job's own process group.
        unsafe { libc::kill(-pgid, libc::SIGTERM) };
        let sh2 = Arc::clone(sh);
        let id2 = id.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(sh2.cfg.grace);
            let inner = sh2.inner.lock().unwrap();
            if let Some(Active {
                id, pgid: Some(p), ..
            }) = inner.active.as_ref()
            {
                if *id == id2 && *p == pgid {
                    // SAFETY: still the job's group.
                    unsafe { libc::kill(-pgid, libc::SIGKILL) };
                }
            }
        });
    }
    drop(inner);
    Ok(json!({ "id": id, "stopping": true }))
}

fn meta_path(cfg: &HostConfig, id: &str) -> PathBuf {
    cfg.dir("runs").join(id).join("meta.json")
}

fn write_meta(cfg: &HostConfig, m: &Meta) -> Result<()> {
    let p = meta_path(cfg, &m.id);
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(m)?)?;
    fs::rename(&tmp, &p)?;
    Ok(())
}

fn read_meta(cfg: &HostConfig, id: &str) -> Result<Meta> {
    load_meta(&cfg.dir("runs").join(id))?.with_context(|| format!("no job {id}"))
}

pub(super) fn load_meta(run_dir: &Path) -> Result<Option<Meta>> {
    let path = run_dir.join("meta.json");
    let mut file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("opening {}", path.display())),
    };
    ensure!(
        file.metadata()?.is_file(),
        "{} is not a metadata file",
        path.display()
    );
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let meta = serde_json::from_slice(&bytes)
        .with_context(|| format!("reading {}", path.display()))?;
    Ok(Some(meta))
}

fn disk_metas(cfg: &HostConfig) -> Vec<Meta> {
    let mut v: Vec<Meta> = fs::read_dir(cfg.dir("runs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| read_meta(cfg, e.file_name().to_str()?).ok())
        .collect();
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

pub fn read_manifest(dir: &Path) -> Result<Manifest> {
    let b = fs::read(dir.join("manifest.json"))?;
    Ok(serde_json::from_slice(&b)?)
}

/// The run's frame stats report from its log: the last `frame stats:` line
/// and the three worst frames after it, plus the outcome line.
fn summarize(mut log: impl BufRead) -> io::Result<Vec<String>> {
    // Logs may cover an entire soak run. Bound both the number of retained
    // lines and a single line, including output without any newlines.
    const LINE_LIMIT: u64 = 16 << 10;
    let mut out = Vec::new();
    let mut outcome = None;
    let mut looking_for_worst = false;
    let mut collecting_worst = false;
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = (&mut log).take(LINE_LIMIT).read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if n as u64 == LINE_LIMIT && !line.ends_with(b"\n") {
            log.skip_until(b'\n')?;
            collecting_worst = false;
            continue;
        }
        let Ok(text) = std::str::from_utf8(&line) else { continue };
        if text.starts_with("outcome:") {
            outcome = Some(text.trim().to_owned());
        }
        if text.starts_with("frame stats:") {
            out.clear();
            out.push(text.trim().to_owned());
            looking_for_worst = true;
            collecting_worst = false;
        } else if looking_for_worst && text.trim() == "worst frames:" {
            looking_for_worst = false;
            collecting_worst = true;
        } else if collecting_worst && text.trim_start().starts_with('#') {
            out.push(text.trim().to_owned());
            collecting_worst = out.len() < 4;
        } else {
            collecting_worst = false;
        }
    }
    out.extend(outcome);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `script` under `sh` in its own process group with its output
    /// in a fresh log, as `Shared::step` runs a game.
    fn game(name: &str, script: &str) -> (std::process::Child, PathBuf) {
        let log =
            std::env::temp_dir().join(format!("h2lab-wait-{name}-{}.log", std::process::id()));
        let file = File::create(&log).unwrap();
        let child = Command::new("sh")
            .arg("-c")
            .arg(script)
            .stdin(Stdio::null())
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .process_group(0)
            .spawn()
            .unwrap();
        (child, log)
    }

    fn config(root: &Path) -> HostConfig {
        HostConfig {
            root: root.to_owned(),
            socket: root.join("lab.sock"),
            repo: root.join("repo"),
            disc: root.join("halo2.iso"),
            h2: "/bin/true".into(),
            out: None,
            data: root.join("data"),
            cargo: "cargo".into(),
            obj_cache_limit: 0,
            target_limit: 0,
            disk_floor: 0,
            max_jobs: 1,
            lan: None,
            managed: false,
            explicit_h2: true,
            grace: Duration::from_secs(1),
            takeover: takeover::Config::default(),
            agents: root.join("agents"),
        }
    }

    #[test]
    fn relayed_screenshot_paths_are_copied_and_rewritten() {
        let root = std::env::temp_dir().join(format!("h2lab-shot-{}", std::process::id()));
        let cfg = config(&root);
        let shots = cfg.data.join("screenshots");
        fs::create_dir_all(&shots).unwrap();
        fs::create_dir_all(cfg.dir("runs").join("0001")).unwrap();
        let png = shots.join("h2-1.png");
        fs::write(&png, b"png").unwrap();
        let mut out = json!({"exit": 0, "stdout": json!({"path": png}).to_string()});
        relay_shots(&cfg, "0001", &mut out);
        let got: Value = serde_json::from_str(out["stdout"].as_str().unwrap()).unwrap();
        assert_eq!(got["lab_path"], "shots/h2-1.png");
        assert_eq!(fs::read(cfg.dir("runs").join("0001/shots/h2-1.png")).unwrap(), b"png");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_relayed_scene_dump_is_copied_from_the_scene_directory() {
        let root = std::env::temp_dir().join(format!("h2lab-dump-{}", std::process::id()));
        let cfg = config(&root);
        let scenes = root.join("cache/scenes");
        fs::create_dir_all(&scenes).unwrap();
        fs::create_dir_all(cfg.dir("runs").join("0001")).unwrap();
        let dump = scenes.join("scene-12-3.json");
        fs::write(&dump, b"{}").unwrap();
        let mut out = json!({"exit": 0, "stdout": json!({"tick": 3, "dump": dump}).to_string()});
        let frames = root.join("cache/frames");
        relay_shots_in(&cfg, "0001", &mut out, &[scenes.clone(), frames.clone()]);
        let got: Value = serde_json::from_str(out["stdout"].as_str().unwrap()).unwrap();
        assert_eq!(got["lab_dump"], "shots/scene-12-3.json");
        assert_eq!(fs::read(cfg.dir("runs").join("0001/shots/scene-12-3.json")).unwrap(), b"{}");
        // render.capture's frame, in the game's frames directory.
        fs::create_dir_all(&frames).unwrap();
        let frame = frames.join("capture-7-2-tick-9.png");
        fs::write(&frame, b"png").unwrap();
        let mut out = json!({"exit": 0, "stdout": json!({"tick": 9, "path": frame}).to_string()});
        relay_shots_in(&cfg, "0001", &mut out, &[scenes, frames]);
        let got: Value = serde_json::from_str(out["stdout"].as_str().unwrap()).unwrap();
        assert_eq!(got["lab_path"], "shots/capture-7-2-tick-9.png");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn relayed_paths_outside_the_lab_dirs_are_left_alone() {
        let root = std::env::temp_dir().join(format!("h2lab-shot-out-{}", std::process::id()));
        let cfg = config(&root);
        fs::create_dir_all(cfg.data.join("screenshots")).unwrap();
        fs::create_dir_all(cfg.dir("runs").join("0001")).unwrap();
        let outside = root.join("secret.txt");
        fs::write(&outside, b"x").unwrap();
        let via = cfg.data.join("screenshots/../../secret.txt");
        for p in [outside, via] {
            let text = json!({"path": p}).to_string();
            let mut out = json!({"exit": 0, "stdout": text.clone()});
            relay_shots(&cfg, "0001", &mut out);
            assert_eq!(out["stdout"], text.as_str());
        }
        assert!(!cfg.dir("runs").join("0001/shots").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_relayed_clip_folder_is_copied_whole() {
        let root = std::env::temp_dir().join(format!("h2lab-clip-{}", std::process::id()));
        let cfg = config(&root);
        let clip = cfg.data.join("clip-1");
        fs::create_dir_all(&clip).unwrap();
        fs::create_dir_all(cfg.dir("runs").join("0001")).unwrap();
        for i in 0..3 {
            fs::write(clip.join(format!("frame-{i:05}.png")), [i as u8]).unwrap();
        }
        let mut out = json!({"exit": 0, "stdout": json!({"result": {"path": clip, "frames": 3}}).to_string()});
        relay_shots(&cfg, "0001", &mut out);
        let got: Value = serde_json::from_str(out["stdout"].as_str().unwrap()).unwrap();
        assert_eq!(got["result"]["lab_path"], "shots/clip-1");
        for i in 0..3 {
            let f = cfg.dir("runs").join(format!("0001/shots/clip-1/frame-{i:05}.png"));
            assert_eq!(fs::read(f).unwrap(), [i as u8]);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn own_data_runs_get_no_data_flag_and_keep_lives_variables() {
        let root = std::env::temp_dir().join(format!("h2lab-own-{}", std::process::id()));
        let cfg = config(&root);
        let image = Image { h2: "/bin/true".into(), out: None, env: BTreeMap::new() };
        let args = |run: &RunReq| -> Vec<String> {
            let cmd = play_command(&cfg, "0001", run, &image, None).unwrap();
            cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
        };
        let has_data = |a: &[String]| a.iter().any(|x| x == "--data");
        let mut run = RunReq { name: "Play".into(), ..RunReq::default() };
        let plain = args(&run);
        let at = plain.iter().position(|x| x == "--data").unwrap();
        assert_eq!(plain[at + 1], root.join("data").to_string_lossy());
        run.fresh_data = true;
        let fresh = args(&run);
        assert!(fresh.iter().any(|x| x.ends_with("scratch/0001/data")));
        run.fresh_data = false;
        run.own_data = true;
        assert!(!has_data(&args(&run)));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_bots_run_builds_the_bots_test_command_line() {
        let root = std::env::temp_dir().join(format!("h2lab-bots-{}", std::process::id()));
        let cfg = config(&root);
        let image = Image {
            h2: "/lab/h2".into(),
            out: Some("/lab/image".into()),
            env: BTreeMap::new(),
        };
        let bots = proto::Bots { count: 7, map: "lockout".into() };
        let run = RunReq {
            name: "Bots".into(),
            bots: Some(bots.clone()),
            frames: Some(900),
            stats_from: Some(100),
            ..RunReq::default()
        };
        let cmd = bots_command(&cfg, "0001", &run, &bots, &image, Some("abcdef1234")).unwrap();
        assert_eq!(cmd.get_program(), "/lab/h2");
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let run_dir = root.join("runs/0001");
        let sock = agent_socket_path(&cfg, "0001");
        let d = |p: &Path| p.display().to_string();
        let expect: Vec<String> = vec![
            "bots".into(),
            "test".into(),
            "--disc".into(),
            d(&root.join("halo2.iso")),
            "--count".into(),
            "7".into(),
            "--map".into(),
            "lockout".into(),
            "--root".into(),
            d(&root.join("scratch/0001/bots")),
            "--logs".into(),
            d(&run_dir.join("bots")),
            "--agent-socket".into(),
            d(&sock),
            "--title".into(),
            proto::window_title("0001", "Bots", "abcdef1234"),
            "--settings-from".into(),
            d(&root.join("data")),
            "--out".into(),
            "/lab/image".into(),
        ];
        assert_eq!(args, expect);
        let env = |k: &str| {
            cmd.get_envs()
                .find(|(n, _)| *n == k)
                .and_then(|(_, v)| v)
                .map(|v| v.to_string_lossy().into_owned())
        };
        assert_eq!(env("H2_FRAME_STATS").as_deref(), Some("1"));
        assert_eq!(
            env("H2_FRAME_STATS_CSV"),
            Some(run_dir.join("frames.csv").to_string_lossy().into_owned())
        );
        assert_eq!(env("H2_BOOT_STOP_AT_PRESENT").as_deref(), Some("900"));
        assert_eq!(env("H2_FRAME_STATS_FROM").as_deref(), Some("100"));
        // --serve keeps the game open.
        let serve = RunReq { serve: true, frames: None, ..run };
        let cmd = bots_command(&cfg, "0001", &serve, &bots, &image, Some("abcdef1234")).unwrap();
        assert!(cmd.get_args().any(|a| a == "--keep"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn windowed_runs_bind_xnet_off_the_players_ports() {
        let root = std::env::temp_dir().join(format!("h2lab-xnet-{}", std::process::id()));
        let cfg = config(&root);
        let image = Image {
            h2: "/bin/true".into(),
            out: None,
            env: BTreeMap::new(),
        };
        let run = RunReq {
            name: "Play".into(),
            ..RunReq::default()
        };
        let cmd = play_command(&cfg, "0001", &run, &image, None).unwrap();
        let addr: SocketAddrV4 = cmd
            .get_envs()
            .find(|(k, _)| *k == "H2_XNET_ADDR")
            .and_then(|(_, v)| v)
            .and_then(|v| v.to_str())
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(addr.port(), proto::LAB_BASE_PORT);
        assert!(!proto::takes_player_ports(addr.port()));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_paused_job_goes_back_queued_with_its_request_and_notes_only() {
        let m = Meta {
            id: "0007".into(),
            name: Some("Join test".into()),
            kind: "run".into(),
            state: "running".into(),
            request: json!({"name": "Join test"}),
            commit: Some("abc".into()),
            created: 5,
            run_elapsed_s: Some(3.0),
            agent_socket: Some("/lab/a/0007.sock".into()),
            system_link: Some("10.0.0.5:3174".into()),
            notes: vec!["System Link host at 10.0.0.5:3174".into()],
            player: vec!["player: opened a game and chose Stop and pause".into()],
            ..Meta::default()
        };
        let q = requeued(&m);
        assert_eq!(q.state, "queued");
        assert_eq!(
            (q.id.as_str(), q.name.as_deref(), q.kind.as_str()),
            ("0007", Some("Join test"), "run")
        );
        assert_eq!(
            (q.request, q.commit, q.created),
            (m.request.clone(), m.commit.clone(), 5)
        );
        assert_eq!((q.notes, q.player), (m.notes.clone(), m.player.clone()));
        assert_eq!(q.run_elapsed_s, None);
        assert_eq!(q.agent_socket, None);
        assert_eq!(q.system_link, None);
    }

    #[test]
    fn only_jobs_that_need_a_quiet_machine_withhold_start_alongside() {
        let ask = |run: RunReq| takeover_request(&Job::Run(run), None, "Lab", false, 60).alongside;
        assert!(ask(RunReq { name: "Play".into(), ..RunReq::default() }));
        assert!(!ask(RunReq { name: "Bench".into(), bench: true, ..RunReq::default() }));
        assert!(!ask(RunReq { name: "Profile".into(), perf: true, ..RunReq::default() }));
    }

    #[test]
    fn own_data_runs_say_so_to_the_player_and_read_their_films() {
        let cfg = config(Path::new("/lab"));
        let mut run = RunReq::default();
        assert_eq!(run_data_root(&cfg, "0001", &run), Some("/lab/data".into()));
        run.fresh_data = true;
        assert_eq!(
            run_data_root(&cfg, "0001", &run),
            Some("/lab/scratch/0001/data".into())
        );
        run.fresh_data = false;
        run.own_data = true;
        assert_eq!(run_data_root(&cfg, "0001", &run), None);
        assert_eq!(
            film_library(&cfg, "0001", &run),
            content::store::default_data_root().join("films")
        );
        let ask = |run: &RunReq| takeover_request(&Job::Run(run.clone()), None, "Lab", false, 60);
        run.name = "Own data check".into();
        run.level = Some("ascension".into());
        let request = ask(&run);
        assert!(request.own_data);
        assert_eq!(request.name, "Own data check");
        assert_eq!(request.level.as_deref(), Some("ascension"));
        assert!(matches!(request.source, TakeoverSource::Current { .. }));
        run.own_data = false;
        assert!(!ask(&run).own_data);
        for name in ["H2_DATA", "H2_LIVE_DIR", "H2_LIVE_SERVER"] {
            assert!(proto::OWN_DATA_ENV.contains(&name));
        }
        assert!(!proto::RUN_ENV.iter().any(|k| proto::OWN_DATA_ENV.contains(k)));
    }

    #[test]
    fn the_player_is_told_the_jobs_name_source_and_operation() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let mut run = RunReq {
            name: "Menu bands".into(),
            ..RunReq::default()
        };
        run.build.rev = Some(commit.into());
        run.build.branch = Some("menu-bands".into());
        let ask = |job: &Job, builds| takeover_request(job, Some(commit), "Lab", builds, 60);
        let request = ask(&Job::Run(run.clone()), true);
        assert_eq!(request.operation, Operation::Run);
        assert!(request.builds_image);
        assert_eq!(
            request.source,
            TakeoverSource::Branch {
                name: "menu-bands".into(),
                commit: commit[..12].into()
            }
        );
        run.build.branch = None;
        run.build.rev = Some("v1.2".into());
        assert_eq!(
            ask(&Job::Run(run), false).source,
            TakeoverSource::Rev {
                rev: "v1.2".into(),
                commit: commit[..12].into()
            }
        );
        let sim = SimReq {
            name: "Bot bench".into(),
            ..SimReq::default()
        };
        let request = takeover_request(&Job::Sim(sim), None, "Lab", false, 60);
        assert_eq!(request.operation, Operation::Sim);
        assert_eq!(request.name, "Bot bench");
        assert!(matches!(request.source, TakeoverSource::Current { .. }));
        let request = ask(&Job::Build(BuildJob::Image(BuildSpec::default())), true);
        assert_eq!(request.operation, Operation::Build);
        assert_eq!(request.name, "Image build");
        let check = Job::Build(BuildJob::Check(proto::CheckReq {
            build: BuildSpec { rev: Some("HEAD".into()), ..BuildSpec::default() },
            packages: vec!["map".into()],
        }));
        let request = ask(&check, false);
        assert_eq!(request.operation, Operation::Build);
        assert_eq!(request.name, "Cargo check");
        assert!(!request.builds_image);
    }

    /// A sweep runs `h2 sim sweep` once; a bot sweep also writes its best
    /// params beside the run's files.
    #[test]
    fn a_sweep_runs_h2_sim_sweep_with_parallel_and_best_params_for_bots() {
        let root = std::env::temp_dir().join(format!("h2lab-sweep-{}", std::process::id()));
        let cfg = config(&root);
        let image = Image { h2: "/lab/h2".into(), out: Some("/lab/img".into()), env: BTreeMap::new() };
        let sweep = |text: &str| SimReq {
            name: "tune".into(),
            file: "s.toml".into(),
            sweep: true,
            parallel: Some(3),
            files: BTreeMap::from([("s.toml".to_owned(), text.to_owned())]),
            arms: vec![SimArm { name: "default".into(), features: None }],
            repeat: 1,
            ..SimReq::default()
        };
        let dir = cfg.dir("runs").join("0009").join("sim").join("default-r1");
        let args = |sim: &SimReq| -> Vec<String> {
            let cmd = sim_command(&cfg, "0009", sim, &sim.arms[0], &image, Path::new("/job/data"), &dir).unwrap();
            cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
        };
        let bot = args(&sweep("out = \"o\"\nbatch = \"b.toml\"\ntarget = \"bot\"\n"));
        assert_eq!(&bot[..2], ["sim", "sweep"]);
        assert!(bot[2].ends_with("in/s.toml"), "{bot:?}");
        let at = |flag: &str| bot.iter().position(|a| a == flag).map(|i| bot[i + 1].clone());
        assert_eq!(at("--parallel").as_deref(), Some("3"));
        assert_eq!(at("--data").as_deref(), Some("/job/data"));
        assert_eq!(at("--out").as_deref(), Some("/lab/img"));
        let params = at("--out-params").unwrap();
        assert!(params.ends_with("runs/0009/best-params.toml"), "{params}");
        // A bounce sweep has no best params; `h2 sim sweep` would refuse the flag.
        let bounce = args(&sweep("out = \"o\"\nbatch = \"b.toml\"\n"));
        assert!(!bounce.iter().any(|a| a == "--out-params"), "{bounce:?}");
        let _ = fs::remove_dir_all(&root);
    }

    /// A bake asks the player as a bake into their own data, never offered
    /// alongside their game.
    /// The import is niced, reads the disc's folder and installs
    /// everything (`--yes`), keeping `H2_DATA` like an own-data run.
    #[test]
    fn import_runs_on_the_disc_folder_before_the_job() {
        let root = std::env::temp_dir().join(format!("h2lab-import-{}", std::process::id()));
        let cfg = config(&root);
        let image = Image {
            h2: "/lab/h2".into(),
            out: None,
            env: BTreeMap::from([("H2_OPT".to_owned(), "2".to_owned())]),
        };
        let run_dir = cfg.dir("runs").join("0008");
        let cmd = import_command(&cfg, "0008", &image, &run_dir);
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let folder = root.display().to_string();
        assert_eq!(cmd.get_program(), "nice");
        assert_eq!(args, ["-n", "15", "/lab/h2", "import", "--disc", folder.as_str(), "--yes"]);
        let env: BTreeMap<String, Option<String>> = cmd
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned())))
            .collect();
        assert_eq!(env.get("H2_OPT"), Some(&Some("2".to_owned())));
        assert!(!args.iter().any(|a| a == "--data"));
    }

    #[test]
    fn the_disc_folder_listing_names_files_and_folders() {
        let dir = std::env::temp_dir().join(format!("h2lab-discdir-{}", std::process::id()));
        fs::create_dir_all(dir.join("h1pc")).unwrap();
        fs::write(dir.join("halo2.iso"), b"").unwrap();
        fs::write(dir.join("halo3.iso"), b"").unwrap();
        assert_eq!(disc_folder(&dir.join("halo2.iso")), ["h1pc/", "halo2.iso", "halo3.iso"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bake_asks_for_the_players_data_and_never_runs_alongside() {
        let bake = BakeReq {
            name: "Lightmaps".into(),
            all: true,
            ..BakeReq::default()
        };
        let request = takeover_request(&Job::Bake(bake), None, "Lab", true, 60);
        assert_eq!(request.operation, Operation::Bake);
        assert_eq!(request.name, "Lightmaps");
        assert!(request.own_data && request.builds_image && !request.alongside);
        assert_eq!(request.level, None);
    }

    /// The bake runs niced on the job's image and disc, with no `--data`
    /// (the player's own root), resuming, its summary in the run.
    #[test]
    fn a_bake_runs_the_lightmaps_verb_on_the_players_data() {
        let root = std::env::temp_dir().join(format!("h2lab-bake-{}", std::process::id()));
        let cfg = config(&root);
        let image = Image {
            h2: "/lab/h2".into(),
            out: Some("/lab/image".into()),
            env: BTreeMap::from([("H2_OPT".to_owned(), "2".to_owned())]),
        };
        let bake = BakeReq {
            name: "Lightmaps".into(),
            maps: vec!["05a_deltaapproach".into()],
            tier: Some("final".into()),
            ..BakeReq::default()
        };
        let run_dir = cfg.dir("runs").join("0007");
        let cmd = bake_command(&cfg, "0007", &bake, &image, &run_dir);
        assert_eq!(cmd.get_program(), "nice");
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let summary = run_dir.join("bake.tsv").display().to_string();
        let disc = root.join("halo2.iso").display().to_string();
        let mut want = vec!["-n", "15", "/lab/h2", "lighting", "lightmaps", "05a_deltaapproach", "--all", "--resume", "--summary"];
        want.push(summary.as_str());
        want.extend(["--tier", "final", "--disc", disc.as_str(), "--out", "/lab/image"]);
        assert_eq!(args, want);
        assert!(!args.iter().any(|a| a == "--data"));
        let env: BTreeMap<String, Option<String>> = cmd
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned())))
            .collect();
        assert_eq!(env.get("H2_OPT"), Some(&Some("2".to_owned())));
        assert_eq!(env.get("H2_LAB_JOB_ID"), Some(&Some("0007".to_owned())));
        assert_eq!(cmd.get_current_dir(), Some(run_dir.as_path()));
    }

    #[test]
    fn the_guest_exit_line_gives_the_outcome_and_its_status() {
        assert_eq!(
            guest_exit_outcome("app: guest thread exited: Returned\n"),
            Some("Returned")
        );
        assert_eq!(
            guest_exit_outcome("app: guest thread exited: Failed(\"boom\")"),
            Some("Failed(\"boom\")")
        );
        assert_eq!(guest_exit_outcome("outcome: SliceLimit"), None);
        assert!(status_for_outcome("Returned").success());
        assert_eq!(status_for_outcome("Panicked(\"x\")").code(), Some(1));
    }

    #[test]
    fn a_game_that_exits_by_itself_keeps_its_own_status() {
        let (mut child, log) = game("own", "echo 'app: guest thread exited: Returned'; exit 3");
        let (st, outcome) = wait_game(
            &mut child,
            &log,
            Duration::from_secs(30),
            Duration::from_secs(1),
        )
        .unwrap();
        let _ = fs::remove_file(&log);
        assert_eq!(st.code(), Some(3));
        assert_eq!(outcome, None);
    }

    #[test]
    fn a_game_that_lingers_after_its_guest_returned_is_stopped_with_that_outcome() {
        let t = Instant::now();
        let (mut child, log) = game(
            "linger",
            "echo 'frame stats: 300 frames'; echo 'app: guest thread exited: Returned'; exec sleep 60",
        );
        let (st, outcome) = wait_game(
            &mut child,
            &log,
            Duration::from_millis(100),
            Duration::from_secs(2),
        )
        .unwrap();
        let _ = fs::remove_file(&log);
        assert!(st.success(), "{st:?}");
        assert_eq!(outcome.as_deref(), Some("Returned"));
        assert!(t.elapsed() < Duration::from_secs(20), "{:?}", t.elapsed());
    }

    #[test]
    fn a_lingering_game_that_ignores_sigterm_is_killed_and_keeps_a_failed_outcome() {
        let t = Instant::now();
        let (mut child, log) = game(
            "ignore",
            "trap '' TERM; echo 'app: guest thread exited: Failed(\"crash\")'; sleep 60",
        );
        let (st, outcome) = wait_game(
            &mut child,
            &log,
            Duration::from_millis(100),
            Duration::from_millis(300),
        )
        .unwrap();
        let _ = fs::remove_file(&log);
        assert_eq!(st.code(), Some(1));
        assert_eq!(outcome.as_deref(), Some("Failed(\"crash\")"));
        assert!(t.elapsed() < Duration::from_secs(20), "{:?}", t.elapsed());
    }

    #[test]
    fn a_game_still_running_its_guest_is_not_stopped() {
        let (mut child, log) = game("running", "echo 'frame stats: 10 frames'; sleep 1");
        let (st, outcome) = wait_game(
            &mut child,
            &log,
            Duration::from_millis(1),
            Duration::from_millis(1),
        )
        .unwrap();
        let _ = fs::remove_file(&log);
        assert!(st.success(), "{st:?}");
        assert_eq!(outcome, None);
    }

    #[test]
    fn the_summary_is_the_last_report_and_its_worst_frames() {
        let log = "entry 0x1, running\n\
            frame stats: 10 frames from 0, 30.00 fps; frame ms p50 33.0 p90 33.0 p99 40.0 max 41.0; over 33.3 ms: 2\n\
            frame stats: 900 frames from 300, 29.10 fps; frame ms p50 33.1 p90 34.0 p99 52.0 max 80.2; over 33.3 ms: 40\n  \
            mean ms/frame: cpu 10.00\n  mean per frame: draws 900.0\n  worst frames:\n    \
            #1 80.2 ms: cpu 50.0\n    #2 60.1 ms: cpu 40.0\n    #3 55.0 ms: cpu 30.0\n    #4 54.0 ms: cpu 30.0\n\
            DbgPrint: x\noutcome: stopped at present 1200\n";
        let s = summarize(log.as_bytes()).unwrap();
        assert_eq!(s.len(), 5, "{s:?}");
        assert!(s[0].starts_with("frame stats: 900 frames"));
        assert_eq!(s[3], "#3 55.0 ms: cpu 30.0");
        assert_eq!(s[4], "outcome: stopped at present 1200");
        assert!(summarize("nothing here".as_bytes()).unwrap().is_empty());
    }

    #[test]
    fn oversized_log_lines_are_skipped_without_losing_later_reports() {
        let mut log = b"frame stats: ".to_vec();
        log.resize(1 << 20, b'x');
        log.extend_from_slice(b"\nframe stats: small\noutcome: complete");
        assert_eq!(summarize(log.as_slice()).unwrap(), ["frame stats: small", "outcome: complete"]);
    }

    #[test]
    fn the_image_key_covers_commit_features_and_env() {
        let env = |v: &[(&str, &str)]| {
            v.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let base = image_key("abc", &[], &env(&[("H2_OPT", "2")]), "");
        assert_eq!(base, image_key("abc", &[], &env(&[("H2_OPT", "2")]), ""));
        assert_ne!(base, image_key("abd", &[], &env(&[("H2_OPT", "2")]), ""));
        assert_ne!(
            base,
            image_key("abc", &["perf".into()], &env(&[("H2_OPT", "2")]), "")
        );
        assert_ne!(base, image_key("abc", &[], &env(&[("H2_OPT", "3")]), ""));
        assert_ne!(
            base,
            image_key("abc", &[], &env(&[("H2_OPT", "2")]), "f00d")
        );
    }
}
