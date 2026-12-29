//! The stale Halo 3 campaign levels the start of `h2 play`, `run` and
//! `serve` leaves for after boot ([`crate::import_cmd::at_start`];
//! docs/games/h3/import.md, "After boot"). They go into the game's queue
//! (`boot::level_imports`), and a worker thread converts them one at a
//! time, each in a child `h2 package prepare --level <stem>`
//! ([`crate::import_cmd::levels_later`]) at background priority
//! (`taskpolicy -b` on macOS, `nice -n 19` on other Unix systems), so the
//! game keeps the cores and the disc. A level a load waits for goes next,
//! and the child converting it is lifted out of the background
//! ([`promote`]). The child's lines are the level's progress and go to
//! stderr as `import: ...` lines.
//!
//! A child that does not start or fails leaves its level failed with
//! why, or kept when the store still has the level's earlier import
//! ([`still_imported`]): that one loads as it did before. A worker that
//! stops fails the levels it had not reached, so no load waits on nothing.
//! A conversion under way when the game quits
//! finishes on its own; the next start converts the rest.
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use boot::level_imports::{Imports, imports};

/// The game the queue's levels are of.
const GAME: &str = "halo3";

/// Queue `levels` and start the worker; returns at once. Nothing with no
/// level.
pub fn start(disc: &Path, data: &Path, levels: Vec<String>) {
    if levels.is_empty() {
        return;
    }
    let q = imports();
    q.start(GAME, &levels);
    q.on_wanted(Box::new(promote));
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            let why = format!("h2's own path is unknown ({e}); `h2 package prepare` converts them");
            eprintln!("import: halo3: the later conversion did not start: {why}");
            q.abandon(&why);
            return;
        }
    };
    let (disc, data) = (disc.to_owned(), data.to_owned());
    let spawned = std::thread::Builder::new()
        .name("halo3-later".into())
        .spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(q, &exe, &disc, &data)));
            let why = match r {
                Ok(()) => "the later conversion stopped".to_owned(),
                Err(_) => "the later conversion panicked".to_owned(),
            };
            // Whatever it had not reached (none when it finished).
            q.abandon(&why);
        });
    if let Err(e) = spawned {
        let why = format!("the worker did not start ({e})");
        eprintln!("import: halo3: {why}");
        q.abandon(&why);
    }
}

fn work(q: &'static Imports, exe: &Path, disc: &Path, data: &Path) {
    while let Some((game, level)) = q.next() {
        let wanted = q.wanted(&game, &level);
        eprintln!(
            "import: {game}: converting {level}{}",
            if wanted { " now: a load waits for it" } else { " in the background" }
        );
        let result = convert(q, child_command(exe, disc, data, &level, !wanted), &game, &level);
        match &result {
            Ok(()) => eprintln!("import: {game}: {level} converted"),
            Err(why) if still_imported(data, &game, &level) => {
                eprintln!("import: {game}: {level} did not convert, it loads as it was imported before: {why}");
                q.kept(&game, &level, why.clone());
                continue;
            }
            Err(why) => eprintln!("import: {game}: {level} did not convert: {why}"),
        }
        q.finished(&game, &level, result);
    }
    eprintln!("import: {GAME}: the levels left for after boot are done");
}

/// Whether the store under `data` has an entry for `level`: a conversion that
/// fails leaves the earlier import's (`h3_import::h3_store_import`).
fn still_imported(data: &Path, game: &str, level: &str) -> bool {
    content::store::tags_root(data).join(game).join("levels").join(format!("{level}.toml")).is_file()
}

/// Run one child to its end, its lines the level's progress.
fn convert(q: &'static Imports, mut cmd: Command, game: &str, level: &str) -> Result<(), String> {
    let program = cmd.get_program().to_owned();
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program:?} did not start: {e}"))?;
    q.set_child(Some(child.id()));
    let readers: Vec<_> = [
        child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|pipe| {
        let (game, level) = (game.to_owned(), level.to_owned());
        std::thread::spawn(move || {
            let mut last = None;
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                eprintln!("import: {line}");
                q.line(&game, &level, &line);
                last = Some(line);
            }
            last
        })
    })
    .collect();
    let status = child.wait().map_err(|e| format!("waiting for the conversion: {e}"));
    q.set_child(None);
    let last: Vec<String> = readers.into_iter().filter_map(|r| r.join().ok().flatten()).collect();
    let status = status?;
    if status.success() {
        return Ok(());
    }
    Err(match last.last() {
        Some(line) => format!("`h2 package prepare --level {level}` {status}: {line}"),
        None => format!("`h2 package prepare --level {level}` {status}"),
    })
}

/// The child that converts `level`: `h2 package prepare --disc <disc>
/// --data <data> --level <level>`, under background priority when
/// `background`.
fn child_command(exe: &Path, disc: &Path, data: &Path, level: &str, background: bool) -> Command {
    let mut c = match background_runner().filter(|_| background) {
        Some((runner, lead)) => {
            let mut c = Command::new(runner);
            c.args(lead).arg(exe);
            c
        }
        None => Command::new(exe),
    };
    c.args(["package", "prepare", "--disc"]).arg(disc).arg("--data").arg(data).args(["--level", level]);
    c
}

/// The program that runs a command at background priority, and its words
/// before the command; `None` where there is none (Windows).
fn background_runner() -> Option<(&'static str, &'static [&'static str])> {
    if cfg!(target_os = "macos") {
        Some(("/usr/sbin/taskpolicy", &["-b"]))
    } else if cfg!(unix) {
        Some(("nice", &["-n", "19"]))
    } else {
        None
    }
}

/// A load waits for the level the child `pid` is converting: lift it out
/// of the background (`taskpolicy -B -p <pid>` on macOS). Elsewhere a nice
/// value cannot be lowered again without privilege, and the child keeps
/// it; said once here.
pub fn promote(pid: u32) {
    if !cfg!(target_os = "macos") {
        eprintln!("import: halo3: the level a load waits for converts at background priority on this system");
        return;
    }
    match Command::new("/usr/sbin/taskpolicy").args(["-B", "-p", &pid.to_string()]).status() {
        Ok(s) if s.success() => eprintln!("import: halo3: a load waits for the level converting now; it runs at full priority"),
        Ok(s) => eprintln!("import: halo3: `taskpolicy -B -p {pid}` {s}; the level converts at background priority"),
        Err(e) => eprintln!("import: halo3: taskpolicy did not run ({e}); the level converts at background priority"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(c: &Command) -> Vec<String> {
        std::iter::once(c.get_program())
            .chain(c.get_args())
            .map(|w| w.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_level_is_still_imported_while_the_store_has_its_entry() {
        let data = tempfile::tempdir().unwrap();
        assert!(!still_imported(data.path(), "halo3", "010_jungle"));
        let levels = content::store::tags_root(data.path()).join("halo3/levels");
        std::fs::create_dir_all(&levels).unwrap();
        std::fs::write(levels.join("010_jungle.toml"), "").unwrap();
        assert!(still_imported(data.path(), "halo3", "010_jungle"));
        assert!(!still_imported(data.path(), "halo3", "020_base"));
    }

    #[test]
    fn the_child_converts_one_level_at_background_priority_unless_wanted() {
        let exe = Path::new("/bin/h2");
        let tail = ["/bin/h2", "package", "prepare", "--disc", "d/halo2.iso", "--data", "data", "--level", "010_jungle"];
        let now = child_command(exe, Path::new("d/halo2.iso"), Path::new("data"), "010_jungle", false);
        assert_eq!(words(&now), tail);
        let later = child_command(exe, Path::new("d/halo2.iso"), Path::new("data"), "010_jungle", true);
        let got = words(&later);
        match background_runner() {
            Some((runner, lead)) => {
                assert_eq!(got[0], runner);
                assert_eq!(&got[1..1 + lead.len()], lead);
                assert_eq!(&got[1 + lead.len()..], tail);
            }
            None => assert_eq!(got, tail),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_child_fails_its_level_with_its_last_line() {
        let q: &'static Imports = Box::leak(Box::new(Imports::new()));
        q.start(GAME, &["010_jungle".to_owned()]);
        q.next();
        let mut ok = Command::new("sh");
        ok.args(["-c", "echo halo3: 010_jungle: lightmaps"]);
        assert_eq!(convert(q, ok, GAME, "010_jungle"), Ok(()));
        assert_eq!(q.levels()[0].line.as_deref(), Some("halo3: 010_jungle: lightmaps"));
        let mut bad = Command::new("sh");
        bad.args(["-c", "echo working; echo 'halo3: no Halo 3 disc' >&2; exit 3"]);
        let e = convert(q, bad, GAME, "010_jungle").unwrap_err();
        assert!(e.contains("--level 010_jungle") && e.contains('3'), "{e}");
        let mut none = Command::new("/nonexistent/h2");
        none.arg("x");
        assert!(convert(q, none, GAME, "010_jungle").unwrap_err().contains("did not start"));
    }
}
