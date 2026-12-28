//! The set-up of a device: the kinds there are, and for one of them what it
//! needs, a step at a time. A step ticks itself off when it is seen to be
//! done; one that can't be seen from here is the person's to say.

use std::time::Instant;

use dear_imgui_rs::Ui;
use crate::ui::kit::bar::End;
use crate::ui::kit::button::Tool;
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::row::facts;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::words;

use super::{Devices, PAD};
use crate::app::device_hub::told;
use crate::devices::{Ask, Kind, Met, Need, SetUp};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::row::Row;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{TextField, returned};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::start::{self, STEP_WORDS, Stage};
use crate::ui::kit::things::Banner;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, text};
use crate::ui::kit::words::{Words, paragraph};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct State {
    /// The code or the address, as it is typed.
    typed: String,
    kind: Option<Kind>,
    began: Option<Instant>,
    before: Vec<(Need, &'static str)>,
    changes: Vec<(String, String)>,
    pick: Pick,
    root: Option<std::path::PathBuf>,
}

fn outcome(met: &Met) -> &'static str {
    match met {
        Met::Yes(_) => "Done",
        Met::No => "Needed",
        Met::Never(_) => "Unavailable",
        Met::Unseen => "Check on device",
        Met::Looking => "Checking",
        Met::Doing(_) => "In progress",
    }
}

fn label(need: Need) -> &'static str {
    match need {
        Need::Tools => "Build tools",
        Need::Connect => "Connection",
        Need::Trust => "Trust",
        Need::DeveloperMode => "Developer Mode",
        Need::Signing => "Team",
        Need::PairCode => "Pairing",
        Need::UsbDebugging => "USB debugging",
        Need::Link => "Game access",
        Need::Address => "Address",
        Need::Disc => "Halo 2 disc",
    }
}

impl State {
    // Keep only transitions between fixed labels. Tool output and typed
    // values must never become part of this history or its clipboard text.
    pub(super) fn observe(&mut self, now: &SetUp) {
        if self.kind != Some(now.kind) {
            *self = Self { kind: Some(now.kind), root: crate::device_build::checkout().ok(), ..Self::default() };
        }
        let elapsed = self.began.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
        let states: Vec<_> = now.needs.iter().map(|(need, met)| (*need, outcome(met))).collect();
        if self.before.is_empty() {
            self.changes.push((told::clock(elapsed), format!("Checking {}", now.kind.words())));
        }
        for &(need, state) in &states {
            if !self.before.contains(&(need, state)) && (!self.before.is_empty() || state == "Done") {
                self.changes.push((told::clock(elapsed), format!("{} · {state}", label(need))));
            }
        }
        if self.changes.len() > 200 {
            self.changes.drain(..self.changes.len() - 200);
            self.pick.clear();
        }
        self.before = states;
    }
}

/// The first connection differs from reconnecting a paired device.
pub(super) fn connect(ui: &Ui) {
    let apple = told::kind_off(Kind::Phone, host_shell::host()).is_none();
    if apple {
        words::group_header(ui, "iPhone or iPad");
        super::said(ui, None, "Connect it by USB, unlock it and tap Trust when asked.");
        words::group_header(ui, "Apple TV");
        super::said(ui, None, "Join the same network and open Settings > Remotes and Devices > Remote App and Devices.");
    }
    words::group_header(ui, "Quest");
    super::said(ui, None, "Connect it by USB and put it on to see the prompts.");
    words::group_header(ui, "Xbox");
    super::said(ui, None, "Open Dev Home on the console and find its network address.");
}

impl Devices {
    pub(super) fn checks(&self, cx: &Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(now) = &cx.app.devices.board.set_up else {
            super::said(ui, None, "Pick a kind of device to see what it needs.");
            return;
        };
        words::group_header(ui, "On this computer");
        for (need, met) in &now.needs {
            facts::kv(ui, label(*need), outcome(met));
            if *need == Need::Signing && now.next() == Some(*need)
                && let Some(n) = self.details.team_count(now.kind)
            {
                facts::kv(ui, "Team ID", &format!("{n} of 10 characters"));
            }
        }
        words::group_header(ui, "Disc images");
        super::content::defaults(ui, cx.app.devices.sends(now.kind), self.setup.root.as_deref());
        super::said(ui, None, "Change which disc images to send in Details.");
    }

    pub(super) fn setup_log(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let changes = &self.setup.changes;
        let pick = &mut self.setup.pick;
        let mut copy = pick.keys(ui, cx.focused);
        bar::pane_tools(ui, cx.room[0], size::TOOL, |end| match end {
            End::Left => bar::said(ui, "Time since setup began"),
            End::Right => {
                let name = pick.copy_words(changes.len(), "Copy setup history");
                copy |= Tool::new("setup-copy", Icon::Copy, &name, "Copies check names, times and outcomes")
                    .off(changes.is_empty().then_some("No checks yet")).key(Bound::Own("Cmd+C")).show(ui);
            }
        });
        let reveal = pick.navigate(ui, cx.focused, changes.len());
        lines::list(ui, "##setup-changes", [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)], changes.len(), true, reveal, |n| {
            let (time, words) = &changes[n];
            copy |= lines::copy_row(ui, "setup-event", n, pick, time, words, t::TEXT, false);
        });
        if copy && !changes.is_empty() {
            let lines = pick.of(changes).unwrap_or(changes).iter().map(|(time, words)| format!("{time}  {words}")).collect::<Vec<_>>();
            super::copied(ui, &lines.join("\n"));
        }
    }

    pub(super) fn setup_page(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.devices.board.set_up.clone() {
            None => self.kinds(cx),
            Some(now) => self.steps(cx, &now),
        }
        self.refused(cx.ui, "");
    }

    /// A head and a line about it.
    fn title(&self, cx: &Cx<'_, '_>, words: &str, about: &str) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + PAD, y + PAD]);
        ui.group(|| Words::Title.show(ui, &cx.studio.fonts, words));
        ui.set_cursor_screen_pos([x + PAD, ui.item_rect_max()[1] + space::ICON]);
        ui.group(|| paragraph(ui, about, t::DIM, (ui.content_region_avail()[0] - PAD).min(size::FORM_W + size::FORM_LABEL_W)));
        end_at(ui, [x, ui.item_rect_max()[1] + PAD]);
    }

    pub(super) fn kinds(&mut self, cx: &mut Cx<'_, '_>) {
        self.title(cx, "Set up a device", "Choose what to play on. Setup checks the connection and guides you through each step.");
        let ui = cx.ui;
        let width = (ui.content_region_avail()[0] - 2.0 * PAD).min(size::FORM_W);
        let host = host_shell::host();
        let mut picked = None;
        for kind in Kind::ALL {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + PAD, y]);
            let id = format!("device-kind-{}", kind.key());
            let off = told::kind_off(kind, host).or_else(|| (!cx.app.devices.has_machine()).then(|| "Device setup is unavailable here".into()));
            let (icon, note) = match kind {
                Kind::Phone | Kind::Tablet => (Icon::Device, "Touch or controller"),
                Kind::AppleTv => (Icon::Device, "Controller"),
                Kind::Quest => (Icon::Headset, "Standalone VR"),
                Kind::Xbox => (Icon::Controller, "Series X or S"),
            };
            let note = match (cx.app.devices.has_machine(), off.is_some()) {
                (false, _) => "Setup unavailable",
                (true, true) => "Needs a Mac",
                _ => note,
            };
            let on = Row::new(&id, kind.words()).list().icon(icon).note(note).off(off.as_deref())
                .does("Start setup for this device").show_width(ui, width);
            end_at(ui, [x, on.at.max[1]]);
            if on.clicked {
                picked = Some(kind);
            }
        }
        if let Some(kind) = picked {
            self.set_up(cx.app, kind);
        }
    }

    fn steps(&mut self, cx: &mut Cx<'_, '_>, now: &SetUp) {
        let ui = cx.ui;
        let kind = now.kind;
        let done = now.device.as_deref().and_then(|id| cx.app.devices.board.device(id)).cloned();
        let words = match &done {
            Some(device) => format!("{} is ready", device.name),
            None => format!("Set up the {}", kind.words()),
        };
        let left = now.needs.iter().filter(|(_, met)| !matches!(met, Met::Yes(_))).count();
        let about = match left {
            0 => "All checks passed".to_owned(),
            1 => "One step left".to_owned(),
            n => format!("{n} steps left"),
        };
        self.title(cx, &words, &about);
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + PAD, y]);
        let played = bar::action_group_spaced(ui, space::word(), |row| {
            if let Some(device) = &done {
                let words = format!("Play on {}", device.name);
                let play = Button::new("device-setup-play", &words, "Builds the game, sends it there and starts it").icon(Icon::Play).tone(Tone::Primary).big();
                if row.show(play.off(cx.app.devices.play_off(device).as_deref())) {
                    self.pick(cx.app, &device.id);
                    self.ask(cx.app, "", &Ask::LeaveSetUp);
                    self.play(cx.app, device);
                    return true;
                }
            }
            let (words, does) = if done.is_some() { ("Done", "Shows the device") } else { ("Leave for later", "What is done stays done, and Add a device goes on from here") };
            if row.show(Button::new("device-setup-leave", words, does)) {
                self.adding = false;
                if let Some(device) = &done {
                    self.pick(cx.app, &device.id);
                    self.ask(cx.app, "", &Ask::LeaveSetUp);
                }
            }
            if done.is_none() && row.show(Button::new("device-setup-other", "Another kind", "Goes back to the kinds of device")) {
                self.ask(cx.app, "", &Ask::LeaveSetUp);
            }
            false
        });
        if played {
            return;
        }
        end_at(ui, [x, ui.item_rect_max()[1] + PAD]);
        if let Some(trouble) = &now.trouble {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + PAD, y]);
            let width = ui.content_region_avail()[0] - PAD;
            Banner { level: Level::Error, words: &trouble.what, amount: "", bar: None, about: &trouble.todo, note: "", acts: &[] }.show(ui, width);
            end_at(ui, [x, ui.item_rect_max()[1] + PAD]);
        }
        let next = now.next();
        for (n, (need, met)) in now.needs.iter().enumerate() {
            self.step(cx, kind, n, *need, met, next == Some(*need));
        }
    }

    /// One need: what it is and how it is met, and while it is the next what
    /// does it.
    fn step(&mut self, cx: &mut Cx<'_, '_>, kind: Kind, n: usize, need: Need, met: &Met, next: bool) {
        let ui = cx.ui;
        let width = ui.content_region_avail()[0];
        let (stage, about) = match met {
            Met::Yes(_) => (Stage::Done, ""),
            _ if next => (Stage::Next, told::need_how(need, kind)),
            _ => (Stage::Later, ""),
        };
        start::step_open(ui, n, stage, told::need(need, kind), about, width);
        let [x, y] = ui.cursor_screen_pos();
        if next {
            ui.set_cursor_screen_pos([x + STEP_WORDS, y]);
            let room = (width - STEP_WORDS - PAD).max(40.0);
            ui.group(|| self.meet(cx, kind, need, met, room));
            end_at(ui, [x, ui.item_rect_max()[1] + PAD]);
            if need == Need::Signing {
                self.details.sign(cx, kind);
            }
        }
        start::rule(ui, width);
    }

    /// How the next need stands, and what does it.
    fn meet(&mut self, cx: &mut Cx<'_, '_>, kind: Kind, need: Need, met: &Met, room: f32) {
        let ui = cx.ui;
        let x = ui.cursor_screen_pos()[0];
        match met {
            Met::Doing(words) => {
                feedback::message(ui, Level::Info, words, room);
                feedback::progress(ui, room.min(size::FORM_W), None);
                return;
            }
            Met::Never(why) => return feedback::explain(ui, Level::Error, why, room),
            Met::Looking => looks(ui, room, "Looking"),
            Met::No if need.typed() || told::need_act(need, kind).is_some() => {}
            Met::No => looks(ui, room, "ick looks for it, and goes on when it is done"),
            Met::Unseen | Met::Yes(_) => {}
        }
        ui.set_cursor_screen_pos([x, ui.cursor_screen_pos()[1]]);
        let act = told::need_act(need, kind);
        let mut go = false;
        bar::action_group_spaced(ui, space::icon(), |row| {
            if need.typed() {
                let (name, hint) = if need == Need::PairCode { ("Code", "123456") } else { ("Address", "192.168.1.20") };
                let tip = Tip::new(name, told::need_how(need, kind));
                let width = (room * 0.5).min(180.0);
                row.item(width, |ui| TextField::new("device-need-typed", tip, hint, width).show(ui, &mut self.setup.typed));
                go = returned(ui) && !self.setup.typed.trim().is_empty();
            }
            if let Some((words, does)) = act {
                let empty = need.typed() && self.setup.typed.trim().is_empty();
                let off = empty.then_some(if need == Need::PairCode { "Type the code the Apple TV shows" } else { "Type its address" });
                go |= row.show(Button::new("device-need-act", words, does).tone(Tone::Primary).off(off));
            }
            if go {
                self.need(cx, kind, need);
            }
            if *met == Met::Unseen && act.is_none() && !need.typed() {
                let does = "ick can't see this one from here, so you say when it is done";
                if row.show(Button::new("device-need-said", "It is done", does).tone(if act.is_none() { Tone::Primary } else { Tone::default() })) {
                    self.ask(cx.app, "", &Ask::Said { kind, need });
                }
            }
        });
    }

    fn need(&mut self, cx: &mut Cx<'_, '_>, kind: Kind, need: Need) {
        let typed = match need {
            Need::Disc if self.choose_disc(cx, kind) => cx.app.devices.sends(kind).iso,
            Need::Disc => return,
            _ if need.typed() => std::mem::take(&mut self.setup.typed).trim().to_owned(),
            _ => String::new(),
        };
        self.ask(cx.app, "", &Ask::Need { kind, need, typed });
    }
}

/// Something is waited for: a line of words over one that moves.
fn looks(ui: &Ui, room: f32, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    text(ui, &crate::theme::paint(), x, y, size::ROW, room, t::DIM, words);
    ui.set_cursor_screen_pos([x, y + size::ROW]);
    feedback::progress(ui, room.min(size::FORM_W * 0.5), None);
    end_at(ui, [x, y + size::ROW + space::EDGE]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_excludes_the_values_and_keeps_only_transitions() {
        let mut state = State::default();
        let mut setup = SetUp { kind: Kind::Phone, needs: vec![(Need::Signing, Met::No)], ..Default::default() };
        state.observe(&setup);
        setup.needs[0].1 = Met::Yes("Private information".into());
        state.observe(&setup);
        state.observe(&setup);
        assert_eq!(state.changes.len(), 2);
        assert_eq!(state.changes[1].1, "Team · Done");
    }
}
