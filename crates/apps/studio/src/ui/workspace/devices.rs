//! The Devices workspace. The job belongs to App
//! so changing pages never interrupts the build or loses its output.
mod art;
mod signing;
mod targets;

use std::path::PathBuf;

use dear_imgui_rs::{StyleVar, Ui, WindowFlags};

use crate::app::{App, panel_state::Loading};
use crate::device_build::{self, Action, Options, State, Target};
use crate::theme::{self, Fonts};
use crate::ui::{console, controls, states, toast};

const PLATFORMS: [Target; 5] = [
    Target::Ios,
    Target::Tvos,
    Target::Quest,
    Target::QuestViewer,
    Target::Xbox,
];
const LABELS: [&str; 5] = ["iPhone & iPad", "Apple TV", "Quest", "Quest viewer", "Xbox"];
const ACTIONS: [Action; 7] = [
    Action::Build,
    Action::Install,
    Action::Run,
    Action::Debug,
    Action::Data,
    Action::Reload,
    Action::Setup,
];

#[derive(Default)]
pub(super) struct Panel {
    platform: usize,
    action: usize,
    // The viewer and the local game use the same Quest. Never carry a
    // destination over from another kind of hardware.
    devices: [String; 4],
    external: bool,
    iso: String,
    mappack: String,
    halo1: String,
    halo3: String,
    signing: signing::Signing,
    screen: String,
    checkout: Option<Result<PathBuf, String>>,
    error: Option<String>,
}

impl Panel {
    pub(super) fn open(&mut self) {
        self.checkout = Some(device_build::checkout());
        self.error = None;
    }

    pub(super) fn select(&mut self, target: Target) {
        self.platform = PLATFORMS
            .iter()
            .position(|&t| t == target)
            .expect("target has a card");
        self.action = 0;
        self.error = None;
    }

    fn device_slot(&self) -> usize {
        match PLATFORMS[self.platform] {
            Target::Ios => 0,
            Target::Tvos => 1,
            Target::Quest | Target::QuestViewer => 2,
            Target::Xbox => 3,
        }
    }

    fn options(&self) -> Options {
        Options {
            target: PLATFORMS[self.platform],
            device: self.devices[self.device_slot()].clone(),
            iso: self.iso.clone(),
            mappack: self.mappack.clone(),
            halo1: self.halo1.clone(),
            halo3: self.halo3.clone(),
            team: self.signing.team(PLATFORMS[self.platform]),
            signing_dir: self.signing.xbox_folder.clone(),
            screen: self.screen.clone(),
            external: self.external
                && PLATFORMS[self.platform].apple()
                && matches!(ACTIONS[self.action], Action::Build | Action::Install),
        }
    }

    pub(super) fn draw(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, dialogs: bool) {
        let busy = app.device_build.busy();
        let width = ui.content_region_avail()[0];
        {
            let _disabled = ui.begin_disabled_with_cond(busy);
            let selected = if busy {
                PLATFORMS
                    .iter()
                    .position(|t| *t == app.device_build.target)
                    .unwrap_or(self.platform)
            } else {
                self.platform
            };
            if let Some(index) = targets::picker(ui, fonts, selected) {
                self.platform = index;
                self.error = None;
            }
        }
        ui.dummy([0., 1.]);
        app.device_build.scan.poll();
        if !busy && app.device_build.scan.found.is_none() && !app.device_build.scan.scanning() {
            crate::device_discovery::refresh(app);
        }
        if busy {
            self.output(ui, app, fonts);
            return;
        }

        if width >= 770. {
            let left = (width * 0.59).floor();
            theme::panel_pane(ui, "##device-settings", left, WindowFlags::empty(), || {
                self.form(ui, app, dialogs);
            });
            ui.same_line();
            let _fill = ui.push_style_color(dear_imgui_rs::StyleColor::ChildBg, theme::INPUT);
            theme::panel_pane(ui, "##device-review", 0.0, WindowFlags::empty(), || {
                self.review(ui, app, fonts);
            });
        } else {
            self.form(ui, app, dialogs);
            ui.separator();
            self.review(ui, app, fonts);
        }
    }

    fn output(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        let job = &mut app.device_build;
        if let Some(why) = &self.error {
            states::failed(ui, "Device command failed", why);
        }
        if job.state == State::Idle {
            return;
        }
        ui.separator();
        if !job.busy() {
            controls::readout(ui, "Last job", None);
        }
        {
            let _font = ui.push_font(fonts.code);
            ui.text_wrapped(&job.command);
        }
        let seconds = job.elapsed_s() as u64;
        let elapsed = format!("{}:{:02}", seconds / 60, seconds % 60);
        match job.state {
            State::Running => {
                if states::loading(ui, &Loading::step("Running").cancellable()) {
                    self.error = job.cancel().err();
                }
            }
            State::Cancelling => states::loading_step(ui, "Cancelling"),
            State::Succeeded => controls::readout(ui, "Finished", Some(theme::OK)),
            State::Failed => controls::readout(ui, "Failed", Some(theme::ERROR)),
            State::Cancelled => controls::readout(ui, "Cancelled", None),
            State::Idle => return,
        }
        controls::same_line_if_fits(ui, &elapsed);
        controls::readout(ui, &elapsed, None);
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
        if job.state == State::Succeeded && job.action == Some(Action::Data) {
            controls::note(
                ui,
                "Transfer complete. Launch the app again with Run.",
                Some(theme::OK),
            );
        }
        if job.state == State::Succeeded && job.action == Some(Action::Reload) {
            controls::note(
                ui,
                "Reopen the screen in the game to see the updated UI.",
                Some(theme::OK),
            );
        }
        let mut reveal = None;
        if job.state == State::Succeeded
            && matches!(job.action, Some(Action::Build | Action::Install))
            && let Some(Ok(root)) = &self.checkout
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
        let _font = ui.push_font(fonts.code);
        let _space = ui.push_style_var(StyleVar::ItemSpacing([4.0, 2.0]));
        theme::panel_pane(
            ui,
            "##device-log",
            0.0,
            WindowFlags::HORIZONTAL_SCROLLBAR,
            || {
                let follow = ui.scroll_y() >= ui.scroll_max_y() - 1.0;
                for line in &job.log {
                    ui.text(line);
                }
                if follow && !job.log.is_empty() {
                    ui.set_scroll_here_y(1.0);
                }
            },
        );
        if let Some(output) = reveal {
            app.dispatch(crate::app::Action::RevealPath(output.display().to_string()));
        }
    }

    fn form(&mut self, ui: &Ui, app: &mut App, dialogs: bool) {
        let target = PLATFORMS[self.platform];
        let apple = target.apple();
        // Keep the action itself stable as tabs appear and disappear.
        // The fifth visible tab is Data on Quest and Reload on Xbox.
        let tasks = [
            "Build", "Install", "Run", "Debug", "Data", "Reload", "Setup",
        ];
        let visible = ACTIONS
            .iter()
            .enumerate()
            .filter_map(|(i, action)| match action {
                Action::Setup if !target.supports_setup() => None,
                Action::Data if !target.supports_data() => None,
                Action::Reload if !target.supports_reload() => None,
                _ => Some(i),
            })
            .collect::<Vec<_>>();
        let labels = visible.iter().map(|&i| tasks[i]).collect::<Vec<_>>();
        let selected = visible.iter().position(|&i| i == self.action).unwrap_or(0);
        self.action = visible[selected];
        if let Some(pick) = choice(ui, &labels, "device-task", selected) {
            self.action = visible[pick];
            self.error = None;
        }
        let action = ACTIONS[self.action];
        if action == Action::Setup {
            theme::group_header(ui, "Developer tools");
            controls::note(
                ui,
                if apple {
                    "Check Xcode, install the platform components and prepare Rust. Apple may ask you to sign in or accept the license in Xcode."
                } else {
                    "Set up ADB, Android SDK tools and the signing key. Android may ask you to accept SDK terms."
                },
                None,
            );
            return;
        }
        if target.takes_iso(action) {
            theme::group_header(ui, "Game content");
        }
        if apple && matches!(action, Action::Build | Action::Install) {
            let separate = if target == Target::Ios {
                "ISO in Files"
            } else {
                "Separate ISO"
            };
            if let Some(mode) = choice(
                ui,
                &["Bundled", separate],
                "device-content",
                usize::from(self.external),
            ) {
                self.external = mode == 1;
                self.error = None;
            }
        }
        if matches!(action, Action::Build | Action::Install | Action::Data) {
            let external = apple && self.external && action != Action::Data;
            let note = match target {
                Target::Ios | Target::Tvos if action == Action::Data => {
                    "Close the installed app. Copy the disc and optional Map Pack, then launch again with Run."
                }
                Target::Ios if external => {
                    "The build uses the disc to generate code. Add the ISO separately with Data or Files."
                }
                Target::Tvos if external => {
                    "The build uses the disc to generate code. Use Data after installation to send the ISO."
                }
                Target::Ios | Target::Tvos | Target::Xbox => {
                    "All Halo 2 maps and the Multiplayer Map Pack if present. Pair a controller to play."
                }
                Target::Quest if action == Action::Data => {
                    "Close H2 Standalone. Copy the existing Quest pack over USB without rebuilding or reinstalling the APK."
                }
                Target::Quest => "H2 Standalone runs the full disc locally on a virtual screen.",
                Target::QuestViewer => {
                    "The viewer streams stereo video from a Mac. It needs no disc on the headset."
                }
            };
            controls::note(ui, note, None);
            if target.takes_iso(action) && !external {
                self.detected_content(ui, app);
            }
            if target.takes_iso(action)
                && path_input(
                    ui,
                    "Halo 2",
                    "device-iso",
                    "Halo 2 ISO · default disc/halo2.iso",
                    &mut self.iso,
                    dialogs,
                    disc_dialog,
                )
            {
                self.error = None;
            }
            if target.takes_iso(action)
                && !external
                && path_input(
                    ui,
                    "Map Pack",
                    "device-mappack",
                    "Map Pack ISO · auto-detect or enter off",
                    &mut self.mappack,
                    dialogs,
                    disc_dialog,
                )
            {
                self.error = None;
            }
            if target.takes_iso(action) && !external {
                for (title, id, hint, path) in [
                    (
                        "Halo 1",
                        "device-halo1",
                        "Optional · Halo 1 Xbox ISO",
                        &mut self.halo1,
                    ),
                    (
                        "Halo 3",
                        "device-halo3",
                        "Optional · Halo 3 ISO",
                        &mut self.halo3,
                    ),
                ] {
                    if path_input(ui, title, id, hint, path, dialogs, disc_dialog) {
                        self.error = None;
                    }
                }
                if !self.halo1.is_empty() || !self.halo3.is_empty() {
                    controls::note(
                        ui,
                        "These levels import into the Halo 2 engine. Conversion can take time and several GB.",
                        None,
                    );
                }
            }
        }
        if action == Action::Reload {
            let note = if target == Target::Xbox {
                "Use a running development build with agent-on enabled on a trusted network. Reopen the screen to see the change."
            } else {
                "Leave the development build running. Reopen the screen in the game to see the change."
            };
            controls::note(ui, note, None);
            if path_input(
                ui,
                "Screen",
                "device-screen",
                "Screen YAML · content/ui/screens/skulls.yaml",
                &mut self.screen,
                dialogs,
                || {
                    let dialog = rfd::FileDialog::new().add_filter("UI screen", &["yaml"]);
                    match &self.checkout {
                        Some(Ok(root)) => dialog.set_directory(root.join("content/ui/screens")),
                        _ => dialog,
                    }
                },
            ) {
                self.error = None;
            }
        }
        if action != Action::Build {
            let slot = self.device_slot();
            theme::group_header(ui, "Destination");
            if self.detected_devices(ui, app, target) {
                crate::device_discovery::refresh(app);
            }
            let manual = !self.devices[slot].is_empty();
            if theme::fold(ui, "Enter manually##device-manual", manual) {
            ui.set_next_item_width(ui.content_region_avail()[0]);
            let hint = match target {
                Target::Ios | Target::Tvos => "Paired name or UDID · leave blank for one device",
                Target::Quest | Target::QuestViewer => {
                    "ADB serial · leave blank for one USB headset"
                }
                Target::Xbox => "Xbox IP address · defaults to H2_XBOX",
            };
            if ui
                .input_text("##device-destination", &mut self.devices[slot])
                .hint(hint)
                .build()
            {
                self.error = None;
            }
            }
        }
        if matches!(action, Action::Build | Action::Install) {
            self.signing.show(
                ui,
                target,
                action,
                dialogs,
                self.checkout.as_ref().and_then(|p| p.as_ref().ok()),
            );
        }
    }

    /// The devices the last lookup found for `target`; picking one fills
    /// the destination. True when Refresh was pressed.
    fn detected_devices(&mut self, ui: &Ui, app: &App, target: Target) -> bool {
        let slot = self.device_slot();
        let scan = &app.device_build.scan;
        let scanning = scan.scanning();
        let refresh = controls::action_off(
            ui,
            "Refresh",
            "device-refresh",
            scanning.then_some("Looking for devices"),
        );
        if scanning {
            controls::same_line_if_fits(ui, "Looking for devices…");
            controls::readout(ui, "Looking for devices…", None);
        }
        if matches!(target, Target::Quest | Target::QuestViewer) {
            controls::note(
                ui,
                "Quest headsets are not listed. Leave blank for one USB headset, or enter the ADB serial.",
                None,
            );
            return refresh;
        }
        let Some(found) = &scan.found else { return refresh };
        let mut any = false;
        for (i, device) in found.devices.iter().enumerate() {
            if device.target != Some(target) {
                continue;
            }
            any = true;
            let kind = if device.simulator { "Simulator" } else { device.kind.as_str() };
            let os = if device.os.is_empty() { String::new() } else { format!(" {}", device.os) };
            let text = format!("{}  ·  {kind}{os}  ·  {}##device-found-{i}", device.name, device.state);
            let on = self.devices[slot].trim() == device.id;
            if ui.selectable_config(text).selected(on).build() {
                self.devices[slot] = device.id.clone();
                self.error = None;
            }
        }
        if !any {
            controls::note(
                ui,
                if target == Target::Xbox {
                    "No console configured. Start Studio with H2_XBOX set to the console address, or enter it below."
                } else {
                    "No paired device found. Connect it and press Refresh, or enter it below."
                },
                None,
            );
        }
        for note in &found.notes {
            controls::note(ui, note, Some(theme::ERROR));
        }
        refresh
    }

    /// Disc images and maps found on this Mac. A disc image fills the
    /// matching path; imported levels and packages are listed as held.
    fn detected_content(&mut self, ui: &Ui, app: &App) {
        use crate::device_discovery::Slot;
        let Some(found) = &app.device_build.scan.found else { return };
        if found.content.is_empty() {
            return;
        }
        let label = format!("Detected content ({})##device-content-found", found.content.len());
        if !theme::fold(ui, label, true) {
            return;
        }
        for (i, item) in found.content.iter().enumerate() {
            let Some(slot) = item.slot else {
                let note = match item.origin {
                    "store" => format!("{}  ·  imported; the build packs Halo 1 and Halo 3 from their ISOs", item.label),
                    "package" => format!("{}  ·  custom map; not carried by the device recipe", item.label),
                    _ => format!("{}  ·  a folder; the recipe takes a disc image", item.label),
                };
                controls::note(ui, &note, None);
                continue;
            };
            let field = match slot {
                Slot::Halo2 => &mut self.iso,
                Slot::MapPack => &mut self.mappack,
                Slot::Halo1 => &mut self.halo1,
                Slot::Halo3 => &mut self.halo3,
            };
            let on = field.trim() == item.path;
            if ui
                .selectable_config(format!("{}  ·  {}##device-content-{i}", item.label, item.path))
                .selected(on)
                .build()
            {
                *field = item.path.clone();
                self.error = None;
            }
        }
    }

    fn review(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        let action = ACTIONS[self.action];
        let target = PLATFORMS[self.platform];
        let apple = target.apple();
        let options = self.options();
        {
            let _font = ui.push_font(fonts.title);
            ui.text(LABELS[self.platform]);
        }
        if matches!(action, Action::Build | Action::Install) {
            let path = product(target);
            let artifact = path.file_name().unwrap_or_default().to_string_lossy();
            controls::readout(ui, &artifact, Some(theme::ACCENT));
            if ui.is_item_hovered() {
                ui.set_item_tooltip(path.display().to_string());
            }
            if target.takes_iso(action) {
                let mut content = vec!["Halo 2"];
                if options.external {
                    content[0] = "Disc supplied separately";
                } else {
                    if !matches!(options.mappack.trim(), "" | "off" | "false" | "no" | "0") {
                        content.push("Map Pack");
                    }
                    if !options.halo1.trim().is_empty() {
                        content.push("Halo 1");
                    }
                    if !options.halo3.trim().is_empty() {
                        content.push("Halo 3 MP");
                    }
                }
                controls::note(ui, &content.join("  ·  "), None);
            }
        }
        let label = match action {
            Action::Setup if apple => "Set up Xcode tools",
            Action::Setup => "Set up Android tools",
            Action::Build if apple && !options.team.is_empty() => "Build signed app",
            Action::Build if apple => "Build unsigned app",
            Action::Build if target == Target::Xbox => "Build signed MSIX",
            Action::Build => "Build APK",
            Action::Data if target == Target::Quest => "Transfer Quest pack",
            Action::Data => "Transfer disc images",
            Action::Reload => "Reload screen",
            Action::Install => {
                match target {
                    Target::Ios | Target::Tvos => controls::note(
                        ui,
                        "Xcode signs for the selected device and installs the app.",
                        None,
                    ),
                    Target::Xbox => controls::note(
                        ui,
                        "Enable Device Portal on the Xbox in Developer Mode.",
                        None,
                    ),
                    Target::Quest => controls::note(
                        ui,
                        "Close H2 Standalone and allow USB debugging. The disc transfer takes several GB.",
                        None,
                    ),
                    Target::QuestViewer => {
                        controls::note(ui, "Allow USB debugging on the headset.", None)
                    }
                }
                "Build, install and launch"
            }
            Action::Run => "Launch installed app",
            Action::Debug if apple => "Launch with console",
            Action::Debug if target == Target::Xbox => "Read Xbox diagnostics",
            Action::Debug => {
                controls::note(ui, "Open the app on the headset first.", None);
                "Read device logs"
            }
        };
        let command = options.preview(action);
        let reason = match &self.checkout {
            Some(Err(why)) => Some(why.as_str()),
            _ => self
                .signing
                .problem(target, action)
                .or_else(|| command.as_ref().err().map(String::as_str)),
        };
        if let Some(why) = reason {
            if action == Action::Reload
                && self.screen.trim().is_empty()
                && matches!(&self.checkout, Some(Ok(_)))
            {
                controls::note(ui, "Choose a .yaml screen to preview the command.", None);
            } else {
                states::failed(ui, "Device command unavailable", why);
            }
        }
        if controls::primary_action_off(ui, label, "device-start", reason) && reason.is_none() {
            self.error = app.device_build.start(options, action).err();
        }
        if let Ok(command) = command {
            controls::same_line_if_fits(ui, "Copy command");
            if controls::action(ui, "Copy command", "device-copy-command") {
                console::copy_text(ui, &command);
                toast::push("Copied command");
            }
            theme::group_header(ui, "Command");
            let _font = ui.push_font(fonts.code);
            ui.text_wrapped(command);
        }
        if let Some(Ok(path)) = &self.checkout {
            let path = path.to_string_lossy();
            let short = controls::fit_text(ui, &path, ui.content_region_avail()[0]);
            controls::readout(ui, &short, None);
            if ui.is_item_hovered() {
                ui.set_item_tooltip(&*path);
            }
        }
        self.output(ui, app, fonts);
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

fn disc_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("Disc image", &["iso", "xiso"])
}

fn path_input(
    ui: &Ui,
    label: &str,
    id: &str,
    hint: &'static str,
    value: &mut String,
    dialogs: bool,
    dialog: impl FnOnce() -> rfd::FileDialog,
) -> bool {
    let mut picked = false;
    // Reserve one column for the widest picker, even in API captures
    // where the file dialogs are unavailable. Stack on small windows.
    let column = theme::action_width(ui, "Map Pack…", theme::ButtonKind::Ghost) + 10.;
    let start = ui.cursor_pos()[0];
    let inline = ui.content_region_avail()[0] >= column + 160.;
    if dialogs {
        if controls::picker(ui, label, &format!("{id}-browse"))
            && let Some(path) = dialog().set_title(hint).pick_file()
        {
            *value = path.display().to_string();
            picked = true;
        }
    } else {
        ui.align_text_to_frame_padding();
        ui.text(label);
    }
    if inline {
        ui.same_line_with_pos(start + column);
    }
    ui.set_next_item_width(ui.content_region_avail()[0]);
    ui.input_text(format!("##{id}"), value).hint(hint).build() || picked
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
            assert_eq!(panel.options().preview(Action::Install).unwrap(), expected);
        }
        panel.platform = 0;
        assert_eq!(
            panel.options().preview(Action::Debug).unwrap(),
            "just ios-debug device=tablet"
        );
        assert_eq!(
            panel.options().preview(Action::Build).unwrap(),
            "just ios iso=game.iso mappack=extra.iso"
        );
        panel.external = true;
        panel.action = 1;
        assert_eq!(
            panel.options().preview(Action::Install).unwrap(),
            "just ios-install device=tablet iso=game.iso maps=external"
        );
        panel.action = 4;
        assert_eq!(
            panel.options().preview(Action::Data).unwrap(),
            "just ios-data device=tablet iso=game.iso mappack=extra.iso"
        );
        panel.platform = 2;
        assert_eq!(
            panel.options().preview(Action::Data).unwrap(),
            "just quest-data device=usb"
        );
        panel.action = 5;
        assert!(panel.options().preview(Action::Reload).is_err());
        for (platform, recipe) in [
            (0, "ios-reload device=tablet"),
            (1, "tvos-reload device=tv"),
            (4, "xbox-reload ip=192.168.1.23"),
        ] {
            panel.platform = platform;
            assert_eq!(
                panel.options().preview(Action::Reload).unwrap(),
                format!("just {recipe} screen=content/ui/screens/skulls.yaml")
            );
        }
    }

    #[test]
    fn device_builds_open_from_home_and_the_menu_without_starting_a_job() {
        use crate::app::commands::menu_bar::WindowItem;
        use crate::headless::Headless;
        use crate::script::{Button, Step};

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
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        h.step(&mut app, &click("Device builds###home-devices"))
            .unwrap();
        assert!(h.scene.find("##device-iso").is_ok());
        assert!(h.scene.find("##device-halo1").is_ok());
        assert!(h.scene.find("##device-halo3").is_ok());
        assert!(h.scene.find("##device-mappack").is_ok());
        assert!(h.scene.find("##device-destination").is_err());
        assert!(
            h.controls
                .iter()
                .any(|c| c.label == "Build unsigned app###device-start")
        );
        h.step(&mut app, &click("ISO in Files###device-content-1"))
            .unwrap();
        assert!(h.scene.find("##device-iso").is_ok());
        assert!(h.scene.find("##device-mappack").is_err());
        assert!(h.scene.find("##device-halo1").is_err());
        h.step(&mut app, &click("Data###device-task-4")).unwrap();
        assert!(h.scene.find("##device-mappack").is_ok());
        assert!(h.scene.find("##device-destination").is_ok());
        h.step(&mut app, &click("Quest###device-target-2")).unwrap();
        assert!(h.scene.find("##device-iso").is_err());
        assert!(h.scene.find("##device-mappack").is_err());
        assert!(h.scene.find("##device-destination").is_ok());
        assert!(
            h.controls
                .iter()
                .any(|c| c.label == "Transfer Quest pack###device-start")
        );
        h.step(&mut app, &click("Xbox###device-target-4")).unwrap();
        assert!(h.scene.find("Data###device-task-4").is_err());
        assert!(h.scene.find("##device-xbox-keys").is_ok());
        assert!(h.scene.find("##device-mappack").is_ok());
        assert!(
            h.controls
                .iter()
                .any(|c| c.label == "Build signed MSIX###device-start")
        );
        h.step(&mut app, &click("Reload###device-task-4")).unwrap();
        assert!(h.scene.find("##device-screen").is_ok());
        assert!(h.scene.find("##device-iso").is_err());
        assert!(h.scene.find("##device-destination").is_ok());
        h.step(&mut app, &click("Apple TV###device-target-1"))
            .unwrap();
        assert!(h.scene.find("##device-screen").is_ok());
        assert!(
            h.controls
                .iter()
                .any(|c| c.label == "Reload screen###device-start")
        );
        h.step(&mut app, &click("Quest viewer###device-target-3"))
            .unwrap();
        assert!(h.scene.find("##device-iso").is_err());
        assert!(h.scene.find("##device-mappack").is_err());
        assert!(h.scene.find("##device-screen").is_err());
        assert!(
            h.controls
                .iter()
                .all(|c| !c.label.starts_with("Reload###device-task-"))
        );
        h.step(&mut app, &click("Debug###device-task-3")).unwrap();
        assert!(h.scene.find("##device-destination").is_ok());
        h.step(&mut app, &click("Home###workspace-home-back"))
            .unwrap();
        assert!(h.scene.find("Device builds###home-devices").is_ok());
        app.window_menus.queued.push(WindowItem::DeviceBuilds);
        h.capture(&mut app, 3).unwrap();
        assert!(
            h.controls
                .iter()
                .any(|c| c.label == "Read device logs###device-start")
        );
        assert_eq!(app.device_build.state, State::Idle);
    }
}
