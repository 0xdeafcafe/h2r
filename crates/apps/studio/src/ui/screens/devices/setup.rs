//! The set-up of a device: the kinds there are, and for one of them what it
//! needs, a step at a time. A step ticks itself off when it is seen to be
//! done; one that can't be seen from here is the person's to say.

use dear_imgui_rs::Ui;

use super::{Devices, PAD};
use crate::app::device_hub::told;
use crate::devices::{Ask, Kind, Met, Need, SetUp};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::Card;
use crate::ui::kit::device::Model;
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
}

/// What a kind is there to do, on its card.
fn about(kind: Kind) -> &'static str {
    match kind {
        Kind::Phone => "The game on a phone, with touch or a controller",
        Kind::Tablet => "The game on a tablet, with touch or a controller",
        Kind::AppleTv => "The game on the television, with a controller",
        Kind::Quest => "The game in the headset, with no computer",
        Kind::Xbox => "The game on an Xbox Series console in Developer Mode",
    }
}

/// The model a kind is shown by before one of them is known: none, so that
/// it has its maker's mark and not the picture of another model.
const NO_MODEL: &str = "";

impl Devices {
    pub(super) fn setup_page(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.devices.board.set_up.clone() {
            None => self.kinds(cx, "Add a device", "What do you want to play on? What is set up already is in the list at the left"),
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

    /// Every kind of device as a card.
    pub(super) fn kinds(&mut self, cx: &mut Cx<'_, '_>, words: &str, about_all: &str) {
        self.title(cx, words, about_all);
        let ui = cx.ui;
        let width = (ui.content_region_avail()[0] - 2.0 * PAD).min(size::FORM_W);
        let host = host_shell::host();
        let mut picked = None;
        for kind in Kind::ALL {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + PAD, y]);
            let id = format!("device-kind-{}", kind.key());
            let off = told::kind_off(kind, host);
            let note = off.as_deref().unwrap_or(about(kind));
            let card = Card { id: &id, tip: Tip::new(kind.words(), about(kind)), note, picture: None, icon: Icon::Device, selected: false, off: off.as_deref() };
            let model = Model::new(kind, NO_MODEL);
            let on = card.drawn(ui, width, 48.0, |at, [w, h]| model.plate(ui, &cx.studio.fonts, [at[0] - w * 0.5, at[1] - h * 0.5], [w, h], 1.0));
            end_at(ui, [x, on.max[1] + space::ICON]);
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
            0 => "Everything it needs is done".to_owned(),
            1 => "One step left. It ticks itself off when it is seen to be done".to_owned(),
            n => format!("{n} steps left. Each ticks itself off when it is seen to be done"),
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
            let (words, does) = if done.is_some() { ("Done", "Shows the device") } else { ("Leave it for later", "What is done stays done, and Add a device goes on from here") };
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
            Banner { level: Level::Error, words: &trouble.what, amount: "", bar: None, about: &trouble.todo, note: &trouble.said, acts: &[] }.show(ui, width);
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
            Met::Yes(words) => (Stage::Done, words.as_str()),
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
            if *met == Met::Unseen {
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
