//! The document for the device that is picked: what it is, the one button
//! that plays there, how far that is and what to do when it stops.

use dear_imgui_rs::Ui;

use super::{Devices, PAD, content, copied, plays, said};
use crate::app::device_hub::told;
use crate::devices::{Ask, Device, Kind, Mend, Reach, Run, Stage, Stands};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::device::Model;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::facts;
use crate::ui::kit::stages::{self, Mark, Stop};
use crate::ui::kit::things::Banner;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, text};
use crate::ui::kit::words::Words;
use crate::ui::shell::Cx;

/// The side of its picture, and where there is little room.
const PICTURE: f32 = 112.0;
const SMALL: f32 = 64.0;
/// A document narrower than this has the small one.
const NARROW: f32 = 480.0;

/// How the state of a device is coloured.
fn level(reach: Reach) -> Option<Level> {
    match reach {
        Reach::Usb | Reach::Network => Some(Level::Done),
        Reach::Asleep | Reach::Locked | Reach::Untrusted => Some(Level::Warning),
        Reach::Away(_) => None,
    }
}

/// Moves the cursor in from the page's edge, `down` under where it is.
fn inside(ui: &Ui, down: f32) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + PAD, y + down]);
}

/// Back to the page's edge, `down` under what was drawn last.
fn outside(ui: &Ui, x: f32, down: f32) {
    end_at(ui, [x, ui.item_rect_max()[1] + down]);
}

/// The stages of `run`, for the kit's line.
fn stops(run: &Run) -> Vec<(Stage, String, String, Mark)> {
    let stop = |step: &crate::devices::Step| {
        let (note, mark) = match step.stands {
            Stands::Waits => (step.last_s.map_or(String::new(), told::clock), Mark::Waits),
            Stands::Now { since_s, share } => (told::clock(since_s), Mark::Now(share)),
            Stands::Done(Some(s)) => (told::clock(s), Mark::Done),
            Stands::Done(None) => ("Kept".to_owned(), Mark::Done),
            Stands::Failed => ("Stopped here".to_owned(), Mark::Failed),
        };
        (step.stage, note, told::step(step), mark)
    };
    run.steps.iter().map(stop).collect()
}

impl Devices {
    pub(super) fn front(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        self.head(cx, device);
        self.refused(cx.ui, &device.id);
        self.way(cx, device);
        self.details(cx, device);
        if !self.details.open && cx.app.devices.board.live(&device.id).is_none() {
            self.quiet(cx, device);
        }
    }

    pub(super) fn watching(&self, app: &crate::app::App, device: &Device) -> bool {
        !self.details.open && app.devices.board.run(&device.id).is_none() && app.devices.board.live(&device.id).is_some()
    }

    pub(super) fn contents(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(device) = cx.app.devices.shown().cloned() else { return };
        let (ui, [width, height]) = (cx.ui, cx.room);
        let watching = self.watching(cx.app, &device);
        // Keep Play in reach when there are more files than fit in the pane.
        let footer = size::BAND + size::BUTTON + 3.0 * size::PROPERTY + 2.0 * space::EDGE;
        let list = if watching { (height - footer).max(height * 0.5) } else { height };
        scroll(ui, "##device-contents", [width, list], || self.on_it(cx, &device));
        if watching {
            scroll(ui, "##device-next", [width, 0.0], || {
                if crate::ui::kit::view_head::page_section(ui, "device-next-start", "Next start", None, true) {
                    self.next_start(cx, &device);
                }
            });
        }
    }

    fn next_start(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let plan = cx.app.what_plays(&device.id);
        let label = format!("Play latest on {}", device.name);
        let off = cx.app.devices.play_off(device);
        let does = "Builds what changed, sends what it lacks, starts it there and connects to it";
        crate::ui::kit::pane::inset(ui, ui.content_region_avail()[0], |room| {
            if matches!(plan, crate::devices::Play::Front)
                && let Some(map) = cx.app.session.map_name()
            {
                facts::kv(ui, "Level", &cx.app.name_of_map(map));
                let as_what = cx.studio.played_as(cx.app);
                if !as_what.is_empty() {
                    facts::kv(ui, "Game type", &as_what);
                }
            }
            let button = Button::new("device-play", &label, does).icon(Icon::Play).tone(Tone::Primary).key(Bound::Own("P")).off(off.as_deref());
            if button.width(button.natural(ui).min(room)).show(ui) {
                self.play(cx.app, device);
            }
        });
    }

    /// Its picture, its name, whether it is here and what is on it.
    fn head(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let side = if width < NARROW { SMALL } else { PICTURE };
        let bright = if device.reach.here() { 1.0 } else { 0.7 };
        Model::new(device.kind, &device.code).plate(ui, &cx.studio.fonts, [x + PAD, y + PAD], [side, side], bright);

        let left = x + PAD + side + PAD;
        let room = (x + width - PAD - left).max(40.0);
        ui.set_cursor_screen_pos([left, y + PAD]);
        ui.group(|| Words::Title.show(ui, &cx.studio.fonts, &device.name));
        let mut at = ui.item_rect_max()[1] + 2.0;
        text(ui, &crate::theme::paint(), left, at, size::ROW, room, t::DIM, &told::model(device));
        at += size::ROW + space::ICON;
        ui.set_cursor_screen_pos([left, at]);
        let (reach, does) = (told::reach(device.reach), told::reach_does(device.reach));
        feedback::state(ui, "device-reach", level(device.reach), &Tip::new(&reach, &does));
        at += size::FIELD + space::ICON;
        if device.never.is_none() {
            text(ui, &crate::theme::paint(), left, at, size::ROW, room, t::TEXT, &told::holds(&device.holds));
            at += size::ROW;
        }
        end_at(ui, [x, at.max(y + PAD + side) + PAD]);
        self.play_button(cx, device, width);
    }

    /// The one button, and what it would play.
    fn play_button(&mut self, cx: &mut Cx<'_, '_>, device: &Device, width: f32) {
        let ui = cx.ui;
        let x = ui.cursor_screen_pos()[0];
        let room = width - 2.0 * PAD;
        inside(ui, 0.0);
        let big = |b: Button<'_>, most: f32| {
            let b = b.big();
            let w = b.natural(ui).min(most);
            b.width(w).show(ui)
        };
        let name = &device.name;
        if let Some(run) = cx.app.devices.under_way(&device.id) {
            let off = run.stopping.then_some("It is stopping");
            let stop = Button::new("device-stop-run", "Stop", "Ends it. What is built and sent is kept for the next time").icon(Icon::Stop);
            if big(stop.key(Bound::Own("S")).off(off), room) {
                self.stop(cx.app, device);
            }
            outside(ui, x, PAD);
            return;
        }
        if device.reach == Reach::Untrusted && device.never.is_none() {
            let words = format!("Set up {name}");
            if big(Button::new("device-set-up", &words, "Goes through what it needs, step by step").tone(Tone::Primary), room) {
                self.set_up(cx.app, device.kind);
            }
            outside(ui, x, PAD);
            return;
        }
        let words = format!("Play on {name}");
        let off = cx.app.devices.play_off(device);
        let play = cx.app.what_plays(&device.id);
        let does = "Builds what changed, sends what it lacks, starts it there and connects to it";
        let button = Button::new("device-play", &words, does).icon(Icon::Play).tone(Tone::Primary).key(Bound::Own("P"));
        let live = cx.app.devices.board.live(&device.id).is_some();
        bar::action_group_spaced(ui, space::word(), |row| {
            let play_button = button.off(off.as_deref()).big();
            let stop = Button::new("device-stop-game", "Stop", "Ends the game that runs there").icon(Icon::Stop).key(Bound::Own("S")).big();
            let stop_w = stop.natural(ui).min(room);
            let play_room = if live { (room - stop_w - space::word()).max(size::DIALOG_BUTTON[0]) } else { room };
            if row.show(play_button.width(play_button.natural(ui).min(play_room))) {
                self.play(cx.app, device);
            }
            if live && row.show(stop.width(stop_w)) {
                self.stop(cx.app, device);
            }
        });
        let foot = ui.item_rect_max()[1] + space::ICON;
        let what = match &off {
            Some(why) => why.clone(),
            None => plays(cx, device.kind, &play),
        };
        end_at(ui, [x, foot]);
        said(ui, None, &what);
    }

    /// The run to it: its stages, what happens now and how long that takes;
    /// or why it stopped, and what puts that right.
    fn way(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let Some(run) = cx.app.devices.board.run(&device.id).cloned() else { return };
        let ui = cx.ui;
        let width = ui.content_region_avail()[0];
        let room = width - 2.0 * PAD;
        let x = ui.cursor_screen_pos()[0];
        let told = stops(&run);
        let tips: Vec<String> = told.iter().map(|(stage, _, says, _)| format!("{}. {says}", told::stage_does(*stage))).collect();
        let line: Vec<Stop<'_>> =
            told.iter().zip(&tips).map(|((stage, note, _, mark), does)| Stop { tip: Tip::new(told::stage(*stage), does), note, mark: *mark }).collect();
        inside(ui, space::ICON);
        stages::line(ui, "device-stages", &line, room);
        let y = ui.cursor_screen_pos()[1] + space::ICON;
        let Some(trouble) = &run.trouble else {
            let left = run.left_s().filter(|_| !run.stopping).map(told::left).unwrap_or_default();
            let left_w = ui.calc_text_size(&left)[0].ceil();
            let dl = crate::theme::paint();
            text(ui, &dl, x + PAD, y, size::ROW, room - left_w - space::WORD, t::TEXT, &told::doing(&run));
            text(ui, &dl, x + PAD + room - left_w, y, size::ROW, left_w + 1.0, t::DIM, &left);
            end_at(ui, [x, y + size::ROW + PAD]);
            return;
        };
        end_at(ui, [x, y]);
        inside(ui, 0.0);
        let mut acts = Vec::new();
        if let Some(mend) = &trouble.mend {
            let (words, does) = told::mend(mend);
            acts.push(Button::new("device-mend", words, does).tone(Tone::Primary));
        }
        let tools = !trouble.said.is_empty();
        if tools {
            let words = if self.said { "Hide what the tool said" } else { "What the tool said" };
            acts.push(Button::new("device-said", words, "The tool's own words, which help when you ask somebody"));
            acts.push(Button::new("device-said-copy", "Copy", "Copies what went wrong and what the tool said"));
        }
        let note = if self.said { trouble.said.as_str() } else { "" };
        let hit = Banner { level: Level::Error, words: &trouble.what, amount: "", bar: None, about: &trouble.todo, note, acts: &acts }.show(ui, room);
        outside(ui, x, PAD);
        match (hit, &trouble.mend) {
            (Some(0), Some(mend)) => self.mend(cx, device.kind, Some(device), mend),
            (Some(n), mend) if n == usize::from(mend.is_some()) => self.said = !self.said,
            (Some(_), _) => copied(ui, &format!("{}\n{}\n{}", trouble.what, trouble.todo, trouble.said)),
            (None, _) => {}
        }
    }

    /// Does what puts a trouble right.
    pub(super) fn mend(&mut self, cx: &mut Cx<'_, '_>, kind: Kind, device: Option<&Device>, mend: &Mend) {
        match (mend, device) {
            (Mend::Again, Some(device)) => self.play(cx.app, device),
            (Mend::Clean, Some(device)) => {
                if self.ask(cx.app, &device.id, &Ask::Clean { device: device.id.clone() }) {
                    self.play(cx.app, device);
                }
            }
            (Mend::Again | Mend::Clean, None) => self.look(cx.app),
            (Mend::SetUp(kind, _), _) => self.set_up(cx.app, *kind),
            (Mend::ChooseDisc, _) => {
                if self.choose_disc(cx, kind)
                    && let Some(device) = device
                {
                    self.play(cx.app, device);
                }
            }
            (Mend::MakeRoom, _) => {
                cx.show_pane("running");
                self.holds.show = true;
                if let Some(device) = device {
                    self.ask(cx.app, &device.id, &Ask::Read { device: device.id.clone() });
                }
            }
            (Mend::Signing, _) => self.details.show_signing(),
        }
    }

    /// Asks for the Halo 2 disc image of a kind. Whether one was picked.
    pub(super) fn choose_disc(&mut self, cx: &mut Cx<'_, '_>, kind: Kind) -> bool {
        let picked = cx.studio.dialogs.then(|| content::disc_dialog().set_title("Choose the Halo 2 disc").pick_file()).flatten();
        let Some(path) = picked else { return false };
        let mut sends = cx.app.devices.sends(kind);
        sends.iso = path.display().to_string();
        let kept = cx.app.devices.set_sends(kind, sends);
        self.details.error = kept.as_ref().err().cloned();
        kept.is_ok()
    }

    /// Setup can start while discovery is still in progress.
    pub(super) fn nothing(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let hub = &cx.app.devices;
        if !hub.has_machine() {
            let hint = "It is not part of this build of ick, so the game can only be played on this computer";
            feedback::empty(ui, "devices-none", Icon::Device, "ick can't reach devices here", hint, None, room);
            return;
        }
        scroll(ui, "##device-none", room, || {
            self.kinds(cx);
            self.refused(ui, "");
        });
    }

    /// What is on it, under a head of its own.
    fn on_it(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        if device.never.is_some() {
            said(cx.ui, None, device.never.as_deref().unwrap_or_default());
            return;
        }
        self.store(cx, device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::device_hub::stand_in;

    #[test]
    fn a_run_is_a_line_of_its_stages() {
        let told = stops(&stand_in::run("tv"));
        assert_eq!(told.len(), Stage::ALL.len());
        assert_eq!((told[0].3, told[3].3, told[5].3), (Mark::Done, Mark::Now(Some(0.3)), Mark::Waits));
        assert_eq!(told[1].1, "0:48", "what it took, not what it took last time");
        assert_eq!(told[4].1, "0:04", "what waits says what it took last time");
        assert_eq!(stops(&stand_in::failed("tv", "Living Room"))[2].3, Mark::Failed);
    }
}
