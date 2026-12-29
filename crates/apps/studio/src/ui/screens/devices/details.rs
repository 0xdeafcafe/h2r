//! Details: what a person seldom has to see. Which disc images go to a kind
//! of device and who signs the game, kept for each kind; the recipes one by
//! one, with the command each runs; and starting over.

use std::path::PathBuf;

use dear_imgui_rs::Ui;

use super::signing::Signing;
use super::{Devices, content, copied, fact, prop, said, target_of};
use crate::app::App;
use crate::app::device_hub::told;
use crate::device_build::{self, Action, Options, Target};
use crate::devices::{Ask, Device, Kind, Mend, Sends};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Len, Stick};
use crate::ui::kit::row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Details {
    /// Why the last thing done here failed.
    pub(super) error: Option<String>,
    pub(super) open: bool,
    /// The next frame scrolls to who signs the game.
    to_signing: bool,
    /// The kind whose choices are held here.
    kind: Option<Kind>,
    /// Those that are kept, and those shown, which are kept once no field
    /// has the keyboard.
    kept: Sends,
    sends: Sends,
    signing: Signing,
    /// The discs of the folder they are in.
    discs: content::Discs,
    /// The commands one by one are shown, and which of them.
    by_hand: bool,
    command: usize,
    /// The Quest's other app, which shows what this computer draws.
    viewer: bool,
    /// The screen of the game's UI that Reload sends.
    screen: String,
    /// Where the recipes are, read when Details is opened.
    root: Option<Result<PathBuf, String>>,
}

/// The recipes for `target`, in the order they are used.
fn actions(target: Target) -> impl Iterator<Item = Action> {
    let all = [Action::Setup, Action::Build, Action::Install, Action::Run, Action::Debug, Action::Data, Action::Reload];
    all.into_iter().filter(move |action| match action {
        Action::Setup => target.supports_setup(),
        Action::Data => target.supports_data(),
        Action::Reload => target.supports_reload(),
        _ => true,
    })
}

fn words(action: Action) -> &'static str {
    match action {
        Action::Setup => "Set up",
        Action::Build => "Build",
        Action::Install => "Install",
        Action::Run => "Run",
        Action::Debug => "Debug",
        Action::Data => "Send maps",
        Action::Reload => "Reload a screen",
    }
}

fn does(target: Target, action: Action) -> &'static str {
    match action {
        Action::Setup if target.apple() => "Checks Xcode, installs the parts it lacks and prepares Rust. Apple may ask you to sign in or accept a licence",
        Action::Setup => "Installs ADB and the Android tools, and makes the signing key. Android may ask you to accept its terms",
        Action::Build => "Builds the app and leaves it on this computer",
        Action::Install => "Builds the app, signs it, puts it on the device and starts it",
        Action::Run => "Starts the app that is on the device. Nothing is built",
        Action::Debug if target.apple() => "Starts the app and shows what it says",
        Action::Debug if target == Target::Xbox => "Reads the package, the startup report and the diagnostics",
        Action::Debug => "Shows what the app on the headset says",
        Action::Data if target.apple() => "Puts the disc and the maps beside an app that has none inside",
        Action::Data => "Copies the disc and the maps again and leaves the app as it is",
        Action::Reload => "Puts one screen of the game's UI into the build that is running",
    }
}

impl Details {
    pub(super) fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub(super) fn show_signing(&mut self) {
        (self.open, self.to_signing) = (true, true);
    }

    fn root(&self) -> Option<&PathBuf> {
        self.root.as_ref()?.as_ref().ok()
    }

    /// Holds what is kept for `kind`, as it is now.
    fn hold(&mut self, app: &App, kind: Kind) {
        if self.root.is_none() {
            self.root = Some(device_build::checkout());
        }
        let kept = app.devices.sends(kind);
        if self.kind != Some(kind) || kept != self.kept {
            self.signing.load(target_of(kind), &kept.team, &kept.xbox_keys);
            if kind.apple() && let Some(draft) = app.devices.tour.as_ref().and_then(|tour| tour.setup_team) {
                self.signing.show_draft(target_of(kind), draft);
            }
            self.kind = Some(kind);
            self.sends = kept.clone();
            self.kept = kept;
        }
    }

    /// The checks pane can show progress without seeing the typed ID.
    pub(super) fn team_count(&self, kind: Kind) -> Option<usize> {
        if self.kind != Some(kind) || !kind.apple() {
            return None;
        }
        self.signing.team_count(target_of(kind))
    }

    /// Keeps what was changed.
    pub(super) fn keep(&mut self, app: &mut App) {
        let Some(kind) = self.kind else { return };
        if kind.apple() {
            self.sends.team = self.signing.team(target_of(kind));
        } else if kind == Kind::Xbox {
            self.sends.xbox_keys = self.signing.xbox_folder.clone();
        }
        if self.sends != self.kept {
            match app.devices.set_sends(kind, self.sends.clone()) {
                Ok(()) => {
                    self.error = None;
                    self.kept = self.sends.clone();
                    // What a run stopped for was put right here.
                    let mended = app.devices.board.runs.iter().find(|run| {
                        let mend = run.trouble.as_ref().and_then(|t| t.mend.as_ref());
                        matches!(mend, Some(Mend::ChooseDisc | Mend::Signing)) && app.devices.board.device(&run.device).is_some_and(|d| d.kind == kind)
                    }).map(|run| run.device.clone());
                    if let Some(device) = mended {
                        let _ = app.ask_device(&Ask::Mended { device });
                    }
                }
                Err(_) => {
                    // Show the saved choice again and avoid retrying a failed write every frame.
                    self.signing.load(target_of(kind), &self.kept.team, &self.kept.xbox_keys);
                    self.sends = self.kept.clone();
                    self.error = Some("The device settings could not be saved. Check that the settings folder is writable.".into());
                }
            }
        }
    }

    /// The rows that say who signs the game for `kind`, on their own.
    pub(super) fn sign(&mut self, cx: &mut Cx<'_, '_>, kind: Kind, open_xcode: Option<Button<'_>>) -> bool {
        let ui = cx.ui;
        self.hold(cx.app, kind);
        let root = self.root().cloned();
        let open = self.signing.setup(ui, target_of(kind), cx.studio.dialogs, root.as_ref(), open_xcode);
        if !ui.is_any_item_active() {
            self.keep(cx.app);
        }
        if let Some(why) = &self.error {
            said(ui, Some(Level::Error), why);
        }
        open
    }

    pub(super) fn signing_checks(&mut self, cx: &Cx<'_, '_>, root: Option<PathBuf>) {
        self.signing.checks(cx.ui, cx.studio.dialogs, root);
    }

    /// What a recipe for `device` is given.
    fn options(&self, device: &Device, target: Target, action: Action) -> Options {
        let sends = self.sends.clone();
        Options {
            target,
            device: device.id.clone(),
            iso: sends.iso,
            mappack: sends.mappack,
            halo1: sends.halo1,
            halo3: sends.halo3,
            custom: Vec::new(),
            custom_data: String::new(),
            team: self.signing.team(target),
            signing_dir: self.signing.xbox_folder.clone(),
            external: sends.external && target.apple() && matches!(action, Action::Build | Action::Install),
            screen: self.screen.clone(),
        }
    }
}

impl Devices {
    pub(super) fn details(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let mut open = self.details.open;
        form::band(ui, "device-details", "Details", "What goes on it, who signs it, and by hand", &mut open);
        self.details.open = open;
        if !open {
            return;
        }
        self.details.hold(cx.app, device.kind);
        form::framed(ui, "device-details-form", || {
            if let Some(why) = &self.details.error {
                said(ui, Some(Level::Error), why);
            }
            row::group(ui, &format!("What goes on every {}", device.kind.words()));
            let root = self.details.root().cloned();
            let open_disc = cx.app.play_disc();
            let Details { sends, discs, .. } = &mut self.details;
            content::rows(ui, sends, discs, root.as_deref(), open_disc.as_deref(), cx.studio.dialogs);
            if std::mem::take(&mut self.details.to_signing) {
                ui.set_scroll_here_y(0.1);
            }
            row::group(ui, "Who signs it");
            self.details.signing.show(ui, target_of(device.kind), cx.studio.dialogs, root.as_ref());
            if !ui.is_any_item_active() {
                self.details.keep(cx.app);
            }
            self.over(cx, device);
            self.by_hand(cx, device);
        });
    }

    /// The recipes one by one: what Play does by itself.
    fn by_hand(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let mut open = self.details.by_hand;
        form::band(ui, "device-by-hand", "Commands", "What Play does, one at a time, for a terminal", &mut open);
        self.details.by_hand = open;
        if !open {
            return;
        }
        if let Some(Err(why)) = &self.details.root {
            said(ui, Some(Level::Error), &format!("There is no checkout to build from. {why}"));
            return;
        }
        let details = &mut self.details;
        if device.kind == Kind::Quest {
            let choices = [("The game", "The game itself, which needs no computer"), ("The viewer", "An app that shows what this computer draws")];
            let tip = Tip::new("App", "Which of the two apps for the headset the commands are about");
            prop("device-app", tip).form(ui, |_, _| {
                if let Some(to) = tabs::switch(ui, "device-app", &choices, usize::from(details.viewer)) {
                    details.viewer = to == 1;
                }
            });
        }
        let target = if device.kind == Kind::Quest && details.viewer { Target::QuestViewer } else { target_of(device.kind) };
        let all: Vec<Action> = actions(target).collect();
        details.command = details.command.min(all.len().saturating_sub(1));
        let action = all[details.command];
        if target.apple() && matches!(action, Action::Build | Action::Install) {
            content::packaging(ui, device.kind, &mut details.sends.external);
        }
        let options = details.options(device, target, action);
        let command = options.preview(action);
        let signs = details.signing.problem(target, action).map(str::to_owned);
        let off = command.as_ref().err().cloned().or(signs).or_else(|| cx.app.device_build.busy().then(|| "A command is running".to_owned()));
        let signed = matches!(action, Action::Build | Action::Install).then(|| details.signing.summary(target, action)).unwrap_or_default();
        let mut start = None;
        prop("device-command", Tip::new("Command", does(target, action)).note(&signed)).form(ui, |w, _| {
            let run = Button::new("device-command-run", "Run", does(target, action)).beside_field().off(off.as_deref());
            let run_w = run.natural(ui);
            let cells = [Len::REST, Len::Is(run_w), Len::Is(size::field())];
            layout::across(ui, [w, size::field()], &cells, space::icon(), |n, cell| match n {
                0 => {
                    let names: Vec<&str> = all.iter().map(|a| words(*a)).collect();
                    let combo = Combo::new("device-command", Tip::new("Command", "Which of them"), words(action), cell.width());
                    if let Some(to) = combo.choose(ui, &names, details.command) {
                        details.command = to;
                    }
                }
                1 => {
                    if run.width(cell.width()).show(ui) {
                        start = Some(action);
                    }
                }
                _ => {
                    let none = command.is_err().then_some("It needs something first");
                    if Tool::new("device-command-copy", Icon::Copy, "Copy the command", "It runs in the checkout").side(cell.width()).off(none).show(ui)
                        && let Ok(command) = &command
                    {
                        copied(ui, command);
                    }
                }
            });
        });
        said(ui, None, does(target, action));
        match &command {
            Ok(command) => said(ui, None, command),
            Err(why) => said(ui, Some(Level::Info), why),
        }
        if action == Action::Reload {
            let tip = Tip::new("Screen", "The screen of the game's UI that Reload sends: a .yaml of content/ui/screens");
            prop("device-screen", tip).form(ui, |w, _| {
                let browse = Button::new("device-screen-browse", "Choose…", "Picks the file").beside_field();
                let browse_w = if cx.studio.dialogs { browse.natural(ui) + space::icon() } else { 0.0 };
                bar::action_group_spaced(ui, space::icon(), |row| {
                    row.item(w - browse_w, |ui| TextField::new("device-screen", tip, "content/ui/screens/skulls.yaml", w - browse_w).show(ui, &mut details.screen));
                    if browse_w > 0.0
                        && row.show(browse)
                        && let Some(path) = FileDialog::new().add_filter("UI screen", &["yaml"]).set_title("Choose a screen").pick_file()
                    {
                        details.screen = path.display().to_string();
                    }
                });
            });
        }
        if let Some(action) = start {
            details.keep(cx.app);
            details.error = cx.app.device_build.start(options, action).err();
            if details.error.is_none() {
                cx.show_pane("log");
            }
        }
        if cx.app.device_build.action.is_some() {
            let last = super::log::told(&cx.app.device_build);
            fact(ui, "device-last", "Last command", "Its log is at the foot of the page", &last);
        }
    }

    fn over(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let busy = cx.app.devices.under_way(&device.id).is_some().then_some("The game is on its way there");
        let anew = "The next Play builds the app again and sends all of it. Levels are made again only where they changed";
        let gone = "It leaves the list until it is found again, and is linked again the next time. What is on it stays";
        let (mut clean, mut forget) = (false, false);
        prop("device-over", Tip::new("Start over", "For when something on it is stuck")).form(ui, |_, _| {
            bar::action_group_spaced(ui, space::icon(), |row| {
                clean = row.show(Button::new("device-clean", "Build it all again", anew).beside_field().off(busy));
                forget = row.show(Button::new("device-forget", "Forget this device", gone).beside_field().off(busy));
            });
        });
        if clean && self.ask(cx.app, &device.id, &Ask::Clean { device: device.id.clone() }) {
            crate::ui::toast::push(format!("The next Play on {} starts from nothing", device.name));
        }
        if forget && self.ask(cx.app, "", &Ask::Forget { device: device.id.clone() }) {
            if cx.app.devices.goes().device.as_deref() == Some(device.id.as_str()) {
                self.details.error = cx.app.play_on(None).err();
            }
            cx.app.devices.picked = None;
        }
        if let Some(when) = cx.app.device_build.done(target_of(device.kind), Action::Install).map(|d| told::ago(d.at)) {
            fact(ui, "device-installed", "Installed by hand", "When Install last ended well", &when);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::device_hub::stand_in;

    #[test]
    fn each_recipe_that_is_offered_has_a_command() {
        let details = Details { screen: "content/ui/screens/skulls.yaml".into(), ..Details::default() };
        for device in stand_in::devices() {
            for target in [target_of(device.kind), Target::QuestViewer] {
                if target == Target::QuestViewer && device.kind != Kind::Quest {
                    continue;
                }
                for action in actions(target) {
                    let made = details.options(&device, target, action).preview(action);
                    assert!(made.is_ok(), "{target:?} {action:?}: {made:?}");
                    assert!(!does(target, action).is_empty() && !words(action).is_empty());
                }
            }
        }
    }
}
