//! The Devices page: the device list at the left ([`rail`]) and, for the
//! device picked, one flow of steps that say their state: Setup, Content,
//! Build, Install, Run. Each step is a row with its state, its one button
//! (the next step's is the primary) and a fold for its details, the exact
//! command and the job's log. Debug, Data and Reload are rows under
//! **More**. The job belongs to App, so changing pages or devices never
//! interrupts it; the footer's activity shows it too. See
//! docs/apps/studio/home.md#device-builds.
//!
//! ```text
//!  Devices          [Refresh] │ iPhone & iPad   iOS · iPadOS · builds H2iOS.app
//!  ────────────────────────── │ Destination [Pocket · iPhone 18.0 ▾] Enter manually  (Pocket · connected)
//!   Apple                     │  Steps ─────────────────────────────────────────────
//! ▌[▭] iPhone & iPad ● Install│  ▸ ✓ Setup                            Xcode.app found  [Set up Xcode tools]
//!      Pocket · Built 2 h ago │  ▾ ◎ Content            Halo 2 · Map Pack · Bundled
//!  [▭] Apple TV         Build │      Halo 2  [disc/halo2.iso        ] (Default · 4.2 GB) Choose… Clear
//!      Not found · Not built  │  ▸ ▣ Build                 Built 2 h ago  [Build unsigned app]
//!   Meta Quest                │  ▸ ⛁ Install  Next          Not installed from ick  [Build, install and launch]
//!   …                         │  ▸ ▶ Run                                   [Launch installed app]
//!                             │  More ──────────────────────────────────────────────
//!                             │  ▸ ⌨ Debug             Launch with console  [Launch with console]
//! ```
mod art;
mod content;
mod rail;
mod signing;
mod status;

use std::collections::HashSet;
use std::path::PathBuf;

use dear_imgui_rs::{StyleVar, Ui, WindowFlags};

use crate::app::App;
use crate::device_build::{self, Action, ContentMode, Options, State, Target};
use crate::device_discovery::{self, Destination};
use crate::theme::{self, Fonts, icon};
use crate::ui::controls::drawer;
use crate::ui::{console, controls, states, toast};

use status::Prereq;

const PLATFORMS: [Target; 5] = [
    Target::Ios,
    Target::Tvos,
    Target::Quest,
    Target::QuestViewer,
    Target::Xbox,
];
const LABELS: [&str; 5] = ["iPhone & iPad", "Apple TV", "Quest", "Quest viewer", "Xbox"];
const DETAILS: [&str; 5] = ["iOS · iPadOS", "tvOS", "Standalone", "Stream from Mac", "Developer Mode"];

/// A step of the flow, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Setup,
    Content,
    Build,
    Install,
    Run,
}

const STEPS: [Step; 5] = [Step::Setup, Step::Content, Step::Build, Step::Install, Step::Run];
/// The secondary actions under **More**.
const TOOLS: [Action; 3] = [Action::Debug, Action::Data, Action::Reload];

impl Step {
    fn title(self) -> &'static str {
        match self {
            Step::Setup => "Setup",
            Step::Content => "Content",
            Step::Build => "Build",
            Step::Install => "Install",
            Step::Run => "Run",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Step::Setup => icon::COG,
            Step::Content => icon::DISC,
            Step::Build => icon::BOX,
            Step::Install => icon::DRIVE,
            Step::Run => icon::PLAY,
        }
    }

    /// The recipe the step's button runs; Content runs none.
    fn action(self) -> Option<Action> {
        match self {
            Step::Setup => Some(Action::Setup),
            Step::Content => None,
            Step::Build => Some(Action::Build),
            Step::Install => Some(Action::Install),
            Step::Run => Some(Action::Run),
        }
    }

    /// The rail's word for it as the next step.
    fn next_words(self) -> &'static str {
        match self {
            Step::Setup => "Set up",
            Step::Content => "Add content",
            Step::Build => "Build",
            Step::Install => "Install",
            Step::Run => "Run",
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    platform: usize,
    // The viewer and the local game use the same Quest. Never carry a
    // destination over from another kind of hardware.
    devices: [String; 4],
    /// An Apple destination typed rather than picked from the look.
    manual: [bool; 4],
    external: bool,
    iso: String,
    mappack: String,
    halo1: String,
    halo3: String,
    // Custom map package names picked from the last look (`custom=`).
    custom: Vec<String>,
    signing: signing::Signing,
    screen: String,
    checkout: Option<Result<PathBuf, String>>,
    error: Option<String>,
    /// How the app on the destination was built, as chosen here for Data
    /// when this Studio did not install it (`None`: not chosen).
    installed: Option<ContentMode>,
    /// What the last Data job started here sent, in words.
    staged: Option<String>,
    /// Each step's fold as the owner left it; `None` follows the default
    /// (open while it runs, failed, or is the next step and needs a look).
    open: [Option<bool>; 5],
    /// The same for the rows under More.
    tools_open: [Option<bool>; 3],
    /// The detected content groups unfolded.
    groups_open: HashSet<String>,
    probe: status::Probe,
    /// Read the probe again at the next frame (the page opened).
    fresh: bool,
}

/// A job as a step would start it: its options, the command it previews,
/// why it cannot start now, and for an Apple Data job what it sends.
struct Plan {
    options: Options,
    command: Result<String, String>,
    reason: Option<String>,
    /// The total Data sends, and the whole line.
    sends: Option<(String, String)>,
    /// A custom map pick the look does not offer stopped it.
    custom_refused: bool,
}

/// What the rail says of a device.
struct DeviceState {
    link: status::Link,
    on_it: String,
    next: String,
    blocked: bool,
}

impl Panel {
    pub(super) fn open(&mut self) {
        self.checkout = Some(device_build::checkout());
        self.error = None;
        self.fresh = true;
    }

    /// Read the checkout once when the page shows first (an open from
    /// `shell.open {page: "devices"}` has not read it).
    pub(super) fn open_once(&mut self) {
        if self.checkout.is_none() {
            self.open();
        }
    }

    pub(super) fn select(&mut self, target: Target) {
        self.platform = PLATFORMS.iter().position(|&t| t == target).expect("target is listed");
        self.installed = None;
        self.error = None;
    }

    fn target(&self) -> Target {
        PLATFORMS[self.platform]
    }

    fn root(&self) -> Option<PathBuf> {
        match &self.checkout {
            Some(Ok(root)) => Some(root.clone()),
            _ => None,
        }
    }

    fn slot(target: Target) -> usize {
        match target {
            Target::Ios => 0,
            Target::Tvos => 1,
            Target::Quest | Target::QuestViewer => 2,
            Target::Xbox => 3,
        }
    }

    fn device_slot(&self) -> usize {
        Self::slot(self.target())
    }

    fn options(&self, action: Action) -> Options {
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
    fn destination_id(&self, app: &App) -> String {
        let typed = &self.devices[self.device_slot()];
        match device_discovery::destination(app.device_build.scan.found.as_ref(), self.target(), typed) {
            Ok(Destination::Device(id)) => id,
            _ => typed.trim().to_owned(),
        }
    }

    /// How the Apple app on the destination carries its content: what this
    /// Studio installed there, else the choice made on the page. The flag
    /// is true when it comes from an install.
    fn installed_mode(&self, app: &App) -> (Option<ContentMode>, bool) {
        match app.device_build.installed_mode(self.target(), &self.destination_id(app)) {
            Some(mode) => (Some(mode), true),
            None => (self.installed, false),
        }
    }

    fn link(&self, app: &App, target: Target) -> status::Link {
        let scan = &app.device_build.scan;
        status::link(scan.found.as_ref(), scan.scanning(), target, &self.devices[Self::slot(target)])
    }

    /// Whether a commit recorded with a job is the checkout's last one (or
    /// either is not known).
    fn current(&self, commit: Option<&String>) -> bool {
        match (commit, &self.probe.head) {
            (Some(c), Some((head, _))) => c == head,
            _ => true,
        }
    }

    /// What is on `target`, in a few words: this session's install, else
    /// the build output's age.
    fn on_it(&self, app: &App, target: Target) -> (String, [f32; 4]) {
        if let Some(done) = app.device_build.done(target, Action::Install) {
            let mut words = format!("Installed {}", status::ago(done.at));
            if let Some(commit) = &done.commit {
                words.push_str(&format!(" · {commit}"));
            }
            return if self.current(done.commit.as_ref()) {
                (words, theme::OK)
            } else {
                (format!("{words} · behind"), theme::WARN)
            };
        }
        match self.probe.built(target) {
            Some(t) if self.probe.behind(t) => (format!("Built {} · older than the checkout", status::ago(t)), theme::WARN),
            Some(t) => (format!("Built {}", status::ago(t)), theme::DIM),
            None => ("Not built".into(), theme::DIM),
        }
    }

    /// The step to take next on `target`, and whether it cannot be taken
    /// yet (the device is not there).
    fn next_step(&self, app: &App, target: Target) -> (Option<Step>, bool) {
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

    fn device_state(&self, app: &App, target: Target) -> DeviceState {
        let (next, blocked) = self.next_step(app, target);
        DeviceState {
            link: self.link(app, target),
            on_it: self.on_it(app, target).0,
            next: next.map(|s| s.next_words().to_owned()).unwrap_or_default(),
            blocked,
        }
    }

    /// `action` on the selected device, checked the way the recipe will
    /// check it.
    fn plan(&self, app: &App, action: Action) -> Plan {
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

    /// The page under its head; `refresh`: the head's Refresh was pressed.
    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, dialogs: bool, refresh: bool) {
        app.device_build.scan.poll();
        self.signing.tick();
        // The first look starts when the page opens; tests never run xcrun.
        if !cfg!(test)
            && !app.device_build.busy()
            && app.device_build.scan.found.is_none()
            && !app.device_build.scan.scanning()
        {
            device_discovery::refresh(app);
        }
        let root = self.root();
        let fresh = std::mem::take(&mut self.fresh);
        self.probe.refresh(root.as_deref(), &app.device_build, fresh);
        let width = ui.content_region_avail()[0];
        let rail_w = if width < 640.0 { (width * 0.4).floor() } else { (width * 0.24).clamp(250.0, 330.0).floor() };
        let mut pick = None;
        theme::panel_pane(ui, "##device-rail", rail_w, WindowFlags::empty(), || {
            pick = self.rail(ui, app, fonts);
        });
        drawer::beside(ui);
        theme::panel_pane(ui, "##device-flow", 0.0, WindowFlags::ALWAYS_VERTICAL_SCROLLBAR, || {
            self.flow(ui, app, fonts, dialogs);
        });
        if let Some(i) = pick
            && i != self.platform
        {
            self.select(PLATFORMS[i]);
        }
        if refresh {
            device_discovery::refresh(app);
            self.fresh = true;
        }
        self.signing.android_dialog(ui);
    }

    fn flow(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, dialogs: bool) {
        let target = self.target();
        self.facts(ui, app);
        if let Some(Err(why)) = &self.checkout {
            states::failed(ui, "No checkout", why);
        }
        if let Some(why) = &self.error {
            states::failed(ui, "Device command failed", why);
        }
        self.destination(ui, app, target);
        theme::section_gap(ui);
        let (next, blocked) = self.next_step(app, target);
        drawer::section_note(
            ui,
            "Steps",
            None,
            &match next {
                Some(step) if blocked => format!("Next: {} once the device is there", step.title()),
                Some(step) => format!("Next: {}", step.title()),
                None => String::new(),
            },
        );
        for (i, step) in STEPS.into_iter().enumerate() {
            self.step_row(ui, app, fonts, i, step, next, dialogs);
        }
        let tools: Vec<(usize, Action)> = TOOLS
            .into_iter()
            .enumerate()
            .filter(|(_, a)| match a {
                Action::Data => target.supports_data(),
                Action::Reload => target.supports_reload(),
                _ => true,
            })
            .collect();
        theme::section_gap(ui);
        drawer::section_note(ui, "More", None, "");
        for (i, action) in tools {
            self.tool_row(ui, app, fonts, i, action, dialogs);
        }
    }

    /// The page's head (`controls::page_head`): the mark, **Devices**, the
    /// device picked, and Refresh. Whether Refresh was pressed.
    pub(in crate::ui) fn head(&self, ui: &Ui, app: &App) -> bool {
        let scanning = app.device_build.scan.scanning();
        let acts = [drawer::Act::button("Refresh", "device-refresh", theme::ButtonKind::Ghost)
            .off(scanning.then_some("Looking for devices"))
            .tip("Look again for paired devices, consoles and game content")];
        let right = controls::page_head::acts_width(ui, &acts);
        let mut band = controls::page_head(ui, (theme::icon::MONITOR_SMARTPHONE, theme::DIM), "Devices", LABELS[self.platform], right);
        let refresh = band.acts(&acts).is_some();
        band.end();
        refresh
    }

    /// The stat line at the top of the device's steps: what it is, what it
    /// builds and whether it is on the device, which change as jobs run.
    fn facts(&self, ui: &Ui, app: &App) {
        let target = self.target();
        let artifact = product(target);
        let name = artifact.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (on_it, tone) = self.on_it(app, target);
        controls::stat_line(ui, &[
            (DETAILS[self.platform].to_owned(), theme::DIM),
            (format!("builds {name}"), theme::DIM),
            (on_it, tone),
        ]);
        if ui.is_item_hovered() {
            let checkout = self.root().map(|r| r.display().to_string()).unwrap_or_else(|| "no checkout".into());
            crate::ui::controls::tooltip_data(ui, &[format!("Output: {}", artifact.display()), format!("Checkout: {checkout}")]);
        }
    }

    /// Where the jobs go: for Apple the devices the last look found, with
    /// typing as the fallback; the Quest serial and the Xbox address typed.
    fn destination(&mut self, ui: &Ui, app: &App, target: Target) {
        let slot = self.device_slot();
        let link = self.link(app, target);
        let start = ui.cursor_pos()[0];
        let col = (ui.calc_text_size("Destination")[0] + 18.0).round();
        ui.align_text_to_frame_padding();
        ui.text("Destination");
        ui.same_line_with_pos(start + col);
        let found = app.device_build.scan.found.as_ref();
        if target.apple() {
            let typed = self.devices[slot].trim().to_owned();
            let of: Vec<_> = found
                .map(|f| f.devices.iter().filter(|d| d.target == Some(target)).collect())
                .unwrap_or_default();
            let caption = match of.iter().find(|d| d.id == typed || d.aliases.contains(&typed)) {
                Some(d) => format!("{} · {}{}", d.name, d.kind, if d.os.is_empty() { String::new() } else { format!(" {}", d.os) }),
                None if typed.is_empty() => "The one paired device".to_owned(),
                None => typed.clone(),
            };
            let manual_w = theme::action_width(ui, "Enter manually###device-manual", theme::ButtonKind::Ghost);
            let w = (ui.content_region_avail()[0] - manual_w - 200.0).clamp(160.0, 380.0);
            if let Some(_combo) = theme::combo(ui, "##device-pick", &caption, w) {
                if controls::option_row(ui, "The one paired device###device-found-any", typed.is_empty()) {
                    self.devices[slot].clear();
                    self.manual[slot] = false;
                    self.error = None;
                }
                for d in &of {
                    let kind = if d.simulator { "Simulator" } else { d.kind.as_str() };
                    let label = format!("{}  ·  {kind} {}  ·  {}###device-found-{}", d.name, d.os, d.state, d.id);
                    let on = typed == d.id || d.aliases.contains(&typed);
                    let _off = crate::theme::off(ui, d.unavailable.as_deref());
                    if controls::option_row(ui, &label, on) {
                        self.devices[slot] = d.id.clone();
                        self.manual[slot] = false;
                        self.error = None;
                    }
                }
            }
            ui.same_line();
            if controls::ghost(ui, "Enter manually", "device-manual") {
                self.manual[slot] = !self.manual[slot];
            }
            ui.same_line();
            theme::badge(ui, link.tone, &link.words);
            if self.manual[slot] || (!typed.is_empty() && !of.iter().any(|d| d.id == typed || d.aliases.contains(&typed))) {
                ui.indent_by(col);
                ui.set_next_item_width(ui.content_region_avail()[0]);
                if ui
                    .input_text("##device-destination", &mut self.devices[slot])
                    .hint("Paired name or UDID · leave blank for one device")
                    .build()
                {
                    self.error = None;
                }
                ui.unindent_by(col);
            }
            if let Some(found) = found
                && !of.iter().any(|d| d.unavailable.is_none())
            {
                let note = if found.apple_listed {
                    "No paired device is available. Connect one and press Refresh."
                } else {
                    "Devices could not be listed. Use Enter manually."
                };
                ui.indent_by(col);
                controls::note(ui, note, None);
                ui.unindent_by(col);
            }
        } else {
            let hint = if target == Target::Xbox {
                "Xbox IP address · defaults to H2_XBOX"
            } else {
                "ADB serial · leave blank for one USB headset"
            };
            let w = (ui.content_region_avail()[0] - 220.0).clamp(160.0, 380.0);
            ui.set_next_item_width(w);
            if ui.input_text("##device-destination", &mut self.devices[slot]).hint(hint).build() {
                self.error = None;
            }
            ui.same_line();
            theme::badge(ui, link.tone, &link.words);
            ui.indent_by(col);
            if target == Target::Xbox && !link.ready {
                controls::note(ui, "No console configured. Start ick with H2_XBOX set to the console address, or enter it here.", None);
            } else if target != Target::Xbox {
                controls::note(ui, "Quest headsets are not listed. Allow USB debugging on the headset.", None);
            }
            ui.unindent_by(col);
        }
        if let Some(found) = found {
            for note in &found.notes {
                controls::note(ui, note, Some(theme::ERROR));
            }
        }
    }

    /// The state words of `step` on the selected device: the job's while
    /// it runs or after it failed, else what the page knows.
    fn step_words(&self, app: &App, step: Step) -> (String, [f32; 4]) {
        let target = self.target();
        let job = &app.device_build;
        if let Some(action) = step.action()
            && job.target == target
            && job.action == Some(action)
        {
            let s = job.elapsed_s() as u64;
            let elapsed = format!("{}:{:02}", s / 60, s % 60);
            match job.state {
                State::Running => return (format!("Running {elapsed}"), theme::ACCENT),
                State::Cancelling => return ("Cancelling".into(), theme::WARN),
                State::Failed => return (format!("Failed after {elapsed} · see the log"), theme::ERROR),
                State::Cancelled => return ("Cancelled".into(), theme::DIM),
                State::Succeeded | State::Idle => {}
            }
        }
        match step {
            Step::Setup => match self.probe.prereq(target) {
                None => ("No setup step: Developer Mode and Device Portal".into(), theme::DIM),
                Some(Prereq::Found(w)) => (w.clone(), theme::OK),
                Some(Prereq::Missing(w)) => (w.clone(), theme::WARN),
                Some(Prereq::Unknown) => match job.done(target, Action::Setup) {
                    Some(d) => (format!("Set up {}", status::ago(d.at)), theme::OK),
                    None => ("Not checked".into(), theme::DIM),
                },
            },
            Step::Content => {
                let (words, tone, _) = self.content_words(target);
                (words, tone)
            }
            Step::Build => match self.probe.built(target) {
                Some(t) if self.probe.behind(t) => {
                    let head = self.probe.head.as_ref().map(|(h, _)| h.as_str()).unwrap_or("the checkout");
                    (format!("Built {} · older than {head}", status::ago(t)), theme::WARN)
                }
                Some(t) => (format!("Built {}", status::ago(t)), theme::OK),
                None => ("Not built".into(), theme::DIM),
            },
            Step::Install => match job.done(target, Action::Install) {
                Some(_) => self.on_it(app, target),
                None => ("Not installed from ick".into(), theme::DIM),
            },
            Step::Run => match job.done(target, Action::Run) {
                Some(d) => (format!("Launched {}", status::ago(d.at)), theme::OK),
                None => ("Launches the installed app".into(), theme::DIM),
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step_row(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, i: usize, step: Step, next: Option<Step>, dialogs: bool) {
        let target = self.target();
        let action = step.action().filter(|_| !(step == Step::Setup && !target.supports_setup()));
        let (words, tone) = self.step_words(app, step);
        let job = &app.device_build;
        let mine = action.is_some_and(|a| job.target == target && job.action == Some(a));
        let running = mine && job.busy();
        let failed = mine && job.state == State::Failed;
        // The one install a recipe refuses without touching the device: an
        // app another Mac's debug key signed.
        let other_key = failed
            && job
                .log
                .iter()
                .any(|line| line.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE"));
        let plan = action.map(|a| self.plan(app, a));
        let is_next = next == Some(step);
        let blocked = plan.as_ref().is_some_and(|p| p.reason.is_some());
        let default = running || failed || (is_next && (step == Step::Content || blocked));
        let open = self.open[i].unwrap_or(default);
        let (glyph, glyph_tone) = if running {
            (step.glyph(), theme::ACCENT)
        } else if tone == theme::ERROR || tone == theme::WARN {
            (icon::ALERT_TRIANGLE, tone)
        } else if tone == theme::OK {
            (icon::CHECK_CIRCLE, theme::OK)
        } else if is_next {
            (step.glyph(), theme::ACCENT)
        } else {
            (step.glyph(), theme::DIM)
        };
        // The one button: Cancel while it runs, else the step's verb, the
        // primary on the next step.
        let button = match (&plan, action) {
            _ if running => Some(("Cancel".to_owned(), "device-cancel".to_owned(), theme::ButtonKind::Secondary, None)),
            (Some(p), Some(a)) => {
                let kind = if is_next { theme::ButtonKind::Primary } else { theme::ButtonKind::Secondary };
                Some((start_label(target, a, &p.options).to_owned(), format!("device-start-{}", a.name()), kind, p.reason.clone()))
            }
            _ => None,
        };
        let trailing = button.as_ref().map_or(0.0, |(text, id, kind, _)| {
            drawer::trailing_width(&[theme::action_width(ui, &format!("{text}###{id}"), *kind)])
        });
        let id = format!("{}###device-step-{}", step.title(), step.title().to_lowercase());
        let mut row = drawer::Row::new(&id, step.title())
            .glyph(glyph, glyph_tone)
            .fold(open)
            .meta(&words, if tone == theme::DIM { theme::FAINT } else { tone })
            .trailing(trailing);
        if is_next && !running {
            row = row.note("Next", theme::ACCENT);
        }
        if running {
            row = row.progress(None);
        }
        let hit = row.draw(ui);
        if hit.clicked {
            self.open[i] = Some(!open);
        }
        let mut pressed = false;
        if let Some((text, id, kind, off)) = &button {
            hit.trailing(ui);
            pressed = match kind {
                theme::ButtonKind::Primary => controls::primary_action_off(ui, text, id, off.as_deref()),
                _ => controls::action_off(ui, text, id, off.as_deref()),
            } && off.is_none();
            hit.end(ui);
        }
        if pressed {
            if running {
                self.error = app.device_build.cancel().err();
            } else if let (Some(plan), Some(a)) = (plan.as_ref(), action) {
                self.staged = None;
                self.error = app.device_build.start(plan.options.clone(), a).err();
                self.open[i] = Some(true);
            }
        }
        if !open {
            return;
        }
        let indent = details_indent();
        ui.indent_by(indent);
        ui.dummy([0.0, 2.0]);
        match step {
            Step::Setup => {
                let note = match target {
                    Target::Ios | Target::Tvos => "Checks Xcode, installs the platform components and prepares Rust. Apple may ask you to sign in or accept the license in Xcode.",
                    Target::Quest | Target::QuestViewer => "Sets up ADB, the Android SDK tools and the signing key. Android may ask you to accept the SDK terms.",
                    Target::Xbox => "The Xbox has no setup recipe. Put the console in Developer Mode, enable Device Portal, and keep it on a trusted network.",
                };
                controls::note(ui, note, None);
            }
            Step::Content => self.content_details(ui, app, target, dialogs),
            Step::Build => {
                let path = product(target);
                controls::readout(ui, &format!("Output  {}", path.display()), None);
                self.signing.show(ui, target, Action::Build, dialogs, self.checkout.as_ref().and_then(|p| p.as_ref().ok()));
            }
            Step::Install => {
                let note = match target {
                    Target::Ios | Target::Tvos => "Builds, signs for the selected device, installs and launches. Xcode handles provisioning.",
                    Target::Xbox => "Builds, signs, installs and launches over Device Portal. Enable Device Portal on the Xbox in Developer Mode.",
                    Target::Quest => "Close H2 Standalone and allow USB debugging. The disc transfer takes several GB; keep the headset awake until the first frame.",
                    Target::QuestViewer => "Allow USB debugging on the headset.",
                };
                controls::note(ui, note, None);
                let signed = self.signing.summary(target, Action::Install);
                controls::readout(ui, &format!("Signing  {signed}"), None);
                controls::same_line_if_fits(ui, "Change signing");
                if controls::ghost(ui, "Change signing", "device-signing-open") {
                    self.open[2] = Some(true);
                }
                if other_key {
                    controls::note(
                        ui,
                        "The app on this device keeps its data only for the debug key that signed \
                         it. Export that key on its Mac's Devices page, Import key under Build \
                         here, then install again.",
                        Some(theme::WARN),
                    );
                }
            }
            Step::Run => controls::note(ui, "Launches the installed app without rebuilding.", None),
        }
        if let (Some(plan), Some(a)) = (&plan, action) {
            self.plan_details(ui, app, fonts, a, plan);
        }
        ui.dummy([0.0, 4.0]);
        ui.unindent_by(indent);
    }

    /// Under a step or tool: why it cannot start, the command, the job.
    fn plan_details(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, action: Action, plan: &Plan) {
        if let Some(why) = &plan.reason
            && !app.device_build.busy()
        {
            if action == Action::Reload && self.screen.trim().is_empty() && self.root().is_some() {
                controls::note(ui, "Choose a .yaml screen to preview the command.", None);
            } else {
                controls::note(ui, why, Some(theme::WARN));
            }
        }
        // A custom map pick the last look does not offer: the refusal's
        // way out, beside it.
        if plan.custom_refused {
            self.remove_missing(ui, app, &format!("device-custom-remove-{}", action.name()));
        }
        command_block(ui, fonts, &format!("device-command-{}", action.name()), &plan.command);
        self.output(ui, app, fonts, action);
    }

    #[allow(clippy::too_many_arguments)]
    fn tool_row(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, i: usize, action: Action, dialogs: bool) {
        let target = self.target();
        let apple = target.apple();
        let job = &app.device_build;
        let mine = job.target == target && job.action == Some(action);
        let running = mine && job.busy();
        let failed = mine && job.state == State::Failed;
        let plan = self.plan(app, action);
        let open = self.tools_open[i].unwrap_or(running || failed);
        let (title, glyph, what) = match action {
            Action::Debug if apple => ("Debug", icon::TERMINAL, "Launch the app with its console"),
            Action::Debug if target == Target::Xbox => ("Debug", icon::TERMINAL, "Package, startup report and diagnostics"),
            Action::Debug => ("Debug", icon::TERMINAL, "Follow the app's device logs"),
            Action::Data if apple => ("Data", icon::SEND, "Send the disc and maps to an ISO in Files build"),
            Action::Data => ("Data", icon::SEND, "Copy the Quest pack without reinstalling"),
            _ => ("Reload", icon::ZAP, "Send a UI screen to the running build"),
        };
        let (what, tone) = match job.state {
            State::Running if mine => ("Running".to_owned(), theme::ACCENT),
            State::Failed if mine => ("Failed · see the log".to_owned(), theme::ERROR),
            _ => (what.to_owned(), theme::FAINT),
        };
        let label = start_label(target, action, &plan.options);
        let (text, id) = if running {
            ("Cancel".to_owned(), "device-cancel".to_owned())
        } else {
            (label.to_owned(), format!("device-start-{}", action.name()))
        };
        let trailing = drawer::trailing_width(&[theme::action_width(ui, &format!("{text}###{id}"), theme::ButtonKind::Secondary)]);
        let row_id = format!("{title}###device-tool-{}", action.name());
        let mut row = drawer::Row::new(&row_id, title)
            .glyph(glyph, if running { theme::ACCENT } else { theme::DIM })
            .fold(open)
            .meta(&what, tone)
            .trailing(trailing);
        if running {
            row = row.progress(None);
        }
        let hit = row.draw(ui);
        if hit.clicked {
            self.tools_open[i] = Some(!open);
        }
        hit.trailing(ui);
        let off = if running { None } else { plan.reason.as_deref() };
        let pressed = controls::action_off(ui, &text, &id, off) && off.is_none();
        hit.end(ui);
        if pressed {
            if running {
                self.error = app.device_build.cancel().err();
            } else {
                self.staged = plan.sends.as_ref().map(|(total, _)| total.clone());
                self.error = app.device_build.start(plan.options.clone(), action).err();
                self.tools_open[i] = Some(true);
            }
        }
        if !open {
            return;
        }
        let indent = details_indent();
        ui.indent_by(indent);
        ui.dummy([0.0, 2.0]);
        match action {
            Action::Debug if target == Target::Quest || target == Target::QuestViewer => {
                controls::note(ui, "Open the app on the headset first.", None);
            }
            Action::Data if apple => {
                self.installed_choice(ui, app, target);
                if let Some((_, line)) = &plan.sends {
                    controls::note(ui, line, None);
                }
                let built = device_build::external_words(target);
                controls::note(
                    ui,
                    &format!("For an {built} build. Close the app first: Data stages the disc, the optional Map Pack and the maps picked under Content in its Incoming folder, which the app checks when it opens."),
                    None,
                );
                // A Bundled app takes maps only from an install: the way
                // there, with the disc and the maps picked kept.
                if self.installed_mode(app).0 == Some(ContentMode::Bundled)
                    && controls::action(ui, "Install with these maps", "device-install-instead")
                {
                    self.external = false;
                    self.open[3] = Some(true);
                    self.tools_open[i] = Some(false);
                    self.error = None;
                }
                controls::same_line_if_fits(ui, "Edit content");
                if controls::ghost(ui, "Edit content", "device-content-open") {
                    self.open[1] = Some(true);
                }
            }
            Action::Data => controls::note(
                ui,
                "Close H2 Standalone. Copies the existing Quest pack over USB without rebuilding or reinstalling the APK. To change the disc, use Install.",
                None,
            ),
            Action::Reload => {
                controls::note(
                    ui,
                    if target == Target::Xbox {
                        "Use a running development build with agent-on enabled on a trusted network. Reopen the screen to see the change."
                    } else {
                        "Leave the development build running. Reopen the screen in the game to see the change."
                    },
                    None,
                );
                let state = match self.screen.trim() {
                    "" => content::Chip { words: "Not chosen".into(), tone: theme::DIM, ok: false },
                    path => match device_build::screen_name(path) {
                        Ok(name) => content::Chip { words: name.to_owned(), tone: theme::OK, ok: true },
                        Err(_) => content::Chip { words: "Not a screen".into(), tone: theme::ERROR, ok: false },
                    },
                };
                let checkout = self.root();
                if content::source_row(ui, "Screen", "device-screen", "Screen YAML · content/ui/screens/skulls.yaml", &mut self.screen, &state, dialogs, || {
                    let dialog = crate::ui::file_dialog::FileDialog::new().add_filter("UI screen", &["yaml"]);
                    match checkout {
                        Some(root) => dialog.set_directory(root.join("content/ui/screens")),
                        None => dialog,
                    }
                }) {
                    self.error = None;
                }
            }
            _ => {}
        }
        self.plan_details(ui, app, fonts, action, &plan);
        ui.dummy([0.0, 4.0]);
        ui.unindent_by(indent);
    }

    /// Data's question about the app on the destination: how it was built.
    /// An install from this Studio answers it; otherwise it is asked, and
    /// Data stays off until it is answered (`device_build::data_refusal`).
    fn installed_choice(&mut self, ui: &Ui, app: &App, target: Target) {
        let external = device_build::external_words(target);
        match self.installed_mode(app) {
            (Some(mode), true) => {
                let words = if mode == ContentMode::Bundled { "Bundled" } else { external };
                controls::note(ui, &format!("Installed from ick as a {words} build."), None);
            }
            (picked, _) => {
                controls::note(ui, "How was the installed app built?", None);
                let selected = match picked {
                    None => 0,
                    Some(ContentMode::Bundled) => 1,
                    Some(ContentMode::External) => 2,
                };
                if let Some(pick) = choice(ui, &["Not sure", "Bundled", external], "device-installed", selected) {
                    self.installed = [None, Some(ContentMode::Bundled), Some(ContentMode::External)][pick];
                    self.error = None;
                }
            }
        }
    }

    /// The job of `action` on this device, when it is the current or last
    /// one: its state, elapsed time, Copy log, Reveal build and its log.
    fn output(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, action: Action) {
        let job = &app.device_build;
        if job.target != self.target() || job.action != Some(action) || job.state == State::Idle {
            return;
        }
        let s = job.elapsed_s() as u64;
        let elapsed = format!("{}:{:02}", s / 60, s % 60);
        let (words, tone) = match job.state {
            State::Running => ("Running", Some(theme::ACCENT)),
            State::Cancelling => ("Cancelling", Some(theme::WARN)),
            State::Succeeded => ("Finished", Some(theme::OK)),
            State::Failed => ("Failed", Some(theme::ERROR)),
            State::Cancelled | State::Idle => ("Cancelled", None),
        };
        ui.dummy([0.0, 2.0]);
        ui.align_text_to_frame_padding();
        controls::readout(ui, &format!("{words}  {elapsed}"), tone);
        controls::same_line_if_fits(ui, "Copy log");
        if controls::action(ui, "Copy log", "device-copy-log") {
            let mut text = job.command.clone();
            for line in &job.log {
                text.push('\n');
                text.push_str(line);
            }
            console::copy_text(ui, &text);
            toast::push("Copied device log");
        }
        let mut reveal = None;
        if job.state == State::Succeeded
            && matches!(action, Action::Build | Action::Install)
            && let Some(root) = self.root()
        {
            let output = root.join(product(job.target));
            controls::same_line_if_fits(ui, "Reveal build");
            if controls::action(ui, "Reveal build", "device-reveal") {
                if output.exists() {
                    reveal = Some(output);
                } else {
                    self.error = Some(format!("Build output missing at {}", output.display()));
                }
            }
        }
        if job.state == State::Succeeded && action == Action::Data {
            let staged = if job.target.apple() {
                staged_line(self.staged.as_deref())
            } else {
                "Transfer complete. Launch the app again with Run.".to_owned()
            };
            controls::note(ui, &staged, Some(theme::OK));
        }
        if job.state == State::Succeeded && action == Action::Reload {
            controls::note(ui, "Reopen the screen in the game to see the updated UI.", Some(theme::OK));
        }
        let height = {
            let _font = ui.push_font(fonts.code);
            (ui.text_line_height_with_spacing() * 14.0 + 16.0).round()
        };
        let _fill = ui.push_style_color(dear_imgui_rs::StyleColor::ChildBg, theme::INPUT);
        theme::code_pane(ui, "##device-log", height, || {
            let _font = ui.push_font(fonts.code);
            let _space = ui.push_style_var(StyleVar::ItemSpacing([4.0, 2.0]));
            let follow = ui.scroll_y() >= ui.scroll_max_y() - 1.0;
            ui.text_colored(theme::DIM, format!("$ {}", job.command));
            for line in &job.log {
                ui.text(line);
            }
            if follow && !job.log.is_empty() {
                ui.set_scroll_here_y(1.0);
            }
        });
        if let Some(output) = reveal {
            app.dispatch(crate::app::Action::RevealPath(output.display().to_string()));
        }
    }
}

/// How far a step's details sit in from its row: under its title.
fn details_indent() -> f32 {
    controls::row_inset() + 2.0 * drawer::GLYPH_STEP
}

/// **Show command**, folded: the exact command in the code face on one
/// line that scrolls sideways and never wraps, with **Copy command**.
fn command_block(ui: &Ui, fonts: &Fonts, id: &str, command: &Result<String, String>) {
    let Ok(command) = command else {
        return;
    };
    if !theme::fold(ui, format!("Show command##{id}"), false) {
        return;
    }
    if controls::action(ui, "Copy command", &format!("{id}-copy")) {
        console::copy_text(ui, command);
        toast::push("Copied command");
    }
    let height = {
        let _font = ui.push_font(fonts.code);
        (ui.text_line_height() + 2.0 * theme::space().window_padding[1] + 14.0).round()
    };
    let _fill = ui.push_style_color(dear_imgui_rs::StyleColor::ChildBg, theme::INPUT);
    theme::code_pane(ui, &format!("##{id}-code"), height, || {
        let _font = ui.push_font(fonts.code);
        ui.text(command);
    });
}

/// The verb of `action`'s button on `target`.
fn start_label(target: Target, action: Action, options: &Options) -> &'static str {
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
fn product(target: Target) -> PathBuf {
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
fn payload_words(parts: &[device_build::Part]) -> (String, String) {
    use crate::device_discovery::size_words;
    let (bytes, whole) = device_build::payload_total(parts);
    let each = parts
        .iter()
        .map(|p| match p.bytes {
            Some(b) => format!("{} {}", p.label, size_words(b)),
            None => format!("{}, size after packing", p.label),
        })
        .collect::<Vec<_>>()
        .join("  ·  ");
    let total = if whole { size_words(bytes) } else { format!("at least {}", size_words(bytes)) };
    (format!("Sends {total}: {each}"), total)
}

/// The note after a Data job to an Apple app: the files are staged in the
/// app's Incoming folder, which is not the app accepting them.
fn staged_line(sent: Option<&str>) -> String {
    let sent = sent.map(|s| format!(" ({s})")).unwrap_or_default();
    format!(
        "Staged on the device{sent}. Not accepted yet: the app checks the files when it next opens. Choose Run, then look for the maps in the game; Debug shows the app's console."
    )
}

fn choice(ui: &Ui, labels: &[&str], id: &str, selected: usize) -> Option<usize> {
    let width = ui.content_region_avail()[0];
    let names = labels.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    if controls::segmented_width(ui, &names) <= width {
        return controls::segmented(ui, labels, id, selected);
    }
    let _combo = theme::combo(ui, &format!("##{id}"), labels[selected], width)?;
    labels.iter().enumerate().find_map(|(i, &label)| {
        ui.selectable_config(label)
            .selected(i == selected)
            .build()
            .then_some(i)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_build_choices_keep_each_destination_and_only_send_visible_options() {
        let mut panel = Panel {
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

    /// The page as the owner meets it: the device list at the left, the
    /// steps for the one picked, Content open while the Halo 2 disc is
    /// missing, and the actions under More.
    #[test]
    fn device_builds_open_from_home_and_the_menu_without_starting_a_job() {
        use crate::app::commands::menu_bar::WindowItem;
        use crate::headless::Headless;
        use crate::script::{Button, Step as Do};

        let _turn = crate::headless::ONE_CONTEXT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1100.0], 1.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("ws-device-builds");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(crate::app::Action::ShowHome);
        h.capture(&mut app, 3).unwrap();
        let click = |label: &str| Do::Click(label.into(), Button::Left);
        let has = |h: &Headless, label: &str| h.controls.iter().any(|c| c.label == label);
        h.step(&mut app, &click("Devices###home-devices")).unwrap();
        // Every device is listed, every step has its row.
        for (i, label) in LABELS.iter().enumerate() {
            assert!(h.scene.find(&format!("{label}###device-target-{i}")).is_ok(), "{label}");
        }
        for step in STEPS {
            let title = step.title();
            assert!(h.scene.find(&format!("{title}###device-step-{}", title.to_lowercase())).is_ok(), "{title}");
        }
        // No Halo 2 disc here: Content is the next step and stands open.
        assert!(h.scene.find("##device-iso").is_ok());
        assert!(h.scene.find("##device-mappack").is_ok());
        assert!(h.scene.find("##device-halo1").is_ok());
        assert!(h.scene.find("##device-halo3").is_ok());
        assert!(has(&h, "Build unsigned app###device-start-build"));
        assert!(has(&h, "Build, install and launch###device-start-install"));
        assert!(has(&h, "Launch installed app###device-start-run"));
        assert!(has(&h, "Launch with console###device-start-debug"));
        assert!(has(&h, "Refresh###device-refresh"));
        // Apple destinations are picked from the look; typing is a toggle.
        assert!(h.scene.find("##device-destination").is_err());
        h.step(&mut app, &click("Enter manually###device-manual")).unwrap();
        assert!(h.scene.find("##device-destination").is_ok());
        // ISO in Files keeps the sources, which Data sends later.
        h.step(&mut app, &click("ISO in Files###device-content-1")).unwrap();
        assert!(h.scene.find("##device-mappack").is_ok());
        // Data under More opens its details.
        h.step(&mut app, &click("Data###device-tool-data")).unwrap();
        assert!(has(&h, "Not sure###device-installed-0"));
        h.step(&mut app, &click("Quest###device-target-2")).unwrap();
        assert!(h.scene.find("##device-destination").is_ok());
        assert!(has(&h, "Transfer Quest pack###device-start-data"));
        assert!(has(&h, "Build APK###device-start-build"));
        // The Android debug key moves from the Build step, and Install's
        // Change signing leads back to it.
        h.step(&mut app, &click("Build###device-step-build"))
            .unwrap();
        assert!(has(&h, "Export key…###device-key-export"));
        assert!(has(&h, "Import key…###device-key-import"));
        h.step(&mut app, &click("Install###device-step-install"))
            .unwrap();
        assert!(has(&h, "Change signing###device-signing-open"));
        h.step(&mut app, &click("Change signing###device-signing-open"))
            .unwrap();
        assert!(has(&h, "Import key…###device-key-import"));
        // Fold Build again: the Xbox part below opens it itself.
        h.step(&mut app, &click("Build###device-step-build"))
            .unwrap();
        h.step(&mut app, &click("Xbox###device-target-4")).unwrap();
        assert!(h.scene.find("Data###device-tool-data").is_err());
        assert!(has(&h, "Build signed MSIX###device-start-build"));
        assert!(has(&h, "Reload screen###device-start-reload"));
        // The signing folder is in the Build step's details.
        h.step(&mut app, &click("Build###device-step-build")).unwrap();
        assert!(h.scene.find("##device-xbox-keys").is_ok());
        h.step(&mut app, &click("Reload###device-tool-reload")).unwrap();
        assert!(h.scene.find("##device-screen").is_ok());
        h.step(&mut app, &click("Quest viewer###device-target-3")).unwrap();
        assert!(h.scene.find("##device-iso").is_err());
        assert!(h.scene.find("##device-screen").is_err());
        assert!(h.scene.find("Reload###device-tool-reload").is_err());
        assert!(has(&h, "Read device logs###device-start-debug"));
        // Devices is a page of the strip: Home is the bar's, and the menu
        // brings the one Devices page back as it was left.
        app.dispatch(crate::app::Action::ShowHome);
        h.capture(&mut app, 2).unwrap();
        assert!(h.scene.find("Devices###home-devices").is_ok());
        app.window_menus.queued.push(WindowItem::DeviceBuilds);
        h.capture(&mut app, 3).unwrap();
        assert!(has(&h, "Read device logs###device-start-debug"));
        assert_eq!(app.device_build.state, State::Idle);
    }

    #[test]
    fn apple_data_asks_how_the_app_was_built_and_sends_bundled_users_to_install() {
        use crate::headless::Headless;
        use crate::script::{Button, Step as Do};

        let _turn = crate::headless::ONE_CONTEXT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1100.0], 1.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("ws-device-data");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        // A look that found nothing: no device list, no custom map.
        app.device_build.scan.found = Some(Default::default());
        app.dispatch(crate::app::Action::ShowHome);
        h.capture(&mut app, 3).unwrap();
        let click = |label: &str| Do::Click(label.into(), Button::Left);
        let has = |h: &Headless, label: &str| h.controls.iter().any(|c| c.label == label);
        h.step(&mut app, &click("Devices###home-devices")).unwrap();
        // Content says how to make a custom map when none is found.
        assert!(has(&h, "New scenario…###device-new-scenario"));
        h.step(&mut app, &click("Data###device-tool-data")).unwrap();
        // Studio did not install this app: Data asks how it was built.
        assert!(has(&h, "Not sure###device-installed-0"));
        assert!(has(&h, "ISO in Files###device-installed-2"));
        assert!(!has(&h, "Install with these maps###device-install-instead"));
        // A Bundled app ignores transferred files: the way is Install.
        h.step(&mut app, &click("Bundled###device-installed-1")).unwrap();
        assert!(has(&h, "Install with these maps###device-install-instead"));
        h.step(&mut app, &click("Install with these maps###device-install-instead")).unwrap();
        assert!(has(&h, "Build, install and launch###device-start-install"));
        assert!(has(&h, "Bundled###device-content-0"));
        assert!(!has(&h, "Not sure###device-installed-0"));
        // An install from this Studio answers the question.
        app.device_build.record_install(Target::Ios, "", ContentMode::External);
        h.step(&mut app, &click("Data###device-tool-data")).unwrap();
        assert!(!has(&h, "Not sure###device-installed-0"));
        assert!(!has(&h, "Install with these maps###device-install-instead"));
        assert_eq!(app.device_build.state, State::Idle);
    }

    /// The rail says what is on each device: an install from here this
    /// session with its commit, current or behind the checkout.
    #[test]
    fn an_install_from_here_is_what_the_device_holds() {
        let mut app = App::new();
        let mut panel = Panel::default();
        panel.probe.head = Some(("abc1234".into(), std::time::SystemTime::now()));
        assert_eq!(panel.on_it(&app, Target::Ios).0, "Not built");
        let done = |commit: &str| device_build::Done { at: std::time::SystemTime::now(), commit: Some(commit.into()), device: String::new() };
        app.device_build.record_done(Target::Ios, Action::Install, done("abc1234"));
        let (words, tone) = panel.on_it(&app, Target::Ios);
        assert_eq!((words.as_str(), tone), ("Installed just now · abc1234", theme::OK));
        app.device_build.record_done(Target::Ios, Action::Install, done("0ld0ld0"));
        assert!(panel.on_it(&app, Target::Ios).0.ends_with("· behind"));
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
        assert_eq!(words, "Sends at least 4.2 GB: Halo 2 disc 4.2 GB  ·  Map Pack, if found, size after packing");
    }
}
