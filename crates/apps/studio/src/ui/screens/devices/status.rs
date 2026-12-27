//! What the Devices screen knows about each device without running a job:
//! whether it is connected (the last look), what is on it (this session's
//! installs, the build output's time against the checkout's last commit),
//! and whether its tools are set up. Read as the page opens and after each
//! job, never every frame.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::device_build::{DeviceBuild, Target};
use crate::device_discovery::Found;
use crate::ui::kit::feedback::Level;

use super::plan::{PLATFORMS, product};

/// A tool a target's recipes need, as far as a quick look can tell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Prereq {
    /// Not looked at (tests, another OS).
    #[default]
    Unknown,
    Found(String),
    Missing(String),
}

/// The checkout's state the steps compare against, read on a schedule.
#[derive(Default)]
pub(super) struct Probe {
    /// The checkout's last commit: short hash and time.
    pub(super) head: Option<(String, SystemTime)>,
    pub(super) xcode: Prereq,
    pub(super) android: Prereq,
    /// Each target's build output and when it was last written.
    pub(super) built: [Option<SystemTime>; 5],
    at: Option<Instant>,
    /// The job last seen, so its end reads the state again.
    job: (u64, crate::device_build::State),
}

impl Probe {
    /// Read again when asked (`force`), when the job changed, or every few
    /// seconds for the build outputs.
    pub(super) fn refresh(&mut self, root: Option<&Path>, job: &DeviceBuild, force: bool) {
        let seen = (job.id, job.state);
        let stale = self.at.is_none_or(|t| t.elapsed() > Duration::from_secs(5));
        if !force && seen == self.job && !stale {
            return;
        }
        let whole = force || seen != self.job || self.at.is_none();
        self.job = seen;
        self.at = Some(Instant::now());
        let Some(root) = root else {
            return;
        };
        for (i, &target) in PLATFORMS.iter().enumerate() {
            self.built[i] = std::fs::metadata(root.join(product(target))).and_then(|m| m.modified()).ok();
        }
        // Tests never run git or xcode-select.
        if whole && !cfg!(test) {
            self.head = crate::device_build::head(root);
            self.xcode = xcode();
            self.android = android();
        }
    }

    pub(super) fn prereq(&self, target: Target) -> Option<&Prereq> {
        match target {
            Target::Ios | Target::Tvos => Some(&self.xcode),
            Target::Quest | Target::QuestViewer => Some(&self.android),
            Target::Xbox => None,
        }
    }

    pub(super) fn built(&self, target: Target) -> Option<SystemTime> {
        self.built[PLATFORMS.iter().position(|t| *t == target).unwrap_or(0)]
    }

    /// Whether `time` is older than the checkout's last commit.
    pub(super) fn behind(&self, time: SystemTime) -> bool {
        self.head.as_ref().is_some_and(|(_, head)| time < *head)
    }
}

/// Full Xcode, not only the command line tools: what `xcode-select -p`
/// points at.
fn xcode() -> Prereq {
    if host_shell::host() != host_shell::Host::Mac {
        return Prereq::Unknown;
    }
    let out = std::process::Command::new("xcode-select").arg("-p").output();
    match out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()) {
        Some(dir) if dir.contains(".app/Contents/Developer") => {
            let app = dir.split("/Contents/Developer").next().unwrap_or(&dir);
            let name = Path::new(app).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(dir.clone());
            Prereq::Found(format!("{name} found"))
        }
        Some(_) => Prereq::Missing("Only the command line tools: install Xcode".into()),
        None => Prereq::Missing("Xcode not found".into()),
    }
}

/// `adb` where the recipes look for it: the SDK under `ANDROID_HOME`, the
/// default SDK folder, or `PATH`.
fn android() -> Prereq {
    let mut dirs: Vec<PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|d| PathBuf::from(d).join("platform-tools"))
        .collect();
    if host_shell::host() == host_shell::Host::Windows {
        dirs.extend(std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Android").join("Sdk").join("platform-tools")));
    } else if let Some(home) = std::env::home_dir() {
        dirs.push(home.join("Library/Android/sdk/platform-tools"));
    }
    dirs.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    if host_shell::program::find("adb", &dirs, Path::is_file).is_some() {
        Prereq::Found("Android SDK found".into())
    } else {
        Prereq::Missing("Android SDK (adb) not found".into())
    }
}

/// How long ago `time` was, in a few words.
pub(super) fn ago(time: SystemTime) -> String {
    let s = SystemTime::now().duration_since(time).unwrap_or_default().as_secs();
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86_400),
    }
}

/// Whether a target's destination is there, as the last look saw it.
pub(super) struct Link {
    pub(super) words: String,
    pub(super) level: Option<Level>,
    /// A job can go to it now (or the look cannot tell).
    pub(super) ready: bool,
}

/// The connection of `target` from the last look; `typed` is the page's
/// destination for it.
pub(super) fn link(found: Option<&Found>, scanning: bool, target: Target, typed: &str) -> Link {
    let words = |w: &str, level, ready| Link { words: w.to_owned(), level, ready };
    match target {
        Target::Quest | Target::QuestViewer => {
            return match typed.trim() {
                "" => words("USB headset, not listed", None, true),
                serial => words(&format!("Headset {serial}"), None, true),
            };
        }
        Target::Xbox => {
            let console = found.and_then(|f| f.devices.iter().find(|d| d.target == Some(Target::Xbox)));
            return match (typed.trim(), console) {
                ("", Some(c)) => words(&format!("Console {}", c.name), Some(Level::Done), true),
                ("", None) => words("No console address", Some(Level::Warning), false),
                (ip, _) => words(&format!("Console {ip}"), Some(Level::Done), true),
            };
        }
        Target::Ios | Target::Tvos => {}
    }
    let Some(found) = found else {
        return if scanning { words("Looking…", None, false) } else { words("Not looked for", None, false) };
    };
    if !found.apple_listed {
        return words("Devices not listed", Some(Level::Warning), true);
    }
    let of: Vec<_> = found.devices.iter().filter(|d| d.target == Some(target) && !d.simulator).collect();
    let ready: Vec<_> = of.iter().filter(|d| d.unavailable.is_none()).collect();
    match (ready.as_slice(), of.first()) {
        ([one], _) => words(&format!("{}, {}", one.name, one.state), Some(Level::Done), true),
        ([], Some(d)) => {
            let why = d.unavailable.as_deref().unwrap_or("unavailable");
            let short = why.split([':', '.']).next().unwrap_or(why);
            words(&format!("{}, {}", d.name, short.to_lowercase()), Some(Level::Warning), false)
        }
        ([], None) => words("Not found", None, false),
        (many, _) => words(&format!("{} devices", many.len()), Some(Level::Done), true),
    }
}

/// A file or folder name with its long hex runs (content hashes) taken out,
/// and the runs taken: `kit-b352…d89.bps` reads `kit.bps`. The hashes go
/// to the tooltip.
pub(super) fn readable(name: &str) -> (String, Vec<String>) {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() <= 5 => (s, Some(e)),
        _ => (name, None),
    };
    let mut kept = Vec::new();
    let mut hashes = Vec::new();
    for part in stem.split(['-', '_']) {
        if part.len() >= 12 && part.bytes().all(|b| b.is_ascii_hexdigit()) {
            hashes.push(part.to_owned());
        } else if !part.is_empty() {
            kept.push(part);
        }
    }
    let mut out = if kept.is_empty() { stem.to_owned() } else { kept.join("-") };
    if !hashes.is_empty() && kept.is_empty() {
        out = format!("{}…", &stem[..8.min(stem.len())]);
    }
    if let Some(ext) = ext {
        out.push('.');
        out.push_str(ext);
    }
    (out, hashes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_leave_names_for_the_tooltip() {
        let hash = "b3522abaa4458e4057fbcc8f4dac356bc590e65098745d80263d567f990a3d89";
        let (name, taken) = readable(&format!("kit-{hash}.bps"));
        assert_eq!(name, "kit.bps");
        assert_eq!(taken, [hash]);
        assert_eq!(readable("spillway-5d1ef26e.ppf").0, "spillway-5d1ef26e.ppf");
        assert_eq!(readable("firefight-lockout").0, "firefight-lockout");
        assert_eq!(readable(hash).0, "b3522aba…");
    }

    #[test]
    fn a_device_says_whether_it_is_there() {
        use crate::device_discovery::Device;
        let phone = |unavailable: Option<&str>| Device {
            id: "UDID".into(),
            aliases: vec![],
            name: "Pocket".into(),
            target: Some(Target::Ios),
            kind: "iPhone".into(),
            os: "18.0".into(),
            state: "connected".into(),
            simulator: false,
            unavailable: unavailable.map(str::to_owned),
        };
        let mut found = Found { apple_listed: true, ..Default::default() };
        assert_eq!(link(Some(&found), false, Target::Ios, "").words, "Not found");
        found.devices.push(phone(None));
        let l = link(Some(&found), false, Target::Ios, "");
        assert_eq!((l.words.as_str(), l.ready), ("Pocket, connected", true));
        found.devices[0] = phone(Some("Not paired: trust this Mac on the device, then Refresh"));
        let l = link(Some(&found), false, Target::Ios, "");
        assert_eq!((l.words.as_str(), l.ready), ("Pocket, not paired", false));
        assert!(!link(None, false, Target::Xbox, "").ready);
        assert!(link(None, false, Target::Xbox, "10.0.0.2").ready);
        assert_eq!(ago(SystemTime::now() - Duration::from_secs(7200)), "2 h ago");
    }
}
