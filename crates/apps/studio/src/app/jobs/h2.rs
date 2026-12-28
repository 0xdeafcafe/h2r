//! The `h2` a child job runs: which one, and whether it is new enough.
//! An `h2` older than this Studio lacks the subcommands the catalogue
//! names; running it prints its usage and exits 1, which hides the cause.
//! The job asks the binary's own `--help` first and refuses with one line.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, Mutex, mpsc},
    thread,
    time::{Duration, SystemTime},
};

/// How long `h2 <command> --help` may take before the check gives up and
/// lets the job run (the job then fails or works on its own terms).
const HELP_WAIT: Duration = Duration::from_secs(5);

/// The `h2` a job runs and the dangling links passed over to find it.
pub(super) struct Program {
    pub path: PathBuf,
    pub skipped: Vec<PathBuf>,
}

/// Help text per binary (path and modification time) and command words, so a
/// rebuilt `h2` is asked again and an unchanged one once.
type Cache = HashMap<(PathBuf, Option<SystemTime>, Vec<String>), Option<String>>;
static HELP: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

/// Whether `bin` has the subcommand `words` ends with. `Err` is the line the
/// job fails with. Only a command (`lighting lightmaps`) is checked, not a
/// flag (`--help`), and a help that cannot be read is no refusal.
pub(super) fn check_subcommand(bin: &Path, words: &[&str]) -> Result<(), String> {
    let Some((sub, parents)) = words.split_last() else {
        return Ok(());
    };
    if sub.starts_with('-') || parents.iter().any(|w| w.starts_with('-')) {
        return Ok(());
    }
    let Some(help) = help_text(bin, parents) else {
        return Ok(());
    };
    if lists(&help, sub) {
        return Ok(());
    }
    Err(format!(
        "the h2 at {} is older than this ick: it has no `h2 {}`",
        bin.display(),
        words.join(" ")
    ))
}

/// Whether `word` stands alone in `help` (not inside a longer name).
fn lists(help: &str, word: &str) -> bool {
    help.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
        .any(|t| t == word)
}

fn help_text(bin: &Path, parents: &[&str]) -> Option<String> {
    let stamp = std::fs::metadata(bin).and_then(|m| m.modified()).ok();
    let key = (
        bin.to_owned(),
        stamp,
        parents.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>(),
    );
    if let Some(hit) = HELP.lock().unwrap_or_else(|p| p.into_inner()).get(&key) {
        return hit.clone();
    }
    let text = run_help(bin, parents);
    HELP.lock().unwrap_or_else(|p| p.into_inner()).insert(key, text.clone());
    text
}

/// `bin <parents> --help`, stdout and stderr together (an old `h2` prints its
/// usage on stderr and exits 1). None when it cannot run or does not answer.
fn run_help(bin: &Path, parents: &[&str]) -> Option<String> {
    crate::perf::reads_files("what the h2 tool says it can do");
    let mut cmd = Command::new(bin);
    cmd.args(parents)
        .arg("--help")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("studio-h2-help".into())
        .spawn(move || {
            let _ = tx.send(cmd.output());
        })
        .ok()?;
    let out = rx.recv_timeout(HELP_WAIT).ok()?.ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Some(text)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn an_h2_without_the_subcommand_is_refused_in_one_line() {
        let dir = tempfile::tempdir().unwrap();
        let old = script(
            dir.path(),
            "old-h2",
            "echo 'usage: h2 lighting <map> [--bsp N] [--disc ISO]' >&2; exit 1",
        );
        let why = check_subcommand(&old, &["lighting", "lightmaps"]).unwrap_err();
        assert_eq!(
            why,
            format!(
                "the h2 at {} is older than this ick: it has no `h2 lighting lightmaps`",
                old.display()
            )
        );
    }

    #[test]
    fn an_h2_that_lists_the_subcommand_passes_and_flags_are_not_checked() {
        let dir = tempfile::tempdir().unwrap();
        let new = script(
            dir.path(),
            "new-h2",
            "echo 'COMMANDS'; echo '  lightmaps   bake the lightmaps'",
        );
        assert!(check_subcommand(&new, &["lighting", "lightmaps"]).is_ok());
        assert!(check_subcommand(&new, &["--help"]).is_ok());
        assert!(check_subcommand(&new, &[]).is_ok());
        // A longer name is not the command.
        let near = script(dir.path(), "near-h2", "echo 'lightmaps-old'");
        assert!(check_subcommand(&near, &["lighting", "lightmaps"]).is_err());
    }

    #[test]
    fn a_binary_that_cannot_run_is_left_to_the_job() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_subcommand(&dir.path().join("absent"), &["lighting", "lightmaps"]).is_ok());
    }
}
