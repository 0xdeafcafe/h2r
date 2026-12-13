//! A device operation runs a fixed root recipe in this checkout. The panel
//! and the local agent API share one child and a bounded tail of its output.
//! See docs/apps/studio/agent-api/agent-api-workspace.md.
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::app::jobs::ChildJob;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
            Action::Run | Action::Debug | Action::Reload => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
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
    pub external: bool,
    pub screen: String,
}

impl Options {
    fn arguments(&self, action: Action) -> Result<Vec<String>, String> {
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
            } else if self.target.apple() || self.target == Target::Xbox {
                option("mappack", &self.mappack)?;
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
            "Open Studio from the h2recomp checkout containing the root justfile.".into()
        })
}

fn recipe(root: &Path) -> Command {
    let mut cmd = Command::new("just");
    cmd.current_dir(root);
    // Finder launches don't source the user's shell profile. Keep any tool
    // selections on PATH first and add the standard Mac tool locations.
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
    cmd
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

    #[test]
    fn device_build_limits_a_line_at_a_character_boundary_and_removes_nul() {
        let mut log = VecDeque::new();
        append(&mut log, format!("\0{}", "æ".repeat(2048)));
        assert!(log[0].starts_with('�'));
        assert!(log[0].ends_with('…'));
        assert!(log[0].len() <= 2051);
    }
}
