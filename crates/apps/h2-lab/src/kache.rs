//! Explicit maintenance of the lab user's Kache. Never use
//! the job's checkout, tool paths, environment, registry or build target.
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::build_cache;

const REGISTRY: &str = " (registry+https://github.com/rust-lang/crates.io-index)";
const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin";
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const UPDATE_TIMEOUT: Duration = Duration::from_secs(20 * 60);

fn home() -> Result<PathBuf> {
    let dir = std::env::home_dir()
        .filter(|p| p.is_absolute())
        .context("no lab user home")?;
    dir.canonicalize().context("cannot open lab user home")
}

// Cargo v1 receipts bind the source and version to the installed binaries.
// Do not adopt a git/path install or replace an unrelated binary.
fn receipt(text: &str) -> Option<String> {
    let file = toml::from_str::<toml::Value>(text).ok()?;
    file.get("v1")?.as_table()?.iter().find_map(|(id, bins)| {
        let version = id.strip_prefix("kache ")?.strip_suffix(REGISTRY)?;
        let release = version.split(['-', '+']).next()?;
        if version.len() > 64
            || !version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
            || release.split('.').count() != 3
            || !release.split('.').all(|p| p.parse::<u64>().is_ok())
        {
            return None;
        }
        let bins = bins.as_array()?;
        ["kache", "kache-engine"]
            .iter()
            .all(|name| bins.iter().any(|b| b.as_str() == Some(*name)))
            .then(|| version.to_owned())
    })
}

fn plain_file(path: &Path) -> bool {
    path.is_file() && path.canonicalize().is_ok_and(|p| p == path)
}

// Kache follows symbolic links when editing an existing configuration.
// Refuse redirects, including a linked parent or a dangling leaf.
fn config_path(home: &Path) -> Result<PathBuf> {
    let mut path = home.to_owned();
    for part in [".config", "kache", "config.toml"] {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) => ensure!(
                if part == "config.toml" {
                    meta.is_file()
                } else {
                    meta.is_dir()
                },
                "unexpected Kache configuration path"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => bail!("cannot inspect Kache configuration path"),
        }
    }
    Ok(path)
}

fn installed_version(home: &Path) -> Option<String> {
    let cargo = home.join(".cargo");
    let file = cargo.join(".crates.toml");
    if !plain_file(&file)
        || !plain_file(&cargo.join("bin/kache"))
        || !plain_file(&cargo.join("bin/kache-engine"))
    {
        return None;
    }
    receipt(&fs::read_to_string(file).ok()?)
}

// A copied binary has no Cargo receipt. It can still report its daemon
// and edit its own budget. Never execute a path supplied by the checkout.
fn client_path(home: &Path) -> Option<PathBuf> {
    let executable = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    for name in [".cargo/bin/kache", ".local/bin/kache"] {
        let client = home.join(name);
        if plain_file(&client) && executable(&client) {
            return Some(client);
        }
    }
    for prefix in ["/opt/homebrew", "/usr/local"] {
        let root = Path::new(prefix);
        let client = root.join("bin/kache");
        if executable(&client)
            && client
                .canonicalize()
                .is_ok_and(|p| p == client || p.starts_with(root.join("Cellar/kache")))
        {
            return Some(client);
        }
    }
    None
}

fn cargo_path(home: &Path) -> Option<PathBuf> {
    // The install root and bin directory are checked by installed_version.
    // Cargo may also replace its v2 receipt and Kache's Windows helpers.
    for file in [
        ".cargo/.crates2.json",
        ".cargo/bin/kache-cl",
        ".cargo/bin/kache-clang-cl",
    ] {
        match fs::symlink_metadata(home.join(file)) {
            Ok(meta) if meta.is_file() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    // A rustup proxy may link to rustup. Homebrew links to a version in its
    // Cellar. Neither may point into a source checkout.
    let bin = home.join(".cargo/bin");
    let cargo = bin.join("cargo");
    if cargo.is_file()
        && cargo
            .canonicalize()
            .is_ok_and(|p| p == cargo || p == bin.join("rustup"))
    {
        return Some(cargo);
    }
    for prefix in ["/opt/homebrew", "/usr/local"] {
        let root = Path::new(prefix);
        let cargo = root.join("bin/cargo");
        if cargo.is_file()
            && cargo
                .canonicalize()
                .is_ok_and(|p| p == cargo || p.starts_with(root.join("Cellar/rust")))
        {
            return Some(cargo);
        }
    }
    let cargo = PathBuf::from("/usr/bin/cargo");
    plain_file(&cargo).then_some(cargo)
}

fn command(home: &Path, program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_clear()
        .env("HOME", home)
        .env("PATH", SYSTEM_PATH)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    cmd
}

// Only the small, schema-defined daemon status response is captured.
// In particular, never forward config, compiler diagnostics or host paths.
fn run(cmd: &mut Command, timeout: Duration) -> Result<Vec<u8>> {
    let mut child = cmd
        .spawn()
        .context("could not start the host maintenance tool")?;
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(exit) = child.try_wait()? {
            ensure!(exit.success(), "host maintenance tool failed ({exit})");
            return Ok(child.wait_with_output()?.stdout);
        }
        if Instant::now() >= deadline {
            // SAFETY: process_group(0) put only this unreaped child and its
            // descendants in this group, never the existing Kache daemon.
            unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
            let _ = child.wait();
            bail!("host maintenance tool timed out");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn local_limit(text: &str) -> Option<String> {
    let file = toml::from_str::<toml::Value>(text).ok()?;
    let value = file.get("cache")?.get("local_max_size")?;
    if let Some(n) = value.as_integer() {
        return (n >= 0).then(|| n.to_string());
    }
    let size = value.as_str()?.trim();
    if size.len() > 32 || size.chars().any(char::is_control) {
        return None;
    }
    let n = size
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(size.len());
    let (number, unit) = size.split_at(n);
    let valid = number.parse::<f64>().is_ok_and(f64::is_finite)
        && matches!(
            unit.trim().to_ascii_lowercase().as_str(),
            "" | "b"
                | "k"
                | "kb"
                | "kib"
                | "m"
                | "mb"
                | "mib"
                | "g"
                | "gb"
                | "gib"
                | "t"
                | "tb"
                | "tib"
        );
    valid.then(|| size.to_owned())
}

fn probe(home: &Path) -> Value {
    let client = client_path(home);
    let receipt_version = installed_version(home);
    let config = config_path(home).ok();
    let limit = config
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| local_limit(&s));
    let daemon = client
        .as_deref()
        .filter(|_| config.is_some())
        .and_then(|bin| {
            let mut cmd = command(home, bin);
            cmd.args(["--json", "daemon", "status"])
                .stdout(Stdio::piped());
            let body: Value = serde_json::from_slice(&run(&mut cmd, PROBE_TIMEOUT).ok()?).ok()?;
            (body["success"] == true && body["command"] == "daemon-status").then_some(body)
        });
    let version = receipt_version.as_deref().or_else(|| {
        let s = daemon.as_ref()?["version"].as_str()?;
        (s.len() <= 64
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)))
        .then_some(s)
    });
    json!({
        "installed": client.is_some(),
        "version": version,
        "daemon_running": daemon.as_ref().and_then(|v| v["daemon_running"].as_bool()),
        "local_max_size": limit,
        "update_supported": receipt_version.is_some()
            && client == Some(home.join(".cargo/bin/kache")) && cargo_path(home).is_some(),
    })
}

pub(super) fn status() -> Value {
    match home() {
        Ok(dir) => probe(&dir),
        Err(_) => json!({"installed": false, "version": null, "daemon_running": null,
            "local_max_size": null, "update_supported": false}),
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self> {
        let root = std::env::temp_dir();
        ensure!(root.is_absolute(), "no absolute host temporary directory");
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let dir = root.join(format!("h2-lab-kache-{}-{nonce}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn install_command(home: &Path, cargo: &Path, scratch: &Path) -> Command {
    let mut cmd = command(home, cargo);
    // The private Cargo home excludes registry overrides and the compiler
    // wrapper being updated. --root retains Cargo's installed-version check.
    cmd.current_dir(scratch)
        .env("TMPDIR", scratch)
        .env("CARGO_HOME", scratch.join("cargo"))
        .env("CARGO_TARGET_DIR", scratch.join("target"))
        .env(
            "PATH",
            format!("{}:{SYSTEM_PATH}", cargo.parent().unwrap().display()),
        )
        .args([
            "install",
            "kache",
            "--locked",
            "--registry",
            "crates-io",
            "--jobs",
            "2",
            "--root",
        ])
        .arg(home.join(".cargo"));
    cmd
}

fn outcome(before: Value, after: Value, field: &str) -> Value {
    json!({"changed": before[field] != after[field], "before": before, "after": after, "daemon_restarted": false})
}

/// The host admits maintenance only while idle. Cargo owns replacement
/// of the complete package. Never uninstall, force a rebuild or restart.
pub(super) fn update(disk_floor: u64) -> Result<Value> {
    let home = home()?;
    let before = probe(&home);
    ensure!(
        before["update_supported"] == true,
        "expected a crates.io Cargo installation of Kache and kache-engine"
    );
    let cargo = cargo_path(&home).context("no trusted host Cargo installation")?;
    let scratch = Scratch::new()?;
    let floor = disk_floor.max(build_cache::DEFAULT_DISK_FLOOR);
    for dir in [&scratch.0, &home] {
        let disk = build_cache::disk(dir).context("cannot measure free space for Kache")?;
        ensure!(
            disk.free_bytes >= floor,
            "{}",
            build_cache::floor_message(disk.free_bytes, floor)
        );
    }
    run(
        &mut install_command(&home, &cargo, &scratch.0),
        UPDATE_TIMEOUT,
    )?;
    let after = probe(&home);
    ensure!(
        after["update_supported"] == true,
        "could not verify Cargo's Kache installation after update"
    );
    Ok(outcome(before, after, "version"))
}

pub(super) fn set_limit(gib: u32) -> Result<Value> {
    ensure!((2..=128).contains(&gib), "Kache limit must be 2 to 128 GiB");
    let home = home()?;
    config_path(&home)?;
    let client = client_path(&home).context("no Kache client in a supported install location")?;
    let before = probe(&home);
    let limit = format!("{gib}GiB");
    if before["local_max_size"] != limit {
        let mut cmd = command(&home, &client);
        cmd.args(["config", "set", "--global", "cache.local_max_size", &limit]);
        run(&mut cmd, PROBE_TIMEOUT)?;
    }
    let after = probe(&home);
    ensure!(
        after["local_max_size"] == limit,
        "Kache did not record the requested cache limit"
    );
    Ok(outcome(before, after, "local_max_size"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn only_the_paired_crates_io_install_is_eligible() {
        let record = format!(
            r#"[v1]
"kache 2.1.1{REGISTRY}" = ["kache", "kache-engine", "kache-cl"]
"#
        );
        assert_eq!(receipt(&record).as_deref(), Some("2.1.1"));
        assert_eq!(
            receipt(&record.replace(REGISTRY, " (path+file:///repo)")),
            None
        );
        assert_eq!(receipt(&record.replace("kache-engine", "other")), None);
        assert_eq!(receipt(&record.replace("2.1.1", "/private/path")), None);
    }

    #[test]
    fn standalone_client_can_report_status_but_cannot_upgrade() {
        let dir = Scratch::new().unwrap();
        let home = dir.0.canonicalize().unwrap();
        fs::create_dir_all(home.join(".cargo/bin")).unwrap();
        let bin = home.join(".cargo/bin/kache");
        fs::write(
            &bin,
            r#"#!/bin/sh
[ "$*" = "--json daemon status" ] || exit 1
echo '{"success":true,"command":"daemon-status","daemon_running":true,"version":"2.1.1"}'
"#,
        )
        .unwrap();
        assert_ne!(client_path(&home).as_ref(), Some(&bin));
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(client_path(&home).as_ref(), Some(&bin));
        let status = probe(&home);
        assert_eq!(status["installed"], true);
        assert_eq!(status["update_supported"], false);
        assert_eq!(status["daemon_running"], true);
        assert_eq!(status["version"], "2.1.1");
        fs::rename(&bin, home.join("other")).unwrap();
        std::os::unix::fs::symlink(home.join("other"), &bin).unwrap();
        assert_ne!(client_path(&home).as_ref(), Some(&bin));
    }

    #[test]
    fn cache_budget_is_the_only_config_value_reported() {
        let config = "[cache]\nlocal_max_size = '40GiB'\n[remote]\ntoken = 'secret'\n";
        assert_eq!(local_limit(config).as_deref(), Some("40GiB"));
        assert_eq!(
            local_limit("cache.local_max_size = 123").as_deref(),
            Some("123")
        );
        assert_eq!(local_limit("cache.local_max_size = 'not a size'"), None);
        assert_eq!(local_limit("[remote]\ntoken = 'secret'"), None);
        assert!(set_limit(1).is_err());
        assert!(set_limit(129).is_err());
    }

    #[test]
    fn config_edits_cannot_follow_a_checkout_link() {
        let dir = Scratch::new().unwrap();
        std::os::unix::fs::symlink("checkout", dir.0.join(".config")).unwrap();
        assert!(config_path(&dir.0).is_err());
        fs::create_dir(dir.0.join(".cargo")).unwrap();
        std::os::unix::fs::symlink("checkout", dir.0.join(".cargo/.crates2.json")).unwrap();
        assert!(cargo_path(&dir.0).is_none());
    }

    #[test]
    fn upgrade_is_one_locked_install_in_an_isolated_directory() {
        let scratch = Path::new("/scratch");
        let cmd = install_command(Path::new("/user"), Path::new("/usr/bin/cargo"), scratch);
        assert_eq!(cmd.get_current_dir(), Some(scratch));
        assert_eq!(cmd.get_program(), "/usr/bin/cargo");
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(
            args,
            [
                "install",
                "kache",
                "--locked",
                "--registry",
                "crates-io",
                "--jobs",
                "2",
                "--root",
                "/user/.cargo"
            ]
        );
        let vars: std::collections::BTreeMap<_, _> = cmd.get_envs().collect();
        assert_eq!(
            vars[OsStr::new("CARGO_HOME")],
            Some(OsStr::new("/scratch/cargo"))
        );
        assert_eq!(
            vars[OsStr::new("CARGO_TARGET_DIR")],
            Some(OsStr::new("/scratch/target"))
        );
    }
}
