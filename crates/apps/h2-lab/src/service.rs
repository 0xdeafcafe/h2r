//! The per-user macOS LaunchAgent for the lab host (docs/apps/cli/lab.md).

mod log;

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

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

struct JobStatus {
    pid: Option<u32>,
}

impl JobStatus {
    fn parse(output: &str) -> Self {
        let pid = output.lines().find_map(|line| {
            line.trim()
                .strip_prefix("pid = ")
                .and_then(|pid| pid.parse::<u32>().ok())
                .filter(|pid| *pid > 0)
        });
        Self { pid }
    }
}

pub(super) fn command(op: &str, args: &[String]) -> Result<()> {
    match op {
        "pair-code" => {
            println!("{}", lan::new_pairing(&pairing_root(args)?)?);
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

fn install(job: &Job, ctl: &impl Launchctl, path: &Path, mut cfg: HostConfig) -> Result<()> {
    ensure!(cfg.lan.is_some(), "host install requires a LAN listener");
    if cfg.cargo.is_relative() && cfg.cargo.components().count() > 1 {
        cfg.cargo = std::env::current_dir()?.join(cfg.cargo);
    }
    let args = launch_args(&cfg)?;
    let installed = path.try_exists()?;
    if installed {
        ensure!(
            args == installed_args(path)?,
            "the lab LaunchAgent has different settings; uninstall it before reinstalling"
        );
    }
    let loaded = job.status(ctl)?.is_some();
    ensure!(!loaded || installed, "{LABEL} is loaded without its plist");
    if !loaded {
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
        fs::create_dir_all(cfg.dir("logs"))?;
        if !installed || !stable_binary(&cfg).is_file() {
            install_binary(&std::env::current_exe()?, &stable_binary(&cfg), &cfg, None, true)?;
            if !cfg.explicit_h2 {
                install_binary(&cfg.h2, &stable_h2(&cfg), &cfg, None, false)?;
            }
        }
        let code = lan::new_pairing(&cfg.root)?;
        if !installed {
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
        println!("{code}");
        return Ok(());
    }
    println!("{}", lan::new_pairing(&cfg.root)?);
    Ok(())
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
    let live = if let Some(pid) = pid.filter(|_| installed) {
        host::local_status(&installed_path(plist, "--socket")?)
            .ok()
            .filter(|reply| reply["pid"].as_u64() == Some(u64::from(pid)))
    } else {
        None
    };
    let status = json!({
        "installed": installed,
        "loaded": state.is_some(),
        "running": pid.is_some(),
        "pid": pid,
        "version": live.as_ref().and_then(|reply| reply.get("build_version")),
        "build_commit": live.as_ref().and_then(|reply| reply.get("build_commit")),
    });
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
    for (key, path) in [
        ("WorkingDirectory", cfg.repo.clone()),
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
}
