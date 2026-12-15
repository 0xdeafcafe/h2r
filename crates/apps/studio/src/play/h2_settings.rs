//! An `h2` older than Studio (docs/apps/studio/game-view.md, "An h2 older
//! than Studio"): which of the settings Studio passes with `--set` the
//! found `h2` knows, and its refusal read back as one sentence.
//!
//! ```text
//! spawn ─> known(h2)  `h2 settings list --all`, once per binary, cached
//!        ─> fit(args)  a --set it doesn't know: dropped when optional,
//!                      else the start is refused with older(key)
//! exit  ─> older_reason(last log line)  `Error: no setting "KEY"; there are …`
//!                      ─> "This h2 is older than Studio: …" and Locate h2…
//! ```
//!
//! The probe runs on a thread of its own; a start waits for it at most
//! [`PROBE_WAIT`]. A probe that has not answered by then, or an `h2` with no
//! `settings` command, leaves the arguments as they are: its refusal is
//! then read from the log, and the restart that follows has the answer.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// How an older-`h2` reason begins: the World's screen reads it to offer
/// **Locate h2…** (`ui/play/recovery.rs`).
pub const OLDER_MARK: &str = "This h2 is older than Studio";

/// The fix for an `h2` older than Studio, under the reason.
pub const REBUILD: &str = "Rebuild it beside Studio (cargo build --release -p cli --bin h2) or reinstall it \
(cargo install --path crates/apps/cli), or pick a newer one with Locate h2\u{2026}";

/// How long a start waits for the first probe of a binary.
pub const PROBE_WAIT: Duration = Duration::from_millis(1500);

/// The keys an `h2` lists.
pub type Keys = Arc<BTreeSet<String>>;

/// The one sentence for an `h2` that doesn't know `key`.
pub fn older(key: &str) -> String {
    format!("{OLDER_MARK}: it doesn't know the setting {key}.")
}

/// The setting an `h2` refused as not one of its own, from its error
/// (`h2 play --set`: `no setting "KEY"; there are …`).
pub fn unknown_setting(text: &str) -> Option<&str> {
    const HEAD: &str = "no setting \"";
    let rest = &text[text.find(HEAD)? + HEAD.len()..];
    let key = &rest[..rest.find('"')?];
    let plain = key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    (!key.is_empty() && plain).then_some(key)
}

/// An exit's reason when the log's `line` is that refusal.
pub fn older_reason(line: &str) -> Option<String> {
    unknown_setting(line).map(older)
}

/// Whether Studio can start without `--set key=value`: the frame rate is a
/// nicety, and the native sandbox is the game's own default.
fn optional(key: &str, value: &str) -> bool {
    match key {
        "graphics.fps" => true,
        "game.sandbox" => value == "native",
        _ => false,
    }
}

/// `args` for an `h2` that knows `keys` (`None`: not known, kept as they
/// are), and the `--set`s dropped from them. A `--set` it doesn't know is
/// dropped when Studio can start without it, else the start is refused
/// with [`older`].
pub fn fit(args: Vec<String>, keys: Option<&BTreeSet<String>>) -> Result<(Vec<String>, Vec<String>), String> {
    let Some(keys) = keys else {
        return Ok((args, Vec::new()));
    };
    let mut out = Vec::with_capacity(args.len());
    let mut dropped = Vec::new();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        if arg != "--set" {
            out.push(arg);
            continue;
        }
        let Some(pair) = it.next() else {
            out.push(arg);
            break;
        };
        let (key, value) = pair.split_once('=').unwrap_or((pair.as_str(), ""));
        if keys.contains(key) {
            out.extend([arg, pair]);
        } else if optional(key, value) {
            dropped.push(pair);
        } else {
            return Err(older(key));
        }
    }
    Ok((out, dropped))
}

/// The keys of `h2 settings list --all`'s lines (`graphics.fps  60  …`).
pub fn parse_keys(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|l| !l.starts_with(char::is_whitespace))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|k| k.contains('.') && k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
        .map(str::to_owned)
        .collect()
}

/// What a binary on disk is: a rebuilt `h2` is probed again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn read(path: &Path) -> Option<Self> {
        let m = std::fs::metadata(path).ok()?;
        Some(Self { len: m.len(), modified: m.modified().ok() })
    }
}

enum State {
    Pending(Receiver<Option<Keys>>),
    Done(Option<Keys>),
}

struct Probe {
    path: PathBuf,
    stamp: Stamp,
    state: State,
}

static PROBES: Mutex<Vec<Probe>> = Mutex::new(Vec::new());

/// The settings `h2` knows, waiting at most `wait` for a probe under way
/// (started here the first time this binary is asked about). `None` while
/// it is not known: the probe has not answered, or the `h2` lists none.
pub fn known(h2: &Path, wait: Duration) -> Option<Keys> {
    let stamp = Stamp::read(h2)?;
    let mut probes = PROBES.lock().unwrap_or_else(|p| p.into_inner());
    probes.retain(|p| p.path != h2 || p.stamp == stamp);
    if !probes.iter().any(|p| p.path == h2) {
        let (tx, rx) = mpsc::channel();
        let path = h2.to_owned();
        let spawned = std::thread::Builder::new().name("h2-settings".into()).spawn(move || {
            let _ = tx.send(probe(&path));
        });
        let state = if spawned.is_ok() { State::Pending(rx) } else { State::Done(None) };
        probes.push(Probe { path: h2.to_owned(), stamp, state });
    }
    let p = probes.iter_mut().find(|p| p.path == h2)?;
    if let State::Pending(rx) = &p.state {
        match rx.recv_timeout(wait) {
            Ok(keys) => p.state = State::Done(keys),
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => p.state = State::Done(None),
        }
    }
    match &p.state {
        State::Done(keys) => keys.clone(),
        State::Pending(_) => None,
    }
}

/// `h2 settings list --all`'s keys, or `None` when it fails or lists none.
fn probe(h2: &Path) -> Option<Keys> {
    let out = std::process::Command::new(h2)
        .args(["settings", "list", "--all"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let keys = parse_keys(&String::from_utf8_lossy(&out.stdout));
    (out.status.success() && !keys.is_empty()).then(|| Arc::new(keys))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's own words when `--set` names a key it doesn't have.
    const REFUSAL: &str = "Error: no setting \"game.sandbox\"; there are graphics.fov, graphics.fps, \
        graphics.resolution, skulls.iron, firefight.pods";

    #[test]
    fn an_old_h2s_refusal_reads_as_one_sentence_naming_the_setting() {
        assert_eq!(unknown_setting(REFUSAL), Some("game.sandbox"));
        let why = older_reason(REFUSAL).unwrap();
        assert_eq!(why, "This h2 is older than Studio: it doesn't know the setting game.sandbox.");
        assert!(why.starts_with(OLDER_MARK));
        assert!(!why.contains("there are"), "never the list of settings");
        // Anything else is not this refusal.
        assert_eq!(unknown_setting("Error: no setting"), None);
        assert_eq!(unknown_setting("no setting \"\"; there are"), None);
        assert_eq!(unknown_setting("thread 'main' panicked at x.rs:1"), None);
        assert_eq!(unknown_setting("no setting \"a b\"; there are"), None);
    }

    #[test]
    fn the_exit_of_an_old_h2_says_the_sentence_and_keeps_the_raw_line_in_the_tail() {
        let log = format!("boot\n{REFUSAL}\n");
        let e = super::super::exit::Exited::new(Some(1), None, &log, None);
        assert_eq!(e.why, older("game.sandbox"));
        assert_eq!(e.tail.last().map(String::as_str), Some(REFUSAL), "the raw line stays for Technical details");
    }

    fn keys(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|k| (*k).to_owned()).collect()
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn a_set_the_h2_doesnt_know_is_dropped_when_optional_and_refused_when_not() {
        let launch = args(&["play", "disc", "--set", "game.sandbox=native", "--set", "graphics.fps=120", "--editor"]);
        // Not known: kept as they are.
        assert_eq!(fit(launch.clone(), None), Ok((launch.clone(), Vec::new())));
        // Known: kept.
        let new = keys(&["game.sandbox", "graphics.fps"]);
        assert_eq!(fit(launch.clone(), Some(&new)), Ok((launch.clone(), Vec::new())));
        // An old h2: the native sandbox is its default, so the start goes
        // on without it.
        let old = keys(&["graphics.fps"]);
        assert_eq!(
            fit(launch, Some(&old)),
            Ok((args(&["play", "disc", "--set", "graphics.fps=120", "--editor"]), vec!["game.sandbox=native".to_owned()]))
        );
        // Another game's sandbox cannot be had without the setting.
        let halo3 = args(&["play", "--set", "game.sandbox=halo3"]);
        assert_eq!(fit(halo3, Some(&old)), Err(older("game.sandbox")));
    }

    #[test]
    fn the_listing_gives_its_keys() {
        let text = "graphics.fps             60         Frame Rate (settings file; applies at launch)\n\
                    game.sandbox             native     All (default)\n  help line\n\nsettings: a problem\n";
        assert_eq!(parse_keys(text), keys(&["game.sandbox", "graphics.fps"]));
    }

    /// The probe runs the binary's `settings list --all` once and keeps the
    /// answer until the binary changes; one that fails is not known.
    #[cfg(unix)]
    #[test]
    fn the_probe_reads_what_the_found_h2_lists() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, body: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let listing = write(
            "h2",
            "[ \"$1 $2 $3\" = \"settings list --all\" ] || exit 2\necho 'graphics.fps  60  Frame Rate (default)'",
        );
        let got = known(&listing, Duration::from_secs(10)).expect("the listing answers");
        assert_eq!(*got, keys(&["graphics.fps"]));
        let failing = write("h2-old", "echo 'error: unknown command' >&2; exit 1");
        assert_eq!(known(&failing, Duration::from_secs(10)), None);
        assert_eq!(known(&dir.path().join("gone"), Duration::from_secs(10)), None);
    }
}
