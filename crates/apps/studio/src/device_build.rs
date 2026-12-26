//! A device operation runs a fixed root recipe in this checkout. The panel
//! and the local agent API share one child and a bounded tail of its output.
//! See docs/apps/studio/agent-api/agent-api-workspace.md.
/// The Android debug key the Quest recipes sign with.
pub mod android_key;
pub mod signing;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::app::jobs::ChildJob;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Target {
    #[default]
    Ios,
    Tvos,
    Quest,
    QuestViewer,
    Xbox,
}

impl Target {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Tvos => "tvos",
            Self::Quest => "quest",
            Self::QuestViewer => "quest-viewer",
            Self::Xbox => "xbox",
        }
    }

    pub fn apple(self) -> bool {
        matches!(self, Self::Ios | Self::Tvos)
    }

    pub fn supports_setup(self) -> bool {
        self != Self::Xbox
    }

    pub fn supports_data(self) -> bool {
        self.apple() || self == Self::Quest
    }

    pub fn supports_reload(self) -> bool {
        self.apple() || self == Self::Xbox
    }

    pub fn takes_iso(self, action: Action) -> bool {
        match action {
            Action::Build | Action::Install => self != Self::QuestViewer,
            Action::Data => self.apple(),
            Action::Setup | Action::Run | Action::Debug | Action::Reload => false,
        }
    }

    /// Whether `action`'s recipe can address a simulator. None can: the
    /// Apple recipes build for `iphoneos`/`appletvos` and `h2_device`
    /// (scripts/just.sh) skips `reality == "simulated"` devices, so a
    /// simulator is listed but never offered as a destination.
    pub fn takes_simulator(self, _action: Action) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Setup,
    Build,
    Install,
    Run,
    Debug,
    Data,
    Reload,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Build => "build",
            Self::Install => "install",
            Self::Run => "run",
            Self::Debug => "debug",
            Self::Data => "data",
            Self::Reload => "reload",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Cancelling => "cancelling",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub target: Target,
    pub device: String,
    pub iso: String,
    pub mappack: String,
    pub halo1: String,
    pub halo3: String,
    /// Custom map package names under `custom_data`/maps (the recipe's
    /// `custom=`), checked against the last look by
    /// `device_discovery::custom_picks`.
    pub custom: Vec<String>,
    /// The absolute data root the custom maps are under (`customdata=`).
    pub custom_data: String,
    pub team: String,
    pub signing_dir: String,
    pub external: bool,
    pub screen: String,
}

impl Options {
    fn arguments(&self, action: Action) -> Result<Vec<String>, String> {
        if action == Action::Setup {
            if !self.target.supports_setup() {
                return Err("Setup requires Apple or Quest.".into());
            }
            return Ok(vec![format!("{}-setup", self.target.name())]);
        }
        if action == Action::Data && !self.target.supports_data() {
            return Err("Data requires iOS, tvOS or standalone Quest.".into());
        }
        if action == Action::Reload && !self.target.supports_reload() {
            return Err("Reload requires iOS, tvOS or Xbox.".into());
        }
        let recipe = if action == Action::Build {
            self.target.name().to_string()
        } else {
            format!("{}-{}", self.target.name(), action.name())
        };
        let mut args = vec![recipe];
        let mut option = |key: &str, value: &str| -> Result<(), String> {
            if value.chars().any(char::is_control) {
                return Err(format!(
                    "{key} must fit on one line without control characters."
                ));
            }
            let value = value.trim();
            if value.starts_with('-') {
                return Err(format!("Use a {key} value that doesn't start with a dash."));
            }
            if !value.is_empty() {
                args.push(format!("{key}={value}"));
            }
            Ok(())
        };
        if action != Action::Build {
            if self.target == Target::Xbox {
                if self.device.contains('@') {
                    return Err("Use the Xbox console address without credentials.".into());
                }
                option("ip", &self.device)?;
            } else {
                option("device", &self.device)?;
            }
        }
        if self.target.takes_iso(action) {
            option("iso", &self.iso)?;
            if self.target.apple() && self.external && action != Action::Data {
                option("maps", "external")?;
            } else {
                option("mappack", &self.mappack)?;
                for (key, path) in [("halo1", &self.halo1), ("halo3", &self.halo3)] {
                    if !path.trim().is_empty() && !Path::new(path.trim()).is_absolute() {
                        return Err(format!("Choose an absolute path for {key}."));
                    }
                    option(key, path)?;
                }
                if !self.custom.is_empty() {
                    if let Some(bad) = self.custom.iter().find(|n| {
                        n.as_str() == content::CACHE_DIR || !content::manifest::is_map_name(n)
                    }) {
                        return Err(format!("{bad} is not a custom map package name."));
                    }
                    if !Path::new(self.custom_data.trim()).is_absolute() {
                        return Err("Custom maps need the absolute data root that holds them.".into());
                    }
                    option("custom", &self.custom.join(","))?;
                    option("customdata", &self.custom_data)?;
                }
            }
        }
        if matches!(action, Action::Build | Action::Install) {
            if self.target.apple() && !self.team.trim().is_empty() {
                let team = self.team.trim();
                if team.len() != 10
                    || !team
                        .bytes()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                {
                    return Err("Use a 10-character Apple team ID (A–Z and 0–9).".into());
                }
                option("team", &self.team)?;
            }
            if self.target == Target::Xbox && !self.signing_dir.trim().is_empty() {
                if !Path::new(self.signing_dir.trim()).is_absolute() {
                    return Err("Choose an absolute path for the Xbox signing folder.".into());
                }
                option("keys", &self.signing_dir)?;
            }
        }
        if action == Action::Reload {
            screen_name(self.screen.trim())?;
            option("screen", &self.screen)?;
        }
        Ok(args)
    }

    /// Command for the clipboard only. Execution always uses argv.
    pub fn preview(&self, action: Action) -> Result<String, String> {
        Ok(display(&self.arguments(action)?))
    }

    /// The carry step: fill the Halo 1 and Halo 3 disc fields from levels
    /// already imported on this Mac, so the recipe's pack step
    /// (ship/platform/pack-content.sh) imports them again for the device.
    /// The device seed is always a fresh import (crates/apps/h2host/src/maps/imports.rs
    /// refuses a desktop store), so the step names each store's source
    /// image rather than copying the store. A field already holding a path
    /// is kept. Returns what each carry did, in words.
    pub fn carry(&mut self, action: Action, imports: &[Carry]) -> Result<Vec<String>, String> {
        if !self.target.takes_iso(action) {
            return Err("This recipe does not take disc images.".into());
        }
        if self.target.apple() && self.external && action != Action::Data {
            return Err(
                "A Separate ISO build carries no levels. Use Bundled, or Data after installing."
                    .into(),
            );
        }
        let mut done = Vec::new();
        for carry in imports {
            let (field, game) = match carry.game {
                CarryGame::Halo1 => (&mut self.halo1, "Halo 1"),
                CarryGame::Halo3 => (&mut self.halo3, "Halo 3"),
            };
            let path = carry.iso.display().to_string();
            if field.trim().is_empty() {
                *field = path.clone();
                done.push(format!("{game}: {} imported levels from {path}", carry.levels));
            } else if field.trim() != path {
                done.push(format!("{game}: kept {}", field.trim()));
            }
        }
        Ok(done)
    }
}

/// Which disc field a carry fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarryGame {
    Halo1,
    Halo3,
}

/// Imported levels the recipe can carry: the source disc image the tag
/// store's `sources.txt` names, found in the disc folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carry {
    pub game: CarryGame,
    pub iso: PathBuf,
    pub levels: usize,
}

/// The first line of a reload names the screen from the YAML filename.
pub(crate) fn screen_name(path: &str) -> Result<&str, String> {
    let name = Path::new(path)
        .file_name()
        .and_then(|file| file.to_str())
        .filter(|file| path.ends_with(*file))
        .and_then(|file| file.strip_suffix(".yaml"))
        .ok_or("Choose one screen .yaml file.")?;
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('.')
        || name.contains("..")
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    {
        return Err("Use a screen name of 1 to 128 letters, numbers, dots, underscores or dashes, without a leading dot or double dots.".into());
    }
    Ok(name)
}

fn display(args: &[String]) -> String {
    let mut text = String::from("just");
    for arg in args {
        text.push(' ');
        if arg
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/-._=:".contains(&c))
        {
            text.push_str(arg);
        } else {
            text.push('\'');
            text.push_str(&arg.replace('\'', "'\\''"));
            text.push('\'');
        }
    }
    text
}

/// An installed editor can be launched from a checkout, or by Finder
/// with a working directory unrelated to the checkout it was built in.
pub fn checkout() -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().ok();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    cwd.as_deref()
        .into_iter()
        .chain([source])
        .flat_map(Path::ancestors)
        .find(|dir| {
            dir.join("justfile").is_file()
                && dir.join("scripts/device.sh").is_file()
                && dir.join("crates/apps/studio/Cargo.toml").is_file()
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            "Open ick from the h2recomp checkout containing the root justfile.".into()
        })
}

/// The checkout's last commit: its short hash and commit time, read with
/// `git log -1`. `None` where git does not answer (no git, not a repo).
/// The Devices page compares builds and installs against it.
pub fn head(root: &Path) -> Option<(String, std::time::SystemTime)> {
    let out = Command::new("git").arg("-C").arg(root).args(["log", "-1", "--format=%h %ct"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let (hash, time) = text.trim().split_once(' ')?;
    let secs = time.parse::<u64>().ok()?;
    Some((hash.to_owned(), std::time::UNIX_EPOCH + Duration::from_secs(secs)))
}

fn recipe(root: &Path) -> Command {
    // Mirror make's first-run bootstrap. User values are positional
    // arguments only, never interpolated into the shell program.
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut run = Command::new("/bin/sh");
        run.args(["-ec", r#"
            if ! command -v just >/dev/null; then
                command -v brew >/dev/null || { echo 'Install Homebrew or just, then retry.' >&2; exit 1; }
                brew install just
            fi
            exec just "$@"
        "#, "studio-devices"]);
        run
    };
    #[cfg(not(target_os = "macos"))]
    let mut cmd = Command::new("just");
    cmd.current_dir(root);
    add_tool_paths(&mut cmd);
    cmd
}

/// Finder launches don't source the user's shell profile. Keep any tool
/// selections on PATH first and add the standard Mac tool locations.
pub(crate) fn add_tool_paths(cmd: &mut Command) {
    #[cfg(target_os = "macos")]
    {
        let mut paths: Vec<_> = std::env::var_os("PATH")
            .iter()
            .flat_map(std::env::split_paths)
            .collect();
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            paths.push(home.join(".cargo/bin"));
            paths.push(home.join("Library/Android/sdk/platform-tools"));
        }
        paths.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
        if let Ok(path) = std::env::join_paths(paths) {
            cmd.env("PATH", path);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = cmd;
}

/// How an installed Apple app carries its game content. Data stages files
/// in the app's Incoming folder (ship/platform/apple/data.sh), which only
/// an external build reads: a Bundled app reads its own bundle and skips
/// Incoming (crates/apps/h2host/src/layout.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentMode {
    Bundled,
    External,
}

impl ContentMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bundled => "bundled",
            Self::External => "external",
        }
    }
}

/// The external content mode in the words the page shows for `target`.
pub fn external_words(target: Target) -> &'static str {
    if target == Target::Ios { "ISO in Files" } else { "Separate ISO" }
}

/// Why Data cannot reach an app whose content mode is `mode` (`None`: not
/// known), or `None` when it can. A transfer to a Bundled app copies files
/// the app never reads, so it is refused, not reported as a success.
pub fn data_refusal(target: Target, mode: Option<ContentMode>) -> Option<String> {
    let external = external_words(target);
    match mode {
        Some(ContentMode::External) => None,
        Some(ContentMode::Bundled) => Some(format!(
            "A Bundled app reads only its own bundle and ignores transferred files. Install again with the maps selected, or install an {external} build first."
        )),
        None => Some(format!(
            "Choose how the installed app was built. Data reaches only an {external} build."
        )),
    }
}

/// One part of what Data sends, with its size when it is known on this Mac.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub label: String,
    pub bytes: Option<u64>,
}

/// What an Apple Data transfer stages on the device: the Halo 2 image
/// (`iso`, else the recipe's `disc/halo2.iso` under `root`), then the maps
/// the pack step adds. `custom_bytes` is the picked custom maps' size from
/// the last look.
pub fn payload(options: &Options, root: Option<&Path>, custom_bytes: u64) -> Vec<Part> {
    let size = |path: &str| {
        let path = Path::new(path.trim());
        let path = match root {
            Some(root) if path.is_relative() => root.join(path),
            _ => path.to_owned(),
        };
        std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len())
    };
    let iso = if options.iso.trim().is_empty() { "disc/halo2.iso" } else { options.iso.as_str() };
    let mut parts = vec![Part { label: "Halo 2 disc".into(), bytes: size(iso) }];
    match options.mappack.trim() {
        "off" | "false" | "no" | "0" => {}
        "" => parts.push(Part { label: "Map Pack, if found".into(), bytes: None }),
        path => parts.push(Part { label: "Map Pack".into(), bytes: size(path) }),
    }
    for (label, path) in [("Halo 1 levels", &options.halo1), ("Halo 3 levels", &options.halo3)] {
        if !path.trim().is_empty() {
            parts.push(Part { label: label.into(), bytes: None });
        }
    }
    match options.custom.len() {
        0 => {}
        n => parts.push(Part {
            label: if n == 1 { "1 custom map".into() } else { format!("{n} custom maps") },
            bytes: Some(custom_bytes),
        }),
    }
    parts
}

/// The known total of `parts`, and whether every part was known.
pub fn payload_total(parts: &[Part]) -> (u64, bool) {
    let known = parts.iter().filter_map(|p| p.bytes).sum();
    (known, parts.iter().all(|p| p.bytes.is_some()))
}

/// A job that succeeded this session: when it ended, the checkout's commit
/// when it started and the destination it went to. The Devices page reads
/// it for what is on each device (installed, current or behind).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub at: std::time::SystemTime,
    pub commit: Option<String>,
    pub device: String,
}

#[derive(Default)]
pub struct DeviceBuild {
    pub open_target: Option<Target>,
    pub id: u64,
    pub target: Target,
    pub action: Option<Action>,
    pub state: State,
    pub command: String,
    pub log: VecDeque<String>,
    /// Devices and content to pick from, looked up on a worker.
    pub scan: crate::device_discovery::Scan,
    /// How each Apple app this Studio installed carries its game content,
    /// by target and device: what Data checks before it stages files.
    installed: HashMap<(Target, String), ContentMode>,
    /// The install running now, recorded in `installed` when it succeeds.
    installing: Option<((Target, String), ContentMode)>,
    /// The last success of each action on each target, this session.
    done: HashMap<(Target, Action), Done>,
    /// The running job's commit and destination, for `done`.
    running: Option<(Option<String>, String)>,
    child: Option<ChildJob>,
    // Drop the child before removing the Device Portal cookie jar and netrc.
    portal: Option<tempfile::TempDir>,
    started: Option<Instant>,
    elapsed: Duration,
    #[cfg(test)]
    pub(crate) program: Option<PathBuf>,
}

impl DeviceBuild {
    pub fn busy(&self) -> bool {
        self.child.is_some()
    }

    /// How the app this Studio last installed on `device` carries its
    /// content; `None` when no install from here succeeded on it.
    pub fn installed_mode(&self, target: Target, device: &str) -> Option<ContentMode> {
        self.installed.get(&(target, device.trim().to_owned())).copied()
    }

    #[cfg(test)]
    pub(crate) fn record_install(&mut self, target: Target, device: &str, mode: ContentMode) {
        self.installed.insert((target, device.trim().to_owned()), mode);
    }

    /// The last time `action` succeeded on `target` this session.
    pub fn done(&self, target: Target, action: Action) -> Option<&Done> {
        self.done.get(&(target, action))
    }

    #[cfg(test)]
    pub(crate) fn record_done(&mut self, target: Target, action: Action, done: Done) {
        self.done.insert((target, action), done);
    }

    pub fn elapsed_s(&self) -> f64 {
        self.started
            .map(|t| t.elapsed())
            .unwrap_or(self.elapsed)
            .as_secs_f64()
    }

    pub fn start(&mut self, options: Options, action: Action) -> Result<(), String> {
        if self.busy() {
            return Err(
                "A device job is already running. Stop it or wait for it to finish.".into(),
            );
        }
        let root = checkout()?;
        let args = options.arguments(action)?;
        let mut cmd = recipe(&root);
        #[cfg(test)]
        if let Some(program) = &self.program {
            cmd = Command::new(program);
            cmd.current_dir(&root);
        }
        // A cancelled script can't run its EXIT trap. Own the parent of
        // portal.sh's temporary files without moving the build caches.
        let mut portal = None;
        if options.target == Target::Xbox
            && matches!(action, Action::Install | Action::Run | Action::Debug)
        {
            let mut dir = tempfile::Builder::new();
            dir.prefix("studio-portal-");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                dir.permissions(std::fs::Permissions::from_mode(0o700));
            }
            let dir = dir
                .tempdir()
                .map_err(|e| format!("Preparing Xbox Device Portal: {e}"))?;
            cmd.env("_STUDIO_PORTAL_TMPDIR", dir.path());
            portal = Some(dir);
        }
        cmd.args(&args);
        let job = ChildJob::spawn_command(cmd, "just").map_err(|e| {
            format!("Could not start the device recipe. Check that just is installed. {e}")
        })?;
        self.installing = (action == Action::Install && options.target.apple()).then(|| {
            let mode = if options.external { ContentMode::External } else { ContentMode::Bundled };
            ((options.target, options.device.trim().to_owned()), mode)
        });
        self.running = Some((head(&root).map(|(hash, _)| hash), options.device.trim().to_owned()));
        self.id += 1;
        self.target = options.target;
        self.action = Some(action);
        self.child = Some(job);
        self.portal = portal;
        self.started = Some(Instant::now());
        self.command = display(&args);
        self.state = State::Running;
        self.log.clear();
        Ok(())
    }

    pub fn cancel(&mut self) -> Result<(), String> {
        let Some(job) = self.child.as_mut() else {
            return Err("No device job is running.".into());
        };
        if self.state != State::Cancelling {
            job.signal()?;
            self.state = State::Cancelling;
        }
        Ok(())
    }

    pub(crate) fn poll(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let tail = &mut self.log;
        let result = child.drain(|_, line| append(tail, line));
        if matches!(result, Ok(None)) {
            return;
        }
        self.state = match result {
            _ if self.state == State::Cancelling => State::Cancelled,
            Ok(_) => State::Succeeded,
            Err(why) => {
                append(tail, why);
                State::Failed
            }
        };
        if let Some((key, mode)) = self.installing.take()
            && self.state == State::Succeeded
        {
            self.installed.insert(key, mode);
        }
        if let (Some((commit, device)), Some(action)) = (self.running.take(), self.action)
            && self.state == State::Succeeded
        {
            let done = Done { at: std::time::SystemTime::now(), commit, device };
            self.done.insert((self.target, action), done);
        }
        self.elapsed = self.started.take().unwrap().elapsed();
        self.child = None;
        self.portal = None;
    }
}

// Bound both the long-running debugger and a single unusually long build
// diagnostic. Preserve character boundaries and make NUL safe for ImGui.
fn append(log: &mut VecDeque<String>, line: String) {
    const LINES: usize = 200;
    const WIDTH: usize = 2048;
    let mut text = line.replace('\0', "�");
    if text.len() > WIDTH {
        let mut end = WIDTH;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    if log.len() == LINES {
        log.pop_front();
    }
    log.push_back(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn signing_and_content_follow_the_selected_target_and_action() {
        let mut opts = Options {
            target: Target::Xbox,
            signing_dir: "/Local Identity".into(),
            team: "ABC1234567".into(),
            device: "TV".into(),
            halo1: "/halo1.iso".into(),
            halo3: "/halo3.iso".into(),
            mappack: "off".into(),
            external: true,
            ..Default::default()
        };
        assert_eq!(
            opts.preview(Action::Install).unwrap(),
            "just xbox-install ip=TV mappack=off halo1=/halo1.iso halo3=/halo3.iso 'keys=/Local Identity'"
        );
        assert_eq!(opts.preview(Action::Run).unwrap(), "just xbox-run ip=TV");
        opts.signing_dir = "relative".into();
        assert!(opts.preview(Action::Build).is_err());
        opts.target = Target::Ios;
        assert_eq!(
            opts.preview(Action::Build).unwrap(),
            "just ios maps=external team=ABC1234567"
        );
        assert_eq!(
            opts.preview(Action::Data).unwrap(),
            "just ios-data device=TV mappack=off halo1=/halo1.iso halo3=/halo3.iso"
        );
        assert_eq!(opts.preview(Action::Setup).unwrap(), "just ios-setup");
        opts.target = Target::QuestViewer;
        assert_eq!(
            opts.preview(Action::Setup).unwrap(),
            "just quest-viewer-setup"
        );
        assert_eq!(opts.preview(Action::Build).unwrap(), "just quest-viewer");
    }

    #[cfg(unix)]
    #[test]
    fn carry_fills_empty_disc_fields_from_imported_levels_and_keeps_typed_ones() {
        let imports = [
            Carry { game: CarryGame::Halo1, iso: "/disc/halo1.iso".into(), levels: 10 },
            Carry { game: CarryGame::Halo3, iso: "/disc/halo3.iso".into(), levels: 4 },
        ];
        let mut opts = Options {
            target: Target::Xbox,
            halo3: "/other/halo3.iso".into(),
            ..Default::default()
        };
        let done = opts.carry(Action::Install, &imports).unwrap();
        assert_eq!(opts.halo1, "/disc/halo1.iso");
        assert_eq!(opts.halo3, "/other/halo3.iso");
        assert_eq!(done.len(), 2);
        assert_eq!(
            opts.preview(Action::Install).unwrap(),
            "just xbox-install halo1=/disc/halo1.iso halo3=/other/halo3.iso"
        );
        // Carrying again changes nothing and says nothing new for Halo 1.
        assert_eq!(opts.carry(Action::Install, &imports).unwrap().len(), 1);
        assert!(opts.carry(Action::Run, &imports).is_err());
        let mut apple = Options { target: Target::Ios, external: true, ..Default::default() };
        assert!(apple.carry(Action::Build, &imports).is_err());
        assert!(apple.carry(Action::Data, &imports).is_ok());
        assert_eq!(apple.halo3, "/disc/halo3.iso");
        assert!(!Target::Ios.takes_simulator(Action::Install));
    }

    #[cfg(unix)]
    #[test]
    fn custom_maps_go_as_names_and_their_data_root_alone_or_beside_discs() {
        let mut opts = Options {
            target: Target::Ios,
            device: "UDID-A".into(),
            custom: vec!["courtyard".into()],
            custom_data: "/Users/me/h2 data".into(),
            ..Default::default()
        };
        assert_eq!(
            opts.preview(Action::Install).unwrap(),
            "just ios-install device=UDID-A custom=courtyard 'customdata=/Users/me/h2 data'"
        );
        // Beside retail content: the discs first, then the maps.
        opts.custom.push("arena_2".into());
        opts.mappack = "/discs/mappack.iso".into();
        opts.halo1 = "/discs/halo1.iso".into();
        assert_eq!(
            opts.preview(Action::Data).unwrap(),
            "just ios-data device=UDID-A mappack=/discs/mappack.iso halo1=/discs/halo1.iso 'custom=courtyard,arena_2' 'customdata=/Users/me/h2 data'"
        );
        opts.target = Target::Xbox;
        assert_eq!(
            opts.preview(Action::Build).unwrap(),
            "just xbox mappack=/discs/mappack.iso halo1=/discs/halo1.iso 'custom=courtyard,arena_2' 'customdata=/Users/me/h2 data'"
        );
        // A recipe that takes no content leaves them out.
        assert_eq!(opts.preview(Action::Run).unwrap(), "just xbox-run ip=UDID-A");
        // Names the recipe refuses, and a data root it cannot find.
        for bad in ["cache", "../courtyard", "a,b", ""] {
            opts.custom = vec![bad.into()];
            assert!(opts.preview(Action::Build).is_err(), "{bad:?}");
        }
        opts.custom = vec!["courtyard".into()];
        opts.custom_data = "relative/data".into();
        assert!(opts.preview(Action::Build).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn device_build_cancel_cleans_up_portal_files_when_a_script_cannot() {
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().unwrap();
        let script = fixture.path().join("just");
        std::fs::write(
            &script,
            "#!/bin/sh\nset -eu\ncd \"$_STUDIO_PORTAL_TMPDIR\"\ntouch netrc\necho ready\nexec sleep 30\n",
        ).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut job = DeviceBuild {
            program: Some(script),
            ..Default::default()
        };
        job.start(
            Options {
                target: Target::Xbox,
                ..Default::default()
            },
            Action::Debug,
        )
        .unwrap();
        let path = job.portal.as_ref().unwrap().path().to_owned();
        let deadline = Instant::now() + Duration::from_secs(5);
        while job.log.is_empty() && job.busy() {
            job.poll();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(path.join("netrc").is_file());
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        job.cancel().unwrap();
        while job.busy() {
            job.poll();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(job.state, State::Cancelled);
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_successful_apple_install_records_its_content_mode_for_data() {
        let run = |external: bool, program: &str| {
            let mut job = DeviceBuild { program: Some(program.into()), ..Default::default() };
            let options = Options { target: Target::Ios, device: "UDID-1".into(), external, ..Default::default() };
            job.start(options, Action::Install).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while job.busy() {
                job.poll();
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
            job
        };
        let job = run(true, "/usr/bin/true");
        assert_eq!(job.state, State::Succeeded);
        assert_eq!(job.installed_mode(Target::Ios, "UDID-1"), Some(ContentMode::External));
        assert_eq!(job.installed_mode(Target::Tvos, "UDID-1"), None);
        assert_eq!(job.installed_mode(Target::Ios, "other"), None);
        assert!(data_refusal(Target::Ios, job.installed_mode(Target::Ios, "UDID-1")).is_none());
        let job = run(false, "/usr/bin/true");
        assert_eq!(job.installed_mode(Target::Ios, "UDID-1"), Some(ContentMode::Bundled));
        // A failed install says nothing of what is on the device.
        let job = run(true, "/usr/bin/false");
        assert_eq!(job.state, State::Failed);
        assert_eq!(job.installed_mode(Target::Ios, "UDID-1"), None);
    }

    #[test]
    fn data_is_refused_for_a_bundled_or_unknown_app_and_names_the_mode() {
        assert!(data_refusal(Target::Ios, Some(ContentMode::External)).is_none());
        let bundled = data_refusal(Target::Ios, Some(ContentMode::Bundled)).unwrap();
        assert!(bundled.contains("ignores transferred files"), "{bundled}");
        assert!(bundled.contains("Install again with the maps selected"), "{bundled}");
        let unknown = data_refusal(Target::Tvos, None).unwrap();
        assert!(unknown.contains("Separate ISO"), "{unknown}");
        assert!(data_refusal(Target::Ios, None).unwrap().contains("ISO in Files"));
    }

    #[test]
    fn the_data_payload_sizes_the_disc_and_custom_maps_and_marks_unknown_parts() {
        let dir = std::env::temp_dir().join(format!("h2s-payload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("disc")).unwrap();
        std::fs::write(dir.join("disc/halo2.iso"), vec![0u8; 3000]).unwrap();
        std::fs::write(dir.join("pack.iso"), vec![0u8; 500]).unwrap();
        // The default disc, under the checkout, and the pack switched off.
        let mut options = Options { target: Target::Ios, mappack: "off".into(), ..Default::default() };
        let parts = payload(&options, Some(&dir), 0);
        assert_eq!(parts, [Part { label: "Halo 2 disc".into(), bytes: Some(3000) }]);
        assert_eq!(payload_total(&parts), (3000, true));
        // A named pack and two custom maps add their sizes; an auto-detected
        // pack or a level import has no size until the pack step runs.
        options.mappack = dir.join("pack.iso").display().to_string();
        options.custom = vec!["a".into(), "b".into()];
        let parts = payload(&options, Some(&dir), 700);
        assert_eq!(payload_total(&parts), (4200, true));
        assert_eq!(parts[2].label, "2 custom maps");
        options.mappack.clear();
        options.halo1 = "/h1.iso".into();
        let parts = payload(&options, Some(&dir), 700);
        assert_eq!(payload_total(&parts), (3700, false));
        // A disc that is not there is unknown, not zero.
        options.iso = "missing.iso".into();
        assert_eq!(payload(&options, Some(&dir), 0)[0].bytes, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn device_build_limits_a_line_at_a_character_boundary_and_removes_nul() {
        let mut log = VecDeque::new();
        append(&mut log, format!("\0{}", "æ".repeat(2048)));
        assert!(log[0].starts_with('�'));
        assert!(log[0].ends_with('…'));
        assert!(log[0].len() <= 2051);
    }
}
