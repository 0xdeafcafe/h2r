//! The per-user macOS LaunchAgent for the lab host (docs/apps/cli/lab.md).

mod log;

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::json;

use super::{DEFAULT_MAX_JOBS, host, host::HostConfig, host_config, install_config, lan};

const LABEL: &str = "com.0xdeafcafe.h2recomp.lab";
const SERVICE_ABI: &str = "h2-lab LaunchAgent 1";
const SERVE_INSTALLED: &str = "serve-installed";
const OUT_LOG: &str = "logs/host.stdout.log";
const ERR_LOG: &str = "logs/host.stderr.log";
const UPDATE_LOG: &str = "logs/host-update.log";
const ACCESS_LOG: &str = "logs/host-access.log";

pub(super) const WATCH_LOGS: &[&str] = &[OUT_LOG, ERR_LOG, UPDATE_LOG, ACCESS_LOG];

/// Pairing writes come from both the daemon and local commands. Lock a
/// separate file so rotation can replace the log while keeping the lock.
pub(super) fn access_event(root: &Path, event: &str) {
    let result = (|| {
        let logs = root.join("logs");
        fs::create_dir_all(&logs)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(logs.join(".host-access.lock"))?;
        lock.lock()?;
        writeln!(log::Log::open(root.join(ACCESS_LOG))?, "lab access: {event}")
    })();
    if let Err(error) = result {
        let _ = writeln!(io::stderr().lock(), "lab: writing access log: {error}");
    }
}

fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .context("HOME is needed for the lab LaunchAgent")
}

fn plist_path() -> Result<PathBuf> {
    Ok(home()?
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

/// The installed `h2-lab`: the program launchd runs.
fn stable_binary(cfg: &HostConfig) -> PathBuf {
    cfg.dir("bin").join("h2-lab")
}

/// The installed `h2` the host runs games with, unless `--h2` names one.
pub(super) fn stable_h2(cfg: &HostConfig) -> PathBuf {
    cfg.dir("bin").join("h2")
}

fn built_binary(cfg: &HostConfig) -> PathBuf {
    cfg.repo.join("target/release/h2-lab")
}

fn built_h2_binary(cfg: &HostConfig) -> PathBuf {
    cfg.repo.join("target/release/h2")
}

#[derive(Default)]
struct LaunchOutput {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

trait Launchctl {
    fn run(&self, args: &[&OsStr]) -> Result<LaunchOutput>;
}

struct SystemLaunchctl;
impl Launchctl for SystemLaunchctl {
    fn run(&self, args: &[&OsStr]) -> Result<LaunchOutput> {
        let output = Command::new("/bin/launchctl")
            .args(args)
            .output()
            .context("running launchctl")?;
        Ok(LaunchOutput {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

fn checked(ctl: &impl Launchctl, args: &[&OsStr]) -> Result<LaunchOutput> {
    let output = ctl.run(args)?;
    ensure!(
        output.code == Some(0),
        "launchctl {} failed ({:?}): {}",
        args[0].to_string_lossy(),
        output.code,
        output.stderr.trim()
    );
    Ok(output)
}

struct Job {
    domain: String,
    target: String,
}

impl Job {
    fn new(uid: u32) -> Self {
        let domain = format!("gui/{uid}");
        let target = format!("{domain}/{LABEL}");
        Self { domain, target }
    }

    fn current() -> Self {
        // SAFETY: geteuid has no preconditions.
        Self::new(unsafe { libc::geteuid() })
    }

    fn status(&self, ctl: &impl Launchctl) -> Result<Option<JobStatus>> {
        let output = ctl.run(&["print".as_ref(), self.target.as_ref()])?;
        match output.code {
            Some(0) => Ok(Some(JobStatus::parse(&output.stdout))),
            Some(113) => Ok(None), // launchd's "could not find service"
            _ if output.stderr.contains("Could not find domain")
                || output.stderr.contains("Could not find service") =>
            {
                Ok(None)
            }
            _ => bail!(
                "launchctl print {} failed: {}",
                self.target,
                output.stderr.trim()
            ),
        }
    }

    fn bootstrap(&self, ctl: &impl Launchctl, plist: &Path) -> Result<()> {
        checked(ctl, &["enable".as_ref(), self.target.as_ref()])?;
        checked(
            ctl,
            &[
                "bootstrap".as_ref(),
                self.domain.as_ref(),
                plist.as_os_str(),
            ],
        )?;
        checked(ctl, &["kickstart".as_ref(), self.target.as_ref()])?;
        Ok(())
    }

    fn bootout(&self, ctl: &impl Launchctl) -> Result<()> {
        checked(ctl, &["bootout".as_ref(), self.target.as_ref()])?;
        Ok(())
    }

    fn kickstart(&self, ctl: &impl Launchctl) -> Result<()> {
        checked(
            ctl,
            &["kickstart".as_ref(), "-k".as_ref(), self.target.as_ref()],
        )?;
        Ok(())
    }
}

/// What `launchctl print` says about the job: its top-level fields only.
#[derive(Debug, Default)]
struct JobStatus {
    pid: Option<u32>,
    /// `state`: `running`, `spawn scheduled`, `spawn failed`, ...
    state: Option<String>,
    /// `job state`, which some macOS versions print beside `state`.
    job_state: Option<String>,
    /// `last exit code`, as launchd prints it (`78: EX_CONFIG`).
    last_exit: Option<String>,
    /// `last exit reason` (`OS_REASON_CODESIGNING`).
    last_exit_reason: Option<String>,
    /// `properties` (`keepalive | runatload | penalty box | ...`).
    properties: Option<String>,
    program: Option<PathBuf>,
    working_directory: Option<PathBuf>,
}

impl JobStatus {
    fn parse(output: &str) -> Self {
        let mut status = Self::default();
        let mut depth = 0usize;
        for line in output.lines() {
            let line = line.trim();
            if line.starts_with('}') {
                depth = depth.saturating_sub(1);
                continue;
            }
            if depth == 1
                && let Some((key, value)) = line.split_once(" = ")
            {
                let text = || Some(value.to_owned());
                match key {
                    "pid" => status.pid = value.parse().ok().filter(|pid| *pid > 0),
                    "state" => status.state = text(),
                    "job state" => status.job_state = text(),
                    "last exit code" => status.last_exit = text(),
                    "last exit reason" => status.last_exit_reason = text(),
                    "properties" => status.properties = text(),
                    "program" => status.program = Some(value.into()),
                    "working directory" => status.working_directory = Some(value.into()),
                    _ => {}
                }
            }
            if line.ends_with('{') {
                depth += 1;
            }
        }
        status
    }

    fn exit_code(&self) -> Option<i32> {
        let code = self.last_exit.as_deref()?;
        code.split(':').next()?.trim().parse().ok()
    }

    fn in_penalty_box(&self) -> bool {
        self.properties
            .as_deref()
            .is_some_and(|p| p.contains("penalty box"))
    }

    fn spawn_failed(&self) -> bool {
        [&self.state, &self.job_state]
            .into_iter()
            .flatten()
            .any(|state| state.contains("spawn failed"))
    }

    /// launchd stopped trying: waiting will not bring the host up.
    fn gave_up(&self) -> bool {
        self.pid.is_none() && (self.in_penalty_box() || self.spawn_failed())
    }

    fn summary(&self) -> String {
        let mut parts = Vec::new();
        for (name, value) in [
            ("state", &self.state),
            ("job state", &self.job_state),
            ("last exit", &self.last_exit),
            ("last exit reason", &self.last_exit_reason),
            ("properties", &self.properties),
        ] {
            if let Some(value) = value {
                parts.push(format!("{name} {value}"));
            }
        }
        if parts.is_empty() {
            "no state reported".into()
        } else {
            parts.join(", ")
        }
    }

    fn to_json(&self) -> serde_json::Value {
        json!({
            "state": self.state,
            "job_state": self.job_state,
            "last_exit": self.last_exit,
            "last_exit_reason": self.last_exit_reason,
            "properties": self.properties,
        })
    }
}

/// How long install waits for the host to answer after loading it.
const UP_TIMEOUT: Duration = Duration::from_secs(15);
/// Lines of the stderr log a diagnosis shows.
const TAIL_LINES: usize = 20;

/// Why `path` cannot be run, or `None` when it can.
fn unusable(path: &Path) -> Option<&'static str> {
    match fs::metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some("missing"),
        Err(_) => Some("unreadable"),
        Ok(m) if !m.is_file() => Some("not a file"),
        Ok(m) if m.permissions().mode() & 0o111 == 0 => Some("not executable"),
        Ok(_) => None,
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The host's reply on `socket` when the process answering is the one
/// launchd runs.
fn ask(status: Option<&JobStatus>, socket: &Path) -> Result<serde_json::Value, String> {
    let status = status.ok_or("the LaunchAgent is not loaded")?;
    let pid = status.pid.ok_or("launchd has no process for it")?;
    let reply = host::local_status(socket)
        .map_err(|e| format!("process {pid} does not answer on {}: {e:#}", socket.display()))?;
    match reply["pid"].as_u64() {
        Some(answered) if answered == u64::from(pid) => Ok(reply),
        answered => Err(format!(
            "{} is answered by process {answered:?}, not launchd's {pid}",
            socket.display()
        )),
    }
}

/// The host's reply when it serves: running under launchd, answering on its
/// socket, with its LAN listener bound. Else why not.
fn check_live(status: Option<&JobStatus>, socket: &Path) -> Result<serde_json::Value, String> {
    let reply = ask(status, socket)?;
    if reply["listen"].is_null() {
        return Err("the host serves no LAN listener".into());
    }
    Ok(reply)
}

/// Polls until the host serves, for up to [`UP_TIMEOUT`], or until launchd
/// gives up on it.
fn wait_up(
    job: &Job,
    ctl: &impl Launchctl,
    socket: &Path,
) -> Result<(Option<JobStatus>, Result<serde_json::Value, String>)> {
    let deadline = Instant::now() + UP_TIMEOUT;
    loop {
        let status = job.status(ctl)?;
        let live = check_live(status.as_ref(), socket);
        let gave_up = status.as_ref().is_some_and(JobStatus::gave_up);
        if live.is_ok() || gave_up || Instant::now() >= deadline {
            return Ok((status, live));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The last [`TAIL_LINES`] lines of `path`; empty when it is missing.
fn tail(path: &Path) -> Vec<String> {
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let len = file.metadata().map_or(0, |m| m.len());
    let mut bytes = Vec::new();
    if file
        .seek(io::SeekFrom::Start(len.saturating_sub(16 << 10)))
        .and_then(|_| file.read_to_end(&mut bytes))
        .is_err()
    {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<_> = text.lines().map(str::to_owned).collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..].to_vec()
}

/// What most likely keeps the host down, from launchd's view of the job,
/// the paths it names and the stderr log's tail.
fn likely_causes(status: Option<&JobStatus>, stderr: &[String]) -> Vec<String> {
    let mut causes = Vec::new();
    let Some(status) = status else {
        causes.push("the LaunchAgent is not loaded; `h2-lab host install` loads it".into());
        return causes;
    };
    let config = status.exit_code() == Some(78) || status.spawn_failed();
    if config {
        let mut named = false;
        if let Some(program) = &status.program
            && let Some(why) = unusable(program)
        {
            causes.push(format!(
                "launchd cannot run {}: it is {why} (EX_CONFIG)",
                program.display()
            ));
            named = true;
        }
        if let Some(dir) = &status.working_directory
            && !dir.is_dir()
        {
            causes.push(format!(
                "the working directory {} is missing: was the checkout moved or renamed? (EX_CONFIG)",
                dir.display()
            ));
            named = true;
        }
        if !named {
            causes.push(
                "launchd could not spawn the program (EX_CONFIG) although its program and \
                 working directory exist now; loading it again retries"
                    .into(),
            );
        }
    }
    if status
        .last_exit_reason
        .as_deref()
        .is_some_and(|r| r.contains("CODESIGNING"))
    {
        causes.push(
            "macOS refused the program's code signature; rebuild h2-lab and install again".into(),
        );
    }
    if let Some(line) = stderr.iter().rev().find(|l| l.contains("binding LAN address")) {
        let port = line
            .split("binding LAN address ")
            .nth(1)
            .and_then(|rest| rest.split(|c: char| c == ':' || c.is_whitespace()).nth(1))
            .and_then(|port| port.parse::<u16>().ok())
            .unwrap_or(super::discovery::PORT);
        causes.push(format!(
            "another process holds the LAN port; `lsof -nP -iTCP:{port} -sTCP:LISTEN` names it"
        ));
    }
    if status.in_penalty_box() {
        causes.push(
            "launchd holds the job in its penalty box after failed starts and will not retry \
             soon; `h2-lab host install` boots it out and loads it again"
                .into(),
        );
    }
    if causes.is_empty() {
        match (status.pid, status.exit_code()) {
            (Some(_), _) => causes.push(
                "the process runs but does not serve yet: it may still be starting, or be stuck \
                 (see the stderr tail)"
                    .into(),
            ),
            (None, Some(code)) if code != 0 => causes.push(format!(
                "the host exited with {}; the stderr tail says why",
                status.last_exit.as_deref().unwrap_or("an error")
            )),
            _ => causes.push("launchd has not started it yet".into()),
        }
    }
    causes
}

/// The owner-facing account of a host that does not serve: what is wrong,
/// what launchd says, the likely causes and the stderr log's tail.
fn diagnosis(status: Option<&JobStatus>, down: &str, stderr_log: &Path) -> String {
    let stderr = tail(stderr_log);
    let mut out = format!("the lab host is not serving: {down}");
    if let Some(status) = status {
        out.push_str(&format!("\n  launchd: {}", status.summary()));
    }
    for cause in likely_causes(status, &stderr) {
        out.push_str(&format!("\n  likely cause: {cause}"));
    }
    if stderr.is_empty() {
        out.push_str(&format!(
            "\n  {} is empty: the program wrote nothing (launchd may never have started it)",
            stderr_log.display()
        ));
    } else {
        out.push_str(&format!("\n  {} ends:", stderr_log.display()));
        for line in &stderr {
            out.push_str(&format!("\n    {line}"));
        }
    }
    out
}

/// Issues a pairing code for `root` once the running host's reply shows it
/// serves that root with the key the code pins.
fn issue_code(root: &Path, live: &serde_json::Value) -> Result<String> {
    let served = live["root"].as_str().map(PathBuf::from);
    ensure!(
        served.as_deref().is_some_and(|served| same_path(served, root)),
        "the running host serves root {}, not {}; no code issued",
        served.as_deref().map_or("(unknown)".into(), |s| s.display().to_string()),
        root.display()
    );
    if let Some(served) = live["lan_pin"].as_str() {
        ensure!(
            served == lan::pin(root)?,
            "the running host presents a TLS key other than the one {} holds; \
             `h2-lab host install` restarts it on the current key; no code issued",
            root.join("auth").display()
        );
    }
    lan::new_pairing(root)
}

/// The addresses a driver can pair with: `listen` itself, or for a wildcard
/// address each up, non-loopback IPv4 interface address with its port.
fn lan_addresses(listen: SocketAddr) -> Vec<SocketAddr> {
    if !listen.ip().is_unspecified() {
        return vec![listen];
    }
    let mut out = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list`, freed below with freeifaddrs.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return out;
    }
    let mut node = list;
    while !node.is_null() {
        // SAFETY: `node` is a non-null entry of the list getifaddrs returned.
        let entry = unsafe { &*node };
        node = entry.ifa_next;
        let up = entry.ifa_flags & libc::IFF_UP as u32 != 0;
        if !up || entry.ifa_addr.is_null() {
            continue;
        }
        // SAFETY: `ifa_addr` is non-null and starts with its address family.
        if i32::from(unsafe { (*entry.ifa_addr).sa_family }) != libc::AF_INET {
            continue;
        }
        // SAFETY: an AF_INET address is a sockaddr_in.
        let sin = unsafe { &*entry.ifa_addr.cast::<libc::sockaddr_in>() };
        let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
        if !ip.is_loopback() && !ip.is_link_local() {
            out.push(SocketAddr::from((ip, listen.port())));
        }
    }
    // SAFETY: `list` came from getifaddrs and is freed once.
    unsafe { libc::freeifaddrs(list) };
    out.sort();
    out.dedup();
    out
}

/// Whether something accepts connections on `addr` (loopback for a wildcard).
fn port_taken(addr: SocketAddr) -> bool {
    let target = if addr.ip().is_unspecified() {
        SocketAddr::from((Ipv4Addr::LOCALHOST, addr.port()))
    } else {
        addr
    };
    TcpStream::connect_timeout(&target, Duration::from_millis(500)).is_ok()
}

pub(super) fn command(op: &str, args: &[String]) -> Result<()> {
    match op {
        "pair-code" => {
            println!("{}", pair_code(args)?);
            return Ok(());
        }
        "unpair" => {
            lan::revoke(&pairing_root(args)?)?;
            println!("Lab pairing revoked.");
            return Ok(());
        }
        "service-abi" => {
            ensure!(
                args.is_empty() || matches!(args, [flag] if flag == "--max-jobs"),
                "unexpected host service arguments"
            );
            println!("{SERVICE_ABI}");
            return Ok(());
        }
        _ => {}
    }
    ensure!(
        cfg!(target_os = "macos"),
        "the lab LaunchAgent requires macOS"
    );

    let plist = plist_path()?;
    let job = Job::current();
    let ctl = SystemLaunchctl;
    if op == "status" {
        no_args(op, args)?;
        return status(&job, &ctl, &plist);
    }

    // A single label is shared even when two installers choose different lab
    // roots. Keep the lock file in place so all installers lock the same inode.
    let dir = plist.parent().context("LaunchAgents directory")?;
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(format!(".{LABEL}.lock")))?;
    lock.lock()
        .context("locking the lab LaunchAgent configuration")?;

    match op {
        "install" => install(&job, &ctl, &plist, install_config(args)?),
        "uninstall" => {
            no_args(op, args)?;
            uninstall(&job, &ctl, &plist)
        }
        "update" => {
            no_args(op, args)?;
            ensure!(
                job.status(&ctl)?.is_some(),
                "the lab LaunchAgent is not loaded"
            );
            let socket = installed_path(&plist, "--socket")?;
            super::client::run(
                "update",
                vec![
                    "--host".into(),
                    "local".into(),
                    "--socket".into(),
                    path_str(&socket)?.into(),
                ],
            )
        }
        _ => bail!("unknown lab host command {op:?}"),
    }
}

fn no_args(op: &str, args: &[String]) -> Result<()> {
    if !args.is_empty() {
        return Err(super::HELP_HOST.error(format!("{op} takes no arguments")));
    }
    Ok(())
}

fn pairing_root(args: &[String]) -> Result<PathBuf> {
    match args {
        [] => {
            if cfg!(target_os = "macos") {
                let plist = plist_path()?;
                if plist.try_exists()? {
                    return installed_path(&plist, "--root");
                }
            }
            Ok(super::cache_dir().join("lab"))
        }
        [flag, path] if flag == "--root" => Ok(PathBuf::from(path)),
        _ => Err(super::HELP_HOST.error("expected only an optional --root <DIR>")),
    }
}

/// `pair-code`'s `--root` and `--socket`, either optional.
fn pair_code_args(args: &[String]) -> Result<(Option<PathBuf>, Option<PathBuf>)> {
    let (mut root, mut socket) = (None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let slot = match flag.as_str() {
            "--root" => &mut root,
            "--socket" => &mut socket,
            _ => {
                return Err(super::HELP_HOST.error("expected only --root <DIR> and --socket <PATH>"));
            }
        };
        let value = it
            .next()
            .ok_or_else(|| super::HELP_HOST.error(format!("{flag} needs a value")))?;
        *slot = Some(PathBuf::from(value));
    }
    Ok((root, socket))
}

/// A pairing code for the host that serves now: the LaunchAgent when one is
/// installed for the root, else a foreground host on the socket. Refuses,
/// with why, when that host is down, so no code goes out that nobody honours.
fn pair_code(args: &[String]) -> Result<String> {
    let (root, socket) = pair_code_args(args)?;
    if cfg!(target_os = "macos") && socket.is_none() {
        let plist = plist_path()?;
        if plist.try_exists()?
            && let (Ok(installed_root), Ok(installed_socket)) = (
                installed_path(&plist, "--root"),
                installed_path(&plist, "--socket"),
            )
            && root.as_deref().is_none_or(|root| same_path(root, &installed_root))
        {
            let status = Job::current().status(&SystemLaunchctl)?;
            return match check_live(status.as_ref(), &installed_socket) {
                Ok(live) => issue_code(&installed_root, &live),
                Err(down) => bail!(
                    "{}\nNo code issued: `h2-lab host install` repairs and restarts it.",
                    diagnosis(status.as_ref(), &down, &installed_root.join(ERR_LOG))
                ),
            };
        }
    }
    let root = root.unwrap_or_else(|| super::cache_dir().join("lab"));
    let socket = socket.unwrap_or_else(super::default_socket);
    match host::local_status(&socket) {
        Ok(live) if !live["listen"].is_null() => issue_code(&root, &live),
        Ok(_) => bail!(
            "the lab host on {} serves no LAN listener; restart it with --listen IP:PORT; no code issued",
            socket.display()
        ),
        Err(error) => bail!(
            "no lab host answers on {} ({error:#}); start one (`h2-lab host --listen 0.0.0.0:29422`) \
             or install the LaunchAgent (`h2-lab host install`); no code issued",
            socket.display()
        ),
    }
}

/// Checks and fixes every path the plist names before launchd sees it.
/// Returns what it fixed; refuses, naming the path, what it cannot fix.
fn settle_paths(cfg: &mut HostConfig) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    // The checkout the host builds from and works in.
    ensure!(
        cfg.repo.is_dir(),
        "the checkout {} is missing; pass --repo <DIR>",
        cfg.repo.display()
    );
    // StandardOutPath and StandardErrorPath.
    let logs = cfg.dir("logs");
    fs::create_dir_all(&logs).with_context(|| format!("creating {}", logs.display()))?;
    // The h2 the host plays with: `--h2`, else the source of `<root>/bin/h2`.
    let Some(why) = unusable(&cfg.h2) else {
        return Ok(notes);
    };
    let named = if cfg.explicit_h2 { "--h2" } else { "the h2 beside h2-lab" };
    let built = built_h2_binary(cfg);
    let stable = stable_h2(cfg);
    let fallback = if let Some(built_why) = unusable(&built) {
        // Without a build, an installed copy still serves the default.
        ensure!(
            !cfg.explicit_h2 && unusable(&stable).is_none(),
            "{named} {} is {why}, and {} is {built_why}; build it \
             (cargo build --release -p cli --bin h2) or pass --h2 <PATH>",
            cfg.h2.display(),
            built.display()
        );
        stable.clone()
    } else {
        built
    };
    if cfg.explicit_h2 && same_path(&cfg.h2, &stable) {
        // `--h2` names the installed copy: put the build there.
        install_binary(&fallback, &stable, cfg, None, false)?;
        notes.push(format!(
            "--h2 {} was {why}; installed {} there",
            stable.display(),
            fallback.display()
        ));
    } else {
        notes.push(format!(
            "{named} {} is {why}; using {}",
            cfg.h2.display(),
            fallback.display()
        ));
        cfg.h2 = fallback;
    }
    Ok(notes)
}

/// Why `<root>/bin/h2-lab`, the program launchd runs, cannot serve, or
/// `None` when it runs and answers `host service-abi`.
fn program_problem(cfg: &HostConfig) -> Option<String> {
    let program = stable_binary(cfg);
    if let Some(why) = unusable(&program) {
        return Some(format!("{} is {why}", program.display()));
    }
    let answer = Command::new(&program)
        .args(["host", "service-abi"])
        .stdin(Stdio::null())
        .output();
    match answer {
        Ok(out) if out.status.success() && out.stdout == format!("{SERVICE_ABI}\n").as_bytes() => {
            None
        }
        Ok(_) => Some(format!("{} does not answer `host service-abi`", program.display())),
        Err(e) => Some(format!("{} does not run: {e}", program.display())),
    }
}

/// Boots the job out and waits until launchd has dropped it.
fn unload(job: &Job, ctl: &impl Launchctl) -> Result<()> {
    job.bootout(ctl)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while job.status(ctl)?.is_some() {
        ensure!(
            Instant::now() < deadline,
            "launchd still lists {LABEL} after bootout"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn install(job: &Job, ctl: &impl Launchctl, path: &Path, mut cfg: HostConfig) -> Result<()> {
    ensure!(cfg.lan.is_some(), "host install requires a LAN listener");
    if cfg.cargo.is_relative() && cfg.cargo.components().count() > 1 {
        cfg.cargo = std::env::current_dir()?.join(cfg.cargo);
    }
    for note in settle_paths(&mut cfg)? {
        eprintln!("lab: {note}");
    }
    let args = launch_args(&cfg)?;
    let installed = path.try_exists()?;
    let loaded = job.status(ctl)?.is_some();
    ensure!(!loaded || installed, "{LABEL} is loaded without its plist");
    let same = installed && installed_args(path).is_ok_and(|old| old == args);
    // A repaired plist is written again, in today's form.
    let mut rewrite = !same;
    if loaded {
        // A serving host with these settings only needs a code. One that does
        // not serve is diagnosed, booted out and loaded again below.
        let socket = if same {
            Ok(cfg.socket.clone())
        } else {
            installed_path(path, "--socket").map_err(|e| format!("{e:#}"))
        };
        let (status, live) = match &socket {
            Ok(socket) => wait_up(job, ctl, socket)?,
            Err(why) => (job.status(ctl)?, Err(why.clone())),
        };
        match live {
            Ok(live) if same => {
                println!("{}", issue_code(&cfg.root, &live)?);
                return Ok(());
            }
            Ok(_) => bail!(
                "the lab LaunchAgent serves with different settings; uninstall it before reinstalling"
            ),
            Err(down) => {
                let root = installed_path(path, "--root").unwrap_or_else(|_| cfg.root.clone());
                eprintln!(
                    "lab: {}",
                    diagnosis(status.as_ref(), &down, &root.join(ERR_LOG))
                );
                eprintln!("lab: booting the LaunchAgent out to load it again");
                unload(job, ctl)?;
                rewrite = true;
            }
        }
    }
    {
        let _activity = host::activity_lock(&cfg.root)?;
        match UnixStream::connect(&cfg.socket) {
            Ok(_) => bail!(
                "a host is listening on {}; stop it before installing the LaunchAgent",
                cfg.socket.display()
            ),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) => {}
            Err(e) => return Err(e).with_context(|| format!("checking {}", cfg.socket.display())),
        }
        if let Some(lan) = &cfg.lan
            && port_taken(lan.addr)
        {
            bail!(
                "something already listens on {} (another lab host?); \
                 `lsof -nP -iTCP:{} -sTCP:LISTEN` names it; stop it before installing",
                lan.addr,
                lan.addr.port()
            );
        }
        let problem = program_problem(&cfg);
        if !installed || problem.is_some() {
            if installed
                && let Some(problem) = &problem
            {
                eprintln!("lab: {problem}; installing {}", std::env::current_exe()?.display());
            }
            install_binary(&std::env::current_exe()?, &stable_binary(&cfg), &cfg, None, true)?;
        }
        let stable_h2 = stable_h2(&cfg);
        if !cfg.explicit_h2
            && !same_path(&cfg.h2, &stable_h2)
            && (!installed || unusable(&stable_h2).is_some())
        {
            install_binary(&cfg.h2, &stable_h2, &cfg, None, false)?;
        }
        if rewrite {
            let path_env = std::env::var("PATH").context("PATH is needed for lab builds")?;
            let xml = plist(&cfg, &args, &path_env)?;
            replace(
                path,
                0o600,
                |file| Ok(file.write_all(xml.as_bytes())?),
                |_| Ok(()),
            )?;
        }
        if let Err(error) = job.bootstrap(ctl, path) {
            if !installed {
                let cleanup = (|| {
                    if job.status(ctl)?.is_some() {
                        job.bootout(ctl)?;
                    }
                    fs::remove_file(path)?;
                    Ok::<_, anyhow::Error>(())
                })();
                if let Err(cleanup) = cleanup {
                    return Err(error).context(format!(
                        "retaining {} after failed rollback: {cleanup:#}",
                        path.display()
                    ));
                }
            }
            return Err(error);
        }
    }
    // The host takes the activity lock while it starts, so wait without it.
    let mut up = wait_up(job, ctl, &cfg.socket)?;
    if let Err(down) = &up.1 {
        eprintln!(
            "lab: {}",
            diagnosis(up.0.as_ref(), down, &cfg.dir(ERR_LOG))
        );
        eprintln!("lab: booting the LaunchAgent out and loading it again");
        unload(job, ctl)?;
        job.bootstrap(ctl, path)?;
        up = wait_up(job, ctl, &cfg.socket)?;
    }
    match up.1 {
        Ok(live) => {
            let at: Vec<_> = live["listen"]
                .as_str()
                .and_then(|addr| addr.parse().ok())
                .map(lan_addresses)
                .unwrap_or_default()
                .iter()
                .map(ToString::to_string)
                .collect();
            eprintln!(
                "lab: the host serves (pid {}) on {}",
                live["pid"],
                if at.is_empty() { live["listen"].to_string() } else { at.join(", ") }
            );
            println!("{}", issue_code(&cfg.root, &live)?);
            Ok(())
        }
        Err(down) => bail!(
            "{}\nNo code issued. The LaunchAgent stays installed: fix the cause and run install \
             again, or `h2-lab host uninstall`.",
            diagnosis(up.0.as_ref(), &down, &cfg.dir(ERR_LOG))
        ),
    }
}

fn uninstall(job: &Job, ctl: &impl Launchctl, plist: &Path) -> Result<()> {
    let loaded = job.status(ctl)?.is_some();
    if !plist.try_exists()? {
        ensure!(!loaded, "{LABEL} is loaded without its plist");
        return Ok(());
    }
    let root = uninstall_root(plist)?;
    remove_installation(job, ctl, plist, &root, loaded)?;
    println!("Lab LaunchAgent uninstalled.");
    Ok(())
}

/// The root an installed agent serves, for uninstall. A plist an older
/// `h2` wrote, whose program arguments are not today's, still uninstalls:
/// its `--root` wherever it sits, else the default root.
fn uninstall_root(plist: &Path) -> Result<PathBuf> {
    if let Ok(root) = installed_path(plist, "--root") {
        return Ok(root);
    }
    let args = installed_args(plist).unwrap_or_default();
    let root = args
        .windows(2)
        .find(|pair| pair[0] == "--root")
        .map(|pair| PathBuf::from(&pair[1]))
        .unwrap_or_else(|| super::cache_dir().join("lab"));
    eprintln!(
        "{} was written by another h2 version; uninstalling it with root {}",
        plist.display(),
        root.display()
    );
    Ok(root)
}

fn remove_installation(
    job: &Job,
    ctl: &impl Launchctl,
    plist: &Path,
    root: &Path,
    loaded: bool,
) -> Result<()> {
    let _activity = host::activity_lock(root)?;
    lan::revoke(root)?;
    if loaded {
        job.bootout(ctl)?;
    }
    // Keeping the plist until both steps finish lets the user retry with the
    // same root if bootout or removal fails.
    fs::remove_file(plist)?;
    Ok(())
}

fn status(job: &Job, ctl: &impl Launchctl, plist: &Path) -> Result<()> {
    let state = job.status(ctl)?;
    let installed = plist.try_exists()?;
    let pid = state.as_ref().and_then(|state| state.pid);
    let socket = installed.then(|| installed_path(plist, "--socket").ok()).flatten();
    let root = installed
        .then(|| installed_path(plist, "--root").ok())
        .flatten()
        .unwrap_or_else(|| super::cache_dir().join("lab"));
    let reply = match &socket {
        Some(socket) => ask(state.as_ref(), socket),
        None if installed => Err(format!("{} names no --socket", plist.display())),
        None => Err("the LaunchAgent is not installed".into()),
    };
    let live = reply.as_ref().ok();
    let serving = match &reply {
        Ok(reply) if reply["listen"].is_null() => Err("the host serves no LAN listener".to_owned()),
        Ok(_) => Ok(()),
        Err(down) => Err(down.clone()),
    };
    let listen = live.and_then(|reply| reply["listen"].as_str());
    let addresses: Vec<String> = listen
        .and_then(|addr| addr.parse().ok())
        .map(lan_addresses)
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect();
    let mut status = json!({
        "installed": installed,
        "loaded": state.is_some(),
        "running": pid.is_some(),
        "pid": pid,
        "answering": live.is_some(),
        "serving": serving.is_ok(),
        "version": live.and_then(|reply| reply.get("build_version")),
        "build_commit": live.and_then(|reply| reply.get("build_commit")),
        "listen": listen,
        "lan_addresses": addresses,
        "launchd": state.as_ref().map(JobStatus::to_json),
    });
    if let (true, Err(down)) = (installed, &serving) {
        let stderr_log = root.join(ERR_LOG);
        let stderr = tail(&stderr_log);
        status["problem"] = json!(down);
        status["likely_causes"] = json!(likely_causes(state.as_ref(), &stderr));
        status["stderr_log"] = json!(stderr_log);
        status["stderr_tail"] = json!(stderr);
    }
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}

pub(super) fn managed(args: &[String]) -> Result<()> {
    ensure!(
        cfg!(target_os = "macos"),
        "the lab LaunchAgent requires macOS"
    );
    let cfg = managed_config(args)?;
    let stdout = log::redirect(libc::STDOUT_FILENO, cfg.dir(OUT_LOG))?;
    let stderr = log::redirect(libc::STDERR_FILENO, cfg.dir(ERR_LOG))?;
    if let Err(error) = std::env::set_current_dir(&cfg.repo) {
        eprintln!(
            "lab: checkout {}: {error}; builds fail until `h2-lab host install` names one that exists",
            cfg.repo.display()
        );
    }
    let outcome = host::serve(cfg);
    if let Err(error) = &outcome {
        eprintln!("lab: {error:#}");
    }
    // Retain startup failures even if the process returns before the drainers
    // have had a chance to write their current pipe buffers.
    let _ = std::io::stdout().flush();
    stderr.finish()?;
    stdout.finish()?;
    outcome
}

fn managed_config(args: &[String]) -> Result<HostConfig> {
    let mut cfg = host_config(args)?;
    cfg.managed = true;
    if !cfg.explicit_h2 {
        cfg.h2 = stable_h2(&cfg);
    }
    Ok(cfg)
}

fn installed_args(path: &Path) -> Result<Vec<String>> {
    let output = Command::new("/usr/bin/plutil")
        .args(["-extract", "ProgramArguments", "json", "-o", "-", "--"])
        .arg(path)
        .output()
        .with_context(|| format!("reading {}", path.display()))?;
    ensure!(
        output.status.success(),
        "reading {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    serde_json::from_slice(&output.stdout).with_context(|| format!("reading {}", path.display()))
}

fn installed_path(plist: &Path, flag: &str) -> Result<PathBuf> {
    let args = installed_args(plist)?;
    let [_, host, entry, rest @ ..] = &args[..] else {
        bail!(
            "incomplete LaunchAgent program arguments in {}",
            plist.display()
        );
    };
    ensure!(
        host == "host" && entry == SERVE_INSTALLED,
        "unexpected LaunchAgent program arguments in {}",
        plist.display()
    );
    rest.chunks_exact(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| PathBuf::from(&pair[1]))
        .with_context(|| format!("{flag} missing from {}", plist.display()))
}

fn launch_args(cfg: &HostConfig) -> Result<Vec<String>> {
    let mut args = vec![
        path_str(&stable_binary(cfg))?.to_owned(),
        "host".into(),
        SERVE_INSTALLED.into(),
    ];
    for (flag, path) in [
        ("--root", Some(cfg.root.as_path())),
        ("--socket", Some(cfg.socket.as_path())),
        ("--repo", Some(cfg.repo.as_path())),
        ("--disc", Some(cfg.disc.as_path())),
        ("--h2", cfg.explicit_h2.then_some(cfg.h2.as_path())),
        ("--out", cfg.out.as_deref()),
        ("--data", Some(cfg.data.as_path())),
        ("--cargo", Some(cfg.cargo.as_path())),
    ] {
        if let Some(path) = path {
            args.extend([flag.into(), path_str(path)?.into()]);
        }
    }
    // Keep the default arguments compatible with existing installations.
    if cfg.max_jobs != DEFAULT_MAX_JOBS {
        args.extend(["--max-jobs".into(), cfg.max_jobs.to_string()]);
    }
    if let Some(lan) = &cfg.lan {
        args.extend(["--listen".into(), lan.addr.to_string()]);
        if let Some(name) = &lan.name {
            args.extend(["--name".into(), name.clone()]);
        }
    }
    for (flag, value, default) in [
        ("--target-limit", cfg.target_limit, super::build_cache::DEFAULT_TARGET_LIMIT),
        ("--obj-cache-limit", cfg.obj_cache_limit, super::build_cache::DEFAULT_OBJECT_LIMIT),
        ("--disk-floor", cfg.disk_floor, super::build_cache::DEFAULT_DISK_FLOOR),
    ] {
        if value != default {
            args.extend([flag.into(), value.to_string()]);
        }
    }
    let defaults = super::takeover::Config::default();
    for (flag, value, default) in [
        ("--takeover-timeout", cfg.takeover.timeout_seconds, defaults.timeout_seconds),
        ("--takeover-cooldown", cfg.takeover.cooldown_seconds, defaults.cooldown_seconds),
    ] {
        if value != default {
            args.extend([flag.into(), value.to_string()]);
        }
    }
    Ok(args)
}

fn path_str(path: &Path) -> Result<&str> {
    path.to_str()
        .with_context(|| format!("{} is not a UTF-8 path", path.display()))
}

fn plist(cfg: &HostConfig, args: &[String], path_env: &str) -> Result<String> {
    let mut xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><true/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
    <key>ProgramArguments</key>
    <array>
"#
    );
    for arg in args {
        xml.push_str("        ");
        xml_string(&mut xml, arg)?;
        xml.push('\n');
    }
    xml.push_str("    </array>\n");
    // No WorkingDirectory: launchd fails every spawn of a job whose working
    // directory is gone (EX_CONFIG), as a renamed checkout leaves it, before
    // the host can log why. The host changes to its checkout itself (`managed`).
    for (key, path) in [
        ("StandardOutPath", cfg.dir(OUT_LOG)),
        ("StandardErrorPath", cfg.dir(ERR_LOG)),
    ] {
        xml.push_str(&format!("    <key>{key}</key>"));
        xml_string(&mut xml, path_str(&path)?)?;
        xml.push('\n');
    }
    xml.push_str("    <key>EnvironmentVariables</key>\n    <dict><key>PATH</key>");
    xml_string(&mut xml, path_env)?;
    xml.push_str("</dict>\n</dict>\n</plist>\n");
    Ok(xml)
}

fn xml_string(xml: &mut String, s: &str) -> Result<()> {
    xml.push_str("<string>");
    for c in s.chars() {
        match c {
            '&' => xml.push_str("&amp;"),
            '<' => xml.push_str("&lt;"),
            '>' => xml.push_str("&gt;"),
            '\r' => xml.push_str("&#13;"),
            '\t'
            | '\n'
            | '\u{20}'..='\u{d7ff}'
            | '\u{e000}'..='\u{fffd}'
            | '\u{10000}'..='\u{10ffff}' => xml.push(c),
            _ => bail!("launchd plist value contains an invalid XML character"),
        }
    }
    xml.push_str("</string>");
    Ok(())
}

/// Call with the lab activity lock held.
pub(super) fn stage_update(cfg: &HostConfig) -> Result<()> {
    ensure!(cfg.managed, "updates require an installed lab LaunchAgent");
    fs::create_dir_all(cfg.dir("logs"))?;
    let mut log = log::Log::open(cfg.dir(UPDATE_LOG))?;
    let result = (|| {
        let mut git = Command::new("git");
        git.args(["pull", "--ff-only"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .current_dir(&cfg.repo);
        run_update_step(cfg, git, &mut log, "git pull")?;

        // The checkout's new HEAD builds in the worktree and Cargo target
        // that image jobs use, so a commit both of them build compiles
        // once (docs/apps/cli/lab.md, "Running and updating the LaunchAgent").
        let commit = super::transfer::resolve_commit(&cfg.repo, "HEAD")?
            .context("the checkout has no HEAD commit")?;
        let checkout = super::build_cache::checkout_command(cfg, &commit)?;
        run_update_step(cfg, checkout, &mut log, &format!("checkout of {commit}"))?;
        run_update_step(cfg, super::build_cache::lfs_command(cfg), &mut log, "git lfs pull")?;
        super::build_cache::ensure_dir(&super::build_cache::target_dir(cfg))?;
        let src = cfg.dir("src/current");
        match super::build_cache::rustc_wrapper(&src, |k| std::env::var(k).ok()) {
            Some((wrapper, from)) => {
                writeln!(log, "lab host update: rustc wrapper {wrapper} (from {from})")?
            }
            None => writeln!(log, "lab host update: no rustc wrapper")?,
        }
        // The update builds like a job does, so it frees disk the same way.
        super::build_cache::ensure_free(
            cfg,
            None,
            &mut || super::build_cache::disk(&cfg.root).map(|d| d.free_bytes),
            &mut log,
        )?;
        let cargo = super::build_cache::cargo_command(cfg, &src, &[]);
        run_update_step(cfg, cargo, &mut log, "cargo build")?;
        let lab = super::build_cache::lab_cargo_command(cfg, &src);
        run_update_step(cfg, lab, &mut log, "cargo build of h2-lab")?;
        install_binary(&super::build_cache::built_h2(cfg), &stable_h2(cfg), cfg, None, false)?;
        install_binary(&super::build_cache::built_lab(cfg), &stable_binary(cfg), cfg, None, true)
    })();
    let _ = match &result {
        Ok(()) => writeln!(log, "lab host update: installed replacement"),
        Err(error) => writeln!(log, "lab host update: failed: {error:#}"),
    };
    result
}

fn run_update_step(
    cfg: &HostConfig,
    mut cmd: Command,
    log: &mut log::Log,
    what: &str,
) -> Result<()> {
    let dir = cmd.get_current_dir().unwrap_or(cfg.repo.as_path()).to_owned();
    writeln!(log, "lab host update: {what} in {}", dir.display())?;
    let (mut reader, writer) = io::pipe()?;
    let mut child = cmd
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .spawn()
        .with_context(|| format!("starting {what}"))?;
    // Close the parent's write ends so draining completes at child exit.
    drop(cmd);
    let copied = io::copy(&mut reader, log);
    if copied.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    copied.with_context(|| format!("writing {}", cfg.dir(UPDATE_LOG).display()))?;
    ensure!(
        status.success(),
        "{what} failed ({status}); see {}",
        cfg.dir(UPDATE_LOG).display()
    );
    Ok(())
}

pub(super) fn restart() -> Result<()> {
    ensure!(
        cfg!(target_os = "macos"),
        "the lab LaunchAgent requires macOS"
    );
    Job::current().kickstart(&SystemLaunchctl)
}

#[derive(Default)]
pub(super) struct AutoUpdate {
    identical: Option<(BinaryIdentity, BinaryIdentity)>,
}

impl AutoUpdate {
    /// Call with the lab activity lock held. Returns true when launchd should
    /// restart the host on the stable copy.
    pub(super) fn adopt_newer(&mut self, cfg: &HostConfig) -> Result<bool> {
        let source = built_binary(cfg);
        let dest = stable_binary(cfg);
        let src = match fs::metadata(&source) {
            Ok(src) if src.is_file() => src,
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        match fs::metadata(&dest) {
            Ok(installed) => {
                // A cached hard link can move ctime with no change to mtime.
                if src.modified()? <= installed.modified()?
                    && (src.ctime(), src.ctime_nsec())
                        <= (installed.ctime(), installed.ctime_nsec())
                {
                    return Ok(false);
                }
                let pair = (binary_identity(&src), binary_identity(&installed));
                if self.identical == Some(pair) {
                    return Ok(false);
                }
                if src.len() == installed.len() && same_bytes(&source, &dest, src.len(), pair)? {
                    self.identical = Some(pair);
                    return Ok(false);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        install_binary(&source, &dest, cfg, Some(binary_identity(&src)), true)?;
        // The game binary the host runs follows its own build, when there is one.
        let h2 = built_h2_binary(cfg);
        if h2.is_file() && !cfg.explicit_h2 {
            install_binary(&h2, &stable_h2(cfg), cfg, None, false)?;
        }
        // Write before the host exits so the line survives the restart.
        let _ = fs::create_dir_all(cfg.dir("logs")).and_then(|()| {
            writeln!(
                log::Log::open(cfg.dir(UPDATE_LOG))?,
                "lab host update: installed automatic update"
            )
        });
        Ok(true)
    }
}

fn same_bytes(
    source: &Path,
    dest: &Path,
    mut remaining: u64,
    pair: (BinaryIdentity, BinaryIdentity),
) -> Result<bool> {
    let mut src = File::open(source)?;
    let mut installed = File::open(dest)?;
    ensure!(
        pair == (
            binary_identity(&src.metadata()?),
            binary_identity(&installed.metadata()?)
        ),
        "lab host executable changed while opening it"
    );
    let mut a = [0; 64 << 10];
    let mut b = [0; 64 << 10];
    while remaining != 0 {
        let count = remaining.min(a.len() as u64) as usize;
        src.read_exact(&mut a[..count])?;
        installed.read_exact(&mut b[..count])?;
        if a[..count] != b[..count] {
            return Ok(false);
        }
        remaining -= count as u64;
    }
    check_binary_identity(source, pair.0)?;
    check_binary_identity(dest, pair.1)?;
    Ok(true)
}

/// Installs `source` as `dest`. With `probe`, `source` is the lab host and must
/// answer `host service-abi` before it replaces the program launchd needs.
fn install_binary(
    source: &Path,
    dest: &Path,
    cfg: &HostConfig,
    expected: Option<BinaryIdentity>,
    probe: bool,
) -> Result<()> {
    let mut input = File::open(source).with_context(|| format!("opening {}", source.display()))?;
    let before = input.metadata()?;
    let source_id = binary_identity(&before);
    ensure!(
        expected.is_none_or(|expected| expected == source_id),
        "{} changed before it could be installed; retry after the build finishes",
        source.display()
    );
    ensure!(
        before.is_file() && before.permissions().mode() & 0o111 != 0,
        "{} is not an executable file",
        source.display()
    );
    replace(
        dest,
        0o700,
        |output| {
            io::copy(&mut input, output)?;
            output.set_modified(before.modified()?.max(std::time::SystemTime::now()))?;
            Ok(())
        },
        |temporary| {
            // Check the staged executable before replacing the program
            // launchd needs. An older branch may omit this entry point.
            if !probe {
                return check_binary_identity(source, source_id);
            }
            let mut check = Command::new(temporary);
            check.args(["host", "service-abi"]);
            if cfg.max_jobs != DEFAULT_MAX_JOBS {
                // Older hosts reject this probe and cannot start with the cap.
                check.arg("--max-jobs");
            }
            let result = check.output().with_context(|| {
                format!("checking the lab host executable at {}", source.display())
            })?;
            ensure!(
                result.status.success() && result.stdout == format!("{SERVICE_ABI}\n").as_bytes(),
                "{} does not support this lab LaunchAgent",
                source.display()
            );
            check_binary_identity(source, source_id)
        },
    )
}

type BinaryIdentity = (u64, u64, u64, i64, i64, i64, i64);

fn check_binary_identity(path: &Path, expected: BinaryIdentity) -> Result<()> {
    ensure!(
        binary_identity(&fs::metadata(path)?) == expected,
        "{} changed while checking for an update; retry after the build finishes",
        path.display()
    );
    Ok(())
}

fn binary_identity(metadata: &fs::Metadata) -> BinaryIdentity {
    (
        metadata.dev(),
        metadata.ino(),
        metadata.len(),
        metadata.mtime(),
        metadata.mtime_nsec(),
        metadata.ctime(),
        metadata.ctime_nsec(),
    )
}

fn replace(
    dest: &Path,
    mode: u32,
    write: impl FnOnce(&mut File) -> Result<()>,
    validate: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = dest.parent().context("destination directory")?;
    fs::create_dir_all(dir)?;
    let name = dest.file_name().context("destination file name")?;
    let (mut file, temporary) = loop {
        let mut file_name = OsString::from(".");
        file_name.push(name);
        file_name.push(format!(
            ".{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let temporary = dir.join(file_name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&temporary)
        {
            Ok(file) => break (file, temporary),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("creating {}", temporary.display())),
        }
    };
    let result = (|| {
        write(&mut file)?;
        file.sync_all()?;
        // An open writable descriptor can prevent executing the staged file.
        drop(file);
        validate(&temporary)?;
        fs::rename(&temporary, dest).with_context(|| format!("installing {}", dest.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::time::Duration;

    use super::*;

    pub(super) struct Scratch(pub(super) PathBuf);

    impl Scratch {
        pub(super) fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            loop {
                let dest = std::env::temp_dir().join(format!(
                    "h2lab-service-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&dest) {
                    Ok(()) => return Self(dest),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => panic!("creating {}: {e}", dest.display()),
                }
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> HostConfig {
        HostConfig {
            root: "/lab & jobs".into(),
            socket: "/run/lab.sock".into(),
            repo: "/src/<checkout>".into(),
            disc: "/disc/halo 2.iso".into(),
            h2: "/opt/current h2".into(),
            out: Some("/game/out".into()),
            data: "/game/saves".into(),
            cargo: "/opt/tool chain/cargo".into(),
            obj_cache_limit: crate::build_cache::DEFAULT_OBJECT_LIMIT,
            target_limit: crate::build_cache::DEFAULT_TARGET_LIMIT,
            disk_floor: crate::build_cache::DEFAULT_DISK_FLOOR,
            max_jobs: DEFAULT_MAX_JOBS,
            grace: Duration::from_secs(5),
            takeover: crate::takeover::Config::default(),
            agents: PathBuf::from("/nonexistent/agents"),
            lan: Some(lan::Listen {
                addr: "0.0.0.0:29422".parse().unwrap(),
                name: Some("A & B".into()),
            }),
            managed: false,
            explicit_h2: true,
        }
    }

    #[test]
    fn identical_cached_binary_is_skipped_and_a_real_change_is_adopted() {
        let scratch = Scratch::new();
        let cfg = HostConfig {
            root: scratch.0.join("lab"),
            repo: scratch.0.join("checkout"),
            ..fixture()
        };
        let built = built_binary(&cfg);
        let stable = stable_binary(&cfg);
        fs::create_dir_all(built.parent().unwrap()).unwrap();
        fs::create_dir_all(stable.parent().unwrap()).unwrap();
        let script = format!("#!/bin/sh\nprintf '%s\\n' '{SERVICE_ABI}'\n# first\n");
        fs::write(&stable, &script).unwrap();
        let cached = scratch.0.join("cached-h2");
        fs::write(&cached, &script).unwrap();
        fs::set_permissions(&cached, fs::Permissions::from_mode(0o700)).unwrap();
        File::open(&cached)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
            .unwrap();
        fs::hard_link(&cached, &built).unwrap();

        let initial = binary_identity(&fs::metadata(&stable).unwrap());
        let mut update = AutoUpdate::default();
        assert!(!update.adopt_newer(&cfg).unwrap());
        assert!(update.identical.is_some());
        assert!(!update.adopt_newer(&cfg).unwrap());
        assert_eq!(binary_identity(&fs::metadata(&stable).unwrap()), initial);

        let changed = script.replace("# first", "# newer");
        assert_eq!(changed.len(), script.len());
        fs::remove_file(&built).unwrap();
        fs::write(&built, &changed).unwrap();
        fs::set_permissions(&built, fs::Permissions::from_mode(0o700)).unwrap();
        File::open(&built)
            .unwrap()
            .set_modified(std::time::SystemTime::now() + Duration::from_secs(120))
            .unwrap();
        assert!(update.adopt_newer(&cfg).unwrap());
        assert_eq!(fs::read_to_string(&stable).unwrap(), changed);
        assert!(!update.adopt_newer(&cfg).unwrap());
        assert_eq!(
            fs::read_to_string(cfg.dir(UPDATE_LOG)).unwrap(),
            "lab host update: installed automatic update\n"
        );
    }

    #[test]
    fn plist_pins_the_gui_session_binary_arguments_and_logs() {
        let cfg = fixture();
        let args = launch_args(&cfg).unwrap();
        assert_eq!(
            args,
            [
                "/lab & jobs/bin/h2-lab",
                "host",
                "serve-installed",
                "--root",
                "/lab & jobs",
                "--socket",
                "/run/lab.sock",
                "--repo",
                "/src/<checkout>",
                "--disc",
                "/disc/halo 2.iso",
                "--h2",
                "/opt/current h2",
                "--out",
                "/game/out",
                "--data",
                "/game/saves",
                "--cargo",
                "/opt/tool chain/cargo",
                "--listen",
                "0.0.0.0:29422",
                "--name",
                "A & B",
            ]
        );
        let xml = plist(&cfg, &args, "/usr/bin:/opt/a&b").unwrap();
        for field in [
            "<key>Label</key><string>com.0xdeafcafe.h2recomp.lab</string>",
            "<key>RunAtLoad</key><true/>",
            "<key>KeepAlive</key><true/>",
            "<key>LimitLoadToSessionType</key><string>Aqua</string>",
            "<string>/lab &amp; jobs/bin/h2-lab</string>",
            "<string>/src/&lt;checkout&gt;</string>",
            "<string>A &amp; B</string>",
            "<key>StandardOutPath</key><string>/lab &amp; jobs/logs/host.stdout.log</string>",
            "<key>StandardErrorPath</key><string>/lab &amp; jobs/logs/host.stderr.log</string>",
            "<key>PATH</key><string>/usr/bin:/opt/a&amp;b</string>",
        ] {
            assert!(xml.contains(field), "{field} missing from {xml}");
        }
        assert!(!xml.contains("WorkingDirectory"), "{xml}");
    }

    #[test]
    fn plist_persists_a_custom_job_cap() {
        let cfg = HostConfig {
            max_jobs: 2,
            ..fixture()
        };
        let args = launch_args(&cfg).unwrap();
        let xml = plist(&cfg, &args, "/usr/bin").unwrap();
        assert!(xml.contains("<string>--max-jobs</string>\n        <string>2</string>"));
    }

    #[test]
    fn a_custom_cap_keeps_the_stable_binary_if_an_update_lacks_support() {
        let scratch = Scratch::new();
        let cfg = HostConfig {
            root: scratch.0.join("lab"),
            max_jobs: 2,
            ..fixture()
        };
        let stable = stable_binary(&cfg);
        fs::create_dir_all(stable.parent().unwrap()).unwrap();
        fs::write(&stable, b"installed host").unwrap();
        let old = scratch.0.join("old-h2");
        let script =
            format!("#!/bin/sh\n[ \"$#\" -eq 2 ] || exit 1\nprintf '%s\\n' '{SERVICE_ABI}'\n");
        fs::write(&old, script).unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o700)).unwrap();

        assert!(install_binary(&old, &stable, &cfg, None, true).is_err());
        assert_eq!(fs::read(stable).unwrap(), b"installed host");
    }

    struct FakeLaunchctl {
        calls: RefCell<Vec<Vec<OsString>>>,
        outputs: RefCell<VecDeque<LaunchOutput>>,
    }

    impl Launchctl for FakeLaunchctl {
        fn run(&self, args: &[&OsStr]) -> Result<LaunchOutput> {
            self.calls
                .borrow_mut()
                .push(args.iter().map(|arg| arg.to_os_string()).collect());
            Ok(self
                .outputs
                .borrow_mut()
                .pop_front()
                .unwrap_or(LaunchOutput {
                    code: Some(0),
                    ..LaunchOutput::default()
                }))
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn an_old_plist_uninstalls_with_its_root_wherever_it_sits() {
        let scratch = Scratch::new();
        let plist = scratch.0.join("old.plist");
        let write = |args: &[&str]| {
            let items: String = args.iter().map(|a| format!("<string>{a}</string>")).collect();
            fs::write(
                &plist,
                format!(
                    "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>ProgramArguments</key><array>{items}</array></dict></plist>"
                ),
            )
            .unwrap();
        };
        write(&["/usr/local/bin/h2", "lab", "host", "serve", "--root", "/tmp/old-lab"]);
        assert_eq!(uninstall_root(&plist).unwrap(), PathBuf::from("/tmp/old-lab"));
        write(&["/usr/local/bin/h2", "lab", "serve"]);
        assert_eq!(uninstall_root(&plist).unwrap(), super::super::cache_dir().join("lab"));
    }

    #[test]
    fn uninstall_revokes_pairing_even_if_the_job_is_unloaded_or_bootout_fails() {
        let scratch = Scratch::new();
        let job = Job::new(501);
        for loaded in [false, true] {
            let dir = scratch.0.join(if loaded { "loaded" } else { "unloaded" });
            let root = dir.join("lab");
            let plist = dir.join("agent.plist");
            lan::new_pairing(&root).unwrap();
            fs::write(&plist, "installed").unwrap();
            let pairing = root.join("auth/pairing.json");
            let mut original: serde_json::Value =
                serde_json::from_slice(&fs::read(&pairing).unwrap()).unwrap();
            original["key"] = json!(vec![9; 32]);
            fs::write(&pairing, serde_json::to_vec(&original).unwrap()).unwrap();
            let ctl = FakeLaunchctl {
                calls: RefCell::default(),
                outputs: RefCell::new(VecDeque::from([LaunchOutput {
                    code: Some(1),
                    ..LaunchOutput::default()
                }])),
            };

            let result = remove_installation(&job, &ctl, &plist, &root, loaded);
            assert_eq!(result.is_err(), loaded);
            assert_eq!(plist.exists(), loaded);
            assert_eq!(ctl.calls.borrow().len(), loaded as usize);
            let revoked: serde_json::Value =
                serde_json::from_slice(&fs::read(&pairing).unwrap()).unwrap();
            assert!(revoked["offer"].is_null() && revoked["key"].is_null());
            if loaded {
                remove_installation(&job, &ctl, &plist, &root, true).unwrap();
                assert!(!plist.exists());
                assert_eq!(ctl.calls.borrow().len(), 2);
            }
        }
    }

    #[test]
    fn launchctl_targets_the_users_gui_job() {
        let job = Job::new(501);
        let ctl = FakeLaunchctl {
            calls: RefCell::default(),
            outputs: RefCell::new(VecDeque::from([
                LaunchOutput {
                    code: Some(113),
                    ..LaunchOutput::default()
                },
                LaunchOutput {
                    code: Some(0),
                    stdout: "gui/501/example = {\n  pid = 1234\n}".into(),
                    ..LaunchOutput::default()
                },
            ])),
        };
        assert!(job.status(&ctl).unwrap().is_none());
        assert_eq!(job.status(&ctl).unwrap().unwrap().pid, Some(1234));
        job.bootstrap(&ctl, Path::new("/my launch agent.plist"))
            .unwrap();
        job.kickstart(&ctl).unwrap();
        job.bootout(&ctl).unwrap();
        let target = "gui/501/com.0xdeafcafe.h2recomp.lab";
        let want = [
            vec!["print", target],
            vec!["print", target],
            vec!["enable", target],
            vec!["bootstrap", "gui/501", "/my launch agent.plist"],
            vec!["kickstart", target],
            vec!["kickstart", "-k", target],
            vec!["bootout", target],
        ];
        assert_eq!(
            &*ctl.calls.borrow(),
            &want.map(|args| args.into_iter().map(OsString::from).collect::<Vec<_>>())
        );
    }

    /// `launchctl print` for a job launchd could not spawn, as the lab Mac
    /// showed it, naming `program` and `dir`.
    fn spawn_failed(program: &Path, dir: &Path) -> String {
        format!(
            "gui/501/com.0xdeafcafe.h2recomp.lab = {{\n\
             \tactive count = 0\n\
             \tpath = /Users/me/Library/LaunchAgents/com.0xdeafcafe.h2recomp.lab.plist\n\
             \ttype = LaunchAgent\n\
             \tstate = spawn scheduled\n\
             \n\
             \tprogram = {}\n\
             \targuments = {{\n\
             \t\t{}\n\
             \t\thost\n\
             \t\tserve-installed\n\
             \t}}\n\
             \n\
             \tworking directory = {}\n\
             \n\
             \truns = 1\n\
             \tlast exit code = 78: EX_CONFIG\n\
             \tjob state = spawn failed\n\
             \n\
             \tresource coalition = {{\n\
             \t\tID = 24371\n\
             \t\tstate = active\n\
             \t}}\n\
             \n\
             \tproperties = keepalive | runatload | penalty box | inferred program\n\
             }}\n",
            program.display(),
            program.display(),
            dir.display()
        )
    }

    #[test]
    fn launchctl_print_yields_its_top_level_fields() {
        let status = JobStatus::parse(&spawn_failed(
            Path::new("/lab/bin/h2-lab"),
            Path::new("/src/h2r"),
        ));
        assert_eq!(status.pid, None);
        // The coalition's nested `state = active` is not the job's.
        assert_eq!(status.state.as_deref(), Some("spawn scheduled"));
        assert_eq!(status.job_state.as_deref(), Some("spawn failed"));
        assert_eq!(status.last_exit.as_deref(), Some("78: EX_CONFIG"));
        assert_eq!(status.exit_code(), Some(78));
        assert_eq!(status.program.as_deref(), Some(Path::new("/lab/bin/h2-lab")));
        assert_eq!(status.working_directory.as_deref(), Some(Path::new("/src/h2r")));
        assert!(status.in_penalty_box() && status.spawn_failed() && status.gave_up());
        assert_eq!(
            status.summary(),
            "state spawn scheduled, job state spawn failed, last exit 78: EX_CONFIG, \
             properties keepalive | runatload | penalty box | inferred program"
        );

        let running = JobStatus::parse("gui/501/x = {\n\tstate = running\n\tpid = 4321\n}\n");
        assert_eq!(running.pid, Some(4321));
        assert!(!running.gave_up());
    }

    #[test]
    fn a_spawn_failure_names_the_path_launchd_cannot_use() {
        let scratch = Scratch::new();
        let repo = scratch.0.join("h2r");
        fs::create_dir_all(&repo).unwrap();
        let program = scratch.0.join("lab/bin/h2-lab");
        let stderr = scratch.0.join("lab/logs/host.stderr.log");
        fs::create_dir_all(stderr.parent().unwrap()).unwrap();
        fs::write(&stderr, "").unwrap();
        let diagnose = |program: &Path, dir: &Path| {
            let status = JobStatus::parse(&spawn_failed(program, dir));
            diagnosis(Some(&status), "launchd has no process for it", &stderr)
        };

        // The program is gone.
        let text = diagnose(&program, &repo);
        assert!(text.starts_with("the lab host is not serving: launchd has no process for it"));
        assert!(text.contains("last exit 78: EX_CONFIG"), "{text}");
        assert!(
            text.contains(&format!("launchd cannot run {}: it is missing", program.display())),
            "{text}"
        );
        assert!(text.contains("penalty box"), "{text}");
        assert!(text.contains("is empty"), "{text}");
        assert!(!text.contains("working directory"), "{text}");

        // The program is there but not executable.
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(diagnose(&program, &repo).contains("it is not executable"));

        // The checkout was renamed under the plist.
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let renamed = scratch.0.join("h2recomp");
        let text = diagnose(&program, &renamed);
        assert!(
            text.contains(&format!("the working directory {} is missing", renamed.display())),
            "{text}"
        );
        assert!(!text.contains("launchd cannot run"), "{text}");

        // Both exist: say so rather than guess.
        assert!(diagnose(&program, &repo).contains("exist now"));
    }

    #[test]
    fn a_host_that_exits_is_diagnosed_from_its_stderr_tail() {
        let scratch = Scratch::new();
        let stderr = scratch.0.join("host.stderr.log");
        let mut log: String = (0..30).map(|n| format!("lab: line {n}\n")).collect();
        log.push_str("lab: binding LAN address 0.0.0.0:29422: Address already in use (os error 48)\n");
        fs::write(&stderr, log).unwrap();
        let status = JobStatus::parse(
            "gui/501/x = {\n\tstate = spawn scheduled\n\tlast exit code = 1\n\
             \tproperties = keepalive | runatload\n}\n",
        );
        let text = diagnosis(Some(&status), "launchd has no process for it", &stderr);
        assert!(text.contains("`lsof -nP -iTCP:29422 -sTCP:LISTEN`"), "{text}");
        assert!(text.contains("ends:\n    lab: line 11\n"), "{text}");
        assert!(!text.contains("line 10\n"), "{text}");
        assert!(!text.contains("EX_CONFIG") && !text.contains("penalty box"), "{text}");

        fs::write(&stderr, "lab: disc missing\n").unwrap();
        let text = diagnosis(Some(&status), "launchd has no process for it", &stderr);
        assert!(text.contains("the host exited with 1; the stderr tail says why"), "{text}");

        let text = diagnosis(None, "the LaunchAgent is not loaded", &scratch.0.join("none"));
        assert!(text.contains("`h2-lab host install` loads it"), "{text}");
    }

    #[test]
    fn unusable_names_missing_and_unexecutable_files() {
        let scratch = Scratch::new();
        let file = scratch.0.join("h2");
        assert_eq!(unusable(&file), Some("missing"));
        assert_eq!(unusable(&scratch.0), Some("not a file"));
        fs::write(&file, "").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(unusable(&file), Some("not executable"));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(unusable(&file), None);
    }

    fn executable(path: &Path, body: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn install_paths_are_fixed_or_refused_by_name() {
        let scratch = Scratch::new();
        let repo = scratch.0.join("h2r");
        fs::create_dir_all(&repo).unwrap();
        let base = || HostConfig {
            root: scratch.0.join("lab"),
            repo: repo.clone(),
            h2: scratch.0.join("gone/h2"),
            ..fixture()
        };

        // A missing checkout is refused by name; the log dir is made.
        let mut cfg = HostConfig {
            repo: scratch.0.join("h2recomp"),
            ..base()
        };
        let error = settle_paths(&mut cfg).unwrap_err().to_string();
        assert!(error.contains(&*scratch.0.join("h2recomp").to_string_lossy()), "{error}");

        // --h2 is missing and nothing is built: refused naming both.
        let mut cfg = base();
        let error = settle_paths(&mut cfg).unwrap_err().to_string();
        assert!(error.starts_with("--h2 "), "{error}");
        assert!(error.contains("gone/h2 is missing"), "{error}");
        assert!(error.contains("target/release/h2 is missing"), "{error}");
        assert!(cfg.dir("logs").is_dir());

        // With the checkout's build, a missing --h2 falls back to it.
        let built = repo.join("target/release/h2");
        executable(&built, "#!/bin/sh\n");
        let mut cfg = base();
        let notes = settle_paths(&mut cfg).unwrap();
        assert_eq!(cfg.h2, built);
        assert!(notes[0].contains("is missing; using"), "{notes:?}");

        // --h2 naming the installed copy gets the build put there.
        let mut cfg = HostConfig {
            h2: stable_h2(&base()),
            ..base()
        };
        let notes = settle_paths(&mut cfg).unwrap();
        assert_eq!(cfg.h2, stable_h2(&cfg));
        assert_eq!(unusable(&cfg.h2), None);
        assert!(notes[0].contains("installed"), "{notes:?}");

        // A default h2 that is gone falls back to the installed copy.
        fs::remove_file(&built).unwrap();
        let mut cfg = HostConfig {
            explicit_h2: false,
            ..base()
        };
        settle_paths(&mut cfg).unwrap();
        assert_eq!(cfg.h2, stable_h2(&cfg));

        // A usable --h2 is left alone.
        let mut cfg = HostConfig {
            h2: stable_h2(&base()),
            ..base()
        };
        assert!(settle_paths(&mut cfg).unwrap().is_empty());
    }

    #[test]
    fn pair_code_takes_a_root_and_a_socket() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(pair_code_args(&[]).unwrap(), (None, None));
        assert_eq!(
            pair_code_args(&args(&["--socket", "/s", "--root", "/r"])).unwrap(),
            (Some("/r".into()), Some("/s".into()))
        );
        assert!(pair_code_args(&args(&["--root"])).is_err());
        assert!(pair_code_args(&args(&["--listen", "x"])).is_err());
    }

    #[test]
    fn a_code_pins_the_key_and_root_the_running_host_serves() {
        let scratch = Scratch::new();
        let root = scratch.0.join("lab");
        let pin = lan::pin(&root).unwrap();
        let live = |root: &Path, pin: Option<&str>| json!({ "root": root, "lan_pin": pin });

        assert_eq!(issue_code(&root, &live(&root, Some(pin.as_str()))).unwrap().len(), 64);
        // An older host reports no pin: the root alone must match.
        assert_eq!(issue_code(&root, &live(&root, None)).unwrap().len(), 64);
        let other = issue_code(&root, &live(&scratch.0.join("other"), Some(pin.as_str())));
        assert!(other.unwrap_err().to_string().contains("serves root"));
        let stale = issue_code(&root, &live(&root, Some("0".repeat(64).as_str())));
        assert!(stale.unwrap_err().to_string().contains("TLS key"));
    }
}
