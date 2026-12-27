//! What is asked of a device, and what a step would run: the device picked,
//! the discs and maps that go, the recipe each step starts, and the step to
//! take next (docs/apps/studio/design/devices.md, "The steps").

use std::path::PathBuf;

use super::content::{Chip, source_chip};
use super::signing::Signing;
use super::status::{self, Prereq};
use crate::app::App;
use crate::device_build::{self, Action, ContentMode, Options, State, Target};
use crate::device_discovery::{self, Destination, Slot};
use crate::ui::kit::feedback::Level;

pub(super) const PLATFORMS: [Target; 5] = [
    Target::Ios,
    Target::Tvos,
    Target::Quest,
    Target::QuestViewer,
    Target::Xbox,
];
pub(super) const LABELS: [&str; 5] = ["iPhone & iPad", "Apple TV", "Quest", "Quest viewer", "Xbox"];
pub(super) const DETAILS: [&str; 5] = ["iOS and iPadOS", "tvOS", "The game in the headset", "Plays what a Mac sends it", "A console in Developer Mode"];

/// A step of the flow, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Setup,
    Content,
    Build,
    Install,
    Run,
}

pub(super) const STEPS: [Step; 5] = [Step::Setup, Step::Content, Step::Build, Step::Install, Step::Run];
/// The secondary actions under **More**.
pub(super) const TOOLS: [Action; 3] = [Action::Debug, Action::Data, Action::Reload];

impl Step {
    pub(super) fn title(self) -> &'static str {
        match self {
            Step::Setup => "Setup",
            Step::Content => "Content",
            Step::Build => "Build",
            Step::Install => "Install",
            Step::Run => "Run",
        }
    }

    /// The recipe the step's button runs; Content runs none.
    pub(super) fn action(self) -> Option<Action> {
        match self {
            Step::Setup => Some(Action::Setup),
            Step::Content => None,
            Step::Build => Some(Action::Build),
            Step::Install => Some(Action::Install),
            Step::Run => Some(Action::Run),
        }
    }

    /// It as the thing to do next.
    pub(super) fn next_words(self) -> &'static str {
        match self {
            Step::Setup => "set up the tools",
            Step::Content => "choose the Halo 2 disc",
            Step::Build => "build it",
            Step::Install => "install it",
            Step::Run => "launch it",
        }
    }
}

/// What is chosen on the page.
#[derive(Default)]
pub(super) struct Choices {
    pub(super) platform: usize,
    // The viewer and the local game use the same Quest. Never carry a
    // destination over from another kind of hardware.
    pub(super) devices: [String; 4],
    /// An Apple destination typed rather than picked from the look.
    pub(super) manual: [bool; 4],
    pub(super) external: bool,
    pub(super) iso: String,
    pub(super) mappack: String,
    pub(super) halo1: String,
    pub(super) halo3: String,
    // Custom map package names picked from the last look (`custom=`).
    pub(super) custom: Vec<String>,
    pub(super) signing: Signing,
    pub(super) screen: String,
    pub(super) checkout: Option<Result<PathBuf, String>>,
    pub(super) error: Option<String>,
    /// How the app on the destination was built, as chosen here for Data
    /// when this ick did not install it (`None`: not chosen).
    pub(super) installed: Option<ContentMode>,
    /// What the last Data job started here sent, in words.
    pub(super) staged: Option<String>,
    pub(super) probe: status::Probe,
}

/// A job as a step would start it: its options, the command it previews,
/// why it cannot start now, and for an Apple Data job what it sends.
pub(super) struct Plan {
    pub(super) options: Options,
    pub(super) command: Result<String, String>,
    pub(super) reason: Option<String>,
    /// The total Data sends, and the whole line.
    pub(super) sends: Option<(String, String)>,
    /// A custom map pick the look does not offer stopped it.
    pub(super) custom_refused: bool,
}

impl Choices {
    pub(super) fn select(&mut self, target: Target) {
        self.platform = PLATFORMS.iter().position(|&t| t == target).expect("target is listed");
        self.installed = None;
        self.error = None;
    }

    pub(super) fn target(&self) -> Target {
        PLATFORMS[self.platform]
    }

    /// The value of source `slot`: a path, or blank.
    pub(super) fn source(&mut self, slot: Slot) -> &mut String {
        match slot {
            Slot::Halo2 => &mut self.iso,
            Slot::MapPack => &mut self.mappack,
            Slot::Halo1 => &mut self.halo1,
            Slot::Halo3 => &mut self.halo3,
        }
    }

    pub(super) fn root(&self) -> Option<PathBuf> {
        match &self.checkout {
            Some(Ok(root)) => Some(root.clone()),
            _ => None,
        }
    }

    pub(super) fn slot(target: Target) -> usize {
        match target {
            Target::Ios => 0,
            Target::Tvos => 1,
            Target::Quest | Target::QuestViewer => 2,
            Target::Xbox => 3,
        }
    }

    pub(super) fn device_slot(&self) -> usize {
        Self::slot(self.target())
    }

    pub(super) fn options(&self, action: Action) -> Options {
        let target = self.target();
        Options {
            target,
            device: self.devices[self.device_slot()].clone(),
            iso: self.iso.clone(),
            mappack: self.mappack.clone(),
            halo1: self.halo1.clone(),
            halo3: self.halo3.clone(),
            custom: self.custom.clone(),
            // Filled from the last look when the job is checked (`plan`).
            custom_data: String::new(),
            team: self.signing.team(target),
            signing_dir: self.signing.xbox_folder.clone(),
            screen: self.screen.clone(),
            external: self.external && target.apple() && matches!(action, Action::Build | Action::Install),
        }
    }

    /// The destination as the recipe gets it: the last look's device for a
    /// blank or named pick (`device_discovery::destination`), else as typed.
    pub(super) fn destination_id(&self, app: &App) -> String {
        let typed = &self.devices[self.device_slot()];
        match device_discovery::destination(app.device_build.scan.found.as_ref(), self.target(), typed) {
            Ok(Destination::Device(id)) => id,
            _ => typed.trim().to_owned(),
        }
    }

    /// How the Apple app on the destination carries its content: what this
    /// ick installed there, else the choice made on the page. The flag
    /// is true when it comes from an install.
    pub(super) fn installed_mode(&self, app: &App) -> (Option<ContentMode>, bool) {
        match app.device_build.installed_mode(self.target(), &self.destination_id(app)) {
            Some(mode) => (Some(mode), true),
            None => (self.installed, false),
        }
    }

    pub(super) fn link(&self, app: &App, target: Target) -> status::Link {
        let scan = &app.device_build.scan;
        status::link(scan.found.as_ref(), scan.scanning(), target, &self.devices[Self::slot(target)])
    }

    /// Whether a commit recorded with a job is the checkout's last one (or
    /// either is not known).
    pub(super) fn current(&self, commit: Option<&String>) -> bool {
        match (commit, &self.probe.head) {
            (Some(c), Some((head, _))) => c == head,
            _ => true,
        }
    }

    /// What is on `target`, in a few words: this session's install, else
    /// the build output's age.
    pub(super) fn on_it(&self, app: &App, target: Target) -> (String, Option<Level>) {
        if let Some(done) = app.device_build.done(target, Action::Install) {
            let mut words = format!("Installed {}", status::ago(done.at));
            if let Some(commit) = &done.commit {
                words.push_str(&format!(" from {commit}"));
            }
            return if self.current(done.commit.as_ref()) {
                (words, Some(Level::Done))
            } else {
                (format!("{words}, behind the checkout"), Some(Level::Warning))
            };
        }
        match self.probe.built(target) {
            Some(t) if self.probe.behind(t) => (format!("Built {}, older than the checkout", status::ago(t)), Some(Level::Warning)),
            Some(t) => (format!("Built {}", status::ago(t)), None),
            None => ("Not built".into(), None),
        }
    }

    /// The step to take next on `target`, and whether it cannot be taken
    /// yet (the device is not there).
    pub(super) fn next_step(&self, app: &App, target: Target) -> (Option<Step>, bool) {
        if target.supports_setup() && matches!(self.probe.prereq(target), Some(Prereq::Missing(_))) {
            return (Some(Step::Setup), false);
        }
        if !self.content_words(target).2 {
            return (Some(Step::Content), false);
        }
        let ready = self.link(app, target).ready;
        if let Some(done) = app.device_build.done(target, Action::Install)
            && self.current(done.commit.as_ref())
        {
            return (Some(Step::Run), !ready);
        }
        if ready {
            return (Some(Step::Install), false);
        }
        match self.probe.built(target) {
            Some(t) if !self.probe.behind(t) => (Some(Step::Install), true),
            _ => (Some(Step::Build), false),
        }
    }

    /// `action` on the selected device, checked the way the recipe will
    /// check it.
    pub(super) fn plan(&self, app: &App, action: Action) -> Plan {
        let target = self.target();
        let mut options = self.options(action);
        let found = app.device_build.scan.found.as_ref();
        // Data to an Apple app: what it sends, and whether the app reads it.
        let mut data_refused = None;
        let mut sends = None;
        if target.apple() && action == Action::Data {
            let custom_bytes = found.map_or(0, |f| {
                f.content
                    .iter()
                    .filter_map(|c| c.custom.as_ref())
                    .filter(|c| options.custom.contains(&c.name))
                    .map(|c| c.bytes())
                    .sum()
            });
            let root = self.root();
            let parts = device_build::payload(&options, root.as_deref(), custom_bytes);
            let (line, total) = payload_words(&parts);
            sends = Some((total, line));
            data_refused = device_build::data_refusal(target, self.installed_mode(app).0);
        }
        // Check the destination against the last lookup, as the recipe will:
        // a blank one takes the single available device by its UDID, a
        // stale pick is refused with why (device_discovery::destination).
        let destination = if matches!(action, Action::Build | Action::Setup) {
            Ok(())
        } else {
            device_discovery::destination(found, target, &options.device).map(|pick| {
                if let Destination::Device(id) = pick {
                    options.device = id;
                }
            })
        };
        // Custom maps go by name with the data root of the last look; a pick
        // the look no longer lists, or lists as stale, is refused with why
        // (device_discovery::custom_picks). A recipe without content and a
        // Separate ISO build carry none.
        let custom = if target.takes_iso(action) && !options.external {
            device_discovery::custom_picks(found, &options.custom).map(|data| {
                if let Some(data) = data {
                    options.custom_data = data.display().to_string();
                }
            })
        } else {
            options.custom.clear();
            Ok(())
        };
        let command = options.preview(action);
        let busy = app.device_build.busy().then_some("A device job is running. Wait for it to finish or cancel it.");
        let reason = match &self.checkout {
            Some(Err(why)) => Some(why.as_str()),
            _ => busy
                .or_else(|| self.signing.problem(target, action))
                .or_else(|| destination.as_ref().err().map(String::as_str))
                .or(data_refused.as_deref())
                .or_else(|| custom.as_ref().err().map(String::as_str))
                .or_else(|| command.as_ref().err().map(String::as_str)),
        }
        .map(str::to_owned);
        Plan { options, command, reason, sends, custom_refused: custom.is_err() }
    }

    /// The sources going and the packaging, or what is missing, and whether
    /// a build could start with it.
    pub(super) fn content_words(&self, target: Target) -> (String, Option<Level>, bool) {
        if !target.takes_iso(Action::Build) {
            return ("No disc: it plays what this Mac sends".into(), None, true);
        }
        let root = self.root();
        if !source_chip(Slot::Halo2, &self.iso, root.as_deref()).ok {
            return ("The Halo 2 disc is missing".into(), Some(Level::Error), false);
        }
        let mut parts = vec!["Halo 2".to_owned()];
        let external = target.apple() && self.external;
        if !external {
            let pack: Chip = source_chip(Slot::MapPack, &self.mappack, root.as_deref());
            if pack.ok && pack.words != "Off" && !pack.words.ends_with("None found") {
                parts.push("Map Pack".into());
            }
            for (path, words) in [(&self.halo1, "Halo 1"), (&self.halo3, "Halo 3")] {
                if !path.trim().is_empty() {
                    parts.push(words.into());
                }
            }
            match self.custom.len() {
                0 => {}
                1 => parts.push("1 custom map".into()),
                n => parts.push(format!("{n} custom maps")),
            }
        }
        if target.apple() {
            parts.push(if external { device_build::external_words(target).into() } else { "Bundled".into() });
        }
        (parts.join(", "), None, true)
    }

    /// How the job of `action` on the selected device goes, while it runs or
    /// where it did not end well.
    pub(super) fn job_words(&self, app: &App, action: Action) -> Option<(String, Option<Level>)> {
        let job = &app.device_build;
        if job.target != self.target() || job.action != Some(action) {
            return None;
        }
        let elapsed = clock(job.elapsed_s());
        match job.state {
            State::Running => Some((format!("Running for {elapsed}"), Some(Level::Info))),
            State::Cancelling => Some(("Stopping".into(), Some(Level::Warning))),
            State::Failed => Some((format!("Failed after {elapsed}. See the log"), Some(Level::Error))),
            State::Cancelled => Some(("Stopped".into(), None)),
            State::Succeeded | State::Idle => None,
        }
    }

    /// How `step` stands on the selected device: its job's state while it
    /// runs or after it failed, else what the page knows.
    pub(super) fn step_words(&self, app: &App, step: Step) -> (String, Option<Level>) {
        if let Some(words) = step.action().and_then(|a| self.job_words(app, a)) {
            return words;
        }
        let target = self.target();
        let job = &app.device_build;
        match step {
            Step::Setup => match self.probe.prereq(target) {
                None => ("Nothing to install. It is set up on the console".into(), None),
                Some(Prereq::Found(w)) => (w.clone(), Some(Level::Done)),
                Some(Prereq::Missing(w)) => (w.clone(), Some(Level::Warning)),
                Some(Prereq::Unknown) => match job.done(target, Action::Setup) {
                    Some(d) => (format!("Set up {}", status::ago(d.at)), Some(Level::Done)),
                    None => ("Not checked".into(), None),
                },
            },
            Step::Content => {
                let (words, level, _) = self.content_words(target);
                (words, level)
            }
            Step::Build => match self.probe.built(target) {
                Some(t) if self.probe.behind(t) => {
                    let head = self.probe.head.as_ref().map_or("the checkout", |(h, _)| h.as_str());
                    (format!("Built {}, older than {head}", status::ago(t)), Some(Level::Warning))
                }
                Some(t) => (format!("Built {}", status::ago(t)), Some(Level::Done)),
                None => ("Not built".into(), None),
            },
            Step::Install => match job.done(target, Action::Install) {
                Some(_) => self.on_it(app, target),
                None => ("Not installed from ick".into(), None),
            },
            Step::Run => match job.done(target, Action::Run) {
                Some(d) => (format!("Launched {}", status::ago(d.at)), Some(Level::Done)),
                None => ("Launches the app that is installed".into(), None),
            },
        }
    }
}

/// Seconds as a clock says them.
pub(super) fn clock(seconds: f64) -> String {
    let s = seconds as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The verb of `action`'s button on `target`.
pub(super) fn start_label(target: Target, action: Action, options: &Options) -> &'static str {
    let apple = target.apple();
    match action {
        Action::Setup if apple => "Set up Xcode tools",
        Action::Setup => "Set up Android tools",
        Action::Build if apple && !options.team.is_empty() => "Build signed app",
        Action::Build if apple => "Build unsigned app",
        Action::Build if target == Target::Xbox => "Build signed MSIX",
        Action::Build => "Build APK",
        Action::Install => "Build, install and launch",
        Action::Run => "Launch installed app",
        Action::Debug if apple => "Launch with console",
        Action::Debug if target == Target::Xbox => "Read Xbox diagnostics",
        Action::Debug => "Read device logs",
        Action::Data if target == Target::Quest => "Transfer Quest pack",
        Action::Data => "Transfer disc images",
        Action::Reload => "Reload screen",
    }
}

// Relative to the checkout used by scripts/device.sh. The most recent
// job owns this target, even after the next form switches to another one.
pub(super) fn product(target: Target) -> PathBuf {
    let path = match target {
        Target::Xbox => {
            return std::env::var_os("H2_XBOX_OUT")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("ship/platform/xbox/build"))
                .join("h2recomp.msix");
        }
        Target::Ios => "ship/platform/ios/DerivedData/Build/Products/Release-iphoneos/H2iOS.app",
        Target::Tvos => "ship/platform/tvos/DerivedData/Build/Products/Release-appletvos/H2TV.app",
        Target::Quest => "ship/platform/quest/app/build/native/h2quest-game.apk",
        Target::QuestViewer => "ship/platform/quest/app/build/manual/h2quest.apk",
    };
    PathBuf::from(path)
}

/// What a Data transfer sends, in words, and its total: each part with its
/// size, and "at least" when a part's size is known only after packing.
pub(super) fn payload_words(parts: &[device_build::Part]) -> (String, String) {
    use crate::device_discovery::size_words;
    let (bytes, whole) = device_build::payload_total(parts);
    let each = parts
        .iter()
        .map(|p| match p.bytes {
            Some(b) => format!("{} {}", p.label, size_words(b)),
            None => format!("{}, size after packing", p.label),
        })
        .collect::<Vec<_>>()
        .join("; ");
    let total = if whole { size_words(bytes) } else { format!("at least {}", size_words(bytes)) };
    (format!("Sends {total}: {each}"), total)
}

/// The note after a Data job to an Apple app: the files are staged in the
/// app's Incoming folder, which is not the app accepting them.
pub(super) fn staged_line(sent: Option<&str>) -> String {
    let sent = sent.map(|s| format!(" ({s})")).unwrap_or_default();
    format!(
        "Staged on the device{sent}. Not accepted yet: the app checks the files when it next opens. Choose Run, then look for the maps in the game. Debug shows what the app says."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_build_choices_keep_each_destination_and_only_send_visible_options() {
        let mut panel = Choices {
            devices: [
                "tablet".into(),
                "tv".into(),
                "usb".into(),
                "192.168.1.23".into(),
            ],
            iso: "game.iso".into(),
            mappack: "extra.iso".into(),
            screen: "content/ui/screens/skulls.yaml".into(),
            ..Default::default()
        };
        for (platform, expected) in [
            "just ios-install device=tablet iso=game.iso mappack=extra.iso",
            "just tvos-install device=tv iso=game.iso mappack=extra.iso",
            "just quest-install device=usb iso=game.iso mappack=extra.iso",
            "just quest-viewer-install device=usb",
            "just xbox-install ip=192.168.1.23 iso=game.iso mappack=extra.iso",
        ]
        .into_iter()
        .enumerate()
        {
            panel.platform = platform;
            assert_eq!(panel.options(Action::Install).preview(Action::Install).unwrap(), expected);
        }
        panel.platform = 0;
        assert_eq!(panel.options(Action::Debug).preview(Action::Debug).unwrap(), "just ios-debug device=tablet");
        assert_eq!(panel.options(Action::Build).preview(Action::Build).unwrap(), "just ios iso=game.iso mappack=extra.iso");
        panel.external = true;
        assert_eq!(
            panel.options(Action::Install).preview(Action::Install).unwrap(),
            "just ios-install device=tablet iso=game.iso maps=external"
        );
        // Data never sends maps=external: it is what feeds such a build.
        assert_eq!(
            panel.options(Action::Data).preview(Action::Data).unwrap(),
            "just ios-data device=tablet iso=game.iso mappack=extra.iso"
        );
        panel.platform = 2;
        assert_eq!(panel.options(Action::Data).preview(Action::Data).unwrap(), "just quest-data device=usb");
        assert!(panel.options(Action::Reload).preview(Action::Reload).is_err());
        for (platform, recipe) in [
            (0, "ios-reload device=tablet"),
            (1, "tvos-reload device=tv"),
            (4, "xbox-reload ip=192.168.1.23"),
        ] {
            panel.platform = platform;
            assert_eq!(
                panel.options(Action::Reload).preview(Action::Reload).unwrap(),
                format!("just {recipe} screen=content/ui/screens/skulls.yaml")
            );
        }
    }

    /// The rail says what is on each device: an install from here this
    /// session with its commit, current or behind the checkout.
    #[test]
    fn an_install_from_here_is_what_the_device_holds() {
        let mut app = App::new();
        let mut panel = Choices::default();
        panel.probe.head = Some(("abc1234".into(), std::time::SystemTime::now()));
        assert_eq!(panel.on_it(&app, Target::Ios).0, "Not built");
        let done = |commit: &str| device_build::Done { at: std::time::SystemTime::now(), commit: Some(commit.into()), device: String::new() };
        app.device_build.record_done(Target::Ios, Action::Install, done("abc1234"));
        let (words, tone) = panel.on_it(&app, Target::Ios);
        assert_eq!((words.as_str(), tone), ("Installed just now from abc1234", Some(Level::Done)));
        app.device_build.record_done(Target::Ios, Action::Install, done("0ld0ld0"));
        assert!(panel.on_it(&app, Target::Ios).0.ends_with("behind the checkout"));
        // The disc comes first: with no Halo 2 disc, Content is next.
        app.device_build.record_done(Target::Ios, Action::Install, done("abc1234"));
        assert_eq!(panel.next_step(&app, Target::Ios).0, Some(Step::Content));
    }

    #[test]
    fn a_data_job_to_an_apple_app_reports_staged_files_not_acceptance() {
        let line = staged_line(Some("4.2 GB"));
        assert!(line.starts_with("Staged on the device (4.2 GB)."), "{line}");
        assert!(line.contains("Not accepted yet"), "{line}");
        let parts = [
            device_build::Part { label: "Halo 2 disc".into(), bytes: Some(4_200_000_000) },
            device_build::Part { label: "Map Pack, if found".into(), bytes: None },
        ];
        let (words, total) = payload_words(&parts);
        assert_eq!(total, "at least 4.2 GB");
        assert_eq!(words, "Sends at least 4.2 GB: Halo 2 disc 4.2 GB; Map Pack, if found, size after packing");
    }
}
