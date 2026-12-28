//! Install targets and their connection. A game on another computer uses
//! the session chooser and can never become an install or Play target.

use dear_imgui_rs::Ui;

use super::{Devices, PICKS, said};
use crate::app::device_hub::{Hub, told};
use crate::app::panel_state::Fix;
use crate::app::shell::LinkPage;
use crate::app::Action;
use crate::device_build::State;
use crate::devices::{Board, Device, Holds, Reach, Stage};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::device::{DeviceRow, DeviceRowDetails, Model};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, facts};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::tight;
use crate::ui::kit::words;
use crate::ui::shell::Cx;

fn away(device: &Device) -> bool {
    device.never.is_some() || matches!(device.reach, Reach::Away(_))
}

/// Keyboard and mouse use the same order, including unavailable devices.
pub(super) fn ordered(board: &Board) -> impl Iterator<Item = &Device> {
    let (here, others) = (board.devices.iter().filter(|d| !away(d)), board.devices.iter().filter(|d| away(d)));
    here.chain(others)
}

fn model(device: &Device) -> &str {
    if device.model.is_empty() { device.kind.words() } else { &device.model }
}

fn connection(reach: Reach) -> String {
    match reach {
        Reach::Usb => "USB".into(),
        Reach::Network => "Network".into(),
        _ => told::reach(reach),
    }
}

fn says(hub: &Hub, device: &Device) -> (String, Option<f32>) {
    match (hub.board.run(&device.id), hub.board.live(&device.id)) {
        (Some(run), _) if run.failed() => ("Couldn't start".into(), None),
        (Some(run), _) => (told::doing(run), Some(told::share(run))),
        (_, Some(live)) if live.paused => ("Paused".into(), None),
        (_, Some(live)) if !live.plays.is_empty() => (format!("Playing {}", live.plays), None),
        (_, Some(_)) => ("Running".into(), None),
        _ if device.never.is_some() => ("Unavailable".into(), None),
        _ => (connection(device.reach), None),
    }
}

fn numbered(tip: Tip<'_>, n: usize) -> Tip<'_> {
    match PICKS.get(n) {
        Some((_, key)) => tip.key(Bound::Own(key)),
        None => tip,
    }
}

/// A lost session retains its address. Never open a local game in its place.
pub(super) fn other_computer(cx: &mut Cx<'_, '_>) {
    let play = &cx.studio.play.play;
    if play.is_paired() && play.over_lab() {
        cx.actions.push(Action::Go(crate::app::shell::Dest::Key(LinkPage::Objects.key().into())));
    } else {
        cx.studio.run_fix(cx.ui, cx.app, Fix::PairGame, cx.actions);
    }
}

fn computers(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let play = &cx.studio.play.play;
    row::group(ui, "Other computers");
    let paired = play.endpoint().and_then(|endpoint| match endpoint {
        agent_proto::Endpoint::Lab { host, target, .. } => Some((host.as_str(), target.as_str())),
        _ => None,
    });
    let stand_in = cx.app.devices.tour.as_ref().map(|tour| (tour.computer, "player"));
    if let Some((host, target)) = stand_in.or(paired) {
        let status = if !play.is_paired() { "Not connected" } else if play.lab_read_only() { "Connected, read only" } else { "Connected" };
        let status = if stand_in.is_some() { "Game running" } else { status };
        let does = if play.is_paired() { "Opens the running game on this computer" } else { "Opens the game chooser to reconnect" };
        let role = if target == "player" { "Player’s game" } else { "Lab game" };
        let row = DeviceRow {
            id: "devices-computer",
            tip: numbered(Tip::new(host, does).note(role), cx.app.devices.board.devices.len()),
            picture: None,
            status,
            selected: false,
            away: stand_in.is_none() && !play.is_paired(),
            progress: None,
        };
        if row.show(ui, &cx.studio.fonts, cx.focused).clicked && stand_in.is_none() {
            other_computer(cx);
        }
    } else {
        let does = "Opens the game menu to pair a game on another Mac, or disconnect the current game";
        let words = if play.is_paired() { "Manage connection…" } else { "Choose a game…" };
        let picked = layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::ICON), |column| {
            column.put(|width| {
                let button = Button::new("devices-choose-game", words, does);
                button.width(button.natural(ui).min(width)).show(ui)
            })
        }));
        if picked {
            other_computer(cx);
        }
    }
}

enum Pick {
    Show,
    Play,
    Stop,
    Details,
}

fn commands(ui: &Ui, hub: &Hub, device: &Device) -> Option<Pick> {
    let off = hub.play_off(device);
    if MenuRow::new("device-menu-play", "Play latest")
        .does("Builds changes, sends missing files and starts this device's game")
        .icon(Icon::Play)
        .key(Bound::Own("P"))
        .off(off.as_deref())
        .show(ui)
    {
        return Some(Pick::Play);
    }
    let busy = hub.under_way(&device.id).is_some() || hub.board.live(&device.id).is_some();
    if MenuRow::new("device-menu-stop", "Stop")
        .does("Stops the game or its installation on this device")
        .icon(Icon::Stop)
        .key(Bound::Own("S"))
        .off((!busy).then_some("Nothing is running on this device"))
        .show(ui)
    {
        return Some(Pick::Stop);
    }
    menu::rule(ui);
    MenuRow::new("device-menu-details", "Details…")
        .does("Shows or hides the build and install options for this device")
        .key(Bound::Own("D"))
        .show(ui)
        .then_some(Pick::Details)
}

impl Devices {
    pub(super) fn list_pane(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        let mut dock = Dock::new(ui, area);
        let has_connection = self.connection_device(&cx.app.devices).is_some();
        // The Devices band's title is supplied by the dock above this body.
        // The lower Connection view needs room even when the window shrinks.
        let cards = if has_connection {
            dock.cut(Edge::Top, Len::Part { share: 0.6, least: size::PANE_TOOLS, most: size::DEVICE_LIST_HEIGHT - size::PANE_TITLE })
        } else {
            area
        };
        cards.scroll(ui, "##devices-list", |column| {
            column.put(|_| self.add(cx));
            column.put(|width| self.cards(cx, width));
            column.put(|_| computers(cx));
            column.put(|_| self.blind(cx));
        });
        if has_connection {
            dock.cut(Edge::Top, Len::Is(size::PANE_GAP));
            dock.rest().scroll(ui, "##devices-connection", |column| { column.put(|_| self.connection(cx)); });
        }
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        let shown = self.connection_device(hub).map(|d| d.id.as_str());
        let here = hub.board.devices.iter().filter(|d| !away(d)).count();
        let mut picked = None;
        for (n, device) in ordered(&hub.board).enumerate() {
            if n == here {
                crate::ui::kit::start::section_note(ui, "Not here", &(hub.board.devices.len() - here).to_string(), width);
            } else if n == 0 {
                crate::ui::kit::start::section_note(ui, "Devices here", &here.to_string(), width);
            }
            let (status, progress) = says(hub, device);
            let note = match hub.board.live(&device.id) {
                Some(live) => format!("{}. {} · {}", told::model(device), live.plays, told::clock(live.for_s)),
                None => format!("{}. {}. {}", told::model(device), told::reach(device.reach), told::holds(&device.holds)),
            };
            let tip = Tip::new(&device.name, "Shows the game and files on this device").note(&note);
            let id = format!("device-{}", device.id);
            let row = DeviceRow {
                id: &id,
                tip: numbered(tip, n),
                picture: Some(Model::new(device.kind, &device.code)),
                status: &status,
                selected: shown == Some(device.id.as_str()),
                away: away(device),
                progress,
            };
            let on = row.show_in(ui, &cx.studio.fonts, cx.focused, DeviceRowDetails {
                width, model: (!device.model.is_empty()).then_some(device.model.as_str()), status_ink: None,
            });
            if on.clicked {
                picked = Some((device.clone(), Pick::Show));
            }
            if let Some(_menu) = menu::context(ui, &id, &on)
                && let Some(action) = commands(ui, hub, device)
            {
                picked = Some((device.clone(), action));
            }
        }
        if let Some((device, action)) = picked {
            self.pick(cx.app, &device.id);
            match action {
                Pick::Show => {}
                Pick::Play => self.play(cx.app, &device),
                Pick::Stop => self.stop(cx.app, &device),
                Pick::Details => self.details.toggle(),
            }
        }
    }

    pub(super) fn connection_device<'a>(&self, hub: &'a Hub) -> Option<&'a Device> {
        if !self.adding {
            return hub.shown();
        }
        let setup = hub.board.set_up.as_ref()?;
        if let Some(id) = &setup.device {
            return hub.board.device(id);
        }
        // Setup only confirms an ID at the last step. Never guess between
        // two devices of the same kind while the checks run.
        let mut candidates = hub.board.devices.iter().filter(|d| d.kind == setup.kind && !matches!(d.reach, Reach::Away(_)));
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }

    fn connection(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        let Some(device) = self.connection_device(hub) else { return };
        let width = ui.content_region_avail()[0];
        crate::ui::kit::start::section_note(ui, "Connection", "", width);
        // At rest the selected model and connection are in the document.
        if self.adding || self.watching(cx.app, device) || self.performance(cx.app, device) {
            if crate::ui::kit::view_head::page_section(ui, "device-connection", &device.name, None, true) {
                crate::ui::kit::pane::inset(ui, width, |_| facts_of(ui, device));
            }
        } else if let Holds::Game { at: Some(at), .. } = &device.holds {
            crate::ui::kit::pane::inset(ui, width, |_| facts::kv(ui, "Last install", &told::ago(*at)));
        }
        previous_times(ui, &hub.board, &device.id);
        if self.adding {
            return;
        }
        crate::ui::kit::pane::inset(ui, width, |_| bar::action_group(ui, |bar| {
            if bar.show(Button::new("devices-details", "Details…", "Shows or hides build and install options").key(Bound::Own("D"))) {
                self.details.toggle();
            }
            if cx.app.device_build.state != State::Idle && bar.show(Button::new("devices-command", "Command", "Shows what the last build command said")) {
                cx.show_pane("log");
            }
        }));
    }

    /// The devices that can't be found, and what would find them.
    fn blind(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let blind = cx.app.devices.board.blind.clone();
        for (kind, trouble) in blind {
            row::group(ui, &format!("Can't search for {}", kind.words()));
            said(ui, Some(Level::Warning), &format!("{}. {}", trouble.what.trim_end_matches('.'), trouble.todo));
            if let Some(mend) = &trouble.mend {
                let (words, does) = told::mend(mend);
                let id = format!("device-blind-{}", kind.key());
                let picked = layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::ICON), |column| {
                    column.put(|width| {
                        let button = Button::new(&id, words, does);
                        button.width(button.natural(ui).min(width)).show(ui)
                    })
                }));
                if picked {
                    self.mend(cx, kind, None, mend);
                }
            }
        }
    }

    fn add(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let hub = &cx.app.devices;
        if !hub.has_machine() {
            return;
        }
        let looking = hub.board.looks;
        let choosing = hub.shown().is_none() && hub.board.set_up.is_none();
        let off = looking.then_some("Looking for devices");
        bar::pane_bar(ui, "device-list-tools", ui.content_region_avail()[0], 0.0, |end, _| {
            if end == bar::End::Right {
                return;
            }
            if Tool::new("devices-look", Icon::Refresh, "Look again", "Looks for devices on cables and the network").key(Bound::Own("R")).off(off).show(ui) {
                self.look(cx.app);
            }
            bar::next(ui);
            let (icon, words, does) = if self.adding && !choosing {
                (Icon::Back, "Back to devices", "Leaves setup for later")
            } else if cx.app.devices.board.set_up.is_some() {
                (Icon::Device, "Continue setup", "Returns to the unfinished setup")
            } else {
                (Icon::Add, "Add a device…", "Shows how to set up a device, one step at a time")
            };
            let button = Button::new("devices-add", words, does).icon(icon).key(Bound::Own("A")).tone(Tone::Link);
            if bar::centred(ui, size::button(), || button.show(ui)) {
                self.adding = choosing || !self.adding;
            }
        });
        if looking || choosing {
            let waiting = looking || (!cx.app.devices.board.looked && self.refused.is_none());
            let message = if waiting { "Looking for devices…" } else { "No devices found" };
            said(ui, None, message);
        }
    }
}

fn facts_of(ui: &Ui, device: &Device) {
    tight(ui, || {
        facts::kv(ui, "Model", model(device));
        if !device.os.is_empty() {
            facts::kv(ui, "System", &device.os);
        }
        facts::kv(ui, "Connection", &connection(device.reach));
        let game = match &device.holds {
            Holds::Unknown => "Not checked",
            Holds::Nothing => "Not installed",
            Holds::Game { current: true, .. } => "Up to date",
            Holds::Game { .. } => "Older than here",
        };
        facts::kv(ui, "Game", game);
        if let Holds::Game { at: Some(at), .. } = &device.holds {
            facts::kv(ui, "Last install", &told::ago(*at));
        }
    });
}

/// A step remembers the last time it ran, which need not have been on the
/// last successful install. Only total a group if every step was measured.
fn previous_times(ui: &Ui, board: &Board, id: &str) {
    let seconds = |stage| {
        let kept = board.timings.get(id).and_then(|times| times.iter().find(|(of, _)| *of == stage).map(|(_, time)| *time));
        kept.or_else(|| board.run(id)?.steps.iter().find(|step| step.stage == stage)?.last_s)
    };
    let others: Option<f32> = Stage::ALL.into_iter().filter(|stage| !matches!(stage, Stage::Build | Stage::Install)).map(seconds).sum();
    let rows = [("Build", seconds(Stage::Build)), ("Install", seconds(Stage::Install)), ("Other steps", others)];
    if rows.iter().any(|(_, time)| time.is_some()) {
        words::group_header(ui, "Previous timings");
        tight(ui, || {
            for (name, time) in rows {
                if let Some(s) = time {
                    facts::kv(ui, name, &format!("{s:.1} s"));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::state;
    use crate::app::device_hub::stand_in;
    use crate::devices::Ask;
    use crate::script::{Button as Mouse, Step};

    #[test]
    fn those_that_are_here_come_first() {
        let board = stand_in::board();
        let names: Vec<_> = ordered(&board).map(|d| d.id.as_str()).collect();
        assert_eq!(names.len(), board.devices.len());
        assert_eq!(names.last(), Some(&"xbox"), "the one that is away");
        assert_eq!(names.first(), Some(&"tv"));
    }

    #[test]
    fn a_device_menu_plays_on_its_own_device() {
        state("list-menu", stand_in::board, |h, app, asked| {
            let ([_, top, _, bottom], _) = h.scene.find("###device-phone").unwrap();
            assert_eq!(bottom - top, crate::ui::kit::device::ROW_HEIGHT);
            h.step(app, &Step::Click("###device-phone".into(), Mouse::Right)).unwrap();
            h.step(app, &Step::Click("###menu-device-menu-play".into(), Mouse::Left)).unwrap();
            h.frames(app, 2).unwrap();
            assert_eq!(app.devices.picked.as_deref(), Some("phone"));
            assert!(asked.borrow().iter().any(|ask| matches!(ask, Ask::Play { device, .. } if device == "phone")));
            assert!(app.devices.board.run("phone").is_some());
            assert!(h.scene.find("###device-stop-run").is_ok());
        });
    }
}
