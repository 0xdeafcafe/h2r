//! Out of date, and restart (docs/apps/studio/update.md). Studio notices
//! when its own executable on disk is newer than the running one, and when
//! the `h2` binary of the game it started has been replaced since. The
//! bar shows an item for each ("Update ready · Restart", "Game out of date
//! · Restart game"), and for settings that only apply on a restart
//! ("Restart needed"); `studio.update` reads the same state and
//! `studio.restart` acts on it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

/// How often a watched path is looked at, and how long a changed identity
/// must hold still before it counts.
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Eq, PartialEq)]
struct Identity {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
}

impl Identity {
    fn read(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata.modified().ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            len: metadata.len(),
            modified,
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
        })
    }
}

/// Watches one executable path for a newer image than the one it began
/// with. [`Watch::updated`] answers true once, after the change has held
/// still for a poll interval (an image being written is not announced).
pub struct Watch {
    path: PathBuf,
    original: Identity,
    announced: bool,
    last_check: Instant,
    candidate: Option<(Identity, Instant)>,
}

impl Watch {
    /// Watch `path` as it is now. `None` when it cannot be read.
    pub fn new(path: PathBuf) -> Option<Self> {
        let original = Identity::read(&path)?;
        Some(Self {
            path,
            original,
            announced: false,
            last_check: Instant::now(),
            candidate: None,
        })
    }

    /// Watch the running executable.
    pub fn from_current_exe() -> Option<Self> {
        Self::new(std::env::current_exe().ok()?)
    }

    /// Returns true once the path names a newer image.
    pub fn updated(&mut self) -> bool {
        self.updated_at(Instant::now())
    }

    fn updated_at(&mut self, now: Instant) -> bool {
        if self.announced {
            return false;
        }
        if now.duration_since(self.last_check) < POLL_INTERVAL {
            return false;
        }
        self.last_check = now;
        let Some(current) = Identity::read(&self.path) else {
            // A rename may briefly leave no file at the path. Check again on
            // the next turn.
            self.candidate = None;
            return false;
        };
        if current == self.original {
            self.candidate = None;
            return false;
        }

        match self.candidate.take() {
            Some((candidate, since))
                if candidate == current && now.duration_since(since) >= POLL_INTERVAL =>
            {
                self.announced = true;
                true
            }
            _ => {
                // Require a stable identity across checks so in-place writes
                // are observed only after the executable has finished changing.
                self.candidate = Some((current, now));
                false
            }
        }
    }
}

/// What a bar item restarts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Restart {
    Studio,
    Game,
}

/// One item of the bar: its words, what a click restarts, and the tooltip.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BarItem {
    pub kind: Restart,
    pub label: &'static str,
    pub tip: String,
}

/// The state behind the bar items and `studio.update`.
#[derive(Default)]
pub struct Update {
    studio: Option<Watch>,
    studio_ready: bool,
    game_stale: bool,
    restart_needed: Vec<String>,
    /// The window can start itself again (`h2-editor` with a window).
    can_relaunch: bool,
    relaunch: bool,
}

impl Update {
    /// Watch the running executable (the window does; tests and `--serve`
    /// do not).
    pub fn watch_studio(&mut self, watch: Option<Watch>) {
        self.studio = watch;
    }

    /// The window runs the restart, so `studio.restart` may ask for it.
    pub fn set_can_relaunch(&mut self, on: bool) {
        self.can_relaunch = on;
    }

    pub fn can_relaunch(&self) -> bool {
        self.can_relaunch
    }

    /// Look at the watched executable. True when it has just become newer.
    pub fn poll(&mut self) -> bool {
        if self.studio_ready {
            return false;
        }
        let ready = self.studio.as_mut().is_some_and(Watch::updated);
        self.studio_ready |= ready;
        ready
    }

    /// Whether the executable on disk is newer than the running one.
    pub fn studio_ready(&self) -> bool {
        self.studio_ready
    }

    /// The game this Studio started runs an `h2` that has been replaced.
    pub fn set_game_stale(&mut self, stale: bool) {
        self.game_stale = stale;
    }

    pub fn game_stale(&self) -> bool {
        self.game_stale
    }

    /// A setting that applies only after Studio restarts; `reason` names it.
    pub fn require_restart(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        if !self.restart_needed.contains(&reason) {
            self.restart_needed.push(reason);
        }
    }

    pub fn restart_reasons(&self) -> &[String] {
        &self.restart_needed
    }

    /// Ask the window to start Studio again once it has closed.
    pub fn request_relaunch(&mut self) {
        self.relaunch = true;
    }

    pub fn relaunch_requested(&self) -> bool {
        self.relaunch
    }

    /// The items the bar shows, Studio's first. A pending update restarts
    /// for the settings that wait on a restart too.
    pub fn bar_items(&self) -> Vec<BarItem> {
        let mut items = Vec::new();
        if self.studio_ready {
            let mut tip = "A newer Studio is on disk. Restart opens it on the same level and chain."
                .to_owned();
            for reason in &self.restart_needed {
                tip.push_str("\nAlso applies on restart: ");
                tip.push_str(reason);
            }
            items.push(BarItem { kind: Restart::Studio, label: "Update ready · Restart", tip });
        } else if !self.restart_needed.is_empty() {
            items.push(BarItem {
                kind: Restart::Studio,
                label: "Restart needed",
                tip: format!("Applies on restart: {}", self.restart_needed.join("; ")),
            });
        }
        if self.game_stale {
            items.push(BarItem {
                kind: Restart::Game,
                label: "Game out of date · Restart game",
                tip: "The game Studio started runs an h2 that has been rebuilt. Restart starts it again on the same level."
                    .to_owned(),
            });
        }
        items
    }

    /// `studio.update`.
    pub fn json(&self) -> Value {
        json!({
            "studio": {
                "update_ready": self.studio_ready,
                "watching": self.studio.is_some(),
                "can_restart": self.can_relaunch,
            },
            "game": {"out_of_date": self.game_stale},
            "restart_needed": self.restart_needed,
            "items": self.bar_items().iter().map(|i| json!({
                "restart": match i.kind { Restart::Studio => "studio", Restart::Game => "game" },
                "label": i.label,
                "tip": i.tip,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Where the level and chain wait for the Studio that starts next.
pub fn restore_path() -> PathBuf {
    std::env::temp_dir().join(format!("h2-editor-restore-{}.json", std::process::id()))
}

/// The arguments the next Studio starts with: the ones this one had, and
/// `--restore <file>` in place of any it was itself started with.
pub fn relaunch_args(args: impl IntoIterator<Item = OsString>, restore: &Path) -> Vec<OsString> {
    let mut out = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--restore" {
            args.next();
        } else if !arg.to_string_lossy().starts_with("--restore=") {
            out.push(arg);
        }
    }
    out.push("--restore".into());
    out.push(restore.as_os_str().to_owned());
    out
}

/// Start Studio again with this one's arguments. The caller has closed the
/// window and its socket; this returns once the new process is running.
pub fn relaunch(restore: &Path) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    // Linux names a replaced image "<path> (deleted)".
    let exe = match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(path) => PathBuf::from(path),
        None => exe,
    };
    std::process::Command::new(exe)
        .args(relaunch_args(std::env::args_os().skip(1), restore))
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn watcher(path: PathBuf, now: Instant) -> Watch {
        Watch {
            original: Identity::read(&path).unwrap(),
            path,
            announced: false,
            last_check: now,
            candidate: None,
        }
    }

    #[test]
    fn notices_a_stable_executable_replacement_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2-editor");
        let staged = dir.path().join("h2-editor.new");
        fs::write(&path, b"launch image").unwrap();
        fs::write(&staged, b"new release image").unwrap();

        let start = Instant::now();
        let mut watcher = watcher(path.clone(), start);
        fs::rename(&path, dir.path().join("h2-editor.old")).unwrap();
        fs::rename(&staged, &path).unwrap();

        assert!(!watcher.updated_at(start + POLL_INTERVAL));
        assert!(!watcher.updated_at(start + POLL_INTERVAL + Duration::from_millis(500)));
        assert!(watcher.updated_at(start + POLL_INTERVAL * 2));
        assert!(!watcher.updated_at(start + POLL_INTERVAL * 3));
    }

    #[test]
    fn notices_a_stable_in_place_change_by_size_and_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2-editor");
        fs::write(&path, b"launch image").unwrap();

        let start = Instant::now();
        let mut watcher = watcher(path.clone(), start);
        fs::write(&path, b"new release image with another size").unwrap();

        assert!(!watcher.updated_at(start + POLL_INTERVAL));
        assert!(watcher.updated_at(start + POLL_INTERVAL * 2));
    }

    #[test]
    fn an_unchanged_or_missing_image_is_not_an_update() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2");
        fs::write(&path, b"game image").unwrap();
        let start = Instant::now();
        let mut watcher = watcher(path.clone(), start);
        assert!(!watcher.updated_at(start + POLL_INTERVAL));
        assert!(!watcher.updated_at(start + POLL_INTERVAL * 2));
        // A rename leaves no file for a moment: that waits, it does not fire.
        fs::remove_file(&path).unwrap();
        assert!(!watcher.updated_at(start + POLL_INTERVAL * 3));
        assert!(!watcher.updated_at(start + POLL_INTERVAL * 4));
    }

    #[test]
    fn a_path_that_cannot_be_read_is_not_watched() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Watch::new(dir.path().join("missing")).is_none());
    }

    #[test]
    fn the_bar_shows_only_what_is_out_of_date() {
        let mut update = Update::default();
        assert!(update.bar_items().is_empty());

        update.set_game_stale(true);
        let items = update.bar_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, Restart::Game);
        assert_eq!(items[0].label, "Game out of date · Restart game");

        update.studio_ready = true;
        let items = update.bar_items();
        assert_eq!(
            items.iter().map(|i| (i.kind, i.label)).collect::<Vec<_>>(),
            [
                (Restart::Studio, "Update ready · Restart"),
                (Restart::Game, "Game out of date · Restart game"),
            ]
        );

        update.set_game_stale(false);
        assert_eq!(update.bar_items().len(), 1);
    }

    #[test]
    fn a_setting_that_waits_on_a_restart_asks_once_and_folds_into_an_update() {
        let mut update = Update::default();
        update.require_restart("the redraw mode");
        update.require_restart("the redraw mode");
        assert_eq!(update.restart_reasons(), ["the redraw mode"]);
        let items = update.bar_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "Restart needed");
        assert!(items[0].tip.contains("the redraw mode"));

        update.studio_ready = true;
        let items = update.bar_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "Update ready · Restart");
        assert!(items[0].tip.contains("the redraw mode"));
    }

    #[test]
    fn poll_latches_the_update_from_the_watched_executable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2-editor");
        fs::write(&path, b"launch image").unwrap();
        let start = Instant::now();
        let mut update = Update::default();
        update.watch_studio(Some(watcher(path.clone(), start - POLL_INTERVAL * 3)));
        assert!(!update.poll());
        fs::write(&path, b"a newer image of another size").unwrap();
        // The first look sees the change, the second one finds it held still.
        std::thread::sleep(POLL_INTERVAL + Duration::from_millis(50));
        assert!(!update.poll());
        std::thread::sleep(POLL_INTERVAL + Duration::from_millis(50));
        assert!(update.poll());
        assert!(update.studio_ready());
        assert!(!update.poll());
        assert_eq!(update.json()["studio"]["update_ready"], true);
        assert_eq!(update.json()["items"][0]["restart"], "studio");
    }

    #[test]
    fn a_relaunch_keeps_the_arguments_and_swaps_the_restore_file() {
        let args = ["--disc", "a.iso", "--restore", "old.json", "--tool", "tags", "--restore=older.json"]
            .map(OsString::from);
        let out = relaunch_args(args, Path::new("/tmp/new.json"));
        assert_eq!(
            out,
            ["--disc", "a.iso", "--tool", "tags", "--restore", "/tmp/new.json"].map(OsString::from)
        );
        let none = relaunch_args(Vec::new(), Path::new("r.json"));
        assert_eq!(none, ["--restore", "r.json"].map(OsString::from));
    }
}
