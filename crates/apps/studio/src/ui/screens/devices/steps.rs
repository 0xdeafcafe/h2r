//! The document: what the device is and where its jobs go, then a step to a
//! section, each with how it stands and the one button that does it. The
//! section holds what the step needs, why it can't start, its command and
//! how its job went.

use dear_imgui_rs::Ui;

use super::content::file_row;
use super::plan::{DETAILS, LABELS, Plan, STEPS, Step, TOOLS, clock, product, staged_line, start_label};
use super::{Devices, copied, fact, portrait_of, prop, said};
use crate::device_build::{self, Action, ContentMode, Target};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, Shown, TextField};
use crate::ui::kit::form::{self, Head, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{MenuRow, rule};
use crate::ui::kit::portrait;
use crate::ui::kit::row::group;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, text};
use crate::ui::shell::Cx;
use crate::theme;

/// The drawing at the top.
const ART: [f32; 2] = [104.0, 60.0];

/// A section of the document: a step, or one of the others under More.
struct Part {
    /// Its key: `device-step-build`.
    id: String,
    title: &'static str,
    words: String,
    level: Option<Level>,
    action: Option<Action>,
    /// It is the step to take next.
    next: bool,
}

/// What a step's button does.
pub(super) fn does(target: Target, action: Action) -> &'static str {
    match action {
        Action::Setup if target.apple() => "Checks Xcode, installs the parts it lacks and prepares Rust. Apple may ask you to sign in or accept a licence",
        Action::Setup => "Installs ADB and the Android tools, and makes the signing key. Android may ask you to accept its terms",
        Action::Build => "Builds the app and leaves it on this Mac",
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

/// What a step needs on the device before it is started.
fn needs(target: Target, action: Action) -> &'static str {
    match (action, target) {
        (Action::Install, Target::Xbox) => "Turn on Device Portal on the Xbox, in Developer Mode.",
        (Action::Install, Target::Quest) => {
            "Close the game on the headset and allow USB debugging. Several GB go over, so keep the headset awake until the game's first picture."
        }
        (Action::Install, Target::QuestViewer) => "Allow USB debugging on the headset.",
        (Action::Install, _) => "Xcode sees to the provisioning.",
        (Action::Debug, Target::Quest | Target::QuestViewer) => "Open the app on the headset first.",
        (Action::Data, Target::Quest) => "Close the game on the headset first. To change the disc, use Install.",
        (Action::Reload, Target::Xbox) => "It needs a running development build with agent-on, on a network you trust. Open the screen again to see it.",
        (Action::Reload, _) => "Leave the development build running, and open the screen again to see it.",
        _ => "",
    }
}

impl Devices {
    pub(super) fn steps(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        form::form(ui, "devices-steps", || {
            self.top(cx);
            if let Some(Err(why)) = &self.with.checkout {
                said(ui, Some(Level::Error), &format!("There is no checkout to build from. {why}"));
            }
            if let Some(why) = &self.with.error {
                said(ui, Some(Level::Error), why);
            }
            self.destination(cx);
            let target = self.with.target();
            let (next, _) = self.with.next_step(cx.app, target);
            group(ui, "Steps");
            for (n, step) in STEPS.into_iter().enumerate() {
                let (words, level) = self.with.step_words(cx.app, step);
                let action = step.action().filter(|a| *a != Action::Setup || target.supports_setup());
                let id = format!("device-step-{}", step.title().to_lowercase());
                self.part(cx, n, &Part { id, title: step.title(), words, level, action, next: next == Some(step) });
            }
            group(ui, "More");
            for (n, action) in TOOLS.into_iter().enumerate() {
                let there = match action {
                    Action::Data => target.supports_data(),
                    Action::Reload => target.supports_reload(),
                    _ => true,
                };
                if there {
                    let (words, level) = self.with.job_words(cx.app, action).unwrap_or_default();
                    let title = match action {
                        Action::Debug => "Debug",
                        Action::Data => "Data",
                        _ => "Reload",
                    };
                    let id = format!("device-tool-{}", action.name());
                    self.part(cx, STEPS.len() + n, &Part { id, title, words, level, action: Some(action), next: false });
                }
            }
        });
    }

    /// The device: its drawing, what it is, and what is on it.
    fn top(&self, cx: &Cx<'_, '_>) {
        let ui = cx.ui;
        let target = self.with.target();
        let [x, y] = ui.cursor_screen_pos();
        portrait::draw(ui, portrait_of(target), [x + space::EDGE + ART[0] * 0.5, y + space::EDGE + ART[1] * 0.5], ART, false);
        let at = x + ART[0] + 3.0 * space::EDGE;
        let room = (x + ui.content_region_avail()[0] - at).max(1.0);
        let dl = theme::paint();
        {
            let _bold = theme::push_bold(ui);
            text(ui, &dl, at, y + space::EDGE, size::ROW, room, t::TEXT, LABELS[self.with.platform]);
        }
        let (on_it, level) = self.with.on_it(cx.app, target);
        let ink = level.map_or(t::DIM, Level::colour);
        text(ui, &dl, at, y + space::EDGE + size::ROW, size::ROW, room, t::DIM, DETAILS[self.with.platform]);
        text(ui, &dl, at, y + space::EDGE + 2.0 * size::ROW, size::ROW, room, ink, &on_it);
        end_at(ui, [x, y + ART[1] + 2.0 * space::EDGE]);
    }

    /// Where the jobs go: for Apple the devices the last look found, or a
    /// name that is typed; the Quest's serial and the Xbox's address.
    fn destination(&mut self, cx: &Cx<'_, '_>) {
        let (ui, app) = (cx.ui, &*cx.app);
        let target = self.with.target();
        let slot = self.with.device_slot();
        let link = self.with.link(app, target);
        let found = app.device_build.scan.found.as_ref();
        if target.apple() {
            let typed = self.with.devices[slot].trim().to_owned();
            let of: Vec<_> = found.map(|f| f.devices.iter().filter(|d| d.target == Some(target)).collect()).unwrap_or_default();
            let is = |d: &crate::device_discovery::Device| d.id == typed || d.aliases.contains(&typed);
            let picked = of.iter().find(|d| is(d));
            let shown = match picked {
                Some(d) => format!("{}, {} {}", d.name, d.kind, d.os).trim_end().to_owned(),
                // Short: at 1100 wide the field is under 100 across.
                None if typed.is_empty() => "Paired one".to_owned(),
                None => typed.clone(),
            };
            let tip = Tip::new("Goes to", "The device Install, Run and Debug work on. The ones listed are paired with this Mac");
            let mut to = None;
            let mut by_hand = self.with.manual[slot] || (!typed.is_empty() && picked.is_none());
            Property { note: &link.words, ..prop("device-pick", tip) }.form(ui, |w, _| {
                Combo::new("device-pick", tip, &shown, w).list(ui, || {
                    let one = MenuRow::new("device-any", "The one that is paired").does("Takes the paired device while there is only one");
                    if one.radio(typed.is_empty() && !by_hand).show(ui) {
                        to = Some(String::new());
                    }
                    for d in &of {
                        let kind = if d.simulator { "Simulator" } else { d.kind.as_str() };
                        let does = format!("{kind} {}, {}", d.os, d.state);
                        if MenuRow::new(&format!("device-found-{}", d.id), &d.name).does(&does).radio(is(d)).off(d.unavailable.as_deref()).show(ui) {
                            to = Some(d.id.clone());
                        }
                    }
                    rule(ui);
                    if MenuRow::new("device-manual", "Type its name…").does("Opens a field for a name, an identifier or a UDID").radio(by_hand).show(ui) {
                        by_hand = true;
                        self.with.manual[slot] = true;
                    }
                });
            });
            if let Some(to) = to {
                self.with.devices[slot] = to;
                self.with.manual[slot] = false;
                self.with.error = None;
                by_hand = false;
            }
            if by_hand {
                self.destination_field(ui, slot, "Name or UDID", "A paired device's name, identifier or UDID", "Blank takes the one that is paired", "");
            }
            if let Some(found) = found
                && !of.iter().any(|d| d.unavailable.is_none())
            {
                let words = if found.apple_listed { "No paired device can take it. Connect one, then look again." } else { "The devices could not be listed. Type the name of one." };
                said(ui, Some(Level::Warning), words);
            }
        } else if target == Target::Xbox {
            self.destination_field(ui, slot, "Address", "The console's address on the network, as Device Portal shows it", "The one in H2_XBOX", &link.words);
            if !link.ready {
                said(ui, Some(Level::Warning), "Type the console's address, or start ick with H2_XBOX set to it.");
            }
        } else {
            self.destination_field(ui, slot, "Headset", "Its ADB serial. Both Quest apps go to the same headset", "Blank takes the one on USB", &link.words);
        }
        for note in found.iter().flat_map(|f| &f.notes) {
            said(ui, Some(Level::Error), note);
        }
    }

    fn destination_field(&mut self, ui: &Ui, slot: usize, name: &str, does: &str, hint: &str, note: &str) {
        let tip = Tip::new(name, does);
        let mut typed = false;
        Property { note, ..prop("device-destination", tip) }.form(ui, |w, _| {
            typed = TextField::new("device-destination", tip, hint, w).show(ui, &mut self.with.devices[slot]);
        });
        if typed {
            self.with.error = None;
        }
    }

    /// Section `n`, folded or open as it was left. Until then it is open
    /// while its job runs or after that failed, and while it is next and
    /// needs something.
    fn part(&mut self, cx: &mut Cx<'_, '_>, n: usize, part: &Part) {
        let ui = cx.ui;
        let target = self.with.target();
        let plan = part.action.map(|a| self.with.plan(cx.app, a));
        let job = &cx.app.device_build;
        let mine = part.action.is_some() && job.target == target && job.action == part.action;
        let running = mine && job.busy();
        let blocked = plan.as_ref().is_none_or(|p| p.reason.is_some());
        let mut open = self.open[n].unwrap_or(running || (mine && part.level == Some(Level::Error)) || (part.next && blocked));
        let before = open;
        let stop_id = format!("{}-stop", part.id);
        let start_id = part.action.map_or(String::new(), |a| format!("device-start-{}", a.name()));
        let button = match (&plan, part.action) {
            _ if running => Some(Button::new(&stop_id, "Stop", "Ends the job. What it has done so far stays").icon(Icon::Stop)),
            (Some(p), Some(a)) => {
                let button = Button::new(&start_id, start_label(target, a, &p.options), does(target, a)).off(p.reason.as_deref());
                Some(if part.next { button.tone(Tone::Primary).key(Bound::Own("N")) } else { button })
            }
            _ => None,
        };
        let note = match part.next && !running {
            true if part.words.is_empty() => "Next".to_owned(),
            true => format!("Next. {}", part.words),
            false => part.words.clone(),
        };
        let head = Head {
            id: &part.id,
            words: part.title,
            note: &note,
            ink: Some(part.level.map_or(t::BUTTON_LINE, Level::colour)),
            here: false,
            tools_w: button.as_ref().map_or(0.0, |b| b.natural(ui) + space::EDGE),
        };
        let mut pressed = false;
        head.show(ui, &mut open, |_| (), || pressed = button.as_ref().is_some_and(|b| b.show(ui)), || {
            if running {
                feedback::progress(ui, ui.content_region_avail()[0], None);
            }
            match (n, part.action) {
                (0, None) => said(ui, None, "Put the console in Developer Mode, turn on Device Portal, and keep it on a network you trust."),
                (1, _) => self.content(cx),
                (_, Some(action)) => self.about(cx, action, plan.as_ref()),
                _ => {}
            }
            if let (Some(plan), Some(action)) = (&plan, part.action) {
                self.job(cx, action, plan, mine);
            }
        });
        if open != before {
            self.open[n] = Some(open);
        }
        if !pressed {
            return;
        }
        if running {
            self.with.error = cx.app.device_build.cancel().err();
        } else if let (Some(plan), Some(action)) = (plan, part.action) {
            self.start(cx, action, plan);
        }
    }

    /// Start `action` as `plan` has it, and bring its log up.
    pub(super) fn start(&mut self, cx: &mut Cx<'_, '_>, action: Action, plan: Plan) {
        self.with.staged = plan.sends.map(|(total, _)| total);
        self.with.error = cx.app.device_build.start(plan.options, action).err();
        if self.with.error.is_none() {
            self.pick.clear();
            cx.show_pane("log");
        }
    }

    fn content(&mut self, cx: &Cx<'_, '_>) {
        self.with.content_rows(cx.ui, cx.studio.dialogs);
        let found = cx.app.device_build.scan.found.as_ref();
        self.with.missing_picks(cx.ui, found, "device-custom-missing");
        if self.with.target().takes_iso(Action::Build) {
            said(cx.ui, None, "On this Mac, at the right, has the discs, levels and maps found here.");
        }
    }

    /// What `action` needs and changes, apart from its command.
    fn about(&mut self, cx: &Cx<'_, '_>, action: Action, plan: Option<&Plan>) {
        let ui = cx.ui;
        let target = self.with.target();
        let dialogs = cx.studio.dialogs;
        match action {
            Action::Build => {
                let path = product(target);
                let whole = self.with.root().map_or_else(|| path.clone(), |r| r.join(&path)).display().to_string();
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                fact(ui, "device-output", "Makes", &whole, &name);
                let root = self.with.root();
                self.with.signing.show(ui, target, dialogs, root.as_ref());
            }
            Action::Install => {
                let signed = self.with.signing.summary(target, action);
                fact(ui, "device-signed", "Signed by", "Who signs it. The Build step changes it", &signed);
                let job = &cx.app.device_build;
                let other_key = job.target == target
                    && job.action == Some(action)
                    && job.log.iter().any(|line| line.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE"));
                if other_key {
                    let words = "Another Mac's debug key signed the app on the headset, and only that key can update it. \
                                 Export the key on that Mac, import it under Build here, then install again.";
                    said(ui, Some(Level::Warning), words);
                }
            }
            Action::Data if target.apple() => self.data(cx, plan),
            Action::Reload => self.reload(ui, dialogs),
            _ => {}
        }
        let needs = needs(target, action);
        if !needs.is_empty() {
            said(ui, None, needs);
        }
    }

    /// Data's question about the app on the device: whether its files are
    /// inside it. An install from here answers it; otherwise it is asked,
    /// and Data stays off until it is (`device_build::data_refusal`).
    fn data(&mut self, cx: &Cx<'_, '_>, plan: Option<&Plan>) {
        let ui = cx.ui;
        let target = self.with.target();
        let external = device_build::external_words(target);
        let name = "It was built as";
        match self.with.installed_mode(cx.app) {
            (Some(mode), true) => {
                let words = if mode == ContentMode::Bundled { "Bundled" } else { external };
                fact(ui, "device-installed", name, "How the app on the device was built. It was installed from here", words);
            }
            (picked, _) => {
                let on = match picked {
                    None => 0,
                    Some(ContentMode::Bundled) => 1,
                    Some(ContentMode::External) => 2,
                };
                let choices = [
                    ("Not sure", "Data stays off until this is answered"),
                    ("Bundled", "The game's files are inside the app, which takes no others"),
                    (external, "The app has no game files inside, and takes the ones sent to it"),
                ];
                let tip = Tip::new(name, "How the app on the device was built. It was not installed from here, so ick can't tell");
                let mut to = None;
                prop("device-installed", tip).form(ui, |_, _| to = tabs::switch(ui, "device-installed", &choices, on));
                if let Some(to) = to {
                    self.with.installed = [None, Some(ContentMode::Bundled), Some(ContentMode::External)][to];
                    self.with.error = None;
                }
            }
        }
        if let Some((_, line)) = plan.and_then(|p| p.sends.as_ref()) {
            said(ui, None, line);
        }
        // A Bundled app takes maps only from an install: the way there, with
        // the disc and the maps picked kept.
        if self.with.installed_mode(cx.app).0 == Some(ContentMode::Bundled) {
            let mut go = false;
            let tip = Tip::new("Instead", "An app with its files inside takes new ones only when it is installed again");
            prop("device-instead", tip).form(ui, |_, _| {
                let does = "Goes to Install, with the disc and the maps you picked";
                go = Button::new("device-install-instead", "Install it with these maps", does).show(ui);
            });
            if go {
                self.with.external = false;
                self.open[3] = Some(true);
                self.open[STEPS.len() + 1] = Some(false);
                self.with.error = None;
            }
        }
        said(ui, None, "Close the app on the device first. It checks what was sent when it next opens.");
    }

    fn reload(&mut self, ui: &Ui, dialogs: bool) {
        let path = self.with.screen.trim();
        let name = device_build::screen_name(path).map(str::to_owned);
        let after = match (&name, path.is_empty()) {
            (_, true) => String::new(),
            (Ok(name), _) => name.clone(),
            (Err(_), _) => "Not a screen".to_owned(),
        };
        let checkout = self.with.root();
        let dialog = dialogs.then(|| {
            let dialog = FileDialog::new().add_filter("UI screen", &["yaml"]);
            match checkout {
                Some(root) => dialog.set_directory(root.join("content/ui/screens")),
                None => dialog,
            }
        });
        let tip = Tip::new("Screen", "The screen of the game's UI to send: a .yaml of content/ui/screens");
        if file_row(ui, "device-screen", tip, "content/ui/screens/skulls.yaml", &mut self.with.screen, &after, dialog) {
            self.with.error = None;
        }
    }

    /// Why `action` can't start, its command, and how its job went.
    fn job(&mut self, cx: &mut Cx<'_, '_>, action: Action, plan: &Plan, mine: bool) {
        use device_build::State;
        let ui = cx.ui;
        let busy = cx.app.device_build.busy();
        if let Some(why) = plan.reason.as_ref().filter(|_| !busy) {
            said(ui, Some(Level::Warning), why);
        }
        // A custom map pick the last look does not offer: the refusal's way
        // out, beside it.
        if plan.custom_refused {
            let found = cx.app.device_build.scan.found.as_ref();
            self.with.missing_picks(ui, found, &format!("device-custom-missing-{}", action.name()));
        }
        if let Ok(command) = &plan.command {
            let id = format!("device-command-{}", action.name());
            let tip = Tip::new("Command", "What runs in the checkout. A press copies it").note(command);
            prop(&id, tip).form(ui, |w, _| {
                if Shown::opens(&id, tip, command, w).show(ui).clicked {
                    copied(ui, command);
                }
            });
        }
        let job = &cx.app.device_build;
        if !mine || job.state == State::Idle {
            return;
        }
        let level = match job.state {
            State::Running => Level::Info,
            State::Succeeded => Level::Done,
            State::Failed => Level::Error,
            _ => Level::Warning,
        };
        let done = job.state == State::Succeeded;
        let words = match (done, action) {
            (true, Action::Data) if job.target.apple() => staged_line(self.with.staged.as_deref()),
            (true, Action::Data) => "All of it is over. Start the app again with Run.".to_owned(),
            (true, Action::Reload) => "It is there. Open the screen again in the game to see it.".to_owned(),
            _ => super::log::told(job),
        };
        said(ui, Some(level), &words);
        let made = done && matches!(action, Action::Build | Action::Install);
        let took = clock(job.elapsed_s());
        let (mut log, mut reveal) = (false, false);
        let last = format!("device-last-{}", action.name());
        prop(&last, Tip::new("Last run", "The job this step ran last").note(&took)).form(ui, |_, _| {
            log = Button::new("device-show-log", "Show the log", "Brings the log to the foot of the page").icon(Icon::Console).show(ui);
            if made {
                ui.same_line_with_spacing(0.0, space::WORD);
                reveal = Button::new("device-reveal", "Show the app", "Opens the folder it was built in").icon(Icon::FolderOpen).show(ui);
            }
        });
        if log {
            cx.show_pane("log");
        }
        if reveal && let Some(root) = self.with.root() {
            let output = root.join(product(self.with.target()));
            if output.exists() {
                cx.actions.push(crate::app::Action::RevealPath(output.display().to_string()));
            } else {
                self.with.error = Some(format!("It is not at {} any more", output.display()));
            }
        }
    }

    /// The next step's button, from the bar or by its key: Content opens,
    /// and one that can't start opens and says why.
    pub(super) fn next(&mut self, cx: &mut Cx<'_, '_>) {
        let target = self.with.target();
        let Some(step) = self.with.next_step(cx.app, target).0 else { return };
        let n = STEPS.iter().position(|s| *s == step).unwrap_or(0);
        let plan = step.action().map(|a| (a, self.with.plan(cx.app, a)));
        match plan {
            Some((action, plan)) if plan.reason.is_none() => self.start(cx, action, plan),
            Some((_, plan)) => {
                self.open[n] = Some(true);
                cx.app.info(plan.reason.unwrap_or_default());
            }
            None => self.open[n] = Some(true),
        }
    }

    /// The step to take next, its button's words and why it can't be
    /// pressed.
    pub(super) fn next_button(&self, cx: &Cx<'_, '_>) -> (&'static str, &'static str, Option<String>) {
        let target = self.with.target();
        match self.with.next_step(cx.app, target).0 {
            Some(Step::Content) | None => ("Choose the Halo 2 disc", "Opens Content, where the disc images are", None),
            Some(step) => {
                let action = step.action().unwrap_or(Action::Build);
                let plan = self.with.plan(cx.app, action);
                (start_label(target, action, &plan.options), does(target, action), plan.reason)
            }
        }
    }
}
