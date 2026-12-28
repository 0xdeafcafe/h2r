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
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad};
use crate::ui::kit::row::facts;
use crate::ui::kit::stages::{self, Mark, Stop};
use crate::ui::kit::things::Banner;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::{self, Words};
use crate::ui::shell::Cx;

/// How the state of a device is coloured.
fn level(reach: Reach) -> Option<Level> {
    match reach {
        Reach::Usb | Reach::Network => Some(Level::Done),
        Reach::Asleep | Reach::Locked | Reach::Untrusted => Some(Level::Warning),
        Reach::Away(_) => None,
    }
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
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        let mut pane = Dock::new(ui, area);
        if self.watching(cx.app, &device) {
            // Keep Play in reach when there are more files than fit in the pane.
            let footer = size::BAND + size::BUTTON + 3.0 * size::PROPERTY + 2.0 * space::EDGE;
            pane.bottom(footer.min(area.height() * 0.5), |foot| {
                foot.scroll(ui, "##device-next", |column| {
                    column.put(|_| {
                        if crate::ui::kit::view_head::page_section(ui, "device-next-start", "Next start", None, true) {
                            self.next_start(cx, &device);
                        }
                    });
                });
            });
        }
        pane.fill(|rest| rest.scroll(ui, "##device-contents", |column| { column.put(|_| self.on_it(cx, &device)); }));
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
        let side = if ui.content_region_avail()[0] < size::DIALOG_WIDTH { size::VALUE_ROW_INLINE } else { size::DIALOG_LABEL };
        let bright = if device.reach.here() { 1.0 } else { 0.7 };
        let model = told::model(device);
        let status = told::holds(&device.holds);
        let lines = if device.never.is_none() { 3.0 } else { 2.0 };
        let height = side.max(size::TITLE + lines * (size::ROW + space::ICON));
        layout::column(ui, |column| {
            column.inset(Pad::all(PAD), |column| {
                column.put(|width| layout::across(ui, [width, height], &[Len::Is(side), Len::REST], PAD, |n, cell| {
                    if n == 0 {
                        let plate = cell.stick(layout::Stick::TopLeft, [side; 2]);
                        Model::new(device.kind, &device.code).plate(ui, &cx.studio.fonts, plate.corners().0, plate.size(), bright);
                    } else {
                        layout::column_wide(ui, cell.width(), |column| {
                            column.gap(space::ICON);
                            column.put(|room| {
                                let title = { let _font = ui.push_font(cx.studio.fonts.title); words::fit(ui, &device.name, room) };
                                Words::Title.show(ui, &cx.studio.fonts, &title);
                            });
                            column.put(|room| words::coloured(ui, t::DIM, words::fit(ui, &model, room)));
                            column.band(size::FIELD, |area| {
                                let (reach, does) = (told::reach(device.reach), told::reach_does(device.reach));
                                let words = words::fit(ui, &reach, (area.width() - 2.0 * space::WORD).max(0.0));
                                if !words.is_empty() {
                                    feedback::state(ui, "device-reach", level(device.reach), &Tip::new(&words, &does));
                                }
                            });
                            if device.never.is_none() {
                                column.put(|room| words::coloured(ui, t::TEXT, words::fit(ui, &status, room)));
                            }
                        });
                    }
                }));
            });
            column.inset(Pad::sides(PAD, 0.0), |column| column.put(|room| self.play_button(cx, device, room)));
        });
    }

    /// The one button, and what it would play.
    fn play_button(&mut self, cx: &mut Cx<'_, '_>, device: &Device, room: f32) {
        let ui = cx.ui;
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
            return;
        }
        if device.reach == Reach::Untrusted && device.never.is_none() {
            let words = format!("Set up {name}");
            if big(Button::new("device-set-up", &words, "Goes through what it needs, step by step").tone(Tone::Primary), room) {
                self.set_up(cx.app, device.kind);
            }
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
            if row.show(play_button.width(play_button.natural(ui).min(room))) {
                self.play(cx.app, device);
            }
            if live && row.show(stop.width(stop.natural(ui).min(room))) {
                self.stop(cx.app, device);
            }
        });
        let what = match &off {
            Some(why) => why.clone(),
            None => plays(cx, device.kind, &play),
        };
        words::paragraph(ui, &what, t::DIM, room);
    }

    /// The run to it: its stages, what happens now and how long that takes;
    /// or why it stopped, and what puts that right.
    fn way(&mut self, cx: &mut Cx<'_, '_>, device: &Device) {
        let Some(run) = cx.app.devices.board.run(&device.id).cloned() else { return };
        let ui = cx.ui;
        let told = stops(&run);
        let tips: Vec<String> = told.iter().map(|(stage, _, says, _)| format!("{}. {says}", told::stage_does(*stage))).collect();
        let line: Vec<Stop<'_>> =
            told.iter().zip(&tips).map(|((stage, note, _, mark), does)| Stop { tip: Tip::new(told::stage(*stage), does), note, mark: *mark }).collect();
        layout::column(ui, |column| column.inset(Pad::sides(PAD, space::ICON), |column| {
            column.put(|room| stages::line(ui, "device-stages", &line, room));
        }));
        let Some(trouble) = &run.trouble else {
            let left = run.left_s().filter(|_| !run.stopping).map(told::left).unwrap_or_default();
            let left_w = ui.calc_text_size(&left)[0].ceil();
            layout::column(ui, |column| column.inset(Pad::sides(PAD, space::ICON), |column| {
                column.put(|room| layout::across(ui, [room, size::ROW], &[Len::REST, Len::Is(left_w)], space::WORD, |n, cell| {
                    let (words, ink) = if n == 0 { (told::doing(&run), t::TEXT) } else { (left.clone(), t::DIM) };
                    words::coloured(ui, ink, words::fit(ui, &words, cell.width()));
                }));
            }));
            return;
        };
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
        let banner = Banner { level: Level::Error, words: &trouble.what, amount: "", bar: None, about: &trouble.todo, note, acts: &acts };
        let hit = layout::column(ui, |column| column.inset(Pad::sides(PAD, space::ICON), |column| column.put(|room| banner.show(ui, room))));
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
        Area::here(ui, room).scroll(ui, "##device-none", |column| {
            column.put(|_| self.kinds(cx));
            column.put(|_| self.refused(ui, ""));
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
