//! Dispatch one agent command. The installed jobserver controls concurrency
//! during the build. Keep the local estimate for hosts without that service.
use std::env;
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Output};
use std::sync::mpsc;
use std::time::Duration;

#[derive(Default, Debug, PartialEq)]
struct Load {
    builds: usize,
    compilers: usize,
}

impl Load {
    fn parse(list: &str) -> Self {
        let mut load = Self::default();
        for line in list.lines() {
            match line.trim().rsplit('/').next().unwrap_or_default() {
                "cargo" | "cargo-nextest" => load.builds += 1,
                "rustc" | "clang" | "clang++" | "ld" | "ld64.lld" | "rust-lld" => {
                    load.compilers += 1
                }
                _ => {}
            }
        }
        load
    }

    fn jobs(&self, cpus: usize) -> usize {
        // Leave a little room for the desktop. Cache clients waiting on a
        // compiler are not additional compilers. Never wait for a permit.
        let budget = cpus.saturating_sub(2).clamp(1, 8);
        (budget / (self.builds + 1))
            .min(budget.saturating_sub(self.compilers))
            .max(1)
    }
}

/// macOS can leave `ps -A` in an uninterruptible wait for minutes. The
/// thread that asked stays behind and ends when this process becomes the
/// command.
fn process_list() -> Option<Output> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(Command::new("ps").args(["-A", "-o", "comm="]).output()));
    rx.recv_timeout(Duration::from_secs(2))
        .ok()?
        .ok()
        .filter(|o| o.status.success())
}

fn budget() -> usize {
    let cpus = std::thread::available_parallelism().map_or(2, usize::from);
    let Some(output) = process_list() else {
        eprintln!("agent-build: process list unavailable, using one job");
        return 1;
    };
    let load = Load::parse(&String::from_utf8_lossy(&output.stdout));
    let jobs = load.jobs(cpus);
    eprintln!(
        "agent-build: {} Cargo/nextest processes, {} compilers/linkers, {cpus} CPUs, budget {jobs}",
        load.builds, load.compilers
    );
    jobs
}

fn capped(value: Option<OsString>, jobs: usize) -> usize {
    value
        .and_then(|s| s.to_str()?.parse::<usize>().ok())
        .unwrap_or(jobs)
        .clamp(1, jobs)
}

// Cargo's command-line flags override CARGO_BUILD_JOBS. Keep explicit
// smaller limits and leave invalid values for the command to diagnose.
fn limit_jobs(args: &mut Vec<OsString>, jobs: usize, image: bool) {
    let xtask = args.first().is_some_and(|arg| arg == "xtask");
    let mut explicit = false;
    let mut i = 0;
    while i < args.len() && args[i] != "--" {
        let arg = args[i].to_str().unwrap_or_default();
        if xtask && matches!(arg, "-E" | "--filterset") {
            // A nextest expression is one opaque argument, even if it
            // happens to look exactly like a jobs flag.
            i += 2;
            continue;
        }
        let (prefix, value) = if matches!(arg, "-j" | "--jobs") {
            explicit = true;
            i += 1;
            let Some(value) = args.get(i).and_then(|arg| arg.to_str()) else {
                break;
            };
            if value == "--" {
                break;
            }
            ("", value)
        } else if let Some(value) = arg.strip_prefix("--jobs=") {
            ("--jobs=", value)
        } else if let Some(value) = arg.strip_prefix("-j=") {
            ("-j=", value)
        } else if let Some(value) = arg.strip_prefix("-j") {
            ("-j", value)
        } else {
            i += 1;
            continue;
        };
        explicit = true;
        // Cargo accepts "default" and CPU-relative negative counts too.
        if value == "default"
            || value
                .parse::<isize>()
                .is_ok_and(|n| n <= 0 || n as usize > jobs)
        {
            args[i] = format!("{prefix}{jobs}").into();
        }
        i += 1;
    }
    if image && !explicit {
        args.splice(i..i, ["--jobs".into(), jobs.to_string().into()]);
    }
}

// Only builds of the checkout's default target schedule a sweep. Let Cargo
// resolve arbitrary manifests and config overrides without guessing where
// their outputs went. A --target triple still lives under the same target.
fn sweep_after(args: &[OsString]) -> bool {
    let mut args = args.iter().map(|s| s.to_str().unwrap_or_default());
    let xtask = match args.next() {
        Some("build" | "check" | "clippy") => false,
        Some("xtask") if matches!(args.next(), Some("test" | "check")) => true,
        _ => return false,
    };
    while let Some(arg) = args.next() {
        match arg.split('=').next().unwrap() {
            "--" => break,
            "--target-dir" | "--manifest-path" | "--config" | "--build-plan" | "--unit-graph"
            | "--dry-run" | "-h" | "--help" | "-V" | "--version" => return false,
            "-n" | "help" if xtask => return false,
            "-E" | "--filter" | "--filterset" if xtask && !arg.contains('=') => {
                args.next();
            }
            _ => {}
        }
    }
    true
}

/// Studio's rebuild profile lives on incremental state. Cargo lets
/// CARGO_INCREMENTAL override a profile, and kache drops the state of a
/// first build unless it is told to keep it.
const INCREMENTAL_PROFILE: &str = "engine-loop";

fn keeps_incremental(args: &[OsString]) -> bool {
    let args: Vec<_> = args
        .iter()
        .map(|arg| arg.to_str().unwrap_or_default())
        .take_while(|arg| *arg != "--")
        .collect();
    args.iter()
        .any(|arg| arg.strip_prefix("--profile=") == Some(INCREMENTAL_PROFILE))
        || args
            .windows(2)
            .any(|pair| pair == ["--profile", INCREMENTAL_PROFILE])
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let scripts = args.next().unwrap_or_default();
    let program = args.next().unwrap_or_default();
    let mut args: Vec<_> = args.collect();
    if program == "--status" {
        budget();
        return ExitCode::SUCCESS;
    }
    let action = args
        .first()
        .and_then(|arg| arg.to_str())
        .unwrap_or_default();
    let image = program == "h2" && matches!(action, "build" | "emit");
    let cargo = program == "cargo" && matches!(action, "build" | "check" | "clippy" | "xtask");
    // The browser build invokes cargo rustc twice. Both inherit the same budget.
    let browser = program == "scripts/game-web.sh" && args.is_empty();
    if !(image || cargo || browser) {
        eprintln!(
            "usage: scripts/agent-build --status | cargo check|build|clippy|xtask ... | h2 build|emit ... | scripts/game-web.sh"
        );
        return ExitCode::from(2);
    }
    // A one-time process count would prevent an admitted build from growing
    // again when the game closes. The service caps jobs through its FIFO.
    let mut jobs = if env::var("CARGO_MAKEFLAGS")
        .is_ok_and(|flags| flags.split_whitespace().any(|arg| arg.starts_with("--jobserver-auth=fifo:")))
    {
        capped(env::var_os("CARGO_BUILD_JOBS"), 8)
    } else {
        budget()
    };
    let mut cmd = if cargo
        && env::var_os("CARGO_TARGET_DIR").is_none()
        && env::var_os("CARGO_BUILD_TARGET_DIR").is_none()
        && sweep_after(&args)
    {
        // cargo-after propagates Cargo's status and only schedules the
        // background sweep. Never compile xtask as a side effect.
        let mut cmd = Command::new(Path::new(&scripts).join("cargo-after"));
        cmd.arg("--prebuilt-only");
        cmd
    } else {
        Command::new(program)
    };
    if !image {
        jobs = capped(env::var_os("CARGO_BUILD_JOBS"), jobs);
        cmd.env("CARGO_BUILD_JOBS", jobs.to_string());
        if cargo && keeps_incremental(&args) {
            cmd.env("CARGO_INCREMENTAL", "1")
                .env("KACHE_PRESERVE_INCREMENTAL", "1");
        } else {
            cmd.env("CARGO_INCREMENTAL", "0");
        }
        for var in ["NEXTEST_TEST_THREADS", "RUST_TEST_THREADS"] {
            cmd.env(var, capped(env::var_os(var), jobs).to_string());
        }
    }
    limit_jobs(&mut args, jobs, image);
    let error = cmd.args(args).exec();
    eprintln!("agent-build: {error}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_snapshot_counts_builds_and_workers_separately() {
        let load = Load::parse(
            " cargo\n/usr/bin/cargo\n/home/A B/bin/rustc\nkache\nclang\ncargo-nextest\ncargo-fmt\n",
        );
        assert_eq!(
            load,
            Load {
                builds: 3,
                compilers: 2
            }
        );
        assert_eq!(load.jobs(10), 2);
    }

    #[test]
    fn leaves_headroom_and_starts_even_under_saturation() {
        assert_eq!(Load::default().jobs(10), 8);
        assert_eq!(Load::default().jobs(1), 1);
        assert_eq!(
            Load {
                builds: 0,
                compilers: 7
            }
            .jobs(10),
            1
        );
        assert_eq!(
            Load {
                builds: 13,
                compilers: 10
            }
            .jobs(10),
            1
        );
    }

    #[test]
    fn smaller_inherited_limits_win() {
        assert_eq!(capped(None, 4), 4);
        assert_eq!(capped(Some("2".into()), 4), 2);
        assert_eq!(capped(Some("6".into()), 1), 1);
    }

    #[test]
    fn only_the_rebuild_profile_keeps_incremental_state() {
        let keeps = |line: &str| {
            keeps_incremental(
                &line
                    .split_whitespace()
                    .map(OsString::from)
                    .collect::<Vec<_>>(),
            )
        };
        assert!(keeps("build -p cli --bin h2 --profile engine-loop"));
        assert!(keeps("check --profile=engine-loop -p cli"));
        for line in [
            "build -p cli",
            "build --profile play",
            "build --release -p engine-loop",
            "xtask test -- --profile engine-loop",
        ] {
            assert!(!keeps(line), "{line}");
        }
    }

    fn limited(args: &[&str], image: bool) -> Vec<OsString> {
        let mut args = args.iter().map(OsString::from).collect();
        limit_jobs(&mut args, 3, image);
        args
    }

    #[test]
    fn sweep_only_local_builds_and_tests() {
        let sweep = |line: &str| {
            sweep_after(
                &line
                    .split_whitespace()
                    .map(OsString::from)
                    .collect::<Vec<_>>(),
            )
        };
        for line in [
            "build --release",
            "check --tests --target wasm32-unknown-unknown",
            "clippy -- -D warnings",
            "xtask test -E --help",
            "xtask check",
        ] {
            assert!(sweep(line), "{line}");
        }
        for line in [
            "build --help",
            "check -h",
            "clippy --version",
            "build --unit-graph",
            "check --target-dir /another/target",
            "build --target-dir=elsewhere",
            "clippy --config=custom.toml",
            "build --manifest-path ../other/Cargo.toml",
            "xtask",
            "xtask test --dry-run",
            "xtask check -n",
            "xtask affected",
            "xtask prune --builds",
            "xtask docs-check",
        ] {
            assert!(!sweep(line), "{line}");
        }
    }

    #[test]
    fn cargo_flags_cannot_override_the_budget() {
        for flag in ["-j", "--jobs"] {
            assert_eq!(limited(&["check", flag, "12"], false), ["check", flag, "3"]);
            assert_eq!(limited(&["build", flag, "2"], false), ["build", flag, "2"]);
        }
        for (given, expected) in [
            ("-j12", "-j3"),
            ("-j=8", "-j=3"),
            ("--jobs=12", "--jobs=3"),
            ("--jobs=default", "--jobs=3"),
            ("-j-1", "-j3"),
            ("-j2", "-j2"),
            ("--jobs=bad", "--jobs=bad"),
        ] {
            assert_eq!(limited(&["build", given], false), ["build", expected]);
        }
    }

    #[test]
    fn forwards_filters_and_arguments_after_the_separator() {
        let args = ["xtask", "test", "-E", "-j42", "-E", "--jobs", "-p", "game"];
        assert_eq!(limited(&args, false), args);
        let args = ["clippy", "-j9", "--", "-j8", "--jobs", "9"];
        assert_eq!(
            limited(&args, false),
            ["clippy", "-j3", "--", "-j8", "--jobs", "9"]
        );
    }

    #[test]
    fn image_limit_goes_before_the_separator_and_only_appears_once() {
        assert_eq!(
            limited(&["emit", "--", "--jobs"], true),
            ["emit", "--jobs", "3", "--", "--jobs"]
        );
        assert_eq!(
            limited(&["build", "--jobs", "2"], true),
            ["build", "--jobs", "2"]
        );
        assert_eq!(
            limited(&["build", "--jobs=30"], true),
            ["build", "--jobs=3"]
        );
    }
}
