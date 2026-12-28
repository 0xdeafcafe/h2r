//! Out of date, and restart (docs/apps/studio/update.md). Studio notices
//! when its own executable on disk is newer than the running one, and when
//! the `h2` binary of the game it started has been replaced since. The
//! bar shows an item for each ("Update ready · Restart", "Game out of date
//! · Restart game"), and for settings that only apply on a restart
//! ("Restart needed"); `studio.update` reads the same state and
//! `studio.restart` acts on it.

use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

use crate::app::kept::Kept;

mod executable;
mod publication;

/// How often a watched game binary is looked at, and how long a changed
/// identity must hold still before it counts.
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);
const STUDIO_POLL: Duration = Duration::from_millis(100);
const RESTART_SETTINGS: &str = "restart.json";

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
        Self::of(&metadata)
    }

    fn of(metadata: &Metadata) -> Option<Self> {
        if !metadata.is_file() {
            return None;
        }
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

    #[cfg(unix)]
    fn same_file(&self, other: &Self) -> bool {
        self.device == other.device && self.inode == other.inode
    }

    #[cfg(not(unix))]
    fn same_file(&self, _other: &Self) -> bool {
        false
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

struct StudioWatch {
    program: PathBuf,
    cargo: bool,
    original: Identity,
    ready: Option<Identity>,
    rejected: Option<Identity>,
    checking: Option<(Identity, Receiver<io::Result<()>>)>,
    checked_at: Option<Instant>,
}

impl StudioWatch {
    fn new(program: PathBuf) -> Option<Self> {
        let original = Identity::read(&program)?;
        let cargo = publication::profile(&program).is_some();
        Some(Self {
            program,
            cargo,
            original,
            ready: None,
            rejected: None,
            checking: None,
            checked_at: None,
        })
    }

    fn poll(&mut self, now: Instant) -> bool {
        let mut just_ready = false;
        if let Some((identity, rx)) = self.checking.take() {
            match rx.try_recv() {
                Ok(Ok(())) if Identity::read(&self.program).as_ref() == Some(&identity) => {
                    self.ready = Some(identity);
                    just_ready = true;
                }
                Ok(Err(why)) if why.kind() != io::ErrorKind::WouldBlock => {
                    self.rejected = Some(identity)
                }
                Err(TryRecvError::Empty) => self.checking = Some((identity, rx)),
                _ => {}
            }
        }
        if self
            .checked_at
            .is_some_and(|at| now.saturating_duration_since(at) < STUDIO_POLL)
        {
            return just_ready;
        }
        self.checked_at = Some(now);
        let current = Identity::read(&self.program);
        if self.ready != current {
            self.ready = None;
        }
        if let Some(identity) = current
            && identity != self.original
            && self.ready.as_ref() != Some(&identity)
            && self.rejected.as_ref() != Some(&identity)
            && self.checking.is_none()
        {
            let program = self.program.clone();
            let expect = identity.clone();
            let (tx, rx) = mpsc::channel();
            if std::thread::Builder::new()
                .name("ick-build-check".into())
                .spawn(move || {
                    let result = publication::check(&program, &expect, true).map(drop);
                    if tx.send(result).is_ok() {
                        crate::api::server::wake();
                    }
                })
                .is_ok()
            {
                self.checking = Some((identity, rx));
            }
        }
        just_ready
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
pub struct Update {
    studio: Option<StudioWatch>,
    studio_ready: bool,
    game_stale: bool,
    restart_needed: Vec<String>,
    /// The window can start itself again (`h2studio` with a window).
    can_relaunch: bool,
    relaunch: bool,
    restart_when_built: Kept<Option<bool>>,
    automatic_taken: bool,
    automatic_pending_since: Option<Instant>,
    automatic_deferred: bool,
}

impl Default for Update {
    fn default() -> Self {
        Self {
            studio: None,
            studio_ready: false,
            game_stale: false,
            restart_needed: Vec::new(),
            can_relaunch: false,
            relaunch: false,
            restart_when_built: Kept::named(RESTART_SETTINGS),
            automatic_taken: false,
            automatic_pending_since: None,
            automatic_deferred: false,
        }
    }
}

impl Update {
    /// Watch the running executable (the window does; tests and `--serve`
    /// do not).
    pub fn watch_studio(&mut self) {
        self.studio = program_path().ok().and_then(StudioWatch::new);
    }

    pub fn load_settings(&mut self, data_root: &Path) {
        self.restart_when_built = Kept::at(data_root, RESTART_SETTINGS);
    }

    pub fn restart_when_built(&self) -> bool {
        self.restart_when_built
            .now()
            .unwrap_or(cfg!(debug_assertions))
    }

    pub fn set_restart_when_built(&mut self, on: bool) -> io::Result<()> {
        self.restart_when_built
            .change(|setting| *setting = Some(on))?;
        self.automatic_taken = false;
        self.automatic_pending_since = None;
        self.automatic_deferred = false;
        Ok(())
    }

    /// An installed binary can offer an update without a Cargo receipt.
    pub fn can_restart_when_built(&self) -> bool {
        self.can_relaunch && self.studio.as_ref().is_some_and(|watch| watch.cargo)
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
        let Some(watch) = &mut self.studio else {
            return false;
        };
        let just_ready = watch.poll(Instant::now());
        self.studio_ready = watch.ready.is_some();
        if just_ready || !self.studio_ready {
            self.automatic_taken = false;
            self.automatic_pending_since = None;
            self.automatic_deferred = false;
        }
        just_ready
    }

    /// Whether the executable on disk is newer than the running one.
    pub fn studio_ready(&self) -> bool {
        self.studio_ready
    }

    /// `tour.stand_in`: a new ick as if it had been built. Nothing is watched
    /// there, so it stays as it is put.
    #[cfg(feature = "native")]
    pub(crate) fn stand_in(&mut self, ready: bool) {
        self.studio_ready = ready;
    }

    /// Ask through the ordinary restart action once, after a notice can
    /// draw. A cancelled save prompt leaves the offer in the bar.
    pub fn take_auto_restart(&mut self, blocked: bool, now: Instant) -> bool {
        if !self.can_restart_when_built()
            || self.relaunch
            || self.automatic_taken
            || !self.studio_ready
            || !self.restart_when_built()
        {
            return false;
        }
        self.automatic_deferred = blocked;
        let announced = *self.automatic_pending_since.get_or_insert(now);
        if blocked || announced == now {
            return false;
        }
        self.automatic_taken = true;
        true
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

    pub fn cancel_relaunch(&mut self) {
        self.relaunch = false;
        self.studio_ready = false;
        if let Some(watch) = self.studio.as_mut() {
            watch.ready = None;
        }
    }

    /// Preflight while the old window is still available. Keep Cargo's
    /// profile lock until the prepared program has been started.
    pub fn prepare_relaunch(&self) -> io::Result<LaunchImage> {
        let program = self
            .studio
            .as_ref()
            .map(|watch| watch.program.clone())
            .map_or_else(program_path, Ok)?;
        let current = Identity::read(&program).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} is missing", program.display()),
            )
        })?;
        let needs_receipt = self.studio.as_ref().is_none_or(|watch| {
            watch.original != current && watch.ready.as_ref() != Some(&current)
        });
        if needs_receipt && publication::profile(&program).is_some() {
            // The worker verifies Cargo's unit, including a possible
            // byte comparison on file systems which copy its outputs.
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "the newer build has not been verified yet",
            ));
        }
        LaunchImage::prepare(&program, &current, false)
    }

    /// The items the bar shows, Studio's first. A pending update restarts
    /// for the settings that wait on a restart too.
    pub fn bar_items(&self) -> Vec<BarItem> {
        let mut items = Vec::new();
        if self.studio_ready {
            let mut tip = if self.automatic_deferred {
                "A new build is ready. Restart waits while you work. Turn off Restart when built in Settings to restart by hand."
            } else {
                "A newer ick is on disk. Restart reopens your workspace."
            }.to_owned();
            for reason in &self.restart_needed {
                tip.push_str("\nAlso applies on restart: ");
                tip.push_str(reason);
            }
            items.push(BarItem {
                kind: Restart::Studio,
                label: "Restart to update",
                tip,
            });
        } else if !self.restart_needed.is_empty() {
            items.push(BarItem {
                kind: Restart::Studio,
                label: "Restart ick",
                tip: format!("Applies on restart: {}", self.restart_needed.join("; ")),
            });
        }
        if self.game_stale {
            items.push(BarItem {
                kind: Restart::Game,
                label: "Game out of date · Restart game",
                tip: "The game ick started runs an h2 that has been rebuilt. Restart starts it again on the same level."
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
                "restart_when_built": self.restart_when_built(),
                "can_restart_when_built": self.can_restart_when_built(),
                "restart_deferred": self.automatic_deferred,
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

/// Where the workspace waits for the Studio that starts next.
pub fn restore_path() -> PathBuf {
    std::env::temp_dir().join(format!("h2studio-restore-{}.json", std::process::id()))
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

fn program_path() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    // Linux names a replaced image "<path> (deleted)".
    let exe = match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(path) => PathBuf::from(path),
        None => exe,
    };
    if cfg!(windows)
        && exe
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("h2studio.running-"))
    {
        return Ok(exe.with_file_name("h2studio.exe"));
    }
    Ok(exe)
}

/// A preflighted Studio binary. Its build directory stays locked until
/// the operating system has opened it.
pub struct LaunchImage {
    program: PathBuf,
    verified: Identity,
    _lock: Option<File>,
}

impl LaunchImage {
    fn prepare(program: &Path, expect: &Identity, changed: bool) -> io::Result<Self> {
        let lock = publication::check(program, expect, changed)?;
        let launch = crate::play::running_copy::of(program)?;
        let verified = if launch == program {
            expect.clone()
        } else {
            // Validate the Windows running copy as well as Cargo's output.
            let mut file = File::open(&launch)?;
            executable::check(&mut file)?;
            Identity::of(&file.metadata()?).ok_or(io::ErrorKind::InvalidData)?
        };
        Ok(Self {
            program: launch,
            verified,
            _lock: lock,
        })
    }

    /// Start Studio with the old window's arguments and its restart record.
    pub fn relaunch(self, restore: &Path) -> io::Result<()> {
        self.start(relaunch_args(std::env::args_os().skip(1), restore))
    }

    fn start(self, args: impl IntoIterator<Item = OsString>) -> io::Result<()> {
        if Identity::read(&self.program).as_ref() != Some(&self.verified) {
            return Err(io::Error::other(
                "the verified Studio executable changed before launch",
            ));
        }
        std::process::Command::new(&self.program)
            .args(args)
            .spawn()
            .map(|_| ())
    }
}

/// On Windows the runnable copy leaves the linker's file free to rebuild.
/// A direct launch of the Cargo binary hands the window over to that copy.
pub fn run_from_build_copy() -> io::Result<bool> {
    if !cfg!(windows) {
        return Ok(false);
    }
    let exe = std::env::current_exe()?;
    let program = program_path()?;
    if program != exe || publication::profile(&program).is_none() {
        return Ok(false);
    }
    let meta = program.metadata()?;
    let expect = Identity::of(&meta).ok_or(io::ErrorKind::InvalidData)?;
    LaunchImage::prepare(&program, &expect, false)?.start(std::env::args_os().skip(1))?;
    Ok(true)
}

/// Start Studio again when no window is left to do a preflight.
pub fn relaunch(restore: &Path) -> io::Result<()> {
    let program = program_path()?;
    let expect = Identity::read(&program).ok_or(io::ErrorKind::NotFound)?;
    LaunchImage::prepare(&program, &expect, true)?.relaunch(restore)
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
        let path = dir.path().join("h2studio");
        let staged = dir.path().join("h2studio.new");
        fs::write(&path, b"launch image").unwrap();
        fs::write(&staged, b"new release image").unwrap();

        let start = Instant::now();
        let mut watcher = watcher(path.clone(), start);
        fs::rename(&path, dir.path().join("h2studio.old")).unwrap();
        fs::rename(&staged, &path).unwrap();

        assert!(!watcher.updated_at(start + POLL_INTERVAL));
        assert!(!watcher.updated_at(start + POLL_INTERVAL + Duration::from_millis(500)));
        assert!(watcher.updated_at(start + POLL_INTERVAL * 2));
        assert!(!watcher.updated_at(start + POLL_INTERVAL * 3));
    }

    #[test]
    fn notices_a_stable_in_place_change_by_size_and_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2studio");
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
                (Restart::Studio, "Restart to update"),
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
        assert_eq!(items[0].label, "Restart ick");
        assert!(items[0].tip.contains("the redraw mode"));

        update.studio_ready = true;
        let items = update.bar_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "Restart to update");
        assert!(items[0].tip.contains("the redraw mode"));
    }

    #[test]
    fn a_checked_build_is_ready_without_a_second_stability_poll() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2studio");
        fs::write(&path, b"launch image").unwrap();
        let mut watch = StudioWatch::new(path.clone()).unwrap();
        fs::write(&path, b"a newer image of another size").unwrap();
        let now = Instant::now();
        watch.checked_at = Some(now);
        let (tx, rx) = mpsc::channel();
        watch.checking = Some((Identity::read(&path).unwrap(), rx));
        tx.send(Ok(())).unwrap();
        assert!(watch.poll(now));
        assert!(!watch.poll(now));
    }

    #[test]
    fn a_build_waits_for_the_hand_and_is_offered_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2studio");
        fs::write(&path, b"launch image").unwrap();
        File::create(dir.path().join(".cargo-lock")).unwrap();
        let mut update = Update::default();
        update.studio = StudioWatch::new(path);
        update.studio_ready = true;
        update.set_can_relaunch(true);
        update.set_restart_when_built(true).unwrap();
        let now = Instant::now();
        assert!(!update.take_auto_restart(true, now));
        assert_eq!(update.json()["studio"]["restart_deferred"], true);
        assert!(update.take_auto_restart(false, now + Duration::from_millis(1)));
        assert!(!update.take_auto_restart(false, now + Duration::from_millis(2)));
        assert!(update.studio_ready());
        assert_eq!(update.json()["items"][0]["restart"], "studio");
    }

    #[test]
    fn the_restart_setting_is_kept_with_the_persons_settings() {
        let data = tempfile::tempdir().unwrap();
        let mut before = Update::default();
        before.load_settings(data.path());
        assert_eq!(before.restart_when_built(), cfg!(debug_assertions));
        before.set_restart_when_built(false).unwrap();
        let mut after = Update::default();
        after.load_settings(data.path());
        assert!(!after.restart_when_built());
    }

    #[test]
    fn a_relaunch_keeps_the_arguments_and_swaps_the_restore_file() {
        let args = [
            "--disc",
            "a.iso",
            "--restore",
            "old.json",
            "--tool",
            "tags",
            "--restore=older.json",
        ]
        .map(OsString::from);
        let out = relaunch_args(args, Path::new("/tmp/new.json"));
        assert_eq!(
            out,
            [
                "--disc",
                "a.iso",
                "--tool",
                "tags",
                "--restore",
                "/tmp/new.json"
            ]
            .map(OsString::from)
        );
        let none = relaunch_args(Vec::new(), Path::new("r.json"));
        assert_eq!(none, ["--restore", "r.json"].map(OsString::from));
    }
}
