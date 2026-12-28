//! What a program of a cargo build is started from, so that it can be built
//! again while it runs.
//!
//! Windows does not let a running program's file be written, and cargo's
//! `target/<profile>/h2.exe` is a hard link to the linker's own output under
//! `deps`: the same file, so moving the link aside would free nothing. The
//! game and the level's renderer therefore start from a copy beside the
//! build (`h2.running-<its stamp>.exe`), where they find what they look for
//! next to themselves (`level-view.exe`, `lld-link.exe`). Everything else in
//! Studio goes on naming the build itself ([`crate::app::rebuild`]).
//!
//! A Unix system keeps a running program's file for as long as it runs, so
//! there the build itself is started. See docs/apps/studio/engine-loop.md.
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MARK: &str = ".running-";

/// The file to start for `program`: itself, or on Windows a copy when cargo
/// would write over it.
pub fn of(program: &Path) -> io::Result<PathBuf> {
    if cfg!(windows) && crate::app::rebuild::profile_dir(program).is_some() {
        beside(program)
    } else {
        Ok(program.to_path_buf())
    }
}

/// `program`'s copy: the one of this very build when there is one, and those
/// of earlier builds that no longer run go.
fn beside(program: &Path) -> io::Result<PathBuf> {
    let said = |e: io::Error| io::Error::new(e.kind(), format!("a copy of {} to run while it is rebuilt: {e}", program.display()));
    let meta = program.metadata().map_err(said)?;
    let changed = meta.modified().map_err(said)?.duration_since(UNIX_EPOCH).unwrap_or_default();
    let stem = program.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let prefix = format!("{stem}{MARK}");
    let name = format!("{prefix}{:x}-{:x}{}", changed.as_nanos(), meta.len(), std::env::consts::EXE_SUFFIX);
    let copy = program.with_file_name(&name);
    // One that runs cannot be removed, and stays until a later start.
    for old in program.parent().and_then(|dir| dir.read_dir().ok()).into_iter().flatten().flatten() {
        let file = old.file_name();
        if file.to_string_lossy().starts_with(&prefix) && file != name.as_str() {
            let _ = std::fs::remove_file(old.path());
        }
    }
    if copy.metadata().is_ok_and(|m| m.len() == meta.len()) {
        return Ok(copy);
    }
    // Whole or not there: another Studio may want the same one.
    let part = program.with_file_name(format!("{name}.{}", std::process::id()));
    let made = std::fs::copy(program, &part).and_then(|_| std::fs::rename(&part, &copy));
    if let Err(e) = made {
        let _ = std::fs::remove_file(&part);
        // The other one's came first, and runs already.
        if !copy.is_file() {
            return Err(said(e));
        }
    }
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copies(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = dir
            .read_dir()
            .unwrap()
            .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(MARK))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_build_has_one_copy_and_the_next_build_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join(format!("h2{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&program, "one").unwrap();
        let first = beside(&program).unwrap();
        assert_eq!(first.parent(), program.parent(), "it finds its neighbours");
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(beside(&program).unwrap(), first, "a second start takes the same one");

        std::fs::write(&program, "another").unwrap();
        let second = beside(&program).unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&second).unwrap(), b"another");
        assert_eq!(copies(dir.path()).len(), 1, "the first one went: {:?}", copies(dir.path()));
    }

    #[test]
    fn one_programs_copies_are_not_anothers() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["h2", "level-view"] {
            std::fs::write(dir.path().join(name), name).unwrap();
        }
        let game = beside(&dir.path().join("h2")).unwrap();
        beside(&dir.path().join("level-view")).unwrap();
        assert!(game.is_file());
    }

    #[test]
    fn a_program_that_is_not_there_is_said_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let why = beside(&dir.path().join("h2")).unwrap_err().to_string();
        assert!(why.contains("h2 to run while it is rebuilt"), "{why}");
    }

    #[test]
    fn an_installed_program_is_started_itself() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("h2");
        std::fs::write(&program, "one").unwrap();
        assert_eq!(of(&program).unwrap(), program);
        std::fs::write(dir.path().join(".cargo-lock"), "").unwrap();
        assert_eq!(of(&program).unwrap() == program, !cfg!(windows), "only Windows copies cargo's");
    }

    /// The reason for all this: the build's file can be written while its
    /// copy runs. The test's own program stands in for `h2`.
    #[cfg(windows)]
    #[test]
    fn a_build_is_written_over_while_its_copy_runs() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("h2.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let mut running = std::process::Command::new(beside(&program).unwrap())
            .args(["--exact", "play::running_copy::tests::a_child_that_stays", "--nocapture"])
            .env(STAYS, "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let written = std::fs::write(&program, "the next build");
        let copied = beside(&program);
        drop(running.stdin.take());
        running.wait().unwrap();
        written.unwrap();
        assert_eq!(std::fs::read(copied.unwrap()).unwrap(), b"the next build");
    }

    #[cfg(windows)]
    const STAYS: &str = "H2_TEST_RUNNING_COPY";

    /// The child half of the test above: it stays until its input closes.
    #[cfg(windows)]
    #[test]
    fn a_child_that_stays() {
        if std::env::var_os(STAYS).is_some() {
            let _ = std::io::Read::read(&mut std::io::stdin(), &mut [0u8; 1]);
        }
    }
}
